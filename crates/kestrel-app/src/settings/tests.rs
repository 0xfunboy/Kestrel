use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2, vec2};

// Labels follow the current process language. Serialize the rendered views so
// no test changes the language between a layout pass and its synthetic click.
static LOCALE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn settings() -> Settings {
    Settings::from_status(StatusSnapshot {
        mode: kestrel_protocol::Mode::DryRun,
        busy: false,
        live_active: false,
        ptt_active: false,
        monitor_available: true,
        private_app: None,
        private_pid: None,
        config: KestrelConfig::default(),
        has_gemini_key: true,
        has_openai_key: true,
        logs: Vec::new(),
        startup_error: None,
        setup_required: false,
        ptt_available: false,
    })
}

#[test]
fn language_and_key_edits_are_separate_from_saved_credentials() {
    let mut settings = settings();
    assert!(!settings.dirty());
    let form = &mut settings.form;
    form.cfg.language = Language::Italian;
    form.cfg.microphone_device = "  Device 1  ".into();
    form.primary = " ollama:example:8b, , gemini:example ".into();
    let payload = form.payload();
    assert_eq!(payload.config.stt_language, "en");
    assert_eq!(payload.config.language, Language::Italian);
    assert_eq!(payload.config.microphone_device, "  Device 1  ");
    assert_eq!(
        payload.config.planner_fallbacks,
        ["ollama:example:8b", "gemini:example"]
    );
    assert_eq!(payload.config.planner_model, "ollama:qwen2.5vl:7b");
    assert_eq!(payload.gemini_api_key, None);
    assert_eq!(payload.openai_compat_api_key, None);
    form.gemini.value = " example-only ".into();
    form.compatible.forget = true;
    let payload = form.payload();
    assert_eq!(payload.gemini_api_key.as_deref(), Some("example-only"));
    assert_eq!(payload.openai_compat_api_key.as_deref(), Some(""));
    settings.hide();
    assert_eq!(settings.form.payload().gemini_api_key, None);
    assert_eq!(settings.form.payload().openai_compat_api_key, None);
    assert!(settings.dirty());
    settings.restore();
    assert!(!settings.dirty());
}

#[test]
fn model_selection_and_notes_follow_the_active_role() {
    let mut settings = settings();
    settings.form.cfg.use_advanced_planner = true;
    settings.form.choose_model("example");
    assert_eq!(settings.form.cfg.advanced_planner_model, "gemini:example");
    assert_eq!(settings.form.model, "qwen2.5vl:7b");
    settings.form.cfg.advanced_planner_model = "openrouter:a/b".into();
    assert_eq!(settings.form.destination(), "https://openrouter.ai/api/v1");
    settings.form.compatible.value = "synthetic-only".into();
    settings.form.gemini.value = "other-synthetic".into();
    let before = settings.form.pending_destinations();
    settings.form.cfg.advanced_planner_model = "openai:example".into();
    assert!(settings.form.clear_redirected_keys(before));
    assert!(settings.form.compatible.value.is_empty());
    assert_eq!(settings.form.gemini.value, "other-synthetic");
    assert!(settings.form.add_note().is_err());
    for name in ["Editor.exe", "editor.EXE"] {
        settings.form.exe = name.into();
        settings.form.note = name.into();
        settings.form.add_note().unwrap();
    }
    assert_eq!(settings.form.cfg.app_notes.len(), 1);
    assert_eq!(settings.form.cfg.app_notes["editor.exe"], "editor.EXE");
    assert_eq!(visible("a\u{202e}b\n"), r"a\u{202e}b\u{000a}");
}

struct View {
    ctx: Context,
    size: Vec2,
    labels: Vec<(String, Rect)>,
    settings: Settings,
}

impl View {
    fn new(size: Vec2) -> Self {
        Self {
            ctx: Context::default(),
            size,
            labels: Vec::new(),
            settings: settings(),
        }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let output = self.ctx.run(input, |ctx| self.settings.draw(ctx, 0.));
        self.labels.clear();
        for shape in output.shapes {
            if let Shape::Text(t) = shape.shape {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                if shape.clip_rect.intersects(rect) {
                    self.labels.push((t.galley.text().into(), rect));
                }
            }
        }
    }

    fn label(&self, name: &str) -> Rect {
        let r = self
            .labels
            .iter()
            .find(|(text, _)| text == name)
            .unwrap_or_else(|| panic!("Missing {name:?} in {:?}", self.labels))
            .1;
        assert!(
            r.left() >= 0.
                && r.right() <= self.size.x + 1.
                && r.top() >= 0.
                && r.bottom() <= self.size.y + 1.,
            "Clipped label {name} at {r:?}"
        );
        r
    }

    fn click(&mut self, name: &str) {
        self.frame(vec![]);
        self.frame(vec![]);
        let pos = self.label(name).center();
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
}

#[test]
fn native_controls_route_actions_without_real_io() {
    let _guard = LOCALE.lock().unwrap();
    for size in [vec2(760., 560.), vec2(940., 720.)] {
        let mut view = View::new(size);
        view.click(tr!("Test connection", "Test connessione"));
        assert!(view.settings.request.take() == Some(Job::Catalog));
        view.click(tr!("Test vision", "Prova visiva"));
        assert!(view.settings.request.take() == Some(Job::Vision));
        view.click(tr!("Models and voice", "Modelli e voce"));
        assert!(view.settings.request.take() == Some(Job::Devices));
        view.click(tr!("Test microphone", "Prova microfono"));
        assert!(view.settings.request.take() == Some(Job::Microphone));
        view.click(tr!("Screen and privacy", "Schermo e privacy"));
        assert!(view.settings.request.take() == Some(Job::Windows));
        view.click(tr!("Activity", "Attività"));
        view.frame(vec![]);
        view.label(tr!("Recent events", "Eventi recenti"));
        view.settings.status.logs.push("Synthetic activity".into());
        view.frame(vec![]);
        view.label("Synthetic activity");
        view.click(tr!("Connection", "Connessione"));
        view.click(tr!("Allow cloud services", "Consenti servizi cloud"));
        assert!(view.settings.dirty());
        view.click(tr!("Test connection", "Test connessione"));
        assert!(view.settings.request.is_none());
        view.click(tr!("Save", "Salva"));
        assert!(view.settings.request.take() == Some(Job::Save));
        view.click(tr!("Discard changes", "Annulla modifiche"));
        assert!(!view.settings.dirty());
    }
}

#[test]
fn import_always_requires_confirmation_and_secrets_are_masked() {
    let _guard = LOCALE.lock().unwrap();
    let mut view = View::new(vec2(940., 900.));
    view.settings.form.gemini.value = "SYNTHETIC_SECRET".into();
    view.frame(vec![]);
    assert!(
        !view
            .labels
            .iter()
            .any(|(label, _)| label.contains("SYNTHETIC_SECRET"))
    );
    view.click(tr!("Import GemRouter", "Importa GemRouter"));
    assert!(view.settings.confirm_import && view.settings.request.is_none());
    view.click(tr!("Cancel", "Annulla"));
    assert!(!view.settings.confirm_import && view.settings.request.is_none());
    view.click(tr!("Import GemRouter", "Importa GemRouter"));
    view.click(tr!("Import and enable cloud", "Importa e abilita cloud"));
    assert!(view.settings.request == Some(Job::Import));
}

#[test]
fn language_picker_saves_round_trip_in_memory_only() {
    let _guard = LOCALE.lock().unwrap();
    struct ResetLanguage(Language);
    impl Drop for ResetLanguage {
        fn drop(&mut self) {
            self.0.activate();
        }
    }
    let _reset = ResetLanguage(Language::current());
    Language::English.activate();
    let mut view = View::new(vec2(760., 560.));
    view.settings.status.config.stt_language = "de".into();
    view.settings.restore();
    for (from, to, target, save, page, test) in [
        (
            "English",
            "Italiano",
            Language::Italian,
            "Save",
            "Connessione",
            "Prova visiva",
        ),
        (
            "Italiano",
            "English",
            Language::English,
            "Salva",
            "Connection",
            "Test vision",
        ),
    ] {
        view.click(from);
        view.click(to);
        assert_eq!(view.settings.form.cfg.language, target);
        assert_ne!(Language::current(), target);
        view.click(save);
        assert!(view.settings.request.take() == Some(Job::Save));
        // Emulate successful persistence by replacing only this test snapshot.
        // No configuration paths, Windows credentials or running app are used.
        let payload = view.settings.form.payload();
        payload.config.validate().unwrap();
        assert_eq!(payload.config.stt_language, "de");
        assert!(payload.gemini_api_key.is_none() && payload.openai_compat_api_key.is_none());
        view.settings.status.config = payload.config;
        view.settings.status.config.language.activate();
        view.settings.finish(Ok(Update::Saved));
        assert!(!view.settings.dirty());
        view.frame(vec![]);
        view.label(page);
        view.label(test);
        view.label(to);
    }
}

#[test]
fn private_picker_filters_and_keeps_the_exact_start_time() {
    let _guard = LOCALE.lock().unwrap();
    let mut view = View::new(vec2(760., 560.));
    let time = "133123456789123457";
    let window = PrivateWindow {
        pid: 73,
        start_time: time.into(),
        exe_name: "test.exe".into(),
        title: "Test window".into(),
        sensitive: false,
    };
    let protected = PrivateWindow {
        pid: 96,
        sensitive: true,
        ..window.clone()
    };
    view.click("Screen and privacy");
    assert!(view.settings.request.take() == Some(Job::Windows));
    view.settings.finish(Ok(Update::Windows(
        vec![],
        vec![window.clone(), window, protected],
    )));
    assert_eq!(view.settings.windows.len(), 1);
    view.click("Choose a visible app");
    view.click("test.exe · PID 73 · Test window");
    view.click("Set app");
    assert!(view.settings.request.take() == Some(Job::SetApp));
    assert_eq!(
        view.settings.windows[view.settings.selected_window.unwrap()].start_time,
        time
    );
    view.settings.hide();
    assert!(view.settings.windows.is_empty() && view.settings.selected_window.is_none());
}
