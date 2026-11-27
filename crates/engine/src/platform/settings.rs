//! What the app remembers about this machine rather than about a project (Mac: `UserDefaults`):
//! `~/.config/multicorder/settings.json`, a flat JSON object. Entries this version does not know
//! are left as they are.

use serde_json::{Map, Value};
use std::path::PathBuf;

/// Tests keep their settings in a file of their own (set here rather than through the
/// environment, which other tests are reading at the same time).
#[cfg(test)]
pub(crate) static TEST_FILE: parking_lot::Mutex<Option<PathBuf>> = parking_lot::Mutex::new(None);

pub fn path() -> PathBuf {
    #[cfg(test)]
    if let Some(file) = TEST_FILE.lock().clone() {
        return file;
    }
    super::config_dir().join("settings.json")
}

fn read() -> Map<String, Value> {
    std::fs::read_to_string(path()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write(map: &Map<String, Value>) -> std::io::Result<()> {
    let path = path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written next to it and moved into place: a crash in between leaves the old file whole.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(map).unwrap_or_default())?;
    std::fs::rename(&tmp, &path)
}

/// A text entry (`None`: not there).
pub fn text(key: &str) -> Option<String> {
    read().get(key).and_then(|v| v.as_str()).map(str::to_string)
}

/// Set a text entry, or remove it with `None`.
pub fn set_text(key: &str, value: Option<&str>) -> std::io::Result<()> {
    let mut map = read();
    match value {
        Some(v) => map.insert(key.to_string(), Value::String(v.to_string())),
        None => map.remove(key),
    };
    write(&map)
}
