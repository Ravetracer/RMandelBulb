// SPDX-License-Identifier: LGPL-2.1-or-later

//! CPU renderer in f64: the reference for the GPU kernel and the fallback without a GPU.

use rayon::prelude::*;

use super::{Frame, Rng, post_process, shading_scene};
use crate::fractal::{Evaluator, Orbit, Program};
use crate::math::{V3, v3};
use crate::scene::{AoMode, BackgroundMode, ColorMode, MapMode, Scene};

/// Shading inputs that do not change per pixel.
pub struct Shader<'a> {
    pub scene: &'a Scene,
    pub prog: &'a Program,
    pub frame: Frame,
    /// Materials: 0 the main one, k the one of `Scene::objects[k - 1]`.
    pub materials: Vec<Mat>,
    pub bg_image: Option<(std::sync::Arc<crate::maps::Map>, [[f64; 3]; 3])>,
    /// The sky (background mode Sky) and its clouds; `cloud_sun`: the clouds shade light 1
    /// (the sky's sun).
    pub sky: crate::sky::SkyFrame,
    pub clouds: Option<crate::clouds::CloudFrame>,
    pub cloud_sun: bool,
    /// Active lightning (bolts, flashes).
    pub storm: Option<crate::storm::StormFrame>,
    /// The sky as environment light (`sky_env`).
    pub env: Option<std::sync::Arc<crate::sky_env::SkyEnv>>,
    /// Rain, snow, hail, mist, wet surfaces (`weather`).
    pub weather: Option<crate::weather::WeatherFrame>,
    /// The light of the water spray (`render::spray_light`).
    pub spray_light: super::SprayLight,
    /// The 16 × 8 copy of the background image for ambient light.
    pub bg_ambient: Option<std::sync::Arc<crate::maps::Map>>,
    /// Color map with its rotation matrix and average color (display values).
    pub color_map: Option<ColorMapData>,
    /// Interior colors (empty: none).
    pub lut_int: Vec<[f32; 3]>,
    pub lut_int_spec: Vec<[f32; 3]>,
    /// Whether any color of any material emits.
    pub emissive: bool,
    /// The scene has water (it reflects even without the material's reflection).
    pub water: bool,
    /// The water medium (see-through water the camera and rays can enter).
    pub medium: Option<MediumFrame>,
}

impl MediumFrame {
    /// The water medium of `prog` (if any) for the frame's `lights`.
    pub fn new(prog: &Program, lights: &[super::FrameLight]) -> Option<MediumFrame> {
        let (obj, m) = prog.medium?;
        let inv = prog.objects[obj].inv;
        let len = match &prog.objects[obj].shape {
            crate::fractal::ObjectShape::Primitive(_, a) => a[1],
            _ => 1.0,
        };
        let vents = m.bubble_source == crate::compose::BubbleSource::Vents;
        let plumes = vents.then(|| {
            let ob = &prog.objects[obj];
            let mut pl = Plumes {
                spacing: m.vent_spacing.max(0.0),
                width: m.plume_width.max(1e-6),
                sources: [[0.0; 2]; crate::compose::MAX_BUBBLE_SOURCES],
                count: 0,
            };
            for p in prog
                .bubble_sources
                .iter()
                .take(crate::compose::MAX_BUBBLE_SOURCES)
            {
                let l = crate::compose::rotate(&inv, *p - ob.pos);
                pl.sources[pl.count] = [l.x, l.y];
                pl.count += 1;
            }
            pl
        });
        let mut mf = MediumFrame {
            obj,
            ext: m.extinction(),
            fade: m.depth_fade(),
            color: m.color.map(|c| c as f64),
            ior: m.ior.max(1.0),
            up: v3(inv[2][0], inv[2][1], inv[2][2]).normalize(),
            wet_lights: Vec::new(),
            caustics: m.caustics.max(0.0),
            caustic_step: m.caustic_step(len),
            rays: m.light_rays.max(0.0),
            scatter: m.scattering(),
            drops: [
                {
                    let sz = m.bubble_size.max(1e-6);
                    // In plumes the bubbles crowd together (the plume thins them out).
                    let share = if vents {
                        (3.0 * m.bubbles).clamp(0.0, 1.0)
                    } else {
                        0.35 * m.bubbles.clamp(0.0, 1.0)
                    };
                    DropKind {
                        cell: sz * 8.0,
                        share,
                        r_min: sz * 0.35,
                        r_max: sz,
                        rise: m.time * m.bubble_speed,
                    }
                },
                {
                    let sz = m.particle_size.max(1e-6);
                    DropKind {
                        cell: sz * 25.0,
                        share: 0.5 * m.particles.clamp(0.0, 1.0),
                        r_min: sz * 0.5,
                        r_max: sz,
                        rise: -m.time * sz * 4.0,
                    }
                },
            ],
            lens: m.lens.max(0.0),
            flat_lens: m.flat_lens,
            lens_drops: m.lens_drops.clamp(0.0, 1.0) * m.lens_wet.clamp(0.0, 1.0),
            drop_trails: m.drop_trails.clamp(0.0, 1.0),
            bubble_ior: 1.0 + (m.ior - 1.0).max(0.0) * m.bubble_rim.clamp(0.0, 1.0),
            drop_focus: m.drop_focus.clamp(0.0, 1.0),
            time: m.time,
            plumes,
        };
        mf.wet_lights = lights
            .iter()
            .map(|li| li.point.is_some_and(|lp| mf.depth(prog, lp) > 0.0))
            .collect();
        Some(mf)
    }

    /// Caustic brightness at world point `p` under the water for light toward `ldir`
    /// (`compose::water_caustic` in the water's coordinates; march.wgsl `caustic_at`).
    /// `shaft`: see `water_caustic` (wave lengths; 0 for surfaces).
    #[allow(clippy::too_many_arguments)]
    pub fn caustic(&self, prog: &Program, p: V3, ldir: V3, jx: f64, jy: f64, shaft: f64) -> f64 {
        let ob = &prog.objects[self.obj];
        let crate::fractal::ObjectShape::Primitive(_, a) = &ob.shape else {
            return 1.0;
        };
        let l = crate::compose::rotate(&ob.inv, ldir);
        let strength = if shaft > 0.0 {
            self.caustics * RAYS_CONTRAST
        } else {
            self.caustics
        };
        crate::compose::water_caustic(
            a,
            ob.local(p),
            l,
            self.ior,
            self.caustic_step,
            jx,
            jy,
            strength,
            shaft * a[1],
        )
    }

    /// Depth of world point `p` below the water surface in world units (negative above it):
    /// the open sea's height, without the shore waves (march.wgsl `water_depth`).
    pub fn depth(&self, prog: &Program, p: V3) -> f64 {
        let ob = &prog.objects[self.obj];
        let crate::fractal::ObjectShape::Primitive(_, a) = &ob.shape else {
            return 0.0;
        };
        let q = ob.local(p);
        (crate::compose::water_height(a, q.x, q.y, crate::compose::NO_SHORE) - q.z) * ob.size.z
    }
}

/// The water medium prepared for shading (march.wgsl `u.wmed*`).
#[derive(Clone, Debug)]
pub struct MediumFrame {
    /// Index into `Program::objects`.
    pub obj: usize,
    /// Fading of the view per unit (`WaterMedium::extinction`) and of the light from above
    /// per unit of depth (`WaterMedium::depth_fade`).
    pub ext: [f64; 3],
    pub fade: [f64; 3],
    /// Color of deep water near the surface.
    pub color: [f64; 3],
    pub ior: f64,
    /// Refraction index for the bubbles' rim (`WaterMedium::bubble_rim`).
    pub bubble_ior: f64,
    /// The water's up axis in the world.
    pub up: V3,
    /// Per frame light: whether the light sits under the water.
    pub wet_lights: Vec<bool>,
    /// Caustics: strength (0 = off) and the step between compared surface points (local
    /// units); light rays: strength (0 = off).
    pub caustics: f64,
    pub caustic_step: f64,
    pub rays: f64,
    /// Light scattered per unit (`WaterMedium::scattering`).
    pub scatter: f64,
    /// Floating drops: bubbles, particles.
    pub drops: [DropKind; 2],
    /// Size of the camera's front glass (`WaterMedium::lens`), whether it is flat, the lens
    /// drops and the clock.
    pub lens: f64,
    pub flat_lens: bool,
    pub lens_drops: f64,
    pub drop_trails: f64,
    pub drop_focus: f64,
    pub time: f64,
    /// Bubbles from vents (None: spread through the water).
    pub plumes: Option<Plumes>,
}

/// Bubble plumes (march.wgsl `u.wmed[8..14]`): random vents `spacing` apart (0 = none) and
/// the source objects, in the water's frame (x, y); plumes `width` wide.
#[derive(Clone, Copy, Debug)]
pub struct Plumes {
    pub spacing: f64,
    pub width: f64,
    pub sources: [[f64; 2]; crate::compose::MAX_BUBBLE_SOURCES],
    pub count: usize,
}

impl Plumes {
    /// How much of the bubbles a plume holds at (`x`, `y`, `z`) in the water's frame (0..1):
    /// the nearest plume axis, which winds slowly with the height.
    pub fn density(&self, x: f64, y: f64, z: f64) -> f64 {
        let w = self.width;
        let mut best = f64::INFINITY;
        let mut axis = |vx: f64, vy: f64, seed: f64| {
            let ph = seed * std::f64::consts::TAU;
            let ax = vx + w * 0.6 * (z / (w * 9.0) + ph).sin();
            let ay = vy + w * 0.6 * (z / (w * 7.0) + ph * 1.7).cos();
            best = best.min((x - ax).powi(2) + (y - ay).powi(2));
        };
        for (k, s) in self.sources.iter().take(self.count).enumerate() {
            axis(s[0], s[1], k as f64 * 0.37);
        }
        let sp = self.spacing;
        if sp > 0.0 {
            let (ci, cj) = ((x / sp).floor() as i32, (y / sp).floor() as i32);
            for k in 0..9 {
                let (i, j) = (ci + k % 3 - 1, cj + k / 3 - 1);
                if super::hash3(i, j, 81) < 0.6 {
                    let vx = (i as f64 + 0.15 + 0.7 * super::hash3(i, j, 82) as f64) * sp;
                    let vy = (j as f64 + 0.15 + 0.7 * super::hash3(i, j, 83) as f64) * sp;
                    axis(vx, vy, super::hash3(i, j, 84) as f64);
                }
            }
        }
        (-best / (w * w)).exp()
    }
}

/// A water drop on the camera's glass at the screen position (`u` = sx × aspect, `v` = sy)
/// at time `time` (march.wgsl `lens_drop`): drops sit in a grid of `LENS_DROP_CELL`, `share`
/// of the cells hold one, each column of cells slides down at its own speed; sizes from tiny
/// to large (few), each with its own width to height. As `share` falls (the glass dries) the
/// drops shrink and vanish one by one. Returns the position in the drop (x, y; length below 1).
pub fn lens_drop(u: f64, v: f64, time: f64, share: f64) -> Option<(f64, f64)> {
    if share <= 0.0 {
        return None;
    }
    let s = LENS_DROP_CELL;
    let ci = (u / s).floor() as i32;
    for di in -1..=1 {
        let i = ci + di;
        let vv = v + time * (0.02 + 0.08 * super::hash3(i, 0, 71) as f64);
        let cj = (vv / s).floor() as i32;
        for dj in -1..=1 {
            let j = cj + dj;
            let h = |n: i32| super::hash3(i, j, n) as f64;
            let life = (share - h(72)) * LENS_DROP_SHRINK;
            if life <= 0.0 {
                continue;
            }
            let r = s * (0.1 + 0.35 * h(73) * h(73)) * life.min(1.0).sqrt();
            let cx = (i as f64 + 0.5 + (h(74) - 0.5) * 0.5) * s;
            let cy = (j as f64 + 0.5 + (h(75) - 0.5) * 0.5) * s;
            let wide = 0.75 + 0.6 * h(76);
            let (dx, dy) = ((u - cx) / (r * wide), (vv - cy) / (r / wide));
            if dx * dx + dy * dy < 1.0 {
                return Some((dx, dy));
            }
        }
    }
    None
}

/// The wet trail a lens drop leaves above it as it runs down (march.wgsl `lens_trail`): a
/// streak narrower than the drop, wobbling a little and fading upward, as long as the way
/// the drop came (at most most of a cell), thinner while the drop dries. Returns the position
/// across the trail (-1..1) and how wet it is there (0..1), the wettest trail at (`u`, `v`).
pub fn lens_trail(u: f64, v: f64, time: f64, share: f64) -> Option<(f64, f64)> {
    if share <= 0.0 {
        return None;
    }
    let s = LENS_DROP_CELL;
    let ci = (u / s).floor() as i32;
    let mut best: Option<(f64, f64)> = None;
    for di in -1..=1 {
        let i = ci + di;
        let speed = 0.02 + 0.08 * super::hash3(i, 0, 71) as f64;
        let vv = v + time * speed;
        let cj = (vv / s).floor() as i32;
        for dj in -1..=1 {
            let j = cj + dj;
            let h = |n: i32| super::hash3(i, j, n) as f64;
            let life = (share - h(72)) * LENS_DROP_SHRINK;
            if life <= 0.0 {
                continue;
            }
            let r = s * (0.1 + 0.35 * h(73) * h(73)) * life.min(1.0).sqrt();
            let cx = (i as f64 + 0.5 + (h(74) - 0.5) * 0.5) * s;
            let cy = (j as f64 + 0.5 + (h(75) - 0.5) * 0.5) * s;
            let wide = 0.75 + 0.6 * h(76);
            let up = vv - cy;
            let len = (time * speed).min(s * (0.4 + 0.6 * h(77)));
            if up <= 0.0 || up >= len {
                continue;
            }
            let f = up / len;
            let w = r * wide * 0.6 * (1.0 - 0.5 * f);
            let x = cx + r * 0.2 * (up / r * 1.7 + h(78) * std::f64::consts::TAU).sin();
            let across = (u - x) / w;
            if across.abs() >= 1.0 {
                continue;
            }
            let wet = (1.0 - f) * (1.0 - across * across) * life.min(1.0);
            if best.is_none_or(|b| wet > b.1) {
                best = Some((across, wet));
            }
        }
    }
    best
}

/// Grid of the lens drops in screen units (march.wgsl `LENS_DROP_CELL`).
pub const LENS_DROP_CELL: f64 = 0.22;

/// A lens drop shrinks while the drop share is within 1 / this of its own threshold
/// (march.wgsl `LENS_DROP_SHRINK`).
pub const LENS_DROP_SHRINK: f64 = 8.0;

/// A lens drop at (`dx`, `dy`) in it with `focus` (march.wgsl `lens_drop_look`): the share of
/// samples that look through the drop (soft edge out of focus), the brightness factor
/// (brighter when blurred; in focus a dark rim, heavier at the bottom) and the highlight
/// (in focus, up left).
pub fn lens_drop_look(dx: f64, dy: f64, focus: f64) -> (f64, f64, f64) {
    let r = (dx * dx + dy * dy).sqrt();
    let soft = 0.08 + 0.52 * (1.0 - focus);
    let a = ((1.0 - r) / soft).clamp(0.0, 1.0);
    let x = ((r * r - 0.5) / 0.5).clamp(0.0, 1.0);
    let rim = x * x * (3.0 - 2.0 * x) * (0.6 + 0.4 * (-dy).clamp(0.0, 1.0));
    let (hx, hy) = (dx + 0.35, dy - 0.35);
    // Out of focus like bokeh: brighter inside, a slightly darker ring.
    let ring = ((r - 0.6) / 0.4).clamp(0.0, 1.0);
    let blurred = 0.5 * (1.0 - r * r) - 0.2 * ring * ring * (3.0 - 2.0 * ring);
    (
        a * a * (3.0 - 2.0 * a),
        1.0 + (1.0 - focus) * blurred - 0.6 * focus * rim,
        0.5 * focus * (-(hx * hx + hy * hy) / 0.03).exp(),
    )
}

/// The camera's front glass at the waterline (march.wgsl `waterline`): the point of the glass
/// a pixel looks through (screen position `sx`, `sy`, camera axes `right`, `up`, image
/// `aspect`) and the brightness factor of the line where the water clings to the glass, from
/// the point's depth `depth` (dark band below the line, a thin bright edge above it).
pub fn waterline_point(o: V3, right: V3, up: V3, sx: f64, sy: f64, aspect: f64, lens: f64) -> V3 {
    o + (right * (sx * aspect) + up * sy) * (lens * 0.5)
}

pub fn waterline_shade(depth: f64, lens: f64) -> f64 {
    if lens <= 0.0 {
        return 1.0;
    }
    let band = lens * 0.03;
    let x = depth / band;
    let e = (depth + 1.6 * band) / (0.5 * band);
    1.0 - 0.7 * (-x * x).exp() + 0.35 * (-e * e).exp()
}

/// One kind of things floating in the water (march.wgsl `u.wmed[5..8]`): grid cell size,
/// share of cells holding one, smallest and largest radius, how far the grid has moved up.
#[derive(Clone, Copy, Debug, Default)]
pub struct DropKind {
    pub cell: f64,
    pub share: f64,
    pub r_min: f64,
    pub r_max: f64,
    pub rise: f64,
}

/// Most grid cells a ray walks looking for bubbles and particles (march.wgsl `DROP_CELLS`).
pub const DROP_CELLS: u32 = 64;

/// The sphere in grid cell `cell` of drop kind `kind` (if any): center and radius (march.wgsl
/// `water_drop`).
fn drop_sphere(g: &DropKind, kind: i32, cell: [i32; 3]) -> Option<(V3, f64)> {
    let salt = 41 + 12 * kind;
    let h = |n: i32| {
        super::hash3(
            cell[0].wrapping_add(n.wrapping_mul(977)).wrapping_add(salt),
            cell[1],
            cell[2],
        ) as f64
    };
    if h(0) >= g.share {
        return None;
    }
    let c = g.cell;
    let r = g.r_min + (g.r_max - g.r_min) * h(1);
    let ph = g.rise / c * std::f64::consts::TAU + h(5) * std::f64::consts::TAU;
    let ctr = v3(
        (cell[0] as f64 + 0.5 + (h(2) - 0.5) * 0.4 + 0.06 * ph.sin()) * c,
        (cell[1] as f64 + 0.5 + (h(3) - 0.5) * 0.4 + 0.06 * ph.cos()) * c,
        (cell[2] as f64 + 0.5 + (h(4) - 0.5) * 0.4) * c,
    );
    Some((ctr, r))
}

/// Nearest bubble of a plume in grid cell `cell` along the ray from `p0` along `d` (march.wgsl
/// `plume_cell_hit`): the cell splits into 2 × 2 × 2 sub-cells, each holding a bubble by
/// the share × the plume's density there (dense streams; the axis stays put while the grid
/// rises by `g.rise`). Each bubble stays inside its sub-cell. Distance, center, radius.
fn plume_cell_hit(
    g: &DropKind,
    pl: &Plumes,
    cell: [i32; 3],
    p0: V3,
    d: V3,
    len: f64,
) -> Option<(f64, V3, f64)> {
    let c = g.cell;
    let s = c * 0.5;
    // Cells away from every plume hold nothing (one density check per cell).
    let mid = v3(
        (cell[0] as f64 + 0.5) * c,
        (cell[1] as f64 + 0.5) * c,
        (cell[2] as f64 + 0.5) * c + g.rise,
    );
    if pl.density(mid.x, mid.y, mid.z) * g.share < 0.02 {
        return None;
    }
    let mut best: Option<(f64, V3, f64)> = None;
    for k in 0..8 {
        let sub = [
            cell[0] * 2 + (k & 1),
            cell[1] * 2 + ((k >> 1) & 1),
            cell[2] * 2 + (k >> 2),
        ];
        let h = |n: i32| {
            super::hash3(
                sub[0].wrapping_add(n.wrapping_mul(977)).wrapping_add(89),
                sub[1],
                sub[2],
            ) as f64
        };
        let (x, y, z) = (
            (sub[0] as f64 + 0.5) * s,
            (sub[1] as f64 + 0.5) * s,
            (sub[2] as f64 + 0.5) * s,
        );
        if h(0) >= g.share * pl.density(x, y, z + g.rise) {
            continue;
        }
        let r = (g.r_min + (g.r_max - g.r_min) * h(1)).min(s * 0.25);
        let ph = g.rise / s * std::f64::consts::TAU + h(5) * std::f64::consts::TAU;
        // Placed anywhere the sub-cell leaves room (no lattice look).
        let room = s * 0.44 - r;
        let ctr = v3(
            x + (h(2) * 2.0 - 1.0) * room + 0.06 * s * ph.sin(),
            y + (h(3) * 2.0 - 1.0) * room + 0.06 * s * ph.cos(),
            z + (h(4) * 2.0 - 1.0) * (room + 0.06 * s),
        );
        let oc = p0 - ctr;
        let b = oc.dot(d);
        let q = oc - d * b;
        let disc = r * r - q.dot(q);
        if disc > 0.0 {
            let t = -b - disc.sqrt();
            if t > 0.0 && t < len && best.is_none_or(|bb| t < bb.0) {
                best = Some((t, ctr, r));
            }
        }
    }
    best
}

/// Nearest bubble (`kind` 0) or particle (1) of the grid `g` along the ray from `p0` (in the
/// grid's moving frame) along `d` within `len`: one sphere at most per cell, well inside it
/// (so the first one met is the nearest), placed, sized and wobbling by hashes of the cell.
/// Returns the distance and the sphere's center (moving frame) and radius (march.wgsl
/// `water_drop`).
fn water_drop(
    g: &DropKind,
    kind: i32,
    p0: V3,
    d: V3,
    len: f64,
    plumes: Option<&Plumes>,
) -> Option<(f64, V3, f64)> {
    if g.share <= 0.0 || g.cell <= 0.0 {
        return None;
    }
    let c = g.cell;
    let (pa, dir) = ([p0.x, p0.y, p0.z], [d.x, d.y, d.z]);
    let mut cell = [0i32; 3];
    let (mut tmax, mut tdelta, mut step) = ([f64::INFINITY; 3], [f64::INFINITY; 3], [0i32; 3]);
    for k in 0..3 {
        cell[k] = (pa[k] / c).floor() as i32;
        if dir[k] > 0.0 {
            step[k] = 1;
            tmax[k] = ((cell[k] + 1) as f64 * c - pa[k]) / dir[k];
            tdelta[k] = c / dir[k];
        } else if dir[k] < 0.0 {
            step[k] = -1;
            tmax[k] = (cell[k] as f64 * c - pa[k]) / dir[k];
            tdelta[k] = -c / dir[k];
        }
    }
    for _ in 0..DROP_CELLS {
        if let Some(pl) = plumes {
            if let Some(hit) = plume_cell_hit(g, pl, cell, p0, d, len) {
                return Some(hit);
            }
        } else if let Some((ctr, r)) = drop_sphere(g, kind, cell) {
            // Ray-sphere by the closest approach (precise in f32 for tiny spheres far away).
            let oc = p0 - ctr;
            let b = oc.dot(d);
            let q = oc - d * b;
            let disc = r * r - q.dot(q);
            if disc > 0.0 {
                let t = -b - disc.sqrt();
                if t > 0.0 && t < len {
                    return Some((t, ctr, r));
                }
            }
        }
        let ax = if tmax[0] < tmax[1] {
            if tmax[0] < tmax[2] { 0 } else { 2 }
        } else if tmax[1] < tmax[2] {
            1
        } else {
            2
        };
        if tmax[ax] > len {
            break;
        }
        cell[ax] += step[ax];
        tmax[ax] += tdelta[ax];
    }
    None
}

/// Distance of the light ray sample along a ray part `end` long in the water from the random
/// number `ut` (by the mean fading) and its weight (1 / probability density; march.wgsl
/// `water_ray_distance`).
fn water_ray_distance(m: &MediumFrame, end: f64, ut: f64) -> Option<(f64, f64)> {
    let k = (m.ext[0] + m.ext[1] + m.ext[2]) / 3.0;
    let norm = 1.0 - (-k * end).exp();
    if k <= 0.0 || norm <= 1e-9 {
        return None;
    }
    let s = -(1.0 - ut * norm).ln() / k;
    Some((s, norm / (k * (-k * s).exp())))
}

/// The light rays take the caustic pattern this deep (wave lengths) below the surface where
/// their light came in, so it stays the same along the light: shafts (march.wgsl
/// `RAYS_SHAFT`).
pub const RAYS_SHAFT: f64 = 0.5;

/// The shafts' contrast relative to the caustics (darker gaps between them; march.wgsl
/// `RAYS_CONTRAST`).
pub const RAYS_CONTRAST: f64 = 2.5;

/// Forward scattering of the light rays in the water (Henyey-Greenstein g; march.wgsl
/// `RAYS_FORWARD`).
pub const RAYS_FORWARD: f64 = 0.6;

/// Color of the foam on water crests (march.wgsl `WATER_FOAM`).
const WATER_FOAM: [f64; 3] = [0.85, 0.88, 0.9];
/// Highlight sharpness of water (march.wgsl `WATER_SHININESS`).
const WATER_SHININESS: f64 = 400.0;

/// Most threshold steps a ray takes to leave the water surface it passed through
/// (march.wgsl `LEAVE_STEPS`).
const LEAVE_STEPS: u32 = 8;

/// The binary refinement of a hit stops at steps below this part of the threshold.
pub const REFINE_TOLERANCE: f64 = 1.0 / 128.0;

/// Upper limit of the refinement steps while the hit point is still where the estimate is zero
/// (march.wgsl `REFINE_INSIDE_MAX`): a point that did not escape (too few iterations for the
/// zoom) has no gradient, so its normal, shadow and occlusion would come out black.
pub const REFINE_INSIDE_MAX: u32 = 32;
/// Most spray density samples per march step (march.wgsl the same).
const SPRAY_SAMPLES: u32 = 24;
/// The spray's albedo for the denoiser (white water).
const SPRAY_ALBEDO: f64 = 0.9;
/// Most drop grid cells per spray sample (march.wgsl the same).
const SPRAY_DROP_CELLS: u32 = 24;
/// How much of the light behind it a spray drop hides (the rest it lets through, bent).
const SPRAY_DROP_OPACITY: f64 = 0.2;

/// Tetrahedron directions of the distance gradient at a steam point (march.wgsl `STEAM_TETRA`).
const STEAM_TETRA: [[f64; 3]; 4] = [
    [1.0, -1.0, -1.0],
    [-1.0, -1.0, 1.0],
    [-1.0, 1.0, -1.0],
    [1.0, 1.0, 1.0],
];

/// Color value of the position modes at world point `p` (march.wgsl `position_value`).
pub fn position_value(m: &crate::scene::Material, mode: ColorMode, p: V3) -> f64 {
    let c = v3(m.color_center[0], m.color_center[1], m.color_center[2]);
    let d = p - c;
    if mode == ColorMode::Sphere {
        return d.length();
    }
    let dir = v3(
        m.color_direction[0],
        m.color_direction[1],
        m.color_direction[2],
    );
    let len = dir.length();
    if len > 0.0 {
        d.dot(dir * (1.0 / len))
    } else {
        d.z
    }
}

/// Whether the scene is path traced.
fn sc_path(sc: &Scene) -> bool {
    sc.lighting.render_mode == crate::scene::RenderMode::PathTraced
}

/// Path tracing: probability of following the reflection / glass at a surface (else a diffuse
/// bounce): the reflection amount times the highlight color's average, at least the glass
/// transparency share, at most 0.9 (march.wgsl `path_specular_share`).
pub fn path_specular_share(amount: f64, spec: [f64; 3], trans: f64, glass: f64) -> f64 {
    if amount <= 0.0 {
        return 0.0;
    }
    let s = amount * (spec[0] + spec[1] + spec[2]) / 3.0;
    let g = if glass > 0.0 { trans * glass } else { 0.0 };
    s.max(g).clamp(0.0, 0.9)
}

/// What the primary march of a ray collects besides the hit (march.wgsl `pick_*`, `haze_*`):
/// the glow and steam sample (`steam` on, random seed, total weight, the picked point, its
/// falloff size, ray distance and whether the light falls off along the way to the surface),
/// the fractal haze (`haze` on, the light it added and the share of light behind it that
/// gets through) and the water spray (`spray` on, sample jitter, the ambient light it added,
/// the light's part before its shadow, the weighted sum of ray distances and the weights of the
/// volume (the shadow is taken at their mean; drops share it), the share of the light behind it that gets through, the
/// previous march point: ray distance, shore distance in world units, gap to the spray zone in
/// local units).
#[derive(Clone, Copy, Default)]
pub struct SteamPick {
    pub steam: bool,
    pub seed: u32,
    pub w: f64,
    pub pos: V3,
    pub rs: f64,
    pub t: f64,
    pub fall: bool,
    pub haze: bool,
    pub haze_light: [f64; 3],
    pub haze_keep: f64,
    pub spray: bool,
    pub spray_jitter: f64,
    pub spray_light: [f64; 3],
    pub spray_sun: [f64; 3],
    pub spray_tw: f64,
    pub spray_w: f64,
    pub spray_keep: f64,
    pub spray_last: Option<(f64, f64, f64)>,
}

impl SteamPick {
    /// Offers the point `p` (ray distance `t`, falloff size `rs`) with weight `w`: reservoir
    /// sampling with the hashed random number of `step` and `salt`.
    #[allow(clippy::too_many_arguments)]
    fn offer(&mut self, step: u32, salt: i32, w: f64, p: V3, rs: f64, t: f64, fall: bool) {
        if w <= 0.0 {
            return;
        }
        self.w += w;
        if (super::hash3(step as i32, self.seed as i32, salt) as f64) * self.w < w {
            self.pos = p;
            self.rs = rs;
            self.t = t;
            self.fall = fall;
        }
    }
}

/// A material prepared for shading: its gradient tables and how a color value picks a color.
pub struct Mat {
    pub lut: Vec<[f32; 3]>,
    pub lut_spec: Vec<[f32; 3]>,
    pub lut_trans: Vec<f32>,
    pub lut_emis: Vec<f32>,
    /// Glow bands over the gradient.
    pub bands: Vec<crate::gradient::GlowBand>,
    pub mode: ColorMode,
    pub scale: f64,
    pub offset: f64,
    pub repeat: bool,
    pub saturation: f64,
    /// Primitives: `Pattern::index` and size.
    pub pattern: u32,
    pub pattern_size: f64,
    /// Texture layers that can be drawn.
    pub layers: Vec<crate::texture::Prepared>,
}

impl Mat {
    #[allow(clippy::too_many_arguments)]
    fn new(
        g: &[crate::scene::ColorStop],
        bands: &[crate::gradient::GlowBand],
        mode: ColorMode,
        scale: f64,
        offset: f64,
        repeat: bool,
        saturation: f64,
        pattern: u32,
        pattern_size: f64,
        layers: &[crate::texture::TextureLayer],
    ) -> Mat {
        Mat {
            lut: crate::gradient::lut(g),
            lut_spec: crate::gradient::lut_specular(g),
            lut_trans: crate::gradient::lut_transparency(g),
            lut_emis: crate::gradient::lut_emission(g),
            bands: crate::gradient::active_bands(bands),
            mode,
            scale,
            offset,
            repeat,
            saturation,
            pattern,
            pattern_size,
            layers: crate::texture::prepare(layers),
        }
    }

    /// The materials of a scene: the main one, then one per object.
    pub fn of_scene(scene: &Scene) -> Vec<Mat> {
        let m = &scene.material;
        let mut out = vec![Mat::new(
            &m.gradient,
            &m.bands,
            m.color_mode,
            m.color_scale,
            m.color_offset,
            m.repeat,
            m.saturation,
            0,
            1.0,
            &m.layers,
        )];
        for o in &scene.objects {
            let om = &o.material;
            out.push(Mat::new(
                &om.gradient,
                &om.bands,
                om.color_mode,
                om.color_scale,
                om.color_offset,
                om.repeat,
                1.0,
                om.pattern.index(),
                om.pattern_size,
                &om.layers,
            ));
        }
        out
    }
}

#[derive(Clone, Copy)]
pub struct Hit {
    pub t: f64,
    pub pos: V3,
    pub eps: f64,
    pub orbit: Orbit,
    pub steps: u32,
}

impl<'a> Shader<'a> {
    pub fn new(scene: &'a Scene, prog: &'a Program, width: u32, height: u32) -> Self {
        let materials = Mat::of_scene(scene);
        // Only materials that are used count for emission.
        let used = |k: usize| k == 0 || prog.objects.iter().any(|o| o.material == k);
        let glows = |m: &Mat| {
            m.lut_emis.iter().any(|e| *e > 0.0)
                || m.bands.iter().any(|b| b.emission > 0.0)
                || m.layers
                    .iter()
                    .any(|l| l.layer.target == crate::texture::Target::Emission)
        };
        let emissive = materials
            .iter()
            .enumerate()
            .any(|(k, m)| used(k) && glows(m));
        let sky = crate::sky::SkyFrame::new(&scene.sky);
        let clouds = crate::clouds::CloudFrame::for_scene(scene, &sky);
        Shader {
            scene,
            prog,
            frame: Frame::new(scene, width, height),
            materials,
            bg_image: super::background_image(scene),
            sky,
            cloud_sun: clouds.is_some() && scene.sky.clouds.shadows && scene.sky.sun_light,
            clouds,
            storm: crate::storm::StormFrame::for_scene(scene),
            env: crate::sky_env::for_scene(scene),
            weather: None,
            spray_light: super::SprayLight::default(),
            bg_ambient: super::background_maps(scene).map(|(_, s, _)| s),
            color_map: crate::maps::get_any(&scene.material.color_map.image).map(|m| {
                let avg = m.average();
                (
                    m,
                    crate::maps::rotation_matrix(scene.material.color_map.rotation),
                    avg,
                )
            }),
            lut_int: if scene.material.interior.is_empty() {
                Vec::new()
            } else {
                crate::gradient::lut(&scene.material.interior)
            },
            lut_int_spec: if scene.material.interior.is_empty() {
                Vec::new()
            } else {
                crate::gradient::lut_specular(&scene.material.interior)
            },
            emissive,
            water: prog.has_water(),
            medium: None,
        }
        .with_medium()
        .with_weather()
    }

    /// The water spray along the ray part from the previous march point to the one at `t`
    /// (shore distance `dry`, world units; march.wgsl `spray_part`): density samples a
    /// `compose::water_spray_spacing` apart (at most `SPRAY_SAMPLES`, jittered), the shore
    /// distance interpolated between the ends; parts whose ends are farther from the spray
    /// zone than the part is long are skipped. Each sample also walks the drop grid along its
    /// slice of the part (`compose::water_spray_drop`, at most `SPRAY_DROP_CELLS` cells).
    fn spray_part(&self, pk: &mut SteamPick, o: V3, d: V3, t: f64, dry: f64) {
        let Some(k) = self.prog.spray else { return };
        let ob = &self.prog.objects[k];
        let crate::fractal::ObjectShape::Primitive(_, a) = &ob.shape else {
            return;
        };
        let s1 = dry / ob.scale;
        let g1 = crate::compose::water_spray_gap(a, ob.local(o + d * t), s1);
        if let Some((t0, s0, g0)) = pk.spray_last
            && pk.spray_keep > 0.01
        {
            let len = (t - t0) / ob.scale;
            if g0 + g1 <= len && len > 0.0 {
                let n = (len / crate::compose::water_spray_spacing(a))
                    .ceil()
                    .clamp(1.0, SPRAY_SAMPLES as f64);
                let dl = len / n;
                let (white, lit) = super::spray_color(&self.spray_light, d);
                let glint = super::spray_glint(&self.spray_light, d);
                for i in 0..n as u32 {
                    let f = (i as f64 + pk.spray_jitter) / n;
                    let ts = t0 + (t - t0) * f;
                    let q = ob.local(o + d * ts);
                    let rho = crate::compose::water_spray_density(a, q, s0 + (s1 - s0) * f);
                    if rho <= 0.0 {
                        continue;
                    }
                    let al = 1.0 - (-rho * dl).exp();
                    let w = pk.spray_keep * al;
                    for k in 0..3 {
                        pk.spray_light[k] += w * white[k];
                        pk.spray_sun[k] += w * lit[k];
                    }
                    pk.spray_tw += w * ts;
                    pk.spray_w += w;
                    pk.spray_keep *= 1.0 - al;
                    // The drops in this sample's slice of the ray part: the drop grid's cells
                    // along it (in local coordinates: objects may be stretched or repeated), each
                    // drop a tiny transparent ball counted in the slice that holds its closest
                    // approach (at least 0.7 pixels wide with its light kept).
                    let (ta, tb) = (
                        t0 + (t - t0) * i as f64 / n,
                        t0 + (t - t0) * (i + 1) as f64 / n,
                    );
                    let qa = ob.local(o + d * ta);
                    let span = ob.local(o + d * tb) - qa;
                    let sl = span.length();
                    if sl <= 0.0 {
                        continue;
                    }
                    let dir = span * (1.0 / sl);
                    let (dc, rise) = crate::compose::water_drop_grid(a);
                    let g = [qa.x / dc, qa.y / dc, (qa.z - rise) / dc];
                    let dv = [dir.x, dir.y, dir.z];
                    let mut cell = g.map(|v| v.floor() as i32);
                    let step = dv.map(|v| if v > 0.0 { 1 } else { -1 });
                    let mut tn = [0, 1, 2].map(|k| {
                        if dv[k].abs() < 1e-12 {
                            f64::MAX
                        } else {
                            ((cell[k] as f64 + if dv[k] > 0.0 { 1.0 } else { 0.0 }) - g[k]) * dc
                                / dv[k]
                        }
                    });
                    let dt = dv.map(|v| dc / v.abs().max(1e-12));
                    let mut tc = 0.0;
                    for _ in 0..SPRAY_DROP_CELLS {
                        if tc > sl {
                            break;
                        }
                        if let Some((c, r)) =
                            crate::compose::water_spray_drop(a, cell, dc, rise, rho)
                        {
                            let v = c - qa;
                            let along = v.dot(dir);
                            if (0.0..sl).contains(&along) {
                                let dist = (v - dir * along).length() * ob.scale;
                                let r = r * ob.scale;
                                let w = r.max(
                                    self.frame.pixel_angle * (ta + (tb - ta) * along / sl) * 0.7,
                                );
                                let cover = (r / w) * (r / w) * (-(dist / w) * (dist / w)).exp();
                                if cover > 1e-4 {
                                    let wc = pk.spray_keep * cover;
                                    for k in 0..3 {
                                        pk.spray_light[k] +=
                                            wc * SPRAY_DROP_OPACITY * 0.6 * white[k];
                                        pk.spray_sun[k] +=
                                            wc * (SPRAY_DROP_OPACITY * 0.6 * lit[k] + glint[k]);
                                    }
                                    pk.spray_keep *= 1.0 - cover * SPRAY_DROP_OPACITY;
                                }
                            }
                        }
                        let k = if tn[0] < tn[1] {
                            if tn[0] < tn[2] { 0 } else { 2 }
                        } else if tn[1] < tn[2] {
                            1
                        } else {
                            2
                        };
                        tc = tn[k];
                        cell[k] += step[k];
                        tn[k] += dt[k];
                    }
                }
            }
        }
        pk.spray_last = Some((t, s1, g1));
    }

    /// How much of the spray's light (`render::SprayLight::index`) reaches the point at ray
    /// distance `t`: its shadow (and the clouds' for light 1), as the fog scattering's.
    fn spray_shadow(&self, ev: &mut Evaluator, o: V3, d: V3, t: f64) -> [f64; 3] {
        let Some(i) = self.spray_light.index else {
            return [1.0; 3];
        };
        let li = &self.frame.lights[i];
        let x = o + d * t;
        let (ldir, _, max_l) = li.sample(x, 0.5, 0.5, self.scene.march.max_distance);
        let sh = if li.shadows {
            self.soft_shadow(ev, x, ldir, self.eps_at(t), li.softness, max_l, t)
        } else {
            [1.0; 3]
        };
        if i == 0 {
            sh.map(|v| v * self.cloud_shadow(x, ldir))
        } else {
            sh
        }
    }

    /// Prepares the weather (lit by the frame's ambient light and sun).
    fn with_weather(mut self) -> Self {
        let light = crate::weather::light_level(self.scene, &self.frame.lights);
        self.weather = crate::weather::WeatherFrame::for_scene(self.scene, light);
        self.spray_light = super::spray_light(self.scene, &self.frame.lights);
        self
    }

    /// The weather on a surface at `p` (geometric normal `n`, shading normal `n_bump`):
    /// wet and snow-covered surfaces, rain rings bending the water's normal and splash glints
    /// on wet ground (march.wgsl `weather_surface`). Returns base color, specular color,
    /// highlight roughness factor, emission and shading normal.
    #[allow(clippy::too_many_arguments)]
    fn weather_surface(
        &self,
        p: V3,
        n: V3,
        n_bump: V3,
        base: [f64; 3],
        spec_col: [f64; 3],
        spec_rough: f64,
        emis: f64,
        water: bool,
    ) -> ([f64; 3], [f64; 3], f64, f64, V3) {
        use crate::weather as w;
        let Some(wf) = &self.weather else {
            return (base, spec_col, spec_rough, emis, n_bump);
        };
        if water {
            let (gx, gy, _) = w::ripples(wf, p);
            let nb = (n_bump - v3(gx, gy, 0.0) * w::RIPPLE_TILT).normalize();
            return (base, spec_col, spec_rough, emis, nb);
        }
        let wet = w::wet(wf, n);
        let glint = if wet > 0.3 {
            w::ripples(wf, p).2 * wet
        } else {
            0.0
        };
        let snow = w::snow(wf, p, n);
        let base = [0, 1, 2]
            .map(|k| base[k] * (1.0 - 0.45 * wet) * (1.0 - snow) + wf.snow_color[k] * snow);
        let spec_col = spec_col.map(|c| c * (1.0 + 1.5 * wet) * (1.0 - 0.8 * snow));
        let dull = 4.0 / self.scene.lighting.shininess.max(1.0);
        let spec_rough = spec_rough + (1.0 - spec_rough) * wet * 0.7;
        let spec_rough = spec_rough + (dull - spec_rough) * snow;
        (
            base,
            spec_col,
            spec_rough,
            emis * (1.0 - snow) + glint * 3.0,
            n_bump,
        )
    }

    /// Prepares the water medium of the program (if any).
    fn with_medium(mut self) -> Self {
        self.medium = MediumFrame::new(self.prog, &self.frame.lights);
        self
    }

    /// See [`MediumFrame::depth`] (0 without a medium).
    pub fn water_depth(&self, p: V3) -> f64 {
        self.medium.as_ref().map_or(0.0, |m| m.depth(self.prog, p))
    }

    /// Share of light `li` (toward `ldir`, `dist` away) reaching a point `depth` below the
    /// water surface: through the surface (Fresnel, flat surface) and the depth along the
    /// light, or straight through the water from a light below the surface (march.wgsl
    /// `water_light`).
    fn water_light(&self, m: &MediumFrame, i: usize, depth: f64, ldir: V3, dist: f64) -> [f64; 3] {
        if m.wet_lights.get(i).copied().unwrap_or(false) {
            return m.ext.map(|e| (-e * dist).exp());
        }
        let c = ldir.dot(m.up);
        if c <= 0.0 {
            return [0.0; 3];
        }
        let pass = 1.0 - crate::compose::fresnel_exact(c, 1.0 / m.ior);
        m.fade.map(|f| pass * (-f * depth / c).exp())
    }

    /// Light from above that lights the water itself at its surface (ambient sky and the
    /// lights, by their height over the water; march.wgsl `water_top`).
    fn water_top(&self, m: &MediumFrame, a: V3) -> [f64; 3] {
        let l = &self.scene.lighting;
        let mut top = l.sky_color.map(|c| c as f64 * l.ambient);
        if let Some(env) = &self.env {
            let e = crate::sky_env::irradiance(env, m.up);
            for (t, e) in top.iter_mut().zip(e) {
                *t += e * l.ambient;
            }
        }
        for li in &self.frame.lights {
            let (ldir, atten, _) = li.sample(a, 0.5, 0.5, self.scene.march.max_distance);
            let c = ldir.dot(m.up).max(0.0) * atten;
            for (t, lc) in top.iter_mut().zip(li.color) {
                *t += lc * c;
            }
        }
        top
    }

    /// Light rays (god rays) at the point `x`, `s` along a ray part in the water (direction
    /// `d`), for light `i` toward `ldir`: the light reaching it through the surface (depth,
    /// caustics), scattered forward toward the camera and faded on the way back; the shadow,
    /// the light's color and falloff come on top (march.wgsl `water_ray_tint`).
    #[allow(clippy::too_many_arguments)]
    fn water_ray_tint(
        &self,
        m: &MediumFrame,
        i: usize,
        x: V3,
        s: f64,
        ldir: V3,
        max_l: f64,
        d: V3,
    ) -> [f64; 3] {
        let depth = self.water_depth(x);
        if depth <= 0.0 {
            return [0.0; 3];
        }
        let pass = self.water_light(m, i, depth, ldir, max_l);
        if pass[0].max(pass[1]).max(pass[2]) <= 0.0 {
            return [0.0; 3];
        }
        let caustic = if m.wet_lights.get(i).copied().unwrap_or(false) {
            1.0
        } else {
            m.caustic(self.prog, x, ldir, 0.0, 0.0, RAYS_SHAFT)
        };
        let g = RAYS_FORWARD;
        let phase = (1.0 - g * g) / (1.0 + g * g - 2.0 * g * ldir.dot(d)).max(1e-12).powf(1.5);
        let w = phase * m.rays * m.scatter * caustic;
        [0, 1, 2].map(|c| w * pass[c] * (-m.ext[c] * s).exp())
    }

    /// Bubbles and particles in front of what a ray part in the water (from `a` along `d`,
    /// `len` long) sees: the farther one first, each covering the color `c` by its share
    /// (bubbles: their Fresnel reflection, a mirror at the rim; particles: 0.7), faded by
    /// the water in front of it (march.wgsl `water_drops`).
    fn water_drops(&self, m: &MediumFrame, a: V3, d: V3, len: f64, c: &mut [f64; 3]) {
        // The grids sit in the water's own frame (turned and moved, not scaled), so they move
        // with it (and with the GPU's camera-relative deep zoom).
        let ob = &self.prog.objects[m.obj];
        let rot = |v: V3| crate::compose::rotate(&ob.inv, v);
        let back = |v: V3| {
            v3(
                ob.inv[0][0] * v.x + ob.inv[1][0] * v.y + ob.inv[2][0] * v.z,
                ob.inv[0][1] * v.x + ob.inv[1][1] * v.y + ob.inv[2][1] * v.z,
                ob.inv[0][2] * v.x + ob.inv[1][2] * v.y + ob.inv[2][2] * v.z,
            )
        };
        let (la, ld) = (rot(a - ob.pos), rot(d));
        let mut hits = [None, None];
        for (k, hk) in hits.iter_mut().enumerate() {
            let g = &m.drops[k];
            let p0 = la - v3(0.0, 0.0, g.rise);
            let plumes = if k == 0 { m.plumes.as_ref() } else { None };
            if let Some((t, ctr, r)) = water_drop(g, k as i32, p0, ld, len, plumes) {
                let x = a + d * t;
                if self.water_depth(x) > 0.0 {
                    *hk = Some((t, back((p0 + ld * t - ctr) * (1.0 / r))));
                }
            }
        }
        let order = match (hits[0], hits[1]) {
            (Some(b), Some(p)) if p.0 > b.0 => [1, 0],
            _ => [0, 1],
        };
        for k in order {
            let Some((t, n)) = hits[k] else { continue };
            let x = a + d * t;
            let depth = self.water_depth(x).max(0.0);
            let top = self.water_top(m, x);
            let amb: [f64; 3] = std::array::from_fn(|i| top[i] * (-m.fade[i] * depth).exp());
            let (col, alpha) = if k == 0 {
                // An air bubble: water to air, total reflection at the rim; it mirrors the
                // light from above and shows the sun as a glint.
                let r = d - n * (2.0 * d.dot(n));
                let refl = crate::compose::fresnel_exact(-d.dot(n), m.bubble_ior);
                let sky = 0.3 + 0.7 * r.dot(m.up).max(0.0);
                let mut col: [f64; 3] = std::array::from_fn(|i| amb[i] * sky);
                for (i, li) in self.frame.lights.iter().enumerate() {
                    let (ldir, atten, max_l) =
                        li.sample(x, 0.5, 0.5, self.scene.march.max_distance);
                    let glint = r.dot(ldir).max(0.0).powi(64) * 4.0 * atten;
                    if glint > 0.0 {
                        let pass = self.water_light(m, i, depth, ldir, max_l);
                        for j in 0..3 {
                            col[j] += li.color[j] * glint * pass[j];
                        }
                    }
                }
                (col, refl)
            } else {
                let lit = 0.6 * (0.6 + 0.4 * n.dot(m.up).max(0.0));
                (amb.map(|v| v * lit), 0.7)
            };
            for i in 0..3 {
                let keep = alpha * (-m.ext[i] * t).exp();
                c[i] = c[i] * (1.0 - keep) + keep * col[i];
            }
        }
    }

    /// The water along a ray part from `a` along `d`, `len` long: the share of the light behind
    /// it that gets through and the light the water adds (its color, lit from above and
    /// darker with depth; the depth changes linearly along the ray and ends at the surface;
    /// march.wgsl `medium_path`).
    fn medium_path(&self, m: &MediumFrame, a: V3, d: V3, len: f64) -> ([f64; 3], [f64; 3]) {
        let d0 = self.water_depth(a).max(0.0);
        let g = -d.dot(m.up);
        let top = self.water_top(m, a);
        let reach = if g < 0.0 { len.min(d0 / -g) } else { len };
        let mut keep = [0.0; 3];
        let mut add = [0.0; 3];
        for k in 0..3 {
            let (e, f) = (m.ext[k], m.fade[k]);
            keep[k] = (-e * len).exp();
            // ∫ e exp(-e t) exp(-f (d0 + g t)) dt over 0..reach (both exponents stay >= 0).
            let rate = e + f * g;
            let x = rate * reach;
            let int = if x.abs() < 1e-6 {
                reach * (-f * d0).exp()
            } else {
                ((-f * d0).exp() - (-(f * d0 + x)).exp()) / rate
            };
            add[k] = e * m.color[k] * top[k] * int;
        }
        (keep, add)
    }

    /// Water at the hit `orbit` / `pos`: its color from `base` (brighter on the crests where
    /// light shines through, foam on the highest), its Fresnel reflection for a ray arriving
    /// at the cosine `cos_i` and the share passing into (or out of) the water medium
    /// (`below`: the ray comes from inside; None: not water).
    fn water_at(
        &self,
        orbit: &Orbit,
        pos: V3,
        cos_i: f64,
        base: [f64; 3],
        below: bool,
    ) -> Option<([f64; 3], f64, f64, bool)> {
        let k = (orbit.object as usize).checked_sub(1)?;
        let ob = self.prog.objects.get(k)?;
        let crate::fractal::ObjectShape::Primitive(crate::fractal::WATER_KIND, a) = &ob.shape
        else {
            return None;
        };
        let (h, foam) = crate::compose::water_look(a, ob.local(pos), orbit.shore);
        if let Some(m) = self.medium.as_ref().filter(|m| m.obj == k) {
            // See-through: only the foam has a color of its own; the body is the medium.
            let r = if below {
                crate::compose::fresnel_exact(cos_i, m.ior)
            } else {
                crate::compose::water_fresnel(cos_i, a[7])
            };
            return Some((WATER_FOAM, r * (1.0 - foam), (1.0 - r) * (1.0 - foam), true));
        }
        let lift = 0.55 + 0.9 * h;
        let color = [0, 1, 2].map(|k| base[k] * lift + (WATER_FOAM[k] - base[k] * lift) * foam);
        Some((
            color,
            crate::compose::water_fresnel(cos_i, a[7]) * (1.0 - foam),
            0.0,
            false,
        ))
    }

    /// The water medium's surface seen from far away (march.wgsl `water_far`): where the pixel
    /// footprint on the water (the threshold stretched by the grazing angle) reaches a tenth of
    /// the wavelength and more, the waves are smaller than a pixel and the estimated normal only
    /// noise; the surface turns into the mean plane, a flat mirror. Returns the normal (turned
    /// toward the plane's, on the side the ray comes from: `below` in the water) and the offsets
    /// that move the shading point beyond the crests and the start of refracted rays beyond the
    /// troughs, so grazing reflections do not run into the next waves (without those, rays
    /// toward the horizon end in the dark deep water or between the waves: black patches).
    fn water_far(
        &self,
        orbit: &Orbit,
        pos: V3,
        n: V3,
        d: V3,
        eps: f64,
        below: bool,
    ) -> (V3, V3, V3) {
        let none = (n, V3::ZERO, V3::ZERO);
        let Some(m) = self
            .medium
            .as_ref()
            .filter(|m| orbit.object as usize == m.obj + 1)
        else {
            return none;
        };
        let ob = &self.prog.objects[m.obj];
        let crate::fractal::ObjectShape::Primitive(_, a) = &ob.shape else {
            return none;
        };
        let len = a[1].max(1e-6) * ob.size.x;
        let foot = eps / d.dot(m.up).abs().max(1e-3);
        let x = ((foot / len - 0.1) / 0.9).clamp(0.0, 1.0);
        let w = x * x * (3.0 - 2.0 * x);
        if w <= 0.0 {
            return none;
        }
        let (side, sign) = if below { (-m.up, -1.0) } else { (m.up, 1.0) };
        let amp = a[0].abs() * ob.size.z;
        let z = ob.local(pos).z * ob.size.z * sign;
        (
            (n + (side - n) * w).normalize(),
            side * ((amp - z).max(0.0) * w),
            side * (-(amp + z).max(0.0) * w),
        )
    }

    /// Surface threshold at ray distance `t`.
    pub fn eps_at(&self, t: f64) -> f64 {
        (self.scene.march.detail * self.frame.pixel_angle * t).max(1.0e-7)
    }

    /// Marches a ray. Returns the hit (if any), the number of steps taken and the number of
    /// glowing steps (see `Fog::glow_iteration`).
    pub fn march(
        &self,
        ev: &mut Evaluator,
        o: V3,
        d: V3,
        t0: f64,
        max_t: f64,
        max_steps: u32,
    ) -> (Option<Hit>, u32, f64) {
        self.march_ex(ev, o, d, t0, max_t, max_steps, true, None, false, 0)
    }

    /// [`Shader::march`] without the binary refinement of the hit: for the ambient occlusion,
    /// emission and scatter rays, which need neither the exact distance nor the exact point.
    pub fn march_rough(
        &self,
        ev: &mut Evaluator,
        o: V3,
        d: V3,
        t0: f64,
        max_t: f64,
        max_steps: u32,
    ) -> Option<Hit> {
        self.march_ex(ev, o, d, t0, max_t, max_steps, false, None, false, 0)
            .0
    }

    /// [`Shader::march`] that with `pick` also offers the points near emissive parts for the
    /// glow and the steam (see [`SteamPick`]).
    #[allow(clippy::too_many_arguments)]
    fn march_ex(
        &self,
        ev: &mut Evaluator,
        o: V3,
        d: V3,
        t0: f64,
        max_t: f64,
        max_steps: u32,
        refine: bool,
        mut pick: Option<&mut SteamPick>,
        camera: bool,
        leave: u32,
    ) -> (Option<Hit>, u32, f64) {
        let m = &self.scene.march;
        let sm = &self.scene.material;
        let glow_it = self.scene.fog.glow_iteration;
        let mut t = t0;
        let mut last_step = 0.0;
        // Glowing steps (steps cut by the limiter count by the part they cover, like MB3D).
        let mut glow = 0.0;
        // Ray step limiter (Mandelbulb3D's RayMarch): the estimate before the last step and
        // the step factor.
        // Mandelbulb3D's marching (`cap`, `sub`): camera rays (CalcPart) take `sub` thresholds
        // off every step and step at least 0.11 pixels; other rays (Calc.RayMarch) do neither.
        let (cap, mstep) = (self.frame.step_cap, self.frame.march_step);
        let mb = cap > 0.0 || self.frame.step_sub > 0.0;
        let (sub, floor) = if camera {
            (self.frame.step_sub, 0.11 * self.frame.pixel_angle)
        } else {
            (0.0, 0.0)
        };
        // The cap grows with the distance from the camera (rays that start at a surface too).
        let base = if cap > 0.0 {
            (o - self.scene.camera.position).length()
        } else {
            0.0
        };
        let mut last_de = 0.0;
        // Leaving the surface the ray just passed through (`leave` steps at most): the
        // threshold steps until the estimate first reaches the threshold are no hit.
        let mut leaving = leave > 0;
        for step in 0..max_steps {
            let p = o + d * t;
            let eps = self.eps_at(t);
            let orbit = ev.orbit(p, eps * 0.5);
            if let Some(pk) = pick.as_deref_mut().filter(|pk| pk.spray) {
                self.spray_part(pk, o, d, t, orbit.dry);
            }
            let glowing = glow_it == 0 || orbit.iterations == glow_it;
            if leaving && orbit.de < eps && step < leave {
                t += eps;
                continue;
            }
            leaving = false;
            if orbit.de < eps {
                // Binary refinement toward the threshold, until the step is a small part of the
                // threshold (the evaluations at the surface are the most expensive ones).
                let (mut t_hit, mut orbit_hit) = (t, orbit);
                let mut dt = last_step * 0.5;
                if step > 0 && refine {
                    let mut k = 0;
                    while k < m.refine_steps || (orbit_hit.de <= 0.0 && k < REFINE_INSIDE_MAX) {
                        k += 1;
                        if dt < eps * REFINE_TOLERANCE {
                            break;
                        }
                        let tt = t_hit - dt;
                        let ob = ev.orbit(o + d * tt, self.eps_at(tt) * 0.5);
                        if ob.de < self.eps_at(tt) {
                            t_hit = tt;
                            orbit_hit = ob;
                        }
                        dt *= 0.5;
                    }
                }
                return (
                    Some(Hit {
                        t: t_hit,
                        pos: o + d * t_hit,
                        eps: self.eps_at(t_hit),
                        orbit: orbit_hit,
                        steps: step,
                    }),
                    step,
                    glow,
                );
            }
            // At least a tenth of the threshold: no stalling where the estimate is near zero.
            if mb {
                // Mandelbulb3D's marching: the estimate grows by at most the last step; where it
                // falls faster than the ray advances, the next step shrinks (to half at most);
                // with `sub` most of the threshold is taken off; no step beyond the cap, none
                // below 0.11 pixels.
                let de = if step > 0 {
                    orbit.de.min(last_de + last_step)
                } else {
                    orbit.de
                };
                let shrink = if step > 0 && last_de > de + 1e-30 {
                    (last_step / (last_de - de)).clamp(0.5, 1.0)
                } else {
                    1.0
                };
                last_de = de;
                // The floor never above the threshold (finer thresholds than MB3D's 0.11 pixels
                // would otherwise be stepped over).
                let want = ((de - sub * eps) * mstep * shrink).max((floor * t).min(eps));
                let lim = if cap > 0.0 {
                    cap * (base + t)
                } else {
                    f64::INFINITY
                };
                if glowing {
                    glow += if want > lim { lim / want } else { 1.0 };
                }
                last_step = want.min(lim).max(eps * 0.1);
            } else {
                if glowing {
                    glow += 1.0;
                }
                last_step = (orbit.de * m.step).max(eps * 0.1);
            }
            if let Some(pk) = pick.as_deref_mut().filter(|pk| pk.haze) {
                // Fractal haze over this step: thickness relative to the distance of the step's middle
                // (the same at every zoom), its own light dimmed by the haze in front of it.
                let f = &self.scene.fog;
                let tm = (t + 0.5 * last_step).max(eps);
                let n = crate::scene::Fog::haze_iterations(
                    orbit.iterations,
                    orbit.r2,
                    orbit.r2_old,
                    orbit.escaped,
                    self.prog.bailout2,
                );
                let dens = if orbit.object == 0 {
                    f.haze_density(orbit.de, n, self.prog.max_iterations as f64, tm)
                } else {
                    0.0
                };
                if dens > 1e-4 {
                    let a = 1.0 - (-f.haze * dens * last_step / tm).exp();
                    // Colors from the main gradient by the smooth iteration count.
                    let col = if f.haze_gradient {
                        self.gradient(0, n, t).0
                    } else {
                        f.haze_color.map(|v| v as f64)
                    };
                    for (l, c) in pk.haze_light.iter_mut().zip(col) {
                        *l += pk.haze_keep * a * c * f.haze_glow;
                    }
                    pk.haze_keep *= 1.0 - a;
                }
            }
            if let Some(pk) = pick.as_deref_mut().filter(|pk| pk.steam) {
                // Glow and steam: offer the point in proportion to its weight (glow: falloff from
                // the surface; steam: also the noise density).
                let r = (sm.emission_glow_size * t).max(eps);
                if sm.emission_glow > 0.0 && orbit.de < 8.0 * r {
                    pk.offer(
                        step,
                        0x61c0,
                        (-orbit.de / r).exp() * last_step.min(r) / r * sm.emission_glow,
                        p,
                        r,
                        t,
                        false,
                    );
                }
                let rs = (sm.steam_size * t).max(eps);
                if sm.steam > 0.0 && orbit.de < 8.0 * rs {
                    let dens =
                        super::steam_density(p, sm.steam_grain, sm.steam_offset, sm.steam_cover);
                    pk.offer(
                        step,
                        0x51ea,
                        (-orbit.de / rs).exp() * last_step.min(rs) / rs * dens * sm.steam,
                        p,
                        rs,
                        t,
                        true,
                    );
                }
            }
            t += last_step;
            if t > max_t {
                return (None, step, glow.min(step as f64));
            }
        }
        (None, max_steps, glow)
    }

    /// Emitted radiance (color × emission strength of the gradient) for an orbit at `p`.
    fn emission_at(&self, orbit: &Orbit, p: V3, eps: f64, t: f64) -> [f64; 3] {
        if orbit.object == 0 && !self.lut_int.is_empty() && !orbit.escaped {
            return [0.0; 3];
        }
        let h = Hit {
            t,
            pos: p,
            eps,
            orbit: *orbit,
            steps: 0,
        };
        let mat = self.material_of(orbit);
        let cv = self.color_value(&h, V3::ZERO);
        let (base, _, _, e) = self.gradient(mat, cv, t);
        let base = self.model_color(&h, mat, base);
        let (l, _) = self.apply_layers(mat, &h, V3::ZERO, cv, base, e);
        let e = if l.emis > 0.0 {
            l.emis * super::shimmer(&self.scene.material, p)
        } else {
            l.emis
        };
        l.base.map(|c| c * e)
    }

    /// The color of a 3D model at a hit on it (material pattern "Model colors"; else `base`).
    fn model_color(&self, h: &Hit, mat: usize, base: [f64; 3]) -> [f64; 3] {
        if mat == 0 || self.materials[mat].pattern != crate::compose::Pattern::Model.index() {
            return base;
        }
        let Some(ob) = (h.orbit.object > 0)
            .then(|| self.prog.objects.get(h.orbit.object as usize - 1))
            .flatten()
        else {
            return base;
        };
        let crate::fractal::ObjectShape::Model(Some(m)) = &ob.shape else {
            return base;
        };
        let q = ob.local(h.pos);
        match m.vol.color(q.to_array(), &m.look) {
            Some(c) if self.scene.post.display_space => c.map(super::srgb_encode),
            Some(c) => c,
            None => base,
        }
    }

    /// Color, specular factor and normal of a 3D model at hit `h` with normal `n` (material
    /// pattern "Model colors": the model's materials with their bump and specular maps; else
    /// `base`, 1 and `n`).
    /// The model's own emission comes last (added to the shaded color).
    fn model_surface(
        &self,
        h: &Hit,
        mat: usize,
        base: [f64; 3],
        n: V3,
    ) -> ([f64; 3], f64, V3, [f64; 3]) {
        let plain = (base, 1.0, n, [0.0; 3]);
        if mat == 0 || self.materials[mat].pattern != crate::compose::Pattern::Model.index() {
            return plain;
        }
        let Some(ob) = (h.orbit.object > 0)
            .then(|| self.prog.objects.get(h.orbit.object as usize - 1))
            .flatten()
        else {
            return plain;
        };
        let crate::fractal::ObjectShape::Model(Some(m)) = &ob.shape else {
            return plain;
        };
        let q = ob.local(h.pos);
        let nl = crate::compose::normal_to_local(&ob.inv, ob.size, n);
        let Some(s) = m.vol.surface(q.to_array(), &m.look, Some(nl.to_array())) else {
            return plain;
        };
        let display = self.scene.post.display_space;
        let color = match s.color {
            Some(c) if display => c.map(super::srgb_encode),
            Some(c) => c,
            None => base,
        };
        let b = s.normal;
        let emission = if display {
            s.emission.map(super::srgb_encode)
        } else {
            s.emission
        };
        (
            color,
            s.specular,
            crate::compose::normal_to_world(&ob.inv, ob.size, v3(b[0], b[1], b[2])),
            emission,
        )
    }

    /// Where the texture layers of a hit are evaluated (`n`: world normal, zero if unknown).
    fn layer_coord(&self, h: &Hit, n: V3, cv: f64) -> crate::texture::Coord {
        let mut c = crate::texture::Coord {
            obj: h.pos,
            world: h.pos,
            n_obj: n,
            n_world: n,
            value: cv,
            trap: h.orbit.trap,
        };
        if let Some(ob) = (h.orbit.object > 0)
            .then(|| self.prog.objects.get(h.orbit.object as usize - 1))
            .flatten()
        {
            c.obj = ob.local(h.pos);
            c.n_obj = crate::compose::rotate(&ob.inv, n);
        }
        c
    }

    /// Applies the texture layers of material `mat`: surface color, emission and the bumped
    /// normal (unchanged when `n` is zero).
    #[allow(clippy::too_many_arguments)]
    fn apply_layers(
        &self,
        mat: usize,
        h: &Hit,
        n: V3,
        cv: f64,
        base: [f64; 3],
        emis: f64,
    ) -> (crate::texture::Applied, V3) {
        let layers = &self.materials[mat].layers;
        if layers.is_empty() {
            return (
                crate::texture::Applied {
                    base,
                    emis,
                    spec: 1.0,
                    rough_keep: 1.0,
                    rough_add: 0.0,
                },
                n,
            );
        }
        let c = self.layer_coord(h, n, cv);
        let applied = crate::texture::apply(layers, &c, !self.scene.post.display_space, base, emis);
        if n == V3::ZERO || !layers.iter().any(|l| l.layer.target.bends()) {
            return (applied, n);
        }
        let inv = (h.orbit.object > 0)
            .then(|| self.prog.objects.get(h.orbit.object as usize - 1))
            .flatten()
            .map(|ob| ob.inv);
        let to_world = |v: V3| match &inv {
            // The transpose undoes the inverse rotation.
            Some(m) => v3(
                m[0][0] * v.x + m[1][0] * v.y + m[2][0] * v.z,
                m[0][1] * v.x + m[1][1] * v.y + m[2][1] * v.z,
                m[0][2] * v.x + m[1][2] * v.y + m[2][2] * v.z,
            ),
            None => v,
        };
        (applied, crate::texture::bump(layers, &c, &to_world))
    }

    /// Surface color at the surface point `p` with normal `n` without lighting (mesh export
    /// vertex colors): gradient, interior colors, 3D model colors, texture layers and color
    /// maps, as the shading's base color.
    pub fn surface_base(&self, ev: &mut Evaluator, p: V3, n: V3) -> [f64; 3] {
        let sc = self.scene;
        let t = (p - sc.camera.position).length();
        let eps = (sc.march.detail * self.frame.pixel_angle * t).max(1e-12);
        let orbit = ev.orbit(p, eps * 0.5);
        let h0 = Hit {
            t,
            pos: p,
            eps,
            orbit,
            steps: 0,
        };
        let recolored = ev
            .color_orbit(p, &h0.orbit)
            .map(|orbit| Hit { orbit, ..h0 });
        let h = recolored.as_ref().unwrap_or(&h0);
        let cv = self.color_value(h, n);
        let main = h.orbit.object == 0;
        let mat = self.material_of(&h.orbit);
        let base = match self.interior_colors(h, n, t).filter(|_| main) {
            Some((b, _)) => b,
            None => {
                let (b, ..) = self.gradient(mat, cv, t);
                self.model_surface(h, mat, b, n).0
            }
        };
        let (lay, _) = self.apply_layers(mat, h, n, cv, base, 0.0);
        if main {
            self.map_color(h, n, cv, lay.base, 0.0).0
        } else {
            lay.base
        }
    }

    /// Material index of the surface an orbit belongs to.
    pub fn material_of(&self, orbit: &Orbit) -> usize {
        match orbit.object {
            0 => 0,
            k => self
                .prog
                .objects
                .get(k as usize - 1)
                .map_or(0, |o| o.material),
        }
    }

    pub fn normal(&self, ev: &mut Evaluator, p: V3, eps: f64) -> V3 {
        let h = eps * 0.5;
        let k = [
            v3(1.0, -1.0, -1.0),
            v3(-1.0, -1.0, 1.0),
            v3(-1.0, 1.0, -1.0),
            v3(1.0, 1.0, 1.0),
        ];
        let mut n = V3::ZERO;
        ev.normal_pass = true;
        for kk in k {
            n += kk * ev.de(p + kk * h, h);
        }
        ev.normal_pass = false;
        n.normalize()
    }

    /// Normal and roughness at a hit at distance `t`. With smoothed normals (Mandelbulb3D's
    /// RMCalculateNormals) the estimate is sampled along the surface: the mean slopes bend the
    /// normal, their spread is the roughness (0..1). Without smoothing the roughness is 0.
    pub fn normal_rough(&self, ev: &mut Evaluator, p: V3, eps: f64, t: f64) -> (V3, f64) {
        ev.normal_pass = true;
        let r = self.normal_rough_in(ev, p, eps, t);
        ev.normal_pass = false;
        r
    }

    fn normal_rough_in(&self, ev: &mut Evaluator, p: V3, eps: f64, t: f64) -> (V3, f64) {
        let h = eps * 0.5;
        let k = [
            v3(1.0, -1.0, -1.0),
            v3(-1.0, -1.0, 1.0),
            v3(-1.0, 1.0, -1.0),
            v3(1.0, 1.0, 1.0),
        ];
        let mut g = V3::ZERO;
        for kk in k {
            g += kk * ev.de(p + kk * h, h);
        }
        let s = self.scene.march.smooth_normals.min(8) as i64;
        if s == 0 {
            return (g.normalize(), 0.0);
        }
        let cam = &self.scene.camera;
        // Mandelbulb3D's normal offset (0.15 of the threshold, at most 0.15 pixels) and its
        // normal: the gradient times that offset (the tetrahedron sum is 4 h times the gradient).
        let no = 0.15 * self.scene.march.detail.min(1.0) * self.frame.pixel_angle * t;
        let n0 = g * (no / (4.0 * h));
        let nrm = g.normalize();
        let no2 = no * 2.0;
        let dnn = (ev.de(p, h)
            + ev.de(p - cam.right * no2, h)
            + ev.de(p + cam.right * no2, h)
            + ev.de(p - cam.up * no2, h)
            + ev.de(p + cam.up * no2, h))
            * 0.2;
        let step = no2 * 3.0 / (s as f64 + 0.5);
        let tx = cam.right - nrm * cam.right.dot(nrm);
        let tx = if tx.length() > 1e-9 {
            tx.normalize()
        } else {
            cam.up
        };
        let ty = nrm.cross(tx);
        let mut slopes = |axis: V3| {
            let (mut sum, mut sq) = (0.0, 0.0);
            for i in -s..=s {
                if i != 0 {
                    let d = (ev.de(p + axis * (i as f64 * step), h) - dnn) / i as f64;
                    sum += d;
                    sq += d * d;
                }
            }
            (sum, sq)
        };
        let ((n1, s1), (n2, s2)) = (slopes(tx), slopes(ty));
        let dm = 2.0 * s as f64;
        let spread = s1 * dm - n1 * n1 + s2 * dm - n2 * n2;
        let dt2 = no2 * 0.5 / (dm * step);
        let rough = ((spread * 7.0 * dt2 * dt2 / (n0.dot(n0) + 1e-40))
            .max(0.0)
            .sqrt()
            - 0.05)
            .clamp(0.0, 1.0);
        let n = if s < 8 {
            n0 + tx * (n1 * dt2) + ty * (n2 * dt2)
        } else {
            n0
        };
        (n.normalize(), rough)
    }

    /// Where a ray that found nothing meets the open sea's mean plane (only from above it,
    /// going down): a water hit there, its orbit made by hand (the water object, far from any
    /// shore), so no fractal is evaluated (march.wgsl `sea_hit`).
    fn sea_hit(&self, o: V3, d: V3, t0: f64) -> Option<Hit> {
        let (c, n, obj) = self.prog.sea_plane()?;
        let (h, den) = ((o - c).dot(n), d.dot(n));
        if h <= 0.0 || den >= -1e-9 {
            return None;
        }
        let t = h / -den;
        (t > t0).then(|| Hit {
            t,
            pos: o + d * t,
            eps: self.eps_at(t),
            orbit: crate::fractal::Orbit {
                object: obj,
                shore: 1e6,
                ..Default::default()
            },
            steps: 0,
        })
    }

    /// Share of light 1 (the sky's sun) that passes the clouds from `p` toward `l` (1 without
    /// cloud shadows; march.wgsl `cloud_sun_shadow`).
    fn cloud_shadow(&self, p: V3, l: V3) -> f64 {
        match self.clouds.as_ref().filter(|_| self.cloud_sun) {
            Some(cf) => crate::clouds::shadow(cf, p, l),
            None => 1.0,
        }
    }

    /// Light reaching `p` from direction `l` (0 = in shadow, per color channel). With
    /// `Material::glass_shadows`, glass surfaces let light through: by their transparency and the
    /// glass amount, absorbed by their color along the straight path inside (at most four
    /// crossings). `dist`: distance of `p` from the camera (for the gradient's depth shift).
    #[allow(clippy::too_many_arguments)]
    fn soft_shadow(
        &self,
        ev: &mut Evaluator,
        p: V3,
        l: V3,
        eps: f64,
        softness: f64,
        max_t: f64,
        dist: f64,
    ) -> [f64; 3] {
        // Light passes through the water medium (its loss is `water_light`).
        let mode = ev.water_mode;
        if self.medium.is_some() {
            ev.water_mode = crate::fractal::WATER_IGNORED;
        }
        let r = self.soft_shadow_in(ev, p, l, eps, softness, max_t, dist);
        ev.water_mode = mode;
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn soft_shadow_in(
        &self,
        ev: &mut Evaluator,
        p: V3,
        l: V3,
        eps: f64,
        softness: f64,
        max_t: f64,
        dist: f64,
    ) -> [f64; 3] {
        let m = &self.scene.material;
        let glass = if m.glass_shadows && m.transmission {
            m.reflection
        } else {
            0.0
        };
        let mut res: f64 = 1.0;
        let mut tint = [1.0f64; 3];
        let mut crossings = 0;
        let mut t = eps * 4.0;
        for _ in 0..160 {
            let q = p + l * t;
            let e = self.eps_at(t) * 0.5 + eps * 0.5;
            let d = ev.de(q, e);
            if d < e {
                if glass <= 0.0 || crossings >= 4 {
                    return [0.0; 3];
                }
                let orbit = ev.orbit(q, e);
                let hit = Hit {
                    t,
                    pos: q,
                    eps: e,
                    orbit,
                    steps: 0,
                };
                let (base, _, trans, _) = self.gradient(
                    self.material_of(&hit.orbit),
                    self.color_value(&hit, -l),
                    dist + t,
                );
                let pass = (trans * glass).min(1.0);
                if pass <= 0.0 {
                    return [0.0; 3];
                }
                // Through the glass to the far side.
                ev.flip = !ev.flip;
                let enter = t;
                t += e * 2.0;
                for _ in 0..160 {
                    let e = self.eps_at(t) * 0.5 + eps * 0.5;
                    let d = ev.de(p + l * t, e);
                    if d < e || t > max_t {
                        break;
                    }
                    t += (d * self.scene.march.step).max(e);
                }
                ev.flip = !ev.flip;
                let len = t - enter;
                for k in 0..3 {
                    tint[k] *= pass * (len * m.absorption * base[k].max(1e-30).log2()).exp2();
                }
                if tint[0].max(tint[1]).max(tint[2]) < 1e-3 {
                    return [0.0; 3];
                }
                crossings += 1;
                t += e * 2.0;
                if t > max_t {
                    break;
                }
                continue;
            }
            // Inside rendering: the estimate is a fixed step in the set, not a distance; only hits count.
            if softness > 0.0 && !ev.inside() {
                res = res.min(d / (softness * t));
            }
            t += (d * self.scene.march.step).max(e);
            if t > max_t {
                break;
            }
        }
        let r = res.clamp(0.0, 1.0);
        let r = r * r * (3.0 - 2.0 * r);
        tint.map(|v| v * r)
    }

    /// Ambient occlusion and the light of emissive colors at `p`. Both use one random ray into
    /// the hemisphere (ray traced occlusion counts hits within the occlusion radius, the
    /// emission of whatever the ray hits within the emission reach adds to the light).
    fn ambient_occlusion(
        &self,
        ev: &mut Evaluator,
        p: V3,
        n: V3,
        t: f64,
        rng: &mut Rng,
    ) -> (f64, [f64; 3]) {
        // The water medium occludes nothing.
        let mode = ev.water_mode;
        if self.medium.is_some() {
            ev.water_mode = crate::fractal::WATER_IGNORED;
        }
        let r = self.ambient_occlusion_in(ev, p, n, t, rng);
        ev.water_mode = mode;
        r
    }

    fn ambient_occlusion_in(
        &self,
        ev: &mut Evaluator,
        p: V3,
        n: V3,
        t: f64,
        rng: &mut Rng,
    ) -> (f64, [f64; 3]) {
        let l = &self.scene.lighting;
        let m = &self.scene.material;
        let radius = l.ao_radius * t;
        let light = self.emissive && m.emission_light > 0.0;
        let traced = l.ao_mode == AoMode::Raytraced;
        let mut ao = if traced {
            1.0
        } else {
            self.ao_fast(ev, p, n, t)
        };
        let mut emitted = [0.0; 3];
        if traced || light {
            let d = cosine_dir(n, rng.next_f64(), rng.next_f64());
            let eps = self.eps_at(t);
            let reach = if traced { radius } else { 0.0 }.max(if light {
                m.emission_reach * t
            } else {
                0.0
            });
            let o = p + n * (eps * 2.0);
            if let Some(h) = self.march_rough(ev, o, d, 0.0, reach, if light { 96 } else { 48 }) {
                if traced && h.t < radius {
                    ao = ao_curve((1.0 - h.t / radius).clamp(0.0, 1.0), l.ao_strength);
                }
                if light {
                    let e = self.emission_at(&h.orbit, h.pos, h.eps, t + h.t);
                    emitted = e.map(|v| v * m.emission_light);
                }
            }
            // More rays for the emitted light only; the average of all.
            let rays = if light {
                m.emission_rays.clamp(1, 8)
            } else {
                1
            };
            for _ in 1..rays {
                let d = cosine_dir(n, rng.next_f64(), rng.next_f64());
                if let Some(h) = self.march_rough(ev, o, d, 0.0, m.emission_reach * t, 96) {
                    let e = self.emission_at(&h.orbit, h.pos, h.eps, t + h.t);
                    for k in 0..3 {
                        emitted[k] += e[k] * m.emission_light;
                    }
                }
            }
            emitted = emitted.map(|v| v / rays as f64);
        }
        (ao, emitted)
    }

    /// The fast (distance sampled) ambient occlusion.
    fn ao_fast(&self, ev: &mut Evaluator, p: V3, n: V3, t: f64) -> f64 {
        let l = &self.scene.lighting;
        let radius = l.ao_radius * t;
        match l.ao_mode {
            AoMode::Fast if ev.inside() => 1.0,
            AoMode::Fast => {
                let (mut occ, mut w) = (0.0, 1.0);
                for k in 1..=5 {
                    let h = radius * k as f64 / 5.0;
                    let d = ev.de(p + n * h, h * 0.1);
                    occ += (h - d).max(0.0) / radius * w;
                    w *= 0.6;
                }
                ao_curve((occ / 0.959).clamp(0.0, 1.0), l.ao_strength)
            }
            _ => 1.0,
        }
    }

    /// Background image color in direction `d` at screen position `sx`, `sy` (-1..1; images in
    /// screen coordinates) in display values in display space, else linear.
    pub fn background_image(&self, d: V3, sx: f64, sy: f64) -> Option<[f64; 3]> {
        let (m, rot) = self.bg_image.as_ref()?;
        let s = if self.scene.background.image_screen {
            m.sample_clamped((sx + 1.0) * 0.5, (1.0 - sy) * 0.5)
        } else {
            let (u, v) = crate::maps::panorama_uv(rot, d.to_array());
            m.sample_panorama(u, v)
        };
        Some(self.image_rgb(s))
    }

    /// Ambient light from the background image around the normal `n`.
    /// Light of the surroundings in direction `d` for path tracing: the ambient sky and ground
    /// colors (or the background image's ambient copy) times the ambient strength.
    fn environment(&self, d: V3) -> [f64; 3] {
        let l = &self.scene.lighting;
        let a = match self
            .background_ambient(d)
            .filter(|_| l.ambient_from_background)
        {
            Some(a) => a,
            None => {
                let hemi = d.dot(self.frame.ambient_up) * 0.5 + 0.5;
                let mix = [0, 1, 2].map(|k| {
                    l.ground_color[k] as f64 + (l.sky_color[k] - l.ground_color[k]) as f64 * hemi
                });
                // The sky's environment: bounces see its radiance.
                match &self.env {
                    Some(env) => {
                        let r = crate::sky_env::radiance(env, d);
                        [0, 1, 2].map(|k| mix[k] + r[k])
                    }
                    None => mix,
                }
            }
        };
        a.map(|v| v * l.ambient)
    }

    pub fn background_ambient(&self, n: V3) -> Option<[f64; 3]> {
        let (m, (_, rot)) = (self.bg_ambient.as_ref()?, self.bg_image.as_ref()?);
        let (u, v) = crate::maps::panorama_uv(rot, n.to_array());
        Some(self.image_rgb(m.sample_panorama(u, v)))
    }

    /// A background image sample (blue, green, red) as a color with the image brightness.
    fn image_rgb(&self, s: [f64; 3]) -> [f64; 3] {
        let rgb = [s[2], s[1], s[0]];
        let k = self.scene.background.image_intensity;
        if self.scene.post.display_space {
            rgb.map(|v| v * k)
        } else {
            rgb.map(|v| super::srgb_decode(v) * k)
        }
    }

    /// Background color in direction `d`; `sy` is the screen position (-1 bottom .. 1 top).
    pub fn background(&self, d: V3, sy: f64) -> [f64; 3] {
        let b = &self.scene.background;
        let f = |c: [f32; 3]| c.map(|x| x as f64);
        match b.mode {
            BackgroundMode::Solid => f(b.top),
            BackgroundMode::Sky => crate::sky::radiance(&self.sky, d),
            BackgroundMode::Vertical => {
                let s = ((1.0 - sy) * 0.5).clamp(0.0, 1.0).powf(b.curve.max(0.01));
                let (top, bottom) = (f(b.top), f(b.bottom));
                [0, 1, 2].map(|k| top[k] + (bottom[k] - top[k]) * s)
            }
            BackgroundMode::Gradient => {
                let (from, to, e) = if d.z >= 0.0 {
                    (f(b.horizon), f(b.top), d.z)
                } else {
                    (f(b.horizon), f(b.bottom), -d.z)
                };
                let s = e.clamp(0.0, 1.0).powf(0.6);
                [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * s)
            }
        }
    }

    pub fn color_value(&self, hit: &Hit, n: V3) -> f64 {
        let o = &hit.orbit;
        // A baked plant: its own color value.
        if o.plant > 0.0 {
            return o.plant;
        }
        let mat = &self.materials[self.material_of(o)];
        // Objects: primitives by their pattern, fractals with their own bailout.
        let mut bailout2 = self.prog.bailout2;
        if let Some(ob) = (o.object > 0)
            .then(|| self.prog.objects.get(o.object as usize - 1))
            .flatten()
        {
            match &ob.shape {
                crate::fractal::ObjectShape::Primitive(kind, a) if ob.plants.is_some() => {
                    // The nearest plant, if it is nearer than the ground or within the hit's
                    // threshold (small, far plants next to the ground keep their color).
                    let q = ob.local(hit.pos);
                    let ground =
                        crate::compose::primitive_distance(*kind, *a, q).max(hit.eps / ob.scale);
                    if let Some(h) = ob.plants.as_ref().and_then(|f| {
                        f.nearest(
                            a,
                            q,
                            f.phase,
                            ground,
                            self.prog.plant_min_size(hit.pos, ob.scale),
                            self.prog.plant_far_size(hit.pos, ob.scale),
                        )
                    }) {
                        return h.color_value(o.object as usize - 1);
                    }
                    return if mat.pattern == crate::compose::Pattern::Seabed.index() {
                        crate::compose::seabed_color(a, q, mat.pattern_size)
                    } else if *kind == crate::compose::LANDSCAPE_KIND
                        && mat.pattern == crate::compose::Pattern::Landscape.index()
                    {
                        crate::compose::landscape_color(a, q, mat.pattern_size)
                    } else {
                        crate::compose::pattern_value(mat.pattern, mat.pattern_size, q)
                    };
                }
                crate::fractal::ObjectShape::Primitive(_, a)
                    if mat.pattern == crate::compose::Pattern::Seabed.index() =>
                {
                    return crate::compose::seabed_color(a, ob.local(hit.pos), mat.pattern_size);
                }
                crate::fractal::ObjectShape::Primitive(crate::compose::LANDSCAPE_KIND, a)
                    if mat.pattern == crate::compose::Pattern::Landscape.index() =>
                {
                    return crate::compose::landscape_color(a, ob.local(hit.pos), mat.pattern_size);
                }
                crate::fractal::ObjectShape::Primitive(..)
                | crate::fractal::ObjectShape::Model(_) => {
                    let q = ob.local(hit.pos);
                    return crate::compose::pattern_value(mat.pattern, mat.pattern_size, q);
                }
                crate::fractal::ObjectShape::Fractal(f) => bailout2 = f.bailout2,
            }
        }
        match mat.mode {
            ColorMode::Iterations => {
                let n_it = o.iterations as f64 + self.scene.material.detail_shift * hit.eps.ln();
                if o.escaped && o.r2 > 1.0 {
                    let lb = bailout2.max(4.0).sqrt().ln();
                    n_it - ((0.5 * o.r2.ln()) / lb).max(1e-10).log2()
                } else {
                    n_it
                }
            }
            ColorMode::IterationsRatio => {
                let n_it = o.iterations as f64 + self.scene.material.detail_shift * hit.eps.ln();
                if o.escaped && o.r2 > 1.0 {
                    let lb = bailout2.max(4.0).sqrt().ln().ln();
                    let d = (0.5 * o.r2.ln()).ln();
                    let dd = if o.r2_old > 1.0 {
                        d - (0.5 * o.r2_old.ln()).ln()
                    } else {
                        std::f64::consts::LN_2
                    };
                    n_it + (lb - d) / dd.max(1e-6)
                } else {
                    n_it
                }
            }
            ColorMode::OrbitTrap => o.trap.max(0.0).sqrt() * 4.0,
            ColorMode::Radius => hit.pos.length() * 4.0,
            ColorMode::Normal => n.z * 2.0 + 2.0,
            ColorMode::Plane | ColorMode::Sphere => {
                position_value(&self.scene.material, mat.mode, hit.pos)
            }
            ColorMode::SecondChoice => o.color2,
        }
    }

    /// Surface and highlight color for the color value `v`.
    /// Surface color from the color map (Mandelbulb3D's diffuse maps, PaintThread): `base` is
    /// the gradient color, `v` the color value, `rough` the roughness (blends toward the map's
    /// average color in the 3D modes).
    /// Also returns the brightness of the map there (its emission).
    fn map_color(&self, h: &Hit, n: V3, v: f64, base: [f64; 3], rough: f64) -> ([f64; 3], f64) {
        let Some((m, rot, avg)) = &self.color_map else {
            return (base, 0.0);
        };
        let cm = &self.scene.material.color_map;
        let frac = |x: f64| x - x.floor();
        let mut c = match cm.mode {
            MapMode::Orbit => {
                // Orbit trap (MB3D: 15-bit trap · 4096) and iteration value, both around 0.
                // MB3D's OTrap field holds the second color choice (the orbit trap by default).
                let a = h.orbit.color2 * 32767.0 / 32768.0 - 0.5;
                let b = (v * cm.iter_scale + cm.iter_offset).clamp(0.0, 1.0) - 0.5;
                let (s, co) = cm.rotation[2].to_radians().sin_cos();
                m.rgb_tiled(
                    frac((co * a + s * b + cm.offset[0]) * cm.scale),
                    frac((co * b - s * a + cm.offset[1]) * cm.scale),
                )
            }
            MapMode::Normal => {
                let (u, w) = crate::maps::panorama_uv(rot, n.to_array());
                let s = m.sample_panorama(u, w);
                [s[2], s[1], s[0]]
            }
            MapMode::Wrap | MapMode::Triplanar => {
                let p = h.pos * cm.scale;
                let an = v3(n.x.abs(), n.y.abs(), n.z.abs());
                let wsum = (an.x + an.y + an.z).max(1e-30);
                let wv = [an.x / wsum, an.y / wsum, an.z / wsum];
                let (ox, oy) = (cm.offset[0], cm.offset[1]);
                if cm.mode == MapMode::Wrap {
                    let (sx, sy, sz) = (p.x.sin(), p.y.sin(), p.z.sin());
                    m.rgb_tiled(
                        sy * wv[0] + sx * (wv[1] + wv[2]) + ox,
                        sz * (wv[0] + wv[1]) + sy * wv[2] + oy,
                    )
                } else {
                    let a = m.rgb_tiled(p.y + ox, p.z + oy);
                    let b = m.rgb_tiled(p.x + ox, p.z + oy);
                    let c = m.rgb_tiled(p.x + ox, p.y + oy);
                    [0, 1, 2].map(|k| a[k] * wv[0] + b[k] * wv[1] + c[k] * wv[2])
                }
            }
        };
        if cm.mode != MapMode::Orbit && rough > 0.0 {
            c = [0, 1, 2].map(|k| c[k] + (avg[k] - c[k]) * rough);
        }
        if !self.scene.post.display_space {
            c = c.map(super::srgb_decode);
        }
        let y = |v: &[f64; 3]| 0.3 * v[0] + 0.59 * v[1] + 0.11 * v[2];
        let lum = y(&c);
        if cm.luminance_only {
            let f = lum / (0.01 + y(&base));
            return (base.map(|b| b * f), lum);
        }
        (c, lum)
    }

    /// Interior colors for a hit whose orbit did not escape (None: not interior or no interior
    /// colors): indexed by the final radius relative to the bailout (inside rendering: the
    /// iteration value), like Mandelbulb3D's CalcColorsInside.
    fn interior_colors(&self, hit: &Hit, n: V3, dist: f64) -> Option<([f64; 3], [f64; 3])> {
        let m = &self.scene.material;
        if self.lut_int.is_empty() || hit.orbit.escaped {
            return None;
        }
        let v = if self.scene.fractal.inside {
            self.color_value(hit, n) / (self.scene.fractal.max_iterations as f64 + 1.0)
        } else {
            (hit.orbit.r2 / self.prog.bailout2.max(1e-30)).clamp(0.0, 1.0)
        };
        let mut t =
            v * m.interior_scale + m.interior_offset + m.depth_shift * (dist - m.depth_reference);
        t = if m.repeat {
            t - t.floor()
        } else {
            t.clamp(0.0, 1.0)
        };
        let x = t * (self.lut_int.len() - 1) as f64;
        let i = (x.floor() as usize).min(self.lut_int.len() - 2);
        let f = x - i as f64;
        let mix = |l: &[[f32; 3]]| {
            [0, 1, 2].map(|k| l[i][k] as f64 + (l[i + 1][k] as f64 - l[i][k] as f64) * f)
        };
        Some((mix(&self.lut_int), mix(&self.lut_int_spec)))
    }

    /// Surface color, highlight color and transparency for the color value `v` of a hit at
    /// distance `dist`.
    fn gradient(&self, mat: usize, v: f64, dist: f64) -> ([f64; 3], [f64; 3], f64, f64) {
        // Plants: their own colors, the highlight of the material's first color.
        if v >= crate::plants::PLANT_COLOR
            && (!self.prog.covers.is_empty()
                || self.prog.objects.iter().any(|o| o.plants.is_some()))
        {
            let (obj, species, leaf, height) = crate::plants::decode_color(v);
            let base = match obj.checked_sub(crate::compose::MAX_OBJECTS) {
                // Baked plants: the host's cover.
                Some(c) => self
                    .prog
                    .covers
                    .get(c)
                    .map_or([0.5; 3], |hc| hc.field.color(species, leaf, height)),
                None => self
                    .prog
                    .objects
                    .get(obj)
                    .and_then(|o| o.plants.as_ref())
                    .map_or([0.5; 3], |f| f.color(species, leaf, height)),
            };
            return (base, self.gradient(mat, 0.0, dist).1, 0.0, 0.0);
        }
        let sm = &self.scene.material;
        let m = &self.materials[mat];
        let mut t = v * m.scale + m.offset + sm.depth_shift * (dist - sm.depth_reference);
        t = if m.repeat {
            t - t.floor()
        } else {
            t.clamp(0.0, 1.0)
        };
        let x = t * (m.lut.len() - 1) as f64;
        let i = (x.floor() as usize).min(m.lut.len() - 2);
        let f = x - i as f64;
        let mix = |l: &[[f32; 3]]| {
            [0, 1, 2].map(|k| l[i][k] as f64 + (l[i + 1][k] as f64 - l[i][k] as f64) * f)
        };
        let base = mix(&m.lut);
        let first = m.lut[0];
        let base = [0, 1, 2].map(|k| first[k] as f64 + (base[k] - first[k] as f64) * m.saturation);
        let emis = m.lut_emis[i] as f64 + (m.lut_emis[i + 1] as f64 - m.lut_emis[i] as f64) * f;
        // Glow bands at the exact gradient position (not through the table).
        let (base, emis) = crate::gradient::apply_bands(&m.bands, t, m.repeat, base, emis);
        (
            base,
            mix(&m.lut_spec),
            m.lut_trans[i] as f64 + (m.lut_trans[i + 1] as f64 - m.lut_trans[i] as f64) * f,
            emis,
        )
    }

    /// Linear radiance of one sample of pixel (`px`, `py`).
    pub fn sample(&self, ev: &mut Evaluator, px: u32, py: u32, sample: u32) -> [f64; 3] {
        self.sample_aux(ev, px, py, sample).color
    }

    /// One sample of pixel (`px`, `py`) with the denoiser's helper values. Anaglyphs render
    /// both eyes and mix them.
    pub fn sample_aux(&self, ev: &mut Evaluator, px: u32, py: u32, sample: u32) -> Sample {
        let v = &self.frame.view;
        if v.eye_count() == 1 {
            return self.sample_eye(ev, px, py, sample, 0);
        }
        let l = self.sample_eye(ev, px, py, sample, 0);
        let r = self.sample_eye(ev, px, py, sample, 1);
        Sample {
            color: v.anaglyph(l.color, r.color),
            albedo: v.anaglyph(l.albedo, r.albedo),
            normal: (l.normal + r.normal) * 0.5,
            depth: (l.depth + r.depth) * 0.5,
            hit: (l.hit + r.hit) * 0.5,
        }
    }

    /// One sample of pixel (`px`, `py`) for image `k` (the eye of an anaglyph).
    fn sample_eye(&self, ev: &mut Evaluator, px: u32, py: u32, sample: u32, k: u32) -> Sample {
        let sc = self.scene;
        let fr = &self.frame;
        let mut rng = Rng::new(px, py, sample);
        let (jx, jy) = if sample == 0 {
            (0.5, 0.5)
        } else {
            (rng.next_f64(), rng.next_f64())
        };
        // Motion blur: a random time within the exposure.
        let moved;
        let cam = match &sc.motion_end {
            Some(end) => {
                moved = sc.camera.lerp(end, rng.next_f64());
                &moved
            }
            None => &sc.camera,
        };
        let (sx, sy, eye) =
            fr.view
                .eye_screen(px as f64 + jx, py as f64 + jy, fr.width, fr.height, k);
        let Some((mut o, mut d)) = fr.view.ray(cam, sx, sy, fr.aspect, eye) else {
            return Sample {
                color: [0.0; 3],
                albedo: [0.0; 3],
                normal: V3::ZERO,
                depth: 0.0,
                hit: 0.0,
            };
        };
        if sc.dof.enabled && sample > 0 {
            // Perspective: focus on a plane; other projections: on a sphere, with the lens
            // across the ray.
            let plane = fr.view.projection == crate::scene::Projection::Perspective;
            let focus = o + d * if plane {
                sc.dof.focus_distance / d.dot(cam.forward)
            } else {
                sc.dof.focus_distance
            };
            let (lr, lu) = if plane {
                (cam.right, cam.up)
            } else {
                lens_axes(d, cam)
            };
            let (u1, u2) = (rng.next_f64(), rng.next_f64());
            let (lx, ly) = sc.dof.lens_point(u1, u2);
            let r = sc.dof.aperture * sc.dof.focus_distance * 0.1;
            o = o + lr * (r * lx) + lu * (r * ly);
            d = (focus - o).normalize();
        }
        let t0 = super::start_distance(sc);
        let m = &sc.material;
        let amount = m.reflection;
        let bounces = m.reflection_bounces.clamp(1, 8);
        // Glass scales the diffuse light down by the transparency on every surface a path
        // continues from (Mandelbulb3D's bScaleAmbDiffDown).
        let glass = if m.transmission && amount > 0.0 {
            amount
        } else {
            0.0
        };
        // The camera under the water: the ray starts in the medium. The point of the camera's
        // front glass this pixel looks through decides (half above, half below the water).
        // The ray starts on the glass (it may be on the other side of the surface than the
        // camera's center) and first leaves the surface when it is near.
        let mut line = 1.0;
        let mut glint = 0.0;
        let mut in_water = false;
        let mut leave = false;
        if let Some(m) = &self.medium {
            // Rays start on the glass only near the surface (blended in over one glass size),
            // else from the camera as without water: the glass's width would shift the view.
            let near = (2.0 - self.water_depth(o).abs() / m.lens.max(1e-12)).clamp(0.0, 1.0);
            o = o + (waterline_point(o, cam.right, cam.up, sx, sy, fr.aspect, m.lens) - o) * near;
            let depth = self.water_depth(o);
            in_water = depth > 0.0;
            leave = depth.abs() < m.lens;
            line = waterline_shade(depth, m.lens);
            if in_water && m.flat_lens {
                // A flat glass: the ray bends into the water (the view under it magnifies).
                if let Some(t) = crate::compose::refract_dir(d, -cam.forward, 1.0 / m.ior) {
                    d = t;
                }
            }
        }
        // Drops on the wet glass: above the water medium after a dive, or in the rain. The
        // wetter one decides (same random numbers either way).
        let mut lens = self
            .medium
            .as_ref()
            .filter(|m| !in_water && m.lens > 0.0)
            .map(|m| (m.lens_drops, m.drop_trails, m.drop_focus, m.time))
            .unwrap_or((0.0, 0.0, 0.0, 0.0));
        if let Some(wf) = self
            .weather
            .as_ref()
            .filter(|w| !in_water && w.lens_drops > lens.0)
        {
            lens = (wf.lens_drops, 0.6, 0.0, wf.time);
        }
        let (share, trails, focus, time) = lens;
        if share > 0.0 {
            // Each drop is a tiny lens that shows the view turned around.
            if let Some((dx, dy)) = lens_drop(sx * fr.aspect, sy, time, share) {
                // Out of focus: a soft edge (a share of the samples look past the drop) and a
                // blurred view through it.
                let (u1, u2, u3) = (rng.next_f64(), rng.next_f64(), rng.next_f64());
                let (alpha, f, g) = lens_drop_look(dx, dy, focus);
                if u1 < alpha {
                    let blur = 0.05 * (1.0 - focus) * u2.sqrt();
                    let ang = u3 * std::f64::consts::TAU;
                    d = (d
                        - cam.right * (dx * 0.12 + blur * ang.cos())
                        - cam.up * (dy * 0.12 + blur * ang.sin()))
                    .normalize();
                    line *= f;
                    glint = g;
                }
            } else if trails > 0.0
                && let Some((across, wet)) = lens_trail(sx * fr.aspect, sy, time, share)
            {
                // A wet trail: a thin film that smears and bends the view a little and catches
                // some light.
                let (_, u2, u3) = (rng.next_f64(), rng.next_f64(), rng.next_f64());
                let wet = wet * trails;
                // Smeared mostly along the way the drop ran.
                let blur = 0.04 * wet * u2.sqrt();
                let ang = u3 * std::f64::consts::TAU;
                d = (d
                    - cam.right * (across * 0.03 * wet + 0.3 * blur * ang.cos())
                    - cam.up * (blur * ang.sin()))
                .normalize();
                line *= 1.0 + 0.15 * wet;
            }
        }
        ev.water_mode = if in_water {
            crate::fractal::WATER_INSIDE
        } else {
            crate::fractal::WATER_SOLID
        };
        // How far plants are seen through in this sample.
        if self.prog.far_plants {
            crate::plants::set_sample_u(rng.next_f64());
        }
        let first = self.trace(
            ev,
            Seg {
                o,
                d,
                t0,
                max_t: sc.march.max_distance,
                t_base: 0.0,
                sx,
                sy,
                inside: false,
                glass,
                env: false,
                water: in_water,
                leave,
            },
            &mut rng,
        );
        let mut c = first.color;
        // Reflections and transmission (Mandelbulb3D's CalcSR): each part of the path adds the
        // scene it sees, weighted by the reflectance or transmittance of the surfaces before it,
        // the light amount and how much of those surfaces the fog leaves visible. Where Mandelbulb3D
        // follows both the reflected and the refracted ray, one of them is picked by its weight.
        // Path tracing continues every path: at each surface either the reflection / glass
        // (probability `ps`) or a diffuse bounce (cosine weighted around the normal, weighted by
        // the surface color), Russian roulette from the third bounce, the light of each bounce
        // limited by the firefly clamp.
        let path = sc_path(sc);
        let max_b = if path {
            sc.lighting.path_bounces.clamp(1, 16)
        } else if amount > 0.0 || self.water {
            bounces
        } else {
            0
        };
        if max_b > 0 {
            let mut weight = [1.0; 3];
            let mut surf = first.surface;
            let mut inside = false;
            for b in 0..max_b {
                let Some(s) = surf else { break };
                let vis = (1.0 - s.fog).clamp(0.0, 1.0);
                // Water reflects by its own amount (the medium's surface: reflection plus the
                // share passing through).
                let own = s.mirror.map(|m| m + s.see);
                let amount = own.unwrap_or(amount);
                let (dir, refract, diffuse) = if path {
                    let ps = match own {
                        Some(m) => m,
                        None => path_specular_share(amount, s.spec, s.trans, glass),
                    };
                    if ps > 0.0 && rng.next_f64() < ps {
                        let (dir, f, refract) = if s.medium {
                            self.water_bounce(&s, in_water, &mut rng)
                        } else {
                            self.bounce(&s, inside, &mut rng)
                        };
                        for (w, fk) in weight.iter_mut().zip(f) {
                            *w *= fk * amount / ps * vis;
                        }
                        (dir, refract, false)
                    } else {
                        let (u1, u2) = (rng.next_f64(), rng.next_f64());
                        let keep =
                            (1.0 - s.trans * glass).max(0.0) * (1.0 - own.unwrap_or(0.0)).max(0.0);
                        for (w, bk) in weight.iter_mut().zip(s.base) {
                            *w *= bk * keep / (1.0 - ps) * vis;
                        }
                        (cosine_dir(s.n, u1, u2), false, true)
                    }
                } else {
                    let (dir, f, refract) = if s.medium {
                        self.water_bounce(&s, in_water, &mut rng)
                    } else {
                        self.bounce(&s, inside, &mut rng)
                    };
                    for (w, fk) in weight.iter_mut().zip(f) {
                        *w *= fk * amount * vis;
                    }
                    (dir, refract, false)
                };
                if path && b >= 2 {
                    let q = weight[0].max(weight[1]).max(weight[2]).clamp(0.05, 1.0);
                    if rng.next_f64() > q {
                        break;
                    }
                    weight = weight.map(|w| w / q);
                }
                if weight.iter().all(|w| *w < 1e-4) {
                    break;
                }
                // Refracted rays start on the far side of the surface, reflected ones at the
                // shading point. Both are marched as a continuation of the path, so the surface
                // threshold keeps growing with the distance travelled.
                let start = if refract { s.hit - s.n * s.eps } else { s.pos };
                let crossed = refract && s.medium;
                if crossed {
                    // Into or out of the water: the other side's surface is the solid now (the
                    // march first leaves the surface it starts on).
                    in_water = !in_water;
                    ev.water_mode = if in_water {
                        crate::fractal::WATER_INSIDE
                    } else {
                        crate::fractal::WATER_SOLID
                    };
                } else if refract {
                    inside = !inside;
                    ev.flip = inside;
                }
                let c0 = &sc.camera;
                let syr = (2.0 * dir.dot(c0.up).clamp(-1.0, 1.0).asin() / c0.fov.to_radians())
                    .clamp(-1.0, 1.0);
                let sxr = (dir.dot(c0.right).atan2(dir.dot(c0.forward))
                    / (fr.tan_half * fr.aspect).atan())
                .clamp(-1.0, 1.0);
                // Sky reach: diffuse rays beyond it see the open sky (path_reach).
                let reach = if diffuse && sc.lighting.path_reach > 0.0 {
                    (sc.lighting.path_reach * s.t).min(sc.march.max_distance)
                } else {
                    sc.march.max_distance
                };
                let seg = Seg {
                    o: start - dir * s.t,
                    d: dir,
                    t0: s.t,
                    max_t: s.t + reach,
                    t_base: s.t,
                    sx: sxr,
                    sy: syr,
                    inside,
                    glass: if b + 1 < max_b { glass } else { 0.0 },
                    env: path,
                    water: in_water,
                    leave: crossed,
                };
                let tr = self.trace(ev, seg, &mut rng);
                if inside {
                    // Absorbed by the color where the ray entered; light scattered on the way.
                    let len = tr.surface.map_or(sc.march.max_distance, |e| e.t - s.t);
                    let ab = s
                        .base
                        .map(|v| (len * m.absorption * v.max(1e-30).log2()).exp2());
                    let sc_amt =
                        (1.0 - (0.3 * ab[0] + 0.59 * ab[1] + 0.11 * ab[2])) * m.scattering / 330.0;
                    if sc_amt > 0.0 {
                        let end = tr.surface.map_or(start + dir * len, |e| e.hit);
                        let light = self.light_sum(start, end);
                        for k in 0..3 {
                            c[k] += light[k] * s.base[k] * weight[k] * (ab[k] + 1.0) * 0.5 * sc_amt;
                        }
                    }
                    for (w, a) in weight.iter_mut().zip(ab) {
                        *w *= a;
                    }
                }
                let mut add: [f64; 3] = std::array::from_fn(|k| weight[k] * tr.color[k]);
                let limit = sc.lighting.path_clamp;
                let y = 0.2126 * add[0] + 0.7152 * add[1] + 0.0722 * add[2];
                if path && limit > 0.0 && y > limit {
                    add = add.map(|v| v * limit / y);
                }
                for k in 0..3 {
                    c[k] += add[k];
                }
                surf = tr.surface;
            }
            ev.flip = false;
        }
        ev.water_mode = crate::fractal::WATER_SOLID;
        let (depth, hit) = first.surface.map_or((0.0, 0.0), |s| (s.t, 1.0));
        let sky = sc
            .lighting
            .sky_color
            .map(|v| v as f64 * sc.lighting.ambient);
        let color = [0, 1, 2].map(|k| c[k] * line + glint * sky[k]);
        Sample {
            color,
            albedo: first.albedo,
            normal: first.normal,
            depth,
            hit,
        }
    }

    /// Direction of the path after surface `s` (`inside`: the ray travels inside glass), the
    /// factor of the path weight and whether the ray was refracted. Mirrors CalcSR.CalcRay:
    /// Fresnel reflectance and total internal reflection.
    fn bounce(&self, s: &Surface, inside: bool, rng: &mut Rng) -> (V3, [f64; 3], bool) {
        let m = &self.scene.material;
        // Rough surfaces: reflect and refract on a random micro facet (GGX); facets facing away
        // from the ray fall back to the surface normal.
        let gloss = m.gloss.clamp(0.0, 1.0);
        let n = if gloss > 0.0 {
            let (u1, u2) = (rng.next_f64(), rng.next_f64());
            let f = ggx_normal(s.n, gloss * gloss, u1, u2);
            if f.dot(s.dir) < 0.0 { f } else { s.n }
        } else {
            s.n
        };
        let mut reflect = s.dir - n * (2.0 * s.dir.dot(n));
        // Below the surface: mirrored back above it.
        if reflect.dot(s.n) < 0.0 {
            reflect = reflect - s.n * (2.0 * reflect.dot(s.n));
        }
        let s = &Surface { n, ..*s };
        let a = s.trans;
        if !m.transmission || a <= 0.0 {
            return (reflect, s.spec, false);
        }
        let eta = if inside {
            m.refraction_index
        } else {
            1.0 / m.refraction_index
        };
        let ci = -s.dir.dot(s.n);
        let k = 1.0 - eta * eta * (1.0 - ci * ci);
        let smax = s.spec[0].max(s.spec[1]).max(s.spec[2]);
        if k <= 0.0 {
            // Total internal reflection.
            let g = 1.0 - a + a * a / (smax + 0.01);
            return (reflect, s.spec.map(|v| v * g), false);
        }
        let ct = k.sqrt();
        let t = (s.dir * eta + s.n * (eta * ci - ct)).normalize();
        let ci = ci.abs();
        let sq = |x: f64| x * x;
        let fr = if ct > 1e-16 {
            (sq((ci - eta * ct) / (ci + eta * ct)) + sq((ct - eta * ci) / (ct + eta * ci))) * 0.5
        } else {
            ci
        };
        let wt = ((1.0 - fr * smax) * a).max(0.0);
        let wr = s.spec.map(|v| v * (fr + (1.0 - fr) * (1.0 - a)));
        let lr = (wr[0] + wr[1] + wr[2]) / 3.0;
        if wt + lr <= 0.0 {
            return (reflect, [0.0; 3], false);
        }
        let p = wt / (wt + lr);
        if rng.next_f64() < p {
            (t, [wt / p; 3], true)
        } else {
            (reflect, wr.map(|v| v / (1.0 - p)), false)
        }
    }

    /// Direction after the surface of the water medium `s` (`in_water`: the ray comes from
    /// inside), the factor of the path weight relative to the surface's own amount (reflection
    /// plus passing share) and whether the ray passes through: one of both picked by its share
    /// (march.wgsl `water_bounce`).
    fn water_bounce(&self, s: &Surface, in_water: bool, rng: &mut Rng) -> (V3, [f64; 3], bool) {
        let reflect = s.dir - s.n * (2.0 * s.dir.dot(s.n));
        let total = s.mirror.unwrap_or(0.0) + s.see;
        if total <= 0.0 {
            return (reflect, [0.0; 3], false);
        }
        let ior = self.medium.as_ref().map_or(1.33, |m| m.ior);
        if s.see > 0.0 && rng.next_f64() * total < s.see {
            let eta = if in_water { ior } else { 1.0 / ior };
            let ci = -s.dir.dot(s.n);
            let k = 1.0 - eta * eta * (1.0 - ci * ci);
            if k > 0.0 {
                return (
                    (s.dir * eta + s.n * (eta * ci - k.sqrt())).normalize(),
                    [1.0; 3],
                    true,
                );
            }
        }
        (reflect, s.spec, false)
    }

    /// Light reaching the segment `a`..`b` (Mandelbulb3D's AddLight): point lights by their
    /// squared distance to it.
    fn light_sum(&self, a: V3, b: V3) -> [f64; 3] {
        let mut sum = [0.0; 3];
        let ab = b - a;
        let l2 = ab.dot(ab).max(1e-30);
        for li in &self.frame.lights {
            let w = match li.point {
                Some(lp) => {
                    let s = ((lp - a).dot(ab) / l2).clamp(0.0, 1.0);
                    let v = lp - (a + ab * s);
                    1.0 / v.dot(v).max(1e-12)
                }
                None => 1.0,
            };
            for (s, c) in sum.iter_mut().zip(li.color) {
                *s += c * w;
            }
        }
        sum
    }

    /// Traces one part of a path: its color and the surface it hit.
    fn trace(&self, ev: &mut Evaluator, seg: Seg, rng: &mut Rng) -> Traced {
        let Seg {
            o,
            d,
            t0,
            max_t,
            t_base,
            sx,
            sy,
            inside,
            glass,
            env,
            water,
            leave,
        } = seg;
        let path = sc_path(self.scene);
        let sc = self.scene;
        let fr = &self.frame;
        // Glow and steam: the light of emissive parts scattered near their surfaces along the
        // ray. One point is picked in proportion to the weight (falloff from the surface per
        // length, for the steam times its noise density); a random ray from it toward the
        // nearest surface (cosine weighted around the falling distance) finds the emitted light
        // of that surface, so glow and steam take the color of the glowing parts themselves.
        let steam_on =
            self.emissive && (sc.material.steam > 0.0 || sc.material.emission_glow > 0.0);
        // Fractal haze along the ray (not inside glass).
        let haze_on = sc.fog.haze > 0.0 && !inside;
        let mut pick = SteamPick {
            steam: steam_on,
            seed: if steam_on {
                (rng.next_f64() * 16_777_216.0) as u32
            } else {
                0
            },
            haze: haze_on,
            haze_keep: 1.0,
            ..SteamPick::default()
        };
        // Water spray along rays in the air (one random number for the sample jitter).
        let spray_on = self.prog.spray.is_some() && !inside && !water;
        if spray_on {
            pick = SteamPick {
                spray: true,
                spray_jitter: rng.next_f64(),
                spray_keep: 1.0,
                ..pick
            };
        }
        let camera = t_base <= 0.0 && !inside;
        let leave = if leave { LEAVE_STEPS } else { 0 };
        let (hit, _, steps) = self.march_ex(
            ev,
            o,
            d,
            t0,
            max_t,
            sc.march.max_steps,
            true,
            (steam_on || haze_on || spray_on).then_some(&mut pick),
            camera,
            leave,
        );
        // Grazing rays over the open sea run out of steps long before the horizon: they meet
        // the sea's mean plane instead (march.wgsl the same).
        let hit = hit.or_else(|| {
            if inside || water {
                None
            } else {
                self.sea_hit(o, d, t0)
            }
        });
        let mut halo = [0.0; 3];
        if steam_on {
            let (u1, u2) = (rng.next_f64(), rng.next_f64());
            if pick.w > 0.0 {
                // Toward the surface: around the falling distance (tetrahedron differences).
                let hh = pick.rs * 0.05;
                let mut g = V3::ZERO;
                for k in STEAM_TETRA {
                    let kv = v3(k[0], k[1], k[2]);
                    g += kv * ev.orbit(pick.pos + kv * hh, self.eps_at(pick.t) * 0.5).de;
                }
                let n = if g.length() > 0.0 { -g.normalize() } else { -d };
                let dir = cosine_dir(n, u1, u2);
                if let Some(h) = self.march_rough(ev, pick.pos, dir, 0.0, 8.0 * pick.rs, 64) {
                    let e = self.emission_at(&h.orbit, h.pos, h.eps, pick.t + h.t);
                    let f = pick.w
                        * if pick.fall {
                            (-h.t / pick.rs).exp()
                        } else {
                            1.0
                        };
                    for k in 0..3 {
                        halo[k] += e[k] * f;
                    }
                }
            }
        }
        let glow_dist = t_base + hit.as_ref().map_or(max_t, |h| h.t);
        let (glow, glow_mix) = sc.fog.glow_at(steps, sc.march.max_steps as f64, glow_dist);
        let grad = self.background(d, sy);
        let bg = if env {
            self.environment(d)
        } else {
            self.background_image(d, sx, sy).unwrap_or(grad)
        };
        // The sky's fog is its air without the sun disk and stars (else the sun shines through).
        let fog_col = match (sc.fog.from_background, sc.background.mode) {
            (true, BackgroundMode::Sky) => crate::sky::air(&self.sky, d),
            (true, _) => grad,
            _ => sc.fog.color.map(|x| x as f64),
        };
        let (near, far) = (super::start_distance(sc), sc.march.max_distance);
        let albedo: [f64; 3];
        let mut normal = V3::ZERO;
        let mut surface = None;
        let mut c = match &hit {
            None => {
                // Inside glass there is no fog (CalcOpenAir); in the water no background either.
                let f = if inside || water {
                    0.0
                } else {
                    sc.fog.amount(far, near, far)
                };
                let bg = if water { [0.0; 3] } else { bg };
                // The fog can lie on top of a background image instead of covering it.
                let cover = if sc.background.image_fog_add && self.bg_image.is_some() {
                    0.0
                } else {
                    1.0
                };
                let c =
                    [0, 1, 2].map(|k| bg[k] * (1.0 - f.max(0.0) * cover) + fog_col[k] * f.max(0.0));
                albedo = c.map(|v| v.clamp(0.0, 1.0));
                c
            }
            Some(h) => {
                let (n, rough) = self.normal_rough(ev, h.pos, h.eps, h.t);
                // Mandelbulb3D's color on iteration: the colors from another point of the orbit.
                let recolored = ev
                    .color_orbit(h.pos, &h.orbit)
                    .map(|orbit| Hit { orbit, ..*h });
                let h = recolored.as_ref().unwrap_or(h);
                let n = if n.dot(d) > 0.0 { -n } else { n };
                let (n, far_up, far_down) = self.water_far(&h.orbit, h.pos, n, d, h.eps, water);
                // Roughness dulls the highlights toward 1/p (Phong p ~ shininess / 4) and
                // softens the diffuse curves (PaintThread.CalcPixelColor2).
                let rr = rough * sc.lighting.roughness;
                let cv = self.color_value(h, n);
                let main = h.orbit.object == 0;
                let mat = self.material_of(&h.orbit);
                // 3D models: their colors, specular and bump maps.
                let (base, spec_col, trans, emis, n_model, model_emis) =
                    match self.interior_colors(h, n, h.t).filter(|_| main) {
                        Some((b, s)) => (b, s, 0.0, 0.0, n, [0.0; 3]),
                        None => {
                            let (b, s, tr, e) = self.gradient(mat, cv, h.t);
                            let (b, sf, nm, me) = self.model_surface(h, mat, b, n);
                            (b, s.map(|c| c * sf), tr, e, nm, me)
                        }
                    };
                let (lay, n_bump) = self.apply_layers(mat, h, n_model, cv, base, emis);
                let (base, emis, spec_col) = (lay.base, lay.emis, spec_col.map(|c| c * lay.spec));
                // Roughness layers.
                let rr = rr * lay.rough_keep + lay.rough_add;
                let spec_rough =
                    1.0 + (2.0 * rr).min(1.0) * (4.0 / sc.lighting.shininess.max(1.0) - 1.0);
                // Color maps belong to the main fractal; their bright parts can shine.
                let (base, emis) = if main {
                    let (b, lum) = self.map_color(h, n, cv, base, rr);
                    (b, emis + lum * sc.material.color_map.emission)
                } else {
                    (base, emis)
                };
                // Shimmer: the emitted light flickers over the surface (and in time).
                let emis = if emis > 0.0 {
                    emis * super::shimmer(&sc.material, h.pos)
                } else {
                    emis
                };
                // Water: foam on the crests, and its own (Fresnel) reflection.
                let (base, mirror, see, medium) = match self
                    .water
                    .then(|| self.water_at(&h.orbit, h.pos, -d.dot(n), base, water))
                    .flatten()
                {
                    Some((color, refl, see, medium)) => (color, Some(refl), see, medium),
                    None => (base, None, 0.0, false),
                };
                // The medium's surface is no glass.
                let trans = if medium { 0.0 } else { trans };
                // Water glints: a far sharper sun highlight than the scene's shininess.
                let shininess = if mirror.is_some() {
                    sc.lighting.shininess.max(WATER_SHININESS)
                } else {
                    sc.lighting.shininess
                };
                // Weather: wet and snow-covered surfaces, rain rings on the water.
                let (base, spec_col, spec_rough, emis, n_bump) = self.weather_surface(
                    h.pos,
                    n,
                    n_bump,
                    base,
                    spec_col,
                    spec_rough,
                    emis,
                    mirror.is_some(),
                );
                // Shading point just off the surface; inside rendering puts the surface one
                // threshold into the solid, so it needs a larger offset.
                let p = h.pos + n * (h.eps * if ev.inside() { 4.0 } else { 1.5 }) + far_up;
                // Path tracing: the bounces bring the ambient and emitted light.
                let (ao, emitted) = if path {
                    (1.0, [0.0; 3])
                } else {
                    self.ambient_occlusion(ev, p, n, h.t, rng)
                };
                // Lighting uses the bumped normal.
                let n = n_bump;
                let l = &sc.lighting;
                let hemi = n.dot(fr.ambient_up) * 0.5 + 0.5;
                let amb = match self
                    .background_ambient(n)
                    .filter(|_| l.ambient_from_background)
                {
                    // The image light blends into the fog color by the fog at infinity
                    // (PaintThread: bUseSmallBGpicForAmb).
                    Some(a) => {
                        let fi = sc.fog.amount(far, near, far).clamp(0.0, 1.0);
                        let keep = if sc.background.image_fog_add {
                            1.0
                        } else {
                            1.0 - fi
                        };
                        [0, 1, 2].map(|k| a[k] * keep + fog_col[k] * fi)
                    }
                    None => {
                        let mix = [0, 1, 2].map(|k| {
                            l.ground_color[k] as f64
                                + (l.sky_color[k] - l.ground_color[k]) as f64 * hemi
                        });
                        // The sky's environment from the direction of the normal.
                        match &self.env {
                            Some(env) => {
                                let e = crate::sky_env::irradiance(env, n);
                                [0, 1, 2].map(|k| mix[k] + e[k])
                            }
                            None => mix,
                        }
                    }
                };
                let ambient = if path { 0.0 } else { l.ambient };
                // Under the water: less light from above with depth, red first.
                let wet = self
                    .medium
                    .as_ref()
                    .map(|m| (m, self.water_depth(p)))
                    .filter(|w| w.1 > 0.0);
                let amb_keep =
                    wet.map_or([1.0; 3], |(m, depth)| m.fade.map(|f| (-f * depth).exp()));
                let mut diffuse =
                    [0, 1, 2].map(|k| amb[k] * ambient * ao * amb_keep[k] + emitted[k]);
                let mut spec = [0.0; 3];
                for (li_index, li) in fr.lights.iter().enumerate() {
                    // Direction, falloff and shadow length; area and line lights at a random
                    // point of the light.
                    let (r1, r2) = if li.sampled() {
                        (rng.next_f64(), rng.next_f64())
                    } else {
                        (0.5, 0.5)
                    };
                    let (ldir, atten, max_t) = li.sample(p, r1, r2, sc.march.max_distance);
                    if atten <= 0.0 {
                        continue;
                    }
                    let ndl = n.dot(ldir);
                    let mut df = li.diffuse.apply(ndl);
                    if rr > 0.0 {
                        df += (super::rough_diffuse(li.diffuse.index() as usize, ndl) - df) * rr;
                    }
                    // Back faces: only wrapping curves reach them, and not through shadows.
                    if df <= 0.0 || (ndl <= 0.0 && li.shadows) {
                        continue;
                    }
                    let mut sh = if li.shadows {
                        self.soft_shadow(ev, p, ldir, h.eps, li.softness, max_t, h.t)
                    } else {
                        [1.0; 3]
                    };
                    if li_index == 0 {
                        let cs = self.cloud_shadow(p, ldir);
                        sh = sh.map(|v| v * cs);
                    }
                    if let Some((m, depth)) = wet {
                        let pass = self.water_light(m, li_index, depth, ldir, max_t);
                        // Caustics: light from above the water, focused by the waves.
                        let mut caustic = 1.0;
                        if m.caustics > 0.0 {
                            let (jx, jy) = (rng.next_f64() - 0.5, rng.next_f64() - 0.5);
                            if !m.wet_lights.get(li_index).copied().unwrap_or(false) {
                                caustic = m.caustic(self.prog, p, ldir, jx, jy, 0.0);
                            }
                        }
                        sh = [0, 1, 2].map(|k| sh[k] * pass[k] * caustic);
                    }
                    if sh[0].max(sh[1]).max(sh[2]) <= 0.0 {
                        continue;
                    }
                    let w = atten * (1.0 - li.occlusion * (1.0 - ao));
                    let hv = (ldir - d).normalize();
                    let s = if ndl > 0.0 {
                        n.dot(hv).max(0.0).powf(shininess)
                            * li.specular
                            * sc.material.specular
                            * (shininess + 8.0)
                            / 25.0
                            * spec_rough
                    } else {
                        0.0
                    };
                    for k in 0..3 {
                        diffuse[k] += li.color[k] * df * w * sh[k];
                        spec[k] += li.color[k] * s * w * sh[k];
                    }
                }
                // What the reflection takes (water) and what passes into or out of the water
                // medium does not reach the surface color.
                let keep =
                    (1.0 - trans * glass).max(0.0) * (1.0 - mirror.unwrap_or(0.0) - see).max(0.0);
                // Emissive colors shine by themselves.
                let lit = [0, 1, 2].map(|k| {
                    base[k] * (diffuse[k] * keep + emis) + spec[k] * spec_col[k] + model_emis[k]
                });
                let f = if inside || water {
                    0.0
                } else {
                    sc.fog.amount(h.t - t_base, near, far)
                };
                albedo = [0, 1, 2]
                    .map(|k| (base[k] * (1.0 - f) + fog_col[k] * f.max(0.0)).clamp(0.0, 1.0));
                normal = n;
                surface = Some(Surface {
                    pos: p,
                    hit: h.pos + far_down,
                    eps: h.eps,
                    n,
                    dir: d,
                    t: h.t,
                    spec: spec_col,
                    base,
                    trans,
                    fog: f,
                    mirror,
                    see,
                    medium,
                });
                [0, 1, 2].map(|k| lit[k] * (1.0 - f) + fog_col[k] * f.max(0.0))
            }
        };
        // Glow and steam of the emissive colors the ray passed (strengths included).
        for k in 0..3 {
            c[k] += halo[k];
        }
        // In the water: faded by the way through it, plus the water's own light.
        let mut albedo = albedo;
        let medium = self.medium.as_ref().filter(|_| water);
        if let Some(m) = medium {
            let len = hit.as_ref().map_or(far, |h| h.t - t_base);
            let (keep, add) = self.medium_path(m, o + d * t_base, d, len);
            for k in 0..3 {
                c[k] = c[k] * keep[k] + add[k];
                albedo[k] = albedo[k] * keep[k] + (1.0 - keep[k]) * m.color[k].clamp(0.0, 1.0);
            }
            self.water_drops(m, o + d * t_base, d, len, &mut c);
        }
        // Light scattered by the fog, or in the water the light rays: one random light, one
        // point along the ray (fog: positional lights by equiangular sampling around the
        // light, which keeps the haze near it smooth, directional lights in proportion to the
        // fog added there; water: by the mean fading), lit through a shadow ray (one shadow
        // call for both: compile time).
        let scatter_on = if water {
            medium.is_some_and(|m| m.rays > 0.0)
        } else {
            !inside && sc.fog.scatter > 0.0
        };
        if scatter_on && !fr.lights.is_empty() {
            let (ut, ul, r1, r2) = (
                rng.next_f64(),
                rng.next_f64(),
                rng.next_f64(),
                rng.next_f64(),
            );
            let end = hit.as_ref().map_or(far, |h| h.t - t_base);
            let count = fr.lights.len();
            let i = ((ul * count as f64) as usize).min(count - 1);
            let li = &fr.lights[i];
            let start = o + d * t_base;
            let sample = match medium {
                Some(m) => water_ray_distance(m, end, ut),
                None => {
                    let a = sc.fog.amount(0.0, near, far).clamp(0.0, 1.0);
                    let b = sc.fog.amount(end, near, far).clamp(0.0, 1.0);
                    match li.point {
                        _ if b - a <= 1e-6 => None,
                        Some(p0) => {
                            let center = match li.shape {
                                super::LightShape::Line { end } => p0 + (end - p0) * 0.5,
                                _ => p0,
                            };
                            let delta = (center - start).dot(d);
                            let dist = (center - start - d * delta).length().max(1e-6 * end);
                            let (ta, tb) = ((-delta / dist).atan(), ((end - delta) / dist).atan());
                            let s = delta + dist * (ta + ut * (tb - ta)).tan();
                            let pdf = dist
                                / ((tb - ta).max(1e-12)
                                    * (dist * dist + (s - delta) * (s - delta)));
                            Some((s.clamp(0.0, end), sc.fog.density_at(s, near, far) / pdf))
                        }
                        None => {
                            Some((sc.fog.distance_for(a + ut * (b - a), near, far, end), b - a))
                        }
                    }
                }
            };
            if let Some((s, amount)) = sample {
                let x = start + d * s;
                let (r1, r2) = if li.sampled() { (r1, r2) } else { (0.5, 0.5) };
                let (ldir, atten, max_l) = li.sample(x, r1, r2, sc.march.max_distance);
                let tint = match medium {
                    Some(m) => self.water_ray_tint(m, i, x, s, ldir, max_l, d),
                    None => [sc.fog.scatter_phase(ldir.dot(d)) * sc.fog.scatter; 3],
                };
                if atten > 0.0 && tint[0].max(tint[1]).max(tint[2]) > 0.0 {
                    let sh = if li.shadows {
                        self.soft_shadow(
                            ev,
                            x,
                            ldir,
                            self.eps_at(t_base + s),
                            li.softness,
                            max_l,
                            t_base + s,
                        )
                    } else {
                        [1.0; 3]
                    };
                    let sh = if i == 0 {
                        sh.map(|v| v * self.cloud_shadow(x, ldir))
                    } else {
                        sh
                    };
                    let w = atten * amount * count as f64;
                    for k in 0..3 {
                        c[k] += li.color[k] * w * tint[k] * sh[k];
                    }
                }
            }
        }
        // Clouds between the ray's start and what it hit (or the sky): one random number for
        // the step offset, only with clouds (march.wgsl the same).
        // Lightning bolts: the parts above the cloud base glow behind the clouds, the rest in
        // front of them (march.wgsl the same).
        let open_air = !inside && !water;
        let bolt = match self
            .storm
            .as_ref()
            .filter(|f| open_air && !f.chunks.is_empty())
        {
            Some(f) => crate::storm::glow(
                f,
                o + d * t_base,
                d,
                hit.as_ref().map_or(f64::MAX, |h| h.t - t_base),
                fr.pixel_angle,
            ),
            None => ([0.0; 3], [0.0; 3]),
        };
        for (ck, b) in c.iter_mut().zip(bolt.1) {
            *ck += b;
        }
        if let Some(cf) = self.clouds.as_ref().filter(|_| open_air) {
            let jitter = rng.next_f64();
            let end = hit.as_ref().map_or(f64::MAX, |h| h.t - t_base);
            let flash = self.storm.as_ref().map_or(&[][..], |f| &f.cloud_lights[..]);
            let (keep, add) = crate::clouds::march(
                cf,
                o + d * t_base,
                d,
                end,
                jitter,
                crate::sky::air(&self.sky, d),
                flash,
            );
            for k in 0..3 {
                c[k] = c[k] * keep + add[k];
                albedo[k] = albedo[k] * keep
                    + (1.0 - keep) * (add[k] / (1.0 - keep).max(1e-9)).clamp(0.0, 1.0);
            }
        }
        for (ck, b) in c.iter_mut().zip(bolt.0) {
            *ck += b;
        }
        // Weather in front of what the ray saw: the precipitation's haze beyond the reach, the
        // mist, the particles (no random numbers; march.wgsl the same).
        if let Some(wf) = self.weather.as_ref().filter(|_| open_air) {
            let (start, end) = (
                o + d * t_base,
                hit.as_ref().map_or(f64::MAX, |h| h.t - t_base),
            );
            for (keep, add) in [
                crate::weather::haze(wf, start, d, end),
                crate::weather::mist(wf, start, d, end),
                crate::weather::particles(wf, start, d, end, fr.pixel_angle),
            ] {
                for k in 0..3 {
                    c[k] = c[k] * keep + add[k];
                    albedo[k] = albedo[k] * keep
                        + (1.0 - keep) * (add[k] / (1.0 - keep).max(1e-9)).clamp(0.0, 1.0);
                }
            }
        }
        // The fractal haze in front of everything the ray saw.
        if haze_on {
            let keep = pick.haze_keep;
            for k in 0..3 {
                c[k] = c[k] * keep + pick.haze_light[k];
                albedo[k] = albedo[k] * keep
                    + (1.0 - keep) * (pick.haze_light[k] / (1.0 - keep).max(1e-9)).clamp(0.0, 1.0);
            }
        }
        // The water spray in front of what the ray saw.
        if spray_on && pick.spray_keep < 1.0 {
            // The light's part through one shadow ray from the spray's mean distance (march.wgsl:
            // a second pass of the fog scattering block, which has the shadow call).
            let sh = self.spray_shadow(ev, o, d, pick.spray_tw / pick.spray_w.max(1e-30));
            let keep = pick.spray_keep;
            for k in 0..3 {
                c[k] = c[k] * keep + pick.spray_light[k] + pick.spray_sun[k] * sh[k];
                albedo[k] = albedo[k] * keep + (1.0 - keep) * SPRAY_ALBEDO;
            }
        }
        if inside {
            // Inside glass: no glow and no visible lights.
            return Traced {
                color: c,
                albedo,
                normal,
                surface,
            };
        }
        let g1 = sc.fog.glow_color;
        let g2 = sc.fog.glow_color2;
        let glow_col = [0, 1, 2].map(|k| g1[k] as f64 + (g2[k] as f64 - g1[k] as f64) * glow_mix);
        if sc.fog.glow_blend {
            let g = glow.clamp(0.0, 1.0);
            for (k, ck) in c.iter_mut().enumerate() {
                *ck = *ck * (1.0 - g) + glow_col[k] * g;
            }
        } else {
            for (k, ck) in c.iter_mut().enumerate() {
                *ck += glow_col[k] * glow;
            }
        }
        // Visible light sources (seen from where this ray part starts; not through the water).
        let hit_t = hit.as_ref().map(|h| h.t - t_base);
        let from = o + d * t_base;
        for li in fr.lights.iter().filter(|_| !water) {
            if let Some(g) = &li.glow
                && let Some((add, keep, fl)) =
                    super::light_glow(li, g, from, d, hit_t, &sc.fog, near, far)
            {
                for k in 0..3 {
                    c[k] = c[k] * keep + fog_col[k] * fl * (1.0 - keep) + add[k];
                }
            }
        }
        Traced {
            color: c,
            albedo,
            normal,
            surface,
        }
    }
}

/// A loaded color map: image, rotation matrix (normal mode), average color.
pub type ColorMapData = (std::sync::Arc<crate::maps::Map>, [[f64; 3]; 3], [f64; 3]);

/// What [`Shader::trace`] found.
struct Traced {
    color: [f64; 3],
    albedo: [f64; 3],
    normal: V3,
    surface: Option<Surface>,
}

/// One part of a light path: from `o` along `d`, distances `t0`..`max_t`; fog, glow and
/// visible lights measure from `t_base`; `sx`, `sy` are the screen position of the direction
/// for the background. `inside`: the ray travels inside glass. `glass`: the light amount that scales the
/// diffuse light down by the transparency (0: none).
#[derive(Clone, Copy)]
struct Seg {
    o: V3,
    d: V3,
    t0: f64,
    max_t: f64,
    t_base: f64,
    sx: f64,
    sy: f64,
    inside: bool,
    glass: f64,
    /// Path tracing bounce: a miss sees the environment light instead of the background.
    env: bool,
    /// The ray travels in the water medium.
    water: bool,
    /// The ray starts on the water medium's surface it just passed through.
    leave: bool,
}

/// A surface hit, as far as a reflection or refraction needs it.
#[derive(Clone, Copy)]
struct Surface {
    /// Shading point (just off the surface, on the side of the ray).
    pos: V3,
    /// Hit point and its surface threshold.
    hit: V3,
    eps: f64,
    /// Normal, facing the ray.
    n: V3,
    /// Direction of the ray that hit it.
    dir: V3,
    /// Path length to the hit.
    t: f64,
    /// Highlight color (reflectance).
    spec: [f64; 3],
    /// Surface color (absorption inside glass) and transparency.
    base: [f64; 3],
    trans: f64,
    /// Fog amount at the hit.
    fog: f64,
    /// The surface's own reflection (water), instead of the material's reflection amount.
    mirror: Option<f64>,
    /// Share passing through the surface of the water medium (0: none) and whether this is
    /// that surface.
    see: f64,
    medium: bool,
}

/// One pixel sample: radiance and the denoiser's helper values (albedo, world normal).
pub struct Sample {
    pub color: [f64; 3],
    pub albedo: [f64; 3],
    pub normal: V3,
    /// Distance of the first hit from the camera (0 for misses) and whether there is one (0..1;
    /// anaglyphs average both eyes).
    pub depth: f64,
    pub hit: f64,
}

/// Light left by the occlusion `occ` (0..1) at `strength`: linear up to 1, above 1 it bends
/// toward the square like Mandelbulb3D's ambient shadow amplitude.
pub fn ao_curve(occ: f64, strength: f64) -> f64 {
    if strength <= 1.0 {
        1.0 - strength * occ
    } else {
        let d = 1.0 - occ;
        (d + (strength - 1.0) * (d * d - d)).max(0.0)
    }
}

/// Cosine-weighted direction in the hemisphere around `n`.
pub fn cosine_dir(n: V3, u1: f64, u2: f64) -> V3 {
    let a = if n.z.abs() < 0.999 {
        v3(0.0, 0.0, 1.0)
    } else {
        v3(1.0, 0.0, 0.0)
    };
    let t = a.cross(n).normalize();
    let b = n.cross(t);
    let r = u1.sqrt();
    let phi = u2 * std::f64::consts::TAU;
    (t * (r * phi.cos()) + b * (r * phi.sin()) + n * (1.0 - u1).max(0.0).sqrt()).normalize()
}

/// A random micro facet normal around `n` for the GGX roughness `alpha` (same frame as
/// [`cosine_dir`]).
pub fn ggx_normal(n: V3, alpha: f64, u1: f64, u2: f64) -> V3 {
    let a = if n.z.abs() < 0.999 {
        v3(0.0, 0.0, 1.0)
    } else {
        v3(1.0, 0.0, 0.0)
    };
    let t = a.cross(n).normalize();
    let b = n.cross(t);
    let c2 = ((1.0 - u1) / (1.0 + (alpha * alpha - 1.0) * u1)).clamp(0.0, 1.0);
    let (ct, st) = (c2.sqrt(), (1.0 - c2).sqrt());
    let phi = u2 * std::f64::consts::TAU;
    (t * (st * phi.cos()) + b * (st * phi.sin()) + n * ct).normalize()
}

/// Progressive CPU renderer: each `render_pass` adds one sample per pixel.
/// The level of detail of plants for a render of `scene` at `width` × `height`
/// (`Program::plant_lod`; GPU: renderer.rs, uniform `cover[2].w`).
pub fn plant_lod(scene: &Scene, width: u32, height: u32) -> Option<(V3, f64)> {
    let k = scene.march.plant_detail.max(0.0)
        * crate::render::Frame::new(scene, width, height).pixel_angle;
    (k > 0.0).then_some((scene.camera.position, k))
}

/// The far plants of a render of `scene` at `width` × `height` (`Program::plant_far`; GPU:
/// uniform `cover[2].z`).
pub fn plant_far(scene: &Scene, width: u32, height: u32) -> Option<(V3, f64)> {
    let k = scene.march.plant_far.max(0.0)
        * crate::render::Frame::new(scene, width, height).pixel_angle;
    (k > 0.0).then_some((scene.camera.position, k))
}

pub struct CpuRenderer {
    pub scene: Scene,
    prog: Program,
    width: u32,
    height: u32,
    accum: Vec<[f64; 3]>,
    /// Summed albedo and normal per pixel.
    aux: Vec<[f64; 8]>,
    samples: u32,
    /// Index of the first sample in the sums (network renders split the samples).
    first: u32,
    /// Renders the region at (left, top) of a full image (full width, full height): the same
    /// rays and random numbers as that image's pixels (tiled renders).
    tile: Option<[u32; 4]>,
}

impl CpuRenderer {
    pub fn new(scene: Scene, width: u32, height: u32) -> Self {
        let scene = crate::animation::still_scene(&scene).unwrap_or(scene);
        let mut prog = Program::for_scene(&scene);
        prog.plant_lod = plant_lod(&scene, width, height);
        prog.plant_far = plant_far(&scene, width, height);
        let n = (width * height) as usize;
        CpuRenderer {
            scene,
            prog,
            width,
            height,
            accum: vec![[0.0; 3]; n],
            aux: vec![[0.0; 8]; n],
            samples: 0,
            first: 0,
            tile: None,
        }
    }

    /// Starts again at sample `first` with empty sums: the next passes are samples `first`,
    /// `first + 1` … of a whole render (same random numbers), averaged by themselves.
    pub fn start_at_sample(&mut self, first: u32) {
        self.accum.iter_mut().for_each(|a| *a = [0.0; 3]);
        self.aux.iter_mut().for_each(|a| *a = [0.0; 8]);
        self.samples = first;
        self.first = first;
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Renders this renderer's size as the region at `[left, top]` of an image of
    /// `[full width, full height]` (None: the whole image). Starts again.
    pub fn set_tile(&mut self, tile: Option<[u32; 4]>) {
        self.tile = tile;
        let (w, h) = tile.map_or((self.width, self.height), |t| (t[2], t[3]));
        self.prog.plant_lod = plant_lod(&self.scene, w, h);
        self.prog.plant_far = plant_far(&self.scene, w, h);
        self.start_at_sample(0);
    }

    /// Renders the next passes with `scene` but keeps the samples so far (motion blur: the scene
    /// moves within one frame; the size stays).
    pub fn set_scene_keep(&mut self, scene: Scene) {
        let scene = crate::animation::still_scene(&scene).unwrap_or(scene);
        self.prog = Program::for_scene(&scene);
        let (w, h) = self
            .tile
            .map_or((self.width, self.height), |t| (t[2], t[3]));
        self.prog.plant_lod = plant_lod(&scene, w, h);
        self.prog.plant_far = plant_far(&scene, w, h);
        self.scene = scene;
    }

    pub fn program(&self) -> &Program {
        &self.prog
    }

    pub fn render_pass(&mut self) {
        let sc = shading_scene(&self.scene);
        let [ox, oy, fw, fh] = self.tile.unwrap_or([0, 0, self.width, self.height]);
        let shader = Shader::new(&sc, &self.prog, fw, fh);
        let (w, sample) = (self.width, self.samples);
        let prog = &self.prog;
        self.accum
            .par_chunks_mut(w as usize)
            .zip(self.aux.par_chunks_mut(w as usize))
            .enumerate()
            .for_each_init(
                || prog.evaluator(),
                |ev, (y, (row, aux_row))| {
                    for (x, (acc, aux)) in row.iter_mut().zip(aux_row.iter_mut()).enumerate() {
                        let s = shader.sample_aux(ev, x as u32 + ox, y as u32 + oy, sample);
                        let n = s.normal.to_array();
                        for k in 0..3 {
                            acc[k] += s.color[k];
                            aux[k] += s.albedo[k];
                            aux[k + 3] += n[k];
                        }
                        {
                            aux[6] += s.depth * s.hit;
                            aux[7] += s.hit;
                        }
                    }
                },
            );
        self.samples += 1;
    }

    /// The averaged image with the denoiser's helper images.
    pub fn hdr_image(&self) -> super::denoise::HdrImage {
        let n = (self.samples - self.first).max(1) as f64;
        let mut img = super::denoise::HdrImage {
            width: self.width,
            height: self.height,
            ..Default::default()
        };
        for (a, x) in self.accum.iter().zip(&self.aux) {
            img.color.extend(a.iter().map(|v| (v / n) as f32));
            img.albedo.extend(x[..3].iter().map(|v| (v / n) as f32));
            // Averaged, not renormalized: OIDN takes shorter normals where hits and misses mix.
            img.normal.extend(x[3..6].iter().map(|v| (v / n) as f32));
            img.alpha.push((x[7] / n) as f32);
            img.depth.push(if x[7] > 0.0 {
                (x[6] / x[7]) as f32
            } else {
                f32::INFINITY
            });
        }
        img
    }

    /// The image as 8-bit RGBA after post processing.
    pub fn rgba8(&self) -> Vec<u8> {
        let n = (self.samples - self.first).max(1) as f64;
        let (w, h) = (self.width as f64, self.height as f64);
        // Bloom works on the whole image (like the GPU preview, without lens flares here).
        let mut lin: Vec<f32> = self
            .accum
            .iter()
            .flat_map(|a| a.map(|v| (v / n) as f32))
            .collect();
        super::bloom::apply(&mut lin, self.width, self.height, &self.scene.post);
        super::chromatic_aberration(&mut lin, self.width, self.height, self.scene.post.chromatic);
        let mut out = Vec::with_capacity(self.accum.len() * 4);
        for (i, a) in lin.as_chunks::<3>().0.iter().enumerate() {
            let (x, y) = (
                (i as u32 % self.width) as f64,
                (i as u32 / self.width) as f64,
            );
            let c = post_process(
                a.map(|v| v as f64),
                &self.scene.post,
                (x + 0.5) / w,
                (y + 0.5) / h,
            );
            out.extend_from_slice(&[
                (c[0] * 255.0 + 0.5) as u8,
                (c[1] * 255.0 + 0.5) as u8,
                (c[2] * 255.0 + 0.5) as u8,
                255,
            ]);
        }
        out
    }
}

/// Two unit axes across the direction `d` (the lens of depth of field for projections other
/// than the perspective).
pub fn lens_axes(d: V3, cam: &crate::scene::Camera) -> (V3, V3) {
    let r = d.cross(cam.up);
    let r = if r.length() > 1e-6 {
        r.normalize()
    } else {
        cam.right
    };
    (r, r.cross(d).normalize())
}

/// Screen point (`sx`, `sy` in -1..1 over the whole image) to the camera ray with the scene's
/// projection and stereo layout.
fn screen_ray(scene: &Scene, sx: f64, sy: f64, width: u32, height: u32) -> Option<(V3, V3)> {
    let fx = (sx + 1.0) * 0.5 * width as f64;
    let fy = (1.0 - sy) * 0.5 * height as f64;
    super::view_ray(scene, fx, fy, width, height)
}

/// Distance along the ray through screen point (`sx`, `sy` in -1..1) to the surface, if any
/// (picking, focus distance, navigation speed).
pub fn pick(scene: &Scene, sx: f64, sy: f64, width: u32, height: u32) -> Option<(f64, V3)> {
    let prog = Program::for_scene(scene);
    let shader = Shader::new(scene, &prog, width, height);
    let mut ev = pick_evaluator(&prog, &shader, scene);
    let (o, d) = screen_ray(scene, sx, sy, width, height)?;
    let (hit, _, _) = shader.march(
        &mut ev,
        o,
        d,
        super::start_distance(scene),
        scene.march.max_distance,
        scene.march.max_steps,
    );
    hit.map(|h| ((h.pos - scene.camera.position).length(), h.pos))
}

/// Share (0..1) of a small disc around a light that the camera sees past the fractal: rays to
/// the light's position (`directional`: toward the direction `p`) and to points around it
/// within `radius` (in units of the view height).
pub fn light_visibility(scene: &Scene, p: V3, directional: bool, radius: f64) -> f64 {
    let prog = Program::for_scene(scene);
    let shader = Shader::new(scene, &prog, 64, 64);
    let mut ev = prog.evaluator();
    let cam = &scene.camera;
    let o = cam.position;
    let (base, dist) = if directional {
        (p.normalize(), scene.march.max_distance)
    } else {
        ((p - o).normalize(), (p - o).length())
    };
    let spread = radius * 2.0 * cam.tan_half_fov();
    let (right, up) = {
        let r = base.cross(cam.up);
        let r = if r.length() > 1e-9 {
            r.normalize()
        } else {
            cam.right
        };
        (r, r.cross(base).normalize())
    };
    let mut seen = 0;
    const N: usize = 13;
    for k in 0..N {
        let (ox, oy) = if k == 0 {
            (0.0, 0.0)
        } else {
            let ring = if k <= 6 { 0.5 } else { 1.0 };
            let a = k as f64 * std::f64::consts::TAU / 6.0 + if k > 6 { 0.5 } else { 0.0 };
            (ring * a.cos() * spread, ring * a.sin() * spread)
        };
        let d = (base + right * ox + up * oy).normalize();
        let (hit, _, _) = shader.march(
            &mut ev,
            o,
            d,
            super::start_distance(scene),
            dist,
            scene.march.max_steps,
        );
        if hit.is_none_or(|h| h.t >= dist * 0.999) {
            seen += 1;
        }
    }
    seen as f64 / N as f64
}

/// Distance along the camera's forward axis to the surface, if any (the view center of every
/// projection and stereo layout: pivots, focus distance).
pub fn pick_center(scene: &Scene) -> Option<(f64, V3)> {
    let prog = Program::for_scene(scene);
    let shader = Shader::new(scene, &prog, 256, 256);
    let mut ev = pick_evaluator(&prog, &shader, scene);
    let cam = &scene.camera;
    let (hit, _, _) = shader.march(
        &mut ev,
        cam.position,
        cam.forward,
        super::start_distance(scene),
        scene.march.max_distance,
        scene.march.max_steps,
    );
    hit.map(|h| (h.t, h.pos))
}

/// The object at screen position (`sx`, `sy`): 0 the main fractal, k the k-th composed object;
/// None where the ray hits nothing.
pub fn pick_object(scene: &Scene, sx: f64, sy: f64, width: u32, height: u32) -> Option<u32> {
    let prog = Program::for_scene(scene);
    let shader = Shader::new(scene, &prog, width, height);
    let mut ev = pick_evaluator(&prog, &shader, scene);
    let (o, d) = screen_ray(scene, sx, sy, width, height)?;
    let (hit, _, _) = shader.march(
        &mut ev,
        o,
        d,
        super::start_distance(scene),
        scene.march.max_distance,
        scene.march.max_steps,
    );
    hit.map(|h| h.orbit.object)
}

/// An evaluator for rays from the camera: under the see-through water they stop at its
/// surface from below, above it at the surface from above.
fn pick_evaluator<'a>(prog: &'a Program, shader: &Shader, scene: &Scene) -> Evaluator<'a> {
    let mut ev = prog.evaluator();
    if shader.water_depth(scene.camera.position) > 0.0 {
        ev.water_mode = crate::fractal::WATER_INSIDE;
    }
    ev
}

/// Distance estimate at the camera position (navigation speed). The see-through water does
/// not count: the camera flies into it like into air.
pub fn distance_at_camera(scene: &Scene) -> f64 {
    let prog = Program::for_scene(scene);
    let mut ev = prog.evaluator();
    ev.water_mode = crate::fractal::WATER_IGNORED;
    ev.de(scene.camera.position, 1e-6)
}

/// Time between two chances of spray hitting the camera's glass (seconds).
const SPRAY_TICK: f64 = 0.25;

/// How wet the camera's glass is at time `now` (seconds; 0 = dry, 1 = just out of the water),
/// from the camera positions before: `cam_at(t)` gives the position at time `t`. Leaving the
/// see-through water wets it fully, spray near a shore partly (by chance, every
/// `SPRAY_TICK`); it dries linearly within `WaterMedium::dry_time`. 0 without lens drops.
pub fn lens_wetness(scene: &Scene, now: f64, cam_at: &dyn Fn(f64) -> V3) -> f64 {
    let Some(m) = scene.objects.iter().find_map(|o| match &o.shape {
        crate::compose::Shape::Primitive(p) => p.medium().filter(|m| m.see_through),
        _ => None,
    }) else {
        return 0.0;
    };
    if m.lens_drops <= 0.0 || m.lens <= 0.0 {
        return 0.0;
    }
    let prog = Program::for_scene(scene);
    let Some((obj, _)) = prog.medium else {
        return 0.0;
    };
    let ob = &prog.objects[obj];
    let crate::fractal::ObjectShape::Primitive(_, a) = &ob.shape else {
        return 0.0;
    };
    let dry = m.dry_time.max(0.05);
    let depth = |p: V3| {
        let q = ob.local(p);
        (crate::compose::water_height(a, q.x, q.y, crate::compose::NO_SHORE) - q.z) * ob.size.z
    };
    // The last time the camera was under the water, looked up in steps of 1/30 s.
    let step = (1.0 / 30.0f64).min(dry / 4.0);
    let mut wet = 0.0f64;
    let steps = (dry / step).ceil() as i32;
    for k in 0..=steps {
        let age = k as f64 * step;
        if depth(cam_at(now - age)) > 0.0 {
            wet = 1.0 - age / dry;
            break;
        }
    }
    // Spray: a chance per tick by how far into the spray zone the camera was, half wet.
    if a[9] > 0.0 && a[8] > 0.0 {
        let mut ev = prog.evaluator();
        ev.water_mode = crate::fractal::WATER_IGNORED;
        let last = (now / SPRAY_TICK).floor() as i64;
        for i in 0..=(dry / SPRAY_TICK).ceil() as i64 {
            let tick = last - i;
            let age = now - tick as f64 * SPRAY_TICK;
            let left = 0.5 * (1.0 - age / dry);
            if left <= wet || age < 0.0 {
                continue;
            }
            let p = cam_at(tick as f64 * SPRAY_TICK);
            let zone = crate::compose::water_spray_zone(a, ob.local(p), ev.de(p, 1e-6) / ob.scale);
            if zone > 0.0
                && (super::hash3(tick as i32, (tick >> 31) as i32, 77) as f64) < zone * 0.5
            {
                wet = left;
            }
        }
    }
    wet.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::{Primitive, SceneObject, Shape, Transform};

    /// The bulb half in see-through water, the camera below the surface looking at it.
    fn underwater_scene() -> Scene {
        let mut s = Scene {
            objects: vec![SceneObject {
                name: "Sea".into(),
                shape: Shape::Primitive(Primitive::water()),
                transform: Transform {
                    position: v3(0.0, 0.0, 0.2),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        s.camera.position = v3(2.4, -2.6, -0.6);
        s.camera.look_at(v3(0.0, 0.0, -0.4), v3(0.0, 0.0, 1.0));
        s
    }

    #[test]
    fn camera_under_water_sees_the_fractal_through_blue_water() {
        let s = underwater_scene();
        let prog = Program::for_scene(&s);
        let sh = Shader::new(&s, &prog, 64, 36);
        let mut ev = prog.evaluator();
        assert!(sh.water_depth(s.camera.position) > 0.0);
        let center = sh.sample_aux(&mut ev, 32, 20, 0);
        assert_eq!(center.hit, 1.0, "the fractal under the water is hit");
        // Looking down into the open water: no hit, only the water's own blue-green light.
        let mut down = s.clone();
        down.camera
            .look_at(down.camera.position + v3(0.0, 0.0, -1.0), v3(0.0, 1.0, 0.0));
        let sh = Shader::new(&down, &prog, 64, 36);
        let deep = sh.sample_aux(&mut ev, 32, 18, 0);
        assert_eq!(deep.hit, 0.0);
        assert!(
            deep.color[2] > deep.color[0] * 2.0 && deep.color[1] > deep.color[0],
            "{:?}",
            deep.color
        );
        // Opaque water (not see-through) hides everything below: the camera is in the solid.
        let mut opaque = s.clone();
        if let Shape::Primitive(Primitive::Water { medium, .. }) = &mut opaque.objects[0].shape {
            medium.see_through = false;
        }
        assert!(Program::for_scene(&opaque).medium.is_none());
    }

    #[test]
    fn camera_at_the_waterline_sees_both_sides() {
        let mut s = underwater_scene();
        // Level with the surface, looking along it: the glass's top is in the air, its
        // bottom in the water, and the line in between is darkened.
        s.camera.position = v3(
            2.6,
            -2.8,
            0.2 + crate::compose::water_height(
                &Primitive::water().params(),
                2.6,
                -2.8,
                crate::compose::NO_SHORE,
            ),
        );
        s.camera
            .look_at(v3(0.0, 0.0, s.camera.position.z), v3(0.0, 0.0, 1.0));
        let prog = Program::for_scene(&s);
        let sh = Shader::new(&s, &prog, 64, 36);
        let m = sh.medium.as_ref().unwrap();
        let cam = &s.camera;
        let top = waterline_point(
            cam.position,
            cam.right,
            cam.up,
            0.0,
            1.0,
            sh.frame.aspect,
            m.lens,
        );
        let bottom = waterline_point(
            cam.position,
            cam.right,
            cam.up,
            0.0,
            -1.0,
            sh.frame.aspect,
            m.lens,
        );
        assert!(sh.water_depth(top) < 0.0 && sh.water_depth(bottom) > 0.0);
        assert!(
            waterline_shade(0.0, m.lens) < 0.5
                && (waterline_shade(m.lens, m.lens) - 1.0).abs() < 1e-6
        );
        assert_eq!(waterline_shade(0.0, 0.0), 1.0);
        // A flat glass narrows the view into the water (magnifies) by the refraction index.
        let d = (cam.forward + cam.right * 0.3).normalize();
        let t = crate::compose::refract_dir(d, -cam.forward, 1.0 / 1.33).unwrap();
        let sin = |v: V3| (1.0 - v.dot(cam.forward).powi(2)).sqrt();
        assert!((sin(d) / sin(t) - 1.33).abs() < 1e-9);
        // Lens drops: none without a share, some with, and they slide down with time.
        assert!((0..400).all(|i| lens_drop(i as f64 * 0.01 - 2.0, 0.3, 0.0, 0.0).is_none()));
        let wet = |time: f64| {
            (0..4000)
                .filter(|i| {
                    lens_drop(
                        (i % 80) as f64 * 0.025 - 1.0,
                        (i / 80) as f64 * 0.04 - 1.0,
                        time,
                        0.5,
                    )
                    .is_some()
                })
                .count()
        };
        assert!(wet(0.0) > 100);
        let at = |time: f64| {
            (0..4000)
                .map(|i| {
                    lens_drop(
                        (i % 80) as f64 * 0.025 - 1.0,
                        (i / 80) as f64 * 0.04 - 1.0,
                        time,
                        0.5,
                    )
                    .is_some()
                })
                .collect::<Vec<_>>()
        };
        assert_ne!(at(0.0), at(3.0));
    }

    #[test]
    fn water_far_below_leaves_the_fractal_alone() {
        // The camera's front glass only matters near the surface: far above it, the fractal's
        // pixels are the same with and without see-through water in the scene.
        let plain = Scene::default();
        let mut wet = plain.clone();
        wet.objects = vec![SceneObject {
            name: "Sea".into(),
            shape: Shape::Primitive(Primitive::water()),
            transform: Transform {
                position: v3(0.0, 0.0, -3.0),
                ..Default::default()
            },
            ..Default::default()
        }];
        let (pa, pb) = (Program::for_scene(&plain), Program::for_scene(&wet));
        let (sa, sb) = (
            Shader::new(&plain, &pa, 64, 36),
            Shader::new(&wet, &pb, 64, 36),
        );
        let (mut ea, mut eb) = (pa.evaluator(), pb.evaluator());
        let mut hits = 0;
        for (x, y) in [(32, 18), (28, 14), (36, 22), (30, 20), (34, 15)] {
            let (a, b) = (
                sa.sample_aux(&mut ea, x, y, 0),
                sb.sample_aux(&mut eb, x, y, 0),
            );
            if a.hit == 1.0 {
                hits += 1;
                assert_eq!(b.hit, 1.0);
                for k in 0..3 {
                    assert!(
                        (a.color[k] - b.color[k]).abs() < 1e-6,
                        "pixel {x},{y}: {:?} vs {:?}",
                        a.color,
                        b.color
                    );
                }
            }
        }
        assert!(hits >= 3);
    }

    #[test]
    fn the_camera_flies_into_see_through_water_like_into_air() {
        let s = underwater_scene();
        let dry = {
            let mut d = s.clone();
            d.objects.clear();
            distance_at_camera(&d)
        };
        // Under the water: the distance to the fractal, not "inside the solid".
        assert!((distance_at_camera(&s) - dry).abs() < 1e-9);
        // Just above the surface: the surface does not slow the camera down.
        let mut above = s.clone();
        above.camera.position = v3(2.4, -2.6, 0.2 + 0.25);
        let mut above_dry = above.clone();
        above_dry.objects.clear();
        assert!((distance_at_camera(&above) - distance_at_camera(&above_dry)).abs() < 1e-9);
        // The precision does not switch to double under the water.
        let prog = Program::for_scene(&s);
        assert!(super::super::zoom_ratio(&s, &prog, 720) > super::super::DEEP_ZOOM_RATIO);
        // Picks under the water find the fractal ahead, not the water at the camera.
        let (t, _) = pick_center(&s).expect("the fractal ahead");
        assert!(t > 0.5, "{t}");
    }

    #[test]
    fn lens_drops_come_after_leaving_the_water_and_dry_up() {
        let s = underwater_scene();
        let under = s.camera.position;
        let above = under + v3(0.0, 0.0, 2.5);
        // Surfaced at t = 10 s, drying time 5 s.
        let path = |t: f64| if t < 10.0 { under } else { above };
        let wet = |now: f64| lens_wetness(&s, now, &path);
        assert!(wet(10.0) > 0.95, "{}", wet(10.0));
        assert!((wet(12.5) - 0.5).abs() < 0.05, "{}", wet(12.5));
        assert_eq!(wet(16.0), 0.0);
        // Never under the water, far from any shore: dry.
        assert_eq!(lens_wetness(&s, 10.0, &|_| above), 0.0);
        // The drops show by the wetness, shrinking and vanishing as it falls.
        let count = |share: f64| {
            (0..4000)
                .filter(|i| {
                    lens_drop(
                        (i % 80) as f64 * 0.025 - 1.0,
                        (i / 80) as f64 * 0.04 - 1.0,
                        0.0,
                        share,
                    )
                    .is_some()
                })
                .count()
        };
        assert!(count(0.4) > count(0.2) && count(0.2) > count(0.05) && count(0.0) == 0);
        // Trails: none on fresh drops, after a while above the drops (never inside one).
        let grid = |time: f64| {
            (0..20000).map(move |i| {
                (
                    (i % 200) as f64 * 0.01 - 1.0,
                    (i / 200) as f64 * 0.02 - 1.0,
                    time,
                )
            })
        };
        assert!(grid(0.0).all(|(u, v, t)| lens_trail(u, v, t, 0.5).is_none()));
        let trails: Vec<(f64, f64)> = grid(3.0)
            .filter(|&(u, v, t)| {
                lens_trail(u, v, t, 0.5).is_some() && lens_drop(u, v, t, 0.5).is_none()
            })
            .map(|(u, v, _)| (u, v))
            .collect();
        assert!(trails.len() > 200, "{}", trails.len());
        // Below a trail point (within the trail's width) a drop follows somewhere down the
        // column: the trail lies above its drop.
        let below = trails
            .iter()
            .filter(|(u, v)| {
                (1..40).any(|k| lens_drop(*u, v - k as f64 * 0.01, 3.0, 0.5).is_some())
            })
            .count();
        assert!(below * 10 > trails.len() * 8, "{below} of {}", trails.len());
    }

    #[test]
    fn water_absorbs_red_first_and_light_fades_with_depth() {
        let m = crate::compose::WaterMedium::default();
        let e = m.extinction();
        assert!(e[0] > e[1] && e[1] > e[2], "{e:?}");
        let s = underwater_scene();
        let prog = Program::for_scene(&s);
        let sh = Shader::new(&s, &prog, 64, 36);
        let mf = sh.medium.as_ref().unwrap();
        let shallow = sh.water_light(mf, 0, 0.2, mf.up, 10.0);
        let deep = sh.water_light(mf, 0, 2.0, mf.up, 10.0);
        assert!((0..3).all(|k| deep[k] < shallow[k]));
        assert!(deep[0] / shallow[0] < deep[2] / shallow[2]);
        // Light from below the water's horizon never reaches it.
        assert_eq!(sh.water_light(mf, 0, 0.5, -mf.up, 10.0), [0.0; 3]);
        // Total internal reflection beyond the critical angle (48.75° for 1.33).
        assert_eq!(
            crate::compose::fresnel_exact((50f64).to_radians().cos(), 1.33),
            1.0
        );
        assert!(crate::compose::fresnel_exact(1.0, 1.0 / 1.33) < 0.03);
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn plumes_hold_bubbles_near_their_vents_only() {
        let mut pl = Plumes {
            spacing: 0.0,
            width: 0.1,
            sources: [[0.0; 2]; crate::compose::MAX_BUBBLE_SOURCES],
            count: 1,
        };
        pl.sources[0] = [1.0, 2.0];
        // Near the source's axis (it winds by up to 0.6 widths per axis), nothing far away.
        assert!((0..20).all(|k| pl.density(1.0, 2.0, k as f64 * 0.3) > 0.45));
        assert!(pl.density(1.5, 2.0, 0.0) < 1e-6);
        // Random vents: about 60 % of the cells hold one.
        pl.count = 0;
        pl.spacing = 1.0;
        let cells = (0..400)
            .filter(|k| {
                (0..100).any(|s| {
                    pl.density(
                        (k % 20) as f64 + (s % 10) as f64 * 0.1,
                        (k / 20) as f64 + (s / 10) as f64 * 0.1,
                        0.0,
                    ) > 0.5
                })
            })
            .count();
        assert!((150..350).contains(&cells), "{cells}");
        // The bubble grid keeps only cells in plumes.
        let g = DropKind {
            cell: 0.05,
            share: 1.0,
            r_min: 0.01,
            r_max: 0.02,
            rise: 0.0,
        };
        pl.count = 1;
        pl.spacing = 0.0;
        // Rays straight down: through the plume they meet bubbles, beside it none.
        let down = v3(0.0, 0.0, -1.0);
        let hits = |x: f64| {
            (0..64)
                .filter(|k| {
                    water_drop(
                        &g,
                        0,
                        v3(
                            x + (k % 8) as f64 * 0.004,
                            2.0 + (k / 8) as f64 * 0.004,
                            4.0,
                        ),
                        down,
                        8.0,
                        Some(&pl),
                    )
                    .is_some()
                })
                .count()
        };
        assert!(hits(1.0) > 24, "{}", hits(1.0));
        assert_eq!(hits(2.0), 0);
        // The bubbles in a plume cell never leave their sub-cells (the walk takes the first
        // cell's nearest as the nearest of all).
        for k in 0..200 {
            let cell = [20 + k % 3, 40 + k % 2, k];
            let p0 = v3(1.0, 2.0, 30.0);
            if let Some((_, ctr, r)) = plume_cell_hit(
                &g,
                &pl,
                cell,
                p0,
                (v3(
                    (cell[0] as f64 + 0.5) * 0.05,
                    (cell[1] as f64 + 0.5) * 0.05,
                    (cell[2] as f64 + 0.5) * 0.05,
                ) - p0)
                    .normalize(),
                100.0,
            ) {
                let s = 0.025;
                let sub = |v: f64| (v / s).floor();
                for (a, b) in [
                    (ctr.x - r, ctr.x + r),
                    (ctr.y - r, ctr.y + r),
                    (ctr.z - r, ctr.z + r),
                ] {
                    assert_eq!(sub(a), sub(b));
                }
            }
        }
    }

    #[test]
    fn bubble_grid_walk_finds_the_nearest_bubble() {
        let g = DropKind {
            cell: 0.64,
            share: 0.35,
            r_min: 0.028,
            r_max: 0.08,
            rise: 0.37,
        };
        let mut rng = Rng::new(3, 4, 5);
        let mut found = 0;
        for _ in 0..400 {
            let p0 = v3(
                rng.next_f64() * 4.0 - 2.0,
                rng.next_f64() * 4.0 - 2.0,
                rng.next_f64() * 4.0 - 2.0,
            );
            let d = v3(
                rng.next_f64() - 0.5,
                rng.next_f64() - 0.5,
                rng.next_f64() - 0.5,
            )
            .normalize();
            let len = 6.0;
            let walk = water_drop(&g, 0, p0, d, len, None).map(|h| h.0);
            // Brute force: every cell in the box around the ray.
            let mut best: Option<f64> = None;
            let c = g.cell;
            let e = p0 + d * len;
            for i in (p0.x.min(e.x) / c).floor() as i32 - 1..=(p0.x.max(e.x) / c).floor() as i32 + 1
            {
                for j in
                    (p0.y.min(e.y) / c).floor() as i32 - 1..=(p0.y.max(e.y) / c).floor() as i32 + 1
                {
                    for k in (p0.z.min(e.z) / c).floor() as i32 - 1
                        ..=(p0.z.max(e.z) / c).floor() as i32 + 1
                    {
                        let Some((ctr, r)) = drop_sphere(&g, 0, [i, j, k]) else {
                            continue;
                        };
                        let oc = p0 - ctr;
                        let b = oc.dot(d);
                        let q = oc - d * b;
                        let disc = r * r - q.dot(q);
                        let t = -b - disc.max(0.0).sqrt();
                        if disc > 0.0 && t > 0.0 && t < len && best.is_none_or(|bb| t < bb) {
                            best = Some(t);
                        }
                    }
                }
            }
            if best.is_some() {
                found += 1;
            }
            match (walk, best) {
                (None, None) => {}
                (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9, "{a} {b}"),
                _ => panic!("walk {walk:?} brute force {best:?}"),
            }
        }
        assert!(found > 20, "{found}");
    }
}
