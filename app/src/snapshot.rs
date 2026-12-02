//! Snapshots of the program picture (Mac: `App/ProgramSnapshot.swift`, the buttons and the
//! feedback in `UI/Live/LivePanel.swift` and `ProgramWindow.swift`): a camera button in the live
//! panel and the program window, Recording → Take Snapshot (Ctrl+Alt+S) and Ctrl+Alt+Shift+S from
//! any app save what an output shows right now as a PNG next to its recordings – while
//! recording, too. A short flash, then "Snapshot saved · Show in File Manager".

use crate::app::{App, Mode};
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_model::i18n::tr;
use mc_model::{Media, Uuid};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

/// The flash on the picture fades over this long …
const FLASH: f32 = 0.35;
/// … and where the snapshot went is said for this long.
const NOTICE: f32 = 4.0;

/// A snapshot just saved: shown briefly on the program picture.
pub struct SnapshotNotice {
    pub output: Uuid,
    pub path: PathBuf,
    at: Instant,
}

#[derive(Default)]
pub struct Snapshots {
    /// Being written: the output and where the answer comes
    pending: Vec<(Uuid, Receiver<Result<PathBuf, String>>)>,
    /// The program picture of this output flashes since then
    flash: Option<(Uuid, Instant)>,
    pub notice: Option<SnapshotNotice>,
}

impl Snapshots {
    pub fn is_saving(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Another project is open: the notice belonged to the one before.
    pub fn forget(&mut self) {
        self.flash = None;
        self.notice = None;
    }
}

impl App {
    /// The output the menu entry and the shortcuts take a snapshot of: the live panel's.
    pub fn snapshot_output(&self) -> Option<Uuid> {
        self.controlled_output()
    }

    /// Whether `output` has a picture to take a snapshot of.
    pub fn can_take_snapshot(&self, output: Option<Uuid>) -> bool {
        output.is_some_and(|o| self.project.node(o).is_some_and(|n| n.kind.arranges_video()) && !self.project.inputs(o, Media::Video).is_empty())
    }

    /// Saves the program picture of `output` (`None`: the live panel's) as a PNG next to the
    /// recordings. Works while recording, too. Without a folder for recordings yet, the desktop
    /// is asked for one first and the snapshot is taken once it is chosen.
    pub fn take_snapshot(&mut self, output: Option<Uuid>) {
        let output = output.or_else(|| self.snapshot_output());
        if !self.can_take_snapshot(output) {
            return;
        }
        let Some(node) = output.and_then(|o| self.project.node(o)).cloned() else { return };
        let Some(frame) = self.engine.hubs.latest(self.program_hub(node.id)) else {
            self.toast(tr("{} hat noch kein Bild.", "{} has no picture yet.").replace("{}", &node.name));
            return;
        };
        let Some((folder, name)) = mc_engine::snapshot::folder(&node, &self.project) else {
            self.ask_recordings_folder(crate::dialogs::Then::Snapshot(node.id));
            return;
        };
        let path = match mc_engine::snapshot::reserve(&folder, &node.name, &mc_engine::snapshot::stamp()) {
            Ok(path) => path,
            Err(e) => {
                eprintln!("Snapshot: {}: {e}", folder.display());
                self.snapshot_failed();
                return;
            }
        };
        // The project's folder is the one its takes go to as well: remembered like theirs
        if self.project.recording_folder_name.as_deref() != Some(&name) {
            self.project.recording_folder_name = Some(name);
            self.edited();
        }
        let answer = mc_engine::snapshot::save(self.engine.gpu.clone(), &frame, path);
        self.snapshots.pending.push((node.id, answer));
        self.snapshots.flash = Some((node.id, Instant::now()));
    }

    fn snapshot_failed(&mut self) {
        if self.script.is_some() {
            println!("snapshot: FAILED");
        }
        self.toast(tr("Der Snapshot konnte nicht gesichert werden.", "The snapshot could not be saved."));
    }

    /// Once per frame: the snapshots that have been written meanwhile.
    pub(crate) fn poll_snapshots(&mut self) {
        let mut done = Vec::new();
        self.snapshots.pending.retain(|(output, answer)| match answer.try_recv() {
            Ok(result) => {
                done.push((*output, result));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                done.push((*output, Err("the thread writing it ended without a word".to_string())));
                false
            }
        });
        for (output, result) in done {
            match result {
                Ok(path) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    if self.script.is_some() {
                        println!("snapshot: {}", path.display());
                    }
                    // Without the live panel in view, the canvas says it
                    if (!self.show_live && !self.program.enlarged) || self.mode != Mode::Record {
                        self.toast(tr("Snapshot gesichert: {}", "Snapshot saved: {}").replace("{}", &name));
                    }
                    self.snapshots.notice = Some(SnapshotNotice { output, path, at: Instant::now() });
                }
                Err(e) => {
                    eprintln!("Snapshot: {e}");
                    self.snapshot_failed();
                }
            }
        }
        if self.snapshots.notice.as_ref().is_some_and(|n| n.at.elapsed().as_secs_f32() > NOTICE) {
            self.snapshots.notice = None;
        }
        if self.snapshots.flash.is_some_and(|(_, at)| at.elapsed().as_secs_f32() > FLASH) {
            self.snapshots.flash = None;
        }
    }
}

/// The camera button next to a program picture.
pub fn button(app: &mut App, ui: &mut egui::Ui, output: Uuid, framed: bool) {
    let hint = format!(
        "{} ({})",
        tr("Snapshot: sichert das Programmbild als Bild neben den Aufnahmen", "Snapshot: saves the program picture as an image next to the recordings"),
        mc_model::i18n::keys("Strg+Alt+S")
    );
    let enabled = app.can_take_snapshot(Some(output));
    if ui.add_enabled(enabled, egui::Button::new(ph::CAMERA).frame(framed)).on_hover_text(hint).clicked() {
        app.take_snapshot(Some(output));
    }
}

/// A snapshot of the picture drawn in `picture`: a short flash, then where it went (`top`: said
/// at the top, away from the controls at the bottom).
pub fn feedback(app: &mut App, ui: &mut egui::Ui, picture: Rect, output: Uuid, top: bool, p: &Palette) {
    if let Some((_, at)) = app.snapshots.flash.filter(|(o, _)| *o == output) {
        let t = (at.elapsed().as_secs_f32() / FLASH).clamp(0.0, 1.0);
        // ease out: bright at once, gone softly
        let opacity = 0.6 * (1.0 - t) * (1.0 - t);
        ui.painter().rect_filled(picture, 6.0, Color32::from_white_alpha((opacity * 255.0) as u8));
    }
    let Some(notice) = app.snapshots.notice.as_ref().filter(|n| n.output == output) else { return };
    let age = notice.at.elapsed().as_secs_f32();
    let shown = (age / 0.15).min(1.0).min(((NOTICE - age) / 0.25).clamp(0.0, 1.0));
    let font = theme::regular(11.0);
    let painter = ui.painter().clone();
    let check = painter.layout_no_wrap(ph::CHECK_CIRCLE.to_string(), theme::filled(12.0), p.green.gamma_multiply(shown));
    let said = painter.layout_no_wrap(tr("Snapshot gesichert", "Snapshot saved").to_string(), font.clone(), Color32::WHITE.gamma_multiply(shown));
    let link_color = Color32::from_rgb(0x6C, 0xB4, 0xFF).gamma_multiply(shown);
    let mut link = painter.layout_no_wrap(tr("Im Dateimanager anzeigen", "Show in File Manager").to_string(), font.clone(), link_color);
    // On a small picture the link alone: it says the same, and can be pressed – and on a very
    // small one a shorter word for it
    if 10.0 + check.size().x + 6.0 + link.size().x + 10.0 > picture.width() - 16.0 {
        link = painter.layout_no_wrap(tr("Anzeigen", "Show").to_string(), font, link_color);
    }
    let whole = 10.0 + check.size().x + 6.0 + said.size().x + 10.0 + link.size().x + 10.0;
    let with_text = whole <= picture.width() - 16.0;
    let width = if with_text { whole } else { 10.0 + check.size().x + 6.0 + link.size().x + 10.0 };
    let size = Vec2::new(width.min(picture.width()), 22.0);
    let center = Pos2::new(picture.center().x, if top { picture.top() + 8.0 + size.y / 2.0 } else { picture.bottom() - 8.0 - size.y / 2.0 });
    let capsule = Rect::from_center_size(center, size);
    // Drawn dark on whatever the picture shows
    painter.rect(capsule, size.y / 2.0, Color32::from_black_alpha((0.7 * shown * 255.0) as u8), Stroke::new(0.5_f32, Color32::from_white_alpha((0.15 * shown * 255.0) as u8)), egui::StrokeKind::Inside);
    let painter = painter.with_clip_rect(capsule);
    let mut x = capsule.left() + 10.0;
    let middle = |height: f32| capsule.center().y - height / 2.0;
    painter.galley(Pos2::new(x, middle(check.size().y)), check.clone(), Color32::WHITE);
    x += check.size().x + 6.0;
    if with_text {
        painter.galley(Pos2::new(x, middle(said.size().y)), said.clone(), Color32::WHITE);
        x += said.size().x + 10.0;
    }
    let link_rect = Rect::from_min_size(Pos2::new(x, capsule.top()), Vec2::new(link.size().x, capsule.height()));
    let name = notice.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let path = notice.path.clone();
    let response = ui.interact(link_rect, ui.id().with(("snapshot-notice", output)), Sense::click()).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
    painter.galley(Pos2::new(x, middle(link.size().y)), link.clone(), link_color);
    if response.hovered() {
        let y = middle(link.size().y) + link.size().y;
        painter.line_segment([Pos2::new(x, y), Pos2::new(x + link.size().x, y)], Stroke::new(1.0_f32, link_color));
    }
    if response.clicked() {
        mc_engine::platform::reveal(&path);
    }
}
