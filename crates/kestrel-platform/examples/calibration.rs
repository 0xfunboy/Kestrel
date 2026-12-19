//! Local Win32 target for testing a single Kestrel action.
//! Build with cargo build --locked -p kestrel-platform --example calibration.
//! Run calibration.exe --lang=it for Italian labels.

use kestrel_protocol::Language;

fn select_language() {
    if std::env::args_os().skip(1).any(|arg| arg == "--lang=it") {
        Language::Italian.activate();
    }
}

#[cfg(not(windows))]
fn main() {
    select_language();
    eprintln!(
        "{}",
        kestrel_protocol::tr!(
            "This test requires Windows.",
            "Questa prova richiede Windows."
        )
    );
}

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    select_language();
    calibration::run()
}

#[cfg(windows)]
mod calibration {
    use kestrel_protocol::{tr, tr_format};
    use std::cell::Cell;
    use std::io::Write;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
        DeleteObject, FF_SWISS, FW_BOLD, OUT_DEFAULT_PRECIS,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{Error, HSTRING, Result, w};

    const BUTTON_ID: usize = 101;
    const TIMEOUT: usize = 1;
    thread_local! {
        static PRESS: Cell<Option<POINT>> = const { Cell::new(None) };
    }

    fn completed(window: HWND, button: HWND) -> Result<()> {
        // Use the entire window as origin, matching Kestrel's PrintWindow frame.
        // An accessibility invocation has no physical pointer position.
        let mut frame = RECT::default();
        let mut control = RECT::default();
        unsafe {
            GetWindowRect(window, &mut frame)?;
            GetWindowRect(button, &mut control)?;
        }
        let (source, x, y) = if let Some(pt) = PRESS.take() {
            ("click", pt.x, pt.y)
        } else {
            (
                tr!("button center", "centro pulsante"),
                (control.left + control.right) / 2,
                (control.top + control.bottom) / 2,
            )
        };
        let (x, y) = (x - frame.left, y - frame.top);
        let label = tr!("COMPLETED", "COMPLETATO");
        let title = format!("Kestrel Calibration - {label} ({source} {x}, {y})");
        unsafe {
            SetWindowTextW(button, &HSTRING::from(label))?;
            SetWindowTextW(window, &HSTRING::from(&title))?;
        }
        let mut out = std::io::stdout().lock();
        let _ = writeln!(
            out,
            "BN_CLICKED {label} | {source} | x={x} y={y} | width={} height={}",
            frame.right - frame.left,
            frame.bottom - frame.top
        );
        let _ = out.flush();
        Ok(())
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        unsafe {
            match message {
                WM_COMMAND if wp.0 == BUTTON_ID | ((BN_CLICKED as usize) << 16) => {
                    if let Ok(button) = GetDlgItem(Some(window), BUTTON_ID as i32)
                        && button.0 as isize == lp.0
                        && let Err(e) = completed(window, button)
                    {
                        let _ = writeln!(
                            std::io::stderr(),
                            "{}",
                            tr_format!(
                                "Cannot update the button ({e})",
                                "Impossibile aggiornare il pulsante ({e})"
                            )
                        );
                    }
                    LRESULT(0)
                }
                WM_TIMER if wp.0 == TIMEOUT => {
                    let _ = DestroyWindow(window);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(window, message, wp, lp),
            }
        }
    }

    pub fn run() -> Result<()> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let instance = GetModuleHandleW(None)?.into();
            let class = w!("KestrelCalibrationWindow");
            let wc = WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: CreateSolidBrush(COLORREF(0x00492c15)),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(Error::from_thread());
            }
            let window = CreateWindowExW(
                WS_EX_APPWINDOW,
                class,
                w!("Kestrel Calibration"),
                WS_CAPTION | WS_SYSMENU,
                25,
                100,
                600,
                400,
                None,
                None,
                Some(instance),
                None,
            )?;
            let mut client = RECT::default();
            GetClientRect(window, &mut client)?;
            let (width, height) = (360, 132);
            let button = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &HSTRING::from(tr!("VERIFY", "VERIFICA")),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
                (client.right - width) / 2,
                (client.bottom - height) / 2,
                width,
                height,
                Some(window),
                Some(HMENU(BUTTON_ID as *mut _)),
                Some(instance),
                None,
            )?;
            let font = CreateFontW(
                -38,
                0,
                0,
                0,
                FW_BOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                FF_SWISS.0 as u32,
                w!("Segoe UI"),
            );
            if !font.is_invalid() {
                SendMessageW(
                    button,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            if SetTimer(Some(window), TIMEOUT, 8 * 60 * 1000, None) == 0 {
                return Err(Error::from_thread());
            }
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let mut msg = MSG::default();
            loop {
                match GetMessageW(&mut msg, None, 0, 0).0 {
                    -1 => return Err(Error::from_thread()),
                    0 => break,
                    _ => {}
                }
                if msg.hwnd == button && msg.message == WM_LBUTTONDOWN {
                    PRESS.set(Some(msg.pt));
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                if msg.message == WM_LBUTTONUP {
                    PRESS.set(None);
                }
            }
            if !font.is_invalid() {
                let _ = DeleteObject(font.into());
            }
            UnregisterClassW(class, Some(instance))?;
        }
        Ok(())
    }
}
