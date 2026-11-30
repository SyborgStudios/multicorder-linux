//! Where recordings go (Mac: `RecordingLocations` in `Engine/MediaEngine.swift`): into a folder
//! the user chose – there is no pre-set one. The first recording or the first export asks for it;
//! it is remembered in `~/.config/multicorder/settings.json`. If it is gone, the next recording
//! asks again. Outputs can have a folder of their own.

use mc_model::settings::FileRecorderSettings;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};

/// For trial runs, scripts and measurements: this folder instead of the chosen one, and nobody is
/// asked (Mac: `overrideFolder`).
pub const OVERRIDE_ENV: &str = "MULTICORDER_RECORDINGS";

const KEY: &str = "recordingsFolder";

/// The remembered folder; the outer `None`: not read from the file yet.
static CHOSEN: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

/// Tests say what the environment would (changing the real one is not safe while other tests
/// read it): `Some(None)` no override, `Some(Some(folder))` that folder.
#[cfg(test)]
static TEST_OVERRIDE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

fn override_folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(folder) = TEST_OVERRIDE.lock().clone() {
        return folder;
    }
    std::env::var_os(OVERRIDE_ENV).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Trial runs without a window (the examples) ask nobody: unless a folder is given in
/// `MULTICORDER_RECORDINGS`, they record into one in the temporary folder. To be called first
/// thing, before any other thread exists.
pub fn use_test_folder() -> PathBuf {
    if let Some(folder) = override_folder() {
        return folder;
    }
    let folder = std::env::temp_dir().join("multicorder-trial");
    let _ = std::fs::create_dir_all(&folder);
    std::env::set_var(OVERRIDE_ENV, &folder);
    folder
}

/// The folder the user chose for recordings; `None` until they have, or when it is gone (the next
/// recording then asks again).
pub fn default_folder() -> Option<PathBuf> {
    if let Some(folder) = override_folder() {
        return Some(folder);
    }
    let mut chosen = CHOSEN.lock();
    let folder = chosen.get_or_insert_with(|| crate::platform::settings::text(KEY).map(PathBuf::from));
    folder.clone().filter(|f| f.is_dir())
}

/// Remember a folder from the dialog as the one for recordings. `false`: it is no folder, or the
/// choice could not be written down.
pub fn set_default_folder(folder: &Path) -> bool {
    if !folder.is_dir() || crate::platform::settings::set_text(KEY, Some(&folder.to_string_lossy())).is_err() {
        return false;
    }
    *CHOSEN.lock() = Some(Some(folder.to_path_buf()));
    true
}

/// Forget the chosen folder (the next recording asks again).
pub fn forget_default_folder() {
    let _ = crate::platform::settings::set_text(KEY, None);
    *CHOSEN.lock() = Some(None);
}

/// Where the dialog begins: at the folder chosen before, else in the videos folder.
pub fn suggested_start() -> PathBuf {
    default_folder().unwrap_or_else(|| {
        let videos = crate::platform::videos_dir();
        if videos.is_dir() {
            videos
        } else {
            crate::platform::home()
        }
    })
}

/// Can this output only record once the recordings folder is chosen?
pub fn needs_default_folder(s: &FileRecorderSettings) -> bool {
    resolve_folder(s).is_none()
}

/// The folder an output records into: its own, else the recordings folder (`None`: not chosen yet).
pub fn resolve_folder(s: &FileRecorderSettings) -> Option<PathBuf> {
    if let Some(folder) = override_folder() {
        return Some(folder);
    }
    match &s.folder {
        Some(folder) => Some(PathBuf::from(folder)),
        None => default_folder(),
    }
}

/// A folder as people read it: `~/Videos/Recordings`. A folder that reaches a sandboxed app
/// (Flatpak) through the document portal is shown where it really is, not as the
/// `/run/user/…/doc/…` it is reached by.
pub fn display_path(folder: &Path) -> String {
    let real = std::env::var_os("XDG_RUNTIME_DIR").and_then(|runtime| portal_origin(Path::new(&runtime), folder));
    let folder = real.as_deref().unwrap_or(folder);
    match folder.strip_prefix(crate::platform::home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.display().to_string(),
    }
}

/// Whether a path reaches the app through the document portal: a sandboxed app (Flatpak) is
/// handed the one file or folder that was chosen in the desktop's dialog that way. Inside a
/// folder everything can be written; next to a file nothing can be kept – what is written
/// there under another name is a temporary file of the portal's, if it can be written at all.
pub fn from_document_portal(path: &Path) -> bool {
    std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|runtime| below_documents(Path::new(&runtime), path))
}

/// `<runtime>/doc/<id>/<name>…`
fn below_documents(runtime: &Path, path: &Path) -> bool {
    path.strip_prefix(runtime.join("doc")).is_ok_and(|below| below.components().count() >= 2)
}

/// Where a path below the document portal's folder (`<runtime>/doc/<id>/<name>/…`) really is:
/// the portal notes the origin of what it exports in an attribute of the exported file or folder.
/// `None`: not such a path, or a portal too old to say.
fn portal_origin(runtime: &Path, folder: &Path) -> Option<PathBuf> {
    let documents = runtime.join("doc");
    let mut below = folder.strip_prefix(&documents).ok()?.components();
    let exported = documents.join(below.next()?).join(below.next()?);
    let origin = attribute(&exported, c"user.document-portal.host-path")?;
    Some(below.fold(origin, |path, part| path.join(part)))
}

/// An extended attribute of a file that holds a path.
fn attribute(path: &Path, name: &std::ffi::CStr) -> Option<PathBuf> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let file = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut value = vec![0u8; 4096];
    let length = unsafe { libc::getxattr(file.as_ptr(), name.as_ptr(), value.as_mut_ptr().cast(), value.len()) };
    if length <= 0 {
        return None;
    }
    value.truncate(length as usize);
    while value.last() == Some(&0) {
        value.pop();
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(value)))
}

/// Tests that touch the remembered folder run one after the other, each with a settings file of
/// its own and no folder given from outside.
#[cfg(test)]
fn isolated(test: impl FnOnce(&Path)) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock();
    let dir = std::env::temp_dir().join(format!("mc-locations-{}", uuid::Uuid::new_v4()));
    let folder = dir.join("Recordings");
    std::fs::create_dir_all(&folder).unwrap();
    *crate::platform::settings::TEST_FILE.lock() = Some(dir.join("config").join("settings.json"));
    *TEST_OVERRIDE.lock() = Some(None);
    *CHOSEN.lock() = None;
    test(&folder);
    *crate::platform::settings::TEST_FILE.lock() = None;
    *TEST_OVERRIDE.lock() = None;
    *CHOSEN.lock() = None;
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_no_folder_until_one_is_chosen() {
        isolated(|_| {
            assert_eq!(default_folder(), None);
            assert_eq!(resolve_folder(&FileRecorderSettings::default()), None);
            assert!(needs_default_folder(&FileRecorderSettings::default()));
        });
    }

    #[test]
    fn the_chosen_folder_is_remembered() {
        isolated(|folder| {
            assert!(set_default_folder(folder));
            assert_eq!(default_folder().as_deref(), Some(folder));
            assert!(!needs_default_folder(&FileRecorderSettings::default()));
            assert_eq!(resolve_folder(&FileRecorderSettings::default()).as_deref(), Some(folder));
            // As after a restart: only the file is left.
            *CHOSEN.lock() = None;
            assert_eq!(default_folder().as_deref(), Some(folder));
            forget_default_folder();
            assert_eq!(default_folder(), None);
            *CHOSEN.lock() = None;
            assert_eq!(default_folder(), None);
        });
    }

    #[test]
    fn a_deleted_folder_is_asked_for_again() {
        isolated(|folder| {
            assert!(set_default_folder(folder));
            std::fs::remove_dir_all(folder).unwrap();
            assert_eq!(default_folder(), None);
            assert!(needs_default_folder(&FileRecorderSettings::default()));
            assert!(!set_default_folder(folder), "a folder that is not there is not remembered");
            // put back (an external disk plugged in again), it is the recordings folder as before
            std::fs::create_dir_all(folder).unwrap();
            assert_eq!(default_folder().as_deref(), Some(folder));
        });
    }

    #[test]
    fn an_output_with_its_own_folder_needs_no_recordings_folder() {
        isolated(|folder| {
            let s = FileRecorderSettings { folder: Some(folder.to_string_lossy().to_string()), ..Default::default() };
            assert!(!needs_default_folder(&s));
            assert_eq!(resolve_folder(&s).as_deref(), Some(folder));
        });
    }

    #[test]
    fn trial_runs_keep_their_own_folder() {
        isolated(|folder| {
            // as with MULTICORDER_RECORDINGS set to it
            *TEST_OVERRIDE.lock() = Some(Some(folder.to_path_buf()));
            assert_eq!(default_folder().as_deref(), Some(folder));
            assert!(!needs_default_folder(&FileRecorderSettings::default()));
            assert_eq!(resolve_folder(&FileRecorderSettings::default()).as_deref(), Some(folder));
            // also for an output with a folder of its own: a trial run writes nowhere else
            let s = FileRecorderSettings { folder: Some("/somewhere/else".into()), ..Default::default() };
            assert_eq!(resolve_folder(&s).as_deref(), Some(folder));
        });
    }

    #[test]
    fn other_settings_in_the_file_stay() {
        isolated(|folder| {
            let path = crate::platform::settings::path();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, r#"{"somethingElse": 7}"#).unwrap();
            assert!(set_default_folder(folder));
            let text = std::fs::read_to_string(&path).unwrap();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(json["somethingElse"], 7);
            assert_eq!(json[KEY], folder.to_string_lossy().as_ref());
        });
    }

    #[test]
    fn what_comes_through_the_document_portal_is_told_apart() {
        let runtime = Path::new("/run/user/1000");
        assert!(below_documents(runtime, Path::new("/run/user/1000/doc/a1b2c3/My Show")));
        assert!(below_documents(runtime, Path::new("/run/user/1000/doc/a1b2c3/Takes/Show/File 1.mp4")));
        assert!(!below_documents(runtime, Path::new("/home/somebody/doc/a1b2c3/My Show")));
        assert!(!below_documents(runtime, Path::new("/run/user/1000/doc")));
        assert!(!below_documents(runtime, Path::new("/run/user/1000/doc/a1b2c3")));
        assert!(!below_documents(runtime, Path::new("/run/user/1001/doc/a1b2c3/My Show")));
    }

    #[test]
    fn a_folder_from_the_document_portal_is_shown_where_it_really_is() {
        use std::os::unix::ffi::OsStrExt;
        let runtime = std::env::temp_dir().join(format!("mc-runtime-{}", uuid::Uuid::new_v4()));
        let exported = runtime.join("doc").join("Tcmr18rJ").join("Takes");
        std::fs::create_dir_all(exported.join("Example")).unwrap();
        // not below the portal's folder, or nothing said about it: as it is
        assert_eq!(portal_origin(&runtime, Path::new("/mnt/disk/takes")), None);
        assert_eq!(portal_origin(&runtime, &exported), None);
        assert_eq!(portal_origin(&runtime, &runtime.join("doc")), None);
        // what the portal notes on what it exports
        let file = std::ffi::CString::new(exported.as_os_str().as_bytes()).unwrap();
        let origin = b"/home/u/Disk/Takes";
        let set = unsafe { libc::setxattr(file.as_ptr(), c"user.document-portal.host-path".as_ptr(), origin.as_ptr().cast(), origin.len(), 0) };
        // (a file system without such attributes cannot show this)
        if set == 0 {
            assert_eq!(portal_origin(&runtime, &exported), Some(PathBuf::from("/home/u/Disk/Takes")));
            assert_eq!(portal_origin(&runtime, &exported.join("Example")), Some(PathBuf::from("/home/u/Disk/Takes/Example")));
        }
        let _ = std::fs::remove_dir_all(runtime);
    }

    #[test]
    fn folders_are_shown_from_the_home_folder() {
        let home = crate::platform::home();
        assert_eq!(display_path(&home.join("Videos/Recordings")), "~/Videos/Recordings");
        assert_eq!(display_path(&home), "~");
        assert_eq!(display_path(Path::new("/mnt/disk/takes")), "/mnt/disk/takes");
    }
}
