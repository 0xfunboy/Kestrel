//! Core data structures shared across every Kestrel crate (protocol, safety,
//! platform backends, Rust AI brain, and Tauri v2 UI).

pub mod keys;
mod language;
pub mod parser;
pub use language::Language;

use serde::{Deserialize, Serialize};

/// Operating modes — identical semantics to Freefall/Skydive, DryRun by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    DryRun,
    Background,
    Drive,
    Guide,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::DryRun => "dry-run",
            Mode::Background => "background",
            Mode::Drive => "drive",
            Mode::Guide => "guide",
        }
    }

    /// True when the mode never injects mouse or keyboard input.
    pub fn posts_nothing(self) -> bool {
        matches!(self, Mode::DryRun | Mode::Guide)
    }
}

/// Companion / Mini Avatar visual states (rendered at 60fps on the overlay).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AvatarState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Working,
    WaitingConfirm,
    Paused,
    Error,
    Done,
}

/// Target operating system for platform-specific safety rules and key maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
    Macos,
}

impl Platform {
    pub fn host() -> Self {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Macos
        } else {
            Platform::Linux
        }
    }
}

/// Coordinate space emitted by a vision/computer-use model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoordSpace {
    /// Normalized 0..1000 grid (Gemini native Computer Use & Gemini vision).
    Norm1000,
    /// Raw screenshot pixels.
    Pixels,
}

/// Map model coordinates into physical screen coordinates given a capture region.
pub fn map_coords(
    x: f64,
    y: f64,
    space: CoordSpace,
    frame_w: u32,
    frame_h: u32,
    region: [f64; 4],
) -> (f64, f64) {
    let (fx, fy) = match space {
        CoordSpace::Norm1000 => (
            (x.clamp(0.0, 1000.0) / 1000.0) * region[2],
            (y.clamp(0.0, 1000.0) / 1000.0) * region[3],
        ),
        CoordSpace::Pixels => {
            let sx = if frame_w > 0 {
                region[2] / frame_w as f64
            } else {
                1.0
            };
            let sy = if frame_h > 0 {
                region[3] / frame_h as f64
            } else {
                1.0
            };
            (x * sx, y * sy)
        }
    };
    // Right and bottom are exclusive in Win32. The grid endpoint belongs
    // to the last pixel of this display, even on a negative-origin monitor.
    (
        region[0] + fx.clamp(0.0, (region[2] - 1.0).max(0.0)),
        region[1] + fy.clamp(0.0, (region[3] - 1.0).max(0.0)),
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum Action {
    Click {
        x: f64,
        y: f64,
    },
    DoubleClick {
        x: f64,
        y: f64,
    },
    RightClick {
        x: f64,
        y: f64,
    },
    Move {
        x: f64,
        y: f64,
    },
    Drag {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Scroll {
        x: Option<f64>,
        y: Option<f64>,
        dx: f64,
        dy: f64,
    },
    Type {
        text: String,
    },
    Press {
        keys: Vec<String>,
    },
    Hold {
        key: String,
        modifier: bool,
    },
    Release {
        key: String,
    },
    Wait {
        ms: u64,
    },
    Open {
        target: String,
    },
    Focus {
        id: u32,
    },
    ElPress {
        id: u32,
    },
    ElType {
        id: u32,
        text: String,
    },
    Point {
        x: f64,
        y: f64,
        label: Option<String>,
    },
    PointElement {
        id: u32,
        label: Option<String>,
    },
    Circle {
        x: f64,
        y: f64,
        r: f64,
    },
    Arrow {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Highlight {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    ClearOverlay,
    Say {
        text: String,
    },
    Done {
        summary: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub action: Action,
    pub raw: String,
}

impl Command {
    pub fn is_guide_only(&self) -> bool {
        matches!(
            self.action,
            Action::Point { .. }
                | Action::PointElement { .. }
                | Action::Circle { .. }
                | Action::Arrow { .. }
                | Action::Highlight { .. }
                | Action::ClearOverlay
                | Action::Say { .. }
                | Action::Done { .. }
                | Action::Wait { .. }
        )
    }

    pub fn is_mutating(&self) -> bool {
        matches!(
            self.action,
            Action::Click { .. }
                | Action::DoubleClick { .. }
                | Action::RightClick { .. }
                | Action::Drag { .. }
                | Action::Move { .. }
                | Action::Scroll { .. }
                | Action::Focus { .. }
                | Action::Type { .. }
                | Action::Press { .. }
                | Action::Hold { .. }
                | Action::Release { .. }
                | Action::Open { .. }
                | Action::ElPress { .. }
                | Action::ElType { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub primary: bool,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Stable process start timestamp (FILETIME on Windows) to defeat PID reuse.
    pub start_time: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowSummary {
    pub hwnd: isize,
    pub pid: u32,
    pub start_time: u64,
    pub exe_name: String,
    pub title: String,
    pub rect: [f64; 4],
    pub sensitive: bool,
}

/// Interactive UI element read from OS Accessibility (Windows UIA / AT-SPI / AX).
/// Password fields are NEVER included.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiElement {
    pub id: u32,
    pub role: String,
    pub name: String,
    pub dialog: Option<String>,
    /// Bounding box in frame coordinates `[x, y, w, h]`.
    pub rect: [f64; 4],
    pub focused: bool,
}

/// Overlay drawing primitive streamed to the click-through Tauri overlay window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayMark {
    Point {
        x: f64,
        y: f64,
        label: Option<String>,
    },
    Circle {
        x: f64,
        y: f64,
        r: f64,
    },
    Arrow {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
    Highlight {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Clear,
}

/// Confirmation prompt sent to the HUD window (excluded from screen capture).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfirmRequest {
    pub id: String,
    pub command: String,
    pub reason: String,
    pub risk: Option<f64>,
    pub countdown_s: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_scaled_pixels_and_grid_edges_inside_display() {
        let screen = [-1920., -100., 1920., 1080.];
        assert_eq!(
            map_coords(1000., 1000., CoordSpace::Norm1000, 960, 540, screen),
            (-1., 979.)
        );
        assert_eq!(
            map_coords(480., 270., CoordSpace::Pixels, 960, 540, screen),
            (-960., 440.)
        );
        assert_eq!(
            map_coords(500., 500., CoordSpace::Norm1000, 960, 540, screen),
            (-960., 440.)
        );
    }
}
