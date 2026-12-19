//! Key normalization and canonical names shared across Windows, Linux and macOS.

use crate::{tr, tr_format};
use std::collections::HashSet;

pub const MODIFIER_KEYS: &[&str] = &["cmd", "control", "option", "shift", "fn"];
pub const CHORD_MODIFIERS: &[&str] = &["cmd", "control", "option"];
pub const FOCUS_KEYS: &[&str] = &["return", "space"];
pub const SAFE_KEYS: &[&str] = &[
    "up", "down", "left", "right", "tab", "escape", "pageup", "pagedown", "home", "end",
];

/// Normalize any model/OS/X11/Playwright key alias to canonical Kestrel names:
/// `cmd` (Win/Super/Meta), `control`, `option` (Alt), `shift`, `return`,
/// `delete` (Backspace), `forwarddelete` (Del on PC), `escape`, `space`, etc.
pub fn normalize_key(raw: &str, windows_keys: bool) -> Option<String> {
    if raw.trim() == "-" {
        return Some("-".into());
    }
    let k = raw.trim().to_ascii_lowercase().replace('-', "_");
    if k.is_empty() {
        return None;
    }
    let mapped = match k.as_str() {
        "ctrl" | "control" | "control_l" | "ctrl_l" | "lcontrol" => "control",
        "rightcontrol" | "rcontrol" | "control_r" | "ctrl_r" | "rightctrl" => "rightcontrol",
        "alt" | "option" | "alt_l" | "option_l" | "lalt" | "menu" => "option",
        "rightalt" | "rightoption" | "alt_r" | "option_r" | "ralt" => "rightoption",
        "win" | "windows" | "super" | "super_l" | "meta" | "meta_l" | "cmd" | "command"
        | "lwin" => "cmd",
        "rightwin" | "rightcmd" | "super_r" | "meta_r" | "rwin" => "rightcmd",
        "shift" | "shift_l" | "lshift" => "shift",
        "rightshift" | "shift_r" | "rshift" => "rightshift",
        "enter" | "return" | "kp_enter" | "linefeed" | "cr" => "return",
        "esc" | "escape" => "escape",
        "space" | "spacebar" => "space",
        "tab" => "tab",
        "backspace" | "bksp" | "back" => "delete",
        "del" | "forwarddelete" | "forward_delete" => "forwarddelete",
        "delete" => {
            if windows_keys {
                "forwarddelete"
            } else {
                "delete"
            }
        }
        "arrow_up" | "up" => "up",
        "arrow_down" | "down" => "down",
        "arrow_left" | "left" => "left",
        "arrow_right" | "right" => "right",
        "page_up" | "pageup" | "prior" => "pageup",
        "page_down" | "pagedown" | "next" => "pagedown",
        "home" => "home",
        "end" => "end",
        "insert" | "ins" => "insert",
        "capslock" | "caps_lock" => "capslock",
        "printscreen" | "print_screen" | "prtsc" => "printscreen",
        "fn" => "fn",
        "mouse" | "mouse_left" | "left_mouse" => "mouse",
        "bracketleft" => "[",
        "bracketright" => "]",
        s if s.starts_with('f')
            && s.len() <= 3
            && s[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) =>
        {
            return Some(s.to_string());
        }
        s if s.chars().count() == 1 => return Some(s.to_string()),
        _ => return None,
    };
    Some(mapped.to_string())
}

/// Strip `right` prefix from sided modifiers (`rightcontrol` -> `control`).
pub fn unside(key: &str) -> &str {
    match key.strip_prefix("right") {
        Some(rest) if key != "right" => rest,
        _ => key,
    }
}

pub fn is_modifier(key: &str) -> bool {
    MODIFIER_KEYS.contains(&unside(key))
}

pub fn parse_combo(combo: &str, windows_keys: bool) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    let mut seen = HashSet::new();
    for part in combo.split('+') {
        let norm = normalize_key(part, windows_keys).ok_or_else(|| {
            tr_format!(
                "Unknown key {part:?} in combination {combo:?}",
                "Tasto {part:?} sconosciuto nella combinazione {combo:?}"
            )
        })?;
        if !seen.insert(unside(&norm).to_string()) || keys.len() >= 5 {
            return Err(tr!(
                "The combination repeats a key or contains more than five keys.",
                "La combinazione ripete un tasto o contiene più di cinque tasti."
            )
            .into());
        }
        keys.push(norm);
    }
    if keys.is_empty() {
        return Err(tr!("Empty key combination", "Combinazione di tasti vuota").into());
    }
    if keys.len() > 1
        && (!keys[..keys.len() - 1].iter().all(|k| is_modifier(k))
            || is_modifier(keys.last().unwrap()))
    {
        return Err(tr!(
            "Use modifier keys followed by a single key.",
            "Usa i tasti modificatori seguiti da un solo tasto."
        )
        .into());
    }
    Ok(keys)
}
