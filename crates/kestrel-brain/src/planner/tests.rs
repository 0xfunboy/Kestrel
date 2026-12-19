//! Synthetic planner tests. Only the explicitly enabled GemRouter smoke
//! test uses a real provider. No test can access a real desktop or microphone.
use super::*;
use kestrel_protocol::{DisplayInfo, WindowSummary};
use serde_json::{Value, json};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[test]
fn selected_language_sets_reply_default_and_preserves_protocol() {
    for (language, name) in [
        (Language::English, "English"),
        (Language::Italian, "Italian"),
    ] {
        let system = system_prompt(Mode::Drive, language);
        assert!(system.contains(&format!(
            "Respond in {name} unless the user explicitly requests another language."
        )));
        assert!(system.contains("click X Y"));
    }
}

#[derive(Default)]
struct Desktop {
    closes: Mutex<Vec<kestrel_platform::Browser>>,
    frames: AtomicUsize,
    actions: Mutex<Vec<Action>>,
    capture_error: bool,
    image: Option<CapturedFrame>,
    after_action: Option<CapturedFrame>,
}

fn frame() -> CapturedFrame {
    CapturedFrame {
        jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
        width: 800,
        height: 450,
        region: [-1600., 100., 1600., 900.],
        masked_regions: 0,
        thumb: vec![15; 32 * 18],
    }
}

impl PlatformEngine for Desktop {
    fn close_browser(
        &self,
        browser: kestrel_platform::Browser,
        _: u32,
        _: Option<&ProcessIdentity>,
        flag: &AtomicBool,
    ) -> Result<String, String> {
        check_running(flag)?;
        self.closes.lock().unwrap().push(browser);
        Ok("Closed".into())
    }
    fn displays(&self) -> Vec<DisplayInfo> {
        vec![]
    }
    fn windows(&self) -> Vec<WindowSummary> {
        vec![]
    }
    fn cursor_pos(&self) -> (f64, f64) {
        (0., 0.)
    }
    fn capture(
        &self,
        _: u32,
        _: Option<&ProcessIdentity>,
        _: u32,
        _: u8,
    ) -> Result<CapturedFrame, String> {
        self.frames.fetch_add(1, Ordering::SeqCst);
        if self.capture_error {
            Err("test capture failed".into())
        } else if let Some(after) = &self.after_action
            && !self.actions.lock().unwrap().is_empty()
        {
            Ok(after.clone())
        } else {
            Ok(self.image.clone().unwrap_or_else(frame))
        }
    }
    fn elements(&self, _: Option<&ProcessIdentity>, _: [f64; 4]) -> Vec<UiElement> {
        if self.image.is_some() {
            return vec![];
        }
        vec![UiElement {
            id: 1,
            role: "button".into(),
            name: "Button".into(),
            dialog: None,
            rect: [60., 20., 80., 40.],
            focused: false,
        }]
    }
    fn execute(
        &self,
        action: &Action,
        mode: Mode,
        _: Option<&ProcessIdentity>,
        _: &[UiElement],
    ) -> Result<String, String> {
        assert!(!mode.posts_nothing());
        self.actions.lock().unwrap().push(action.clone());
        Ok("ok".into())
    }
    fn release_all(&self) {}
    fn exclude_window_from_capture(&self, _: isize) -> Result<(), String> {
        Ok(())
    }
    fn clear_clipboard(&self) -> Result<(), String> {
        panic!("planner never touches clipboard")
    }
}

async fn mock(replies: Vec<&'static str>) -> (KestrelConfig, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = KestrelConfig {
        planner_model: "openai-compatible:fixture".into(),
        openai_compat_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let worker = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = tokio::time::timeout(Duration::from_secs(8), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut size = 0;
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.starts_with("POST /v1/chat/completions "));
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                    size = len.trim().parse().unwrap();
                }
            }
            assert!((1..100_000).contains(&size));
            let mut bytes = vec![0; size];
            reader.read_exact(&mut bytes).await.unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            requests.push(request);
            let data = json!({"choices":[{"finish_reason":"stop","message":{"content":reply}}]})
                .to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).as_bytes()).await.unwrap();
        }
        requests
    });
    (cfg, worker)
}

fn approve(allowed: bool) -> ConfirmResponder {
    Arc::new(move |_| Box::pin(async move { allowed }))
}

async fn task(
    cfg: KestrelConfig,
    mode: Mode,
    engine: Arc<Desktop>,
    kill: Arc<AtomicBool>,
    confirm: ConfirmResponder,
) -> (Result<String, String>, Vec<BrainEvent>) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        run_task(
            "fixture".into(),
            cfg,
            Default::default(),
            mode,
            None,
            None,
            engine,
            kill,
            tx,
            confirm,
        ),
    )
    .await
    .unwrap();
    let mut events = vec![];
    while let Ok(event) = rx.try_recv() {
        events.push(event);
    }
    (result, events)
}

#[tokio::test]
async fn malformed_response_is_discarded_before_one_fresh_attempt() {
    let (cfg, server) = mock(vec![
        "click 40 50\nbad data",
        "click 500 500",
        "done \"verified\"",
    ])
    .await;
    let desktop = Arc::new(Desktop::default());
    let (result, _) = task(
        cfg,
        Mode::Drive,
        desktop.clone(),
        Default::default(),
        approve(true),
    )
    .await;
    assert_eq!(result.unwrap(), "verified");
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(!requests[1].to_string().contains("bad data"));
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 3);
    assert_eq!(
        *desktop.actions.lock().unwrap(),
        vec![Action::Click { x: -800., y: 550. }]
    );

    let (cfg, server) = mock(vec!["bad data", "bad data again"]).await;
    let desktop = Arc::new(Desktop::default());
    let (result, _) = task(
        cfg,
        Mode::Drive,
        desktop.clone(),
        Default::default(),
        approve(true),
    )
    .await;
    assert!(result.is_err());
    assert_eq!(server.await.unwrap().len(), 2);
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 2);
    assert!(desktop.actions.lock().unwrap().is_empty());
}

#[test]
fn dense_desktop_lists_requested_icons_without_disclosing_the_rest() {
    let controls: Vec<_> = (1..=512)
        .map(|id| UiElement {
            id,
            role: "desktop-icon".into(),
            name: match id {
                391 => "Travel Photos".into(),
                512 => "Photos Archive".into(),
                _ => format!("Item {id}"),
            },
            rect: [10., 20., 30., 40.],
            focused: false,
            dialog: None,
        })
        .collect();
    let listed = prompt_controls("Apri Travel Photos.", &controls);
    assert_eq!(listed.len(), 160);
    assert_eq!(listed[0].id, 391);
    assert_eq!(listed[1].id, 512);
    let message = observations(&frame(), &listed, true, &Default::default());
    assert_eq!(message.lines().filter(|l| l.starts_with('#')).count(), 160);
    assert!(!message.contains("Item 381"));
    assert!(require_listed(&Action::ElPress { id: 391 }, &listed).is_ok());
    assert!(require_listed(&Action::ElPress { id: 381 }, &listed).is_err());
}

#[test]
fn desktop_control_centers_use_physical_bounds_independent_of_encoded_resolution() {
    let frame = CapturedFrame {
        region: [-3440., 100., 3440., 1440.],
        width: 1024,
        height: 429,
        ..frame()
    };
    let control = UiElement {
        id: 52,
        role: "desktop-icon".into(),
        name: "Example".into(),
        rect: [2540., 320., 80., 80.],
        focused: false,
        dialog: None,
    };
    let obs = observations(&frame, &[&control], true, &Default::default());
    assert!(obs.contains("#52 \"desktop-icon\" \"Example\" center=750.0 250.0"));
    let cmd = parse_line("click 750 250", true).unwrap().unwrap();
    let (x, y) = center(&control, frame.region);
    assert_eq!((x, y), (-860., 460.));
    assert_eq!(
        map_command(cmd, kestrel_protocol::CoordSpace::Norm1000, &frame)
            .unwrap()
            .action,
        Action::Click { x, y }
    );
}

#[test]
fn only_complete_unambiguous_builtin_requests_use_the_shortcut() {
    assert_eq!(builtin_request("Apri la Calcolatrice."), Some("calc.exe"));
    assert_eq!(builtin_request("Start Notepad!"), Some("notepad.exe"));
    assert_eq!(builtin_request("Open File Explorer"), Some("explorer.exe"));
    assert_eq!(builtin_request("Avvia Paint"), Some("mspaint.exe"));
    for bad in [
        "Do not open Calculator",
        "apri Paint e poi altro",
        "open notepad.exe file",
        "open https://example.test",
        "open cmd.exe",
        "Apri \"Paint\"",
        "open calc\nopen paint",
    ] {
        assert_eq!(builtin_request(bad), None);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn explicit_builtin_open_uses_one_local_checked_action() {
    let desktop = Arc::new(Desktop::default());
    let (tx, _rx) = mpsc::unbounded_channel();
    let cfg = KestrelConfig {
        risk_fast_path: true,
        ..Default::default()
    };
    run_task(
        "Open Calculator".into(),
        cfg,
        Default::default(),
        Mode::Drive,
        None,
        None,
        desktop.clone(),
        Default::default(),
        tx,
        Arc::new(|_| panic!("explicit built-in action")),
    )
    .await
    .unwrap();
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 1);
    assert_eq!(
        *desktop.actions.lock().unwrap(),
        vec![Action::Open {
            target: "calc.exe".into()
        }]
    );
}

#[tokio::test]
async fn drive_sends_one_automatic_action_per_new_frame() {
    let (cfg, server) = mock(vec![
        "click 500 500\ntype \"stale\"\ndone \"unverified\"",
        "done \"verified\"",
    ])
    .await;
    let desktop = Arc::new(Desktop::default());
    let (result, events) = task(
        cfg,
        Mode::Drive,
        desktop.clone(),
        Default::default(),
        Arc::new(|_| panic!("routine click should be automatic")),
    )
    .await;
    assert_eq!(result.unwrap(), "verified");
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 2);
    assert_eq!(
        *desktop.actions.lock().unwrap(),
        [Action::Click { x: -800., y: 550. }]
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, BrainEvent::Avatar(AvatarState::WaitingConfirm)))
    );
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]["messages"][1]["content"][0]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    assert!(
        !requests[0]["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Button")
    );
    assert!(!requests[1].to_string().contains("stale"));
}

#[tokio::test]
async fn explicit_browser_request_is_local_and_never_uses_keyboard_or_the_screen() {
    use kestrel_platform::Browser;
    for text in [
        "non chiudi opera",
        "come chiudi Opera?",
        "say \"chiudi opera\"",
        "chiudi opera e salva",
        "chiudi opera.exe",
        "chiudi opera?",
        "chiudi opera\nclick 1 1",
    ] {
        assert_eq!(browser_request(text), None, "{text}");
    }
    let desktop = Arc::new(Desktop::default());
    let (tx, _) = mpsc::unbounded_channel();
    for (text, browser) in [
        ("Chiudi Opera.", Browser::Opera),
        ("chiudi il browser Edge", Browser::Edge),
        ("close Google Chrome", Browser::Chrome),
    ] {
        let response = run_task(
            text.into(),
            Default::default(),
            Default::default(),
            Mode::Drive,
            None,
            None,
            desktop.clone(),
            Default::default(),
            tx.clone(),
            approve(false),
        )
        .await;
        assert_eq!(response.unwrap(), "Closed");
        assert_eq!(desktop.closes.lock().unwrap().pop(), Some(browser));
    }
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 0);
    assert!(desktop.actions.lock().unwrap().is_empty());
}

#[tokio::test]
async fn background_still_requires_approval_and_never_uses_local_browser_shortcuts() {
    let (cfg, server) = mock(vec!["click 500 500"]).await;
    let desktop = Arc::new(Desktop::default());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let result = run_task(
        "Chiudi Opera".into(),
        cfg,
        Default::default(),
        Mode::Background,
        Some(ProcessIdentity {
            pid: 123,
            start_time: 123,
        }),
        None,
        desktop.clone(),
        Default::default(),
        tx,
        approve(false),
    )
    .await;
    assert!(result.unwrap_err().contains("declined"));
    let mut waiting = false;
    while let Ok(event) = rx.try_recv() {
        waiting |= matches!(event, BrainEvent::Avatar(AvatarState::WaitingConfirm));
    }
    assert!(waiting);
    assert!(desktop.closes.lock().unwrap().is_empty());
    assert!(desktop.actions.lock().unwrap().is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn drive_without_an_action_never_claims_completion() {
    let (cfg, server) = mock(vec!["say \"Premi Alt+F4\"\ndone \"Completato\""]).await;
    let desktop = Arc::new(Desktop::default());
    let (result, events) = task(
        cfg,
        Mode::Drive,
        desktop.clone(),
        Default::default(),
        approve(false),
    )
    .await;
    assert!(result.unwrap().contains("No action taken"));
    assert!(!events.iter().any(|e| matches!(e, BrainEvent::Done(_))));
    assert!(desktop.actions.lock().unwrap().is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn drive_prepares_its_click_and_honors_a_blocked_pointer_path() {
    let (cfg, server) = mock(vec!["click 500 500"]).await;
    let desktop = Arc::new(Desktop::default());
    let (result, _) = crate::with_pointer_guard(
        |path| {
            assert_eq!(path, [(-800, 550); 2]);
            Err("blocked".into())
        },
        task(
            cfg,
            Mode::Drive,
            desktop.clone(),
            Default::default(),
            approve(false),
        ),
    )
    .await;
    assert_eq!(result.unwrap_err(), "blocked");
    assert!(desktop.actions.lock().unwrap().is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn dry_run_previews_and_guide_only_marks() {
    for (mode, reply) in [
        (Mode::DryRun, "click 100 200\ndone \"clicked\""),
        (Mode::Guide, "point #1\nsay \"Qui\""),
    ] {
        let (cfg, server) = mock(vec![reply]).await;
        let desktop = Arc::new(Desktop::default());
        let (result, events) = task(
            cfg,
            mode,
            desktop.clone(),
            Default::default(),
            Arc::new(|_| panic!("confirmation not expected")),
        )
        .await;
        let text = result.unwrap();
        if mode == Mode::DryRun {
            assert!(
                text.contains("Dry-Run")
                    && text.contains("click 100 200")
                    && !text.contains("clicked")
            );
        } else {
            assert!(events.iter().any(|e| matches!(
                e,
                BrainEvent::Mark(OverlayMark::Point {
                    x: -1500.,
                    y: 140.,
                    ..
                })
            )));
        }
        assert!(desktop.actions.lock().unwrap().is_empty());
        server.await.unwrap();
    }
}

#[tokio::test]
async fn rejected_invalid_or_stopped_turns_never_dispatch_or_signal_success() {
    for (mode, reply) in [
        (Mode::Guide, "click 100 100\ndone"),
        (Mode::Drive, "press alt+f4\npress enter\ndone"),
        (Mode::Drive, "type \"invia pagamento\""),
        (Mode::Drive, "click 100 100\nbad data"),
        (Mode::Drive, "click 1001 0"),
        (Mode::Drive, "press #42"),
        (Mode::Drive, "# no commands"),
    ] {
        let (cfg, server) = mock(vec![reply]).await;
        let desktop = Arc::new(Desktop::default());
        let (result, events) = task(
            cfg,
            mode,
            desktop.clone(),
            Default::default(),
            approve(false),
        )
        .await;
        assert!(result.is_err(), "{reply}");
        assert!(!events.iter().any(|e| matches!(e, BrainEvent::Done(_))));
        assert!(desktop.actions.lock().unwrap().is_empty());
        server.await.unwrap();
    }
}

#[tokio::test]
async fn stop_while_awaiting_confirmation_wins_over_approval() {
    let (cfg, server) = mock(vec!["press alt+f4"]).await;
    let desktop = Arc::new(Desktop::default());
    let kill = Arc::new(AtomicBool::new(false));
    let stop = kill.clone();
    let (result, _) = task(
        cfg,
        Mode::Drive,
        desktop.clone(),
        kill,
        Arc::new(move |_| {
            stop.store(true, Ordering::SeqCst);
            Box::pin(async { true })
        }),
    )
    .await;
    assert!(result.is_err());
    assert!(desktop.actions.lock().unwrap().is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn repeated_unchanged_action_and_turn_exhaustion_are_not_success() {
    for replies in [vec!["click 1 1"], vec!["click 1 1", "click 1 1"]] {
        let count = replies.len();
        let (mut cfg, server) = mock(replies).await;
        cfg.max_turns = count;
        let desktop = Arc::new(Desktop::default());
        let (result, events) = task(
            cfg,
            Mode::Drive,
            desktop.clone(),
            Default::default(),
            approve(true),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(desktop.actions.lock().unwrap().len(), 1);
        assert!(!events.iter().any(|e| matches!(e, BrainEvent::Done(_))));
        server.await.unwrap();
    }
}

#[tokio::test]
async fn check_consent_before_capture_and_propagate_capture_errors() {
    let desktop = Arc::new(Desktop {
        capture_error: true,
        ..Default::default()
    });
    let cfg = KestrelConfig {
        planner_model: "gemini:test".into(),
        ..Default::default()
    };
    let (result, _) = task(
        cfg,
        Mode::DryRun,
        desktop.clone(),
        Default::default(),
        approve(false),
    )
    .await;
    assert!(result.is_err());
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 0);
    let (result, _) = task(
        Default::default(),
        Mode::DryRun,
        desktop.clone(),
        Default::default(),
        approve(false),
    )
    .await;
    assert_eq!(result.unwrap_err(), "test capture failed");
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 1);
}

#[test]
fn gemini_quoted_lines_decode_once_without_splitting_embedded_commands() {
    let response = r#""point 750 330 \"Centro del rettangolo rosso\""
"say \"Ecco il centro.\"""#;
    let cmds = parse_turn(response).unwrap();
    assert_eq!(cmds.len(), 2);
    assert_eq!(
        cmds[0].raw,
        r#"point 750 330 "Centro del rettangolo rosso""#
    );
    assert!(parse_turn(r#""click 200 300\npress enter""#).is_err());
}

#[tokio::test]
async fn vision_probe_accepts_consistent_labels_but_rejects_mixed_targets() {
    for (reply, expected) in [
        ("say \"qui\"\npoint 750 333\nclick 750 333", true),
        ("click 750 333\nclick 250 666", false),
        ("click 250 666", false),
        ("done", false),
    ] {
        let (cfg, server) = mock(vec![reply]).await;
        assert_eq!(test_vision(cfg, Default::default()).await.is_ok(), expected);
        server.await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires explicit consent and a local GemRouter profile"]
async fn gemrouter_vision() -> Result<(), String> {
    use crate::{config, providers};
    if std::env::var("KESTREL_TEST_GEMROUTER").as_deref() != Ok("1") {
        return Err("Set KESTREL_TEST_GEMROUTER=1 to run this remote test".into());
    }
    let (cfg, secrets) = config::import_gemrouter_dir(&config::default_gemrouter_dir())?;
    let catalog = providers::test_connection(&cfg, &secrets).await?;
    assert!(
        catalog
            .iter()
            .any(|name| name == config::split_spec(cfg.planner()).1)
    );
    eprintln!(
        "Catalog: {} models, configured planner present",
        catalog.len()
    );

    let latency = test_vision(cfg.clone(), secrets.clone()).await?;
    eprintln!("Primary visual check passed in {latency} ms");
    let mut frame = synthetic_image()?;
    frame.region = [-1600., 100., 1600., 900.];
    let desktop = Arc::new(Desktop {
        image: Some(frame.clone()),
        ..Default::default()
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    run_task("Indicami il centro del rettangolo rosso con un solo comando point X Y. Non eseguire azioni.".into(),
        cfg.clone(),secrets.clone(),Mode::Guide,None,None,desktop.clone(),Default::default(),tx,approve(false)).await?;
    let mut correct = false;
    let inside_red = |x: f64, y: f64| (x + 400.).abs() < 192. && (y - 400.).abs() < 112.;
    while let Ok(event) = rx.try_recv() {
        match event {
            BrainEvent::Mark(OverlayMark::Point { x, y, .. }) => {
                eprintln!("Guide point: {x:.0},{y:.0}");
                correct = inside_red(x, y);
            }
            BrainEvent::Log(message) => eprintln!("{message}"),
            _ => {}
        }
    }
    assert!(correct, "Guide marker did not land in red rectangle");
    assert!(desktop.actions.lock().unwrap().is_empty());
    let (x, y, model) = providers::ground_target(
        &cfg,
        &secrets,
        "center of the red rectangular button",
        &frame,
    )
    .await?;
    eprintln!("Grounder point: {x:.0},{y:.0} ({model})");
    assert!(
        inside_red(x, y),
        "Grounder did not select the synthetic target"
    );
    Ok(())
}

#[tokio::test]
#[ignore = "checks the selected reply language with a synthetic image and a local GemRouter profile"]
async fn gemrouter_languages() -> Result<(), String> {
    use crate::config;
    if std::env::var("KESTREL_TEST_GEMROUTER").as_deref() != Ok("1") {
        return Err("Set KESTREL_TEST_GEMROUTER=1 to run this remote test".into());
    }
    let (mut cfg, keys) = config::import_gemrouter_dir(&config::default_gemrouter_dir())?;
    let green = kestrel_platform::BgraFrame {
        width: 800,
        height: 450,
        data: [15, 215, 16, 255].repeat(800 * 450),
    };
    let desktop = Arc::new(Desktop {
        image: Some(CapturedFrame {
            jpeg: green.to_jpeg(90)?,
            thumb: green.thumbnail(),
            ..frame()
        }),
        ..Default::default()
    });
    // Keep the request and screen identical so that only the profile changes.
    for (language, word) in [(Language::English, "green"), (Language::Italian, "verde")] {
        cfg.language = language;
        let (tx, _rx) = mpsc::unbounded_channel();
        let answer = run_task(
            "What color fills the screen? Use say with one color word in your default reply language. No marks or actions.".into(),
            cfg.clone(), keys.clone(), Mode::Guide, None, None, desktop.clone(),
            Default::default(), tx, approve(false)
        ).await?;
        if !answer
            .to_lowercase()
            .split(|c: char| !c.is_alphabetic())
            .any(|part| part == word)
        {
            return Err(format!("Expected the color in {language:?}"));
        }
        eprintln!("Verified reply language: {language:?}");
    }
    assert!(desktop.actions.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "uses a GemRouter profile and a simulated desktop with zero OS input"]
async fn gemrouter_simulated_drive() -> Result<(), String> {
    use crate::config;
    if std::env::var("KESTREL_TEST_GEMROUTER").as_deref() != Ok("1") {
        return Err("Set KESTREL_TEST_GEMROUTER=1 to run this remote test".into());
    }
    let (mut cfg, keys) = config::import_gemrouter_dir(&config::default_gemrouter_dir())?;
    cfg.max_turns = 3;
    let green = kestrel_platform::BgraFrame {
        width: 800,
        height: 450,
        data: [15, 215, 16, 255].repeat(800 * 450),
    };
    let initial = synthetic_image()?;
    let updated = CapturedFrame {
        jpeg: green.to_jpeg(90)?,
        thumb: green.thumbnail(),
        ..initial.clone()
    };
    let desktop = Arc::new(Desktop {
        image: Some(initial),
        after_action: Some(updated),
        ..Default::default()
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    let approvals = Arc::new(AtomicUsize::new(0));
    let count = approvals.clone();
    let confirm: ConfirmResponder = Arc::new(move |proposal| {
        let accepted = proposal.command.starts_with("click ")
            && proposal.pointer_path.is_some()
            && count.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move { accepted })
    });
    let result = crate::providers::routing::scope(tx.clone(), run_task(
        "Se lo schermo è verde scrivi done. Altrimenti fai un solo click al centro del rettangolo rosso e verifica il risultato nel fotogramma successivo.".into(),
        cfg,keys,Mode::Drive,None,None,desktop.clone(),Default::default(),tx,confirm
    )).await;
    while let Ok(event) = rx.try_recv() {
        if let BrainEvent::Log(message) = event {
            eprintln!("{message}");
        }
    }
    result?;
    assert_eq!(
        approvals.load(Ordering::SeqCst),
        0,
        "expected automatic execution of a low-risk click"
    );
    assert_eq!(desktop.frames.load(Ordering::SeqCst), 2);
    assert!(matches!(desktop.actions.lock().unwrap().as_slice(),
        [Action::Click{x,y}] if (*x-600.).abs()<96. && (*y-150.).abs()<56.));
    Ok(())
}
