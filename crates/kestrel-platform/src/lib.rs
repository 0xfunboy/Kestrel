//! Cross-platform OS abstractions for Kestrel.
//!
//! Windows is the first-class native backend (GDI/DWM/UIA/SendInput/Hooks/WASAPI);
//! Linux and macOS provide clean trait implementations so the entire workspace
//! builds cleanly on all three desktop OSes.

#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageEncoder};
use kestrel_protocol::{
    Action, DisplayInfo, Mode, ProcessIdentity, UiElement, WindowSummary, tr, tr_format,
};
use tokio::sync::broadcast;

/// Executables whose windows are always masked out of full-screen capture
/// and refused as Private-mode targets.
pub const SENSITIVE_APPS: &[&str] = &[
    "1password.exe",
    "bitwarden.exe",
    "keepass.exe",
    "keepassxc.exe",
    "dashlane.exe",
    "enpass.exe",
    "lastpass.exe",
    "nordpass.exe",
    "protonpass.exe",
    "roboform.exe",
    "passbolt.exe",
    "credentialuibroker.exe",
    "consent.exe",
    "logonui.exe",
    "1password",
    "bitwarden",
    "keepassxc",
];

pub fn is_sensitive_exe(path_or_name: &str) -> bool {
    let base = path_or_name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path_or_name)
        .to_ascii_lowercase();
    SENSITIVE_APPS.contains(&base.as_str())
}

/// Raw BGRA pixel buffer (bottom-up converted to top-down RGBA/RGB on encode).
#[derive(Debug, Clone)]
pub struct BgraFrame {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes in BGRA order, top-down.
    pub data: Vec<u8>,
}

impl BgraFrame {
    /// Paint solid black over sensitive screen rectangles (password fields,
    /// password manager windows) with `pad` pixels margin before JPEG encoding.
    pub fn mask_rects(&mut self, origin: [f64; 2], rects: &[[f64; 4]], pad: f64) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let w = self.width as i64;
        let h = self.height as i64;
        for r in rects {
            let x0 = ((r[0] - origin[0] - pad).floor() as i64).clamp(0, w);
            let y0 = ((r[1] - origin[1] - pad).floor() as i64).clamp(0, h);
            let x1 = ((r[0] + r[2] - origin[0] + pad).ceil() as i64).clamp(0, w);
            let y1 = ((r[1] + r[3] - origin[1] + pad).ceil() as i64).clamp(0, h);
            for y in y0..y1 {
                let row = (y as usize) * (self.width as usize) * 4;
                for x in x0..x1 {
                    let idx = row + (x as usize) * 4;
                    self.data[idx] = 0;
                    self.data[idx + 1] = 0;
                    self.data[idx + 2] = 0;
                    self.data[idx + 3] = 255;
                }
            }
        }
    }

    /// Downscale preserving aspect ratio so `max(width, height) <= max_edge`.
    pub fn fit(&self, max_edge: u32) -> BgraFrame {
        let longest = self.width.max(self.height);
        if max_edge == 0 || longest <= max_edge || self.width == 0 || self.height == 0 {
            return self.clone();
        }
        let scale = max_edge as f64 / longest as f64;
        let nw = ((self.width as f64 * scale).round() as u32).max(1);
        let nh = ((self.height as f64 * scale).round() as u32).max(1);
        // Integrate the whole source footprint of each output pixel. Sampling
        // just its top-left corner drops narrow glyphs and small icon details.
        // Keep weights in integer subpixels, even for fractional scale factors.
        let axis = |index: u32, src: u32, dst: u32| {
            let unit = u64::from(dst);
            let left = u64::from(index) * u64::from(src);
            let right = left + u64::from(src);
            (left / unit..right.div_ceil(unit))
                .map(move |i| (i as usize, right.min((i + 1) * unit) - left.max(i * unit)))
        };
        let area = u64::from(self.width) * u64::from(self.height);
        let pixels = self.data.as_chunks::<4>().0;
        let mut out = Vec::with_capacity(nw as usize * nh as usize * 4);
        for y in 0..nh {
            let rows = axis(y, self.height, nh);
            for x in 0..nw {
                let columns = axis(x, self.width, nw);
                let mut sum = [0_u64; 4];
                for (sy, wy) in rows.clone() {
                    for (sx, wx) in columns.clone() {
                        let px = pixels[sy * self.width as usize + sx];
                        for k in 0..4 {
                            sum[k] += u64::from(px[k]) * wx * wy;
                        }
                    }
                }
                out.extend(sum.map(|value| ((value + area / 2) / area) as u8));
            }
        }
        BgraFrame {
            width: nw,
            height: nh,
            data: out,
        }
    }

    /// Encode to RGB JPEG at `quality` (1..=100).
    pub fn to_jpeg(&self, quality: u8) -> Result<Vec<u8>, String> {
        let (pixels, remainder) = self.data.as_chunks::<4>();
        if self.width == 0
            || self.height == 0
            || !remainder.is_empty()
            || u64::from(self.width) * u64::from(self.height) != pixels.len() as u64
        {
            return Err(tr!(
                "Invalid BGRA image dimensions",
                "Dimensioni dell’immagine BGRA non valide"
            )
            .into());
        }
        let mut rgb = Vec::with_capacity(pixels.len() * 3);
        for px in pixels {
            rgb.push(px[2]); // R
            rgb.push(px[1]); // G
            rgb.push(px[0]); // B
        }
        let mut buf = Cursor::new(Vec::new());
        let enc = JpegEncoder::new_with_quality(&mut buf, quality.clamp(30, 95));
        enc.write_image(&rgb, self.width, self.height, ColorType::Rgb8.into())
            .map_err(|e| {
                tr_format!(
                    "Cannot encode the JPEG image ({e})",
                    "Impossibile codificare l’immagine JPEG ({e})"
                )
            })?;
        Ok(buf.into_inner())
    }

    /// Small 32x18 luma thumbnail for the change gate.
    pub fn thumbnail(&self) -> Vec<u8> {
        let tw = 32usize;
        let th = 18usize;
        if self.width == 0 || self.height == 0 {
            return vec![0; tw * th];
        }
        let mut out = Vec::with_capacity(tw * th);
        for y in 0..th {
            let sy = (y * self.height as usize) / th;
            for x in 0..tw {
                let sx = (x * self.width as usize) / tw;
                let i = (sy * self.width as usize + sx) * 4;
                let luma =
                    (self.data[i] as u16 + self.data[i + 1] as u16 * 2 + self.data[i + 2] as u16)
                        / 4;
                out.push(luma as u8);
            }
        }
        out
    }
}

pub fn mean_abs_diff(a: &[u8], b: &[u8]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 255.0;
    }
    let sum: u64 = a.iter().zip(b).map(|(&x, &y)| x.abs_diff(y) as u64).sum();
    sum as f64 / a.len() as f64
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Physical screen region `[x, y, w, h]` covered by this frame.
    pub region: [f64; 4],
    pub masked_regions: usize,
    pub thumb: Vec<u8>,
}

/// Real-time OS monitor events (global hooks).
#[derive(Debug, Clone)]
pub enum MonitorEvent {
    /// User pressed Escape twice rapidly -> hard kill switch.
    KillSwitch,
    /// User manually clicked or typed during Drive -> pause agent.
    UserTakeover,
    /// Push-to-Talk hotkey pressed (`Ctrl+Space`).
    PttDown,
    /// Push-to-Talk hotkey released.
    PttUp,
}

/// Only browsers with a dedicated, local window-close action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Opera,
    Edge,
    Chrome,
    Firefox,
    Brave,
}

impl Browser {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Opera => "Opera",
            Self::Edge => "Edge",
            Self::Chrome => "Chrome",
            Self::Firefox => "Firefox",
            Self::Brave => "Brave",
        }
    }
}

/// Cross-platform OS engine facade.
pub trait PlatformEngine: Send + Sync {
    fn displays(&self) -> Vec<DisplayInfo>;
    fn windows(&self) -> Vec<WindowSummary>;
    fn cursor_pos(&self) -> (f64, f64);
    fn capture(
        &self,
        display_id: u32,
        private_target: Option<&ProcessIdentity>,
        max_edge: u32,
        jpeg_quality: u8,
    ) -> Result<CapturedFrame, String>;
    fn elements(
        &self,
        private_target: Option<&ProcessIdentity>,
        region: [f64; 4],
    ) -> Vec<UiElement>;
    fn execute(
        &self,
        action: &Action,
        mode: Mode,
        private_target: Option<&ProcessIdentity>,
        elements: &[UiElement],
    ) -> Result<String, String>;
    /// Execute against the exact physical region used to plan this action.
    /// Native backends also poll cancellation while executing long sequences.
    fn execute_checked(
        &self,
        action: &Action,
        mode: Mode,
        private_target: Option<&ProcessIdentity>,
        elements: &[UiElement],
        _region: [f64; 4],
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        if cancel.load(Ordering::SeqCst) {
            return Err(tr!("Action cancelled", "Azione annullata").into());
        }
        self.execute(action, mode, private_target, elements)
    }
    /// Request a normal close of a single, unambiguous browser window.
    /// Call only after explicit authorization for this action in Drive.
    fn close_browser(
        &self,
        _browser: Browser,
        _display_id: u32,
        _private_target: Option<&ProcessIdentity>,
        _cancel: &AtomicBool,
    ) -> Result<String, String> {
        Err(tr!(
            "Closing a browser directly requires Windows.",
            "La chiusura diretta del browser richiede Windows."
        )
        .into())
    }
    fn release_all(&self);
    fn exclude_window_from_capture(&self, hwnd: isize) -> Result<(), String>;
    fn clear_clipboard(&self) -> Result<(), String>;
}

/// Build the host OS native engine.
pub fn host_engine() -> Arc<dyn PlatformEngine> {
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsEngine::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxEngine)
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MacosEngine)
    }
}

/// Start the global OS monitor (Esc×2 kill switch, user takeover, Ctrl+Space PTT).
pub fn start_monitor(
    kill_flag: Arc<AtomicBool>,
) -> Result<broadcast::Receiver<MonitorEvent>, String> {
    #[cfg(windows)]
    {
        windows::monitor::start_hooks(kill_flag)
    }
    #[cfg(not(windows))]
    {
        let _ = kill_flag;
        let (_tx, rx) = broadcast::channel(64);
        Ok(rx)
    }
}

/// Only claim the OS-wide Ctrl+Space shortcut when speech input is enabled.
pub fn activate_ptt(enabled: bool) {
    #[cfg(windows)]
    windows::monitor::activate_ptt(enabled);
    #[cfg(not(windows))]
    let _ = enabled;
}

/// Audio capture & playback controller (16kHz mic input + 24kHz speaker output).
pub struct AudioController {
    #[cfg(windows)]
    inner: windows::audio::WasapiAudio,
}

impl AudioController {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            inner: windows::audio::WasapiAudio::new(),
        }
    }

    pub fn list_microphones() -> Result<Vec<String>, String> {
        #[cfg(windows)]
        {
            windows::audio::list_microphones()
        }
        #[cfg(not(windows))]
        {
            Ok(Vec::new())
        }
    }

    /// Start capturing 16 kHz mono PCM16 microphone chunks + live RMS level (`0.0..1.0`).
    pub fn start_mic(
        &self,
        device: &str,
        pcm_tx: tokio::sync::mpsc::Sender<Vec<i16>>,
        level_tx: tokio::sync::mpsc::Sender<f32>,
    ) -> Result<(), String> {
        #[cfg(windows)]
        {
            self.inner.start_mic(device, pcm_tx, level_tx)
        }
        #[cfg(not(windows))]
        {
            let _ = (device, pcm_tx, level_tx);
            Err(tr!(
                "This build does not support audio capture on this operating system.",
                "Questa versione non supporta l’acquisizione audio su questo sistema operativo."
            )
            .into())
        }
    }

    pub fn stop_mic(&self) {
        #[cfg(windows)]
        self.inner.stop_mic();
    }

    /// Play 24 kHz mono PCM16 speaker audio (Gemini Live voice replies).
    pub fn push_speaker_pcm24k(&self, samples: &[i16]) {
        #[cfg(windows)]
        self.inner.push_speaker_pcm24k(samples);
        #[cfg(not(windows))]
        let _ = samples;
    }

    /// Immediately cut spoken playback (on interruption or Esc).
    pub fn clear_speaker(&self) {
        #[cfg(windows)]
        self.inner.clear_speaker();
    }

    pub async fn test_speaker(&self) -> Result<(), String> {
        #[cfg(windows)]
        {
            self.push_speaker_pcm24k(&windows::audio::test_tone());
            while self.inner.speaker_pending()? {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            Ok(())
        }
        #[cfg(not(windows))]
        Err(tr!(
            "Diagnostics are available on Windows.",
            "Diagnostica disponibile su Windows"
        )
        .into())
    }
}

impl Default for AudioController {
    fn default() -> Self {
        Self::new()
    }
}

/// Encode 16 kHz mono PCM16 samples into an in-memory WAV buffer for STT APIs.
pub fn pcm16_to_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_preserves_thin_strokes_and_fractional_pixel_coverage() {
        let line = BgraFrame {
            width: 3,
            height: 1,
            data: vec![0, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 255],
        };
        assert_eq!(line.fit(2).data, [85, 0, 0, 255, 85, 0, 0, 255]);
        let wide = BgraFrame {
            width: 344,
            height: 144,
            data: [24, 42, 128, 255].repeat(344 * 144),
        };
        let scaled = wide.fit(192);
        assert_eq!((scaled.width, scaled.height), (192, 80));
        assert!(
            scaled
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [24, 42, 128, 255])
        );
    }

    #[test]
    fn masks_sensitive_rects_with_padding() {
        let mut frame = BgraFrame {
            width: 20,
            height: 20,
            data: vec![200; 20 * 20 * 4],
        };
        frame.mask_rects([0.0, 0.0], &[[5.0, 5.0, 4.0, 4.0]], 2.0);
        // Inside padded box [3..11, 3..11] -> black
        let idx = (6 * 20 + 6) * 4;
        assert_eq!(&frame.data[idx..idx + 3], &[0, 0, 0]);
        // Corner (0, 0) untouched
        assert_eq!(&frame.data[0..3], &[200, 200, 200]);
    }

    #[test]
    fn sensitive_exe_matching() {
        assert!(is_sensitive_exe(
            r"C:\Program Files\Bitwarden\Bitwarden.exe"
        ));
        assert!(is_sensitive_exe("1Password.exe"));
        assert!(!is_sensitive_exe("notepad.exe"));
    }

    #[test]
    fn masks_negative_origin_before_thumbnail_and_jpeg() {
        let mut f = BgraFrame {
            width: 64,
            height: 36,
            data: vec![255; 64 * 36 * 4],
        };
        f.mask_rects([-64., 100.], &[[-65., 95., 34., 48.]], 0.);
        let thumb = f.thumbnail();
        assert_eq!(thumb[0], 0);
        assert_eq!(thumb[31], 255);
        let jpeg = f.fit(32).to_jpeg(85).unwrap();
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(image.dimensions(), (32, 18));
        assert!(image.get_pixel(2, 4)[0] < 5);
        assert!(image.get_pixel(30, 4)[0] > 250);
        f.data.pop();
        assert!(f.to_jpeg(85).is_err());
    }

    #[test]
    fn wav_header_and_samples_use_pcm16_mono_little_endian() {
        let wav = pcm16_to_wav(&[i16::MIN, 0, i16::MAX], 16000);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(&wav[24..28], &16000_u32.to_le_bytes());
        assert_eq!(&wav[40..44], &6_u32.to_le_bytes());
        assert_eq!(&wav[44..], &[0, 128, 0, 0, 255, 127]);
    }
}
