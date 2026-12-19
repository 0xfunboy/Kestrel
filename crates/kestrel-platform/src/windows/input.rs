//! Drive sends bounded, tagged input sequences. Background only invokes
//! supported UIA patterns in the private window that supplied the frame.

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use kestrel_protocol::{Action, Mode, UiElement, tr, tr_format};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP, VkKeyScanW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetGUIThreadInfo, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNORMAL,
};
use windows::core::{PCWSTR, w};

use super::{
    Observation, ax,
    probe::{self, WindowToken},
};

pub const EVENT_TAG: usize = 0x4B53_5452;

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err(tr!("Action cancelled", "Azione annullata").into());
    }
    Ok(())
}

fn mouse_input(dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EVENT_TAG,
            },
        },
    }
}

fn key_input(vk: VIRTUAL_KEY, scan: u16, mut flags: KEYBD_EVENT_FLAGS) -> INPUT {
    if matches!(
        vk,
        VK_INSERT
            | VK_DELETE
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_UP
            | VK_RIGHT
            | VK_LEFT
            | VK_DOWN
            | VK_LWIN
            | VK_RWIN
            | VK_RCONTROL
            | VK_RMENU
    ) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: EVENT_TAG,
            },
        },
    }
}

fn key_to_vk(key: &str) -> Option<VIRTUAL_KEY> {
    let vk = match key {
        "rightcontrol" => VK_RCONTROL,
        "rightoption" => VK_RMENU,
        "rightcmd" => VK_RWIN,
        "rightshift" => VK_RSHIFT,
        "control" => VK_CONTROL,
        "shift" => VK_SHIFT,
        "option" => VK_MENU,
        "cmd" => VK_LWIN,
        "return" => VK_RETURN,
        "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "delete" => VK_BACK,
        "forwarddelete" => VK_DELETE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "insert" => VK_INSERT,
        s if s.starts_with('f') && (2..=3).contains(&s.len()) => {
            let n = s[1..].parse::<u16>().ok()?;
            if (1..=24).contains(&n) {
                VIRTUAL_KEY(VK_F1.0 + n - 1)
            } else {
                return None;
            }
        }
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            VIRTUAL_KEY(s.as_bytes()[0].to_ascii_uppercase() as u16)
        }
        s if s.len() == 1 && s.is_ascii() => {
            let ch = s.chars().next()?;
            let scan = unsafe { VkKeyScanW(ch as u16) };
            if scan == -1 || scan & !0xff != 0 {
                return None;
            }
            VIRTUAL_KEY((scan & 0xFF) as u16)
        }
        _ => return None,
    };
    Some(vk)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Key(VIRTUAL_KEY, u16),
    Left,
    Right,
}

impl Held {
    fn up(self) -> INPUT {
        match self {
            Self::Key(vk, scan) => {
                let mut flags = KEYEVENTF_KEYUP;
                if vk.0 == 0 {
                    flags |= KEYEVENTF_UNICODE;
                }
                key_input(vk, scan, flags)
            }
            Self::Left => mouse_input(0, 0, 0, MOUSEEVENTF_LEFTUP),
            Self::Right => mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTUP),
        }
    }
}

// Stop can be called from a different thread while the worker is in an
// action. Serialize only a single SendInput batch and its bookkeeping.
static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

fn track(held: &mut Vec<Held>, input: &INPUT) {
    // All INPUTs are constructed by key_input and mouse_input above.
    let (key, up) = if input.r#type == INPUT_KEYBOARD {
        let k = unsafe { input.Anonymous.ki };
        (
            Held::Key(k.wVk, k.wScan),
            k.dwFlags.contains(KEYEVENTF_KEYUP),
        )
    } else {
        match unsafe { input.Anonymous.mi.dwFlags } {
            MOUSEEVENTF_LEFTDOWN => (Held::Left, false),
            MOUSEEVENTF_LEFTUP => (Held::Left, true),
            MOUSEEVENTF_RIGHTDOWN => (Held::Right, false),
            MOUSEEVENTF_RIGHTUP => (Held::Right, true),
            _ => return,
        }
    };
    if up {
        held.retain(|v| *v != key);
    } else if !held.contains(&key) {
        held.push(key);
    }
}

fn send_batch(inputs: &[INPUT], held: &mut Vec<Held>) -> Result<(), String> {
    if inputs.is_empty() {
        return Ok(());
    }
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize;
    for input in inputs.iter().take(sent) {
        track(held, input);
    }
    if sent != inputs.len() {
        return Err(tr_format!(
            "SendInput sent {sent} of {} events. The window may be running as administrator.",
            "SendInput ha inviato {sent} eventi su {}. La finestra potrebbe avere privilegi di amministratore.",
            inputs.len()
        ));
    }
    Ok(())
}

fn send_inputs(inputs: &[INPUT], cancel: &AtomicBool) -> Result<(), String> {
    let mut held = HELD.lock().unwrap();
    check_cancel(cancel)?;
    // Test binaries may send input only to the explicitly selected fixture.
    #[cfg(test)]
    super::fixture::check_dispatch()?;
    send_batch(inputs, &mut held)
}

pub fn release_all() {
    let mut held = HELD.lock().unwrap();
    let inputs: Vec<_> = held.iter().rev().map(|k| k.up()).collect();
    if let Err(e) = send_batch(&inputs, &mut held) {
        tracing::warn!(
            "{}",
            tr_format!(
                "Cannot release keys or mouse buttons ({e})",
                "Impossibile rilasciare i tasti o i pulsanti del mouse ({e})"
            )
        );
    }
}

fn abs_axis(value: i32, origin: i32, span: i32) -> Result<i32, String> {
    let offset = i64::from(value) - i64::from(origin);
    if offset < 0 || offset >= i64::from(span) {
        return Err(tr!(
            "The point is outside the virtual desktop.",
            "Il punto è fuori dal desktop virtuale."
        )
        .into());
    }
    // SendInput maps a 16-bit value to a pixel using integer truncation.
    // Aim at the centre of its interval, including on negative-origin screens.
    Ok((((offset * 2 + 1) * 32768) / i64::from(span)) as i32)
}

fn move_to(point: POINT) -> Result<INPUT, String> {
    unsafe {
        Ok(mouse_input(
            abs_axis(
                point.x,
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
            )?,
            abs_axis(
                point.y,
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )?,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        ))
    }
}

fn observed_hit(
    windows: &[(WindowToken, [f64; 4])],
    point: POINT,
    current_hwnd: isize,
) -> Result<WindowToken, String> {
    // Test the first covering window in the captured z-order, not membership
    // in the set of windows. A window behind the approved one is not a valid
    // replacement if the top window disappears or changes stacking order.
    let (front, _) = windows
        .iter()
        .find(|(_, rect)| probe::contains(*rect, point.x as f64, point.y as f64))
        .ok_or(tr!(
            "The capture shows no window at this point.",
            "Nessuna finestra osservata in questo punto"
        ))?;
    if front.hwnd != current_hwnd {
        return Err(tr!(
            "The window changed or is covered. Capture the screen again.",
            "La finestra è cambiata o è coperta. Richiedi una nuova cattura."
        )
        .into());
    }
    Ok(*front)
}

fn checked_point(observation: &Observation, x: f64, y: f64) -> Result<POINT, String> {
    if !probe::contains(observation.region, x, y)
        || !probe::contains(observation.region, x.round(), y.round())
        || observation
            .masks
            .iter()
            .any(|r| probe::contains(*r, x.round(), y.round()))
    {
        return Err(tr!(
            "The point is outside the capture or in a masked area.",
            "Il punto è fuori dalla cattura o in un’area oscurata."
        )
        .into());
    }
    let point = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    let hwnd = probe::window_at(point);
    if probe::is_ours(hwnd) {
        return Err(tr!("A Kestrel window covers this point. Move the bar or close settings and try again.", "Una finestra di Kestrel copre il punto. Sposta la barra o chiudi le impostazioni e riprova.").into());
    }
    let token = observed_hit(&observation.windows, point, hwnd.0 as isize)?;
    observation.verify_window(token)?;
    Ok(point)
}

fn intersection_center(a: [f64; 4], b: [f64; 4]) -> Option<(f64, f64)> {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    (left < right && top < bottom).then_some(((left + right - 1.) / 2., (top + bottom - 1.) / 2.))
}

fn scroll_point(observation: &Observation) -> Result<POINT, String> {
    // The user's confirmation click usually leaves the cursor on the HUD.
    // Never scroll the HUD, or whichever unrelated app the pointer crossed.
    let token = observation.active.ok_or(tr!(
        "The capture shows no window to scroll.",
        "Nella cattura non è presente una finestra in cui scorrere."
    ))?;
    let rect = token.verify()?;
    let (x, y) = intersection_center(observation.region, rect).ok_or(tr!(
        "No part of the window to scroll is visible on this display.",
        "La finestra in cui scorrere non è visibile su questo schermo."
    ))?;
    let point = checked_point(observation, x, y)?;
    if probe::window_at(point) != token.handle() {
        return Err(tr!(
            "The window to scroll is covered.",
            "La finestra in cui scorrere è coperta."
        )
        .into());
    }
    Ok(point)
}

fn check_modifiers() -> Result<(), String> {
    let held = HELD.lock().unwrap();
    for vk in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN] {
        let sided = match vk {
            VK_CONTROL => VK_RCONTROL,
            VK_SHIFT => VK_RSHIFT,
            VK_MENU => VK_RMENU,
            _ => vk,
        };
        if unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
            && !held.contains(&Held::Key(vk, 0))
            && !held.contains(&Held::Key(sided, 0))
        {
            return Err(tr!(
                "Release any modifier keys before using Drive.",
                "Rilascia i tasti modificatori prima di usare Drive."
            )
            .into());
        }
    }
    Ok(())
}

fn keyboard_target(observation: &Observation, cancel: &AtomicBool) -> Result<WindowToken, String> {
    let token = observation.active.ok_or(tr!(
        "The capture shows no window for keyboard input.",
        "Nessuna finestra nella cattura può ricevere input dalla tastiera."
    ))?;
    observation.verify_window(token)?;
    check_cancel(cancel)?;
    token.restore_if_hud()?;
    ax::check_keyboard_target(token)?;
    if !token.is_foreground() {
        return Err(tr!(
            "Focus changed before Kestrel could send keyboard input.",
            "Il focus è cambiato prima che Kestrel potesse inviare i tasti."
        )
        .into());
    }
    Ok(token)
}

fn focus_hwnd() -> Result<isize, String> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut info) }.map_err(|_| {
        tr!(
            "Cannot verify which window has keyboard focus.",
            "Impossibile verificare quale finestra ha il focus della tastiera."
        )
    })?;
    if info.hwndFocus.is_invalid() {
        return Err(tr!(
            "No window has keyboard focus.",
            "Nessuna finestra ha il focus della tastiera."
        )
        .into());
    }
    Ok(info.hwndFocus.0 as isize)
}

fn key_sequence(keys: &[VIRTUAL_KEY]) -> Vec<INPUT> {
    keys.iter()
        .map(|vk| key_input(*vk, 0, KEYBD_EVENT_FLAGS(0)))
        .chain(
            keys.iter()
                .rev()
                .map(|vk| key_input(*vk, 0, KEYEVENTF_KEYUP)),
        )
        .collect()
}

fn typed_char(ch: char) -> Vec<INPUT> {
    ch.encode_utf16(&mut [0u16; 2])
        .iter()
        .flat_map(|&unit| {
            [
                key_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
                key_input(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ]
        })
        .collect()
}

fn validate_drive_text(text: &str) -> Result<(), String> {
    if text.chars().count() > 1000 {
        return Err(tr!(
            "Drive on Windows accepts up to 1,000 characters per type command.",
            "Su Windows ogni comando type accetta al massimo 1.000 caratteri."
        )
        .into());
    }
    // A Tab or Return can focus a different HTML control without changing
    // the native HWND. Navigation must be a separate, confirmed action.
    if text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err(tr!("In Drive, use Tab and Enter as separate actions. Use a UI Automation field for multiline text.", "In Drive usa Tab e Invio come azioni separate. Per il testo su più righe usa un campo UIA.").into());
    }
    Ok(())
}

fn type_unicode_drive(text: &str, target: WindowToken, cancel: &AtomicBool) -> Result<(), String> {
    let focus = focus_hwnd()?;
    for ch in text.chars() {
        check_cancel(cancel)?;
        if !target.is_foreground() || focus_hwnd()? != focus {
            return Err(tr!(
                "Typing stopped because focus changed.",
                "Digitazione interrotta perché il focus è cambiato."
            )
            .into());
        }
        check_modifiers()?;
        send_inputs(&typed_char(ch), cancel)?;
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}

fn open_safe(target: &str, cancel: &AtomicBool) -> Result<String, String> {
    let target = target.trim();
    kestrel_safety::egress::check_open_target(target)?;
    let mut file: Vec<u16> = if let Some(app) = kestrel_safety::egress::system_app(target) {
        // Never allow the current directory or PATH to choose the executable.
        let mut path = vec![0u16; 32768];
        let written = unsafe {
            if app == "explorer.exe" {
                GetWindowsDirectoryW(Some(&mut path))
            } else {
                GetSystemDirectoryW(Some(&mut path))
            }
        } as usize;
        if written == 0 || written >= path.len() {
            return Err(tr!(
                "Cannot locate the Windows directory.",
                "Impossibile individuare la cartella di Windows."
            )
            .into());
        }
        path.truncate(written);
        path.extend(format!("\\{app}").encode_utf16());
        path
    } else if target.starts_with("https://") || target.starts_with("http://") {
        target.encode_utf16().collect()
    } else {
        return Err(tr!("The open command supports HTTP and HTTPS links, Notepad, Calculator, Paint and File Explorer.", "Il comando open supporta i collegamenti HTTP e HTTPS, Blocco note, Calcolatrice, Paint ed Esplora file.").into());
    };
    file.push(0);
    check_cancel(cancel)?;
    let res = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res.0 as isize) <= 32 {
        return Err(tr!(
            "Windows could not open the requested target.",
            "Windows non è riuscito ad aprire la destinazione richiesta."
        )
        .into());
    }
    Ok("opened target".into())
}
fn background_control(
    elements: &[UiElement],
    region: [f64; 4],
    x: f64,
    y: f64,
) -> Result<&UiElement, String> {
    let (x, y) = (x - region[0], y - region[1]);
    let mut controls = elements.iter().filter(|el| {
        probe::contains(el.rect, x, y) && !matches!(el.role.as_str(), "field" | "document")
    });
    let first = controls.next().ok_or(tr!(
        "No control can be activated at this point. Use press #N.",
        "Nessun controllo attivabile in questo punto. Usa press #N."
    ))?;
    if controls.next().is_some() {
        return Err(tr!(
            "Several controls overlap here. Use press #N.",
            "Più controlli si sovrappongono in questo punto. Usa press #N."
        )
        .into());
    }
    Ok(first)
}

pub(super) fn execute_action(
    action: &Action,
    mode: Mode,
    elements: &[UiElement],
    observation: &Observation,
    cancel: &AtomicBool,
) -> Result<String, String> {
    check_cancel(cancel)?;
    if mode.posts_nothing() {
        return Ok(format!("[{}] simulated", mode.as_str()));
    }
    if mode == Mode::Background && observation.private.is_none() {
        return Err(tr!(
            "Select a private app to use Background mode.",
            "Seleziona un’app privata per usare la modalità Background."
        )
        .into());
    }
    let element = |id: u32| {
        elements
            .iter()
            .find(|e| e.id == id)
            .ok_or(tr!("Unknown element ID", "ID elemento sconosciuto"))
    };
    match action {
        Action::Wait { ms } => {
            let mut remaining = (*ms).min(kestrel_protocol::parser::MAX_WAIT_MS);
            while remaining != 0 {
                check_cancel(cancel)?;
                let slice = remaining.min(20);
                std::thread::sleep(Duration::from_millis(slice));
                remaining -= slice;
            }
            return Ok("waited".into());
        }
        Action::Open { target } => {
            if observation.private.is_some() {
                return Err(tr!(
                    "Private mode blocks external targets.",
                    "La modalità privata blocca l’apertura di destinazioni esterne."
                )
                .into());
            }
            return open_safe(target, cancel);
        }
        Action::Focus { id } if mode == Mode::Drive => {
            return ax::act_on_element(element(*id)?, observation, None, true, cancel);
        }
        Action::ElPress { id } => {
            return ax::act_on_element(element(*id)?, observation, None, false, cancel);
        }
        Action::ElType { id, text } => {
            return ax::act_on_element(element(*id)?, observation, Some(text), false, cancel);
        }
        Action::Click { x, y } if mode == Mode::Background => {
            let el = background_control(elements, observation.region, *x, *y)?;
            return ax::act_on_element(el, observation, None, false, cancel);
        }
        Action::Type { text } if mode == Mode::Background => {
            let el = elements
                .iter()
                .find(|e| e.focused && e.role == "field")
                .ok_or(tr!("No editable field has focus. Use type #N to set a field’s value.", "Nessun campo modificabile ha il focus. Usa type #N per impostare il valore del campo."))?;
            return ax::act_on_element(el, observation, Some(text), false, cancel);
        }
        Action::Type { text } => validate_drive_text(text)?,
        _ if mode == Mode::Background => {
            return Err(tr!(
                "Background supports only press #N and type #N through UI Automation.",
                "Background supporta solo press #N e type #N tramite UI Automation."
            )
            .into());
        }
        _ => {}
    }
    let result = drive(action, observation, cancel);
    if result.is_err() {
        release_all();
    }
    result
}

fn drive(
    action: &Action,
    observation: &Observation,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let send = |batch: &[INPUT]| send_inputs(batch, cancel);
    let at = |x, y| move_to(checked_point(observation, x, y)?);
    let mouse = |flags| mouse_input(0, 0, 0, flags);
    if !matches!(action, Action::Release { .. }) {
        check_modifiers()?;
    }
    match action {
        Action::Move { x, y } => {
            send(&[at(*x, *y)?])?;
            Ok(format!("moved to ({x:.0}, {y:.0})"))
        }
        Action::Click { x, y } | Action::DoubleClick { x, y } | Action::RightClick { x, y } => {
            let (down, up) = if matches!(action, Action::RightClick { .. }) {
                (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
            } else {
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
            };
            let mut batch = vec![at(*x, *y)?, mouse(down), mouse(up)];
            if matches!(action, Action::DoubleClick { .. }) {
                batch.extend([mouse(down), mouse(up)]);
            }
            send(&batch)?;
            Ok(format!("clicked ({x:.0}, {y:.0})"))
        }
        Action::Drag { x1, y1, x2, y2 } => {
            checked_point(observation, *x2, *y2)?;
            send(&[at(*x1, *y1)?, mouse(MOUSEEVENTF_LEFTDOWN)])?;
            for step in 1..=8 {
                let t = step as f64 / 8.0;
                send(&[at(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t)?])?;
                std::thread::sleep(Duration::from_millis(12));
            }
            send(&[mouse(MOUSEEVENTF_LEFTUP)])?;
            Ok("dragged".into())
        }
        Action::Scroll { x, y, dx, dy } => {
            let point = match (x, y) {
                (Some(px), Some(py)) => checked_point(observation, *px, *py)?,
                (None, None) => scroll_point(observation)?,
                _ => {
                    return Err(tr!(
                        "For scroll, provide both coordinates or omit both.",
                        "Per scroll, specifica entrambe le coordinate oppure omettile entrambe."
                    )
                    .into());
                }
            };
            let mut batch = vec![move_to(point)?];
            for (amount, axis) in [(*dy, MOUSEEVENTF_WHEEL), (*dx, MOUSEEVENTF_HWHEEL)] {
                if !amount.is_finite() {
                    return Err(tr!(
                        "Invalid scroll amount",
                        "Distanza di scorrimento non valida"
                    )
                    .into());
                }
                let delta = (amount.clamp(-120., 120.) * 40.).round() as i32;
                if delta != 0 {
                    batch.push(mouse_input(0, 0, delta as u32, axis));
                }
            }
            send(&batch)?;
            Ok(format!("scrolled dx={dx:.0} dy={dy:.0}"))
        }
        Action::Type { text } => {
            let target = keyboard_target(observation, cancel)?;
            type_unicode_drive(text, target, cancel)?;
            Ok(format!("typed {} chars", text.chars().count()))
        }
        Action::Press { keys } => {
            let vks: Vec<VIRTUAL_KEY> = keys
                .iter()
                .map(|k| {
                    key_to_vk(k).ok_or_else(|| {
                        tr_format!("Unsupported key {k:?}", "Tasto {k:?} non supportato")
                    })
                })
                .collect::<Result<_, _>>()?;
            if vks.is_empty() || vks.len() > 8 {
                return Err(tr!(
                    "Invalid key combination",
                    "Combinazione di tasti non valida"
                )
                .into());
            }
            keyboard_target(observation, cancel)?;
            send(&key_sequence(&vks))?;
            Ok(format!("pressed {}", keys.join("+")))
        }
        Action::Hold { key, .. } => {
            if key == "mouse" {
                let (x, y) = probe::cursor_pos();
                checked_point(observation, x, y)?;
                send(&[mouse(MOUSEEVENTF_LEFTDOWN)])?;
            } else {
                let vk = key_to_vk(key).ok_or(tr!("Unsupported key", "Tasto non supportato"))?;
                keyboard_target(observation, cancel)?;
                send(&[key_input(vk, 0, KEYBD_EVENT_FLAGS(0))])?;
            }
            Ok(format!("holding {key}"))
        }
        Action::Release { key } => {
            if key == "all" {
                release_all();
            } else {
                let button = if key == "mouse" {
                    Held::Left
                } else {
                    Held::Key(
                        key_to_vk(key).ok_or(tr!("Unsupported key", "Tasto non supportato"))?,
                        0,
                    )
                };
                let mut held = HELD.lock().unwrap();
                if held.contains(&button) {
                    send_batch(&[button.up()], &mut held)?;
                }
            }
            Ok(format!("released {key}"))
        }
        _ => Err(tr!(
            "Unsupported Windows action",
            "Azione non supportata su Windows"
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_uses_visible_portion_of_observed_window() {
        let screen = [-1920., 0., 1920., 1080.];
        assert_eq!(
            intersection_center(screen, [-100., 10., 800., 500.]),
            Some((-50.5, 259.5))
        );
        assert!(intersection_center(screen, [0., 10., 500., 300.]).is_none());
    }

    #[test]
    fn screen_coordinates_round_trip_on_negative_origin_display() {
        let span = 5760;
        for x in -1920..3840 {
            let norm = abs_axis(x, -1920, span).unwrap();
            assert_eq!(norm * span / 65536 - 1920, x);
        }
        assert!(abs_axis(3840, -1920, span).is_err());
    }

    #[test]
    fn only_sent_down_events_need_cleanup_on_partial_send() {
        let mut held = Vec::new();
        let chord = key_sequence(&[VK_CONTROL, VK_RSHIFT, VK_RIGHT]);
        for event in &chord[..3] {
            track(&mut held, event);
        }
        assert_eq!(held.len(), 3);
        assert!(unsafe { chord[2].Anonymous.ki.dwFlags }.contains(KEYEVENTF_EXTENDEDKEY));
        for event in &chord[3..] {
            track(&mut held, event);
        }
        assert!(held.is_empty());
        track(&mut held, &mouse_input(0, 0, 0, MOUSEEVENTF_RIGHTDOWN));
        assert_eq!(held, vec![Held::Right]);
        track(&mut held, &Held::Right.up());
        assert!(held.is_empty());
    }

    #[test]
    fn drive_text_rejects_all_control_keys_before_any_input_or_focus_change() {
        let observation = Observation {
            region: [0., 0., 800., 600.],
            private: None,
            active: None,
            windows: vec![],
            masks: vec![],
        };
        assert!(validate_drive_text("Una riga · 🎤").is_ok());
        for separator in ["\t", "\r", "\n", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
            let action = Action::Type {
                text: format!("prima{separator}dopo"),
            };
            let err = execute_action(
                &action,
                Mode::Drive,
                &[],
                &observation,
                &AtomicBool::new(false),
            )
            .unwrap_err();
            assert!(err.contains(tr!("separate actions", "azioni separate")));
        }
    }

    #[test]
    fn observed_top_window_cannot_be_substituted_by_a_window_underneath() {
        let token = |hwnd| {
            WindowToken::from_window(&kestrel_protocol::WindowSummary {
                hwnd,
                pid: 2,
                start_time: 42,
                exe_name: "test.exe".into(),
                title: "test".into(),
                rect: [0.; 4],
                sensitive: false,
            })
            .unwrap()
        };
        let stack = [
            (token(1), [-50., 5., 60., 80.]),
            (token(2), [-90., 0., 100., 100.]),
        ];
        let overlap = POINT { x: -40, y: 30 };
        assert_eq!(observed_hit(&stack, overlap, 1).unwrap(), token(1));
        assert!(observed_hit(&stack, overlap, 2).is_err());
        assert!(observed_hit(&stack, overlap, 3).is_err());
        assert_eq!(
            observed_hit(&stack, POINT { x: -60, y: 30 }, 2).unwrap(),
            token(2)
        );
        assert!(observed_hit(&stack, POINT { x: 10, y: 30 }, 2).is_err());
    }

    #[test]
    fn unicode_events_are_balanced_even_for_surrogate_pairs() {
        let pair = typed_char('🎤');
        assert_eq!(pair.len(), 4);
        let mut held = Vec::new();
        for input in pair {
            track(&mut held, &input);
        }
        assert!(held.is_empty());
    }

    #[test]
    fn windows_key_map_preserves_f_and_sided_modifiers() {
        assert_eq!(key_to_vk("f"), Some(VIRTUAL_KEY(0x46)));
        assert_eq!(key_to_vk("f1"), Some(VK_F1));
        assert_eq!(key_to_vk("rightcontrol"), Some(VK_RCONTROL));
        assert_eq!(key_to_vk("right"), Some(VK_RIGHT));
    }

    #[test]
    fn background_hit_test_uses_capture_origin_and_requires_unambiguous_target() {
        let el = UiElement {
            id: 1,
            name: "test".into(),
            role: "button".into(),
            rect: [100., 25., 45., 20.],
            dialog: None,
            focused: false,
        };
        let r = [-800., 40., 500., 300.];
        assert!(background_control(std::slice::from_ref(&el), r, -680., 75.).is_ok());
        assert!(background_control(std::slice::from_ref(&el), r, 120., 35.).is_err());
        assert!(background_control(&[el.clone(), el], r, -680., 75.).is_err());
    }

    #[test]
    fn cancellation_and_missing_target_prevent_any_dispatch() {
        let observation = Observation {
            region: [0., 0., 800., 600.],
            private: None,
            active: None,
            windows: vec![],
            masks: vec![],
        };
        let action = Action::Click { x: 1., y: 1. };
        assert!(
            execute_action(
                &action,
                Mode::Drive,
                &[],
                &observation,
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert!(
            execute_action(
                &action,
                Mode::Background,
                &[],
                &observation,
                &AtomicBool::new(false)
            )
            .is_err()
        );
        assert!(
            execute_action(
                &action,
                Mode::Guide,
                &[],
                &observation,
                &AtomicBool::new(false)
            )
            .is_ok()
        );
        assert!(
            execute_action(
                &action,
                Mode::DryRun,
                &[],
                &observation,
                &AtomicBool::new(false)
            )
            .is_ok()
        );
    }
}
