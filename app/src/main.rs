//! Multicorder for Linux. Built like the Mac app: canvas with nodes and cables, library,
//! inspector, live panel with arrangement and mixer; edit and export next to it.

mod app;
mod canvas;
mod compact;
mod desktop;
mod dialogs;
mod editor;
mod export_view;
mod hotkeys;
mod idle;
mod inspector;
mod flash_overlay;
mod library;
mod live;
mod program;
mod script;
mod smart_cut;
mod snapshot;
mod sync_check;
mod textures;
mod theme;
mod tray;
mod vcam;
mod widgets;

use eframe::egui;
use std::path::PathBuf;

/// The identifier of the app on the desktop: window class, `.desktop` file, D-Bus.
pub const APP_ID: &str = "com.syborgstudios.multicorder";

/// What the command line asked for besides the normal start.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    /// Start with an example project of test signals; the saved working copy is neither read nor
    /// written (for trying things out and for pictures of the app).
    pub demo: bool,
    /// Steps to carry out by itself (`--script`, see `script.rs`); `--screenshot FILE` is short
    /// for "wait a moment, save a picture of the window, quit".
    pub script: Option<std::collections::VecDeque<script::Step>>,
    /// Open in this area: `edit` or `export` (default: recording).
    pub mode: Option<String>,
    /// Window size in points, `1440x900`.
    pub size: Option<[f32; 2]>,
}

fn usage() {
    println!(
        "Multicorder {version}\n\n\
         Usage: multicorder [options]\n\n\
         \x20 --selftest            record test picture and test tone to a file and measure A/V sync\n\
         \x20 --selftest-sync       “Check Sync” on test picture and test tone: must come out at 0 ms\n\
         \x20 --selftest-sync-click “Check Sync”, sound only: clicks from the speakers into a microphone\n\
         \x20                       (--microphone NAME, --also NAME: a further microphone,\n\
         \x20                       --advance MS: sound moved earlier, into a mix)\n\
         \x20 --demo                start with an example project of test signals (nothing is saved)\n\
         \x20 --mode edit|export    open in the edit or export area\n\
         \x20 --window-size WxH     size of the main window, e.g. 1440x900\n\
         \x20 --screenshot FILE     save a picture of the main window as PNG and quit\n\
         \x20 --script STEPS        drive the app: \"record; wait 3; stop; idle; cut; idle; export; idle; quit\"\n\
         \x20 --version, --help\n\n\
         Environment:\n\
         \x20 MULTICORDER_LANG=en|de             language of the interface\n\
         \x20 MULTICORDER_AUDIO=pulse|pipewire   how sound is captured and played\n\
         \x20 MULTICORDER_SYNC_SPEAKER=DEVICE    the output “Check Sync” clicks on\n\
         \x20 MULTICORDER_RECORDINGS=FOLDER      record here and ask for no folder (scripts, trial runs)\n\
         \x20 MULTICORDER_TIMING=1               print how evenly outputs and interface draw\n\
         \x20 MULTICORDER_H264_ENCODER=x264enc   use this encoder instead of the graphics card's\n\
         \x20 WGPU_BACKEND=vulkan|gl             graphics API",
        version = env!("CARGO_PKG_VERSION")
    );
}

fn value_of(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn parse_size(text: &str) -> Option<[f32; 2]> {
    let (w, h) = text.split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    (w >= 320.0 && h >= 240.0).then_some([w, h])
}

/// A panic ends the program. What it said goes to the terminal – which a program started from
/// the launcher does not have – and, so that such an end leaves a trace, with where it happened
/// into `~/.local/state/multicorder/crash.log`.
fn note_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let entry = format!(
            "Multicorder {} – {}\n{info}\n{}\n\n",
            env!("CARGO_PKG_VERSION"),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            std::backtrace::Backtrace::force_capture()
        );
        let folder = mc_engine::platform::state_dir();
        let _ = std::fs::create_dir_all(&folder);
        if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("crash.log")) {
            let _ = std::io::Write::write_all(&mut log, entry.as_bytes());
        }
        usual(info);
    }));
}

fn main() -> anyhow::Result<()> {
    note_panics();
    desktop::detect_language();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--help") || has("-h") {
        usage();
        return Ok(());
    }
    if has("--version") {
        println!(
            "Multicorder {}\n\
             Copyright (C) 2026 Simon Meyborg\n\
             License GPL-3.0-or-later: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
             This is free software: you are free to change and redistribute it.\n\
             There is NO WARRANTY, to the extent permitted by law.",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if has("--selftest") {
        return selftest();
    }
    if has("--selftest-sync") || has("--selftest-sync-click") {
        return selftest_sync(&args);
    }
    let script = match (value_of(&args, "--script"), value_of(&args, "--screenshot")) {
        (Some(text), _) => Some(script::parse(&text).map_err(|e| anyhow::anyhow!("--script: {e}"))?),
        (None, Some(file)) => Some([script::Step::Wait(2.5), script::Step::Shot(PathBuf::from(file)), script::Step::Quit].into()),
        (None, None) => None,
    };
    let launch = Launch {
        demo: has("--demo"),
        script,
        mode: value_of(&args, "--mode"),
        size: value_of(&args, "--window-size").as_deref().and_then(parse_size),
    };
    // Engine and interface draw with the same graphics device: previews need no copy.
    use mc_engine::gpu::{self, Gpu};
    let wanted = gpu::backends_from_env();
    let vulkan = if wanted.is_none_or(|b| b.contains(wgpu::Backends::VULKAN)) { Gpu::with_backends(wgpu::Backends::VULKAN).ok() } else { None };
    // Without Vulkan it is OpenGL, and that does not come up on a Wayland window (a limitation of
    // the graphics library) but does on X11: use XWayland then. Decided here, before any other
    // thread exists that might read the environment.
    if vulkan.is_none() && mc_engine::platform::is_wayland() {
        if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) {
            eprintln!("No Vulkan on this machine: drawing with OpenGL through XWayland.");
            std::env::remove_var("WAYLAND_DISPLAY");
        } else {
            eprintln!("No Vulkan on this machine. Multicorder then needs XWayland for OpenGL, or a software Vulkan driver (vulkan-swrast).");
        }
    }
    // Before anything talks to a portal
    desktop::register_with_portals();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Multicorder")
        .with_app_id(APP_ID)
        .with_inner_size(launch.size.unwrap_or([1280.0, 820.0]))
        .with_min_inner_size([900.0, 560.0]);
    // X11 takes the window icon from the program; Wayland from the installed desktop entry.
    if let Ok(icon) = image::load_from_memory(include_bytes!("../../packaging/icons/256.png")) {
        let icon = icon.to_rgba8();
        let (width, height) = icon.dimensions();
        viewport = viewport.with_icon(egui::IconData { rgba: icon.into_raw(), width, height });
    }
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };

    match vulkan {
        // Vulkan: the engine's device, handed to the interface
        Some(gpu) => {
            let engine = mc_engine::engine::Engine::with_gpu(gpu.clone())?;
            options.wgpu_options.wgpu_setup = egui_wgpu::WgpuSetup::Existing(egui_wgpu::WgpuSetupExisting {
                instance: gpu.instance.clone().expect("the engine's own instance"),
                adapter: gpu.adapter.clone(),
                device: gpu.device.clone(),
                queue: gpu.queue.clone(),
            });
            eframe::run_native(APP_ID, options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, engine, launch))))).map_err(|e| anyhow::anyhow!("{e}"))
        }
        // No Vulkan: OpenGL binds a device to the window it draws into, so the interface creates
        // it together with its window and the engine is built on that.
        None => {
            options.wgpu_options.wgpu_setup = egui_wgpu::WgpuSetup::CreateNew(egui_wgpu::WgpuSetupCreateNew {
                instance_descriptor: wgpu::InstanceDescriptor { backends: wanted.unwrap_or(wgpu::Backends::GL), ..Default::default() },
                power_preference: gpu::power_preference(),
                native_adapter_selector: None,
                device_descriptor: std::sync::Arc::new(gpu::device_descriptor),
                trace_path: None,
            });
            eframe::run_native(
                APP_ID,
                options,
                Box::new(move |cc| {
                    let state = cc.wgpu_render_state.as_ref().ok_or("no graphics device")?;
                    let gpu = Gpu::from_parts(state.adapter.clone(), state.device.clone(), state.queue.clone());
                    let engine = mc_engine::engine::Engine::with_gpu(gpu)?;
                    Ok(Box::new(app::App::new(cc, engine, launch)))
                }),
            )
            .map_err(|e| anyhow::anyhow!("{e}"))
        }
    }
}

/// `--selftest` (as on the Mac): record test picture and test tone (flash and beep every second)
/// with a pause into a file and measure the offset between picture and sound. The report goes to
/// the terminal and to `multicorder-selftest.txt` in the temporary folder; so does the recording.
fn selftest() -> anyhow::Result<()> {
    use mc_model::{Media, NodeKind, Project};
    use std::time::Duration;
    use mc_model::i18n::tr;
    let mut report = String::new();
    let mut engine = mc_engine::engine::Engine::new()?;
    report += &format!("Graphics: {}\n", engine.gpu.description());
    report += &format!("H.264 encoder: {}\n", mc_engine::encode::video_encoder(mc_model::settings::VideoCodec::H264).unwrap_or("none"));
    report += &format!("AAC encoder: {}\n", mc_engine::encode::aac_encoder().unwrap_or("none"));
    use mc_engine::encode::{missing, Needs};
    for (what, needs) in [("recording", Needs::Recording), ("capture", Needs::Capture), ("streaming", Needs::Streaming), ("guests", Needs::Guests)] {
        let list = missing(needs);
        if !list.is_empty() {
            report += &format!("Missing for {what}: {}\n", list.join(", "));
        }
    }
    if !missing(Needs::Recording).is_empty() {
        print!("{report}");
        anyhow::bail!("the recording test cannot run without these plugins");
    }
    let folder = std::env::temp_dir().join("multicorder-selftest");
    let mut p = Project::new(tr("Selbsttest", "Selftest"));
    let pattern = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.node_mut(file).unwrap().settings.file_recorder.folder = Some(folder.to_string_lossy().into_owned());
    p.connect(pattern, file, Media::Video).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    p.connect(tone, file, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    engine.apply(&p);
    std::thread::sleep(Duration::from_secs(1));
    engine.start_recording(&p)?;
    std::thread::sleep(Duration::from_secs(3));
    engine.toggle_pause();
    std::thread::sleep(Duration::from_secs(2));
    engine.toggle_pause();
    std::thread::sleep(Duration::from_secs(3));
    let (results, errors) = engine.stop_recording();
    // What makes the test fail: scripts and installers go by the exit status
    let mut failed = !errors.is_empty() || results.is_empty();
    if results.is_empty() {
        report += "Error: no file was recorded\n";
    }
    for e in &errors {
        report += &format!("Error: {e}\n");
    }
    for r in &results {
        report += &format!("{} ({:.2} s, {} dropped)\n", r.path.display(), r.duration, r.dropped_frames);
        // The output draws 30 pictures a second if the machine keeps up. Where it does not, the
        // recording stays in sync but stutters – and an older graphics driver is a usual reason.
        let expected = (r.duration * 30.0).round() as u64;
        if r.video_frames + 2 < expected {
            report += &format!("Pictures: {} of {expected} – the machine does not keep up with 30 a second", r.video_frames);
            if engine.gpu.description().contains("Vulkan") {
                report += "; try OpenGL: WGPU_BACKEND=gl multicorder --selftest";
            }
            report += "\n";
        } else {
            report += &format!("Pictures: {} of {expected}\n", r.video_frames);
        }
        if let Some(e) = &r.error {
            report += &format!("Error: {e}\n");
            failed = true;
        }
        match mc_engine::sync_check::run(&r.path) {
            Ok(text) => report += &text,
            Err(e) => {
                report += &format!("Measuring: {e:#}\n");
                failed = true;
            }
        }
    }
    let path = std::env::temp_dir().join("multicorder-selftest.txt");
    let _ = std::fs::write(&path, &report);
    print!("{report}");
    println!("→ {}", path.display());
    if failed {
        anyhow::bail!("the selftest did not pass (see the lines above)");
    }
    Ok(())
}

/// Checks of "Check Sync …" without a window (Mac: `SyncSelfTest.swift`):
/// - `--selftest-sync`: test pattern flashes and test tone beeps (nothing visible or audible) –
///   the whole measuring path must come out at 0 ms.
/// - `--selftest-sync-click`: clicks from the output into a microphone, no flashes (audible) –
///   how late a microphone hears a click that was due at a known moment. `--microphone NAME`
///   picks one (a device name, part of it, or a device id such as a monitor source);
///   `--advance MS` moves its sound earlier and listens to an output's mix of it as well: the
///   click must still get there.
/// Never saves anything; prints `SYNCTEST …` lines.
fn selftest_sync(args: &[String]) -> anyhow::Result<()> {
    use mc_engine::live_sync::{Phase, Signals};
    use mc_engine::sources::SourceStatus;
    use mc_engine::sync_analysis::SyncCheckOutcome;
    use mc_model::{Media, NodeKind, Project};
    use std::time::Duration;
    let clicks = args.iter().any(|a| a == "--selftest-sync-click");
    let mut engine = mc_engine::engine::Engine::new()?;
    let mut p = Project::new("Sync Self Test");
    let mut also = Vec::new();
    let (signals, picture, sound, mix) = if clicks {
        let sound = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
        let listed = mc_engine::devices::scan();
        let named = |name: &String| {
            listed
                .microphones
                .iter()
                .find(|d| d.name.to_lowercase().contains(&name.to_lowercase()) || d.id == *name)
                .cloned()
                // not in the list (the monitor of an output, say): taken as a device id
                .unwrap_or_else(|| mc_model::settings::DeviceRef { id: name.clone(), name: name.clone() })
        };
        let device = value_of(args, "--microphone").as_ref().map(named).or(listed.default_microphone.clone());
        // `--also NAME`: a further microphone hears the same clicks
        if let Some(device) = value_of(args, "--also").as_ref().map(named) {
            let other = p.add_node(NodeKind::Microphone, Some(&format!("{} (also)", device.name)), [0.0, 0.0]);
            p.node_mut(other).unwrap().settings.microphone.device = Some(device);
            also.push(other);
        }
        let node = p.node_mut(sound).unwrap();
        node.name = device.as_ref().map_or("Microphone".to_string(), |d| d.name.clone());
        node.settings.microphone.device = device;
        let mut mix = None;
        if let Some(advance) = value_of(args, "--advance").and_then(|v| v.parse::<f64>().ok()) {
            node.settings.microphone.sync_offset_ms = -advance;
            let output = p.add_node(NodeKind::FileRecorder, Some("Mix"), [0.0, 0.0]);
            p.connect(sound, output, Media::Audio).map_err(|e| anyhow::anyhow!("{e:?}"))?;
            mix = Some(output);
        }
        (Signals::SpeakerOnly, None, sound, mix)
    } else {
        let picture = p.add_node(NodeKind::TestPattern, Some("Pattern"), [0.0, 0.0]);
        let sound = p.add_node(NodeKind::TestTone, Some("Tone"), [0.0, 0.0]);
        (Signals::TestSignals, Some(picture), sound, None)
    };
    // (the further microphone starts a moment later, as a capture of its own)
    let mut first = p.clone();
    first.nodes.retain(|n| !also.contains(&n.id));
    engine.apply(&first);
    std::thread::sleep(Duration::from_millis(730));
    engine.apply(&p);
    let name = |id| p.node(id).map(|n| n.name.clone()).unwrap_or_default();
    println!("SYNCTEST mode {signals:?}, microphone {}, camera {}", name(sound), picture.map_or("-".into(), name));
    for _ in 0..100 {
        if picture.iter().chain([&sound]).all(|id| engine.status(*id) == Some(SourceStatus::Running)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(1500));
    also.extend(mix);
    let Some(check) = engine.start_sync_check(picture, sound, signals, &also) else {
        anyhow::bail!("SYNCTEST FAILED: no sound from {} ({:?})", name(sound), engine.status(sound));
    };
    if let Some(speaker) = &check.speaker {
        println!("SYNCTEST clicks on {}", speaker.name);
    }
    while check.is_running() {
        std::thread::sleep(Duration::from_millis(100));
    }
    let details = check.details();
    let list = |values: &[Option<f64>]| values.iter().map(|v| v.map_or("–".to_string(), |v| format!("{:+.1}", v * 1000.0))).collect::<Vec<_>>().join(" ");
    println!("SYNCTEST picture ms: {}", list(&details.picture_delays));
    println!("SYNCTEST sound ms: {}", list(&details.sound_delays));
    for (id, delays) in also.iter().zip(&details.extra_sound_delays) {
        println!("SYNCTEST also {} ms: {}", name(*id), list(delays));
    }
    if let Some(problem) = &details.problem {
        println!("SYNCTEST no clicks: {problem}");
    }
    if picture.is_some() {
        println!("SYNCTEST {} camera frames", details.luma.len());
    }
    let heard = |delays: &[Option<f64>]| delays.iter().flatten().count();
    match check.phase() {
        Phase::Finished(SyncCheckOutcome::Measured(m)) => {
            println!("SYNCTEST sound behind picture {:+.1} ms, spread {:.1} ms, {} flashes", m.sound_behind_picture * 1000.0, m.spread * 1000.0, m.count);
            // test signals are exact to the sample
            anyhow::ensure!(m.sound_behind_picture.abs() < 0.002 && m.count == mc_engine::live_sync::FLASH_COUNT, "SYNCTEST FAILED: the test signals must come out at 0 ms on every flash");
        }
        Phase::Finished(SyncCheckOutcome::Failed(f)) if !clicks => anyhow::bail!("SYNCTEST FAILED: {f:?}"),
        _ => {
            // Sound only: nothing to compare with; what counts is that the clicks were heard
            let all = mc_engine::live_sync::FLASH_COUNT;
            anyhow::ensure!(heard(&details.sound_delays) == all, "SYNCTEST FAILED: {} of {all} clicks heard", heard(&details.sound_delays));
            for (id, delays) in also.iter().zip(&details.extra_sound_delays) {
                anyhow::ensure!(heard(delays) == all, "SYNCTEST FAILED: {} of {all} clicks in {}", heard(delays), name(*id));
            }
        }
    }
    println!("SYNCTEST PASSED");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_sizes_are_read() {
        assert_eq!(parse_size("1440x900"), Some([1440.0, 900.0]));
        assert_eq!(parse_size("1280X720"), Some([1280.0, 720.0]));
        assert_eq!(parse_size("10x10"), None);
        assert_eq!(parse_size("wide"), None);
    }
}
