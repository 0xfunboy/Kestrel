//! UI Automation is scoped to the window observed during capture. Re-find
//! controls under that same root instead of hitting whichever window now
//! occupies a point. Never retrieve a control's value.

use std::sync::atomic::AtomicBool;

use kestrel_protocol::UiElement;
use kestrel_protocol::{tr, tr_format};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCondition, IUIAutomationElement,
    IUIAutomationInvokePattern, IUIAutomationTogglePattern, IUIAutomationValuePattern,
    TreeScope_Descendants, UIA_BoundingRectanglePropertyId, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ComboBoxControlTypeId, UIA_ControlTypePropertyId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HasKeyboardFocusPropertyId,
    UIA_HyperlinkControlTypeId, UIA_InvokePatternId, UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_ListItemControlTypeId,
    UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_ProcessIdPropertyId,
    UIA_RadioButtonControlTypeId, UIA_TabItemControlTypeId, UIA_TogglePatternId,
    UIA_ValuePatternId,
};
use windows::core::{BSTR, Interface};

use super::{
    Observation,
    input::check_cancel,
    probe::{self, WindowToken},
};

const MAX_APP_CONTROLS: usize = 80;
const MAX_DESKTOP_ICONS: usize = 512;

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
                .map_err(|e| {
                    tr_format!(
                        "Cannot initialize COM ({e})",
                        "Impossibile inizializzare COM ({e})"
                    )
                })?;
            let apartment = Apartment;
            let client: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(|e| {
                    tr_format!(
                        "UI Automation is unavailable ({e})",
                        "UI Automation non è disponibile ({e})"
                    )
                })?;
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
    .map_err(|e| {
        tr_format!(
            "Cannot identify password fields ({e})",
            "Impossibile identificare i campi password ({e})"
        )
    })?;
    for &(token, rect) in &observation.windows {
        let masks = automation
            .password_rects(token, &cond)
            .filter(|_| token.verify().ok() == Some(rect));
        if let Some(rects) = masks {
            observation.masks.extend(rects);
        } else if observation.private.is_some() {
            return Err(tr!("Capture blocked because Kestrel could not verify the private window’s privacy protections.", "Cattura bloccata perché Kestrel non ha potuto verificare le protezioni della finestra privata.").into());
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
    desktop: bool,
    cached: bool,
) -> Option<UiElement> {
    unsafe {
        // A single batched UIA read avoids thousands of cross-process calls
        // on dense desktops. Immediately before a dispatch always read live.
        macro_rules! prop {
            ($cache:ident, $live:ident) => {
                if cached { el.$cache() } else { el.$live() }
            };
        }
        if prop!(CachedIsPassword, CurrentIsPassword).ok()?.as_bool()
            || prop!(CachedIsOffscreen, CurrentIsOffscreen).ok()?.as_bool()
            || prop!(CachedProcessId, CurrentProcessId).ok()? as u32 != token.pid
        {
            return None;
        }
        let role = role_label(prop!(CachedControlType, CurrentControlType).ok()?.0)?;
        let rect = physical_rect(prop!(CachedBoundingRectangle, CurrentBoundingRectangle).ok()?);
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
        let role = if desktop {
            if role != "item" || !visible_icon(observation, token, rect) {
                return None;
            }
            "desktop-icon"
        } else {
            role
        };
        let name = prop!(CachedName, CurrentName).ok()?.to_string();
        if desktop && name.chars().count() > 80 {
            return None;
        }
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
            focused: prop!(CachedHasKeyboardFocus, CurrentHasKeyboardFocus)
                .is_ok_and(|b| b.as_bool()),
        })
    }
}

// Never export another window's covered desktop labels or let a stale
// position select an icon which has since been obscured.
fn visible_icon(observation: &Observation, token: WindowToken, rect: [f64; 4]) -> bool {
    if observation.private.is_some() {
        return false;
    }
    let [x, y, w, h] = rect;
    let point = POINT {
        x: (x + w / 2.).round() as i32,
        y: (y + h / 2.).round() as i32,
    };
    observation
        .windows
        .iter()
        .find(|(_, r)| probe::intersects(*r, rect))
        .is_some_and(|(front, _)| *front == token)
        && probe::window_at(point) == token.handle()
}

fn controls(
    automation: &Automation,
    observation: &Observation,
    token: WindowToken,
) -> Result<Vec<(UiElement, IUIAutomationElement)>, String> {
    observation.verify_window(token)?;
    let mut out = Vec::new();
    let desktop = probe::desktop_host(token);
    unsafe {
        let enabled = automation
            .client
            .CreatePropertyCondition(UIA_IsEnabledPropertyId, &VARIANT::from(true))
            .map_err(|e| e.to_string())?;
        let root = automation
            .client
            .ElementFromHandle(token.handle())
            .map_err(|e| e.to_string())?;
        let found = if desktop {
            if observation.private.is_some() {
                return Ok(out);
            }
            let client = &automation.client;
            let items = client
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &VARIANT::from(UIA_ListItemControlTypeId.0),
                )
                .map_err(|e| e.to_string())?;
            let enabled_items = client
                .CreateAndCondition(&enabled, &items)
                .map_err(|e| e.to_string())?;
            let cache = client.CreateCacheRequest().map_err(|e| e.to_string())?;
            for property in [
                UIA_IsPasswordPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_ProcessIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_NamePropertyId,
                UIA_HasKeyboardFocusPropertyId,
            ] {
                cache.AddProperty(property).map_err(|e| e.to_string())?;
            }
            root.FindAllBuildCache(TreeScope_Descendants, &enabled_items, &cache)
        } else {
            root.FindAll(TreeScope_Descendants, &enabled)
        }
        .map_err(|e| e.to_string())?;
        let (limit, scan) = if desktop {
            (MAX_DESKTOP_ICONS, 1024)
        } else {
            (MAX_APP_CONTROLS, 240)
        };
        for i in 0..found.Length().unwrap_or(0).min(scan) {
            if out.len() >= limit {
                break;
            }
            let Ok(el) = found.GetElement(i) else {
                continue;
            };
            if let Some(summary) = describe(
                &el,
                token,
                observation,
                (out.len() + 1) as u32,
                desktop,
                desktop,
            ) {
                out.push((summary, el));
            }
        }
    }
    observation.verify_window(token)?;
    Ok(out)
}

pub(super) fn read_elements(observation: &Observation) -> Vec<UiElement> {
    let Ok(automation) = Automation::new() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut icons = 0;
    let mut append = |token| {
        if icons >= MAX_DESKTOP_ICONS {
            return;
        }
        for (mut el, _) in controls(&automation, observation, token).unwrap_or_default() {
            if el.role == "desktop-icon" {
                if icons >= MAX_DESKTOP_ICONS {
                    break;
                }
                icons += 1;
            }
            el.id = (out.len() + 1) as u32;
            out.push(el);
        }
    };
    if let Some(token) = observation.active {
        append(token);
    }
    if observation.private.is_none() {
        // A fully covered desktop contributes no controls. Avoid an expensive
        // UIA query for all its descendants in the common maximized case.
        let [x, y, w, h] = observation.region;
        for &(token, r) in &observation.windows {
            if probe::desktop_host(token) {
                if Some(token) != observation.active {
                    append(token);
                }
            } else if probe::contains(r, x, y) && probe::contains(r, x + w - 1., y + h - 1.) {
                break;
            }
        }
    }
    out
}

pub(super) fn check_keyboard_target(token: WindowToken) -> Result<(), String> {
    let automation = Automation::new()?;
    let focused = unsafe { automation.client.GetFocusedElement() }.map_err(|_| {
        tr!(
            "No control has keyboard focus.",
            "Nessun controllo ha il focus della tastiera."
        )
    })?;
    unsafe {
        if focused.CurrentProcessId().ok() != Some(token.pid as i32)
            || !focused.CurrentIsPassword().is_ok_and(|v| !v.as_bool())
        {
            return Err(tr!("Kestrel could not verify the keyboard target or a password field is active.", "Kestrel non ha potuto verificare la destinazione della tastiera oppure è attivo un campo password.").into());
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
    let desktop = el.role == "desktop-icon";
    let token = if desktop {
        if text.is_some() || focus_only || observation.private.is_some() {
            return Err(tr!(
                "Only desktop icon activation is supported.",
                "Le icone del desktop possono solo essere attivate."
            )
            .into());
        }
        let [x, y, w, h] = el.rect;
        let area = [x + observation.region[0], y + observation.region[1], w, h];
        observation
            .windows
            .iter()
            .find(|(_, r)| probe::intersects(*r, area))
            .map(|(token, _)| *token)
            .filter(|token| probe::desktop_host(*token) && visible_icon(observation, *token, area))
    } else {
        observation.active
    }
    .ok_or(tr!(
        "The capture contains no active window.",
        "Nessuna finestra attiva nella cattura."
    ))?;
    let automation = Automation::new()?;
    let controls = controls(&automation, observation, token)?;
    let mut matches = controls
        .iter()
        .filter(|(candidate, _)| same_control(candidate, el));
    let (_, target) = matches.next().ok_or(tr!(
        "The control has changed since the capture.",
        "Il controllo è cambiato dopo la cattura."
    ))?;
    if matches.next().is_some() {
        return Err(tr!(
            "More than one control matches.",
            "Più controlli corrispondono alla richiesta."
        )
        .into());
    }
    let verify = || -> Result<(), String> {
        observation.verify_window(token)?;
        if !describe(target, token, observation, el.id, desktop, false)
            .is_some_and(|c| same_control(&c, el))
        {
            return Err(tr!(
                "The control is no longer available.",
                "Il controllo non è più disponibile."
            )
            .into());
        }
        check_cancel(cancel)
    };

    unsafe {
        if focus_only {
            verify()?;
            target.SetFocus().map_err(|e| {
                tr_format!(
                    "Cannot focus the control ({e})",
                    "Impossibile attivare il controllo ({e})"
                )
            })?;
            return Ok(format!("focused #{}", el.id));
        }
        if let Some(txt) = text {
            if !matches!(el.role.as_str(), "field" | "document" | "combobox") {
                return Err(tr!(
                    "This control is not an editable field.",
                    "Il controllo non è un campo modificabile."
                )
                .into());
            }
            let pattern = target
                .GetCurrentPattern(UIA_ValuePatternId)
                .and_then(|p| p.cast::<IUIAutomationValuePattern>())
                .map_err(|_| {
                    tr!(
                        "This control does not support UI Automation ValuePattern.",
                        "Questo controllo non supporta ValuePattern di UI Automation."
                    )
                })?;
            if !pattern.CurrentIsReadOnly().is_ok_and(|b| !b.as_bool()) {
                return Err(tr!(
                    "This field is read-only.",
                    "Questo campo è di sola lettura."
                )
                .into());
            }
            verify()?;
            pattern.SetValue(&BSTR::from(txt)).map_err(|e| {
                tr_format!(
                    "Cannot update the field ({e})",
                    "Impossibile aggiornare il campo ({e})"
                )
            })?;
            return Ok(format!("set value of #{}", el.id));
        }
        if let Ok(pat) = target.GetCurrentPattern(UIA_InvokePatternId)
            && let Ok(inv) = pat.cast::<IUIAutomationInvokePattern>()
        {
            verify()?;
            inv.Invoke().map_err(|e| {
                tr_format!(
                    "Cannot activate the control ({e})",
                    "Impossibile azionare il controllo ({e})"
                )
            })?;
            return Ok(format!("invoked #{}", el.id));
        }
        if !desktop
            && let Ok(pat) = target.GetCurrentPattern(UIA_TogglePatternId)
            && let Ok(tog) = pat.cast::<IUIAutomationTogglePattern>()
        {
            verify()?;
            tog.Toggle().map_err(|e| {
                tr_format!(
                    "Cannot toggle the control ({e})",
                    "Impossibile cambiare lo stato del controllo ({e})"
                )
            })?;
            return Ok(format!("toggled #{}", el.id));
        }
        Err(tr!(
            "Kestrel cannot activate this control through UI Automation.",
            "Kestrel non può azionare questo controllo tramite UI Automation."
        )
        .into())
    }
}
