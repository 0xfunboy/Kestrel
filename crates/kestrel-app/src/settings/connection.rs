use super::*;
use egui::{Align, Layout};

fn providers() -> [(&'static str, &'static str); 9] {
    [
        ("ollama", "Ollama"),
        ("lmstudio", "LM Studio"),
        ("vllm", "vLLM"),
        (
            "openai-compatible",
            tr!("OpenAI-compatible", "Compatibile con OpenAI"),
        ),
        ("gemini", "Gemini / GemRouter"),
        ("google", "Google Gemini"),
        ("gemini-computer-use", "Gemini Computer Use"),
        ("openai", "OpenAI"),
        ("openrouter", "OpenRouter"),
    ]
}

fn provider_hint(form: &Draft) -> &'static str {
    match form.provider.as_str() {
        "ollama" => tr!(
            "Run Ollama on this PC with a vision model. The default port is 11434.",
            "Avvia Ollama sul PC con un modello visivo. La porta predefinita è 11434."
        ),
        "lmstudio" => tr!(
            "Load a vision model and start the LM Studio server on port 1234.",
            "Carica un modello visivo e avvia il server locale di LM Studio sulla porta 1234."
        ),
        "vllm" => tr!(
            "Start the local vLLM server on port 8000 with a vision model.",
            "Avvia il server vLLM locale sulla porta 8000 con un modello visivo."
        ),
        "openai-compatible" => tr!(
            "Enter the base URL of the OpenAI-compatible service and its API key if required.",
            "Inserisci l’URL base del servizio compatibile con OpenAI e, se richiesta, la chiave."
        ),
        "openai" => tr!(
            "To use api.openai.com, enable cloud access and enter your OpenAI key.",
            "Per usare api.openai.com abilita il cloud e inserisci la chiave OpenAI."
        ),
        "openrouter" => tr!(
            "To use openrouter.ai, enable cloud access and enter your OpenRouter key.",
            "Per usare openrouter.ai abilita il cloud e inserisci la chiave OpenRouter."
        ),
        _ if !form.cfg.allow_cloud && form.cfg.gemini_base_url.starts_with("https://") => tr!(
            "To use a remote service, enable cloud access and enter your API key.",
            "Per un servizio remoto, abilita il cloud e inserisci la chiave API."
        ),
        _ => tr!(
            "Test the connection to choose a model from the Gemini catalog.",
            "Usa il test di connessione per scegliere un modello dal catalogo Gemini."
        ),
    }
}

impl Settings {
    pub(super) fn connection(&mut self, ui: &mut Ui) {
        let can_test = !self.status.busy && !self.dirty();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                title(ui, tr!("Primary model", "Modello principale"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, tr!("Test connection", "Test connessione"), can_test) {
                        self.catalog.clear();
                        self.request = Some(Job::Catalog);
                    }
                });
            });
            if self.form.cfg.use_advanced_planner {
                ui.colored_label(
                    WARN,
                    tr!(
                        "Tests will use the advanced model because it is active.",
                        "Stai usando il modello avanzato. I test verificheranno quel modello."
                    ),
                );
            }
            ui.columns(2, |cols| {
                caption(&mut cols[0], tr!("Provider", "Servizio"));
                let vendors = providers();
                let text = vendors
                    .iter()
                    .find(|(id, _)| *id == self.form.provider)
                    .map_or_else(|| visible(&self.form.provider), |(_, name)| (*name).into());
                choice(
                    &mut cols[0],
                    "provider",
                    &mut self.form.provider,
                    text,
                    vendors
                        .into_iter()
                        .map(|(id, name)| (id.to_owned(), name.into())),
                );
                field(
                    &mut cols[1],
                    tr!("Vision model ID", "ID del modello visivo"),
                    &mut self.form.model,
                    "qwen2.5vl:7b",
                );
            });
            hint(ui, provider_hint(&self.form));
            if let Some(selected) = self.catalog.get(self.selected_model) {
                caption(
                    ui,
                    if self.form.cfg.use_advanced_planner {
                        tr!("Advanced model", "Modello avanzato")
                    } else {
                        tr!("Available models", "Modelli disponibili")
                    },
                );
                let text = visible(selected);
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 132.).max(60.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 32.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            choice(
                                ui,
                                "catalog",
                                &mut self.selected_model,
                                text,
                                self.catalog
                                    .iter()
                                    .enumerate()
                                    .map(|(i, name)| (i, visible(name))),
                            );
                        },
                    );
                    if action(ui, tr!("Use model", "Usa modello"), can_test) {
                        self.form.choose_model(&self.catalog[self.selected_model]);
                        if self.form.cfg.use_advanced_planner {
                            self.show_models();
                        }
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if action(ui, tr!("Test vision", "Prova visiva"), can_test) {
                    self.request = Some(Job::Vision);
                }
                hint(ui, tr!("Send a sample image without capturing your screen. This test may use your quota.", "Invia un’immagine di esempio senza acquisire lo schermo. La prova può consumare quota."));
            });
        });
        card(ui, |ui| {
            cloud_toggle(ui, &mut self.form.cfg.allow_cloud);
            hint(
                ui,
                tr!(
                    "Cloud services can receive text, screenshots and audio even in Dry-Run. Turn this off to use only models on this PC.",
                    "Anche in Dry-Run i servizi cloud possono ricevere testo, schermate e audio. Disattiva questa opzione per usare solo modelli sul PC."
                ),
            );
            if self.form.cfg.allow_cloud {
                field(
                    ui,
                    tr!("Allowed HTTPS hosts", "Host HTTPS consentiti"),
                    &mut self.form.hosts,
                    "generativelanguage.googleapis.com",
                );
                hint(
                    ui,
                    tr!(
                        "Separate host names with commas. Leave blank to allow any HTTPS host.",
                        "Separa i nomi con una virgola. Lascia vuoto per consentire qualsiasi host HTTPS."
                    ),
                );
            }
        });
        card(ui, |ui| {
            title(ui, tr!("API endpoints and keys", "Indirizzi e chiavi API"));
            ui.columns(2, |cols| {
                for col in &mut *cols {
                    col.style_mut()
                        .text_styles
                        .insert(egui::TextStyle::Body, egui::FontId::proportional(12.5));
                }
                field(
                    &mut cols[0],
                    tr!("Gemini / GemRouter base URL", "URL base Gemini / GemRouter"),
                    &mut self.form.cfg.gemini_base_url,
                    "https://generativelanguage.googleapis.com/v1beta",
                );
                field(
                    &mut cols[1],
                    tr!(
                        "OpenAI-compatible base URL",
                        "URL base compatibile con OpenAI"
                    ),
                    &mut self.form.cfg.openai_compat_base_url,
                    "http://127.0.0.1:11434/v1",
                );
            });
            ui.columns(2, |cols| {
                key_field(
                    &mut cols[0],
                    tr!("Gemini API key", "Chiave API Gemini"),
                    &mut self.form.gemini,
                    self.status.has_gemini_key,
                );
                key_field(
                    &mut cols[1],
                    tr!(
                        "OpenAI-compatible API key",
                        "Chiave API compatibile con OpenAI"
                    ),
                    &mut self.form.compatible,
                    self.status.has_openai_key,
                );
                if self.status.has_gemini_key {
                    cols[0].colored_label(GOOD, tr!("Gemini key saved", "Chiave Gemini salvata"));
                } else {
                    caption(
                        &mut cols[0],
                        tr!("No Gemini key saved", "Nessuna chiave Gemini"),
                    );
                }
                let destination = visible(self.form.destination());
                hint(
                    &mut cols[1],
                    tr_format!(
                        "Key linked to {destination}",
                        "Chiave associata a {destination}"
                    ),
                );
            });
            ui.separator();
            hint(
                ui,
                tr!(
                    "Windows protects the keys for your account. If you change the endpoint, enter the key again or delete it.",
                    "Windows protegge le chiavi per il tuo account. Se cambi indirizzo, reinserisci la chiave o eliminala."
                ),
            );
        });
    }
}
