//! Export-Bereich (Mac: `UI/Export/ExportView.swift`): on the left the edit is rendered, on the
//! right are all files of the project (recordings and exports).

use crate::app::App;
use crate::editor::timecode;
use crate::inspector::combo;
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::export::{export, ExportFormat, ExportJob, ExportOutcome, ExportProgress};
use mc_engine::loudness::LoudnessTarget;
use mc_model::i18n::tr;
use mc_model::settings::OutputResolution;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

pub enum ExportStatus {
    Idle,
    Exporting(Arc<ExportProgress>, std::sync::mpsc::Receiver<Result<ExportOutcome, String>>),
    Finished(ExportOutcome),
    Failed(String),
}

pub struct ExportState {
    pub name: String,
    pub format: ExportFormat,
    pub loudness: LoudnessTarget,
    pub resolution: Option<OutputResolution>,
    pub destination: Option<PathBuf>,
    /// Untertitel als SRT neben die Datei legen
    pub saves_captions: bool,
    pub status: ExportStatus,
    /// Edit → "Render Edit …": die Einstellungen in einem Fenster über der Zeitleiste
    pub sheet_open: bool,
    /// Eine Datei dieses Namens gibt es schon: ersetzen oder beide behalten?
    existing: Option<PathBuf>,
    /// Dateien, die in dieser Sitzung exportiert wurden (Abzeichen „Exportiert“)
    pub exported: Vec<PathBuf>,
    files: Vec<FileRow>,
    scanned: Option<(PathBuf, Instant)>,
    thumbs: Arc<Mutex<HashMap<PathBuf, Option<egui::ColorImage>>>>,
    textures: HashMap<PathBuf, egui::TextureHandle>,
}

impl Default for ExportState {
    fn default() -> Self {
        ExportState {
            name: String::new(),
            format: ExportFormat::H264,
            loudness: LoudnessTarget::Original,
            resolution: None,
            destination: None,
            saves_captions: true,
            status: ExportStatus::Idle,
            sheet_open: false,
            existing: None,
            exported: Vec::new(),
            files: Vec::new(),
            scanned: None,
            thumbs: Arc::default(),
            textures: HashMap::new(),
        }
    }
}

#[derive(Clone)]
struct FileRow {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

/// Der Ordner des Projekts neben seinen Aufnahmen. `None`: the recordings folder is not chosen yet.
pub fn project_folder(app: &App) -> Option<PathBuf> {
    let base = mc_engine::locations::default_folder()?;
    let name = app.project.recording_folder_name.clone().unwrap_or_else(|| mc_model::naming::sanitize(&app.project.name));
    Some(base.join(name))
}

/// "Export" was pressed: into the folder chosen for this export, else the project's. The first
/// export without a folder of its own asks for the recordings folder and goes on when the dialog
/// is answered. A file of the same name is asked about first.
pub fn export_pressed(app: &mut App) {
    let folder = match app.editor.export.destination.clone().or_else(|| project_folder(app)) {
        Some(folder) => folder,
        None => {
            // (chosen meanwhile: `project_folder` would have said so; this opens the dialog)
            app.recordings_folder_or_ask(crate::dialogs::Then::Export);
            return;
        }
    };
    let target = mc_engine::export::file_path(&folder, &base_name(app), app.editor.export.format.extension());
    if target.exists() {
        app.editor.export.existing = Some(target);
    } else {
        start(app, folder, false);
    }
}

impl ExportState {
    /// Look through the project's folder again with the next frame.
    pub fn rescan(&mut self) {
        self.scanned = None;
    }

    /// Another project is open: the rendered files and the folder chosen were the last one's (a
    /// rendering still running finishes and stays listed).
    pub fn forget_project(&mut self) {
        self.sheet_open = false;
        self.existing = None;
        // The name and the folder for the next render are the new project's in any case – a
        // rendering that runs has its own
        self.name.clear();
        self.destination = None;
        self.files.clear();
        self.scanned = None;
        if matches!(self.status, ExportStatus::Exporting(..)) {
            return;
        }
        self.status = ExportStatus::Idle;
        self.exported.clear();
    }
}

fn card(ui: &mut egui::Ui, p: &Palette, icon: &str, color: Color32, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(if p.dark { Color32::from_rgb(0x2C, 0x2C, 0x2E) } else { Color32::WHITE })
        .corner_radius(14.0)
        .stroke(Stroke::new(1.0_f32, p.primary(0.08)))
        .inner_margin(16.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                widgets::icon_tile(ui.painter(), r, color, icon, 8.0, 16.0);
                ui.label(egui::RichText::new(title).font(theme::semibold(14.0)));
            });
            ui.add_space(8.0);
            body(ui);
        });
}

fn open_path(path: &Path) {
    mc_engine::platform::open(path);
}

fn reveal(path: &Path) {
    mc_engine::platform::reveal(path);
}

fn file_buttons(ui: &mut egui::Ui, path: &Path) {
    if ui.button(ph::FOLDER).on_hover_text(tr("Im Dateimanager zeigen", "Show in File Manager")).clicked() {
        reveal(path);
    }
    if ui.button(ph::PLAY).on_hover_text(tr("Abspielen", "Play")).clicked() {
        open_path(path);
    }
}

pub fn show(app: &mut App, ctx: &egui::Context, _frame: &eframe::Frame, p: &Palette) {
    poll(app);
    egui::SidePanel::left("export-left")
        .exact_width(430.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(p.window).inner_margin(20.0))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                export_card(app, ui, p);
            });
        });
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.canvas).inner_margin(egui::Margin::symmetric(20, 16))).show(ctx, |ui| files(app, ui, p, ctx));
}

fn export_card(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    card(ui, p, ph::FILM_STRIP, p.accent, tr("Schnitt rendern", "Render the Edit"), |ui| export_form(app, ui, p));
}

/// Edit → "Render Edit …" (Ctrl+E): dieselben Einstellungen in einem Fenster über der Zeitleiste.
pub fn sheet(app: &mut App, ctx: &egui::Context, p: &Palette) {
    let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
    let modal = egui::Modal::new(egui::Id::new("export-sheet")).frame(frame).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            widgets::icon_tile(ui.painter(), r, p.accent, ph::EXPORT, 8.0, 16.0);
            ui.label(egui::RichText::new(tr("Schnitt rendern", "Render the Edit")).font(theme::semibold(16.0)));
        });
        ui.add_space(12.0);
        export_form(app, ui, p);
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(tr("Alle Dateien zeigen", "Show All Files")).clicked() {
                app.editor.export.sheet_open = false;
                app.mode = crate::app::Mode::Export;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let exporting = matches!(app.editor.export.status, ExportStatus::Exporting(..));
                if ui.button(if exporting { tr("Im Hintergrund fortsetzen", "Continue in Background") } else { tr("Fertig", "Done") }).clicked() {
                    app.editor.export.sheet_open = false;
                }
            });
        });
    });
    if modal.should_close() && app.editor.export.existing.is_none() {
        app.editor.export.sheet_open = false;
    }
}

/// Einstellungen, Fortschritt und Ergebnis – im Export-Bereich und im Fenster über dem Schnitt.
fn export_form(app: &mut App, ui: &mut egui::Ui, p: &Palette) {
    let tl = app.project.edit.clone();
    // (an empty name means the project's – shown as a hint; typed back in, the field could not
    // be cleared to type another)
    let project_name = app.project.name.clone();
    let folder: Option<PathBuf> = app.editor.export.destination.clone().or_else(|| project_folder(app));
    let exporting = matches!(app.editor.export.status, ExportStatus::Exporting(..));
    // "Choose …" next to the folder was pressed
    let mut choose_folder = false;
    {
        let e = &mut app.editor.export;
        egui::Grid::new("export-grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label(tr("Name", "Name"));
            ui.add_enabled(!exporting, egui::TextEdit::singleline(&mut e.name).hint_text(project_name.as_str()).desired_width(f32::INFINITY));
            ui.end_row();
            ui.label("Format");
            ui.vertical(|ui| {
                let items: Vec<(ExportFormat, &str)> = ExportFormat::ALL.iter().map(|f| (*f, f.label())).collect();
                ui.add_enabled_ui(!exporting, |ui| combo(ui, "xformat", &mut e.format, &items));
                ui.label(egui::RichText::new(e.format.detail()).font(theme::regular(11.0)).color(p.secondary));
            });
            ui.end_row();
            if !e.format.is_audio_only() {
                ui.label(tr("Größe", "Size"));
                let mut res = e.resolution.unwrap_or(tl.settings.resolution);
                let portrait = tl.settings.aspect() < 1.0;
                let labels: Vec<(OutputResolution, String)> = [OutputResolution::Hd720, OutputResolution::Hd1080, OutputResolution::Qhd1440, OutputResolution::Uhd4k]
                    .iter()
                    .map(|r| {
                        let (w, h) = r.landscape_size();
                        (*r, if portrait { format!("{h} × {w}") } else { format!("{w} × {h}") })
                    })
                    .collect();
                let refs: Vec<(OutputResolution, &str)> = labels.iter().map(|(r, l)| (*r, l.as_str())).collect();
                if ui.add_enabled_ui(!exporting, |ui| combo(ui, "xres", &mut res, &refs)).inner {
                    e.resolution = Some(res);
                }
                ui.end_row();
            }
            ui.label(tr("Lautheit", "Loudness"));
            ui.vertical(|ui| {
                let items: Vec<(LoudnessTarget, &str)> = LoudnessTarget::ALL.iter().map(|l| (*l, l.label())).collect();
                ui.add_enabled_ui(!exporting, |ui| combo(ui, "xloud", &mut e.loudness, &items));
                ui.label(egui::RichText::new(e.loudness.detail()).font(theme::regular(11.0)).color(p.secondary));
            });
            ui.end_row();
            ui.label(tr("Sichern in", "Save in"));
            ui.horizontal(|ui| {
                match &folder {
                    Some(f) => ui.label(f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).on_hover_text(mc_engine::locations::display_path(f)),
                    None => ui.label(egui::RichText::new(tr("Noch nicht gewählt", "Not chosen yet")).color(p.secondary)),
                };
                if ui.add_enabled(!exporting, egui::Button::new(tr("Auswählen …", "Choose …"))).clicked() {
                    choose_folder = true;
                }
            });
            ui.end_row();
            if !tl.caption_cues().is_empty() {
                ui.label(tr("Untertitel", "Captions"));
                ui.add_enabled(!exporting, egui::Checkbox::new(&mut e.saves_captions, tr("Als SRT-Datei daneben sichern", "Save as SRT file next to it")));
                ui.end_row();
            }
            ui.label(tr("Länge", "Length"));
            ui.label(egui::RichText::new(timecode(tl.duration(), tl.settings.frame_rate)).font(theme::mono(13.0)));
            ui.end_row();
        });
        ui.add_space(8.0);
        match &app.editor.export.status {
            ExportStatus::Exporting(progress, _) => {
                let f = progress.fraction() as f32;
                ui.add(egui::ProgressBar::new(f).show_percentage());
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                ui.ctx().request_repaint();
            }
            ExportStatus::Finished(outcome) => {
                let outcome = outcome.clone();
                let name = outcome.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                ui.label(egui::RichText::new(format!("{}  {} „{name}“", ph::CHECK_CIRCLE, tr("Gesichert als", "Saved as"))).color(p.green));
                if let Some(l) = outcome.loudness.filter(|l| l.after.is_finite()) {
                    ui.label(egui::RichText::new(format!("{} {:.1} LUFS · True Peak {:.1} dB", tr("Lautheit", "Loudness"), l.after, l.true_peak)).font(theme::regular(11.0)).color(p.secondary));
                }
                ui.horizontal(|ui| file_buttons(ui, &outcome.path));
            }
            ExportStatus::Failed(err) => {
                if err != "cancelled" {
                    ui.label(egui::RichText::new(format!("{}  {err}", ph::WARNING)).color(p.orange));
                }
            }
            ExportStatus::Idle => {}
        }
        ui.add_space(6.0);
        let again = matches!(app.editor.export.status, ExportStatus::Finished(_));
        let label = if again {
            tr("Erneut rendern", "Render Again")
        } else if app.editor.export.format.is_audio_only() {
            tr("Audio rendern", "Render Audio")
        } else {
            tr("Video rendern", "Render Video")
        };
        let button = egui::Button::new(egui::RichText::new(format!("{}  {label}", ph::EXPORT)).color(Color32::WHITE).font(theme::semibold(13.0))).fill(p.accent).corner_radius(16.0).min_size(Vec2::new(ui.available_width(), 32.0));
        if ui.add_enabled(!exporting && !tl.is_empty(), button).clicked() {
            export_pressed(app);
        }
        if tl.is_empty() {
            ui.label(egui::RichText::new(tr("Der Schnitt ist leer – nimm etwas auf und wähle „Jetzt schneiden“.", "The edit is empty – record something and choose “Cut Now”.")).font(theme::regular(11.0)).color(p.secondary));
        }
    }
    if choose_folder {
        let request = crate::dialogs::Request::folder()
            .title(tr("Ordner für diesen Export wählen", "Choose the folder for this export"))
            .start(folder.unwrap_or_else(mc_engine::locations::suggested_start));
        app.ask(crate::dialogs::Purpose::ExportFolder, request);
    }
    confirm_replace(app, ui.ctx(), p);
}

/// „„Name.mp4“ gibt es schon. Möchtest du die Datei ersetzen?“
fn confirm_replace(app: &mut App, ctx: &egui::Context, p: &Palette) {
    let Some(existing) = app.editor.export.existing.clone() else { return };
    let folder = existing.parent().map(PathBuf::from).unwrap_or_default();
    let file = existing.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir = existing.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let de = mc_model::i18n::lang() == mc_model::i18n::Lang::De;
    let mut choice = None;
    let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
    let modal = egui::Modal::new(egui::Id::new("export-replace")).frame(frame).show(ctx, |ui| {
        ui.set_width(360.0);
        let title = if de { format!("„{file}“ gibt es schon. Möchtest du die Datei ersetzen?") } else { format!("“{file}” already exists. Do you want to replace it?") };
        ui.label(egui::RichText::new(title).font(theme::semibold(14.0)));
        ui.add_space(6.0);
        let detail = if de {
            format!("Ersetzen überschreibt die Datei in „{dir}“, sobald die neue fertig ist. Beide behalten sichert die neue unter einem neuen Namen.")
        } else {
            format!("Replacing overwrites the file in “{dir}” once the new one is finished. Keep Both saves the new one under a new name.")
        };
        ui.label(egui::RichText::new(detail).font(theme::regular(12.0)).color(p.secondary));
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(egui::Button::new(egui::RichText::new(tr("Ersetzen", "Replace")).color(Color32::WHITE)).fill(p.red)).clicked() {
                choice = Some(Some(true));
            }
            if ui.button(tr("Beide behalten", "Keep Both")).clicked() {
                choice = Some(Some(false));
            }
            if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                choice = Some(None);
            }
        });
    });
    if modal.should_close() && choice.is_none() {
        choice = Some(None);
    }
    if let Some(c) = choice {
        app.editor.export.existing = None;
        if let Some(replacing) = c {
            start(app, folder, replacing);
        }
    }
}

/// Export the edit with the current settings into the chosen folder (or the project's), under
/// a new name if one of that name is there – what the Export button does when nothing is in
/// the way.
pub fn begin(app: &mut App) {
    match app.editor.export.destination.clone().or_else(|| project_folder(app)) {
        Some(folder) => start(app, folder, false),
        // no recordings folder yet: asked for where a dialog can be answered, and the export
        // goes on from there
        None if app.script_dialogs => export_pressed(app),
        None => app.editor.export.status = ExportStatus::Failed(tr("Wähle einen Ordner für deine Aufnahmen, um zu exportieren.", "Choose a folder for your recordings to export.").to_string()),
    }
}

fn base_name(app: &App) -> String {
    let e = &app.editor.export;
    mc_model::naming::sanitize(if e.name.trim().is_empty() { &app.project.name } else { &e.name })
}

/// `replacing`: eine Datei gleichen Namens überschreiben – erst wenn die neue fertig ist, damit ein
/// abgebrochener oder fehlgeschlagener Export die alte stehen lässt. Sonst ein neuer Name („Name (2)“).
fn start(app: &mut App, folder: PathBuf, replacing: bool) {
    let base = base_name(app);
    let e = &mut app.editor.export;
    let _ = std::fs::create_dir_all(&folder);
    let ext = e.format.extension();
    let target = if replacing { mc_engine::export::file_path(&folder, &base, ext) } else { mc_engine::export::unique_path(&folder, &base, ext) };
    // Beim Ersetzen erst unter einem verborgenen Namen daneben schreiben
    let path = if replacing { folder.join(format!(".{}.{ext}.part", mc_model::Uuid::new_v4())) } else { target.clone() };
    let job = ExportJob { format: e.format, loudness: e.loudness, resolution: e.resolution.unwrap_or(app.project.edit.settings.resolution), path, range: None };
    let progress = Arc::new(ExportProgress::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let gpu = app.engine.gpu.clone();
    let tl = app.project.edit.clone();
    let pr = progress.clone();
    let cues = if e.saves_captions { tl.caption_cues() } else { Vec::new() };
    std::thread::Builder::new()
        .name("export".into())
        .spawn(move || {
            let mut r = export(gpu, &tl, &job, &pr).map_err(|e| format!("{e:#}"));
            if let Ok(o) = &mut r {
                if o.path != target {
                    // Die alte Datei erst jetzt ersetzen
                    if let Err(e) = std::fs::rename(&o.path, &target) {
                        let _ = std::fs::remove_file(&o.path);
                        let _ = tx.send(Err(e.to_string()));
                        return;
                    }
                    o.path = target.clone();
                }
                if !cues.is_empty() {
                    let _ = std::fs::write(target.with_extension("srt"), mc_model::captions::subrip(&cues));
                }
            }
            let _ = tx.send(r);
        })
        .ok();
    e.status = ExportStatus::Exporting(progress, rx);
    crate::desktop::set_sleep_blocked(crate::desktop::AwakeFor::Render, true);
}

pub fn poll(app: &mut App) {
    let ExportStatus::Exporting(_, rx) = &app.editor.export.status else { return };
    let r = match rx.try_recv() {
        Ok(r) => r,
        Err(std::sync::mpsc::TryRecvError::Empty) => return,
        // The render thread is gone without an answer (it could not be started, or it broke
        // down): that is a failed render, not one that runs for ever.
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(tr("Das Rendern wurde unterbrochen.", "Rendering was interrupted.").to_string()),
    };
    crate::desktop::set_sleep_blocked(crate::desktop::AwakeFor::Render, false);
    app.editor.export.status = match r {
        Ok(o) => {
            app.editor.export.exported.retain(|p| *p != o.path);
            app.editor.export.exported.push(o.path.clone());
            app.editor.export.scanned = None;
            ExportStatus::Finished(o)
        }
        Err(e) => ExportStatus::Failed(e),
    };
}

/// The app is quitting: a render that runs is stopped, and waited for – it removes what it has
/// written so far (left alone, half a film would stay under the name of a whole one).
pub fn stop_for_exit(app: &mut App) {
    if let ExportStatus::Exporting(progress, rx) = &app.editor.export.status {
        progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
        crate::desktop::set_sleep_blocked(crate::desktop::AwakeFor::Render, false);
    }
}

fn files(app: &mut App, ui: &mut egui::Ui, p: &Palette, ctx: &egui::Context) {
    // Until the recordings folder is chosen there is no project folder: the list stays empty.
    let chosen = project_folder(app);
    let folder = chosen.clone().unwrap_or_default();
    let stale = app.editor.export.scanned.as_ref().is_none_or(|(f, t)| *f != folder || t.elapsed().as_secs() > 5);
    if stale {
        let mut rows: Vec<FileRow> = chosen
            .as_ref()
            .ok_or(())
            .and_then(|folder| std::fs::read_dir(folder).map_err(|_| ()))
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter(|e| e.path().extension().and_then(|x| x.to_str()).is_some_and(|x| ["mp4", "mov", "m4a", "wav"].contains(&x.to_lowercase().as_str())))
                    .filter_map(|e| {
                        let m = e.metadata().ok()?;
                        Some(FileRow { path: e.path(), size: m.len(), modified: m.modified().unwrap_or(SystemTime::UNIX_EPOCH) })
                    })
                    .collect()
            })
            .unwrap_or_default();
        rows.sort_by(|a, b| b.modified.cmp(&a.modified));
        app.editor.export.files = rows;
        app.editor.export.scanned = Some((folder.clone(), Instant::now()));
    }
    // Vorschaubilder im Hintergrund
    for f in app.editor.export.files.clone() {
        let video = matches!(f.path.extension().and_then(|x| x.to_str()), Some("mp4") | Some("mov"));
        let mut t = app.editor.export.thumbs.lock();
        // Schlüssel mit Größe: eine Datei, die noch geschrieben wurde, bekommt später ein neues Bild
        let key = PathBuf::from(format!("{}|{}", f.path.display(), f.size));
        if video && !t.contains_key(&key) {
            t.insert(key.clone(), None);
            let thumbs = app.editor.export.thumbs.clone();
            let path = f.path.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let img = mc_engine::media::thumbnails(&path, &[0.5], 108).ok().and_then(|v| v.into_iter().next()).map(|(_, w, h, px)| egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px));
                thumbs.lock().insert(key, img);
                ctx.request_repaint();
            });
        }
    }
    {
        let t = app.editor.export.thumbs.lock();
        for (path, img) in t.iter() {
            if let Some(img) = img {
                if !app.editor.export.textures.contains_key(path) {
                    let h = ctx.load_texture(format!("file-{}", path.display()), img.clone(), egui::TextureOptions::LINEAR);
                    app.editor.export.textures.insert(path.clone(), h);
                }
            }
        }
    }
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(format!("{} „{}“", tr("Dateien von", "Files of"), app.project.name)).font(theme::semibold(15.0)));
            let shown = match &chosen {
                Some(folder) => mc_engine::locations::display_path(folder),
                None => tr("Der Aufnahmeordner ist noch nicht gewählt – die erste Aufnahme fragt danach.", "The recordings folder is not chosen yet – the first recording asks for it.").to_string(),
            };
            // (a long path ends in "…" before the buttons on the right, and shows whole on hover)
            ui.set_max_width((ui.available_width() - 150.0).max(120.0));
            ui.add(egui::Label::new(egui::RichText::new(&shown).font(theme::regular(11.0)).color(p.secondary)).truncate()).on_hover_text(shown);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(ph::ARROW_CLOCKWISE).on_hover_text(tr("Aktualisieren", "Refresh")).clicked() {
                app.editor.export.scanned = None;
            }
            match &chosen {
                Some(folder) => {
                    if ui.button(tr("Ordner zeigen", "Show Folder")).clicked() {
                        // (a project that has not recorded yet has no folder: show where it will be)
                        open_path(if folder.is_dir() { folder } else { folder.parent().unwrap_or(folder) });
                    }
                }
                None => {
                    if ui.button(tr("Aufnahmeordner wählen …", "Choose Recordings Folder …")).clicked() {
                        app.ask_recordings_folder(crate::dialogs::Then::Nothing);
                    }
                }
            }
        });
    });
    ui.separator();
    let recordings: std::collections::HashSet<String> = app.project.edit.media.iter().filter(|m| m.take_id.is_some()).map(|m| m.path.replace('\\', "/").to_lowercase()).collect();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if app.editor.export.files.is_empty() {
            ui.add_space(30.0);
            ui.label(egui::RichText::new(tr("Hier erscheinen die Aufnahmen und Exporte dieses Projekts.", "The recordings and exports of this project appear here.")).color(p.secondary));
        }
        for f in app.editor.export.files.clone() {
            let ext = f.path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
            let video = ext == "mp4" || ext == "mov";
            egui::Frame::new().fill(p.primary(0.04)).corner_radius(10.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(96.0, 54.0), Sense::hover());
                    ui.painter().rect_filled(r, 6.0, Color32::from_gray(30));
                    if let Some(t) = app.editor.export.textures.get(&PathBuf::from(format!("{}|{}", f.path.display(), f.size))) {
                        let size = t.size_vec2();
                        let s = (r.width() / size.x).max(r.height() / size.y);
                        let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), Vec2::new(r.width() / (size.x * s), r.height() / (size.y * s)));
                        ui.painter().image(t.id(), r, uv, Color32::WHITE);
                    } else {
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, if video { ph::FILM_STRIP } else { ph::WAVEFORM }, theme::regular(20.0), Color32::from_gray(160));
                    }
                    ui.vertical(|ui| {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(f.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()).font(theme::semibold(13.0)));
                            let key = f.path.to_string_lossy().replace('\\', "/").to_lowercase();
                            if app.editor.export.exported.contains(&f.path) {
                                badge(ui, tr("Exportiert", "Exported"), p.accent);
                            } else if recordings.contains(&key) || f.path.file_stem().is_some_and(|s| s.to_string_lossy().contains(" 20")) {
                                badge(ui, tr("Aufnahme", "Recording"), p.red);
                            }
                        });
                        let date: chrono::DateTime<chrono::Local> = f.modified.into();
                        ui.label(egui::RichText::new(format!("{} · {}", human_size(f.size), date.format("%d.%m.%Y, %H:%M"))).font(theme::regular(11.0)).color(p.secondary));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // rechts nach links: Abspielen, Ordner
                        if ui.button(ph::PLAY).on_hover_text(tr("Abspielen", "Play")).clicked() {
                            open_path(&f.path);
                        }
                        if ui.button(ph::FOLDER).on_hover_text(tr("Im Dateimanager zeigen", "Show in File Manager")).clicked() {
                            reveal(&f.path);
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
    });
}

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new().fill(color.gamma_multiply(0.15)).corner_radius(5.0).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
        ui.label(egui::RichText::new(text).font(theme::semibold(11.0)).color(color));
    });
}

fn human_size(b: u64) -> String {
    let mb = b as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{} kB", b / 1000)
    }
}
