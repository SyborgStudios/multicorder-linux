//! Small services of the desktop: the trash, keeping the machine awake, the UI language.

use ashpd::desktop::inhibit::{InhibitFlags, InhibitProxy};
use ashpd::desktop::Request;
use mc_model::i18n::tr;
use parking_lot::Mutex;
use std::path::PathBuf;

/// Move files to the trash (they can be restored). False if that did not work.
pub fn move_to_trash(files: &[PathBuf]) -> bool {
    let existing: Vec<&PathBuf> = files.iter().filter(|f| f.exists()).collect();
    existing.is_empty() || trash::delete_all(existing).is_ok()
}

/// What keeps the machine awake; letting go of it lets it sleep again.
enum Awake {
    /// An inhibitor lock of the login manager (systemd-logind): held as long as the file is open
    Login(#[allow(dead_code)] std::os::fd::OwnedFd),
    /// A request through the desktop portal (sandboxed, or no systemd)
    Portal(Box<Request<()>>),
}

static AWAKE: Mutex<Option<Awake>> = Mutex::new(None);
/// What was asked for last (the lock itself arrives a moment later).
static WANTED: Mutex<bool> = Mutex::new(false);
/// Who wants the machine kept awake right now: the take, the render (`AwakeFor`)
static REASONS: Mutex<[bool; 2]> = Mutex::new([false; 2]);

/// What the machine is kept awake for. A take and a render can run at the same time: the one
/// that ends first must not let go for the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AwakeFor {
    Take = 0,
    Render = 1,
}

/// Ask the login manager not to suspend or idle. This is what holds on every systemd desktop,
/// whatever the portal's backend makes of an inhibit request.
async fn login_lock(reason: &str) -> zbus::Result<std::os::fd::OwnedFd> {
    let system = zbus::Connection::system().await?;
    let reply = system
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &("sleep:idle", "Multicorder", reason, "block"),
        )
        .await?;
    let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
    Ok(fd.into())
}

async fn hold_awake() -> Option<Awake> {
    let reason = tr("Aufnahme läuft", "Recording in progress");
    if let Ok(fd) = login_lock(reason).await {
        return Some(Awake::Login(fd));
    }
    let held = async {
        let proxy = InhibitProxy::new().await?;
        proxy.inhibit(None, InhibitFlags::Suspend | InhibitFlags::Idle, reason).await
    }
    .await;
    match held {
        Ok(request) => Some(Awake::Portal(Box::new(request))),
        Err(e) => {
            eprintln!("The machine could not be kept awake: {e}");
            None
        }
    }
}

async fn let_go(awake: Awake) {
    match awake {
        Awake::Login(fd) => drop(fd),
        Awake::Portal(request) => {
            let _ = request.close().await;
        }
    }
}

/// What is keeping the machine awake right now, for diagnostics.
pub fn awake_through() -> &'static str {
    match &*AWAKE.lock() {
        Some(Awake::Login(_)) => "login manager",
        Some(Awake::Portal(_)) => "portal",
        None => "nothing",
    }
}

/// Keep the machine from suspending or idling while recording or rendering (Mac: IOPMAssertion)
/// – for as long as either of them asks for it.
pub fn set_sleep_blocked(reason: AwakeFor, on: bool) {
    let on = {
        let mut reasons = REASONS.lock();
        reasons[reason as usize] = on;
        reasons.iter().any(|wanted| *wanted)
    };
    {
        let mut wanted = WANTED.lock();
        if *wanted == on {
            return;
        }
        *wanted = on;
    }
    mc_engine::platform::runtime().spawn(async move {
        if on {
            if let Some(awake) = hold_awake().await {
                // Stopped again in the meantime: let go at once
                if *WANTED.lock() {
                    *AWAKE.lock() = Some(awake);
                } else {
                    let_go(awake).await;
                }
            }
        } else {
            let awake = AWAKE.lock().take();
            if let Some(awake) = awake {
                let_go(awake).await;
            }
        }
    });
}

/// Tell the portals who this is. A program started from its desktop entry is recognised by the
/// desktop itself; one started any other way (a terminal, a script) has no identity, and some
/// portals – global shortcuts for one – then refuse to work. Has to happen before the first
/// portal call. Needs the desktop entry to be installed; `false` if the desktop would not have it.
pub fn register_with_portals() -> bool {
    let Ok(id) = ashpd::AppID::try_from(crate::APP_ID) else { return false };
    match mc_engine::platform::block_on(ashpd::register_host_app(id)) {
        Ok(()) => true,
        Err(e) => {
            *REGISTRATION_ERROR.lock() = Some(e.to_string());
            false
        }
    }
}

static REGISTRATION_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Why the desktop did not take the registration, if it did not.
pub fn registration_error() -> Option<String> {
    REGISTRATION_ERROR.lock().clone()
}

/// Language of the desktop (German, otherwise English); `MULTICORDER_LANG=en|de` overrides.
pub fn detect_language() {
    use mc_model::i18n::{set_lang, Lang};
    let lang = match std::env::var("MULTICORDER_LANG").ok().as_deref() {
        Some("en") => Lang::En,
        Some("de") => Lang::De,
        _ if mc_engine::platform::system_language_is_german() => Lang::De,
        _ => Lang::En,
    };
    set_lang(lang);
}
