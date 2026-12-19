use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

/// One Kestrel process owns one desktop session. Worker threads and native
/// callbacks read the saved UI language without taking the session lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "it")]
    Italian,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);

impl Language {
    pub fn current() -> Self {
        match LANGUAGE.load(Ordering::Relaxed) {
            n if n == Self::Italian as u8 => Self::Italian,
            _ => Self::English,
        }
    }

    pub fn activate(self) {
        LANGUAGE.store(self as u8, Ordering::Relaxed);
    }

    pub const fn select<'a>(self, en: &'a str, it: &'a str) -> &'a str {
        match self {
            Self::English => en,
            Self::Italian => it,
        }
    }
}

/// Only translate strings owned by the application. Do not pass commands,
/// untrusted input or model responses through a translation dictionary.
#[macro_export]
macro_rules! tr {
    ($en:expr, $it:expr $(,)?) => {
        $crate::Language::current().select($en, $it)
    };
}

/// Both templates are type checked by the compiler, including placeholder
/// names. Values are formatted once, in the chosen language.
#[macro_export]
macro_rules! tr_format {
    ($en:literal, $it:literal $(, $($args:tt)*)?) => {
        match $crate::Language::current() {
            $crate::Language::English => format!($en $(, $($args)*)?),
            $crate::Language::Italian => format!($it $(, $($args)*)?),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_default_and_only_supported_locales_are_accepted() {
        assert_eq!(Language::default(), Language::English);
        for (code, language) in [("en", Language::English), ("it", Language::Italian)] {
            assert_eq!(serde_json::to_value(language).unwrap(), code);
            assert_eq!(
                serde_json::from_value::<Language>(code.into()).unwrap(),
                language
            );
        }
        assert!(serde_json::from_value::<Language>("unknown".into()).is_err());
    }
}
