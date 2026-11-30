//! Global shortcuts that work while another program is in front (Mac: `GlobalHotKeys.swift`,
//! ⌃⌥⌘R/P/S/1–5 → here Ctrl+Alt+Shift).
//!
//! Under Wayland a program cannot grab keys by itself. It announces its actions through the
//! GlobalShortcuts portal with a preferred key; the desktop decides how they get bound: KDE and
//! GNOME ask the user, Hyprland wants a line such as
//! `bind = CTRL ALT SHIFT, R, global, :record-stop` (names: `hyprctl globalshortcuts`; the
//! others: `pause`, `snapshot`, `layout-1` … `layout-5`).

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use mc_model::i18n::tr;
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotKey {
    RecordStop,
    Pause,
    /// A snapshot of the program picture
    Snapshot,
    Layout(usize),
}

/// Identifiers under which the desktop knows the actions.
pub const RECORD_STOP: &str = "record-stop";
pub const PAUSE: &str = "pause";
pub const SNAPSHOT: &str = "snapshot";
const LAYOUT: &str = "layout-";

fn key_for(id: &str) -> Option<HotKey> {
    match id {
        RECORD_STOP => Some(HotKey::RecordStop),
        PAUSE => Some(HotKey::Pause),
        SNAPSHOT => Some(HotKey::Snapshot),
        other => other.strip_prefix(LAYOUT)?.parse::<usize>().ok().filter(|n| (1..=5).contains(n)).map(|n| HotKey::Layout(n - 1)),
    }
}

fn shortcuts() -> Vec<NewShortcut> {
    let mut list = vec![
        NewShortcut::new(RECORD_STOP, tr("Aufnehmen / Stopp", "Record / Stop")).preferred_trigger("CTRL+ALT+SHIFT+r"),
        NewShortcut::new(PAUSE, tr("Pause / Weiter", "Pause / Resume")).preferred_trigger("CTRL+ALT+SHIFT+p"),
        NewShortcut::new(SNAPSHOT, tr("Snapshot", "Snapshot")).preferred_trigger("CTRL+ALT+SHIFT+s"),
    ];
    for n in 1..=5 {
        let description = format!("{} {n}", tr("Anordnung", "Layout"));
        let trigger = format!("CTRL+ALT+SHIFT+{n}");
        list.push(NewShortcut::new(format!("{LAYOUT}{n}"), description).preferred_trigger(trigger.as_str()));
    }
    list
}

pub fn start(ctx: eframe::egui::Context) -> Receiver<HotKey> {
    let (tx, rx) = channel();
    mc_engine::platform::runtime().spawn(async move {
        // Desktops without the portal simply have no global shortcuts.
        if let Err(e) = listen(tx, ctx).await {
            let text = e.to_string();
            if text.contains("app id") {
                // The desktop does not know which program is asking
                let why = crate::desktop::registration_error().map(|e| format!(" ({e})")).unwrap_or_default();
                eprintln!("Global shortcuts need Multicorder's desktop entry to be installed (tools/install.sh){why}.");
            } else {
                eprintln!("Global shortcuts: {text}");
            }
        }
    });
    rx
}

async fn listen(tx: Sender<HotKey>, ctx: eframe::egui::Context) -> ashpd::Result<()> {
    let proxy = GlobalShortcuts::new().await?;
    let session = proxy.create_session().await?;
    // Subscribe before binding, so nothing pressed right away is lost.
    let mut activated = proxy.receive_activated().await?;
    // The answer only says what got bound; declined bindings can still be set up later.
    let _ = proxy.bind_shortcuts(&session, &shortcuts(), None).await?.response();
    while let Some(event) = activated.next().await {
        if let Some(key) = key_for(event.shortcut_id()) {
            if tx.send(key).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    }
    let _ = session.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_map_to_actions() {
        assert_eq!(key_for("record-stop"), Some(HotKey::RecordStop));
        assert_eq!(key_for("pause"), Some(HotKey::Pause));
        assert_eq!(key_for("snapshot"), Some(HotKey::Snapshot));
        assert_eq!(key_for("layout-1"), Some(HotKey::Layout(0)));
        assert_eq!(key_for("layout-5"), Some(HotKey::Layout(4)));
        assert_eq!(key_for("layout-6"), None);
        assert_eq!(key_for("layout-0"), None);
        assert_eq!(key_for("something"), None);
        assert_eq!(shortcuts().len(), 8);
    }
}
