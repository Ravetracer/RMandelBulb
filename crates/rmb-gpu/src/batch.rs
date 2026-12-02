// SPDX-License-Identifier: LGPL-2.1-or-later
//! Runs one job of a render queue (`rmb_core::queue`): an image, an animation or a mesh/voxel
//! export, on the GPU when a context is given, else on the CPU.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use rmb_core::Scene;
use rmb_core::mesh_export::{Grid, MeshSettings};
use rmb_core::queue::{JobWhat, QueueJob};
use rmb_core::voxel_export::VoxelSettings;

use crate::GpuContext;

/// Exports the surface of `scene` as a mesh, or as voxels when `voxels` is given (the export
/// window and queue jobs). The distances come from the GPU when a context is given. `progress`
/// gets the finished fraction and returns false to stop. Returns what was saved.
pub fn export_mesh(scene: &Scene, mesh: &MeshSettings, voxels: Option<&VoxelSettings>, ctx: Option<GpuContext>, path: &Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<String, String> {
    for e in rmb_core::compose::load_models(scene) {
        eprintln!("3D model not loaded: {e}");
    }
    let used = match voxels {
        Some(v) => rmb_core::voxel_export::limited(mesh, v),
        None => mesh.clone(),
    };
    let mut gpu_field = match ctx {
        Some(ctx) => Some(crate::GridField::new(ctx, scene, Grid::new(&used))?),
        None => None,
    };
    let field = gpu_field.as_mut().map(|f| f as &mut dyn rmb_core::mesh_export::Field);
    if let Some(v) = voxels {
        let r = rmb_core::voxel_export::export(scene, &used, v, field, path, progress)?;
        let files = r.files.len();
        let models = if r.models > 1 { format!(", {} models", r.models) } else { String::new() };
        return Ok(format!("{} ({} voxels, {files} file{}{models}{})", path.display(), r.voxels, if files == 1 { "" } else { "s" }, sampled_note(r.sampled, r.fallback)));
    }
    let r = rmb_core::mesh_export::export(scene, &used, field, path, progress)?;
    let removed = if r.pieces > 0 { format!(", {} loose pieces removed", r.pieces) } else { String::new() };
    Ok(format!("{} ({} vertices, {} triangles{removed}{})", path.display(), r.vertices, r.triangles, sampled_note(r.sampled, r.fallback)))
}

/// ", 23 % of the grid sampled" when sparse sampling skipped part of the grid, or a note that
/// it fell back to every sample.
pub fn sampled_note(share: f64, fallback: bool) -> String {
    if fallback {
        ", every sample computed: the distance estimates are too large for skipping empty space".into()
    } else if share < 0.995 {
        format!(", {:.0} % of the grid sampled", share * 100.0)
    } else {
        String::new()
    }
}

/// Renders `job` and writes its output; returns a short description of what was written.
/// `progress` gets the finished fraction; setting `cancel` stops after the current pass.
pub fn run_job(job: &QueueJob, ctx: Option<GpuContext>, ffmpeg: &Path, cancel: &AtomicBool, mut progress: impl FnMut(f32)) -> Result<String, String> {
    let scene = job.load_scene()?;
    if let Some(dir) = job.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut keep_going = |p: f32| {
        progress(p);
        !cancel.load(Ordering::Relaxed)
    };
    match &job.what {
        JobWhat::Mesh { mesh } => return export_mesh(&scene, mesh, None, ctx, &job.output, &mut keep_going),
        JobWhat::Voxels { mesh, voxels } => return export_mesh(&scene, mesh, Some(voxels), ctx, &job.output, &mut keep_going),
        _ => {}
    }
    for e in rmb_core::compose::load_models(&scene) {
        eprintln!("3D model not loaded: {e}");
    }
    let (w, h) = job.size(&scene);
    let samples = job.samples.max(1);
    match job.what.clone() {
        JobWhat::Image { kind, tiles } => {
            let tile = match tiles {
                Some(0) => None,
                Some(t) => Some(t),
                None => rmb_core::io::image::auto_tile(w, h),
            };
            let outcome = match (ctx, tile) {
                (Some(ctx), Some(t)) => {
                    let (img, outcome) = crate::render_tiled_hdr(ctx, &scene, w, h, samples, t, kind == rmb_core::io::image::ImageKind::Exr, &mut keep_going)?;
                    rmb_core::io::image::save_render_ex(&job.output, img, &scene, kind, true)?;
                    outcome
                }
                (Some(ctx), None) => {
                    let img = crate::render_blocking_hdr(ctx, &scene, w, h, samples, &mut keep_going)?;
                    rmb_core::io::image::save_render(&job.output, img, &scene, kind)?
                }
                (None, _) => {
                    let ss = scene.post.output_scale();
                    let mut r = rmb_core::render::cpu::CpuRenderer::new(scene.clone(), w * ss, h * ss);
                    for i in 0..samples {
                        if cancel.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        r.render_pass();
                        keep_going((i + 1) as f32 / samples as f32);
                    }
                    let img = if ss > 1 { r.hdr_image().finish_supersampled(&scene.post) } else { r.hdr_image() };
                    rmb_core::io::image::save_render(&job.output, img, &scene, kind)?
                }
            };
            let note = if scene.post.denoise { format!(", {}", outcome.describe()) } else { String::new() };
            Ok(format!("{} ({w} × {h}, {samples} samples{note})", job.output.display()))
        }
        JobWhat::Animation { format, from, to } => {
            let mut anim = scene.animation.clone().filter(|a| !a.keyframes.is_empty()).ok_or("the scene has no animation")?;
            anim.ensure_audio_levels(job.scene_file.as_deref().and_then(Path::parent), ffmpeg)?;
            let plan = rmb_core::animation::AnimationPlan::new(&anim)?;
            let last = plan.frame_count().saturating_sub(1);
            let (from, to) = (from.min(last), to.min(last));
            if from > to {
                return Err("the first frame is after the last one".into());
            }
            if format.needs_ffmpeg() && !rmb_core::video::ffmpeg_available(ffmpeg) {
                return Err(format!("{} needs ffmpeg, which was not found", format.label()));
            }
            let audio = anim.audio_track(from, job.scene_file.as_deref().and_then(Path::parent));
            let mut sink = rmb_core::video::VideoSink::new(&job.output, format, w, h, plan.fps(), ffmpeg, audio.as_ref())?;
            // Spherical video metadata as the projection asks (panoramas).
            let (meta, mut vr_note) = if format.needs_ffmpeg() { rmb_core::video::spherical::Spherical::for_movie(&plan.scene_at_time(0.0).view, None) } else { (None, None) };
            sink.set_spherical(meta);
            let size = (scene.width, scene.height);
            let frame_scene = |t: f64| {
                let mut s = plan.scene_at_time(t);
                (s.width, s.height) = size;
                s
            };
            crate::render_animation(ctx, from..to + 1, w, h, samples, anim.shutter, frame_scene, cancel, |p| {
                keep_going(p);
            }, format.hdr_frames(), |f, frame| sink.write(f - from, frame))?;
            if let Some(n) = sink.finish()? {
                vr_note = Some(n);
            }
            let vr = vr_note.map(|n| format!(", {n}")).unwrap_or_default();
            Ok(format!("{} ({} frames, {w} × {h}, {samples} samples{vr})", job.output.display(), to + 1 - from))
        }
        JobWhat::Mesh { .. } | JobWhat::Voxels { .. } => unreachable!("exported above"),
    }
}
