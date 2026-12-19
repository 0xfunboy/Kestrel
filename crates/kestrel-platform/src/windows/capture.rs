//! Physical-pixel GDI capture. A private target never falls back to desktop pixels.

use kestrel_protocol::ProcessIdentity;
use kestrel_protocol::tr;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

use super::{
    Observation, ax,
    probe::{self, WindowToken},
};
use crate::{BgraFrame, CapturedFrame};

const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
const MAX_PIXELS: usize = 64 * 1024 * 1024;

fn frame_size(w: i32, h: i32) -> Result<usize, String> {
    (w.max(0) as usize)
        .checked_mul(h.max(0) as usize)
        .filter(|&pixels| pixels != 0 && pixels <= MAX_PIXELS)
        .map(|pixels| pixels * 4)
        .ok_or_else(|| {
            tr!(
                "The capture area is empty or too large.",
                "L’area di acquisizione è vuota o troppo grande."
            )
            .into()
        })
}

fn capture_rect_gdi(region: [f64; 4], window: Option<HWND>) -> Result<BgraFrame, String> {
    let [x, y, w, h] = region.map(|v| v as i32);
    let mut data = vec![0u8; frame_size(w, h)?];
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err(tr!(
                "Cannot access the display (GetDC failed).",
                "Impossibile accedere allo schermo (GetDC non riuscita)."
            )
            .into());
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let mut rows = 0;
        if !mem_dc.is_invalid() && !bmp.is_invalid() {
            let old = SelectObject(mem_dc, bmp.into());
            if !old.is_invalid() {
                let captured = if let Some(hwnd) = window {
                    PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool()
                } else {
                    BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), x, y, SRCCOPY).is_ok()
                };
                // GetDIBits requires a bitmap that is not selected into a DC.
                let restored = !SelectObject(mem_dc, old).is_invalid();
                if captured && restored {
                    rows = GetDIBits(
                        mem_dc,
                        bmp,
                        0,
                        h as u32,
                        Some(data.as_mut_ptr().cast()),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                }
            }
        }
        if !mem_dc.is_invalid() {
            let _ = DeleteDC(mem_dc);
        }
        if !bmp.is_invalid() {
            let _ = DeleteObject(bmp.into());
        }
        ReleaseDC(None, screen_dc);
        if rows != h {
            return Err(tr!(
                "The screen or window capture failed or is incomplete.",
                "La cattura dello schermo o della finestra non è riuscita o è incompleta."
            )
            .into());
        }
    }
    Ok(BgraFrame {
        width: w as u32,
        height: h as u32,
        data,
    })
}

fn observe(
    display_id: u32,
    private_target: Option<&ProcessIdentity>,
) -> Result<Observation, String> {
    let mut masks = Vec::new();
    let mut windows = Vec::new();
    let (active, region) = if let Some(target) = private_target {
        let token = probe::visible_windows(true, Some(target.pid))?
            .iter()
            .filter(|w| !w.title.is_empty() && w.rect[2] >= 24.0 && w.rect[3] >= 24.0)
            .filter_map(WindowToken::from_window)
            .find(|token| token.matches(target))
            .ok_or(tr!(
                "The private app is protected, unavailable or has changed.",
                "L’app privata è protetta, non disponibile o è cambiata."
            ))?;
        let region = token.verify()?;
        windows.push((token, region));
        (Some(token), region)
    } else {
        let mon = probe::displays()
            .into_iter()
            .find(|d| d.id == display_id)
            .ok_or(tr!(
                "The selected display is unavailable. Choose a different display.",
                "Lo schermo selezionato non è disponibile. Scegli un altro schermo."
            ))?;
        let region = [
            mon.origin_x as f64,
            mon.origin_y as f64,
            mon.width as f64,
            mon.height as f64,
        ];
        for w in probe::visible_windows(false, None)? {
            if probe::intersects(w.rect, region) {
                if let Some(token) = WindowToken::from_window(&w) {
                    windows.push((token, w.rect));
                } else {
                    masks.push(w.rect);
                }
            }
        }
        probe::sort_front_to_back(&mut windows, &mut masks)?;
        let active =
            probe::external_foreground().filter(|fg| windows.iter().any(|(token, _)| fg == token));
        (active, region)
    };
    Ok(Observation {
        region,
        private: private_target.cloned(),
        active,
        windows,
        masks,
    })
}

pub(super) fn capture_screen(
    display_id: u32,
    private_target: Option<&ProcessIdentity>,
    max_edge: u32,
    jpeg_quality: u8,
) -> Result<(CapturedFrame, Observation), String> {
    let mut observed = observe(display_id, private_target)?;
    let region = observed.region;
    let hwnd = if private_target.is_some() {
        Some(
            observed
                .active
                .ok_or(tr!(
                    "The private app is no longer available.",
                    "L’app privata non è più disponibile."
                ))?
                .handle(),
        )
    } else {
        None
    };
    let mut bgra = capture_rect_gdi(region, hwnd)?;
    observed.validate(private_target, region)?;
    if private_target.is_none() {
        // Include protected windows which appeared or moved during readback.
        for w in probe::visible_windows(false, None)? {
            if w.sensitive && probe::intersects(w.rect, region) && !observed.masks.contains(&w.rect)
            {
                observed.masks.push(w.rect);
            }
        }
    }
    ax::mask_passwords(&mut observed)?;
    bgra.mask_rects([region[0], region[1]], &observed.masks, 6.0);
    if bgra
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| px[..3] == [0, 0, 0])
    {
        return Err(tr!(
            "The image is black or fully protected. Select a different window or display.",
            "Immagine nera o interamente protetta. Seleziona un'altra finestra o un altro schermo."
        )
        .into());
    }
    let thumb = bgra.thumbnail();
    let fitted = if max_edge != 0 && bgra.width.max(bgra.height) > max_edge {
        bgra.fit(max_edge)
    } else {
        bgra
    };
    let jpeg = fitted.to_jpeg(jpeg_quality)?;
    Ok((
        CapturedFrame {
            jpeg,
            width: fitted.width,
            height: fitted.height,
            region,
            masked_regions: observed.masks.len(),
            thumb,
        },
        observed,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_or_enormous_bitmaps_before_allocation() {
        assert_eq!(frame_size(1920, 1080), Ok(1920 * 1080 * 4));
        for (w, h) in [(0, 1), (-1, 200), (1, -1), (i32::MAX, i32::MAX)] {
            assert!(frame_size(w, h).is_err());
        }
    }
}
