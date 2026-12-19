//! Low-level hooks run on a dedicated message-loop thread. Only this thread
//! owns the broadcast sender, so a failed loop is observable by the app.

use kestrel_protocol::{tr, tr_format};
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_RCONTROL, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WINEVENT_SKIPOWNPROCESS, WM_KEYDOWN,
    WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::{input::EVENT_TAG, probe};
use crate::MonitorEvent;

static PTT_ENABLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn activate_ptt(enabled: bool) {
    PTT_ENABLED.store(enabled, Ordering::Release);
}

struct HookShared {
    tx: broadcast::Sender<MonitorEvent>,
    kill: Arc<AtomicBool>,
}

#[derive(Default)]
struct Keys {
    last_esc: Option<Instant>,
    esc_down: bool,
    ptt: bool,
    swallow_space: bool,
}

impl Keys {
    fn press(
        &mut self,
        vk: u16,
        down: bool,
        ctrl: bool,
        now: Instant,
    ) -> (Option<MonitorEvent>, bool) {
        let control_key = [VK_CONTROL.0, VK_LCONTROL.0, VK_RCONTROL.0].contains(&vk);
        if vk == VK_ESCAPE.0 {
            let first = down && !self.esc_down;
            self.esc_down = down;
            if first {
                if self
                    .last_esc
                    .is_some_and(|t| now.duration_since(t) <= Duration::from_millis(900))
                {
                    self.last_esc = None;
                    self.ptt = false;
                    return (Some(MonitorEvent::KillSwitch), false);
                }
                self.last_esc = Some(now);
            }
            return (None, false);
        }
        if vk == VK_SPACE.0 && down && (ctrl || self.swallow_space) {
            let start = !self.swallow_space;
            self.swallow_space = true;
            self.ptt |= start;
            return (start.then_some(MonitorEvent::PttDown), true);
        }
        if !down && (vk == VK_SPACE.0 || control_key) {
            let swallow = vk == VK_SPACE.0 && std::mem::take(&mut self.swallow_space);
            return (
                std::mem::take(&mut self.ptt).then_some(MonitorEvent::PttUp),
                swallow,
            );
        }
        (
            (down && !control_key).then_some(MonitorEvent::UserTakeover),
            false,
        )
    }
}

thread_local! {
    static SHARED: std::cell::OnceCell<HookShared> = const { std::cell::OnceCell::new() };
    static KEYS: RefCell<Keys> = RefCell::new(Keys::default());
}

unsafe extern "system" fn foreground_event(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    probe::note_foreground(hwnd);
}

fn dispatch_key(vk: u16, down: bool, control_down: impl FnOnce() -> bool) -> bool {
    let ctrl = PTT_ENABLED.load(Ordering::Acquire) && vk == VK_SPACE.0 && control_down();
    let (event, swallow) = KEYS.with_borrow_mut(|s| s.press(vk, down, ctrl, Instant::now()));
    if let Some(ev) = event {
        SHARED.with(|shared| {
            let Some(shared) = shared.get() else { return };
            match ev {
                MonitorEvent::KillSwitch => shared.kill.store(true, Ordering::SeqCst),
                MonitorEvent::UserTakeover if probe::is_ours(unsafe { GetForegroundWindow() }) => {
                    return;
                }
                _ => {}
            }
            let _ = shared.tx.send(ev);
        });
    }
    swallow
}

unsafe extern "system" fn kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        #[cfg(test)]
        if let Some(swallow) = super::fixture::fixture_input(info, down, |ctrl| {
            dispatch_key(info.vkCode as u16, down, || ctrl)
        }) {
            return if swallow {
                LRESULT(1)
            } else {
                unsafe { CallNextHookEx(None, code, wparam, lparam) }
            };
        }
        if info.dwExtraInfo != EVENT_TAG
            && !info.flags.contains(LLKHF_INJECTED)
            && (down || matches!(msg, WM_KEYUP | WM_SYSKEYUP))
            && dispatch_key(info.vkCode as u16, down, || unsafe {
                GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
            })
        {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != EVENT_TAG {
            SHARED.with(|shared| {
                let Some(shared) = shared.get() else { return };
                match wparam.0 as u32 {
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
                        if !probe::is_ours(probe::window_at(info.pt)) =>
                    {
                        let _ = shared.tx.send(MonitorEvent::UserTakeover);
                    }
                    _ => {}
                }
            });
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

pub fn start_hooks(kill: Arc<AtomicBool>) -> Result<broadcast::Receiver<MonitorEvent>, String> {
    let (tx, rx) = broadcast::channel(256);
    let (ready, status) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("kestrel-win-hooks".into())
        .spawn(move || unsafe {
            #[cfg(test)]
            super::fixture::record_hook_thread(
                windows::Win32::System::Threading::GetCurrentThreadId(),
            );
            SHARED.with(|cell| {
                let _ = cell.set(HookShared {
                    tx,
                    kill: kill.clone(),
                });
            });
            let module = match GetModuleHandleW(None) {
                Ok(handle) => Some(handle.into()),
                Err(e) => {
                    let _ = ready.send(Err(tr_format!(
                        "Cannot locate the input monitoring module ({e})",
                        "Impossibile trovare il modulo di monitoraggio degli input ({e})"
                    )));
                    return;
                }
            };
            let kb = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), module, 0) {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready.send(Err(tr_format!(
                        "Cannot enable the emergency stop shortcut ({e})",
                        "Impossibile attivare la scorciatoia di arresto di emergenza ({e})"
                    )));
                    return;
                }
            };
            let ms = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0) {
                Ok(h) => h,
                Err(e) => {
                    let _ = UnhookWindowsHookEx(kb);
                    let _ = ready.send(Err(tr_format!(
                        "Cannot monitor mouse input for manual takeover ({e})",
                        "Impossibile rilevare quando riprendi il controllo del mouse ({e})"
                    )));
                    return;
                }
            };
            let fg = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(foreground_event),
                0,
                0,
                WINEVENT_SKIPOWNPROCESS,
            );
            if fg.is_invalid() {
                let _ = ready.send(Err(tr!(
                    "Cannot monitor changes to the active window.",
                    "Impossibile rilevare i cambi della finestra attiva."
                )
                .into()));
            } else if ready.send(Ok(())).is_ok() {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                kill.store(true, Ordering::SeqCst);
            }
            if !fg.is_invalid() {
                let _ = UnhookWinEvent(fg);
            }
            let _ = UnhookWindowsHookEx(ms);
            let _ = UnhookWindowsHookEx(kb);
        })
        .map_err(|e| {
            tr_format!(
                "Cannot start the input monitor ({e})",
                "Impossibile avviare il monitoraggio degli input ({e})"
            )
        })?;
    status.recv_timeout(Duration::from_secs(3)).map_err(|_| {
        tr!(
            "The input monitor did not start in time.",
            "Il monitoraggio degli input non si è avviato in tempo."
        )
    })??;
    Ok(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ptt_stops_on_either_sided_control_release_and_swallows_repeated_space() {
        for ctrl in [VK_LCONTROL, VK_RCONTROL, VK_CONTROL] {
            let now = Instant::now();
            let mut keys = Keys::default();
            assert!(matches!(
                keys.press(VK_SPACE.0, true, true, now),
                (Some(MonitorEvent::PttDown), true)
            ));
            assert!(matches!(
                keys.press(VK_SPACE.0, true, true, now),
                (None, true)
            ));
            assert!(matches!(
                keys.press(ctrl.0, false, false, now),
                (Some(MonitorEvent::PttUp), false)
            ));
            assert!(matches!(
                keys.press(VK_SPACE.0, true, false, now),
                (None, true)
            ));
            assert!(matches!(
                keys.press(VK_SPACE.0, false, false, now),
                (None, true)
            ));
        }
    }

    #[test]
    fn double_escape_ignores_autorepeat() {
        let now = Instant::now();
        let mut keys = Keys::default();
        for down in [true, true, false] {
            assert!(keys.press(VK_ESCAPE.0, down, false, now).0.is_none());
        }
        assert!(matches!(
            keys.press(VK_ESCAPE.0, true, false, now).0,
            Some(MonitorEvent::KillSwitch)
        ));
    }
}
