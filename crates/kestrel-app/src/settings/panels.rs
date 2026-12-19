use super::*;
use egui::{
    Align, CentralPanel, Frame, Label, Layout, Margin, Modal, ScrollArea, SidePanel,
    TopBottomPanel, vec2,
};

impl Settings {
    pub(super) fn draw(&mut self, ctx: &Context, level: f32) {
        let pending = self.pending.is_some();
        let key_destinations = self.form.pending_destinations();
        let sidebar = (ctx.content_rect().width() * 0.235).clamp(194., 238.);
        SidePanel::left("settings_nav")
            .resizable(false)
            .exact_width(sidebar)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(NAV)
                    .inner_margin(Margin::symmetric(11, 18)),
            )
            .show(ctx, |ui| {
                style(ui);
                ui.add_enabled_ui(!pending, |ui| self.sidebar(ui));
            });
        let dirty = self.dirty();
        TopBottomPanel::bottom("settings_actions")
            .exact_height(71.)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(NAV)
                    .inner_margin(Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                style(ui);
                self.footer(ui, dirty);
            });
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(19, 16)),
            )
            .show(ctx, |ui| {
                style(ui);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.page.title())
                            .size(24.)
                            .strong()
                            .color(TEXT),
                    );
                    if self.page == Page::Connection {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action(
                                ui,
                                tr!("Import GemRouter", "Importa GemRouter"),
                                !pending && !self.status.busy,
                            ) {
                                self.confirm_import = true;
                            }
                        });
                    }
                });
                ui.add_space(6.);
                ScrollArea::vertical()
                    .id_salt(("settings_scroll", self.page))
                    .auto_shrink([false; 2])
                    .stick_to_bottom(self.page == Page::Activity)
                    .show(ui, |ui| {
                        ui.set_max_width((ui.available_width() - 9.).max(100.));
                        ui.spacing_mut().item_spacing.y = 12.;
                        ui.push_id((self.page, self.edit_epoch), |ui| {
                            if pending && self.page != Page::Activity && !self.recording() {
                                ui.disable();
                            }
                            match self.page {
                                Page::Connection => self.connection(ui),
                                Page::Models => self.models(ui, level),
                                Page::Privacy => self.privacy(ui),
                                Page::Activity => self.activity(ui),
                            }
                        });
                        ui.add_space(4.);
                    });
            });
        if self.confirm_import {
            self.import_dialog(ctx);
        }
        let now_dirty = self.dirty();
        if now_dirty != dirty {
            if now_dirty {
                self.catalog.clear();
            }
            self.notice = None;
            ctx.request_repaint();
        }
        if self.form.clear_redirected_keys(key_destinations) {
            self.request = None;
            self.notice = Some((
                WARN,
                tr!(
                    "The endpoint changed. Enter the key again for the new service.",
                    "Indirizzo cambiato. Reinserisci la chiave per il nuovo servizio."
                )
                .into(),
            ));
            ctx.request_repaint();
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        brand(ui);
        ui.add_space(7.);
        Frame::new()
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                caption(ui, tr!("Interface language", "Lingua dell’interfaccia"));
                let selected = self.form.cfg.language.select("English", "Italiano");
                if choice(
                    ui,
                    "language",
                    &mut self.form.cfg.language,
                    selected.into(),
                    [
                        (Language::English, "English".into()),
                        (Language::Italian, "Italiano".into()),
                    ],
                ) {
                    self.notice = None;
                }
            });
        ui.add_space(12.);
        for page in [
            Page::Connection,
            Page::Models,
            Page::Privacy,
            Page::Activity,
        ] {
            if nav(ui, page, self.page == page) {
                if page == Page::Models {
                    self.show_models();
                } else {
                    self.navigate(page);
                }
            }
        }
        ui.add_space((ui.available_height() - 168.).max(0.));
        ribbon(ui);
        Frame::new()
            .inner_margin(Margin::symmetric(8, 0))
            .show(ui, |ui| {
                caption(ui, tr!("Active model", "Modello in uso"));
                let name = visible(self.status.config.planner());
                ui.add(Label::new(RichText::new(&name).size(14.).strong()).truncate())
                    .on_hover_text(name);
                let (color, label) = if self.status.config.allow_cloud {
                    (WARN, tr!("Cloud enabled", "Cloud abilitato"))
                } else {
                    (GOOD, tr!("Local only", "Solo locale"))
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(9., 9.), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4., color);
                    ui.colored_label(color, label);
                });
            });
    }

    fn message(&self, dirty: bool) -> (Color32, String) {
        if let Some(task) = &self.pending {
            return (ACCENT, task.job.label().into());
        }
        if let Some(notice) = &self.notice {
            return notice.clone();
        }
        if let Some(error) = &self.status.startup_error {
            return (
                ERROR,
                visible(error)
                    + tr!(
                        " Save to replace the file with the settings shown here.",
                        " Salva per sostituire il file con la configurazione mostrata."
                    ),
            );
        }
        let (tone, message) = if self.status.busy {
            (
                WARN,
                tr!(
                    "Stop the current session to save settings or run tests.",
                    "Ferma la sessione per salvare o eseguire le prove."
                ),
            )
        } else if self.form.cfg.language != self.status.config.language {
            (
                WARN,
                tr!(
                    "Save to change the interface language.",
                    "Salva per cambiare la lingua dell’interfaccia."
                ),
            )
        } else if dirty {
            (WARN, tr!("Unsaved changes.", "Modifiche non salvate."))
        } else if self.status.setup_required {
            (
                MUTED,
                tr!(
                    "Choose a vision model and save, or import a GemRouter profile.",
                    "Scegli un modello visivo e salva oppure importa GemRouter."
                ),
            )
        } else if self.page == Page::Connection {
            (
                MUTED,
                tr!(
                    "Test connection checks the catalog without sharing your screen.",
                    "Il test di connessione legge il catalogo senza inviare schermate."
                ),
            )
        } else if self.page == Page::Activity {
            (
                MUTED,
                tr!(
                    "Events stay in memory until you quit Kestrel.",
                    "Gli eventi restano in memoria fino alla chiusura di Kestrel."
                ),
            )
        } else {
            (
                MUTED,
                tr!(
                    "Settings are up to date.",
                    "Le impostazioni sono aggiornate."
                ),
            )
        };
        (tone, message.into())
    }

    fn footer(&mut self, ui: &mut Ui, dirty: bool) {
        let idle = self.pending.is_none();
        let can_save = idle && !self.status.busy && (dirty || self.status.setup_required);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, tr!("Save", "Salva"), can_save) {
                self.request = Some(Job::Save);
            }
            if dirty && action(ui, tr!("Discard changes", "Annulla modifiche"), idle) {
                self.restore();
                self.notice = Some((
                    MUTED,
                    tr!("Changes discarded.", "Modifiche annullate.").into(),
                ));
            }
            let (tone, text) = self.message(dirty);
            if !idle {
                ui.spinner();
            }
            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Min), |ui| {
                let message = ui.painter().layout(
                    text.clone(),
                    egui::FontId::proportional(13.),
                    tone,
                    ui.available_width() - 10.,
                );
                ui.add_space(((ui.available_height() - message.size().y) / 2.).max(0.));
                ScrollArea::vertical()
                    .id_salt(("settings_status", &text))
                    .max_height(ui.available_height())
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add(Label::new(message).selectable(true));
                    });
            });
        });
    }

    fn import_dialog(&mut self, ctx: &Context) {
        let modal = Modal::new(egui::Id::new("import_gemrouter"))
            .frame(Frame::new().fill(CARD).corner_radius(12).inner_margin(22))
            .show(ctx, |ui| {
                style(ui);
                ui.set_width(440.);
                title(ui, tr!("Import the GemRouter profile?", "Importare il profilo GemRouter?"));
                ui.add_space(6.);
                hint(ui, tr!("Kestrel will read the Freefall profile from", "Kestrel leggerà il profilo di Freefall da"));
                ui.monospace(r"%USERPROFILE%\.config\freefall-gemrouter");
                ui.label(tr!("This will replace settings and your Gemini key, remove the saved OpenAI key and discard unsaved changes.", "Questa operazione sostituirà le impostazioni e la chiave Gemini, eliminerà la chiave OpenAI salvata e scarterà le modifiche in corso."));
                ui.colored_label(WARN, tr!("Cloud access will be enabled. The service in this profile may receive screenshots, text and audio.", "Il profilo abilita il cloud. Il servizio indicato potrà ricevere schermate, testo e audio."));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if action(ui, tr!("Cancel", "Annulla"), true) {
                        self.confirm_import = false;
                    }
                    if primary(ui, tr!("Import and enable cloud", "Importa e abilita cloud"), !self.status.busy) {
                        self.confirm_import = false;
                        self.request = Some(Job::Import);
                    }
                });
            });
        if modal.should_close() {
            self.confirm_import = false;
        }
    }

    fn activity(&self, ui: &mut Ui) {
        card(ui, |ui| {
            title(ui, tr!("Recent events", "Eventi recenti"));
            if self.status.monitor_available {
                hint(
                    ui,
                    tr!(
                        "Press Esc twice to stop everything.",
                        "Esc due volte per fermare tutto."
                    ),
                );
                hint(
                    ui,
                    if self.status.ptt_available {
                        tr!(
                            "Hold Ctrl+Space to talk.",
                            "Tieni premuto Ctrl+Spazio per parlare."
                        )
                    } else {
                        tr!(
                            "Set up transcription and a model to enable Ctrl+Space.",
                            "Configura trascrizione e modello per attivare Ctrl+Spazio."
                        )
                    },
                );
            } else {
                ui.colored_label(
                    WARN,
                    tr!(
                        "Global shortcuts are unavailable. Use Stop on the Kestrel bar.",
                        "Scorciatoie globali non disponibili. Usa Stop sulla barra."
                    ),
                );
            }
            ui.separator();
            if self.status.logs.is_empty() {
                hint(
                    ui,
                    tr!(
                        "No events this session.",
                        "Nessun evento in questa sessione."
                    ),
                );
            }
            for entry in &self.status.logs {
                let line = visible(entry);
                let error = [
                    "Error ·",
                    "Errore ·",
                    "· denied ·",
                    "· rejected ·",
                    "· rifiutato ·",
                ]
                .iter()
                .any(|needle| line.contains(needle));
                let text = RichText::new(line).monospace().size(12.5).color(if error {
                    ERROR
                } else {
                    TEXT
                });
                ui.add(Label::new(text).wrap().selectable(true));
            }
        });
    }
}
