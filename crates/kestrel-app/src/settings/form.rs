use super::*;

/// A blank key keeps the stored value. Only a separate, explicit opt-in deletes it.
#[derive(Default)]
pub(super) struct KeyEdit {
    pub value: String,
    pub forget: bool,
}

impl KeyEdit {
    pub fn edit(&self) -> Option<String> {
        if self.forget {
            Some(String::new())
        } else {
            let text = self.value.trim();
            (!text.is_empty()).then(|| text.to_owned())
        }
    }

    pub fn clear(&mut self) {
        self.value = String::new();
        self.forget = false;
    }
}

pub(super) struct Draft {
    pub cfg: KestrelConfig,
    pub provider: String,
    pub model: String,
    pub gemini: KeyEdit,
    pub compatible: KeyEdit,
    pub hosts: String,
    pub primary: String,
    pub advanced: String,
    pub live: String,
    pub stt: String,
    pub risk: String,
    pub grounder: String,
    pub exe: String,
    pub note: String,
}

fn csv(input: &str) -> Vec<String> {
    input
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Draft {
    pub fn new(cfg: &KestrelConfig) -> Self {
        let (vendor, model) = cfg.planner_model.split_once(':').unwrap_or(("ollama", ""));
        Self {
            cfg: cfg.clone(),
            provider: vendor.trim().to_owned(),
            model: model.trim().to_owned(),
            gemini: KeyEdit::default(),
            compatible: KeyEdit::default(),
            hosts: cfg.allowed_hosts.join(", "),
            primary: cfg.planner_fallbacks.join(", "),
            advanced: cfg.advanced_fallbacks.join(", "),
            live: cfg.live_fallbacks.join(", "),
            stt: cfg.stt_fallbacks.join(", "),
            risk: cfg.decider_fallbacks.join(", "),
            grounder: cfg.grounder_fallbacks.join(", "),
            exe: String::new(),
            note: String::new(),
        }
    }

    fn config(&self) -> KestrelConfig {
        let mut cfg = self.cfg.clone();
        cfg.planner_model = format!("{}:{}", self.provider, self.model.trim());
        cfg.allowed_hosts = csv(&self.hosts);
        cfg.planner_fallbacks = csv(&self.primary);
        cfg.advanced_fallbacks = csv(&self.advanced);
        cfg.live_fallbacks = csv(&self.live);
        cfg.stt_fallbacks = csv(&self.stt);
        cfg.decider_fallbacks = csv(&self.risk);
        cfg.grounder_fallbacks = csv(&self.grounder);
        for value in [
            &mut cfg.gemini_base_url,
            &mut cfg.openai_compat_base_url,
            &mut cfg.advanced_planner_model,
            &mut cfg.grounder_model,
            &mut cfg.live_model,
            &mut cfg.stt_model,
            &mut cfg.stt_language,
            &mut cfg.decider_model,
        ] {
            *value = value.trim().to_owned();
        }
        // Keep microphone_device byte-for-byte, including leading and trailing spaces.
        cfg
    }

    pub fn changed(&self, saved: &KestrelConfig) -> bool {
        self.gemini.forget
            || self.compatible.forget
            || !self.gemini.value.trim().is_empty()
            || !self.compatible.value.trim().is_empty()
            || self.config() != *saved
    }

    pub fn payload(&self) -> SaveSettingsPayload {
        SaveSettingsPayload {
            config: self.config(),
            gemini_api_key: self.gemini.edit(),
            openai_compat_api_key: self.compatible.edit(),
        }
    }

    pub fn choose_model(&mut self, model: &str) {
        if self.cfg.use_advanced_planner {
            if let Some((vendor, _)) = self.cfg.advanced_planner_model.split_once(':') {
                self.cfg.advanced_planner_model = format!("{vendor}:{model}");
            }
        } else {
            self.model = model.to_owned();
        }
    }

    pub fn destination(&self) -> &str {
        let provider = if self.cfg.use_advanced_planner {
            self.cfg
                .advanced_planner_model
                .split(':')
                .next()
                .unwrap_or("")
                .trim()
        } else {
            &self.provider
        };
        match provider {
            "openai" => "https://api.openai.com/v1",
            "openrouter" => "https://openrouter.ai/api/v1",
            _ => self.cfg.openai_compat_base_url.trim(),
        }
    }

    // The configuration layer binds stored keys to their endpoints. Apply
    // the same rule to a key typed before a provider or URL edit in this UI.
    pub fn pending_destinations(&self) -> [Option<String>; 2] {
        [
            (!self.gemini.value.is_empty()).then(|| {
                self.cfg
                    .gemini_base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_owned()
            }),
            (!self.compatible.value.is_empty())
                .then(|| self.destination().trim_end_matches('/').to_owned()),
        ]
    }

    pub fn clear_redirected_keys(&mut self, before: [Option<String>; 2]) -> bool {
        let after = self.pending_destinations();
        let mut cleared = false;
        for (i, key) in [&mut self.gemini, &mut self.compatible]
            .into_iter()
            .enumerate()
        {
            if before[i].is_some() && after[i].is_some() && before[i] != after[i] {
                key.clear();
                cleared = true;
            }
        }
        cleared
    }

    pub fn add_note(&mut self) -> Result<(), &'static str> {
        let name = self.exe.trim().to_lowercase();
        let text = self.note.trim();
        if name.is_empty() || text.is_empty() {
            return Err(tr!(
                "Enter the app name and an instruction.",
                "Inserisci il nome dell’app e un’istruzione."
            ));
        }
        self.cfg
            .app_notes
            .retain(|key, _| key.to_lowercase() != name);
        self.cfg.app_notes.insert(name, text.to_owned());
        self.exe.clear();
        self.note.clear();
        Ok(())
    }
}
