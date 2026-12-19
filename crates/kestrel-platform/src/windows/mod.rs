//! Windows 10/11 first-class native platform backend for Kestrel.

pub mod audio;
pub mod ax;
mod browser;
pub mod capture;
pub mod input;
pub mod monitor;
pub mod privacy;
pub mod probe;

#[cfg(test)]
mod fixture;

use kestrel_protocol::{Action, DisplayInfo, Mode, ProcessIdentity, UiElement, WindowSummary, tr};
use std::sync::{Mutex, atomic::AtomicBool};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

use crate::{Browser, CapturedFrame, PlatformEngine};

#[derive(Clone, Debug)]
struct Observation {
    region: [f64; 4],
    private: Option<ProcessIdentity>,
    active: Option<probe::WindowToken>,
    windows: Vec<(probe::WindowToken, [f64; 4])>,
    masks: Vec<[f64; 4]>,
}

impl Observation {
    fn validate(&self, private: Option<&ProcessIdentity>, region: [f64; 4]) -> Result<(), String> {
        if self.private.as_ref() != private || self.region != region {
            return Err(tr!(
                "The target or capture area has changed.",
                "La destinazione o l’area di acquisizione è cambiata."
            )
            .into());
        }
        if let Some(target) = private {
            let window = self.active.filter(|w| w.matches(target)).ok_or(tr!(
                "The private app is no longer available.",
                "L’app privata non è più disponibile."
            ))?;
            if window.verify()? != self.region {
                return Err(tr!("The private window moved or changed size. Capture it again.", "La finestra privata è stata spostata o ridimensionata. Richiedi una nuova cattura.").into());
            }
        }
        Ok(())
    }

    fn verify_window(&self, token: probe::WindowToken) -> Result<(), String> {
        let rect = token.verify()?;
        if !self.windows.contains(&(token, rect)) {
            return Err(tr!(
                "The window has changed. Capture it again.",
                "La finestra è cambiata. Richiedi una nuova cattura."
            )
            .into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct CaptureState {
    generation: u64,
    observed: Option<Observation>,
}

pub struct WindowsEngine {
    capture: Mutex<CaptureState>,
}

impl WindowsEngine {
    pub fn new() -> Self {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        probe::external_foreground();
        Self {
            capture: Mutex::default(),
        }
    }

    fn observed(&self) -> Result<Observation, String> {
        self.capture
            .lock()
            .unwrap()
            .observed
            .clone()
            .ok_or_else(|| {
                tr!(
                    "No current screen capture is available.",
                    "Nessuna cattura dello schermo disponibile."
                )
                .into()
            })
    }
}

impl Default for WindowsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformEngine for WindowsEngine {
    fn displays(&self) -> Vec<DisplayInfo> {
        probe::displays()
    }

    fn windows(&self) -> Vec<WindowSummary> {
        probe::windows()
    }

    fn cursor_pos(&self) -> (f64, f64) {
        probe::cursor_pos()
    }

    fn capture(
        &self,
        display_id: u32,
        private_target: Option<&ProcessIdentity>,
        max_edge: u32,
        jpeg_quality: u8,
    ) -> Result<CapturedFrame, String> {
        // A timed-out PrintWindow may return after a newer task has started.
        // Never allow it to overwrite the observation used by the new task.
        let generation = {
            let mut state = self.capture.lock().unwrap();
            state.generation = state.generation.wrapping_add(1);
            state.observed = None;
            state.generation
        };
        let (frame, observation) =
            capture::capture_screen(display_id, private_target, max_edge, jpeg_quality)?;
        let mut state = self.capture.lock().unwrap();
        if state.generation != generation {
            return Err(tr!(
                "A newer screen capture replaced this one.",
                "Una nuova cattura ha sostituito la precedente."
            )
            .into());
        }
        state.observed = Some(observation);
        Ok(frame)
    }

    fn elements(
        &self,
        private_target: Option<&ProcessIdentity>,
        region: [f64; 4],
    ) -> Vec<UiElement> {
        let Ok(observed) = self.observed() else {
            return Vec::new();
        };
        if observed.validate(private_target, region).is_err() {
            return Vec::new();
        }
        ax::read_elements(&observed)
    }

    fn execute(
        &self,
        action: &Action,
        mode: Mode,
        private_target: Option<&ProcessIdentity>,
        elements: &[UiElement],
    ) -> Result<String, String> {
        if mode.posts_nothing() {
            return Ok(format!("[{}] simulated", mode.as_str()));
        }
        self.execute_checked(
            action,
            mode,
            private_target,
            elements,
            self.observed()?.region,
            &AtomicBool::new(false),
        )
    }

    fn execute_checked(
        &self,
        action: &Action,
        mode: Mode,
        private_target: Option<&ProcessIdentity>,
        elements: &[UiElement],
        region: [f64; 4],
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        if mode.posts_nothing() {
            return Ok(format!("[{}] simulated", mode.as_str()));
        }
        let observed = self.observed()?;
        observed.validate(private_target, region)?;
        input::execute_action(action, mode, elements, &observed, cancel)
    }

    fn close_browser(
        &self,
        browser: Browser,
        display_id: u32,
        private_target: Option<&ProcessIdentity>,
        cancel: &AtomicBool,
    ) -> Result<String, String> {
        browser::close(browser, display_id, private_target, cancel)
    }

    fn release_all(&self) {
        input::release_all();
    }

    fn exclude_window_from_capture(&self, hwnd: isize) -> Result<(), String> {
        privacy::exclude_window_from_capture(hwnd)
    }

    fn clear_clipboard(&self) -> Result<(), String> {
        privacy::clear_clipboard()
    }
}
