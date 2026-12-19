use super::{Color32, Page, RichText, Ui, form::KeyEdit, tr};
use egui::{
    Align2, Button, ComboBox, FontId, Frame, Label, Margin, Rect, Response, Sense, Shape, Stroke,
    TextEdit, TextStyle, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

pub(super) const BG: Color32 = Color32::from_rgb(22, 29, 39);
pub(super) const NAV: Color32 = Color32::from_rgb(15, 24, 37);
pub(super) const CARD: Color32 = Color32::from_rgb(32, 42, 56);
pub(super) const LINE: Color32 = Color32::from_rgb(53, 67, 84);
pub(super) const TEXT: Color32 = Color32::from_rgb(245, 249, 255);
pub(super) const MUTED: Color32 = Color32::from_rgb(177, 195, 216);
pub(super) const ACCENT: Color32 = Color32::from_rgb(126, 218, 255);
pub(super) const WARN: Color32 = Color32::from_rgb(255, 207, 123);
pub(super) const GOOD: Color32 = Color32::from_rgb(105, 227, 188);
pub(super) const ERROR: Color32 = Color32::from_rgb(255, 157, 167);

pub(super) fn style(ui: &mut Ui) {
    let style = ui.style_mut();
    style.spacing.item_spacing = vec2(10., 8.);
    style.spacing.interact_size.y = 30.;
    style.spacing.button_padding = vec2(12., 6.);
    style.spacing.combo_width = 60.;
    style.spacing.scroll.floating_width = 4.;
    style.spacing.scroll.bar_width = 7.;
    style.spacing.scroll.dormant_handle_opacity = 0.6;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.5));
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(TEXT);
    visuals.disabled_alpha = 0.67;
    visuals.weak_text_color = Some(MUTED);
    visuals.text_edit_bg_color = Some(Color32::from_rgb(19, 28, 41));
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(64, 80, 99));
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(46, 60, 78);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(59, 78, 100);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
    ] {
        widget.corner_radius = 6.into();
        widget.expansion = 0.;
    }
}

/// Make hidden direction changes and control characters visible in untrusted
/// titles and model output. Leave the actual process and device IDs untouched.
pub(super) fn visible(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control()
            || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
            | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}' | '\u{e0020}'..='\u{e007f}')
        {
            let _ = write!(result, "\\u{{{:04x}}}", c as u32);
        } else {
            result.push(c);
        }
    }
    result
}

pub(super) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.;
            body(ui);
        });
}

pub(super) fn title(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).size(16.).strong().color(TEXT));
}

pub(super) fn caption(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).size(13.).color(MUTED))
}

pub(super) fn hint(ui: &mut Ui, text: impl Into<String>) {
    ui.add(Label::new(RichText::new(text).size(13.).color(MUTED)).wrap());
}

pub(super) fn field(ui: &mut Ui, label: &str, value: &mut String, hint: &str) {
    let id = caption(ui, label).id;
    let response = ui
        .add(
            TextEdit::singleline(value)
                .hint_text(RichText::new(hint).color(Color32::from_rgb(145, 163, 185)))
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(9, 6)),
        )
        .labelled_by(id);
    if !value.is_empty() {
        response.on_hover_ui(|ui| {
            ui.add(Label::new(visible(value)).wrap());
        });
    }
}

pub(super) fn key_field(ui: &mut Ui, label: &str, key: &mut KeyEdit, saved: bool) {
    let id = caption(ui, label).id;
    let hint = if saved {
        tr!(
            "Leave blank to keep the key",
            "Lascia vuoto per mantenere la chiave"
        )
    } else {
        tr!("Enter API key", "Inserisci chiave API")
    };
    ui.add_enabled_ui(!key.forget, |ui| {
        let mut output = TextEdit::singleline(&mut key.value)
            .id_salt(("settings_password", label))
            .hint_text(RichText::new(hint).color(Color32::from_rgb(145, 163, 185)))
            .password(true)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(9, 6))
            .show(ui);
        // Password mode masks drawing and prevents clipboard copies. Drop
        // egui's shared undo history as well, including on the last edit.
        output.state.clear_undoer();
        output.response.labelled_by(id);
    });
    if saved
        && ui
            .checkbox(
                &mut key.forget,
                tr!("Delete saved key", "Elimina chiave salvata"),
            )
            .changed()
    {
        key.value = String::new();
    }
}

pub(super) fn choice<T: PartialEq>(
    ui: &mut Ui,
    id: &str,
    selected: &mut T,
    text: String,
    items: impl IntoIterator<Item = (T, String)>,
) -> bool {
    let mut changed = false;
    let width = ui.available_width();
    ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(&text)
        .show_ui(ui, |ui| {
            ui.set_max_width((width - 16.).max(60.));
            for (value, label) in items {
                let item = Button::selectable(*selected == value, &label).truncate();
                if ui.add(item).on_hover_text(&label).clicked() {
                    changed = *selected != value;
                    *selected = value;
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(text);
    changed
}

pub(super) fn action(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, Button::new(text).min_size(vec2(0., 32.)))
        .clicked()
}

pub(super) fn primary(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    let label = RichText::new(text).strong().color(if enabled {
        Color32::from_rgb(4, 33, 54)
    } else {
        MUTED
    });
    ui.add_enabled(
        enabled,
        Button::new(label)
            .min_size(vec2(98., 34.))
            .fill(if enabled { ACCENT } else { LINE })
            .stroke(Stroke::NONE)
            .corner_radius(7),
    )
    .clicked()
}

pub(super) fn cloud_toggle(ui: &mut Ui, on: &mut bool) {
    let label = tr!("Allow cloud services", "Consenti servizi cloud");
    let (r, mut response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label));
    let active = ui.ctx().animate_bool(response.id, *on);
    let p = ui.painter();
    let at = r.right_center() - vec2(21., 0.);
    let track = Rect::from_center_size(at, vec2(40., 21.));
    let focus = response.hovered() || response.has_focus();
    let (tone, state) = if *on {
        (WARN, tr!("On", "Attivo"))
    } else {
        (GOOD, tr!("Off", "Disattivato"))
    };
    p.rect_filled(track, 11, if *on { ACCENT } else { NAV });
    p.rect_stroke(
        track,
        11,
        Stroke::new(1.3_f32, if *on || focus { ACCENT } else { MUTED }),
        egui::StrokeKind::Inside,
    );
    p.circle_filled(
        at + vec2(19. * active - 9.5, 0.),
        if focus { 7. } else { 6. },
        if *on { NAV } else { TEXT },
    );
    p.text(
        r.left_center(),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(16.),
        TEXT,
    );
    p.text(
        at - vec2(33., 0.),
        Align2::RIGHT_CENTER,
        state,
        FontId::proportional(14.),
        tone,
    );
    if response.has_focus() {
        p.rect_stroke(
            r.expand(3.),
            6,
            Stroke::new(1.0_f32, ACCENT),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn brand(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.), Sense::hover());
    let p = ui.painter();
    let c = r.left_center() + vec2(23., 0.);
    p.circle(
        c,
        17.,
        Color32::from_rgb(19, 47, 77),
        Stroke::new(1.6_f32, ACCENT),
    );
    let top = c - vec2(0., 19.);
    let left = c + vec2(-16., 12.);
    let right = c + vec2(16., 12.);
    let pivot = c - vec2(0., 2.);
    let base = c + vec2(0., 5.);
    for (points, color) in [
        ([top, left, pivot], Color32::from_rgb(72, 202, 250)),
        ([top, pivot, right], Color32::from_rgb(181, 236, 255)),
        ([left, pivot, base], Color32::from_rgb(72, 134, 249)),
        ([right, pivot, base], Color32::from_rgb(72, 202, 250)),
    ] {
        p.add(Shape::convex_polygon(points.into(), color, Stroke::NONE));
    }
    let pos = c + vec2(30., -11.);
    p.text(
        pos,
        Align2::LEFT_CENTER,
        "Kestrel",
        FontId::proportional(21.),
        TEXT,
    );
    p.text(
        pos + vec2(0., 22.),
        Align2::LEFT_CENTER,
        tr!("Settings", "Impostazioni"),
        FontId::proportional(13.),
        MUTED,
    );
}

pub(super) fn nav(ui: &mut Ui, page: Page, active: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, page.title())
    });
    let p = ui.painter();
    if active || response.hovered() {
        p.rect_filled(
            r,
            7,
            if active {
                Color32::from_rgb(36, 61, 84)
            } else {
                CARD
            },
        );
    }
    if response.has_focus() {
        p.rect_stroke(r, 7, Stroke::new(1.0_f32, ACCENT), egui::StrokeKind::Inside);
    }
    let top = r.left_center();
    if active {
        p.rect_filled(
            Rect::from_center_size(top + vec2(2., 0.), vec2(3., 20.)),
            2,
            ACCENT,
        );
    }
    let center = top + vec2(21., 0.);
    let stroke = Stroke::new(1.55_f32, if active { ACCENT } else { MUTED });
    let line = |points: &[[f32; 2]]| {
        p.add(Shape::line(
            points.iter().map(|&v| center + Vec2::from(v)).collect(),
            stroke,
        ));
    };
    match page {
        Page::Connection => {
            line(&[[-4., 1.], [-1., -2.], [1., -2.], [3., 0.]]);
            line(&[
                [0., -5.],
                [3., -8.],
                [6., -8.],
                [8., -6.],
                [8., -3.],
                [4., 1.],
                [1., 1.],
            ]);
            line(&[
                [-1., 5.],
                [-4., 8.],
                [-6., 8.],
                [-8., 6.],
                [-8., 3.],
                [-5., 0.],
            ]);
        }
        Page::Models => {
            for (i, h) in [3., 6., 9., 5., 3.].iter().enumerate() {
                let x = i as f32 * 4. - 8.;
                line(&[[x, -*h], [x, *h]]);
            }
        }
        Page::Privacy => {
            line(&[
                [-7., -6.],
                [0., -9.],
                [7., -6.],
                [7., 0.],
                [5., 5.],
                [0., 9.],
                [-5., 5.],
                [-7., 0.],
                [-7., -6.],
            ]);
            line(&[[-3., 0.], [-1., 2.], [3., -2.]]);
        }
        Page::Activity => line(&[
            [-9., 0.],
            [-5., 0.],
            [-2., -7.],
            [2., 7.],
            [5., 0.],
            [9., 0.],
        ]),
    }
    p.text(
        top + vec2(41., 0.),
        Align2::LEFT_CENTER,
        page.title(),
        FontId::proportional(14.),
        if active { TEXT } else { MUTED },
    );
    response.clicked()
}

/// A subtle folded ribbon above the saved model, drawn in logical pixels.
pub(super) fn ribbon(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 65.), Sense::hover());
    for i in 0..24 {
        let t = i as f32 / 23.;
        let points = (0..=48)
            .map(|j| {
                let x = j as f32 / 48.;
                let wave = ((x * 1.5 + t * 0.52) * std::f32::consts::PI).sin();
                pos2(
                    r.left() + x * r.width(),
                    r.center().y + wave * 16. + t * 11. - 5.,
                )
            })
            .collect();
        let color = Color32::from_rgba_unmultiplied(51, 125 + i * 5, 245, 38 + i * 3);
        ui.painter()
            .add(Shape::line(points, Stroke::new(1.0_f32, color)));
    }
}
