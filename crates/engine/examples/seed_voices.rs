//! Writes a trial project of two people in one room – Anna and Ben, each with a camera and a
//! microphone of their own – as the app's working copy, for tools/voices-test.sh: the cameras
//! and microphones are stand-ins made by that script (PipeWire nodes `mc_cam_a`, `mc_cam_b` and
//! the monitors of the sinks `mc_voice_a`, `mc_voice_b`).
//! `cargo run -p mc-engine --example seed_voices --release -- <folder> live|files [unlinked]`
//! `live`: both cameras and both microphones into one file, "Podcast", with Smart Cut showing
//! whoever speaks. `files`: each camera into a file of its own with both microphones, for
//! "Smart Cut …" in the edit. `unlinked`: the cameras are not given their microphones.

use mc_model::composition::{AutomationTemplate, LayoutAutomation};
use mc_model::settings::DeviceRef;
use mc_model::{Media, NodeKind, Project};

fn main() -> anyhow::Result<()> {
    // (the names the nodes get by themselves are English ones, whatever the desktop speaks)
    mc_model::i18n::set_lang(mc_model::i18n::Lang::En);
    let usage = || anyhow::anyhow!("usage: seed_voices folder live|files [unlinked]");
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or_else(usage)?);
    let mode = std::env::args().nth(2).ok_or_else(usage)?;
    let linked = !std::env::args().any(|a| a == "unlinked");
    let mut p = Project::new("Two Voices");
    let connect = |p: &mut Project, from, to, media| p.connect(from, to, media).map(|_| ()).map_err(|e| anyhow::anyhow!("{e:?}"));
    let mut people = Vec::new();
    for (i, (name, letter)) in [("Anna", "a"), ("Ben", "b")].into_iter().enumerate() {
        let y = 40.0 + 300.0 * i as f64;
        let camera = p.add_node(NodeKind::Camera, Some(name), [80.0, y]);
        let microphone = p.add_node(NodeKind::Microphone, Some(&format!("{name}'s Microphone")), [80.0, y + 150.0]);
        let node = p.node_mut(camera).unwrap();
        node.settings.camera.device = Some(DeviceRef { id: format!("mc_cam_{letter}"), name: format!("Test Camera {}", letter.to_uppercase()) });
        node.settings.camera.resolution = mc_model::settings::CameraResolution::Automatic;
        node.settings.camera.frame_rate = 0;
        if linked {
            node.settings.camera.voice = Some(microphone);
        }
        p.node_mut(microphone).unwrap().settings.microphone.device = Some(DeviceRef { id: format!("mc_voice_{letter}.monitor"), name: format!("Test Voice {}", letter.to_uppercase()) });
        people.push((name, camera, microphone));
    }
    match mode.as_str() {
        "live" => {
            let podcast = p.add_node(NodeKind::FileRecorder, Some("Podcast"), [520.0, 160.0]);
            for (_, camera, microphone) in &people {
                connect(&mut p, *camera, podcast, Media::Video)?;
                connect(&mut p, *microphone, podcast, Media::Audio)?;
            }
            p.node_mut(podcast).unwrap().composition.set_automation(Some(LayoutAutomation { template: AutomationTemplate::SpeakerOnly, ..Default::default() }));
        }
        "files" => {
            for (i, (name, camera, _)) in people.iter().enumerate() {
                let file = p.add_node(NodeKind::FileRecorder, Some(&format!("{name}'s Camera")), [520.0, 40.0 + 300.0 * i as f64]);
                connect(&mut p, *camera, file, Media::Video)?;
                for (_, _, microphone) in &people {
                    connect(&mut p, *microphone, file, Media::Audio)?;
                }
            }
        }
        _ => return Err(usage()),
    }
    let folder = dir.join("multicorder").join("Projects");
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("Current.multicorder");
    std::fs::write(&file, p.to_json())?;
    println!("{}", file.display());
    Ok(())
}
