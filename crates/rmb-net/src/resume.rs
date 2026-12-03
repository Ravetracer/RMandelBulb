// SPDX-License-Identifier: LGPL-2.1-or-later
//! Resuming a job after the server stopped (restart, crash, cancel): finished pieces stay on
//! disk next to the output, animation frames in their folder, still images in
//! `<output>.parts` (the sum of the finished sample ranges, or the finished tiles). A marker
//! file holds a fingerprint of the job; a new run of the same job (same scene, files, size,
//! samples, frames and output) takes the pieces over, any other job starts afresh.

use std::path::{Path, PathBuf};

use rmb_core::render::denoise::{HdrImage, TileRect};

use crate::proto::JobSpec;

/// The marker file in the pieces' folder.
pub const MARKER: &str = ".rmb-net-job";

/// Fingerprint of a job: its spec without the run's id, and the output path.
pub fn fingerprint(spec: &JobSpec, output: &Path) -> String {
    let mut s = spec.clone();
    s.job_id = 0;
    let json = serde_json::to_string(&s).unwrap_or_default();
    crate::proto::sha256(format!("{json}\n{}", output.display()).as_bytes())
}

/// Folder of a still image's pieces.
pub fn parts_dir(output: &Path) -> PathBuf {
    output.with_extension("parts")
}

/// Opens `dir` for the job `fp`: true when it holds pieces of the same job. Otherwise the files
/// `owned` says belong to earlier jobs are removed and the marker is written. Unfinished
/// writes (`.part`) go in any case.
pub fn open(dir: &Path, fp: &str, owned: impl Fn(&str) -> bool) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let marker = dir.join(MARKER);
    let same = std::fs::read_to_string(&marker).is_ok_and(|m| m.trim() == fp);
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".part") || (!same && name != MARKER && owned(&name)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    if !same {
        std::fs::write(&marker, fp).map_err(|e| format!("{}: {e}", marker.display()))?;
    }
    Ok(same)
}

/// The job is finished: its pieces are no longer needed for resuming.
pub fn close(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(MARKER));
}

/// Writes `bytes` to `file` through a `.part` file (never half a piece).
pub fn write(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = file.with_extension("part");
    std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, file)).map_err(|e| format!("{}: {e}", file.display()))
}

/// The file of tile `i`.
pub fn tile_file(dir: &Path, i: u32) -> PathBuf {
    dir.join(format!("tile_{i:05}.bin"))
}

/// The file of the sample sum.
pub fn sum_file(dir: &Path) -> PathBuf {
    dir.join("samples.bin")
}

/// The own part of tile `t` cut out of its rendered region `part` (the passes only with
/// `passes`), as bytes: width, height, passes flag, then color and (with passes) albedo,
/// normal, emission, coverage and depth.
pub fn encode_tile(part: &HdrImage, t: &TileRect, passes: bool) -> Vec<u8> {
    let (w, h) = (t.x1 - t.x0, t.y1 - t.y0);
    let mut out = Vec::with_capacity(12 + (w * h) as usize * if passes { 56 } else { 12 });
    for v in [w, h, passes as u32] {
        out.extend(v.to_le_bytes());
    }
    let mut put = |v: &[f32], k: usize| {
        for y in t.y0..t.y1 {
            let row = ((y - t.oy) * part.width + (t.x0 - t.ox)) as usize;
            for x in row * k..(row + w as usize) * k {
                out.extend(v.get(x).copied().unwrap_or(0.0).to_le_bytes());
            }
        }
    };
    put(&part.color, 3);
    if passes {
        put(&part.albedo, 3);
        put(&part.normal, 3);
        put(&part.emission, 3);
        put(&part.alpha, 1);
        put(&part.depth, 1);
    }
    out
}

/// The inverse of [`encode_tile`]: the own part as an image of its size.
pub fn decode_tile(bytes: &[u8]) -> Result<HdrImage, String> {
    let rd = |i: usize| bytes.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (Some(w), Some(h), Some(passes)) = (rd(0), rd(1), rd(2)) else { return Err("a broken tile file".into()) };
    let n = w as usize * h as usize;
    let passes = passes != 0;
    if bytes.len() != 12 + n * 4 * if passes { 14 } else { 3 } {
        return Err("a tile file of the wrong size".into());
    }
    let mut at = 3;
    let mut take = |len: usize| -> Vec<f32> {
        let v = (at..at + len).map(|i| f32::from_bits(rd(i).unwrap_or(0))).collect();
        at += len;
        v
    };
    let mut img = HdrImage { width: w, height: h, color: take(n * 3), ..Default::default() };
    if passes {
        img.albedo = take(n * 3);
        img.normal = take(n * 3);
        img.emission = take(n * 3);
        img.alpha = take(n);
        img.depth = take(n);
    }
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_keep_the_same_job_and_clear_others() {
        let dir = std::env::temp_dir().join(format!("rmb-resume-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let owned = |n: &str| n.starts_with("frame_");
        assert!(!open(&dir, "a", owned).unwrap());
        write(&dir.join("frame_00000.png"), b"x").unwrap();
        std::fs::write(dir.join("frame_00001.part"), b"half").unwrap();
        std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
        // The same job: the frame stays, the unfinished write goes.
        assert!(open(&dir, "a", owned).unwrap());
        assert!(dir.join("frame_00000.png").exists() && !dir.join("frame_00001.part").exists());
        // Another job: its frames go, other files stay.
        assert!(!open(&dir, "b", owned).unwrap());
        assert!(!dir.join("frame_00000.png").exists() && dir.join("notes.txt").exists());
        close(&dir);
        assert!(!dir.join(MARKER).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiles_round_trip_their_own_part() {
        let mut part = HdrImage::blank(4, 3, true);
        for (i, c) in part.color.iter_mut().enumerate() {
            *c = i as f32;
        }
        part.depth = (0..12).map(|i| i as f32 * 0.5).collect();
        // Own part: x 1..3, y 1..3 of a region at (0, 0).
        let t = TileRect { x0: 1, y0: 1, x1: 3, y1: 3, ox: 0, oy: 0 };
        for passes in [false, true] {
            let own = decode_tile(&encode_tile(&part, &t, passes)).unwrap();
            assert_eq!((own.width, own.height), (2, 2));
            assert_eq!(&own.color[..3], &part.color[15..18]);
            assert_eq!(own.depth.len(), if passes { 4 } else { 0 });
            if passes {
                assert_eq!(own.depth[3], part.depth[10]);
            }
        }
    }
}
