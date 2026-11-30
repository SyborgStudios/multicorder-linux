//! Multicorder's media engine for Linux. Built like the Mac engine (`App/Sources/Engine`): one small
//! GStreamer pipeline per source, pictures in `VideoHubs`, sound in `AudioTimeline`s, compositing
//! (wgpu) and mixing in Rust, outputs as GStreamer pipelines fed through `appsrc`.
//! Everything specific to the Linux desktop sits in `platform`, `devices`, `upload` and `vcam`.

pub mod audio_timeline;
pub mod clock;
pub mod timing;
pub mod gpu;
pub mod meters;
pub mod platform;
pub mod upload;
pub mod video_hub;
pub mod devices;
pub mod encode;
pub mod engine;
pub mod locations;
pub mod sources;
pub mod animation;
pub mod compositor;
pub mod output;
pub mod file_sink;
pub mod session;
pub mod monitor;
pub mod credentials;
pub mod stream_sink;
pub mod effects;
pub mod overlay_image;
pub mod voice;
pub mod bg;
pub mod media;
pub mod timeline_render;
pub mod timeline_audio;
pub mod player;
pub mod loudness;
pub mod export;
pub mod transcription;
pub mod guest;
pub mod sync_check;
pub mod sync_analysis;
pub mod live_sync;
pub mod vcam;
pub mod vmic;
pub mod snapshot;
