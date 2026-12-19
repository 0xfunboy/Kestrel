//! eframe 0.33 registers AccessKit on the root viewport only. The settings
//! window needs its own Windows adapter. Keep it on the HWND owner thread.
use accesskit_windows::{HWND, SubclassingAdapter};
use egui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use std::sync::{Arc, Mutex};

pub(super) fn viewport() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("settings")
}

#[derive(Clone, Default)]
struct Pending(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    actions: Vec<ActionRequest>,
    output: Option<TreeUpdate>,
}

struct Hooks {
    pending: Pending,
    settings: bool,
}

impl egui::Plugin for Hooks {
    fn debug_name(&self) -> &'static str {
        "Kestrel settings accessibility"
    }

    fn input_hook(&mut self, input: &mut egui::RawInput) {
        if input.viewport_id == viewport() {
            let mut queue = self.pending.0.lock().unwrap();
            input.events.extend(
                queue
                    .actions
                    .drain(..)
                    .map(egui::Event::AccessKitActionRequest),
            );
        }
    }

    fn on_end_pass(&mut self, ctx: &egui::Context) {
        self.settings = ctx.viewport_id() == viewport();
    }

    fn output_hook(&mut self, output: &mut egui::FullOutput) {
        if self.settings {
            self.pending.0.lock().unwrap().output = output.platform_output.accesskit_update.take();
        }
    }
}

struct Activate(egui::Context);

impl ActivationHandler for Activate {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.enable_accesskit();
        self.0.request_repaint_of(egui::ViewportId::ROOT);
        None
    }
}

struct Actions {
    pending: Pending,
    ctx: egui::Context,
}

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        self.pending.0.lock().unwrap().actions.push(request);
        self.ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

#[derive(Default)]
pub(super) struct SettingsAccess {
    adapter: Option<SubclassingAdapter>,
    pending: Pending,
}

impl SettingsAccess {
    pub fn install(&self, ctx: &egui::Context) {
        ctx.add_plugin(Hooks {
            pending: self.pending.clone(),
            settings: false,
        });
    }

    pub fn attach(&mut self, ctx: &egui::Context, handle: isize) -> Result<(), String> {
        let hwnd = HWND(handle as _);
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd.0) } != 0 {
            return Err(kestrel_protocol::tr!(
                "Settings opened before initialization.",
                "Impostazioni aperte prima dell’inizializzazione."
            )
            .into());
        }
        self.adapter = Some(SubclassingAdapter::new(
            hwnd,
            Activate(ctx.clone()),
            Actions {
                pending: self.pending.clone(),
                ctx: ctx.clone(),
            },
        ));
        Ok(())
    }

    pub fn flush(&mut self) {
        let update = self.pending.0.lock().unwrap().output.take();
        if let Some(adapter) = self.adapter.as_mut()
            && let Some(update) = update
            && let Some(events) = adapter.update_if_active(|| update)
        {
            events.raise();
        }
    }

    pub fn detach(&mut self) {
        self.adapter = None;
        *self.pending.0.lock().unwrap() = Queue::default();
    }
}

#[test]
fn settings_actions_never_reach_the_hud_or_a_reopened_window() {
    use egui::{
        Plugin, RawInput,
        accesskit::{Action, NodeId},
    };

    let mut access = SettingsAccess::default();
    let mut hooks = Hooks {
        pending: access.pending.clone(),
        settings: false,
    };
    let mut actions = Actions {
        pending: access.pending.clone(),
        ctx: Default::default(),
    };
    let click = || ActionRequest {
        action: Action::Click,
        target: NodeId(42),
        data: None,
    };
    actions.do_action(click());
    let mut input = RawInput::default();
    hooks.input_hook(&mut input);
    assert!(input.events.is_empty());
    input.viewport_id = viewport();
    hooks.input_hook(&mut input);
    assert!(
        matches!(input.events.as_slice(), [egui::Event::AccessKitActionRequest(req)] if req.target == NodeId(42))
    );
    input.events.clear();
    hooks.input_hook(&mut input);
    assert!(input.events.is_empty());
    actions.do_action(click());
    access.detach();
    hooks.input_hook(&mut input);
    assert!(input.events.is_empty());
}
