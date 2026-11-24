//! Sprache der Oberfläche (Deutsch/Englisch wie am Mac). Die App setzt sie beim Start.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    LANG.store(matches!(lang, Lang::En) as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::De
    }
}

/// Text in der aktuellen Sprache.
pub fn tr(de: &'static str, en: &'static str) -> &'static str {
    match lang() {
        Lang::De => de,
        Lang::En => en,
    }
}

/// Alle Schreibweisen eines Textes (z. B. um „Unbenanntes Projekt“ in jeder Sprache zu erkennen).
pub fn all(de: &'static str, en: &'static str) -> [&'static str; 2] {
    [de, en]
}

/// A keyboard shortcut written with the German key names, in the current language:
/// `Strg+Umschalt+S` → `Ctrl+Shift+S`.
pub fn keys(shortcut: &str) -> String {
    match lang() {
        Lang::De => shortcut.to_string(),
        Lang::En => shortcut
            .replace("Strg", "Ctrl")
            .replace("Umschalt", "Shift")
            .replace("Entf", "Del")
            .replace("Mausrad", "Wheel")
            .replace("beim Ziehen", "while dragging"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_follow_the_language() {
        // Other tests may switch the language: look at both in one place
        let before = lang();
        set_lang(Lang::En);
        assert_eq!(keys("Strg+Umschalt+S"), "Ctrl+Shift+S");
        assert_eq!(keys("Strg beim Ziehen"), "Ctrl while dragging");
        assert_eq!(keys("Strg+Alt+1–9"), "Ctrl+Alt+1–9");
        set_lang(Lang::De);
        assert_eq!(keys("Strg+Umschalt+S"), "Strg+Umschalt+S");
        set_lang(before);
    }
}
