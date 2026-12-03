// SPDX-License-Identifier: LGPL-2.1-or-later
//! A server and two clients on this machine render an animation and a still image.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use rmb_core::Scene;
use rmb_net::client::{ClientEvent, ClientOptions, run_client};
use rmb_net::proto::JobKind;
use rmb_net::server::{JobRequest, Output, Status, Target, run_job};

/// Starts a client on a free port (CPU, no announcements) that stops after `jobs` jobs.
fn start_client(dir: &std::path::Path, name: &str) -> Target {
    let (tx, rx) = mpsc::channel();
    let opts = ClientOptions { name: Some(name.into()), port: Some(0), cpu: true, cache: Some(dir.join(name)), silent: true, once: false, ..Default::default() };
    std::thread::spawn(move || {
        let _ = run_client(opts, |e| {
            if let ClientEvent::Started { port, specs, .. } = e {
                let _ = tx.send((port, specs));
            }
        });
    });
    let (port, specs) = rx.recv().unwrap();
    Target { name: name.into(), addr: ([127, 0, 0, 1], port).into(), specs }
}

fn small_scene() -> Scene {
    let mut s = Scene::default();
    s.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    s.post.denoise = false;
    s
}

#[test]
fn clients_render_an_animation_and_a_still() {
    let dir = std::env::temp_dir().join(format!("rmb-net-loop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clients = vec![start_client(&dir, "a"), start_client(&dir, "b")];

    // Animation: three keyframes, 6 frames into a PNG folder.
    let mut scene = small_scene();
    let mut anim = rmb_core::animation::Animation::default();
    for k in 0..3 {
        let mut s = small_scene();
        s.camera.orbit(rmb_core::math::V3::ZERO, rmb_core::math::v3(0.0, 0.0, 1.0), 0.2 * k as f64, 0.0);
        anim.keyframes.push(rmb_core::animation::Keyframe { scene: s, frames: 3, ..Default::default() });
    }
    scene.animation = Some(anim);
    let plan = rmb_core::animation::AnimationPlan::new(scene.animation.as_ref().unwrap()).unwrap();
    let last = plan.frame_count() - 1;
    let out = dir.join("frames");
    let req = JobRequest { scene: scene.clone(), scene_dir: None, width: 32, height: 20, samples: 2, kind: JobKind::Animation { from: 0, to: last }, output: Output::Animation { path: out.clone(), format: rmb_core::video::VideoFormat::PngSequence, ffmpeg: "ffmpeg".into(), keep_frames: true }, key: None, tiles: None };
    let status = Arc::new(Mutex::new(Status::default()));
    let summary = run_job(req, clients.clone(), status.clone(), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(summary.contains("frames"), "{summary}");
    for i in 0..=last {
        assert!(out.join(format!("frame_{i:05}.png")).is_file(), "frame {i} missing");
    }
    let st = status.lock().unwrap().clone();
    assert_eq!(st.done, last + 1);
    assert_eq!(st.clients.iter().map(|c| c.units_done).sum::<usize>(), last + 1);
    // The clients deleted their copies after the server stored them.
    for c in ["a", "b"] {
        let spool = dir.join(c).join("spool");
        let left = std::fs::read_dir(&spool).map(|d| d.flatten().flat_map(|e| std::fs::read_dir(e.path()).into_iter().flatten()).count()).unwrap_or(0);
        assert_eq!(left, 0, "client {c} kept results");
    }

    // Still: samples split over the clients equal one render with all samples.
    let still = small_scene();
    let path = dir.join("still.exr");
    let req = JobRequest { scene: still.clone(), scene_dir: None, width: 32, height: 20, samples: 6, kind: JobKind::Still, output: Output::Still { path: path.clone(), kind: rmb_core::io::image::ImageKind::Exr }, key: None, tiles: None };
    run_job(req, clients.clone(), Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    let mut local = rmb_core::render::cpu::CpuRenderer::new(still.clone(), 32, 20);
    for _ in 0..6 {
        local.render_pass();
    }
    let want = local.hdr_image();
    let exr = exr::prelude::read_all_flat_layers_from_file(&path).unwrap();
    let r: Vec<f32> = exr.layer_data[0].channel_data.list.iter().find(|c| c.name.to_string() == "R").unwrap().sample_data.values_as_f32().collect();
    let worst = r.iter().enumerate().map(|(i, v)| (v - want.color[i * 3]).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "split render differs by {worst}");

    // Tiled still: tiles rendered by the clients and stitched equal one render.
    let path = dir.join("tiled.exr");
    let (tw, th) = (150, 90);
    let req = JobRequest { scene: still.clone(), scene_dir: None, width: tw, height: th, samples: 2, kind: JobKind::Still, output: Output::Still { path: path.clone(), kind: rmb_core::io::image::ImageKind::Exr }, key: None, tiles: Some(64) };
    let status = Arc::new(Mutex::new(Status::default()));
    run_job(req, clients.clone(), status.clone(), Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(status.lock().unwrap().total, 6, "3 x 2 tiles");
    let mut local = rmb_core::render::cpu::CpuRenderer::new(still.clone(), tw, th);
    for _ in 0..2 {
        local.render_pass();
    }
    let want = local.hdr_image();
    let exr = exr::prelude::read_all_flat_layers_from_file(&path).unwrap();
    let r: Vec<f32> = exr.layer_data[0].channel_data.list.iter().find(|c| c.name.to_string() == "R").unwrap().sample_data.values_as_f32().collect();
    let worst = r.iter().enumerate().map(|(i, v)| (v - want.color[i * 3]).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "tiled render differs by {worst}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn queue_jobs_run_on_the_clients() {
    use rmb_core::queue::{JobWhat, QueueJob, new_id};
    let dir = std::env::temp_dir().join(format!("rmb-net-queue-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clients = vec![start_client(&dir, "a"), start_client(&dir, "b")];
    let ffmpeg = std::path::Path::new("ffmpeg");

    // An image job: the queue's size and samples, saved where the job says.
    let still = small_scene();
    let png = dir.join("out").join("still.png");
    let job = QueueJob { id: new_id(), name: "still".into(), scene: Some(still.to_json()), what: JobWhat::Image { kind: rmb_core::io::image::ImageKind::Png8, tiles: None }, width: 40, height: 0, samples: 4, output: png.clone(), ..Default::default() };
    let req = rmb_net::queue::request(&job, ffmpeg, None).unwrap().unwrap();
    assert_eq!((req.width, req.height), job.size(&still));
    assert!(matches!(req.kind, JobKind::Still));
    rmb_net::queue::run_job(&job, clients.clone(), ffmpeg, None, Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    let img = image::open(&png).unwrap();
    assert_eq!((img.width(), img.height()), job.size(&still));

    // An animation job: "to the end" stops at the last frame.
    let mut scene = small_scene();
    let mut anim = rmb_core::animation::Animation::default();
    for k in 0..2 {
        let mut s = small_scene();
        s.camera.orbit(rmb_core::math::V3::ZERO, rmb_core::math::v3(0.0, 0.0, 1.0), 0.3 * k as f64, 0.0);
        anim.keyframes.push(rmb_core::animation::Keyframe { scene: s, frames: 2, ..Default::default() });
    }
    scene.animation = Some(anim);
    let last = rmb_core::animation::AnimationPlan::new(scene.animation.as_ref().unwrap()).unwrap().frame_count() - 1;
    let frames = dir.join("frames");
    let job = QueueJob { id: new_id(), name: "anim".into(), scene: Some(scene.to_json()), what: JobWhat::Animation { format: rmb_core::video::VideoFormat::PngSequence, from: 0, to: usize::MAX }, width: 24, height: 16, samples: 1, output: frames.clone(), ..Default::default() };
    let status = Arc::new(Mutex::new(Status::default()));
    rmb_net::queue::run_job(&job, clients.clone(), ffmpeg, None, status.clone(), Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(status.lock().unwrap().total, last + 1);
    for i in 0..=last {
        assert!(frames.join(format!("frame_{i:05}.png")).is_file(), "frame {i} missing");
    }

    // Mesh and voxel jobs stay on the server's machine.
    let mesh = QueueJob { id: new_id(), name: "mesh".into(), scene: Some(still.to_json()), what: JobWhat::Mesh { mesh: Default::default() }, output: dir.join("m.ply"), ..Default::default() };
    assert!(rmb_net::queue::request(&mesh, ffmpeg, None).unwrap().is_none());
    assert!(rmb_net::queue::run_job(&mesh, clients, ffmpeg, None, Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

/// Runs `req` and cancels it once `after` pieces are done; returns the result.
fn run_cancelled(req: JobRequest, clients: Vec<Target>, after: usize) -> Result<String, String> {
    let status = Arc::new(Mutex::new(Status::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    let (st, ca) = (status.clone(), cancel.clone());
    let watch = std::thread::spawn(move || {
        for _ in 0..60_000 {
            if st.lock().map(|s| s.done >= after && s.total > 0).unwrap_or(false) {
                ca.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let res = run_job(req, clients, status, cancel);
    let _ = watch.join();
    res
}

fn exr_red(path: &std::path::Path) -> Vec<f32> {
    let exr = exr::prelude::read_all_flat_layers_from_file(path).unwrap();
    exr.layer_data[0].channel_data.list.iter().find(|c| c.name.to_string() == "R").unwrap().sample_data.values_as_f32().collect()
}

#[test]
fn jobs_resume_after_a_cancel() {
    let dir = std::env::temp_dir().join(format!("rmb-net-resume-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clients = vec![start_client(&dir, "c")];
    let still = small_scene();
    let local = |w: u32, h: u32, n: u32| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(still.clone(), w, h);
        for _ in 0..n {
            r.render_pass();
        }
        r.hdr_image()
    };

    // Tiled still: the tiles of the first run are kept and taken over.
    let path = dir.join("tiled.exr");
    let (w, h) = (300, 200);
    let req = JobRequest { scene: still.clone(), scene_dir: None, width: w, height: h, samples: 2, kind: JobKind::Still, output: Output::Still { path: path.clone(), kind: rmb_core::io::image::ImageKind::Exr }, key: None, tiles: Some(64) };
    assert_eq!(run_cancelled(req.clone(), clients.clone(), 3), Err("cancelled".into()));
    let parts = rmb_net::resume::parts_dir(&path);
    let kept = std::fs::read_dir(&parts).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("tile_")).count();
    assert!((3..20).contains(&kept), "{kept} tiles kept");
    let summary = run_job(req, clients.clone(), Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(summary.contains("from an earlier run"), "{summary}");
    assert!(!parts.exists(), "the pieces are removed when the job is done");
    let want = local(w, h, 2);
    let worst = exr_red(&path).iter().enumerate().map(|(i, v)| (v - want.color[i * 3]).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "resumed tiled render differs by {worst}");

    // Sample ranges: the sum of the first run is kept, the missing ranges are rendered.
    let path = dir.join("still.exr");
    let (w, h) = (64, 40);
    let req = JobRequest { scene: still.clone(), scene_dir: None, width: w, height: h, samples: 24, kind: JobKind::Still, output: Output::Still { path: path.clone(), kind: rmb_core::io::image::ImageKind::Exr }, key: None, tiles: Some(0) };
    assert_eq!(run_cancelled(req.clone(), clients.clone(), 1), Err("cancelled".into()));
    let summary = run_job(req.clone(), clients.clone(), Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(summary.contains("from an earlier run"), "{summary}");
    let want = local(w, h, 24);
    let worst = exr_red(&path).iter().enumerate().map(|(i, v)| (v - want.color[i * 3]).abs()).fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "resumed split render differs by {worst}");
    // A finished job starts afresh.
    let summary = run_job(req, clients.clone(), Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(!summary.contains("earlier run"), "{summary}");

    // Animation: the frames in the folder are kept.
    let mut scene = small_scene();
    let mut anim = rmb_core::animation::Animation::default();
    for k in 0..3 {
        let mut s = small_scene();
        s.camera.orbit(rmb_core::math::V3::ZERO, rmb_core::math::v3(0.0, 0.0, 1.0), 0.2 * k as f64, 0.0);
        anim.keyframes.push(rmb_core::animation::Keyframe { scene: s, frames: 6, ..Default::default() });
    }
    scene.animation = Some(anim);
    let last = rmb_core::animation::AnimationPlan::new(scene.animation.as_ref().unwrap()).unwrap().frame_count() - 1;
    let out = dir.join("frames");
    let req = JobRequest { scene, scene_dir: None, width: 48, height: 30, samples: 2, kind: JobKind::Animation { from: 0, to: last }, output: Output::Animation { path: out.clone(), format: rmb_core::video::VideoFormat::PngSequence, ffmpeg: "ffmpeg".into(), keep_frames: true }, key: None, tiles: None };
    assert_eq!(run_cancelled(req.clone(), clients, 2), Err("cancelled".into()));
    assert!(out.join(rmb_net::resume::MARKER).is_file());
    let summary = run_job(req, vec![start_client(&dir, "d")], Arc::new(Mutex::new(Status::default())), Arc::new(AtomicBool::new(false))).unwrap();
    assert!(summary.contains("from an earlier run"), "{summary}");
    assert!((0..=last).all(|i| out.join(format!("frame_{i:05}.png")).is_file()));
    assert!(!out.join(rmb_net::resume::MARKER).exists());
    std::fs::remove_dir_all(&dir).ok();
}
