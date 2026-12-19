//! Windows OS-level privacy: `WDA_EXCLUDEFROMCAPTURE` for Kestrel's own
//! overlay/HUD/settings windows + clipboard wipe on session exit.

use std::time::Duration;

pub const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

type Hwnd = *mut core::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
    fn SetWindowDisplayAffinity(hwnd: Hwnd, dw_affinity: u32) -> i32;
    fn OpenClipboard(hwnd_new_owner: Hwnd) -> i32;
    fn EmptyClipboard() -> i32;
    fn CloseClipboard() -> i32;
}

/// Apply `WDA_EXCLUDEFROMCAPTURE` only to windows owned by this Kestrel process.
pub fn exclude_window_from_capture(hwnd: isize) -> Result<(), String> {
    if hwnd == 0 {
        return Err("null HWND".into());
    }
    let handle = hwnd as Hwnd;
    let mut pid = 0u32;
    unsafe {
        let me = GetCurrentProcessId();
        GetWindowThreadProcessId(handle, &mut pid);
        if pid != me {
            return Err("refusing to modify affinity of foreign window".into());
        }
        if SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE) == 0 {
            return Err("SetWindowDisplayAffinity failed".into());
        }
    }
    Ok(())
}

/// Empty the Windows clipboard so copied secrets do not linger after a task.
pub fn clear_clipboard() -> Result<(), String> {
    for _ in 0..5 {
        unsafe {
            if OpenClipboard(core::ptr::null_mut()) != 0 {
                let ok = EmptyClipboard() != 0;
                let _ = CloseClipboard();
                return if ok {
                    Ok(())
                } else {
                    Err("EmptyClipboard failed".into())
                };
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("OpenClipboard busy".into())
}
