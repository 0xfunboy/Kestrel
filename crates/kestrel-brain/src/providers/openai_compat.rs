//! OpenAI-compatible vision planner (Ollama, LM Studio, vLLM, OpenRouter, OpenAI).
use kestrel_protocol::{tr, tr_format};
use std::time::Instant;

use base64::Engine;
use kestrel_platform::CapturedFrame;
use kestrel_protocol::CoordSpace;
use kestrel_safety::egress::is_loopback_host;
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};

use super::{PlanResponse, TurnMessage, transport};
use crate::config::{KestrelConfig, KestrelSecrets};

pub(crate) fn base_url_for<'a>(cfg: &'a KestrelConfig, vendor: &str) -> &'a str {
    match vendor {
        "ollama" => "http://127.0.0.1:11434/v1",
        "lmstudio" => "http://127.0.0.1:1234/v1",
        "vllm" => "http://127.0.0.1:8000/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "openai" => "https://api.openai.com/v1",
        _ => cfg.openai_compat_base_url.trim_end_matches('/'),
    }
}

pub(super) fn validate<'a>(
    cfg: &KestrelConfig,
    secrets: &'a KestrelSecrets,
    vendor: &str,
) -> Result<Option<&'a str>, String> {
    let base = base_url_for(cfg, vendor);
    transport::validate(cfg, base)?;
    let key = secrets.openai_compat_api_key.as_str();
    let bound = !key.is_empty() && base == cfg.compatible_key_endpoint();
    match vendor {
        "ollama" | "lmstudio" | "vllm" => Ok(None),
        "openai" | "openrouter" if !bound => Err(tr_format!(
            "Set an API key for {vendor}",
            "Configura una chiave per {vendor}"
        )),
        "openai" | "openrouter" | "openai-compatible" => Ok(bound.then_some(key)),
        _ => Err(tr!("Unsupported provider", "Provider non supportato").into()),
    }
}

fn request(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    vendor: &str,
    catalog: bool,
) -> Result<RequestBuilder, String> {
    let key = validate(cfg, secrets, vendor)?;
    let base = base_url_for(cfg, vendor);
    let local = url::Url::parse(base)
        .ok()
        .is_some_and(|u| u.host_str().is_some_and(is_loopback_host));
    let req = if catalog {
        transport::request(cfg, base, "models", Method::GET, 15)?
    } else {
        transport::request(
            cfg,
            base,
            "chat/completions",
            Method::POST,
            if local { 180 } else { 60 },
        )?
    };
    Ok(match key {
        Some(key) => req.bearer_auth(key),
        None => req,
    })
}

pub(super) async fn test_catalog(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    vendor: &str,
) -> Result<Vec<String>, String> {
    let data = transport::json(request(cfg, secrets, vendor, true)?).await?;
    transport::model_list(data.get("data"), "id")
}

pub async fn stream_plan(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    vendor: &str,
    model: &str,
    system: &str,
    messages: &[TurnMessage],
    frame: &CapturedFrame,
) -> Result<PlanResponse, String> {
    let t0 = Instant::now();
    let request = request(cfg, secrets, vendor, false)?;
    if !messages.last().is_some_and(|msg| msg.role == "user") {
        return Err(tr!(
            "Turn is missing a user message",
            "Turno senza messaggio utente"
        )
        .into());
    }
    let mut api_msgs = vec![json!({ "role": "system", "content": system })];
    let last_idx = messages.len().saturating_sub(1);
    for (i, m) in messages.iter().enumerate() {
        if i == last_idx && m.role == "user" {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&frame.jpeg);
            api_msgs.push(json!({
                "role": "user",
                "content": [
                    { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{b64}") } },
                    { "type": "text", "text": m.content }
                ]
            }));
        } else {
            api_msgs.push(json!({ "role": m.role, "content": m.content }));
        }
    }

    let mut body = json!({"model":model,"messages":api_msgs,"stream":false});
    if vendor == "openai" {
        body["max_completion_tokens"] = json!(2648);
    } else {
        body["max_tokens"] = json!(1024);
        body["temperature"] = json!(0.2);
    }
    let data = transport::json(request.json(&body)).await?;
    let choice = data.pointer("/choices/0").ok_or(tr!(
        "Chat response contains no messages",
        "Risposta chat senza messaggi"
    ))?;
    if choice["finish_reason"] == "content_filter"
        || choice
            .pointer("/message/refusal")
            .is_some_and(|r| !r.is_null())
    {
        return Err(super::blocked_message().into());
    }
    if choice
        .get("finish_reason")
        .is_some_and(|reason| reason != "stop")
    {
        return Err(tr!(
            "Model response interrupted",
            "Risposta del modello interrotta"
        )
        .into());
    }
    let text = choice
        .pointer("/message/content")
        .and_then(Value::as_str)
        .ok_or(tr!("Invalid chat content", "Contenuto chat non valido"))?;
    if text.len() > 32 * 1024 {
        return Err(tr!(
            "Model response too long",
            "Risposta del modello troppo lunga"
        )
        .into());
    }
    Ok(PlanResponse {
        text: text.trim().into(),
        model_used: format!("{vendor}:{model}"),
        coord_space: CoordSpace::Norm1000,
        latency_ms: t0.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatible_key_never_leaves_bound_endpoint() {
        let cfg = KestrelConfig {
            allow_cloud: true,
            planner_model: "openai:demo".into(),
            ..Default::default()
        };
        let sec = KestrelSecrets {
            openai_compat_api_key: "dummy".into(),
            ..Default::default()
        };
        assert_eq!(validate(&cfg, &sec, "openai").unwrap(), Some("dummy"));
        assert!(validate(&cfg, &sec, "openrouter").is_err());
        for v in ["ollama", "lmstudio", "vllm", "openai-compatible"] {
            assert_eq!(validate(&cfg, &sec, v).unwrap(), None);
        }
    }
}
