//! The desktop's file dialogs (Mac: `NSOpenPanel`, `NSSavePanel`), through the portal.
//!
//! A dialog is asked for and the interface goes on drawing; the answer comes some frames – or
//! minutes – later and is acted on then (`App::dialog_answered`). Waiting for the answer where
//! it is asked for would keep the window from drawing and from answering the desktop for as
//! long as the dialog is open. (Up to 0.2.0 the app did wait, through a library whose waiting
//! calls need the async runtime on the calling thread and bring the program down without it –
//! every dialog of the app did, and nobody had opened one.)
//!
//! A desktop need not have a file dialog: the portal for it comes with a backend of its own
//! (GTK, KDE, GNOME …) that a bare compositor may lack. That is told apart from a dialog that
//! was dismissed, and nothing depends on a dialog that cannot come: recordings then go to
//! `Videos/Multicorder`.

use crate::app::App;
use crate::theme::{self, Palette};
use eframe::egui;
use mc_model::i18n::tr;
use mc_model::Uuid;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

/// How a dialog ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Chosen(Vec<PathBuf>),
    /// Closed without choosing
    Dismissed,
    /// The desktop could not show it (what it said)
    Unavailable(String),
}

/// Nobody closes a dialog sooner after it was asked for.
const QUICKEST_HAND: std::time::Duration = std::time::Duration::from_millis(800);

/// What a request that brought no files means, `open_for` after it was made. The portal knows
/// "cancelled" and "ended some other way". The other way is what a dialog reports that was
/// closed by its window's close button – dismissed, then – and it is also all the portal says
/// when the part of the desktop that shows the dialog is not there. That one answers at once;
/// a person takes longer.
fn ended_without_files(error: &ashpd::Error, open_for: std::time::Duration) -> Answer {
    use ashpd::desktop::ResponseError;
    match error {
        ashpd::Error::Response(ResponseError::Cancelled) => Answer::Dismissed,
        ashpd::Error::Response(ResponseError::Other) if open_for >= QUICKEST_HAND => Answer::Dismissed,
        other => Answer::Unavailable(other.to_string()),
    }
}

/// What a dialog was opened for – what happens with its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    /// The folder for recordings, and what was waiting for it
    RecordingsFolder(Then),
    /// A folder of its own for a file output
    OutputFolder(Uuid),
    /// Where this export goes
    ExportFolder,
    OpenProject,
    SaveProject,
    /// The picture of a logo node
    NodeLogo(Uuid),
    /// The picture of a logo clip in the edit
    ClipLogo(Uuid),
    /// Videos, sounds and pictures for the edit
    ImportMedia,
}

/// What goes on once the recordings folder is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Nothing,
    /// Record was pressed
    Record,
    /// Export was pressed
    Export,
    /// Show the folder in the file manager
    Show,
    /// A snapshot of this output's program picture was asked for
    Snapshot(Uuid),
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Folder,
    File,
    Files,
    /// with the name the file is suggested to have
    Save(String),
}

/// A dialog as it is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    kind: Kind,
    title: Option<String>,
    /// The folder it opens in
    start: Option<PathBuf>,
    /// Name and file extensions of what can be chosen
    filter: Option<(String, Vec<&'static str>)>,
}

impl Request {
    fn new(kind: Kind) -> Request {
        Request { kind, title: None, start: None, filter: None }
    }

    pub fn folder() -> Request {
        Request::new(Kind::Folder)
    }

    pub fn file() -> Request {
        Request::new(Kind::File)
    }

    pub fn files() -> Request {
        Request::new(Kind::Files)
    }

    pub fn save(name: impl Into<String>) -> Request {
        Request::new(Kind::Save(name.into()))
    }

    pub fn title(mut self, title: impl Into<String>) -> Request {
        self.title = Some(title.into());
        self
    }

    pub fn start(mut self, folder: impl Into<PathBuf>) -> Request {
        self.start = Some(folder.into());
        self
    }

    pub fn filter(mut self, name: impl Into<String>, extensions: &[&'static str]) -> Request {
        self.filter = Some((name.into(), extensions.to_vec()));
        self
    }

    /// What can be chosen, as the portal wants it: `*.png` and `*.PNG`.
    fn portal_filter(&self) -> Option<ashpd::desktop::file_chooser::FileFilter> {
        let (name, extensions) = self.filter.as_ref()?;
        let mut filter = ashpd::desktop::file_chooser::FileFilter::new(name);
        for extension in extensions {
            filter = filter.glob(&format!("*.{extension}")).glob(&format!("*.{}", extension.to_uppercase()));
        }
        Some(filter)
    }

    /// Show the dialog and wait for its answer.
    async fn run(self) -> Answer {
        use ashpd::desktop::file_chooser::SelectedFiles;
        // (a folder that is not there would be refused by some desktops' dialogs)
        let start = self.start.as_ref().filter(|s| s.is_dir());
        let title = self.title.as_deref();
        let asked = std::time::Instant::now();
        let sent = match &self.kind {
            Kind::Save(name) => {
                let mut request = SelectedFiles::save_file().title(title).modal(true).current_name(name.as_str());
                if let Some(filter) = self.portal_filter() {
                    request = request.filter(filter);
                }
                match request.current_folder::<&PathBuf>(start) {
                    Ok(request) => request.send().await,
                    Err(e) => Err(e),
                }
            }
            kind => {
                let mut request = SelectedFiles::open_file().title(title).modal(true).directory(*kind == Kind::Folder).multiple(*kind == Kind::Files);
                if let Some(filter) = self.portal_filter() {
                    request = request.filter(filter);
                }
                match request.current_folder::<&PathBuf>(start) {
                    Ok(request) => request.send().await,
                    Err(e) => Err(e),
                }
            }
        };
        match sent.and_then(|request| request.response()) {
            Ok(files) => {
                let paths: Vec<PathBuf> = files.uris().iter().filter_map(|uri| uri.to_file_path().ok()).collect();
                if paths.is_empty() {
                    Answer::Dismissed
                } else {
                    Answer::Chosen(paths)
                }
            }
            Err(e) => ended_without_files(&e, asked.elapsed()),
        }
    }
}

/// The dialog that is open, if one is.
#[derive(Default)]
pub struct Dialogs {
    open: Option<Open>,
}

struct Open {
    purpose: Purpose,
    answer: Receiver<Answer>,
    task: tokio::task::JoinHandle<()>,
}

impl Dialogs {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn start(&mut self, purpose: Purpose, request: Request) {
        let (tx, answer) = std::sync::mpsc::channel();
        // On the runtime the portals are talked to on: the dialog's request needs it.
        let task = mc_engine::platform::runtime().spawn(async move {
            let _ = tx.send(request.run().await);
        });
        self.open = Some(Open { purpose, answer, task });
    }

    /// The answer, once it is there: what the dialog was for, and how it ended.
    fn take_answer(&mut self) -> Option<(Purpose, Answer)> {
        let open = self.open.as_ref()?;
        let answer = match open.answer.try_recv() {
            Ok(Answer::Chosen(files)) if files.is_empty() => Answer::Dismissed,
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Answer::Unavailable("the request was dropped".into()),
        };
        self.open.take().map(|open| (open.purpose, answer))
    }

    /// Stop waiting for the dialog. (Its window may stay until it is closed; what is chosen
    /// there then goes nowhere.)
    fn give_up(&mut self) -> Option<Purpose> {
        let open = self.open.take()?;
        open.task.abort();
        Some(open.purpose)
    }
}

impl App {
    /// Open a dialog of the desktop. Its answer is acted on when it comes; the interface goes
    /// on meanwhile. One dialog at a time: while one is open, a second is not asked for.
    pub fn ask(&mut self, purpose: Purpose, request: Request) {
        if self.dialogs.is_open() {
            return;
        }
        // A script answers no dialogs, and one opened on the desktop of whoever runs it would
        // wait there for a hand: only where the script says so (`dialogs on` – a test desktop
        // whose dialogs are answered for it).
        if self.script.is_some() && !self.script_dialogs {
            println!("dialog: NOT opened for {purpose:?} – a script cannot answer it (“dialogs on” where something does; “folder PATH” or MULTICORDER_RECORDINGS for the recordings folder)");
            self.dialog_answered(purpose, Answer::Dismissed);
            return;
        }
        if self.script.is_some() {
            println!("dialog: opened for {purpose:?}");
        }
        self.dialogs.start(purpose, request);
    }

    /// Ask for the recordings folder; `then` goes on once it is chosen.
    pub fn ask_recordings_folder(&mut self, then: Then) {
        let request = Request::folder()
            .title(tr(
                "Ordner für deine Aufnahmen wählen – jedes Projekt bekommt darin einen eigenen Ordner",
                "Choose the folder for your recordings – each project gets a folder of its own inside",
            ))
            .start(mc_engine::locations::suggested_start());
        self.ask(Purpose::RecordingsFolder(then), request);
    }

    /// The recordings folder if it is chosen. If not, the dialog for it is opened and `then`
    /// goes on once it is answered – `None` for now.
    pub fn recordings_folder_or_ask(&mut self, then: Then) -> Option<PathBuf> {
        let folder = mc_engine::locations::default_folder();
        if folder.is_none() {
            self.ask_recordings_folder(then);
        }
        folder
    }

    /// Once per frame: act on the answer of the open dialog, if it has come.
    pub(crate) fn poll_dialog(&mut self) {
        if let Some((purpose, answer)) = self.dialogs.take_answer() {
            if self.script.is_some() {
                let said = match &answer {
                    Answer::Chosen(files) => files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", "),
                    Answer::Dismissed => "nothing chosen".to_string(),
                    Answer::Unavailable(why) => format!("NO dialog on this desktop ({why})"),
                };
                println!("dialog: answered for {purpose:?}: {said}");
            }
            self.dialog_answered(purpose, answer);
        }
    }

    /// What a dialog was for, done with how it ended.
    pub(crate) fn dialog_answered(&mut self, purpose: Purpose, answer: Answer) {
        let chosen = match answer {
            Answer::Chosen(files) => Some(files),
            Answer::Dismissed => None,
            Answer::Unavailable(why) => {
                eprintln!("File dialog: {why}");
                match &purpose {
                    // Recording must not hang on a dialog this desktop cannot show: the folder
                    // that used to be the pre-set one, and a word about it.
                    Purpose::RecordingsFolder(_) => {
                        let folder = mc_engine::platform::videos_dir().join("Multicorder");
                        let _ = std::fs::create_dir_all(&folder);
                        self.toast(
                            tr(
                                "Dieser Desktop hat keinen Dialog zur Ordnerwahl – Aufnahmen gehen nach {}.",
                                "This desktop has no dialog for choosing a folder – recordings go to {}.",
                            )
                            .replace("{}", &mc_engine::locations::display_path(&folder)),
                        );
                        Some(vec![folder])
                    }
                    _ => {
                        self.toast(tr(
                            "Dieser Desktop hat keinen Dateidialog (dafür braucht es xdg-desktop-portal mit einem Datei-Backend, z. B. xdg-desktop-portal-gtk).",
                            "This desktop has no file dialog (that takes xdg-desktop-portal with a backend for files, e.g. xdg-desktop-portal-gtk).",
                        ));
                        return;
                    }
                }
            }
        };
        let first = chosen.as_ref().and_then(|files| files.first().cloned());
        match purpose {
            Purpose::RecordingsFolder(then) => match first {
                Some(folder) => {
                    if !mc_engine::locations::set_default_folder(&folder) {
                        self.toast(tr("Dieser Ordner lässt sich nicht verwenden.", "This folder can't be used."));
                        return;
                    }
                    // the list of the project's files is somewhere else now
                    self.editor.export.rescan();
                    // An output that joined the running take and waited for a folder has one now
                    if self.engine.is_recording() {
                        self.changed();
                    }
                    match then {
                        Then::Nothing => {}
                        Then::Record => self.record(),
                        Then::Export => crate::export_view::export_pressed(self),
                        Then::Show => mc_engine::platform::open(folder),
                        Then::Snapshot(output) => self.take_snapshot(Some(output)),
                    }
                }
                None => match then {
                    Then::Record => self.toast(tr("Wähle einen Ordner für deine Aufnahmen, um aufzunehmen.", "Choose a folder for your recordings to start recording.")),
                    Then::Export => self.toast(tr("Wähle einen Ordner für deine Aufnahmen, um zu exportieren.", "Choose a folder for your recordings to export.")),
                    Then::Snapshot(_) => self.toast(tr("Wähle einen Ordner für deine Aufnahmen, um Snapshots zu sichern.", "Choose a folder for your recordings to save snapshots.")),
                    Then::Nothing | Then::Show => {}
                },
            },
            Purpose::OutputFolder(id) => {
                if let (Some(folder), Some(node)) = (first, self.project.node_mut(id)) {
                    node.settings.file_recorder.folder = Some(folder.to_string_lossy().to_string());
                    self.changed();
                }
            }
            Purpose::ExportFolder => {
                if let Some(folder) = first {
                    self.editor.export.destination = Some(folder);
                }
            }
            Purpose::OpenProject => {
                if let Some(path) = first {
                    self.open_project(path);
                }
            }
            Purpose::SaveProject => match first {
                Some(path) => self.save_project_as(path),
                // (no file chosen: a project that waited to be opened after this save stays closed)
                None => self.open_after_save = None,
            },
            Purpose::NodeLogo(id) => {
                if let Some(name) = first.and_then(|path| self.take_logo(&path)) {
                    if let Some(node) = self.project.node_mut(id) {
                        node.settings.logo_overlay.logo = Some(name);
                        self.changed();
                    }
                }
            }
            Purpose::ClipLogo(id) => {
                if let Some(name) = first.and_then(|path| self.take_logo(&path)) {
                    let ids: std::collections::HashSet<Uuid> = [id].into_iter().collect();
                    self.perform(tr("Clip ändern", "Change Clip"), None, |tl| {
                        tl.update_clips(&ids, |clip| {
                            if let mc_model::edit::ClipContent::Logo(logo) = &mut clip.content {
                                logo.logo = Some(name.clone());
                            }
                        })
                    });
                }
            }
            Purpose::ImportMedia => {
                if let Some(files) = chosen {
                    self.import_files(files, None);
                }
            }
        }
    }

    /// A chosen picture becomes a logo: copied to the app's own logos, known by its file name.
    fn take_logo(&mut self, path: &std::path::Path) -> Option<String> {
        let folder = mc_engine::overlay_image::logos_folder();
        let _ = std::fs::create_dir_all(&folder);
        let name = path.file_name()?;
        let target = folder.join(name);
        // Chosen from the logos folder itself: it is there already (copied onto itself, the file
        // would be emptied)
        if matches!((std::fs::canonicalize(path), std::fs::canonicalize(&target)), (Ok(from), Ok(to)) if from == to) {
            return Some(name.to_string_lossy().to_string());
        }
        match std::fs::copy(path, target) {
            Ok(_) => Some(name.to_string_lossy().to_string()),
            Err(e) => {
                self.toast(format!("{}: {e}", tr("Das Bild lässt sich nicht übernehmen", "The picture can't be taken over")));
                None
            }
        }
    }

    /// While a dialog of the desktop is open: the window says so and waits, as it would behind a
    /// dialog of its own. "Cancel" stops the waiting, should the dialog have got lost.
    pub(crate) fn dialog_waiting(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.dialogs.is_open() {
            return;
        }
        let mut cancel = false;
        let frame = egui::Frame::popup(&ctx.style()).fill(p.window).inner_margin(20.0).corner_radius(12.0);
        egui::Modal::new(egui::Id::new("desktop-dialog")).frame(frame).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.label(egui::RichText::new(tr("Wähle im Dialog deines Desktops …", "Choose in your desktop's dialog …")).font(theme::semibold(14.0)));
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(tr(
                    "Er ist ein eigenes Fenster und kann hinter diesem liegen.",
                    "It is a window of its own and may be behind this one.",
                ))
                .font(theme::regular(12.0))
                .color(p.secondary),
            );
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Abbrechen", "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            if let Some(purpose) = self.dialogs.give_up() {
                self.dialog_answered(purpose, Answer::Dismissed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_say_what_is_asked_for() {
        let folder = Request::folder().title("Recordings").start("/home/u/Videos");
        assert_eq!(folder.kind, Kind::Folder);
        assert_eq!(folder.title.as_deref(), Some("Recordings"));
        assert_eq!(folder.start, Some(PathBuf::from("/home/u/Videos")));
        let save = Request::save("Take.multicorder").filter("Multicorder", &["multicorder"]);
        assert_eq!(save.kind, Kind::Save("Take.multicorder".into()));
        assert_eq!(save.filter, Some(("Multicorder".to_string(), vec!["multicorder"])));
        assert_eq!(Request::files().kind, Kind::Files);
        assert_eq!(Request::file().kind, Kind::File);
    }

    #[test]
    fn an_answer_is_taken_once_and_nothing_chosen_is_a_dismissal() {
        let mut dialogs = Dialogs::default();
        assert!(!dialogs.is_open());
        assert_eq!(dialogs.take_answer(), None);
        let (tx, answer) = std::sync::mpsc::channel();
        let task = mc_engine::platform::runtime().spawn(async {});
        dialogs.open = Some(Open { purpose: Purpose::ExportFolder, answer, task });
        // still open: nothing yet
        assert!(dialogs.is_open());
        assert_eq!(dialogs.take_answer(), None);
        tx.send(Answer::Chosen(vec![PathBuf::from("/tmp/out")])).unwrap();
        assert_eq!(dialogs.take_answer(), Some((Purpose::ExportFolder, Answer::Chosen(vec![PathBuf::from("/tmp/out")]))));
        assert!(!dialogs.is_open());
        assert_eq!(dialogs.take_answer(), None);

        // an empty choice counts as dismissed; a request that went away, as a dialog that
        // could not be shown
        let (tx, answer) = std::sync::mpsc::channel();
        dialogs.open = Some(Open { purpose: Purpose::OpenProject, answer, task: mc_engine::platform::runtime().spawn(async {}) });
        tx.send(Answer::Chosen(Vec::new())).unwrap();
        assert_eq!(dialogs.take_answer(), Some((Purpose::OpenProject, Answer::Dismissed)));
        let (tx, answer) = std::sync::mpsc::channel::<Answer>();
        dialogs.open = Some(Open { purpose: Purpose::ImportMedia, answer, task: mc_engine::platform::runtime().spawn(async {}) });
        drop(tx);
        assert!(matches!(dialogs.take_answer(), Some((Purpose::ImportMedia, Answer::Unavailable(_)))));
    }

    #[test]
    fn a_dialog_closed_by_its_window_is_dismissed_not_missing() {
        use ashpd::desktop::ResponseError;
        use std::time::Duration;
        let cancelled = ashpd::Error::Response(ResponseError::Cancelled);
        let other = ashpd::Error::Response(ResponseError::Other);
        // Cancel, whenever
        assert_eq!(ended_without_files(&cancelled, Duration::from_millis(10)), Answer::Dismissed);
        assert_eq!(ended_without_files(&cancelled, Duration::from_secs(30)), Answer::Dismissed);
        // the dialog's window closed after it had been open for a while
        assert_eq!(ended_without_files(&other, Duration::from_secs(3)), Answer::Dismissed);
        // "other" at once: nothing was there to show a dialog
        assert!(matches!(ended_without_files(&other, Duration::from_millis(20)), Answer::Unavailable(_)));
        // no answer at all: no portal
        assert!(matches!(ended_without_files(&ashpd::Error::NoResponse, Duration::from_secs(3)), Answer::Unavailable(_)));
    }

    #[test]
    fn filters_take_both_spellings_of_an_ending() {
        let filter = Request::file().filter("Images", &["png", "jpg"]).portal_filter().unwrap();
        assert_eq!(filter.label(), "Images");
        assert_eq!(filter.pattern_filters(), vec!["*.png", "*.PNG", "*.jpg", "*.JPG"]);
        assert!(Request::folder().portal_filter().is_none());
    }

    /// The crash of 0.2.0 and before: a dialog call that waits where it is called. None may
    /// come back – every dialog goes through `App::ask`.
    #[test]
    fn nothing_in_the_app_waits_for_a_dialog_where_it_asks() {
        fn sources(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    found.push(path);
                }
            }
        }
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        assert!(files.len() > 10);
        // (spelled in two parts, so that this test does not find itself)
        let blocking = ["rfd", "::FileDialog"].concat();
        let chooser = ["Selected", "Files::"].concat();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(!text.contains(&blocking), "{} opens a dialog that waits", file.display());
            if !file.ends_with("dialogs.rs") {
                assert!(!text.contains(&chooser), "{} asks the portal for files itself instead of through dialogs.rs", file.display());
            }
        }
    }

    #[test]
    fn giving_up_names_what_was_waited_for() {
        let mut dialogs = Dialogs::default();
        assert_eq!(dialogs.give_up(), None);
        let (_tx, answer) = std::sync::mpsc::channel();
        dialogs.open = Some(Open { purpose: Purpose::RecordingsFolder(Then::Record), answer, task: mc_engine::platform::runtime().spawn(std::future::pending()) });
        assert_eq!(dialogs.give_up(), Some(Purpose::RecordingsFolder(Then::Record)));
        assert!(!dialogs.is_open());
    }
}
