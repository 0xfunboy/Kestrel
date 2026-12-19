//! Line-oriented command parser for planner & computer-use output.
//!
//! Supported commands:
//! - Pixel & element input: `click`, `double`, `right_click`, `move`, `drag`,
//!   `scroll`, `type`, `press`, `hold`, `release`, `wait`, `open`, `focus #N`,
//!   `press #N`, `type #N "..."`
//! - Guide overlay ink: `point`, `circle`, `arrow`, `highlight`, `clear`
//! - Speech/control: `say "..."`, `done "..."`

use crate::keys::{is_modifier, normalize_key, parse_combo};
use crate::{Action, Command, tr, tr_format};

pub const MAX_TYPE_CHARS: usize = 2000;
pub const MAX_WAIT_MS: u64 = 10_000;

/// Parse a single line emitted by a planner model into a typed [`Command`].
/// Ignores blank lines, comments (`#`), and markdown fences (` ``` `).
pub fn parse_line(raw: &str, windows_keys: bool) -> Result<Option<Command>, String> {
    if raw.len() > 12_288 || raw.contains(['\0', '\n', '\r']) {
        return Err(tr!(
            "The command line is invalid or too long.",
            "La riga di comando non è valida o è troppo lunga."
        )
        .into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("```") {
        return Ok(None);
    }
    let (verb_raw, rest) = split_word(trimmed);
    let verb = verb_raw.to_ascii_lowercase();
    let rest = rest.trim();

    let action = match verb.as_str() {
        "click" if rest.starts_with('#') => {
            let (id, tail) = parse_element_prefix(rest).ok_or(tr!(
                "The click command needs an element ID in the form #N.",
                "Il comando click richiede l’ID di un elemento nel formato #N."
            ))?;
            if !tail.is_empty() {
                return Err(tr!(
                    "Unexpected arguments after the element ID",
                    "Argomenti imprevisti dopo l’ID dell’elemento"
                )
                .into());
            }
            Action::ElPress { id }
        }
        "click" => {
            let (x, y) = parse_xy(rest)?;
            Action::Click { x, y }
        }
        "double" | "double_click" | "doubleclick" => {
            let (x, y) = parse_xy(rest)?;
            Action::DoubleClick { x, y }
        }
        "right_click" | "rightclick" | "rclick" => {
            let (x, y) = parse_xy(rest)?;
            Action::RightClick { x, y }
        }
        "move" | "hover" => {
            let (x, y) = parse_xy(rest)?;
            Action::Move { x, y }
        }
        "drag" => {
            let nums = parse_f64_list(rest, 4)?;
            Action::Drag {
                x1: nums[0],
                y1: nums[1],
                x2: nums[2],
                y2: nums[3],
            }
        }
        "scroll" => {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            match parts.as_slice() {
                [dir, amt] => {
                    let (dx, dy) = scroll_dir_to_delta(
                        dir,
                        amt.parse::<f64>().map_err(|_| {
                            tr!(
                                "Invalid scroll amount",
                                "Distanza di scorrimento non valida"
                            )
                        })?,
                    )?;
                    Action::Scroll {
                        x: None,
                        y: None,
                        dx,
                        dy,
                    }
                }
                [x, y, dir, amt] => {
                    let x = x.parse::<f64>().map_err(|_| {
                        tr!(
                            "Invalid x coordinate for scroll",
                            "Coordinata x non valida per scroll"
                        )
                    })?;
                    let y = y.parse::<f64>().map_err(|_| {
                        tr!(
                            "Invalid y coordinate for scroll",
                            "Coordinata y non valida per scroll"
                        )
                    })?;
                    if !x.is_finite() || !y.is_finite() {
                        return Err(tr!(
                            "Invalid scroll coordinates",
                            "Coordinate di scorrimento non valide"
                        )
                        .into());
                    }
                    let (dx, dy) = scroll_dir_to_delta(
                        dir,
                        amt.parse::<f64>().map_err(|_| {
                            tr!(
                                "Invalid scroll amount",
                                "Distanza di scorrimento non valida"
                            )
                        })?,
                    )?;
                    Action::Scroll {
                        x: Some(x),
                        y: Some(y),
                        dx,
                        dy,
                    }
                }
                _ => {
                    return Err(tr_format!(
                        "Invalid scroll syntax in {trimmed}",
                        "Sintassi di scroll non valida in {trimmed}"
                    ));
                }
            }
        }
        "type" => {
            if let Some((id, tail)) = parse_element_prefix(rest) {
                let text = parse_quoted(tail)?;
                check_type_len(&text)?;
                Action::ElType { id, text }
            } else {
                let text = parse_quoted(rest)?;
                check_type_len(&text)?;
                Action::Type { text }
            }
        }
        "press" | "key" | "hotkey" => {
            if let Some((id, tail)) = parse_element_prefix(rest) {
                if !tail.is_empty() {
                    return Err(tr_format!(
                        "Unexpected arguments after press #{id}",
                        "Argomenti imprevisti dopo press #{id}"
                    ));
                }
                Action::ElPress { id }
            } else {
                let keys = parse_combo(rest, windows_keys)?;
                Action::Press { keys }
            }
        }
        "focus" => {
            let (id, tail) = parse_element_prefix(rest).ok_or_else(|| {
                tr_format!(
                    "The focus command needs an element ID in the form #N ({trimmed}).",
                    "Il comando focus richiede l’ID di un elemento nel formato #N ({trimmed})."
                )
            })?;
            if !tail.is_empty() {
                return Err(tr_format!(
                    "Unexpected arguments after focus #{id}",
                    "Argomenti imprevisti dopo focus #{id}"
                ));
            }
            Action::Focus { id }
        }
        "hold" => {
            let key = normalize_key(rest, windows_keys).ok_or_else(|| {
                tr_format!(
                    "Unknown key {rest:?} in hold",
                    "Tasto {rest:?} sconosciuto in hold"
                )
            })?;
            let modifier = is_modifier(&key);
            Action::Hold { key, modifier }
        }
        "release" => {
            if rest.eq_ignore_ascii_case("all") {
                Action::Release { key: "all".into() }
            } else {
                let key = normalize_key(rest, windows_keys).ok_or_else(|| {
                    tr_format!(
                        "Unknown key {rest:?} in release",
                        "Tasto {rest:?} sconosciuto in release"
                    )
                })?;
                Action::Release { key }
            }
        }
        "wait" => {
            let ms = rest
                .trim_end_matches("ms")
                .trim()
                .parse::<u64>()
                .map_err(|_| {
                    tr!(
                        "Invalid wait duration in milliseconds",
                        "Durata di attesa in millisecondi non valida"
                    )
                })?;
            Action::Wait {
                ms: ms.min(MAX_WAIT_MS),
            }
        }
        "open" => {
            let target = parse_quoted_or_bare(rest)?;
            Action::Open { target }
        }
        "point" => {
            if let Some((id, tail)) = parse_element_prefix(rest) {
                let label = if tail.is_empty() {
                    None
                } else {
                    Some(parse_quoted(tail)?)
                };
                Action::PointElement { id, label }
            } else {
                let (x, y, tail) = parse_xy_tail(rest)?;
                let label = if tail.is_empty() {
                    None
                } else {
                    Some(parse_quoted(tail)?)
                };
                Action::Point { x, y, label }
            }
        }
        "circle" => {
            let nums = parse_f64_list(rest, 3)?;
            Action::Circle {
                x: nums[0],
                y: nums[1],
                r: nums[2],
            }
        }
        "arrow" => {
            let nums = parse_f64_list(rest, 4)?;
            Action::Arrow {
                x1: nums[0],
                y1: nums[1],
                x2: nums[2],
                y2: nums[3],
            }
        }
        "highlight" => {
            let nums = parse_f64_list(rest, 4)?;
            Action::Highlight {
                x: nums[0],
                y: nums[1],
                w: nums[2],
                h: nums[3],
            }
        }
        "clear" if rest.is_empty() => Action::ClearOverlay,
        "say" => {
            let text = parse_quoted_or_bare(rest)?;
            Action::Say { text }
        }
        "done" => {
            let summary = if rest.is_empty() {
                String::new()
            } else {
                parse_quoted_or_bare(rest)?
            };
            Action::Done { summary }
        }
        _ => {
            return Err(tr_format!(
                "Unknown command {verb:?}",
                "Comando {verb:?} sconosciuto"
            ));
        }
    };

    Ok(Some(Command {
        action,
        raw: trimmed.to_string(),
    }))
}

fn split_word(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(idx) => (&s[..idx], &s[idx..]),
        None => (s, ""),
    }
}

fn check_type_len(text: &str) -> Result<(), String> {
    if text.is_empty()
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err(tr!(
            "The text is empty or contains an invalid control character.",
            "Il testo è vuoto o contiene un carattere di controllo non valido."
        )
        .into());
    }
    if text.chars().count() > MAX_TYPE_CHARS {
        return Err(tr_format!(
            "The text exceeds the limit of {MAX_TYPE_CHARS} characters.",
            "Il testo supera il limite di {MAX_TYPE_CHARS} caratteri."
        ));
    }
    Ok(())
}

fn parse_element_prefix(s: &str) -> Option<(u32, &str)> {
    let s = s.trim_start();
    let after_hash = s.strip_prefix('#')?;
    let (digits, tail) = split_word(after_hash);
    let id = digits.parse::<u32>().ok()?;
    if !(1..=100_000).contains(&id) {
        return None;
    }
    Some((id, tail.trim()))
}

fn parse_f64_list(s: &str, count: usize) -> Result<Vec<f64>, String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != count {
        return Err(tr_format!(
            "Expected {count} numbers, received {}",
            "Erano previsti {count} numeri, ne sono stati ricevuti {}",
            parts.len()
        ));
    }
    let mut out = Vec::with_capacity(count);
    for p in parts {
        let v = p
            .parse::<f64>()
            .map_err(|_| tr_format!("Invalid number {p:?}", "Numero non valido {p:?}"))?;
        if !v.is_finite() {
            return Err(tr!(
                "Coordinates must be finite numbers.",
                "Le coordinate devono essere numeri finiti."
            )
            .into());
        }
        out.push(v);
    }
    Ok(out)
}

fn parse_xy(s: &str) -> Result<(f64, f64), String> {
    let n = parse_f64_list(s, 2)?;
    Ok((n[0], n[1]))
}

fn parse_xy_tail(s: &str) -> Result<(f64, f64, &str), String> {
    let (w1, r1) = split_word(s.trim());
    let (w2, r2) = split_word(r1.trim());
    let x = w1.parse::<f64>().map_err(|_| {
        tr_format!(
            "Invalid x coordinate {w1:?}",
            "Coordinata x non valida {w1:?}"
        )
    })?;
    let y = w2.parse::<f64>().map_err(|_| {
        tr_format!(
            "Invalid y coordinate {w2:?}",
            "Coordinata y non valida {w2:?}"
        )
    })?;
    if !x.is_finite() || !y.is_finite() {
        return Err(tr!(
            "Coordinates must be finite numbers.",
            "Le coordinate devono essere numeri finiti."
        )
        .into());
    }
    Ok((x, y, r2.trim()))
}

fn scroll_dir_to_delta(dir: &str, amt: f64) -> Result<(f64, f64), String> {
    if !(0.1..=100.0).contains(&amt) {
        return Err(tr!(
            "The scroll amount must be between 0.1 and 100.",
            "La distanza di scorrimento deve essere compresa tra 0.1 e 100."
        )
        .into());
    }
    match dir.to_ascii_lowercase().as_str() {
        "up" => Ok((0.0, amt.abs())),
        "down" => Ok((0.0, -amt.abs())),
        "left" => Ok((-amt.abs(), 0.0)),
        "right" => Ok((amt.abs(), 0.0)),
        _ => Err(tr_format!(
            "Unknown scroll direction {dir:?}",
            "Direzione di scorrimento sconosciuta {dir:?}"
        )),
    }
}

fn parse_quoted(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.starts_with('"') {
        serde_json::from_str::<String>(s).map_err(|e| {
            tr_format!(
                "Invalid quoted string ({e})",
                "Stringa tra virgolette non valida ({e})"
            )
        })
    } else if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 {
        Ok(s[1..s.len() - 1].to_string())
    } else {
        Err(tr_format!(
            "Expected a quoted string, received {s:?}",
            "Era prevista una stringa tra virgolette, è stato ricevuto {s:?}"
        ))
    }
}

fn parse_quoted_or_bare(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err(tr!("Missing argument", "Argomento mancante").into());
    }
    if s.starts_with('"') || s.starts_with('\'') {
        parse_quoted(s)
    } else {
        Ok(s.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_and_guide_commands() {
        assert_eq!(
            parse_line("click 500 250", true).unwrap().unwrap().action,
            Action::Click { x: 500.0, y: 250.0 }
        );
        assert_eq!(
            parse_line(r#"type #4 "hello world""#, true)
                .unwrap()
                .unwrap()
                .action,
            Action::ElType {
                id: 4,
                text: "hello world".into()
            }
        );
        assert_eq!(
            parse_line("press ctrl+shift+esc", true)
                .unwrap()
                .unwrap()
                .action,
            Action::Press {
                keys: vec!["control".into(), "shift".into(), "escape".into()]
            }
        );
        assert_eq!(
            parse_line(r#"point 120 340 "Click Save""#, true)
                .unwrap()
                .unwrap()
                .action,
            Action::Point {
                x: 120.0,
                y: 340.0,
                label: Some("Click Save".into())
            }
        );
        assert_eq!(
            parse_line("arrow 10 20 100 200", true)
                .unwrap()
                .unwrap()
                .action,
            Action::Arrow {
                x1: 10.0,
                y1: 20.0,
                x2: 100.0,
                y2: 200.0
            }
        );
    }
    #[test]
    fn malformed_actions_are_not_sent_to_the_os() {
        for line in [
            "scroll NaN 4 up 1",
            "scroll down inf",
            "scroll left 1e99",
            "clear now",
            "type \"\\u0000\"",
            "focus #0",
            "click #1 extra",
            "press ctrl+a+b",
            "press ctrl+ctrl",
            "press a+shift",
            "click 1 1\npress enter",
        ] {
            assert!(parse_line(line, true).is_err(), "{line}");
        }
        assert_eq!(
            parse_line("click #1", true).unwrap().unwrap().action,
            Action::ElPress { id: 1 }
        );
    }
}
