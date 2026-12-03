//! Die Engine gleicht das Projekt mit den laufenden Quellen und Ausgaben ab
//! (Mac: `MediaEngine` mit `EngineSnapshot`): bei jeder Änderung `apply(&project)`.

use crate::compositor::Compositor;
use crate::gpu::Gpu;
use crate::meters::Meters;
use crate::output::{OutputConfig, OutputRuntime, Timelines};
use crate::sources::{config_key, is_capture_source, SourceContext, SourceRuntime, SourceStatus};
use crate::video_hub::VideoHubs;
use anyhow::Result;
use gstreamer as gst;
use mc_model::{Media, NodeKind, Project};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub struct Engine {
    pub gpu: Arc<Gpu>,
    pub hubs: VideoHubs,
    pub meters: Meters,
    pub timelines: Timelines,
    compositor: Arc<Compositor>,
    fx: Arc<crate::effects::FxPipeline>,
    effects: HashMap<Uuid, crate::effects::EffectRuntime>,
    voices: HashMap<Uuid, (crate::voice::VoiceRuntime, Arc<std::sync::atomic::AtomicBool>)>,
    sources: HashMap<Uuid, SourceRuntime>,
    outputs: HashMap<Uuid, OutputRuntime>,
    /// Gäste per Link: Laufzeit und Hub ihres geteilten Bildschirms
    guests: HashMap<Uuid, (crate::guest::GuestRuntime, Arc<parking_lot::Mutex<Uuid>>)>,
    recording: Option<Recording>,
    monitor: Option<(Uuid, crate::monitor::Monitor)>,
    /// Virtuelle Kamera: Node, „nur während der Aufnahme“, Sink
    vcam: Option<(Uuid, bool, Arc<crate::vcam::VirtualCameraSink>)>,
    /// Virtual microphone, as the project wants it: the latency of the camera output's mix
    /// (`None`: no camera output, or its microphone is switched off)
    vmic_wanted: Option<f64>,
    /// … and as it is being offered
    vmic: Option<crate::vmic::VirtualMicrophone>,
    /// It could not be offered: what went wrong, and when – tried again after a pause
    vmic_failed: Option<(String, std::time::Instant)>,
    /// Things to tell the user (an output could not join the take, say); the interface collects them.
    pub notices: Vec<String>,
}

struct Recording {
    session: Arc<crate::session::RecordingSession>,
    /// The file being written, per output
    sinks: Vec<(Uuid, Arc<crate::file_sink::FileSink>)>,
    streams: Vec<(Uuid, Arc<crate::stream_sink::StreamSink>)>,
    max_latency: f64,
    errors: Vec<String>,
    /// The project folder of this take – also for outputs that join it on the way
    folder_name: String,
    /// Outputs whose file could not be started in this take (not tried again until the next one)
    failed: std::collections::HashSet<Uuid>,
    /// Outputs that joined the take but have no folder to record into yet: said once, and tried
    /// again whenever something changes (the folder may be chosen meanwhile)
    without_folder: std::collections::HashSet<Uuid>,
    /// Files that broke off while the take ran, and were said to have
    broken: std::collections::HashSet<std::path::PathBuf>,
    /// Files closed while the take went on (an output removed, or one that got picture or sound
    /// its file had no track for); reported with the others when the take ends.
    closing: Vec<std::thread::JoinHandle<crate::file_sink::RecordingResult>>,
}

/// Sets up the file of a file output in `base` – ready, but not attached to the output yet.
fn make_file_sink(
    project: &Project,
    n: &mc_model::Node,
    base: &std::path::Path,
    folder_name: &str,
    stamp: &str,
    session: &Arc<crate::session::RecordingSession>,
) -> Result<Arc<crate::file_sink::FileSink>> {
    let s = &n.settings.file_recorder;
    let folder = base.join(folder_name);
    std::fs::create_dir_all(&folder)?;
    let has_video = !project.inputs(n.id, Media::Video).is_empty();
    let stems: Vec<(Uuid, String)> = n.mix.channels.iter().map(|c| (c.source_id, project.audio_track_name(c.source_id))).collect();
    let tracks = match s.audio_tracks {
        mc_model::settings::AudioTracks::Mix => 1,
        mc_model::settings::AudioTracks::Separate => stems.len(),
        mc_model::settings::AudioTracks::MixAndSeparate => stems.len() + 1,
    };
    let ext = s.file_extension(has_video, if stems.is_empty() { 0 } else { tracks });
    let path = mc_model::naming::take_file(&folder, &n.name, stamp, ext);
    let began = std::time::Instant::now();
    let sink = crate::file_sink::FileSink::new(n.id, &n.name, path, s, has_video.then(|| n.output_size()), &stems, session.clone());
    if crate::timing::enabled() {
        eprintln!("timing file {} ready after {:.2} s", n.name, began.elapsed().as_secs_f64());
    }
    Ok(Arc::new(sink?))
}

fn file_stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

/// The latency an output's sound reaches its file with.
fn output_latency(project: &Project, id: Uuid) -> f64 {
    crate::output::mixer_latency(project.chain_depth(id)) + effect_delay(project, id)
}

/// Nodes mit eigener Ausgabe-Laufzeit (Programmbild und Mischpult): Ausgaben und Compositing.
/// A compositing is drawn and mixed like an output; it only has no file, stream or camera of its
/// own – what takes its picture and sound from its hub and timeline does.
pub fn has_output_runtime(kind: NodeKind) -> bool {
    kind.has_program()
}

impl Engine {
    /// An engine with a graphics device of its own.
    pub fn new() -> Result<Engine> {
        Engine::with_gpu(Gpu::new()?)
    }

    /// An engine on a given graphics device (the one the interface draws with).
    pub fn with_gpu(gpu: Arc<Gpu>) -> Result<Engine> {
        gst::init()?;
        let _ = crate::clock::now();
        let compositor = Arc::new(Compositor::new(&gpu));
        let fx = Arc::new(crate::effects::FxPipeline::new(&gpu));
        // Encoder vorab prüfen, damit der Aufnahmestart nicht wartet.
        std::thread::spawn(|| {
            let _ = crate::encode::video_encoder(mc_model::settings::VideoCodec::H264);
        });
        Ok(Engine {
            gpu,
            hubs: VideoHubs::default(),
            meters: Meters::default(),
            timelines: Timelines::default(),
            fx,
            effects: HashMap::new(),
            voices: HashMap::new(),
            compositor,
            sources: HashMap::new(),
            outputs: HashMap::new(),
            guests: HashMap::new(),
            recording: None,
            monitor: None,
            vcam: None,
            vmic_wanted: None,
            vmic: None,
            vmic_failed: None,
            notices: Vec::new(),
        })
    }

    fn ctx(&self) -> SourceContext {
        SourceContext { gpu: self.gpu.clone(), hubs: self.hubs.clone(), meters: self.meters.clone() }
    }

    /// Projekt übernehmen: Quellen und Ausgaben anlegen, aktualisieren oder beenden.
    pub fn apply(&mut self, project: &Project) {
        // Quellen
        // A source switched off on its node is not run at all: no capture, no processing, the
        // device is free. Its connections and its place in the arrangements stay.
        let wanted: Vec<&mc_model::Node> = project.nodes.iter().filter(|n| is_capture_source(n.kind) && !n.is_switched_off_source()).collect();
        self.sources.retain(|id, rt| wanted.iter().any(|n| n.id == *id && config_key(n) == rt.config));
        let ctx = self.ctx();
        for n in wanted {
            if !self.sources.contains_key(&n.id) {
                let rt = SourceRuntime::start(&ctx, n);
                if let Some(t) = &rt.timeline {
                    self.timelines.0.lock().insert(n.id, t.clone());
                }
                self.sources.insert(n.id, rt);
            }
        }

        // Videoeffekte: Bild des (einzigen) Eingangs bearbeiten
        let effect_nodes: Vec<&mc_model::Node> = project.nodes.iter().filter(|n| crate::effects::is_runtime_effect(n.kind)).collect();
        self.effects.retain(|id, _| effect_nodes.iter().any(|n| n.id == *id));
        for n in effect_nodes {
            let config = crate::effects::EffectConfig {
                kind: n.kind,
                settings: n.settings.clone(),
                bypassed: n.is_bypassed(),
                input: project.inputs(n.id, Media::Video).first().copied(),
            };
            match self.effects.get(&n.id) {
                Some(rt) => *rt.config.lock() = config,
                None => {
                    let rt = crate::effects::EffectRuntime::start(n.id, config, self.gpu.clone(), self.fx.clone(), self.hubs.clone());
                    self.effects.insert(n.id, rt);
                }
            }
        }

        // Klare Stimme: Summe der Eingänge, latenzkompensiert in die eigene Zeitleiste
        let voice_nodes: Vec<&mc_model::Node> = project.nodes.iter().filter(|n| n.kind == NodeKind::VoiceCleanup).collect();
        self.voices.retain(|id, _| voice_nodes.iter().any(|n| n.id == *id));
        for n in voice_nodes {
            let config = crate::voice::VoiceConfig {
                settings: n.settings.voice_cleanup.clone(),
                inputs: project.inputs(n.id, Media::Audio),
                // liest hinter allem, was davor liegt (wie die verzögerten Plug-in-Jobs am Mac)
                read_offset: 0.09 + 0.03 * project.chain_depth(n.id) as f64 + effect_delay(project, n.id),
            };
            match self.voices.get(&n.id) {
                Some((rt, bypass)) => {
                    *rt.config.lock() = config;
                    bypass.store(n.is_bypassed(), std::sync::atomic::Ordering::Relaxed);
                }
                None => {
                    let bypass = Arc::new(std::sync::atomic::AtomicBool::new(n.is_bypassed()));
                    let rt = crate::voice::VoiceRuntime::start(n.id, bypass.clone(), config, self.timelines.clone(), self.meters.clone());
                    self.timelines.0.lock().insert(n.id, rt.output.clone());
                    self.voices.insert(n.id, (rt, bypass));
                }
            }
        }

        // Gäste per Link: ihr Bild und Ton kommen wie eine Quelle herein
        let guest_nodes: Vec<&mc_model::Node> = project.nodes.iter().filter(|n| n.kind == NodeKind::Guest).collect();
        self.guests.retain(|id, _| guest_nodes.iter().any(|n| n.id == *id));
        for n in &guest_nodes {
            // Der geteilte Bildschirm erscheint im Gast-Bildschirm-Node dieses Gastes
            let screen = project
                .nodes
                .iter()
                .find(|s| s.kind == NodeKind::GuestScreen && s.settings.guest_screen.guest == Some(n.id))
                .map(|s| s.id)
                .unwrap_or_else(|| Uuid::from_u128(n.id.as_u128() ^ 0x5363_7265_656e));
            match self.guests.get(&n.id) {
                Some((_, hub)) => *hub.lock() = screen,
                None => {
                    let hub = Arc::new(parking_lot::Mutex::new(screen));
                    let rt = crate::guest::GuestRuntime::start(n.id, crate::guest::GuestContext { gpu: self.gpu.clone(), hubs: self.hubs.clone(), timelines: self.timelines.clone(), screen: hub.clone() });
                    self.timelines.0.lock().insert(n.id, rt.timeline.clone());
                    self.guests.insert(n.id, (rt, hub));
                }
            }
        }

        // Ausgaben (vor dem Verbinden angelegt, damit verkettete Ausgaben ihr Programm finden).
        // Der Rückweg zum Gast ist eine Ausgabe unter eigener ID (der Gast selbst ist ja Quelle).
        let output_id = |n: &mc_model::Node| if n.kind == NodeKind::Guest { crate::guest::return_id(n.id) } else { n.id };
        let outputs: Vec<&mc_model::Node> = project.nodes.iter().filter(|n| has_output_runtime(n.kind) || n.kind == NodeKind::Guest).collect();
        self.outputs.retain(|id, _| outputs.iter().any(|n| output_id(n) == *id));
        for n in &guest_nodes {
            if let Some((g, _)) = self.guests.get(&n.id) {
                *g.latency.lock() = crate::output::mixer_latency(project.chain_depth(n.id)) + effect_delay(project, n.id);
            }
        }
        for n in outputs {
            let out_id = output_id(n);
            let config = OutputConfig {
                size: n.output_size(),
                fps: n.output_frame_rate(),
                composition: n.composition.clone(),
                // What a guest hears has no mixer of its own: it follows the mixers of what goes
                // back to them, without their own voice.
                mix: if n.kind == NodeKind::Guest { project.guest_return_mix(n.id) } else { n.mix.clone() },
                chain_depth: project.chain_depth(n.id),
                effect_delay: effect_delay(project, n.id),
                has_video: !project.inputs(n.id, Media::Video).is_empty(),
                always_render: n.kind == NodeKind::Stream,
                follows: followed(project, n),
            };
            match self.outputs.get(&out_id) {
                Some(rt) => rt.update(config),
                None => {
                    let rt = OutputRuntime::start(
                        out_id,
                        config,
                        self.gpu.clone(),
                        self.compositor.clone(),
                        self.hubs.clone(),
                        self.timelines.clone(),
                        self.meters.clone(),
                    );
                    self.timelines.0.lock().insert(out_id, rt.program.clone());
                    self.outputs.insert(out_id, rt);
                }
            }
        }

        // Virtuelle Kamera: es gibt nur ein Gerät, die erste Kamera-Ausgabe speist es
        match project.nodes.iter().find(|n| n.kind == NodeKind::VirtualCamera) {
            Some(n) => {
                if self.vcam.as_ref().map(|v| v.0) != Some(n.id) {
                    // (the microphone plays the mix of the camera output it was made for)
                    self.vmic = None;
                    if let Some((old, _, sink)) = self.vcam.take() {
                        if let Some(rt) = self.outputs.get(&old) {
                            let p = Arc::as_ptr(&sink) as *const u8;
                            rt.sinks.lock().retain(|s| !std::ptr::eq(Arc::as_ptr(s) as *const u8, p));
                        }
                    }
                    let sink = crate::vcam::VirtualCameraSink::new();
                    if let Some(rt) = self.outputs.get(&n.id) {
                        rt.sinks.lock().push(sink.clone() as Arc<dyn crate::output::Sink>);
                    }
                    self.vcam = Some((n.id, false, sink));
                }
                if let Some(v) = self.vcam.as_mut() {
                    v.1 = n.settings.virtual_camera.only_while_recording;
                }
                let latency = crate::output::mixer_latency(project.chain_depth(n.id)) + effect_delay(project, n.id);
                self.vmic_wanted = (!n.settings.virtual_camera.microphone_off).then_some(latency);
            }
            None => {
                self.vmic = None;
                self.vcam = None;
                self.vmic_wanted = None;
            }
        }
        self.update_virtual_camera();

        // Abhören endet, wenn die Ausgabe verschwindet
        if self.monitor.as_ref().is_some_and(|(id, _)| !self.outputs.contains_key(id)) {
            self.monitor = None;
        }
        // Zeitleisten entfernter Nodes vergessen
        let mut alive: Vec<Uuid> = project.nodes.iter().filter(|n| !n.is_switched_off_source()).map(|n| n.id).collect();
        alive.extend(guest_nodes.iter().map(|n| crate::guest::return_id(n.id)));
        self.timelines.0.lock().retain(|id, _| alive.contains(id));
        self.join_running_take(project);
    }

    // ---------- Aufnahme ----------

    /// Alle Dateiausgaben mit mindestens einem Eingang starten (synchron, eine Sitzung).
    /// Gibt den Namen des Projektordners zurück (im Projekt merken).
    pub fn start_recording(&mut self, project: &Project) -> Result<String> {
        use crate::output::Sink;
        if self.recording.is_some() {
            anyhow::bail!("Es läuft schon eine Aufnahme");
        }
        // Say at once what would have to be installed, instead of failing on the first missing part
        if project.nodes.iter().any(|n| n.kind == NodeKind::FileRecorder) {
            crate::encode::check(crate::encode::Needs::Recording)?;
        }
        let files: Vec<&mc_model::Node> = project
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::FileRecorder)
            .filter(|n| !project.inputs(n.id, Media::Video).is_empty() || !project.inputs(n.id, Media::Audio).is_empty())
            .collect();
        let streams: Vec<&mc_model::Node> = project
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Stream)
            .filter(|n| !project.inputs(n.id, Media::Video).is_empty() || !project.inputs(n.id, Media::Audio).is_empty())
            .collect();
        if files.is_empty() && streams.is_empty() {
            // A compositing records nothing itself: say what it still needs
            if let Some(compositing) = project.nodes.iter().find(|n| n.kind == NodeKind::Compositing) {
                anyhow::bail!(mc_model::i18n::tr(
                    "Schließe eine Aufnahme an {} an, um es aufzunehmen – Rechtsklick darauf: Senden an.",
                    "Connect a recording to {} to record it – right-click it: Send To."
                )
                .replace("{}", &compositing.name));
            }
            anyhow::bail!(mc_model::i18n::tr(
                "Verbinde eine Quelle mit einer Dateiausgabe, um aufzunehmen.",
                "Connect a source to a file output to record."
            ));
        }
        // Files need a folder the user chose (the app asks for it before it gets here).
        let mut bases: Vec<std::path::PathBuf> = Vec::new();
        for n in &files {
            match crate::locations::resolve_folder(&n.settings.file_recorder) {
                Some(folder) => bases.push(folder),
                None => anyhow::bail!(mc_model::i18n::tr(
                    "Wähle einen Ordner für deine Aufnahmen, um aufzunehmen.",
                    "Choose a folder for your recordings to start recording."
                )),
            }
        }
        let now = crate::clock::now();
        let session = Arc::new(crate::session::RecordingSession::new(now));
        let stamp = file_stamp();
        let folder_name = mc_model::naming::project_folder(&project.name, project.recording_folder_name.as_deref(), &bases);
        let mut sinks = Vec::new();
        let mut errors = Vec::new();
        let mut failed = std::collections::HashSet::new();
        for (n, base) in files.iter().zip(&bases) {
            match make_file_sink(project, n, base, &folder_name, &stamp, &session) {
                Ok(sink) => sinks.push((n.id, sink)),
                Err(e) => {
                    errors.push(format!("{}: {e:#}", n.name));
                    failed.insert(n.id);
                }
            }
        }
        // Streams: Schlüssel aus dem Schlüsselbund
        let mut stream_targets = Vec::new();
        for n in &streams {
            // The key is only sent to the server it was entered for (`credentials::stream_key`)
            let key = match crate::stream_sink::key_for(n.id, &n.settings.stream) {
                crate::credentials::StreamKey::Usable(key) => key,
                crate::credentials::StreamKey::Missing => String::new(),
                crate::credentials::StreamKey::ForAnotherServer(entered_for) => {
                    errors.push(format!("{}: {}", n.name, crate::credentials::other_server_notice(entered_for.as_deref())));
                    continue;
                }
            };
            match crate::stream_sink::location(&n.settings.stream, &key) {
                Ok(loc) => stream_targets.push((n.id, n.settings.stream.clone(), loc)),
                Err(e) => errors.push(format!("{}: {e:#}", n.name)),
            }
        }
        if sinks.is_empty() && stream_targets.is_empty() {
            anyhow::bail!(errors.join("\n"));
        }
        // The take begins without these outputs: said now (and once more with the take's result),
        // not only when it is over.
        self.notices.extend(errors.iter().cloned());
        // Erst jetzt beginnt die Aufnahme: alle Dateien sind bereit. Only now do the outputs get
        // their files, too: one attached while the others were still being set up took pictures
        // with times before the final start – and then, the start having moved, refused every
        // picture until time had caught up with those: the file began with what was on before
        // the recording, standing still for as long as the other files took to get ready.
        let start = crate::clock::now();
        session.set_start(start);
        for (id, sink) in &sinks {
            if let Some(rt) = self.outputs.get(id) {
                rt.sinks.lock().push(sink.clone() as Arc<dyn Sink>);
            }
        }
        let mut live = Vec::new();
        for (id, settings, loc) in stream_targets {
            let s = crate::stream_sink::StreamSink::start(settings, loc, start);
            if let Some(rt) = self.outputs.get(&id) {
                rt.sinks.lock().push(s.clone() as Arc<dyn Sink>);
            }
            live.push((id, s));
        }
        let max_latency = files.iter().chain(streams.iter()).map(|n| output_latency(project, n.id)).fold(0.0, f64::max);
        self.recording = Some(Recording { session, sinks, streams: live, max_latency, errors, folder_name: folder_name.clone(), failed, without_folder: Default::default(), broken: Default::default(), closing: Vec::new() });
        self.update_virtual_camera();
        Ok(folder_name)
    }

    /// While a take is running, a file output that gets picture or sound joins it (Mac:
    /// `joinRunningTake`): its file begins right then, and the edit puts it where it began. One
    /// that gets picture or sound its file has no track for goes on in a new file. Streams added
    /// on the way do not go live by themselves.
    fn join_running_take(&mut self, project: &Project) {
        let Some(session) = self.recording.as_ref().map(|r| r.session.clone()) else { return };
        if session.stop_time().is_some() {
            return;
        }
        // An output that was deleted: its file ends here and stays with the take
        let gone: Vec<Uuid> = self.recording.iter().flat_map(|r| r.sinks.iter().map(|(id, _)| *id)).filter(|id| project.kind(*id) != Some(NodeKind::FileRecorder)).collect();
        for id in gone {
            self.close_recorder(id, false);
        }
        for n in project.nodes.iter().filter(|n| n.kind == NodeKind::FileRecorder) {
            let Some(r) = self.recording.as_ref() else { return };
            if r.failed.contains(&n.id) || !self.outputs.contains_key(&n.id) {
                continue;
            }
            // What the output delivers now: a picture of this size (or none), and these sound tracks
            let size = (!project.inputs(n.id, Media::Video).is_empty()).then(|| n.output_size());
            let stems: Vec<Uuid> = n.mix.channels.iter().map(|c| c.source_id).collect();
            let tracks = crate::file_sink::track_ids(n.settings.file_recorder.audio_tracks, &stems);
            let existing = r.sinks.iter().find(|(id, _)| *id == n.id).map(|(_, s)| s.clone());
            if size.is_none() && tracks.is_empty() {
                // Nothing arrives any more: its file ends here and stays with the take. Wired up
                // again, the output goes on in a new one.
                if let Some(old) = existing {
                    old.end_at(session.elapsed(crate::clock::now()));
                    self.close_recorder(n.id, true);
                }
                continue;
            }
            // Its file goes on for as long as it is made for just that. A picture or a sound it
            // has no track for, one it has a track for but no longer gets, a picture of another
            // size, another set of separate tracks: the output goes on in a new file (`fits`).
            if existing.as_ref().is_some_and(|s| s.fits(size, &tracks)) {
                continue;
            }
            let folder_name = r.folder_name.clone();
            let Some(base) = crate::locations::resolve_folder(&n.settings.file_recorder) else {
                // Asking for a folder in the middle of a take would hold everything up: the
                // output is told to wait for one, once, and joins as soon as there is one.
                let name = n.name.clone();
                if self.recording.as_mut().is_some_and(|r| r.without_folder.insert(n.id)) {
                    self.notices.push(format!("{name}: {}", mc_model::i18n::tr("Wähle einen Ordner für deine Aufnahmen, um aufzunehmen.", "Choose a folder for your recordings to start recording.")));
                }
                continue;
            };
            let made = crate::encode::check(crate::encode::Needs::Recording).and_then(|_| make_file_sink(project, n, &base, &folder_name, &file_stamp(), &session));
            match made {
                Ok(sink) => {
                    // The place in the take is taken only now that the new file is ready (setting
                    // up its encoder takes a moment): so the old file and the new one meet without
                    // a gap, and the new one does not begin with a wait.
                    let now = session.elapsed(crate::clock::now());
                    if let Some(old) = existing {
                        old.end_at(now);
                        self.close_recorder(n.id, true);
                    }
                    sink.begin_at(now);
                    if let Some(rt) = self.outputs.get(&n.id) {
                        rt.sinks.lock().push(sink.clone() as Arc<dyn crate::output::Sink>);
                    }
                    let latency = output_latency(project, n.id);
                    if let Some(r) = self.recording.as_mut() {
                        r.sinks.push((n.id, sink));
                        r.max_latency = r.max_latency.max(latency);
                    }
                }
                Err(e) => {
                    if let Some(r) = self.recording.as_mut() {
                        r.failed.insert(n.id);
                    }
                    self.notices.push(format!("{}: {e:#}", n.name));
                }
            }
        }
    }

    /// Ends the file of an output while the take goes on; it is reported with the take's other
    /// files. `drain`: let its last sound arrive first (it is mixed a little behind real time).
    fn close_recorder(&mut self, id: Uuid, drain: bool) {
        let Some(r) = self.recording.as_mut() else { return };
        let Some(i) = r.sinks.iter().position(|(output, _)| *output == id) else { return };
        let (_, sink) = r.sinks.remove(i);
        let list = self.outputs.get(&id).map(|rt| rt.sinks.clone());
        let wait = if drain { r.max_latency + 0.35 } else { 0.0 };
        let spawned = std::thread::Builder::new().name("file-close".into()).spawn(move || {
            if wait > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(wait));
            }
            if let Some(list) = list {
                let p = Arc::as_ptr(&sink) as *const u8;
                list.lock().retain(|s| !std::ptr::eq(Arc::as_ptr(s) as *const u8, p));
            }
            sink.finish()
        });
        if let Ok(handle) = spawned {
            r.closing.push(handle);
        }
    }

    /// Is a file of this output being written right now? (Not for one whose file could not be
    /// started, or that waits for a folder: it is part of the take's project, but records nothing.)
    pub fn is_writing(&self, output: Uuid) -> bool {
        self.recording.as_ref().is_some_and(|r| r.sinks.iter().any(|(id, sink)| *id == output && sink.error().is_none()))
    }

    /// Looks whether a file of the running take broke off (a full disk, a drive pulled out, an
    /// encoder that gave up) and says so at once, in `notices` – each file once. Without this
    /// nothing told before the take was stopped. Called with every frame of the interface.
    pub fn check_recording(&mut self) {
        let Some(r) = self.recording.as_mut() else { return };
        for (_, sink) in &r.sinks {
            if r.broken.contains(&sink.path) {
                continue;
            }
            if let Some(error) = sink.error() {
                r.broken.insert(sink.path.clone());
                self.notices.push(format!("{}: {} – {error}", sink.output_name, mc_model::i18n::tr("die Aufnahme dieser Datei ist abgebrochen", "the recording of this file broke off")));
            }
        }
    }

    /// The files being written right now (for trials and displays): output, path, where in the
    /// take the file begins.
    pub fn recording_files(&self) -> Vec<(Uuid, std::path::PathBuf, f64)> {
        self.recording.iter().flat_map(|r| r.sinks.iter().map(|(id, s)| (*id, s.path.clone(), s.take_offset()))).collect()
    }

    /// „Nur während der Aufnahme“: sonst zeigt die Kamera den Platzhalter. With it the virtual
    /// microphone (Mac: `updateVirtualMicrophone`): the sound of the camera output is offered as
    /// a microphone, silent while the camera shows its standby picture. (The camera's pictures
    /// wait for their sound while a program listens: the microphone sees to that itself.)
    fn update_virtual_camera(&mut self) {
        let enabled = self.vcam.as_ref().is_some_and(|(_, only_recording, _)| !*only_recording || self.recording.is_some());
        match self.vmic_wanted {
            None => {
                self.vmic = None;
                self.vmic_failed = None;
            }
            Some(latency) => {
                if self.vmic.is_none() && self.vmic_failed.as_ref().is_none_or(|(_, at)| at.elapsed().as_secs() >= 5) {
                    let program = self.vcam.as_ref().and_then(|(id, _, sink)| self.outputs.get(id).map(|rt| (rt.program.clone(), sink.clone())));
                    if let Some((program, sink)) = program {
                        match crate::vmic::VirtualMicrophone::start(program, latency, sink) {
                            Ok(mic) => {
                                self.vmic = Some(mic);
                                self.vmic_failed = None;
                            }
                            Err(e) => {
                                eprintln!("Virtual microphone: {e:#}");
                                self.vmic_failed = Some((format!("{e:#}"), std::time::Instant::now()));
                            }
                        }
                    }
                }
                if let Some(mic) = &self.vmic {
                    // an effect added, the output moved along a chain: the same microphone goes on
                    mic.set_latency(latency);
                    mic.set_silent(!enabled);
                }
            }
        }
        if let Some((_, _, sink)) = &self.vcam {
            sink.set_enabled(enabled);
        }
    }

    /// The virtual microphone, if the project has a camera output that offers one: who uses it,
    /// or why it could not be offered.
    pub fn virtual_microphone(&self) -> Option<Result<crate::vmic::Use, String>> {
        self.vmic_wanted?;
        match (&self.vmic, &self.vmic_failed) {
            (Some(mic), _) => Some(Ok(mic.in_use())),
            (None, Some((error, _))) => Some(Err(error.clone())),
            (None, None) => None,
        }
    }

    /// Is a program listening to the virtual microphone right now?
    pub fn virtual_microphone_live(&self) -> bool {
        self.vmic.as_ref().is_some_and(|mic| mic.in_use() == crate::vmic::Use::Listening)
    }

    /// How long the camera holds its pictures back right now, in seconds (0: not at all).
    pub fn virtual_camera_delay(&self) -> f64 {
        self.vcam.as_ref().map_or(0.0, |(_, _, sink)| sink.delay())
    }

    /// The virtual camera, if there is a camera output: how it is being offered right now (None:
    /// not at all) and the last error.
    pub fn virtual_camera_status(&self) -> Option<(Option<crate::vcam::Backend>, Option<String>)> {
        self.vcam.as_ref().map(|(_, _, s)| (s.backend(), s.error()))
    }

    /// Gibt es eine Kamera-Ausgabe, und holt gerade eine App ihre Bilder ab?
    pub fn virtual_camera_in_use(&self) -> bool {
        self.vcam.as_ref().is_some_and(|(_, _, s)| s.in_use())
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.recording.as_ref().is_some_and(|r| r.session.is_paused())
    }

    /// Die laufende Aufnahme (gemeinsam für alle ihre Dateien).
    pub fn take_id(&self) -> Option<Uuid> {
        self.recording.as_ref().map(|r| r.session.take_id)
    }

    /// Window captures that are running, with the number of pictures each has delivered so far.
    /// A window only sends pictures while something in it changes – that is how the window being
    /// worked in is told apart (the desktop does not say which window a capture shows).
    pub fn captured_windows(&self) -> HashMap<Uuid, u64> {
        self.sources
            .iter()
            .filter(|(_, s)| s.kind == NodeKind::Window && *s.status.lock() == SourceStatus::Running)
            .map(|(id, s)| (*id, s.frames.load(std::sync::atomic::Ordering::Relaxed)))
            .collect()
    }

    /// A screen or window whose capture ended or was never chosen: ask the desktop again.
    pub fn start_source_again(&self, id: Uuid) {
        if let Some(s) = self.sources.get(&id) {
            s.start_again();
        }
    }

    /// A screen or window: forget which one it was, so the desktop's picker opens again – also
    /// while it is being captured. The capture ends here and starts afresh with the next `apply`.
    pub fn choose_source_again(&mut self, id: Uuid) {
        crate::platform::portal::tokens().remove(id);
        self.sources.remove(&id);
    }

    /// Dauer der laufenden Aufnahme ohne Pausen.
    pub fn recording_time(&self) -> Option<f64> {
        let r = self.recording.as_ref()?;
        Some(r.session.elapsed(crate::clock::now()))
    }

    pub fn toggle_pause(&mut self) {
        if let Some(r) = &self.recording {
            let now = crate::clock::now();
            if r.session.is_paused() {
                r.session.resume(now);
            } else {
                r.session.pause(now);
            }
        }
    }

    /// Stoppen: Sitzung beenden, Nachlauf des Tons abwarten, alle Dateien abschließen.
    pub fn stop_recording(&mut self) -> (Vec<crate::file_sink::RecordingResult>, Vec<String>) {
        match self.stop_recording_async() {
            Some(rx) => rx.recv().unwrap_or_default(),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// Wie `stop_recording`, aber ohne zu blockieren: das Ergebnis kommt über den Kanal.
    pub fn stop_recording_async(&mut self) -> Option<std::sync::mpsc::Receiver<(Vec<crate::file_sink::RecordingResult>, Vec<String>)>> {
        let r = self.recording.take()?;
        self.update_virtual_camera();
        r.session.stop(crate::clock::now());
        let sink_lists: Vec<_> = self.outputs.values().map(|rt| rt.sinks.clone()).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // Nachlauf: Ton bis zum Stoppzeitpunkt kommt erst nach der Mischpult-Latenz an.
            std::thread::sleep(std::time::Duration::from_secs_f64(r.max_latency + 0.35));
            for list in &sink_lists {
                list.lock().retain(|s| {
                    let p = Arc::as_ptr(s) as *const u8;
                    !r.sinks.iter().any(|(_, f)| std::ptr::eq(Arc::as_ptr(f) as *const u8, p)) && !r.streams.iter().any(|(_, f)| std::ptr::eq(Arc::as_ptr(f) as *const u8, p))
                });
            }
            for (_, s) in &r.streams {
                s.stop();
            }
            let handles: Vec<_> = r.sinks.into_iter().map(|(_, s)| std::thread::spawn(move || s.finish())).collect();
            // The files closed while the take went on belong to it, too
            let mut results: Vec<_> = handles.into_iter().chain(r.closing).filter_map(|h| h.join().ok()).collect();
            // A file begun during a pause and replaced (the second cable of its output) or
            // stopped before the take went on never got a picture or a sound: it is removed and
            // not counted among the recordings.
            results.retain(|file| {
                if file.holds_nothing() {
                    let _ = std::fs::remove_file(&file.path);
                    return false;
                }
                true
            });
            results.sort_by(|a, b| a.output_name.cmp(&b.output_name).then(a.take_offset.total_cmp(&b.take_offset)));
            let _ = tx.send((results, r.errors));
        });
        Some(rx)
    }

    /// Abhören: Mix einer Ausgabe auf die Kopfhörer (None = aus).
    pub fn set_monitor(&mut self, output: Option<Uuid>, project: &Project) {
        if self.monitor.as_ref().map(|m| m.0) == output {
            return;
        }
        self.monitor = None;
        if let Some(id) = output {
            if let (Some(rt), Some(_)) = (self.outputs.get(&id), project.node(id)) {
                let latency = crate::output::mixer_latency(project.chain_depth(id)) + effect_delay(project, id);
                match crate::monitor::Monitor::start(rt.program.clone(), latency) {
                    Ok(m) => self.monitor = Some((id, m)),
                    Err(e) => eprintln!("Abhören: {e:#}"),
                }
            }
        }
    }

    /// Zustand eines laufenden Streams (für das „LIVE“-Abzeichen).
    pub fn stream_status(&self, id: Uuid) -> Option<crate::stream_sink::StreamStatus> {
        self.recording.as_ref()?.streams.iter().find(|(s, _)| *s == id).map(|(_, s)| s.status.lock().clone())
    }

    pub fn monitored(&self) -> Option<Uuid> {
        self.monitor.as_ref().map(|m| m.0)
    }

    pub fn output(&self, id: Uuid) -> Option<&OutputRuntime> {
        self.outputs.get(&id)
    }

    pub fn status(&self, id: Uuid) -> Option<SourceStatus> {
        self.sources.get(&id).map(|s| s.status.lock().clone())
    }

    pub fn frame_count(&self, id: Uuid) -> u64 {
        self.sources.get(&id).map(|s| s.frames.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0)
    }
}

/// The outputs whose pictures the output `n` shows and can keep step with: those of its picture
/// inputs that are outputs – directly or behind picture effects, which pass on every picture they
/// get – and whose frame rate is a whole multiple or fraction of its own.
fn followed(project: &Project, n: &mc_model::Node) -> Vec<crate::output::Follow> {
    let mut all: Vec<crate::output::Follow> = Vec::new();
    for input in project.inputs(n.id, Media::Video) {
        let mut id = input;
        for _ in 0..32 {
            let Some(node) = project.node(id) else { break };
            if has_output_runtime(node.kind) {
                if let Some(f) = crate::output::Follow::new(input, n.output_frame_rate(), node.output_frame_rate()) {
                    if !all.iter().any(|a| a.hub == f.hub) {
                        all.push(f);
                    }
                }
                break;
            }
            if !crate::effects::is_runtime_effect(node.kind) {
                break;
            }
            let Some(before) = project.inputs(id, Media::Video).first().copied() else { break };
            id = before;
        }
    }
    all
}

/// Größte Summe der Effektverzögerungen auf einem Weg in den Node (ohne ihn selbst) – dazu zählt
/// auch, wie weit der Ton einer Quelle vorgezogen ist (negative Audio-Verzögerung).
pub fn effect_delay(project: &Project, id: Uuid) -> f64 {
    // `path`: the nodes on the way here. A project file can hold cables in a circle (wiring by hand
    // refuses them, loading does not look): without this every round doubled the work.
    // `known`: what is found already, so that no way is walked twice.
    fn walk(p: &Project, id: Uuid, path: &mut Vec<Uuid>, known: &mut HashMap<Uuid, f64>) -> f64 {
        if let Some(found) = known.get(&id) {
            return *found;
        }
        if path.len() > 32 || path.contains(&id) {
            return 0.0;
        }
        path.push(id);
        let longest = p
            .connections
            .iter()
            .filter(|c| c.to == id && c.media == Media::Audio)
            .filter(|c| p.kind(c.from).is_some_and(|k| k != NodeKind::Guest))
            .map(|c| {
                let own = match p.node(c.from) {
                    Some(n) if n.kind == NodeKind::VoiceCleanup => crate::voice::DELAY,
                    // Sound moved earlier is written ahead of real time, like an effect with a
                    // delay of its own: whatever reads it waits that much longer. (Without this a
                    // microphone set to −200 ms was read before its sound was there: silence.)
                    Some(n) => n.sound_advance(),
                    None => 0.0,
                };
                own + walk(p, c.from, path, known)
            })
            .fold(0.0, f64::max);
        path.pop();
        known.insert(id, longest);
        longest
    }
    walk(project, id, &mut Vec::new(), &mut HashMap::new())
}

impl Engine {
    /// The sound a source captures, as it lands on the timeline (sync check).
    pub fn source_timeline(&self, id: Uuid) -> Option<Arc<crate::audio_timeline::AudioTimeline>> {
        self.sources.get(&id).and_then(|s| s.timeline.clone())
    }

    /// The sound a node produces: a source's, an effect's or an output's mix.
    pub fn timeline(&self, id: Uuid) -> Option<Arc<crate::audio_timeline::AudioTimeline>> {
        self.timelines.get(id)
    }

    /// "Check Sync …": measure the picture of the node `picture` against the sound of the source
    /// `sound` (see `live_sync`). None if that source captures no sound right now.
    pub fn start_sync_check(&self, picture: Option<Uuid>, sound: Uuid, signals: crate::live_sync::Signals, also_listening: &[Uuid]) -> Option<crate::live_sync::SyncCheck> {
        let subjects = crate::live_sync::Subjects {
            picture,
            sound: self.source_timeline(sound)?,
            also_listening: also_listening.iter().filter_map(|id| self.timeline(*id)).collect(),
        };
        Some(crate::live_sync::SyncCheck::start(self.gpu.clone(), self.hubs.clone(), subjects, signals))
    }

    /// Der Gast hinter einem Gast-Node (Einladung, Zustand).
    pub fn guest(&self, id: Uuid) -> Option<&crate::guest::GuestRuntime> {
        self.guests.get(&id).map(|(g, _)| g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::Follow;

    fn connect(p: &mut Project, from: Uuid, to: Uuid) {
        p.connect(from, to, Media::Video).unwrap();
    }

    #[test]
    fn an_output_follows_the_output_it_shows() {
        let mut p = Project::new("Test");
        let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
        let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
        connect(&mut p, camera, file);
        connect(&mut p, file, stream);
        // a source is no output to keep step with
        assert_eq!(followed(&p, p.node(file).unwrap()), vec![]);
        assert_eq!(followed(&p, p.node(stream).unwrap()), vec![Follow { hub: file, step: 1, times: 1 }]);

        // twice as fast as what it shows
        p.node_mut(stream).unwrap().settings.stream.frame_rate = 60;
        assert_eq!(followed(&p, p.node(stream).unwrap()), vec![Follow { hub: file, step: 1, times: 2 }]);
        // no common step
        p.node_mut(file).unwrap().settings.file_recorder.frame_rate = 25;
        assert_eq!(followed(&p, p.node(stream).unwrap()), vec![]);
    }

    #[test]
    fn a_recording_follows_the_compositing_it_shows() {
        let mut p = Project::new("Test");
        let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
        let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
        let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
        connect(&mut p, camera, compositing);
        connect(&mut p, compositing, file);
        connect(&mut p, compositing, stream);
        assert!(has_output_runtime(NodeKind::Compositing));
        assert_eq!(followed(&p, p.node(compositing).unwrap()), vec![]);
        assert_eq!(followed(&p, p.node(file).unwrap()), vec![Follow { hub: compositing, step: 1, times: 1 }]);
        // a compositing drawn twice as fast as the stream that takes it
        p.node_mut(compositing).unwrap().settings.compositing.frame_rate = 60;
        assert_eq!(followed(&p, p.node(stream).unwrap()), vec![Follow { hub: compositing, step: 2, times: 1 }]);
    }

    #[test]
    fn sound_moved_earlier_makes_its_readers_wait() {
        let mut p = Project::new("Test");
        let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
        let voice = p.add_node(NodeKind::VoiceCleanup, None, [0.0, 0.0]);
        let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        p.connect(microphone, file, Media::Audio).unwrap();
        assert_eq!(effect_delay(&p, file), 0.0);
        p.node_mut(microphone).unwrap().settings.microphone.sync_offset_ms = 80.0;
        assert_eq!(effect_delay(&p, file), 0.0, "a delay needs no wait");
        p.node_mut(microphone).unwrap().settings.microphone.sync_offset_ms = -150.0;
        assert!((effect_delay(&p, file) - 0.15).abs() < 1e-9);
        // behind an effect, on top of the effect's own delay
        p.insert(voice, microphone, Media::Audio);
        assert!((effect_delay(&p, file) - 0.15 - crate::voice::DELAY).abs() < 1e-9);
        assert!((effect_delay(&p, voice) - 0.15).abs() < 1e-9, "the effect reads that much later too");
        // switched off, it delivers nothing to wait for
        p.node_mut(microphone).unwrap().set_off(true);
        assert!((effect_delay(&p, file) - crate::voice::DELAY).abs() < 1e-9);
    }

    #[test]
    fn behind_an_effect_the_effect_is_what_delivers() {
        let mut p = Project::new("Test");
        let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
        let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let mirror = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
        let second = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        connect(&mut p, camera, file);
        connect(&mut p, file, mirror);
        connect(&mut p, mirror, second);
        assert_eq!(followed(&p, p.node(second).unwrap()), vec![Follow { hub: mirror, step: 1, times: 1 }]);

        // an effect on a camera leads to no output
        let other = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
        let third = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        connect(&mut p, camera, other);
        connect(&mut p, other, third);
        assert_eq!(followed(&p, p.node(third).unwrap()), vec![]);
    }

    #[test]
    fn an_output_showing_several_outputs_follows_each() {
        let mut p = Project::new("Test");
        let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
        let first = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let second = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let odd = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        let both = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
        p.node_mut(second).unwrap().settings.file_recorder.frame_rate = 60;
        p.node_mut(odd).unwrap().settings.file_recorder.frame_rate = 25;
        for out in [first, second, odd] {
            connect(&mut p, camera, out);
            connect(&mut p, out, both);
        }
        // a camera next to them changes nothing; the one without a common step is left to itself
        connect(&mut p, camera, both);
        assert_eq!(
            followed(&p, p.node(both).unwrap()),
            vec![Follow { hub: first, step: 1, times: 1 }, Follow { hub: second, step: 2, times: 1 }]
        );
    }
}
