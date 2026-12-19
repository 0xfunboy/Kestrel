//! Self-contained HTTP fixtures. No profile, service, camera, mic or desktop.
use super::*;
use crate::planner::BrainEvent;
use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

async fn fixture(
    status: &'static str,
    reply: &'static str,
) -> (String, tokio::task::JoinHandle<String>) {
    let (base, server) = fixtures(vec![(status, reply)]).await;
    (
        base,
        tokio::spawn(async move { server.await.unwrap().pop().unwrap() }),
    )
}

async fn fixtures(
    replies: Vec<(&'static str, &'static str)>,
) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, reply) in replies {
            let (mut socket, _) =
                tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
            let mut data = Vec::new();
            loop {
                let mut chunk = [0; 4096];
                let n = socket.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                data.extend_from_slice(&chunk[..n]);
                let raw = String::from_utf8_lossy(&data);
                if let Some((head, body)) = raw.split_once("\r\n\r\n") {
                    let length = head
                        .to_ascii_lowercase()
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length: ")?.parse::<usize>().ok()
                        })
                        .unwrap_or_default();
                    if body.len() >= length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                reply.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            requests.push(String::from_utf8(data).unwrap());
        }
        requests
    });
    (base, server)
}

#[tokio::test]
async fn catalog_tests_the_active_planner_only() {
    let (base, server) = fixture("200 OK", r#"{"data":[{"id":"local-vision"}]}"#).await;
    let mut cfg = KestrelConfig {
        openai_compat_base_url: base,
        planner_model: "openai-compatible:local-vision".into(),
        ..Default::default()
    };
    let sec = KestrelSecrets {
        gemini_api_key: "synthetic-gemini".into(),
        openai_compat_api_key: "synthetic-compatible".into(),
    };
    assert_eq!(
        test_connection(&cfg, &sec).await.unwrap(),
        vec!["local-vision"]
    );
    let request = server.await.unwrap();
    assert!(request.starts_with("GET /v1/models "));
    assert!(request.contains("Bearer synthetic-compatible"));
    assert!(!request.contains("x-gemrouter-"));
    assert!(!request.contains("synthetic-gemini"));
    let (base, server) = fixture("200 OK", r#"{"models":[{"name":"models/vision"}]}"#).await;
    cfg.use_advanced_planner = true;
    cfg.gemini_base_url = base;
    assert_eq!(test_connection(&cfg, &sec).await.unwrap(), vec!["vision"]);
    let request = server.await.unwrap();
    assert!(request.starts_with("GET /v1/models "));
    assert!(request.contains("x-goog-api-key: synthetic-gemini"));
    assert!(!request.contains("x-gemrouter-"));
    assert!(!request.contains("synthetic-compatible"));
}

#[tokio::test]
async fn audio_uses_inline_wav_and_returns_only_transcript() {
    let (base,server)=fixture("200 OK",r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"hidden"},{"text":"salve"}]},"finishReason":"STOP"}]}"#).await;
    let cfg = KestrelConfig {
        stt_model: "gemini:models/test".into(),
        gemini_base_url: base,
        ..Default::default()
    };
    let sec = KestrelSecrets {
        gemini_api_key: "synthetic".into(),
        ..Default::default()
    };
    assert_eq!(
        stt::transcribe_pcm16(&cfg, &sec, &[0; 1600]).await.unwrap(),
        "salve"
    );
    let request = server.await.unwrap();
    assert!(request.starts_with("POST /v1/models/test:generateContent "));
    assert_route(&request, "transcription");
    let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    let audio = &body["contents"][0]["parts"][0]["inline_data"];
    assert_eq!(audio["mime_type"], "audio/wav");
    assert!(audio["data"].as_str().unwrap().starts_with("UklGR"));
}

fn assert_route(request: &str, task: &str) -> uuid::Uuid {
    let headers = request.split_once("\r\n\r\n").unwrap().0;
    let value = |key| headers.lines().find_map(|h| h.strip_prefix(key)).unwrap();
    assert_eq!(value("x-gemrouter-task: "), task);
    assert_eq!(value("x-gemrouter-strict-model: "), "true");
    assert_eq!(value("x-gemrouter-allow-model-fallback: "), "false");
    let id = uuid::Uuid::parse_str(value("x-gemrouter-request-id: ")).unwrap();
    assert_eq!(id.get_version_num(), 4);
    id
}

fn sample(base: String) -> (KestrelConfig, KestrelSecrets, CapturedFrame) {
    let cfg = KestrelConfig {
        gemini_base_url: base,
        planner_model: "gemini:demo".into(),
        planner_fallbacks: vec!["gemini:backup".into()],
        grounder_model: "gemini-computer-use:demo".into(),
        grounder_fallbacks: vec!["gemini:backup".into()],
        stt_model: "gemini:demo".into(),
        stt_fallbacks: vec!["gemini:backup".into()],
        decider_model: "gemini-decision:demo".into(),
        decider_fallbacks: vec!["gemini-decision:backup".into()],
        ..Default::default()
    };
    let keys = KestrelSecrets {
        gemini_api_key: "synthetic-secret".into(),
        ..Default::default()
    };
    let frame = CapturedFrame {
        jpeg: vec![0; 4],
        width: 100,
        height: 100,
        region: [0., 0., 100., 100.],
        masked_regions: 0,
        thumb: vec![],
    };
    (cfg, keys, frame)
}

const SSE: &str = r#"data: {"candidates":[{"content":{"parts":[{"text":"click 500 500"}]},"finishReason":"STOP"}]}"#;

#[tokio::test]
async fn routing_reports_legacy_and_declared_models_and_preserves_explicit_fallbacks() {
    let (base, server) = fixtures(vec![
        ("503 Unavailable", "synthetic-error"),
        ("200 OK\r\nX-GemRouter-Requested-Model: backup\r\nX-GemRouter-Resolved-Model: models/backup\r\nX-GemRouter-Fallback-Used: false", SSE),
    ]).await;
    let (cfg, keys, frame) = sample(base);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let turn = plan_with_fallback(&cfg, &keys, "synthetic-prompt", &[], &frame);
    let plan = routing::scope(tx, turn).await.unwrap();
    assert_eq!(plan.model_used, "gemini:backup");
    let requests = server.await.unwrap();
    let mut ids = std::collections::HashSet::new();
    for (request, (model, status, note)) in requests.iter().zip([
        ("demo", "503", "model not reported"),
        ("backup", "200", "model confirmed by server"),
    ]) {
        assert!(request.starts_with(&format!(
            "POST /v1/models/{model}:streamGenerateContent?alt=sse "
        )));
        let id = assert_route(request, "desktop-action");
        assert!(ids.insert(id));
        let Some(BrainEvent::Log(log)) = rx.recv().await else {
            panic!("missing routing event")
        };
        for expected in [model, status, note, &id.to_string()] {
            assert!(log.contains(expected));
        }
        assert!(!log.contains("synthetic"));
    }
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn task_tag_is_preserved_across_same_model_retries() {
    let (base, server) = fixtures(vec![("400 Bad Request", "{}"), ("200 OK", SSE)]).await;
    let (mut cfg, keys, frame) = sample(base);
    cfg.planner_model = "gemini:gemini-3.5-flash-lite".into();
    let turn = plan_with_fallback(&cfg, &keys, "", &[], &frame);
    routing::vision(turn).await.unwrap();
    let requests = server.await.unwrap();
    assert!(requests[0].contains("thinkingConfig"));
    assert!(!requests[1].contains("thinkingConfig"));
    assert_ne!(
        assert_route(&requests[0], "vision"),
        assert_route(&requests[1], "vision")
    );

    let (base, server) = fixtures(vec![("422 Invalid Tool", "{}"), ("200 OK", SSE)]).await;
    cfg.gemini_base_url = base;
    ground_target(&cfg, &keys, "button", &frame).await.unwrap();
    let requests = server.await.unwrap();
    assert!(requests[0].contains("computerUse"));
    assert!(!requests[1].contains("computerUse"));
    assert_ne!(
        assert_route(&requests[0], "grounding"),
        assert_route(&requests[1], "grounding")
    );
}

#[tokio::test]
async fn rejected_routes_authentication_and_filters_stop_the_chain() {
    for (status, reply) in [
        (
            "200 OK\r\nX-GemRouter-Resolved-Model: synthetic-unexpected",
            SSE,
        ),
        ("200 OK\r\nX-GemRouter-Requested-Model: backup", SSE),
        (
            "200 OK\r\nX-GemRouter-Backend-Model: gemini-3.1-flash-lite",
            SSE,
        ),
        (
            "200 OK\r\nX-GemRouter-Resolved-Model: demo\r\nX-GemRouter-Backend-Model: backup",
            SSE,
        ),
        ("200 OK\r\nX-GemRouter-Fallback-Used: TRUE", SSE),
        (
            "200 OK\r\nX-GemRouter-Resolved-Model: demo\r\nX-GemRouter-Resolved-Model: backup",
            SSE,
        ),
        ("401 Unauthorized", SSE),
        ("403 Forbidden", SSE),
        (
            "400 Bad Request",
            r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#,
        ),
        (
            "200 OK",
            r#"data: {"error":{"status":"PERMISSION_DENIED"}}"#,
        ),
        (
            "200 OK",
            r#"data: {"candidates":[{"finishReason":"SAFETY"}]}"#,
        ),
    ] {
        let (base, server) = fixture(status, reply).await;
        let (cfg, keys, frame) = sample(base);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let turn = plan_with_fallback(&cfg, &keys, "synthetic-prompt", &[], &frame);
        let error = routing::scope(tx, turn).await.unwrap_err();
        assert!(routing::terminal(&error));
        assert!(!error.contains("synthetic"));
        let Some(BrainEvent::Log(log)) = rx.recv().await else {
            panic!("missing routing event")
        };
        assert!(!log.contains("synthetic"));
        if status.contains("X-GemRouter-") {
            assert!(log.contains("rejected"));
        }
        assert!(rx.try_recv().is_err(), "unexpected retry");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn silent_switch_after_valid_headers_invalidates_the_entire_stream() {
    let (base, server) = fixture("200 OK\r\nX-GemRouter-Backend-Model: gemini-3.5-flash-lite",
        "data: {\"modelVersion\":\"gemini-3.5-flash-lite\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"click 500 500\"}]}}]}\n\ndata: {\"modelVersion\":\"gemini-3.1-flash-lite\",\"candidates\":[{\"finishReason\":\"STOP\"}]}\n\n").await;
    let (mut cfg, keys, frame) = sample(base);
    cfg.planner_model = "gemini:gemini-3.5-flash-lite".into();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let error = routing::scope(tx, plan_with_fallback(&cfg, &keys, "", &[], &frame))
        .await
        .unwrap_err();
    assert!(routing::terminal(&error));
    assert!(matches!(rx.try_recv(), Ok(BrainEvent::Log(_))));
    assert!(
        matches!(rx.try_recv(),Ok(BrainEvent::Log(log)) if log.contains("rejected") && log.contains("gemini-3.1-flash-lite"))
    );
    assert!(rx.try_recv().is_err());
    server.await.unwrap();
}

#[tokio::test]
async fn rejected_route_cannot_supply_a_decision_or_a_transcription_or_a_point() {
    const WRONG: &str = "200 OK\r\nX-GemRouter-Resolved-Model: backup";
    let (base, server) = fixtures(vec![
        (WRONG,r#"{"answers":{"risk":{"type":"score","score":0}}}"#),
        (WRONG,r#"{"candidates":[{"content":{"parts":[{"text":"hello"}]},"finishReason":"STOP"}]}"#),
        (WRONG,r#"{"candidates":[{"content":{"parts":[{"text":"click 500 500"}]},"finishReason":"STOP"}]}"#),
    ]).await;
    let (cfg, keys, frame) = sample(base);
    let (tx, mut rx) = mpsc::unbounded_channel();
    routing::scope(tx, async {
        let cmd = kestrel_protocol::parser::parse_line("click 10 20", true)
            .unwrap()
            .unwrap();
        let risk = crate::decider::assess_risk(&cfg, &keys, &cmd, Some(&frame), "test", None).await;
        assert_eq!(risk.score, None);
        assert!(routing::terminal(
            &stt::transcribe_pcm16(&cfg, &keys, &[0; 1600])
                .await
                .unwrap_err()
        ));
        assert!(routing::terminal(
            &ground_target(&cfg, &keys, "button", &frame)
                .await
                .unwrap_err()
        ));
    })
    .await;
    for (request, task) in
        server
            .await
            .unwrap()
            .iter()
            .zip(["decision", "transcription", "grounding"])
    {
        assert_route(request, task);
        assert!(matches!(rx.try_recv(), Ok(BrainEvent::Log(_))));
    }
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn server_errors_never_echo_body_or_credentials() {
    let (base, server) = fixture("401 Unauthorized", "synthetic body, user content").await;
    let cfg = KestrelConfig {
        openai_compat_base_url: base,
        planner_model: "openai-compatible:demo".into(),
        ..Default::default()
    };
    let sec = KestrelSecrets {
        openai_compat_api_key: "synthetic-key".into(),
        ..Default::default()
    };
    let err = test_connection(&cfg, &sec).await.unwrap_err();
    assert!(err.contains("401") && !err.contains("synthetic") && !err.contains("user content"));
    server.await.unwrap();
}

#[test]
fn cloud_consent_and_host_list_also_cover_stt_and_advanced_planning() {
    let mut cfg = KestrelConfig {
        stt_model: "gemini:test".into(),
        use_advanced_planner: true,
        ..Default::default()
    };
    let sec = KestrelSecrets {
        gemini_api_key: "synthetic".into(),
        ..Default::default()
    };
    assert!(stt::validate(&cfg, &sec).is_err());
    assert!(validate_planner(&cfg, &sec).is_err());
    cfg.allow_cloud = true;
    cfg.allowed_hosts = vec!["example.test".into()];
    assert!(validate_planner(&cfg, &sec).is_err());
    assert!(stt::validate(&cfg, &sec).is_err());
    cfg.allowed_hosts = vec!["generativelanguage.googleapis.com".into()];
    stt::validate(&cfg, &sec).unwrap();
    validate_planner(&cfg, &sec).unwrap();
}

/// Integration tests consume quota only with both the ignored-test flag
/// and explicit per-process consent. No persisted Kestrel settings are read.
pub(super) fn opt_in_profile() -> Result<(KestrelConfig, KestrelSecrets), String> {
    use crate::config::{default_gemrouter_dir, import_gemrouter_dir};
    if std::env::var("KESTREL_TEST_GEMROUTER").as_deref() != Ok("1") {
        return Err("Set KESTREL_TEST_GEMROUTER=1 to run this remote test".into());
    }
    let (mut cfg, keys) = import_gemrouter_dir(&default_gemrouter_dir())?;
    // Both the prerecorded speech and the Live questions use Italian.
    cfg.language = kestrel_protocol::Language::Italian;
    cfg.stt_language = "it".into();
    Ok((cfg, keys))
}

#[tokio::test]
#[ignore = "uses the configured GemRouter quota with a synthetic image and task"]
async fn gemrouter_risk() -> Result<(), String> {
    let (cfg, secrets) = opt_in_profile()?;
    let pixels = kestrel_platform::BgraFrame {
        width: 256,
        height: 256,
        data: vec![210; 256 * 256 * 4],
    };
    let frame = CapturedFrame {
        jpeg: pixels.to_jpeg(72)?,
        width: 256,
        height: 256,
        region: [0., 0., 256., 256.],
        masked_regions: 0,
        thumb: pixels.thumbnail(),
    };
    let cmd =
        kestrel_protocol::parser::parse_line("move 120 80", true)?.ok_or("Missing test command")?;
    let assessment = crate::decider::assess_risk(
        &cfg,
        &secrets,
        &cmd,
        Some(&frame),
        "Preview the pointer movement on a blank test screen.",
        None,
    )
    .await;
    if !assessment.score.is_some_and(|s| (0.0..=1.0).contains(&s)) {
        return Err(assessment.backend);
    }
    println!("Valid decision from {}", assessment.backend);
    Ok(())
}

#[tokio::test]
#[ignore = "requires explicit GemRouter consent and a synthetic 16 kHz mono PCM fixture saying ciao"]
async fn gemrouter_speech() -> Result<(), String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let (cfg, secrets) = opt_in_profile()?;
    let encoded = std::env::var("KESTREL_TEST_CIAO_PCM16_BASE64")
        .map_err(|_| "Supply synthesized ciao audio in KESTREL_TEST_CIAO_PCM16_BASE64")?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid synthetic audio")?;
    let mut samples = vec![0; 3200];
    samples.extend(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes),
    );
    samples.resize(samples.len() + 8000, 0);
    let transcription = stt::transcribe_pcm16(&cfg, &secrets, &samples).await?;
    if !transcription.to_lowercase().contains("ciao") {
        return Err("Unexpected transcription for the synthetic ciao fixture".into());
    }
    Ok(())
}
