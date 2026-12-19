//! Outbound URL, SSRF, local-only egress, and safe link/open-target validation.

use kestrel_protocol::{tr, tr_format};
use std::net::IpAddr;

use url::Url;

pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if matches!(h.as_str(), "localhost" | "localhost.") {
        return true;
    }
    let clean = h.trim_start_matches('[').trim_end_matches(']');
    match clean.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_loopback(),
        Ok(IpAddr::V6(v6)) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
        Err(_) => false,
    }
}

/// Validate an outbound model/API endpoint against SSRF, cleartext, credentials,
/// local-only policy, and optional host allowlist.
pub fn check_egress_url(
    raw: &str,
    allow_cloud: bool,
    allow_hosts: Option<&[String]>,
) -> Result<(), String> {
    if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(tr!("Invalid service URL", "URL del servizio non valido").into());
    }
    let url =
        Url::parse(raw).map_err(|_| tr!("Invalid outbound URL", "URL in uscita non valido"))?;
    let scheme = url.scheme();
    if !matches!(scheme, "http" | "https" | "ws" | "wss") {
        return Err(tr_format!(
            "URL scheme {scheme:?} is blocked",
            "Lo schema URL {scheme:?} è bloccato"
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(tr!(
            "Keep credentials out of the service URL",
            "Non inserire credenziali nell’URL del servizio"
        )
        .into());
    }
    let host = url.host_str().ok_or(tr!(
        "The outbound URL has no host",
        "Manca l’host nell’URL in uscita"
    ))?;
    let loop_host = is_loopback_host(host);
    if !loop_host && matches!(scheme, "http" | "ws") {
        return Err(tr_format!(
            "Use HTTPS for the remote host {host:?}",
            "Usa HTTPS per l’host remoto {host:?}"
        ));
    }
    let clean = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = clean.parse::<IpAddr>() {
        let ip = ip.to_canonical();
        let bad = match ip {
            IpAddr::V4(v4) => {
                v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast()
            }
            IpAddr::V6(v6) => {
                v6.is_unspecified() || v6.is_multicast() || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
        if bad {
            return Err(tr_format!(
                "Connection to {ip} blocked (link-local, unspecified, broadcast or multicast address)",
                "Connessione a {ip} bloccata (indirizzo link-local, non specificato, broadcast o multicast)"
            ));
        }
    }
    if !loop_host && !allow_cloud {
        return Err(tr_format!(
            "Cloud access is disabled. To use {host:?}, enable cloud access in settings.",
            "Cloud disattivato. Per usare {host:?} abilita il cloud nelle impostazioni."
        ));
    }
    if !loop_host
        && let Some(allowed) = allow_hosts
        && !allowed.is_empty()
    {
        let hl = host.trim_end_matches('.').to_ascii_lowercase();
        if !allowed.iter().any(|a| a.trim().to_ascii_lowercase() == hl) {
            return Err(tr_format!(
                "The host {host:?} is missing from the list of allowed hosts",
                "Host {host:?} assente dall’elenco degli host consentiti"
            ));
        }
    }
    Ok(())
}

/// Only built-in Windows apps resolved from the system directory qualify.
pub fn system_app(target: &str) -> Option<&'static str> {
    match target.trim().to_ascii_lowercase().as_str() {
        "notepad" | "notepad.exe" | "blocco note" => Some("notepad.exe"),
        "calc" | "calc.exe" | "calculator" | "calcolatrice" => Some("calc.exe"),
        "mspaint" | "mspaint.exe" | "paint" => Some("mspaint.exe"),
        "explorer" | "explorer.exe" | "file explorer" | "esplora file" => Some("explorer.exe"),
        _ => None,
    }
}

/// Validate a target passed to `open <target>`: allows only safe `http(s)` URLs
/// (blocking link-local/metadata/unspecified IPs) or simple local app names
/// without UNC paths, traversal, or control characters.
pub fn check_open_target(target: &str) -> Result<(), String> {
    let t = target.trim();
    if t.is_empty() || t.len() > 2048 {
        return Err(tr!(
            "The target for open is empty or too long",
            "La destinazione di open è vuota o troppo lunga"
        )
        .into());
    }
    if t.chars().any(|c| c.is_control()) {
        return Err(tr!(
            "The target for open contains control characters",
            "La destinazione di open contiene caratteri di controllo"
        )
        .into());
    }
    if t.starts_with(r"\\") || t.starts_with("//") {
        return Err(tr!(
            "The open command blocks UNC network paths",
            "Il comando open blocca i percorsi di rete UNC"
        )
        .into());
    }
    if t.contains("..") {
        return Err(tr!(
            "The open command blocks paths containing two consecutive dots",
            "Il comando open blocca i percorsi con due punti consecutivi"
        )
        .into());
    }
    if t.contains("://") || t.contains(':') {
        let url = Url::parse(t)
            .map_err(|e| tr_format!("Invalid URL in open ({e})", "URL non valido in open ({e})"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(tr_format!(
                "The open command blocks the {:?} scheme. Use HTTP or HTTPS.",
                "Il comando open blocca lo schema {:?}. Usa HTTP o HTTPS.",
                url.scheme()
            ));
        }
        check_egress_url(t, true, None)?;
        return Ok(());
    }
    // Plain application name (e.g. "notepad", "calc", "Firefox")
    if !t
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
    {
        return Err(tr_format!(
            "The open command blocked the unsafe app name {t:?}",
            "Il comando open ha bloccato il nome di app non sicuro {t:?}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_ssrf_unc_and_cloud_when_local_only() {
        assert!(check_egress_url("http://127.0.0.1:11434/v1", false, None).is_ok());
        assert!(check_egress_url("http://[::ffff:127.0.0.1]:8000/v1", false, None).is_ok());
        assert!(check_egress_url("https://gateway.example.test/v1beta", false, None).is_err());
        assert!(check_egress_url("https://gateway.example.test/v1beta", true, None).is_ok());
        assert!(check_egress_url("http://169.254.169.254/latest/meta-data/", true, None).is_err());
        assert!(check_egress_url("https://user:pass@example.com/v1", true, None).is_err());

        assert!(check_open_target(r"\\attacker\share\evil.exe").is_err());
        assert!(check_open_target("../secret.bat").is_err());
        assert!(check_open_target("ms-msdt:/id").is_err());
        assert!(check_open_target("http://169.254.169.254/").is_err());
        assert!(check_open_target("notepad").is_ok());
        assert!(check_open_target("https://example.com").is_ok());
    }
}
