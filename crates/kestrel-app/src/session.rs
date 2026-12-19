//! One session owns the microphone, desktop and confirmation channel until
//! cleanup finishes. Cancellation flags are never reused across sessions.
use super::*;
use futures_util::FutureExt;
use kestrel_brain::planner::{BrainEvent, ConfirmResponder, run_task};
use kestrel_brain::providers::{gemini_live, stt};
use kestrel_protocol::{AvatarState, ConfirmRequest};
use std::panic::AssertUnwindSafe;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

pub(super) struct Active {
    kill: Arc<AtomicBool>,
    cancel: Option<oneshot::Sender<()>>,
    end_recording: Option<oneshot::Sender<()>>,
    live_text: Option<mpsc::Sender<String>>,
    prompt: Option<(String, oneshot::Sender<bool>)>,
}

impl Active {
    fn new() -> (Self, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        (
            Self {
                kill: Arc::new(AtomicBool::new(false)),
                cancel: Some(tx),
                end_recording: None,
                live_text: None,
                prompt: None,
            },
            rx,
        )
    }
    pub(super) fn live(&self) -> bool {
        self.live_text.is_some()
    }
    pub(super) fn recording(&self) -> bool {
        self.end_recording.is_some()
    }

    fn stop(&mut self) {
        self.kill.store(true, Ordering::SeqCst);
        if let Some(tx) = self.cancel.take() {
            let _ = tx.send(());
        }
    }

    fn answer(&mut self, id: &str, approved: bool) -> Result<(), String> {
        if self.kill.load(Ordering::SeqCst) || self.prompt.as_ref().is_none_or(|(key, _)| key != id)
        {
            return Err(tr!(
                "This confirmation is no longer valid",
                "Conferma non più valida"
            )
            .into());
        }
        let (_, tx) = self.prompt.take().unwrap();
        tx.send(approved)
            .map_err(|_| tr!("Confirmation expired", "Conferma scaduta").into())
    }
}

fn confirm(app: AppHandle, state: Shared) -> ConfirmResponder {
    Arc::new(move |proposal| {
        let state = state.clone();
        let app = app.clone();
        Box::pin(async move {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let (tx, rx) = oneshot::channel();
            {
                let mut s = state.session.lock().unwrap();
                let Some(active) = &mut s.active else {
                    return false;
                };
                if active.prompt.is_some() || active.kill.load(Ordering::SeqCst) {
                    return false;
                }
                active.prompt = Some((id.clone(), tx));
            }
            let request = ConfirmRequest {
                id: id.clone(),
                command: proposal.command,
                reason: proposal.reason,
                risk: proposal.risk,
                countdown_s: 60,
            };
            let shown = app.get_webview_window("hud").is_some_and(|w| {
                if let Some(path) = proposal.pointer_path {
                    // The model sees through capture-excluded windows.
                    // Move the card before consent, never race the click
                    // against the WebView shrinking after consent.
                    let _ = desktop::prepare_confirmation(&w, path);
                }
                w.show().is_ok()
            }) && app
                .emit_to("hud", "kestrel:confirm-request", request)
                .is_ok();
            let approved = shown
                && matches!(
                    tokio::time::timeout(Duration::from_secs(60), rx).await,
                    Ok(Ok(true))
                );
            if let Some(active) = &mut state.session.lock().unwrap().active {
                active.prompt = None;
            }
            let _ = app.emit_to("hud", "kestrel:confirm-closed", id);
            approved
        })
    })
}

#[tauri::command]
pub(super) fn respond_confirm(state: App<'_>, id: String, approved: bool) -> Result<(), String> {
    let mut s = state.session.lock().unwrap();
    s.active
        .as_mut()
        .ok_or(tr!("Task ended", "Attività terminata"))?
        .answer(&id, approved)
}

pub(super) fn stop(app: &AppHandle, state: &Shared) {
    {
        let mut s = state.session.lock().unwrap();
        if let Some(active) = &mut s.active {
            active.stop();
        }
    }
    state.audio.stop_mic();
    state.audio.clear_speaker();
    state.engine.release_all();
    let _ = app.emit("kestrel:avatar-state", AvatarState::Paused);
    let _ = app.emit("kestrel:overlay-mark", OverlayMark::Clear);
}

#[tauri::command]
pub(super) fn stop_all(app: AppHandle, state: App<'_>) {
    stop(&app, &state);
}

pub(super) fn takeover(app: &AppHandle, state: &Shared) {
    let driving = {
        let s = state.session.lock().unwrap();
        s.mode == Mode::Drive && s.active.as_ref().is_some_and(|a| !a.recording())
    };
    if driving {
        stop(app, state);
        let _ = app.emit_to(
            "hud",
            "kestrel:say",
            tr!(
                "You have taken back control",
                "Controllo ripreso dall'utente"
            ),
        );
    }
}

#[tauri::command]
pub(super) fn submit_text(app: AppHandle, state: App<'_>, text: String) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() || text.len() > 16_384 {
        return Err(tr!(
            "Enter a request of up to 16 KB.",
            "Inserisci una richiesta di massimo 16 KB."
        )
        .into());
    }
    if let Some(tx) = state
        .session
        .lock()
        .unwrap()
        .active
        .as_ref()
        .and_then(|a| a.live_text.as_ref())
    {
        return tx.try_send(text.into()).map_err(|_| {
            tr!(
                "The Live session is closed or busy",
                "Sessione Live chiusa o occupata"
            )
            .into()
        });
    }
    launch(&app, &state, Input::Text(text.into()))
}

#[tauri::command]
pub(super) fn toggle_live(app: AppHandle, state: App<'_>) -> Result<bool, String> {
    if state
        .session
        .lock()
        .unwrap()
        .active
        .as_ref()
        .is_some_and(Active::live)
    {
        stop(&app, &state);
        return Ok(false);
    }
    launch(&app, &state, Input::Live)?;
    Ok(true)
}

#[tauri::command]
pub(super) fn start_ptt(app: AppHandle, state: App<'_>) -> Result<(), String> {
    begin_ptt(&app, &state)
}

pub(super) fn begin_ptt(app: &AppHandle, state: &Shared) -> Result<(), String> {
    launch(app, state, Input::Voice)
}

#[tauri::command]
pub(super) fn stop_ptt(state: App<'_>) {
    end_ptt(&state);
}

pub(super) fn end_ptt(state: &Shared) {
    let mut s = state.session.lock().unwrap();
    if let Some(tx) = s.active.as_mut().and_then(|a| a.end_recording.take()) {
        let _ = tx.send(());
    }
}

// Device checks share the session's stop channel. No provider, clipboard,
// desktop capture or transcription ever runs during a local audio check.
struct DeviceCheck<'a> {
    app: &'a AppHandle,
    state: &'a Shared,
}

impl Drop for DeviceCheck<'_> {
    fn drop(&mut self) {
        self.state.audio.stop_mic();
        self.state.audio.clear_speaker();
        let _ = self.app.emit("kestrel:busy", false);
        self.state.session.lock().unwrap().active = None;
    }
}

async fn check_device<T>(
    app: &AppHandle,
    state: &Shared,
    check: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    state.operational()?;
    let (active, mut cancel) = Active::new();
    {
        let mut s = state.session.lock().unwrap();
        s.idle()?;
        s.active = Some(active);
    }
    let _guard = DeviceCheck { app, state };
    let _ = app.emit("kestrel:busy", true);
    tokio::select! {
        biased;
        _ = &mut cancel => Err(tr!("Test stopped", "Prova interrotta").into()),
        result = tokio::time::timeout(Duration::from_secs(9),check) =>
            result.map_err(|_|tr!("The device is not responding", "Il dispositivo non risponde").to_string())?,
    }
}

#[tauri::command]
pub(super) async fn test_speaker(app: AppHandle, state: App<'_>) -> Result<(), String> {
    check_device(&app, &state, state.audio.test_speaker()).await
}

#[tauri::command]
pub(super) async fn test_microphone(
    app: AppHandle,
    state: App<'_>,
    device: Option<String>,
) -> Result<f32, String> {
    let probe = async {
        let (pcm_tx, mut pcm) = mpsc::channel(24);
        let (level_tx, _levels) = mpsc::channel(1);
        let device = device.unwrap_or_else(|| {
            state
                .session
                .lock()
                .unwrap()
                .config
                .microphone_device
                .clone()
        });
        if device.len() > 1024 || device.chars().any(char::is_control) {
            return Err(tr!("Invalid microphone", "Microfono non valido").into());
        }
        state.audio.start_mic(&device, pcm_tx, level_tx)?;
        let deadline = tokio::time::sleep(Duration::from_secs(3));
        tokio::pin!(deadline);
        let mut peak = 0u16;
        let mut window_peak = 0u16;
        let mut tick = tokio::time::interval(Duration::from_millis(80));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut count = 0usize;
        loop {
            tokio::select! {
                biased;
                _ = &mut deadline => break,
                _ = tick.tick() => {
                    let _ = app.emit_to("settings","kestrel:microphone-meter", f32::from(window_peak) / 32768.);
                    window_peak = 0;
                }
                data = pcm.recv() => {
                    let chunk = data.ok_or(tr!("Microphone disconnected", "Microfono disconnesso"))?;
                    count += chunk.len();
                    window_peak = window_peak.max(chunk.into_iter().map(i16::unsigned_abs).max().unwrap_or_default());
                    peak = peak.max(window_peak);
                }
            }
        }
        if count < 16000 {
            return Err(tr!(
                "Insufficient audio. Check the selected microphone.",
                "Audio insufficiente. Verifica il microfono selezionato."
            )
            .into());
        }
        Ok(f32::from(peak) / 32768.)
    };
    check_device(&app, &state, probe).await
}

enum Input {
    Text(String),
    Voice,
    Live,
}
enum Work {
    Text(String),
    Voice(oneshot::Receiver<()>),
    Live(mpsc::Receiver<String>),
}

struct Run {
    app: AppHandle,
    state: Shared,
    cfg: KestrelConfig,
    keys: KestrelSecrets,
    mode: Mode,
    target: Option<(ProcessIdentity, String)>,
    kill: Arc<AtomicBool>,
}

fn launch(app: &AppHandle, state: &Shared, input: Input) -> Result<(), String> {
    state.operational()?;
    let (mut active, cancel) = Active::new();
    let mut s = state.session.lock().unwrap();
    s.idle()?;
    if let Some(message) = &s.startup_error {
        return Err(message.clone());
    }
    if !state.capture_protected.load(Ordering::Acquire) {
        return Err(tr!(
            "Windows did not exclude Kestrel windows from capture. Close and restart the app.",
            "Windows non ha escluso le finestre di Kestrel dalla cattura. Chiudi e riavvia l'app."
        )
        .into());
    }
    if !s.mode.posts_nothing() && !state.monitor_available.load(Ordering::Acquire) {
        return Err(tr!(
            "Emergency stop unavailable",
            "Arresto di emergenza non disponibile"
        )
        .into());
    }
    s.config.validate()?;
    if !matches!(input, Input::Live) {
        providers::validate_planner(&s.config, &s.secrets)?;
    }
    let work = match input {
        Input::Text(text) => Work::Text(text),
        Input::Voice => {
            stt::validate(&s.config, &s.secrets)?;
            let (tx, rx) = oneshot::channel();
            active.end_recording = Some(tx);
            Work::Voice(rx)
        }
        Input::Live => {
            let (tx, rx) = mpsc::channel(16);
            active.live_text = Some(tx);
            Work::Live(rx)
        }
    };
    let run = Run {
        app: app.clone(),
        state: state.clone(),
        cfg: s.config.clone(),
        keys: s.secrets.clone(),
        mode: s.mode,
        target: s.target.clone(),
        kill: active.kill.clone(),
    };
    let live = active.live();
    s.active = Some(active);
    drop(s);
    if run.mode == Mode::Drive
        && let Some(settings) = app.get_webview_window("settings")
        && settings.is_visible().unwrap_or(false)
    {
        // Hide, without closing or reloading the user's draft.
        let _ = settings.hide();
    }
    if let Some(hud) = app.get_webview_window("hud") {
        let _ = hud.set_always_on_top(true);
    }
    let _ = app.emit("kestrel:busy", true);
    if live {
        let _ = app.emit("kestrel:live-state", true);
    }
    tauri::async_runtime::spawn(async move {
        let result = AssertUnwindSafe(run.process(work, cancel))
            .catch_unwind()
            .await
            .unwrap_or_else(|_| {
                Err(tr!(
                    "Internal error. Task stopped.",
                    "Errore interno. Attività interrotta."
                )
                .into())
            });
        run.finish(result);
    });
    Ok(())
}

impl Run {
    async fn record(&self, mut end: oneshot::Receiver<()>) -> Result<String, String> {
        let (pcm_tx, mut pcm) = mpsc::channel(128);
        let (lvl_tx, mut levels) = mpsc::channel(8);
        if end.try_recv().is_ok() {
            return Err(tr!(
                "Hold the microphone button to speak.",
                "Tieni premuto il microfono per parlare."
            )
            .into());
        }
        self.state
            .audio
            .start_mic(&self.cfg.microphone_device, pcm_tx, lvl_tx)?;
        let _ = self.app.emit("kestrel:ptt", true);
        let _ = self
            .app
            .emit("kestrel:avatar-state", AvatarState::Listening);
        let mut samples = Vec::with_capacity(16_000 * 10);
        let limit = tokio::time::sleep(Duration::from_secs(60));
        tokio::pin!(limit);
        loop {
            tokio::select! {
                biased;
                _ = &mut end => break,
                _ = &mut limit => return Err(tr!("Recording stopped after 60 seconds.", "Registrazione interrotta dopo 60 secondi.").into()),
                chunk = pcm.recv() => {
                    let chunk = chunk.ok_or(tr!("Microphone disconnected", "Microfono disconnesso"))?;
                    if samples.len()+chunk.len() > 16_000*60 { return Err(tr!("Recording too long.", "Registrazione troppo lunga.").into()); }
                    samples.extend(chunk);
                }
                Some(level) = levels.recv() => { let _ = self.app.emit_to("overlay","kestrel:mic-level",level); }
            }
        }
        self.state.audio.stop_mic();
        let _ = self.app.emit("kestrel:ptt", false);
        if samples.len() < 1600 {
            return Err(tr!(
                "Hold the microphone button to speak.",
                "Tieni premuto il microfono per parlare."
            )
            .into());
        }
        if samples.iter().all(|&s| s == 0) {
            return Err(tr!("The microphone is silent. Choose an input in Models and voice, test it and save your selection.", "Il microfono invia solo silenzio. In Modelli e voce scegli un ingresso, provalo e salva la scelta.").into());
        }
        let _ = self.app.emit("kestrel:avatar-state", AvatarState::Thinking);
        let text = stt::transcribe_pcm16(&self.cfg, &self.keys, &samples).await?;
        let _ = self.app.emit_to(
            "hud",
            "kestrel:transcript",
            redact(&text, &self.keys.extra_for_redaction()),
        );
        Ok(text)
    }

    async fn work(&self, work: Work, tx: mpsc::UnboundedSender<BrainEvent>) -> Result<(), String> {
        if self.kill.load(Ordering::SeqCst) {
            return Ok(());
        }
        let responder = confirm(self.app.clone(), self.state.clone());
        let (target, name) = self.target.clone().unzip();
        let text = match work {
            Work::Text(text) => text,
            Work::Voice(end) => self.record(end).await?,
            Work::Live(rx) => {
                let (_keep, stop) = mpsc::channel(1);
                return gemini_live::run_live_session(
                    self.cfg.clone(),
                    self.keys.clone(),
                    self.mode,
                    target,
                    self.state.engine.clone(),
                    self.state.audio.clone(),
                    self.kill.clone(),
                    stop,
                    rx,
                    tx,
                    responder,
                )
                .await;
            }
        };
        run_task(
            text,
            self.cfg.clone(),
            self.keys.clone(),
            self.mode,
            target,
            name,
            self.state.engine.clone(),
            self.kill.clone(),
            tx,
            responder,
        )
        .await
        .map(|_| ())
    }

    async fn process(&self, work: Work, mut cancel: oneshot::Receiver<()>) -> Result<(), String> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let channel = match &work {
            Work::Text(_) => tr!("Text", "Testo"),
            Work::Voice(_) => tr!("Microphone", "Microfono"),
            Work::Live(_) => "Live",
        };
        self.forward(BrainEvent::Log(format!(
            "{channel} · {}",
            self.mode.as_str()
        )));
        let app = self.app.clone();
        let job = kestrel_brain::with_pointer_guard(
            move |path| {
                let hud = app
                    .get_webview_window("hud")
                    .ok_or(tr!("Bar unavailable", "Barra non disponibile"))?;
                desktop::prepare_confirmation(&hud, path).map_err(|_| {
                    tr!(
                        "Could not move the bar away from the target",
                        "Impossibile liberare il bersaglio"
                    )
                    .into()
                })
            },
            providers::routing::scope(tx.clone(), self.work(work, tx)),
        );
        tokio::pin!(job);
        loop {
            tokio::select! {
                biased;
                _ = &mut cancel => return Ok(()),
                result = &mut job => {
                    while let Ok(event) = rx.try_recv() { self.forward(event); }
                    return result;
                }
                Some(event) = rx.recv() => self.forward(event),
            }
        }
    }

    fn forward(&self, event: BrainEvent) {
        if self.kill.load(Ordering::SeqCst) {
            return;
        }
        let app = &self.app;
        let clean = |s: &str| redact(s, &self.keys.extra_for_redaction());
        let _ = match event {
            BrainEvent::Avatar(v) => app.emit("kestrel:avatar-state", v),
            BrainEvent::AvatarTarget { x, y } => app.emit_to(
                "overlay",
                "kestrel:avatar-target",
                serde_json::json!({"x":x,"y":y}),
            ),
            BrainEvent::MicLevel(v) => app.emit_to("overlay", "kestrel:mic-level", v),
            BrainEvent::Mark(v) => app.emit("kestrel:overlay-mark", v),
            BrainEvent::Say(text) => app.emit_to("hud", "kestrel:say", clean(&text)),
            BrainEvent::Done(text) => app.emit_to("hud", "kestrel:done", clean(&text)),
            BrainEvent::Log(line) => {
                self.state.log(app, clean(&line));
                Ok(())
            }
            BrainEvent::Error(message) => {
                self.state.error(app, clean(&message));
                Ok(())
            }
        };
    }

    fn finish(&self, result: Result<(), String>) {
        let app = &self.app;
        self.state.audio.stop_mic();
        self.state.audio.clear_speaker();
        if !self.mode.posts_nothing() {
            self.state.engine.release_all();
            if self.cfg.clear_clipboard_on_exit
                && let Err(e) = self.state.engine.clear_clipboard()
            {
                self.state.log(
                    app,
                    tr_format!(
                        "Could not clear the clipboard · {e}",
                        "Pulizia appunti non riuscita · {e}"
                    ),
                );
            }
        }
        // Keep ownership through cleanup so a stale worker can never clear
        // a newer session's microphone, confirmation or UI state.
        // Never hold the session lock while emitting to a WebView. The main
        // thread can be synchronously servicing an IPC request for this lock.
        let (prompt, stopped, live) = {
            let mut s = self.state.session.lock().unwrap();
            let Some(active) = s.active.as_mut() else {
                return;
            };
            (active.prompt.take(), active.cancel.is_none(), active.live())
        };
        if let Some((id, _)) = prompt {
            let _ = app.emit_to("hud", "kestrel:confirm-closed", id);
        }
        if stopped {
            let _ = app.emit("kestrel:avatar-state", AvatarState::Paused);
        } else if let Err(e) = result {
            self.state
                .error(app, redact(&e, &self.keys.extra_for_redaction()));
            let _ = app.emit("kestrel:avatar-state", AvatarState::Error);
        } else if live {
            let _ = app.emit("kestrel:avatar-state", AvatarState::Idle);
        }
        let _ = app.emit("kestrel:ptt", false);
        let _ = app.emit("kestrel:live-state", false);
        let _ = app.emit_to("overlay", "kestrel:mic-level", 0.0);
        let _ = app.emit("kestrel:busy", false);
        self.state.session.lock().unwrap().active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_is_sticky_and_cannot_approve_or_overlap_a_pending_task() {
        let (mut active, mut cancel) = Active::new();
        let (tx, mut rx) = oneshot::channel();
        active.prompt = Some(("one".into(), tx));
        assert!(active.answer("stale", true).is_err());
        let old = active.kill.clone();
        active.stop();
        assert!(cancel.try_recv().is_ok());
        assert!(active.answer("one", true).is_err());
        assert!(rx.try_recv().is_err());
        let mut s = Session {
            active: Some(active),
            ..Default::default()
        };
        assert!(s.set_mode(Mode::Guide, true).is_err());
        assert!(s.idle().is_err());
        s.active = None;
        assert!(s.idle().is_ok());
        let (next, _) = Active::new();
        assert!(!next.kill.load(Ordering::SeqCst));
        assert!(old.load(Ordering::SeqCst));
    }
}
