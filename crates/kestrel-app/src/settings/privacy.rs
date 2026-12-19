use super::*;
use egui::{Align, Layout, Slider};

fn window_name(window: &PrivateWindow) -> String {
    format!(
        "{} · PID {} · {}",
        visible(&window.exe_name),
        window.pid,
        visible(&window.title)
    )
}

fn display_name(display: &DisplayInfo) -> String {
    let name = if display.primary {
        tr!("Primary", "Principale").to_owned()
    } else {
        tr_format!("Display {}", "Schermo {}", display.id)
    };
    format!("{name} · {} × {}", display.width, display.height)
}

impl Settings {
    pub(super) fn privacy(&mut self, ui: &mut Ui) {
        let idle = !self.status.busy;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, tr!("Private app", "App privata"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, tr!("Refresh list", "Aggiorna elenco"), true) {
                        self.windows.clear();
                        self.selected_window = None;
                        self.request = Some(Job::Windows);
                    }
                });
            });
            hint(
                ui,
                tr!(
                    "Kestrel captures the topmost visible window of the selected app. The content can change if the app has multiple windows. This selection lasts for the session and is required in Background.",
                    "Kestrel acquisisce la finestra visibile in primo piano dell’app scelta. Se apri più finestre della stessa app, il contenuto può cambiare. La scelta vale per la sessione ed è obbligatoria in Background."
                ),
            );
            let selected = self
                .selected_window
                .and_then(|i| self.windows.get(i))
                .map(window_name)
                .unwrap_or_else(|| tr!("Choose a visible app", "Scegli un’app visibile").into());
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 132.).max(60.);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 32.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        choice(
                            ui,
                            "target",
                            &mut self.selected_window,
                            selected,
                            self.windows
                                .iter()
                                .enumerate()
                                .map(|(i, window)| (Some(i), window_name(window))),
                        );
                    },
                );
                if action(
                    ui,
                    tr!("Set app", "Imposta app"),
                    idle && self.selected_window.is_some(),
                ) {
                    self.request = Some(Job::SetApp);
                }
            });
            ui.separator();
            caption(ui, tr!("Capture area", "Area di cattura"));
            if let Some(app) = &self.status.private_app {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        GOOD,
                        format!(
                            "{} · PID {}",
                            visible(app),
                            self.status.private_pid.unwrap_or_default()
                        ),
                    );
                    if action(ui, tr!("Remove limit", "Rimuovi limite"), idle) {
                        self.request = Some(Job::ClearApp);
                    }
                });
            } else {
                ui.colored_label(WARN, tr!("Full screen", "Schermo intero"));
            }
        });
        let cfg = &mut self.form.cfg;
        card(ui, |ui| {
            title(ui, tr!("Capture and controls", "Acquisizione e controlli"));
            ui.columns(2, |cols| {
                caption(&mut cols[0], tr!("Display", "Schermo"));
                let id = cfg.display_id;
                let selected = self
                    .displays
                    .iter()
                    .find(|d| d.id == id)
                    .map(display_name)
                    .unwrap_or_else(|| {
                        tr_format!(
                            "Display {id} · Unavailable",
                            "Schermo {id} · Non disponibile"
                        )
                    });
                choice(
                    &mut cols[0],
                    "display",
                    &mut cfg.display_id,
                    selected,
                    self.displays.iter().map(|d| (d.id, display_name(d))),
                );
                caption(
                    &mut cols[1],
                    tr!("Longest side (512–2048 px)", "Lato massimo (512 – 2048 px)"),
                );
                cols[1].add(Slider::new(&mut cfg.max_edge, 512..=2048));
            });
            ui.columns(2, |cols| {
                caption(
                    &mut cols[0],
                    tr!("JPEG quality (1–100)", "Qualità JPEG (1 – 100)"),
                );
                cols[0].add(Slider::new(&mut cfg.jpeg_quality, 1..=100));
                caption(
                    &mut cols[1],
                    tr!("Steps per request (1–30)", "Passi per richiesta (1 – 30)"),
                );
                cols[1].add(Slider::new(&mut cfg.max_turns, 1..=30));
            });
            ui.checkbox(
                &mut cfg.avatar_follow_cursor,
                tr!(
                    "Follow the pointer with the reticle",
                    "Il mirino segue il puntatore"
                ),
            );
            ui.checkbox(
                &mut cfg.clear_clipboard_on_exit,
                tr!(
                    "Clear the clipboard after Drive or Background",
                    "Svuota gli appunti dopo Drive o Background"
                ),
            );
        });
        card(ui, |ui| {
            title(ui, tr!("App instructions", "Istruzioni per app"));
            hint(
                ui,
                tr!(
                    "The model receives these instructions only when you select this app as your private app. Avoid sensitive information.",
                    "Il modello riceve queste istruzioni solo quando scegli l’app come privata. Evita dati riservati."
                ),
            );
            ui.columns(2, |cols| {
                field(
                    &mut cols[0],
                    tr!("Executable name", "Nome eseguibile"),
                    &mut self.form.exe,
                    "notepad.exe",
                );
                field(
                    &mut cols[1],
                    tr!("Instruction", "Istruzione"),
                    &mut self.form.note,
                    tr!("Write in English", "Scrivi in italiano"),
                );
            });
            if action(ui, tr!("Add", "Aggiungi"), true)
                && let Err(reason) = self.form.add_note()
            {
                self.notice = Some((ERROR, reason.into()));
            }
            self.form.cfg.app_notes.retain(|name, note| {
                ui.separator();
                ui.horizontal(|ui| {
                    let keep = !action(ui, tr!("Remove", "Rimuovi"), true);
                    hint(ui, format!("{} · {}", visible(name), visible(note)));
                    keep
                })
                .inner
            });
        });
    }
}
