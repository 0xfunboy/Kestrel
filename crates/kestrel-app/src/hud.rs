//! Native egui toolbar and secondary settings viewport. Desktop actions stay
//! in the session worker. The UI never serializes a profile or receives keys.
use super::*;
use egui::{
    self, Color32 as C, Rect, RichText as Text, Stroke, Ui, Vec2, ViewportCommand as Cmd, pos2,
    vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use settings::Settings;
use std::time::{Duration, Instant};

const CYAN: C = C::from_rgb(122, 221, 255);
const MINT: C = C::from_rgb(100, 233, 193);
const GOLD: C = C::from_rgb(255, 208, 129);
const ROSE: C = C::from_rgb(255, 156, 169);
const INK: C = C::from_rgb(14, 24, 39);
const WHITE: C = C::from_rgb(236, 245, 255);
const FAINT: C = C::from_rgb(163, 184, 207);
const BORDER: C = C::from_rgb(56, 76, 99);
const HEIGHT: i32 = 112;
const PROMPT: i32 = 326;
const MODES: [Mode; 4] = [Mode::DryRun, Mode::Guide, Mode::Background, Mode::Drive];
fn label(mode: Mode) -> &'static str {
    match mode {
        Mode::DryRun => "Dry-Run",
        Mode::Guide => tr!("Guide", "Guida"),
        Mode::Drive => "Drive",
        Mode::Background => "Background",
    }
}
fn hint(mode: Mode) -> &'static str {
    match mode {
        Mode::DryRun => tr!(
            "Preview actions without controlling your PC.",
            "Simula le azioni senza usare mouse e tastiera."
        ),
        Mode::Guide => tr!(
            "Show instructions and marks on screen.",
            "Mostra indicazioni sullo schermo."
        ),
        Mode::Background => tr!(
            "Control the private app after approval.",
            "Controlla l’app privata dopo la conferma."
        ),
        Mode::Drive => tr!(
            "Automatic control. Sensitive or uncertain actions require approval.",
            "Controllo automatico. Richiede conferma per azioni sensibili o dubbie."
        ),
    }
}
fn phase_name(phase: AvatarState) -> &'static str {
    match phase {
        AvatarState::Idle => tr!("Ready", "Pronto"),
        AvatarState::Listening => tr!("Listening", "In ascolto"),
        AvatarState::Thinking => tr!("Thinking…", "Analisi…"),
        AvatarState::Working => tr!("Working", "Esecuzione"),
        AvatarState::WaitingConfirm => tr!("Confirm", "Conferma"),
        AvatarState::Paused => tr!("Paused", "Fermo"),
        AvatarState::Error => tr!("Error", "Errore"),
        AvatarState::Done => tr!("Done", "Completato"),
    }
}

fn theme(ctx: &egui::Context) {
    ctx.set_zoom_factor(1.);
    ctx.options_mut(|opt| opt.zoom_with_keyboard = false);
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = INK;
    visuals.window_fill = C::from_rgb(21, 34, 51);
    visuals.extreme_bg_color = C::from_rgb(10, 20, 34);
    visuals.override_text_color = Some(WHITE);
    visuals.selection.bg_fill = C::from_rgb(37, 96, 132);
    visuals.selection.stroke = Stroke::new(1.0_f32, CYAN);
    visuals.hyperlink_color = CYAN;
    for style in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        style.corner_radius = 7.into();
        style.fg_stroke = Stroke::new(1.3_f32, WHITE);
    }
    visuals.widgets.inactive.weak_bg_fill = C::from_rgb(31, 49, 71);
    visuals.widgets.hovered.weak_bg_fill = C::from_rgb(48, 74, 103);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, CYAN);
    ctx.set_visuals(visuals);
}

pub(super) fn run(
    state: Shared,
    events: mpsc::Receiver<UiEvent>,
    tray: mpsc::Receiver<native::TrayEvent>,
) -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icons/128x128.png"))
        .map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kestrel")
            .with_icon(icon)
            .with_inner_size([708., HEIGHT as f32])
            .with_resizable(false)
            .with_decorations(false)
            .with_always_on_top()
            .with_active(false)
            .with_transparent(true)
            .with_drag_and_drop(false),
        persist_window: false,
        centered: true,
        ..Default::default()
    };
    let passed = Arc::new(AtomicBool::new(false));
    let check = passed.clone();
    let test = state.self_test;
    eframe::run_native(
        "Kestrel",
        options,
        Box::new(move |cc| {
            theme(&cc.egui_ctx);
            let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
                return Err("Windows required".into());
            };
            let hwnd = handle.hwnd.get();
            desktop::protect(hwnd as _)?;
            state.hud.store(hwnd, Ordering::Release);
            let _ = state.ctx.set(cc.egui_ctx.clone());
            desktop::size_bar(&state, HEIGHT, true)?;
            state.capture_protected.store(true, Ordering::Release);
            if !test {
                desktop::listen(&state, tray);
            }
            let mut bar = Bar::new(state, events, check);
            bar.access.install(&cc.egui_ctx);
            bar.visible = true;
            Ok(Box::new(bar))
        }),
    )
    .map_err(|e| e.to_string())?;
    if test && !passed.load(Ordering::Acquire) {
        return Err("Native UI self-test failed".into());
    }
    Ok(())
}

struct Prompt {
    request: ConfirmRequest,
    until: Instant,
}
struct Bar {
    state: Shared,
    events: mpsc::Receiver<UiEvent>,
    settings: Settings,
    access: accessibility::SettingsAccess,
    open: bool,
    settings_hwnd: isize,
    input: String,
    submitted: Option<String>,
    prompt: Option<Prompt>,
    toast: Option<(String, bool, Instant)>,
    visible: bool,
    marked: bool,
    holding: bool,
    mic_pressed: bool,
    phase: AvatarState,
    height: i32,
    test_step: usize,
    check: Arc<AtomicBool>,
    start: Instant,
    pending_frame: bool,
}
impl Bar {
    fn new(state: Shared, events: mpsc::Receiver<UiEvent>, check: Arc<AtomicBool>) -> Self {
        let settings = Settings::new(&state);
        let status = get_status(&state);
        let mut bar = Self {
            state,
            events,
            settings,
            access: Default::default(),
            open: status.setup_required,
            settings_hwnd: 0,
            input: String::new(),
            submitted: None,
            prompt: None,
            toast: None,
            visible: true,
            marked: false,
            holding: false,
            mic_pressed: false,
            phase: AvatarState::Idle,
            height: HEIGHT,
            test_step: 0,
            check,
            start: Instant::now(),
            pending_frame: false,
        };
        if let Some(message) = status.startup_error {
            bar.notify(message, true);
        }
        bar
    }
    fn notify(&mut self, text: String, error: bool) {
        let secs = (text.chars().count() as u64 / 15).clamp(10, 60);
        self.toast = Some((text, error, Instant::now() + Duration::from_secs(secs)));
    }
    fn result<T>(&mut self, result: Result<T, String>) {
        if let Err(e) = result {
            self.notify(e, true);
        }
    }
    fn hide_settings(&mut self) {
        if self.open {
            self.settings.hide();
            self.access.detach();
            self.open = false;
            self.settings_hwnd = 0;
            desktop::topmost(&self.state, true);
        }
    }
    fn answer(&mut self, approved: bool) {
        if let Some(p) = self.prompt.take() {
            // Shrink synchronously before releasing the action worker. The
            // worker then verifies the final pointer path on both approval paths.
            let ok = approved
                && Instant::now() < p.until
                && desktop::size_bar(&self.state, HEIGHT, false).is_ok();
            if ok {
                self.height = HEIGHT;
            }
            let response = session::respond_confirm(&self.state, p.request.id, ok);
            self.result(response);
        }
    }
    fn handle(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                UiEvent::Notify(text, error) => {
                    if error
                        && let Some(s) = self.submitted.take()
                        && self.input.is_empty()
                    {
                        self.input = s;
                    }
                    self.notify(text, error);
                }
                UiEvent::Confirm(request) => {
                    if self.prompt.is_some() {
                        let _ = session::respond_confirm(&self.state, request.id, false);
                        continue;
                    }
                    self.toast = None;
                    self.hide_settings();
                    self.prompt = Some(Prompt {
                        until: Instant::now() + Duration::from_secs(request.countdown_s.into()),
                        request,
                    });
                    desktop::show(&self.state, true);
                    self.visible = true;
                }
                UiEvent::Dismiss(id) => {
                    if self.prompt.as_ref().is_some_and(|p| p.request.id == id) {
                        self.prompt = None;
                    }
                }
                UiEvent::Started(mode) => {
                    self.toast = None;
                    self.phase = AvatarState::Thinking;
                    if mode == Mode::Drive {
                        self.hide_settings();
                    }
                    if !self.visible {
                        desktop::show(&self.state, true);
                        self.visible = true;
                    }
                }
                UiEvent::Phase(p) => self.phase = p,
                UiEvent::Mark(m) => self.marked = m,
                UiEvent::Finished => {
                    self.submitted = None;
                    self.holding = false;
                    self.prompt = None;
                    if !matches!(
                        self.phase,
                        AvatarState::Paused | AvatarState::Error | AvatarState::Done
                    ) {
                        self.phase = AvatarState::Idle;
                    }
                }
                UiEvent::SettingsChanged => self.toast = None,
                UiEvent::Tray(event) => {
                    use native::TrayEvent;
                    match event {
                        TrayEvent::Toggle => {
                            self.visible = !self.visible
                                || self.state.session.lock().unwrap().active.is_some();
                            if !self.visible {
                                self.hide_settings();
                            }
                            desktop::show(&self.state, self.visible);
                        }
                        TrayEvent::Live => {
                            self.visible = true;
                            self.result(session::toggle_live(&self.state));
                        }
                        TrayEvent::Settings => {
                            self.visible = true;
                            let s = self.state.session.lock().unwrap();
                            self.open = self.prompt.is_none()
                                && !(s.mode == Mode::Drive && s.active.is_some());
                        }
                        TrayEvent::Stop => session::stop(&self.state),
                        TrayEvent::Quit => ctx.send_viewport_cmd(Cmd::Close),
                    }
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.prompt.is_some() {
                self.answer(false);
            } else {
                self.toast = None;
            }
        }
        if let Some((_, false, expiry)) = &self.toast
            && Instant::now() >= *expiry
        {
            self.toast = None;
        }
        if self.toast.is_none() && self.phase == AvatarState::Done {
            self.phase = AvatarState::Idle;
        }
        let h = if self.prompt.is_some() {
            PROMPT
        } else if self.toast.is_some() {
            208
        } else {
            HEIGHT
        };
        if h != self.height {
            self.height = h;
            self.result(desktop::size_bar(&self.state, h, false));
        }
    }
    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if self.settings_hwnd == 0 {
            desktop::topmost(&self.state, false);
        }
        let title = tr!("Kestrel — Control Center", "Kestrel — Centro di controllo");
        let viewport = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([940., 720.])
            .with_min_inner_size([760., 560.])
            .with_visible(self.settings_hwnd != 0)
            .with_drag_and_drop(false)
            .with_active(!self.state.self_test);
        let mut close = false;
        ctx.show_viewport_immediate(accessibility::viewport(), viewport, |ctx, _| {
            if self.settings_hwnd == 0 {
                match desktop::protect_settings(self.state.hud.load(Ordering::Acquire)).and_then(
                    |hwnd| {
                        self.access.attach(ctx, hwnd)?;
                        ctx.send_viewport_cmd(Cmd::Visible(true));
                        Ok(hwnd)
                    },
                ) {
                    Ok(hwnd) => self.settings_hwnd = hwnd,
                    Err(message) => {
                        if self.state.self_test {
                            eprintln!("secondary viewport: {message}");
                        }
                        self.notify(message, true);
                        close = true;
                        return;
                    }
                }
            }
            if ctx.input(|i| i.viewport().close_requested()) {
                close = true;
                return;
            }
            self.settings.show(ctx, &self.state);
        });
        self.access.flush();
        if close {
            self.hide_settings();
        }
    }

    fn draw(&mut self, ctx: &egui::Context, status: &StatusSnapshot) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let rect =
                    Rect::from_min_max(pos2(full.left(), full.bottom() - HEIGHT as f32), full.max);
                panel(ui, rect.shrink(3.), false);
                if rect.top() > 75. && (self.toast.is_some() || self.prompt.is_some()) {
                    let details = Rect::from_min_max(
                        full.min + vec2(3., 3.),
                        rect.right_top() - vec2(3., 3.),
                    );
                    panel(ui, details, self.prompt.is_some());
                    self.details(ui, details, status);
                }
                self.header(ui, rect, status);
                self.command(ui, rect, status);
            });
    }

    fn header(&mut self, ui: &mut Ui, area: Rect, s: &StatusSnapshot) {
        let compact = area.width() < 590.;
        let toolbar = |x: f32, y: f32, w: f32, h: f32| {
            let x = if x >= 590. {
                x + area.width() - 708.
            } else if compact && x >= 118. {
                x - 71.
            } else {
                x
            };
            Rect::from_min_size(area.min + vec2(x, y), vec2(w, h))
        };
        let p = ui.painter().clone();
        let phase = if self.prompt.is_some() {
            AvatarState::WaitingConfirm
        } else if s.ptt_active {
            AvatarState::Listening
        } else {
            self.phase
        };
        let tone = match phase {
            AvatarState::Paused | AvatarState::WaitingConfirm => GOLD,
            AvatarState::Error => ROSE,
            AvatarState::Idle | AvatarState::Done => MINT,
            _ => CYAN,
        };
        let brand = toolbar(7., 4., if compact { 35. } else { 105. }, 43.);
        let drag = ui
            .interact(brand, ui.id().with("drag"), egui::Sense::drag())
            .on_hover_text(tr!("Drag to move", "Trascina per spostare"));
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(Cmd::StartDrag);
        }
        let center = brand.left_center() + vec2(18., 0.);
        for i in (0..5).rev() {
            p.circle_filled(
                center,
                13. + i as f32 * 1.6,
                C::from_rgba_unmultiplied(44, 194, 255, 12),
            );
        }
        p.circle_stroke(center, 13., Stroke::new(1.3_f32, CYAN));
        for (tri, c) in [
            ([vec2(0., -13.), vec2(-10., 10.), vec2(0., 4.)], CYAN),
            (
                [vec2(0., -13.), vec2(0., 4.), vec2(10., 10.)],
                C::from_rgb(39, 155, 228),
            ),
        ] {
            p.add(egui::Shape::convex_polygon(
                tri.map(|v| center + v).to_vec(),
                c,
                Stroke::NONE,
            ));
        }
        let print = |x: f32, y: f32, t: &str, size: f32, c: C| {
            p.text(
                area.min + vec2(x, y),
                egui::Align2::LEFT_CENTER,
                t,
                egui::FontId::proportional(size),
                c,
            );
        };
        if !compact {
            print(47., 17., "Kestrel", 16., WHITE);
            p.circle_filled(area.min + vec2(50., 36.), 3., tone);
            print(57., 36., phase_name(phase), 10.5, tone);
        }
        let group = toolbar(118., 8., 351., 36.);
        p.rect_filled(group, 10, INK);
        p.rect_stroke(
            group,
            10,
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        let mut x = 121.;
        for (idx, mode) in MODES.iter().copied().enumerate() {
            let w = [77., 61., 103., 98.][idx];
            let rect = toolbar(x, 11., w, 30.);
            let active = mode == s.mode;
            let warn = !mode.posts_nothing();
            let color = if active {
                if warn { GOLD } else { CYAN }
            } else {
                FAINT
            };
            let text = if mode == Mode::Drive {
                "Drive  AUTO"
            } else {
                label(mode)
            };
            let fill = if active {
                if warn {
                    C::from_rgb(81, 58, 35)
                } else {
                    C::from_rgb(24, 62, 90)
                }
            } else {
                C::TRANSPARENT
            };
            let resp = button(
                ui,
                rect,
                text,
                color,
                fill,
                !s.busy && self.prompt.is_none(),
            )
            .on_hover_text(hint(mode));
            if active {
                p.rect_stroke(
                    rect,
                    7,
                    Stroke::new(1.0_f32, color.gamma_multiply(0.55)),
                    egui::StrokeKind::Inside,
                );
            }
            if resp.clicked() {
                self.result(set_mode(&self.state, mode));
            }
            x += w + 2.;
        }
        let scope = s
            .private_app
            .clone()
            .unwrap_or_else(|| tr_format!("Display {}", "Schermo {}", s.config.display_id));
        if area.width() >= 648. {
            let scope_rect = toolbar(481., 7., (area.width() - 597.).min(111.), 38.);
            let mut small = ui.new_child(egui::UiBuilder::new().max_rect(scope_rect));
            small.spacing_mut().item_spacing.y = 0.;
            small
                .add(egui::Label::new(Text::new(&scope).size(12.).color(WHITE)).truncate())
                .on_hover_text(scope);
            let remote = s.config.allow_cloud;
            small.label(
                Text::new(if remote {
                    tr!("Cloud on", "Cloud attivo")
                } else {
                    tr!("Local only", "Solo locale")
                })
                .size(11.)
                .color(if remote { GOLD } else { MINT }),
            );
        }
        if self.marked
            && button(ui, toolbar(593., 10., 32., 32.), "×", FAINT, INK, true)
                .on_hover_text(tr!("Clear overlay", "Rimuovi indicazioni"))
                .clicked()
        {
            self.state.mark(OverlayMark::Clear);
        }
        if button(
            ui,
            toolbar(630., 10., 32., 32.),
            "⚙",
            WHITE,
            INK,
            self.prompt.is_none() && !(s.busy && s.mode == Mode::Drive),
        )
        .on_hover_text(tr!("Settings", "Impostazioni"))
        .clicked()
        {
            self.open = true;
            if self.settings_hwnd != 0 {
                ui.ctx()
                    .send_viewport_cmd_to(egui::ViewportId::from_hash_of("settings"), Cmd::Focus);
            }
        }
        if button(
            ui,
            toolbar(667., 10., 32., 32.),
            "−",
            WHITE,
            INK,
            !s.busy && self.prompt.is_none(),
        )
        .on_hover_text(tr!(
            "Hide in system tray",
            "Nascondi nella barra di sistema"
        ))
        .clicked()
        {
            self.hide_settings();
            desktop::show(&self.state, false);
            self.visible = false;
        }
    }

    fn command(&mut self, ui: &mut Ui, area: Rect, s: &StatusSnapshot) {
        let rect = |x: f32, w: f32| {
            let offset = area.width() - 708.;
            Rect::from_min_size(
                area.min + vec2(if x >= 479. { x + offset } else { x }, 55.),
                vec2(if x == 66. { w + offset } else { w }, 46.),
            )
        };
        let ready = self.prompt.is_none() && !s.busy;
        let mic = rect(10., 48.);
        let mic_btn = button(
            ui,
            mic,
            "",
            CYAN,
            if s.ptt_active {
                C::from_rgb(27, 107, 105)
            } else {
                C::from_rgb(26, 64, 92)
            },
            ready || self.holding,
        );
        let active = mic_btn.is_pointer_button_down_on()
            || (mic_btn.has_focus() && ui.input(|i| i.key_down(egui::Key::Space)));
        let tooltip = if s.ptt_available && s.monitor_available {
            tr!(
                "Hold to talk (Ctrl+Space)",
                "Tieni premuto per parlare (Ctrl+Spazio)"
            )
        } else {
            tr!("Hold to talk", "Tieni premuto per parlare")
        };
        mic_btn.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ready, tooltip));
        mic_btn.on_hover_text(tooltip);
        let p = ui.painter().clone();
        let c = mic.center();
        let line = Stroke::new(1.6_f32, CYAN);
        p.rect_stroke(
            Rect::from_center_size(c - vec2(0., 3.), vec2(8., 14.)),
            5,
            line,
            egui::StrokeKind::Middle,
        );
        p.add(egui::Shape::line(
            (0..17)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 16.;
                    c + vec2(a.cos() * 8., a.sin() * 8.)
                })
                .collect(),
            line,
        ));
        p.line_segment([c + vec2(0., 8.), c + vec2(0., 12.)], line);
        let down = ui.input(|i| i.pointer.primary_down() || i.key_down(egui::Key::Space));
        if !down {
            self.mic_pressed = false;
        }
        if active && down && !self.mic_pressed && ready {
            self.mic_pressed = true;
            match session::begin_ptt(&self.state) {
                Ok(()) => self.holding = true,
                Err(e) => self.notify(e, true),
            }
        }
        if self.holding && (!active || !ui.input(|i| i.focused)) {
            session::end_ptt(&self.state);
            self.holding = false;
        }
        let edit = rect(66., 454.);
        p.rect_filled(edit, 10, C::from_rgb(9, 18, 32));
        p.rect_stroke(
            edit,
            10,
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        let can_type = ready || (s.live_active && self.prompt.is_none());
        let hint = if s.live_active {
            tr!("Type in Live…", "Scrivi nella sessione Live…")
        } else if s.busy {
            tr!("Request in progress…", "Richiesta in corso…")
        } else {
            tr!("Ask Kestrel…", "Chiedi a Kestrel…")
        };
        let mut field = edit.shrink2(vec2(12., 6.));
        field.max.x -= 39.;
        let entry = ui.place(
            field,
            egui::TextEdit::singleline(&mut self.input)
                .font(egui::FontId::proportional(14.))
                .hint_text(Text::new(hint).color(FAINT))
                .interactive(can_type)
                .char_limit(4000)
                .frame(false)
                .desired_width(field.width()),
        );
        let enter = entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        entry.on_hover_text(s.config.planner());
        let valid = can_type && !self.input.trim().is_empty();
        let send = button(
            ui,
            rect(479., 36.).shrink2(vec2(0., 5.)),
            "",
            CYAN,
            C::from_rgb(27, 50, 73),
            valid,
        )
        .on_hover_text(tr!("Send (Enter)", "Invia (Invio)"));
        let tip = send.rect.center();
        let stroke = Stroke::new(1.7_f32, if valid { CYAN } else { FAINT });
        p.line_segment([tip - vec2(0., 8.), tip + vec2(0., 8.)], stroke);
        p.add(egui::Shape::line(
            vec![tip - vec2(6., 2.), tip - vec2(0., 8.), tip + vec2(6., -2.)],
            stroke,
        ));
        send.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, valid, tr!("Send", "Invia"))
        });
        if valid && (enter || send.clicked()) {
            match session::submit_text(&self.state, self.input.clone()) {
                Ok(()) => {
                    self.submitted = (!s.live_active).then(|| self.input.clone());
                    self.input.clear();
                }
                Err(e) => self.notify(e, true),
            }
        }
        let live = s.live_active;
        let live_response = button(
            ui,
            rect(528., 82.),
            "     Live",
            if live { MINT } else { WHITE },
            C::from_rgb(35, 48, 73),
            ready || live,
        )
        .on_hover_text(tr!(
            "Gemini Live shares screen and microphone",
            "Gemini Live condivide schermo e microfono"
        ));
        let center = live_response.rect.center() - vec2(19., 0.);
        for (i, h) in [3., 7., 5., 8., 3.].iter().enumerate() {
            let c = center + vec2(i as f32 * 3.4 - 6.8, 0.);
            p.line_segment(
                [c - vec2(0., *h), c + vec2(0., *h)],
                Stroke::new(1.7_f32, if live { MINT } else { CYAN }),
            );
        }
        if live_response.clicked() {
            self.result(session::toggle_live(&self.state));
        }
        if button(
            ui,
            rect(618., 80.),
            "■ Stop",
            ROSE,
            C::from_rgb(67, 35, 53),
            true,
        )
        .on_hover_text(tr!("Stop all (Esc twice)", "Ferma tutto (Esc due volte)"))
        .clicked()
        {
            self.holding = false;
            session::stop(&self.state);
        }
    }
    fn details(&mut self, ui: &mut Ui, area: Rect, s: &StatusSnapshot) {
        let Some(prompt) = &self.prompt else {
            if let Some((text, error, _)) = &self.toast {
                let bounds = area.shrink(12.);
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(Rect {
                    max: bounds.max - vec2(38., 0.),
                    ..bounds
                }));
                inside.set_clip_rect(inside.max_rect());
                egui::ScrollArea::vertical()
                    .id_salt(text)
                    .show(&mut inside, |ui| {
                        ui.add(
                            egui::Label::new(Text::new(text).size(14.).color(if *error {
                                ROSE
                            } else {
                                WHITE
                            }))
                            .wrap()
                            .selectable(true),
                        );
                    });
                if button(
                    ui,
                    Rect::from_min_size(bounds.right_top() - vec2(28., 0.), Vec2::splat(28.)),
                    "×",
                    WHITE,
                    INK,
                    true,
                )
                .clicked()
                {
                    self.toast = None;
                }
            }
            return;
        };
        let request = &prompt.request;
        let time = prompt.until.saturating_duration_since(Instant::now());
        let title = tr!("Allow this action?", "Autorizzi questa azione?");
        let p = ui.painter().clone();
        p.text(
            area.min + vec2(17., 22.),
            egui::Align2::LEFT_CENTER,
            title,
            egui::FontId::proportional(17.),
            GOLD,
        );
        p.text(
            area.right_top() + vec2(-18., 22.),
            egui::Align2::RIGHT_CENTER,
            format!("{} s", time.as_secs_f32().ceil()),
            egui::FontId::proportional(14.),
            GOLD,
        );
        let bounds = Rect::from_min_max(area.min + vec2(14., 42.), area.max - vec2(14., 58.));
        p.rect_filled(bounds, 8, INK);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(bounds.shrink(9.)));
        inside.set_clip_rect(inside.max_rect());
        let out = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(&request.id)
            .show(&mut inside, |ui| {
                ui.add(
                    egui::Label::new(
                        Text::new(settings::visible_text(&request.command))
                            .size(14.)
                            .monospace()
                            .color(WHITE),
                    )
                    .wrap(),
                );
                ui.add_space(6.);
                ui.add(
                    egui::Label::new(
                        Text::new(settings::visible_text(&request.reason)).color(FAINT),
                    )
                    .wrap(),
                );
                if let Some(risk) = request.risk {
                    ui.label(
                        Text::new(tr_format!(
                            "Estimated risk {:.0}%",
                            "Rischio stimato {:.0}%",
                            risk * 100.
                        ))
                        .color(GOLD),
                    );
                }
            });
        let read = out.inner_rect.height() > 0.
            && out.state.offset.y + out.inner_rect.height() + 1. >= out.content_size.y;
        let line = area.bottom() - 29.;
        let mut scope = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
            pos2(16., line - 11.),
            vec2((area.width() - 355.).max(40.), 24.),
        )));
        let target = s
            .private_app
            .clone()
            .unwrap_or_else(|| tr_format!("Display {}", "Schermo {}", s.config.display_id));
        let summary = if read {
            format!(
                "{}   ·   {}",
                label(s.mode),
                settings::visible_text(&target)
            )
        } else {
            tr!(
                "Scroll to read the full command ↓",
                "Scorri i dettagli fino in fondo ↓"
            )
            .to_owned()
        };
        scope.add(
            egui::Label::new(Text::new(summary).color(if read { FAINT } else { GOLD })).truncate(),
        );
        let deny = button(
            ui,
            Rect::from_center_size(pos2(area.right() - 255., line), vec2(128., 34.)),
            tr!("Deny · Esc", "Rifiuta · Esc"),
            WHITE,
            INK,
            true,
        );
        let ok = button(
            ui,
            Rect::from_center_size(pos2(area.right() - 97., line), vec2(166., 34.)),
            tr!("Approve once", "Approva una volta"),
            INK,
            GOLD,
            read && !time.is_zero(),
        );
        if time.is_zero() || deny.clicked() {
            self.answer(false);
        } else if ok.clicked() {
            self.answer(true);
        }
    }

    // Only rendered synthetic egui frames, never a desktop capture. These can
    // also be exported by maintainers for the screenshots in the guides.
    fn sample(&mut self, ctx: &egui::Context) {
        let Some(name) = [
            "hud-drive",
            "short-confirm",
            "settings",
            "settings-microphone",
            "settings-it",
        ]
        .get(self.test_step) else {
            return;
        };
        if !self.pending_frame {
            if self.test_step == 1 && ctx.content_rect().height() < PROMPT as f32 - 2. {
                return;
            }
            ctx.send_viewport_cmd(Cmd::Screenshot(egui::UserData::default()));
            self.pending_frame = true;
            return;
        }
        let Some(image) = ctx.input(|input| {
            input.events.iter().find_map(|e| {
                if let egui::Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        }) else {
            return;
        };
        if image.width() < 450
            || image.height() < 90
            || image.pixels.iter().all(|c| *c == image.pixels[0])
        {
            eprintln!("Empty egui frame: {name}");
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, Cmd::Close);
            return;
        }
        if std::env::args_os().any(|arg| arg == "--samples") {
            let dir = std::path::Path::new("target/native-samples");
            std::fs::create_dir_all(dir).expect("sample directory");
            let pixels = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_srgba_unmultiplied())
                .collect::<Vec<_>>();
            image::save_buffer(
                dir.join(format!("{name}.png")),
                &pixels,
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            )
            .expect("sample PNG");
        }
        println!("egui {name} {}x{}", image.width(), image.height());
        self.test_step += 1;
        self.pending_frame = false;
        match self.test_step {
            1 => {
                self.prompt = Some(Prompt {
                    request: ConfirmRequest {
                        id: "synthetic".into(),
                        command: "click 100 200".into(),
                        risk: Some(0.8),
                        reason: "Sensitive action".into(),
                        countdown_s: 60,
                    },
                    until: Instant::now() + Duration::from_secs(60),
                });
            }
            2 => {
                self.prompt = None;
                self.open = true;
            }
            3 => {
                self.settings.show_models();
            }
            4 => {
                let mut s = self.state.session.lock().unwrap();
                s.config.language = kestrel_protocol::Language::Italian;
                s.config.language.activate();
                drop(s);
                self.settings = Settings::new(&self.state);
            }
            5 => {
                self.check
                    .store(label(Mode::Guide) == "Guida", Ordering::Release);
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, Cmd::Close);
            }
            _ => {}
        }
    }
}

fn button(ui: &mut Ui, r: Rect, text: &str, color: C, fill: C, enabled: bool) -> egui::Response {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
    if !enabled {
        child.disable();
    }
    let size = if text.chars().count() == 1 { 19. } else { 13. };
    let button = egui::Button::new(Text::new(text).size(size).color(color))
        .fill(fill)
        .corner_radius(8)
        .min_size(r.size())
        .stroke(Stroke::NONE);
    let response = child.place(r, button);
    if response.hovered() || response.has_focus() {
        child
            .painter()
            .rect_stroke(r, 8, Stroke::new(1.0_f32, CYAN), egui::StrokeKind::Inside);
    }
    response
}

fn panel(ui: &Ui, area: Rect, highlight: bool) {
    let paint = ui.painter();
    paint.rect_filled(
        area,
        15,
        if highlight {
            C::from_rgb(39, 35, 38)
        } else {
            C::from_rgb(19, 32, 49)
        },
    );
    let strip = area.shrink(0.5);
    let mut mesh = egui::Mesh::default();
    let top = if highlight {
        C::from_rgb(78, 56, 35)
    } else {
        C::from_rgb(28, 66, 95)
    };
    // Follow the rounded outline for the entire gradient.
    let right = C::from_rgb(32, 40, 59);
    const STEPS: u32 = 28;
    for row in 0..=STEPS {
        let t = row as f32 / STEPS as f32;
        let y = strip.top() + strip.height() * t;
        let dy = (14. - (y - strip.top()).min(strip.bottom() - y)).max(0.);
        let dx = 14. - (196. - dy * dy).max(0.).sqrt();
        mesh.colored_vertex(pos2(strip.left() + dx, y), top.gamma_multiply(1. - t));
        mesh.colored_vertex(pos2(strip.right() - dx, y), right.gamma_multiply(1. - t));
        if row > 0 {
            let i = row * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    paint.add(mesh);
    paint.rect_stroke(
        area,
        15,
        Stroke::new(
            1.0_f32,
            if highlight {
                C::from_rgb(147, 109, 66)
            } else {
                BORDER
            },
        ),
        egui::StrokeKind::Inside,
    );
}

impl eframe::App for Bar {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Glow returns framebuffer samples only for the root viewport. First
        // exercise and protect the actual secondary window, then draw the same
        // settings view on the root surface to collect synthetic fixtures.
        if self.state.self_test && self.test_step >= 2 && self.settings_hwnd != 0 {
            if ctx.content_rect().height() < 550. {
                ctx.send_viewport_cmd(Cmd::InnerSize(vec2(940., 720.)));
            } else {
                self.settings.show(ctx, &self.state);
                self.sample(ctx);
            }
            if self.start.elapsed() > Duration::from_secs(20) {
                eprintln!("Root viewport not resized");
                ctx.send_viewport_cmd(Cmd::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        self.handle(ctx);
        let mut status = get_status(&self.state);
        if self.state.self_test {
            if self.start.elapsed() > Duration::from_secs(25) {
                eprintln!("Timeout waiting for native step {}", self.test_step);
                ctx.send_viewport_cmd(Cmd::Close);
                return;
            }
            status.mode = Mode::Drive;
            status.private_app = Some("app.exe".into());
            status.monitor_available = true;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.state.self_test {
            session::stop(&self.state);
        }
        self.draw(ctx, &status);
        if self.state.self_test && self.test_step < 2 {
            self.sample(ctx);
        }
        self.settings_window(ctx);
        ctx.request_repaint_after(Duration::from_millis(if self.state.self_test {
            40
        } else if status.busy || self.open {
            120
        } else {
            600
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};

    fn test_bar() -> Bar {
        let (ui, events) = mpsc::channel();
        let state = AppState::new(Session::default(), ui, mpsc::channel().0, true);
        state.monitor_available.store(true, Ordering::Release);
        Bar::new(state, events, Arc::new(AtomicBool::new(false)))
    }
    fn frame(
        bar: &mut Bar,
        ctx: &egui::Context,
        width: f32,
        events: Vec<Event>,
    ) -> Vec<(String, Rect)> {
        let height = if bar.prompt.is_some() { PROMPT } else { HEIGHT };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height as f32));
        let input = RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| bar.draw(ctx, &get_status(&bar.state)));
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect()
    }
    fn click(bar: &mut Bar, ctx: &egui::Context, width: f32, label: &str) {
        let text = frame(bar, ctx, width, vec![]);
        let rect = text
            .iter()
            .find(|(t, _)| t.contains(label))
            .unwrap_or_else(|| panic!("Missing {label}"))
            .1;
        let pos = rect.center();
        for pressed in [true, false] {
            frame(
                bar,
                ctx,
                width,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }
    #[test]
    fn native_toolbar_routes_modes_and_keeps_stop_visible() {
        for width in [520., 590., 683., 708.] {
            let mut bar = test_bar();
            let ctx = egui::Context::default();
            theme(&ctx);
            let labels = frame(&mut bar, &ctx, width, vec![]);
            for name in ["Stop", "Live", "Guide", "Background", "AUTO", "Dry-Run"] {
                let r = labels
                    .iter()
                    .find(|(text, _)| text.contains(name))
                    .unwrap_or_else(|| panic!("Missing {name}"))
                    .1;
                assert!(
                    r.left() >= 0. && r.right() <= width + 1. && r.bottom() <= HEIGHT as f32,
                    "{name} clipped at {width}"
                );
            }
            click(&mut bar, &ctx, width, "Guide");
            assert_eq!(get_status(&bar.state).mode, Mode::Guide);
            click(&mut bar, &ctx, width, "Background");
            assert_eq!(get_status(&bar.state).mode, Mode::Guide);
            click(&mut bar, &ctx, width, "AUTO");
            assert_eq!(get_status(&bar.state).mode, Mode::Drive);
        }
    }

    #[test]
    fn long_prompt_cannot_be_approved_without_reading_and_deny_remains_available() {
        let mut bar = test_bar();
        bar.prompt = Some(Prompt {
            request: ConfirmRequest {
                id: "review".into(),
                command: "click 0 0 ".repeat(512),
                reason: "Review".into(),
                risk: None,
                countdown_s: 60,
            },
            until: Instant::now() + Duration::from_secs(60),
        });
        let ctx = egui::Context::default();
        theme(&ctx);
        for width in [520., 683., 708.] {
            let labels = frame(&mut bar, &ctx, width, vec![]);
            let button = labels
                .iter()
                .find(|(text, _)| text.contains("Approve"))
                .unwrap()
                .1;
            assert!(button.right() <= width + 1.);
            click(&mut bar, &ctx, width, "Approve");
            assert!(bar.prompt.is_some());
        }
        click(&mut bar, &ctx, 708., "Deny");
        assert!(bar.prompt.is_none());
    }
}
