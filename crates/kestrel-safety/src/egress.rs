//! Outbound URL, SSRF, local-only egress, and safe link/open-target validation.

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
        return Err("URL del servizio non valido".into());
    }
    let url = Url::parse(raw).map_err(|_| "invalid outbound URL")?;
    let scheme = url.scheme();
    if !matches!(scheme, "http" | "https" | "ws" | "wss") {
        return Err(format!("refused URL scheme {scheme:?}"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Non inserire credenziali nell’URL del servizio".into());
    }
    let host = url.host_str().ok_or("outbound URL missing host")?;
    let loop_host = is_loopback_host(host);
    if !loop_host && matches!(scheme, "http" | "ws") {
        return Err(format!("Usa HTTPS per l’host remoto {host:?}"));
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
            return Err(format!(
                "refused outbound IP {ip} (link-local, unspecified or multicast)"
            ));
        }
    }
    if !loop_host && !allow_cloud {
        return Err(format!(
            "Cloud disattivato. Per usare {host:?} abilita il cloud nelle impostazioni."
        ));
    }
    if !loop_host
        && let Some(allowed) = allow_hosts
        && !allowed.is_empty()
    {
        let hl = host.trim_end_matches('.').to_ascii_lowercase();
        if !allowed.iter().any(|a| a.trim().to_ascii_lowercase() == hl) {
            return Err(format!(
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
        return Err("open target is empty or too long".into());
    }
    if t.chars().any(|c| c.is_control()) {
        return Err("open target contains control characters".into());
    }
    if t.starts_with(r"\\") || t.starts_with("//") {
        return Err("UNC network paths are refused in open".into());
    }
    if t.contains("..") {
        return Err("path traversal is refused in open".into());
    }
    if t.contains("://") || t.contains(':') {
        let url = Url::parse(t).map_err(|e| format!("invalid URL in open: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!(
                "refused URI scheme {:?} in open (only http/https allowed)",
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
        return Err(format!("unsafe app name {t:?} in open"));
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
