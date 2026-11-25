//! Sources switched off on the node: remembered in the project, left out by the engine, named
//! when a recording starts without them (Mac: `Tests/SwitchOffTests.swift`).

use mc_model::settings::NodeSettings;
use mc_model::{Media, NodeKind, Project, Uuid};
use std::collections::HashSet;

fn ids(nodes: Vec<&mc_model::Node>) -> HashSet<Uuid> {
    nodes.into_iter().map(|n| n.id).collect()
}

#[test]
fn which_nodes_have_a_power_switch() {
    use NodeKind::*;
    for kind in [Camera, Microphone, Screen, Window, SystemAudio, TestPattern, TestTone] {
        assert!(kind.can_switch_off(), "{kind:?}");
        assert!(kind.has_power_switch(), "{kind:?}");
    }
    for kind in [Guest, GuestScreen, FileRecorder, Stream, VirtualCamera, Compositing] {
        assert!(!kind.can_switch_off(), "{kind:?}");
        assert!(!kind.has_power_switch(), "{kind:?}");
    }
    assert!(BackgroundEffect.has_power_switch(), "effects keep their bypass");
    assert!(!BackgroundEffect.can_switch_off());
    assert!(VoiceCleanup.has_power_switch());
}

#[test]
fn the_switch_is_remembered_per_node() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    for id in [camera, effect, guest] {
        p.node_mut(id).unwrap().set_off(true);
    }
    let node = |id| p.node(id).unwrap();
    assert!(node(camera).settings.switched_off);
    assert!(node(camera).is_switched_off_source());
    assert!(node(camera).is_off());
    assert!(node(effect).is_bypassed(), "an effect's power button is its bypass");
    assert!(node(effect).is_off());
    assert!(!node(effect).settings.switched_off);
    assert!(!node(effect).is_switched_off_source());
    assert!(!node(guest).is_off(), "guests have no power switch");

    let loaded = Project::from_json(&p.to_json()).unwrap();
    assert!(loaded.node(camera).unwrap().is_switched_off_source());
    assert!(loaded.node(effect).unwrap().is_bypassed());
    let old: NodeSettings = serde_json::from_str("{}").unwrap();
    assert!(!old.switched_off, "projects from before the switch have everything on");

    p.node_mut(camera).unwrap().set_off(false);
    assert!(!p.node(camera).unwrap().is_off());
}

#[test]
fn connections_and_places_stay_when_a_source_is_switched_off() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(camera, effect, Media::Video).unwrap();
    p.connect(effect, file, Media::Video).unwrap();
    p.connect(microphone, file, Media::Audio).unwrap();
    let before = (p.connections.clone(), p.node(file).unwrap().composition.clone(), p.node(file).unwrap().mix.clone());
    p.node_mut(camera).unwrap().set_off(true);
    p.node_mut(microphone).unwrap().set_off(true);
    let node = p.node(file).unwrap();
    assert_eq!((p.connections.clone(), node.composition.clone(), node.mix.clone()), before);
    assert_eq!(p.inputs(file, Media::Video), vec![effect]);
}

#[test]
fn switched_off_sources_feeding_an_output() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let host_camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::FilterEffect, None, [0.0, 0.0]);
    let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(camera, effect, Media::Video).unwrap();
    p.connect(effect, compositing, Media::Video).unwrap();
    p.connect(microphone, compositing, Media::Audio).unwrap();
    p.connect(compositing, file, Media::Video).unwrap();
    p.connect(compositing, file, Media::Audio).unwrap();
    p.connect(screen, file, Media::Video).unwrap();
    // What goes back to a guest doesn't come out of the guest again.
    p.connect(host_camera, guest, Media::Video).unwrap();
    p.connect(guest, file, Media::Video).unwrap();

    assert!(p.switched_off_sources_feeding(file).is_empty());
    assert!(p.switched_off_in_recording().is_empty());
    for id in [camera, microphone, host_camera] {
        p.node_mut(id).unwrap().set_off(true);
    }
    assert_eq!(ids(p.switched_off_sources_feeding(file)), HashSet::from([camera, microphone]), "through effects and the compositing, not through the guest");
    p.node_mut(effect).unwrap().set_off(true);
    assert_eq!(ids(p.switched_off_sources_feeding(file)), HashSet::from([camera, microphone]), "a bypassed effect still passes the camera on");

    // What a recording says when it starts: each name once, only what it would have recorded
    let mut names = p.switched_off_in_recording();
    names.sort();
    let mut expected = vec![p.node(camera).unwrap().name.clone(), p.node(microphone).unwrap().name.clone()];
    expected.sort();
    assert_eq!(names, expected);
    let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
    p.connect(compositing, stream, Media::Video).unwrap();
    assert_eq!(p.switched_off_in_recording().len(), 2, "the same sources through a second output are named once");
}

#[test]
fn sound_moved_earlier() {
    let mut p = Project::default();
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let system = p.add_node(NodeKind::SystemAudio, None, [0.0, 0.0]);
    let tone = p.add_node(NodeKind::TestTone, None, [0.0, 0.0]);
    assert_eq!(p.node(microphone).unwrap().sound_advance(), 0.0);
    p.node_mut(microphone).unwrap().settings.microphone.sync_offset_ms = 80.0;
    assert_eq!(p.node(microphone).unwrap().sound_advance(), 0.0, "a delay needs no wait");
    p.node_mut(microphone).unwrap().settings.microphone.sync_offset_ms = -150.0;
    assert!((p.node(microphone).unwrap().sound_advance() - 0.15).abs() < 1e-9);
    p.node_mut(system).unwrap().settings.system_audio.sync_offset_ms = -40.0;
    assert!((p.node(system).unwrap().sound_advance() - 0.04).abs() < 1e-9);
    assert_eq!(p.node(tone).unwrap().sound_advance(), 0.0);
    p.node_mut(microphone).unwrap().set_off(true);
    assert_eq!(p.node(microphone).unwrap().sound_advance(), 0.0, "switched off, there is nothing to wait for");
    assert_eq!(mc_model::settings::AUDIO_DELAY_RANGE, -400.0..=500.0);
}
