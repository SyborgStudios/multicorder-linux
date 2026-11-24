//! How long nobody has touched keyboard or mouse (Mac: `CGEventSource`; Windows:
//! `GetLastInputInfo`). Smart Cut uses it: pauses in typing, "speaker large when nobody types".
//!
//! Wayland has no call for it, only a notification after a set time without input
//! (`ext-idle-notify-v1`). One second is asked for: the notification marks the last input as one
//! second ago, "resumed" as now. Where the compositor offers it, the variant that ignores idle
//! inhibitors is used – Multicorder holds one itself while recording.
//! On desktops without the protocol the time is unknown and counts as "just now".

use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{self, ExtIdleNotificationV1};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

/// After this long without input the compositor reports "idle".
const NOTICE: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Shared {
    /// The moment of the last input, once the compositor has reported idleness (None: active)
    idle_since: Mutex<Option<Instant>>,
    available: AtomicBool,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| {
        std::thread::Builder::new()
            .name("idle".into())
            .spawn(|| {
                if let Err(e) = watch() {
                    shared().available.store(false, Ordering::Relaxed);
                    eprintln!("Idle time unknown on this desktop: {e}");
                }
            })
            .ok();
        Shared::default()
    })
}

struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ExtIdleNotifierV1, ()> for State {
    fn event(_: &mut Self, _: &ExtIdleNotifierV1, _: <ExtIdleNotifierV1 as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(_: &mut Self, _: &ExtIdleNotificationV1, event: ext_idle_notification_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_idle_notification_v1::Event::Idled => *shared().idle_since.lock() = Some(Instant::now() - NOTICE),
            ext_idle_notification_v1::Event::Resumed => *shared().idle_since.lock() = None,
            _ => {}
        }
    }
}

fn watch() -> anyhow::Result<()> {
    use wayland_client::Proxy;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
    let handle = queue.handle();
    let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 1..=2, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ())?;
    let millis = NOTICE.as_millis() as u32;
    let _notification = if notifier.version() >= 2 {
        notifier.get_input_idle_notification(millis, &seat, &handle, ())
    } else {
        notifier.get_idle_notification(millis, &seat, &handle, ())
    };
    shared().available.store(true, Ordering::Relaxed);
    let mut state = State;
    loop {
        queue.blocking_dispatch(&mut state)?;
    }
}

/// Start watching (the first question would otherwise come back empty).
pub fn start() {
    let _ = shared();
}

/// Seconds since the last keyboard or mouse input anywhere. 0 while somebody is at work, and
/// also where the desktop does not tell.
pub fn seconds_since_input() -> f64 {
    let s = shared();
    if !s.available.load(Ordering::Relaxed) {
        return 0.0;
    }
    s.idle_since.lock().map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0)
}
