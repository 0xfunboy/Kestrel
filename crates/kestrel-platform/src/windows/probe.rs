//! Windows display, window, cursor, and process-identity enumeration.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use std::sync::Mutex;

use kestrel_protocol::{DisplayInfo, ProcessIdentity, WindowSummary, tr, tr_format};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOT, GW_HWNDNEXT, GetAncestor, GetCursorPos, GetForegroundWindow,
    GetTopWindow, GetWindow, GetWindowDisplayAffinity, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY,
    SetForegroundWindow, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::is_sensitive_exe;

pub fn cursor_pos() -> (f64, f64) {
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            return (pt.x as f64, pt.y as f64);
        }
    }
    (0.0, 0.0)
}

pub fn current_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

pub fn displays() -> Vec<DisplayInfo> {
    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<DisplayInfo>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hm, &mut info) }.as_bool() {
            let r = info.rcMonitor;
            let (mut dpi_x, mut dpi_y) = (96, 96);
            let _ = unsafe { GetDpiForMonitor(hm, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
            let id = out.len() as u32 + 1;
            out.push(DisplayInfo {
                id,
                primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
                origin_x: r.left,
                origin_y: r.top,
                width: (r.right - r.left).max(0) as u32,
                height: (r.bottom - r.top).max(0) as u32,
                scale: dpi_x as f64 / 96.0,
            });
        }
        BOOL(1)
    }

    let mut out: Vec<DisplayInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    // Primary monitor first with id = 1
    out.sort_by_key(|d| !d.primary);
    for (i, d) in out.iter_mut().enumerate() {
        d.id = (i + 1) as u32;
    }
    out
}

pub fn process_start_time(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut create = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok = GetProcessTimes(h, &mut create, &mut exit, &mut kernel, &mut user).is_ok();
        let _ = CloseHandle(h);
        ok.then_some(((create.dwHighDateTime as u64) << 32) | (create.dwLowDateTime as u64))
    }
}

pub fn process_image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(h);
        ok.then(|| {
            OsString::from_wide(&buf[..len as usize])
                .to_string_lossy()
                .into_owned()
        })
    }
}

pub fn window_rect(hwnd: HWND) -> Option<[f64; 4]> {
    let mut r = RECT::default();
    // PrintWindow paints the entire HWND including the non-client area.
    // DWM's visual frame omits resize borders and offsets masks and clicks.
    unsafe { GetWindowRect(hwnd, &mut r).ok()? };
    let w = r.right as f64 - r.left as f64;
    let h = r.bottom as f64 - r.top as f64;
    (w > 0.0 && h > 0.0).then_some([r.left as f64, r.top as f64, w, h])
}

pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

pub fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len.min(512) as usize + 1];
        let got = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..got as usize])
    }
}

/// The privacy pass also needs untitled and small windows. Keep the picker
/// filter separate, so skipping a window there never suppresses a mask.
pub(super) fn visible_windows(
    titles: bool,
    target_pid: Option<u32>,
) -> Result<Vec<WindowSummary>, String> {
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let (out, titles, target_pid) =
            unsafe { &mut *(data.0 as *mut (Vec<WindowSummary>, bool, Option<u32>)) };
        unsafe {
            let pid = pid_of(hwnd);
            if target_pid.is_some_and(|p| p != pid)
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
                || is_cloaked(hwnd)
            {
                return BOOL(1);
            }
            let Some(rect) = window_rect(hwnd) else {
                return BOOL(1);
            };
            let own = pid == GetCurrentProcessId();
            if own {
                let mut affinity = 0;
                if *titles
                    || (GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok()
                        && affinity == super::privacy::WDA_EXCLUDEFROMCAPTURE)
                {
                    return BOOL(1);
                }
            }
            let img = process_image_path(pid).unwrap_or_default();
            let exe_name = img.rsplit(['\\', '/']).next().unwrap_or("").to_string();
            let start_time = process_start_time(pid).unwrap_or(0);
            let sensitive = own || img.is_empty() || start_time == 0 || is_sensitive_exe(&img);
            let title = if *titles && !sensitive {
                window_title(hwnd)
            } else {
                String::new()
            };
            out.push(WindowSummary {
                hwnd: hwnd.0 as isize,
                pid,
                start_time,
                exe_name,
                title,
                rect,
                sensitive,
            });
        }
        BOOL(1)
    }

    let mut out = (Vec::new(), titles, target_pid);
    unsafe {
        EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize)).map_err(|e| {
            tr_format!(
                "Cannot list visible windows ({e})",
                "Impossibile elencare le finestre visibili ({e})"
            )
        })?;
    }
    Ok(out.0)
}

pub fn windows() -> Vec<WindowSummary> {
    visible_windows(true, None)
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !w.title.is_empty() && w.rect[2] >= 24.0 && w.rect[3] >= 24.0)
        .collect()
}

/// EnumWindows is used to gather metadata. Explicitly record z-order as
/// close to the desktop readback as possible for point-based Drive actions.
pub(super) fn sort_front_to_back(
    windows: &mut Vec<(WindowToken, [f64; 4])>,
    masks: &mut Vec<[f64; 4]>,
) -> Result<(), String> {
    let mut order = HashMap::new();
    let mut current = unsafe { GetTopWindow(None) }.map_err(|_| {
        tr!(
            "Cannot determine the window order.",
            "Ordine finestre non disponibile"
        )
    })?;
    loop {
        let rank = order.len();
        if rank >= 32_768 || order.insert(current.0 as isize, rank).is_some() {
            return Err(tr!(
                "The window order changed. Capture the screen again.",
                "Ordine finestre instabile. Richiedi una nuova cattura."
            )
            .into());
        }
        let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
            break;
        };
        current = next;
    }
    // A window that disappeared between enumeration and this snapshot
    // must not expose a click target underneath it.
    windows.retain(|(token, rect)| {
        let known = order.contains_key(&token.hwnd);
        if !known {
            masks.push(*rect);
        }
        known
    });
    windows.sort_unstable_by_key(|(token, _)| order[&token.hwnd]);
    Ok(())
}

pub(super) fn intersects(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

pub(super) fn contains(region: [f64; 4], x: f64, y: f64) -> bool {
    x >= region[0] && y >= region[1] && x < region[0] + region[2] && y < region[1] + region[3]
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub(super) fn is_ours(hwnd: HWND) -> bool {
    pid_of(hwnd) == current_pid()
}

pub(super) fn window_at(pt: POINT) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) }
}

/// Desktop icons can live under Progman or its WorkerW sibling. A window
/// class alone is insufficient to identify the shell.
pub(super) fn desktop_host(token: WindowToken) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetShellWindow};
    let shell = unsafe { GetShellWindow() };
    if shell.is_invalid() || pid_of(shell) != token.pid {
        return false;
    }
    if token.handle() == shell {
        return true;
    }
    let mut name = [0; 32];
    let n = unsafe { GetClassNameW(token.handle(), &mut name) };
    n > 0
        && name[..n as usize]
            .iter()
            .copied()
            .eq("WorkerW".encode_utf16())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct WindowToken {
    pub hwnd: isize,
    pub pid: u32,
    start_time: u64,
}

impl WindowToken {
    pub fn from_window(w: &WindowSummary) -> Option<Self> {
        (!w.sensitive && w.start_time != 0 && w.pid != 0 && w.hwnd != 0).then_some(Self {
            hwnd: w.hwnd,
            pid: w.pid,
            start_time: w.start_time,
        })
    }

    pub fn matches(self, target: &ProcessIdentity) -> bool {
        target.pid == self.pid && target.start_time != 0 && target.start_time == self.start_time
    }

    pub fn handle(self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    pub fn verify(self) -> Result<[f64; 4], String> {
        let hwnd = self.handle();
        if self.pid == current_pid()
            || self.pid != pid_of(hwnd)
            || process_start_time(self.pid) != Some(self.start_time)
            || process_image_path(self.pid).is_none_or(|path| is_sensitive_exe(&path))
            || !unsafe { IsWindowVisible(hwnd).as_bool() }
            || unsafe { IsIconic(hwnd).as_bool() }
            || is_cloaked(hwnd)
        {
            return Err(tr!(
                "The target window is protected, unavailable or has changed.",
                "La finestra di destinazione è protetta, non disponibile o è cambiata."
            )
            .into());
        }
        window_rect(hwnd).ok_or_else(|| {
            tr!(
                "The target window has no visible area.",
                "La finestra di destinazione non ha un’area visibile."
            )
            .into()
        })
    }

    pub fn is_foreground(self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        fg == self.handle() && self.pid == pid_of(fg)
    }

    pub fn restore_if_hud(self) -> Result<(), String> {
        self.verify()?;
        if self.is_foreground() {
            return Ok(());
        }
        // Never take focus from a different app or guess the next window
        // from the z-order. Fail if Windows won't restore the observed app.
        if is_ours(unsafe { GetForegroundWindow() })
            && unsafe { SetForegroundWindow(self.handle()).as_bool() }
            && self.is_foreground()
        {
            return Ok(());
        }
        Err(tr!(
            "Focus changed. Select the target window and try again.",
            "Il focus è cambiato. Seleziona la finestra di destinazione e riprova."
        )
        .into())
    }
}

static LAST_EXTERNAL: Mutex<Option<WindowToken>> = Mutex::new(None);

pub(super) fn note_foreground(hwnd: HWND) {
    let pid = pid_of(hwnd);
    if pid != current_pid() {
        let token = process_start_time(pid).map(|start_time| WindowToken {
            hwnd: hwnd.0 as isize,
            pid,
            start_time,
        });
        *LAST_EXTERNAL.lock().unwrap_or_else(|e| e.into_inner()) = token;
    }
}

pub(super) fn external_foreground() -> Option<WindowToken> {
    note_foreground(unsafe { GetForegroundWindow() });
    *LAST_EXTERNAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_process_must_match_exact_filetime() {
        let t = WindowToken {
            hwnd: 12,
            pid: 37,
            start_time: 133_123_456_789_123_456,
        };
        assert!(t.matches(&ProcessIdentity {
            pid: 37,
            start_time: t.start_time
        }));
        assert!(!t.matches(&ProcessIdentity {
            pid: 37,
            start_time: t.start_time + 1
        }));
        assert!(!t.matches(&ProcessIdentity {
            pid: 37,
            start_time: 0
        }));
        assert!(!t.matches(&ProcessIdentity {
            pid: 38,
            start_time: t.start_time
        }));
    }

    #[test]
    fn physical_rectangles_use_exclusive_far_edges() {
        let r = [-1920., 0., 1920., 1080.];
        assert!(contains(r, -1., 1079.));
        assert!(contains(r, -1920., 0.));
        assert!(!contains(r, 0., 100.));
        assert!(!contains(r, f64::NAN, 1.));
        assert!(!intersects(r, [0., 0., 1920., 1080.]));
        assert!(intersects(r, [-10., 0., 1920., 1080.]));
    }
}
