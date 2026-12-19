//! Native Windows overlay and notification-area menu. All HWNDs and GDI
//! objects stay on the owner thread. The application exchanges plain data.

mod layer;
mod paint;
mod tray;

use kestrel_protocol::{AvatarState, DisplayInfo, OverlayMark, tr, tr_format};
use std::ptr::{null, null_mut};
use std::sync::{
    OnceLock,
    mpsc::{self, Receiver, RecvTimeoutError, Sender},
};
use std::time::Duration;
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    w,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrayEvent {
    Toggle,
    Live,
    Settings,
    Stop,
    Quit,
}

#[derive(Debug)]
pub(super) enum Command {
    Display(DisplayInfo),
    Mark(OverlayMark),
    Avatar(AvatarState),
    Target(f64, f64),
    Mic(f32),
    Cursor(Option<(i32, i32)>),
    Language,
    Quit,
}

pub(super) fn start(tx: Sender<TrayEvent>, self_test: bool) -> Result<Sender<Command>, String> {
    let (commands, rx) = mpsc::channel();
    let (ready, status) = mpsc::sync_channel::<Result<(), String>>(1);
    std::thread::Builder::new()
        .name("kestrel-overlay".into())
        .spawn(move || {
            let mut worker = match Worker::new(self_test) {
                Ok(worker) => worker,
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            if ready.send(Ok(())).is_ok()
                && let Err(error) = worker.run(&tx, rx)
            {
                tracing::error!("{error}");
                // A failed protected surface must stop desktop actions as well.
                let _ = tx.send(TrayEvent::Quit);
            }
        })
        .map_err(|e| e.to_string())?;
    status
        .recv_timeout(std::time::Duration::from_secs(12))
        .map_err(|_| {
            tr!(
                "Overlay initialization timed out.",
                "Avvio dell’overlay scaduto."
            )
        })??;
    Ok(commands)
}

const TRAY_CALLBACK: u32 = WM_APP + 130;
const TRAY_EVENT: u32 = TRAY_CALLBACK + 1;
const RESTORE_ICON: u32 = TRAY_CALLBACK + 2;
const REFRESH_DISPLAY: u32 = TRAY_CALLBACK + 3;
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

// Keep the window procedure re-entrant. In particular, do not run the menu
// loop inside a callback sent synchronously by Explorer.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let queued = match msg {
        WM_NCHITTEST => return HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_DPICHANGED | WM_CLOSE => return 0,
        TRAY_CALLBACK => TRAY_EVENT,
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => REFRESH_DISPLAY,
        _ if msg != 0 && TASKBAR_CREATED.get() == Some(&msg) => RESTORE_ICON,
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    };
    unsafe {
        PostMessageW(hwnd, queued, wp, lp);
    }
    0
}

struct Window(HWND);
impl Window {
    fn new(style: u32) -> Result<Self, String> {
        static CLASS: OnceLock<u16> = OnceLock::new();
        let name = w!("KestrelNativeOverlay");
        let instance = unsafe { GetModuleHandleW(null()) };
        let atom = CLASS.get_or_init(|| unsafe {
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: Some(procedure),
                lpszClassName: name,
                ..Default::default()
            })
        });
        if *atom == 0 {
            return Err(native_error());
        }
        let hwnd = unsafe {
            CreateWindowExW(
                style,
                name,
                w!("Kestrel Overlay"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(native_error());
        }
        Ok(Self(hwnd))
    }
}

#[test]
#[ignore = "requires an interactive Windows session, hidden protected window only"]
fn protected_hidden_overlay() {
    let (tx, _rx) = mpsc::channel();
    let commands = start(tx, true).unwrap();
    commands.send(Command::Quit).unwrap();
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

fn native_error() -> String {
    let err = std::io::Error::last_os_error();
    tr_format!(
        "Cannot create the overlay window ({err})",
        "Impossibile creare la finestra dell’overlay ({err})"
    )
}

fn animations_enabled() -> bool {
    let mut enabled = 0i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    }
}

struct Worker {
    layer: layer::Layer,
    tray: Option<tray::Tray>,
    scene: paint::Scene,
    display_id: Option<u32>,
    animate: bool,
}

impl Worker {
    fn new(testing: bool) -> Result<Self, String> {
        unsafe {
            if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
                return Err(tr!(
                    "Cannot enable per-monitor DPI scaling.",
                    "Impossibile attivare il ridimensionamento DPI per ogni schermo."
                )
                .into());
            }
        }
        let mut layer = layer::Layer::new(testing)?;
        let tray = if testing {
            layer.check()?;
            None
        } else {
            Some(tray::Tray::new()?)
        };
        Ok(Self {
            layer,
            tray,
            scene: paint::Scene::default(),
            display_id: None,
            animate: animations_enabled(),
        })
    }

    fn messages(&mut self, tx: &Sender<TrayEvent>) -> bool {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            match msg.message {
                WM_QUIT => return false,
                TRAY_EVENT | RESTORE_ICON => {
                    if let Some(tray) = &mut self.tray
                        && msg.hwnd == tray.owner()
                    {
                        if msg.message == RESTORE_ICON {
                            tray.restore();
                        } else if let Some(event) = tray.event(msg.wParam, msg.lParam) {
                            let _ = tx.send(event);
                        }
                    }
                }
                REFRESH_DISPLAY => {
                    self.animate = animations_enabled();
                    if let Some(id) = self.display_id {
                        if let Some(d) = kestrel_platform::windows::probe::displays()
                            .into_iter()
                            .find(|d| d.id == id)
                        {
                            self.scene.update(Command::Display(d));
                        } else {
                            self.scene = paint::Scene::default();
                        }
                    }
                }
                _ => unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                },
            }
        }
        true
    }

    fn run(&mut self, tx: &Sender<TrayEvent>, rx: Receiver<Command>) -> Result<(), String> {
        while self.messages(tx) {
            // Commands wake immediately. Bound the wait for shell callbacks
            // and coalesce bursts of movement, voice and Guide updates.
            match rx.recv_timeout(Duration::from_millis(16)) {
                Ok(first) => {
                    for command in std::iter::once(first).chain(rx.try_iter().take(128)) {
                        match &command {
                            Command::Quit => return Ok(()),
                            Command::Language => continue, // The menu is localized when opened.
                            Command::Display(display) => self.display_id = Some(display.id),
                            Command::Mic(_) if !self.animate => continue,
                            _ => {}
                        }
                        self.scene.update(command);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.layer.present(&self.scene)?;
        }
        Ok(())
    }
}
