// SPDX-License-Identifier: LGPL-2.1-or-later
//! Voxel export: the grid of the mesh export (`mesh_export::Grid`, `Field`) as voxels, written
//! as a stack of PNG images (one per z layer, like Mandelbulb3D's voxel export) or as a
//! MagicaVoxel `.vox` file (models of at most 256 voxels per side; larger grids become several
//! models placed by a scene graph; colors in one 255-entry palette).
//!
//! A voxel is filled where the distance estimate at its center is below the mesh export's
//! thickness (the same surface as the mesh). Hollow exports keep only the filled voxels next
//! to an empty one (the visible shell). Layers are streamed: memory grows with one layer, not
//! with the grid (MagicaVoxel voxels wait in spool files until the palette is known).

use std::collections::HashMap;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Program;
use crate::math::{V3, v3};
use crate::mesh_export::{CpuField, Field, Grid, MeshSettings, SPARSE_FAILED, SparseField};
use crate::scene::Scene;

/// Largest model side of a MagicaVoxel file.
pub const VOX_MAX: u32 = 256;

/// Largest side of a MagicaVoxel export (8 models of 256 per side).
pub const VOX_SCENE_MAX: u32 = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoxelFormat {
    /// A folder of PNG images, one per z layer (bottom first): white on black, or colors with
    /// transparency.
    #[default]
    PngStack,
    /// A MagicaVoxel file (`.vox`): one model, or several of at most 256³ in a scene graph.
    MagicaVoxel,
}

impl VoxelFormat {
    pub const ALL: [VoxelFormat; 2] = [VoxelFormat::PngStack, VoxelFormat::MagicaVoxel];

    pub fn label(self) -> &'static str {
        match self {
            VoxelFormat::PngStack => "PNG slices (folder)",
            VoxelFormat::MagicaVoxel => "MagicaVoxel (.vox)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoxelSettings {
    pub format: VoxelFormat,
    /// Colors from the scene's coloring (else white).
    pub colors: bool,
    /// Only the voxels next to empty space.
    pub hollow: bool,
}

impl Default for VoxelSettings {
    fn default() -> Self {
        VoxelSettings { format: VoxelFormat::PngStack, colors: true, hollow: false }
    }
}

/// The mesh settings with the resolution limited for the format (MagicaVoxel: 2048 voxels per
/// side; a multiple of 256 becomes one less, so the voxels fill whole models: 256 gives one
/// model of 256³ rather than a second one a voxel thick).
pub fn limited(mesh: &MeshSettings, vox: &VoxelSettings) -> MeshSettings {
    let mut m = mesh.clone();
    if vox.format == VoxelFormat::MagicaVoxel {
        // Grid samples are the voxels: one more sample than cells per side.
        if m.resolution >= VOX_MAX && m.resolution.is_multiple_of(VOX_MAX) {
            m.resolution -= 1;
        }
        m.resolution = m.resolution.min(VOX_SCENE_MAX - 1);
    }
    m
}

/// MagicaVoxel models per axis for a grid of `n` voxels (at most 256 per model side).
pub fn vox_models(n: [usize; 3]) -> [usize; 3] {
    n.map(|v| v.max(1).div_ceil(VOX_MAX as usize))
}

/// What a voxel export made.
#[derive(Clone, Debug)]
pub struct VoxelResult {
    /// Voxels written.
    pub voxels: usize,
    /// Files written (one per layer for PNG slices).
    pub files: Vec<PathBuf>,
    /// MagicaVoxel models (empty ones are left out; 0 for PNG slices).
    pub models: usize,
    /// Share of the grid's samples that were computed (below 1 with sparse sampling).
    pub sampled: f64,
    /// Sparse sampling found the estimates too large, so every sample was computed.
    pub fallback: bool,
}

/// One z layer of the result: filled voxels (x fastest) and their colors (sRGB).
struct Layer {
    filled: Vec<bool>,
    colors: Vec<[u8; 3]>,
}

/// Exports the voxels of `scene` in the box and grid of `mesh`. PNG stacks go into the folder
/// `path` (created), MagicaVoxel models into the file `path`.
pub fn export(scene: &Scene, mesh: &MeshSettings, vox: &VoxelSettings, field: Option<&mut dyn Field>, path: &Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<VoxelResult, String> {
    let mesh = limited(mesh, vox);
    let driven = crate::animation::still_scene(scene);
    let scene = driven.as_ref().unwrap_or(scene);
    let prog = Program::for_scene(scene);
    let grid = Grid::new(&mesh);
    let iso = (mesh.thickness.max(0.0) * grid.step) as f32;
    let mut cpu = CpuField { prog: &prog };
    let field: &mut dyn Field = match field {
        Some(f) => f,
        None => &mut cpu,
    };
    let (voxels, files, models, sampled, fallback) = if mesh.sparse {
        let mut sparse = SparseField::new(field, &prog, iso as f64, crate::mesh_export::sparse_trust(scene));
        match layers(scene, &prog, &grid, iso, vox, &mut sparse, path, progress) {
            Ok((n, files, models)) => (n, files, models, sparse.share(), false),
            Err(e) if e == SPARSE_FAILED => {
                let (n, files, models) = layers(scene, &prog, &grid, iso, vox, field, path, progress)?;
                (n, files, models, 1.0, true)
            }
            Err(e) => return Err(e),
        }
    } else {
        let (n, files, models) = layers(scene, &prog, &grid, iso, vox, field, path, progress)?;
        (n, files, models, 1.0, false)
    };
    progress(1.0);
    Ok(VoxelResult { voxels, files, models, sampled, fallback })
}

/// The layers of the export from `field`; returns the voxels written, the files and the
/// MagicaVoxel models.
#[allow(clippy::too_many_arguments)]
fn layers(scene: &Scene, prog: &Program, grid: &Grid, iso: f32, vox: &VoxelSettings, field: &mut dyn Field, path: &Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<(usize, Vec<PathBuf>, usize), String> {
    let grid = *grid;
    let [nx, ny, nz] = grid.n;
    let sc = crate::render::shading_scene(scene);
    let shader = crate::render::cpu::Shader::new(&sc, prog, scene.width.max(1), scene.height.max(1));
    let display = scene.post.display_space;
    let mut raw = vec![0f32; nx * ny];
    let mut slice = |z: usize, raw: &mut Vec<f32>| -> Result<Vec<bool>, String> {
        if z >= nz {
            return Ok(vec![false; nx * ny]);
        }
        field.slice(&grid, z, raw)?;
        Ok(raw.iter().map(|v| *v - iso < 0.0).collect())
    };
    // Rolling layers below, at and above z (hollow needs the neighbors).
    let mut below = vec![false; nx * ny];
    let mut here = slice(0, &mut raw)?;
    let mut writer = Writer::new(vox, path, grid.n)?;
    let mut count = 0;
    for z in 0..nz {
        let above = slice(z + 1, &mut raw)?;
        // Filled voxels next to an empty one (or the box) form the shell.
        let shell: Vec<bool> = (0..nx * ny)
            .map(|i| {
                if !here[i] {
                    return false;
                }
                let (x, y) = (i % nx, i / nx);
                let empty = |x: isize, y: isize| x < 0 || y < 0 || x >= nx as isize || y >= ny as isize || !here[y as usize * nx + x as usize];
                let (xi, yi) = (x as isize, y as isize);
                empty(xi - 1, yi) || empty(xi + 1, yi) || empty(xi, yi - 1) || empty(xi, yi + 1) || !below[i] || !above[i]
            })
            .collect();
        let keep = if vox.hollow { shell.clone() } else { here.clone() };
        let colors: Vec<[u8; 3]> = if vox.colors {
            let mut colors: Vec<[u8; 3]> = shell
                .par_iter()
                .enumerate()
                .map_init(
                    || prog.evaluator(),
                    |ev, (i, sh)| {
                        if !*sh {
                            return [0; 3];
                        }
                        let p = grid.origin + v3((i % nx) as f64, (i / nx) as f64, z as f64) * grid.step;
                        let n = gradient(ev, p, grid.step);
                        let c = shader.surface_base(ev, p, n);
                        c.map(|v| {
                            let v = if display { v } else { crate::render::srgb_encode(v) };
                            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                        })
                    },
                )
                .collect();
            // Interior voxels (never visible from outside) get the layer's mean shell color.
            let (mut sum, mut n) = ([0u64; 3], 0u64);
            for (c, _) in colors.iter().zip(&shell).filter(|(_, s)| **s) {
                for k in 0..3 {
                    sum[k] += c[k] as u64;
                }
                n += 1;
            }
            let mean = if n > 0 { sum.map(|v| ((v + n / 2) / n) as u8) } else { [255; 3] };
            for (c, (k, sh)) in colors.iter_mut().zip(keep.iter().zip(&shell)) {
                if *k && !*sh {
                    *c = mean;
                }
            }
            colors
        } else {
            vec![[255; 3]; nx * ny]
        };
        count += keep.iter().filter(|k| **k).count();
        writer.layer(z, Layer { filled: keep, colors })?;
        below = std::mem::replace(&mut here, above);
        if !progress((z + 1) as f32 / nz as f32 * 0.98) {
            return Err("cancelled".into());
        }
    }
    let (files, models) = writer.finish()?;
    Ok((count, files, models))
}

/// Unit gradient of the distance estimate at `p` (for the color modes that use the normal).
fn gradient(ev: &mut crate::fractal::Evaluator, p: V3, step: f64) -> V3 {
    let h = step * 0.5;
    let k = [v3(1.0, -1.0, -1.0), v3(-1.0, -1.0, 1.0), v3(-1.0, 1.0, -1.0), v3(1.0, 1.0, 1.0)];
    let mut g = V3::ZERO;
    for kk in k {
        g += kk * ev.de(p + kk * h, h);
    }
    if g.length() > 1e-30 { g.normalize() } else { v3(0.0, 0.0, 1.0) }
}

struct Writer {
    format: VoxelFormat,
    path: PathBuf,
    nx: usize,
    ny: usize,
    colors: bool,
    files: Vec<PathBuf>,
    vox: Option<VoxSpool>,
}

impl Writer {
    fn new(vox: &VoxelSettings, path: &Path, n: [usize; 3]) -> Result<Writer, String> {
        let spool = match vox.format {
            VoxelFormat::PngStack => {
                std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
                None
            }
            VoxelFormat::MagicaVoxel => Some(VoxSpool::new(path, n).map_err(|e| format!("{}: {e}", path.display()))?),
        };
        Ok(Writer { format: vox.format, path: path.to_path_buf(), nx: n[0], ny: n[1], colors: vox.colors, files: Vec::new(), vox: spool })
    }

    fn layer(&mut self, z: usize, l: Layer) -> Result<(), String> {
        let (nx, ny) = (self.nx, self.ny);
        match self.format {
            VoxelFormat::PngStack => {
                // Seen from above: x to the right, y up (the image's first row is the largest y).
                let file = self.path.join(format!("slice_{z:04}.png"));
                let res = if self.colors {
                    let mut px = vec![0u8; nx * ny * 4];
                    for y in 0..ny {
                        for x in 0..nx {
                            let i = y * nx + x;
                            if l.filled[i] {
                                let o = ((ny - 1 - y) * nx + x) * 4;
                                px[o..o + 3].copy_from_slice(&l.colors[i]);
                                px[o + 3] = 255;
                            }
                        }
                    }
                    image::save_buffer(&file, &px, nx as u32, ny as u32, image::ExtendedColorType::Rgba8)
                } else {
                    let mut px = vec![0u8; nx * ny];
                    for y in 0..ny {
                        for x in 0..nx {
                            if l.filled[y * nx + x] {
                                px[(ny - 1 - y) * nx + x] = 255;
                            }
                        }
                    }
                    image::save_buffer(&file, &px, nx as u32, ny as u32, image::ExtendedColorType::L8)
                };
                res.map_err(|e| format!("{}: {e}", file.display()))?;
                self.files.push(file);
            }
            VoxelFormat::MagicaVoxel => {
                let path = &self.path;
                self.vox.as_mut().expect("spool").layer(z, &l).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        Ok(())
    }

    /// Finishes the output; returns the files and the number of MagicaVoxel models.
    fn finish(self) -> Result<(Vec<PathBuf>, usize), String> {
        match self.vox {
            None => Ok((self.files, 0)),
            Some(spool) => {
                let models = spool.finish(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
                Ok((vec![self.path], models))
            }
        }
    }
}

/// MagicaVoxel output. The grid is cut into models of at most 256 voxels per side; the voxels of
/// the models of the current band of 256 z layers go to spool files (one per model, 6 bytes per
/// voxel: position in the model, color), as the palette needs every color first. `finish`
/// writes the `.vox` file from them and removes the spool folder (also dropped on errors).
struct VoxSpool {
    dir: PathBuf,
    n: [usize; 3],
    models: [usize; 3],
    /// Voxels per model (x fastest, then y, then z).
    counts: Vec<u64>,
    /// Writers of the models of band `band` (x fastest).
    band: usize,
    writers: Vec<Option<BufWriter<std::fs::File>>>,
    /// Every color and its count.
    colors: HashMap<[u8; 3], u64>,
}

impl VoxSpool {
    fn new(path: &Path, n: [usize; 3]) -> std::io::Result<VoxSpool> {
        let name = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = path.with_file_name(format!(".{name}.parts-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let models = vox_models(n);
        Ok(VoxSpool { dir, n, models, counts: vec![0; models.iter().product()], band: 0, writers: (0..models[0] * models[1]).map(|_| None).collect(), colors: HashMap::new() })
    }

    fn part(&self, k: usize) -> PathBuf {
        self.dir.join(format!("{k}.bin"))
    }

    /// Flushes and closes the writers of the current band.
    fn close_band(&mut self) -> std::io::Result<()> {
        for w in self.writers.iter_mut() {
            if let Some(mut w) = w.take() {
                w.flush()?;
            }
        }
        Ok(())
    }

    fn layer(&mut self, z: usize, l: &Layer) -> std::io::Result<()> {
        let m = VOX_MAX as usize;
        if z / m != self.band {
            self.close_band()?;
            self.band = z / m;
        }
        let [nx, _, _] = self.n;
        let [mx, my, _] = self.models;
        for (i, f) in l.filled.iter().enumerate() {
            if !*f {
                continue;
            }
            let (x, y) = (i % nx, i / nx);
            let (bx, by) = (x / m, y / m);
            let k = (self.band * my + by) * mx + bx;
            let slot = by * mx + bx;
            if self.writers[slot].is_none() {
                let file = std::fs::OpenOptions::new().create(true).append(true).open(self.part(k))?;
                self.writers[slot] = Some(BufWriter::with_capacity(1 << 16, file));
            }
            let c = l.colors[i];
            self.writers[slot].as_mut().expect("writer").write_all(&[(x % m) as u8, (y % m) as u8, (z % m) as u8, c[0], c[1], c[2]])?;
            self.counts[k] += 1;
            *self.colors.entry(c).or_insert(0) += 1;
        }
        Ok(())
    }

    /// Writes the `.vox` file; returns the number of models in it.
    fn finish(mut self, path: &Path) -> std::io::Result<usize> {
        self.close_band()?;
        let (pal, index) = palette_counts(std::mem::take(&mut self.colors).into_iter().collect());
        let m = VOX_MAX as usize;
        let [mx, my, _] = self.models;
        let single = self.counts.len() == 1;
        // Empty models are left out; an empty grid still gets one (empty) model.
        let mut used: Vec<usize> = (0..self.counts.len()).filter(|&k| self.counts[k] > 0).collect();
        if used.is_empty() {
            used.push(0);
        }
        let corner = |k: usize| [k % mx, k / mx % my, k / (mx * my)].map(|v| v * m);
        let size = |k: usize| {
            let c = corner(k);
            [0, 1, 2].map(|a| (self.n[a] - c[a]).min(m))
        };
        // Scene graph: root transform 0 → group 1 → per model a transform (2 + 2j, moved to the
        // model's place) → shape (3 + 2j, model j). MagicaVoxel centers a model on its
        // translation (minus half its size, rounded down), so the grid's center is the origin.
        let mut graph = Vec::new();
        if !single {
            let mut root = Vec::new();
            for v in [0i32, 0, 1, -1, -1, 1, 0] {
                root.extend_from_slice(&v.to_le_bytes());
            }
            chunk(&mut graph, b"nTRN", &root, &[]);
            let mut group = Vec::new();
            for v in [1i32, 0, used.len() as i32] {
                group.extend_from_slice(&v.to_le_bytes());
            }
            for j in 0..used.len() {
                group.extend_from_slice(&(2 + 2 * j as i32).to_le_bytes());
            }
            chunk(&mut graph, b"nGRP", &group, &[]);
            for (j, &k) in used.iter().enumerate() {
                let (c, s) = (corner(k), size(k));
                let t: [i64; 3] = [0, 1, 2].map(|a| (c[a] + s[a] / 2) as i64 - (self.n[a] / 2) as i64);
                let mut tr = Vec::new();
                for v in [2 + 2 * j as i32, 0, 3 + 2 * j as i32, -1, 0, 1] {
                    tr.extend_from_slice(&v.to_le_bytes());
                }
                dict(&mut tr, &[("_t", &format!("{} {} {}", t[0], t[1], t[2]))]);
                chunk(&mut graph, b"nTRN", &tr, &[]);
                let mut shape = Vec::new();
                for v in [3 + 2 * j as i32, 0, 1, j as i32, 0] {
                    shape.extend_from_slice(&v.to_le_bytes());
                }
                chunk(&mut graph, b"nSHP", &shape, &[]);
            }
            let mut layer = Vec::new();
            layer.extend_from_slice(&0i32.to_le_bytes());
            dict(&mut layer, &[]);
            layer.extend_from_slice(&(-1i32).to_le_bytes());
            chunk(&mut graph, b"LAYR", &layer, &[]);
        }
        let mut rgba = Vec::with_capacity(1024);
        for k in 0..256 {
            let c = pal.get(k).copied().unwrap_or([0; 3]);
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
        let models_len: u64 = used.iter().map(|&k| 24 + 12 + 4 + 4 * self.counts[k]).sum();
        let children = models_len + graph.len() as u64 + 12 + 1024;
        let children = u32::try_from(children).map_err(|_| std::io::Error::other("more voxels than a .vox file can hold (4 GB)"))?;
        let mut out = BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
        out.write_all(b"VOX ")?;
        out.write_all(&150u32.to_le_bytes())?;
        out.write_all(b"MAIN")?;
        out.write_all(&0u32.to_le_bytes())?;
        out.write_all(&children.to_le_bytes())?;
        for &k in &used {
            let mut size_chunk = Vec::new();
            for v in size(k) {
                size_chunk.extend_from_slice(&(v as u32).to_le_bytes());
            }
            let mut head = Vec::new();
            chunk(&mut head, b"SIZE", &size_chunk, &[]);
            let count = self.counts[k] as u32;
            head.extend_from_slice(b"XYZI");
            head.extend_from_slice(&(4 + 4 * count).to_le_bytes());
            head.extend_from_slice(&0u32.to_le_bytes());
            head.extend_from_slice(&count.to_le_bytes());
            out.write_all(&head)?;
            if count == 0 {
                continue;
            }
            let mut part = std::io::BufReader::with_capacity(1 << 16, std::fs::File::open(self.part(k))?);
            let mut rec = [0u8; 6];
            for _ in 0..count {
                part.read_exact(&mut rec)?;
                // Palette index 0 is empty: colors are 1..=255.
                out.write_all(&[rec[0], rec[1], rec[2], index[&[rec[3], rec[4], rec[5]]] + 1])?;
            }
        }
        out.write_all(&graph)?;
        let mut tail = Vec::new();
        chunk(&mut tail, b"RGBA", &rgba, &[]);
        out.write_all(&tail)?;
        out.flush()?;
        Ok(used.len())
    }
}

impl Drop for VoxSpool {
    fn drop(&mut self) {
        self.writers.clear();
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// Appends a chunk: id, content size, children size, content, children.
fn chunk(out: &mut Vec<u8>, id: &[u8; 4], content: &[u8], children: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(content.len() as u32).to_le_bytes());
    out.extend_from_slice(&(children.len() as u32).to_le_bytes());
    out.extend_from_slice(content);
    out.extend_from_slice(children);
}

/// Appends a .vox dictionary (count, then key and value strings with their lengths).
fn dict(out: &mut Vec<u8>, pairs: &[(&str, &str)]) {
    out.extend_from_slice(&(pairs.len() as i32).to_le_bytes());
    for (k, v) in pairs {
        for s in [k, v] {
            out.extend_from_slice(&(s.len() as i32).to_le_bytes());
            out.extend_from_slice(s.as_bytes());
        }
    }
}

/// Up to 255 colors for `colors` (median cut on the colors weighted by their counts) and the
/// palette index (0-based) of every color.
pub fn palette(colors: &[[u8; 3]]) -> (Vec<[u8; 3]>, Vec<u8>) {
    let mut counts: HashMap<[u8; 3], u64> = HashMap::new();
    for c in colors {
        *counts.entry(*c).or_insert(0) += 1;
    }
    let (pal, index) = palette_counts(counts.into_iter().collect());
    let idx = colors.iter().map(|c| index[c]).collect();
    (pal, idx)
}

/// Up to 255 colors for the colors with their counts, and the palette index (0-based) of every
/// color.
fn palette_counts(mut all: Vec<([u8; 3], u64)>) -> (Vec<[u8; 3]>, HashMap<[u8; 3], u8>) {
    // Sorted, so equal inputs give the same palette (hash map order varies).
    all.sort_unstable();
    // Boxes of color entries; split the one with the widest channel range (weighted by count)
    // at its weighted median until there are 255.
    let mut boxes: Vec<Vec<([u8; 3], u64)>> = vec![all];
    while boxes.len() < 255 {
        let range = |b: &Vec<([u8; 3], u64)>| -> (u32, usize) {
            let mut best = (0, 0);
            for ch in 0..3 {
                let lo = b.iter().map(|e| e.0[ch]).min().unwrap_or(0);
                let hi = b.iter().map(|e| e.0[ch]).max().unwrap_or(0);
                let r = (hi - lo) as u32;
                if r > best.0 {
                    best = (r, ch);
                }
            }
            best
        };
        let Some((k, (_, ch))) = boxes.iter().enumerate().filter(|(_, b)| b.len() > 1).map(|(k, b)| (k, range(b))).max_by_key(|(k, (r, _))| (*r as u64) * boxes[*k].iter().map(|e| e.1).sum::<u64>().max(1).ilog2() as u64) else { break };
        let mut b = boxes.swap_remove(k);
        b.sort_by_key(|e| e.0[ch]);
        let total: u64 = b.iter().map(|e| e.1).sum();
        let mut acc = 0;
        let mut cut = 1;
        for (i, e) in b.iter().enumerate() {
            acc += e.1;
            if acc * 2 >= total {
                cut = (i + 1).clamp(1, b.len() - 1);
                break;
            }
        }
        let rest = b.split_off(cut);
        boxes.push(b);
        boxes.push(rest);
    }
    let mut pal = Vec::with_capacity(boxes.len());
    let mut index: HashMap<[u8; 3], u8> = HashMap::new();
    for (k, b) in boxes.iter().enumerate() {
        let total: u64 = b.iter().map(|e| e.1).sum::<u64>().max(1);
        let mean = [0, 1, 2].map(|ch| ((b.iter().map(|e| e.0[ch] as u64 * e.1).sum::<u64>() + total / 2) / total) as u8);
        pal.push(mean);
        for e in b {
            index.insert(e.0, k as u8);
        }
    }
    (pal, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_keeps_few_colors_exact_and_reduces_many() {
        let few = vec![[255, 0, 0], [0, 255, 0], [255, 0, 0], [0, 0, 255]];
        let (pal, idx) = palette(&few);
        assert_eq!(pal.len(), 3);
        for (c, i) in few.iter().zip(&idx) {
            assert_eq!(pal[*i as usize], *c);
        }
        let many: Vec<[u8; 3]> = (0..20000u32).map(|i| [(i * 7) as u8, (i * 13 / 3) as u8, (i / 80) as u8]).collect();
        let (pal, idx) = palette(&many);
        assert!(pal.len() <= 255);
        let err: f64 = many.iter().zip(&idx).map(|(c, i)| (0..3).map(|k| (c[k] as f64 - pal[*i as usize][k] as f64).abs()).sum::<f64>()).sum::<f64>() / many.len() as f64;
        assert!(err < 40.0, "mean error {err}");
    }

    #[test]
    fn mandelbulb_voxels_as_png_stack_and_vox() {
        let scene = Scene::default();
        let dir = std::env::temp_dir().join(format!("rmb-vox-{}", std::process::id()));
        let mesh = MeshSettings { resolution: 32, ..MeshSettings::default() };
        let full = VoxelSettings { format: VoxelFormat::PngStack, colors: false, hollow: false };
        let r = export(&scene, &mesh, &full, None, &dir.join("slices"), &mut |_| true).unwrap();
        let (n_full, files) = (r.voxels, r.files);
        assert_eq!(files.len(), Grid::new(&mesh).n[2]);
        let img = image::open(&files[files.len() / 2]).unwrap().to_luma8();
        assert!(img.pixels().any(|p| p.0[0] == 255) && img.pixels().any(|p| p.0[0] == 0));
        let hollow = VoxelSettings { format: VoxelFormat::MagicaVoxel, colors: true, hollow: true };
        let path = dir.join("bulb.vox");
        let r = export(&scene, &mesh, &hollow, None, &path, &mut |_| true).unwrap();
        let n_hollow = r.voxels;
        assert_eq!(r.models, 1);
        assert!(n_hollow > 1000 && n_hollow < n_full, "{n_hollow} of {n_full}");
        let data = std::fs::read(&path).unwrap();
        assert_eq!(&data[..4], b"VOX ");
        // Header, MAIN, SIZE, XYZI (count + 4 bytes per voxel), RGBA.
        assert_eq!(data.len(), 8 + 12 + (12 + 12) + (12 + 4 + 4 * n_hollow) + (12 + 1024));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sparse_voxels_match_dense() {
        let scene = Scene::default();
        let dir = std::env::temp_dir().join(format!("rmb-vox-sparse-{}", std::process::id()));
        let mesh = MeshSettings { min: v3(-3.0, -3.0, -3.0), max: v3(3.0, 3.0, 3.0), resolution: 120, ..MeshSettings::default() };
        let vox = VoxelSettings { format: VoxelFormat::PngStack, colors: true, hollow: false };
        let dense = export(&scene, &MeshSettings { sparse: false, ..mesh.clone() }, &vox, None, &dir.join("dense"), &mut |_| true).unwrap();
        let sparse = export(&scene, &mesh, &vox, None, &dir.join("sparse"), &mut |_| true).unwrap();
        assert_eq!(dense.voxels, sparse.voxels);
        assert!(dense.sampled == 1.0 && sparse.sampled < 0.6, "{}", sparse.sampled);
        for (a, b) in dense.files.iter().zip(&sparse.files) {
            assert_eq!(std::fs::read(a).unwrap(), std::fs::read(b).unwrap(), "{}", a.display());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A parsed `.vox` file: model sizes, voxels per model, transform translations (in node
    /// order), shape model ids, group children and the palette length.
    #[derive(Default, Debug)]
    struct Parsed {
        sizes: Vec<[u32; 3]>,
        voxels: Vec<Vec<[u8; 4]>>,
        translations: Vec<Option<[i32; 3]>>,
        shapes: Vec<(i32, i32)>,
        groups: Vec<Vec<i32>>,
        rgba: usize,
    }

    fn parse_vox(data: &[u8]) -> Parsed {
        let int = |d: &[u8], o: &mut usize| {
            let v = i32::from_le_bytes(d[*o..*o + 4].try_into().unwrap());
            *o += 4;
            v
        };
        let string = |d: &[u8], o: &mut usize| {
            let n = int(d, o) as usize;
            let s = String::from_utf8(d[*o..*o + n].to_vec()).unwrap();
            *o += n;
            s
        };
        let dict = |d: &[u8], o: &mut usize| -> Vec<(String, String)> { (0..int(d, o)).map(|_| (string(d, o), string(d, o))).collect() };
        assert_eq!(&data[..4], b"VOX ");
        assert_eq!(&data[8..12], b"MAIN");
        let mut o = 12;
        assert_eq!(int(data, &mut o), 0);
        let children = int(data, &mut o) as usize;
        assert_eq!(20 + children, data.len());
        let mut p = Parsed::default();
        while o < data.len() {
            let id = &data[o..o + 4];
            o += 4;
            let len = int(data, &mut o) as usize;
            assert_eq!(int(data, &mut o), 0, "no children below MAIN's");
            let c = &data[o..o + len];
            let mut q = 0;
            match id {
                b"SIZE" => p.sizes.push([0, 1, 2].map(|_| int(c, &mut q) as u32)),
                b"XYZI" => {
                    let n = int(c, &mut q) as usize;
                    assert_eq!(len, 4 + 4 * n);
                    p.voxels.push(c[4..].chunks(4).map(|v| [v[0], v[1], v[2], v[3]]).collect());
                    q = len;
                }
                b"nTRN" => {
                    let node = int(c, &mut q);
                    dict(c, &mut q);
                    let _child = int(c, &mut q);
                    assert_eq!(int(c, &mut q), -1);
                    let _layer = int(c, &mut q);
                    assert_eq!(int(c, &mut q), 1);
                    let frame = dict(c, &mut q);
                    let t = frame.iter().find(|(k, _)| k == "_t").map(|(_, v)| {
                        let n: Vec<i32> = v.split(' ').map(|x| x.parse().unwrap()).collect();
                        [n[0], n[1], n[2]]
                    });
                    assert_eq!(node as usize, p.translations.len() + p.groups.len() + p.shapes.len());
                    p.translations.push(t);
                }
                b"nGRP" => {
                    int(c, &mut q);
                    dict(c, &mut q);
                    let n = int(c, &mut q);
                    p.groups.push((0..n).map(|_| int(c, &mut q)).collect());
                }
                b"nSHP" => {
                    let node = int(c, &mut q);
                    dict(c, &mut q);
                    assert_eq!(int(c, &mut q), 1);
                    let model = int(c, &mut q);
                    dict(c, &mut q);
                    p.shapes.push((node, model));
                }
                b"LAYR" => {}
                b"RGBA" => p.rgba = len,
                other => panic!("unexpected chunk {:?}", std::str::from_utf8(other)),
            }
            if id != b"LAYR" && id != b"RGBA" {
                assert_eq!(q, len, "{:?} fully read", std::str::from_utf8(id));
            }
            o += len;
        }
        p
    }

    /// Distance to a sphere of radius `r` at the origin.
    struct Sphere(f64);

    impl Field for Sphere {
        fn slice(&mut self, g: &Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
            for (i, v) in out.iter_mut().enumerate() {
                let p = g.origin + v3((i % g.n[0]) as f64, (i / g.n[0]) as f64, z as f64) * g.step;
                *v = (p.length() - self.0) as f32;
            }
            Ok(())
        }
    }

    #[test]
    fn large_grids_become_several_vox_models() {
        let scene = Scene::default();
        let dir = std::env::temp_dir().join(format!("rmb-vox-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 301 × 11 × 301 voxels: 2 × 1 × 2 models.
        let mesh = MeshSettings { min: v3(-1.5, -0.05, -1.5), max: v3(1.5, 0.05, 1.5), resolution: 300, sparse: false, ..MeshSettings::default() };
        let n = Grid::new(&mesh).n;
        assert_eq!(n, [301, 11, 301]);
        assert_eq!(vox_models(n), [2, 1, 2]);
        let vox = VoxelSettings { format: VoxelFormat::MagicaVoxel, colors: false, hollow: true };
        let path = dir.join("big.vox");
        // The sphere is cut by the box, so the corner model holds voxels too.
        let r = export(&scene, &mesh, &vox, Some(&mut Sphere(1.6)), &path, &mut |_| true).unwrap();
        assert_eq!(r.models, 4);
        let p = parse_vox(&std::fs::read(&path).unwrap());
        assert_eq!(p.sizes, vec![[256, 11, 256], [45, 11, 256], [256, 11, 45], [45, 11, 45]]);
        assert_eq!(p.voxels.iter().map(|v| v.len()).sum::<usize>(), r.voxels);
        for (s, v) in p.sizes.iter().zip(&p.voxels) {
            assert!(!v.is_empty());
            assert!(v.iter().all(|v| (v[0] as u32) < s[0] && (v[1] as u32) < s[1] && (v[2] as u32) < s[2] && v[3] >= 1));
        }
        assert_eq!(p.rgba, 1024);
        // Root transform, group of four transforms, each with a shape of its model.
        assert_eq!(p.groups, vec![vec![2, 4, 6, 8]]);
        assert_eq!(p.shapes, vec![(3, 0), (5, 1), (7, 2), (9, 3)]);
        assert_eq!(p.translations[0], None);
        // Model corner + half its size - half the grid: the grid's center at the origin.
        let t: Vec<[i32; 3]> = p.translations[1..].iter().map(|t| t.unwrap()).collect();
        assert_eq!(t, vec![[-22, -0, -22], [256 + 22 - 150, 0, -22], [-22, 0, 256 + 22 - 150], [128, 0, 128]]);
        // Every voxel lands where the grid has it: on the sphere's shell or a face of the box.
        let g = Grid::new(&mesh);
        for (k, (s, vs)) in p.sizes.iter().zip(&p.voxels).enumerate() {
            let corner = [(k % 2) * 256, 0, (k / 2) * 256];
            for v in vs {
                let (x, y, z) = (corner[0] + v[0] as usize, v[1] as usize, corner[2] + v[2] as usize);
                let q = g.origin + v3(x as f64, y as f64, z as f64) * g.step;
                let face = x == 0 || x == 300 || y == 0 || y == 10 || z == 0 || z == 300;
                assert!(q.length() < 1.6 + g.step && (face || q.length() > 1.6 - 2.0 * g.step), "{q:?} in model {k} of size {s:?}");
            }
        }
        // No spool folder is left behind.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
