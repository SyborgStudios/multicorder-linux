//! Zustand und Fensteraufbau (Mac: `MainView.swift`, `AppModel.swift`).

use crate::canvas::CanvasState;
use crate::live::LiveState;
use crate::textures::TextureCache;
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use egui_phosphor::regular as ph;
use mc_engine::engine::Engine;
use mc_engine::file_sink::RecordingResult;
use mc_model::i18n::tr;
use mc_model::{Project, Uuid};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    Node(Uuid),
    Wire(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Record,
    Edit,
    Export,
}

/// Geräte – im Hintergrund alle 3 s aktualisiert. Screens and windows are not listed: under
/// Wayland the desktop's own picker chooses them when a screen or window node is added.
#[derive(Clone, Default)]
pub struct DeviceSnapshot {
    pub devices: mc_engine::devices::Devices,
}

pub struct ResultsBanner {
    pub results: Vec<RecordingResult>,
    pub folder: Option<PathBuf>,
}

/// "New Project …": the name, and the template it is to get.
struct NewProject {
    name: String,
    template: Option<mc_model::templates::Template>,
    /// The field has been given the focus (once, when the dialog opens)
    focused: bool,
}

pub struct App {
    pub engine: Engine,
    pub project: Project,
    pub dirty: bool,
    save_due: Option<Instant>,
    /// The working copy could not be written the last time (said once, until it works again)
    autosave_failed: bool,
    pub selection: Selection,
    pub mode: Mode,
    pub show_library: bool,
    pub show_inspector: bool,
    pub show_live: bool,
    pub live_height: f32,
    pub canvas: CanvasState,
    pub live: LiveState,
    toasts: Vec<(String, Instant)>,
    pub results: Option<ResultsBanner>,
    pub textures: TextureCache,
    pub devices: Arc<Mutex<DeviceSnapshot>>,
    pub file_path: Option<PathBuf>,
    pub library_effects_expanded: bool,
    finishing: Option<std::sync::mpsc::Receiver<(Vec<RecordingResult>, Vec<String>)>>,
    pub(crate) hotkeys: std::sync::mpsc::Receiver<crate::hotkeys::HotKey>,
    pub show_compact: bool,
    pub(crate) show_shortcuts: bool,
    /// Positionen vor dem letzten „Neu anordnen“ (Strg+Z)
    pub undo_positions: Option<Vec<(Uuid, [f64; 2])>>,
    pub editor: crate::editor::EditorState,
    /// Nach „Einladen“: Link kopieren, sobald er da ist
    pub invite_copy: Option<Uuid>,
    /// Symbol im Infobereich
    tray: Option<crate::tray::Tray>,
    pub vcam: crate::vcam::VirtualCameraManager,
    /// Letzter Abgleich der Bildformen (viermal pro Sekunde)
    aspects_at: Instant,
    /// Gezeichnete Bilder seit dem Start (das Fenster wird erst maximiert, wenn es sichtbar ist)
    frames_drawn: u32,
    /// The window title as it was last set
    shown_title: String,
    /// `MULTICORDER_TIMING=1`: frames drawn since the last report, and when that was
    timing: Option<(u32, Instant)>,
    /// Offene Rückfrage vor dem Verwerfen eines Takes (true: danach neu aufnehmen)
    discard_question: Option<bool>,
    /// "Open …" was answered while the open project holds work that is in no project file: the
    /// file to open, waiting for "Save / Don't Save / Cancel"
    open_question: Option<PathBuf>,
    /// … and "Save" was chosen for a project that has no file yet: opened once "Save As" is done
    pub(crate) open_after_save: Option<PathBuf>,
    /// Der Take, der gerade abgeschlossen wird, ist verworfen (true: danach neu aufnehmen)
    pub(crate) discarding: Option<bool>,
    /// Smart Cut: Aktivität, Protokoll der Takes, Anordnen
    pub(crate) director: crate::smart_cut::SmartDirector,
    /// Programmbild: ganzes Fenster, schwebendes Fenster, Vollbild
    pub program: crate::program::ProgramState,
    /// What the command line asked for (`--demo` …)
    launch: crate::Launch,
    /// `--script`: the steps still to be carried out
    pub(crate) script: Option<crate::script::Script>,
    /// `--script`: what a hand would do, still to be handed to the interface, one batch per frame
    pub(crate) injected: std::collections::VecDeque<crate::script::Injected>,
    /// "Check Sync …": the open dialog and its measurement
    pub(crate) sync: Option<crate::sync_check::SyncCheckUi>,
    /// `--script`: start the check of the open dialog with the next frame
    pub(crate) sync_requested: bool,
    /// The dialog of the desktop that is open (choose a folder, open a file …)
    pub dialogs: crate::dialogs::Dialogs,
    /// Snapshots of the program picture: being written, the flash, where the last one went
    pub snapshots: crate::snapshot::Snapshots,
    /// `--script`: the script may open dialogs of the desktop (something answers them)
    pub(crate) script_dialogs: bool,
    /// The open question for the name of a new project
    new_project: Option<NewProject>,
}

/// An example project of test signals: test picture and test tone into a file output.
fn demo_project() -> Project {
    use mc_model::{Media, NodeKind};
    let mut p = Project::new(tr("Beispiel", "Example"));
    let pattern = p.add_node(NodeKind::TestPattern, None, [80.0, 60.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [80.0, 330.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [460.0, 120.0]);
    let _ = p.connect(pattern, file, Media::Video);
    let _ = p.connect(tone, file, Media::Audio);
    p
}

/// Projects and everything else the app keeps: `~/.local/share/multicorder`.
pub fn app_data() -> PathBuf {
    mc_engine::platform::data_dir()
}

fn autosave_path() -> PathBuf {
    app_data().join("Projects").join("Current.multicorder")
}

/// Wo die Arbeitskopie zuletzt geöffnet oder gesichert wurde (für Strg+S nach einem Neustart).
fn file_path_store() -> PathBuf {
    app_data().join("Projects").join("Current.path")
}

/// The file of a project saved under a name chosen in "Save As …": a name typed without its
/// ending still gets a project file.
fn project_file_named(chosen: &Path) -> PathBuf {
    if chosen.extension().is_some_and(|e| e == "multicorder") {
        return chosen.to_path_buf();
    }
    let mut name = chosen.file_name().unwrap_or_default().to_os_string();
    name.push(".multicorder");
    chosen.with_file_name(name)
}

impl App {
    pub fn new(cc: &eframe::CreationContext, engine: Engine, launch: crate::Launch) -> App {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_style(&cc.egui_ctx);
        crate::idle::start();
        // `--demo`: the saved working copy is neither read nor (see `autosave`) written
        let project = if launch.demo {
            demo_project()
        } else {
            std::fs::read_to_string(autosave_path()).ok().and_then(|s| Project::from_json(&s).ok()).unwrap_or_default()
        };
        let devices = Arc::new(Mutex::new(DeviceSnapshot::default()));
        {
            let d = devices.clone();
            let ctx = cc.egui_ctx.clone();
            std::thread::Builder::new()
                .name("devices".into())
                .spawn(move || loop {
                    let snap = DeviceSnapshot { devices: mc_engine::devices::scan() };
                    let changed = {
                        let mut g = d.lock();
                        let changed = g.devices != snap.devices;
                        *g = snap;
                        changed
                    };
                    if changed {
                        ctx.request_repaint();
                    }
                    std::thread::sleep(Duration::from_secs(3));
                })
                .ok();
        }
        // What is not installed is said right away, not only when Record is pressed
        let mut notices = Vec::new();
        {
            use mc_engine::encode::{missing, Needs};
            let mut all: Vec<&str> = Vec::new();
            for needs in [Needs::Capture, Needs::Recording] {
                for m in missing(needs) {
                    if !all.contains(&m) {
                        all.push(m);
                    }
                }
            }
            if !all.is_empty() {
                notices.push((format!("{}: {}", tr("GStreamer-Plugins fehlen", "GStreamer plugins are missing"), all.join(", ")), Instant::now() + Duration::from_secs(20)));
            }
        }
        App {
            engine,
            canvas: CanvasState::from_project(&project),
            project,
            dirty: true,
            save_due: None,
            autosave_failed: false,
            selection: Selection::None,
            mode: match launch.mode.as_deref() {
                Some("edit") => Mode::Edit,
                Some("export") => Mode::Export,
                _ => Mode::Record,
            },
            show_library: true,
            show_inspector: true,
            show_live: true,
            live_height: 0.0,
            live: LiveState::default(),
            toasts: notices,
            results: None,
            textures: TextureCache::default(),
            devices,
            file_path: if launch.demo { None } else { std::fs::read_to_string(file_path_store()).ok().map(|s| PathBuf::from(s.trim())).filter(|p| p.exists()) },
            library_effects_expanded: false,
            finishing: None,
            hotkeys: crate::hotkeys::start(cc.egui_ctx.clone()),
            show_compact: false,
            show_shortcuts: false,
            undo_positions: None,
            editor: Default::default(),
            invite_copy: None,
            tray: crate::tray::Tray::new(cc.egui_ctx.clone()),
            vcam: crate::vcam::VirtualCameraManager::new(),
            aspects_at: Instant::now(),
            frames_drawn: 0,
            shown_title: String::new(),
            timing: mc_engine::timing::enabled().then(|| (0, Instant::now())),
            discard_question: None,
            open_question: None,
            open_after_save: None,
            discarding: None,
            director: Default::default(),
            program: Default::default(),
            script: launch.script.clone().map(crate::script::Script::new),
            injected: Default::default(),
            sync: None,
            sync_requested: false,
            dialogs: Default::default(),
            snapshots: Default::default(),
            script_dialogs: false,
            new_project: None,
            launch,
        }
    }

    /// `--demo`: nothing is saved.
    pub(crate) fn is_demo(&self) -> bool {
        self.launch.demo
    }

    /// Is something still in progress – files being closed, a take being put on the timeline,
    /// an export? (The script waits for that with `idle`.)
    pub(crate) fn busy(&self) -> bool {
        self.finishing.is_some()
            || self.editor.is_importing()
            || matches!(self.editor.export.status, crate::export_view::ExportStatus::Exporting(..))
            || self.sync.as_ref().is_some_and(|s| s.is_running())
            || self.dialogs.is_open()
            || self.snapshots.is_saving()
            || self.editor.normalize.is_measuring()
    }

    /// Viermal pro Sekunde: die Bildformen der Quellen an die Anordnungen geben – Fenster und
    /// geteilte Bildschirme behalten ihre Form und folgen, wenn sie in der Größe verändert werden.
    fn follow_content_aspects(&mut self) {
        if self.aspects_at.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.aspects_at = Instant::now();
        let aspects = self.engine.hubs.aspects();
        let mut changed = false;
        for n in self.project.nodes.iter_mut().filter(|n| n.kind.arranges_video()) {
            changed |= n.composition.update_content_aspects(&aspects);
        }
        if changed {
            // Engine abgleichen, ohne zu sichern (die Formen werden nicht gespeichert)
            self.dirty = true;
        }
    }

    /// Projekt geändert: Engine abgleichen und (1 s später) sichern.
    pub fn changed(&mut self) {
        self.dirty = true;
        self.save_due = Some(Instant::now() + Duration::from_secs(1));
    }

    /// Nur der Schnitt hat sich geändert: speichern, die Live-Engine bleibt, wie sie ist.
    pub fn edited(&mut self) {
        self.save_due = Some(Instant::now() + Duration::from_secs(1));
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push((text.into(), Instant::now()));
    }

    pub fn replace_project(&mut self, project: Project) {
        self.project = project;
        self.canvas = CanvasState::from_project(&self.project);
        self.selection = Selection::None;
        self.live = LiveState::default();
        self.open_question = None;
        self.editor.reset();
        // The player stands still on the new edit, whichever mode shows next (only the Edit mode
        // hands it the edit by itself)
        if let Some(player) = &self.editor.player {
            player.set_timeline(&self.project.edit);
        }
        self.forget_previous_project();
        self.changed();
    }

    /// Another project replaced the open one: what belonged to the one before goes with it – the
    /// last take with its "Cut Now", the exported files, open sheets.
    fn forget_previous_project(&mut self) {
        if !self.engine.is_recording() && self.finishing.is_none() {
            self.results = None;
        }
        self.editor.export.forget_project();
        self.editor.smart_cut_open = false;
        self.cancel_normalizing();
        self.editor.normalize.open = false;
        // Captions being made are the last project's speech
        self.cancel_captions();
        self.snapshots.forget();
    }

    /// File → "New Project …" (or "New from Template"): ask for the name first.
    pub fn ask_new_project(&mut self, template: Option<mc_model::templates::Template>) {
        if self.take_in_progress() {
            return;
        }
        self.new_project = Some(NewProject { name: self.suggested_project_name(), template, focused: false });
    }

    /// A take is being recorded, or its files are still being closed: it belongs to the open
    /// project, which cannot be replaced by a new one meanwhile (the take's "Cut Now" would turn
    /// up in the new project).
    pub(crate) fn take_in_progress(&self) -> bool {
        self.engine.is_recording() || self.finishing.is_some()
    }

    /// Is "Save / Don't Save / Cancel" open (asked by "Open …")?
    pub(crate) fn is_asking_about_unsaved_work(&self) -> bool {
        self.open_question.is_some()
    }

    /// Is the question for a new project's name open?
    pub(crate) fn is_asking_for_new_project(&self) -> bool {
        self.new_project.is_some()
    }

    /// The name offered for a new project: the next "Untitled Project N" that is neither a folder
    /// yet nor the open project.
    pub(crate) fn suggested_project_name(&self) -> String {
        let mut existing: std::collections::HashSet<String> = mc_engine::locations::default_folder()
            .and_then(|base| std::fs::read_dir(base).ok())
            .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
            .unwrap_or_default();
        existing.insert(self.project.name.clone());
        existing.extend(self.project.recording_folder_name.clone());
        mc_model::naming::next_untitled(&existing)
    }

    /// A fresh start under `name`. Nothing of the last project stays – its take, the timer, the
    /// edit, the exports –, and its recordings get a new folder (made right away when the
    /// recordings folder is chosen; a name whose folder holds recordings already becomes
    /// "Name 2").
    pub(crate) fn new_project(&mut self, name: &str, template: Option<mc_model::templates::Template>) {
        if self.take_in_progress() {
            return;
        }
        let typed = name.trim().to_string();
        // A name that leaves no folder name (only dots) counts as none
        let untitled = mc_model::project::is_untitled(&typed) || mc_model::naming::sanitize(&typed).is_empty();
        let base = mc_engine::locations::default_folder();
        let chosen = if untitled { mc_model::project::untitled_name() } else { mc_model::naming::fresh_name(&typed, base.as_deref()) };
        let mut notice = None;
        let mut project = match template {
            Some(t) => {
                let (project, n) = mc_model::templates::build(t, &self.template_devices(), &chosen);
                notice = n;
                project
            }
            None => Project::new(chosen.clone()),
        };
        if let Some(base) = &base {
            let folder = mc_model::naming::project_folder(&project.name, None, std::slice::from_ref(base));
            let made = std::fs::create_dir_all(base.join(&folder));
            if untitled && made.is_ok() {
                // "Untitled Project N": the folder just made stays this project's
                project.recording_folder_name = Some(folder);
            }
        }
        self.replace_project(project);
        self.mode = Mode::Record;
        // New projects begin without a file
        self.set_file_path(None);
        self.canvas.fit_requested = template.is_some();
        if let Some(n) = notice {
            self.toast(n);
        }
        if chosen != typed && !untitled {
            self.toast(match mc_model::i18n::lang() {
                mc_model::i18n::Lang::De => format!("„{typed}“ hat schon Aufnahmen – das neue Projekt heißt „{chosen}“."),
                _ => format!("“{typed}” has recordings already – the new project is called “{chosen}”."),
            });
        }
        if self.script.is_some() {
            println!("newproject: “{}”, {} node(s), recordings into {:?}", self.project.name, self.project.nodes.len(), crate::export_view::project_folder(self));
        }
        self.save_due = Some(Instant::now());
    }

    fn template_devices(&self) -> mc_model::templates::Devices {
        let d = self.devices.lock().devices.clone();
        mc_model::templates::Devices { cameras: d.cameras.clone(), microphones: d.microphones.clone(), default_microphone: d.default_microphone.clone() }
    }

    /// "New Project": the name. Says so if the canvas holds a setup that goes.
    fn new_project_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        // A recording begun meanwhile (a global shortcut): a new project would take it away
        if self.take_in_progress() {
            self.new_project = None;
        }
        let Some(dialog) = self.new_project.as_mut() else { return };
        // What goes with the open project: its canvas, or – on an empty canvas – an edit of
        // imported files
        let only_an_edit = self.project.nodes.is_empty() && !self.project.edit.clips.is_empty();
        let empty = self.project.nodes.is_empty() && !only_an_edit;
        let mut choice = None;
        let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
        let modal = egui::Modal::new(egui::Id::new("new-project")).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            let title = if empty { tr("Neues Projekt", "New Project") } else { tr("Neues Projekt beginnen?", "Start a new project?") };
            ui.label(egui::RichText::new(title).font(theme::semibold(14.0)));
            ui.add_space(6.0);
            if !empty {
                let warning = if only_an_edit {
                    tr("Der aktuelle Schnitt wird geleert. Nutze vorher „Projekt sichern“, um ihn zu behalten.", "The current edit will be cleared. Use “Save Project” first to keep it.")
                } else {
                    tr("Die aktuelle Arbeitsfläche wird geleert. Nutze vorher „Projekt sichern“, um sie zu behalten.", "The current canvas will be cleared. Use “Save Project” first to keep it.")
                };
                ui.label(egui::RichText::new(warning).font(theme::regular(12.0)).color(p.secondary));
                ui.add_space(6.0);
            }
            ui.label(egui::RichText::new(tr("Gib ihm einen Namen: Seine Aufnahmen kommen in einen Ordner mit diesem Namen.", "Name it: its recordings go into a folder of this name.")).font(theme::regular(12.0)).color(p.secondary));
            ui.add_space(8.0);
            let id = egui::Id::new("new-project-name");
            let field = ui.add(egui::TextEdit::singleline(&mut dialog.name).id(id).desired_width(f32::INFINITY));
            if !dialog.focused {
                dialog.focused = true;
                field.request_focus();
                // The suggested name is selected: typing replaces it
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(dialog.name.chars().count()));
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), id);
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                choice = Some(true);
            }
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(egui::RichText::new(tr("Erstellen", "Create")).color(Color32::WHITE)).fill(p.accent)).clicked() {
                    choice = Some(true);
                }
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    choice = Some(false);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(false);
        }
        if let Some(create) = choice {
            let dialog = self.new_project.take().unwrap();
            if create {
                self.new_project(&dialog.name, dialog.template);
            } else if self.script.is_some() {
                println!("newproject: cancelled");
            }
        }
    }

    fn autosave(&mut self) {
        if self.save_due.is_some_and(|t| Instant::now() >= t) {
            self.save_due = None;
            if self.launch.demo {
                return;
            }
            self.project.canvas_offset = [self.canvas.offset.x as f64, self.canvas.offset.y as f64];
            self.project.canvas_zoom = self.canvas.zoom as f64;
            let path = autosave_path();
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let tmp = path.with_extension("tmp");
            let written = std::fs::write(&tmp, self.project.to_json()).and_then(|_| std::fs::rename(&tmp, &path));
            // Nothing else tells that the work is not being kept (a full disk): say it, once
            match (&written, self.autosave_failed) {
                (Err(e), false) => self.toast(format!("{}: {e}", tr("Das Projekt lässt sich gerade nicht sichern", "The project cannot be saved right now"))),
                (Ok(()), true) => self.toast(tr("Das Projekt wird wieder gesichert.", "The project is being saved again.")),
                _ => {}
            }
            self.autosave_failed = written.is_err();
        }
    }

    // ---------- Transport ----------

    pub fn record(&mut self) {
        if self.engine.is_recording() {
            return;
        }
        // The last take's files are still being closed: its results would be lost to the new
        // take's (and a take being discarded would take the new one's files with it).
        if self.finishing.is_some() {
            self.toast(tr("Die letzte Aufnahme wird noch gesichert – einen Moment.", "The last recording is still being saved – one moment."));
            return;
        }
        // Files need a folder the user chose; the first recording asks for it, and starts once
        // the dialog is answered (see `dialogs`).
        let needs_folder = self.project.nodes.iter().any(|n| {
            n.kind == mc_model::NodeKind::FileRecorder
                && mc_engine::locations::needs_default_folder(&n.settings.file_recorder)
                && (!self.project.inputs(n.id, mc_model::Media::Video).is_empty() || !self.project.inputs(n.id, mc_model::Media::Audio).is_empty())
        });
        if needs_folder && self.recordings_folder_or_ask(crate::dialogs::Then::Record).is_none() {
            return;
        }
        match self.engine.start_recording(&self.project) {
            Ok(folder) => {
                if self.project.recording_folder_name.as_deref() != Some(&folder) {
                    self.project.recording_folder_name = Some(folder);
                    self.changed();
                }
                self.results = None;
                set_sleep_blocked(true);
                // A source switched off to save power and then forgotten stays empty in the take.
                let off = self.project.switched_off_in_recording();
                if !off.is_empty() {
                    self.toast(
                        tr("Ausgeschaltet und nicht in dieser Aufnahme: {}. Einschalten mit dem Ein/Aus-Knopf am Node.", "Switched off and not in this recording: {}. Turn on with the power button on the node.")
                            .replace("{}", &off.join(", ")),
                    );
                }
            }
            Err(e) => self.toast(format!("{e:#}")),
        }
    }

    pub fn stop(&mut self) {
        if !self.engine.is_recording() {
            return;
        }
        self.finishing = self.engine.stop_recording_async();
        set_sleep_blocked(false);
    }

    /// ✕ und ↺ (und ihre Kürzel): erst fragen – vielleicht war Stoppen gemeint.
    pub fn ask_to_discard_take(&mut self, restart: bool) {
        if self.engine.is_recording() {
            self.discard_question = Some(restart);
        }
    }

    /// Abbrechen (mit `restart`: gleich neu aufnehmen): die Dateien des Takes kommen in den
    /// Papierkorb, ein Hinweis sagt es, sobald sie geschlossen sind.
    pub fn discard_take(&mut self, restart: bool) {
        if !self.engine.is_recording() {
            return;
        }
        self.discarding = Some(restart);
        self.stop();
    }

    /// „Diesen Take verwerfen?“
    fn discard_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(restart) = self.discard_question else { return };
        if !self.engine.is_recording() {
            self.discard_question = None;
            return;
        }
        let mut choice = None;
        let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
        let modal = egui::Modal::new(egui::Id::new("discard-take")).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            let title = if restart { tr("Diesen Take verwerfen und neu aufnehmen?", "Throw this take away and record again?") } else { tr("Diesen Take verwerfen?", "Throw this take away?") };
            ui.label(egui::RichText::new(title).font(theme::semibold(14.0)));
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr("Die Dateien kommen in den Papierkorb – von dort kannst du sie noch zurückholen.", "Its files go to the Trash – you can still get them back from there.")).font(theme::regular(12.0)).color(p.secondary));
            ui.add_space(12.0);
            ui.vertical_centered_justified(|ui| {
                let label = if restart { tr("Verwerfen und neu aufnehmen", "Discard and Record Again") } else { tr("Take verwerfen", "Discard Take") };
                if ui.add(egui::Button::new(egui::RichText::new(label).color(Color32::WHITE)).fill(p.red)).clicked() {
                    choice = Some(1);
                }
                if ui.button(tr("Lieber stoppen und sichern", "Stop and Save Instead")).clicked() {
                    choice = Some(2);
                }
                if ui.button(tr("Weiter aufnehmen", "Keep Recording")).clicked() {
                    choice = Some(0);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(0);
        }
        if let Some(c) = choice {
            self.discard_question = None;
            match c {
                1 => self.discard_take(restart),
                2 => self.stop(),
                _ => {}
            }
        }
    }

    /// Abgeschlossene Aufnahme abholen (Dateien werden im Hintergrund fertig geschrieben).
    fn poll_finishing(&mut self) {
        let Some(rx) = &self.finishing else { return };
        if let Ok((results, errors)) = rx.try_recv() {
            self.finishing = None;
            if let Some(restart) = self.discarding.take() {
                // Verworfen: die Dateien in den Papierkorb, kein Hinweis zum Schneiden
                let files: Vec<PathBuf> = results.iter().map(|r| r.path.clone()).filter(|p| p.exists()).collect();
                if !files.is_empty() && !move_to_recycle_bin(&files) {
                    self.toast(tr("Die Dateien des Takes konnten nicht in den Papierkorb gelegt werden.", "The take's files couldn't be moved to the Trash."));
                } else if restart {
                    self.toast(tr("Take verworfen – nimmt neu auf. Die Dateien liegen im Papierkorb.", "Take discarded – recording again. Its files are in the Trash."));
                } else {
                    self.toast(tr("Take verworfen – die Dateien liegen im Papierkorb.", "Take discarded – its files are in the Trash."));
                }
                if restart {
                    self.record();
                }
                return;
            }
            for e in errors {
                self.toast(e);
            }
            let folder = results.first().and_then(|r| r.path.parent().map(|p| p.to_path_buf()));
            self.results = Some(ResultsBanner { results, folder });
        }
    }
}

/// Dateien in den Papierkorb (rückholbar), ohne Rückfrage. False, wenn es nicht ging.
pub fn move_to_recycle_bin(files: &[PathBuf]) -> bool {
    crate::desktop::move_to_trash(files)
}

/// Ruhezustand während der Aufnahme sperren (Mac: IOPMAssertion).
pub fn set_sleep_blocked(on: bool) {
    crate::desktop::set_sleep_blocked(crate::desktop::AwakeFor::Take, on);
}

/// Writes a project file so that a write that fails on the way (a full disk) leaves the file
/// that was there: into a file next to it first, which then takes its place. A file handed over
/// by the document portal (Flatpak) is the one file the app may write, so that one is written
/// directly – as is a file in a folder nothing can be created in.
fn write_project_file(path: &Path, json: &str) -> std::io::Result<()> {
    use std::io::Write;
    let name = match path.file_name() {
        Some(name) if !mc_engine::locations::from_document_portal(path) => name.to_string_lossy().to_string(),
        _ => return std::fs::write(path, json),
    };
    let part = path.with_file_name(format!(".{name}.part"));
    let Ok(mut file) = std::fs::File::create(&part) else { return std::fs::write(path, json) };
    let written = file.write_all(json.as_bytes()).and_then(|_| file.sync_all()).and_then(|_| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

fn format_time(t: f64) -> String {
    let tenths = (t * 10.0).floor() as u64;
    let s = tenths / 10;
    format!("{:02}:{:02}:{:02}.{}", s / 3600, (s / 60) % 60, s % 60, tenths % 10)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let frame_start = Instant::now();
        // Measuring (`MULTICORDER_TIMING=1`): how often does the interface draw, and what asks for it?
        if let Some((frames, since)) = self.timing.as_mut() {
            *frames += 1;
            let elapsed = since.elapsed().as_secs_f64();
            if elapsed >= 5.0 {
                let causes = ctx.repaint_causes().iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" | ");
                eprintln!("timing interface: {:.1} frames/s, asked for by: {causes}", *frames as f64 / elapsed);
                (*frames, *since) = (0, Instant::now());
            }
        }
        theme::apply_style(ctx);
        let p = Palette::get(ctx);
        if let Some(rs) = frame.wgpu_render_state() {
            self.textures.begin_frame(rs);
        }
        if self.live_height == 0.0 {
            self.live_height = (ctx.screen_rect().height() * 0.4).clamp(160.0, 330.0);
        }
        self.engine.check_recording();
        for n in std::mem::take(&mut self.project.notices).into_iter().chain(std::mem::take(&mut self.engine.notices)) {
            if self.script.is_some() {
                println!("notice: {n}");
            }
            self.toast(n);
        }
        self.script_tick(ctx);
        // Erst maximieren, wenn das Fenster sichtbar ist. A size given on the command line stays.
        if self.frames_drawn < 3 {
            self.frames_drawn += 1;
            if self.frames_drawn == 3 && self.launch.size.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
        self.follow_content_aspects();
        self.smart_cut_tick();
        if self.dirty {
            self.dirty = false;
            self.engine.apply(&self.project);
        }
        self.poll_finishing();
        self.poll_dialog();
        self.poll_snapshots();
        crate::export_view::poll(self);
        self.export_keys(ctx);
        self.handle_hotkeys(ctx);
        self.handle_tray(ctx);
        self.autosave();
        if std::mem::take(&mut self.sync_requested) {
            self.start_sync_check(frame);
            if !self.sync.as_ref().is_some_and(|s| s.is_running()) {
                println!("sync: NOT started");
            }
        }
        // A sync check has the whole window while it flashes
        if self.sync_overlay(ctx) {
            self.program_viewports(ctx, frame);
            if self.show_compact {
                self.compact(ctx, frame);
            }
            return;
        }
        self.title(ctx);
        self.menu(ctx);
        self.toolbar(ctx, &p);
        // Programmbild über das ganze Fenster: statt Bibliothek, Fläche, Inspektor und Live-Bereich
        let enlarged = self.mode == Mode::Record && self.program.enlarged;
        if enlarged {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(p.window)).show(ctx, |ui| crate::live::enlarged(self, ui, &p, frame));
        }
        if self.show_library && self.mode == Mode::Record && !enlarged {
            egui::SidePanel::left("library")
                .resizable(true)
                .default_width(230.0)
                .width_range(200.0..=320.0)
                .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(8, 8)))
                .show(ctx, |ui| crate::library::show(self, ui, &p));
        }
        if self.show_inspector && self.mode == Mode::Record && !enlarged {
            egui::SidePanel::right("inspector")
                .resizable(true)
                .default_width(290.0)
                .width_range(260.0..=420.0)
                .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(10, 10)))
                .show(ctx, |ui| crate::inspector::show(self, ui, &p, frame));
        }
        match self.mode {
            Mode::Record if enlarged => {}
            Mode::Record => {
                if self.show_live {
                    egui::TopBottomPanel::bottom("live")
                        .resizable(true)
                        .default_height(self.live_height)
                        .height_range(160.0..=640.0)
                        .frame(egui::Frame::new().fill(p.window))
                        .show(ctx, |ui| crate::live::show(self, ui, &p, frame));
                }
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(p.canvas))
                    .show(ctx, |ui| crate::canvas::show(self, ui, &p, frame));
            }
            Mode::Edit => crate::editor::show(self, ctx, frame, &p),
            Mode::Export => crate::export_view::show(self, ctx, frame, &p),
        }
        if self.mode == Mode::Edit && self.editor.export.sheet_open {
            crate::export_view::sheet(self, ctx, &p);
        }
        if self.mode == Mode::Edit && self.editor.smart_cut_open {
            crate::smart_cut::sheet(self, ctx, &p);
        }
        if self.mode == Mode::Edit && self.editor.normalize.open {
            crate::editor::normalize::sheet(self, ctx, &p);
        }
        self.new_project_dialog(ctx, &p);
        self.program_viewports(ctx, frame);
        self.discard_dialog(ctx, &p);
        self.open_question_dialog(ctx, &p);
        self.sync_dialog(ctx, frame, &p);
        self.dialog_waiting(ctx, &p);
        self.toasts_ui(ctx, &p);
        if self.show_compact {
            self.compact(ctx, frame);
        }
        self.shortcuts_window(ctx);
        self.next_frame(ctx, frame_start);
    }

    /// A script's clicks, keys and dropped files reach the interface the way a hand's do.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(injected) = self.injected.pop_front() {
            raw_input.events.extend(injected.events);
            if let Some(modifiers) = injected.modifiers {
                raw_input.modifiers = modifiers;
            }
            raw_input.dropped_files.extend(injected.dropped.into_iter().map(|path| egui::DroppedFile { path: Some(path), ..Default::default() }));
        }
    }

    fn on_exit(&mut self) {
        // Beim Beenden die Dateien sauber abschließen (blockierend).
        if self.engine.is_recording() {
            let _ = self.engine.stop_recording();
            set_sleep_blocked(false);
        }
        if let Some(rx) = self.finishing.take() {
            let _ = rx.recv();
        }
        crate::export_view::stop_for_exit(self);
        self.save_due = Some(Instant::now());
        self.autosave();
    }
}

impl App {
    /// Running previews and levels: draw 30 times a second, no more. The interface shares the
    /// graphics card with the outputs; drawn at the screen's 60 Hz it takes time from them that
    /// three recordings at once do not have (flashes came late or went missing in all the files).
    /// egui takes the time it expects a frame to last off the wait it is asked for – asked for
    /// 33 ms on a 60 Hz screen it draws again after 16. So: what is left of this thirtieth of a
    /// second, plus that frame time.
    fn next_frame(&self, ctx: &egui::Context, frame_start: Instant) {
        let rest = (1.0 / 30.0 - frame_start.elapsed().as_secs_f32()).max(0.001);
        ctx.request_repaint_after(Duration::from_secs_f32(rest + ctx.input(|i| i.predicted_dt)));
    }

    fn title(&mut self, ctx: &egui::Context) {
        let name = if self.project.name.trim().is_empty() { tr("Unbenanntes Projekt", "Untitled Project") } else { &self.project.name };
        // Only when it changes: every command to the window makes egui draw again at once – sent
        // with each frame, the interface ran at the screen's refresh rate instead of 30 a second.
        let title = format!("{name} – Multicorder");
        if title != self.shown_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shown_title = title;
        }
    }

    fn menu(&mut self, ctx: &egui::Context) {
        let fill = Palette::get(ctx).window;
        egui::TopBottomPanel::top("menu").frame(egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(6, 2))).show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button(tr("Datei", "File"), |ui| {
                    // (not while recording: the take belongs to the open project)
                    let idle = !self.take_in_progress();
                    if ui.add_enabled(idle, egui::Button::new(tr("Neues Projekt …", "New Project …"))).clicked() {
                        self.ask_new_project(None);
                        ui.close_menu();
                    }
                    ui.add_enabled_ui(idle, |ui| {
                        ui.menu_button(tr("Neu aus Vorlage", "New from Template"), |ui| {
                            for t in mc_model::templates::Template::ALL {
                                if ui.button(t.title()).clicked() {
                                    self.ask_new_project(Some(t));
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                    ui.separator();
                    if ui.add_enabled(idle, egui::Button::new(tr("Öffnen …", "Open …"))).clicked() {
                        ui.close_menu();
                        self.open_dialog();
                    }
                    if ui.button(format!("{}   {}", tr("Projekt sichern", "Save Project"), mc_model::i18n::keys("Strg+S"))).clicked() {
                        ui.close_menu();
                        self.save_project();
                    }
                    if ui.button(format!("{}   {}", tr("Sichern unter …", "Save As …"), mc_model::i18n::keys("Strg+Umschalt+S"))).clicked() {
                        ui.close_menu();
                        self.save_dialog();
                    }
                    ui.separator();
                    if ui.button(format!("{}   {}", tr("Schnitt rendern …", "Render Edit …"), mc_model::i18n::keys("Strg+E"))).clicked() {
                        ui.close_menu();
                        self.open_export();
                    }
                    ui.separator();
                    // Mac: Settings › General › Recordings
                    let hint = match mc_engine::locations::default_folder() {
                        Some(folder) => format!(
                            "{}\n{}",
                            mc_engine::locations::display_path(&folder),
                            tr(
                                "Jedes Projekt bekommt darin einen eigenen Ordner. Ausgaben können in einen anderen aufnehmen – wähle ihn in ihrem Inspektor.",
                                "Each project gets a folder of its own inside. Outputs can record into another folder – choose it in their inspector."
                            )
                        ),
                        None => tr("Noch nicht gewählt – die erste Aufnahme fragt danach.", "Not chosen yet – the first recording asks for it.").to_string(),
                    };
                    if ui.button(tr("Aufnahmeordner wählen …", "Choose Recordings Folder …")).on_hover_text(hint).clicked() {
                        ui.close_menu();
                        self.ask_recordings_folder(crate::dialogs::Then::Nothing);
                    }
                    if ui.button(tr("Aufnahmen im Dateimanager zeigen", "Show Recordings in File Manager")).clicked() {
                        ui.close_menu();
                        // (not chosen yet: asked for, and shown once it is)
                        if let Some(folder) = self.recordings_folder_or_ask(crate::dialogs::Then::Show) {
                            mc_engine::platform::open(folder);
                        }
                    }
                });
                ui.menu_button(tr("Bearbeiten", "Edit"), |ui| {
                    let undo = self.editor.undo_name().map(|n| format!("{} {n}", tr("Rückgängig:", "Undo"))).unwrap_or_else(|| tr("Rückgängig", "Undo").into());
                    if ui.add_enabled(self.editor.can_undo(), egui::Button::new(format!("{undo}   {}", mc_model::i18n::keys("Strg+Z")))).clicked() {
                        ui.close_menu();
                        self.undo();
                    }
                    let redo = self.editor.redo_name().map(|n| format!("{} {n}", tr("Wiederholen:", "Redo"))).unwrap_or_else(|| tr("Wiederholen", "Redo").into());
                    if ui.add_enabled(self.editor.can_redo(), egui::Button::new(format!("{redo}   {}", mc_model::i18n::keys("Strg+Y")))).clicked() {
                        ui.close_menu();
                        self.redo();
                    }
                    ui.separator();
                    let edit = self.mode == Mode::Edit;
                    let has = !self.editor.selected_clips.is_empty();
                    if ui.add_enabled(edit && has, egui::Button::new(format!("{}   {}", tr("Ausschneiden", "Cut"), mc_model::i18n::keys("Strg+X")))).clicked() {
                        ui.close_menu();
                        self.cut_selection();
                    }
                    if ui.add_enabled(edit && (has || self.editor.selected_scene.is_some()), egui::Button::new(format!("{}   {}", tr("Kopieren", "Copy"), mc_model::i18n::keys("Strg+C")))).clicked() {
                        ui.close_menu();
                        self.copy_selection();
                    }
                    if ui.add_enabled(edit, egui::Button::new(format!("{}   {}", tr("Einsetzen", "Paste"), mc_model::i18n::keys("Strg+V")))).clicked() {
                        ui.close_menu();
                        self.paste();
                    }
                    if ui.add_enabled(edit && has, egui::Button::new(format!("{}   {}", tr("Duplizieren", "Duplicate"), mc_model::i18n::keys("Strg+D")))).clicked() {
                        ui.close_menu();
                        self.duplicate();
                    }
                    ui.separator();
                    if ui.add_enabled(edit, egui::Button::new(format!("{}   {}", tr("Am Abspielkopf teilen", "Split at Playhead"), mc_model::i18n::keys("Strg+B")))).clicked() {
                        ui.close_menu();
                        self.split_at_playhead();
                    }
                    if ui.add_enabled(edit, egui::Button::new(format!("{}   {}", tr("Übergang hinzufügen", "Add Transition"), mc_model::i18n::keys("Strg+T")))).clicked() {
                        ui.close_menu();
                        self.add_transition(mc_model::edit::TransitionKind::Dissolve, None);
                    }
                    if ui.add_enabled(edit && has, egui::Button::new(format!("{}   {}", if self.link_would_link() { tr("Verknüpfen", "Link") } else { tr("Verknüpfung lösen", "Unlink") }, mc_model::i18n::keys("Strg+L")))).clicked() {
                        ui.close_menu();
                        self.toggle_link();
                    }
                    if ui.add_enabled(edit && !self.clips_to_normalize().is_empty(), egui::Button::new(tr("Audio normalisieren …", "Normalize Audio …"))).clicked() {
                        ui.close_menu();
                        self.open_normalize();
                    }
                });
                ui.menu_button(tr("Ansicht", "View"), |ui| {
                    ui.checkbox(&mut self.show_library, tr("Bibliothek", "Library"));
                    ui.checkbox(&mut self.show_live, tr("Live-Bereich", "Live Panel"));
                    ui.checkbox(&mut self.show_inspector, tr("Inspektor", "Inspector"));
                    ui.separator();
                    let has_output = self.live.output.is_some();
                    let label = if self.program.enlarged { tr("Programmbild im Live-Bereich", "Program Picture in Live Panel") } else { tr("Programmbild im ganzen Fenster", "Program Picture in Whole Window") };
                    if ui.add_enabled(self.mode == Mode::Record && has_output, egui::Button::new(format!("{label}   {}", mc_model::i18n::keys("Strg+Alt+P")))).clicked() {
                        ui.close_menu();
                        self.program.enlarged = !self.program.enlarged;
                    }
                    if ui.add_enabled(has_output, egui::Button::new(tr("Programmbild in schwebendem Fenster", "Program Picture in Floating Window"))).clicked() {
                        ui.close_menu();
                        self.show_program_window();
                    }
                    let screens = crate::program::screens();
                    if screens.len() > 1 {
                        ui.add_enabled_ui(has_output, |ui| {
                            ui.menu_button(tr("Programmbild im Vollbild", "Program Picture Full Screen"), |ui| {
                                for (name, rect) in screens {
                                    if ui.button(name).clicked() {
                                        ui.close_menu();
                                        self.show_program_fullscreen(Some(rect), ui.ctx());
                                    }
                                }
                            });
                        });
                    } else if ui.add_enabled(has_output, egui::Button::new(tr("Programmbild im Vollbild", "Program Picture Full Screen"))).clicked() {
                        ui.close_menu();
                        self.show_program_fullscreen(None, ui.ctx());
                    }
                    ui.separator();
                    if ui.button(tr("Nodes neu anordnen", "Rearrange Nodes")).clicked() {
                        ui.close_menu();
                        self.canvas.rearrange_requested = true;
                    }
                });
                ui.menu_button(tr("Hilfe", "Help"), |ui| {
                    if ui.button(tr("Multicorder-Hilfe", "Multicorder Help")).clicked() {
                        ui.close_menu();
                        let url = if mc_model::i18n::lang() == mc_model::i18n::Lang::De { "https://multicorder.net/de/hilfe.html" } else { "https://multicorder.net/help.html" };
                        mc_engine::platform::open(url);
                    }
                    if ui.button(tr("Tastenkürzel", "Keyboard Shortcuts")).clicked() {
                        ui.close_menu();
                        self.open_shortcuts();
                    }
                });
                ui.menu_button(tr("Aufnahme", "Recording"), |ui| {
                    let recording = self.engine.is_recording();
                    if ui.button(if recording { tr("Stopp", "Stop") } else { tr("Aufnehmen", "Record") }).clicked() {
                        ui.close_menu();
                        if recording {
                            self.stop();
                        } else {
                            self.record();
                        }
                    }
                    if ui.add_enabled(recording, egui::Button::new(tr("Pause", "Pause"))).clicked() {
                        ui.close_menu();
                        self.engine.toggle_pause();
                    }
                    ui.separator();
                    if ui.add_enabled(recording, egui::Button::new(format!("{}   {}", tr("Take neu starten …", "Restart Take …"), mc_model::i18n::keys("Strg+Alt+R")))).clicked() {
                        ui.close_menu();
                        self.ask_to_discard_take(true);
                    }
                    if ui.add_enabled(recording, egui::Button::new(format!("{}   {}", tr("Take verwerfen …", "Discard Take …"), mc_model::i18n::keys("Strg+Alt+.")))).clicked() {
                        ui.close_menu();
                        self.ask_to_discard_take(false);
                    }
                    ui.separator();
                    // The program picture of the live panel's output as a PNG next to the recordings
                    let output = self.snapshot_output();
                    if ui.add_enabled(self.can_take_snapshot(output), egui::Button::new(format!("{}   {}", tr("Snapshot machen", "Take Snapshot"), mc_model::i18n::keys("Strg+Alt+S")))).clicked() {
                        ui.close_menu();
                        self.take_snapshot(output);
                    }
                    ui.separator();
                    if ui.add_enabled(!recording && self.mode == Mode::Record, egui::Button::new(tr("Sync prüfen …", "Check Sync …"))).clicked() {
                        ui.close_menu();
                        let from = match self.selection {
                            Selection::Node(id) => Some(id),
                            _ => None,
                        };
                        self.check_sync(from);
                    }
                });
                ui.menu_button(tr("Fenster", "Window"), |ui| {
                    if ui.button(format!("{}   {}", tr("Mini-Steuerung", "Mini Control"), mc_model::i18n::keys("Strg+Umschalt+M"))).clicked() {
                        ui.close_menu();
                        self.show_compact = !self.show_compact;
                    }
                });
            });
        });
    }

    /// A ready-made setup on the empty canvas of the open project (its name and its edit stay).
    pub fn build_template(&mut self, t: mc_model::templates::Template) {
        let (built, notice) = mc_model::templates::build(t, &self.template_devices(), &self.project.name);
        self.project.nodes = built.nodes;
        self.project.connections = built.connections;
        self.selection = Selection::None;
        self.live = LiveState::default();
        if let Some(n) = notice {
            self.toast(n);
        }
        self.canvas.fit_requested = true;
        self.changed();
    }

    /// Where the picture a node arranges can be seen: an output or compositing publishes it under
    /// its own id; for a guest it is what goes back to them (under the guest's own id is the
    /// picture that comes from them).
    pub fn program_hub(&self, id: Uuid) -> Uuid {
        if self.project.kind(id) == Some(mc_model::NodeKind::Guest) {
            mc_engine::guest::return_id(id)
        } else {
            id
        }
    }

    /// "Bring into the Picture": a compositing next to the guest, fed by what the guest sees and
    /// hears plus the guest (see `Project::bring_into_picture`). A guest who is in a picture
    /// already is shown there instead.
    pub fn bring_into_picture(&mut self, guest: Uuid) -> Option<Uuid> {
        use mc_model::NodeKind;
        let node = self.project.node(guest).filter(|n| n.kind == NodeKind::Guest)?;
        let (name, position) = (node.name.clone(), node.position);
        self.show_live = true;
        self.live.layer = None;
        if let Some(existing) = self.project.program_showing(guest) {
            let (id, there) = (existing.id, existing.name.clone());
            self.live.output = Some(id);
            self.toast(tr("{guest} ist schon in {there}.", "{guest} is already in {there}.").replace("{guest}", &name).replace("{there}", &there));
            return Some(id);
        }
        let near = [position[0] + mc_model::canvas::NODE_WIDTH + 100.0, position[1]];
        let spot = mc_model::canvas::free_spot(&self.project, near, NodeKind::Compositing);
        let id = self.project.bring_into_picture(guest, spot)?;
        self.selection = Selection::Node(id);
        self.canvas.reveal = Some(id);
        self.live.output = Some(id);
        self.changed();
        self.toast(
            tr(
                "{} ist im Bild – ordne es unten an. Rechtsklick auf den Node, um es aufzunehmen oder zu streamen.",
                "{} is in the picture – arrange it below. Right-click the node to record or stream it.",
            )
            .replace("{}", &name),
        );
        Some(id)
    }

    /// "Send To": a new recording, stream or virtual camera next to a compositing, taking its
    /// picture and sound.
    pub fn send_program(&mut self, from: Uuid, kind: mc_model::NodeKind) -> Option<Uuid> {
        use mc_model::Media;
        let position = self.project.node(from).filter(|n| n.kind.has_program())?.position;
        let near = [position[0] + mc_model::canvas::NODE_WIDTH + 100.0, position[1]];
        let spot = mc_model::canvas::free_spot(&self.project, near, kind);
        let id = self.project.add_node(kind, None, spot);
        let _ = self.project.connect(from, id, Media::Video);
        let _ = self.project.connect(from, id, Media::Audio);
        // The arrangement stays in view: the new output just takes the whole picture.
        self.live.output = Some(from);
        self.live.layer = None;
        self.canvas.reveal = Some(id);
        self.changed();
        Some(id)
    }

    pub(crate) fn open_dialog(&mut self) {
        use crate::dialogs::{Purpose, Request};
        self.ask(Purpose::OpenProject, Request::file().title(tr("Projekt öffnen", "Open a Project")).filter("Multicorder", &["multicorder"]));
    }

    /// Open a project file (the answer of "Open …").
    pub(crate) fn open_project(&mut self, path: PathBuf) {
        // A take belongs to the open project (`take_in_progress`), and the dialog may be answered
        // after one began: its files would end here and its "Cut Now" turn up in the other project.
        if self.take_in_progress() {
            if self.script.is_some() {
                println!("opened: NOT, a take is in progress");
            }
            self.toast(tr("Während einer Aufnahme lässt sich kein anderes Projekt öffnen.", "Another project cannot be opened during a recording."));
            return;
        }
        // The open project is replaced, and with it the working copy – the only place work is
        // kept that no project file has. So that is asked about first.
        if self.has_unsaved_work() {
            if self.script.is_some() {
                println!("open: asking what to do with the open project's unsaved work");
            }
            self.open_question = Some(path);
            return;
        }
        self.open_project_now(path);
    }

    /// Replaces the open project by the one in this file, without asking.
    fn open_project_now(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| Project::from_json(&s).map_err(|e| e.to_string())) {
            Ok(mut p) => {
                p.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                self.replace_project(p);
                if self.script.is_some() {
                    println!("opened: {}", path.display());
                }
                self.set_file_path(Some(path));
            }
            Err(e) => {
                if self.script.is_some() {
                    println!("opened: NOT, {e}");
                }
                self.toast(format!("{}: {e}", tr("Öffnen fehlgeschlagen", "Could not open")))
            }
        }
    }

    /// Does the open project hold work that no project file has? A project that was never saved:
    /// anything on its canvas or in its edit. One with a file: any difference to what the file
    /// holds (where the canvas is scrolled to and the project's name aside).
    fn has_unsaved_work(&self) -> bool {
        // Both through the same reading and writing, so that only content can differ
        let content = |json: &str| {
            Project::from_json(json).ok().map(|mut project| {
                project.name.clear();
                project.canvas_offset = [0.0, 0.0];
                project.canvas_zoom = 1.0;
                project.to_json()
            })
        };
        match &self.file_path {
            None => !self.project.nodes.is_empty() || !self.project.edit.clips.is_empty() || !self.project.edit.media.is_empty(),
            Some(path) => {
                let saved = std::fs::read_to_string(path).ok().and_then(|json| content(&json));
                saved.is_none() || saved != content(&self.project.to_json())
            }
        }
    }

    /// "Open …" with unsaved work in the open project: save it first, let it go, or stay.
    fn open_question_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        // (a take begun meanwhile by a global shortcut belongs to the open project)
        if self.take_in_progress() {
            self.open_question = None;
        }
        let Some(path) = self.open_question.clone() else { return };
        let other = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let name = if self.project.name.trim().is_empty() { mc_model::project::untitled_name() } else { self.project.name.clone() };
        let has_file = self.file_path.is_some();
        let de = mc_model::i18n::lang() == mc_model::i18n::Lang::De;
        let mut choice: Option<u8> = None;
        let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
        let modal = egui::Modal::new(egui::Id::new("unsaved-project")).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(egui::RichText::new(if de { format!("Änderungen an „{name}“ sichern?") } else { format!("Save the changes to “{name}”?") }).font(theme::semibold(14.0)));
            ui.add_space(6.0);
            let text = if de {
                format!("„{other}“ ersetzt das offene Projekt. Was in keiner Projektdatei gesichert ist, geht dabei verloren – die Aufnahmen selbst bleiben, wo sie sind.")
            } else {
                format!("Opening “{other}” replaces the open project. What is not saved in a project file is lost with it – the recordings themselves stay where they are.")
            };
            ui.label(egui::RichText::new(text).font(theme::regular(12.0)).color(p.secondary));
            ui.add_space(12.0);
            ui.vertical_centered_justified(|ui| {
                let save = if has_file { tr("Sichern", "Save") } else { tr("Sichern unter …", "Save As …") };
                if ui.add(egui::Button::new(egui::RichText::new(save).color(Color32::WHITE)).fill(p.accent)).clicked() {
                    choice = Some(1);
                }
                if ui.button(tr("Nicht sichern", "Don't Save")).clicked() {
                    choice = Some(2);
                }
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    choice = Some(0);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(0);
        }
        let Some(choice) = choice else { return };
        self.open_question = None;
        match choice {
            1 if has_file => {
                // (a project that could not be saved stays open: the toast says why)
                if self.save_project() {
                    self.open_project_now(path);
                } else if self.script.is_some() {
                    println!("open: NOT, the open project could not be saved");
                }
            }
            1 => {
                // No file yet: "Save As …" asks for one; the other project opens when that is done
                self.open_after_save = Some(path);
                self.save_dialog();
            }
            2 => self.open_project_now(path),
            _ => {
                if self.script.is_some() {
                    println!("open: cancelled, the open project stays");
                }
            }
        }
    }

    pub(crate) fn save_dialog(&mut self) {
        let name = if self.project.name.trim().is_empty() { tr("Unbenanntes Projekt", "Untitled Project").to_string() } else { self.project.name.clone() };
        self.ask_where_to_save(&name);
    }

    fn ask_where_to_save(&mut self, name: &str) {
        use crate::dialogs::{Purpose, Request};
        self.ask(Purpose::SaveProject, Request::save(format!("{name}.multicorder")).title(tr("Projekt sichern", "Save the Project")).filter("Multicorder", &["multicorder"]));
    }

    /// Save the project into a file of this name (the answer of "Save As …"); the project takes
    /// the file's name.
    pub(crate) fn save_project_as(&mut self, chosen: PathBuf) {
        let path = project_file_named(&chosen);
        // A sandboxed app (Flatpak) is handed the one file that was named in the dialog. A file
        // next to it, with the ending added, cannot be kept: the portal takes it for a temporary
        // file, and it is gone with the portal – or cannot be written at all. So the dialog
        // comes once more, this time suggesting the name with its ending.
        // Outside the sandbox the ending could simply be added – unless a project of that name
        // is there already: the dialog only asked about the name as typed, so it comes once more
        // there too, and asks about the file it would replace.
        if path != chosen && (mc_engine::locations::from_document_portal(&chosen) || path.exists()) {
            let typed = chosen.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if self.script.is_some() {
                println!("saved: NOT yet, asking again for “{typed}.multicorder”");
            }
            self.toast(tr("Der Name braucht die Endung „.multicorder“ – sie steht jetzt dabei.", "The name needs the ending “.multicorder” – it has been added."));
            self.ask_where_to_save(&typed);
            return;
        }
        // (the name is part of what is written; a project that could not be saved keeps its own)
        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let before = std::mem::replace(&mut self.project.name, name);
        self.project.canvas_offset = [self.canvas.offset.x as f64, self.canvas.offset.y as f64];
        self.project.canvas_zoom = self.canvas.zoom as f64;
        match write_project_file(&path, &self.project.to_json()) {
            Ok(()) => {
                if self.script.is_some() {
                    println!("saved: {}", path.display());
                }
                self.toast(format!("{} „{}“", tr("Gesichert:", "Saved:"), path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                self.set_file_path(Some(path));
            }
            Err(e) => {
                if self.script.is_some() {
                    println!("saved: NOT, {e}");
                }
                self.project.name = before;
                self.toast(format!("{}: {e}", tr("Sichern fehlgeschlagen", "Could not save")));
                // (not saved: the project that was to be opened afterwards is not opened)
                self.open_after_save = None;
            }
        }
        self.changed();
        // "Open …" had asked to save this project first: now the other one is opened
        if let Some(next) = self.open_after_save.take() {
            self.open_project_now(next);
        }
    }

    /// Strg+S: in die Projektdatei, aus der das Projekt kam (oder zuletzt gesichert wurde); ein nie
    /// gesichertes fragt wie „Sichern unter …“.
    /// (True: written into its file. False: it could not be, or a file is being asked for first.)
    pub fn save_project(&mut self) -> bool {
        let Some(path) = self.file_path.clone() else {
            self.save_dialog();
            return false;
        };
        self.project.canvas_offset = [self.canvas.offset.x as f64, self.canvas.offset.y as f64];
        self.project.canvas_zoom = self.canvas.zoom as f64;
        match write_project_file(&path, &self.project.to_json()) {
            Ok(()) => {
                if self.script.is_some() {
                    println!("saved: {}", path.display());
                }
                self.toast(format!("{} „{}“", tr("Gesichert:", "Saved:"), path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                true
            }
            Err(e) => {
                if self.script.is_some() {
                    println!("saved: NOT, {e}");
                }
                self.toast(format!("{}: {e}", tr("Sichern fehlgeschlagen", "Could not save")));
                false
            }
        }
    }

    /// Die Projektdatei merken – auch über einen Neustart (neben der Arbeitskopie).
    pub fn set_file_path(&mut self, path: Option<PathBuf>) {
        if self.launch.demo {
            self.file_path = path;
            return;
        }
        let store = file_path_store();
        match &path {
            Some(p) => {
                let _ = std::fs::write(&store, p.to_string_lossy().as_bytes());
            }
            None => {
                let _ = std::fs::remove_file(&store);
            }
        }
        self.file_path = path;
    }

    fn toolbar(&mut self, ctx: &egui::Context, p: &Palette) {
        egui::TopBottomPanel::top("toolbar")
            .exact_height(48.0)
            .frame(egui::Frame::new().fill(p.window).inner_margin(egui::Margin::symmetric(12, 0)))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                // links: Bibliothek ein/aus
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(Rect::from_min_size(rect.min, Vec2::new(200.0, rect.height()))), |ui| {
                    ui.horizontal_centered(|ui| {
                        if self.mode == Mode::Record && tool_button(ui, ph::SIDEBAR_SIMPLE, self.show_library, p).clicked() {
                            self.show_library = !self.show_library;
                        }
                        if self.mode == Mode::Edit && tool_button(ui, ph::SIDEBAR_SIMPLE, self.editor.show_library, p).clicked() {
                            self.editor.show_library = !self.editor.show_library;
                        }
                    });
                });
                // Mitte: Modus + Transport. A block that begins 320 points left of the middle, so the
                // switch stays where it is in every mode. Only when what shows does not fit between
                // there and the buttons on the right – recording while in the edit, a narrow window,
                // German – the block begins further left, as far as it takes (its width is known
                // from the frame before).
                let width_id = egui::Id::new("toolbar-middle-width");
                let needed: f32 = ui.ctx().data(|d| d.get_temp(width_id)).unwrap_or(0.0);
                let buttons_on_the_right = match self.mode {
                    Mode::Record => 130.0,
                    Mode::Edit => 54.0,
                    Mode::Export => 12.0,
                };
                let (free_left, free_right) = (rect.left() + 48.0, rect.right() - buttons_on_the_right);
                let start = (rect.center().x - 320.0).min(free_right - needed).max(free_left);
                let center = Rect::from_min_max(Pos2::new(start, rect.top()), Pos2::new((start + 640.0).max(free_right), rect.bottom()));
                let middle = ui.allocate_new_ui(egui::UiBuilder::new().max_rect(center), |ui| {
                    ui.horizontal_centered(|ui| {
                        // On the left the switch Record | Edit | Export: it stays where it is
                        // whatever shows next to it
                        let mut mode = self.mode;
                        let items = [
                            (Mode::Record, format!("{} {}", ph::RECORD, tr("Aufnehmen", "Record"))),
                            (Mode::Edit, format!("{} {}", ph::SCISSORS, tr("Schneiden", "Edit"))),
                            (Mode::Export, format!("{} {}", ph::EXPORT, tr("Exportieren", "Export"))),
                        ];
                        if widgets::segmented(ui, &mut mode, &items, p) {
                            self.mode = mode;
                        }
                        ui.add_space(16.0);
                        // Only Record needs the record buttons – elsewhere they show while a recording runs
                        if self.mode == Mode::Record || self.engine.is_recording() {
                            self.transport(ui, p);
                            ui.add_space(16.0);
                        }
                        if self.mode == Mode::Edit {
                            self.export_edit_button(ui, p);
                            ui.add_space(6.0);
                            // Daneben, umrandet: ein Vorschnitt aus den Protokollen der Takes
                            let text = egui::RichText::new(tr("Smart-Schnitt …", "Smart Cut …")).font(theme::semibold(13.0)).color(p.accent);
                            let button = egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.5_f32, p.accent)).corner_radius(13.0).min_size(Vec2::new(0.0, 26.0));
                            let hint = tr("Ein Vorschnitt nach dem, was während der Aufnahme passiert ist: welches Fenster benutzt wurde und wer gesprochen hat", "A rough cut along what happened while recording: the window in use and who spoke");
                            if ui.add_enabled(!self.project.edit.is_empty(), button).on_hover_text(hint).clicked() {
                                self.editor.smart_cut_open = true;
                            }
                        }
                        // how far the row reaches (not the room it was given)
                        ui.min_rect().width()
                    })
                    .inner
                });
                if (middle.inner - needed).abs() > 0.5 {
                    ui.ctx().data_mut(|d| d.insert_temp(width_id, middle.inner));
                    ui.ctx().request_repaint();
                }
                // rechts: Live-Bereich, Inspektor
                let right = Rect::from_min_max(Pos2::new(rect.right() - 160.0, rect.top()), rect.max);
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(right), |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.mode == Mode::Edit && tool_button(ui, ph::SIDEBAR_SIMPLE, self.editor.show_inspector, p).clicked() {
                            self.editor.show_inspector = !self.editor.show_inspector;
                        }
                        if self.mode == Mode::Record {
                            if tool_button(ui, ph::SIDEBAR_SIMPLE, self.show_inspector, p).clicked() {
                                self.show_inspector = !self.show_inspector;
                            }
                            if tool_button(ui, ph::RECTANGLE, self.show_live, p).clicked() {
                                self.show_live = !self.show_live;
                            }
                            if tool_button(ui, ph::PICTURE_IN_PICTURE, self.show_compact, p).on_hover_text(tr("Mini-Steuerung", "Mini Control")).clicked() {
                                self.show_compact = !self.show_compact;
                            }
                        }
                    });
                });
            });
    }

    /// Edit: render the edit right where the record buttons are in Record; shows the progress.
    fn export_edit_button(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let label = match &self.editor.export.status {
            crate::export_view::ExportStatus::Exporting(progress, _) => format!("{} … {} %", tr("Rendern", "Rendering"), (progress.fraction() * 100.0) as i32),
            _ => tr("Schnitt rendern …", "Render Edit …").to_string(),
        };
        let enabled = !self.project.edit.is_empty();
        let text = egui::RichText::new(label).font(theme::semibold(13.0)).color(Color32::WHITE);
        let button = egui::Button::new(text).fill(p.accent).corner_radius(13.0).min_size(Vec2::new(0.0, 26.0));
        if ui.add_enabled(enabled, button).on_hover_text(tr("Den Schnitt als Video- oder Audiodatei rendern (Strg+E)", "Render the edit as a video or audio file (Ctrl+E)")).clicked() {
            self.editor.export.sheet_open = true;
        }
    }

    /// Strg+E: im Schnitt das Export-Fenster, sonst der Export-Bereich; Strg+Umschalt+E: zum Schnitt.
    fn export_keys(&mut self, ctx: &egui::Context) {
        // Strg+S sichern, Strg+Umschalt+S sichern unter, Strg+Alt+S: a snapshot of the program picture
        let (s, shift_s, alt_s) = ctx.input(|i| (i.modifiers.ctrl && i.key_pressed(egui::Key::S), i.modifiers.shift, i.modifiers.alt));
        if s && alt_s {
            if !shift_s {
                self.take_snapshot(None);
            }
        } else if s {
            if shift_s {
                self.save_dialog();
            } else {
                self.save_project();
            }
        }
        // Strg+Alt+R Take neu starten, Strg+Alt+. Take verwerfen (fragt erst)
        let (restart, discard) = ctx.input(|i| (i.modifiers.ctrl && i.modifiers.alt && i.key_pressed(egui::Key::R), i.modifiers.ctrl && i.modifiers.alt && i.key_pressed(egui::Key::Period)));
        if restart {
            self.ask_to_discard_take(true);
        }
        if discard {
            self.ask_to_discard_take(false);
        }
        let (e, shift) = ctx.input(|i| (i.modifiers.ctrl && i.key_pressed(egui::Key::E), i.modifiers.shift));
        if !e {
            return;
        }
        if shift {
            self.mode = Mode::Edit;
        } else {
            self.open_export();
        }
    }

    pub fn open_export(&mut self) {
        if self.mode == Mode::Edit {
            self.editor.export.sheet_open = !self.project.edit.is_empty();
        } else {
            self.mode = Mode::Export;
        }
    }

    pub(crate) fn transport(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let recording = self.engine.is_recording();
        let paused = self.engine.is_paused();
        ui.spacing_mut().item_spacing.x = 6.0;
        // Aufnehmen
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 24.0), Sense::click());
        ui.painter().rect_filled(rect, 6.0, p.primary(if resp.is_pointer_button_down_on() { 0.18 } else { 0.07 }));
        ui.painter().circle_filled(rect.center(), 6.5, p.red);
        if recording && !paused {
            let t = ui.input(|i| i.time) % 1.1 / 1.1;
            let r = 10.0 * (0.9 + 0.35 * t as f32);
            ui.painter().circle_stroke(rect.center(), r, Stroke::new(2.0_f32, p.red.gamma_multiply(0.6 * (1.0 - t as f32))));
        }
        if resp.on_hover_text(tr("Aufnehmen", "Record")).clicked() {
            self.record();
        }
        // Pause
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 24.0), Sense::click());
        let alpha = if recording { 1.0 } else { 0.35 };
        ui.painter().rect_filled(rect, 6.0, p.primary(0.07));
        let (glyph, color) = if paused { (ph::PLAY, p.orange) } else { (ph::PAUSE, p.text) };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, theme::filled(13.0), color.gamma_multiply(alpha));
        if recording && resp.on_hover_text(tr("Pause", "Pause")).clicked() {
            self.engine.toggle_pause();
        }
        // Stopp
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 24.0), Sense::click());
        ui.painter().rect_filled(rect, 6.0, p.primary(0.07));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, ph::STOP, theme::filled(12.0), p.text.gamma_multiply(alpha));
        if recording && resp.on_hover_text(tr("Stopp", "Stop")).clicked() {
            self.stop();
        }
        // Abgesetzt von Aufnehmen/Pause/Stopp: die beiden Knöpfe, die den Take verwerfen
        ui.add_space(4.0);
        let (sep, _) = ui.allocate_exact_size(Vec2::new(1.0, 18.0), Sense::hover());
        ui.painter().rect_filled(sep, 0.0, p.primary(0.15));
        ui.add_space(4.0);
        // Neu starten: Take verwerfen und neu aufnehmen
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 24.0), Sense::click());
        ui.painter().rect_filled(rect, 6.0, p.primary(0.07));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, ph::ARROW_COUNTER_CLOCKWISE, theme::filled(13.0), p.text.gamma_multiply(alpha));
        if recording && resp.on_hover_text(tr("Neustart: Diesen Take verwerfen und neu aufnehmen (Strg+Alt+R)", "Restart: throw this take away and record again (Ctrl+Alt+R)")).clicked() {
            self.ask_to_discard_take(true);
        }
        // Abbrechen: stoppen und den Take verwerfen
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 24.0), Sense::click());
        ui.painter().rect_filled(rect, 6.0, p.primary(0.07));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, ph::TRASH, theme::filled(13.0), if recording { p.red } else { p.text.gamma_multiply(alpha) });
        if recording && resp.on_hover_text(tr("Abbrechen: Stoppen und diesen Take verwerfen – seine Dateien kommen in den Papierkorb (Strg+Alt+.)", "Cancel: stop and throw this take away – its files go to the Trash (Ctrl+Alt+.)")).clicked() {
            self.ask_to_discard_take(false);
        }
        // Zeit
        let t = self.engine.recording_time().unwrap_or(0.0);
        let color = if paused { p.orange } else if recording { p.red } else { p.secondary };
        ui.add_space(6.0);
        ui.add_sized(Vec2::new(112.0, 24.0), egui::Label::new(egui::RichText::new(format_time(t)).font(theme::mono(14.0)).color(color)));
    }

    fn toasts_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        self.toasts.retain(|(_, t)| t.elapsed() < Duration::from_secs(4));
        let Some((text, _)) = self.toasts.last() else { return };
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("toast"))
            .fixed_pos(Pos2::new(screen.center().x, screen.bottom() - 60.0 - if self.show_live { self.live_height } else { 0.0 }))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.card)
                    .corner_radius(20.0)
                    .stroke(Stroke::new(1.0_f32, p.primary(0.10)))
                    .shadow(egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(38) })
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(format!("{}  {text}", ph::WARNING_CIRCLE)).font(theme::regular(12.0)).color(p.text));
                    });
            });
    }
}

/// Symbolknopf der Werkzeugleiste: an = Akzentkreis.
pub fn tool_button(ui: &mut egui::Ui, icon: &str, on: bool, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 28.0), Sense::click());
    if on {
        ui.painter().circle_filled(rect.center(), 13.0, p.accent);
    } else if resp.hovered() {
        ui.painter().circle_filled(rect.center(), 13.0, p.primary(0.07));
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, theme::regular(15.0), if on { Color32::WHITE } else { p.secondary });
    resp
}

impl App {
    /// Infobereich: Zustand zeigen, Klicks ausführen.
    fn handle_tray(&mut self, ctx: &egui::Context) {
        let Some(tray) = self.tray.as_mut() else { return };
        let time = format_time(self.engine.recording_time().unwrap_or(0.0));
        tray.update(self.engine.is_recording(), self.engine.is_paused(), &time);
        for a in tray.poll() {
            match a {
                crate::tray::TrayAction::RecordStop => {
                    if self.engine.is_recording() {
                        self.stop();
                    } else {
                        self.record();
                    }
                }
                crate::tray::TrayAction::Pause => {
                    if self.engine.is_recording() {
                        self.engine.toggle_pause();
                    }
                }
                crate::tray::TrayAction::MiniControl => self.show_compact = true,
                crate::tray::TrayAction::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                crate::tray::TrayAction::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::project_file_named;
    use std::path::Path;

    #[test]
    fn a_project_saved_under_a_name_without_ending_gets_the_ending() {
        assert_eq!(project_file_named(Path::new("/shows/My Show")), Path::new("/shows/My Show.multicorder"));
        assert_eq!(project_file_named(Path::new("/shows/My Show.multicorder")), Path::new("/shows/My Show.multicorder"));
        // a dot in the name is not an ending
        assert_eq!(project_file_named(Path::new("/shows/Show 1.5")), Path::new("/shows/Show 1.5.multicorder"));
        assert_eq!(project_file_named(Path::new("/shows/Show 1.5.multicorder")), Path::new("/shows/Show 1.5.multicorder"));
    }
}
