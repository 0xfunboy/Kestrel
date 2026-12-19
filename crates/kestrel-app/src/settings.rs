//! Native settings. Drafts are local to the window. Only Save and the explicitly
//! confirmed GemRouter import replace the running configuration.
mod connection;
mod form;
mod models;
mod panels;
mod privacy;
#[cfg(test)]
mod tests;
mod widgets;

use super::{
    KestrelConfig, PrivateWindow, SaveSettingsPayload, Shared, StatusSnapshot, get_status,
    import_gemrouter, list_displays, list_microphones, list_windows, save_settings,
    set_private_target, test_connection, test_microphone, test_speaker, test_vision,
};
use egui::{Color32, Context, RichText, Ui};
use form::Draft;
use kestrel_protocol::{DisplayInfo, Language, tr, tr_format};
use std::{
    collections::HashSet,
    sync::{atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use widgets::*;

pub(super) fn visible_text(s: &str) -> String {
    widgets::visible(s)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Page {
    Connection,
    Models,
    Privacy,
    Activity,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Connection => tr!("Connection", "Connessione"),
            Self::Models => tr!("Models and voice", "Modelli e voce"),
            Self::Privacy => tr!("Screen and privacy", "Schermo e privacy"),
            Self::Activity => tr!("Activity", "Attività"),
        }
    }

    fn refresh(self) -> Option<Job> {
        match self {
            Self::Models => Some(Job::Devices),
            Self::Privacy => Some(Job::Windows),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Save,
    Import,
    Catalog,
    Vision,
    Devices,
    Microphone,
    Speakers,
    Windows,
    SetApp,
    ClearApp,
}

impl Job {
    fn label(self) -> &'static str {
        match self {
            Self::Save => tr!("Saving…", "Salvataggio…"),
            Self::Import => tr!("Importing…", "Importazione…"),
            Self::Catalog => tr!(
                "Reading the model catalog…",
                "Lettura del catalogo modelli…"
            ),
            Self::Vision => tr!(
                "Testing the model with a sample image…",
                "Verifica con un'immagine di esempio…"
            ),
            Self::Devices => tr!("Finding microphones…", "Ricerca dei microfoni…"),
            Self::Microphone => tr!("Speak for 3 seconds…", "Parla per 3 secondi…"),
            Self::Speakers => tr!("Playing test tone…", "Riproduzione del suono di prova…"),
            Self::Windows => tr!(
                "Finding visible windows…",
                "Ricerca delle finestre visibili…"
            ),
            Self::SetApp | Self::ClearApp => {
                tr!("Updating private app…", "Aggiornamento app privata…")
            }
        }
    }
}

enum Update {
    Saved,
    Imported,
    Catalog(Vec<String>),
    Vision(u64),
    Devices(Vec<String>),
    Peak(f32),
    Speakers,
    Windows(Vec<DisplayInfo>, Vec<PrivateWindow>),
    Target(bool),
}

struct Pending {
    job: Job,
    result: mpsc::Receiver<Result<Update, String>>,
}

pub(super) struct Settings {
    status: StatusSnapshot,
    refreshed: Instant,
    form: Draft,
    page: Page,
    request: Option<Job>,
    pending: Option<Pending>,
    notice: Option<(Color32, String)>,
    confirm_import: bool,
    devices: Option<Vec<String>>,
    peak: Option<f32>,
    displays: Vec<DisplayInfo>,
    windows: Vec<PrivateWindow>,
    selected_window: Option<usize>,
    catalog: Vec<String>,
    selected_model: usize,
    hidden: bool,
    edit_epoch: u64,
}

impl Settings {
    pub(super) fn new(state: &Shared) -> Self {
        Self::from_status(get_status(state))
    }

    fn from_status(status: StatusSnapshot) -> Self {
        Self {
            form: Draft::new(&status.config),
            status,
            refreshed: Instant::now(),
            page: Page::Connection,
            pending: None,
            request: None,
            notice: None,
            confirm_import: false,
            devices: None,
            peak: None,
            displays: Vec::new(),
            windows: Vec::new(),
            selected_window: None,
            catalog: Vec::new(),
            selected_model: 0,
            hidden: false,
            edit_epoch: 0,
        }
    }

    pub(super) fn show_models(&mut self) {
        self.navigate(Page::Models);
    }

    pub(super) fn hide(&mut self) {
        if self.hidden {
            return;
        }
        self.hidden = true;
        self.status.logs.clear();
        self.confirm_import = false;
        self.windows.clear();
        self.selected_window = None;
        self.request = None;
        if self
            .pending
            .as_ref()
            .is_some_and(|p| matches!(p.job, Job::Windows | Job::Devices))
        {
            self.pending = None;
        }
        if !self.form.gemini.value.is_empty() || !self.form.compatible.value.is_empty() {
            self.notice = Some((
                WARN,
                tr!(
                    "New keys cleared. Enter them again before saving.",
                    "Nuove chiavi rimosse. Reinseriscile prima di salvare."
                )
                .into(),
            ));
        }
        self.form.gemini.clear();
        self.form.compatible.clear();
        self.edit_epoch += 1;
    }

    fn navigate(&mut self, page: Page) {
        if self.page != page && self.pending.is_none() {
            self.page = page;
            self.windows.clear();
            self.selected_window = None;
            self.notice = None;
            self.request = page.refresh();
        }
    }

    fn restore(&mut self) {
        self.form = Draft::new(&self.status.config);
        self.catalog.clear();
        self.peak = None;
        // A discarded draft must not reappear via Ctrl+Z on a replacement field.
        self.edit_epoch += 1;
    }

    fn dirty(&self) -> bool {
        self.status.startup_error.is_some() || self.form.changed(&self.status.config)
    }

    fn begin(&mut self, ctx: &Context, state: &Shared, job: Job) {
        let payload = (job == Job::Save).then(|| self.form.payload());
        let target = self
            .selected_window
            .and_then(|i| self.windows.get(i))
            .map(|w| (w.pid, w.start_time.clone()));
        let mic = self.form.cfg.microphone_device.clone();
        let (tx, result) = mpsc::channel();
        self.pending = Some(Pending { job, result });
        self.notice = None;
        let ctx = ctx.clone();
        let state = state.clone();
        tokio::spawn(async move {
            let outcome = async {
                let state = &state;
                match job {
                    Job::Save => {
                        save_settings(state, payload.expect("save payload")).await?;
                        Ok(Update::Saved)
                    }
                    Job::Import => import_gemrouter(state).await.map(|_| Update::Imported),
                    Job::Catalog => test_connection(state).await.map(Update::Catalog),
                    Job::Vision => test_vision(state).await.map(Update::Vision),
                    Job::Devices => list_microphones(state).await.map(Update::Devices),
                    Job::Microphone => test_microphone(state, Some(mic)).await.map(Update::Peak),
                    Job::Speakers => test_speaker(state).await.map(|_| Update::Speakers),
                    Job::Windows => {
                        let displays = list_displays(state);
                        Ok(Update::Windows(displays, list_windows(state).await?))
                    }
                    Job::SetApp => {
                        let (pid, time) =
                            target.ok_or(tr!("Choose an app first.", "Scegli prima un’app."))?;
                        set_private_target(state, Some(pid), Some(time)).await?;
                        Ok(Update::Target(true))
                    }
                    Job::ClearApp => {
                        set_private_target(state, None, None).await?;
                        Ok(Update::Target(false))
                    }
                }
            }
            .await;
            let _ = tx.send(outcome);
            ctx.request_repaint();
        });
    }

    fn finish(&mut self, update: Result<Update, String>) {
        let outcome = match update {
            Err(message) => (ERROR, visible(&message)),
            Ok(Update::Saved) => {
                self.restore();
                (
                    GOOD,
                    tr!(
                        "Settings saved. Mode reset to Dry-Run.",
                        "Impostazioni salvate. Modalità ripristinata a Dry-Run."
                    )
                    .into(),
                )
            }
            Ok(Update::Imported) => {
                self.restore();
                (
                    WARN,
                    tr!(
                        "GemRouter profile imported. Cloud enabled.",
                        "Profilo GemRouter importato. Cloud abilitato."
                    )
                    .into(),
                )
            }
            Ok(Update::Devices(list)) => {
                self.devices = Some(list);
                return;
            }
            Ok(Update::Windows(displays, mut windows)) => {
                self.displays = displays;
                let mut seen = HashSet::new();
                windows.retain(|w| {
                    !w.sensitive
                        && w.pid != 0
                        && !w.start_time.is_empty()
                        && w.start_time != "0"
                        && seen.insert(w.pid)
                });
                self.windows = windows;
                self.selected_window = None;
                return;
            }
            Ok(Update::Target(private)) => {
                self.selected_window = None;
                if private {
                    (
                        GOOD,
                        tr!(
                            "Private app set for this session. Dry-Run is active.",
                            "App privata impostata per la sessione. Dry-Run attivo."
                        )
                        .into(),
                    )
                } else {
                    (
                        WARN,
                        tr!(
                            "Capture now includes the entire display. Dry-Run is active.",
                            "La cattura interessa ora lo schermo intero. Dry-Run attivo."
                        )
                        .into(),
                    )
                }
            }
            Ok(Update::Catalog(list)) => {
                self.catalog = list;
                let id = self
                    .status
                    .config
                    .planner()
                    .split_once(':')
                    .map_or("", |(_, id)| id);
                let found = self.catalog.iter().position(|name| {
                    name.trim_start_matches("models/") == id.trim_start_matches("models/")
                });
                self.selected_model = found.unwrap_or(0);
                if self.catalog.is_empty() {
                    (
                        WARN,
                        tr!(
                            "Connected. The service lists no available models.",
                            "Connessione riuscita. Il servizio non riporta modelli disponibili."
                        )
                        .into(),
                    )
                } else if found.is_some() {
                    (
                        GOOD,
                        tr!(
                            "Connected. Use Test vision to check image recognition.",
                            "Connessione riuscita. Usa Prova visiva per verificare il modello."
                        )
                        .into(),
                    )
                } else {
                    (
                        WARN,
                        tr!(
                            "Connected. Choose a model from the catalog and save.",
                            "Servizio raggiungibile. Scegli un modello dal catalogo e salva."
                        )
                        .into(),
                    )
                }
            }
            Ok(Update::Vision(ms)) => (
                GOOD,
                tr_format!(
                    "The model located the target in {ms} ms. No action was taken.",
                    "Il modello ha individuato il bersaglio in {ms} ms. Nessuna azione eseguita."
                ),
            ),
            Ok(Update::Speakers) => (
                GOOD,
                tr!(
                    "Test tone sent to the default output.",
                    "Suono di prova inviato all’uscita predefinita."
                )
                .into(),
            ),
            Ok(Update::Peak(level)) => {
                self.peak = Some(level);
                if level <= 0. {
                    (
                        WARN,
                        tr!(
                            "No signal. Check the microphone or select another one.",
                            "Nessun segnale. Controlla il microfono o scegline un altro."
                        )
                        .into(),
                    )
                } else if level < 0.005 {
                    (
                        WARN,
                        tr!(
                            "Weak signal. Speak closer to the microphone and try again.",
                            "Segnale debole. Parla vicino al microfono e riprova."
                        )
                        .into(),
                    )
                } else {
                    let percent = format!("{:.1}", level * 100.).replace('.', tr!(".", ","));
                    (
                        GOOD,
                        tr_format!(
                            "Signal detected. Peak level {percent}%.",
                            "Segnale rilevato. Picco del {percent}%."
                        ),
                    )
                }
            }
        };
        self.notice = Some(outcome);
    }

    pub(super) fn show(&mut self, ctx: &Context, state: &Shared) {
        let completed = self
            .pending
            .as_ref()
            .and_then(|pending| match pending.result.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err(
                        tr!("Operation interrupted.", "Operazione interrotta.").into()
                    ))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            });
        if self.hidden
            || completed.is_some()
            || self.refreshed.elapsed() >= Duration::from_millis(300)
        {
            self.status = get_status(state);
            self.refreshed = Instant::now();
        }
        if let Some(result) = completed {
            self.pending = None;
            self.finish(result);
        }
        if self.hidden && self.pending.is_none() {
            self.request = self.page.refresh();
        }
        self.hidden = false;
        let level = state.mic_level.load(Ordering::Relaxed) as f32 / 32768.;
        self.draw(ctx, level);
        if self.pending.is_none()
            && let Some(job) = self.request.take()
        {
            self.begin(ctx, state, job);
            ctx.request_repaint();
        }
        ctx.request_repaint_after(Duration::from_millis(if self.pending.is_some() {
            70
        } else {
            300
        }));
    }
}
