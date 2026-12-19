//! Kestrel user configuration, ACL-hardened secret storage, and GemRouter profile import.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use base64::{Engine, engine::general_purpose::STANDARD};
use kestrel_protocol::{tr, tr_format};
use kestrel_safety::fs_security::{reject_symlink, write_private_file};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KestrelConfig {
    /// Application messages and the default language for assistant replies.
    /// Dictation can independently use a different language hint.
    pub language: kestrel_protocol::Language,
    pub allow_cloud: bool,
    pub gemini_base_url: String,
    pub openai_compat_base_url: String,
    pub allowed_hosts: Vec<String>,

    /// Primary planner model (e.g. `gemini:gemini-3.5-flash-lite` or `ollama:qwen2.5vl:7b`).
    pub planner_model: String,
    pub planner_fallbacks: Vec<String>,

    /// High-reasoning planner option for complex tasks (`gemini:gemini-4-helium`).
    pub advanced_planner_model: String,
    pub advanced_fallbacks: Vec<String>,
    pub use_advanced_planner: bool,

    /// Visual coordinate grounder (`gemini-computer-use:gemini-3.5-flash-lite` -> `gemini-robotics-er-2-preview`).
    pub grounder_model: String,
    pub grounder_fallbacks: Vec<String>,

    /// Safety visual decision model (`gemini-decision:gemini-decision-2` -> `gemini-decision-1` or `local`).
    pub decider_model: String,
    pub decider_fallbacks: Vec<String>,

    /// Real-time audio+video Live model (`gemini-live:gemini-4-live`).
    pub live_model: String,
    pub live_fallbacks: Vec<String>,

    /// Standalone STT model for Push-to-Talk planner turns.
    pub stt_model: String,
    pub stt_fallbacks: Vec<String>,
    pub stt_language: String,
    /// Empty selects the current Windows default. An explicit choice must
    /// never silently fall back to another microphone.
    pub microphone_device: String,

    /// Capture, safety & UX knobs.
    pub max_edge: u32,
    pub jpeg_quality: u8,
    pub max_turns: usize,
    pub risk_threshold: f64,
    pub risk_fast_path: bool,
    pub speak_replies: bool,
    pub clear_clipboard_on_exit: bool,
    pub avatar_follow_cursor: bool,
    pub display_id: u32,

    /// Per-app instructions sent only when acting on that app.
    pub app_notes: BTreeMap<String, String>,
}

impl Default for KestrelConfig {
    fn default() -> Self {
        Self {
            language: kestrel_protocol::Language::English,
            allow_cloud: false,
            gemini_base_url: "https://generativelanguage.googleapis.com/v1beta".into(),
            openai_compat_base_url: "http://127.0.0.1:11434/v1".into(),
            allowed_hosts: Vec::new(),
            planner_model: "ollama:qwen2.5vl:7b".into(),
            planner_fallbacks: Vec::new(),
            advanced_planner_model: "gemini:gemini-4-helium".into(),
            advanced_fallbacks: vec![
                "gemini:gemini-4-hydrogen".into(),
                "gemini:gemini-3.8-flash".into(),
            ],
            use_advanced_planner: false,
            grounder_model: "gemini-computer-use:gemini-3.5-flash-lite".into(),
            grounder_fallbacks: vec!["gemini-computer-use:gemini-robotics-er-2-preview".into()],
            decider_model: "local".into(),
            decider_fallbacks: Vec::new(),
            live_model: "gemini-live:gemini-4-live".into(),
            live_fallbacks: vec![
                "gemini-live:gemini-3.8-live".into(),
                "gemini-live:gemini-2.5-flash-native-audio-latest".into(),
            ],
            stt_model: "off".into(),
            stt_fallbacks: Vec::new(),
            stt_language: "en".into(),
            microphone_device: String::new(),
            max_edge: 1920,
            jpeg_quality: 72,
            max_turns: 10,
            risk_threshold: 0.6,
            risk_fast_path: true,
            speak_replies: true,
            clear_clipboard_on_exit: false,
            avatar_follow_cursor: true,
            display_id: 1,
            app_notes: BTreeMap::new(),
        }
    }
}

impl KestrelConfig {
    pub fn planner(&self) -> &str {
        if self.use_advanced_planner {
            &self.advanced_planner_model
        } else {
            &self.planner_model
        }
    }

    /// The compatible key always belongs to one API root, including the port
    /// and path. Local shortcuts are deliberately unauthenticated.
    pub(crate) fn compatible_key_endpoint(&self) -> &str {
        let (vendor, _) = split_spec(self.planner());
        match vendor {
            "openai" | "openrouter" => crate::providers::openai_compat::base_url_for(self, vendor),
            _ => self.openai_compat_base_url.trim_end_matches('/'),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(512..=2048).contains(&self.max_edge)
            || !(1..=100).contains(&self.jpeg_quality)
            || !(1..=30).contains(&self.max_turns)
            || !(0.1..=1.0).contains(&self.risk_threshold)
            || self.display_id == 0
        {
            return Err(tr!(
                "Invalid capture dimensions, quality, display, step limit or risk threshold",
                "Dimensioni, qualità, schermo, numero di passi o soglia di rischio non validi"
            )
            .into());
        }
        for base in [&self.gemini_base_url, &self.openai_compat_base_url] {
            validate_base(base)?;
        }
        if self.allowed_hosts.len() > 64
            || self.allowed_hosts.iter().any(|h| {
                h.is_empty()
                    || h.len() > 253
                    || h.contains(['/', '\\', '@', '?', '#'])
                    || h.chars().any(|c| c.is_whitespace() || c.is_control())
                    || url::Host::parse(h).is_err()
            })
        {
            return Err(tr!(
                "Enter hostnames only, without a scheme, path or port",
                "Inserisci solo nomi host, senza protocollo, percorso o porta"
            )
            .into());
        }
        let planners = &[
            "gemini",
            "google",
            "gemini-computer-use",
            "ollama",
            "lmstudio",
            "vllm",
            "openai-compatible",
            "openai",
            "openrouter",
        ][..];
        for (role, primary, fallbacks, supported) in [
            (
                "planner",
                &self.planner_model,
                &self.planner_fallbacks,
                planners,
            ),
            (
                "advanced planner",
                &self.advanced_planner_model,
                &self.advanced_fallbacks,
                planners,
            ),
            (
                "grounder",
                &self.grounder_model,
                &self.grounder_fallbacks,
                &["gemini-computer-use", "gemini", "google"],
            ),
            (
                "decider",
                &self.decider_model,
                &self.decider_fallbacks,
                &["gemini-decision", "gemini"],
            ),
            (
                "Live",
                &self.live_model,
                &self.live_fallbacks,
                &["gemini-live"],
            ),
            (
                "STT",
                &self.stt_model,
                &self.stt_fallbacks,
                &["gemini", "google"],
            ),
        ] {
            if fallbacks.len() > 8 {
                return Err(tr_format!(
                    "You can specify up to 8 fallback models for {role}",
                    "Sono ammessi al massimo 8 modelli alternativi per {role}"
                ));
            }
            for spec in std::iter::once(primary).chain(fallbacks) {
                if (role == "decider" && matches!(spec.as_str(), "local" | "heuristic"))
                    || (role == "STT" && spec == "off")
                {
                    continue;
                }
                let (vendor, model) = split_spec(spec);
                if !supported.contains(&vendor)
                    || model.is_empty()
                    || spec.len() > 256
                    || model.chars().any(|c| c.is_whitespace() || c.is_control())
                    || ((vendor.starts_with("gemini") || vendor == "google")
                        && gemini_model(model).is_err())
                {
                    return Err(tr_format!(
                        "Invalid {role} model. Use provider:model.",
                        "Modello {role} non valido. Usa il formato provider:modello."
                    ));
                }
            }
        }
        if self.microphone_device.len() > 1024
            || self.microphone_device.chars().any(char::is_control)
        {
            return Err(tr!("Invalid microphone name", "Nome del microfono non valido").into());
        }
        if self.stt_language.len() > 32
            || !self
                .stt_language
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(tr!(
                "Invalid transcription language code",
                "Codice lingua STT non valido"
            )
            .into());
        }
        if self.app_notes.len() > 128
            || self
                .app_notes
                .iter()
                .any(|(app, note)| app.trim().is_empty() || app.len() > 256 || note.len() > 4096)
        {
            return Err(tr!(
                "Invalid notes. The limits are 128 apps and 4096 bytes per note.",
                "Note non valide. Sono ammesse 128 app e 4096 byte per nota."
            )
            .into());
        }
        Ok(())
    }
}

pub(crate) fn validate_base(base: &str) -> Result<(), String> {
    let url = url::Url::parse(base)
        .map_err(|_| tr!("Invalid API base URL", "URL base API non valido"))?;
    if base.len() > 2048
        || !(base.starts_with("http://") || base.starts_with("https://"))
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(tr!(
            "Enter an HTTP(S) base URL without parameters or fragments",
            "Inserisci un URL base HTTP(S) senza parametri o frammenti"
        )
        .into());
    }
    // A disabled provider can remain configured. The request boundary checks
    // cloud consent and the active host list again on every request.
    kestrel_safety::egress::check_egress_url(base, true, None)
}

pub(crate) fn gemini_model(name: &str) -> Result<&str, String> {
    let bare = name.strip_prefix("models/").unwrap_or(name);
    if bare.is_empty()
        || bare.len() > 256
        || !bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        || matches!(bare, "." | "..")
    {
        return Err(tr!("Invalid Gemini model", "Modello Gemini non valido").into());
    }
    Ok(bare)
}

/// Deliberately neither Debug nor Serialize. Never include these in IPC snapshots.
#[derive(Clone, Default)]
pub struct KestrelSecrets {
    pub gemini_api_key: String,
    pub openai_compat_api_key: String,
}

fn validated_key(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.len() > 4096 || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(tr!(
            "Invalid API key format",
            "Formato della chiave API non valido"
        )
        .into());
    }
    Ok(value.to_string())
}

impl KestrelSecrets {
    pub fn extra_for_redaction(&self) -> Vec<&str> {
        [
            self.gemini_api_key.as_str(),
            self.openai_compat_api_key.as_str(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect()
    }

    /// Null preserves the existing key. An explicit empty string removes it.
    pub fn updated(
        &self,
        old: &KestrelConfig,
        new: &KestrelConfig,
        gemini: Option<String>,
        compatible: Option<String>,
    ) -> Result<Self, String> {
        new.validate()?;
        let update = |old_key: &str, key: Option<String>, from: &str, to: &str, label: &str| {
            match key {
                Some(key) => validated_key(&key),
                None if !old_key.is_empty()
                    && from.trim_end_matches('/') != to.trim_end_matches('/') =>
                {
                    Err(tr_format!(
                        "The {label} endpoint changed. Re-enter the key or select the checkbox to remove it.",
                        "Indirizzo {label} cambiato. Reinserisci la chiave o seleziona la casella per eliminarla."
                    ))
                }
                None => Ok(old_key.to_string()),
            }
        };
        Ok(Self {
            gemini_api_key: update(
                &self.gemini_api_key,
                gemini,
                &old.gemini_base_url,
                &new.gemini_base_url,
                "Gemini",
            )?,
            openai_compat_api_key: update(
                &self.openai_compat_api_key,
                compatible,
                old.compatible_key_endpoint(),
                new.compatible_key_endpoint(),
                "OpenAI-compatible",
            )?,
        })
    }
}

fn user_config_root() -> PathBuf {
    dirs::home_dir().unwrap_or_default().join(".config")
}

pub fn config_dir() -> PathBuf {
    user_config_root().join("kestrel")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

pub fn runs_dir() -> PathBuf {
    config_dir().join("runs")
}

pub fn default_gemrouter_dir() -> PathBuf {
    user_config_root().join("freefall-gemrouter")
}

/// Suggested GemRouter model chain, configurable after import.
pub fn gemrouter_profile(base_url: &str) -> KestrelConfig {
    let host = url::Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    KestrelConfig {
        allow_cloud: true,
        gemini_base_url: base_url.trim_end_matches('/').to_string(),
        allowed_hosts: vec![host],
        planner_model: "gemini:gemini-3.5-flash-lite".into(),
        planner_fallbacks: vec!["gemini:gemini-3.1-flash-lite".into()],
        advanced_planner_model: "gemini:gemini-4-helium".into(),
        advanced_fallbacks: vec![
            "gemini:gemini-4-hydrogen".into(),
            "gemini:gemini-3.8-flash".into(),
            "gemini:gemini-3.5-flash-lite".into(),
        ],
        grounder_model: "gemini-computer-use:gemini-3.5-flash-lite".into(),
        grounder_fallbacks: vec!["gemini-computer-use:gemini-robotics-er-2-preview".into()],
        decider_model: "gemini-decision:gemini-decision-2".into(),
        decider_fallbacks: vec!["gemini-decision:gemini-decision-1".into()],
        live_model: "gemini-live:gemini-4-live".into(),
        live_fallbacks: vec![
            "gemini-live:gemini-3.8-live".into(),
            "gemini-live:gemini-2.5-flash-native-audio-latest".into(),
        ],
        stt_model: "gemini:gemini-3.5-flash-lite".into(),
        stt_fallbacks: vec!["gemini:gemini-3.1-flash-lite".into()],
        max_edge: 1920,
        risk_fast_path: true,
        ..KestrelConfig::default()
    }
}

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

fn check_local_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(tr!(
            "Choose an absolute local path",
            "Scegli un percorso locale assoluto"
        )
        .into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        {
            return Err(tr!(
                "Only local drive paths are supported",
                "Sono supportati solo i percorsi su unità locali"
            )
            .into());
        }
    }
    for parent in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        reject_symlink(parent)?;
    }
    Ok(())
}

fn read_local(path: &Path) -> Result<Option<String>, String> {
    use std::io::Read;
    check_local_path(path)?;
    let mut raw = String::new();
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(tr_format!(
                "Cannot open {}: {e}",
                "Impossibile aprire {}: {e}",
                path.display()
            ));
        }
    };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(tr!(
            "Settings must be a regular file",
            "Le impostazioni devono essere in un file normale"
        )
        .into());
    }
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_string(&mut raw)
        .map_err(|_| {
            tr!(
                "Cannot read UTF-8 settings",
                "Impossibile leggere le impostazioni in UTF-8"
            )
        })?;
    if raw.len() as u64 > MAX_CONFIG_BYTES {
        return Err(tr!(
            "Settings file too large",
            "File di impostazioni troppo grande"
        )
        .into());
    }
    Ok(Some(raw.trim_start_matches('\u{feff}').to_owned()))
}

/// This is the only route for importing a Freefall profile. Never auto-import
/// a profile or process environment key on app startup.
pub fn import_gemrouter_dir(dir: &Path) -> Result<(KestrelConfig, KestrelSecrets), String> {
    let path = dir.join(".env.gemrouter");
    let raw = read_local(&path)?.ok_or(tr!(
        ".env.gemrouter is missing from the selected folder",
        "File .env.gemrouter assente nella cartella selezionata"
    ))?;
    let mut values = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().strip_prefix("export ").unwrap_or(key.trim());
        if !matches!(key, "GEMINI_API_KEY" | "FREEFALL_GEMINI_BASE_URL") {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && (value.starts_with('"') && value.ends_with('"')
                || value.starts_with('\'') && value.ends_with('\''))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        if values.insert(key, value).is_some() {
            return Err(tr_format!(
                "Duplicate {key} in .env.gemrouter",
                "Chiave {key} duplicata in .env.gemrouter"
            ));
        }
    }
    let base = values
        .get("FREEFALL_GEMINI_BASE_URL")
        .filter(|s| s.starts_with("https://"))
        .ok_or(tr!(
            "Missing HTTPS endpoint for FREEFALL_GEMINI_BASE_URL",
            "Indirizzo HTTPS FREEFALL_GEMINI_BASE_URL mancante"
        ))?;
    validate_base(base)?;
    let key = validated_key(
        values
            .get("GEMINI_API_KEY")
            .ok_or(tr!("Missing GEMINI_API_KEY", "GEMINI_API_KEY mancante"))?,
    )?;
    if key.is_empty() {
        return Err(tr!("Missing GEMINI_API_KEY", "GEMINI_API_KEY mancante").into());
    }
    let cfg = gemrouter_profile(base);
    cfg.validate()?;
    Ok((
        cfg,
        KestrelSecrets {
            gemini_api_key: key,
            ..Default::default()
        },
    ))
}

#[derive(Serialize, Deserialize)]
struct StoredSettings {
    #[serde(flatten)]
    config: KestrelConfig,
    credentials: Option<Credentials>,
}

#[derive(Serialize, Deserialize)]
struct Credentials {
    version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protected: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct BoundKeys {
    gemini: (String, String),
    compatible: (String, String),
}

#[cfg(windows)]
fn user_protection(bytes: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| tr!("Settings too large", "Impostazioni troppo grandi"))?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input lives through this synchronous call. DPAPI allocates the
    // output on success and requires LocalFree. Never ask for machine scope.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(tr!(
                "Windows DPAPI could not process the keys for this account",
                "Windows DPAPI non ha potuto elaborare le chiavi per questo account"
            )
            .into());
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

fn encode_settings(cfg: &KestrelConfig, secrets: &KestrelSecrets) -> Result<String, String> {
    cfg.validate()?;
    let protected = if secrets.gemini_api_key.is_empty() && secrets.openai_compat_api_key.is_empty()
    {
        None
    } else {
        #[cfg(not(windows))]
        return Err(tr!(
            "Persisting API keys requires Windows DPAPI",
            "Per salvare le chiavi API serve Windows DPAPI"
        )
        .into());
        #[cfg(windows)]
        {
            let keys = BoundKeys {
                gemini: (
                    cfg.gemini_base_url.clone(),
                    validated_key(&secrets.gemini_api_key)?,
                ),
                compatible: (
                    cfg.compatible_key_endpoint().to_owned(),
                    validated_key(&secrets.openai_compat_api_key)?,
                ),
            };
            let data = serde_json::to_vec(&keys)
                .map_err(|_| tr!("Cannot encode keys", "Impossibile codificare le chiavi"))?;
            Some(STANDARD.encode(user_protection(&data, true)?))
        }
    };
    let stored = StoredSettings {
        config: cfg.clone(),
        credentials: Some(Credentials {
            version: 1,
            protected,
        }),
    };
    let text = toml::to_string_pretty(&stored).map_err(|_| {
        tr!(
            "Cannot serialize settings",
            "Impossibile serializzare le impostazioni"
        )
    })?;
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(tr!("Settings too large", "Impostazioni troppo grandi").into());
    }
    Ok(text)
}

fn decode_settings(raw: &str) -> Result<(KestrelConfig, KestrelSecrets), String> {
    let StoredSettings {
        mut config,
        credentials,
    } = toml::from_str(raw).map_err(|_| {
        tr!(
            "Invalid config.toml. Check your Kestrel settings.",
            "File config.toml non valido. Verifica le impostazioni di Kestrel."
        )
    })?;
    config.validate()?;
    let mut secrets = KestrelSecrets::default();
    let Some(credentials) = credentials else {
        // Older versions silently activated cloud if they found a key on disk.
        // Require an explicit setting change before the first cloud request.
        config.allow_cloud = false;
        // Clipboard clearing was also enabled by default in old installs.
        config.clear_clipboard_on_exit = false;
        return Ok((config, secrets));
    };
    if credentials.version != 1 {
        return Err(tr!(
            "Unknown credentials format",
            "Formato delle credenziali sconosciuto"
        )
        .into());
    }
    if let Some(value) = credentials.protected {
        #[cfg(not(windows))]
        {
            let _ = value;
            return Err(tr!(
                "These settings require Windows DPAPI",
                "Queste impostazioni richiedono Windows DPAPI"
            )
            .into());
        }
        #[cfg(windows)]
        {
            let bytes = STANDARD.decode(value).map_err(|_| {
                tr!(
                    "Invalid protected credential data",
                    "Credenziali protette non valide"
                )
            })?;
            let keys: BoundKeys = serde_json::from_slice(&user_protection(&bytes, false)?)
                .map_err(|_| tr!("Invalid credential data", "Credenziali non valide"))?;
            // Editing config.toml outside the app must never retarget a key.
            if keys.gemini.0 == config.gemini_base_url {
                secrets.gemini_api_key = validated_key(&keys.gemini.1)?;
            }
            if keys.compatible.0 == config.compatible_key_endpoint() {
                secrets.openai_compat_api_key = validated_key(&keys.compatible.1)?;
            }
        }
    }
    Ok((config, secrets))
}

pub fn load_or_init() -> Result<(KestrelConfig, KestrelSecrets), String> {
    match read_local(&config_path())? {
        Some(text) => decode_settings(&text),
        None => Ok((KestrelConfig::default(), KestrelSecrets::default())),
    }
}

/// One atomic write prevents torn endpoint/key pairs after a crash.
pub fn save_settings(cfg: &KestrelConfig, secrets: &KestrelSecrets) -> Result<(), String> {
    let path = config_path();
    check_local_path(&path)?;
    write_private_file(&path, encode_settings(cfg, secrets)?.as_bytes())
}

pub fn split_spec(spec: &str) -> (&str, &str) {
    match spec.split_once(':') {
        Some((v, m)) => (v.trim(), m.trim()),
        None => (spec.trim(), ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_local_only_and_gemrouter_profile_sets_all_fallbacks() {
        let def = KestrelConfig::default();
        assert!(!def.allow_cloud);
        assert_eq!(def.decider_model, "local");
        assert_eq!(def.stt_model, "off");

        let gr = gemrouter_profile("https://gateway.example.test/v1beta");
        assert!(gr.allow_cloud);
        assert_eq!(gr.allowed_hosts, vec!["gateway.example.test"]);
        assert_eq!(gr.planner_model, "gemini:gemini-3.5-flash-lite");
        assert_eq!(
            gr.grounder_model,
            "gemini-computer-use:gemini-3.5-flash-lite"
        );
        assert_eq!(
            gr.grounder_fallbacks,
            vec!["gemini-computer-use:gemini-robotics-er-2-preview"]
        );
        assert_eq!(gr.decider_model, "gemini-decision:gemini-decision-2");
        assert_eq!(gr.live_model, "gemini-live:gemini-4-live");
    }

    #[test]
    fn ui_language_defaults_to_english_and_is_independent_of_dictation() {
        use kestrel_protocol::Language;
        let (mut cfg, keys) = decode_settings("stt_language = 'it'").unwrap();
        assert_eq!(cfg.language, Language::English);
        assert_eq!(cfg.stt_language, "it");
        cfg.language = Language::Italian;
        cfg.stt_language = "en".into();
        let saved = encode_settings(&cfg, &keys).unwrap();
        let (restored, _) = decode_settings(&saved).unwrap();
        assert_eq!(restored.language, Language::Italian);
        assert_eq!(restored.stt_language, "en");
        assert_eq!(KestrelConfig::default().stt_language, "en");
    }

    #[test]
    fn legacy_profile_stays_local_until_consent_is_saved() {
        let mut cfg = gemrouter_profile("https://example.test/v1beta");
        cfg.app_notes
            .insert("abc.exe".into(), "L'utente preferisce l'italiano".into());
        cfg.clear_clipboard_on_exit = true;
        let legacy = toml::to_string(&cfg).unwrap();
        let (initial, keys) = decode_settings(&legacy).unwrap();
        assert!(!initial.allow_cloud);
        assert!(!initial.clear_clipboard_on_exit);
        assert!(keys.gemini_api_key.is_empty());
        let (saved, _) = decode_settings(&encode_settings(&cfg, &keys).unwrap()).unwrap();
        assert!(saved.allow_cloud);
        assert!(saved.clear_clipboard_on_exit);
        assert_eq!(saved.app_notes, cfg.app_notes);
        assert!(decode_settings("max_turns = 0").is_err());
    }

    #[test]
    fn validation_covers_model_urls_endpoints_and_limits() {
        let mut cfg = KestrelConfig::default();
        cfg.validate().unwrap();
        for url in [
            "https://example.test/v1beta?key=sample",
            "http://example.test",
            "https://user@example.test/v1",
            "file:///tmp/api",
        ] {
            cfg.gemini_base_url = url.into();
            assert!(cfg.validate().is_err());
        }
        cfg = KestrelConfig::default();
        cfg.stt_model = "gemini:../model?key=test".into();
        assert!(cfg.validate().is_err());
        cfg.stt_model = "gemini:models/gemini-3.5-flash-lite".into();
        cfg.validate().unwrap();
        cfg.risk_threshold = f64::NAN;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn microphone_choice_round_trips_and_legacy_profiles_use_windows_default() {
        let mut cfg = KestrelConfig::default();
        let secrets = KestrelSecrets::default();
        assert!(decode_settings("").unwrap().0.microphone_device.is_empty());
        cfg.microphone_device = "Cuffia con microfono (Pro USB)".into();
        let saved = encode_settings(&cfg, &secrets).unwrap();
        assert_eq!(
            decode_settings(&saved).unwrap().0.microphone_device,
            cfg.microphone_device
        );
        cfg.microphone_device.push('\n');
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn changing_api_root_requires_explicit_key_decision() {
        let old = KestrelConfig::default();
        let new = KestrelConfig {
            planner_model: "openai:demo".into(),
            ..old.clone()
        };
        let secret = KestrelSecrets {
            openai_compat_api_key: "test-only".into(),
            ..Default::default()
        };
        assert!(secret.updated(&old, &new, None, None).is_err());
        assert!(
            secret
                .updated(&old, &new, None, Some(String::new()))
                .unwrap()
                .openai_compat_api_key
                .is_empty()
        );
        assert!(
            secret
                .updated(&old, &new, Some("line\nnext".into()), Some("new".into()))
                .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn protected_settings_are_atomic_and_endpoint_bound() {
        let cfg = gemrouter_profile("https://example.test/v1beta");
        let secrets = KestrelSecrets {
            gemini_api_key: "synthetic-test-key".into(),
            ..Default::default()
        };
        let dir = std::env::temp_dir().join(format!("kestrel-storage-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        write_private_file(&path, b"old").unwrap();
        write_private_file(&path, encode_settings(&cfg, &secrets).unwrap().as_bytes()).unwrap();
        let stored = read_local(&path).unwrap().unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
        assert!(!stored.contains("synthetic-test-key"));
        assert_eq!(
            decode_settings(&stored).unwrap().1.gemini_api_key,
            "synthetic-test-key"
        );
        let changed = stored.replace("example.test", "new.example.test");
        assert!(
            decode_settings(&changed)
                .unwrap()
                .1
                .gemini_api_key
                .is_empty()
        );
    }
}
