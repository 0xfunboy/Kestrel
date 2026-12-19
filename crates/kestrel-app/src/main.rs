#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accessibility;
mod desktop;
mod hud;
mod native;
mod session;
mod settings;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering},
    mpsc,
};

use kestrel_brain::{
    config::{self, KestrelConfig, KestrelSecrets},
    providers,
};
use kestrel_platform::{AudioController, PlatformEngine, host_engine, is_sensitive_exe};
use kestrel_protocol::{AvatarState, ConfirmRequest};
use kestrel_protocol::{
    DisplayInfo, Mode, OverlayMark, ProcessIdentity, WindowSummary, tr, tr_format,
};
use kestrel_safety::redact::redact;
use native::Command as Overlay;
use session::{Active, test_microphone, test_speaker};
type Shared = Arc<AppState>;

enum UiEvent {
    Notify(String, bool),
    Confirm(ConfirmRequest),
    Dismiss(String),
    Phase(AvatarState),
    Mark(bool),
    Started(Mode),
    Finished,
    SettingsChanged,
    Tray(native::TrayEvent),
}

#[derive(Default)]
struct Session {
    config: KestrelConfig,
    secrets: KestrelSecrets,
    mode: Mode,
    target: Option<(ProcessIdentity, String)>,
    active: Option<Active>,
    startup_error: Option<String>,
    setup_required: bool,
}

impl Session {
    fn ptt_available(&self) -> bool {
        self.startup_error.is_none()
            && providers::stt::validate(&self.config, &self.secrets).is_ok()
            && providers::validate_planner(&self.config, &self.secrets).is_ok()
    }

    fn idle(&self) -> Result<(), String> {
        if self.active.is_some() {
            return Err(tr!(
                "Stop the current task before continuing.",
                "Ferma l'attività in corso prima di continuare."
            )
            .into());
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: Mode, monitor: bool) -> Result<(), String> {
        self.idle()?;
        if mode == Mode::Background && self.target.is_none() {
            return Err(tr!(
                "Choose a private app in Settings to use Background mode.",
                "Seleziona un'app privata nelle impostazioni per usare Background."
            )
            .into());
        }
        if !mode.posts_nothing() && !monitor {
            return Err(tr!(
                "Desktop control is disabled because emergency stop is unavailable.",
                "Controllo del desktop disabilitato. Arresto di emergenza non disponibile."
            )
            .into());
        }
        self.mode = mode;
        Ok(())
    }
}

struct AppState {
    session: Mutex<Session>,
    engine: Arc<dyn PlatformEngine>,
    audio: Arc<AudioController>,
    monitor_available: AtomicBool,
    capture_protected: AtomicBool,
    hud: AtomicIsize,
    ui: mpsc::Sender<UiEvent>,
    overlay: mpsc::Sender<Overlay>,
    ctx: std::sync::OnceLock<egui::Context>,
    mic_level: AtomicU32,
    logs: Mutex<Vec<String>>,
    self_test: bool,
}

impl AppState {
    fn new(
        session: Session,
        ui: mpsc::Sender<UiEvent>,
        overlay: mpsc::Sender<Overlay>,
        self_test: bool,
    ) -> Shared {
        let logs = session.startup_error.iter().cloned().collect();
        Arc::new(AppState {
            session: Mutex::new(session),
            engine: host_engine(),
            audio: Arc::new(AudioController::new()),
            monitor_available: AtomicBool::new(false),
            capture_protected: AtomicBool::new(false),
            hud: AtomicIsize::new(0),
            ui,
            overlay,
            ctx: std::sync::OnceLock::new(),
            mic_level: AtomicU32::new(0),
            logs: Mutex::new(logs),
            self_test,
        })
    }
    fn send(&self, event: UiEvent) -> bool {
        let ok = self.ui.send(event).is_ok();
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
        ok
    }
    fn phase(&self, phase: AvatarState) {
        let _ = self.overlay.send(Overlay::Avatar(phase));
        self.send(UiEvent::Phase(phase));
    }
    fn mark(&self, mark: OverlayMark) {
        self.send(UiEvent::Mark(!matches!(mark, OverlayMark::Clear)));
        let _ = self.overlay.send(Overlay::Mark(mark));
    }
    fn log(&self, line: String) {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            % 86_400_000;
        let line = format!(
            "[{:02}:{:02}:{:02}.{:03}Z] {}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000,
            line.chars().take(1024).collect::<String>()
        );
        {
            let mut list = self.logs.lock().unwrap();
            if list.len() >= 200 {
                list.remove(0);
            }
            list.push(line);
        }
    }

    fn error(&self, message: String) {
        self.log(tr_format!("Error · {message}", "Errore · {message}"));
        self.send(UiEvent::Notify(message, true));
    }

    fn operational(&self) -> Result<(), String> {
        if self.self_test {
            return Err(tr!("Diagnostics in progress", "Diagnostica in corso").into());
        }
        Ok(())
    }
}

struct StatusSnapshot {
    mode: Mode,
    busy: bool,
    live_active: bool,
    ptt_active: bool,
    monitor_available: bool,
    private_app: Option<String>,
    private_pid: Option<u32>,
    config: KestrelConfig,
    has_gemini_key: bool,
    has_openai_key: bool,
    logs: Vec<String>,
    startup_error: Option<String>,
    setup_required: bool,
    ptt_available: bool,
}

struct SaveSettingsPayload {
    config: KestrelConfig,
    gemini_api_key: Option<String>,
    openai_compat_api_key: Option<String>,
}

fn get_status(state: &Shared) -> StatusSnapshot {
    let s = state.session.lock().unwrap();
    StatusSnapshot {
        mode: s.mode,
        busy: s.active.is_some(),
        live_active: s.active.as_ref().is_some_and(Active::live),
        ptt_active: s.active.as_ref().is_some_and(Active::recording),
        monitor_available: state.monitor_available.load(Ordering::Acquire),
        private_app: s.target.as_ref().map(|(_, n)| n.clone()),
        private_pid: s.target.as_ref().map(|(id, _)| id.pid),
        config: s.config.clone(),
        has_gemini_key: !s.secrets.gemini_api_key.is_empty(),
        has_openai_key: !s.secrets.openai_compat_api_key.is_empty(),
        logs: state.logs.lock().unwrap().clone(),
        startup_error: s.startup_error.clone(),
        setup_required: s.setup_required,
        ptt_available: s.ptt_available(),
    }
}

fn set_mode(state: &Shared, mode: Mode) -> Result<Mode, String> {
    state
        .session
        .lock()
        .unwrap()
        .set_mode(mode, state.monitor_available.load(Ordering::Acquire))?;
    Ok(mode)
}

fn list_displays(state: &Shared) -> Vec<DisplayInfo> {
    state.engine.displays()
}

#[derive(Clone)]
struct PrivateWindow {
    pid: u32,
    start_time: String,
    exe_name: String,
    title: String,
    sensitive: bool,
}

fn available(w: &WindowSummary) -> bool {
    w.pid != 0
        && w.pid != std::process::id()
        && w.start_time != 0
        && !w.exe_name.is_empty()
        && !w.sensitive
        && !is_sensitive_exe(&w.exe_name)
}

async fn list_windows(state: &Shared) -> Result<Vec<PrivateWindow>, String> {
    if state.self_test {
        return Ok(Vec::new());
    }
    let engine = state.engine.clone();
    tokio::task::spawn_blocking(move || {
        engine
            .windows()
            .into_iter()
            .filter(available)
            .map(|w| PrivateWindow {
                pid: w.pid,
                start_time: w.start_time.to_string(),
                exe_name: w.exe_name,
                title: w.title,
                sensitive: false,
            })
            .collect()
    })
    .await
    .map_err(|_| tr!("Could not list windows", "Impossibile elencare le finestre").into())
}

fn resolve_target(
    windows: Vec<WindowSummary>,
    pid: u32,
    time: &str,
) -> Result<(ProcessIdentity, String), String> {
    let w = windows
        .into_iter()
        .find(|w| available(w) && w.pid == pid && w.start_time.to_string() == time)
        .ok_or(tr!(
            "The app is unavailable or has changed. Refresh the window list.",
            "App non disponibile o cambiata. Aggiorna l'elenco delle finestre."
        ))?;
    Ok((
        ProcessIdentity {
            pid,
            start_time: w.start_time,
        },
        w.exe_name,
    ))
}

async fn set_private_target(
    state: &Shared,
    pid: Option<u32>,
    start_time: Option<String>,
) -> Result<Option<String>, String> {
    state.operational()?;
    let target = match (pid, start_time) {
        (Some(pid), Some(time)) => {
            let engine = state.engine.clone();
            Some(
                tokio::task::spawn_blocking(move || resolve_target(engine.windows(), pid, &time))
                    .await
                    .map_err(|_| {
                        tr!(
                            "Could not select the app",
                            "Errore durante la selezione dell'app"
                        )
                    })??,
            )
        }
        (None, None) => None,
        _ => return Err(tr!("Incomplete app identity", "Identità dell'app incompleta").into()),
    };
    let name = target.as_ref().map(|(_, n)| n.clone());
    {
        let mut s = state.session.lock().unwrap();
        s.idle()?;
        s.target = target;
        // An authorization to operate in one app cannot follow a scope change.
        s.mode = Mode::DryRun;
    }
    state.mark(OverlayMark::Clear);
    Ok(name)
}

fn persist(
    state: &Shared,
    settings: impl FnOnce(&Session) -> Result<(KestrelConfig, KestrelSecrets), String>,
) -> Result<(), String> {
    state.operational()?;
    let (display, language_changed) = {
        let mut s = state.session.lock().unwrap();
        s.idle()?;
        let (cfg, secrets) = settings(&s)?;
        cfg.validate()?;
        if !state
            .engine
            .displays()
            .iter()
            .any(|d| d.id == cfg.display_id)
        {
            return Err(tr!(
                "Display unavailable. Choose another display.",
                "Schermo non disponibile. Seleziona un altro schermo."
            )
            .into());
        }
        config::save_settings(&cfg, &secrets)?;
        let language_changed = s.config.language != cfg.language;
        cfg.language.activate();
        s.secrets = secrets;
        s.mode = Mode::DryRun;
        s.config = cfg;
        s.startup_error = None;
        s.setup_required = providers::validate_planner(&s.config, &s.secrets).is_err();
        kestrel_platform::activate_ptt(s.ptt_available());
        (s.config.display_id, language_changed)
    };
    if language_changed {
        let _ = state.overlay.send(Overlay::Language);
    }
    state.mark(OverlayMark::Clear);
    state.send(UiEvent::SettingsChanged);
    if let Err(message) = desktop::position_overlay(state, display) {
        state.error(message);
    }
    state.log(tr!("Settings saved", "Impostazioni salvate").into());
    Ok(())
}

async fn save_settings(state: &Shared, payload: SaveSettingsPayload) -> Result<(), String> {
    persist(state, |s| {
        let secrets = s.secrets.updated(
            &s.config,
            &payload.config,
            payload.gemini_api_key,
            payload.openai_compat_api_key,
        )?;
        Ok((payload.config, secrets))
    })
}

async fn import_gemrouter(state: &Shared) -> Result<KestrelConfig, String> {
    state.operational()?;
    let (mut cfg, secrets) = config::import_gemrouter_dir(&config::default_gemrouter_dir())?;
    persist(state, |s| {
        cfg.language = s.config.language;
        cfg.stt_language.clone_from(&s.config.stt_language);
        cfg.microphone_device
            .clone_from(&s.config.microphone_device);
        Ok((cfg.clone(), secrets))
    })?;
    Ok(cfg)
}

async fn list_microphones(state: &Shared) -> Result<Vec<String>, String> {
    if state.self_test {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(AudioController::list_microphones)
        .await
        .map_err(|_| {
            tr!(
                "Could not list microphones",
                "Errore durante l'elenco dei microfoni"
            )
            .to_string()
        })?
}

async fn test_vision(state: &Shared) -> Result<u64, String> {
    state.operational()?;
    let (cfg, keys) = {
        let s = state.session.lock().unwrap();
        s.idle()?;
        (s.config.clone(), s.secrets.clone())
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        providers::routing::scope(tx, kestrel_brain::planner::test_vision(cfg, keys.clone())),
    )
    .await;
    while let Ok(kestrel_brain::planner::BrainEvent::Log(line)) = rx.try_recv() {
        state.log(redact(&line, &keys.extra_for_redaction()));
    }
    result.map_err(|_| {
        tr!(
            "The vision test timed out",
            "Tempo scaduto durante la prova visiva"
        )
    })?
}

async fn test_connection(state: &Shared) -> Result<Vec<String>, String> {
    state.operational()?;
    let (cfg, keys) = {
        let s = state.session.lock().unwrap();
        (s.config.clone(), s.secrets.clone())
    };
    providers::test_connection(&cfg, &keys)
        .await
        .map_err(|e| redact(&e, &keys.extra_for_redaction()))
}

fn main() {
    desktop::init_dpi();
    if let Err(e) = run() {
        if std::env::args_os().any(|a| a == "--self-test") {
            eprintln!("{e}");
            std::process::exit(1);
        }
        desktop::message(&e);
        std::process::exit(1);
    }
}
fn run() -> Result<(), String> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let self_test = std::env::args_os().any(|arg| arg == "--self-test");
    let mut session = Session::default();
    if !self_test {
        match config::load_or_init() {
            Ok((cfg, secrets)) => {
                session.setup_required = !config::config_path().is_file()
                    || providers::validate_planner(&cfg, &secrets).is_err();
                session.config = cfg;
                session.secrets = secrets;
            }
            Err(e) => {
                session.setup_required = true;
                session.startup_error = Some(tr_format!(
                    "Could not load configuration. Check your settings. {e}",
                    "Configurazione non caricata. Verifica le impostazioni. {e}"
                ))
            }
        }
    }
    session.config.language.activate();
    if !self_test && !desktop::first_instance() {
        return Ok(());
    }
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let _entered = runtime.enter();
    let (ui, events) = mpsc::channel();
    let (tx, tray) = mpsc::channel();
    let overlay = native::start(tx, self_test)?;
    let state = AppState::new(session, ui, overlay, self_test);
    let display = state.session.lock().unwrap().config.display_id;
    if let Err(e) = desktop::position_overlay(&state, display) {
        state.error(e);
    }
    let result = hud::run(state.clone(), events, tray);
    session::stop(&state);
    let _ = state.overlay.send(Overlay::Quit);
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_process_identity_is_revalidated_by_native_code() {
        let w = WindowSummary {
            pid: 42,
            hwnd: 10,
            start_time: 133123456789123457,
            exe_name: "test.exe".into(),
            title: "test".into(),
            rect: [0.; 4],
            sensitive: false,
        };
        let exact = w.start_time.to_string();
        assert_eq!(
            resolve_target(vec![w.clone()], 42, &exact)
                .unwrap()
                .0
                .start_time,
            w.start_time
        );
        assert!(resolve_target(vec![w.clone()], 42, "0").is_err());
        assert!(
            resolve_target(
                vec![w.clone()],
                42,
                &(w.start_time as f64 as u64).to_string()
            )
            .is_err()
        );
        assert!(
            resolve_target(
                vec![WindowSummary {
                    exe_name: "keepass.exe".into(),
                    ..w
                }],
                42,
                &exact
            )
            .is_err()
        );
    }

    #[test]
    fn acting_requires_monitor_and_background_requires_private_target() {
        let mut s = Session::default();
        assert!(s.set_mode(Mode::Drive, false).is_err());
        assert!(s.set_mode(Mode::Background, true).is_err());
        assert_eq!(s.mode, Mode::DryRun);
        assert!(s.set_mode(Mode::Guide, false).is_ok());
    }
}
