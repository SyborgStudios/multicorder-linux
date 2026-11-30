//! Portiert aus `Tests/SmartCutTests.swift`.

use mc_model::composition::{AutomationTemplate, LayoutAutomation, LayoutPreset, Rect};
use mc_model::edit::*;
use mc_model::smart_cut::{lead, ActivityKind, SmartCutChoice, Span, TakeActivity, LEAD_MARGIN};
use std::collections::HashMap;
use mc_model::{CompositionModel, Media, NodeKind, Project, Uuid};
use std::collections::HashSet;

const S: EditTime = TICKS;

fn set(ids: &[Uuid]) -> HashSet<Uuid> {
    ids.iter().copied().collect()
}

fn choice(preset: LayoutPreset, primary: Uuid, visible: &[Uuid]) -> Option<SmartCutChoice> {
    Some(SmartCutChoice { preset, primary: Some(primary), visible: set(visible) })
}

struct Ids {
    slides: Uuid,
    browser: Uuid,
    host: Uuid,
    guest: Uuid,
}

fn ids() -> Ids {
    Ids { slides: Uuid::new_v4(), browser: Uuid::new_v4(), host: Uuid::new_v4(), guest: Uuid::new_v4() }
}

#[test]
fn templates_put_the_active_window_first() {
    let i = ids();
    let mut a = LayoutAutomation { template: AutomationTemplate::WindowWithSpeaker, ..Default::default() };
    let (content, people) = ([i.slides, i.browser], [i.host, i.guest]);
    let c = SmartCutChoice::make(&a, &content, &people, Some(i.browser), Some(i.guest), false);
    assert_eq!(c, choice(LayoutPreset::PictureInPicture, i.browser, &[i.browser, i.guest]));

    a.template = AutomationTemplate::WindowWithEveryone;
    let c = SmartCutChoice::make(&a, &content, &people, Some(i.browser), Some(i.guest), false);
    assert_eq!(c, choice(LayoutPreset::Presenter, i.browser, &[i.slides, i.browser, i.host, i.guest]));

    a.template = AutomationTemplate::WindowOnly;
    let c = SmartCutChoice::make(&a, &content, &people, None, None, false);
    assert_eq!(c, choice(LayoutPreset::Single, i.slides, &[i.slides]), "no window in use yet: the first");
}

#[test]
fn the_speaker_is_big_when_nobody_works_on_a_window() {
    let i = ids();
    let a = LayoutAutomation::default();
    let idle = SmartCutChoice::make(&a, &[i.slides], &[i.host, i.guest], Some(i.slides), Some(i.guest), true);
    assert_eq!(idle, choice(LayoutPreset::Single, i.guest, &[i.guest]));
    // Nur Kameras, keine Fenster: der Sprecher
    let no_windows = SmartCutChoice::make(&a, &[], &[i.host], None, None, false);
    assert_eq!(no_windows, choice(LayoutPreset::Single, i.host, &[i.host]));
}

#[test]
fn automated_layouts_hide_the_rest_and_hand_work_stops_it() {
    let i = ids();
    let mut c = CompositionModel::default();
    c.sync_sources(&[i.slides, i.browser, i.host]);
    c.set_automation(Some(LayoutAutomation::default()));
    c.apply_automated(LayoutPreset::PictureInPicture, Some(i.browser), set(&[i.browser, i.host]), false);
    assert_eq!(c.visible_layers().iter().map(|l| l.source_id).collect::<HashSet<_>>(), set(&[i.browser, i.host]));
    assert!(c.layer(i.browser).unwrap().frame.approx_eq(&Rect::UNIT), "the window fills the picture");
    assert!(!c.layer(i.slides).unwrap().is_visible);

    // Eine Stiländerung lässt es laufen; das ausgeblendete Bild bleibt ausgeblendet
    c.style.gap = 0.02;
    c.restyle(false);
    assert!(c.automation.is_some());
    assert!(!c.layer(i.slides).unwrap().is_visible);

    // Mit dem Projekt gesichert
    let restored: CompositionModel = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
    assert_eq!(restored.automation, c.automation);

    // Eine Anordnung von Hand wählen schaltet es aus und zeigt wieder alles
    c.apply(LayoutPreset::Grid, None, false);
    assert!(c.automation.is_none());
    assert_eq!(c.visible_layers().len(), 3);

    // Ein Bild ziehen auch
    c.set_automation(Some(LayoutAutomation::default()));
    c.update_layer(i.host, |l| l.frame = Rect::new(0.1, 0.1, 0.3, 0.3));
    assert!(c.automation.is_none());
}

#[test]
fn windows_through_effects_are_content() {
    let mut p = Project::new("t");
    let window = p.add_node(NodeKind::Window, None, [0.0, 0.0]);
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let recording = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(camera, effect, Media::Video).unwrap();
    p.connect(effect, recording, Media::Video).unwrap();
    p.connect(window, recording, Media::Video).unwrap();
    assert!(p.shows_content(window));
    assert!(!p.shows_content(effect), "a camera through an effect is a person");
    assert_eq!(p.picture_source(effect), camera);
}

// ---------- Protokolle im Schnitt ----------

struct Logged {
    take: Uuid,
    window_a: Uuid,
    window_b: Uuid,
    camera: Uuid,
    microphone: Uuid,
    output_a: Uuid,
    output_b: Uuid,
    output_c: Uuid,
}

fn logged() -> Logged {
    let n = Uuid::new_v4;
    Logged { take: n(), window_a: n(), window_b: n(), camera: n(), microphone: n(), output_a: n(), output_b: n(), output_c: n() }
}

fn recording(l: &Logged, name: &str, output: Uuid) -> MediaItem {
    let mut m = MediaItem::new(name, MediaKind::Movie, &format!("C:/tmp/{name}.mp4"));
    m.video_duration = 40 * S;
    m.audio_duration = 40 * S;
    m.width = 1920;
    m.height = 1080;
    let mut track = AudioTrackInfo::new(2, "Mix");
    if output == l.output_c {
        track.source_ids = vec![l.microphone];
    }
    m.audio_tracks = vec![track];
    m.take_id = Some(l.take);
    m.output_id = Some(output);
    m
}

/// Fenster A, Fenster B und die Kamera, jedes in seiner eigenen Datei eines Takes.
fn logged_edit(l: &Logged, windows: &[(Uuid, f64, f64)]) -> (EditTimeline, Vec<TakeActivity>, Vec<Uuid>) {
    let mut t = EditTimeline::default();
    t.insert(&recording(l, "Window A", l.output_a), 0, 0, 0);
    t.insert(&recording(l, "Window B", l.output_b), 0, 1, 1);
    t.insert(&recording(l, "Camera", l.output_c), 0, 2, 2);
    let mut log = TakeActivity::new(l.take);
    log.pictures = [(l.output_a, vec![l.window_a]), (l.output_b, vec![l.window_b]), (l.output_c, vec![l.camera])].into();
    log.sounds = [(l.output_c, vec![l.microphone])].into();
    log.content = vec![l.window_a, l.window_b];
    log.windows = windows.iter().map(|(s, a, b)| Span { source: *s, start: *a, end: *b }).collect();
    log.speech = vec![Span { source: l.microphone, start: 0.0, end: 40.0 }];
    log.idle = vec![Span { source: l.take, start: 25.0, end: 37.0 }];
    let tracks = t.video_tracks().iter().map(|x| x.id).collect();
    (t, vec![log], tracks)
}

#[test]
fn clips_show_when_their_window_was_in_use() {
    let l = logged();
    let (t, logs, tracks) = logged_edit(&l, &[(l.window_a, 0.0, 10.0), (l.window_b, 10.0, 20.0), (l.window_a, 20.0, 40.0)]);
    let clip_a = t.clips_on(tracks[0])[0].clone();
    assert_eq!(t.activity(&clip_a, &logs).iter().map(|r| (r.start, r.end)).collect::<Vec<_>>(), vec![(0, 10 * S), (20 * S, 40 * S)]);
    let sound = t.clips_on(t.audio_tracks()[2].id)[0].clone();
    assert_eq!(t.activity(&sound, &logs).first().map(|r| r.kind), Some(ActivityKind::Speech));
    // Ein Clip, der später in seiner Datei beginnt: mit verschoben
    let mut trimmed = t.clone();
    trimmed.split(5 * S, &set(&[clip_a.id]));
    let second = trimmed.clips_on(tracks[0]).into_iter().find(|c| c.start == 5 * S).unwrap().clone();
    assert_eq!(trimmed.activity(&second, &logs).first().map(|r| r.start), Some(5 * S));
}

#[test]
fn smart_cut_follows_the_windows_and_the_speaker() {
    let l = logged();
    let (mut t, logs, tracks) = logged_edit(&l, &[(l.window_a, 0.0, 10.0), (l.window_b, 10.0, 20.0), (l.window_a, 20.0, 40.0)]);
    let a = LayoutAutomation { template: AutomationTemplate::WindowWithSpeaker, minimum_hold: 3.0, ..Default::default() };
    assert_eq!(t.smart_cut(&a, &logs), 5);
    assert_eq!(t.scenes.iter().map(|s| s.time).collect::<Vec<_>>(), [0, 10, 20, 25, 37].map(|x| x * S).to_vec());
    let shown: Vec<HashSet<Uuid>> = t.scenes.iter().map(|s| s.layout.layers.iter().filter(|l| l.is_visible).map(|l| l.source_id).collect()).collect();
    assert_eq!(shown[0], set(&[tracks[0], tracks[2]]), "window A big, the camera small");
    assert_eq!(t.scenes[0].layout.primary_source_id, Some(tracks[0]));
    assert_eq!(t.scenes[1].layout.primary_source_id, Some(tracks[1]));
    assert_eq!(shown[3], set(&[tracks[2]]), "nobody typed for 12 s: the speaker alone");
    assert_eq!(t.scenes[3].layout.preset, Some(LayoutPreset::Single));
    assert!(t.scenes[0].layout.automation.is_none());
}

#[test]
fn smart_cut_holds_every_picture_long_enough() {
    let l = logged();
    // Fenster A nur eine Sekunde mitten in Fenster B
    let (mut t, logs, tracks) = logged_edit(&l, &[(l.window_a, 0.0, 10.0), (l.window_b, 10.0, 20.0), (l.window_a, 20.0, 21.0), (l.window_b, 21.0, 40.0)]);
    let a = LayoutAutomation { template: AutomationTemplate::WindowWithSpeaker, minimum_hold: 3.0, ..Default::default() };
    t.smart_cut(&a, &logs);
    assert_eq!(t.scenes.iter().map(|s| s.time).collect::<Vec<_>>(), [0, 10, 25, 37].map(|x| x * S).to_vec());
    assert_eq!(t.scenes[1].layout.primary_source_id, Some(tracks[1]));
    assert_eq!(t.scenes[3].layout.primary_source_id, Some(tracks[1]));
    // Ohne Protokolle ändert sich nichts
    let mut plain = t.clone();
    assert_eq!(plain.smart_cut(&a, &[]), 0);
    assert_eq!(plain.scenes, t.scenes);
}

// ---- Whoever speaks

#[test]
fn speaker_templates_show_whoever_speaks() {
    let i = ids();
    let camera = Uuid::new_v4();
    let mut a = LayoutAutomation { template: AutomationTemplate::SpeakerOnly, ..Default::default() };
    let (content, people) = ([i.slides], [i.host, i.guest]);
    let c = SmartCutChoice::make(&a, &content, &people, Some(i.slides), Some(i.guest), false);
    assert_eq!(c, choice(LayoutPreset::Single, i.guest, &[i.guest]), "the window in use doesn't matter");
    let c = SmartCutChoice::make(&a, &content, &people, Some(i.slides), None, false);
    assert_eq!(c.and_then(|c| c.primary), Some(i.host), "nobody spoke yet: the first person");
    let c = SmartCutChoice::make(&a, &content, &[], None, None, false);
    assert_eq!(c, choice(LayoutPreset::Single, i.slides, &[i.slides]), "nobody to show: the window");

    a.template = AutomationTemplate::SpeakerWithEveryone;
    let c = SmartCutChoice::make(&a, &[], &[i.host, i.guest, camera], None, Some(camera), true);
    assert_eq!(c, choice(LayoutPreset::Presenter, camera, &[i.host, i.guest, camera]));
    let c = SmartCutChoice::make(&a, &[], &[i.host], None, Some(i.host), false);
    assert_eq!(c, choice(LayoutPreset::Single, i.host, &[i.host]));
    assert!(!AutomationTemplate::SpeakerOnly.follows_window());
    let both: Vec<AutomationTemplate> = AutomationTemplate::window_templates().into_iter().chain(AutomationTemplate::speaker_templates()).collect();
    assert_eq!(both, AutomationTemplate::ALL.to_vec());
    // The names in the project file are the Mac's
    assert_eq!(serde_json::to_string(&AutomationTemplate::SpeakerOnly).unwrap(), "\"speakerOnly\"");
    assert_eq!(serde_json::from_str::<AutomationTemplate>("\"speakerWithEveryone\"").unwrap(), AutomationTemplate::SpeakerWithEveryone);
}

#[test]
fn a_clearly_louder_voice_takes_the_lead() {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let talking = |list: &[(Uuid, f64)]| list.iter().copied().collect::<HashMap<Uuid, f64>>();
    // A speaks, B's microphone hears A more quietly: A stays in the lead
    assert_eq!(lead(Some(a), &talking(&[(a, -20.0), (b, -31.0)]), LEAD_MARGIN), Some(a));
    assert_eq!(lead(None, &talking(&[(a, -20.0), (b, -31.0)]), LEAD_MARGIN), Some(a));
    // Both about as loud (talking at once): whoever has it keeps it
    assert_eq!(lead(Some(b), &talking(&[(a, -20.0), (b, -23.0)]), LEAD_MARGIN), Some(b));
    // B now clearly louder
    assert_eq!(lead(Some(a), &talking(&[(a, -30.0), (b, -18.0)]), LEAD_MARGIN), Some(b));
    // A stopped: the loudest of the others
    assert_eq!(lead(Some(a), &talking(&[(b, -35.0)]), LEAD_MARGIN), Some(b));
    assert_eq!(lead(Some(a), &talking(&[]), LEAD_MARGIN), None);
    // Equally loud and nobody leading yet: the same one every time
    let first = lead(None, &talking(&[(a, -20.0), (b, -20.0)]), LEAD_MARGIN);
    assert_eq!(first, Some(a.max(b)));
}

#[test]
fn the_speaker_keeps_the_picture_until_another_voice_leads() {
    let (a, b, unlinked) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let has_voice = |id: Uuid| id == a || id == b;
    // A goes on while B's microphone hears them: A stays
    assert_eq!(SmartCutChoice::speaker(Some(a), &[a, b], Some(a), has_voice), Some(a));
    // B leads now
    assert_eq!(SmartCutChoice::speaker(Some(a), &[a, b], Some(b), has_voice), Some(b));
    // Nobody speaks: the last one stays
    assert_eq!(SmartCutChoice::speaker(Some(b), &[], None, has_voice), Some(b));
    // A camera without a microphone of its own keeps the picture while any sound speaks
    assert_eq!(SmartCutChoice::speaker(Some(unlinked), &[unlinked, a], Some(a), has_voice), Some(unlinked));
    assert_eq!(SmartCutChoice::speaker(Some(unlinked), &[a], Some(a), has_voice), Some(a));
    assert_eq!(SmartCutChoice::speaker(None, &[unlinked], None, has_voice), Some(unlinked));
}

#[test]
fn a_camera_speaks_with_its_microphone() {
    let mut p = Project::new("t");
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let other = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let cleanup = p.add_node(NodeKind::VoiceCleanup, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let recording = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(camera, effect, Media::Video).unwrap();
    p.connect(effect, recording, Media::Video).unwrap();
    p.connect(other, recording, Media::Video).unwrap();
    p.connect(microphone, cleanup, Media::Audio).unwrap();
    p.connect(cleanup, recording, Media::Audio).unwrap();
    assert_eq!(p.voice(effect), None, "not linked yet");

    p.node_mut(camera).unwrap().settings.camera.voice = Some(microphone);
    assert_eq!(p.voice(effect), Some(microphone), "through the effect");
    assert_eq!(p.voice(other), None);
    assert_eq!(p.voice(guest), Some(guest), "a guest speaks with their own sound");
    assert_eq!(p.sound_origins(cleanup), set(&[microphone]));
    assert_eq!(p.voice_candidates().iter().map(|n| n.id).collect::<Vec<_>>(), vec![microphone]);

    // Saved with the project, under the Mac's name
    let json = p.to_json();
    assert!(json.contains(&format!("\"voice\": \"{microphone}\"")) || json.contains(&format!("\"voice\":\"{microphone}\"")), "{json}");
    let loaded = Project::from_json(&json).unwrap();
    assert_eq!(loaded.node(camera).unwrap().settings.camera.voice, Some(microphone));
    assert_eq!(loaded.node(other).unwrap().settings.camera.voice, None);

    // Something else than a microphone is nobody's voice
    p.node_mut(other).unwrap().settings.camera.voice = Some(recording);
    assert_eq!(p.voice(other), None);
    // The microphone deleted: no voice any more
    p.remove_node(microphone);
    assert_eq!(p.voice(camera), None);
}

#[test]
fn smart_cut_in_the_edit_shows_whoever_leads() {
    // Two cameras, each in its own file with both microphones; each microphone hears both people
    // the whole time, but only one leads at a time.
    let l = logged();
    let (camera_b, microphone_b) = (Uuid::new_v4(), Uuid::new_v4());
    let mut t = EditTimeline::default();
    let mut first = recording(&l, "Camera A", l.output_a);
    first.audio_tracks.clear();
    let mut other = recording(&l, "Camera B", l.output_b);
    other.audio_tracks.clear();
    t.insert(&first, 0, 0, 0);
    t.insert(&other, 0, 1, 1);
    let mut log = TakeActivity::new(l.take);
    log.pictures = [(l.output_a, vec![l.camera]), (l.output_b, vec![camera_b])].into();
    log.sounds = [(l.output_a, vec![l.microphone, microphone_b]), (l.output_b, vec![l.microphone, microphone_b])].into();
    log.speech = vec![Span { source: l.microphone, start: 0.0, end: 40.0 }, Span { source: microphone_b, start: 0.0, end: 40.0 }];
    log.voices = [(l.camera, l.microphone), (camera_b, microphone_b)].into();
    log.lead = vec![
        Span { source: l.microphone, start: 0.0, end: 12.0 },
        Span { source: microphone_b, start: 12.0, end: 30.0 },
        Span { source: l.microphone, start: 30.0, end: 40.0 },
    ];
    let tracks: Vec<Uuid> = t.video_tracks().iter().map(|x| x.id).collect();
    let a = LayoutAutomation { template: AutomationTemplate::SpeakerOnly, minimum_hold: 3.0, ..Default::default() };
    assert_eq!(t.smart_cut(&a, &[log.clone()]), 3);
    assert_eq!(t.scenes.iter().map(|s| s.time).collect::<Vec<_>>(), [0, 12, 30].map(|x| x * S).to_vec());
    assert_eq!(t.scenes.iter().map(|s| s.layout.primary_source_id).collect::<Vec<_>>(), vec![Some(tracks[0]), Some(tracks[1]), Some(tracks[0])]);
    let shown: Vec<HashSet<Uuid>> = t.scenes.iter().map(|s| s.layout.layers.iter().filter(|l| l.is_visible).map(|l| l.source_id).collect()).collect();
    assert_eq!(shown, vec![set(&[tracks[0]]), set(&[tracks[1]]), set(&[tracks[0]])]);

    // Without the links the two files cannot be told apart: both "speak" all the time
    log.voices.clear();
    let mut plain = t.clone();
    assert_eq!(plain.smart_cut(&a, &[log.clone()]), 1);
    // A log written before there were voices still reads
    let old = serde_json::to_string(&log).unwrap().replace("\"lead\":", "\"ignored\":").replace("\"voices\":", "\"ignoredToo\":");
    let read: TakeActivity = serde_json::from_str(&old).unwrap();
    assert!(read.lead.is_empty() && read.voices.is_empty());
    assert_eq!(read.speech.len(), 2);
}

#[test]
fn the_project_keeps_the_logs() {
    let l = logged();
    let mut p = Project::new("t");
    let mut log = TakeActivity::new(l.take);
    log.windows = vec![Span { source: l.window_a, start: 1.0, end: 2.0 }];
    p.take_activity = vec![log.clone()];
    let loaded = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(loaded.take_activity, vec![log]);
}
