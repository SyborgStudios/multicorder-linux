//! Portiert aus den Mac-Tests (`Tests/LayoutEngineTests.swift`, `ProjectModelTests.swift`,
//! `CanvasLayoutTests.swift`), soweit sie das Modell betreffen.

use mc_model::canvas::{self, node_height, port_y, NODE_WIDTH};
use mc_model::composition::{arrange, LayoutPreset, LayoutStyle, PipCorner, Rect, LANDSCAPE, PORTRAIT};
use mc_model::settings::{AudioCodec, Container, FileRecorderSettings, NodeSettings, Orientation, OverlayPosition, TextStyle, VideoCodec};
use mc_model::templates::{build, Devices, Template};
use mc_model::{CompositionModel, ConnectError, LayerPlacement, Media, NodeKind, Project, Uuid};
use std::collections::HashMap;

fn ids(n: usize) -> Vec<Uuid> {
    (0..n).map(|_| Uuid::new_v4()).collect()
}

fn by_id(layers: Vec<LayerPlacement>) -> HashMap<Uuid, LayerPlacement> {
    layers.into_iter().map(|l| (l.source_id, l)).collect()
}

fn inside(r: &Rect) -> bool {
    r.x >= -1e-9 && r.y >= -1e-9 && r.max_x() <= 1.0 + 1e-9 && r.max_y() <= 1.0 + 1e-9
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

// ---------- Layout ----------

#[test]
fn single_source_is_always_full_frame() {
    let a = ids(1);
    for p in LayoutPreset::ALL {
        let l = by_id(arrange(p, &a, None, &LayoutStyle::default(), LANDSCAPE, &[]));
        assert!(l[&a[0]].frame.approx_eq(&Rect::UNIT), "{p:?}");
        assert!(l[&a[0]].is_visible);
    }
}

#[test]
fn full_screen_shows_only_primary() {
    let s = ids(2);
    let l = by_id(arrange(LayoutPreset::Single, &s, Some(s[1]), &LayoutStyle::default(), LANDSCAPE, &[]));
    assert!(l[&s[1]].is_visible && l[&s[1]].frame.approx_eq(&Rect::UNIT));
    assert!(!l[&s[0]].is_visible);
}

#[test]
fn side_by_side_splits_width() {
    let s = ids(2);
    let l = by_id(arrange(LayoutPreset::SideBySide, &s, None, &LayoutStyle::default(), LANDSCAPE, &[]));
    assert!(close(l[&s[0]].frame.w, 0.5));
    assert!(close(l[&s[1]].frame.x, 0.5));
    assert!(close(l[&s[0]].frame.h, 1.0));
}

#[test]
fn picture_in_picture_puts_small_window_in_corner() {
    let s = ids(2);
    let style = LayoutStyle { pip_corner: PipCorner::BottomRight, pip_size: 0.25, ..Default::default() };
    let layers = arrange(LayoutPreset::PictureInPicture, &s, Some(s[0]), &style, LANDSCAPE, &[]);
    assert_eq!(layers[0].source_id, s[0], "primary is drawn first (behind)");
    let pip = &layers[1].frame;
    assert!(close(pip.w, 0.25));
    assert!(pip.x > 0.5 && pip.y > 0.5 && pip.max_x() <= 1.0 && pip.max_y() <= 1.0);
}

#[test]
fn grid_tiles_do_not_overlap_and_stay_inside() {
    let s = ids(5);
    let layers = arrange(LayoutPreset::Grid, &s, None, &LayoutStyle::default(), LANDSCAPE, &[]);
    for l in &layers {
        assert!(inside(&l.frame));
    }
    for i in 0..layers.len() {
        for j in i + 1..layers.len() {
            let (a, b) = (&layers[i].frame, &layers[j].frame);
            let w = (a.max_x().min(b.max_x()) - a.x.max(b.x)).max(0.0);
            let h = (a.max_y().min(b.max_y()) - a.y.max(b.y)).max(0.0);
            assert!(w * h < 1e-9);
        }
    }
}

#[test]
fn preset_keeps_per_layer_crop() {
    let s = ids(2);
    let mut cropped = LayerPlacement::new(s[1]);
    cropped.crop = Rect::new(0.1, 0.1, 0.5, 0.5);
    cropped.content_mode = mc_model::composition::ContentMode::Fit;
    let l = by_id(arrange(LayoutPreset::SideBySide, &s, None, &LayoutStyle::default(), LANDSCAPE, &[cropped.clone()]));
    assert_eq!(l[&s[1]].crop, cropped.crop);
    assert_eq!(l[&s[1]].content_mode, cropped.content_mode);
}

#[test]
fn gap_insets_tiles() {
    let s = ids(2);
    let style = LayoutStyle { gap: 0.02, ..Default::default() };
    let l = by_id(arrange(LayoutPreset::SideBySide, &s, None, &style, LANDSCAPE, &[]));
    assert!(close(l[&s[0]].frame.x, 0.02));
    assert!(close(l[&s[1]].frame.max_x(), 0.98));
}

#[test]
fn presenter_keeps_side_tiles_inside() {
    let s = ids(3);
    for l in arrange(LayoutPreset::Presenter, &s, Some(s[0]), &LayoutStyle::default(), LANDSCAPE, &[]) {
        assert!(inside(&l.frame), "{:?}", l.frame);
    }
}

#[test]
fn composition_scene_recall() {
    let s = ids(2);
    let mut c = mc_model::CompositionModel::default();
    c.sync_sources(&s);
    c.apply(LayoutPreset::SideBySide, None, false);
    let scene = c.save_scene(Some("Two"));
    c.apply(LayoutPreset::Single, None, false);
    assert_eq!(c.visible_layers().len(), 1);
    c.recall(scene);
    assert_eq!(c.visible_layers().len(), 2);
    assert_eq!(c.preset, None, "a recalled scene is a custom arrangement");
}

#[test]
fn direct_manipulation_switches_to_custom() {
    let s = ids(1);
    let mut c = mc_model::CompositionModel::default();
    c.sync_sources(&s);
    assert_eq!(c.preset, Some(LayoutPreset::Single));
    c.update_layer(s[0], |l| l.frame = Rect::new(0.1, 0.1, 0.5, 0.5));
    assert_eq!(c.preset, None);
    c.apply(LayoutPreset::Single, None, false);
    c.update_layer(s[0], |l| l.crop = Rect::new(0.0, 0.0, 0.5, 0.5));
    assert_eq!(c.preset, Some(LayoutPreset::Single), "crop keeps the preset");
}

#[test]
fn portrait_side_by_side_stacks() {
    let s = ids(2);
    let l = by_id(arrange(LayoutPreset::SideBySide, &s, None, &LayoutStyle::default(), PORTRAIT, &[]));
    assert!(l[&s[0]].frame.approx_eq(&Rect::new(0.0, 0.0, 1.0, 0.5)));
    assert!(l[&s[1]].frame.approx_eq(&Rect::new(0.0, 0.5, 1.0, 0.5)));
    assert_eq!(LayoutPreset::SideBySide.label(PORTRAIT), "Übereinander");
}

#[test]
fn portrait_grid_has_more_rows() {
    let two = ids(2);
    let l = by_id(arrange(LayoutPreset::Grid, &two, None, &LayoutStyle::default(), PORTRAIT, &[]));
    assert!(close(l[&two[0]].frame.w, 1.0));
    assert!(close(l[&two[1]].frame.y, 0.5));
    let five = ids(5);
    let layers = arrange(LayoutPreset::Grid, &five, None, &LayoutStyle::default(), PORTRAIT, &[]);
    let mut rows: HashMap<i64, usize> = HashMap::new();
    for l in &layers {
        *rows.entry((l.frame.y * 1000.0).round() as i64).or_default() += 1;
        assert!(inside(&l.frame));
    }
    assert_eq!(rows.len(), 3);
    assert_eq!(*rows.values().max().unwrap(), 2);
}

#[test]
fn portrait_pip_keeps_16_by_9_pixels() {
    let s = ids(2);
    let l = by_id(arrange(LayoutPreset::PictureInPicture, &s, Some(s[0]), &LayoutStyle::default(), PORTRAIT, &[]));
    let pip = l[&s[1]].frame;
    assert!((pip.w / pip.h * PORTRAIT - 16.0 / 9.0).abs() < 0.001);
    assert!(pip.w > 0.4);
    assert!(inside(&pip));
}

#[test]
fn portrait_presenter_puts_main_on_top() {
    let s = ids(3);
    let l = by_id(arrange(LayoutPreset::Presenter, &s, Some(s[0]), &LayoutStyle::default(), PORTRAIT, &[]));
    assert!(close(l[&s[0]].frame.y, 0.0) && close(l[&s[0]].frame.w, 1.0));
    assert!(l[&s[1]].frame.y > l[&s[0]].frame.max_y() - 1e-9);
    assert!(l[&s[2]].frame.x > l[&s[1]].frame.max_x() - 1e-9);
    for v in l.values() {
        assert!(inside(&v.frame));
    }
}

#[test]
fn switching_output_to_portrait_rearranges() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(screen, file, Media::Video).unwrap();
    p.connect(cam, file, Media::Video).unwrap();
    p.node_mut(file).unwrap().composition.apply(LayoutPreset::SideBySide, None, false);
    assert!(close(p.node(file).unwrap().composition.layer(screen).unwrap().frame.h, 1.0));
    p.node_mut(file).unwrap().settings.file_recorder.orientation = Orientation::Portrait;
    p.sync_composition_aspect(file);
    let n = p.node(file).unwrap();
    assert!(close(n.composition.aspect, PORTRAIT));
    assert!(close(n.composition.layer(screen).unwrap().frame.h, 0.5));
    assert_eq!(n.settings.file_recorder.video_size(), (1080, 1920));
}

// ---------- Projekt ----------

#[test]
fn connection_rules() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let mic = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    assert!(p.connect(cam, file, Media::Video).is_ok());
    assert_eq!(p.connect(cam, file, Media::Video), Err(ConnectError::Duplicate));
    assert_eq!(p.connect(mic, file, Media::Video), Err(ConnectError::Incompatible));
    assert_eq!(p.connect(cam, mic, Media::Video), Err(ConnectError::Incompatible));
    assert_eq!(p.connect(file, file, Media::Video), Err(ConnectError::SameNode));
    assert!(p.connect(mic, file, Media::Audio).is_ok());
    assert_eq!(p.inputs(file, Media::Video), vec![cam]);
    assert_eq!(p.inputs(file, Media::Audio), vec![mic]);
}

#[test]
fn chained_outputs_and_cycles() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let virt = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(cam, virt, Media::Video).unwrap();
    p.connect(virt, file, Media::Video).unwrap();
    assert_eq!(p.connect(file, virt, Media::Video), Err(ConnectError::Cycle));
    assert_eq!(p.chain_depth(file), 1);
    assert_eq!(p.chain_depth(virt), 0);
}

#[test]
fn connecting_keeps_composition_and_mix_in_sync() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let mic = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(cam, file, Media::Video).unwrap();
    assert_eq!(p.node(file).unwrap().composition.sources(), vec![cam]);
    assert_eq!(p.node(file).unwrap().composition.preset, Some(LayoutPreset::Single));
    p.connect(screen, file, Media::Video).unwrap();
    let c = &p.node(file).unwrap().composition;
    assert_eq!(c.preset, Some(LayoutPreset::PictureInPicture));
    assert_eq!(c.primary_source_id, Some(screen));
    assert_eq!(c.visible_layers().len(), 2);
    p.connect(mic, file, Media::Audio).unwrap();
    assert_eq!(p.node(file).unwrap().mix.channels.iter().map(|c| c.source_id).collect::<Vec<_>>(), vec![mic]);
    p.remove_node(screen);
    assert_eq!(p.node(file).unwrap().composition.sources(), vec![cam]);
    assert!(p.connections.iter().all(|c| c.from != screen));
}

#[test]
fn project_round_trip() {
    let mut p = Project::new("Round Trip");
    let cam = p.add_node(NodeKind::Camera, None, [10.0, 20.0]);
    p.node_mut(cam).unwrap().settings.camera.mirrored = true;
    let file = p.add_node(NodeKind::FileRecorder, None, [400.0, 20.0]);
    p.node_mut(file).unwrap().settings.file_recorder.video_codec = VideoCodec::Hevc;
    p.connect(cam, file, Media::Video).unwrap();
    p.node_mut(file).unwrap().composition.save_scene(Some("Main"));
    let restored = Project::from_json(&p.to_json()).unwrap();
    assert_eq!(restored.name, "Round Trip");
    assert_eq!(restored.nodes.len(), 2);
    assert!(restored.node(cam).unwrap().settings.camera.mirrored);
    assert_eq!(restored.node(file).unwrap().settings.file_recorder.video_codec, VideoCodec::Hevc);
    assert_eq!(restored.node(file).unwrap().composition.scenes[0].name, "Main");
    assert_eq!(restored.connections.len(), 1);
}

#[test]
fn decoding_is_tolerant() {
    let json = r#"{
      "name": "Old File",
      "nodes": [
        {"id": "6E2F5C3A-4B0D-4D5B-9C6E-2A7F1D3B8E41", "kind": "camera", "name": "Cam",
         "position": [10, 20], "settings": {"camera": {"resolution": "hd720", "futureField": 1}}},
        {"id": "A1C3E5F7-2B4D-4F6A-8C0E-1D3F5B7A9C2E", "kind": "hologram", "name": "Future",
         "position": [0, 0], "settings": {}},
        {"id": "B2D4F6A8-3C5E-4A7B-9D1F-2E4A6C8B0D3F", "kind": "fileRecorder", "name": "File",
         "position": [0, 0], "settings": {"fileRecorder": {"videoCodec": "av2"}}}
      ],
      "connections": [{"id": "C2D4F6A8-3C5E-4A7B-9D1F-2E4A6C8B0D3F", "from": "A1C3E5F7-2B4D-4F6A-8C0E-1D3F5B7A9C2E",
                       "to": "B2D4F6A8-3C5E-4A7B-9D1F-2E4A6C8B0D3F", "media": "video"}]
    }"#;
    let p = Project::from_json(json).unwrap();
    assert_eq!(p.nodes.len(), 2, "the unknown node kind is skipped");
    assert_eq!(p.nodes[0].settings.camera.resolution, mc_model::settings::CameraResolution::Hd720);
    assert_eq!(p.nodes[0].settings.camera.frame_rate, 30, "missing values use defaults");
    assert_eq!(p.nodes[1].settings.file_recorder.video_codec, VideoCodec::H264, "unknown values use defaults");
    assert!(p.connections.is_empty(), "wires to missing nodes are dropped");
}

#[test]
fn file_extensions() {
    let mut s = FileRecorderSettings::default();
    assert_eq!(s.file_extension(true, 1), "mp4");
    s.container = Container::Mov;
    assert_eq!(s.file_extension(true, 1), "mov");
    assert_eq!(FileRecorderSettings::default().file_extension(false, 1), "m4a");
    let pcm = FileRecorderSettings { audio_codec: AudioCodec::Pcm, ..Default::default() };
    assert_eq!(pcm.file_extension(false, 1), "wav");
    assert_eq!(pcm.file_extension(false, 3), "mov");
    assert_eq!(pcm.file_extension(true, 1), "mov", "PCM needs MOV");
}

#[test]
fn unique_names() {
    let mut p = Project::default();
    let a = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let b = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    assert_eq!(p.node(a).unwrap().name, "Aufnahme");
    assert_eq!(p.node(b).unwrap().name, "Aufnahme 2");
}

#[test]
fn background_effect_connections() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let mic = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    assert!(!NodeKind::BackgroundEffect.is_source());
    assert_eq!(p.sources().iter().map(|n| n.id).collect::<Vec<_>>(), vec![cam, screen, mic]);
    assert_eq!(p.connect(mic, effect, Media::Audio), Err(ConnectError::Incompatible));
    p.connect(cam, effect, Media::Video).unwrap();
    p.connect(effect, file, Media::Video).unwrap();
    assert_eq!(p.node(file).unwrap().composition.sources(), vec![effect]);
    assert_eq!(p.connect(file, effect, Media::Video), Err(ConnectError::Cycle));
    p.connect(screen, effect, Media::Video).unwrap();
    assert_eq!(p.inputs(effect, Media::Video), vec![screen], "a new input replaces the old one");
}

#[test]
fn inserting_an_effect_keeps_the_arrangement() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let virt = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    p.connect(screen, file, Media::Video).unwrap();
    p.connect(cam, file, Media::Video).unwrap();
    p.connect(cam, virt, Media::Video).unwrap();
    {
        let c = &mut p.node_mut(file).unwrap().composition;
        c.apply(LayoutPreset::PictureInPicture, Some(screen), false);
        c.update_layer(cam, |l| l.crop = Rect::new(0.1, 0.0, 0.8, 1.0));
        c.save_scene(Some("Talk"));
    }
    let before: Vec<Rect> = p.node(file).unwrap().composition.layers.iter().map(|l| l.frame).collect();
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    p.insert(effect, cam, Media::Video);
    assert_eq!(p.inputs(effect, Media::Video), vec![cam]);
    assert_eq!(p.inputs(file, Media::Video), vec![screen, effect], "same order as before");
    assert_eq!(p.inputs(virt, Media::Video), vec![effect]);
    let c = &p.node(file).unwrap().composition;
    assert_eq!(c.sources(), vec![screen, effect]);
    assert_eq!(c.layers.iter().map(|l| l.frame).collect::<Vec<_>>(), before);
    assert_eq!(c.layer(effect).unwrap().crop, Rect::new(0.1, 0.0, 0.8, 1.0));
    assert_eq!(c.preset, Some(LayoutPreset::PictureInPicture));
    assert_eq!(c.scenes[0].layers.iter().map(|l| l.source_id).collect::<Vec<_>>(), vec![screen, effect]);
}

#[test]
fn replug_source_keeps_arrangement_and_fader() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let other = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let mic = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let headset = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(screen, file, Media::Video).unwrap();
    p.connect(cam, file, Media::Video).unwrap();
    p.connect(mic, file, Media::Audio).unwrap();
    p.node_mut(file).unwrap().composition.apply(LayoutPreset::PictureInPicture, Some(screen), false);
    p.node_mut(file).unwrap().mix.update(mic, |c| {
        c.gain_db = -6.0;
        c.pan = 0.3;
    });
    let frames: Vec<Rect> = p.node(file).unwrap().composition.layers.iter().map(|l| l.frame).collect();
    let video = p.connections.iter().find(|c| c.from == cam).unwrap().id;
    let audio = p.connections.iter().find(|c| c.from == mic).unwrap().id;
    assert_eq!(p.reconnect_source(video, screen), Err(ConnectError::Duplicate));
    assert_eq!(p.reconnect_source(video, mic), Err(ConnectError::Incompatible));
    p.reconnect_source(video, other).unwrap();
    assert_eq!(p.inputs(file, Media::Video), vec![screen, other]);
    let c = &p.node(file).unwrap().composition;
    assert_eq!(c.sources(), vec![screen, other]);
    assert_eq!(c.layers.iter().map(|l| l.frame).collect::<Vec<_>>(), frames);
    p.reconnect_source(audio, headset).unwrap();
    let m = &p.node(file).unwrap().mix;
    assert_eq!(m.channels.iter().map(|c| c.source_id).collect::<Vec<_>>(), vec![headset]);
    assert_eq!(m.channel(headset).unwrap().gain_db, -6.0);
    assert_eq!(m.channel(headset).unwrap().pan, 0.3);
}

#[test]
fn replug_target_moves_the_connection() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let virt = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    p.connect(cam, file, Media::Video).unwrap();
    p.connect(file, virt, Media::Video).unwrap();
    let wire = p.connections.iter().find(|c| c.from == cam).unwrap().id;
    assert_eq!(p.reconnect_target(wire, cam), Err(ConnectError::SameNode));
    assert!(p.reconnect_target(wire, file).is_ok(), "dropped back where it was");
    assert_eq!(p.inputs(file, Media::Video), vec![cam]);
    p.reconnect_target(wire, virt).unwrap();
    assert!(p.inputs(file, Media::Video).is_empty());
    assert!(p.node(file).unwrap().composition.layers.is_empty());
    assert_eq!(p.inputs(virt, Media::Video), vec![file, cam]);
    let moved = p.connections.iter().find(|c| c.from == cam).unwrap().id;
    p.reconnect_target(moved, effect).unwrap();
    assert_eq!(p.inputs(effect, Media::Video), vec![cam]);
    assert_eq!(p.inputs(virt, Media::Video), vec![file]);
}

#[test]
fn removing_an_effect_reconnects_its_input() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let screen = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let virt = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    p.connect(screen, file, Media::Video).unwrap();
    p.connect(cam, file, Media::Video).unwrap();
    p.connect(cam, virt, Media::Video).unwrap();
    p.node_mut(file).unwrap().composition.apply(LayoutPreset::PictureInPicture, Some(screen), false);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    p.insert(effect, cam, Media::Video);
    p.node_mut(file).unwrap().composition.update_layer(effect, |l| l.frame = Rect::new(0.7, 0.7, 0.25, 0.25));
    p.remove_node(effect);
    assert_eq!(p.inputs(file, Media::Video), vec![screen, cam], "the camera is recorded again");
    assert_eq!(p.inputs(virt, Media::Video), vec![cam]);
    assert_eq!(p.node(file).unwrap().composition.layer(cam).unwrap().frame, Rect::new(0.7, 0.7, 0.25, 0.25));
    assert!(p.connections.iter().all(|c| c.from != effect && c.to != effect));
}

#[test]
fn removing_an_effect_does_not_duplicate_connections() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let lonely = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(cam, effect, Media::Video).unwrap();
    p.connect(effect, file, Media::Video).unwrap();
    p.connect(cam, file, Media::Video).unwrap();
    p.connect(lonely, file, Media::Video).unwrap();
    p.remove_node(effect);
    assert_eq!(p.inputs(file, Media::Video), vec![cam, lonely]);
    p.remove_node(lonely);
    assert_eq!(p.inputs(file, Media::Video), vec![cam]);
    assert_eq!(p.node(file).unwrap().composition.sources(), vec![cam]);
}

#[test]
fn removing_an_audio_effect_keeps_the_channel() {
    let mut p = Project::default();
    let vocals = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let guitar = p.add_node(NodeKind::Microphone, None, [0.0, 0.0]);
    let reverb = p.add_node(NodeKind::AudioEffect, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(vocals, reverb, Media::Audio).unwrap();
    p.connect(guitar, reverb, Media::Audio).unwrap();
    p.connect(reverb, file, Media::Audio).unwrap();
    p.node_mut(file).unwrap().mix.update(reverb, |c| c.gain_db = -6.0);
    p.remove_node(reverb);
    let mut inputs = p.inputs(file, Media::Audio);
    inputs.sort();
    let mut want = vec![vocals, guitar];
    want.sort();
    assert_eq!(inputs, want);
    assert_eq!(p.node(file).unwrap().mix.channel(vocals).unwrap().gain_db, -6.0);
    assert_eq!(p.node(file).unwrap().mix.channel(guitar).unwrap().gain_db, 0.0);
}

#[test]
fn effects_can_be_switched_off() {
    let mut p = Project::default();
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [0.0, 0.0]);
    let mirror = p.add_node(NodeKind::MirrorEffect, None, [0.0, 0.0]);
    assert!(NodeKind::BackgroundEffect.can_bypass());
    assert!(!NodeKind::Camera.can_bypass());
    p.node_mut(effect).unwrap().set_bypassed(true);
    p.node_mut(mirror).unwrap().set_bypassed(true);
    assert!(p.node(effect).unwrap().settings.background_effect.bypass);
    assert!(!p.node(effect).unwrap().settings.mirror_effect.bypass);
    assert!(p.node(mirror).unwrap().is_bypassed());
}

#[test]
fn overlay_settings_are_tolerant() {
    let old: NodeSettings = serde_json::from_str(r#"{"textOverlay": {"title": "Hi", "style": "neon"}}"#).unwrap();
    assert_eq!(old.text_overlay.title, "Hi");
    assert_eq!(old.text_overlay.style, TextStyle::Bar);
    assert_eq!(old.text_overlay.position, OverlayPosition::BottomLeft);
    assert_eq!(old.logo_overlay.position, OverlayPosition::TopRight);
    for (i, pos) in OverlayPosition::GRID.iter().enumerate() {
        assert_eq!(pos.horizontal(), i as i32 % 3 - 1);
        assert_eq!(pos.vertical(), 1 - i as i32 / 3);
    }
}

#[test]
fn inserting_voice_cleanup_keeps_fader_and_track_name() {
    let mut p = Project::default();
    let mic = p.add_node(NodeKind::Microphone, Some("Simon"), [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Microphone, Some("Guest"), [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    let stream = p.add_node(NodeKind::Stream, None, [0.0, 0.0]);
    p.connect(mic, file, Media::Audio).unwrap();
    p.connect(guest, file, Media::Audio).unwrap();
    p.connect(mic, stream, Media::Audio).unwrap();
    p.node_mut(file).unwrap().mix.update(mic, |c| {
        c.gain_db = -4.0;
        c.pan = -0.5;
    });
    let cleanup = p.add_node(NodeKind::VoiceCleanup, None, [0.0, 0.0]);
    p.insert(cleanup, mic, Media::Audio);
    assert_eq!(p.inputs(cleanup, Media::Audio), vec![mic]);
    assert_eq!(p.inputs(file, Media::Audio), vec![cleanup, guest]);
    assert_eq!(p.inputs(stream, Media::Audio), vec![cleanup]);
    assert_eq!(p.node(file).unwrap().mix.channel(cleanup).unwrap().gain_db, -4.0);
    assert!(p.node(file).unwrap().mix.channel(mic).is_none());
    assert_eq!(p.chain_depth(file), 1);
    assert_eq!(p.audio_track_name(cleanup), "Simon");
    let reverb = p.add_node(NodeKind::AudioEffect, Some("Reverb"), [0.0, 0.0]);
    p.insert(reverb, cleanup, Media::Audio);
    assert_eq!(p.audio_track_name(reverb), "Simon");
    p.connect(guest, reverb, Media::Audio).unwrap();
    assert_eq!(p.audio_track_name(reverb), "Reverb");
    p.remove_node(reverb);
    p.remove_node(cleanup);
    assert_eq!(p.node(file).unwrap().mix.channel(mic).unwrap().gain_db, -4.0);
}

#[test]
fn guest_return_is_wired_automatically_and_no_cycle() {
    let mut p = Project::default();
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect_from_ui(guest, file, Media::Video).unwrap();
    assert_eq!(p.inputs(guest, Media::Video), vec![file]);
    assert_eq!(p.inputs(guest, Media::Audio), vec![file]);
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    p.connect(cam, guest, Media::Video).unwrap();
    assert_eq!(p.inputs(guest, Media::Video), vec![cam], "a direct picture replaces the output's");
    assert_eq!(p.notices.len(), 1);
}

// ---------- Vorlagen ----------

#[test]
fn templates_build_their_graphs() {
    let devices = Devices::default();
    let (p, notice) = build(Template::ScreenWithCamera, &devices, "T");
    assert!(notice.is_none());
    let file = p.outputs()[0].id;
    let c = &p.node(file).unwrap().composition;
    assert_eq!(c.preset, Some(LayoutPreset::PictureInPicture));
    assert_eq!(p.kind(c.primary_source_id.unwrap()), Some(NodeKind::Screen));

    let (p, notice) = build(Template::Podcast, &devices, "T");
    assert!(notice.is_some(), "no second microphone");
    let file = p.outputs()[0].id;
    assert_eq!(p.inputs(file, Media::Audio).len(), 2);

    let (p, _) = build(Template::Meeting, &devices, "T");
    let virt = p.nodes.iter().find(|n| n.kind == NodeKind::VirtualCamera).unwrap();
    assert_eq!(virt.composition.preset, Some(LayoutPreset::Single));
    assert_eq!(p.kind(virt.composition.primary_source_id.unwrap()), Some(NodeKind::Camera));
}

// ---------- Neu anordnen ----------

fn overlaps(p: &Project, a: Uuid, b: Uuid) -> bool {
    let (na, nb) = (p.node(a).unwrap(), p.node(b).unwrap());
    let (ax, ay, aw, ah) = (na.position[0], na.position[1], NODE_WIDTH, node_height(na.kind));
    let (bx, by, bw, bh) = (nb.position[0], nb.position[1], NODE_WIDTH, node_height(nb.kind));
    ax < bx + bw && bx < ax + aw && ay < by + bh && by < ay + ah
}

fn apply_layout(p: &mut Project) {
    for (id, pos) in canvas::rearranged(p) {
        p.node_mut(id).unwrap().position = pos;
    }
}

#[test]
fn rearrange_puts_nodes_into_columns_along_wires() {
    let mut p = Project::default();
    let mic = p.add_node(NodeKind::Microphone, None, [900.0, 40.0]);
    let cam = p.add_node(NodeKind::Camera, None, [500.0, -300.0]);
    let effect = p.add_node(NodeKind::BackgroundEffect, None, [-200.0, 700.0]);
    let rec = p.add_node(NodeKind::FileRecorder, None, [10.0, 10.0]);
    let stream = p.add_node(NodeKind::Stream, None, [300.0, 1200.0]);
    let meeting = p.add_node(NodeKind::VirtualCamera, None, [0.0, 400.0]);
    p.connect(cam, effect, Media::Video).unwrap();
    p.connect(effect, rec, Media::Video).unwrap();
    p.connect(mic, rec, Media::Audio).unwrap();
    p.connect(rec, stream, Media::Video).unwrap();
    p.connect(cam, meeting, Media::Video).unwrap();
    apply_layout(&mut p);
    let x = |id| p.node(id).unwrap().position[0];
    let y = |id| p.node(id).unwrap().position[1];
    assert_eq!(x(cam), x(mic));
    assert!(x(cam) < x(effect) && x(effect) < x(rec));
    assert_eq!(x(rec), x(meeting), "outputs share a column");
    assert!(x(rec) < x(stream));
    let cam_port = y(cam) + port_y(NodeKind::Camera, Media::Video).unwrap();
    let fx_port = y(effect) + port_y(NodeKind::BackgroundEffect, Media::Video).unwrap();
    assert!((cam_port - fx_port).abs() <= 1.0, "the camera's wire runs straight");
    let all: Vec<Uuid> = p.nodes.iter().map(|n| n.id).collect();
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            assert!(!overlaps(&p, all[i], all[j]));
        }
    }
    assert_eq!(p.nodes.iter().map(|n| n.position[0]).fold(f64::INFINITY, f64::min), -200.0);
    assert_eq!(p.nodes.iter().map(|n| n.position[1]).fold(f64::INFINITY, f64::min), -300.0);
}

#[test]
fn rearrange_keeps_guests_left_and_order() {
    let mut p = Project::default();
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 0.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 900.0]);
    let rec = p.add_node(NodeKind::FileRecorder, None, [400.0, 0.0]);
    p.connect(cam, rec, Media::Video).unwrap();
    p.connect_from_ui(guest, rec, Media::Video).unwrap();
    apply_layout(&mut p);
    let pos = |id| p.node(id).unwrap().position;
    assert_eq!(pos(guest)[0], pos(cam)[0], "the return doesn't push the guest right");
    assert!(pos(cam)[1] < pos(guest)[1]);
    assert!(pos(rec)[0] > pos(guest)[0]);
}

#[test]
fn rearrange_puts_pictures_for_a_guest_before_it() {
    let mut p = Project::default();
    let slides = p.add_node(NodeKind::Screen, None, [0.0, 0.0]);
    let cam = p.add_node(NodeKind::Camera, None, [0.0, 300.0]);
    let guest = p.add_node(NodeKind::Guest, None, [0.0, 600.0]);
    let rec = p.add_node(NodeKind::FileRecorder, None, [400.0, 0.0]);
    p.connect_from_ui(guest, rec, Media::Video).unwrap();
    p.connect(slides, guest, Media::Video).unwrap();
    p.connect(cam, guest, Media::Video).unwrap();
    p.connect(cam, rec, Media::Video).unwrap();
    apply_layout(&mut p);
    let x = |id| p.node(id).unwrap().position[0];
    assert_eq!(x(slides), x(cam));
    assert!(x(cam) < x(guest) && x(guest) < x(rec));
}

// ---------- Bilder, die ihre Form behalten (Mac: LayoutEngineTests) ----------

fn fitting(id: Uuid) -> LayerPlacement {
    let mut l = LayerPlacement::new(id);
    l.content_mode = mc_model::composition::ContentMode::Fit;
    l
}

fn near(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() < eps
}

#[test]
fn a_window_keeps_its_shape() {
    use mc_model::composition::arrange_shaped;
    let s = ids(2);
    let (a, b) = (s[0], s[1]);
    let shapes: HashMap<Uuid, f64> = [(a, 4.0 / 3.0)].into();
    // Ein 4:3-Fenster als Vollbild in 16:9: drei Viertel breit, mittig
    let single = arrange_shaped(LayoutPreset::Single, &[a], None, &LayoutStyle::default(), LANDSCAPE, &shapes, &[fitting(a)]);
    assert!(near(single[0].frame.w, 0.75, 1e-9));
    assert!(near(single[0].frame.h, 1.0, 1e-9));
    assert!(near(single[0].frame.x + single[0].frame.w / 2.0, 0.5, 1e-9));
    // Klein im Bild-in-Bild: in seiner Ecke (unten rechts), so hoch wie der Platz erlaubt
    let pip = by_id(arrange_shaped(LayoutPreset::PictureInPicture, &[b, a], Some(b), &LayoutStyle::default(), LANDSCAPE, &shapes, &[fitting(a)]));
    let small = pip[&a].frame;
    assert!(near(small.w * 16.0 / 9.0 / small.h, 4.0 / 3.0, 1e-6), "the window's shape");
    assert!(small.max_x() < 1.0);
    assert!(small.x > 0.5, "in the right corner");
    assert!(pip[&b].frame.approx_eq(&Rect::UNIT), "a camera still fills its slot");
}

#[test]
fn tall_window_side_by_side() {
    use mc_model::composition::arrange_shaped;
    let s = ids(2);
    let (a, b) = (s[0], s[1]);
    let shapes: HashMap<Uuid, f64> = [(b, 9.0 / 16.0)].into();
    let l = by_id(arrange_shaped(LayoutPreset::SideBySide, &[a, b], Some(a), &LayoutStyle::default(), LANDSCAPE, &shapes, &[fitting(b)]));
    let half = l[&b].frame;
    assert!(near(half.h, 1.0, 1e-9), "a portrait window takes the full height");
    assert!(near(half.w * 16.0 / 9.0, 9.0 / 16.0, 1e-6));
    assert!(near(half.x + half.w / 2.0, 0.75, 1e-9), "centred in its half");
}

#[test]
fn composition_follows_a_window_being_resized() {
    use mc_model::composition::ContentMode;
    let s = ids(2);
    let (a, b) = (s[0], s[1]);
    let mut c = mc_model::CompositionModel::default();
    c.sync_sources_fitting(&[a, b], &[b]);
    c.apply(LayoutPreset::SideBySide, Some(a), false);
    c.update_content_aspects(&[(a, 16.0 / 9.0), (b, 1.0)].into());
    let f = c.layer(b).unwrap().frame;
    assert!(near(f.w * 16.0 / 9.0 / f.h, 1.0, 1e-6));
    assert_eq!(c.preset, Some(LayoutPreset::SideBySide), "the preset arranges it");
    // Von Hand angeordnet, dann wird das Fenster breiter: gleiche Mitte und Breite, neue Höhe
    c.update_layer(b, |l| l.frame = Rect::new(0.5, 0.2, 0.4, 0.4 * 16.0 / 9.0));
    assert_eq!(c.preset, None);
    c.update_content_aspects(&[(b, 2.0)].into());
    let f = c.layer(b).unwrap().frame;
    assert!(near(f.w, 0.4, 1e-9));
    assert!(near(f.w * 16.0 / 9.0 / f.h, 2.0, 1e-6));
    assert!(near(f.x + f.w / 2.0, 0.7, 1e-9));
    // Auf Füllen umgestellt: wieder der Platz einer Kamera
    c.apply(LayoutPreset::SideBySide, None, false);
    c.set_content_mode(b, ContentMode::Fill);
    assert!(near(c.layer(b).unwrap().frame.h, 1.0, 1e-9));
    assert!(near(c.layer(b).unwrap().frame.w, 0.5, 1e-9));
}

#[test]
fn presenter_spreads_the_small_pictures_evenly() {
    let s = ids(4);
    let layers = arrange(LayoutPreset::Presenter, &s, Some(s[0]), &LayoutStyle::default(), LANDSCAPE, &[]);
    let mut small: Vec<Rect> = layers.iter().filter(|l| l.source_id != s[0]).map(|l| l.frame).collect();
    small.sort_by(|a, b| a.y.total_cmp(&b.y));
    assert_eq!(small.len(), 3);
    let above = small[0].y;
    for space in [small[1].y - small[0].max_y(), small[2].y - small[1].max_y(), 1.0 - small[2].max_y()] {
        assert!(near(space, above, 1e-9), "the same space above, between and below");
    }
    assert!(above > 0.05, "spread over the height, not packed in the middle");
}

#[test]
fn presenter_keeps_room_between_the_big_and_the_small_pictures() {
    let s = ids(3);
    let l = by_id(arrange(LayoutPreset::Presenter, &s, Some(s[0]), &LayoutStyle::default(), LANDSCAPE, &[]));
    assert!(l[&s[1]].frame.x - l[&s[0]].frame.max_x() >= 0.02 - 1e-9, "no small picture touches the big one");
    assert!(l[&s[1]].frame.max_x() <= 1.0 - 0.02 + 1e-9);
}

#[test]
fn presenter_gives_similar_small_pictures_one_shape() {
    use mc_model::composition::{arrange_shaped, ContentMode};
    let s = ids(4);
    let (a, b, c, d) = (s[0], s[1], s[2], s[3]);
    // Drei Fenster ähnlicher Form und ein großes in 4:3
    let shapes: HashMap<Uuid, f64> = [(a, 4.0 / 3.0), (b, 16.0 / 10.0), (c, 4.0 / 3.0), (d, 16.0 / 9.0)].into();
    let existing: Vec<LayerPlacement> = s.iter().map(|id| fitting(*id)).collect();
    let l = by_id(arrange_shaped(LayoutPreset::Presenter, &s, Some(a), &LayoutStyle::default(), LANDSCAPE, &shapes, &existing));
    let small: Vec<&LayerPlacement> = [b, c, d].iter().map(|id| &l[id]).collect();
    assert!(small.iter().all(|x| x.harmonized));
    assert!(small.iter().all(|x| x.effective_content_mode() == ContentMode::Fill), "cropped a little, never stretched");
    let widths: std::collections::HashSet<i64> = small.iter().map(|x| (x.frame.w * 10_000.0).round() as i64).collect();
    assert_eq!(widths.len(), 1, "one size");
    assert!(near(small[0].frame.w * 16.0 / 9.0 / small[0].frame.h, 16.0 / 10.0, 1e-6), "the middle shape");
    // Das große behält seine eigene Form und wird eingepasst
    assert!(!l[&a].harmonized);
    assert!(near(l[&a].frame.w * 16.0 / 9.0 / l[&a].frame.h, 4.0 / 3.0, 1e-6));
    // Ein hochkant gehaltenes Telefon dazwischen: alle behalten ihre eigene Form
    let mixed_shapes: HashMap<Uuid, f64> = [(a, 16.0 / 9.0), (b, 16.0 / 9.0), (c, 9.0 / 16.0)].into();
    let mixed = arrange_shaped(LayoutPreset::Presenter, &[a, b, c], Some(a), &LayoutStyle::default(), LANDSCAPE, &mixed_shapes, &existing[..3]);
    assert!(mixed.iter().all(|x| !x.harmonized));
}

#[test]
fn a_camera_output_offers_its_microphone_unless_switched_off() {
    let mut p = Project::new("Test");
    let camera = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    assert!(!p.node(camera).unwrap().settings.virtual_camera.microphone_off);
    // a project saved before there was a microphone: offered
    let mut saved: serde_json::Value = serde_json::from_str(&p.to_json()).unwrap();
    fn forget(value: &mut serde_json::Value, key: &str) -> usize {
        match value {
            serde_json::Value::Object(map) => map.remove(key).is_some() as usize + map.values_mut().map(|v| forget(v, key)).sum::<usize>(),
            serde_json::Value::Array(list) => list.iter_mut().map(|v| forget(v, key)).sum(),
            _ => 0,
        }
    }
    assert_eq!(forget(&mut saved, "microphoneOff"), 1);
    let old = Project::from_json(&saved.to_string()).unwrap();
    assert!(!old.node(camera).unwrap().settings.virtual_camera.microphone_off);
    // switched off, it stays off in the saved project
    p.node_mut(camera).unwrap().settings.virtual_camera.microphone_off = true;
    assert!(Project::from_json(&p.to_json()).unwrap().node(camera).unwrap().settings.virtual_camera.microphone_off);
}

// ---- Round of 28 November 2026 (Mac: cb7cbd3, cfd5e38)

#[test]
fn the_eye_that_hides_a_picture_also_shows_it_again() {
    let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
    let mut c = CompositionModel::default();
    c.sync_sources(&[a, b]);
    c.apply(LayoutPreset::SideBySide, None, false);
    let before = c.layer(b).unwrap().clone();
    let token = c.animation_token;
    c.set_visible(b, false);
    assert!(!c.layer(b).unwrap().is_visible);
    assert_eq!(c.visible_layers().len(), 1);
    assert_eq!(c.preset, None, "arranged by hand now");
    assert!(c.animation_token > token, "the change is animated");
    // … and back, where it was
    c.set_visible(b, true);
    let after = c.layer(b).unwrap();
    assert!(after.is_visible);
    assert_eq!(after.frame, before.frame);
    assert_eq!(after.crop, before.crop);
    assert_eq!(c.visible_layers().len(), 2);
    // `hide` is the same thing as before
    c.hide(a);
    assert!(!c.layer(a).unwrap().is_visible);
}

#[test]
fn a_virtual_camera_is_previewed_mirrored_unless_switched_off() {
    use mc_model::settings::VirtualCameraSettings;
    assert!(VirtualCameraSettings::default().mirror_preview);
    // A project from before the setting existed: mirrored
    let old: VirtualCameraSettings = serde_json::from_str(r#"{"onlyWhileRecording": true}"#).unwrap();
    assert!(old.mirror_preview && old.only_while_recording);
    // Switched off: saved and read under the Mac's name
    let off = VirtualCameraSettings { mirror_preview: false, ..Default::default() };
    let json = serde_json::to_string(&off).unwrap();
    assert!(json.contains("\"mirrorPreview\":false"), "{json}");
    assert_eq!(serde_json::from_str::<VirtualCameraSettings>(&json).unwrap(), off);
    // An unreadable value does not switch it off
    let odd: VirtualCameraSettings = serde_json::from_str(r#"{"mirrorPreview": "maybe"}"#).unwrap();
    assert!(odd.mirror_preview);

    let mut p = Project::new("t");
    let camera = p.add_node(NodeKind::VirtualCamera, None, [0.0, 0.0]);
    let file = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    assert!(p.node(camera).unwrap().is_preview_mirrored());
    assert!(!p.node(file).unwrap().is_preview_mirrored(), "only a virtual camera's preview");
    p.node_mut(camera).unwrap().settings.virtual_camera.mirror_preview = false;
    assert!(!p.node(camera).unwrap().is_preview_mirrored());
    let loaded = Project::from_json(&p.to_json()).unwrap();
    assert!(!loaded.node(camera).unwrap().is_preview_mirrored());
}

#[test]
fn a_mirrored_preview_puts_the_boxes_where_the_pictures_are_seen() {
    use mc_model::composition::Rect;
    let frame = Rect::new(0.1, 0.2, 0.3, 0.4);
    assert_eq!(frame.on_screen(false), frame);
    let seen = frame.on_screen(true);
    assert!(seen.approx_eq(&Rect::new(0.6, 0.2, 0.3, 0.4)), "{seen:?}");
    // Mirrored twice is where it was; the full picture stays the full picture
    assert!(seen.on_screen(true).approx_eq(&frame));
    assert!(Rect::UNIT.on_screen(true).approx_eq(&Rect::UNIT));
}

/// A project file from somewhere else: the folder of its recordings is a folder name inside the
/// recordings folder, whatever the file says.
#[test]
fn a_project_file_cannot_lead_out_of_the_recordings_folder() {
    let base = std::path::Path::new("/home/someone/Videos");
    for hostile in ["/tmp/elsewhere", "../../outside", "..", "a/../../b", "C:\\Users\\x"] {
        let json = serde_json::json!({ "name": "Untitled Project", "recordingFolderName": hostile }).to_string();
        let p = Project::from_json(&json).unwrap();
        let folder = mc_model::naming::project_folder(&p.name, p.recording_folder_name.as_deref(), &[base.to_path_buf()]);
        let path = base.join(&folder);
        assert!(path.starts_with(base) && path.parent() == Some(base), "{hostile:?} → {path:?}");
        assert!(!folder.contains('/') && !folder.starts_with('.'), "{hostile:?} → {folder:?}");
    }
    // A name as the app writes it stays as it is
    let json = serde_json::json!({ "name": "Show", "recordingFolderName": "Untitled Project 3" }).to_string();
    assert_eq!(Project::from_json(&json).unwrap().recording_folder_name.as_deref(), Some("Untitled Project 3"));
}

/// A second picture switches a single-picture output to picture-in-picture by itself – but not
/// by "choosing by hand", which would switch Smart Cut off.
#[test]
fn a_second_picture_leaves_smart_cut_on() {
    let mut p = Project::new("Show");
    let (a, b) = (p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]), p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]));
    let out = p.add_node(NodeKind::FileRecorder, None, [0.0, 0.0]);
    p.connect(a, out, Media::Video).unwrap();
    p.node_mut(out).unwrap().composition.automation = Some(Default::default());
    p.connect(b, out, Media::Video).unwrap();
    assert!(p.node(out).unwrap().composition.automation.is_some(), "Smart Cut stays on");
    assert_eq!(p.node(out).unwrap().composition.layers.len(), 2);
}

/// The longest way into a node is found without walking every way: compositings feeding each
/// other in pairs double the number of ways with every pair.
#[test]
fn the_depth_of_a_wide_graph_is_found_at_once() {
    let mut p = Project::new("Ladder");
    let source = p.add_node(NodeKind::TestPattern, None, [0.0, 0.0]);
    let mut pair = [p.add_node(NodeKind::Compositing, None, [0.0, 0.0]), p.add_node(NodeKind::Compositing, None, [0.0, 0.0])];
    for c in pair {
        p.connections.push(mc_model::Connection { id: Uuid::new_v4(), from: source, to: c, media: Media::Video });
    }
    for _ in 0..40 {
        let next = [p.add_node(NodeKind::Compositing, None, [0.0, 0.0]), p.add_node(NodeKind::Compositing, None, [0.0, 0.0])];
        for from in pair {
            for to in next {
                p.connections.push(mc_model::Connection { id: Uuid::new_v4(), from, to, media: Media::Video });
            }
        }
        pair = next;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(p.chain_depth(pair[0]));
    });
    let depth = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("found without walking 2^40 ways");
    assert_eq!(depth, 40);
}
