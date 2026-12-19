//! Opt-in Windows integration test. Only the child fixture's HWND is captured.
//! cargo test -p kestrel-platform --lib windows::fixture::private_window -- --ignored --exact
//! For the foreground test, explicitly select windows::fixture::drive_window
//! instead. It uses real input. Keep the keyboard and mouse idle throughout.

use std::cell::Cell;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetFocus, SetFocus, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::*;

const CHILD: &str = "KESTREL_TEST_WINDOW";
const TITLE: &str = "Kestrel UIA test";
const RESULT: &str = "Kestrel fixture OK";
pub(super) const CLOSE_TITLE: &str = "Kestrel WM_CLOSE test";

fn physical_pixels() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[test]
#[ignore = "helper process for private_window, drive_window and close_window"]
fn child_window() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    // A hard timeout covers a parent crash or a hung UIA provider.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(35));
        std::process::exit(2);
    });
    physical_pixels();
    if std::env::var(CHILD).as_deref() == Ok("drive") {
        return drive_dialog();
    }
    if std::env::var(CHILD).as_deref() == Ok("close") {
        return close_dialog();
    }
    unsafe {
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("#32770"),
            w!("Kestrel UIA test"),
            WS_POPUP | WS_CAPTION,
            12,
            12,
            240,
            136,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let style = WS_CHILD | WS_VISIBLE | WS_BORDER;
        let field = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!("Synthetic"),
            style,
            12,
            12,
            205,
            30,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!("fixture"),
            style | WINDOW_STYLE(ES_PASSWORD as u32),
            12,
            56,
            205,
            30,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        assert_ne!(SetTimer(Some(window), 1, 25, None), 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_TIMER && probe::window_title(field) == RESULT {
                DestroyWindow(window).unwrap();
                return;
            }
            DispatchMessageW(&msg);
        }
    }
    panic!("fixture closed before receiving the expected UIA edit");
}

// Non-activating top-level fixture. The child succeeds only after seeing the
// actual WM_CLOSE and letting the default window procedure destroy the HWND.
fn close_dialog() {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("STATIC"),
            w!("Kestrel WM_CLOSE test"),
            WS_OVERLAPPEDWINDOW,
            32,
            100,
            260,
            110,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == window && msg.message == WM_CLOSE {
                DefWindowProcW(window, msg.message, msg.wParam, msg.lParam);
                assert!(!IsWindow(Some(window)).as_bool());
                return;
            }
            DispatchMessageW(&msg);
        }
    }
    panic!("fixture closed without WM_CLOSE");
}

#[test]
#[ignore = "sends one WM_CLOSE only to a non-activating test child, no input or capture"]
fn close_window() {
    let (mut child, target, dialog, deadline) = launch_fixture("close", CLOSE_TITLE);
    let token = probe::WindowToken::from_window(&dialog).unwrap();
    assert!(token.matches(&target));
    assert!(browser::close_fixture(token, &AtomicBool::new(true)).is_err());
    token.verify().unwrap();
    browser::close_fixture(token, &AtomicBool::new(false)).unwrap();
    loop {
        assert!(Instant::now() < deadline, "test child did not exit");
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success(), "fixture did not observe WM_CLOSE");
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

struct Fixture(Child);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch_fixture(mode: &str, title: &str) -> (Fixture, ProcessIdentity, WindowSummary, Instant) {
    physical_pixels();
    let mut child = Fixture(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "windows::fixture::child_window",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let pid = child.0.id();
    let start_time = probe::process_start_time(pid).unwrap();
    let target = ProcessIdentity { pid, start_time };
    let deadline = Instant::now() + Duration::from_secs(28);
    let dialog = loop {
        assert!(Instant::now() < deadline, "test dialog startup timed out");
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "test child terminated"
        );
        if let Some(window) = probe::visible_windows(true, Some(pid))
            .unwrap()
            .into_iter()
            .find(|win| win.title == title && win.start_time == start_time)
        {
            break window;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    (child, target, dialog, deadline)
}

#[test]
#[ignore = "requires an interactive Windows desktop, creates one non-activating test dialog"]
fn private_window() {
    let (mut child, target, dialog, deadline) = launch_fixture("private", TITLE);
    let engine = WindowsEngine {
        capture: Mutex::default(),
    };
    // Invalid display ID is deliberate. No screen fallback is possible.
    let frame = engine.capture(u32::MAX, Some(&target), 512, 92).unwrap();
    assert_eq!(frame.region, dialog.rect);
    let observed = engine.observed().unwrap();
    assert_eq!(observed.active.unwrap().hwnd, dialog.hwnd);
    assert_eq!(
        frame.masked_regions, 1,
        "expected exactly one native password field"
    );
    let [x, y, w, h] = observed.masks[0];
    let image = image::load_from_memory(&frame.jpeg).unwrap().to_luma8();
    let center = |x: f64, y: f64| {
        image.get_pixel((x - frame.region[0]) as u32, (y - frame.region[1]) as u32)[0]
    };
    assert!(
        center(x + w * 0.5, y + h * 0.5) <= 5,
        "password region not masked"
    );
    assert!(
        image.pixels().any(|p| p[0] > 64),
        "PrintWindow returned a blank frame"
    );
    let elements = engine.elements(Some(&target), frame.region);
    let fields = elements
        .iter()
        .filter(|el| el.role == "field")
        .collect::<Vec<_>>();
    assert_eq!(
        fields.len(),
        1,
        "only the ordinary edit control may be exposed"
    );
    let action = Action::ElType {
        id: fields[0].id,
        text: RESULT.to_string(),
    };
    let cancel = AtomicBool::new(false);
    let stale = ProcessIdentity {
        pid: target.pid,
        start_time: target.start_time + 1,
    };
    assert!(
        engine
            .execute_checked(
                &action,
                Mode::Background,
                Some(&stale),
                &elements,
                frame.region,
                &cancel
            )
            .is_err()
    );
    engine
        .execute_checked(
            &action,
            Mode::Background,
            Some(&target),
            &elements,
            frame.region,
            &cancel,
        )
        .unwrap();
    loop {
        assert!(
            Instant::now() < deadline,
            "background edit was not delivered"
        );
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(
                status.success(),
                "fixture did not observe the expected text"
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}
const DRIVE_TITLE: &str = "Kestrel Drive test";
const CLICKED: &str = "Kestrel Drive clicked";
const EDIT_ID: i32 = 201;
const DRIVE_TEXT: &str = "Kestrel città 42";

fn midpoint([x, y, w, h]: [f64; 4]) -> POINT {
    POINT {
        x: (x + w / 2.).floor() as i32,
        y: (y + h / 2.).floor() as i32,
    }
}

fn cursor() -> Result<POINT, String> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.map_err(|e| e.to_string())?;
    Ok(pt)
}

// The child verifies receipt using its private message pump, independent of
// the SendInput count returned to the parent. The watchdog also applies here.
fn drive_dialog() {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("#32770"),
            w!("Kestrel Drive startup"),
            WS_POPUP | WS_CAPTION,
            48,
            48,
            360,
            150,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let field = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP,
            20,
            20,
            300,
            36,
            Some(window),
            Some(HMENU(EDIT_ID as *mut _)),
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        if GetForegroundWindow() != window {
            let _ = SetForegroundWindow(window);
        }
        // Windows may require the tester to explicitly activate the app.
        // Do not publish the ready title or allow input before activation.
        assert_ne!(SetTimer(Some(window), 1, 25, None), 0);
        let mut msg = MSG::default();
        while GetForegroundWindow() != window && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        assert_eq!(
            GetForegroundWindow(),
            window,
            "Windows refused fixture activation"
        );
        let _ = SetFocus(Some(field));
        assert_eq!(GetFocus(), field, "fixture edit not focused");
        let point = midpoint(probe::window_rect(field).unwrap());
        SetWindowTextW(window, w!("Kestrel Drive test")).unwrap();
        let mut clicked = false;
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_LBUTTONDOWN {
                assert!(!clicked);
                assert_eq!(GetMessageExtraInfo().0 as usize, input::EVENT_TAG);
                assert_eq!(msg.hwnd, field);
                assert_eq!(msg.pt, point);
                assert_eq!(cursor().unwrap(), point);
                clicked = true;
                SetWindowTextW(window, w!("Kestrel Drive clicked")).unwrap();
            }
            if msg.message == WM_TIMER {
                assert_eq!(GetForegroundWindow(), window, "fixture lost foreground");
                assert_eq!(GetFocus(), field, "fixture lost keyboard focus");
                if clicked && probe::window_title(field) == DRIVE_TEXT {
                    DestroyWindow(window).unwrap();
                    return;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    panic!("fixture closed before receiving the tagged click and exact text");
}

#[derive(Clone, Copy)]
struct DriveScope {
    token: probe::WindowToken,
    region: [f64; 4],
    field: HWND,
    field_rect: [f64; 4],
    cursor: POINT,
}

thread_local! {
    static DRIVE: Cell<Option<DriveScope>> = const { Cell::new(None) };
}

/// Compiled only in tests. Called at each batch boundary, including every
/// character, so a change after the initial preflight aborts the test.
pub(super) fn check_dispatch() -> Result<(), String> {
    let scope = DRIVE
        .get()
        .ok_or("real input outside the Drive fixture is disabled")?;
    let token = scope.token;
    if token.verify()? != scope.region || !token.is_foreground() {
        return Err("fixture identity, location or foreground changed".into());
    }
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut pid = 0;
    let point = midpoint(scope.field_rect);
    unsafe {
        GetGUIThreadInfo(0, &mut info).map_err(|_| "fixture focus unavailable")?;
        GetWindowThreadProcessId(scope.field, Some(&mut pid));
        if pid != token.pid
            || info.hwndActive != token.handle()
            || info.hwndFocus != scope.field
            || GetDlgItem(Some(token.handle()), EDIT_ID).ok() != Some(scope.field)
            || probe::window_rect(scope.field) != Some(scope.field_rect)
            || WindowFromPoint(point) != scope.field
            || cursor()? != scope.cursor
            || [VK_LBUTTON, VK_MBUTTON, VK_RBUTTON]
                .iter()
                .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
        {
            return Err("fixture point, focus or mouse state changed".into());
        }
    }
    Ok(())
}

struct RestoreCursor {
    previous: POINT,
    injected: POINT,
}

impl Drop for RestoreCursor {
    fn drop(&mut self) {
        DRIVE.set(None);
        // Never undo a manual movement from the user during a failed test.
        if cursor().ok() == Some(self.injected) {
            let _ = unsafe { SetCursorPos(self.previous.x, self.previous.y) };
        }
    }
}

#[test]
#[ignore = "real Drive input, run only by exact name on an idle interactive Windows desktop"]
fn drive_window() {
    // A generic cargo test -- --ignored must never trigger real input.
    assert!(
        std::env::args_os().any(|a| a == "--exact")
            && std::env::args_os().any(|a| a == "windows::fixture::drive_window"),
        "select windows::fixture::drive_window explicitly with --ignored --exact"
    );
    let (mut child, target, dialog, deadline) = launch_fixture("drive", DRIVE_TITLE);
    let engine = WindowsEngine {
        capture: Mutex::default(),
    };
    let token = probe::WindowToken::from_window(&dialog).unwrap();
    assert!(token.matches(&target) && token.is_foreground());
    let field = unsafe { GetDlgItem(Some(token.handle()), EDIT_ID) }.unwrap();
    let field_rect = probe::window_rect(field).unwrap();
    let point = midpoint(field_rect);
    let previous = cursor().unwrap();
    assert_ne!(point, previous, "cursor is already over the exact target");
    let scope = DriveScope {
        token,
        region: dialog.rect,
        field,
        field_rect,
        cursor: previous,
    };
    let restore = RestoreCursor {
        previous,
        injected: point,
    };
    DRIVE.set(Some(scope));
    let run = |action| {
        check_dispatch().unwrap();
        let frame = engine.capture(u32::MAX, Some(&target), 512, 92).unwrap();
        let observed = engine.observed().unwrap();
        assert_eq!(observed.active, Some(token));
        assert_eq!(frame.region, dialog.rect);
        assert!(frame.masked_regions == 0);
        check_dispatch().unwrap();
        engine
            .execute_checked(
                &action,
                Mode::Drive,
                Some(&target),
                &[],
                frame.region,
                &AtomicBool::new(false),
            )
            .unwrap();
    };
    run(Action::Click {
        x: point.x as f64,
        y: point.y as f64,
    });
    let actual = cursor().unwrap();
    println!(
        "Drive mouse error in physical pixels: dx={} dy={}",
        actual.x - point.x,
        actual.y - point.y
    );
    DRIVE.set(Some(DriveScope {
        cursor: point,
        ..scope
    }));
    loop {
        assert!(
            Instant::now() < deadline,
            "fixture did not receive the click"
        );
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "test child terminated"
        );
        token.verify().unwrap();
        if probe::window_title(token.handle()) == CLICKED {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        cursor().unwrap(),
        point,
        "actual Windows cursor position differs"
    );
    run(Action::Type {
        text: DRIVE_TEXT.into(),
    });
    loop {
        assert!(
            Instant::now() < deadline,
            "fixture did not receive the exact text"
        );
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success(), "fixture did not confirm typed text");
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(restore);
    assert_eq!(cursor().unwrap(), previous, "cursor was not restored");
}
use crate::MonitorEvent;
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};

const HOTKEY_SEQUENCE: [(VIRTUAL_KEY, bool); 8] = [
    (VK_LCONTROL, true),
    (VK_SPACE, true),
    (VK_SPACE, false),
    (VK_LCONTROL, false),
    (VK_ESCAPE, true),
    (VK_ESCAPE, false),
    (VK_ESCAPE, true),
    (VK_ESCAPE, false),
];

static HOTKEY_WINDOW: AtomicIsize = AtomicIsize::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
static HOOK_EDGE: AtomicUsize = AtomicUsize::new(0);
static CTRL_HELD: AtomicBool = AtomicBool::new(false);

fn fixture_tag() -> usize {
    0x4B48_0000 | (std::process::id() as usize & 0xFFFF)
}

pub(super) fn record_hook_thread(id: u32) {
    HOOK_THREAD.store(id, Ordering::SeqCst);
}

fn hotkey_focus(window: HWND) -> bool {
    unsafe { GetForegroundWindow() == window && probe::is_ours(window) }
}

/// The tagged sequence is swallowed in its entirety, including both Ctrl
/// events. Swallowing Ctrl prevents it from modifying global OS state, so the
/// test supplies its actual hook edges to the same PTT/Esc dispatcher.
pub(super) fn fixture_input(
    info: &KBDLLHOOKSTRUCT,
    down: bool,
    dispatch: impl FnOnce(bool) -> bool,
) -> Option<bool> {
    let hwnd = HOTKEY_WINDOW.load(Ordering::SeqCst);
    if hwnd == 0 {
        return None;
    }
    if info.dwExtraInfo != fixture_tag() || !info.flags.contains(LLKHF_INJECTED) {
        // Do not process any untagged keyboard events during this test.
        return Some(false);
    }
    let i = HOOK_EDGE.load(Ordering::SeqCst);
    let key = VIRTUAL_KEY(info.vkCode as u16);
    if !hotkey_focus(HWND(hwnd as *mut _)) || HOTKEY_SEQUENCE.get(i) != Some(&(key, down)) {
        HOOK_EDGE.store(usize::MAX, Ordering::SeqCst);
        return Some(true);
    }
    if key == VK_LCONTROL {
        CTRL_HELD.store(down, Ordering::SeqCst);
    }
    let swallowed = dispatch(CTRL_HELD.load(Ordering::SeqCst));
    // Both space edges must be consumed by Kestrel itself, not just by this
    // fixture's extra isolation.
    HOOK_EDGE.store(
        if swallowed == (key == VK_SPACE) {
            i + 1
        } else {
            usize::MAX
        },
        Ordering::SeqCst,
    );
    Some(true)
}

struct HotkeyDialog(HWND);

impl Drop for HotkeyDialog {
    fn drop(&mut self) {
        monitor::activate_ptt(false);
        unsafe {
            let thread = HOOK_THREAD.load(Ordering::SeqCst);
            if thread != 0 {
                let _ = PostThreadMessageW(thread, WM_QUIT, Default::default(), Default::default());
            }
            let _ = DestroyWindow(self.0);
        }
    }
}

fn pump_hotkey_dialog(window: HWND) {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
            ) {
                assert_ne!(
                    GetMessageExtraInfo().0 as usize,
                    fixture_tag(),
                    "tagged key escaped the hook"
                );
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        assert!(
            IsWindow(Some(window)).as_bool(),
            "hotkey fixture was closed"
        );
    }
}

fn hotkey_ready(window: HWND) -> bool {
    hotkey_focus(window)
        && [
            VK_CONTROL, VK_SPACE, VK_ESCAPE, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_LBUTTON,
            VK_RBUTTON, VK_MBUTTON,
        ]
        .iter()
        .all(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) >= 0 })
}

#[test]
#[ignore = "real LL keyboard hooks, opt in by exact test name on an idle Windows desktop"]
fn hotkeys() {
    assert!(
        std::env::args_os().any(|a| a == "--exact")
            && std::env::args_os().any(|a| a == "windows::fixture::hotkeys"),
        "select windows::fixture::hotkeys explicitly with --ignored --exact"
    );
    physical_pixels();
    let dialog = unsafe {
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("#32770"),
            w!("Kestrel Hotkeys Test"),
            WS_OVERLAPPEDWINDOW,
            48,
            48,
            440,
            165,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let dialog = HotkeyDialog(window);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Attiva questa finestra e attendi senza usare la tastiera."),
            WS_CHILD | WS_VISIBLE,
            12,
            12,
            380,
            72,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        dialog
    };
    let window = dialog.0;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut stable = Instant::now();
    loop {
        pump_hotkey_dialog(window);
        assert!(
            Instant::now() < deadline,
            "test window did not acquire foreground"
        );
        if !hotkey_ready(window) {
            stable = Instant::now();
        } else if stable.elapsed() > Duration::from_millis(300) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    HOTKEY_WINDOW.store(window.0 as isize, Ordering::SeqCst);
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let mut rx = monitor::start_hooks(stop.clone()).unwrap();
    monitor::activate_ptt(true);
    for (i, (key, down)) in HOTKEY_SEQUENCE.into_iter().enumerate() {
        pump_hotkey_dialog(window);
        assert!(hotkey_ready(window), "focus or physical key state changed");
        assert_eq!(HOOK_EDGE.load(Ordering::SeqCst), i);
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwExtraInfo: fixture_tag(),
                    dwFlags: if down {
                        KEYBD_EVENT_FLAGS(0)
                    } else {
                        KEYEVENTF_KEYUP
                    },
                    ..Default::default()
                },
            },
        };
        assert_eq!(unsafe { SendInput(&[input], size_of::<INPUT>() as i32) }, 1);
        let until = Instant::now() + Duration::from_millis(350);
        while HOOK_EDGE.load(Ordering::SeqCst) == i && Instant::now() < until {
            pump_hotkey_dialog(window);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            HOOK_EDGE.load(Ordering::SeqCst),
            i + 1,
            "unexpected low-level hook edge"
        );
        assert_eq!(
            stop.load(Ordering::SeqCst),
            i >= 6,
            "unexpected emergency stop state"
        );
    }
    pump_hotkey_dialog(window);
    assert!(matches!(rx.try_recv(), Ok(MonitorEvent::PttDown)));
    assert!(matches!(rx.try_recv(), Ok(MonitorEvent::PttUp)));
    assert!(matches!(rx.try_recv(), Ok(MonitorEvent::KillSwitch)));
    assert!(matches!(
        rx.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert!(hotkey_ready(window));
}
