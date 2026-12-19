//! UI Automation is scoped to the window observed during capture. Re-find
//! controls under that same root instead of hitting whichever window now
//! occupies a point. Never retrieve a control's value.

use std::sync::atomic::AtomicBool;

use kestrel_protocol::UiElement;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationInvokePattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_TabItemControlTypeId, UIA_TogglePatternId,
    UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface};

use super::{
    Observation,
    input::check_cancel,
    probe::{self, WindowToken},
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Automation {
    // Drop interfaces before balancing CoInitializeEx, including S_FALSE.
    client: IUIAutomation2,
    _apartment: Apartment,
}

impl Automation {
    fn new() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| format!("COM initialization failed: {e}"))?;
            let apartment = Apartment;
            let client: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("UI Automation unavailable: {e}"))?;
            let _ = client.SetConnectionTimeout(800);
            let _ = client.SetTransactionTimeout(1200);
            Ok(Self {
                client,
                _apartment: apartment,
            })
        }
    }

    fn password_rects(
        &self,
        token: WindowToken,
        cond: &IUIAutomationCondition,
    ) -> Option<Vec<[f64; 4]>> {
        unsafe {
            let root = self.client.ElementFromHandle(token.handle()).ok()?;
            if root.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let found = root.FindAll(TreeScope_Descendants, cond).ok()?;
            let len = found.Length().ok()?;
            if !(0..=128).contains(&len) {
                return None;
            }
            let mut rects = Vec::new();
            for i in 0..len {
                let el = found.GetElement(i).ok()?;
                if !el.CurrentIsOffscreen().ok()?.as_bool() {
                    let r = physical_rect(el.CurrentBoundingRectangle().ok()?);
                    if r[2] <= 0.0 || r[3] <= 0.0 {
                        return None;
                    }
                    rects.push(r);
                }
            }
            Some(rects)
        }
    }
}

pub(super) fn mask_passwords(observation: &mut Observation) -> Result<(), String> {
    let automation = Automation::new()?;
    let cond = unsafe {
        automation
            .client
            .CreatePropertyCondition(UIA_IsPasswordPropertyId, &VARIANT::from(true))
    }
    .map_err(|e| format!("password detection unavailable: {e}"))?;
    for &(token, rect) in &observation.windows {
        let masks = automation
            .password_rects(token, &cond)
            .filter(|_| token.verify().ok() == Some(rect));
        if let Some(rects) = masks {
            observation.masks.extend(rects);
        } else if observation.private.is_some() {
            return Err("cannot verify privacy of private window; capture refused".into());
        } else {
            // UIA failures and unstable windows are masked, never treated as
            // evidence that there were no password fields.
            observation.masks.push(rect);
        }
    }
    Ok(())
}

fn physical_rect(r: RECT) -> [f64; 4] {
    [
        r.left as f64,
        r.top as f64,
        r.right as f64 - r.left as f64,
        r.bottom as f64 - r.top as f64,
    ]
}

fn role_label(ct: i32) -> Option<&'static str> {
    if ct == UIA_ButtonControlTypeId.0 {
        Some("button")
    } else if ct == UIA_EditControlTypeId.0 {
        Some("field")
    } else if ct == UIA_DocumentControlTypeId.0 {
        Some("document")
    } else if ct == UIA_HyperlinkControlTypeId.0 {
        Some("link")
    } else if ct == UIA_MenuItemControlTypeId.0 {
        Some("menuitem")
    } else if ct == UIA_CheckBoxControlTypeId.0 {
        Some("checkbox")
    } else if ct == UIA_RadioButtonControlTypeId.0 {
        Some("radio")
    } else if ct == UIA_ComboBoxControlTypeId.0 {
        Some("combobox")
    } else if ct == UIA_TabItemControlTypeId.0 {
        Some("tab")
    } else if ct == UIA_ListItemControlTypeId.0 {
        Some("item")
    } else {
        None
    }
}

fn describe(
    el: &IUIAutomationElement,
    token: WindowToken,
    observation: &Observation,
    id: u32,
) -> Option<UiElement> {
    unsafe {
        if el.CurrentIsPassword().ok()?.as_bool()
            || el.CurrentIsOffscreen().ok()?.as_bool()
            || el.CurrentProcessId().ok()? as u32 != token.pid
        {
            return None;
        }
        let role = role_label(el.CurrentControlType().ok()?.0)?;
        let rect = physical_rect(el.CurrentBoundingRectangle().ok()?);
        let [x, y, w, h] = rect;
        let region = observation.region;
        if w < 4.0
            || h < 4.0
            || !probe::contains(region, x, y)
            || !probe::contains(region, x + w - 1., y + h - 1.)
            || observation
                .masks
                .iter()
                .any(|mask| probe::intersects(*mask, rect))
        {
            return None;
        }
        let name = el.CurrentName().ok()?.to_string();
        let name = name.trim().chars().take(80).collect::<String>();
        if name.is_empty() && role != "field" {
            return None;
        }
        Some(UiElement {
            id,
            role: role.to_string(),
            name,
            dialog: None,
            rect: [x - region[0], y - region[1], w, h],
            focused: el.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool()),
        })
    }
}

fn controls(
    automation: &Automation,
    observation: &Observation,
    token: WindowToken,
) -> Result<Vec<(UiElement, IUIAutomationElement)>, String> {
    observation.verify_window(token)?;
    let mut out = Vec::new();
    unsafe {
        let enabled = automation
            .client
            .CreatePropertyCondition(UIA_IsEnabledPropertyId, &VARIANT::from(true))
            .map_err(|e| e.to_string())?;
        let root = automation
            .client
            .ElementFromHandle(token.handle())
            .map_err(|e| e.to_string())?;
        let found = root
            .FindAll(TreeScope_Descendants, &enabled)
            .map_err(|e| e.to_string())?;
        for i in 0..found.Length().unwrap_or(0).min(240) {
            if out.len() >= 80 {
                break;
            }
            let Ok(el) = found.GetElement(i) else {
                continue;
            };
            if let Some(summary) = describe(&el, token, observation, (out.len() + 1) as u32) {
                out.push((summary, el));
            }
        }
    }
    observation.verify_window(token)?;
    Ok(out)
}

pub(super) fn read_elements(observation: &Observation) -> Vec<UiElement> {
    let Some(token) = observation.active else {
        return Vec::new();
    };
    let Ok(automation) = Automation::new() else {
        return Vec::new();
    };
    controls(&automation, observation, token)
        .unwrap_or_default()
        .into_iter()
        .map(|(summary, _)| summary)
        .collect()
}

pub(super) fn check_keyboard_target(token: WindowToken) -> Result<(), String> {
    let automation = Automation::new()?;
    let focused =
        unsafe { automation.client.GetFocusedElement() }.map_err(|_| "no focused control")?;
    unsafe {
        if focused.CurrentProcessId().ok() != Some(token.pid as i32)
            || !focused.CurrentIsPassword().is_ok_and(|v| !v.as_bool())
        {
            return Err("cannot verify keyboard focus or focused control is a password".into());
        }
    }
    Ok(())
}

fn same_control(current: &UiElement, original: &UiElement) -> bool {
    current.role == original.role && current.name == original.name && current.rect == original.rect
}

pub(super) fn act_on_element(
    el: &UiElement,
    observation: &Observation,
    text: Option<&str>,
    focus_only: bool,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let token = observation.active.ok_or("no observed window")?;
    let automation = Automation::new()?;
    let controls = controls(&automation, observation, token)?;
    let mut matches = controls
        .iter()
        .filter(|(candidate, _)| same_control(candidate, el));
    let (_, target) = matches.next().ok_or("control changed since capture")?;
    if matches.next().is_some() {
        return Err("ambiguous control".into());
    }
    let verify = || -> Result<(), String> {
        observation.verify_window(token)?;
        if !describe(target, token, observation, el.id).is_some_and(|c| same_control(&c, el)) {
            return Err("control is no longer available".into());
        }
        check_cancel(cancel)
    };

    unsafe {
        if focus_only {
            verify()?;
            target
                .SetFocus()
                .map_err(|e| format!("SetFocus failed: {e}"))?;
            return Ok(format!("focused #{}", el.id));
        }
        if let Some(txt) = text {
            if !matches!(el.role.as_str(), "field" | "document" | "combobox") {
                return Err("control is not an editable field".into());
            }
            let pattern = target
                .GetCurrentPattern(UIA_ValuePatternId)
                .and_then(|p| p.cast::<IUIAutomationValuePattern>())
                .map_err(|_| "control does not support UIA ValuePattern")?;
            if !pattern.CurrentIsReadOnly().is_ok_and(|b| !b.as_bool()) {
                return Err("field is not writable".into());
            }
            verify()?;
            pattern
                .SetValue(&BSTR::from(txt))
                .map_err(|e| format!("SetValue failed: {e}"))?;
            return Ok(format!("set value of #{}", el.id));
        }
        if let Ok(pat) = target.GetCurrentPattern(UIA_InvokePatternId)
            && let Ok(inv) = pat.cast::<IUIAutomationInvokePattern>()
        {
            verify()?;
            inv.Invoke().map_err(|e| format!("Invoke failed: {e}"))?;
            return Ok(format!("invoked #{}", el.id));
        }
        if let Ok(pat) = target.GetCurrentPattern(UIA_TogglePatternId)
            && let Ok(tog) = pat.cast::<IUIAutomationTogglePattern>()
        {
            verify()?;
            tog.Toggle().map_err(|e| format!("Toggle failed: {e}"))?;
            return Ok(format!("toggled #{}", el.id));
        }
        Err("control has no supported invocation pattern".into())
    }
}
