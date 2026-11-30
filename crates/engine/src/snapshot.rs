//! A still of an output's program picture – what it records or sends right now – saved as a PNG
//! where its recordings go: in the project's folder inside the recordings folder, or inside the
//! output's own folder (Mac: `App/ProgramSnapshot.swift`).

use crate::compositor::{readback_start, ReadbackPool};
use crate::gpu::Gpu;
use crate::video_hub::Frame;
use mc_model::{Node, NodeKind, Project};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The folder the recordings of `output` go to: a file output's own, else the one chosen for
/// recordings. `None`: not chosen yet (the app asks for it).
pub fn base_folder(output: &Node) -> Option<PathBuf> {
    match output.kind {
        NodeKind::FileRecorder => crate::locations::resolve_folder(&output.settings.file_recorder),
        _ => crate::locations::default_folder(),
    }
}

/// Where a snapshot of `output` goes: the project's folder, as a take would name it now (the
/// running take's while recording), and that name, to be remembered with the project.
pub fn folder(output: &Node, project: &Project) -> Option<(PathBuf, String)> {
    let base = base_folder(output)?;
    let name = mc_model::naming::project_folder(&project.name, project.recording_folder_name.as_deref(), std::slice::from_ref(&base));
    Some((base.join(&name), name))
}

/// The date and time in a snapshot's name, as in the names of the recordings next to it.
pub fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H-%M-%S").to_string()
}

/// `<output> <yyyy-MM-dd HH-mm-ss>.png` in `folder` (made if needed), with " (2)" … if there is one
/// already. The file is there, empty, when this returns: a second snapshot in the same second
/// gets a name of its own even while the first is still being written.
pub fn reserve(folder: &Path, output: &str, stamp: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    loop {
        let path = mc_model::naming::take_file(folder, output, stamp, "png");
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            // taken between the look and the making: the next name
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// The pixels of a picture as a PNG. `pixels`: four bytes a pixel, red first (`bgra`: blue
/// first), rows without padding. The fourth byte is left out: a program picture is opaque.
pub fn write_png(pixels: &[u8], width: u32, height: u32, bgra: bool, path: &Path) -> Result<(), String> {
    if pixels.len() != width as usize * height as usize * 4 || pixels.is_empty() {
        return Err(format!("{} bytes are no picture of {width} × {height}", pixels.len()));
    }
    let mut rgb = Vec::with_capacity(pixels.len() / 4 * 3);
    for p in pixels.as_chunks::<4>().0 {
        rgb.extend_from_slice(&if bgra { [p[2], p[1], p[0]] } else { [p[0], p[1], p[2]] });
    }
    let mut file = Vec::new();
    {
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut file).write_image(&rgb, width, height, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, file).map_err(|e| e.to_string())
}

/// Saves `frame` into the file reserved at `path`, off the calling thread: the copy from the
/// graphics card is ordered here and now – the picture is the one of this moment – and waited
/// for, turned into a PNG and written on a thread of its own. The answer is the file, or why
/// there is none (the reserved file is then removed).
pub fn save(gpu: Arc<Gpu>, frame: &Frame, path: PathBuf) -> Receiver<Result<PathBuf, String>> {
    let (tx, rx) = channel();
    let pool = ReadbackPool::default();
    let pending = readback_start(&gpu, &frame.texture, &pool);
    let (width, height) = frame.size();
    let bgra = matches!(frame.texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    let mirrored = frame.mirrored;
    let spawned = std::thread::Builder::new().name("snapshot".into()).spawn({
        let (tx, path) = (tx.clone(), path.clone());
        move || {
            let result = match pending.finish(&pool) {
                Some(mut pixels) => {
                    if mirrored {
                        // (a source's own picture that is shown mirrored: saved as it is shown)
                        for row in pixels.chunks_exact_mut(width as usize * 4) {
                            let (mut a, mut b) = (0, width as usize - 1);
                            while a < b {
                                for c in 0..4 {
                                    row.swap(a * 4 + c, b * 4 + c);
                                }
                                a += 1;
                                b -= 1;
                            }
                        }
                    }
                    write_png(&pixels, width, height, bgra, &path)
                }
                None => Err("the graphics card did not hand the picture over".to_string()),
            };
            if result.is_err() {
                let _ = std::fs::remove_file(&path);
            }
            let _ = tx.send(result.map(|()| path));
        }
    });
    if let Err(e) = spawned {
        let _ = std::fs::remove_file(&path);
        let _ = tx.send(Err(e.to_string()));
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("multicorder-snapshot-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Mac: `SnapshotTests.testASnapshotIsAPNGOfTheProgramPicture`, the part about the file.
    #[test]
    fn a_snapshot_is_a_png_of_the_picture() {
        let folder = scratch("png");
        let (w, h) = (320u32, 180u32);
        // a red picture with a green left half-row on top, to see that nothing is flipped
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                pixels.extend_from_slice(&if y == 0 && x < w / 2 { [40u8, 200, 40, 255] } else { [200, 40, 40, 255] });
            }
        }
        let path = reserve(&folder.join("Interview"), "Recording", "2027-01-15 08-00-00").unwrap();
        assert_eq!(path, folder.join("Interview").join("Recording 2027-01-15 08-00-00.png"));
        write_png(&pixels, w, h, false, &path).unwrap();
        let read = image::open(&path).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), (w, h));
        assert_eq!(read.get_pixel(10, 100).0, [200, 40, 40]);
        assert_eq!(read.get_pixel(10, 0).0, [40, 200, 40]);
        assert_eq!(read.get_pixel(w - 10, 0).0, [200, 40, 40]);

        // The same picture handed over blue first comes out the same
        let swapped: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let other = reserve(&folder, "Camera", "2027-01-15 08-00-00").unwrap();
        write_png(&swapped, w, h, true, &other).unwrap();
        assert_eq!(image::open(&other).unwrap().to_rgb8().as_raw(), read.as_raw());

        // Pixels that are no picture of that size are refused, not written as something else
        assert!(write_png(&pixels[..100], w, h, false, &other).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_second_snapshot_in_the_same_second_gets_its_own_name() {
        let folder = scratch("names");
        let first = reserve(&folder, "Recording", "2027-01-15 08-00-00").unwrap();
        let second = reserve(&folder, "Recording", "2027-01-15 08-00-00").unwrap();
        let third = reserve(&folder, "Recording", "2027-01-15 08-00-00").unwrap();
        assert_eq!(first.file_name().unwrap(), "Recording 2027-01-15 08-00-00.png");
        assert_eq!(second.file_name().unwrap(), "Recording 2027-01-15 08-00-00 (2).png");
        assert_eq!(third.file_name().unwrap(), "Recording 2027-01-15 08-00-00 (3).png");
        // A name with a slash in it stays inside the folder
        let odd = reserve(&folder, "Cam/1: wide", "2027-01-15 08-00-00").unwrap();
        assert_eq!(odd.parent(), Some(folder.as_path()));
        assert!(odd.extension().is_some_and(|e| e == "png"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// On a real graphics card (skipped where there is none): the picture that is on the card
    /// when the snapshot is taken is the one in the file.
    #[test]
    fn the_picture_on_the_graphics_card_is_the_one_saved() {
        let Ok(gpu) = Gpu::new() else { return };
        let folder = scratch("gpu");
        let (w, h) = (64u32, 36u32);
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                pixels.extend_from_slice(&[(x * 4) as u8, (y * 7) as u8, 90, 255]);
            }
        }
        let texture = crate::upload::FrameUploader::default().upload_pixels(&gpu, &pixels, w, h).unwrap();
        let frame = Frame { texture, time: 0.0, mirrored: false, sequence: 1 };
        let path = reserve(&folder, "Program", "2027-01-15 08-00-00").unwrap();
        let saved = save(gpu.clone(), &frame, path.clone()).recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(saved, Ok(path.clone()));
        let read = image::open(&path).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), (w, h));
        for (x, y) in [(0, 0), (63, 0), (0, 35), (63, 35), (20, 11)] {
            assert_eq!(read.get_pixel(x, y).0, [(x * 4) as u8, (y * 7) as u8, 90], "at {x},{y}");
        }
        // A source shown mirrored is saved as it is shown
        let mirrored = Frame { mirrored: true, ..frame.clone() };
        let other = reserve(&folder, "Program", "2027-01-15 08-00-00").unwrap();
        save(gpu, &mirrored, other.clone()).recv_timeout(std::time::Duration::from_secs(10)).unwrap().unwrap();
        let flipped = image::open(&other).unwrap().to_rgb8();
        assert_eq!(flipped.get_pixel(0, 0).0, read.get_pixel(63, 0).0);
        assert_eq!(flipped.get_pixel(63, 35).0, read.get_pixel(0, 35).0);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
