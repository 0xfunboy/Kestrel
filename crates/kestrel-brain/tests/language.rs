//! A separate test executable isolates the process-wide UI language.
use kestrel_brain::{
    config::{KestrelConfig, KestrelSecrets},
    providers::{stt, validate_planner},
};
use kestrel_protocol::Language;

#[test]
fn provider_messages_follow_the_active_language_without_network_access() {
    let cfg = KestrelConfig {
        planner_model: "gemini:demo".into(),
        gemini_base_url: "http://127.0.0.1/v1beta".into(),
        ..Default::default()
    };
    let keys = KestrelSecrets::default();
    assert_eq!(Language::current(), Language::English);
    for (language, key_hint, speech_hint) in [
        (
            Language::Italian,
            "Configura la chiave Gemini",
            "Dettatura disattivata",
        ),
        (
            Language::English,
            "Set a Gemini API key",
            "Dictation is off",
        ),
    ] {
        language.activate();
        assert!(
            validate_planner(&cfg, &keys)
                .unwrap_err()
                .starts_with(key_hint)
        );
        assert!(
            stt::validate(&cfg, &keys)
                .unwrap_err()
                .starts_with(speech_hint)
        );
    }
}
