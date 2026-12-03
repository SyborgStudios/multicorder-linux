//! Ordner und Dateinamen der Aufnahmen (Mac: `MediaEngine.swift`, `TakeImport.swift`).

use crate::i18n::tr;
use crate::project::is_untitled;
use std::path::{Path, PathBuf};

/// The longest folder name `sanitize` leaves, in characters.
const MAX_NAME: usize = 120;

/// Projektname als Ordnername: „/“ „:“ (und unter Windows \ * ? " < > |) → „-“, getrimmt,
/// führende Punkte weg, höchstens 120 Zeichen.
pub fn sanitize(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| if matches!(c, '/' | ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c })
        .collect();
    let trimmed = replaced.trim().trim_start_matches('.').trim();
    let mut out: String = trimmed.chars().take(MAX_NAME).collect();
    // Windows mag keine Namen, die mit Punkt oder Leerzeichen enden.
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Unterordner des Projekts. Unbenannte Projekte bekommen „Unbenanntes Projekt N“ mit dem
/// kleinsten N, das in keinem der Basisordner existiert; der Name wird im Projekt gemerkt.
pub fn project_folder(project_name: &str, remembered: Option<&str>, bases: &[PathBuf]) -> String {
    if !is_untitled(project_name) {
        let s = sanitize(project_name);
        if !s.is_empty() {
            return s;
        }
    }
    if let Some(r) = remembered {
        return r.to_string();
    }
    let base = tr("Unbenanntes Projekt", "Untitled Project");
    (1..)
        .map(|n| format!("{base} {n}"))
        .find(|candidate| !bases.iter().any(|b| b.join(candidate).exists()))
        .unwrap()
}

/// The name of a new project whose folder in `base` (the recordings folder) holds no recordings
/// yet: `name`, otherwise "name 2", "name 3" …
pub fn fresh_name(name: &str, base: Option<&Path>) -> String {
    let Some(base) = base else { return name.to_string() };
    // A name that leaves no folder name (only dots) has no folder of its own to look into –
    // `base` itself is not it. Its project counts as unnamed (`project_folder`).
    if sanitize(name).is_empty() {
        return name.to_string();
    }
    let is_taken = |candidate: &str| {
        std::fs::read_dir(base.join(sanitize(candidate)))
            .map(|entries| entries.flatten().any(|e| !e.file_name().to_string_lossy().starts_with('.')))
            .unwrap_or(false)
    };
    if !is_taken(name) {
        return name.to_string();
    }
    (2u64..)
        .map(|n| {
            // The number has to survive `sanitize`'s cut: a long name is shortened to make room
            // for it, or every candidate would name the same folder and the search never end.
            let number = format!(" {n}");
            let stem: String = name.chars().take(MAX_NAME.saturating_sub(number.chars().count())).collect();
            format!("{}{number}", stem.trim_end())
        })
        .find(|c| !is_taken(c))
        .unwrap()
}

/// The first "Untitled Project N" that is not in `existing`.
pub fn next_untitled(existing: &std::collections::HashSet<String>) -> String {
    let base = tr("Unbenanntes Projekt", "Untitled Project");
    (1..).map(|n| format!("{base} {n}")).find(|c| !existing.contains(c)).unwrap()
}

/// `<Node-Name> yyyy-MM-dd HH-mm-ss.<ext>`, bei Kollision „ (2)“, „ (3)“ …
pub fn take_file(folder: &Path, node_name: &str, stamp: &str, ext: &str) -> PathBuf {
    let base = sanitize(&format!("{node_name} {stamp}"));
    let first = folder.join(format!("{base}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|i| folder.join(format!("{base} ({i}).{ext}"))).find(|p| !p.exists()).unwrap()
}
