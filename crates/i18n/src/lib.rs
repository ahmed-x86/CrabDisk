//! Shared translation base.
//!
//! Every language is one plain text file in `locales/<code>.txt` with
//! `key = value` lines. To add a language, add a new `.txt` file and rebuild.
//! English (`en.txt`) is the default and the fallback for missing keys.
//!
//! Text direction (RTL/LTR) is not part of the language files. It is a separate
//! setting that the app can read later.

use std::collections::HashMap;
use std::sync::RwLock;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

const DEFAULT_LANG: &str = "en";

#[derive(Debug, Clone)]
pub struct Catalog {
    entries: HashMap<String, String>,
    language: String,
}

impl Catalog {
    fn parse(text: &str) -> HashMap<String, String> {
        let mut entries = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            entries.insert(key.to_string(), value.trim().to_string());
        }
        entries
    }

    pub fn get(&self, key: &str) -> String {
        if let Some(value) = self.entries.get(key) {
            return value.clone();
        }
        for (code, text) in LOCALES {
            if *code == DEFAULT_LANG {
                if let Some(value) = Self::parse(text).get(key) {
                    return value.clone();
                }
            }
        }
        key.to_string()
    }

    pub fn language(&self) -> &str {
        &self.language
    }
}

static ACTIVE: RwLock<Option<Catalog>> = RwLock::new(None);

/// Language codes that have a `.txt` file in `locales/`.
pub fn available() -> Vec<&'static str> {
    LOCALES.iter().map(|(code, _)| *code).collect()
}

/// Language code and its own name, in `locales/` order (for example `ar`, `العربية`).
pub fn languages() -> Vec<(&'static str, String)> {
    LOCALES
        .iter()
        .map(|(code, text)| {
            let name = Catalog::parse(text)
                .get("language_name")
                .cloned()
                .unwrap_or_else(|| code.to_string());
            (*code, name)
        })
        .collect()
}

/// Turns a locale string like `ar_SA.UTF-8` or `de-DE` into `ar` or `de`.
pub fn normalize(locale: &str) -> String {
    let code = locale
        .split(['.', '@'])
        .next()
        .unwrap_or(locale)
        .split(['_', '-'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase();
    if LOCALES.iter().any(|(known, _)| *known == code) {
        code
    } else {
        DEFAULT_LANG.to_string()
    }
}

/// Reads the language from the system environment (`LC_ALL`, `LC_MESSAGES`,
/// `LANG`). Falls back to English.
pub fn detect_from_env() -> String {
    for name in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(name) {
            if !value.is_empty() {
                let code = normalize(&value);
                if code != DEFAULT_LANG || value.to_ascii_lowercase().starts_with("en") {
                    return code;
                }
            }
        }
    }
    DEFAULT_LANG.to_string()
}

fn load(code: &str) -> Catalog {
    let code = normalize(code);
    let mut entries = HashMap::new();
    for (lang, text) in LOCALES {
        if *lang == DEFAULT_LANG {
            entries.extend(Catalog::parse(text));
        }
    }
    if code != DEFAULT_LANG {
        if let Some((_, text)) = LOCALES.iter().find(|(lang, _)| *lang == code) {
            entries.extend(Catalog::parse(text));
        }
    }
    Catalog {
        entries,
        language: code,
    }
}

fn active() -> std::sync::RwLockReadGuard<'static, Option<Catalog>> {
    ACTIVE.read().unwrap_or_else(|p| p.into_inner())
}

/// Chooses the active language. Call once at startup.
pub fn init(locale: &str) {
    set_language(locale);
}

/// Changes the active language at run time. Returns the normalized code.
pub fn set_language(locale: &str) -> String {
    let catalog = load(locale);
    let code = catalog.language.clone();
    let mut guard = ACTIVE.write().unwrap_or_else(|p| p.into_inner());
    *guard = Some(catalog);
    code
}

pub fn language() -> String {
    match active().as_ref() {
        Some(catalog) => catalog.language().to_string(),
        None => DEFAULT_LANG.to_string(),
    }
}

/// Text for `key` in the active language.
pub fn t(key: &str) -> String {
    match active().as_ref() {
        Some(catalog) => catalog.get(key),
        None => load(DEFAULT_LANG).get(key),
    }
}

/// Text for `key`, with `{name}` placeholders replaced by the given values.
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_locale_names() {
        assert_eq!(normalize("ar_SA.UTF-8"), "ar");
        assert_eq!(normalize("de-DE"), "de");
        assert_eq!(normalize("en_US.UTF-8"), "en");
        assert_eq!(normalize("fr_FR.UTF-8"), "en");
    }

    #[test]
    fn english_is_loaded_and_has_keys() {
        let catalog = load("fr");
        assert_eq!(catalog.language(), "en");
        assert_eq!(catalog.get("refresh"), "Refresh");
    }

    #[test]
    fn arabic_overrides_english() {
        let catalog = load("ar");
        assert_eq!(catalog.language(), "ar");
        assert_ne!(catalog.get("refresh"), "Refresh");
    }

    #[test]
    fn set_language_switches_text() {
        init("en");
        assert_eq!(t("refresh"), "Refresh");
        assert_eq!(set_language("ar"), "ar");
        assert_eq!(language(), "ar");
        assert_ne!(t("refresh"), "Refresh");
        init("en");
        assert_eq!(t("refresh"), "Refresh");
    }

    #[test]
    fn every_language_has_a_native_name() {
        let names = languages();
        assert_eq!(names.len(), LOCALES.len());
        assert!(names
            .iter()
            .any(|(code, name)| *code == "ar" && name == "العربية"));
    }

    #[test]
    fn missing_key_returns_the_key() {
        let catalog = load("en");
        assert_eq!(catalog.get("no_such_key"), "no_such_key");
    }

    #[test]
    fn every_locale_has_the_same_keys_as_english() {
        let english = load("en");
        for (code, text) in LOCALES {
            let entries = Catalog::parse(text);
            for key in english.entries.keys() {
                assert!(
                    entries.contains_key(key),
                    "{code}.txt is missing key: {key}"
                );
            }
        }
    }
}
