//! Vorlagen (Mac: `AppModel.swift`, „Kamera & Mikro“ … „Meeting-Kamera“).

use crate::composition::LayoutPreset;
use crate::i18n::tr;
use crate::kind::{Media, NodeKind};
use crate::project::Project;
use crate::settings::{AudioTracks, DeviceRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    CameraAndMicrophone,
    ScreenWithCamera,
    Podcast,
    MultiCamera,
    Meeting,
}

impl Template {
    pub const ALL: [Template; 5] =
        [Template::CameraAndMicrophone, Template::ScreenWithCamera, Template::Podcast, Template::MultiCamera, Template::Meeting];

    pub fn title(self) -> &'static str {
        match self {
            Template::CameraAndMicrophone => tr("Kamera & Mikro", "Camera & Mic"),
            Template::ScreenWithCamera => tr("Bildschirm mit Kamera", "Screen + Camera"),
            Template::Podcast => tr("Podcast", "Podcast"),
            Template::MultiCamera => tr("Mehrkamera", "Multi-Cam"),
            Template::Meeting => tr("Meeting-Kamera", "Meeting"),
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Template::CameraAndMicrophone => tr(
                "Eine Kamera und ein Mikrofon in eine Datei.",
                "One camera and one microphone into a file.",
            ),
            Template::ScreenWithCamera => tr(
                "Bildschirm mit deiner Kamera als Bild-in-Bild – für Tutorials und Demos.",
                "Your screen with your camera as picture in picture – for tutorials and demos.",
            ),
            Template::Podcast => tr(
                "Zwei Mikrofone als getrennte Spuren plus Mix, dazu eine Kamera.",
                "Two microphones as separate tracks plus a mix, and a camera.",
            ),
            Template::MultiCamera => tr(
                "Zwei Kameras in zwei Dateien, beide mit demselben Ton.",
                "Two cameras into two files, both with the same sound.",
            ),
            Template::Meeting => tr(
                "Kamera und Bildschirm als virtuelle Kamera für Zoom, Meet oder Teams – und gleichzeitig aufnehmen.",
                "Camera and screen as a virtual camera for Zoom, Meet or Teams – and record at the same time.",
            ),
        }
    }
}

/// Verfügbare Geräte für die Vorlagen.
#[derive(Clone, Debug, Default)]
pub struct Devices {
    pub cameras: Vec<DeviceRef>,
    pub microphones: Vec<DeviceRef>,
    pub default_microphone: Option<DeviceRef>,
}

fn col(c: f64) -> f64 {
    80.0 + c * 340.0
}

/// Projekt aus einer Vorlage bauen. Gibt den Hinweis zurück, falls ein zweites Gerät fehlt.
pub fn build(template: Template, devices: &Devices, name: &str) -> (Project, Option<String>) {
    let mut p = Project::new(name);
    let mut notice = None;
    let first_cam = devices.cameras.first().cloned();
    let first_mic = devices.default_microphone.clone().or_else(|| devices.microphones.first().cloned());

    let add_camera = |p: &mut Project, device: Option<DeviceRef>, fallback: Option<&str>, pos: [f64; 2]| {
        let name = device.as_ref().map(|d| d.name.clone()).or(fallback.map(str::to_string));
        let id = p.add_node(NodeKind::Camera, name.as_deref(), pos);
        p.node_mut(id).unwrap().settings.camera.device = device;
        id
    };
    let add_mic = |p: &mut Project, device: Option<DeviceRef>, fallback: Option<&str>, pos: [f64; 2]| {
        let name = device.as_ref().map(|d| d.name.clone()).or(fallback.map(str::to_string));
        let id = p.add_node(NodeKind::Microphone, name.as_deref(), pos);
        p.node_mut(id).unwrap().settings.microphone.device = device;
        id
    };

    match template {
        Template::CameraAndMicrophone => {
            let cam = add_camera(&mut p, first_cam, None, [col(0.0), 80.0]);
            let mic = add_mic(&mut p, first_mic, None, [col(0.0), 330.0]);
            let file = p.add_node(NodeKind::FileRecorder, None, [col(1.0), 160.0]);
            let _ = p.connect(cam, file, Media::Video);
            let _ = p.connect(mic, file, Media::Audio);
        }
        Template::ScreenWithCamera => {
            let screen = p.add_node(NodeKind::Screen, None, [col(0.0), 40.0]);
            let cam = add_camera(&mut p, first_cam, None, [col(0.0), 260.0]);
            let mic = add_mic(&mut p, first_mic, None, [col(0.0), 480.0]);
            let file = p.add_node(NodeKind::FileRecorder, None, [col(1.0), 200.0]);
            let _ = p.connect(screen, file, Media::Video);
            let _ = p.connect(cam, file, Media::Video);
            let _ = p.connect(mic, file, Media::Audio);
            p.node_mut(file).unwrap().composition.apply(LayoutPreset::PictureInPicture, Some(screen), false);
        }
        Template::Podcast => {
            let cam = add_camera(&mut p, first_cam, None, [col(0.0), 40.0]);
            let mic1 = add_mic(&mut p, first_mic.clone(), None, [col(0.0), 260.0]);
            let second = devices.microphones.iter().find(|m| Some(*m) != first_mic.as_ref()).cloned();
            if second.is_none() {
                notice = Some(tr("Kein zweites Mikrofon gefunden – wähle es im Inspektor.", "No second microphone found – choose it in the inspector.").to_string());
            }
            let mic2 = add_mic(&mut p, second, Some(tr("Mikrofon 2", "Microphone 2")), [col(0.0), 380.0]);
            let file = p.add_node(NodeKind::FileRecorder, None, [col(1.0), 140.0]);
            p.node_mut(file).unwrap().settings.file_recorder.audio_tracks = AudioTracks::MixAndSeparate;
            let _ = p.connect(cam, file, Media::Video);
            let _ = p.connect(mic1, file, Media::Audio);
            let _ = p.connect(mic2, file, Media::Audio);
        }
        Template::MultiCamera => {
            let cam1 = add_camera(&mut p, first_cam.clone(), None, [col(0.0), 40.0]);
            let second = devices.cameras.iter().find(|c| Some(*c) != first_cam.as_ref()).cloned();
            if second.is_none() {
                notice = Some(tr("Keine zweite Kamera gefunden – wähle sie im Inspektor.", "No second camera found – choose it in the inspector.").to_string());
            }
            let cam2 = add_camera(&mut p, second, Some(tr("Kamera 2", "Camera 2")), [col(0.0), 260.0]);
            let mic = add_mic(&mut p, first_mic, None, [col(0.0), 480.0]);
            let f1 = p.add_node(NodeKind::FileRecorder, Some(tr("Aufnahme Kamera 1", "Recording Camera 1")), [col(1.0), 40.0]);
            let f2 = p.add_node(NodeKind::FileRecorder, Some(tr("Aufnahme Kamera 2", "Recording Camera 2")), [col(1.0), 330.0]);
            let _ = p.connect(cam1, f1, Media::Video);
            let _ = p.connect(mic, f1, Media::Audio);
            let _ = p.connect(cam2, f2, Media::Video);
            let _ = p.connect(mic, f2, Media::Audio);
        }
        Template::Meeting => {
            let screen = p.add_node(NodeKind::Screen, None, [col(0.0), 40.0]);
            let cam = add_camera(&mut p, first_cam, None, [col(0.0), 260.0]);
            let mic = add_mic(&mut p, first_mic, None, [col(0.0), 480.0]);
            let virt = p.add_node(NodeKind::VirtualCamera, None, [col(1.0), 120.0]);
            let file = p.add_node(NodeKind::FileRecorder, None, [col(2.0), 160.0]);
            let _ = p.connect(cam, virt, Media::Video);
            let _ = p.connect(screen, virt, Media::Video);
            let _ = p.connect(mic, virt, Media::Audio);
            let _ = p.connect(virt, file, Media::Video);
            let _ = p.connect(virt, file, Media::Audio);
            p.node_mut(virt).unwrap().composition.apply(LayoutPreset::Single, Some(cam), false);
        }
    }
    p.canvas_offset = [0.0, 0.0];
    p.canvas_zoom = 1.0;
    (p, notice)
}
