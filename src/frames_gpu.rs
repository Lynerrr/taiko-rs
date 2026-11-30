//! Hardware check that the renderer draws the same pixels after a rendering change: the screens
//! of `perf_audit::whole_frames` and a dense play under four mod sets, plus pictures in high
//! texture slots, rendered offscreen at 1920x1080 through the real `Renderer`. Run with
//! `cargo test --locked --lib --features gpu-tests frames_gpu` on a machine with a GPU.
//!
//! `TAIKO_DUMP_FRAMES=<dir>` writes each frame as `<name>.rgba` (raw RGBA8). The shapes of each
//! frame are read from `TAIKO_FRAME_SHAPES=<dir>` when a file is there, else drawn by the client
//! and written there, so two builds can be fed the very same shapes. The ignored
//! `compare_dumped_frames` compares two dump directories (`TAIKO_COMPARE_A`, `TAIKO_COMPARE_B`).

use super::*;
use crate::regression::harness::{self, *};
use crate::regression::maps::{Chart, Obj};
use std::path::{Path, PathBuf};

const W: u32 = 1920;
const H: u32 = 1080;

struct Frame {
    name: String,
    shapes: Vec<render::Shape>,
    /// Clip rects as fractions of the image, as the renderer takes them.
    clips: Vec<(std::ops::Range<usize>, [f32; 4])>,
}

fn stream_chart(notes: i64, spacing: i64) -> Chart {
    Chart {
        name: "frames-stream",
        od: 8.0,
        hp: 5.0,
        slider_multiplier: 1.4,
        tick_rate: 1.0,
        timing: vec!["1000,333.333,4,1,0,100,1,0".into()],
        objects: (0..notes)
            .map(|k| {
                let t = 1000 + k * spacing;
                match k % 8 {
                    7 => Obj::BigDon(t),
                    1 | 4 => Obj::Kat(t),
                    _ => Obj::Don(t),
                }
            })
            .collect(),
    }
}

fn capture(name: &str, s: &mut State, now: &mut Instant) -> Frame {
    let mut canvas = frame(s, *now);
    for _ in 0..8 {
        *now += Duration::from_millis(16);
        canvas = frame(s, *now);
    }
    let (vw, vh) = (canvas.width.max(1.0), render::VIRTUAL_HEIGHT);
    Frame {
        name: name.into(),
        shapes: canvas.shapes.clone(),
        clips: canvas
            .clips
            .iter()
            .map(|(r, [x, y, w, h])| (r.clone(), [x / vw, y / vh, w / vw, h / vh]))
            .collect(),
    }
}

fn picture_path(slot: u32) -> PathBuf {
    PathBuf::from(format!("/songs/{slot}/bg.png"))
}

const CARD_SLOTS_USED: [u32; 6] = [255, 3, 101, 0, 40, 9];
const PICTURE_SLOTS_USED: [u32; 3] = [22, 0, 7];

fn pictures_frame() -> Frame {
    let mut canvas = Canvas {
        card_slots: std::sync::Arc::new(
            CARD_SLOTS_USED
                .iter()
                .map(|&s| (render::path_picture_key(&picture_path(s)), s))
                .collect(),
        ),
        picture_slots: std::sync::Arc::new(
            PICTURE_SLOTS_USED
                .iter()
                .map(|&s| (format!("pic{s}.png"), (s, 1.0 + s as f32 / 40.0)))
                .collect(),
        ),
        ..Default::default()
    };
    canvas.clear(853.3);
    for (i, &slot) in CARD_SLOTS_USED.iter().enumerate() {
        let y = 20.0 + i as f32 * 52.0;
        assert!(canvas.card_picture(
            &picture_path(slot),
            [20.0, y, 420.0, 44.0],
            [1.0, 1.0, 1.0, 0.9],
            6.0,
            [0.0, 0.4],
            Some([0.1, 0.35]),
        ));
    }
    for (i, &slot) in PICTURE_SLOTS_USED.iter().enumerate() {
        assert!(canvas.picture(
            &format!("pic{slot}.png"),
            560.0 + i as f32 * 90.0,
            120.0 + i as f32 * 60.0,
            110.0,
            0.2 * i as f32,
            [1.0, 1.0, 1.0, 1.0],
        ));
    }
    Frame {
        name: "pictures".into(),
        shapes: canvas.shapes.clone(),
        clips: Vec::new(),
    }
}

fn upload_pictures(renderer: &mut render::Renderer) {
    let [cw, ch] = render::CARD_CELL;
    for slot in CARD_SLOTS_USED {
        let strip: Vec<u8> = (0..cw * ch)
            .flat_map(|i| {
                let (x, y) = (i % cw, i / cw);
                [
                    (x * 255 / cw) as u8,
                    (y * 255 / ch) as u8,
                    (slot * 37 % 256) as u8,
                    255,
                ]
            })
            .collect();
        renderer.set_card(slot, &strip);
    }
    let cell = render::PICTURE_CELL;
    for slot in PICTURE_SLOTS_USED {
        let square: Vec<u8> = (0..cell * cell)
            .flat_map(|i| {
                let (x, y) = (i % cell, i / cell);
                [
                    (y * 255 / cell) as u8,
                    (x * 255 / cell) as u8,
                    (slot * 11 % 256) as u8,
                    255,
                ]
            })
            .collect();
        renderer.set_picture(slot, &square);
    }
}

/// The client's screens: one client for the menus, and one play per mod set.
fn client_frames() -> Vec<Frame> {
    let songs = Songs::new("frames-gpu", &[stream_chart(4_000, 30)]);
    let mut frames = Vec::new();
    let mut s = state_with(harness::config(), songs.entries());
    let mut now = Instant::now();
    ready(&mut s, &mut now);
    frames.push(capture("select", &mut s, &mut now));
    s.open_settings();
    frames.push(capture("settings", &mut s, &mut now));
    s.close_settings();
    s.open_multiplayer();
    frames.push(capture("multiplayer-menu", &mut s, &mut now));
    s.scene = SongSelect::scene();
    s.cfg.main_menu = true;
    s.main_menu = Some(menu::Menu::new());
    frames.push(capture("main-menu", &mut s, &mut now));
    s.main_menu = None;
    s.cfg.main_menu = false;
    s.scene = SongSelect::scene();
    s.open_social();
    frames.push(capture("select+friends-overlay", &mut s, &mut now));
    for mods in ["", "HD", "HR,DT", "MV"] {
        let mut s = state_with(harness::config(), songs.entries());
        let mut now = Instant::now();
        ready(&mut s, &mut now);
        // No Fail: nothing is hit here, and a failed play would leave the play screen.
        s.cfg.mods = Mods::parse(&format!("{mods},NF"));
        press(&mut s, KeyCode::Enter, now);
        assert!(wait_for(&mut s, &mut now, |s| scene_name(s) == "Play"));
        let into = instant_of(&s, now, 2_000.0);
        while now < into {
            now += Duration::from_millis(16);
            frame(&mut s, now);
        }
        let name = format!("play-dense-{}", mods.replace(',', "+").to_lowercase());
        frames.push(capture(&name, &mut s, &mut now));
    }
    frames
}

fn read_frame(path: &Path, name: &str) -> Option<Frame> {
    let bytes = std::fs::read(path).ok()?;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let count = word(0);
    let shapes_end = 4 + count * std::mem::size_of::<render::Shape>();
    let shapes = bytemuck::pod_collect_to_vec::<u8, render::Shape>(&bytes[4..shapes_end]);
    let clips_count = word(shapes_end);
    let clips = (0..clips_count)
        .map(|i| {
            let at = shapes_end + 4 + i * 24;
            let rect = std::array::from_fn(|k| {
                f32::from_le_bytes(bytes[at + 8 + 4 * k..at + 12 + 4 * k].try_into().unwrap())
            });
            (word(at)..word(at + 4), rect)
        })
        .collect();
    Some(Frame {
        name: name.into(),
        shapes,
        clips,
    })
}

fn write_frame(path: &Path, frame: &Frame) {
    let mut bytes = (frame.shapes.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(bytemuck::cast_slice(&frame.shapes));
    bytes.extend_from_slice(&(frame.clips.len() as u32).to_le_bytes());
    for (range, rect) in &frame.clips {
        bytes.extend_from_slice(&(range.start as u32).to_le_bytes());
        bytes.extend_from_slice(&(range.end as u32).to_le_bytes());
        for v in rect {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// A gradient with some detail, behind everything so blending over it shows.
fn backdrop() -> render::BgImage {
    let (w, h) = (1280u32, 720u32);
    let rgba: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let ring = (((x as f32 - 700.0).hypot(y as f32 - 300.0) / 23.0).sin() * 24.0) as i32;
            let v = |base: u32| (base as i32 + ring).clamp(0, 255) as u8;
            [
                v(40 + x * 120 / w),
                v(50 + y * 100 / h),
                v(110 - x * 60 / w),
                255,
            ]
        })
        .collect();
    render::BgImage::from_rgba(w, h, &rgba)
}

#[test]
fn frames_render_offscreen_through_the_real_renderer() {
    let shapes_dir = std::env::var_os("TAIKO_FRAME_SHAPES").map(PathBuf::from);
    let dump_dir = std::env::var_os("TAIKO_DUMP_FRAMES").map(PathBuf::from);
    for dir in shapes_dir.iter().chain(&dump_dir) {
        std::fs::create_dir_all(dir).unwrap();
    }
    let known = |name: &str| {
        shapes_dir
            .as_ref()
            .and_then(|d| read_frame(&d.join(format!("{name}.shapes")), name))
    };
    let mut frames: Vec<Frame> = Vec::new();
    let names = [
        "select",
        "settings",
        "multiplayer-menu",
        "main-menu",
        "select+friends-overlay",
        "play-dense-",
        "play-dense-hd",
        "play-dense-hr+dt",
        "play-dense-mv",
        "pictures",
    ];
    let loaded: Vec<Option<Frame>> = names.iter().map(|n| known(n)).collect();
    if loaded.iter().all(Option::is_some) {
        frames = loaded.into_iter().flatten().collect();
    } else {
        frames.extend(client_frames());
        frames.push(pictures_frame());
        if let Some(dir) = &shapes_dir {
            for f in &frames {
                write_frame(&dir.join(format!("{}.shapes", f.name)), f);
            }
        }
    }

    let mut renderer = render::Renderer::headless(W, H);
    renderer.set_background(Some(backdrop()));
    renderer.bg_brightness = 0.6;
    upload_pictures(&mut renderer);
    for f in &frames {
        let rgba = renderer
            .render_offscreen(&f.shapes, &f.clips, W, H, [0.03, 0.03, 0.05])
            .unwrap_or_else(|| panic!("{} did not render", f.name));
        assert_eq!(rgba.len(), (W * H * 4) as usize);
        let distinct = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..] != rgba[..4])
            .count();
        assert!(distinct > 1000, "{} is a flat colour", f.name);
        println!(
            "FRAME {}: {} shapes, {distinct} pixels off the corner's colour",
            f.name,
            f.shapes.len()
        );
        if let Some(dir) = &dump_dir {
            std::fs::write(dir.join(format!("{}.rgba", f.name)), &rgba).unwrap();
        }
    }
}

#[test]
#[ignore = "compares two dumps; set TAIKO_COMPARE_A and TAIKO_COMPARE_B"]
fn compare_dumped_frames() {
    let (a, b) = (
        PathBuf::from(std::env::var_os("TAIKO_COMPARE_A").expect("TAIKO_COMPARE_A")),
        PathBuf::from(std::env::var_os("TAIKO_COMPARE_B").expect("TAIKO_COMPARE_B")),
    );
    let mut names: Vec<_> = std::fs::read_dir(&a)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".rgba"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no frames in {}", a.display());
    let mut differing = 0;
    for name in names {
        let (x, y) = (
            std::fs::read(a.join(&name)).unwrap(),
            std::fs::read(b.join(&name)).unwrap(),
        );
        assert_eq!(x.len(), y.len(), "{name}: sizes differ");
        let mut pixels = 0;
        let mut max = 0u8;
        let mut first = None;
        for (i, (p, q)) in x
            .as_chunks::<4>()
            .0
            .iter()
            .zip(y.as_chunks::<4>().0)
            .enumerate()
        {
            let d = p.iter().zip(q).map(|(m, n)| m.abs_diff(*n)).max().unwrap();
            if d > 0 {
                pixels += 1;
                max = max.max(d);
                first.get_or_insert((i as u32 % W, i as u32 / W));
            }
        }
        if pixels == 0 {
            println!("COMPARE {name}: identical");
        } else {
            differing += 1;
            println!(
                "COMPARE {name}: {pixels} pixels differ, max channel difference {max}, first at {first:?}"
            );
        }
    }
    assert_eq!(differing, 0, "{differing} frames differ");
}
