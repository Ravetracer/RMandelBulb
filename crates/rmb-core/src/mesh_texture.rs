// SPDX-License-Identifier: LGPL-2.1-or-later

//! Colors of an exported mesh baked into a texture image instead of vertex colors: finer
//! than the vertices (above all after reducing the mesh). Every triangle gets one half of a
//! square cell of the image (two triangles per cell, a gap along the diagonal and a margin at
//! the edges, so filtering never mixes neighbors), and every texel the scene's color at its
//! point of the triangle, moved onto the fractal's surface.

use rayon::prelude::*;

use crate::fractal::Program;
use crate::math::{V3, v3};
use crate::mesh_export::{Grid, Mesh};
use crate::scene::Scene;

/// Texture sizes offered (pixels per side).
pub const SIZES: [u32; 4] = [1024, 2048, 4096, 8192];

/// Smallest cell (texels per side): margin 1, diagonal gap 2.5, legs of at least 1.5.
const MIN_CELL: u32 = 6;

/// The most triangles a texture of `size` × `size` holds.
pub fn max_triangles(size: u32) -> usize {
    let g = (size / MIN_CELL) as usize;
    2 * g * g
}

/// Cells per side and texels per cell side for `triangles` in a texture of `size`.
fn layout(triangles: usize, size: u32) -> Result<(u32, u32), String> {
    let cells = triangles.div_ceil(2).max(1);
    let g = (cells as f64).sqrt().ceil() as u32;
    let cell = size / g.max(1);
    if cell < MIN_CELL {
        return Err(format!(
            "{triangles} triangles do not fit into a {size} × {size} texture (at most {}): keep fewer triangles or choose a larger texture",
            max_triangles(size)
        ));
    }
    Ok((g, cell))
}

/// Corners of triangle `k` in texels (x right, y down).
fn corners(k: usize, g: u32, cell: u32) -> [[f64; 2]; 3] {
    let c = (k / 2) as u32;
    let (ox, oy) = ((c % g * cell) as f64, (c / g * cell) as f64);
    let (s, m, d) = (cell as f64, 1.0, 2.5);
    if k.is_multiple_of(2) {
        [[ox + m, oy + m], [ox + s - m - d, oy + m], [ox + m, oy + s - m - d]]
    } else {
        [[ox + s - m, oy + s - m], [ox + m + d, oy + s - m], [ox + s - m, oy + m + d]]
    }
}

/// Barycentric weights of `p` in the 2D triangle `t`, clamped onto the triangle.
fn barycentric(t: &[[f64; 2]; 3], p: [f64; 2]) -> [f64; 3] {
    let (a, b, c) = (t[0], t[1], t[2]);
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    let w0 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / det;
    let w1 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / det;
    let w = [w0, w1, 1.0 - w0 - w1].map(|x| x.max(0.0));
    let sum = w[0] + w[1] + w[2];
    w.map(|x| x / sum.max(1e-12))
}

/// A baked texture: per triangle the texture coordinates of its corners (u right, v up), and
/// the image (sRGB, top row first).
pub struct Baked {
    pub uvs: Vec<[[f32; 2]; 3]>,
    pub size: u32,
    pub rgb: Vec<u8>,
}

/// Bakes the scene's colors of `mesh` into a texture of `size` × `size`. The texels' points
/// move onto the surface at distance `iso` like [`crate::mesh_export::refine`]. `progress`
/// gets 0..1 and returns false to cancel.
pub fn bake(mesh: &Mesh, scene: &Scene, prog: &Program, grid: &Grid, iso: f64, size: u32, progress: &mut dyn FnMut(f32) -> bool) -> Result<Baked, String> {
    let (g, cell) = layout(mesh.triangles.len(), size)?;
    let tex = size as f64;
    let uvs = (0..mesh.triangles.len()).map(|k| corners(k, g, cell).map(|p| [(p[0] / tex) as f32, (1.0 - p[1] / tex) as f32])).collect();
    let sc = crate::render::shading_scene(scene);
    let shader = crate::render::cpu::Shader::new(&sc, prog, scene.width.max(1), scene.height.max(1));
    let display = scene.post.display_space;
    let h = grid.step;
    let pos = |i: u32| {
        let p = mesh.positions[i as usize];
        v3(p[0] as f64, p[1] as f64, p[2] as f64)
    };
    let nrm = |i: u32| {
        let n = mesh.normals[i as usize];
        v3(n[0] as f64, n[1] as f64, n[2] as f64)
    };
    let mut rgb = vec![0u8; (size * size * 3) as usize];
    // Bands of rows, so progress can be reported and the job cancelled.
    let rows_per_band = 64usize;
    let band_bytes = rows_per_band * size as usize * 3;
    let bands = rgb.len().div_ceil(band_bytes);
    for (b, band) in rgb.chunks_mut(band_bytes).enumerate() {
        band.par_chunks_mut(size as usize * 3).enumerate().for_each_init(
            || prog.evaluator(),
            |ev, (row, out)| {
                let y = (b * rows_per_band + row) as u32;
                for x in 0..size {
                    let (cx, cy) = (x / cell, y / cell);
                    if cx >= g || cy >= g {
                        continue;
                    }
                    let (lx, ly) = (x % cell, y % cell);
                    let k = ((cy * g + cx) * 2) as usize + usize::from(lx + ly + 1 >= cell);
                    let Some(t) = mesh.triangles.get(k) else { continue };
                    let w = barycentric(&corners(k, g, cell), [x as f64 + 0.5, y as f64 + 0.5]);
                    let start = pos(t[0]) * w[0] + pos(t[1]) * w[1] + pos(t[2]) * w[2];
                    let n = nrm(t[0]) * w[0] + nrm(t[1]) * w[1] + nrm(t[2]) * w[2];
                    let n = if n.length() > 1e-12 { n.normalize() } else { (pos(t[1]) - pos(t[0])).cross(pos(t[2]) - pos(t[0])).normalize() };
                    let p = onto_surface(ev, start, n, iso, h);
                    let c = shader.surface_base(ev, p, n);
                    let c = c.map(|v| {
                        let v = if display { v } else { crate::render::srgb_encode(v) };
                        (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                    });
                    out[x as usize * 3..x as usize * 3 + 3].copy_from_slice(&c);
                }
            },
        );
        if !progress((b + 1) as f32 / bands as f32) {
            return Err("cancelled".into());
        }
    }
    Ok(Baked { uvs, size, rgb })
}

/// A few Newton steps along `n` toward the distance `iso`, at most half a cell `h` away.
fn onto_surface(ev: &mut crate::fractal::Evaluator, start: V3, n: V3, iso: f64, h: f64) -> V3 {
    let mut p = start;
    for _ in 0..3 {
        let d = ev.de(p, h * 0.5) - iso;
        if !d.is_finite() {
            break;
        }
        p = p - n * d.clamp(-0.5 * h, 0.5 * h);
    }
    let off = p - start;
    if off.length() > 0.5 * h { start + off * (0.5 * h / off.length()) } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_keep_their_triangles_apart() {
        assert!(layout(max_triangles(1024), 1024).is_ok());
        assert!(layout(max_triangles(1024) + 2 * 171, 1024).is_err());
        let (g, cell) = layout(10, 64).unwrap();
        assert_eq!((g, cell), (3, 21));
        // Every texel's own triangle: a bilinear sample anywhere in a triangle reads only
        // texels of that triangle.
        for k in 0..10 {
            let t = corners(k, g, cell);
            for w in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.5, 0.5], [1.0 / 3.0; 3]] {
                let p = [0, 1].map(|i| t[0][i] * w[0] + t[1][i] * w[1] + t[2][i] * w[2]);
                let (x0, y0) = ((p[0] - 0.5).floor() as u32, (p[1] - 0.5).floor() as u32);
                for (x, y) in [(x0, y0), (x0 + 1, y0), (x0, y0 + 1), (x0 + 1, y0 + 1)] {
                    let (cx, cy, lx, ly) = (x / cell, y / cell, x % cell, y % cell);
                    let own = ((cy * g + cx) * 2) as usize + usize::from(lx + ly + 1 >= cell);
                    assert_eq!(own, k, "triangle {k} at {p:?} reads texel ({x}, {y})");
                }
            }
        }
    }

    /// The texel at a triangle's center has about the mean color of its corners (the
    /// coordinates point at the right cells and corners).
    #[test]
    fn texels_match_the_vertex_colors() {
        use crate::mesh_export::{CpuField, MeshSettings, surface_nets, vertex_colors, vertex_normals};
        let scene = Scene::default();
        let prog = Program::for_scene(&scene);
        let grid = Grid::new(&MeshSettings { resolution: 40, ..Default::default() });
        let iso = 0.5 * grid.step;
        let mut mesh = surface_nets(&mut CpuField { prog: &prog }, &grid, iso as f32, &mut |_| true).unwrap();
        mesh.normals = vertex_normals(&mesh);
        let colors = vertex_colors(&mesh, &scene, &prog);
        let baked = bake(&mesh, &scene, &prog, &grid, iso, 2048, &mut |_| true).unwrap();
        let mut diffs: Vec<i32> = mesh
            .triangles
            .iter()
            .zip(&baked.uvs)
            .map(|(t, uv)| {
                let u = (uv[0][0] + uv[1][0] + uv[2][0]) / 3.0;
                let v = (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0;
                let (x, y) = ((u * 2048.0) as usize, ((1.0 - v) * 2048.0) as usize);
                let texel = &baked.rgb[(y * 2048 + x) * 3..(y * 2048 + x) * 3 + 3];
                (0..3).map(|k| (texel[k] as i32 - t.iter().map(|&i| colors[i as usize][k] as i32).sum::<i32>() / 3).abs()).max().unwrap()
            })
            .collect();
        diffs.sort();
        let median = diffs[diffs.len() / 2];
        eprintln!("median {median}, 90 % {}", diffs[diffs.len() * 9 / 10]);
        assert!(median <= 12, "median difference {median}");
    }

    #[test]
    fn barycentric_weights_clamp_onto_the_triangle() {
        let t = [[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]];
        assert_eq!(barycentric(&t, [0.0, 0.0]), [1.0, 0.0, 0.0]);
        let w = barycentric(&t, [4.0, 4.0]);
        assert!((w[1] - 0.5).abs() < 1e-9 && (w[2] - 0.5).abs() < 1e-9 && w[0] == 0.0);
    }
}
