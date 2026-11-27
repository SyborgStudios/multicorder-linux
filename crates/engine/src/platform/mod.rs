//! Linux desktop integration shared by the engine and the app: XDG folders, opening files and
//! links, the screen-capture portal and the keyring. Everything that talks D-Bus runs on one small
//! async runtime; the media engine itself stays on plain threads.

pub mod fonts;
pub mod portal;
pub mod secrets;
pub mod settings;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The runtime for D-Bus work (portals, Secret Service, tray).
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("desktop")
            .enable_all()
            .build()
            .expect("async runtime")
    })
}

/// Run a future to completion from a plain thread. Must not be called from the runtime itself.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    runtime().block_on(future)
}

// ---------- folders ----------

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute())
}

pub fn home() -> PathBuf {
    env_dir("HOME").unwrap_or_else(|| PathBuf::from("/"))
}

/// Projects, speech model, imported pictures: `$XDG_DATA_HOME/multicorder`.
pub fn data_dir() -> PathBuf {
    env_dir("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share")).join("multicorder")
}

/// What the user set for this machine (the recordings folder): `$XDG_CONFIG_HOME/multicorder`.
pub fn config_dir() -> PathBuf {
    env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")).join("multicorder")
}

/// Machine-specific state that is not worth backing up (restore tokens, GStreamer registry).
pub fn state_dir() -> PathBuf {
    env_dir("XDG_STATE_HOME").unwrap_or_else(|| home().join(".local/state")).join("multicorder")
}

/// A user directory from `user-dirs.dirs` (`XDG_VIDEOS_DIR="$HOME/Videos"`).
fn user_dir(key: &str) -> Option<PathBuf> {
    if let Some(dir) = env_dir(key) {
        return Some(dir);
    }
    let config = env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    parse_user_dir(&text, key, &home())
}

fn parse_user_dir(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix(key).and_then(|r| r.trim_start().strip_prefix('=')) else { continue };
        let value = rest.trim().trim_matches('"');
        let path = match value.strip_prefix("$HOME") {
            Some(tail) => home.join(tail.trim_start_matches('/')),
            None => PathBuf::from(value),
        };
        // An entry pointing at the home folder itself means "not set"
        if path.is_absolute() && path != home {
            return Some(path);
        }
    }
    None
}

/// The user's videos folder – where the dialog for the recordings folder begins. (Recordings
/// themselves go where the user chose, see `locations`.)
pub fn videos_dir() -> PathBuf {
    user_dir("XDG_VIDEOS_DIR").unwrap_or_else(|| home().join("Videos"))
}

// ---------- opening things ----------

/// Open a file, folder or link with the default application.
pub fn open(target: impl AsRef<OsStr>) {
    let _ = std::process::Command::new("xdg-open")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// Show a file in the file manager with the file selected; falls back to opening its folder.
pub fn reveal(path: &Path) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let uri = file_uri(&path);
        let shown = block_on(async {
            let conn = zbus::Connection::session().await?;
            conn.call_method(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                Some("org.freedesktop.FileManager1"),
                "ShowItems",
                &(vec![uri.as_str()], ""),
            )
            .await
            .map(|_| ())
        });
        if shown.is_err() {
            open(path.parent().unwrap_or(&path));
        }
    });
}

/// `file://` URI with the path percent-encoded.
pub fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Is the desktop set to German? (`LC_ALL`, `LC_MESSAGES`, `LANG`, in that order.)
pub fn system_language_is_german() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.is_empty())
        .is_some_and(|v| v.to_lowercase().starts_with("de"))
}

/// Running in a Wayland session? (Otherwise X11.)
pub fn is_wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_dirs_are_read() {
        let home = Path::new("/home/u");
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_VIDEOS_DIR=\"$HOME/Filme\"\n";
        assert_eq!(parse_user_dir(text, "XDG_VIDEOS_DIR", home), Some(PathBuf::from("/home/u/Filme")));
        assert_eq!(parse_user_dir("XDG_VIDEOS_DIR=\"/data/video\"", "XDG_VIDEOS_DIR", home), Some(PathBuf::from("/data/video")));
        // "$HOME/" means the directory is disabled
        assert_eq!(parse_user_dir("XDG_VIDEOS_DIR=\"$HOME/\"", "XDG_VIDEOS_DIR", home), None);
        assert_eq!(parse_user_dir(text, "XDG_MUSIC_DIR", home), None);
    }

    #[test]
    fn file_uris_are_encoded() {
        assert_eq!(file_uri(Path::new("/home/u/Videos/My Take #1.mp4")), "file:///home/u/Videos/My%20Take%20%231.mp4");
        assert_eq!(file_uri(Path::new("/tmp/ä.mov")), "file:///tmp/%C3%A4.mov");
    }
}
