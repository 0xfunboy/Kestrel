//! Narrow, local Windows action. Neither window titles nor keyboard focus
//! identify a browser, and the request never follows a dialog or a new window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kestrel_protocol::{DisplayInfo, ProcessIdentity, WindowSummary, tr, tr_format};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetLastActivePopup, GetWindowLongW,
    GetWindowTextLengthW, IsWindow, PostMessageW, WM_CLOSE, WS_CAPTION, WS_EX_DLGMODALFRAME,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_SYSMENU,
};

use super::probe::{self, WindowToken};
use crate::Browser;

fn changed() -> &'static str {
    tr!(
        "The browser window changed. Close request cancelled.",
        "La finestra del browser è cambiata. Chiusura annullata."
    )
}

impl Browser {
    fn matches_executable(self, name: &str) -> bool {
        let expected = match self {
            Self::Opera => "opera.exe",
            Self::Edge => "msedge.exe",
            Self::Chrome => "chrome.exe",
            Self::Firefox => "firefox.exe",
            Self::Brave => "brave.exe",
        };
        name.eq_ignore_ascii_case(expected)
    }
}

fn running(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err(tr!(
            "Browser close request cancelled.",
            "Chiusura del browser annullata."
        )
        .into());
    }
    Ok(())
}

// GetWindowRect includes invisible resize borders. A few pixels on another
// monitor must not make a maximized window a candidate there too.
fn area([x, y, w, h]: [f64; 4], display: &DisplayInfo) -> f64 {
    let left = f64::from(display.origin_x);
    let top = f64::from(display.origin_y);
    let right = left + f64::from(display.width);
    let bottom = top + f64::from(display.height);
    ((x + w).min(right) - x.max(left)).max(0.) * ((y + h).min(bottom) - y.max(top)).max(0.)
}

fn select(
    browser: Browser,
    windows: &[WindowSummary],
    displays: &[DisplayInfo],
    display_id: u32,
    private_target: Option<&ProcessIdentity>,
) -> Result<WindowToken, String> {
    let display = displays.iter().find(|display| display.id == display_id);
    if private_target.is_none() && display.is_none() {
        return Err(tr!(
            "The selected display is unavailable.",
            "Lo schermo selezionato non è disponibile."
        )
        .into());
    }
    let mut candidates = windows.iter().filter_map(|window| {
        if !browser.matches_executable(&window.exe_name) {
            return None;
        }
        let token = WindowToken::from_window(window)?;
        if let Some(target) = private_target {
            return token.matches(target).then_some(token);
        }
        let overlap = area(window.rect, display?);
        (overlap > 0.
            && displays
                .iter()
                .all(|other| other.id == display_id || area(window.rect, other) < overlap))
        .then_some(token)
    });
    let name = browser.name();
    let candidate = candidates.next().ok_or_else(|| {
        tr_format!(
            "No visible {name} window could be identified in the current selection.",
            "Nessuna finestra di {name} visibile e identificabile nella selezione corrente."
        )
    })?;
    if candidates.next().is_some() {
        return Err(tr_format!(
            "Several {name} windows match. Leave only the window you want to close visible.",
            "Più finestre di {name} nella selezione. Lascia visibile solo quella da chiudere."
        ));
    }
    Ok(candidate)
}

fn resolve(
    browser: Browser,
    display_id: u32,
    private_target: Option<&ProcessIdentity>,
) -> Result<WindowToken, String> {
    // Enumerate without reading any titles, restricted to the selected PID
    // in private mode. Ask only whether a browser window has a caption.
    let mut windows =
        probe::visible_windows(false, private_target.map(|t| t.pid)).map_err(|_| {
            tr!(
                "Cannot verify the browser windows.",
                "Impossibile verificare le finestre del browser."
            )
        })?;
    windows.retain(|w| {
        browser.matches_executable(&w.exe_name)
            && w.rect[2] >= 24.
            && w.rect[3] >= 24.
            && unsafe { GetWindowTextLengthW(HWND(w.hwnd as *mut _)) > 0 }
    });
    select(
        browser,
        &windows,
        &probe::displays(),
        display_id,
        private_target,
    )
}

fn is_main_window(window: HWND) -> bool {
    unsafe {
        let style = GetWindowLongW(window, GWL_STYLE) as u32;
        let extended = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        let required = (WS_CAPTION | WS_SYSMENU).0;
        let excluded = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_DLGMODALFRAME).0;
        style & required == required
            && extended & excluded == 0
            && GetAncestor(window, GA_ROOTOWNER) == window
            && GetLastActivePopup(window) == window
            && IsWindowEnabled(window).as_bool()
    }
}

pub(super) fn close(
    browser: Browser,
    display_id: u32,
    private_target: Option<&ProcessIdentity>,
    cancel: &AtomicBool,
) -> Result<String, String> {
    running(cancel)?;
    let token = resolve(browser, display_id, private_target)?;
    running(cancel)?;
    if resolve(browser, display_id, private_target)? != token {
        return Err(changed().into());
    }
    request_close(browser, token, cancel)
}

fn request_close(
    browser: Browser,
    token: WindowToken,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let name = browser.name();
    let window = token.handle();
    let image = probe::process_image_path(token.pid).ok_or(changed())?;
    #[cfg(not(test))]
    if !image
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|file| browser.matches_executable(file))
    {
        return Err(changed().into());
    }
    // No unit-test binary can send WM_CLOSE to a real browser.
    #[cfg(test)]
    if Some(image) != probe::process_image_path(probe::current_pid())
        || probe::window_title(window) != super::fixture::CLOSE_TITLE
    {
        return Err("Destinazione di prova non valida.".into());
    }
    if !is_main_window(window) {
        return Err(tr_format!(
            "Check the main {name} window and any open dialogs before trying again.",
            "Controlla la finestra principale di {name} ed eventuali dialoghi aperti prima di riprovare."
        ));
    }
    token.verify().map_err(|_| changed())?;
    running(cancel)?;
    // Post once. A browser may show its own save/exit prompt. Never confirm
    // it, retry, send global keys, or interpret a queued message as success.
    unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|_| {
        tr_format!(
            "Windows rejected the request to close {name}.",
            "Windows ha rifiutato la richiesta di chiusura di {name}."
        )
    })?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if !unsafe { IsWindow(Some(window)).as_bool() } {
            return Ok(tr_format!(
                "The {name} window closed.",
                "La finestra di {name} è stata chiusa."
            ));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(tr_format!(
                "Kestrel asked {name} to close. Verification was interrupted.",
                "Richiesta di chiusura inviata a {name}. Verifica interrotta."
            ));
        }
        if Instant::now() >= deadline {
            return Err(tr_format!(
                "Kestrel asked {name} to close but could not verify the result. Check for a confirmation prompt.",
                "Chiusura richiesta a {name} ma non verificata. Controlla se è in attesa di conferma."
            ));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[cfg(test)]
pub(super) fn close_fixture(token: WindowToken, cancel: &AtomicBool) -> Result<String, String> {
    request_close(Browser::Opera, token, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn displays() -> [DisplayInfo; 2] {
        [1, 2].map(|id| DisplayInfo {
            id,
            primary: id == 1,
            origin_x: if id == 1 { 0 } else { -1920 },
            origin_y: 0,
            width: 1920,
            height: 1080,
            scale: 1.,
        })
    }

    fn window(hwnd: isize) -> WindowSummary {
        WindowSummary {
            hwnd,
            pid: 19,
            start_time: 42,
            exe_name: "Opera.EXE".into(),
            title: "Opera".into(),
            rect: [-8., -8., 1936., 1096.],
            sensitive: false,
        }
    }

    #[test]
    fn browser_identity_uses_only_an_exact_executable_basename() {
        let cases = [
            (Browser::Opera, "Opera", "opera.exe"),
            (Browser::Edge, "Edge", "msedge.exe"),
            (Browser::Chrome, "Chrome", "chrome.exe"),
            (Browser::Firefox, "Firefox", "firefox.exe"),
            (Browser::Brave, "Brave", "brave.exe"),
        ];
        let windows = cases.map(|(browser, _, exe)| {
            let mut item = window(1);
            item.exe_name = exe.to_ascii_uppercase();
            item.hwnd = browser as isize + 10;
            item
        });
        for (browser, name, _) in cases {
            assert_eq!(browser.name(), name);
            let token = select(browser, &windows, &displays(), 1, None).unwrap();
            assert_eq!(token.hwnd, browser as isize + 10);
            for other in [
                "msedgewebview2.exe",
                "chrome_proxy.exe",
                "opera.exe.old",
                "firefox",
                "mybrave.exe",
            ] {
                assert!(!browser.matches_executable(other));
            }
        }
    }

    #[test]
    fn exact_image_and_one_unambiguous_window_are_required() {
        let select =
            |windows: &[WindowSummary]| select(Browser::Opera, windows, &displays(), 1, None);
        let mut other = window(12);
        other.exe_name = "not-opera.exe".into();
        assert!(select(&[other.clone()]).is_err());
        assert_eq!(select(&[other, window(22)]).unwrap().hwnd, 22);
        assert!(select(&[window(22), window(23)]).is_err());
        let mut masked = window(24);
        masked.sensitive = true;
        assert!(select(&[masked]).is_err());
        assert!(select(&[window(0)]).is_err());
    }

    #[test]
    fn no_cross_display_selection_from_resize_border_or_tie() {
        let select =
            |windows: &[WindowSummary], id| select(Browser::Opera, windows, &displays(), id, None);
        assert!(select(&[window(1)], 2).is_err());
        assert!(select(&[window(1)], 99).is_err());
        let mut side = window(2);
        side.rect = [-300., 200., 600., 300.];
        assert!(select(&[side.clone()], 1).is_err());
        side.rect[0] = -800.;
        assert_eq!(select(&[window(1), side], 2).unwrap().hwnd, 2);
    }

    #[test]
    fn private_process_must_match_exactly_and_have_only_one_window() {
        let target = ProcessIdentity {
            pid: 19,
            start_time: 42,
        };
        let mut other = window(30);
        other.pid = 20;
        let mut stale = window(31);
        stale.start_time += 1;
        let private =
            |windows: &[WindowSummary]| select(Browser::Opera, windows, &[], 0, Some(&target));
        assert!(private(&[other.clone(), stale.clone()]).is_err());
        assert_eq!(private(&[other, stale, window(32)]).unwrap().hwnd, 32);
        assert!(private(&[window(32), window(33)]).is_err());
    }

    #[test]
    fn cancellation_precedes_window_lookup() {
        assert!(
            close(Browser::Opera, 1, None, &AtomicBool::new(true))
                .unwrap_err()
                .contains(tr!("cancelled", "annullata"))
        );
    }
}
