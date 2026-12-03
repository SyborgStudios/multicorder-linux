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

/// Name under which the server is kept that a stream node's key was entered for.
fn stream_destination_name(node: uuid::Uuid) -> String {
    format!("stream-key-for/{node}")
}

/// The key of a stream node, as far as it may be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamKey {
    /// The key, entered for the server the stream sends to
    Usable(String),
    /// None was entered
    Missing,
    /// A key is there, but it was entered for another server (named, if it is known): it is not
    /// sent to this one
    ForAnotherServer(Option<String>),
}

impl StreamKey {
    pub fn is_usable(&self) -> bool {
        matches!(self, StreamKey::Usable(_))
    }
}

/// Store the key of a stream node (an empty one removes it), together with the server it is
/// for. False if it only lasts for this session.
pub fn set_stream_key(node: uuid::Uuid, key: &str, destination: &str) -> bool {
    let stored = set(&stream_key_name(node), key);
    let bound = set(&stream_destination_name(node), if key.trim().is_empty() { "" } else { destination });
    stored && bound
}

/// The key of a stream node for sending to `destination`.
///
/// A key is kept under its node's id, and the id is in the project file – which also says where
/// the stream goes. So the key alone is not enough: a project file from someone else, with the
/// same node and another server, would have the key sent there on Record. The server the key was
/// entered for is kept with it, in the keyring, and the key is only handed out for that one.
///
/// `from_the_project`: the server is one typed in (and so one a project file can name), not a
/// service's own. A key stored before servers were kept with keys is taken to be for a service's
/// own server – that address is the program's, no file can change it – but not for a typed-in one.
pub fn stream_key(node: uuid::Uuid, destination: &str, from_the_project: bool) -> StreamKey {
    let key = get(&stream_key_name(node)).unwrap_or_default();
    if key.trim().is_empty() {
        return StreamKey::Missing;
    }
    match get(&stream_destination_name(node)) {
        Some(entered_for) if entered_for == destination => StreamKey::Usable(key),
        Some(entered_for) => StreamKey::ForAnotherServer(Some(entered_for)),
        None if !from_the_project => {
            set(&stream_destination_name(node), destination);
            StreamKey::Usable(key)
        }
        None => StreamKey::ForAnotherServer(None),
    }
}

/// What to tell about a key that is there but not for this server.
pub fn other_server_notice(entered_for: Option<&str>) -> String {
    use mc_model::i18n::tr;
    match entered_for {
        Some(server) => tr(
            "Der Stream-Schlüssel wurde für einen anderen Server eingegeben ({}). Gib ihn für diesen neu ein.",
            "The stream key was entered for another server ({}). Enter it again for this one.",
        )
        .replace("{}", server),
        None => tr(
            "Der Stream-Schlüssel wurde eingegeben, bevor Multicorder sich den Server dazu merkte. Gib ihn für diesen Server neu ein.",
            "The stream key was entered before Multicorder kept the server with it. Enter it again for this server.",
        )
        .to_string(),
    }
}
