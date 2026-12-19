//! Unified AI provider layer with automatic fallback chains:
//! - Gemini SSE (`gemini:<model>`) & Gemini Computer Use (`gemini-computer-use:<model>`)
//! - Gemini Live WebSocket (`gemini-live:<model>`)
//! - OpenAI-compatible chat completions (`ollama:`, `lmstudio:`, `vllm:`, `openai-compatible:`, `openrouter:`, `openai:`)
//! - Standalone STT (`stt.rs`)

pub mod gemini;
pub mod gemini_live;
pub mod openai_compat;
pub mod routing;
pub mod stt;
pub(crate) mod transport;

use kestrel_platform::CapturedFrame;
use kestrel_protocol::CoordSpace;
use kestrel_protocol::{tr, tr_format};

use crate::config::{KestrelConfig, KestrelSecrets, split_spec};

// A safety refusal is terminal, even when other models are configured.
const BLOCKED: [&str; 2] = [
    "The provider blocked this action for safety reasons",
    "Azione sospesa dal provider per motivi di sicurezza",
];

fn blocked_message() -> &'static str {
    tr!(BLOCKED[0], BLOCKED[1])
}

#[derive(Debug, Clone)]
pub struct TurnMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct PlanResponse {
    pub text: String,
    pub model_used: String,
    pub coord_space: CoordSpace,
    pub latency_ms: u64,
}

pub fn validate_planner(cfg: &KestrelConfig, secrets: &KestrelSecrets) -> Result<(), String> {
    cfg.validate()?;
    match split_spec(cfg.planner()).0 {
        "gemini" | "google" | "gemini-computer-use" => gemini::validate(cfg, secrets),
        vendor => openai_compat::validate(cfg, secrets, vendor).map(|_| ()),
    }
}

/// Catalog lookup is deliberately separate from inference and never captures
/// a desktop or sends audio. The UI can compare the selected name to the list.
pub async fn test_connection(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
) -> Result<Vec<String>, String> {
    validate_planner(cfg, secrets)?;
    match split_spec(cfg.planner()).0 {
        "gemini" | "google" | "gemini-computer-use" => gemini::test_catalog(cfg, secrets).await,
        vendor => openai_compat::test_catalog(cfg, secrets, vendor).await,
    }
}

/// Run one planner turn across primary + fallback chain (switching only before
/// any output is emitted, matching GemRouter's contract).
pub async fn plan_with_fallback(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    system: &str,
    messages: &[TurnMessage],
    frame: &CapturedFrame,
) -> Result<PlanResponse, String> {
    let mut chain = if cfg.use_advanced_planner {
        let mut v = vec![cfg.advanced_planner_model.clone()];
        v.extend(cfg.advanced_fallbacks.iter().cloned());
        v
    } else {
        let mut v = vec![cfg.planner_model.clone()];
        v.extend(cfg.planner_fallbacks.iter().cloned());
        v
    };
    chain.retain(|s| !s.trim().is_empty());

    let mut errors = Vec::new();
    for spec in chain {
        let (vendor, model) = split_spec(&spec);
        let res = match vendor {
            "gemini" | "google" => {
                gemini::stream_plan(cfg, secrets, model, system, messages, frame).await
            }
            "gemini-computer-use" => {
                gemini::computer_use_turn(cfg, secrets, model, system, messages, frame).await
            }
            "ollama" | "lmstudio" | "vllm" | "openai-compatible" | "openrouter" | "openai" => {
                openai_compat::stream_plan(cfg, secrets, vendor, model, system, messages, frame)
                    .await
            }
            other => Err(tr_format!(
                "Unsupported planner provider {other:?}",
                "Provider di pianificazione non supportato {other:?}"
            )),
        };
        match res {
            Ok(resp) if !resp.text.trim().is_empty() => return Ok(resp),
            Ok(_) => errors.push(tr_format!(
                "{spec} · empty response",
                "{spec} · risposta vuota"
            )),
            Err(e) if routing::terminal(&e) => return Err(e),
            Err(e) => errors.push(format!("{spec} · {e}")),
        }
    }
    Err(tr_format!(
        "No model returned a valid response. {}",
        "Nessun modello ha risposto correttamente. {}",
        errors.join(" | ")
    ))
}

/// Ground a natural-language UI target description into `(x, y)` physical screen
/// coordinates using the configured grounder chain (`3.5-flash-lite` -> `robotics-er-2-preview`).
pub async fn ground_target(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    target_desc: &str,
    frame: &CapturedFrame,
) -> Result<(f64, f64, String), String> {
    let mut chain = vec![cfg.grounder_model.clone()];
    chain.extend(cfg.grounder_fallbacks.iter().cloned());
    chain.retain(|s| !s.trim().is_empty());

    let mut errors = Vec::new();
    for spec in chain {
        let (vendor, model) = split_spec(&spec);
        let res = match vendor {
            "gemini-computer-use" | "gemini" | "google" => {
                gemini::ground_point(cfg, secrets, model, target_desc, frame).await
            }
            _ => Err(tr_format!(
                "Unsupported grounding model {spec:?}",
                "Modello di localizzazione non supportato {spec:?}"
            )),
        };
        match res {
            Ok((x, y)) => return Ok((x, y, spec)),
            Err(e) if routing::terminal(&e) => return Err(e),
            Err(e) => errors.push(format!("{spec} · {e}")),
        }
    }
    Err(tr_format!(
        "Could not locate the control. {}",
        "Individuazione del controllo non riuscita. {}",
        errors.join(" | ")
    ))
}

#[cfg(test)]
mod tests;
