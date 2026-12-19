#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod session;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use kestrel_brain::{
    config::{self, KestrelConfig, KestrelSecrets},
    providers,
};
use kestrel_platform::{AudioController, PlatformEngine, host_engine, is_sensitive_exe};
use kestrel_protocol::{
    DisplayInfo, Mode, OverlayMark, ProcessIdentity, WindowSummary, tr, tr_format,
};
use kestrel_safety::redact::redact;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use desktop::{open_settings, resize_hud};
use session::{
    Active, respond_confirm, start_ptt, stop_all, stop_ptt, submit_text, test_microphone,
    test_speaker, toggle_live,
};

type Shared = Arc<AppState>;
type App<'a> = State<'a, Shared>;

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
    overlay_origin: Mutex<[i32; 2]>,
    logs: Mutex<Vec<String>>,
    self_test: bool,
}

impl AppState {
    fn log(&self, app: &AppHandle, line: String) {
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
            list.push(line.clone());
        }
        let _ = app.emit_to("settings", "kestrel:log", line);
    }

    fn error(&self, app: &AppHandle, message: String) {
        self.log(app, tr_format!("Error · {message}", "Errore · {message}"));
        let _ = app.emit_to("hud", "kestrel:error", message);
    }

    fn operational(&self) -> Result<(), String> {
        if self.self_test {
            return Err(tr!("Diagnostics in progress", "Diagnostica in corso").into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct StatusSnapshot {
    mode: Mode,
    busy: bool,
    live_active: bool,
    ptt_active: bool,
    monitor_available: bool,
    overlay_origin: [i32; 2],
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

#[derive(Deserialize)]
struct SaveSettingsPayload {
    config: KestrelConfig,
    gemini_api_key: Option<String>,
    openai_compat_api_key: Option<String>,
}

#[tauri::command]
fn get_status(state: App<'_>) -> StatusSnapshot {
    let s = state.session.lock().unwrap();
    StatusSnapshot {
        mode: s.mode,
        busy: s.active.is_some(),
        live_active: s.active.as_ref().is_some_and(Active::live),
        ptt_active: s.active.as_ref().is_some_and(Active::recording),
        monitor_available: state.monitor_available.load(Ordering::Acquire),
        overlay_origin: *state.overlay_origin.lock().unwrap(),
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

#[tauri::command]
fn set_mode(app: AppHandle, state: App<'_>, mode: Mode) -> Result<Mode, String> {
    state
        .session
        .lock()
        .unwrap()
        .set_mode(mode, state.monitor_available.load(Ordering::Acquire))?;
    let _ = app.emit("kestrel:mode", mode);
    Ok(mode)
}

#[tauri::command]
fn list_displays(state: App<'_>) -> Vec<DisplayInfo> {
    state.engine.displays()
}

#[derive(Serialize)]
struct PrivateWindow {
    pid: u32,
    start_time: String,
    exe_name: String,
    title: String,
    sensitive: bool,
    hwnd: isize,
}

fn available(w: &WindowSummary) -> bool {
    w.pid != 0
        && w.pid != std::process::id()
        && w.start_time != 0
        && !w.exe_name.is_empty()
        && !w.sensitive
        && !is_sensitive_exe(&w.exe_name)
}

#[tauri::command]
async fn list_windows(state: App<'_>) -> Result<Vec<PrivateWindow>, String> {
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
                hwnd: w.hwnd,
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

#[tauri::command]
async fn set_private_target(
    app: AppHandle,
    state: App<'_>,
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
    let _ = app.emit("kestrel:mode", Mode::DryRun);
    let _ = app.emit("kestrel:private-app", name.clone());
    let _ = app.emit("kestrel:overlay-mark", OverlayMark::Clear);
    Ok(name)
}

fn persist(
    app: &AppHandle,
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
    if language_changed && let Err(e) = desktop::refresh_language(app) {
        state.error(app, e.to_string());
    }
    let _ = app.emit("kestrel:mode", Mode::DryRun);
    let _ = app.emit("kestrel:settings-changed", ());
    let _ = app.emit("kestrel:overlay-mark", OverlayMark::Clear);
    if let Err(message) = desktop::position_overlay(app, state, display) {
        state.error(app, message);
    }
    state.log(app, tr!("Settings saved", "Impostazioni salvate").into());
    Ok(())
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    state: App<'_>,
    payload: SaveSettingsPayload,
) -> Result<(), String> {
    persist(&app, &state, |s| {
        let secrets = s.secrets.updated(
            &s.config,
            &payload.config,
            payload.gemini_api_key,
            payload.openai_compat_api_key,
        )?;
        Ok((payload.config, secrets))
    })
}

#[tauri::command]
async fn import_gemrouter(app: AppHandle, state: App<'_>) -> Result<KestrelConfig, String> {
    state.operational()?;
    let (mut cfg, secrets) = config::import_gemrouter_dir(&config::default_gemrouter_dir())?;
    persist(&app, &state, |s| {
        cfg.language = s.config.language;
        cfg.stt_language.clone_from(&s.config.stt_language);
        cfg.microphone_device
            .clone_from(&s.config.microphone_device);
        Ok((cfg.clone(), secrets))
    })?;
    Ok(cfg)
}

#[tauri::command]
async fn list_microphones(state: App<'_>) -> Result<Vec<String>, String> {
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

#[tauri::command]
async fn test_vision(app: AppHandle, state: App<'_>) -> Result<u64, String> {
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
        state.log(&app, redact(&line, &keys.extra_for_redaction()));
    }
    result.map_err(|_| {
        tr!(
            "The vision test timed out",
            "Tempo scaduto durante la prova visiva"
        )
    })?
}

#[tauri::command]
async fn test_connection(state: App<'_>) -> Result<Vec<String>, String> {
    state.operational()?;
    let (cfg, keys) = {
        let s = state.session.lock().unwrap();
        (s.config.clone(), s.secrets.clone())
    };
    providers::test_connection(&cfg, &keys)
        .await
        .map_err(|e| redact(&e, &keys.extra_for_redaction()))
}

#[tauri::command]
fn clear_overlay(app: AppHandle) {
    let _ = app.emit("kestrel:overlay-mark", OverlayMark::Clear);
}

fn main() {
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
        return;
    }
    let logs = session.startup_error.iter().cloned().collect();
    let state = Arc::new(AppState {
        session: Mutex::new(session),
        engine: host_engine(),
        audio: Arc::new(AudioController::new()),
        monitor_available: AtomicBool::new(false),
        capture_protected: AtomicBool::new(false),
        overlay_origin: Mutex::new([0, 0]),
        logs: Mutex::new(logs),
        self_test,
    });
    let result = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_status,
            set_mode,
            list_displays,
            list_windows,
            set_private_target,
            save_settings,
            import_gemrouter,
            test_connection,
            test_vision,
            test_microphone,
            list_microphones,
            test_speaker,
            respond_confirm,
            stop_all,
            clear_overlay,
            open_settings,
            resize_hud,
            submit_text,
            toggle_live,
            start_ptt,
            stop_ptt,
        ])
        .setup(|app| desktop::setup(app.handle(), app.state::<Shared>().inner().clone()))
        .run(tauri::generate_context!());
    if let Err(e) = result {
        if !self_test {
            desktop::message(&tr_format!(
                "Kestrel could not start. Check WebView2.\n{e}",
                "Avvio non riuscito. Verifica WebView2.\n{e}"
            ));
        }
        eprintln!("{e}");
        std::process::exit(1);
    }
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
