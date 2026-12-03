//! `--script`: drive the app the way its buttons do, for automated checks and for pictures of
//! every state (Mac: `--store-shot`, `--editor-shot`, the self-tests).
//!
//! Steps are separated by semicolons:
//!
//! ```text
//! wait 2; record; wait 3; pause; wait 1; pause; stop; idle; shot take.png;
//! cut; idle; shot edit.png; export hevc; idle; mode export; shot export.png; quit
//! ```
//!
//! `idle` waits until nothing is in progress any more (files being closed, a take being put on
//! the timeline, an export). What happens is printed, one line per step.
//!
//! All steps: `wait SECONDS`, `idle`, `record`, `pause`, `stop`, `discard`, `restart`,
//! `shot FILE.png`, `mode record|edit|export`, `cut`, `export [h264|hevc|aac|wav]`,
//! `template camera|screen|podcast|multicam|meeting`, `add KIND`, `select KIND`, `choose` (ask the
//! desktop again for the selected screen or window), `delete` (the selected node),
//! `connect KIND KIND` (the first node of one kind to the first of the other, picture and sound
//! as far as they fit), `rearrange`, `live KIND` (show that node in the live panel), `bring` (the
//! first guest into the picture), `send KIND` (the first compositing to a new node of that kind),
//! `layout single|side-by-side|pip|grid|presentation`, `compact [off]`, `shortcuts [off]`,
//! `enlarge [off]`, `status`, `quit`. `KIND` is a node kind such as `screen`, `window`, `camera`,
//! `guest`, `compositing`, `filerecorder`, `stream`, `virtualcamera`.
//! `power KIND [off|on]` switches the first node of a kind off or on (a source stops, an effect is
//! bypassed), `sync` opens "Check Sync …", `sync KIND KIND` runs it on the first nodes of these
//! kinds as picture and sound (`idle` waits for the result, which is printed), `delay MS` sets the
//! audio delay of the selected microphone or system audio.
//! `folder PATH` chooses the recordings folder as the dialog's answer would, `folder none`
//! forgets it. A script opens no dialogs of the desktop – nobody would answer them – unless it
//! says `dialogs on` (a test desktop whose dialogs are answered for it); `idle` then waits for
//! the answer too. `open`, `saveas`, `import`, `showrecordings` and `choosefolder` do what the
//! menu entries "Open …", "Save As …", "Import …", "Show Recordings in File Manager" and
//! "Choose Recordings Folder …" do, `export` what the Export button does.
//! `microphone [off]` offers the sound of the first virtual camera output as a microphone, or
//! stops offering it.
//! `snapshot [KIND]` saves the program picture of the live panel's output (or of the first node of
//! a kind) as the camera button does – `idle` waits until the file is written, which is printed;
//! `mirror [off]` mirrors the live panel's preview of the first virtual camera or not;
//! `voice CAMERA MICROPHONE|none` gives the CAMERA-th camera the MICROPHONE-th microphone (both
//! counted from 1) as the voice of the person in it; `smartcut off|window-speaker|
//! window-everyone|window|speaker|speaker-everyone` chooses Smart Cut for the live panel's
//! output; `layer N` selects the N-th picture of that output's arrangement, as a click on it would.
//! `roughcut TEMPLATE` does what "Smart Cut …" in the edit does with that template (names as for
//! `smartcut`) and prints the scenes; `drag X1 Y1 X2 Y2` presses the pointer at one place, moves
//! it to another and lets go; `scroll X Y DY` turns the wheel over a place (DY points; negative:
//! further down the list).
//! `click X Y`, `doubleclick X Y` and `rightclick X Y` press a pointer button at a place in the
//! window (in points, as in a picture taken with `shot`): what buttons and menus do is then really
//! their doing. `key COMBINATION` presses a key (`key ctrl+shift+s`, `key space`, `key left`),
//! `drop FILE` drops a file onto the window as from the file manager.
//! `newproject [TEMPLATE]` does what File → "New Project …" (or "New from Template") does: it asks
//! for the name; `type TEXT` then types into the field that has the keyboard, `key enter` creates
//! the project, `key escape` leaves it. (`template T` starts over from a template under the
//! untitled name, without asking.) `connect KIND#N KIND#M` connects the N-th node of one kind to
//! the M-th of the other (from 1) – as to a second file output that joins a running take.
//! `normalize [loudness|peak] [TARGET] [each|together]` sets "Normalize Audio …" in the edit to
//! that and presses its button – `idle` waits for the measuring, and what came of it is printed.
//! `status` also lists the files being written and every clip of the edit.

use crate::app::{App, Mode, Selection};
use eframe::egui;
use mc_engine::export::ExportFormat;
use mc_model::composition::LayoutPreset;
use mc_model::NodeKind;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(f64),
    Resolution(mc_model::settings::OutputResolution),
    Idle,
    Record,
    Pause,
    Stop,
    /// Discard the running take (and record again)
    Discard(bool),
    Shot(PathBuf),
    Mode(Mode),
    /// Put the last take on the timeline ("Cut Now")
    Cut,
    Export(ExportFormat),
    /// Select the first node of a kind (its settings show in the inspector)
    Select(NodeKind),
    Add(NodeKind),
    /// Ask the desktop again which screen or window the selected node shows
    Choose,
    /// Remove the selected node
    Delete,
    /// Connect the first node of one kind to the first of another, as dragging a cable would
    Connect(NodeKind, NodeKind),
    /// The same for the N-th node of one kind and the M-th of another (from 1)
    ConnectNth((NodeKind, usize), (NodeKind, usize)),
    /// File → "New Project …" (with a template: "New from Template"): the question for its name
    NewProject(Option<mc_model::templates::Template>),
    /// Type text into whatever has the keyboard
    Type(String),
    /// "Normalize Audio …" in the edit: set to this, and "Normalize" pressed
    Normalize(mc_model::normalize::AudioNormalization),
    /// "Rearrange Nodes"
    Rearrange,
    /// Show the first node of a kind in the live panel
    Live(NodeKind),
    /// "Bring into the Picture" for the first guest
    Bring,
    /// "Send To": the first compositing to a new node of this kind
    Send(NodeKind),
    /// Press and release a pointer button at a place in the window (true: the secondary button)
    Click([f32; 2], bool),
    /// The same twice in quick succession
    DoubleClick([f32; 2]),
    /// The power button of the first node of a kind (true: on)
    Power(NodeKind, bool),
    /// "Check Sync …": open it; with a picture and a sound source, measure these right away
    Sync(Option<(NodeKind, NodeKind)>),
    /// The audio delay of the selected microphone or system audio, in milliseconds
    Delay(f64),
    /// Choose this folder for recordings, as the dialog would; `None`: forget the chosen one
    Folder(Option<PathBuf>),
    /// The virtual microphone of the first virtual camera output on or off
    Microphone(bool),
    /// A snapshot of the program picture: of the live panel's output, or the first node of a kind
    Snapshot(Option<NodeKind>),
    /// The mirrored preview of the first virtual camera on or off
    Mirror(bool),
    /// The N-th camera gets the M-th microphone as its person's voice (from 1; `None`: none)
    Voice(usize, Option<usize>),
    /// Smart Cut of the live panel's output: off, or a template
    SmartCut(Option<mc_model::composition::AutomationTemplate>),
    /// Select the N-th picture (from 1) of the live output's arrangement
    Layer(usize),
    /// "Smart Cut …" in the edit with this template: "Create Rough Cut"
    RoughCut(mc_model::composition::AutomationTemplate),
    /// Press the pointer at one place, move it to another, let go
    Drag([f32; 4]),
    /// Turn the wheel over a place: x, y, and how far (points; negative: down the list)
    Scroll([f32; 3]),
    /// The script may open dialogs of the desktop (something answers them)
    Dialogs(bool),
    /// Press a key with its modifiers
    Key(egui::Modifiers, egui::Key),
    /// Drop a file onto the window
    Drop(PathBuf),
    /// A menu entry that opens a dialog
    Menu(MenuEntry),
    Layout(LayoutPreset),
    /// Mini control on or off
    Compact(bool),
    Shortcuts(bool),
    /// Program picture across the whole window on or off
    Enlarge(bool),
    /// Print what the app sees of its surroundings: sources, idle time, sleep lock, camera
    Status,
    /// Start over from a template
    Template(mc_model::templates::Template),
    Quit,
}

/// What a hand would do in one frame, handed to the interface in its place.
#[derive(Default)]
pub struct Injected {
    pub events: Vec<egui::Event>,
    /// The modifier keys held in this frame (`None`: as they really are)
    pub modifiers: Option<egui::Modifiers>,
    /// Files dropped onto the window
    pub dropped: Vec<PathBuf>,
}

impl From<Vec<egui::Event>> for Injected {
    fn from(events: Vec<egui::Event>) -> Self {
        Injected { events, ..Default::default() }
    }
}

/// `ctrl+shift+s`, `space`, `left`, `.`: the modifiers and the key.
fn key_combination(text: &str) -> Option<(egui::Modifiers, egui::Key)> {
    let mut modifiers = egui::Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_lowercase().as_str() {
            "ctrl" | "strg" => modifiers.ctrl = true,
            "shift" | "umschalt" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            "" => return None,
            name => {
                // (by characters: a key name need not begin with a one-byte letter)
                let mut letters = name.chars();
                let capitalized = letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str())?;
                let arrow = format!("Arrow{capitalized}");
                key = Some([part, capitalized.as_str(), arrow.as_str()].into_iter().find_map(egui::Key::from_name)?);
            }
        }
    }
    // (egui tells Ctrl from "the command key" – on Linux they are the same key)
    modifiers.command = modifiers.ctrl;
    key.map(|key| (modifiers, key))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Open,
    SaveAs,
    Import,
    ShowRecordings,
    ChooseFolder,
}

fn kind(name: &str) -> Option<NodeKind> {
    let wanted = name.to_lowercase().replace(['-', '_', ' '], "");
    NodeKind::ALL.into_iter().find(|k| format!("{k:?}").to_lowercase() == wanted)
}

/// A Smart Cut template by its short name.
fn template(name: &str) -> Option<mc_model::composition::AutomationTemplate> {
    use mc_model::composition::AutomationTemplate as T;
    match name {
        "window-speaker" => Some(T::WindowWithSpeaker),
        "window-everyone" => Some(T::WindowWithEveryone),
        "window" => Some(T::WindowOnly),
        "speaker" => Some(T::SpeakerOnly),
        "speaker-everyone" => Some(T::SpeakerWithEveryone),
        _ => None,
    }
}

fn on(word: Option<&str>) -> bool {
    !matches!(word, Some("off" | "0" | "false"))
}

/// A project template by its short name.
fn project_template(name: &str) -> Option<mc_model::templates::Template> {
    use mc_model::templates::Template as T;
    match name {
        "camera" => Some(T::CameraAndMicrophone),
        "screen" => Some(T::ScreenWithCamera),
        "podcast" => Some(T::Podcast),
        "multicam" => Some(T::MultiCamera),
        "meeting" => Some(T::Meeting),
        _ => None,
    }
}

/// `filerecorder#2`: the second node of that kind (without a number: the first).
fn numbered_kind(name: &str) -> Option<(NodeKind, usize)> {
    match name.split_once('#') {
        Some((k, n)) => Some((kind(k)?, n.parse::<usize>().ok().filter(|n| *n >= 1)?)),
        None => Some((kind(name)?, 1)),
    }
}

/// `loudness -16 each`, `peak -1 together`, `together`: what "Normalize Audio …" is set to. What
/// is left out stays at what the sheet starts with.
fn normalization(words: &str) -> Option<mc_model::normalize::AudioNormalization> {
    use mc_model::normalize::{AudioNormalization, Measure, Scope};
    let mut settings = AudioNormalization::default();
    let mut target = None;
    for word in words.split_whitespace() {
        match word {
            "loudness" => settings.measure = Measure::Loudness,
            "peak" => settings.measure = Measure::Peak,
            "each" => settings.scope = Scope::EachClip,
            "together" => settings.scope = Scope::Together,
            number => target = Some(number.parse::<f64>().ok()?),
        }
    }
    settings.target = target.unwrap_or(settings.measure.default_target());
    Some(settings)
}

/// The steps of a script; the first word that is not understood is the error.
pub fn parse(text: &str) -> Result<VecDeque<Step>, String> {
    let mut steps = VecDeque::new();
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (word, rest) = part.split_once(char::is_whitespace).map(|(w, r)| (w, r.trim())).unwrap_or((part, ""));
        let arg = (!rest.is_empty()).then_some(rest);
        let step = match (word, arg) {
            ("wait", Some(s)) => Step::Wait(s.parse().ok().filter(|seconds: &f64| seconds.is_finite() && (0.0..=86_400.0).contains(seconds)).ok_or_else(|| format!("wait: “{s}” is not a number of seconds"))?),
            ("idle", None) => Step::Idle,
            ("record", None) => Step::Record,
            ("pause", None) => Step::Pause,
            ("stop", None) => Step::Stop,
            ("discard", None) => Step::Discard(false),
            ("restart", None) => Step::Discard(true),
            ("shot", Some(file)) => Step::Shot(PathBuf::from(file)),
            ("mode", Some("record")) => Step::Mode(Mode::Record),
            ("mode", Some("edit")) => Step::Mode(Mode::Edit),
            ("mode", Some("export")) => Step::Mode(Mode::Export),
            ("cut", None) => Step::Cut,
            ("export", None | Some("h264")) => Step::Export(ExportFormat::H264),
            ("export", Some("hevc")) => Step::Export(ExportFormat::Hevc),
            ("export", Some("aac")) => Step::Export(ExportFormat::Aac),
            ("export", Some("wav")) => Step::Export(ExportFormat::Wav),
            ("select", Some(k)) => Step::Select(kind(k).ok_or_else(|| format!("select: no node kind “{k}”"))?),
            ("add", Some(k)) => Step::Add(kind(k).ok_or_else(|| format!("add: no node kind “{k}”"))?),
            ("connect", Some(pair)) if pair.contains('#') => {
                let nodes: Vec<Option<(NodeKind, usize)>> = pair.split_whitespace().map(numbered_kind).collect();
                match nodes[..] {
                    [Some(from), Some(to)] => Step::ConnectNth(from, to),
                    _ => return Err(format!("connect: “{pair}” is not two nodes (KIND#N KIND#M)")),
                }
            }
            ("connect", Some(pair)) => {
                let kinds: Vec<Option<NodeKind>> = pair.split_whitespace().map(kind).collect();
                match kinds[..] {
                    [Some(from), Some(to)] => Step::Connect(from, to),
                    _ => return Err(format!("connect: “{pair}” is not two node kinds")),
                }
            }
            ("newproject", None) => Step::NewProject(None),
            ("newproject", Some(t)) => Step::NewProject(Some(project_template(t).ok_or_else(|| format!("newproject: no template “{t}”"))?)),
            ("type", Some(text)) => Step::Type(text.to_string()),
            ("normalize", words) => Step::Normalize(normalization(words.unwrap_or("")).ok_or_else(|| format!("normalize: “{}” is not understood", words.unwrap_or("")))?),
            ("rearrange", None) => Step::Rearrange,
            ("live", Some(k)) => Step::Live(kind(k).ok_or_else(|| format!("live: no node kind “{k}”"))?),
            ("bring", None) => Step::Bring,
            ("click" | "rightclick" | "doubleclick", Some(place)) => {
                let numbers: Vec<f32> = place.split_whitespace().filter_map(|n| n.parse().ok()).collect();
                match numbers[..] {
                    [x, y] if place.split_whitespace().count() == 2 && word == "doubleclick" => Step::DoubleClick([x, y]),
                    [x, y] if place.split_whitespace().count() == 2 => Step::Click([x, y], word == "rightclick"),
                    _ => return Err(format!("{word}: “{place}” is not a place (X Y)")),
                }
            }
            ("power", Some(what)) => {
                let mut words = what.split_whitespace();
                let node = words.next().and_then(kind).filter(|k| k.has_power_switch()).ok_or_else(|| format!("power: “{what}” names no node with a power button"))?;
                Step::Power(node, on(words.next()))
            }
            ("delay", Some(ms)) => Step::Delay(ms.parse().map_err(|_| format!("delay: “{ms}” is not a number of milliseconds"))?),
            ("microphone", a) => Step::Microphone(on(a)),
            ("snapshot", None) => Step::Snapshot(None),
            ("snapshot", Some(k)) => Step::Snapshot(Some(kind(k).filter(|k| k.arranges_video()).ok_or_else(|| format!("snapshot: “{k}” has no program picture"))?)),
            ("mirror", a) => Step::Mirror(on(a)),
            ("voice", Some(pair)) => {
                let words: Vec<&str> = pair.split_whitespace().collect();
                let number = |w: &str| w.parse::<usize>().ok().filter(|n| *n >= 1);
                match words[..] {
                    [camera, "none"] => Step::Voice(number(camera).ok_or_else(|| format!("voice: “{camera}” is not the number of a camera"))?, None),
                    [camera, microphone] => match (number(camera), number(microphone)) {
                        (Some(c), Some(m)) => Step::Voice(c, Some(m)),
                        _ => return Err(format!("voice: “{pair}” is not a camera's and a microphone's number")),
                    },
                    _ => return Err(format!("voice: “{pair}” is not a camera's and a microphone's number")),
                }
            }
            ("smartcut", Some("off")) => Step::SmartCut(None),
            ("smartcut", Some(which)) => Step::SmartCut(Some(template(which).ok_or_else(|| format!("smartcut: no template “{which}”"))?)),
            ("roughcut", Some(which)) => Step::RoughCut(template(which).ok_or_else(|| format!("roughcut: no template “{which}”"))?),
            ("scroll", Some(what)) => {
                let numbers: Vec<f32> = what.split_whitespace().filter_map(|n| n.parse().ok()).collect();
                match numbers[..] {
                    [x, y, dy] if what.split_whitespace().count() == 3 => Step::Scroll([x, y, dy]),
                    _ => return Err(format!("scroll: “{what}” is not a place and a distance (X Y DY)")),
                }
            }
            ("drag", Some(places)) => {
                let numbers: Vec<f32> = places.split_whitespace().filter_map(|n| n.parse().ok()).collect();
                match numbers[..] {
                    [x1, y1, x2, y2] if places.split_whitespace().count() == 4 => Step::Drag([x1, y1, x2, y2]),
                    _ => return Err(format!("drag: “{places}” is not two places (X1 Y1 X2 Y2)")),
                }
            }
            ("layer", Some(n)) => Step::Layer(n.parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("layer: “{n}” is not the number of a picture"))?),
            ("dialogs", a) => Step::Dialogs(on(a)),
            ("key", Some(combination)) => {
                let (modifiers, key) = key_combination(combination).ok_or_else(|| format!("key: “{combination}” is no key"))?;
                Step::Key(modifiers, key)
            }
            ("drop", Some(file)) => Step::Drop(PathBuf::from(file)),
            ("open", None) => Step::Menu(MenuEntry::Open),
            ("saveas", None) => Step::Menu(MenuEntry::SaveAs),
            ("import", None) => Step::Menu(MenuEntry::Import),
            ("showrecordings", None) => Step::Menu(MenuEntry::ShowRecordings),
            ("choosefolder", None) => Step::Menu(MenuEntry::ChooseFolder),
            ("folder", Some("none")) => Step::Folder(None),
            ("folder", Some(path)) => Step::Folder(Some(PathBuf::from(path))),
            ("sync", None) => Step::Sync(None),
            ("sync", Some(pair)) => {
                let kinds: Vec<Option<NodeKind>> = pair.split_whitespace().map(kind).collect();
                match kinds[..] {
                    [Some(picture), Some(sound)] if picture.produces(mc_model::Media::Video) && sound.produces(mc_model::Media::Audio) => Step::Sync(Some((picture, sound))),
                    _ => return Err(format!("sync: “{pair}” is not a picture and a sound source")),
                }
            }
            ("send", Some(k)) => Step::Send(kind(k).filter(|k| k.is_output()).ok_or_else(|| format!("send: “{k}” is no output"))?),
            ("layout", Some("single")) => Step::Layout(LayoutPreset::Single),
            ("layout", Some("side-by-side")) => Step::Layout(LayoutPreset::SideBySide),
            ("layout", Some("pip")) => Step::Layout(LayoutPreset::PictureInPicture),
            ("layout", Some("grid")) => Step::Layout(LayoutPreset::Grid),
            ("layout", Some("presentation")) => Step::Layout(LayoutPreset::Presenter),
            ("compact", a) => Step::Compact(on(a)),
            ("shortcuts", a) => Step::Shortcuts(on(a)),
            ("enlarge", a) => Step::Enlarge(on(a)),
            ("choose", None) => Step::Choose,
            ("resolution", Some(lines)) => Step::Resolution(match lines {
                "720" => mc_model::settings::OutputResolution::Hd720,
                "1080" => mc_model::settings::OutputResolution::Hd1080,
                "1440" => mc_model::settings::OutputResolution::Qhd1440,
                "2160" => mc_model::settings::OutputResolution::Uhd4k,
                _ => return Err(format!("resolution: “{lines}” is none of 720, 1080, 1440, 2160")),
            }),
            ("delete", None) => Step::Delete,
            ("status", None) => Step::Status,
            ("template", Some(t)) => Step::Template(project_template(t).ok_or_else(|| format!("template: no template “{t}”"))?),
            ("quit", None) => Step::Quit,
            _ => return Err(format!("not understood: “{part}”")),
        };
        steps.push_back(step);
    }
    Ok(steps)
}

enum Waiting {
    Until(Instant),
    Idle,
    /// A picture of the window was asked for; frames until it is given up
    Shot(PathBuf, u32),
}

pub struct Script {
    steps: VecDeque<Step>,
    waiting: Option<Waiting>,
}

impl Script {
    pub fn new(steps: VecDeque<Step>) -> Script {
        Script { steps, waiting: None }
    }
}

impl App {
    /// Carry on with the script, once per frame.
    pub(crate) fn script_tick(&mut self, ctx: &egui::Context) {
        if self.script.is_none() {
            return;
        }
        // The script moves on with time, not with input: keep the frames coming – also where the
        // window does not ask for its next frame itself (no faster than it does: a script must not
        // make the interface draw more often than it would without one)
        ctx.request_repaint_after(Duration::from_millis(60));
        loop {
            let busy = self.busy();
            match self.script.as_mut().and_then(|s| s.waiting.as_mut()) {
                Some(Waiting::Until(t)) if Instant::now() < *t => return,
                Some(Waiting::Idle) if busy => return,
                Some(Waiting::Shot(path, patience)) => {
                    let image = ctx.input(|i| {
                        i.events.iter().find_map(|e| match e {
                            egui::Event::Screenshot { image, .. } => Some(image.clone()),
                            _ => None,
                        })
                    });
                    match image {
                        Some(image) => {
                            let [w, h] = image.size;
                            let pixels: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
                            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            match image::save_buffer(&*path, &pixels, w as u32, h as u32, image::ColorType::Rgba8) {
                                Ok(()) => println!("shot: {} ({w}×{h})", path.display()),
                                Err(e) => println!("shot: {} FAILED: {e}", path.display()),
                            }
                        }
                        None if *patience > 0 => {
                            *patience -= 1;
                            return;
                        }
                        None => println!("shot: {} FAILED: the window gave no picture", path.display()),
                    }
                }
                _ => {}
            }
            let Some(script) = self.script.as_mut() else { return };
            script.waiting = None;
            let Some(step) = script.steps.pop_front() else {
                self.script = None;
                return;
            };
            self.run_step(step, ctx);
        }
    }

    fn wait(&mut self, waiting: Waiting) {
        if let Some(s) = self.script.as_mut() {
            s.waiting = Some(waiting);
        }
    }

    fn run_step(&mut self, step: Step, ctx: &egui::Context) {
        match step {
            Step::Wait(seconds) => self.wait(Waiting::Until(Instant::now() + Duration::from_secs_f64(seconds.max(0.0)))),
            Step::Idle => {
                self.wait(Waiting::Idle);
                return;
            }
            Step::Record => {
                self.record();
                println!("record: {}", if self.engine.is_recording() { "recording" } else { "NOT recording" });
            }
            Step::Pause => {
                self.engine.toggle_pause();
                println!("pause: {}", if self.engine.is_paused() { "paused" } else { "running" });
            }
            Step::Stop => {
                let time = self.engine.recording_time().unwrap_or(0.0);
                self.stop();
                println!("stop: after {time:.2} s");
            }
            Step::Discard(restart) => {
                self.discard_take(restart);
                println!("discard: {}", if restart { "and record again" } else { "take thrown away" });
            }
            Step::Shot(path) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
                self.wait(Waiting::Shot(path, 120));
                return;
            }
            Step::Mode(mode) => {
                self.mode = mode;
                println!("mode: {mode:?}");
            }
            Step::Cut => {
                let results = self.results.as_ref().map(|r| r.results.clone()).unwrap_or_default();
                for r in &results {
                    println!("take: {} ({:.2} s, {} dropped){}", r.path.display(), r.duration, r.dropped_frames, r.error.as_ref().map(|e| format!(" ERROR {e}")).unwrap_or_default());
                }
                if results.is_empty() {
                    println!("cut: NO take to cut");
                } else {
                    self.import_take(&results);
                    self.mode = Mode::Edit;
                    println!("cut: {} file(s) to the timeline", results.len());
                }
            }
            Step::Export(format) => {
                self.editor.export.format = format;
                crate::export_view::begin(self);
                match &self.editor.export.status {
                    crate::export_view::ExportStatus::Failed(why) => println!("export: {format:?} NOT started: {why}"),
                    crate::export_view::ExportStatus::Exporting(..) => println!("export: {format:?} started"),
                    _ => println!("export: {format:?} waits for the recordings folder"),
                }
            }
            Step::Key(modifiers, key) => {
                let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                // down with its modifiers held, up, and the modifiers let go
                self.injected.extend([
                    Injected { events: vec![event(true)], modifiers: Some(modifiers), ..Default::default() },
                    Injected { events: vec![event(false)], modifiers: Some(modifiers), ..Default::default() },
                    Injected { modifiers: Some(egui::Modifiers::NONE), ..Default::default() },
                ]);
                println!("key: {}{key:?}", if modifiers.any() { format!("{} + ", egui::ModifierNames::NAMES.format(&modifiers, false)) } else { String::new() });
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(300)));
                return;
            }
            Step::Drop(file) => {
                println!("drop: {}", file.display());
                self.injected.push_back(Injected { dropped: vec![file], ..Default::default() });
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(300)));
                return;
            }
            Step::Dialogs(on) => {
                self.script_dialogs = on;
                println!("dialogs: {}", if on { "opened and waited for" } else { "not opened" });
            }
            Step::Menu(entry) => {
                println!("menu: {entry:?}");
                match entry {
                    MenuEntry::Open => self.open_dialog(),
                    MenuEntry::SaveAs => self.save_dialog(),
                    MenuEntry::Import => self.choose_files_to_import(),
                    MenuEntry::ChooseFolder => self.ask_recordings_folder(crate::dialogs::Then::Nothing),
                    MenuEntry::ShowRecordings => {
                        if let Some(folder) = self.recordings_folder_or_ask(crate::dialogs::Then::Show) {
                            mc_engine::platform::open(folder);
                        }
                    }
                }
            }
            Step::Select(kind) => match self.project.nodes.iter().find(|n| n.kind == kind).map(|n| n.id) {
                Some(id) => {
                    self.selection = Selection::Node(id);
                    println!("select: {kind:?}");
                }
                None => println!("select: NO {kind:?} in the project"),
            },
            Step::Add(kind) => {
                let y = self.project.nodes.iter().map(|n| n.position[1] + mc_model::canvas::node_height(n.kind)).fold(40.0f64, f64::max);
                let id = self.project.add_node(kind, None, [80.0, y + 32.0]);
                self.selection = Selection::Node(id);
                self.changed();
                println!("add: {kind:?}");
            }
            Step::Choose => match self.selection {
                Selection::Node(id) => {
                    self.engine.choose_source_again(id);
                    self.changed();
                    println!("choose: asked the desktop again");
                }
                _ => println!("choose: NO node selected"),
            },
            // The inspector's "Resolution" of the selected file output
            Step::Resolution(resolution) => match self.selection {
                Selection::Node(id) if self.project.kind(id) == Some(NodeKind::FileRecorder) => {
                    if let Some(node) = self.project.node_mut(id) {
                        node.settings.file_recorder.resolution = resolution;
                    }
                    self.changed();
                    println!("resolution: {resolution:?}");
                }
                _ => println!("resolution: NO file output selected"),
            },
            Step::Delete => {
                crate::canvas::delete_selection(self);
                println!("delete: {} node(s) left", self.project.nodes.len());
            }
            Step::Connect(from, to) => {
                let first = |kind: NodeKind| self.project.nodes.iter().find(|n| n.kind == kind).map(|n| n.id);
                match (first(from), first(to)) {
                    (Some(a), Some(b)) => {
                        let mut made = Vec::new();
                        for media in [mc_model::Media::Video, mc_model::Media::Audio] {
                            if from.produces(media) && to.accepts(media) && self.project.connect_from_ui(a, b, media).is_ok() {
                                made.push(format!("{media:?}"));
                            }
                        }
                        self.changed();
                        println!("connect: {from:?} to {to:?}: {}", if made.is_empty() { "NOTHING".to_string() } else { made.join(" and ") });
                    }
                    _ => println!("connect: NO {from:?} or NO {to:?} in the project"),
                }
            }
            Step::ConnectNth((from, n), (to, m)) => {
                let nth = |kind: NodeKind, n: usize| self.project.nodes.iter().filter(|node| node.kind == kind).nth(n - 1).map(|node| node.id);
                match (nth(from, n), nth(to, m)) {
                    (Some(a), Some(b)) => {
                        let mut made = Vec::new();
                        for media in [mc_model::Media::Video, mc_model::Media::Audio] {
                            if from.produces(media) && to.accepts(media) && self.project.connect_from_ui(a, b, media).is_ok() {
                                made.push(format!("{media:?}"));
                            }
                        }
                        self.changed();
                        println!("connect: {from:?} {n} to {to:?} {m}: {}", if made.is_empty() { "NOTHING".to_string() } else { made.join(" and ") });
                    }
                    _ => println!("connect: NO {from:?} {n} or NO {to:?} {m} in the project"),
                }
            }
            Step::NewProject(template) => {
                self.ask_new_project(template);
                if self.is_asking_for_new_project() {
                    println!("newproject: asking for the name, suggesting “{}”", self.suggested_project_name());
                } else {
                    println!("newproject: NOT asked (a take is running or being closed)");
                }
            }
            Step::Type(text) => {
                println!("type: {text}");
                self.injected.push_back(Injected { events: vec![egui::Event::Text(text)], ..Default::default() });
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(300)));
                return;
            }
            Step::Normalize(settings) => {
                let clips = self.clips_to_normalize().len();
                self.mode = Mode::Edit;
                self.open_normalize();
                let sheet = &mut self.editor.normalize;
                (sheet.measure, sheet.scope) = (settings.measure, settings.scope);
                match settings.measure {
                    mc_model::normalize::Measure::Loudness => sheet.loudness_target = settings.target,
                    mc_model::normalize::Measure::Peak => sheet.peak_target = settings.target,
                }
                let settings = sheet.settings();
                self.start_normalizing(settings);
                println!("normalize: {:?} to {} {}, {:?}, {clips} clip(s){}", settings.measure, settings.target, settings.measure.unit(), settings.scope, if self.editor.normalize.is_measuring() { "" } else { " – NOT started" });
            }
            Step::Rearrange => {
                self.canvas.rearrange_requested = true;
                println!("rearrange");
            }
            Step::Live(kind) => match self.project.nodes.iter().find(|n| n.kind == kind && kind.arranges_video()).map(|n| n.id) {
                Some(id) => {
                    self.live.output = Some(id);
                    self.live.layer = None;
                    self.show_live = true;
                    println!("live: {kind:?}");
                }
                None => println!("live: NO {kind:?} to show in the live panel"),
            },
            Step::Bring => match self.project.nodes.iter().find(|n| n.kind == NodeKind::Guest).map(|n| n.id) {
                Some(guest) => match self.bring_into_picture(guest).and_then(|id| self.project.node(id)) {
                    Some(node) => {
                        let names = |media| self.project.inputs(node.id, media).iter().filter_map(|i| self.project.node(*i)).map(|n| n.name.clone()).collect::<Vec<_>>().join(", ");
                        println!("bring: “{}” ({:?}) shows {} as {:?} and mixes {}", node.name, node.kind, names(mc_model::Media::Video), node.composition.preset, names(mc_model::Media::Audio));
                    }
                    None => println!("bring: NOTHING happened"),
                },
                None => println!("bring: NO guest in the project"),
            },
            Step::Send(kind) => match self.project.nodes.iter().find(|n| n.kind == NodeKind::Compositing).map(|n| n.id) {
                Some(from) => match self.send_program(from, kind).and_then(|id| self.project.node(id)) {
                    Some(node) => println!("send: “{}” takes {} input(s) at {:?}", node.name, self.project.connections.iter().filter(|c| c.to == node.id && c.from == from).count(), node.position),
                    None => println!("send: NOTHING happened"),
                },
                None => println!("send: NO compositing in the project"),
            },
            Step::Layout(preset) => match self.live.output.or_else(|| self.project.nodes.iter().find(|n| n.kind.has_program()).map(|n| n.id)) {
                Some(output) => {
                    if let Some(node) = self.project.node_mut(output) {
                        node.composition.apply(preset, None, false);
                    }
                    self.changed();
                    println!("layout: {preset:?}");
                }
                None => println!("layout: NO output"),
            },
            Step::Click([x, y], secondary) => {
                let pos = egui::pos2(x, y);
                let button = if secondary { egui::PointerButton::Secondary } else { egui::PointerButton::Primary };
                let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
                // moved there, pressed, released: a frame each, as a hand would take longer still
                self.injected.extend([vec![egui::Event::PointerMoved(pos)], vec![], vec![press(true)], vec![], vec![press(false)]].map(Injected::from));
                println!("{}: at {x:.0}, {y:.0}", if secondary { "rightclick" } else { "click" });
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(450)));
                return;
            }
            Step::DoubleClick([x, y]) => {
                let pos = egui::pos2(x, y);
                let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
                self.injected.extend([vec![egui::Event::PointerMoved(pos)], vec![], vec![press(true)], vec![press(false)], vec![press(true)], vec![press(false)]].map(Injected::from));
                println!("doubleclick: at {x:.0}, {y:.0}");
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(450)));
                return;
            }
            Step::Power(kind, on) => match self.project.nodes.iter_mut().find(|n| n.kind == kind) {
                Some(node) => {
                    node.set_off(!on);
                    println!("power: “{}” {}", node.name, if node.is_off() { "off" } else { "on" });
                    self.changed();
                }
                None => println!("power: NO {kind:?} in the project"),
            },
            Step::Delay(ms) => {
                let node = match self.selection {
                    Selection::Node(id) => self.project.node_mut(id),
                    _ => None,
                };
                match node {
                    Some(n) if n.kind == NodeKind::Microphone => n.settings.microphone.sync_offset_ms = ms,
                    Some(n) if n.kind == NodeKind::SystemAudio => n.settings.system_audio.sync_offset_ms = ms,
                    _ => {
                        println!("delay: NO microphone or system audio selected");
                        return;
                    }
                }
                self.changed();
                println!("delay: {ms} ms");
            }
            Step::Microphone(on) => match self.project.nodes.iter_mut().find(|n| n.kind == NodeKind::VirtualCamera) {
                Some(node) => {
                    node.settings.virtual_camera.microphone_off = !on;
                    println!("microphone: {}", if on { "offered" } else { "not offered" });
                    self.changed();
                }
                None => println!("microphone: NO virtual camera in the project"),
            },
            Step::Snapshot(kind) => {
                let output = match kind {
                    Some(kind) => self.project.nodes.iter().find(|n| n.kind == kind).map(|n| n.id),
                    None => self.snapshot_output(),
                };
                let name = output.and_then(|o| self.project.node(o)).map_or("nothing", |n| n.name.as_str()).to_string();
                if self.can_take_snapshot(output) {
                    println!("snapshot: of “{name}”");
                    self.take_snapshot(output);
                } else {
                    println!("snapshot: “{name}” has NO picture to take one of");
                }
            }
            Step::Mirror(on) => match self.project.nodes.iter_mut().find(|n| n.kind == NodeKind::VirtualCamera) {
                Some(node) => {
                    node.settings.virtual_camera.mirror_preview = on;
                    println!("mirror: the preview of “{}” is {}", node.name, if node.is_preview_mirrored() { "mirrored" } else { "as the others see it" });
                    self.edited();
                }
                None => println!("mirror: NO virtual camera in the project"),
            },
            Step::Voice(camera, microphone) => {
                let nth = |kind: NodeKind, n: usize| self.project.nodes.iter().filter(|x| x.kind == kind).nth(n - 1).map(|x| x.id);
                match (nth(NodeKind::Camera, camera), microphone.map(|m| nth(NodeKind::Microphone, m))) {
                    (Some(camera), None) | (Some(camera), Some(Some(_))) => {
                        let voice = microphone.and_then(|m| nth(NodeKind::Microphone, m));
                        if let Some(n) = self.project.node_mut(camera) {
                            n.settings.camera.voice = voice;
                        }
                        self.changed();
                        let name = |id: Option<mc_model::Uuid>| id.and_then(|id| self.project.node(id)).map_or("nobody's microphone".to_string(), |n| format!("“{}”", n.name));
                        println!("voice: {} speaks with {}", name(Some(camera)), name(self.project.voice(camera)));
                    }
                    _ => println!("voice: NO such camera or microphone"),
                }
            }
            Step::SmartCut(template) => match self.snapshot_output() {
                Some(output) => {
                    if let Some(node) = self.project.node_mut(output) {
                        let automation = template.map(|template| mc_model::composition::LayoutAutomation { template, ..node.composition.automation.clone().unwrap_or_default() });
                        node.composition.set_automation(automation);
                        println!("smartcut: “{}” follows {template:?}", node.name);
                    }
                    self.changed();
                }
                None => println!("smartcut: NO output"),
            },
            Step::Layer(n) => match self.snapshot_output().and_then(|o| self.project.node(o)).and_then(|node| node.composition.layers.get(n - 1).map(|l| l.source_id)) {
                Some(source) => {
                    self.live.layer = Some(source);
                    println!("layer: “{}”", self.project.node(source).map_or("?", |n| n.name.as_str()));
                }
                None => println!("layer: NO picture number {n}"),
            },
            Step::RoughCut(template) => {
                self.editor.smart_cut.template = template;
                let scenes = self.create_rough_cut();
                println!("roughcut: {template:?}, {scenes} scene(s){}", if scenes == 0 { " – NOTHING to cut by" } else { "" });
                let edit = &self.project.edit;
                // a picture track is named by the file on it
                let file = |track: mc_model::Uuid| edit.clips_on(track).first().and_then(|c| c.media_id()).and_then(|m| edit.media(m)).map_or("?".to_string(), |m| m.name.clone());
                for scene in &edit.scenes {
                    let shown: Vec<String> = scene.layout.layers.iter().filter(|l| l.is_visible).map(|l| file(l.source_id)).collect();
                    println!("roughcut: from {:.1} s {:?}, main {:?}, shows [{}]", mc_model::edit::seconds(scene.time), scene.layout.preset, scene.layout.primary_source_id.map(file), shown.join(", "));
                }
            }
            Step::Scroll([x, y, dy]) => {
                let pos = egui::pos2(x, y);
                let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), modifiers: egui::Modifiers::NONE };
                self.injected.extend([vec![egui::Event::PointerMoved(pos)], vec![], vec![wheel]].map(Injected::from));
                println!("scroll: at {x:.0}, {y:.0} by {dy:.0}");
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(500)));
                return;
            }
            Step::Drag([x1, y1, x2, y2]) => {
                let (from, to) = (egui::pos2(x1, y1), egui::pos2(x2, y2));
                let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
                // there, pressed, moved in steps as a hand moves, let go
                let mut frames = vec![vec![egui::Event::PointerMoved(from)], vec![], vec![press(from, true)]];
                frames.extend((1..=8).map(|i| vec![egui::Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]));
                frames.extend([vec![], vec![press(to, false)]]);
                self.injected.extend(frames.into_iter().map(Injected::from));
                println!("drag: from {x1:.0}, {y1:.0} to {x2:.0}, {y2:.0}");
                self.wait(Waiting::Until(Instant::now() + Duration::from_millis(900)));
                return;
            }
            Step::Folder(folder) => {
                match folder {
                    Some(folder) => {
                        let _ = std::fs::create_dir_all(&folder);
                        let taken = mc_engine::locations::set_default_folder(&folder);
                        println!("folder: {}{}", folder.display(), if taken { "" } else { " NOT taken" });
                    }
                    None => {
                        mc_engine::locations::forget_default_folder();
                        println!("folder: forgotten");
                    }
                }
                self.editor.export.rescan();
            }
            Step::Sync(subjects) => {
                let first = |kind: NodeKind| self.project.nodes.iter().find(|n| n.kind == kind).map(|n| n.id);
                match subjects {
                    None => {
                        let from = match self.selection {
                            Selection::Node(id) => Some(id),
                            _ => None,
                        };
                        self.check_sync(from);
                        let name = |id: Option<mc_model::Uuid>| id.and_then(|id| self.project.node(id)).map_or("nothing", |n| n.name.as_str());
                        let chosen = self.sync.as_ref().map(|s| (name(s.camera), name(s.microphone)));
                        println!("sync: opened with {chosen:?}");
                    }
                    Some((picture, sound)) => {
                        let subjects = (first(picture), first(sound));
                        self.check_sync(None);
                        if let Some(sync) = self.sync.as_mut() {
                            (sync.camera, sync.microphone) = subjects;
                        }
                        self.sync_requested = true;
                        println!("sync: measuring {picture:?} against {sound:?}");
                    }
                }
            }
            Step::Compact(on) => self.show_compact = on,
            Step::Shortcuts(on) => self.show_shortcuts = on,
            Step::Enlarge(on) => self.program.enlarged = on,
            // (`new_project` refuses during a take, and the nodes listed would be the old project's)
            Step::Template(_) if self.take_in_progress() => println!("template: NOT, a take is in progress"),
            Step::Template(template) => {
                self.new_project(&mc_model::project::untitled_name(), Some(template));
                println!("template: {template:?}, {} nodes: {}", self.project.nodes.len(), self.project.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "));
            }
            Step::Status => {
                for n in &self.project.nodes {
                    if let Some(status) = self.engine.status(n.id) {
                        let size = self.engine.hubs.latest(n.id).map(|f| f.size());
                        println!("status: source “{}” {status:?}, {} pictures or blocks, picture {size:?}", n.name, self.engine.frame_count(n.id));
                    }
                }
                for n in &self.project.nodes {
                    match n.kind {
                        NodeKind::Microphone => println!("status: “{}” audio delay {} ms", n.name, n.settings.microphone.sync_offset_ms),
                        NodeKind::SystemAudio => println!("status: “{}” audio delay {} ms", n.name, n.settings.system_audio.sync_offset_ms),
                        _ => {}
                    }
                    if n.is_off() {
                        println!("status: “{}” is switched off", n.name);
                    }
                    match n.kind {
                        NodeKind::FileRecorder => println!("status: “{}” records into {:?}", n.name, mc_engine::locations::resolve_folder(&n.settings.file_recorder)),
                        // (whether there is a key and for which server – never the key itself)
                        NodeKind::Stream => println!(
                            "status: “{}” streams to {:?}, its key is {}",
                            n.name,
                            mc_engine::stream_sink::destination(&n.settings.stream),
                            match mc_engine::stream_sink::key_for(n.id, &n.settings.stream) {
                                mc_engine::credentials::StreamKey::Usable(_) => "usable".to_string(),
                                mc_engine::credentials::StreamKey::Missing => "missing".to_string(),
                                mc_engine::credentials::StreamKey::ForAnotherServer(server) => format!("for another server ({server:?})"),
                            }
                        ),
                        NodeKind::LogoOverlay => println!("status: “{}” shows the logo {:?}", n.name, n.settings.logo_overlay.logo),
                        _ => {}
                    }
                }
                for n in &self.project.nodes {
                    let from = |media| self.project.inputs(n.id, media).iter().filter_map(|i| self.project.node(*i)).map(|i| i.name.clone()).collect::<Vec<_>>().join(", ");
                    println!("status: node “{}” ({:?}) shows [{}], hears [{}]", n.name, n.kind, from(mc_model::Media::Video), from(mc_model::Media::Audio));
                }
                // What each output shows right now, and who Smart Cut takes to be speaking
                let name = |id: mc_model::Uuid| self.project.node(id).map_or("?".to_string(), |n| n.name.clone());
                for n in self.project.nodes.iter().filter(|n| n.kind.arranges_video()) {
                    let c = &n.composition;
                    let shown: Vec<String> = c.layers.iter().filter(|l| l.is_visible).map(|l| name(l.source_id)).collect();
                    let hidden: Vec<String> = c.layers.iter().filter(|l| !l.is_visible).map(|l| name(l.source_id)).collect();
                    let places: Vec<String> = c.layers.iter().map(|l| format!("{} {:.3},{:.3} {:.3}×{:.3}", name(l.source_id), l.frame.x, l.frame.y, l.frame.w, l.frame.h)).collect();
                    println!("status: “{}” places [{}]", n.name, places.join("; "));
                    println!(
                        "status: “{}” arranges {:?}, main {:?}, shows [{}], hides [{}], smart cut {:?}{}",
                        n.name,
                        c.preset,
                        c.primary_source_id.map(name),
                        shown.join(", "),
                        hidden.join(", "),
                        c.automation.as_ref().map(|a| a.template),
                        if n.kind == NodeKind::VirtualCamera { format!(", preview mirrored {}", n.is_preview_mirrored()) } else { String::new() }
                    );
                }
                for n in self.project.nodes.iter().filter(|n| n.kind == NodeKind::Camera) {
                    println!("status: “{}” speaks with {:?}", n.name, self.project.voice(n.id).map(name));
                }
                let monitor = &self.director.monitor;
                let mut speaking: Vec<String> = monitor.speaking.iter().map(|id| format!("{} {:.0} dB", name(*id), monitor.level(*id).unwrap_or(-120.0))).collect();
                speaking.sort();
                println!("status: speaking [{}], leading voice {:?}", speaking.join(", "), monitor.leading_voice.map(name));
                println!("status: the picture selected in the live panel {:?}", self.live.layer.map(name));
                println!("status: {:.1} s since the last input", crate::idle::seconds_since_input());
                println!("status: kept awake through {}", crate::desktop::awake_through());
                println!("status: virtual camera {:?}, engine {:?}", self.vcam.state(), self.engine.virtual_camera_status());
                println!("status: virtual microphone {:?}, pictures held back {:.0} ms", self.engine.virtual_microphone(), self.engine.virtual_camera_delay() * 1000.0);
                println!("status: recording {}, paused {}, time {:?}", self.engine.is_recording(), self.engine.is_paused(), self.engine.recording_time());
                for (output, path, offset) in self.engine.recording_files() {
                    let name = self.project.node(output).map_or("(deleted)", |n| n.name.as_str());
                    println!("status: writing “{}” for “{name}” from {offset:.2} s into the take", path.file_name().unwrap_or_default().to_string_lossy());
                }
                {
                    use mc_model::edit::seconds;
                    let edit = &self.project.edit;
                    for (index, track) in edit.tracks.iter().enumerate() {
                        for clip in edit.clips_on(track.id) {
                            let media = clip.media_id().and_then(|m| edit.media(m));
                            println!(
                                "status: edit track {index} {:?} “{}” {:.2}–{:.2} s, file from {:.2} s into its take, {}{}",
                                track.kind,
                                media.map_or("–", |m| m.name.as_str()),
                                seconds(clip.start),
                                seconds(clip.end()),
                                media.map_or(0.0, |m| seconds(m.take_offset)),
                                mc_model::normalize::gain_text(clip.gain_db, 1),
                                if clip.is_enabled { "" } else { ", off" }
                            );
                        }
                    }
                }
                println!("status: recordings folder {:?}, the project's {:?}", mc_engine::locations::default_folder(), crate::export_view::project_folder(self));
                if let Some(folder) = mc_engine::locations::default_folder() {
                    println!("status: the recordings folder is shown as {:?}", mc_engine::locations::display_path(&folder));
                }
                println!("status: project “{}” in {:?}, export goes to {:?}, a dialog is open: {}", self.project.name, self.file_path, self.editor.export.destination, self.dialogs.is_open());
                println!(
                    "status: mode {:?}, the question for a new project's name is {}, the render sheet is {}, “Normalize Audio” is {}",
                    self.mode,
                    if self.is_asking_for_new_project() { "open" } else { "closed" },
                    if self.editor.export.sheet_open { "open" } else { "closed" },
                    if self.editor.normalize.open { "open" } else { "closed" }
                );
                println!("status: the question about unsaved work is {}", if self.is_asking_about_unsaved_work() { "open" } else { "closed" });
                match &self.editor.player {
                    Some(player) => println!("status: the edit's player is {} at {:.2} s", if player.is_playing() { "playing" } else { "standing" }, mc_model::edit::seconds(player.position())),
                    None => println!("status: the edit's player has not been started"),
                }
                for clip in &self.project.edit.clips {
                    if let mc_model::edit::ClipContent::Logo(logo) = &clip.content {
                        println!("status: a logo clip shows {:?}", logo.logo);
                    }
                }
            }
            Step::Quit => {
                self.report();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        // Let a frame or two pass, so what the step changed is drawn before the next one
        if self.script.as_ref().is_some_and(|s| s.waiting.is_none()) {
            self.wait(Waiting::Until(Instant::now() + Duration::from_millis(120)));
        }
    }

    /// What there is at the end: the edit and the exports.
    fn report(&self) {
        let edit = &self.project.edit;
        println!("edit: {:.2} s, {} media file(s)", mc_model::edit::seconds(edit.duration()), edit.media.len());
        for path in &self.editor.export.exported {
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            println!("exported: {} ({} kB)", path.display(), size / 1024);
        }
        if let crate::export_view::ExportStatus::Failed(message) = &self.editor.export.status {
            println!("export: FAILED {message}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_read() {
        let steps = parse("wait 1.5; record; pause;pause ; stop; idle; shot a b.png; cut; export hevc; select file-recorder; layout pip; compact off; quit").unwrap();
        assert_eq!(steps[0], Step::Wait(1.5));
        assert_eq!(steps[1], Step::Record);
        assert_eq!(steps[6], Step::Shot(PathBuf::from("a b.png")));
        assert_eq!(steps[8], Step::Export(ExportFormat::Hevc));
        assert_eq!(steps[9], Step::Select(NodeKind::FileRecorder));
        assert_eq!(steps[10], Step::Layout(LayoutPreset::PictureInPicture));
        assert_eq!(steps[11], Step::Compact(false));
        assert_eq!(steps.len(), 13);
        assert!(parse("record; fly").unwrap_err().contains("fly"));
        assert_eq!(parse("select screen; choose; delete").unwrap(), [Step::Select(NodeKind::Screen), Step::Choose, Step::Delete]);
        assert!(parse("select toaster").is_err());
        assert_eq!(
            parse("add guest; connect test-pattern guest; rearrange; live guest; bring; send stream").unwrap(),
            [Step::Add(NodeKind::Guest), Step::Connect(NodeKind::TestPattern, NodeKind::Guest), Step::Rearrange, Step::Live(NodeKind::Guest), Step::Bring, Step::Send(NodeKind::Stream)]
        );
        assert!(parse("connect guest").is_err());
        assert_eq!(parse("connect testpattern filerecorder#2").unwrap(), [Step::ConnectNth((NodeKind::TestPattern, 1), (NodeKind::FileRecorder, 2))]);
        assert!(parse("connect testpattern filerecorder#0").is_err());
        assert!(parse("connect testpattern#x filerecorder").is_err());
        {
            use mc_model::normalize::{AudioNormalization, Measure, Scope};
            use mc_model::templates::Template;
            assert_eq!(
                parse("newproject; newproject podcast; type My Show 2; template camera").unwrap(),
                [Step::NewProject(None), Step::NewProject(Some(Template::Podcast)), Step::Type("My Show 2".into()), Step::Template(Template::CameraAndMicrophone)]
            );
            assert!(parse("newproject nothing").is_err());
            assert!(parse("template nothing").is_err());
            assert_eq!(
                parse("normalize; normalize peak; normalize loudness -23 together; normalize peak -3 each").unwrap(),
                [
                    Step::Normalize(AudioNormalization { measure: Measure::Loudness, target: -16.0, scope: Scope::EachClip }),
                    Step::Normalize(AudioNormalization { measure: Measure::Peak, target: -1.0, scope: Scope::EachClip }),
                    Step::Normalize(AudioNormalization { measure: Measure::Loudness, target: -23.0, scope: Scope::Together }),
                    Step::Normalize(AudioNormalization { measure: Measure::Peak, target: -3.0, scope: Scope::EachClip }),
                ]
            );
            assert!(parse("normalize loud").is_err());
        }
        assert_eq!(parse("click 120 40.5; rightclick 3 4").unwrap(), [Step::Click([120.0, 40.5], false), Step::Click([3.0, 4.0], true)]);
        assert!(parse("click here").is_err());
        assert_eq!(parse("doubleclick 10 20").unwrap(), [Step::DoubleClick([10.0, 20.0])]);
        assert!(parse("click 1 2 3").is_err());
        assert!(parse("send camera").unwrap_err().contains("no output"));
        assert_eq!(
            parse("power camera off; power mirror-effect; sync; sync screen system-audio").unwrap(),
            [Step::Power(NodeKind::Camera, false), Step::Power(NodeKind::MirrorEffect, true), Step::Sync(None), Step::Sync(Some((NodeKind::Screen, NodeKind::SystemAudio)))]
        );
        assert!(parse("power guest off").is_err());
        assert_eq!(parse("delay -120").unwrap(), [Step::Delay(-120.0)]);
        assert_eq!(parse("folder /tmp/my takes; folder none").unwrap(), [Step::Folder(Some(PathBuf::from("/tmp/my takes"))), Step::Folder(None)]);
        assert!(parse("folder").is_err());
        assert_eq!(parse("microphone; microphone off").unwrap(), [Step::Microphone(true), Step::Microphone(false)]);
        let ctrl = |shift, alt| egui::Modifiers { ctrl: true, command: true, shift, alt, ..egui::Modifiers::NONE };
        assert_eq!(
            parse("key ctrl+shift+s; key Ctrl+Alt+.; key space; key left; key delete; key ]").unwrap(),
            [
                Step::Key(ctrl(true, false), egui::Key::S),
                Step::Key(ctrl(false, true), egui::Key::Period),
                Step::Key(egui::Modifiers::NONE, egui::Key::Space),
                Step::Key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                Step::Key(egui::Modifiers::NONE, egui::Key::Delete),
                Step::Key(egui::Modifiers::NONE, egui::Key::CloseBracket),
            ]
        );
        assert!(parse("key ctrl").is_err());
        assert!(parse("key nokey").is_err());
        assert_eq!(parse("drop /tmp/a take.mp4").unwrap(), [Step::Drop(PathBuf::from("/tmp/a take.mp4"))]);
        assert_eq!(parse("dialogs on; dialogs off; open; saveas; import; showrecordings; choosefolder").unwrap(), [
            Step::Dialogs(true),
            Step::Dialogs(false),
            Step::Menu(MenuEntry::Open),
            Step::Menu(MenuEntry::SaveAs),
            Step::Menu(MenuEntry::Import),
            Step::Menu(MenuEntry::ShowRecordings),
            Step::Menu(MenuEntry::ChooseFolder),
        ]);
        use mc_model::composition::AutomationTemplate as T;
        assert_eq!(
            parse("snapshot; snapshot virtual-camera; mirror; mirror off; voice 1 2; voice 2 none; smartcut speaker; smartcut window-everyone; smartcut off; layer 2").unwrap(),
            [
                Step::Snapshot(None),
                Step::Snapshot(Some(NodeKind::VirtualCamera)),
                Step::Mirror(true),
                Step::Mirror(false),
                Step::Voice(1, Some(2)),
                Step::Voice(2, None),
                Step::SmartCut(Some(T::SpeakerOnly)),
                Step::SmartCut(Some(T::WindowWithEveryone)),
                Step::SmartCut(None),
                Step::Layer(2),
            ]
        );
        assert_eq!(parse("roughcut speaker; drag 10 20 30.5 40").unwrap(), [Step::RoughCut(T::SpeakerOnly), Step::Drag([10.0, 20.0, 30.5, 40.0])]);
        assert!(parse("roughcut off").is_err());
        assert!(parse("drag 1 2 3").is_err());
        assert_eq!(parse("scroll 520 600 -300").unwrap(), [Step::Scroll([520.0, 600.0, -300.0])]);
        assert!(parse("scroll 1 2").is_err());
        assert!(parse("snapshot camera").unwrap_err().contains("no program picture"));
        assert!(parse("voice 1").is_err());
        assert!(parse("voice 0 1").is_err());
        assert!(parse("voice first second").is_err());
        assert!(parse("smartcut loudest").is_err());
        assert!(parse("layer 0").is_err());
        assert!(parse("delay late").is_err());
        assert!(parse("sync microphone camera").is_err());
        assert!(parse("wait soon").is_err());
        assert_eq!(parse("  ;; ").unwrap().len(), 0);
    }
}
