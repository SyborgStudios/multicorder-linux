//! Einstellungen der Nodes (Mac: `Model/NodeSettings.swift`). Dekodierung ist tolerant:
//! fehlende oder unbekannte Werte fallen auf den Standard zurück.

use serde::{Deserialize, Deserializer, Serialize};

/// Für `#[serde(deserialize_with = "tolerant")]`: unlesbare Werte → Standard.
pub fn tolerant<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(T::deserialize(v).unwrap_or_default())
}

/// Verweis auf ein Gerät: stabile ID (Linux: PipeWire node name) plus Name zum Wiederfinden.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceRef {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rgb {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
}

impl Rgb {
    pub const fn new(red: f64, green: f64, blue: f64) -> Self {
        Self { red, green, blue }
    }
}

macro_rules! tolerant_enum {
    ($(#[$m:meta])* $name:ident { $default:ident $(, $variant:ident)* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name {
            #[default]
            $default,
            $($variant,)*
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$name::$default $(, $name::$variant)*];
        }
    };
}

// ---------- Quellen ----------

tolerant_enum!(CameraResolution { Hd1080, Automatic, Hd720, Uhd4k });
impl CameraResolution {
    pub fn size(self) -> Option<(u32, u32)> {
        match self {
            CameraResolution::Automatic => None,
            CameraResolution::Hd720 => Some((1280, 720)),
            CameraResolution::Hd1080 => Some((1920, 1080)),
            CameraResolution::Uhd4k => Some((3840, 2160)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CameraSettings {
    #[serde(deserialize_with = "tolerant")]
    pub device: Option<DeviceRef>,
    #[serde(deserialize_with = "tolerant")]
    pub resolution: CameraResolution,
    /// 0 = automatisch
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
    #[serde(deserialize_with = "tolerant")]
    pub mirrored: bool,
    /// Optional: the microphone of the person in this picture. Smart Cut shows this camera when
    /// they speak (without one, every camera counts as speaking when any microphone is).
    #[serde(deserialize_with = "tolerant", skip_serializing_if = "Option::is_none")]
    pub voice: Option<uuid::Uuid>,
}

impl Default for CameraSettings {
    fn default() -> Self {
        Self { device: None, resolution: CameraResolution::Hd1080, frame_rate: 30, mirrored: false, voice: None }
    }
}

tolerant_enum!(ChannelMode { Stereo, Left, Right });

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MicrophoneSettings {
    #[serde(deserialize_with = "tolerant")]
    pub device: Option<DeviceRef>,
    #[serde(deserialize_with = "tolerant")]
    pub channel_mode: ChannelMode,
    #[serde(deserialize_with = "tolerant")]
    pub first_channel: u32,
    #[serde(deserialize_with = "tolerant")]
    pub input_gain_db: f64,
    /// positiv = Ton später
    #[serde(deserialize_with = "tolerant")]
    pub sync_offset_ms: f64,
}

impl MicrophoneSettings {
    /// Welche Eingangskanäle links und rechts landen.
    pub fn channel_map(&self) -> (u32, u32) {
        let f = self.first_channel;
        match self.channel_mode {
            ChannelMode::Stereo => (f, f + 1),
            ChannelMode::Left => (f, f),
            ChannelMode::Right => (f + 1, f + 1),
        }
    }
}

tolerant_enum!(CaptureScale { Full, Half });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenSettings {
    /// None = Hauptbildschirm. Linux: unused – the desktop's picker chooses the screen.
    #[serde(deserialize_with = "tolerant")]
    pub display: Option<String>,
    /// Fenster: Kennung plus Titel/Programm zum Wiederfinden. Linux: unused (picker).
    #[serde(deserialize_with = "tolerant")]
    pub window_handle: Option<u64>,
    #[serde(deserialize_with = "tolerant")]
    pub window_title: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub window_app: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
    #[serde(deserialize_with = "tolerant")]
    pub shows_cursor: bool,
    #[serde(deserialize_with = "tolerant")]
    pub excludes_own_windows: bool,
    #[serde(deserialize_with = "tolerant")]
    pub scale: CaptureScale,
}

impl Default for ScreenSettings {
    fn default() -> Self {
        Self {
            display: None,
            window_handle: None,
            window_title: None,
            window_app: None,
            frame_rate: 30,
            shows_cursor: true,
            excludes_own_windows: true,
            scale: CaptureScale::Full,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemAudioSettings {
    #[serde(deserialize_with = "tolerant")]
    pub excludes_own_audio: bool,
    #[serde(deserialize_with = "tolerant")]
    pub sync_offset_ms: f64,
    /// Ausgabegerät für den Loopback; None = Standardgerät
    #[serde(deserialize_with = "tolerant")]
    pub device: Option<DeviceRef>,
}

impl Default for SystemAudioSettings {
    fn default() -> Self {
        Self { excludes_own_audio: true, sync_offset_ms: 0.0, device: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TestPatternSettings {
    #[serde(deserialize_with = "tolerant")]
    pub resolution: CameraResolution,
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
}

impl Default for TestPatternSettings {
    fn default() -> Self {
        Self { resolution: CameraResolution::Hd1080, frame_rate: 30 }
    }
}

tolerant_enum!(TestToneMode { SyncBeeps, Continuous });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TestToneSettings {
    #[serde(deserialize_with = "tolerant")]
    pub mode: TestToneMode,
    #[serde(deserialize_with = "tolerant")]
    pub frequency: f64,
    #[serde(deserialize_with = "tolerant")]
    pub level_db: f64,
}

impl Default for TestToneSettings {
    fn default() -> Self {
        Self { mode: TestToneMode::SyncBeeps, frequency: 1000.0, level_db: -18.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GuestSettings {
    #[serde(deserialize_with = "tolerant")]
    pub host_name: String,
    #[serde(deserialize_with = "tolerant")]
    pub listen: bool,
}

impl Default for GuestSettings {
    fn default() -> Self {
        Self { host_name: String::new(), listen: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GuestScreenSettings {
    #[serde(deserialize_with = "tolerant")]
    pub guest: Option<uuid::Uuid>,
}

// ---------- Effekte ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PluginSettings {
    #[serde(deserialize_with = "tolerant")]
    pub vst3_path: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub state: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
    #[serde(deserialize_with = "tolerant")]
    pub listen: bool,
    #[serde(deserialize_with = "tolerant")]
    pub output_gain_db: f64,
}

impl Default for PluginSettings {
    fn default() -> Self {
        Self { vst3_path: None, state: None, bypass: false, listen: false, output_gain_db: 0.0 }
    }
}

tolerant_enum!(NoiseRemoval { Strong, Off, Light, Medium });
impl NoiseRemoval {
    pub const ORDERED: [NoiseRemoval; 4] = [NoiseRemoval::Off, NoiseRemoval::Light, NoiseRemoval::Medium, NoiseRemoval::Strong];
    pub fn isolation_percent(self) -> u32 {
        match self {
            NoiseRemoval::Off => 0,
            NoiseRemoval::Light => 75,
            NoiseRemoval::Medium => 90,
            NoiseRemoval::Strong => 100,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VoiceCleanupSettings {
    #[serde(deserialize_with = "tolerant")]
    pub noise_removal: NoiseRemoval,
    #[serde(deserialize_with = "tolerant")]
    pub low_cut: bool,
    #[serde(deserialize_with = "tolerant")]
    pub leveling: bool,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

impl Default for VoiceCleanupSettings {
    fn default() -> Self {
        Self { noise_removal: NoiseRemoval::Strong, low_cut: true, leveling: true, bypass: false }
    }
}

tolerant_enum!(BackgroundMode { Blur, Picture });
tolerant_enum!(BlurAmount { Medium, Light, Strong });
impl BlurAmount {
    /// Gauß-Sigma als Anteil der Bildhöhe.
    pub fn sigma(self) -> f64 {
        match self {
            BlurAmount::Light => 0.006,
            BlurAmount::Medium => 0.014,
            BlurAmount::Strong => 0.03,
        }
    }
}

pub const DEFAULT_BACKGROUND_PICTURE: &str = "studio";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BackgroundEffectSettings {
    #[serde(deserialize_with = "tolerant")]
    pub mode: BackgroundMode,
    #[serde(deserialize_with = "tolerant")]
    pub blur: BlurAmount,
    #[serde(deserialize_with = "tolerant")]
    pub picture: String,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

impl Default for BackgroundEffectSettings {
    fn default() -> Self {
        Self { mode: BackgroundMode::Blur, blur: BlurAmount::Medium, picture: DEFAULT_BACKGROUND_PICTURE.into(), bypass: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BypassOnly {
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

tolerant_enum!(FilterLook {
    Vivid, VividWarm, VividCool, Dramatic, DramaticWarm, DramaticCool, Golden, Crisp, Soft, Faded,
    Vintage, Chrome, Mono, Silvertone, Noir,
});

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FilterEffectSettings {
    #[serde(deserialize_with = "tolerant")]
    pub look: FilterLook,
    #[serde(deserialize_with = "tolerant")]
    pub intensity: f64,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

impl Default for FilterEffectSettings {
    fn default() -> Self {
        Self { look: FilterLook::Vivid, intensity: 1.0, bypass: false }
    }
}

tolerant_enum!(
    /// 3×3-Raster, zeilenweise von oben links.
    OverlayPosition { TopRight, TopLeft, Top, Left, Center, Right, BottomLeft, Bottom, BottomRight }
);
impl OverlayPosition {
    pub const GRID: [OverlayPosition; 9] = [
        OverlayPosition::TopLeft,
        OverlayPosition::Top,
        OverlayPosition::TopRight,
        OverlayPosition::Left,
        OverlayPosition::Center,
        OverlayPosition::Right,
        OverlayPosition::BottomLeft,
        OverlayPosition::Bottom,
        OverlayPosition::BottomRight,
    ];
    /// −1 links, 0 Mitte, 1 rechts
    pub fn horizontal(self) -> i32 {
        let i = Self::GRID.iter().position(|p| *p == self).unwrap() as i32;
        i % 3 - 1
    }
    /// 1 oben, 0 Mitte, −1 unten
    pub fn vertical(self) -> i32 {
        let i = Self::GRID.iter().position(|p| *p == self).unwrap() as i32;
        1 - i / 3
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogoOverlaySettings {
    #[serde(deserialize_with = "tolerant")]
    pub logo: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub position: OverlayPosition,
    #[serde(deserialize_with = "tolerant")]
    pub size: f64,
    #[serde(deserialize_with = "tolerant")]
    pub opacity: f64,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

impl Default for LogoOverlaySettings {
    fn default() -> Self {
        Self { logo: None, position: OverlayPosition::TopRight, size: 0.14, opacity: 1.0, bypass: false }
    }
}

tolerant_enum!(TextStyle { Bar, Shadow, Box });
tolerant_enum!(TextFont { Standard, Rounded, Serif, Monospaced });

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TextOverlaySettings {
    #[serde(deserialize_with = "tolerant")]
    pub title: String,
    #[serde(deserialize_with = "tolerant")]
    pub subtitle: String,
    #[serde(deserialize_with = "tolerant")]
    pub style: TextStyle,
    #[serde(deserialize_with = "tolerant")]
    pub font: TextFont,
    #[serde(deserialize_with = "tolerant")]
    pub position: OverlayPosition,
    #[serde(deserialize_with = "tolerant")]
    pub size: f64,
    #[serde(deserialize_with = "tolerant")]
    pub text_color: Rgb,
    #[serde(deserialize_with = "tolerant")]
    pub background_color: Rgb,
    #[serde(deserialize_with = "tolerant")]
    pub accent_color: Rgb,
    #[serde(deserialize_with = "tolerant")]
    pub bypass: bool,
}

impl Default for TextOverlaySettings {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            style: TextStyle::Bar,
            font: TextFont::Standard,
            position: OverlayPosition::BottomLeft,
            size: 0.055,
            text_color: Rgb::new(1.0, 1.0, 1.0),
            background_color: Rgb::new(0.08, 0.09, 0.12),
            accent_color: Rgb::new(0.95, 0.33, 0.47),
            bypass: false,
        }
    }
}

// ---------- Ausgaben ----------

tolerant_enum!(Container { Mp4, Mov });
tolerant_enum!(VideoCodec { H264, Hevc });
tolerant_enum!(Orientation { Landscape, Portrait });
tolerant_enum!(OutputResolution { Hd1080, Hd720, Qhd1440, Uhd4k });
impl OutputResolution {
    pub fn landscape_size(self) -> (u32, u32) {
        match self {
            OutputResolution::Hd720 => (1280, 720),
            OutputResolution::Hd1080 => (1920, 1080),
            OutputResolution::Qhd1440 => (2560, 1440),
            OutputResolution::Uhd4k => (3840, 2160),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            OutputResolution::Hd720 => "720p",
            OutputResolution::Hd1080 => "1080p",
            OutputResolution::Qhd1440 => "1440p",
            OutputResolution::Uhd4k => "4K",
        }
    }
}
tolerant_enum!(Quality { High, Standard, Maximum });
impl Quality {
    /// Bits pro Pixel und Bild für H.264.
    pub fn bits_per_pixel(self) -> f64 {
        match self {
            Quality::Standard => 0.10,
            Quality::High => 0.17,
            Quality::Maximum => 0.30,
        }
    }
}
tolerant_enum!(AudioCodec { Aac, Pcm });
tolerant_enum!(AudioTracks { Mix, Separate, MixAndSeparate });

fn size_for(orientation: Orientation, resolution: OutputResolution) -> (u32, u32) {
    let (w, h) = resolution.landscape_size();
    match orientation {
        Orientation::Landscape => (w, h),
        Orientation::Portrait => (h, w),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileRecorderSettings {
    #[serde(deserialize_with = "tolerant")]
    pub container: Container,
    #[serde(deserialize_with = "tolerant")]
    pub video_codec: VideoCodec,
    #[serde(deserialize_with = "tolerant")]
    pub orientation: Orientation,
    #[serde(deserialize_with = "tolerant")]
    pub resolution: OutputResolution,
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
    #[serde(deserialize_with = "tolerant")]
    pub quality: Quality,
    #[serde(deserialize_with = "tolerant")]
    pub audio_codec: AudioCodec,
    #[serde(deserialize_with = "tolerant")]
    pub audio_tracks: AudioTracks,
    /// None = the recordings folder the user chose
    #[serde(deserialize_with = "tolerant")]
    pub folder: Option<String>,
}

impl Default for FileRecorderSettings {
    fn default() -> Self {
        Self {
            container: Container::Mp4,
            video_codec: VideoCodec::H264,
            orientation: Orientation::Landscape,
            resolution: OutputResolution::Hd1080,
            frame_rate: 30,
            quality: Quality::High,
            audio_codec: AudioCodec::Aac,
            audio_tracks: AudioTracks::Mix,
            folder: None,
        }
    }
}

impl FileRecorderSettings {
    pub fn video_size(&self) -> (u32, u32) {
        size_for(self.orientation, self.resolution)
    }

    /// Bitrate in bit/s (Mac: w·h·fps·bpp, HEVC 0,65×).
    pub fn video_bitrate(&self) -> u64 {
        let (w, h) = self.video_size();
        let h264 = w as f64 * h as f64 * self.frame_rate.max(1) as f64 * self.quality.bits_per_pixel();
        let rate = match self.video_codec {
            VideoCodec::H264 => h264,
            VideoCodec::Hevc => h264 * 0.65,
        };
        rate as u64
    }

    /// PCM verlangt MOV (wie am Mac).
    pub fn effective_container(&self) -> Container {
        if self.audio_codec == AudioCodec::Pcm {
            Container::Mov
        } else {
            self.container
        }
    }

    /// Dateiendung (Mac: `FileRecorderSink.fileExtension`).
    pub fn file_extension(&self, has_video: bool, audio_track_count: usize) -> &'static str {
        if has_video {
            return match self.effective_container() {
                Container::Mp4 => "mp4",
                Container::Mov => "mov",
            };
        }
        match (self.audio_codec, audio_track_count <= 1) {
            (AudioCodec::Pcm, true) => "wav",
            (AudioCodec::Aac, true) => "m4a",
            _ => "mov",
        }
    }

    /// „1080p30 · H.264 · MP4“ für die Fußzeile.
    pub fn summary(&self) -> String {
        let codec = match self.video_codec {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC",
        };
        let container = match self.effective_container() {
            Container::Mp4 => "MP4",
            Container::Mov => "MOV",
        };
        let res = if self.orientation == Orientation::Portrait {
            let (w, h) = self.video_size();
            format!("{w}×{h}")
        } else {
            self.resolution.label().to_string()
        };
        format!("{res}{} · {codec} · {container}", self.frame_rate)
    }
}

/// The picture a compositing node renders: its shape, size and frame rate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompositingSettings {
    #[serde(deserialize_with = "tolerant")]
    pub orientation: Orientation,
    #[serde(deserialize_with = "tolerant")]
    pub resolution: OutputResolution,
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
}

impl Default for CompositingSettings {
    fn default() -> Self {
        Self { orientation: Orientation::Landscape, resolution: OutputResolution::Hd1080, frame_rate: 30 }
    }
}

impl CompositingSettings {
    pub fn video_size(&self) -> (u32, u32) {
        size_for(self.orientation, self.resolution)
    }

    /// "1080p30" for the node's footer.
    pub fn summary(&self) -> String {
        let (_, h) = self.resolution.landscape_size();
        format!("{h}p{}", self.frame_rate)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VirtualCameraSettings {
    #[serde(deserialize_with = "tolerant")]
    pub only_while_recording: bool,
    /// The sound of this output is not offered as a microphone ("Multicorder Microphone") next
    /// to the camera. Offered unless switched off – it costs nothing while nobody listens.
    #[serde(deserialize_with = "tolerant")]
    pub microphone_off: bool,
    /// The live panel shows the program mirrored, like the self view in Meet, Zoom or Teams –
    /// only the preview: the meeting gets the picture the right way round.
    #[serde(deserialize_with = "on_unless_off")]
    pub mirror_preview: bool,
}

impl Default for VirtualCameraSettings {
    fn default() -> Self {
        Self { only_while_recording: false, microphone_off: false, mirror_preview: true }
    }
}

/// For a switch that is on unless the file says otherwise: an unreadable value → on.
fn on_unless_off<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(true))
}

tolerant_enum!(StreamService { Twitch, Youtube, Custom });
impl StreamService {
    pub fn server(self) -> Option<&'static str> {
        match self {
            StreamService::Twitch => Some("rtmps://live.twitch.tv:443/app"),
            StreamService::Youtube => Some("rtmps://a.rtmps.youtube.com:443/live2"),
            StreamService::Custom => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            StreamService::Twitch => "Twitch",
            StreamService::Youtube => "YouTube",
            StreamService::Custom => crate::i18n::tr("Eigener Server", "Custom Server"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StreamSettings {
    #[serde(deserialize_with = "tolerant")]
    pub service: StreamService,
    #[serde(deserialize_with = "tolerant")]
    pub custom_server: String,
    #[serde(deserialize_with = "tolerant")]
    pub orientation: Orientation,
    #[serde(deserialize_with = "tolerant")]
    pub resolution: OutputResolution,
    #[serde(deserialize_with = "tolerant")]
    pub frame_rate: u32,
    #[serde(deserialize_with = "tolerant")]
    pub video_bitrate_kbps: u32,
    #[serde(deserialize_with = "tolerant")]
    pub audio_bitrate_kbps: u32,
    #[serde(deserialize_with = "tolerant")]
    pub bandwidth_test: bool,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            service: StreamService::Twitch,
            custom_server: String::new(),
            orientation: Orientation::Landscape,
            resolution: OutputResolution::Hd1080,
            frame_rate: 30,
            video_bitrate_kbps: 4500,
            audio_bitrate_kbps: 160,
            bandwidth_test: false,
        }
    }
}

impl StreamSettings {
    pub fn video_size(&self) -> (u32, u32) {
        size_for(self.orientation, self.resolution)
    }
}

/// Alle Einstellungen eines Nodes; jeder Node benutzt nur seinen Teil (wie am Mac).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeSettings {
    #[serde(deserialize_with = "tolerant")]
    pub camera: CameraSettings,
    #[serde(deserialize_with = "tolerant")]
    pub microphone: MicrophoneSettings,
    #[serde(deserialize_with = "tolerant")]
    pub screen: ScreenSettings,
    #[serde(deserialize_with = "tolerant")]
    pub system_audio: SystemAudioSettings,
    #[serde(deserialize_with = "tolerant")]
    pub test_pattern: TestPatternSettings,
    #[serde(deserialize_with = "tolerant")]
    pub test_tone: TestToneSettings,
    #[serde(deserialize_with = "tolerant")]
    pub guest: GuestSettings,
    #[serde(deserialize_with = "tolerant")]
    pub guest_screen: GuestScreenSettings,
    #[serde(deserialize_with = "tolerant")]
    pub plugin: PluginSettings,
    #[serde(deserialize_with = "tolerant")]
    pub voice_cleanup: VoiceCleanupSettings,
    #[serde(deserialize_with = "tolerant")]
    pub background_effect: BackgroundEffectSettings,
    #[serde(deserialize_with = "tolerant")]
    pub mirror_effect: BypassOnly,
    #[serde(deserialize_with = "tolerant")]
    pub filter_effect: FilterEffectSettings,
    #[serde(deserialize_with = "tolerant")]
    pub logo_overlay: LogoOverlaySettings,
    #[serde(deserialize_with = "tolerant")]
    pub text_overlay: TextOverlaySettings,
    #[serde(deserialize_with = "tolerant")]
    pub file_recorder: FileRecorderSettings,
    #[serde(deserialize_with = "tolerant")]
    pub virtual_camera: VirtualCameraSettings,
    #[serde(deserialize_with = "tolerant")]
    pub stream: StreamSettings,
    #[serde(deserialize_with = "tolerant")]
    pub compositing: CompositingSettings,
    /// A source switched off on its node (see `NodeKind::can_switch_off`).
    #[serde(deserialize_with = "tolerant")]
    pub switched_off: bool,
}

/// Range of a microphone's or system audio's delay in milliseconds. Negative values move the
/// sound earlier; whatever reads it then waits that much longer, so nothing gets lost.
pub const AUDIO_DELAY_RANGE: std::ops::RangeInclusive<f64> = -400.0..=500.0;
