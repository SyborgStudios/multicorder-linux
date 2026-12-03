//! Edit → "Normalize Audio …" (Mac: `Editor/UI/NormalizeAudioSheet.swift`,
//! `EditorModel.normalizeAudio`): the selected sound clips (or all of them) brought to one level –
//! by loudness or by peak, each on its own or all together. Measured in the background, set in
//! one undo step.

use crate::app::App;
use crate::theme::{self, Palette};
use eframe::egui::{self, Color32, Sense, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::timeline_audio::SAMPLES_PER_TICK;
use mc_model::edit::{seconds, ClipContent, EditClip};
use mc_model::i18n::{lang, tr, Lang};
use mc_model::normalize::{AudioNormalization, Measure, Outcome, Piece, Scope};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

pub struct NormalizeState {
    pub open: bool,
    pub(crate) measure: Measure,
    pub(crate) loudness_target: f64,
    pub(crate) peak_target: f64,
    pub(crate) scope: Scope,
    /// The measuring that is running
    job: Option<Job>,
    failure: Option<String>,
}

/// Measuring in the background: how to stop it, how far it is (0…1), and what comes of it
/// (None: stopped).
struct Job {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<f64>>,
    result: Receiver<Result<Option<Vec<Piece>>, String>>,
    settings: AudioNormalization,
}

impl Default for NormalizeState {
    fn default() -> Self {
        NormalizeState { open: false, measure: Measure::Loudness, loudness_target: Measure::Loudness.default_target(), peak_target: Measure::Peak.default_target(), scope: Scope::EachClip, job: None, failure: None }
    }
}

impl NormalizeState {
    fn target(&mut self) -> &mut f64 {
        match self.measure {
            Measure::Loudness => &mut self.loudness_target,
            Measure::Peak => &mut self.peak_target,
        }
    }

    pub fn is_measuring(&self) -> bool {
        self.job.is_some()
    }

    /// What the sheet is set to, the target kept inside what the measure allows.
    pub(crate) fn settings(&mut self) -> AudioNormalization {
        let range = self.measure.target_range();
        let target = self.target().clamp(*range.start(), *range.end());
        AudioNormalization { measure: self.measure, target, scope: self.scope }
    }
}

/// What happened, one sentence per point.
pub fn summary(outcome: &Outcome) -> String {
    let de = lang() == Lang::De;
    let mut parts: Vec<String> = Vec::new();
    if !outcome.gains.is_empty() {
        let n = outcome.gains.len();
        parts.push(if de { format!("{n} Clip(s) normalisiert.") } else { format!("Normalized {n} clip(s).") });
    } else if outcome.at_target > 0 {
        parts.push(tr("Die Clips sind schon auf dem Ziel.", "The clips are at the target already.").into());
    }
    if outcome.silenced > 0 {
        let n = outcome.silenced;
        parts.push(if de { format!("{n} Clip(s) auf −∞ dB bleiben stumm.") } else { format!("{n} clip(s) at −∞ dB stay silent.") });
    }
    if outcome.skipped > 0 {
        let n = outcome.skipped;
        parts.push(if de { format!("{n} stille oder sehr kurze Clip(s) bleiben, wie sie waren.") } else { format!("{n} silent or very short clip(s) stay as they were.") });
    }
    if outcome.limited > 0 {
        let n = outcome.limited;
        parts.push(if de { format!("{n} Clip(s) bräuchten mehr als +24 dB.") } else { format!("{n} clip(s) would need more than +24 dB.") });
    }
    if outcome.over_full_scale > 0 {
        let n = outcome.over_full_scale;
        parts.push(if de {
            format!("Die Spitzen von {n} Clip(s) gehen jetzt über 0 dB – wähle beim Export eine Lautheit, damit nichts verzerrt.")
        } else {
            format!("Peaks of {n} clip(s) now go over 0 dB – choose a loudness in the export to keep them clean.")
        });
    }
    parts.join(" ")
}

impl App {
    /// The sound clips "Normalize Audio" works on: the selected ones (with the sound linked to
    /// selected pictures), or all of them when nothing is selected – clips that are switched on,
    /// on tracks that are on and not locked.
    pub fn clips_to_normalize(&self) -> Vec<EditClip> {
        let tl = &self.project.edit;
        let usable = tl.clips.iter().filter(|c| matches!(c.content, ClipContent::Audio { .. }) && c.is_enabled && tl.track(c.track_id).is_some_and(|t| !t.is_off && !t.is_locked));
        if self.editor.selected_clips.is_empty() {
            return usable.cloned().collect();
        }
        let chosen = self.editor.displayed_selection(tl);
        usable.filter(|c| chosen.contains(&c.id)).cloned().collect()
    }

    /// Selects the sound clips of a track (its context menu's "Normalize Audio …").
    pub fn select_sound_on_track(&mut self, track: mc_model::Uuid) {
        let ids: HashSet<mc_model::Uuid> = self.project.edit.clips.iter().filter(|c| c.track_id == track && matches!(c.content, ClipContent::Audio { .. })).map(|c| c.id).collect();
        self.editor.select_clips(ids);
    }

    pub fn open_normalize(&mut self) {
        self.editor.normalize.failure = None;
        self.editor.normalize.open = true;
    }

    /// Measures the clips in the background; `poll_normalize` then sets their volumes.
    pub(crate) fn start_normalizing(&mut self, settings: AudioNormalization) {
        if self.editor.normalize.job.is_some() {
            return;
        }
        let clips = self.clips_to_normalize();
        // Per clip: file, track, place and length in samples
        let work: Vec<(EditClip, PathBuf, usize, i64, i64)> = clips
            .into_iter()
            .filter_map(|c| {
                let ClipContent::Audio { media, track } = c.content else { return None };
                let item = self.project.edit.media(media)?;
                let (start, frames) = (c.source_start * SAMPLES_PER_TICK, c.duration * SAMPLES_PER_TICK);
                Some((c, PathBuf::from(&item.path), track.max(0) as usize, start, frames))
            })
            .collect();
        if work.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(0.0));
        let (tx, rx) = std::sync::mpsc::channel();
        let (stop, shown) = (cancel.clone(), progress.clone());
        let spawned = std::thread::Builder::new().name("normalize".into()).spawn(move || {
            let total: f64 = work.iter().map(|w| seconds(w.0.duration)).sum::<f64>().max(0.001);
            let mut measured = 0.0;
            let mut pieces = Vec::new();
            for (clip, path, track, start, frames) in work {
                let share = seconds(clip.duration) / total;
                let level = mc_engine::loudness::level(&path, track, start, frames, &stop, |fraction| *shown.lock() = (measured + fraction * share).min(1.0));
                match level {
                    Ok(Some(level)) => pieces.push(Piece { clip_id: clip.id, gain_db: clip.gain_db, level }),
                    Ok(None) => {
                        let _ = tx.send(Ok(None));
                        return;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("{e:#}")));
                        return;
                    }
                }
                measured += share;
            }
            let _ = tx.send(Ok(Some(pieces)));
        });
        if let Err(e) = spawned {
            self.editor.normalize.failure = Some(e.to_string());
            return;
        }
        self.editor.normalize.failure = None;
        self.editor.normalize.job = Some(Job { cancel, progress, result: rx, settings });
    }

    pub fn cancel_normalizing(&mut self) {
        if let Some(job) = self.editor.normalize.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Measured: set the volumes (one undo step) and say what happened.
    pub fn poll_normalize(&mut self) {
        let Some(job) = &self.editor.normalize.job else { return };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            // the measuring thread is gone without an answer
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(tr("Das Messen wurde unterbrochen.", "Measuring was interrupted.").to_string()),
        };
        let settings = job.settings;
        self.editor.normalize.job = None;
        match result {
            Ok(Some(pieces)) => {
                let outcome = settings.outcome(&pieces);
                if !outcome.gains.is_empty() {
                    let gains = outcome.gains.clone();
                    self.perform(tr("Audio normalisieren", "Normalize Audio"), None, |tl| {
                        for (id, gain) in &gains {
                            tl.update_clips(&[*id].into_iter().collect(), |c| c.gain_db = *gain);
                        }
                    });
                }
                self.editor.normalize.open = false;
                if self.script.is_some() {
                    let mut levels: Vec<String> = pieces
                        .iter()
                        .map(|p| format!("{:.1} LUFS/{:.1} dBFS at 0 dB, was {:+.1} dB, now {:+.1} dB", p.level.loudness(0.0), p.level.peak_decibels(0.0), p.gain_db, outcome.gains.get(&p.clip_id).copied().unwrap_or(p.gain_db)))
                        .collect();
                    levels.sort();
                    println!("normalized: {} changed, {} skipped, {} limited, {} over full scale | {}", outcome.gains.len(), outcome.skipped, outcome.limited, outcome.over_full_scale, levels.join(" | "));
                    if outcome.silenced > 0 {
                        println!("normalized: {} silenced clip(s) left silent", outcome.silenced);
                    }
                }
                self.editor.show_for(summary(&outcome), 6.0);
            }
            Ok(None) => {}
            Err(e) => {
                if self.script.is_some() {
                    println!("normalized: NOT, {e}");
                }
                self.editor.normalize.failure = Some(e);
            }
        }
    }
}

pub fn sheet(app: &mut App, ctx: &egui::Context, p: &Palette) {
    let de = lang() == Lang::De;
    let clips = app.clips_to_normalize().len();
    let all = app.editor.selected_clips.is_empty();
    let measuring = app.editor.normalize.job.as_ref().map(|j| *j.progress.lock());
    let mut start = false;
    let mut cancel = false;
    let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
    let modal = egui::Modal::new(egui::Id::new("normalize-sheet")).frame(frame).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            crate::widgets::icon_tile(ui.painter(), r, p.green, ph::WAVEFORM, 8.0, 16.0);
            ui.label(egui::RichText::new(tr("Audio normalisieren", "Normalize Audio")).font(theme::semibold(16.0)));
        });
        ui.add_space(8.0);
        let undo = mc_model::i18n::keys("Strg+Z");
        let text = if de {
            format!("Stellt die Lautstärke von Ton-Clips so ein, dass sie einen Pegel erreichen – nach ihrer Lautheit oder nach ihrer höchsten Spitze. {undo} macht es rückgängig.")
        } else {
            format!("Sets the volume of sound clips so they reach one level – by how loud they sound or by their highest peak. {undo} undoes it.")
        };
        ui.label(egui::RichText::new(text).color(p.secondary));
        ui.add_space(10.0);
        let n = &mut app.editor.normalize;
        ui.add_enabled_ui(measuring.is_none(), |ui| {
            egui::Grid::new("normalize-grid").num_columns(2).spacing([12.0, 12.0]).show(ui, |ui| {
                ui.label(egui::RichText::new("Clips").color(p.secondary));
                ui.label(match (all, de) {
                    (true, true) => format!("Alle Ton-Clips ({clips})"),
                    (true, false) => format!("All sound clips ({clips})"),
                    (false, true) => format!("Ausgewählte Ton-Clips ({clips})"),
                    (false, false) => format!("Selected sound clips ({clips})"),
                });
                ui.end_row();

                ui.label(egui::RichText::new(tr("Messen nach", "Measure")).color(p.secondary));
                egui::ComboBox::from_id_salt("normalize-measure").selected_text(n.measure.label()).width(170.0).show_ui(ui, |ui| {
                    for m in Measure::ALL {
                        ui.selectable_value(&mut n.measure, m, m.label());
                    }
                });
                ui.end_row();

                ui.label(egui::RichText::new(tr("Ziel", "Target")).color(p.secondary));
                ui.horizontal(|ui| {
                    let (measure, range) = (n.measure, n.measure.target_range());
                    ui.add(egui::DragValue::new(n.target()).range(range).speed(0.1).max_decimals(1));
                    ui.label(egui::RichText::new(measure.unit()).color(p.secondary));
                    if measure == Measure::Loudness {
                        ui.menu_button(tr("Vorgaben", "Presets"), |ui| {
                            let presets = [
                                (-23.0, tr("−23 LUFS – Rundfunk (EBU R128)", "−23 LUFS – Broadcast (EBU R128)")),
                                (-16.0, tr("−16 LUFS – Podcasts", "−16 LUFS – Podcasts")),
                                (-14.0, tr("−14 LUFS – YouTube & Streaming", "−14 LUFS – YouTube & Streaming")),
                            ];
                            for (value, label) in presets {
                                if ui.button(label).clicked() {
                                    n.loudness_target = value;
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                });
                ui.end_row();

                ui.label(egui::RichText::new(tr("Pegel setzen", "Set Level")).color(p.secondary));
                ui.vertical(|ui| {
                    let items: Vec<(Scope, String)> = Scope::ALL.iter().map(|s| (*s, s.label().to_string())).collect();
                    crate::widgets::segmented(ui, &mut n.scope, &items, p);
                    let text = match n.scope {
                        Scope::EachClip => tr("Jeder Clip erreicht das Ziel – leise und laute klingen danach gleich laut.", "Every clip reaches the target – quiet and loud ones end up alike."),
                        Scope::Together => tr("Eine Änderung für alle: Zusammen erreichen sie das Ziel, und leisere Clips bleiben leiser.", "One change for all: together they reach the target, and quieter clips stay quieter."),
                    };
                    ui.label(egui::RichText::new(text).font(theme::regular(11.0)).color(p.secondary));
                });
                ui.end_row();
            });
        });
        if let Some(failure) = &n.failure {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("{}  {failure}", ph::WARNING)).color(p.orange));
        } else if clips == 0 {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("{}  {}", ph::INFO, tr("Wähle Ton-Clips aus – oder nichts, um alle zu normalisieren.", "Select sound clips – or nothing, to normalize all of them."))).color(p.secondary));
        }
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            if let Some(fraction) = measuring {
                ui.label(egui::RichText::new(tr("Messe …", "Measuring …")).font(theme::regular(11.0)).color(p.secondary));
                ui.add(egui::ProgressBar::new(fraction as f32).desired_width(160.0));
                ui.ctx().request_repaint();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = egui::Button::new(egui::RichText::new(tr("Normalisieren", "Normalize")).color(Color32::WHITE)).fill(p.accent);
                if ui.add_enabled(clips > 0 && measuring.is_none(), button).clicked() {
                    start = true;
                }
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
    });
    if start {
        let settings = app.editor.normalize.settings();
        app.start_normalizing(settings);
    }
    // Cancel first stops the measuring, then closes the sheet
    if cancel || modal.should_close() {
        if app.editor.normalize.is_measuring() {
            if cancel {
                app.cancel_normalizing();
            }
        } else {
            app.editor.normalize.open = false;
        }
    }
}
