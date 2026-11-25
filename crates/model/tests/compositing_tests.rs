//! Compositing: pictures and sound combined like an output and sent on to outputs; a guest
//! brought into the picture; what goes back to a guest as sound (Mac: `Tests/CompositingTests.swift`).

use mc_model::canvas::{self, has_footer, node_height, rows};
use mc_model::composition::{LayoutPreset, PORTRAIT};
use mc_model::settings::Orientation;
use mc_model::{ConnectError, Media, NodeKind, Project, Uuid};

fn layers(p: &Project, id: Uuid) -> Vec<Uuid> {
    p.node(id).unwrap().composition.layers.iter().map(|l| l.source_id).collect()
}

fn channels(p: &Project, id: Uuid) -> Vec<Uuid> {
    p.node(id).unwrap().mix.channels.iter().map(|c| c.source_id).collect()
}

#[test]
fn compositing_combines_and_sends_on() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
    let recording = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);

    let kind = NodeKind::Compositing;
    assert!(!kind.is_source());
    assert!(!kind.is_output(), "it records nothing itself");
    assert!(kind.has_program());
    assert!(kind.arranges_video());
    p.connect(camera, compositing, Media::Video).unwrap();
    p.connect(microphone, compositing, Media::Audio).unwrap();
    p.connect(compositing, recording, Media::Video).unwrap();
    p.connect(compositing, recording, Media::Audio).unwrap();
    assert_eq!(p.connect(recording, compositing, Media::Video), Err(ConnectError::Cycle));

    assert_eq!(layers(&p, compositing), vec![camera]);
    assert_eq!(channels(&p, compositing), vec![microphone]);
    assert_eq!(layers(&p, recording), vec![compositing]);
    assert_eq!(channels(&p, recording), vec![compositing]);
    assert_eq!(p.outputs().iter().map(|n| n.id).collect::<Vec<_>>(), vec![recording], "only real outputs record");
    assert_eq!(p.chain_depth(recording), 1, "the recording reads the mix after it is made");
    assert_eq!(p.chain_depth(compositing), 0);
    assert!(p.shows_content(compositing), "a whole picture, not a person");

    // Its shape follows its settings, and it is saved with the project.
    p.node_mut(compositing).unwrap().settings.compositing.orientation = Orientation::Portrait;
    p.sync_composition_aspect(compositing);
    let node = p.node(compositing).unwrap();
    assert!((node.composition.aspect - PORTRAIT).abs() < 0.001);
    assert_eq!(node.output_size(), (1080, 1920));
    assert_eq!(node.output_frame_rate(), 30);
    let loaded = Project::from_json(&p.to_json()).unwrap();
    let node = loaded.node(compositing).unwrap();
    assert_eq!(node.kind, NodeKind::Compositing);
    assert_eq!(node.settings.compositing.orientation, Orientation::Portrait);
    assert!((node.composition.aspect - PORTRAIT).abs() < 0.001);
    assert_eq!(layers(&loaded, compositing), vec![camera]);
    assert_eq!(channels(&loaded, compositing), vec![microphone]);
}

#[test]
fn a_project_saved_before_compositing_still_opens() {
    // No `compositing` among a node's settings: the defaults apply.
    let mut p = Project::default();
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let mut json: serde_json::Value = serde_json::from_str(&p.to_json()).unwrap();
    json["nodes"][0]["settings"].as_object_mut().unwrap().remove("compositing").unwrap();
    let loaded = Project::from_json(&json.to_string()).unwrap();
    assert_eq!(loaded.node(file).unwrap().settings.compositing, Default::default());
}

#[test]
fn bringing_a_guest_into_the_picture() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let filter = p.add_node(NodeKind::FilterEffect, None, [0.0, 0.0]);
    let window = p.add_node(NodeKind::Window, None, [0.0, 0.0]);
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, Some("Maya"), [0.0, 0.0]);
    p.connect(camera, filter, Media::Video).unwrap();
    p.connect(filter, guest, Media::Video).unwrap();
    p.connect(window, guest, Media::Video).unwrap();
    p.connect(microphone, guest, Media::Audio).unwrap();
    assert!(p.program_showing(guest).is_none());

    let compositing = p.bring_into_picture(guest, [400.0, 0.0]).unwrap();
    let node = p.node(compositing).unwrap();
    assert_eq!(node.kind, NodeKind::Compositing);
    assert_eq!(node.position, [400.0, 0.0]);
    assert!(mc_model::i18n::all("Gespräch mit Maya", "Conversation with Maya").contains(&node.name.as_str()));
    // The same pictures and sound as the guest gets, plus the guest.
    assert_eq!(p.inputs(compositing, Media::Video), vec![filter, window, guest]);
    assert_eq!(p.inputs(compositing, Media::Audio), vec![microphone, guest]);
    assert_eq!(channels(&p, compositing), vec![microphone, guest]);
    // What goes back to the guest stays as it is.
    assert_eq!(p.inputs(guest, Media::Video), vec![filter, window]);
    assert_eq!(p.inputs(guest, Media::Audio), vec![microphone]);
    // The window big, the people small.
    assert_eq!(node.composition.preset, Some(LayoutPreset::Presenter));
    assert_eq!(node.composition.primary_source_id, Some(window));
    assert_eq!(p.program_showing(guest).map(|n| n.id), Some(compositing));

    // Smart Cut sees the window as content, the camera and the guest as people.
    let inputs = p.inputs(compositing, Media::Video);
    assert_eq!(inputs.iter().copied().filter(|i| p.shows_content(*i)).collect::<Vec<_>>(), vec![window]);
    assert_eq!(inputs.iter().copied().filter(|i| !p.shows_content(*i)).collect::<Vec<_>>(), vec![filter, guest]);
}

#[test]
fn a_guest_with_only_a_camera_sits_side_by_side() {
    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    p.connect(camera, guest, Media::Video).unwrap();
    let compositing = p.bring_into_picture(guest, [0.0, 0.0]).unwrap();
    let c = &p.node(compositing).unwrap().composition;
    assert_eq!(c.preset, Some(LayoutPreset::SideBySide));
    assert_eq!(c.visible_layers().len(), 2);
    // Only guests are brought in.
    assert!(p.bring_into_picture(camera, [0.0, 0.0]).is_none());
}

#[test]
fn a_guest_who_sees_nothing_yet_is_shown_alone_and_several_pictures_make_a_grid() {
    let mut p = Project::default();
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let alone = p.bring_into_picture(guest, [0.0, 0.0]).unwrap();
    assert_eq!(p.node(alone).unwrap().composition.preset, Some(LayoutPreset::Single));
    assert_eq!(layers(&p, alone), vec![guest]);

    let mut p = Project::default();
    let first = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let second = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    p.connect(first, guest, Media::Video).unwrap();
    p.connect(second, guest, Media::Video).unwrap();
    let grid = p.bring_into_picture(guest, [0.0, 0.0]).unwrap();
    let c = &p.node(grid).unwrap().composition;
    assert_eq!(c.preset, Some(LayoutPreset::Grid));
    assert_eq!(c.visible_layers().len(), 3);
}

#[test]
fn a_guest_into_compositing_gets_it_back() {
    let mut p = Project::default();
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
    p.connect_from_ui(guest, compositing, Media::Video).unwrap();
    assert_eq!(p.inputs(guest, Media::Video), vec![compositing]);
    assert_eq!(p.inputs(guest, Media::Audio), vec![compositing]);
    // A picture plugged in directly takes over from the compositing's.
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    p.connect(camera, guest, Media::Video).unwrap();
    assert_eq!(p.inputs(guest, Media::Video), vec![camera]);
}

#[test]
fn a_guest_hears_their_inputs_without_their_own_voice() {
    let mut p = Project::default();
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let music = p.add_node(NodeKind::SystemAudio, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    assert!(p.guest_return_mix(guest).channels.is_empty(), "nothing connected: silence");

    // A source plugged in directly is heard as it is.
    let direct = p.connect(microphone, guest, Media::Audio).unwrap();
    let mix = p.guest_return_mix(guest);
    assert_eq!(mix.channels.iter().map(|c| c.source_id).collect::<Vec<_>>(), vec![microphone]);
    assert_eq!(mix.channels[0].gain_db, 0.0);

    // An output or compositing is heard as the channels of its mixer, with its faders – and
    // without the guest, who goes into it too.
    let conversation = p.add_node(NodeKind::Compositing, None, [0.0, 0.0]);
    for from in [microphone, music, guest] {
        p.connect(from, conversation, Media::Audio).unwrap();
    }
    p.connect(conversation, guest, Media::Audio).unwrap();
    {
        let mix = &mut p.node_mut(conversation).unwrap().mix;
        mix.update(microphone, |c| c.gain_db = -3.0);
        mix.update(music, |c| {
            c.gain_db = -6.0;
            c.pan = 0.5;
        });
    }
    let mix = p.guest_return_mix(guest);
    assert_eq!(mix.channels.iter().map(|c| c.source_id).collect::<Vec<_>>(), vec![microphone, music], "each once, the guest never");
    assert_eq!(mix.channel(microphone).unwrap().gain_db, 0.0, "plugged in directly as well: as it is");
    assert_eq!(mix.channel(music).map(|c| (c.gain_db, c.pan, c.is_muted)), Some((-6.0, 0.5, false)));
    p.disconnect(direct);
    assert_eq!(p.guest_return_mix(guest).channel(microphone).unwrap().gain_db, -3.0);

    // Muted there is muted here; a solo there silences the others here.
    p.node_mut(conversation).unwrap().mix.update(music, |c| c.is_muted = true);
    assert!(p.guest_return_mix(guest).channel(music).unwrap().is_muted);
    p.node_mut(conversation).unwrap().mix.update(music, |c| c.is_muted = false);
    p.node_mut(conversation).unwrap().mix.update(guest, |c| c.is_soloed = true);
    let mix = p.guest_return_mix(guest);
    assert!(mix.channels.iter().all(|c| c.is_muted && !c.is_soloed), "only the guest is soloed: they hear nothing");

    // Through a recording behind the compositing, the compositing is one channel of that mixer.
    let mut p = Project::default();
    let microphone = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let recording = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(microphone, recording, Media::Audio).unwrap();
    p.connect_from_ui(guest, recording, Media::Audio).unwrap();
    assert_eq!(p.inputs(guest, Media::Audio), vec![recording]);
    assert_eq!(p.guest_return_mix(guest).channels.iter().map(|c| c.source_id).collect::<Vec<_>>(), vec![microphone]);
}

#[test]
fn a_new_node_goes_where_none_is() {
    let mut p = Project::default();
    assert_eq!(canvas::free_spot(&p, [300.0, 40.0], NodeKind::Compositing), [300.0, 40.0]);
    let first = p.add_node(NodeKind::FileRecorder, None, [300.0, 40.0]);
    let height = node_height(NodeKind::FileRecorder);
    // right on another node: below it
    assert_eq!(canvas::free_spot(&p, [300.0, 40.0], NodeKind::Compositing), [300.0, 40.0 + height + 24.0]);
    // … and below the one that is there already
    let second = p.add_node(NodeKind::Stream, None, [320.0, 40.0 + height + 24.0]);
    let spot = canvas::free_spot(&p, [300.0, 60.0], NodeKind::Compositing);
    assert_eq!(spot, [300.0, p.node(second).unwrap().position[1] + node_height(NodeKind::Stream) + 24.0]);
    // next to them there is room
    assert_eq!(canvas::free_spot(&p, [700.0, 40.0], NodeKind::Compositing), [700.0, 40.0]);
    let _ = first;
}

#[test]
fn on_the_canvas_compositing_looks_like_an_output_and_sits_before_them() {
    assert_eq!(rows(NodeKind::Compositing), vec![Media::Video, Media::Audio]);
    assert!(has_footer(NodeKind::Compositing));
    assert_eq!(node_height(NodeKind::Compositing), node_height(NodeKind::FileRecorder));

    let mut p = Project::default();
    let camera = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 300.0]);
    let compositing = p.add_node(NodeKind::Compositing, None, [0.0, 600.0]);
    let recording = p.add_node(NodeKind::FileRecorder, None, [0.0, 900.0]);
    p.connect(camera, compositing, Media::Video).unwrap();
    p.connect_from_ui(guest, compositing, Media::Video).unwrap();
    p.connect(compositing, recording, Media::Video).unwrap();
    let placed = canvas::rearranged(&p);
    let x = |id: Uuid| placed[&id][0];
    // The way back to the guest does not count: the guest stays with the sources.
    assert_eq!(x(camera), x(guest));
    assert!(x(camera) < x(compositing));
    assert!(x(compositing) < x(recording));
}
