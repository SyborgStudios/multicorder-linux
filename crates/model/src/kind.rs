//! Node-Arten und Medien (Mac: `Model/NodeKind.swift`).

use crate::i18n::tr;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Media {
    Video,
    Audio,
}

impl Media {
    pub fn label(self) -> &'static str {
        match self {
            Media::Video => tr("Video", "Video"),
            Media::Audio => tr("Audio", "Audio"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Camera,
    Microphone,
    Screen,
    Window,
    SystemAudio,
    TestPattern,
    TestTone,
    Guest,
    GuestScreen,
    AudioEffect,
    VoiceCleanup,
    BackgroundEffect,
    MirrorEffect,
    FilterEffect,
    LogoOverlay,
    TextOverlay,
    /// Arranges pictures and mixes sound into one program, like an output, but records nothing
    /// itself: a recording, a stream or the virtual camera takes it from there.
    Compositing,
    FileRecorder,
    VirtualCamera,
    Stream,
}

/// Abschnitte der Bibliothek, in dieser Reihenfolge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibrarySection {
    Cameras,
    Microphones,
    Guests,
    Screens,
    VideoEffects,
    AudioEffects,
    TestSignals,
    Combine,
    Outputs,
}

impl NodeKind {
    pub const ALL: [NodeKind; 20] = [
        NodeKind::Camera,
        NodeKind::Microphone,
        NodeKind::Screen,
        NodeKind::Window,
        NodeKind::SystemAudio,
        NodeKind::TestPattern,
        NodeKind::TestTone,
        NodeKind::Guest,
        NodeKind::GuestScreen,
        NodeKind::AudioEffect,
        NodeKind::VoiceCleanup,
        NodeKind::BackgroundEffect,
        NodeKind::MirrorEffect,
        NodeKind::FilterEffect,
        NodeKind::LogoOverlay,
        NodeKind::TextOverlay,
        NodeKind::Compositing,
        NodeKind::FileRecorder,
        NodeKind::VirtualCamera,
        NodeKind::Stream,
    ];

    /// Writes or sends what it gets: a file, a stream, the virtual camera.
    pub fn is_output(self) -> bool {
        matches!(self, NodeKind::FileRecorder | NodeKind::VirtualCamera | NodeKind::Stream)
    }

    /// Arranges pictures and mixes sound into a program other nodes can take: outputs and
    /// compositing.
    pub fn has_program(self) -> bool {
        self.is_output() || self == NodeKind::Compositing
    }

    pub fn is_processor(self) -> bool {
        matches!(self, NodeKind::AudioEffect | NodeKind::VoiceCleanup)
    }

    pub fn is_audio_effect(self) -> bool {
        matches!(self, NodeKind::AudioEffect | NodeKind::VoiceCleanup)
    }

    pub fn is_video_effect(self) -> bool {
        matches!(
            self,
            NodeKind::BackgroundEffect
                | NodeKind::MirrorEffect
                | NodeKind::FilterEffect
                | NodeKind::LogoOverlay
                | NodeKind::TextOverlay
        )
    }

    pub fn is_source(self) -> bool {
        !self.has_program() && !self.is_processor() && !self.is_video_effect()
    }

    pub fn can_bypass(self) -> bool {
        self.is_audio_effect() || self.is_video_effect()
    }

    /// Sources that can be switched off on the node: they stop capturing, cost nothing and free
    /// their device. Not guests (they have their invitation).
    pub fn can_switch_off(self) -> bool {
        use NodeKind::*;
        matches!(self, Camera | Microphone | Screen | Window | SystemAudio | TestPattern | TestTone)
    }

    /// The power button in the node's header: effects are bypassed, sources stop.
    pub fn has_power_switch(self) -> bool {
        self.can_bypass() || self.can_switch_off()
    }

    /// Hat eine eigene Anordnung (Composition): Ausgaben, Compositing und Gäste (Bild zum Gast).
    pub fn arranges_video(self) -> bool {
        self.has_program() || self == NodeKind::Guest
    }

    /// Was in den Node hineingeht, kommt (verarbeitet) wieder heraus – außer beim Gast.
    pub fn passes_inputs_through(self) -> bool {
        self != NodeKind::Guest
    }

    pub fn produced_media(self) -> &'static [Media] {
        use NodeKind::*;
        match self {
            Camera | Screen | Window | TestPattern | GuestScreen => &[Media::Video],
            Microphone | SystemAudio | TestTone => &[Media::Audio],
            Guest | Compositing | FileRecorder | VirtualCamera | Stream => &[Media::Video, Media::Audio],
            AudioEffect | VoiceCleanup => &[Media::Audio],
            BackgroundEffect | MirrorEffect | FilterEffect | LogoOverlay | TextOverlay => &[Media::Video],
        }
    }

    pub fn accepted_media(self) -> &'static [Media] {
        use NodeKind::*;
        match self {
            Camera | Screen | Window | TestPattern | GuestScreen | Microphone | SystemAudio | TestTone => &[],
            Guest | Compositing | FileRecorder | VirtualCamera | Stream => &[Media::Video, Media::Audio],
            AudioEffect | VoiceCleanup => &[Media::Audio],
            BackgroundEffect | MirrorEffect | FilterEffect | LogoOverlay | TextOverlay => &[Media::Video],
        }
    }

    pub fn produces(self, media: Media) -> bool {
        self.produced_media().contains(&media)
    }

    pub fn accepts(self, media: Media) -> bool {
        self.accepted_media().contains(&media)
    }

    /// Videoeffekte haben genau einen Video-Eingang.
    pub fn single_video_input(self) -> bool {
        self.is_video_effect()
    }

    pub fn default_name(self) -> &'static str {
        use NodeKind::*;
        match self {
            Camera => tr("Kamera", "Camera"),
            Microphone => tr("Mikrofon", "Microphone"),
            Screen => tr("Bildschirm", "Screen"),
            Window => tr("Fenster", "Window"),
            SystemAudio => tr("Systemaudio", "System Audio"),
            TestPattern => tr("Testbild", "Test Pattern"),
            TestTone => tr("Testton", "Test Tone"),
            Guest => tr("Gast", "Guest"),
            GuestScreen => tr("Gast-Bildschirm", "Guest Screen"),
            AudioEffect => tr("Effekt", "Effect"),
            VoiceCleanup => tr("Klare Stimme", "Voice Cleanup"),
            BackgroundEffect => tr("Hintergrund", "Background"),
            MirrorEffect => tr("Spiegeln", "Mirror"),
            FilterEffect => tr("Filter", "Filter"),
            LogoOverlay => tr("Logo", "Logo"),
            TextOverlay => tr("Text", "Text"),
            Compositing => tr("Compositing", "Compositing"),
            FileRecorder => tr("Aufnahme", "Recording"),
            VirtualCamera => tr("Virtuelle Kamera", "Virtual Camera"),
            Stream => tr("Livestream", "Live Stream"),
        }
    }

    /// Bezeichnung der Art (Untertitel im Node-Kopf).
    pub fn label(self) -> &'static str {
        use NodeKind::*;
        match self {
            FileRecorder => tr("Dateiausgabe", "File Output"),
            AudioEffect => tr("Audioeffekt", "Audio Effect"),
            _ => self.default_name(),
        }
    }

    pub fn library_section(self) -> Option<LibrarySection> {
        use NodeKind::*;
        Some(match self {
            Camera => LibrarySection::Cameras,
            Microphone => LibrarySection::Microphones,
            Guest => LibrarySection::Guests,
            Screen | Window | SystemAudio => LibrarySection::Screens,
            GuestScreen => return None,
            BackgroundEffect | MirrorEffect | FilterEffect | LogoOverlay | TextOverlay => LibrarySection::VideoEffects,
            AudioEffect | VoiceCleanup => LibrarySection::AudioEffects,
            TestPattern | TestTone => LibrarySection::TestSignals,
            Compositing => LibrarySection::Combine,
            FileRecorder | VirtualCamera | Stream => LibrarySection::Outputs,
        })
    }

    /// Farbe der Symbolkachel (sRGB), aus `NodeKind.swift`.
    pub fn tint(self) -> [u8; 3] {
        use NodeKind::*;
        match self {
            Camera | Screen | Window | TestPattern => [0x5C, 0x8C, 0xFF],
            Microphone | SystemAudio | TestTone => [0x33, 0xCC, 0x8C],
            Guest | GuestScreen => [0xFA, 0x8C, 0x59],
            AudioEffect => [0x29, 0xAD, 0xCC],
            VoiceCleanup => [0x38, 0xBD, 0x9E],
            BackgroundEffect => [0x6B, 0x66, 0xF2],
            MirrorEffect => [0x40, 0x9E, 0xF2],
            FilterEffect => [0xED, 0x6B, 0xB3],
            LogoOverlay => [0xF5, 0x9E, 0x33],
            TextOverlay => [0x4D, 0xB8, 0x9E],
            Compositing => [0xDB, 0xAD, 0x29],
            FileRecorder => [0xFF, 0x54, 0x4D],
            VirtualCamera => [0xB3, 0x73, 0xFF],
            Stream => [0xF2, 0x4D, 0x8C],
        }
    }
}

/// Farbe eines Mediums (Ports, Kabel).
pub fn media_color(media: Media) -> [u8; 3] {
    match media {
        Media::Video => [0x5C, 0x8C, 0xFF],
        Media::Audio => [0x33, 0xCC, 0x8C],
    }
}
