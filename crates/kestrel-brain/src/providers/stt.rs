//! Standalone Speech-to-Text for Push-to-Talk planner turns:
//! - `gemini:gemini-3.5-flash-lite` -> `gemini-3.1-flash-lite` via `generateContent` inline WAV.

use super::{gemini, routing, transport};
use base64::Engine;
use kestrel_platform::pcm16_to_wav;
use kestrel_protocol::{tr, tr_format};
use serde_json::json;

use crate::config::{KestrelConfig, KestrelSecrets, split_spec};

pub fn validate(cfg: &KestrelConfig, secrets: &KestrelSecrets) -> Result<(), String> {
    cfg.validate()?;
    if cfg.stt_model == "off" {
        return Err(tr!(
            "Dictation is off. Choose a Gemini speech-to-text model in settings.",
            "Dettatura disattivata. Configura un modello STT Gemini nelle impostazioni."
        )
        .into());
    }
    gemini::validate(cfg, secrets)
}

pub async fn transcribe_pcm16(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    samples_16k: &[i16],
) -> Result<String, String> {
    validate(cfg, secrets)?;
    if !(1600..=960_000).contains(&samples_16k.len()) {
        return Err(tr!(
            "Record between 0.1 and 60 seconds of audio",
            "Registra da 0,1 a 60 secondi di audio"
        )
        .into());
    }
    let wav = pcm16_to_wav(samples_16k, 16_000);
    let mut chain = vec![cfg.stt_model.clone()];
    chain.extend(cfg.stt_fallbacks.iter().cloned());

    let mut errors = Vec::new();
    for spec in chain {
        let (vendor, model) = split_spec(&spec);
        if matches!(vendor, "off" | "") {
            return Err(tr!(
                "Dictation is off in settings",
                "Dettatura disattivata nelle impostazioni"
            )
            .into());
        }
        if matches!(vendor, "gemini" | "google") {
            let clean = if model.is_empty() {
                "gemini-3.5-flash-lite"
            } else {
                model
            };
            match transcribe_gemini(cfg, secrets, clean, &wav).await {
                Ok(text) if !text.trim().is_empty() => return Ok(text.trim().to_string()),
                Ok(_) => return Err(tr!("No speech detected", "Nessuna voce rilevata").into()),
                Err(e) if routing::terminal(&e) => return Err(e),
                Err(e) => errors.push(format!("{spec} · {e}")),
            }
        }
    }
    Err(tr_format!(
        "Transcription failed. {}",
        "Trascrizione non riuscita. {}",
        errors.join(" | ")
    ))
}

async fn transcribe_gemini(
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    model: &str,
    wav: &[u8],
) -> Result<String, String> {
    let model = crate::config::gemini_model(model)?;
    let endpoint = format!("models/{model}:generateContent");
    let request = gemini::request(cfg, secrets, &endpoint, reqwest::Method::POST, 30)?;
    let lang_hint = if cfg.stt_language.trim().is_empty() {
        String::new()
    } else {
        format!(
            " The speaker is likely using language '{}'.",
            cfg.stt_language.trim()
        )
    };
    let prompt = format!(
        "Transcribe the spoken audio verbatim with no extra commentary or markdown.{lang_hint} \
         If there is only silence or noise, reply with an empty string."
    );
    let payload = json!({
        "contents": [{
            "role": "user",
            "parts": [
                {
                    "inline_data": {
                        "mime_type": "audio/wav",
                        "data": base64::engine::general_purpose::STANDARD.encode(wav),
                    }
                },
                { "text": prompt }
            ]
        }],
        "generationConfig": { "temperature": 0.0, "maxOutputTokens": 512 }
    });

    let body = transport::routed_json(
        request.json(&payload),
        routing::Route::new("transcription", model),
    )
    .await?;
    gemini::completed_text(&body)
}
