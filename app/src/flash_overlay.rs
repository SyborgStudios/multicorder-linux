//! The flashes of "Check Sync …" (Mac: `FlashOverlay` in `Sync/SyncCheck.swift`): a black surface
//! over every screen that turns white for each flash – black to white gives the camera the
//! biggest jump, even in a bright room.
//!
//! The surfaces are the overlay's own, plain Wayland windows with two solid pictures each, on a
//! thread of their own: the main window is not touched (changing it to full screen and back made
//! its drawing stall now and then), and nothing waits on the graphics driver. For every flash the
//! desktop is asked when it was really on screen (`wp_presentation`, the counterpart of the Mac's
//! display link time) – the check needs the moment the light went out to the camera, not the
//! moment it was drawn.
//!
//! `FlashOverlay::open` gives None under X11 or where the desktop lacks what this needs; the
//! check then flashes the main window where it is and assumes a usual time.

use eframe::egui_wgpu::wgpu::rwh::{HasDisplayHandle, RawDisplayHandle};
use mc_engine::clock;
use mc_engine::live_sync::FLASH_LENGTH;
use parking_lot::Mutex;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use wayland_client::backend::Backend;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::presentation_time::client::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{self, WpPresentationFeedback};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

/// Until the desktop has said how long it takes: a frame is on screen about this long after it is
/// handed over.
const USUAL_LATENCY: f64 = 0.02;
/// How long the desktop's word on a flash is waited for (it comes within a refresh or two). After
/// that the flash counts as shown the usual time after it was handed over.
const NO_ANSWER: f64 = 0.25;
/// The Escape key, as keyboards report it.
const KEY_ESC: u32 = 1;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// Escape was pressed on the overlay, or the desktop closed it
    cancelled: AtomicBool,
    /// When each flash is due (host seconds); empty until known
    flashes: Mutex<Vec<f64>>,
    /// Flashes the desktop reported on screen: (index, host seconds)
    shown: Mutex<Vec<(usize, f64)>>,
    /// Pictures handed to the desktop, and how many of them it reported on screen
    handed_over: AtomicU32,
    reported: AtomicU32,
    /// Screens covered
    screens: AtomicU32,
}

pub struct FlashOverlay {
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for FlashOverlay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The display's address may go to the overlay's thread: the window library keeps the display
/// alive as long as the app runs, and the overlay is closed (its thread joined) before that ends.
struct DisplayPointer(*mut std::ffi::c_void);
unsafe impl Send for DisplayPointer {}

impl FlashOverlay {
    /// Dark surfaces over all screens, if this is a Wayland desktop that can say when a picture
    /// was shown.
    pub fn open(frame: &eframe::Frame) -> Option<FlashOverlay> {
        let RawDisplayHandle::Wayland(display) = frame.display_handle().ok()?.as_raw() else { return None };
        let display = DisplayPointer(display.display.as_ptr());
        let shared = Arc::new(Shared::default());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("sync-flashes".into())
            .spawn(move || {
                let display = display;
                // Safety: see `DisplayPointer`. What is created here gets its events through a
                // queue of its own; nothing of the window library's is touched.
                let connection = Connection::from_backend(unsafe { Backend::from_foreign_display(display.0.cast()) });
                match Overlay::open(&connection, thread_shared.clone()) {
                    Some((mut overlay, mut queue)) => {
                        let _ = ready_tx.send(true);
                        overlay.run(&mut queue, &thread_shared);
                    }
                    None => {
                        let _ = ready_tx.send(false);
                    }
                }
            })
            .ok()?;
        let overlay = FlashOverlay { shared, thread: Some(thread) };
        // (dropping `overlay` on the way out joins the thread)
        ready_rx.recv().ok().filter(|ready| *ready).map(|_| overlay)
    }

    /// When the flashes are due (host seconds).
    pub fn set_flashes(&self, flashes: Vec<f64>) {
        *self.shared.flashes.lock() = flashes;
    }

    /// Flashes reported on screen since the last call: (index, host seconds).
    pub fn take_shown(&self) -> Vec<(usize, f64)> {
        std::mem::take(&mut *self.shared.shown.lock())
    }

    /// Escape was pressed on the overlay, or the desktop closed it.
    pub fn cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::Relaxed)
    }

    /// (screens covered, pictures handed to the desktop, of those reported on screen)
    pub fn counts(&self) -> (u32, u32, u32) {
        let get = |n: &AtomicU32| n.load(Ordering::Relaxed);
        (get(&self.shared.screens), get(&self.shared.handed_over), get(&self.shared.reported))
    }
}

/// One screen's surface.
struct Screen {
    surface: wl_surface::WlSurface,
    xdg_surface: xdg_surface::XdgSurface,
    toplevel: xdg_toplevel::XdgToplevel,
    /// Size the desktop last asked for
    wanted: (i32, i32),
    /// Black and white pictures of the size they were made for
    pictures: Option<(wl_buffer::WlBuffer, wl_buffer::WlBuffer, (i32, i32))>,
    /// The desktop has said how large the surface is to be
    configured: bool,
    /// What it shows (None: nothing handed over yet)
    lit: Option<bool>,
}

/// What a picture handed to the desktop was: the flash it lit (None: dark) and when it was handed
/// over.
#[derive(Clone, Copy)]
struct Handed {
    flash: Option<usize>,
    at: f64,
}

struct Overlay {
    shared: Arc<Shared>,
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    wm: xdg_wm_base::XdgWmBase,
    presentation: WpPresentation,
    /// The clock the desktop stamps presentations with (`clock_gettime` id)
    clock: Option<u32>,
    screens: Vec<Screen>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    /// Seconds from handing a picture over to its being on screen, as it has been so far
    latency: f64,
    /// Seconds from one refresh of the screen to the next
    refresh: f64,
    /// Flashes handed over that the desktop has not answered for yet: (index, when handed over)
    unanswered: Vec<(usize, f64)>,
}

impl Overlay {
    fn open(connection: &Connection, shared: Arc<Shared>) -> Option<(Overlay, EventQueue<Overlay>)> {
        let (globals, mut queue) = registry_queue_init::<Overlay>(connection).ok()?;
        let handle = queue.handle();
        let compositor: wl_compositor::WlCompositor = globals.bind(&handle, 4..=6, ()).ok()?;
        let shm: wl_shm::WlShm = globals.bind(&handle, 1..=1, ()).ok()?;
        let wm: xdg_wm_base::XdgWmBase = globals.bind(&handle, 1..=5, ()).ok()?;
        let presentation: WpPresentation = globals.bind(&handle, 1..=1, ()).ok()?;
        // Keys (Escape) and the pointer (hidden over the overlay) – fine without
        let _seat: Option<wl_seat::WlSeat> = globals.bind(&handle, 1..=7, ()).ok();
        let outputs: Vec<wl_output::WlOutput> = globals
            .contents()
            .clone_list()
            .iter()
            .filter(|g| g.interface == "wl_output")
            .map(|g| globals.registry().bind(g.name, g.version.min(3), &handle, ()))
            .collect();
        let mut overlay =
            Overlay { shared, compositor, shm, wm, presentation, clock: None, screens: Vec::new(), keyboard: None, pointer: None, latency: USUAL_LATENCY, refresh: 1.0 / 60.0, unanswered: Vec::new() };
        // One surface per screen, full screen there; with no screen listed, one where the desktop
        // puts it.
        let places: Vec<Option<&wl_output::WlOutput>> = if outputs.is_empty() { vec![None] } else { outputs.iter().map(Some).collect() };
        for (index, output) in places.into_iter().enumerate() {
            let surface = overlay.compositor.create_surface(&handle, ());
            let xdg_surface = overlay.wm.get_xdg_surface(&surface, &handle, index);
            let toplevel = xdg_surface.get_toplevel(&handle, index);
            toplevel.set_app_id(crate::APP_ID.into());
            toplevel.set_title("Multicorder – Check Sync".into());
            toplevel.set_fullscreen(output);
            surface.commit();
            overlay.screens.push(Screen { surface, xdg_surface, toplevel, wanted: (0, 0), pictures: None, configured: false, lit: None });
        }
        overlay.shared.screens.store(overlay.screens.len() as u32, Ordering::Relaxed);
        // The presentation clock, and the first sizes
        queue.roundtrip(&mut overlay).ok()?;
        overlay.clock?;
        Some((overlay, queue))
    }

    fn run(&mut self, queue: &mut EventQueue<Overlay>, shared: &Shared) {
        let handle = queue.handle();
        let mut probed = f64::NEG_INFINITY;
        while !shared.stop.load(Ordering::SeqCst) {
            let _ = queue.flush();
            // Wait a few milliseconds for the desktop's events (the window library may read them
            // off the connection for us; then they are simply there)
            if let Some(guard) = queue.prepare_read() {
                let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // Safety: one valid pollfd
                if unsafe { libc::poll(&mut fd, 1, 3) } > 0 {
                    let _ = guard.read();
                }
            }
            if queue.dispatch_pending(self).is_err() {
                break;
            }
            let now = clock::now();
            let flashes = shared.flashes.lock().clone();
            // Lit, if what is handed over now will be on screen during a flash
            let on_screen = now + self.latency;
            let half = (self.refresh / 2.0).max(0.002);
            let flash = flashes.iter().position(|f| on_screen >= f - half && on_screen < f + FLASH_LENGTH);
            // Before the first flash: a dark picture now and then, to learn how long the desktop
            // takes to show one
            let probe = flash.is_none() && now - probed > 0.15 && flashes.first().is_none_or(|first| now < first - 0.3);
            if probe {
                probed = now;
            }
            for index in 0..self.screens.len() {
                self.make_pictures(index, &handle);
                let screen = &mut self.screens[index];
                let Some((black, white, (width, height))) = screen.pictures.as_ref().filter(|_| screen.configured) else { continue };
                let lit = flash.is_some();
                if screen.lit == Some(lit) && !probe {
                    continue;
                }
                screen.surface.attach(Some(if lit { white } else { black }), 0, 0);
                screen.surface.damage_buffer(0, 0, *width, *height);
                self.presentation.feedback(&screen.surface, &handle, Handed { flash, at: now });
                screen.surface.commit();
                screen.lit = Some(lit);
                shared.handed_over.fetch_add(1, Ordering::Relaxed);
                if let Some(flash) = flash.filter(|f| !self.unanswered.iter().any(|u| u.0 == *f)) {
                    self.unanswered.push((flash, now));
                }
            }
            // A flash the desktop stays silent about: shown the usual time after it was handed over
            let latency = self.latency;
            self.unanswered.retain(|(flash, at)| {
                let waiting = now - at < NO_ANSWER;
                if !waiting {
                    shared.shown.lock().push((*flash, at + latency));
                }
                waiting
            });
        }
        // Take the surfaces away again
        for screen in self.screens.drain(..) {
            if let Some((black, white, _)) = screen.pictures {
                black.destroy();
                white.destroy();
            }
            screen.toplevel.destroy();
            screen.xdg_surface.destroy();
            screen.surface.destroy();
        }
        if let Some(keyboard) = self.keyboard.take().filter(|k| k.version() >= 3) {
            keyboard.release();
        }
        if let Some(pointer) = self.pointer.take().filter(|p| p.version() >= 3) {
            pointer.release();
        }
        self.presentation.destroy();
        let _ = queue.flush();
        let _ = queue.roundtrip(self);
    }

    /// A black and a white picture for a screen, of the size the desktop asked for.
    fn make_pictures(&mut self, index: usize, handle: &QueueHandle<Overlay>) {
        let screen = &mut self.screens[index];
        if !screen.configured {
            return;
        }
        let (width, height) = match screen.wanted {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => (1280, 720),
        };
        if screen.pictures.as_ref().is_some_and(|p| p.2 == (width, height)) {
            return;
        }
        let Some(pictures) = solid_pictures(&self.shm, width, height, handle) else { return };
        if let Some((black, white, _)) = screen.pictures.replace((pictures.0, pictures.1, (width, height))) {
            black.destroy();
            white.destroy();
        }
        screen.lit = None;
    }
}

/// Two pictures in shared memory: all black, all white.
fn solid_pictures(shm: &wl_shm::WlShm, width: i32, height: i32, handle: &QueueHandle<Overlay>) -> Option<(wl_buffer::WlBuffer, wl_buffer::WlBuffer)> {
    let stride = width * 4;
    let size = (stride * height) as usize;
    // Safety: a new anonymous file; the descriptor is owned from here on
    let fd = unsafe { libc::memfd_create(c"multicorder-sync-flash".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    // The first half stays zero (black), the second is white
    file.set_len(2 * size as u64).ok()?;
    file.write_all_at(&vec![0xFF; size], size as u64).ok()?;
    let pool = shm.create_pool(file.as_fd(), 2 * size as i32, handle, ());
    let black = pool.create_buffer(0, width, height, stride, wl_shm::Format::Xrgb8888, handle, ());
    let white = pool.create_buffer(size as i32, width, height, stride, wl_shm::Format::Xrgb8888, handle, ());
    pool.destroy();
    Some((black, white))
}

/// A moment on one of the system's clocks, as the engine counts time: both clocks are read now,
/// and the moment lies as far back on the one as on the other.
fn to_host(clock_id: u32, seconds: f64) -> Option<f64> {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Safety: a valid pointer to a timespec; an unknown clock id is answered with an error.
    if unsafe { libc::clock_gettime(clock_id as libc::clockid_t, &mut now) } != 0 {
        return None;
    }
    let ago = now.tv_sec as f64 + now.tv_nsec as f64 / 1e9 - seconds;
    Some(clock::now() - ago)
}

impl Dispatch<WpPresentation, ()> for Overlay {
    fn event(state: &mut Self, _: &WpPresentation, event: wp_presentation::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.clock = Some(clk_id);
        }
    }
}

impl Dispatch<WpPresentationFeedback, Handed> for Overlay {
    fn event(state: &mut Self, _: &WpPresentationFeedback, event: wp_presentation_feedback::Event, handed: &Handed, _: &Connection, _: &QueueHandle<Self>) {
        // (A picture that never made it to the screen is "discarded": nothing to note.)
        let wp_presentation_feedback::Event::Presented { tv_sec_hi, tv_sec_lo, tv_nsec, refresh, .. } = event else { return };
        let seconds = (((tv_sec_hi as u64) << 32) | tv_sec_lo as u64) as f64 + tv_nsec as f64 / 1e9;
        let Some(time) = state.clock.and_then(|clock| to_host(clock, seconds)) else { return };
        state.shared.reported.fetch_add(1, Ordering::Relaxed);
        let took = time - handed.at;
        if (0.0..0.25).contains(&took) {
            state.latency += (took - state.latency) * 0.3;
        }
        if refresh > 0 {
            state.refresh = refresh as f64 / 1e9;
        }
        if let Some(index) = handed.flash {
            state.shared.shown.lock().push((index, time));
            state.unanswered.retain(|u| u.0 != index);
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Overlay {
    fn event(_: &mut Self, wm: &xdg_wm_base::XdgWmBase, event: xdg_wm_base::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, usize> for Overlay {
    fn event(state: &mut Self, surface: &xdg_surface::XdgSurface, event: xdg_surface::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            if let Some(screen) = state.screens.get_mut(*index) {
                screen.configured = true;
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, usize> for Overlay {
    fn event(state: &mut Self, _: &xdg_toplevel::XdgToplevel, event: xdg_toplevel::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                if let Some(screen) = state.screens.get_mut(*index) {
                    screen.wanted = (width, height);
                }
            }
            xdg_toplevel::Event::Close => state.shared.cancelled.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Overlay {
    fn event(state: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, handle: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event {
            if capabilities.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(handle, ()));
            }
            if capabilities.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(handle, ()));
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Overlay {
    fn event(state: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // (the keys the overlay's own surfaces get – it has the keyboard while it is up)
        if let wl_keyboard::Event::Key { key: KEY_ESC, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = event {
            state.shared.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Overlay {
    fn event(_: &mut Self, pointer: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        // No pointer over the dark screen
        if let wl_pointer::Event::Enter { serial, .. } = event {
            pointer.set_cursor(serial, None, 0, 0);
        }
    }
}

/// Events nothing is done with.
macro_rules! ignore {
    ($($interface:ty => $data:ty),* $(,)?) => {$(
        impl Dispatch<$interface, $data> for Overlay {
            fn event(_: &mut Self, _: &$interface, _: <$interface as wayland_client::Proxy>::Event, _: &$data, _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}

ignore!(
    wl_registry::WlRegistry => GlobalListContents,
    wl_compositor::WlCompositor => (),
    wl_shm::WlShm => (),
    wl_shm_pool::WlShmPool => (),
    wl_buffer::WlBuffer => (),
    wl_surface::WlSurface => (),
    wl_output::WlOutput => (),
);
