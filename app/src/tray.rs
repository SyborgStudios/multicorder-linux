//! Tray symbol (Mac: `MenuBarExtra` with the mini control): a click opens the mini control, the
//! menu records, pauses and quits; while recording the symbol is red.
//!
//! Spoken as a StatusNotifierItem over D-Bus – what KDE, most bars (Waybar, Quickshell) and GNOME
//! with the AppIndicator extension show. Desktops without a tray simply show nothing.

use ksni::menu::StandardItem;
use ksni::{MenuItem, TrayMethods};
use mc_model::i18n::tr;
use parking_lot::Mutex;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    RecordStop,
    Pause,
    MiniControl,
    Show,
    Quit,
}

struct Item {
    recording: bool,
    paused: bool,
    /// Recording time for the tooltip, to the second
    time: String,
    actions: Sender<TrayAction>,
    ctx: eframe::egui::Context,
}

impl Item {
    fn send(&self, action: TrayAction) {
        let _ = self.actions.send(action);
        self.ctx.request_repaint();
    }
}

/// Round, 32×32, as ARGB: accent blue when idle, red while recording, orange when paused.
fn icon(recording: bool, paused: bool) -> ksni::Icon {
    let (r, g, b) = if paused { (255, 149, 0) } else if recording { (255, 59, 48) } else { (88, 136, 255) };
    let n = 32usize;
    let mut data = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            // Ring outside, dot inside (like the record button)
            let ring = (d - 13.0).abs() < 1.6;
            let dot = d < 7.5;
            let a = if ring || dot { 255 } else { 0 };
            let i = (y * n + x) * 4;
            data[i..i + 4].copy_from_slice(&[a, r, g, b]);
        }
    }
    ksni::Icon { width: n as i32, height: n as i32, data }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "multicorder".into()
    }

    fn title(&self) -> String {
        "Multicorder".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![icon(self.recording, self.paused)]
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let description = if self.recording {
            format!("{} {}", if self.paused { tr("Pause", "Paused") } else { tr("Aufnahme", "Recording") }, self.time)
        } else {
            String::new()
        };
        ksni::ToolTip { title: "Multicorder".into(), description, ..Default::default() }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::MiniControl);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, enabled: bool, action: TrayAction| -> MenuItem<Self> {
            StandardItem { label: label.to_string(), enabled, activate: Box::new(move |t: &mut Self| t.send(action)), ..Default::default() }.into()
        };
        vec![
            item(if self.recording { tr("Stopp", "Stop") } else { tr("Aufnehmen", "Record") }, true, TrayAction::RecordStop),
            item(if self.paused { tr("Weiter", "Resume") } else { tr("Pause", "Pause") }, self.recording, TrayAction::Pause),
            MenuItem::Separator,
            item(tr("Mini-Steuerung", "Mini Control"), true, TrayAction::MiniControl),
            item(tr("Multicorder zeigen", "Show Multicorder"), true, TrayAction::Show),
            MenuItem::Separator,
            item(tr("Beenden", "Quit"), true, TrayAction::Quit),
        ]
    }
}

pub struct Tray {
    handle: Arc<Mutex<Option<ksni::Handle<Item>>>>,
    actions: Receiver<TrayAction>,
    shown: Option<(bool, bool, String)>,
}

impl Tray {
    pub fn new(ctx: eframe::egui::Context) -> Option<Tray> {
        let (tx, rx) = channel();
        let handle = Arc::new(Mutex::new(None));
        let slot = handle.clone();
        mc_engine::platform::runtime().spawn(async move {
            let item = Item { recording: false, paused: false, time: String::new(), actions: tx, ctx };
            // In a sandbox (Flatpak) the symbol takes no bus name of its own
            // ("org.kde.StatusNotifierItem-…"): the sandbox would have to let the program own every
            // org.kde name for that, and with them talk to every service of a KDE session. The
            // panel is told the connection's own name instead, which needs no leave at all.
            let sandboxed = std::path::Path::new("/.flatpak-info").exists();
            // Without a tray on this desktop the symbol waits for one to appear.
            match item.assume_sni_available(true).disable_dbus_name(sandboxed).spawn().await {
                Ok(h) => *slot.lock() = Some(h),
                Err(e) => eprintln!("Tray: {e}"),
            }
        });
        Some(Tray { handle, actions: rx, shown: None })
    }

    /// Fit symbol, menu and tooltip to the recording state. `time` as `HH:MM:SS.t`.
    pub fn update(&mut self, recording: bool, paused: bool, time: &str) {
        // To the second: the tooltip does not need tenths, and every change is a D-Bus signal
        let time = time.split('.').next().unwrap_or(time).to_string();
        let state = (recording, paused, if recording { time } else { String::new() });
        if self.shown.as_ref() == Some(&state) {
            return;
        }
        let Some(handle) = self.handle.lock().clone() else { return };
        self.shown = Some(state.clone());
        mc_engine::platform::runtime().spawn(async move {
            handle
                .update(move |item: &mut Item| {
                    item.recording = state.0;
                    item.paused = state.1;
                    item.time = state.2;
                })
                .await;
        });
    }

    /// What was clicked since the last frame.
    pub fn poll(&self) -> Vec<TrayAction> {
        self.actions.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_argb_with_a_transparent_corner() {
        let i = icon(true, false);
        assert_eq!(i.data.len(), 32 * 32 * 4);
        // Corner: transparent. Centre: opaque red, alpha first.
        assert_eq!(i.data[0], 0);
        let c = (16 * 32 + 16) * 4;
        assert_eq!(&i.data[c..c + 4], &[255, 255, 59, 48]);
    }
}
