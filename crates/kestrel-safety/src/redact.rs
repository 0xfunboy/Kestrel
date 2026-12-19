//! Secret redaction for logs, errors, and JSONL telemetry.

use std::sync::OnceLock;

use regex::Regex;

pub const MARK: &str = "[redacted]";

fn patterns() -> &'static [(Regex, &'static str)] {
    static PATS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATS.get_or_init(|| {
        vec![
            (Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=\-]{6,}").unwrap(), "$1 [redacted]"),
            (
                Regex::new(r#"(?i)((?:x-goog-api-key|x-api-key|api[_-]?key|access[_-]?token|authorization)"?\s*[:=]\s*"?)(?:Bearer\s+|Basic\s+)?[^\s"',;&}]{6,}"#).unwrap(),
                "$1[redacted]",
            ),
            (
                Regex::new(r#"(?i)([?&;](?:key|api[_-]?key|apikey|access[_-]?token|token|secret|sig|signature)=)[^&\s"'<>]+"#).unwrap(),
                "$1[redacted]",
            ),
            (Regex::new(r"\bsk-[A-Za-z0-9_\-]{8,}").unwrap(), MARK),
            (Regex::new(r"\bAIza[0-9A-Za-z_\-]{30,}").unwrap(), MARK),
            (Regex::new(r"\bfreefall_[A-Za-z0-9_\-]{12,}").unwrap(), MARK),
            (Regex::new(r"\bkestrel_[A-Za-z0-9_\-]{12,}").unwrap(), MARK),
            (Regex::new(r"\bvck_[A-Za-z0-9_\-]{16,}").unwrap(), MARK),
            (Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}").unwrap(), MARK),
        ]
    })
}

/// Scrub known token formats and any explicit runtime secrets from `input`.
pub fn redact(input: &str, extra_secrets: &[&str]) -> String {
    let mut out = input.to_string();
    for secret in extra_secrets {
        if !secret.is_empty() {
            out = out.replace(secret, MARK);
        }
    }
    for (key, value) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if (name.ends_with("_TOKEN") || name.ends_with("_SECRET") || name.ends_with("_KEY"))
            && let Some(value) = value.to_str().filter(|v| v.len() >= 8)
        {
            out = out.replace(value, MARK);
        }
    }
    for (re, rep) in patterns() {
        out = re.replace_all(&out, *rep).into_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_gemrouter_and_google_keys() {
        let s =
            "x-goog-api-key: freefall_0123456789abcdef and AIzaSyDummyKeyValue1234567890abcdefg";
        let r = redact(s, &["custom-secret-value-999"]);
        assert!(!r.contains("freefall_0123456789abcdef"));
        assert!(!r.contains("AIzaSy"));
        assert!(r.contains(MARK));
    }
}
