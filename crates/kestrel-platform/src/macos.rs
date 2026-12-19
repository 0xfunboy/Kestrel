//! macOS platform backend (compilable secondary target; ScreenCaptureKit/CGEvent/AX hooks).

use kestrel_protocol::{Action, DisplayInfo, Mode, ProcessIdentity, UiElement, WindowSummary, tr};

use crate::{CapturedFrame, PlatformEngine};

pub struct MacosEngine;

impl PlatformEngine for MacosEngine {
    fn displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo {
            id: 1,
            primary: true,
            origin_x: 0,
            origin_y: 0,
            width: 1440,
            height: 900,
            scale: 2.0,
        }]
    }

    fn windows(&self) -> Vec<WindowSummary> {
        Vec::new()
    }

    fn cursor_pos(&self) -> (f64, f64) {
        (0.0, 0.0)
    }

    fn capture(
        &self,
        _: u32,
        _: Option<&ProcessIdentity>,
        _: u32,
        _: u8,
    ) -> Result<CapturedFrame, String> {
        Err(tr!(
            "Screen capture on macOS requires ScreenCaptureKit.",
            "L’acquisizione dello schermo su macOS richiede ScreenCaptureKit."
        )
        .into())
    }

    fn elements(&self, _: Option<&ProcessIdentity>, _: [f64; 4]) -> Vec<UiElement> {
        Vec::new()
    }

    fn execute(
        &self,
        _: &Action,
        mode: Mode,
        _: Option<&ProcessIdentity>,
        _: &[UiElement],
    ) -> Result<String, String> {
        if mode.posts_nothing() {
            return Ok("dry-run".into());
        }
        Err(tr!(
            "Mouse and keyboard control on macOS requires CGEvent and Accessibility (AX).",
            "Il controllo di mouse e tastiera su macOS richiede CGEvent e Accessibilità (AX)."
        )
        .into())
    }

    fn release_all(&self) {}
    fn exclude_window_from_capture(&self, _: isize) -> Result<(), String> {
        Ok(())
    }
    fn clear_clipboard(&self) -> Result<(), String> {
        Ok(())
    }
}
