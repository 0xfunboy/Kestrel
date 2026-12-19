//! A hidden owner keeps popup activation separate from the click-through layer.
use super::{TASKBAR_CREATED, TRAY_CALLBACK, TrayEvent, Window};
use kestrel_protocol::tr;
use std::ptr::null;
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    w,
};

pub(super) struct Tray {
    owner: Window,
    icon: NOTIFYICONDATAW,
    version4: bool,
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.icon);
            DestroyIcon(self.icon.hIcon);
        }
    }
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        let owner = Window::new(WS_EX_TOOLWINDOW)?;
        // winresource embeds icons/icon.ico under resource ID 1.
        let image = unsafe {
            LoadImageW(
                GetModuleHandleW(null()),
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            )
        };
        let failed = tr!(
            "Cannot create the notification area icon.",
            "Impossibile creare l’icona nell’area di notifica."
        );
        if image.is_null() {
            return Err(failed.into());
        }
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: owner.0,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: image,
            ..Default::default()
        };
        for (c, unit) in icon.szTip.iter_mut().zip("Kestrel".encode_utf16()) {
            *c = unit;
        }
        let mut tray = Self {
            owner,
            icon,
            version4: false,
        };
        if !tray.install() {
            return Err(failed.into());
        }
        Ok(tray)
    }

    fn install(&mut self) -> bool {
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &self.icon) == 0 {
                return false;
            }
            self.icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.version4 = Shell_NotifyIconW(NIM_SETVERSION, &self.icon) != 0;
        }
        true
    }

    pub fn restore(&mut self) {
        self.install();
    }

    pub fn owner(&self) -> HWND {
        self.owner.0
    }

    pub fn event(&self, wp: WPARAM, lp: LPARAM) -> Option<TrayEvent> {
        let code = (lp as u32) & 0xffff;
        if self.version4 {
            if ((lp as u32) >> 16) != self.icon.uID {
                return None;
            }
            if code == NIN_SELECT || code == NIN_SELECT | NINF_KEY {
                return Some(TrayEvent::Toggle);
            }
            if code == WM_CONTEXTMENU {
                let p = POINT {
                    x: wp as i16 as i32,
                    y: (wp >> 16) as i16 as i32,
                };
                return menu(self.owner.0, p);
            }
        } else if wp == self.icon.uID as usize {
            if code == WM_LBUTTONUP {
                return Some(TrayEvent::Toggle);
            }
            let mut p = POINT::default();
            if code == WM_RBUTTONUP && unsafe { GetCursorPos(&mut p) } != 0 {
                return menu(self.owner.0, p);
            }
        }
        None
    }
}

fn menu(owner: HWND, p: POINT) -> Option<TrayEvent> {
    let items = [
        (
            TrayEvent::Toggle,
            tr!("Show or hide bar", "Mostra o nascondi barra"),
        ),
        (
            TrayEvent::Live,
            tr!("Gemini Live · start or stop", "Gemini Live · avvia o ferma"),
        ),
        (TrayEvent::Settings, tr!("Settings…", "Impostazioni…")),
        (
            TrayEvent::Stop,
            tr!("Stop everything (Esc × 2)", "Ferma tutto (Esc × 2)"),
        ),
        (TrayEvent::Quit, tr!("Quit Kestrel", "Esci da Kestrel")),
    ];
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return None;
        }
        for (i, (event, label)) in items.iter().enumerate() {
            if *event == TrayEvent::Stop {
                AppendMenuW(popup, MF_SEPARATOR, 0, null());
            }
            let wide: Vec<_> = label.encode_utf16().chain([0]).collect();
            if AppendMenuW(popup, MF_STRING, i + 1, wide.as_ptr()) == 0 {
                DestroyMenu(popup);
                return None;
            }
        }
        SetForegroundWindow(owner);
        let choice = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            p.x,
            p.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(popup);
        items
            .get((choice as usize).checked_sub(1)?)
            .map(|item| item.0)
    }
}
