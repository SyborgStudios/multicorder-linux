//! Ordner und Dateinamen der Aufnahmen (Mac: `MediaEngine.swift`, `TakeImport.swift`).

use crate::i18n::tr;
use crate::project::is_untitled;
use std::path::{Path, PathBuf};

/// Projektname als Ordnername: „/“ „:“ (und unter Windows \ * ? " < > |) → „-“, getrimmt,
/// führende Punkte weg, höchstens 120 Zeichen.
pub fn sanitize(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| if matches!(c, '/' | ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '-' } else { c })
        .collect();
    let trimmed = replaced.trim().trim_start_matches('.').trim();
    let mut out: String = trimmed.chars().take(120).collect();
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

/// `<Node-Name> yyyy-MM-dd HH-mm-ss.<ext>`, bei Kollision „ (2)“, „ (3)“ …
pub fn take_file(folder: &Path, node_name: &str, stamp: &str, ext: &str) -> PathBuf {
    let base = sanitize(&format!("{node_name} {stamp}"));
    let first = folder.join(format!("{base}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|i| folder.join(format!("{base} ({i}).{ext}"))).find(|p| !p.exists()).unwrap()
}
