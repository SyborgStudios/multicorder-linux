//! Secrets (stream keys) live in the desktop keyring, not in the project file (Mac: Keychain).
//!
//! The interface draws from here every frame, so values are cached in memory. Without a keyring
//! service (a bare window manager with none installed) a key lasts until the app quits: it is
//! never written to disk in the clear.

use crate::platform::secrets;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

fn cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Set once the keyring could not be reached: secrets then only last for this session.
static UNAVAILABLE: AtomicBool = AtomicBool::new(false);

/// False once storing or reading failed for lack of a keyring service.
pub fn persistent() -> bool {
    !UNAVAILABLE.load(Ordering::Relaxed)
}

pub fn get(name: &str) -> Option<String> {
    if let Some(v) = cache().lock().get(name) {
        return v.clone();
    }
    // Not under the lock: the keyring may show an unlock dialog.
    let value = match secrets::lookup(name) {
        Ok(v) => v,
        Err(e) => {
            if !UNAVAILABLE.swap(true, Ordering::Relaxed) {
                eprintln!("Keyring: {e:#}");
            }
            None
        }
    };
    cache().lock().entry(name.to_string()).or_insert(value).clone()
}

/// Store a secret; an empty value removes it. False if it only lasts for this session.
pub fn set(name: &str, value: &str) -> bool {
    let stored = if value.is_empty() { None } else { Some(value.to_string()) };
    cache().lock().insert(name.to_string(), stored);
    let result = if value.is_empty() { secrets::delete(name) } else { secrets::store(name, &format!("Multicorder: {name}"), value) };
    match result {
        Ok(()) => {
            UNAVAILABLE.store(false, Ordering::Relaxed);
            true
        }
        Err(e) => {
            if !UNAVAILABLE.swap(true, Ordering::Relaxed) {
                eprintln!("Keyring: {e:#}");
            }
            false
        }
    }
}

/// Name of the key of a stream node.
pub fn stream_key_name(node: uuid::Uuid) -> String {
    format!("stream-key/{node}")
}
