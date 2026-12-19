//! Strict per-attempt model selection. Each explicitly configured fallback
//! gets a fresh ID. Legacy Gemini servers need not return routing metadata.
use kestrel_protocol::{tr, tr_format};
use std::future::Future;

use reqwest::{
    StatusCode,
    header::{HeaderMap, HeaderValue},
};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

use super::{BLOCKED, transport};
use crate::planner::BrainEvent;

tokio::task_local! {
    static EVENTS: UnboundedSender<BrainEvent>;
    static VISION: ();
}

/// Keep diagnostics scoped to a single operation, including its retries.
pub async fn scope<F: Future>(tx: UnboundedSender<BrainEvent>, future: F) -> F::Output {
    EVENTS.scope(tx, future).await
}

/// The synthetic visual check uses the planner's protocol without taking actions.
pub async fn vision<F: Future>(future: F) -> F::Output {
    VISION.scope((), future).await
}

pub(super) fn planner_task() -> &'static str {
    VISION.try_with(|_| "vision").unwrap_or("desktop-action")
}

const MISMATCH: [&str; 2] = [
    "Response rejected. The gateway changed the model or returned inconsistent routing information.",
    "Risposta rifiutata. Il gateway ha cambiato modello o restituito dati di instradamento incoerenti.",
];

/// Never turn an explicit refusal into a retry on another model.
pub(crate) fn terminal(error: &str) -> bool {
    // The UI can switch languages while an in-flight response is being processed.
    BLOCKED.contains(&error)
        || MISMATCH.contains(&error)
        || error.starts_with("HTTP 401.")
        || error.starts_with("HTTP 403.")
}

#[test]
fn terminal_errors_remain_terminal_across_language_changes() {
    for error in BLOCKED.into_iter().chain(MISMATCH) {
        assert!(terminal(error));
    }
    for hint in ["Check the API key.", "Verifica la chiave API."] {
        for status in [401, 403] {
            assert!(terminal(&format!("HTTP {status}. {hint}")));
        }
        assert!(!terminal(&format!("HTTP 503. {hint}")));
    }
}

/// Gemini can deliver safety and authentication failures in an SSE or
/// JSON envelope, even after a successful HTTP response.
pub(crate) fn check_refusal(data: &Value) -> Result<(), String> {
    if data.pointer("/promptFeedback/blockReason").is_some()
        || data.pointer("/prompt_feedback/block_reason").is_some()
        || data
            .pointer("/candidates/0/finishReason")
            .or_else(|| data.pointer("/candidates/0/finish_reason"))
            .and_then(Value::as_str)
            .is_some_and(|s| {
                matches!(
                    s,
                    "SAFETY"
                        | "RECITATION"
                        | "BLOCKLIST"
                        | "PROHIBITED_CONTENT"
                        | "SPII"
                        | "IMAGE_SAFETY"
                        | "IMAGE_PROHIBITED_CONTENT"
                )
            })
    {
        return Err(super::blocked_message().into());
    }
    let status = data.pointer("/error/status").and_then(Value::as_str);
    let code = data.pointer("/error/code").and_then(Value::as_u64);
    match (status, code) {
        (Some("UNAUTHENTICATED"), _) | (_, Some(401)) => {
            Err(transport::http_error(StatusCode::UNAUTHORIZED))
        }
        (Some("PERMISSION_DENIED"), _) | (_, Some(403)) => {
            Err(transport::http_error(StatusCode::FORBIDDEN))
        }
        _ => Ok(()),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Route<'a> {
    task: &'static str,
    model: &'a str,
    id: Uuid,
}

impl<'a> Route<'a> {
    /// The caller supplies the validated Gemini model name, never the URL.
    pub(crate) fn new(task: &'static str, model: &'a str) -> Self {
        Self {
            task,
            model,
            id: Uuid::new_v4(),
        }
    }

    pub(crate) fn headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-gemrouter-task", HeaderValue::from_static(self.task));
        headers.insert("x-gemrouter-strict-model", HeaderValue::from_static("true"));
        headers.insert(
            "x-gemrouter-allow-model-fallback",
            HeaderValue::from_static("false"),
        );
        headers.insert(
            "x-gemrouter-request-id",
            HeaderValue::from_str(&self.id.to_string()).expect("ASCII UUID"),
        );
        headers
    }

    fn log(&self, status: &str, outcome: &str) {
        // Never echo arbitrary values from response headers, errors or payloads.
        let _ = EVENTS.try_with(|tx| {
            let _ = tx.send(BrainEvent::Log(format!(
                "{} · {} · {} · {} · {}",
                self.task, self.model, status, outcome, self.id
            )));
        });
    }

    pub(crate) fn unreachable(&self) {
        self.log(
            tr!("no response", "nessuna risposta"),
            tr!("model not reported", "modello non dichiarato"),
        );
    }

    fn mismatch(&self, source: &str, observed: Option<&str>) -> String {
        // Only report known public model IDs. A gateway may echo arbitrary
        // private values or error messages instead of a model identifier.
        let version = observed
            .and_then(|s| crate::config::gemini_model(s).ok())
            .filter(|s| {
                matches!(
                    *s,
                    "gemini-3.5-flash-lite"
                        | "gemini-3.1-flash-lite"
                        | "gemini-3.8-flash"
                        | "gemini-4-helium"
                        | "gemini-4-hydrogen"
                        | "gemini-robotics-er-2-preview"
                        | "gemini-decision-2"
                        | "gemini-decision-1"
                        | "gemini-4-live"
                        | "gemini-3.8-live"
                        | "gemini-2.5-flash-native-audio-latest"
                )
            })
            .unwrap_or(tr!("inconsistent metadata", "dato incoerente"));
        self.log(
            source,
            &tr_format!("rejected · {version}", "rifiutato · {version}"),
        );
        tr!(MISMATCH[0], MISMATCH[1]).into()
    }

    // Check every SSE event including trailing usage metadata, as well as
    // non-streaming Gemini JSON. A 200 OK is not a model identity guarantee.
    pub(crate) fn verify_payload(&self, value: &Value) -> Result<(), String> {
        for key in ["modelVersion", "model_version"] {
            if let Some(version) = value.get(key)
                && version
                    .as_str()
                    .and_then(|s| crate::config::gemini_model(s).ok())
                    != Some(self.model)
            {
                return Err(self.mismatch(key, version.as_str()));
            }
        }
        Ok(())
    }

    /// Inspect all occurrences before reading any output, including on an
    /// HTTP error or a WebSocket upgrade. Reject contradictory duplicates.
    pub(crate) fn verify(&self, status: StatusCode, headers: &HeaderMap) -> Result<(), String> {
        const BACKEND: &str = "x-gemrouter-backend-model";
        const RESOLVED: &str = "x-gemrouter-resolved-model";
        const REQUESTED: &str = "x-gemrouter-requested-model";
        let http = format!("HTTP {}", status.as_u16());
        for key in [BACKEND, RESOLVED, REQUESTED] {
            for value in headers.get_all(key).iter() {
                let id = value.to_str().ok();
                if id.and_then(|s| crate::config::gemini_model(s).ok()) != Some(self.model) {
                    return Err(self.mismatch(&format!("{http} · {key}"), id));
                }
            }
        }
        let strict = headers
            .get_all("x-gemrouter-fallback-used")
            .iter()
            .all(|v| v.as_bytes().eq_ignore_ascii_case(b"false"));
        if !strict {
            self.log(
                &http,
                tr!(
                    "rejected · model or fallback mismatch",
                    "rifiutato · modello o fallback discordante"
                ),
            );
            return Err(tr!(MISMATCH[0], MISMATCH[1]).into());
        }
        let resolved = if headers.contains_key(RESOLVED) || headers.contains_key(BACKEND) {
            tr!("model confirmed by server", "modello confermato dal server")
        } else {
            tr!("model not reported", "modello non dichiarato")
        };
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            self.log(
                &http,
                &tr_format!(
                    "{resolved} · access denied",
                    "{resolved} · accesso rifiutato"
                ),
            );
            return Err(transport::http_error(status));
        }
        self.log(&http, resolved);
        Ok(())
    }
}
