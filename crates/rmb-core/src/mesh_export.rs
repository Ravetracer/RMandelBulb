// SPDX-License-Identifier: LGPL-2.1-or-later
//! Mesh export: the scene's distance estimate sampled on a grid, turned into a closed triangle
//! mesh by surface nets (one vertex per grid cell the surface passes through, one quad per grid
//! edge it crosses), with vertex normals and colors, written as PLY, OBJ or STL.
//!
//! The grid is processed one slice at a time, so memory grows with the mesh, not with the grid.
//! Samples outside the box count as empty space: where the fractal reaches the box, the mesh is
//! closed by a cap on the box face (watertight for 3D printing).

use std::io::Write;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Program;
use crate::math::{V3, v3};
use crate::scene::Scene;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshFormat {
    /// Binary PLY with normals and vertex colors (Blender, MeshLab, most 3D tools).
    #[default]
    Ply,
    /// Wavefront OBJ with normals; vertex colors as the common `v x y z r g b` extension.
    Obj,
    /// Binary STL (3D printing; no colors).
    Stl,
}

impl MeshFormat {
    pub const ALL: [MeshFormat; 3] = [MeshFormat::Ply, MeshFormat::Obj, MeshFormat::Stl];

    pub fn label(self) -> &'static str {
        match self {
            MeshFormat::Ply => "PLY (colors)",
            MeshFormat::Obj => "OBJ",
            MeshFormat::Stl => "STL (3D printing)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            MeshFormat::Ply => "ply",
            MeshFormat::Obj => "obj",
            MeshFormat::Stl => "stl",
        }
    }

    /// The format of a file name's extension.
    pub fn of_path(path: &std::path::Path) -> Option<MeshFormat> {
        let e = path.extension()?.to_str()?.to_ascii_lowercase();
        MeshFormat::ALL.into_iter().find(|f| f.extension() == e)
    }
}

/// What to export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeshSettings {
    /// Corners of the box that is sampled (world units).
    pub min: V3,
    pub max: V3,
    /// Grid cells along the longest side of the box.
    pub resolution: u32,
    /// The surface lies this many grid cells outside the fractal: 0.5 keeps the shape, larger
    /// values thicken thin parts (3D printing).
    pub thickness: f64,
    /// Colors from the scene's coloring: per vertex, or with `texture` in a texture image.
    pub colors: bool,
    /// Bakes the colors into a texture image of this many pixels per side (PLY and OBJ, see
    /// `mesh_texture`); 0: vertex colors.
    pub texture: u32,
    /// Moves the vertices onto the surface after the grid gives them (sharper, slower).
    pub refine: bool,
    /// Writes y up instead of z up (x, z, -y).
    pub y_up: bool,
    pub format: MeshFormat,
    /// Removes loose pieces with fewer triangles than this share of the whole mesh (percent;
    /// 0 keeps everything): the dust around fractal surfaces.
    pub min_piece: f64,
    /// Keeps this share of the triangles (percent; 100 = all) by merging vertices where the
    /// surface is flat (`mesh_simplify::decimate`).
    pub reduce: f64,
    /// Skips the blocks of the grid that the distance estimate shows to be empty
    /// (`SparseField`): the same result, far fewer samples around thin or small shapes.
    pub sparse: bool,
}

impl Default for MeshSettings {
    fn default() -> Self {
        MeshSettings { min: v3(-1.5, -1.5, -1.5), max: v3(1.5, 1.5, 1.5), resolution: 256, thickness: 0.5, colors: true, texture: 0, refine: true, y_up: false, format: MeshFormat::Ply, min_piece: 0.0, reduce: 100.0, sparse: true }
    }
}

/// Sample grid of a box: `n` samples per axis, `step` apart, starting at `origin`.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub origin: V3,
    pub step: f64,
    pub n: [usize; 3],
}

impl Grid {
    pub fn new(s: &MeshSettings) -> Grid {
        let lo = v3(s.min.x.min(s.max.x), s.min.y.min(s.max.y), s.min.z.min(s.max.z));
        let hi = v3(s.min.x.max(s.max.x), s.min.y.max(s.max.y), s.min.z.max(s.max.z));
        let ext = hi - lo;
        let longest = ext.x.max(ext.y).max(ext.z).max(1e-300);
        let step = longest / s.resolution.clamp(4, 4096) as f64;
        let count = |e: f64| ((e / step).ceil() as usize).max(1) + 1;
        let n = [count(ext.x), count(ext.y), count(ext.z)];
        // Centered in the box.
        let used = v3((n[0] - 1) as f64, (n[1] - 1) as f64, (n[2] - 1) as f64) * step;
        Grid { origin: lo + (ext - used) * 0.5, step, n }
    }

    pub fn samples(&self) -> u64 {
        self.n.iter().map(|&v| v as u64).product()
    }
}

/// A rectangle of samples in a slice: first x, first y, width, height.
pub type Rect = [usize; 4];

/// Where the distances come from (CPU here; the GPU crate has its own).
pub trait Field {
    /// Distance estimates of the grid's slice `z` (`n[0] * n[1]` values, x fastest).
    fn slice(&mut self, grid: &Grid, z: usize, out: &mut [f32]) -> Result<(), String>;

    /// Distance estimates of the rectangles `rects` of slice `z` (they do not overlap), written
    /// at their places in `out` (`n[0] * n[1]` values, x fastest). Other values may be left as
    /// they are or be overwritten with their estimates. The default computes the whole slice.
    fn rects(&mut self, grid: &Grid, z: usize, rects: &[Rect], out: &mut [f32]) -> Result<(), String> {
        let _ = rects;
        self.slice(grid, z, out)
    }
}

/// Distances from the CPU evaluator (all cores).
pub struct CpuField<'a> {
    pub prog: &'a Program,
}

impl Field for CpuField<'_> {
    fn slice(&mut self, g: &Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
        let nx = g.n[0];
        out.par_chunks_mut(nx).enumerate().for_each_init(
            || self.prog.evaluator(),
            |ev, (y, row)| {
                for (x, v) in row.iter_mut().enumerate() {
                    let p = g.origin + v3(x as f64, y as f64, z as f64) * g.step;
                    *v = ev.de(p, g.step * 0.5) as f32;
                }
            },
        );
        Ok(())
    }

    fn rects(&mut self, g: &Grid, z: usize, rects: &[Rect], out: &mut [f32]) -> Result<(), String> {
        let nx = g.n[0];
        // One task per row of a rectangle: (first x, y, width).
        let rows: Vec<(usize, usize, usize)> = rects.iter().flat_map(|r| (r[1]..r[1] + r[3]).map(move |y| (r[0], y, r[2]))).collect();
        let values: Vec<Vec<f32>> = rows
            .par_iter()
            .map_init(
                || self.prog.evaluator(),
                |ev, &(x0, y, w)| {
                    (x0..x0 + w)
                        .map(|x| {
                            let p = g.origin + v3(x as f64, y as f64, z as f64) * g.step;
                            ev.de(p, g.step * 0.5) as f32
                        })
                        .collect()
                },
            )
            .collect();
        for ((x0, y, w), v) in rows.into_iter().zip(values) {
            out[y * nx + x0..y * nx + x0 + w].copy_from_slice(&v);
        }
        Ok(())
    }
}

/// Samples per block side of the sparse sampling (`SparseField`).
pub const BLOCK: usize = 16;

/// Blocks per axis of `g` for the sparse sampling.
fn block_counts(g: &Grid) -> [usize; 3] {
    g.n.map(|n| n.div_ceil(BLOCK))
}

/// First and last sample of block `b` along an axis of `n` samples.
fn block_span(b: usize, n: usize) -> (usize, usize) {
    (b * BLOCK, ((b + 1) * BLOCK).min(n) - 1)
}

/// How far the scene's distance estimates are trusted by the sparse sampling: a block is
/// skipped when this share of the estimate at its center exceeds its half diagonal. Scenes
/// whose rays need short steps (step multiplier below 1, step limiter) have estimates that run
/// large, so they are trusted less.
pub fn sparse_trust(scene: &Scene) -> f64 {
    let m = &scene.march;
    let t = 0.75 * m.step.clamp(0.1, 1.0);
    if m.step_limit > 0.0 { t * 0.5 } else { t }
}

/// Whether a block with the estimate `d` at its center, the half diagonal `r` (grown by one
/// sample) and the surface level `iso` lies in empty space; returns the value its samples get
/// (a lower bound of their distance, above `iso`).
fn empty_block(d: f64, trust: f64, r: f64, iso: f64, step: f64) -> Option<f32> {
    let d = d * trust;
    (d.is_finite() && d > r + iso + step).then_some((d - r) as f32)
}

/// Half diagonal (in world units) of the block with the samples `x0..=x1` etc., grown by one
/// sample on every side, and its center in grid coordinates.
fn block_sphere(g: &Grid, x: (usize, usize), y: (usize, usize), z: (usize, usize)) -> (V3, f64) {
    let c = v3((x.0 + x.1) as f64, (y.0 + y.1) as f64, (z.0 + z.1) as f64) * 0.5;
    let e = v3((x.1 - x.0) as f64, (y.1 - y.0) as f64, (z.1 - z.0) as f64) * 0.5 + v3(1.0, 1.0, 1.0);
    (c, e.length() * g.step)
}

/// Error of `SparseField::slice` when a computed sample next to a skipped block lies inside the
/// surface: the estimates run larger than the trust factor allows, so skipped blocks may hold
/// surface. The exports then compute every sample instead.
pub const SPARSE_FAILED: &str = "distance estimates too large for sparse sampling";

/// Sparse sampling over another field. The grid is split into blocks of `BLOCK` samples per
/// side; the CPU estimate at a block's center decides whether the block may hold surface. A
/// block farther from the surface than its half diagonal (grown by one sample, so the edges to
/// its neighbors stay outside too; with the trust factor of `sparse_trust` and a margin) is not
/// sampled: its samples get a lower bound of their distance, which lies above the surface
/// level, so surface nets and voxels come out as with every sample computed. The fractal's
/// inside has an estimate of 0, so blocks inside are always sampled.
///
/// Check: the computed samples next to a skipped block (in the slice and in the slices just
/// below and above it) must lie outside the surface; otherwise the estimates cannot be trusted
/// and `slice` fails with `SPARSE_FAILED`. Memory: three layers of block flags.
pub struct SparseField<'a> {
    inner: &'a mut dyn Field,
    prog: &'a Program,
    iso: f64,
    trust: f64,
    /// The block layer `cur` holds, and the layers below and above it; per block `None` to
    /// sample, else the fill value.
    layer: Option<usize>,
    prev: Vec<Option<f32>>,
    cur: Vec<Option<f32>>,
    next: Vec<Option<f32>>,
    /// Samples computed and samples of all slices asked for.
    pub sampled: u64,
    pub total: u64,
}

impl<'a> SparseField<'a> {
    /// Samples `inner` sparsely for the surface at distance `iso`.
    pub fn new(inner: &'a mut dyn Field, prog: &'a Program, iso: f64, trust: f64) -> Self {
        SparseField { inner, prog, iso, trust, layer: None, prev: Vec::new(), cur: Vec::new(), next: Vec::new(), sampled: 0, total: 0 }
    }

    /// Share of the samples asked for that were computed (1 before any).
    pub fn share(&self) -> f64 {
        if self.total == 0 { 1.0 } else { self.sampled as f64 / self.total as f64 }
    }

    /// Classifies the blocks of block layer `bz` (empty beyond the grid).
    fn classify(&self, g: &Grid, bz: usize) -> Vec<Option<f32>> {
        let nb = block_counts(g);
        if bz >= nb[2] {
            return Vec::new();
        }
        let [nx, ny, nz] = g.n;
        let zs = block_span(bz, nz);
        let (iso, trust) = (self.iso, self.trust);
        (0..nb[0] * nb[1])
            .into_par_iter()
            .map_init(
                || self.prog.evaluator(),
                |ev, i| {
                    let (c, r) = block_sphere(g, block_span(i % nb[0], nx), block_span(i / nb[0], ny), zs);
                    empty_block(ev.de(g.origin + c * g.step, g.step * 0.5), trust, r, iso, g.step)
                },
            )
            .collect()
    }

    /// Moves the masks to block layer `bz`.
    fn enter(&mut self, g: &Grid, bz: usize) {
        if self.layer.is_some_and(|l| l + 1 == bz) {
            self.prev = std::mem::take(&mut self.cur);
            self.cur = std::mem::take(&mut self.next);
        } else {
            self.prev = if bz > 0 { self.classify(g, bz - 1) } else { Vec::new() };
            self.cur = self.classify(g, bz);
        }
        self.next = self.classify(g, bz + 1);
        self.layer = Some(bz);
    }
}

impl Field for SparseField<'_> {
    fn slice(&mut self, g: &Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
        let bz = z / BLOCK;
        if self.layer != Some(bz) {
            self.enter(g, bz);
        }
        let nb = block_counts(g);
        let [nx, ny, nz] = g.n;
        let mask = &self.cur;
        // Runs of blocks to sample along x, one rectangle each; a run with the same x range
        // as one in the block row before extends that rectangle.
        let mut rects: Vec<Rect> = Vec::new();
        // Rectangles that end at the current block row (candidates to extend).
        let (mut open, mut next): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        for by in 0..nb[1] {
            let (y0, y1) = block_span(by, ny);
            let mut bx = 0;
            while bx < nb[0] {
                if mask[by * nb[0] + bx].is_some() {
                    bx += 1;
                    continue;
                }
                let first = bx;
                while bx < nb[0] && mask[by * nb[0] + bx].is_none() {
                    bx += 1;
                }
                let (x0, w) = (first * BLOCK, (bx * BLOCK).min(nx) - first * BLOCK);
                match open.iter().find(|&&k| rects[k][0] == x0 && rects[k][2] == w) {
                    Some(&k) => {
                        rects[k][3] += y1 + 1 - y0;
                        next.push(k);
                    }
                    None => {
                        next.push(rects.len());
                        rects.push([x0, y0, w, y1 + 1 - y0]);
                    }
                }
            }
            std::mem::swap(&mut open, &mut next);
            next.clear();
        }
        self.total += (nx * ny) as u64;
        self.sampled += rects.iter().map(|r| (r[2] * r[3]) as u64).sum::<u64>();
        if !rects.is_empty() {
            self.inner.rects(g, z, &rects, out)?;
        }
        // Computed samples that touch a skipped block must lie outside the surface.
        let iso = self.iso as f32;
        let inside = |out: &[f32], x: usize, y: usize| out[y * nx + x] <= iso;
        let (zs0, zs1) = block_span(bz, nz);
        for i in 0..nb[0] * nb[1] {
            let (bx, by) = (i % nb[0], i / nb[0]);
            let ((x0, x1), (y0, y1)) = (block_span(bx, nx), block_span(by, ny));
            if mask[i].is_none() {
                // Below or above a skipped block of the next layer.
                let skipped_next = |m: &Vec<Option<f32>>| m.get(i).is_some_and(|f| f.is_some());
                if ((z == zs0 && skipped_next(&self.prev)) || (z == zs1 && skipped_next(&self.next))) && (y0..=y1).any(|y| (x0..=x1).any(|x| inside(out, x, y))) {
                    return Err(SPARSE_FAILED.into());
                }
                continue;
            }
            // Beside a skipped block in this slice.
            let active = |bx: usize, by: usize| mask[by * nb[0] + bx].is_none();
            let bad = (bx > 0 && active(bx - 1, by) && (y0..=y1).any(|y| inside(out, x0 - 1, y)))
                || (bx + 1 < nb[0] && active(bx + 1, by) && (y0..=y1).any(|y| inside(out, x1 + 1, y)))
                || (by > 0 && active(bx, by - 1) && (x0..=x1).any(|x| inside(out, x, y0 - 1)))
                || (by + 1 < nb[1] && active(bx, by + 1) && (x0..=x1).any(|x| inside(out, x, y1 + 1)));
            if bad {
                return Err(SPARSE_FAILED.into());
            }
        }
        for (i, fill) in mask.iter().enumerate() {
            if let Some(f) = fill {
                let ((x0, x1), (y0, y1)) = (block_span(i % nb[0], nx), block_span(i / nb[0], ny));
                for y in y0..=y1 {
                    out[y * nx + x0..=y * nx + x1].fill(*f);
                }
            }
        }
        Ok(())
    }
}

/// A triangle mesh.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// sRGB, empty without colors.
    pub colors: Vec<[u8; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Texture coordinates of every triangle's corners (u right, v up); empty without a texture.
    pub uvs: Vec<[[f32; 2]; 3]>,
}

/// Builds the mesh of `field` on `grid`; the surface lies where the distance equals `iso`.
/// `progress` gets the share done (0..1) and returns false to cancel (error "cancelled").
pub fn surface_nets(field: &mut dyn Field, grid: &Grid, iso: f32, progress: &mut dyn FnMut(f32) -> bool) -> Result<Mesh, String> {
    let [nx, ny, nz] = grid.n;
    // Padded grid: one empty sample around the box, so every surface is closed.
    let (px, py) = (nx + 2, ny + 2);
    let (cx, cy) = (px - 1, py - 1);
    let mut raw = vec![0f32; nx * ny];
    let empty = vec![f32::INFINITY; px * py];
    let mut prev = empty.clone();
    let mut cur = empty.clone();
    let mut cells_prev = vec![u32::MAX; cx * cy];
    let mut cells_cur = vec![u32::MAX; cx * cy];
    let mut mesh = Mesh::default();
    let fill = |field: &mut dyn Field, raw: &mut [f32], out: &mut [f32], z: usize| -> Result<(), String> {
        // Padded slice z (1..=nz) holds grid slice z - 1.
        field.slice(grid, z - 1, raw)?;
        for y in 0..ny {
            for x in 0..nx {
                // Not a number (a formula failing) counts as empty space.
                let v = raw[y * nx + x];
                out[(y + 1) * px + x + 1] = if v.is_nan() { f32::INFINITY } else { v - iso };
            }
        }
        Ok(())
    };
    // Planes 0 and nz + 1 of the padded grid are empty; cell layer k (0..=nz) lies between
    // planes k (prev) and k + 1 (cur).
    fill(field, &mut raw, &mut cur, 1)?;
    for k in 0..=nz {
        if k > 0 {
            std::mem::swap(&mut prev, &mut cur);
            if k < nz {
                fill(field, &mut raw, &mut cur, k + 1)?;
            } else {
                cur.copy_from_slice(&empty);
            }
        }
        std::mem::swap(&mut cells_prev, &mut cells_cur);
        cells_cur.fill(u32::MAX);
        let at = |plane: &[f32], x: usize, y: usize| plane[y * px + x];
        // Vertices of the cells of layer k.
        for y in 0..cy {
            for x in 0..cx {
                let c = [
                    at(&prev, x, y),
                    at(&prev, x + 1, y),
                    at(&prev, x, y + 1),
                    at(&prev, x + 1, y + 1),
                    at(&cur, x, y),
                    at(&cur, x + 1, y),
                    at(&cur, x, y + 1),
                    at(&cur, x + 1, y + 1),
                ];
                let inside = c.iter().filter(|v| **v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                // Mean of the points where the edges cross the surface.
                const EDGES: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
                let corner = |i: usize| v3((i & 1) as f64, ((i >> 1) & 1) as f64, ((i >> 2) & 1) as f64);
                let (mut sum, mut n) = (V3::ZERO, 0.0);
                for (a, b) in EDGES {
                    let (va, vb) = (c[a], c[b]);
                    if (va < 0.0) != (vb < 0.0) {
                        // Against the empty padding the crossing lies on the box face.
                        let t = if va.is_finite() && vb.is_finite() { (va / (va - vb)) as f64 } else if va.is_finite() { 0.0 } else { 1.0 };
                        sum += corner(a) + (corner(b) - corner(a)) * t.clamp(0.0, 1.0);
                        n += 1.0;
                    }
                }
                let local = sum * (1.0 / n);
                // Padded sample (x, y, k) is grid sample (x - 1, y - 1, k - 1).
                let p = grid.origin + (v3(x as f64, y as f64, k as f64) + local - v3(1.0, 1.0, 1.0)) * grid.step;
                cells_cur[y * cx + x] = mesh.positions.len() as u32;
                mesh.positions.push([p.x as f32, p.y as f32, p.z as f32]);
            }
        }
        // Quads around the edges that cross the surface. Edges along z between planes k and
        // k + 1 touch cells of layer k only; edges along x and y in plane k touch layers k - 1
        // and k.
        let quad = |q: [u32; 4], flip: bool, mesh: &mut Mesh| {
            if q.contains(&u32::MAX) {
                return;
            }
            let q = if flip { [q[0], q[3], q[2], q[1]] } else { q };
            let p = |i: u32| {
                let a = mesh.positions[i as usize];
                v3(a[0] as f64, a[1] as f64, a[2] as f64)
            };
            // The shorter diagonal splits the quad.
            if (p(q[0]) - p(q[2])).length() <= (p(q[1]) - p(q[3])).length() {
                mesh.triangles.push([q[0], q[1], q[2]]);
                mesh.triangles.push([q[0], q[2], q[3]]);
            } else {
                mesh.triangles.push([q[0], q[1], q[3]]);
                mesh.triangles.push([q[1], q[2], q[3]]);
            }
        };
        // Edges from the padding into the box count too (the caps on the box faces).
        for y in 0..py - 1 {
            for x in 0..px - 1 {
                let a = at(&prev, x, y);
                let inner = x >= 1 && y >= 1;
                let b = at(&cur, x, y);
                if inner && (a < 0.0) != (b < 0.0) {
                    let cell = |cx_: usize, cy_: usize| cells_cur[cy_ * cx + cx_];
                    // Counter-clockwise seen from +z when the inside is below.
                    quad([cell(x - 1, y - 1), cell(x, y - 1), cell(x, y), cell(x - 1, y)], b < 0.0, &mut mesh);
                }
                if k == 0 {
                    continue;
                }
                let (lo, hi) = (&cells_prev, &cells_cur);
                let bx = at(&prev, x + 1, y);
                if y >= 1 && (a < 0.0) != (bx < 0.0) {
                    // Cells (x, y - 1..y, layers k - 1..k); counter-clockwise seen from +x.
                    quad([lo[(y - 1) * cx + x], lo[y * cx + x], hi[y * cx + x], hi[(y - 1) * cx + x]], bx < 0.0, &mut mesh);
                }
                let by = at(&prev, x, y + 1);
                if x >= 1 && (a < 0.0) != (by < 0.0) {
                    // Cells (x - 1..x, y, layers k - 1..k); counter-clockwise seen from +y.
                    quad([lo[y * cx + x - 1], hi[y * cx + x - 1], hi[y * cx + x], lo[y * cx + x]], by < 0.0, &mut mesh);
                }
            }
        }
        if !progress((k + 1) as f32 / (nz + 1) as f32) {
            return Err("cancelled".into());
        }
    }
    mesh.normals = vertex_normals(&mesh);
    Ok(mesh)
}

/// Removes the connected pieces with fewer than `min_share` (0..1) of the triangles; returns
/// how many pieces and triangles went.
pub fn remove_small_pieces(mesh: &mut Mesh, min_share: f64) -> (usize, usize) {
    if min_share <= 0.0 || mesh.triangles.is_empty() {
        return (0, 0);
    }
    // Union-find over the vertices.
    let mut parent: Vec<u32> = (0..mesh.positions.len() as u32).collect();
    fn root(p: &mut [u32], mut i: u32) -> u32 {
        while p[i as usize] != i {
            p[i as usize] = p[p[i as usize] as usize];
            i = p[i as usize];
        }
        i
    }
    for t in &mesh.triangles {
        let a = root(&mut parent, t[0]);
        for &v in &t[1..] {
            let b = root(&mut parent, v);
            if a != b {
                parent[b as usize] = a;
            }
        }
    }
    let mut count: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    let roots: Vec<u32> = mesh.triangles.iter().map(|t| root(&mut parent, t[0])).collect();
    for r in &roots {
        *count.entry(*r).or_insert(0) += 1;
    }
    let min = (mesh.triangles.len() as f64 * min_share).ceil() as usize;
    let removed_pieces = count.values().filter(|n| **n < min).count();
    if removed_pieces == 0 {
        return (0, 0);
    }
    let before = mesh.triangles.len();
    let keep: Vec<[u32; 3]> = mesh.triangles.iter().zip(&roots).filter(|(_, r)| count[r] >= min).map(|(t, _)| *t).collect();
    // Only the vertices still used, renumbered.
    let mut map = vec![u32::MAX; mesh.positions.len()];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut colors = Vec::new();
    let mut tris = Vec::with_capacity(keep.len());
    for t in keep {
        let mut nt = [0u32; 3];
        for (k, &v) in t.iter().enumerate() {
            if map[v as usize] == u32::MAX {
                map[v as usize] = positions.len() as u32;
                positions.push(mesh.positions[v as usize]);
                if let Some(n) = mesh.normals.get(v as usize) {
                    normals.push(*n);
                }
                if let Some(c) = mesh.colors.get(v as usize) {
                    colors.push(*c);
                }
            }
            nt[k] = map[v as usize];
        }
        tris.push(nt);
    }
    mesh.positions = positions;
    mesh.normals = normals;
    mesh.colors = colors;
    mesh.triangles = tris;
    (removed_pieces, before - mesh.triangles.len())
}

/// Area-weighted vertex normals.
pub fn vertex_normals(mesh: &Mesh) -> Vec<[f32; 3]> {
    let mut acc = vec![V3::ZERO; mesh.positions.len()];
    let p = |i: u32| {
        let a = mesh.positions[i as usize];
        v3(a[0] as f64, a[1] as f64, a[2] as f64)
    };
    for t in &mesh.triangles {
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        for &i in t {
            acc[i as usize] += n;
        }
    }
    acc.iter()
        .map(|n| {
            let l = n.length();
            if l > 0.0 { [(n.x / l) as f32, (n.y / l) as f32, (n.z / l) as f32] } else { [0.0, 0.0, 1.0] }
        })
        .collect()
}

/// A few Newton steps along the normal toward the distance `iso` (sharper edges than the mean
/// of the grid's crossings). Moves at most half a cell, so the mesh cannot fold.
pub fn refine(mesh: &mut Mesh, prog: &Program, grid: &Grid, iso: f64) {
    let h = grid.step;
    mesh.positions.par_iter_mut().zip(mesh.normals.par_iter()).for_each_init(
        || prog.evaluator(),
        |ev, (pos, n)| {
            let start = v3(pos[0] as f64, pos[1] as f64, pos[2] as f64);
            let n = v3(n[0] as f64, n[1] as f64, n[2] as f64);
            let mut p = start;
            for _ in 0..3 {
                let d = ev.de(p, h * 0.5) - iso;
                if !d.is_finite() {
                    break;
                }
                // Inside the estimate is 0: step outward by what is left.
                p = p - n * d.clamp(-0.5 * h, 0.5 * h);
            }
            let off = p - start;
            let p = if off.length() > 0.5 * h { start + off * (0.5 * h / off.length()) } else { p };
            *pos = [p.x as f32, p.y as f32, p.z as f32];
        },
    );
}

/// Vertex colors from the scene's coloring (sRGB).
pub fn vertex_colors(mesh: &Mesh, scene: &Scene, prog: &Program) -> Vec<[u8; 3]> {
    let sc = crate::render::shading_scene(scene);
    let shader = crate::render::cpu::Shader::new(&sc, prog, scene.width.max(1), scene.height.max(1));
    let display = scene.post.display_space;
    mesh.positions
        .par_iter()
        .zip(mesh.normals.par_iter())
        .map_init(
            || prog.evaluator(),
            |ev, (p, n)| {
                let c = shader.surface_base(ev, v3(p[0] as f64, p[1] as f64, p[2] as f64), v3(n[0] as f64, n[1] as f64, n[2] as f64));
                c.map(|v| {
                    let v = if display { v } else { crate::render::srgb_encode(v) };
                    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                })
            },
        )
        .collect()
}

fn vmin(a: V3, b: V3) -> V3 {
    v3(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z))
}

fn vmax(a: V3, b: V3) -> V3 {
    v3(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z))
}

/// Rough box around the scene's surfaces: a coarse grid over growing boxes until the surface
/// fits inside, padded by a cell. None when nothing is found within ±64.
pub fn fit_bounds(scene: &Scene) -> Option<(V3, V3)> {
    let prog = Program::for_scene(scene);
    const N: usize = 48;
    let mut r = 2.0;
    while r <= 64.0 {
        let step = 2.0 * r / N as f64;
        let grid = Grid { origin: v3(-r, -r, -r), step, n: [N + 1; 3] };
        let found: Vec<Option<(V3, V3)>> = (0..=N)
            .into_par_iter()
            .map_init(
                || prog.evaluator(),
                |ev, z| {
                    let mut b: Option<(V3, V3)> = None;
                    for y in 0..=N {
                        for x in 0..=N {
                            let p = grid.origin + v3(x as f64, y as f64, z as f64) * step;
                            // Within a cell's half diagonal: the surface may pass this cell.
                            if ev.de(p, step * 0.25) < step * 0.87 {
                                b = Some(b.map_or((p, p), |(lo, hi)| (vmin(lo, p), vmax(hi, p))));
                            }
                        }
                    }
                    b
                },
            )
            .collect();
        let b = found.into_iter().flatten().reduce(|a, b| (vmin(a.0, b.0), vmax(a.1, b.1)));
        if let Some((lo, hi)) = b {
            let touches = [lo.x, lo.y, lo.z].iter().any(|v| *v <= -r + step * 0.5) || [hi.x, hi.y, hi.z].iter().any(|v| *v >= r - step * 0.5);
            if !touches || r >= 64.0 {
                let pad = v3(step, step, step);
                return Some((lo - pad, hi + pad));
            }
        }
        r *= 2.0;
    }
    None
}

/// What a mesh export made.
#[derive(Clone, Copy, Debug)]
pub struct MeshResult {
    pub vertices: usize,
    pub triangles: usize,
    /// Loose pieces removed.
    pub pieces: usize,
    /// Share of the grid's samples that were computed (below 1 with sparse sampling).
    pub sampled: f64,
    /// Sparse sampling found the estimates too large, so every sample was computed.
    pub fallback: bool,
}

/// Exports the scene's surface to `path` (format from the settings). `progress` gets the share
/// done and returns false to cancel.
pub fn export(scene: &Scene, settings: &MeshSettings, field: Option<&mut dyn Field>, path: &std::path::Path, progress: &mut dyn FnMut(f32) -> bool) -> Result<MeshResult, String> {
    let driven = crate::animation::still_scene(scene);
    let scene = driven.as_ref().unwrap_or(scene);
    let prog = Program::for_scene(scene);
    let grid = Grid::new(settings);
    let iso = (settings.thickness.max(0.0) * grid.step) as f32;
    let mut cpu = CpuField { prog: &prog };
    let field: &mut dyn Field = match field {
        Some(f) => f,
        None => &mut cpu,
    };
    // The grid takes most of the time; refinement and colors the rest.
    let reduce = settings.reduce > 0.0 && settings.reduce < 100.0;
    let colored = settings.colors && settings.format != MeshFormat::Stl;
    let texture = if colored { settings.texture } else { 0 };
    let extra = (settings.refine as u32 + colored as u32) as f32 * 0.1 + if reduce { 0.3 } else { 0.0 } + if texture > 0 { 0.4 } else { 0.0 };
    let share = 1.0 / (1.0 + extra);
    let (mut mesh, sampled, fallback) = if settings.sparse {
        let mut sparse = SparseField::new(field, &prog, iso as f64, sparse_trust(scene));
        match surface_nets(&mut sparse, &grid, iso, &mut |f| progress(f * share)) {
            Ok(mesh) => (mesh, sparse.share(), false),
            // The estimates run too large: every sample after all.
            Err(e) if e == SPARSE_FAILED => (surface_nets(field, &grid, iso, &mut |f| progress(f * share))?, 1.0, true),
            Err(e) => return Err(e),
        }
    } else {
        (surface_nets(field, &grid, iso, &mut |f| progress(f * share))?, 1.0, false)
    };
    let (pieces, _) = remove_small_pieces(&mut mesh, settings.min_piece.max(0.0) / 100.0);
    if mesh.triangles.is_empty() {
        return Err("no surface in the box".into());
    }
    if settings.refine {
        refine(&mut mesh, &prog, &grid, iso as f64);
        mesh.normals = vertex_normals(&mesh);
        if !progress(share * 1.1) {
            return Err("cancelled".into());
        }
    }
    if reduce {
        let target = ((mesh.triangles.len() as f64 * settings.reduce / 100.0).round() as usize).max(4);
        crate::mesh_simplify::decimate(&mut mesh, target, &mut |f| progress(share * (1.1 + 0.3 * f)))?;
    }
    let mut texture_file = None;
    if texture > 0 {
        let at = share * (1.1 + if reduce { 0.3 } else { 0.0 });
        let baked = crate::mesh_texture::bake(&mesh, scene, &prog, &grid, iso as f64, texture, &mut |f| progress(at + share * 0.4 * f))?;
        let file = texture_path(path);
        image::save_buffer(&file, &baked.rgb, baked.size, baked.size, image::ExtendedColorType::Rgb8).map_err(|e| format!("{}: {e}", file.display()))?;
        mesh.uvs = baked.uvs;
        texture_file = file.file_name().map(|n| n.to_string_lossy().into_owned());
    } else if colored {
        mesh.colors = vertex_colors(&mesh, scene, &prog);
    }
    if settings.y_up {
        for v in mesh.positions.iter_mut().chain(mesh.normals.iter_mut()) {
            *v = [v[0], v[2], -v[1]];
        }
    }
    write(&mesh, settings.format, path, texture_file.as_deref()).map_err(|e| format!("{}: {e}", path.display()))?;
    progress(1.0);
    Ok(MeshResult { vertices: mesh.positions.len(), triangles: mesh.triangles.len(), pieces, sampled, fallback })
}

/// A rough forecast of an export from a coarse probe of the box (`estimate`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Estimate {
    /// Samples of the grid.
    pub samples: u64,
    /// Share of the samples that will be computed (1 without sparse sampling).
    pub sampled_share: f64,
    /// Grid cells the surface passes through: about the vertex count of a mesh and the shell
    /// voxels (fractal surfaces gain detail with the resolution, so this tends to be low).
    pub surface_cells: f64,
    /// Voxels inside the fractal (about).
    pub inside: f64,
    /// Seconds of all CPU cores for the distance samples, and for one estimate at every
    /// surface cell (colors and refinement take a few each).
    pub sample_seconds: f64,
    pub surface_seconds: f64,
}

impl Estimate {
    /// Working memory of a mesh export in bytes: the streamed slices and the mesh.
    pub fn mesh_memory(&self, g: &Grid, s: &MeshSettings) -> f64 {
        let slices = ((g.n[0] + 2) * (g.n[1] + 2)) as f64 * 16.0 + (g.n[0] * g.n[1]) as f64 * 4.0;
        // Position, normal, color, two triangles; quadrics and heap when reducing.
        let per_vertex = 27.0 + 24.0 + if s.reduce > 0.0 && s.reduce < 100.0 { 220.0 } else { 0.0 };
        slices + self.surface_cells * per_vertex
    }

    /// Seconds of a mesh export on the CPU (distances, refinement and colors).
    pub fn mesh_seconds(&self, s: &MeshSettings) -> f64 {
        let colored = s.colors && s.format != MeshFormat::Stl;
        let per_cell = if s.refine { 3.0 } else { 0.0 } + if colored && s.texture == 0 { 6.0 } else { 0.0 };
        // A texture: a projection and a color per texel.
        let texels = if colored && s.texture > 0 { s.texture as f64 * s.texture as f64 } else { 0.0 };
        self.sample_seconds + self.surface_seconds * per_cell + self.surface_seconds / self.surface_cells.max(1.0) * texels * 9.0
    }

    /// Voxels a voxel export writes (about): the shell, or everything inside.
    pub fn voxels(&self, hollow: bool) -> f64 {
        if hollow { self.surface_cells } else { self.surface_cells + self.inside }
    }

    /// Working memory of a voxel export in bytes: three layers of flags, the distances, colors
    /// and an image of one layer (MagicaVoxel voxels wait in spool files on the disk).
    pub fn voxel_memory(&self, g: &Grid) -> f64 {
        (g.n[0] * g.n[1]) as f64 * 20.0
    }

    /// Seconds of a voxel export on the CPU (distances, colors of the shell).
    pub fn voxel_seconds(&self, v: &crate::voxel_export::VoxelSettings) -> f64 {
        self.sample_seconds + if v.colors { self.surface_seconds * 5.0 } else { 0.0 }
    }
}

/// "40 s", "3.5 min", "2.1 h".
pub fn duration_text(seconds: f64) -> String {
    if seconds < 90.0 {
        format!("{:.0} s", seconds.max(1.0))
    } else if seconds < 5400.0 {
        format!("{:.1} min", seconds / 60.0)
    } else {
        format!("{:.1} h", seconds / 3600.0)
    }
}

/// One sample of `estimate`'s probe: inside the surface, near it (within half a probe cell's
/// diagonal), in a block sparse sampling computes, and the seconds its estimate took.
struct ProbeSample {
    inside: bool,
    near: bool,
    sampled: bool,
    seconds: f64,
}

/// Estimates an export of `scene` with `settings` from a coarse probe (about 40 samples along
/// the box's longest side; well under a second for most scenes).
pub fn estimate(scene: &Scene, settings: &MeshSettings) -> Estimate {
    let driven = crate::animation::still_scene(scene);
    let scene = driven.as_ref().unwrap_or(scene);
    let prog = Program::for_scene(scene);
    let grid = Grid::new(settings);
    let probe = Grid::new(&MeshSettings { resolution: 40, ..settings.clone() });
    let iso = settings.thickness.max(0.0) * grid.step;
    let trust = sparse_trust(scene);
    // A block of the sparse sampling, for the same test as `SparseField`.
    let side = (BLOCK - 1).min(grid.n.iter().copied().max().unwrap_or(1) - 1);
    let (_, block_r) = block_sphere(&grid, (0, side), (0, side), (0, side));
    let near_r = probe.step * 0.87;
    let [px, py, pz] = probe.n;
    let found: Vec<ProbeSample> = (0..px * py * pz)
        .into_par_iter()
        .map_init(
            || prog.evaluator(),
            |ev, i| {
                let p = probe.origin + v3((i % px) as f64, (i / px % py) as f64, (i / (px * py)) as f64) * probe.step;
                let t0 = std::time::Instant::now();
                let d = ev.de(p, grid.step * 0.5);
                let t = t0.elapsed().as_secs_f64();
                let inside = d.is_finite() && d <= iso;
                let near = !inside && !(d.is_finite() && d > near_r);
                let sampled = !settings.sparse || empty_block(d, trust, block_r, iso, grid.step).is_none();
                ProbeSample { inside, near, sampled, seconds: t }
            },
        )
        .collect();
    let n = found.len().max(1) as f64;
    let count = |f: &dyn Fn(&ProbeSample) -> bool| found.iter().filter(|e| f(e)).count() as f64;
    let mean_time = |f: &dyn Fn(&ProbeSample) -> bool| {
        let (sum, k) = found.iter().filter(|e| f(e)).fold((0.0, 0usize), |(s, k), e| (s + e.seconds, k + 1));
        if k == 0 { found.iter().map(|e| e.seconds).sum::<f64>() / n } else { sum / k as f64 }
    };
    let samples = grid.samples();
    let sampled_share = count(&|e| e.sampled) / n;
    // A probe cell (cells^3 grid cells) near the surface holds about cells^2 / 0.87 of surface
    // area; surface nets cross about 1.5 cells per unit of area.
    let cells = probe.step / grid.step;
    let surface_cells = count(&|e| e.near) * cells * cells / 0.87 * 1.5;
    let inside = count(&|e| e.inside) / n * samples as f64;
    let threads = rayon::current_num_threads().max(1) as f64;
    let blocks = block_counts(&grid).iter().map(|&b| b as f64).product::<f64>();
    let sample_seconds = (samples as f64 * sampled_share * mean_time(&|e| e.sampled) + if settings.sparse { blocks * mean_time(&|_| true) } else { 0.0 }) / threads;
    let surface_seconds = surface_cells * mean_time(&|e| e.near || e.inside) / threads;
    Estimate { samples, sampled_share, surface_cells, inside, sample_seconds, surface_seconds }
}

/// The texture image of a mesh file: `name_color.png` next to it.
pub fn texture_path(path: &std::path::Path) -> std::path::PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "mesh".into());
    path.with_file_name(format!("{stem}_color.png"))
}

/// Writes the mesh in `format`; a mesh with texture coordinates refers to the image `texture`
/// (a file name next to it; OBJ also gets a material file).
pub fn write(mesh: &Mesh, format: MeshFormat, path: &std::path::Path, texture: Option<&str>) -> std::io::Result<()> {
    let mut w = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
    match (format, texture.filter(|_| !mesh.uvs.is_empty())) {
        (MeshFormat::Ply, Some(t)) => write_ply_textured(mesh, t, &mut w)?,
        (MeshFormat::Ply, None) => write_ply(mesh, &mut w)?,
        (MeshFormat::Obj, t) => {
            let mtl = t.map(|t| -> std::io::Result<String> {
                let file = path.with_extension("mtl");
                std::fs::write(&file, format!("# RMandelbulb3D material\nnewmtl fractal\nKa 1 1 1\nKd 1 1 1\nKs 0 0 0\nillum 1\nmap_Kd {t}\n"))?;
                Ok(file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            });
            write_obj(mesh, mtl.transpose()?.as_deref(), &mut w)?
        }
        (MeshFormat::Stl, _) => write_stl(mesh, &mut w)?,
    }
    w.flush()
}

/// PLY with a texture: three vertices per triangle (texture coordinates `s`, `t` per vertex,
/// which most programs read) and the image named in a `TextureFile` comment (MeshLab).
fn write_ply_textured(m: &Mesh, texture: &str, w: &mut impl Write) -> std::io::Result<()> {
    write!(w, "ply\nformat binary_little_endian 1.0\ncomment RMandelbulb3D\ncomment TextureFile {texture}\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nproperty float s\nproperty float t\n", m.triangles.len() * 3)?;
    write!(w, "element face {}\nproperty list uchar int vertex_indices\nend_header\n", m.triangles.len())?;
    for (t, uv) in m.triangles.iter().zip(&m.uvs) {
        for (&i, c) in t.iter().zip(uv) {
            for v in m.positions[i as usize].iter().chain(&m.normals[i as usize]).chain(c) {
                w.write_all(&v.to_le_bytes())?;
            }
        }
    }
    for k in 0..m.triangles.len() as i32 {
        w.write_all(&[3])?;
        for i in [3 * k, 3 * k + 1, 3 * k + 2] {
            w.write_all(&i.to_le_bytes())?;
        }
    }
    Ok(())
}

fn write_ply(m: &Mesh, w: &mut impl Write) -> std::io::Result<()> {
    let colors = !m.colors.is_empty();
    write!(w, "ply\nformat binary_little_endian 1.0\ncomment RMandelbulb3D\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\n", m.positions.len())?;
    if colors {
        write!(w, "property uchar red\nproperty uchar green\nproperty uchar blue\n")?;
    }
    write!(w, "element face {}\nproperty list uchar int vertex_indices\nend_header\n", m.triangles.len())?;
    for (i, (p, n)) in m.positions.iter().zip(&m.normals).enumerate() {
        for v in p.iter().chain(n) {
            w.write_all(&v.to_le_bytes())?;
        }
        if colors {
            w.write_all(&m.colors[i])?;
        }
    }
    for t in &m.triangles {
        w.write_all(&[3])?;
        for i in t {
            w.write_all(&(*i as i32).to_le_bytes())?;
        }
    }
    Ok(())
}

/// OBJ; with `mtl` (the material file with the texture) also texture coordinates per corner.
fn write_obj(m: &Mesh, mtl: Option<&str>, w: &mut impl Write) -> std::io::Result<()> {
    writeln!(w, "# RMandelbulb3D mesh: {} vertices, {} triangles", m.positions.len(), m.triangles.len())?;
    if let Some(mtl) = mtl {
        writeln!(w, "mtllib {mtl}")?;
    }
    for (i, p) in m.positions.iter().enumerate() {
        match m.colors.get(i) {
            Some(c) => writeln!(w, "v {} {} {} {:.4} {:.4} {:.4}", p[0], p[1], p[2], c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0)?,
            None => writeln!(w, "v {} {} {}", p[0], p[1], p[2])?,
        }
    }
    for n in &m.normals {
        writeln!(w, "vn {:.5} {:.5} {:.5}", n[0], n[1], n[2])?;
    }
    if mtl.is_some() {
        for uv in &m.uvs {
            for c in uv {
                writeln!(w, "vt {:.6} {:.6}", c[0], c[1])?;
            }
        }
        writeln!(w, "usemtl fractal")?;
        for (k, t) in m.triangles.iter().enumerate() {
            let (a, b, c) = (t[0] + 1, t[1] + 1, t[2] + 1);
            let (ta, tb, tc) = (3 * k + 1, 3 * k + 2, 3 * k + 3);
            writeln!(w, "f {a}/{ta}/{a} {b}/{tb}/{b} {c}/{tc}/{c}")?;
        }
        return Ok(());
    }
    for t in &m.triangles {
        let (a, b, c) = (t[0] + 1, t[1] + 1, t[2] + 1);
        writeln!(w, "f {a}//{a} {b}//{b} {c}//{c}")?;
    }
    Ok(())
}

fn write_stl(m: &Mesh, w: &mut impl Write) -> std::io::Result<()> {
    let mut header = [0u8; 80];
    let text = b"RMandelbulb3D binary STL";
    header[..text.len()].copy_from_slice(text);
    w.write_all(&header)?;
    w.write_all(&(m.triangles.len() as u32).to_le_bytes())?;
    let p = |i: u32| {
        let a = m.positions[i as usize];
        v3(a[0] as f64, a[1] as f64, a[2] as f64)
    };
    for t in &m.triangles {
        let n = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
        let n = if n.length() > 0.0 { n.normalize() } else { V3::ZERO };
        for v in [n.x as f32, n.y as f32, n.z as f32] {
            w.write_all(&v.to_le_bytes())?;
        }
        for &i in t {
            for v in m.positions[i as usize] {
                w.write_all(&v.to_le_bytes())?;
            }
        }
        w.write_all(&[0, 0])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Every edge is shared by exactly two triangles in opposite directions (closed and
    /// consistently oriented).
    fn closed(m: &Mesh) -> bool {
        let mut edges = std::collections::HashMap::new();
        for t in &m.triangles {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        let bad: Vec<_> = edges.iter().filter(|&(&(a, b), &n)| !(n == 1 && edges.get(&(b, a)) == Some(&1))).collect();
        if !bad.is_empty() {
            let multi = bad.iter().filter(|(_, n)| **n > 1).count();
            let p = |i: u32| m.positions[i as usize];
            eprintln!("{} bad edges of {}, {multi} used more than once; e.g. {:?} {:?}", bad.len(), edges.len(), p(bad[0].0.0), p(bad[0].0.1));
        }
        bad.is_empty()
    }

    #[test]
    fn sphere_mesh_is_closed_round_and_faces_outward() {
        let s = MeshSettings { min: v3(-1.0, -1.0, -1.0), max: v3(1.0, 1.0, 1.0), resolution: 32, ..MeshSettings::default() };
        let g = Grid::new(&s);
        let m = surface_nets(&mut Sphere(0.7), &g, 0.0, &mut |_| true).unwrap();
        assert!(m.triangles.len() > 1000);
        assert!(closed(&m));
        for (p, n) in m.positions.iter().zip(&m.normals) {
            let p = v3(p[0] as f64, p[1] as f64, p[2] as f64);
            assert!((p.length() - 0.7).abs() < g.step * 0.6, "vertex off the sphere: {}", p.length());
            assert!(p.normalize().dot(v3(n[0] as f64, n[1] as f64, n[2] as f64)) > 0.8);
        }
    }

    #[test]
    fn small_loose_pieces_are_removed() {
        // A big sphere and a small one beside it.
        struct Two;
        impl Field for Two {
            fn slice(&mut self, g: &Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
                for (i, v) in out.iter_mut().enumerate() {
                    let p = g.origin + v3((i % g.n[0]) as f64, (i / g.n[0]) as f64, z as f64) * g.step;
                    let big = p.length() - 0.6;
                    let small = (p - v3(0.85, 0.0, 0.0)).length() - 0.1;
                    *v = big.min(small) as f32;
                }
                Ok(())
            }
        }
        let s = MeshSettings { min: v3(-1.0, -1.0, -1.0), max: v3(1.0, 1.0, 1.0), resolution: 48, ..MeshSettings::default() };
        let mut m = surface_nets(&mut Two, &Grid::new(&s), 0.0, &mut |_| true).unwrap();
        let before = m.triangles.len();
        let (pieces, tris) = remove_small_pieces(&mut m, 0.1);
        assert_eq!(pieces, 1);
        assert!(tris > 0 && m.triangles.len() == before - tris);
        assert!(closed(&m));
        assert!(m.positions.iter().all(|p| (p[0] as f64) < 0.7), "the small sphere is gone");
        assert_eq!(m.normals.len(), m.positions.len());
    }

    #[test]
    fn surfaces_cut_by_the_box_are_closed() {
        // The sphere is larger than the box: the box faces close it.
        let s = MeshSettings { min: v3(-0.5, -0.5, -0.5), max: v3(0.5, 0.5, 0.5), resolution: 16, ..MeshSettings::default() };
        let m = surface_nets(&mut Sphere(0.6), &Grid::new(&s), 0.0, &mut |_| true).unwrap();
        assert!(!m.triangles.is_empty() && closed(&m));
    }

    #[test]
    fn mandelbulb_exports_with_colors() {
        let scene = Scene::default();
        let dir = std::env::temp_dir().join(format!("rmb-mesh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for format in MeshFormat::ALL {
            let s = MeshSettings { resolution: 40, format, ..MeshSettings::default() };
            let path = dir.join(format!("bulb.{}", format.extension()));
            let r = export(&scene, &s, None, &path, &mut |_| true).unwrap();
            let (v, t) = (r.vertices, r.triangles);
            assert!(v > 1000 && t > 2000, "{v} vertices, {t} triangles");
            let len = std::fs::metadata(&path).unwrap().len();
            assert!(len > 50_000, "{format:?}: {len} bytes");
        }
        std::fs::remove_dir_all(&dir).ok();
        let (lo, hi) = fit_bounds(&scene).unwrap();
        assert!(lo.x < -0.9 && hi.x > 0.9 && hi.x < 1.6, "{lo:?} {hi:?}");
    }

    #[test]
    fn textured_exports_bake_the_colors_into_an_image() {
        let mut scene = Scene::default();
        // Two colors far apart, so the texture must show both.
        scene.material.gradient = vec![crate::scene::ColorStop::new(0.0, [1.0, 0.1, 0.1]), crate::scene::ColorStop::new(1.0, [0.1, 0.2, 1.0])];
        let dir = std::env::temp_dir().join(format!("rmb-mesh-tex-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for format in [MeshFormat::Obj, MeshFormat::Ply] {
            let s = MeshSettings { resolution: 40, format, texture: 1024, reduce: 50.0, ..MeshSettings::default() };
            let path = dir.join(format!("bulb.{}", format.extension()));
            let r = export(&scene, &s, None, &path, &mut |_| true).unwrap();
            let img = image::open(texture_path(&path)).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (1024, 1024));
            let reddish = img.pixels().filter(|p| p[0] as i32 > p[2] as i32 + 40).count();
            let bluish = img.pixels().filter(|p| p[2] as i32 > p[0] as i32 + 40).count();
            assert!(reddish > 1000 && bluish > 1000, "{reddish} red, {bluish} blue texels");
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).into_owned();
            if format == MeshFormat::Obj {
                let all = String::from_utf8(bytes).unwrap();
                assert!(all.contains("mtllib bulb.mtl") && all.contains("\nvt ") && all.contains("usemtl fractal"));
                assert_eq!(all.lines().filter(|l| l.starts_with("vt ")).count(), 3 * r.triangles);
                assert!(std::fs::read_to_string(dir.join("bulb.mtl")).unwrap().contains("map_Kd bulb_color.png"));
            } else {
                assert!(text.contains("comment TextureFile bulb_color.png") && text.contains(&format!("element vertex {}", 3 * r.triangles)));
            }
        }
        // Too many triangles for the texture: a clear error.
        let s = MeshSettings { resolution: 200, format: MeshFormat::Obj, texture: 1024, ..MeshSettings::default() };
        let e = export(&scene, &s, None, &dir.join("big.obj"), &mut |_| true).unwrap_err();
        assert!(e.contains("do not fit"), "{e}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Sparse sampling gives the same mesh as computing every sample, and skips most of a box
    /// much larger than the fractal.
    #[test]
    fn sparse_sampling_matches_dense() {
        let mut boxed = Scene::default();
        boxed.fractal.slots = vec![crate::scene::Slot::new("Amazing Box")];
        // The bulb in a box much larger than it; the Amazing Box fills most of its box (no
        // skipping to speak of, but nothing may change either).
        for (scene, size, most) in [(Scene::default(), 3.0, 0.6), (boxed, 14.0, 1.0)] {
            let prog = Program::for_scene(&scene);
            let s = MeshSettings { min: v3(-size, -size, -size), max: v3(size, size * 0.7, size), resolution: 128, ..MeshSettings::default() };
            let grid = Grid::new(&s);
            let iso = (s.thickness * grid.step) as f32;
            let dense = surface_nets(&mut CpuField { prog: &prog }, &grid, iso, &mut |_| true).unwrap();
            let mut cpu = CpuField { prog: &prog };
            let mut sparse = SparseField::new(&mut cpu, &prog, iso as f64, sparse_trust(&scene));
            let m = surface_nets(&mut sparse, &grid, iso, &mut |_| true).unwrap();
            let share = sparse.share();
            assert!(dense.triangles.len() > 1000);
            assert_eq!(m.positions, dense.positions);
            assert_eq!(m.triangles, dense.triangles);
            assert!(share <= most, "sampled {share} of the box {size}");
            // Skipped samples get a value above the surface level, and their own estimates lie
            // above it too.
            let n = grid.n[0] * grid.n[1];
            let (mut a, mut b) = (vec![0f32; n], vec![0f32; n]);
            let mut sparse = SparseField::new(&mut cpu, &prog, iso as f64, sparse_trust(&scene));
            for z in [0, grid.n[2] / 4, grid.n[2] / 2] {
                sparse.slice(&grid, z, &mut a).unwrap();
                CpuField { prog: &prog }.slice(&grid, z, &mut b).unwrap();
                for (x, y) in a.iter().zip(&b) {
                    assert!(x == y || (*x > iso && *y > iso), "{x} vs {y}");
                }
            }
        }
    }

    /// A surface the CPU estimate does not know (a field other than the scene's) reaches into
    /// skipped blocks: the export notices and computes every sample.
    #[test]
    fn sparse_sampling_falls_back_when_estimates_are_wrong() {
        struct Off;
        impl Field for Off {
            fn slice(&mut self, g: &Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
                for (i, v) in out.iter_mut().enumerate() {
                    let p = g.origin + v3((i % g.n[0]) as f64, (i / g.n[0]) as f64, z as f64) * g.step;
                    *v = ((p - v3(2.2, 0.0, 0.0)).length() - 0.4) as f32;
                }
                Ok(())
            }
        }
        let scene = Scene::default();
        let dir = std::env::temp_dir().join(format!("rmb-mesh-fallback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = MeshSettings { min: v3(-3.0, -3.0, -3.0), max: v3(3.0, 3.0, 3.0), resolution: 128, refine: false, colors: false, ..MeshSettings::default() };
        let sparse = export(&scene, &s, Some(&mut Off), &dir.join("a.ply"), &mut |_| true).unwrap();
        let dense = export(&scene, &MeshSettings { sparse: false, ..s.clone() }, Some(&mut Off), &dir.join("b.ply"), &mut |_| true).unwrap();
        assert!(sparse.fallback && !dense.fallback && sparse.sampled == 1.0);
        assert_eq!(sparse.triangles, dense.triangles);
        assert_eq!(std::fs::read(dir.join("a.ply")).unwrap(), std::fs::read(dir.join("b.ply")).unwrap());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rects_equal_the_slice() {
        let scene = Scene::default();
        let prog = Program::for_scene(&scene);
        let grid = Grid::new(&MeshSettings { resolution: 40, ..MeshSettings::default() });
        let n = grid.n[0] * grid.n[1];
        let (mut a, mut b) = (vec![-1f32; n], vec![0f32; n]);
        let rects = [[0, 0, 5, 3], [7, 2, 20, 9], [30, 30, grid.n[0] - 30, grid.n[1] - 30]];
        let mut f = CpuField { prog: &prog };
        f.rects(&grid, 17, &rects, &mut a).unwrap();
        f.slice(&grid, 17, &mut b).unwrap();
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            let (px, py) = (i % grid.n[0], i / grid.n[0]);
            let inside = rects.iter().any(|r| px >= r[0] && px < r[0] + r[2] && py >= r[1] && py < r[1] + r[3]);
            if inside {
                assert_eq!(x, y, "at {px}, {py}");
            } else {
                assert_eq!(*x, -1.0, "at {px}, {py}");
            }
        }
    }

    #[test]
    fn estimate_is_plausible() {
        let scene = Scene::default();
        let s = MeshSettings { min: v3(-2.0, -2.0, -2.0), max: v3(2.0, 2.0, 2.0), resolution: 512, ..MeshSettings::default() };
        let e = estimate(&scene, &s);
        assert_eq!(e.samples, Grid::new(&s).samples());
        assert!(e.sampled_share > 0.05 && e.sampled_share < 0.8, "{e:?}");
        assert!(e.surface_cells > 1e5 && e.inside > 1e6, "{e:?}");
        assert!(e.sample_seconds > 0.0 && e.mesh_memory(&Grid::new(&s), &s) > 1e6);
    }
}
