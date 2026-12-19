//! One egress policy and bounded responses for every HTTP adapter.
use std::sync::OnceLock;
use std::time::Duration;

use kestrel_safety::egress::check_egress_url;
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde_json::Value;

use super::routing::{self, Route};
use crate::config::{KestrelConfig, validate_base};

pub(super) fn validate(cfg: &KestrelConfig, base: &str) -> Result<(), String> {
    validate_base(base)?;
    check_egress_url(base, cfg.allow_cloud, Some(&cfg.allowed_hosts))
}

pub(super) fn request(
    cfg: &KestrelConfig,
    base: &str,
    endpoint: &str,
    method: Method,
    seconds: u64,
) -> Result<RequestBuilder, String> {
    validate(cfg, base)?;
    let url = format!("{}/{}", base.trim_end_matches('/'), endpoint);
    check_egress_url(&url, cfg.allow_cloud, Some(&cfg.allowed_hosts))?;
    static CLIENT: OnceLock<Result<Client, String>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            let local = [
                std::net::SocketAddr::from(([127, 0, 0, 1], 0)),
                std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0)),
            ];
            Client::builder()
                .no_proxy()
                .resolve_to_addrs("localhost", &local)
                .resolve_to_addrs("localhost.", &local)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(8))
                .user_agent(concat!("Kestrel/", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|_| "Impossibile inizializzare il client HTTP".into())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    Ok(client
        .request(method, url)
        .timeout(Duration::from_secs(seconds)))
}

fn request_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "Tempo di risposta del modello scaduto"
    } else if error.is_connect() {
        "Connessione non riuscita. Verifica che il server sia avviato e l'indirizzo sia corretto."
    } else {
        "Errore durante la richiesta al modello"
    }
    .into()
}

pub(super) fn http_error(status: StatusCode) -> String {
    let hint = match status.as_u16() {
        301..=399 => "redirect rifiutato, usa l'indirizzo definitivo",
        400 | 422 => "verifica i parametri e il supporto immagini del modello",
        401 | 403 => "verifica la chiave e le autorizzazioni",
        404 => "verifica l'indirizzo API e il nome del modello",
        429 => "limite di richieste raggiunto",
        _ => "richiesta rifiutata dal servizio",
    };
    format!("HTTP {}. {hint}", status.as_u16())
}

async fn bounded(mut response: Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        if data.len() + chunk.len() > limit {
            return Err("Risposta del modello troppo grande".into());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

/// Error bodies and URLs can contain credentials, screenshots and prompts.
async fn receive(request: RequestBuilder, route: Option<Route<'_>>) -> Result<Vec<u8>, String> {
    let request = match &route {
        Some(r) => request.headers(r.headers()),
        None => request,
    };
    let response = request.send().await.map_err(|error| {
        if let Some(r) = &route {
            r.unreachable();
        }
        request_error(error)
    })?;
    let status = response.status();
    if let Some(r) = &route {
        r.verify(status, response.headers())?;
    }
    if !status.is_success() {
        // A 400 may trigger a retry without thinkingConfig. Never do that
        // when a Gemini error envelope actually contains a safety refusal.
        if route.is_some()
            && status.is_client_error()
            && let Ok(body) = bounded(response, 64 * 1024).await
            && let Ok(value) = serde_json::from_slice(&body)
        {
            routing::check_refusal(&value)?;
        }
        return Err(http_error(status));
    }
    bounded(response, 2 * 1024 * 1024).await
}

pub(super) async fn routed(request: RequestBuilder, route: Route<'_>) -> Result<Vec<u8>, String> {
    receive(request, Some(route)).await
}

fn decode_json(bytes: &[u8]) -> Result<Value, String> {
    let data: Value = serde_json::from_slice(bytes).map_err(|_| "Risposta JSON non valida")?;
    routing::check_refusal(&data)?;
    if data.get("error").is_some_and(|e| !e.is_null()) {
        return Err("Il modello ha restituito un errore".into());
    }
    Ok(data)
}

pub(crate) async fn json(request: RequestBuilder) -> Result<Value, String> {
    decode_json(&receive(request, None).await?)
}

pub(crate) async fn routed_json(
    request: RequestBuilder,
    route: Route<'_>,
) -> Result<Value, String> {
    let data = decode_json(&routed(request, route).await?)?;
    route.verify_payload(&data)?;
    Ok(data)
}

pub(super) fn model_list(items: Option<&Value>, field: &str) -> Result<Vec<String>, String> {
    let items = items
        .and_then(Value::as_array)
        .ok_or("Catalogo modelli non valido")?;
    let mut names: Vec<_> = items
        .iter()
        .filter_map(|m| m.get(field)?.as_str())
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(|c| c.is_control()))
        .map(|s| {
            if field == "name" {
                s.strip_prefix("models/").unwrap_or(s)
            } else {
                s
            }
        })
        .map(str::to_owned)
        .collect();
    if names.is_empty() {
        return Err("Server raggiungibile, ma nessun modello disponibile. Installa o carica un modello con supporto immagini.".into());
    }
    names.sort();
    names.dedup();
    Ok(names)
}
