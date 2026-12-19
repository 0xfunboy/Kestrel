use super::*;
use egui::{Align, Layout, ProgressBar, Slider};

fn role(ui: &mut Ui, title: &str, model: &mut String, fallbacks: &mut String) {
    ui.columns(2, |cols| {
        field(&mut cols[0], title, model, "");
        field(
            &mut cols[1],
            tr!("Fallback models", "Alternative"),
            fallbacks,
            "",
        );
    });
}

fn microphone_name(name: &str, devices: Option<&[String]>) -> String {
    if name.is_empty() {
        tr!("Windows default", "Predefinito di Windows").into()
    } else if devices.is_some_and(|list| !list.iter().any(|d| d == name)) {
        tr!("Unavailable · ", "Non disponibile · ").to_owned() + &visible(name)
    } else {
        visible(name)
    }
}

impl Settings {
    pub(super) fn recording(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.job == Job::Microphone)
    }

    fn audio(&mut self, ui: &mut Ui, level: f32) {
        let testing = self.recording();
        let idle = !self.status.busy && self.pending.is_none();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, tr!("Audio devices", "Dispositivi audio"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, tr!("Refresh", "Aggiorna"), self.pending.is_none()) {
                        self.peak = None;
                        self.request = Some(Job::Devices);
                    }
                });
            });
            caption(ui, tr!("Microphone", "Microfono"));
            let selected = &mut self.form.cfg.microphone_device;
            let name = microphone_name(selected, self.devices.as_deref());
            let default = (String::new(), microphone_name("", None));
            let others = self
                .devices
                .iter()
                .flatten()
                .filter(|n| !n.is_empty())
                .map(|n| (n.clone(), visible(n)));
            ui.add_enabled_ui(!testing, |ui| {
                if choice(
                    ui,
                    "mic",
                    selected,
                    name,
                    std::iter::once(default).chain(others),
                ) {
                    self.peak = None;
                    self.notice = None;
                }
            });
            if selected != &self.status.config.microphone_device {
                ui.colored_label(
                    WARN,
                    tr!(
                        "Save your selection to use this microphone for dictation and Live.",
                        "Salva la scelta per usare questo microfono con la dettatura e Live."
                    ),
                );
            }
            hint(
                ui,
                tr!(
                    "Test your microphone for 3 seconds or play a short tone. Audio stays on this PC and is never saved.",
                    "Prova il microfono per 3 secondi o ascolta un breve suono. L’audio resta sul PC e non viene salvato."
                ),
            );
            ui.horizontal_wrapped(|ui| {
                if action(ui, tr!("Test microphone", "Prova microfono"), idle) {
                    self.peak = None;
                    self.request = Some(Job::Microphone);
                }
                if action(ui, tr!("Test speakers", "Prova altoparlanti"), idle) {
                    self.peak = None;
                    self.request = Some(Job::Speakers);
                }
            });
            if let Some(level) = if testing { Some(level) } else { self.peak } {
                let db = 20. * level.clamp(0.000_001, 1.).log10();
                let text = if level > 0. {
                    format!("{db:.0} dBFS")
                } else {
                    tr!("Silence", "Silenzio").into()
                };
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 96.).max(60.);
                    ui.add(
                        ProgressBar::new((1. + db / 72.).clamp(0., 1.))
                            .desired_width(width)
                            .desired_height(8.)
                            .fill(if level > 0.95 { WARN } else { GOOD }),
                    );
                    caption(ui, text);
                });
            }
        });
    }

    pub(super) fn models(&mut self, ui: &mut Ui, level: f32) {
        self.audio(ui, level);
        if self.recording() {
            ui.disable();
        }
        hint(
            ui,
            tr!(
                "Enter model names as provider:model. List up to 8 fallback models, separated by commas. Each can receive the same data.",
                "Scrivi i modelli nel formato servizio:modello. Puoi indicare fino a 8 alternative separate da virgole. Ogni alternativa può ricevere gli stessi dati."
            ),
        );
        let form = &mut self.form;
        let cfg = &mut form.cfg;
        card(ui, |ui| {
            title(ui, tr!("Planning", "Pianificazione"));
            field(
                ui,
                tr!(
                    "Primary model fallbacks",
                    "Alternative al modello principale"
                ),
                &mut form.primary,
                "ollama:qwen2.5vl:7b",
            );
            ui.checkbox(
                &mut cfg.use_advanced_planner,
                tr!(
                    "Use the advanced model instead of the primary model",
                    "Usa il modello avanzato al posto del principale"
                ),
            );
            role(
                ui,
                tr!("Advanced model", "Modello avanzato"),
                &mut cfg.advanced_planner_model,
                &mut form.advanced,
            );
        });
        card(ui, |ui| {
            title(
                ui,
                tr!(
                    "Transcription and Gemini Live",
                    "Trascrizione e Gemini Live"
                ),
            );
            hint(
                ui,
                tr!(
                    "When you release Ctrl+Space, Kestrel sends the recording to the model. Enter off to turn transcription off. Live streams your microphone and screen throughout the session.",
                    "Con Ctrl+Spazio, la registrazione viene inviata al modello al rilascio dei tasti. Scrivi off per disattivare la trascrizione. Live trasmette microfono e schermo per tutta la sessione."
                ),
            );
            role(
                ui,
                tr!("Transcription model", "Modello di trascrizione"),
                &mut cfg.stt_model,
                &mut form.stt,
            );
            ui.columns(2, |cols| {
                field(
                    &mut cols[0],
                    tr!("Spoken language", "Lingua della voce"),
                    &mut cfg.stt_language,
                    tr!("en", "it"),
                );
                cols[1].add_space(19.);
                cols[1].checkbox(
                    &mut cfg.speak_replies,
                    tr!(
                        "Play Live voice replies",
                        "Riproduci le risposte vocali Live"
                    ),
                );
            });
            hint(
                ui,
                tr!(
                    "Spoken language is a hint for dictation. The planner and Live use the interface language for replies.",
                    "La lingua della voce serve per la dettatura. Il modello di pianificazione e Live rispondono nella lingua dell’interfaccia."
                ),
            );
            role(
                ui,
                tr!("Live model", "Modello Live"),
                &mut cfg.live_model,
                &mut form.live,
            );
            role(
                ui,
                tr!(
                    "On-screen element detection",
                    "Ricerca di elementi sullo schermo"
                ),
                &mut cfg.grounder_model,
                &mut form.grounder,
            );
        });
        card(ui, |ui| {
            title(ui, tr!("Risk assessment", "Valutazione del rischio"));
            hint(
                ui,
                tr!(
                    "Drive runs automatically. It asks for confirmation if the action is sensitive, the risk is unknown or the score reaches your threshold. Scores of 75% or higher always require confirmation. The local model checks keywords only. Background always asks for confirmation.",
                    "Drive agisce in automatico. Chiede conferma se l’azione è sensibile, il rischio è sconosciuto o il punteggio raggiunge la soglia. Dal 75% in su la conferma è sempre necessaria. Il modello locale usa solo parole chiave. Background richiede sempre conferma."
                ),
            );
            role(
                ui,
                tr!("Risk model", "Modello di valutazione"),
                &mut cfg.decider_model,
                &mut form.risk,
            );
            ui.columns(2, |cols| {
                caption(
                    &mut cols[0],
                    tr!("Risk threshold (0.1–1)", "Soglia di rischio (0,1 – 1)"),
                );
                cols[0].add(Slider::new(&mut cfg.risk_threshold, 0.1..=1.).min_decimals(2));
                cols[1].checkbox(
                    &mut cfg.risk_fast_path,
                    tr!(
                        "Skip risk checks for ordinary fields and direct built-in app launches",
                        "Salta la stima per campi ordinari e aperture dirette di app di sistema"
                    ),
                );
            });
        });
    }
}
