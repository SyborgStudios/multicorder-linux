//! Setting up the virtual camera (Mac: `VirtualCameraManager` with a system extension).
//!
//! Linux needs nothing installed for programs that take cameras from PipeWire. For every other
//! program (Zoom, Teams, Chrome) the kernel module v4l2loopback provides a real camera device;
//! loading it needs administrator rights once per boot, asked for through the desktop (polkit).

use mc_engine::vcam::{self, Backend};
use mc_model::i18n::tr;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum VcamState {
    Unknown,
    /// A loopback device is there: every program sees the camera
    Everywhere,
    /// Only the PipeWire node; `module`: v4l2loopback is installed and could be loaded
    PipeWireOnly { module: bool },
    /// Neither way works on this system
    Unavailable,
    /// Waiting for the administrator dialog
    Loading,
    Failed(String),
}

pub struct VirtualCameraManager {
    state: Arc<Mutex<VcamState>>,
}

fn probe() -> VcamState {
    match vcam::backend() {
        Some(Backend::Loopback(_)) => VcamState::Everywhere,
        Some(Backend::PipeWire) => VcamState::PipeWireOnly { module: vcam::loopback_installed() },
        None => VcamState::Unavailable,
    }
}

impl VirtualCameraManager {
    pub fn new() -> VirtualCameraManager {
        let state = Arc::new(Mutex::new(VcamState::Unknown));
        let s = state.clone();
        std::thread::Builder::new()
            .name("vcam-state".into())
            .spawn(move || loop {
                // A device can appear or go at any time (modprobe in a terminal, a reboot)
                let found = probe();
                {
                    let mut g = s.lock();
                    if !matches!(*g, VcamState::Loading | VcamState::Failed(_)) || found == VcamState::Everywhere {
                        *g = found;
                    }
                }
                std::thread::sleep(Duration::from_secs(3));
            })
            .ok();
        VirtualCameraManager { state }
    }

    pub fn state(&self) -> VcamState {
        self.state.lock().clone()
    }

    /// Is the camera offered at all (to some programs at least)?
    pub fn available(&self) -> bool {
        matches!(self.state(), VcamState::Everywhere | VcamState::PipeWireOnly { .. } | VcamState::Loading | VcamState::Failed(_))
    }

    /// Load v4l2loopback (asks for administrator rights).
    pub fn load_module(&self) {
        *self.state.lock() = VcamState::Loading;
        let s = self.state.clone();
        std::thread::spawn(move || {
            let result = vcam::load_loopback();
            *s.lock() = match result {
                Ok(true) => probe(),
                // Declined: as before
                Ok(false) => probe(),
                Err(e) => VcamState::Failed(format!("{}: {e:#}", tr("Einrichten fehlgeschlagen", "Setup failed"))),
            };
        });
    }
}

/// The command that loads the module by hand, for the inspector and the documentation.
pub fn manual_command() -> String {
    let args: Vec<String> = vcam::modprobe_arguments().into_iter().map(|a| if a.contains(' ') { format!("'{a}'") } else { a }).collect();
    format!("sudo modprobe {}", args.join(" "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn manual_command_quotes_the_name() {
        let c = super::manual_command();
        assert!(c.starts_with("sudo modprobe v4l2loopback "));
        assert!(c.contains("'card_label=Multicorder Camera'"));
    }
}
