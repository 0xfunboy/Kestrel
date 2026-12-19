//! A single small layered popup. While the pointer moves we only reposition
//! it. Upload a new bitmap on style, DPI, edge clipping or guide changes.

use super::{
    Command, Window,
    paint::{self, Frame, Scene},
};
use kestrel_protocol::{AvatarState, OverlayMark, tr};
use std::ptr::null_mut;
use tiny_skia::Pixmap;
use windows_sys::{
    Win32::{
        Foundation::{POINT, RECT, SIZE},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::*,
    },
    w,
};

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Dib {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 64 * 1024 * 1024 {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let previous = if bitmap.is_null() {
                null_mut()
            } else {
                SelectObject(dc, bitmap)
            };
            if previous.is_null() || bits.is_null() {
                DeleteDC(dc);
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        // Top-down 32bpp DIBs have exactly four bytes per pixel, no padding.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    fn from_image(image: &Pixmap) -> Option<Self> {
        let mut dib = Self::new(image.width() as i32, image.height() as i32)?;
        // Both formats are premultiplied. Win32 uses BGRA instead of RGBA.
        for (src, dst) in image
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dib.pixels().as_chunks_mut::<4>().0)
        {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        Some(dib)
    }
}

/// Render a bounded grayscale coverage mask with the Windows font fallback
/// stack. Subpixel ClearType is unsuitable for a transparent background.
pub(super) fn glyphs(text: &str, size: i32, max_width: i32, height: i32) -> Option<Pixmap> {
    let clean: String = text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
        '\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')
        })
        .take(160)
        .collect();
    let text: Vec<u16> = clean.trim().encode_utf16().collect();
    if text.is_empty() {
        return None;
    }
    let mut scratch = Dib::new(max_width, height)?;
    scratch.pixels().fill(0);
    let mut size_px = SIZE::default();
    let ok = unsafe {
        let dc = scratch.dc;
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            w!("Segoe UI"),
        );
        if font.is_null() {
            return None;
        }
        let old = SelectObject(dc, font);
        SetBkColor(dc, 0);
        SetTextColor(dc, 0xffffff);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: max_width,
            bottom: height,
        };
        let ok = GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size_px) != 0
            && DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut rect,
                DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | DT_END_ELLIPSIS,
            ) != 0;
        GdiFlush();
        SelectObject(dc, old);
        DeleteObject(font);
        ok
    };
    if !ok {
        return None;
    }
    let w = size_px.cx.saturating_add(2).min(max_width).max(1);
    let mut result = Pixmap::new(w as u32, height as u32)?;
    for (row, dst) in scratch
        .pixels()
        .chunks_exact((max_width * 4) as usize)
        .zip(result.data_mut().chunks_exact_mut((w * 4) as usize))
    {
        for (src, out) in row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0)
        {
            out.fill(src[1]);
        }
    }
    Some(result)
}

const STYLE: u32 =
    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;

pub(super) struct Layer {
    window: Window,
    previous: Frame,
    surface: Option<Dib>,
    viewport: [i32; 4],
    visible: bool,
    testing: bool,
}

impl Layer {
    pub fn new(testing: bool) -> Result<Self, String> {
        let window = Window::new(STYLE)?;
        let layer = Self {
            window,
            previous: Frame::Hidden,
            surface: None,
            viewport: [0; 4],
            visible: false,
            testing,
        };
        if unsafe { SetWindowDisplayAffinity(layer.window.0, WDA_EXCLUDEFROMCAPTURE) } == 0
            || !layer.protected()
        {
            return Err(tr!(
                "Windows could not exclude the overlay from capture.",
                "Windows non ha potuto escludere l’overlay dalla cattura."
            )
            .into());
        }
        Ok(layer)
    }

    fn protected(&self) -> bool {
        let mut affinity = 0;
        unsafe {
            GetWindowDisplayAffinity(self.window.0, &mut affinity) != 0
                && affinity == WDA_EXCLUDEFROMCAPTURE
                && (GetWindowLongW(self.window.0, GWL_EXSTYLE) as u32 & STYLE) == STYLE
        }
    }

    fn hide(&mut self) {
        if self.visible {
            unsafe {
                ShowWindow(self.window.0, SW_HIDE);
            }
            self.visible = false;
        }
        self.surface = None;
        self.previous = Frame::Hidden;
    }

    pub fn present(&mut self, scene: &Scene) -> Result<(), String> {
        let frame = scene.frame();
        if frame == self.previous {
            return Ok(());
        }
        let (screen, left, top, changed) = match frame {
            Frame::Hidden => {
                self.hide();
                return Ok(());
            }
            Frame::Reticle(screen, lens, x, y) => {
                let changed =
                    !matches!(self.previous,Frame::Reticle(s,l,_,_) if s==screen && lens==l);
                if changed {
                    self.surface = Dib::from_image(&paint::lens(screen, lens));
                }
                let half = self.surface.as_ref().map_or(0, |image| image.w / 2);
                (screen, x - half, y - half, changed)
            }
            Frame::Guide(screen, _) => {
                let Some((x, y, image)) = paint::guide(screen, &scene.marks) else {
                    self.hide();
                    self.previous = frame;
                    return Ok(());
                };
                self.surface = Dib::from_image(&image);
                (screen, x, y, true)
            }
        };
        let bitmap = self.surface.as_ref().ok_or(tr!(
            "Cannot allocate the overlay bitmap.",
            "Impossibile creare l’immagine dell’overlay."
        ))?;
        let offset = POINT {
            x: (-left).max(0),
            y: (-top).max(0),
        };
        let pos = POINT {
            x: screen.x + left.max(0),
            y: screen.y + top.max(0),
        };
        let size = SIZE {
            cx: (left + bitmap.w).min(screen.w) - left.max(0),
            cy: (top + bitmap.h).min(screen.h) - top.max(0),
        };
        let viewport = [offset.x, offset.y, size.cx, size.cy];
        let hwnd = self.window.0;
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let success = self.protected()
            && unsafe {
                if changed || self.viewport != viewport {
                    UpdateLayeredWindow(
                        hwnd,
                        null_mut(),
                        &pos,
                        &size,
                        bitmap.dc,
                        &offset,
                        0,
                        &blend,
                        ULW_ALPHA,
                    ) != 0
                } else {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        pos.x,
                        pos.y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    ) != 0
                }
            };
        if !success || !self.protected() {
            self.hide();
            return Err(tr!(
                "Cannot update the protected overlay.",
                "Impossibile aggiornare l’overlay protetto."
            )
            .into());
        }
        if !self.testing && !self.visible {
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            self.visible = true;
        }
        self.previous = frame;
        self.viewport = viewport;
        Ok(())
    }

    /// Exercise actual User32 placement and DIBs while the popup stays hidden.
    /// No desktop capture, cursor movement, tray installation or input.
    pub fn check(&mut self) -> Result<(), String> {
        let failure = tr!(
            "Overlay geometry or capture protection check failed.",
            "Verifica della geometria o protezione dell’overlay non riuscita."
        );
        let displays = kestrel_platform::windows::probe::displays();
        if displays.is_empty() {
            return Err(failure.into());
        }
        for d in displays {
            let (w, h) = (d.width as i32, d.height as i32);
            let mut scene = Scene::default();
            scene.update(Command::Display(d.clone()));
            for (x, y, fixed) in [
                (0, 0, false),
                (w - 1, h - 1, false),
                (w / 3, h / 3, false),
                (w / 2, h / 2, false),
                (w * 3 / 4, h / 3, true),
            ] {
                let (x, y) = (x + d.origin_x, y + d.origin_y);
                if fixed {
                    scene.update(Command::Target(x as f64, y as f64));
                    scene.update(Command::Avatar(AvatarState::WaitingConfirm));
                } else {
                    scene.update(Command::Cursor(Some((x, y))));
                }
                self.present(&scene)?;
                let mut rect = RECT::default();
                if unsafe { GetWindowRect(self.window.0, &mut rect) } == 0
                    || unsafe { IsWindowVisible(self.window.0) } != 0
                    || !self.protected()
                    || !(rect.left..rect.right).contains(&x)
                    || !(rect.top..rect.bottom).contains(&y)
                    || rect.right - rect.left != self.viewport[2]
                    || rect.bottom - rect.top != self.viewport[3]
                {
                    return Err(failure.into());
                }
                let image = self.surface.as_mut().ok_or(failure)?;
                let half = image.w / 2;
                let center = (image.w * half + half) as usize;
                if (
                    x - rect.left + self.viewport[0],
                    y - rect.top + self.viewport[1],
                ) != (half, half)
                    || image.pixels()[center * 4 + 3] != 0
                    || image.pixels()[(center + (12. * d.scale).round() as usize) * 4 + 3] < 160
                {
                    return Err(failure.into());
                }
            }
            scene.update(Command::Avatar(AvatarState::Idle));
            scene.update(Command::Mark(OverlayMark::Point {
                x: d.origin_x as f64 + (w / 2) as f64,
                y: d.origin_y as f64 + (h / 2) as f64,
                label: Some("Kestrel".into()),
            }));
            self.present(&scene)?;
            if self.surface.is_none() {
                return Err(failure.into());
            }
        }
        self.hide();
        Ok(())
    }
}
