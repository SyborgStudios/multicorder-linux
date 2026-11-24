//! Screen and window capture through the desktop portal (`org.freedesktop.portal.ScreenCast`).
//!
//! Under Wayland an application can neither list screens and windows nor capture one by itself:
//! the desktop shows its own picker, and what the user chose arrives as a PipeWire video stream.
//! The portal hands out a restore token with each successful start; with it the same source comes
//! back the next time without asking. Tokens are per machine, so they live in the state folder,
//! keyed by node, and not in the project file.

use super::{runtime, state_dir};
use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
use ashpd::desktop::{PersistMode, ResponseError, Session};
use mc_model::i18n::tr;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    Screen,
    Window,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CastError {
    /// The picker was closed without a choice. Asking again is up to the user.
    Cancelled,
    /// No portal on this desktop, or it cannot capture this kind of source.
    Unavailable(String),
    Failed(String),
}

impl std::fmt::Display for CastError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CastError::Cancelled => f.write_str(tr("Auswahl abgebrochen", "Nothing was chosen")),
            CastError::Unavailable(m) | CastError::Failed(m) => f.write_str(m),
        }
    }
}

/// A running capture: the PipeWire connection and the node carrying the picture. Dropping it ends
/// the capture (the desktop's "is being shared" indicator goes away).
pub struct ScreenCast {
    pub fd: OwnedFd,
    pub node_id: u32,
    /// Size announced by the portal, if any (the stream itself is authoritative)
    pub size: Option<(u32, u32)>,
    session: Option<Arc<Session<'static, Screencast<'static>>>>,
    /// Set when the desktop closed the session ("stop sharing" in its indicator)
    closed: Arc<AtomicBool>,
    /// Dropped with the capture: the task listening for that ends
    _listening: Option<tokio::sync::oneshot::Sender<()>>,
}

impl ScreenCast {
    /// The desktop ended the capture.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn new(fd: OwnedFd, node_id: u32, size: Option<(u32, u32)>, session: Session<'static, Screencast<'static>>) -> ScreenCast {
        use futures_util::future::{select, Either};
        use futures_util::StreamExt;
        let session = Arc::new(session);
        let closed = Arc::new(AtomicBool::new(false));
        let (listening, gone) = tokio::sync::oneshot::channel::<()>();
        runtime().spawn({
            let (session, closed) = (session.clone(), closed.clone());
            async move {
                let Ok(signals) = session.receive_closed().await else { return };
                let mut signals = std::pin::pin!(signals);
                if let Either::Left((Some(()), _)) = select(signals.next(), gone).await {
                    closed.store(true, Ordering::SeqCst);
                }
            }
        });
        ScreenCast { fd, node_id, size, session: Some(session), closed, _listening: Some(listening) }
    }
}

impl Drop for ScreenCast {
    fn drop(&mut self) {
        self._listening.take();
        if let Some(session) = self.session.take() {
            runtime().spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}

fn describe(e: &ashpd::Error) -> CastError {
    match e {
        ashpd::Error::Response(ResponseError::Cancelled) => CastError::Cancelled,
        ashpd::Error::PortalNotFound(_) | ashpd::Error::RequiresVersion(..) => CastError::Unavailable(
            tr(
                "Dieser Desktop bietet keine Bildschirmaufnahme an (xdg-desktop-portal fehlt).",
                "This desktop offers no screen capture (xdg-desktop-portal is missing).",
            )
            .to_string(),
        ),
        other => CastError::Failed(other.to_string()),
    }
}

/// A request to the desktop that may be waiting for the user's choice. Dropping it withdraws the
/// request: the picker closes.
pub struct PendingCast {
    result: std::sync::mpsc::Receiver<Result<ScreenCast, CastError>>,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    answered: std::cell::Cell<bool>,
}

impl PendingCast {
    /// The outcome, if it is there within `timeout`. `None`: the user has not chosen yet.
    pub fn wait(&self, timeout: std::time::Duration) -> Option<Result<ScreenCast, CastError>> {
        let outcome = match self.result.recv_timeout(timeout) {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Some(Err(CastError::Failed("screen capture request was lost".into()))),
        };
        if outcome.is_some() {
            self.answered.set(true);
        }
        outcome
    }
}

impl Drop for PendingCast {
    fn drop(&mut self) {
        if self.answered.get() {
            return;
        }
        // Withdraw, and stay until the desktop has been told: if the program ends right after
        // this (quitting with the picker open), the picker would otherwise stay on the screen.
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
        let _ = self.result.recv_timeout(std::time::Duration::from_millis(1500));
    }
}

/// Ask the desktop for a screen or window and start capturing it. Returns at once; the picker (if
/// one is needed) is answered later. `node` keys the restore token: the same node gets the same
/// source back without the picker.
pub fn start(kind: CaptureKind, show_cursor: bool, node: Uuid) -> PendingCast {
    let (tx, rx) = std::sync::mpsc::channel();
    let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
    runtime().spawn(async move {
        // If nobody waits any more, the capture is dropped again and its session closes.
        let _ = tx.send(negotiate(kind, show_cursor, node, cancel_rx).await);
    });
    PendingCast { result: rx, cancel: Some(cancel_tx), answered: std::cell::Cell::new(false) }
}

/// Only one picker at a time: several at once could not be told apart.
fn picker_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(Default::default)
}

async fn negotiate(kind: CaptureKind, show_cursor: bool, node: Uuid, mut cancel: tokio::sync::oneshot::Receiver<()>) -> Result<ScreenCast, CastError> {
    use futures_util::future::{select, Either};
    let _turn = match select(std::pin::pin!(picker_lock().lock()), &mut cancel).await {
        Either::Left((guard, _)) => guard,
        Either::Right(_) => return Err(CastError::Cancelled),
    };
    let proxy = Screencast::new().await.map_err(|e| describe(&e))?;
    let wanted = match kind {
        CaptureKind::Screen => SourceType::Monitor,
        CaptureKind::Window => SourceType::Window,
    };
    // Portals for some compositors capture whole screens only.
    if let Ok(types) = proxy.available_source_types().await {
        if !types.is_empty() && !types.contains(wanted) {
            return Err(CastError::Unavailable(
                match kind {
                    CaptureKind::Window => tr("Dieser Desktop kann keine einzelnen Fenster aufnehmen.", "This desktop cannot capture single windows."),
                    CaptureKind::Screen => tr("Dieser Desktop kann keine Bildschirme aufnehmen.", "This desktop cannot capture screens."),
                }
                .to_string(),
            ));
        }
    }
    let cursor = {
        let modes = proxy.available_cursor_modes().await.unwrap_or_default();
        let want = if show_cursor { CursorMode::Embedded } else { CursorMode::Hidden };
        if modes.is_empty() || modes.contains(want) {
            want
        } else if modes.contains(CursorMode::Embedded) {
            CursorMode::Embedded
        } else {
            CursorMode::Hidden
        }
    };
    let token = tokens().get(node);

    // Persistence needs version 4 of the portal. Should an older one refuse the call because of
    // the option, ask once more without it – but only then: an answer from the picker, "no"
    // included, is final, or declining would bring the picker up a second time.
    let mut attempt = 0;
    let (session, response) = loop {
        let persist = attempt == 0;
        let session = proxy.create_session().await.map_err(|e| describe(&e))?;
        let choose = async {
            let chosen = proxy
                .select_sources(
                    &session,
                    cursor,
                    wanted.into(),
                    false,
                    if persist { token.as_deref() } else { None },
                    if persist { PersistMode::ExplicitlyRevoked } else { PersistMode::DoNot },
                )
                .await
                .map_err(|e| (e, true))?;
            // Some desktops show their picker here (Hyprland), others at the start (GNOME, KDE)
            chosen.response().map_err(|e| (e, false))?;
            proxy.start(&session, None).await.map_err(|e| (e, false))?.response().map_err(|e| (e, false))
        };
        let outcome = match select(std::pin::pin!(choose), &mut cancel).await {
            Either::Left((result, _)) => Some(result),
            Either::Right(_) => None,
        };
        match outcome {
            Some(Ok(response)) => break (session, response),
            // Withdrawn: the session is closed. Most desktops take their picker away with it;
            // Hyprland's stays until it is dismissed, and what is chosen there then goes nowhere.
            None => {
                let _ = session.close().await;
                return Err(CastError::Cancelled);
            }
            Some(Err((e, option_refused))) => {
                let _ = session.close().await;
                let error = describe(&e);
                if !option_refused || !persist || error == CastError::Cancelled {
                    return Err(error);
                }
                attempt += 1;
            }
        }
    };

    match response.restore_token() {
        Some(t) => tokens().set(node, t),
        // A token is good for one start only: without a new one the old one is used up.
        None => tokens().remove(node),
    }
    let Some(stream) = response.streams().first() else {
        let _ = session.close().await;
        return Err(CastError::Failed(tr("Der Desktop hat kein Bild geliefert.", "The desktop delivered no picture.").to_string()));
    };
    let node_id = stream.pipe_wire_node_id();
    let size = stream.size().filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| (w as u32, h as u32));
    let fd = match proxy.open_pipe_wire_remote(&session).await {
        Ok(fd) => fd,
        Err(e) => {
            let _ = session.close().await;
            return Err(describe(&e));
        }
    };
    Ok(ScreenCast::new(fd, node_id, size, session))
}

// ---------- restore tokens ----------

pub struct Tokens {
    path: PathBuf,
    map: Mutex<HashMap<String, String>>,
}

/// The restore tokens of this machine (`screencast-tokens.json` in the state folder).
pub fn tokens() -> &'static Tokens {
    static TOKENS: OnceLock<Tokens> = OnceLock::new();
    TOKENS.get_or_init(|| Tokens::load(state_dir().join("screencast-tokens.json")))
}

impl Tokens {
    fn load(path: PathBuf) -> Tokens {
        let map = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        Tokens { path, map: Mutex::new(map) }
    }

    pub fn get(&self, node: Uuid) -> Option<String> {
        self.map.lock().get(&node.to_string()).cloned()
    }

    pub fn set(&self, node: Uuid, token: &str) {
        let mut map = self.map.lock();
        map.insert(node.to_string(), token.to_string());
        self.save(&map);
    }

    /// Forget the source of a node: the next start asks again.
    pub fn remove(&self, node: Uuid) {
        let mut map = self.map.lock();
        if map.remove(&node.to_string()).is_some() {
            self.save(&map);
        }
    }

    /// Drop tokens of nodes that no longer exist in any open project.
    pub fn retain(&self, alive: &[Uuid]) {
        let mut map = self.map.lock();
        let before = map.len();
        map.retain(|k, _| alive.iter().any(|id| id.to_string() == *k));
        if map.len() != before {
            self.save(&map);
        }
    }

    /// A token lets this app capture the screen again without asking: keep the file private.
    fn save(&self, map: &HashMap<String, String>) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Some(dir) = self.path.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let Ok(text) = serde_json::to_string_pretty(map) else { return };
        let tmp = self.path.with_extension("json.part");
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(text.as_bytes()));
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_survive_a_reload_and_stay_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("mc-tokens-{}", Uuid::new_v4()));
        let path = dir.join("screencast-tokens.json");
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        {
            let t = Tokens::load(path.clone());
            assert_eq!(t.get(a), None);
            t.set(a, "first");
            t.set(b, "second");
            t.set(a, "third");
        }
        let t = Tokens::load(path.clone());
        assert_eq!(t.get(a).as_deref(), Some("third"));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        t.retain(&[b]);
        assert_eq!(Tokens::load(path.clone()).get(a), None);
        assert_eq!(Tokens::load(path).get(b).as_deref(), Some("second"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
