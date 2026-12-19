//! Linux platform backend (compilable secondary target; X11/Wayland/AT-SPI hooks).

use kestrel_protocol::{Action, DisplayInfo, Mode, ProcessIdentity, UiElement, WindowSummary, tr};

use crate::{CapturedFrame, PlatformEngine};

pub struct LinuxEngine;

impl PlatformEngine for LinuxEngine {
    fn displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo {
            id: 1,
            primary: true,
            origin_x: 0,
            origin_y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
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
            "Screen capture on Linux requires X11 or the Wayland portal.",
            "L’acquisizione dello schermo su Linux richiede X11 o il portale Wayland."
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
            "Mouse and keyboard control on Linux requires XTest or the RemoteDesktop portal.",
            "Il controllo di mouse e tastiera su Linux richiede XTest o il portale RemoteDesktop."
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
