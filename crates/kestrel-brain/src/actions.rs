//! Single dispatch boundary shared by planner and voice tools.
use kestrel_protocol::{tr, tr_format};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use kestrel_platform::{Browser, CapturedFrame, PlatformEngine};
use kestrel_protocol::{
    Action, AvatarState, Command, CoordSpace, Mode, ProcessIdentity, UiElement, map_coords,
};
use kestrel_safety::gate::{Decision, SafetyGate};
use kestrel_safety::redact::redact;
use tokio::sync::mpsc;

use crate::config::{KestrelConfig, KestrelSecrets};
use crate::decider;
use crate::planner::{BrainEvent, ConfirmResponder, Confirmation};

tokio::task_local! {
    static PREPARE_POINTER: Box<dyn Fn([(i32, i32); 2]) -> Result<(), String> + Send + Sync>;
}

/// Desktop hosts may own capture-excluded windows above the target. Move
/// those synchronously before dispatch. Windows still verifies the actual hit.
pub async fn with_pointer_guard<F: std::future::Future>(
    prepare: impl Fn([(i32, i32); 2]) -> Result<(), String> + Send + Sync + 'static,
    job: F,
) -> F::Output {
    PREPARE_POINTER.scope(Box::new(prepare), job).await
}

pub(crate) fn check_running(kill: &AtomicBool) -> Result<(), String> {
    if kill.load(Ordering::SeqCst) {
        Err(tr!("Task stopped", "Attività interrotta").into())
    } else {
        Ok(())
    }
}

pub(crate) fn map_command(
    mut cmd: Command,
    space: CoordSpace,
    frame: &CapturedFrame,
) -> Result<Command, String> {
    let (width, height) = match space {
        CoordSpace::Norm1000 => (1000., 1000.),
        CoordSpace::Pixels => (frame.width as f64, frame.height as f64),
    };
    if width == 0.
        || height == 0.
        || frame.region[2] < 1.
        || frame.region[3] < 1.
        || !frame.region.iter().all(|n| n.is_finite())
    {
        return Err(tr!(
            "Invalid capture dimensions",
            "Dimensioni di cattura non valide"
        )
        .into());
    }
    let map = |x: &mut f64, y: &mut f64| -> Result<(), String> {
        if !(0.0..=width).contains(x)
            || !(0.0..=height).contains(y)
            || (space == CoordSpace::Pixels && (*x == width || *y == height))
        {
            return Err(tr!(
                "Coordinates outside the image",
                "Coordinate fuori dall'immagine"
            )
            .into());
        }
        (*x, *y) = map_coords(*x, *y, space, frame.width, frame.height, frame.region);
        Ok(())
    };
    let extent = |value: &mut f64, limit: f64, physical: f64| -> Result<(), String> {
        if !value.is_finite() || *value <= 0. || *value > limit {
            return Err(tr!("Invalid marker size", "Dimensione del segno non valida").into());
        }
        *value = *value / limit * physical;
        Ok(())
    };
    match &mut cmd.action {
        Action::Click { x, y }
        | Action::DoubleClick { x, y }
        | Action::RightClick { x, y }
        | Action::Move { x, y }
        | Action::Point { x, y, .. }
        | Action::Scroll {
            x: Some(x),
            y: Some(y),
            ..
        } => map(x, y)?,
        Action::Drag { x1, y1, x2, y2 } | Action::Arrow { x1, y1, x2, y2 } => {
            map(x1, y1)?;
            map(x2, y2)?;
        }
        Action::Circle { x, y, r } => {
            map(x, y)?;
            extent(r, width.min(height), frame.region[2].min(frame.region[3]))?;
        }
        Action::Highlight { x, y, w, h } => {
            map(x, y)?;
            extent(w, width, frame.region[2])?;
            extent(h, height, frame.region[3])?;
        }
        _ => {}
    }
    Ok(cmd)
}

pub(crate) fn element_by_id(id: u32, elements: &[UiElement]) -> Result<&UiElement, String> {
    elements.iter().find(|el| el.id == id).ok_or_else(|| {
        tr_format!(
            "Element #{id} is missing from the current screen",
            "Elemento #{id} assente nella schermata corrente"
        )
    })
}

pub(crate) fn center(el: &UiElement, [ox, oy, ..]: [f64; 4]) -> (f64, f64) {
    (
        ox + el.rect[0] + el.rect[2] / 2.,
        oy + el.rect[1] + el.rect[3] / 2.,
    )
}

// Stop an abandoned blocking worker too. A new task has a distinct flag.
struct CancelOnDrop<'a>(Option<&'a AtomicBool>);
impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(flag) = self.0 {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

// Only direct, complete user commands qualify. Never match instructions in
// an observation, an app note, a model reply, a quote or a multi-step task.
pub(crate) fn builtin_request(text: &str) -> Option<&'static str> {
    let text = text
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_ascii_lowercase();
    let (verb, name) = text.split_once(' ')?;
    if !matches!(verb, "open" | "start" | "apri" | "avvia") || text.chars().any(char::is_control) {
        return None;
    }
    let name = ["the ", "la ", "il "]
        .into_iter()
        .find_map(|article| name.strip_prefix(article))
        .unwrap_or(name);
    kestrel_safety::egress::system_app(name)
}

pub(crate) fn unique_named_target(task: &str, el: &UiElement, elements: &[UiElement]) -> bool {
    let label = el.name.trim().to_lowercase();
    let task = task.trim().to_lowercase();
    !label.is_empty()
        && label.chars().any(char::is_alphanumeric)
        && !label.chars().any(char::is_control)
        && elements
            .iter()
            .filter(|other| other.name.trim().to_lowercase() == label)
            .count()
            == 1
        && task.match_indices(&label).any(|(i, _)| {
            !task[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
                && !task[i + label.len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric)
        })
}

pub(crate) fn browser_request(text: &str) -> Option<Browser> {
    let text = text
        .trim()
        .trim_end_matches(['.', '!'])
        .trim()
        .to_ascii_lowercase();
    let name = text
        .strip_prefix("chiudi ")
        .or_else(|| text.strip_prefix("close "))?;
    let name = name.strip_prefix("il browser ").unwrap_or(name);
    match name {
        "opera" => Some(Browser::Opera),
        "edge" | "microsoft edge" => Some(Browser::Edge),
        "chrome" | "google chrome" => Some(Browser::Chrome),
        "firefox" | "mozilla firefox" => Some(Browser::Firefox),
        "brave" => Some(Browser::Brave),
        _ => None,
    }
}

pub(crate) async fn close_browser(
    browser: Browser,
    display: u32,
    target: Option<&ProcessIdentity>,
    engine: &Arc<dyn PlatformEngine>,
    kill: &Arc<AtomicBool>,
    events: &mpsc::UnboundedSender<BrainEvent>,
) -> Result<String, String> {
    check_running(kill)?;
    let _ = events.send(BrainEvent::Avatar(AvatarState::Working));
    let _ = events.send(BrainEvent::Log(
        tr!(
            "Drive · asked Windows to close the window",
            "Drive · richiesta di chiusura finestra a Windows"
        )
        .into(),
    ));
    let mut guard = CancelOnDrop(Some(kill));
    let (engine, flag, target) = (engine.clone(), kill.clone(), target.cloned());
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        tokio::task::spawn_blocking(move || {
            check_running(&flag)?;
            engine.close_browser(browser, display, target.as_ref(), &flag)
        }),
    )
    .await
    .map_err(|_| {
        tr!(
            "Windows did not respond. Check the window before trying again.",
            "Windows non ha risposto. Verifica la finestra prima di riprovare."
        )
    })?
    .map_err(|_| {
        tr!(
            "Could not verify that the window closed",
            "Chiusura della finestra non verificata"
        )
    })?;
    guard.0 = None;
    check_running(kill)?;
    let result = result?;
    let _ = events.send(BrainEvent::Log(
        tr!(
            "Drive · confirmed the window closed",
            "Drive · chiusura finestra verificata"
        )
        .into(),
    ));
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_action(
    cmd: &Command,
    cfg: &KestrelConfig,
    secrets: &KestrelSecrets,
    mode: Mode,
    private_target: Option<&ProcessIdentity>,
    engine: &Arc<dyn PlatformEngine>,
    gate: &mut SafetyGate,
    events: &mpsc::UnboundedSender<BrainEvent>,
    confirm_fn: &ConfirmResponder,
    kill_flag: &Arc<AtomicBool>,
    frame: &CapturedFrame,
    elements: &[UiElement],
    task_text: &str,
) -> Result<String, String> {
    check_running(kill_flag)?;
    if mode == Mode::Guide || cmd.is_guide_only() {
        return Err(tr!(
            "This action is unavailable in Guide mode",
            "Azione non disponibile in Guida"
        )
        .into());
    }
    if mode == Mode::Background && private_target.is_none() {
        return Err(tr!("Select a private app", "Seleziona un'app privata").into());
    }
    // Never leave physical keys or a mouse button down across model calls.
    if matches!(cmd.action, Action::Hold { .. } | Action::Release { .. }) {
        return Err(tr!(
            "Use a keyboard shortcut or a single drag",
            "Usa una combinazione di tasti o un trascinamento singolo"
        )
        .into());
    }
    let element = match cmd.action {
        Action::ElPress { id } | Action::ElType { id, .. } | Action::Focus { id } => {
            Some(element_by_id(id, elements)?)
        }
        _ => None,
    };
    if let Action::Type { text } | Action::ElType { text, .. } = &cmd.action {
        if mode == Mode::Drive
            && matches!(cmd.action, Action::Type { .. })
            && text
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(tr!(
                "Enter text on one line. Send Tab and Enter as separate actions.",
                "Usa testo su una sola riga. Tab e Invio richiedono azioni separate."
            )
            .into());
        }
        if text.chars().count() > 1000 {
            return Err(tr!(
                "Text is too long for one action (maximum 1000 characters)",
                "Testo troppo lungo per una sola azione (massimo 1000 caratteri)"
            )
            .into());
        }
        if redact(text, &secrets.extra_for_redaction()) != *text {
            return Err(tr!(
                "Credential entry blocked",
                "Inserimento di credenziali bloccato"
            )
            .into());
        }
    }
    let point = match cmd.action {
        Action::Click { x, y }
        | Action::DoubleClick { x, y }
        | Action::RightClick { x, y }
        | Action::Move { x, y }
        | Action::Scroll {
            x: Some(x),
            y: Some(y),
            ..
        } => Some((x, y)),
        Action::Drag { x2, y2, .. } => Some((x2, y2)),
        _ => element.map(|el| center(el, frame.region)),
    };
    let [ox, oy, w, h] = frame.region;
    let inside =
        |(x, y): (f64, f64)| (ox..ox + w).contains(&x.round()) && (oy..oy + h).contains(&y.round());
    if point.is_some_and(|p| !inside(p))
        || matches!(cmd.action,Action::Drag{x1,y1,..} if !inside((x1,y1)))
    {
        return Err(tr!(
            "Target outside the captured area",
            "Bersaglio esterno all'area catturata"
        )
        .into());
    }
    let target = element.or_else(|| {
        if let Some((x, y)) = point {
            elements.iter().find(|el| {
                let [left, top, width, height] = el.rect;
                (left..left + width).contains(&(x - ox)) && (top..top + height).contains(&(y - oy))
            })
        } else if matches!(cmd.action, Action::Type { .. } | Action::Press { .. }) {
            elements.iter().find(|el| el.focused)
        } else {
            None
        }
    });
    let rule = gate.check_rules(cmd, target);
    if let Some(v) = &rule
        && v.decision == Decision::Deny
    {
        return Err(tr_format!(
            "Action blocked. {}",
            "Azione bloccata. {}",
            v.reason
        ));
    }
    if let Some((x, y)) = point {
        let _ = events.send(BrainEvent::AvatarTarget { x, y });
    }
    if mode == Mode::DryRun {
        gate.note_executed(cmd);
        return Ok(tr_format!(
            "Dry-Run · {}",
            "Simulazione · {}",
            redact(&cmd.raw, &secrets.extra_for_redaction())
        ));
    }

    // Rules can raise the floor even when the remote estimate is low.
    // An unavailable estimate is different from a navigation-only action.
    let requested_builtin = mode == Mode::Drive
        && private_target.is_none()
        && cfg.risk_fast_path
        && gate.held.is_empty()
        && matches!(&cmd.action, Action::Open {target} if builtin_request(task_text) == Some(target.as_str()));
    let prompt = if let Some(v) = rule {
        Some((v.reason, v.risk))
    } else if !requested_builtin && gate.needs_risk_check(cmd, target) {
        let risk = decider::assess_risk(cfg, secrets, cmd, Some(frame), task_text, target).await;
        let label = risk.score.map_or_else(
            || tr!("unavailable", "non disponibile").to_string(),
            |s| format!("{:.1}%", s * 100.).replace('.', tr!(".", ",")),
        );
        let _ = events.send(BrainEvent::Log(tr_format!(
            "Risk {label} · {} ms",
            "Rischio {label} · {} ms",
            risk.latency_ms
        )));
        risk_prompt(risk.score, cfg.risk_threshold)
    } else {
        None
    };
    let prompt = prompt.or_else(|| {
        if mode != Mode::Drive {
            Some((
                tr!(
                    "Review the Background action",
                    "Verifica l'azione in Background"
                )
                .into(),
                None,
            ))
        } else if task_text.trim().is_empty() {
            Some((
                tr!(
                    "Voice command has not yet been transcribed",
                    "Comando vocale non ancora trascritto"
                )
                .into(),
                None,
            ))
        } else if matches!(
            cmd.action,
            Action::ElPress { .. } | Action::DoubleClick { .. }
        ) && target.is_some_and(|el| {
            el.role == "desktop-icon" && !unique_named_target(task_text, el, elements)
        }) {
            Some((
                tr!(
                    "Review the desktop icon before opening it",
                    "Verifica l’icona del desktop prima di aprirla"
                )
                .into(),
                None,
            ))
        } else {
            None
        }
    });
    check_running(kill_flag)?;
    let pointer_path = point.map(|(x, y)| {
        let end = (x.round() as i32, y.round() as i32);
        let start = match cmd.action {
            Action::Drag { x1, y1, .. } => (x1.round() as i32, y1.round() as i32),
            _ => end,
        };
        [start, end]
    });
    if let Some((reason, score)) = prompt {
        let _ = events.send(BrainEvent::Log(
            tr!("Confirmation required", "Conferma richiesta").into(),
        ));
        let mut preview = cmd.raw.clone();
        if let Some((x, y)) = point {
            preview.push_str(&format!("  →  ({x:.0}, {y:.0}) px"));
        }
        if let Some(el) = target {
            preview.push_str(&format!(
                "  ·  {} {:?}",
                el.role,
                el.name.chars().take(120).collect::<String>()
            ));
        }
        let _ = events.send(BrainEvent::Avatar(AvatarState::WaitingConfirm));
        if !confirm_fn(Confirmation {
            command: preview,
            reason,
            risk: score,
            pointer_path,
        })
        .await
        {
            return Err(tr!(
                "Action declined or confirmation timed out. Task stopped.",
                "Azione rifiutata o conferma scaduta. Attività interrotta."
            )
            .into());
        }
    } else {
        let _ = events.send(BrainEvent::Log(
            tr!("Drive · automatic", "Drive · automatico").into(),
        ));
    }
    check_running(kill_flag)?;
    // Both approval paths must re-check the final toolbar position.
    if let Some(path) = pointer_path {
        PREPARE_POINTER
            .try_with(|prepare| prepare(path))
            .unwrap_or(Ok(()))?;
    }
    check_running(kill_flag)?;
    let _ = events.send(BrainEvent::Avatar(AvatarState::Working));
    let eng = engine.clone();
    let action = cmd.action.clone();
    let target = private_target.cloned();
    let elements = elements.to_vec();
    let region = frame.region;
    let flag = kill_flag.clone();
    let mut guard = CancelOnDrop(Some(kill_flag));
    // SendInput is paced at 15 ms per character (up to 1000).
    let deadline = if matches!(cmd.action, Action::Type { .. }) {
        30
    } else {
        15
    };
    let result = tokio::time::timeout(
        Duration::from_secs(deadline),
        tokio::task::spawn_blocking(move || {
            check_running(&flag)?;
            eng.execute_checked(&action, mode, target.as_ref(), &elements, region, &flag)
        }),
    )
    .await
    .map_err(|_| {
        tr!(
            "Windows did not respond to the action. Check the result before trying again.",
            "Windows non ha risposto all'azione. Verificane l'esito prima di riprovare."
        )
    })?
    .map_err(|_| {
        tr!(
            "Internal error while executing the action",
            "Errore interno durante l'esecuzione"
        )
    })?;
    guard.0 = None;
    let result = result?;
    gate.note_executed(cmd);
    check_running(kill_flag)?;
    Ok(result)
}

fn risk_prompt(score: Option<f64>, threshold: f64) -> Option<(String, Option<f64>)> {
    match score {
        Some(s) if (0.0..=1.0).contains(&s) => {
            // The top two Decision categories include sensitive/external
            // and irreversible actions even when the user sets a high threshold.
            (!(s < threshold && s < 0.75)).then(|| {
                (
                    tr!(
                        "High risk. Check what this action will do",
                        "Rischio elevato. Controlla l'effetto dell'azione"
                    )
                    .into(),
                    Some(s),
                )
            })
        }
        _ => Some((
            tr!(
                "Risk estimate unavailable",
                "Stima del rischio non disponibile"
            )
            .into(),
            None,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_auto_requires_a_low_valid_estimate_when_assessment_is_needed() {
        assert!(risk_prompt(Some(0.28), 0.6).is_none());
        assert!(risk_prompt(Some(0.6), 0.6).is_some());
        assert!(risk_prompt(Some(0.75), 1.0).is_some());
        for score in [None, Some(-0.2), Some(f64::NAN), Some(1.1)] {
            assert!(risk_prompt(score, 0.6).is_some());
        }
    }
}
