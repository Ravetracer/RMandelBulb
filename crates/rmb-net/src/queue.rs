// SPDX-License-Identifier: LGPL-2.1-or-later
//! Render queue jobs (`rmb_core::queue`) on the network clients: an image or animation job
//! becomes a network job with the same size, samples, frames and output. Mesh and voxel jobs
//! are not network jobs (they run on the server's own machine).

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use rmb_core::queue::{JobWhat, QueueJob};

use crate::proto::JobKind;
use crate::server::{JobRequest, Output, Status, Target};

/// The network job for a queue job; None for jobs that only run locally (mesh, voxels).
pub fn request(job: &QueueJob, ffmpeg: &Path, key: Option<String>) -> Result<Option<JobRequest>, String> {
    if !job.what.is_render() {
        return Ok(None);
    }
    let scene = job.load_scene()?;
    let (width, height) = job.size(&scene);
    let scene_dir = job.scene_file.as_deref().and_then(Path::parent).map(Path::to_path_buf);
    let (kind, output, tiles) = match job.what.clone() {
        JobWhat::Image { kind, tiles } => (JobKind::Still, Output::Still { path: job.output.clone(), kind }, tiles),
        JobWhat::Animation { format, from, to } => {
            let anim = scene.animation.as_ref().filter(|a| !a.keyframes.is_empty()).ok_or("the scene has no animation")?;
            let last = rmb_core::animation::AnimationPlan::new(anim)?.frame_count().saturating_sub(1);
            let (from, to) = (from.min(last), to.min(last));
            if from > to {
                return Err("the first frame is after the last one".into());
            }
            if format.needs_ffmpeg() && !rmb_core::video::ffmpeg_available(ffmpeg) {
                return Err(format!("{} needs ffmpeg, which was not found", format.label()));
            }
            (JobKind::Animation { from, to }, Output::Animation { path: job.output.clone(), format, ffmpeg: ffmpeg.to_path_buf(), keep_frames: false }, None)
        }
        JobWhat::Mesh { .. } | JobWhat::Voxels { .. } => return Ok(None),
    };
    if let Some(dir) = job.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(Some(JobRequest { scene, scene_dir, width, height, samples: job.samples.max(1), kind, output, key, tiles }))
}

/// Renders a queue job on `targets` (blocking, like `server::run_job`). Errors for jobs that
/// only run locally.
pub fn run_job(job: &QueueJob, targets: Vec<Target>, ffmpeg: &Path, key: Option<String>, status: Arc<Mutex<Status>>, cancel: Arc<AtomicBool>) -> Result<String, String> {
    let req = request(job, ffmpeg, key)?.ok_or("mesh and voxel jobs run on this computer only")?;
    crate::server::run_job(req, targets, status, cancel)
}
