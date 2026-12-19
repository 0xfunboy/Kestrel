//! Win32 integration for egui windows. Coordinates at this boundary are physical pixels.
use super::*;
use kestrel_platform::{MonitorEvent, start_monitor};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    System::Threading::GetCurrentThreadId,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};
pub(super) fn init_dpi() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}
pub(super) fn message(text: &str) {
    #[cfg(windows)]
    unsafe {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::w!("Kestrel"),
            0,
        );
    }
    #[cfg(not(windows))]
    eprintln!("{text}");
}

/// Keep the kernel handle until process exit. Never install two sets of hooks.
pub(super) fn first_instance() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let handle = CreateMutexW(
            std::ptr::null(),
            0,
            windows_sys::w!("Local\\xyz.airewardrop.kestrel.desktop"),
        );
        if handle.is_null() {
            message(tr!(
                "Could not check if Kestrel is already running.",
                "Impossibile inizializzare il controllo di istanza."
            ));
            return false;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            message(tr!(
                "Kestrel is already running. Open the bar from the notification area.",
                "Kestrel è già in esecuzione. Apri la barra dall'area di notifica."
            ));
            return false;
        }
    }
    true
}

fn card_position(
    [left, top, right, bottom]: [i32; 4],
    [width, height]: [i32; 2],
    (x, y): (i32, i32),
    [(ax, ay), (bx, by)]: [(i32, i32); 2],
) -> (i32, i32) {
    let max_x = right - width;
    let max_y = bottom - height;
    let current = (x.clamp(left, max_x), y.clamp(top, max_y));
    let clear = |&(x, y): &(i32, i32)| {
        ax.max(bx) < x || ax.min(bx) >= x + width || ay.max(by) < y || ay.min(by) >= y + height
    };
    [
        current,
        (current.0, top),
        (current.0, max_y),
        (left, current.1),
        (max_x, current.1),
    ]
    .into_iter()
    .find(clear)
    .unwrap_or(current)
}

#[test]
fn confirmation_clears_the_pointer_path_even_on_a_secondary_display() {
    let work = [-1600, -100, 0, 900];
    let card = [990, 450];
    let pos = (-1295, 438);
    assert_eq!(
        card_position(work, card, pos, [(-700, 840); 2]),
        (-1295, -100)
    );
    assert_eq!(
        card_position(work, card, pos, [(-700, 480); 2]),
        (-1295, -100)
    );
    assert_eq!(
        card_position(work, card, pos, [(-700, 500), (-300, 700)]),
        (-1295, -100)
    );
    assert_eq!(card_position(work, card, pos, [(100, 840); 2]), pos);
    assert_eq!(
        card_position(work, card, (-1295, -100), [(-700, 0); 2]),
        (-1295, 450)
    );
}

fn install_monitor(state: Shared) {
    kestrel_platform::activate_ptt(state.session.lock().unwrap().ptt_available());
    let emergency = Arc::new(AtomicBool::new(false));
    let mut events = match start_monitor(emergency.clone()) {
        Ok(events) => events,
        Err(e) => {
            state.error(e);
            return;
        }
    };
    state.monitor_available.store(true, Ordering::Release);
    tokio::spawn(async move {
        loop {
            let event = events.recv().await;
            if emergency.swap(false, Ordering::SeqCst)
                && !matches!(event, Ok(MonitorEvent::KillSwitch))
            {
                session::stop(&state);
                events = events.resubscribe();
                continue;
            }
            match event {
                Ok(MonitorEvent::KillSwitch) => session::stop(&state),
                Ok(MonitorEvent::UserTakeover) => session::takeover(&state),
                Ok(MonitorEvent::PttDown) => {
                    let enabled = state.session.lock().unwrap().ptt_available();
                    if enabled && let Err(e) = session::begin_ptt(&state) {
                        state.error(e);
                    }
                }
                Ok(MonitorEvent::PttUp) => session::end_ptt(&state),
                Err(RecvError::Lagged(_)) => {
                    // A missed PTT-up or stop must never leave the mic running.
                    session::stop(&state);
                    events = events.resubscribe();
                }
                Err(RecvError::Closed) => {
                    state.monitor_available.store(false, Ordering::Release);
                    session::stop(&state);
                    state.error(
                        tr!(
                            "Shortcuts disconnected. Restart Kestrel.",
                            "Scorciatoie disconnesse. Riavvia Kestrel."
                        )
                        .into(),
                    );
                    break;
                }
            }
        }
    });
}

pub(super) fn position_overlay(state: &Shared, display: u32) -> Result<(), String> {
    let mon = state
        .engine
        .displays()
        .into_iter()
        .find(|m| m.id == display)
        .ok_or(tr!(
            "The selected display is unavailable.",
            "Lo schermo selezionato non è disponibile."
        ))?;
    state
        .overlay
        .send(Overlay::Display(mon))
        .map_err(|_| tr!("Overlay unavailable", "Overlay non disponibile").into())
}

pub(super) fn protect(hwnd: HWND) -> Result<(), String> {
    let mut actual = 0;
    if hwnd.is_null()
        || unsafe {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0
                || GetWindowDisplayAffinity(hwnd, &mut actual) == 0
                || actual != WDA_EXCLUDEFROMCAPTURE
        }
    {
        return Err(tr!(
            "Windows could not protect this window from capture.",
            "Windows non ha potuto proteggere questa finestra dalla cattura."
        )
        .into());
    }
    Ok(())
}

// eframe exposes the root handle directly. Identify the secondary viewport on
// this thread alone, before painting settings or accepting any credentials.
pub(super) fn protect_settings(root: isize) -> Result<isize, String> {
    struct Search {
        root: isize,
        found: isize,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        let data = unsafe { &mut *(param as *mut Search) };
        if hwnd as isize != data.root {
            let mut title = [0u16; 128];
            let n = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
            if n > 0 && String::from_utf16_lossy(&title[..n as usize]).starts_with("Kestrel — ") {
                data.found = hwnd as isize;
                return 0;
            }
        }
        1
    }
    let mut data = Search { root, found: 0 };
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(visit),
            &mut data as *mut Search as isize,
        );
    }
    protect(data.found as HWND)?;
    Ok(data.found)
}

fn window(state: &Shared) -> HWND {
    state.hud.load(Ordering::Acquire) as HWND
}
pub(super) fn show(state: &Shared, on: bool) {
    unsafe {
        ShowWindowAsync(window(state), if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
pub(super) fn topmost(state: &Shared, on: bool) {
    unsafe {
        SetWindowPos(
            window(state),
            if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub(super) fn size_bar(state: &Shared, height: i32, initial: bool) -> Result<(), String> {
    layout(state, Some(height), initial, None, false)
}
pub(super) fn prepare_confirmation(state: &Shared, path: [(i32, i32); 2]) -> Result<(), String> {
    layout(state, None, false, Some(path), true)
}
pub(super) fn prepare_pointer(state: &Shared, path: [(i32, i32); 2]) -> Result<(), String> {
    layout(state, None, false, Some(path), false)
}

fn layout(
    state: &Shared,
    height: Option<i32>,
    initial: bool,
    path: Option<[(i32, i32); 2]>,
    reserve_card: bool,
) -> Result<(), String> {
    let hwnd = window(state);
    let error = tr!(
        "Could not position the bar safely.",
        "Impossibile posizionare la barra in sicurezza."
    );
    let mut r = RECT::default();
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if hwnd.is_null()
        || unsafe {
            GetWindowRect(hwnd, &mut r) == 0
                || GetMonitorInfoW(
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                ) == 0
        }
    {
        return Err(error.into());
    }
    let work = monitor.rcWork;
    let bounds = [work.left, work.top, work.right, work.bottom];
    let dpi = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
    let px = |v: i32| (v as f32 * dpi).round() as i32;
    let w = px(708).min(work.right - work.left);
    let h = height
        .map_or(r.bottom - r.top, px)
        .min(work.bottom - work.top);
    let anchor = if initial {
        ((work.left + work.right - w) / 2, work.bottom - px(14))
    } else {
        (r.left, r.bottom)
    };
    let clearance = if reserve_card {
        px(326).min(work.bottom - work.top).max(h)
    } else {
        h
    };
    let mut pos = (
        anchor.0.clamp(work.left, work.right - w),
        (anchor.1 - clearance).clamp(work.top, work.bottom - clearance),
    );
    if let Some(line) = path {
        pos = card_position(bounds, [w, clearance], pos, line);
        let [(ax, ay), (bx, by)] = line;
        // A small display may have no room to move a full confirmation
        // card out of the way. It shrinks before authorization is delivered.
        // Check the actual bar again immediately before dispatch.
        if !reserve_card
            && ax.max(bx) >= pos.0
            && ax.min(bx) < pos.0 + w
            && ay.max(by) >= pos.1
            && ay.min(by) < pos.1 + clearance
        {
            return Err(error.into());
        }
    }
    if unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            pos.0,
            pos.1 + clearance - h,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    } == 0
    {
        return Err(error.into());
    }
    Ok(())
}

pub(super) fn listen(state: &Shared, tray: mpsc::Receiver<native::TrayEvent>) {
    install_monitor(state.clone());
    let app = Arc::downgrade(state);
    std::thread::spawn(move || {
        while let Ok(event) = tray.recv() {
            let Some(state) = app.upgrade() else { break };
            if event == native::TrayEvent::Stop {
                session::stop(&state);
                continue;
            }
            if event == native::TrayEvent::Quit {
                session::stop(&state);
            }
            show(&state, true);
            if !state.send(UiEvent::Tray(event)) {
                break;
            }
        }
    });
    let app = Arc::downgrade(state);
    tokio::spawn(async move {
        let mut last = None;
        let mut change = std::time::Instant::now();
        loop {
            let Some(state) = app.upgrade() else { break };
            let enabled = state.session.lock().unwrap().config.avatar_follow_cursor;
            let position = enabled.then(|| {
                let (x, y) = state.engine.cursor_pos();
                (x.round() as i32, y.round() as i32)
            });
            if last != Some(position) || change.elapsed() > Duration::from_secs(2) {
                if state.overlay.send(Overlay::Cursor(position)).is_err() {
                    state.capture_protected.store(false, Ordering::Release);
                    session::stop(&state);
                    state.error(
                        tr!(
                            "The overlay stopped. Restart Kestrel.",
                            "L’overlay si è fermato. Riavvia Kestrel."
                        )
                        .into(),
                    );
                    break;
                }
                last = Some(position);
                change = std::time::Instant::now();
            }
            drop(state);
            let delay = if !enabled {
                150
            } else if change.elapsed() > Duration::from_millis(250) {
                32
            } else {
                15
            };
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
    });
}
