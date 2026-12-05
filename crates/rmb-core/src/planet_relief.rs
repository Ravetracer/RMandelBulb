//! Fractal relief of a planet: a Julia or Mandelbrot set laid on the sphere by stereographic
//! projection (the sphere as the complex plane plus the point at infinity, so there is no seam).
//! The set's inside becomes a plateau, its filaments mountain ridges and the far outside low
//! land or sea: `2 exp(-d / width) − 1` (1 on the set, −1 far from it), with `d` the distance
//! estimate turned into radians on the sphere.
//!
//! The field is baked once per setting into a cube map of `FACE`² texels per face (plus a
//! border of `BORDER` texels so the faces blend into each other) and read with a uniform cubic
//! B-spline, on the CPU and the GPU from the same f32 values (march.wgsl `relief_*`, `maps`
//! buffer under [`RELIEF_KEY`]). The B-spline is a weighted mean of the texels, so the field
//! stays within −1..1 and its slope within the steepest step between neighbours
//! ([`ReliefMap::slope`]).
//!
//! The planet's parameters carry the setting as an id ([`id`], parameter 15); [`get`] finds the
//! setting and its map from it.

use crate::math::{V3, v3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Texels along a face's side.
pub const FACE: usize = 512;
/// Texels beyond each edge (the blend band and the spline's reach).
pub const BORDER: usize = 16;
/// Texels along a stored face's side.
pub const SIDE: usize = FACE + 2 * BORDER;
/// Key of the map in the GPU's `maps` buffer.
pub const RELIEF_KEY: u32 = 0xffff_ffd0;
/// Faces blend where a second axis reaches this share of the largest one (1 − band).
pub const BLEND: f64 = 0.04;

/// The setting of the fractal relief (part of `Primitive::Planet`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FractalRelief {
    /// Height of the fractal relief as a share of the planet's relief height (0 = off).
    pub amount: f64,
    /// The Mandelbrot set instead of a Julia set.
    pub mandelbrot: bool,
    /// The Julia set's constant.
    pub c: [f64; 2],
    /// The point of the complex plane at the relief's center (local +x on the sphere).
    pub center: [f64; 2],
    /// 1: the set's radius 2 covers a hemisphere; larger values show a smaller part of the plane.
    pub zoom: f64,
    /// How far the ridges and the coast reach from the set (share of the radius).
    pub width: f64,
    /// Most iterations (more give finer filaments).
    pub iterations: u32,
}

impl Default for FractalRelief {
    fn default() -> Self {
        FractalRelief { amount: 0.0, mandelbrot: false, c: [-0.8, 0.156], center: [0.0, 0.0], zoom: 1.0, width: 0.02, iterations: 200 }
    }
}

impl FractalRelief {
    pub fn active(&self) -> bool {
        self.amount > 0.0
    }

    /// The setting the map depends on (everything but the height).
    fn shape(&self) -> FractalRelief {
        FractalRelief { amount: 1.0, ..*self }
    }

    fn bits(&self) -> [u64; 9] {
        [self.amount.to_bits(), self.mandelbrot as u64, self.c[0].to_bits(), self.c[1].to_bits(), self.center[0].to_bits(), self.center[1].to_bits(), self.zoom.to_bits(), self.width.to_bits(), self.iterations as u64]
    }

    /// The field −1..1 in the local direction `u` (unit vector), computed directly.
    pub fn field(&self, u: V3) -> f64 {
        let den = 1.0 + u.x;
        if den < 1e-12 {
            return -1.0;
        }
        // Stereographic projection from local −x: +x is the plane's center.
        let (sx, sy) = (u.y / den, u.z / den);
        let zoom = self.zoom.max(1e-9);
        let k = 2.0 / zoom;
        let (fx, fy) = (self.center[0] + sx * k, self.center[1] + sy * k);
        let (cx, cy) = if self.mandelbrot { (fx, fy) } else { (self.c[0], self.c[1]) };
        let (mut zx, mut zy) = if self.mandelbrot { (0.0, 0.0) } else { (fx, fy) };
        let (mut dx, mut dy) = if self.mandelbrot { (0.0, 0.0) } else { (1.0, 0.0) };
        let mut escaped = false;
        for _ in 0..self.iterations.clamp(1, 5000) {
            // z' ← 2 z z' (+ 1 for the Mandelbrot set), z ← z² + c.
            let (ndx, ndy) = (2.0 * (zx * dx - zy * dy) + self.mandelbrot as u8 as f64, 2.0 * (zx * dy + zy * dx));
            (dx, dy) = (ndx, ndy);
            (zx, zy) = (zx * zx - zy * zy + cx, 2.0 * zx * zy + cy);
            if zx * zx + zy * zy > 1e20 {
                escaped = true;
                break;
            }
        }
        if !escaped {
            return 1.0;
        }
        let z = (zx * zx + zy * zy).sqrt();
        let dz = (dx * dx + dy * dy).sqrt().max(1e-300);
        // Distance in the plane, then on the sphere: the chord to the nearest set point w in
        // the projection's plane (|w| taken as |s| minus the distance: the set lies toward the
        // center), 2 |s − w| / sqrt((1 + |s|²)(1 + |w|²)); near the set this is the local
        // scale 2 d / (1 + |s|²), far out it reaches the far side's distance.
        let d_s = 0.5 * z * z.ln() / dz / k;
        let s2 = sx * sx + sy * sy;
        let w = (s2.sqrt() - d_s).max(0.0);
        let chord = 2.0 * d_s / ((1.0 + s2) * (1.0 + w * w)).sqrt();
        let d = 2.0 * (0.5 * chord).min(1.0).asin();
        2.0 * (-d / self.width.max(1e-6)).exp() - 1.0
    }
}

/// The baked field: six faces of `SIDE`² f32 values (face f = axis f / 2, negative for odd f;
/// rows along the next axis, columns along the one after it).
#[derive(Debug)]
pub struct ReliefMap {
    pub texels: Vec<f32>,
    /// The steepest change of the field per radian along the sphere.
    pub slope: f64,
}

/// A setting and its map.
#[derive(Debug)]
pub struct Relief {
    pub setting: FractalRelief,
    pub map: Arc<ReliefMap>,
}

/// The face axes: normal, column axis, row axis.
pub fn face_axes(f: usize) -> (V3, V3, V3) {
    let e = [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)];
    let a = f / 2;
    let s = if f % 2 == 1 { -1.0 } else { 1.0 };
    (e[a] * s, e[(a + 1) % 3], e[(a + 2) % 3])
}

/// Texel coordinate (texel centers at whole numbers) of the face coordinate `a` (−1..1 on the
/// face).
pub fn texel_coord(a: f64) -> f64 {
    (a + 1.0) * 0.5 * FACE as f64 - 0.5 + BORDER as f64
}

/// The direction of texel (i, j) of face `f`.
fn texel_dir(f: usize, i: usize, j: usize) -> V3 {
    let (n, s, t) = face_axes(f);
    let a = ((i as f64 - BORDER as f64) + 0.5) / FACE as f64 * 2.0 - 1.0;
    let b = ((j as f64 - BORDER as f64) + 0.5) / FACE as f64 * 2.0 - 1.0;
    (n + s * a + t * b).normalize()
}

/// The field of texel k (all faces in a row).
fn texel_value(setting: &FractalRelief, k: usize) -> f32 {
    let (f, rest) = (k / (SIDE * SIDE), k % (SIDE * SIDE));
    setting.field(texel_dir(f, rest % SIDE, rest / SIDE)) as f32
}

/// [`bake`] on the calling thread.
fn bake_serial(setting: &FractalRelief) -> ReliefMap {
    let texels: Vec<f32> = (0..6 * SIDE * SIDE).map(|k| texel_value(setting, k)).collect();
    let slope = (0..6 * SIDE).map(|row| row_slope(&texels, row)).fold(0.0, f64::max);
    ReliefMap { texels, slope: slope * SLOPE_MARGIN }
}

/// The texel spacing changes across a face and the faces' blend adds a little.
const SLOPE_MARGIN: f64 = 1.25;

/// The steepest step per radian between texels of row `row` (all faces) and their neighbours.
fn row_slope(texels: &[f32], row: usize) -> f64 {
    let (f, j) = (row / SIDE, row % SIDE);
    let mut m: f64 = 0.0;
    let at = |i: usize, j: usize| texels[(f * SIDE + j) * SIDE + i] as f64;
    for i in 0..SIDE {
        let d0 = texel_dir(f, i, j);
        if i + 1 < SIDE {
            let ang = d0.dot(texel_dir(f, i + 1, j)).clamp(-1.0, 1.0).acos().max(1e-12);
            m = m.max((at(i + 1, j) - at(i, j)).abs() / ang);
        }
        if j + 1 < SIDE {
            let ang = d0.dot(texel_dir(f, i, j + 1)).clamp(-1.0, 1.0).acos().max(1e-12);
            m = m.max((at(i, j + 1) - at(i, j)).abs() / ang);
        }
    }
    m
}

/// Bakes the map of `setting` (on the rayon pool).
pub fn bake(setting: &FractalRelief) -> ReliefMap {
    use rayon::prelude::*;
    let texels: Vec<f32> = (0..6 * SIDE * SIDE).into_par_iter().map(|k| texel_value(setting, k)).collect();
    // The steepest step between neighbours per radian (the spline's slope stays below it).
    let slope = (0..6 * SIDE).into_par_iter().map(|row| row_slope(&texels, row)).reduce(|| 0.0, f64::max);
    ReliefMap { texels, slope: slope * SLOPE_MARGIN }
}

/// Registered settings by id, and the last baked maps (by shape).
struct Registry {
    settings: HashMap<u32, FractalRelief>,
    maps: Vec<([u64; 9], Arc<ReliefMap>)>,
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);
/// Maps kept baked.
const KEEP_MAPS: usize = 4;

/// The map of `setting`'s shape: from the registry or baked now (no lock held while baking,
/// and on one thread inside a rayon worker, so a worker never waits on work it would steal).
fn map_of(setting: &FractalRelief) -> Arc<ReliefMap> {
    let shape = setting.shape().bits();
    if let Some(m) = REGISTRY.lock().ok().and_then(|r| r.as_ref().and_then(|r| r.maps.iter().find(|(s, _)| *s == shape).map(|(_, m)| m.clone()))) {
        return m;
    }
    let m = Arc::new(if rayon::current_thread_index().is_some() { bake_serial(setting) } else { bake(setting) });
    if let Ok(mut r) = REGISTRY.lock() {
        let r = r.get_or_insert_with(|| Registry { settings: HashMap::new(), maps: Vec::new() });
        if let Some((_, old)) = r.maps.iter().find(|(s, _)| *s == shape) {
            return old.clone();
        }
        r.maps.insert(0, (shape, m.clone()));
        r.maps.truncate(KEEP_MAPS);
    }
    m
}

/// The id of `setting` (0 when it is off), registered for [`get`] (its map baked now).
pub fn id(setting: &FractalRelief) -> u32 {
    if !setting.active() {
        return 0;
    }
    // FNV-1a over the setting's bits; never 0; below 2^24 so f32 keeps it exact too.
    let mut h: u32 = 0x811c_9dc5;
    for b in setting.bits() {
        for k in 0..8 {
            h ^= ((b >> (8 * k)) & 0xff) as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
    }
    let id = (h & 0x00ff_ffff).max(1);
    thread_local! {
        static KNOWN: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    if KNOWN.with(|k| k.borrow().contains(&id)) {
        return id;
    }
    if let Ok(mut r) = REGISTRY.lock() {
        r.get_or_insert_with(|| Registry { settings: HashMap::new(), maps: Vec::new() }).settings.insert(id, *setting);
    }
    map_of(setting);
    KNOWN.with(|k| {
        let mut k = k.borrow_mut();
        if k.len() > 64 {
            k.clear();
        }
        k.push(id);
    });
    id
}

/// The setting with the id `id` and its map. None for 0 or an unknown id.
pub fn get(id: u32) -> Option<Arc<Relief>> {
    if id == 0 {
        return None;
    }
    thread_local! {
        static LAST: std::cell::RefCell<Option<(u32, Arc<Relief>)>> = const { std::cell::RefCell::new(None) };
    }
    if let Some(r) = LAST.with(|l| l.borrow().as_ref().filter(|(i, _)| *i == id).map(|(_, r)| r.clone())) {
        return Some(r);
    }
    let setting = REGISTRY.lock().ok()?.as_ref()?.settings.get(&id).copied()?;
    let r = Arc::new(Relief { setting, map: map_of(&setting) });
    LAST.with(|l| *l.borrow_mut() = Some((id, r.clone())));
    Some(r)
}

/// The relief of the planet parameters `a` (parameter 15 is the id).
pub fn of(a: &[f64; 16]) -> Option<Arc<Relief>> {
    get(a[15].round().max(0.0) as u32)
}

/// Uniform cubic B-spline weights at the fraction `t` (march.wgsl `spline_weights`).
pub fn spline_weights(t: f64) -> [f64; 4] {
    crate::maps::spline_weights(t)
}

/// The blend weight of the face whose axis has the share `ratio` of the largest axis.
pub fn face_weight(ratio: f64) -> f64 {
    let t = ((ratio - (1.0 - BLEND)) / BLEND).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The faces in reach of the local point `q` and their weights (summing to 1).
pub fn faces(q: V3) -> Vec<(usize, f64)> {
    let ax = [q.x.abs(), q.y.abs(), q.z.abs()];
    let m = ax[0].max(ax[1]).max(ax[2]).max(1e-300);
    let mut out: Vec<(usize, f64)> = (0..3)
        .filter_map(|i| {
            let w = face_weight(ax[i] / m);
            let f = 2 * i + ([q.x, q.y, q.z][i] < 0.0) as usize;
            (w > 0.0).then_some((f, w))
        })
        .collect();
    let s: f64 = out.iter().map(|(_, w)| w).sum();
    for (_, w) in out.iter_mut() {
        *w /= s;
    }
    out
}

impl ReliefMap {
    /// Texel (i, j) of face `f` (clamped to the stored face).
    pub fn texel(&self, f: usize, i: i64, j: i64) -> f64 {
        let i = i.clamp(0, SIDE as i64 - 1) as usize;
        let j = j.clamp(0, SIDE as i64 - 1) as usize;
        self.texels[(f * SIDE + j) * SIDE + i] as f64
    }

    /// The spline over face `f` at the texel cell (ci, cj) and fraction (tx, ty), each texel
    /// minus `minus`.
    pub fn spline(&self, f: usize, ci: i64, cj: i64, tx: f64, ty: f64, minus: f64) -> f64 {
        let (wx, wy) = (spline_weights(tx), spline_weights(ty));
        let mut s = 0.0;
        for (b, wyb) in wy.iter().enumerate() {
            let mut row = 0.0;
            for (a, wxa) in wx.iter().enumerate() {
                row += wxa * (self.texel(f, ci + a as i64 - 1, cj + b as i64 - 1) - minus);
            }
            s += wyb * row;
        }
        s
    }

    /// The field −1..1 at the local point `q` (any length).
    pub fn value(&self, q: V3) -> f64 {
        let mut v = 0.0;
        for (f, w) in faces(q) {
            let (n, s, t) = face_axes(f);
            let qn = q.dot(n);
            let (x, y) = (texel_coord(q.dot(s) / qn), texel_coord(q.dot(t) / qn));
            let (cx, cy) = (x.floor(), y.floor());
            v += w * self.spline(f, cx as i64, cy as i64, x - cx, y - cy, 0.0);
        }
        v
    }
}

/// The relief seen from a reference point (`planet::NearFrame`): per face the texel cell and
/// fraction of the reference point (`None` where the face is far from it), the field there
/// rounded to f32 and the height scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearRelief {
    /// Height of the field's 1 (local units).
    pub height: f64,
    /// The field at the reference point, rounded to f32 (the GPU sums texels minus it).
    pub at_ref: f64,
    /// Added to the planet's steepest slope.
    pub steep: f64,
    pub faces: [Option<([i64; 2], [f64; 2])>; 6],
}

impl NearRelief {
    /// The relief `r` of the planet with the parameters `a` seen from the local point `cam`.
    pub fn new(r: &Relief, a: &[f64; 16], cam: V3) -> NearRelief {
        let height = r.setting.amount * a[0].abs() * 0.5;
        let rg = a[12].abs().max(1e-6);
        let c = if cam.length() > 0.0 { cam } else { v3(1.0, 0.0, 0.0) };
        let faces = std::array::from_fn(|f| {
            let (n, s, t) = face_axes(f);
            let cn = c.dot(n);
            (cn > 0.05 * c.length()).then(|| {
                let (x, y) = (texel_coord(c.dot(s) / cn), texel_coord(c.dot(t) / cn));
                let (fx, fy) = (x.floor(), y.floor());
                ([fx as i64, fy as i64], [x - fx, y - fy])
            })
        });
        NearRelief { height, at_ref: r.map.value(c) as f32 as f64, steep: height * r.map.slope / rg, faces }
    }

    /// The field at the local point `q = cam + d` minus [`NearRelief::at_ref`], in the
    /// difference form the GPU uses (f64 here; march.wgsl `relief_near`).
    pub fn delta(&self, map: &ReliefMap, cam: V3, d: V3) -> f64 {
        let q = cam + d;
        let mut v = 0.0;
        for (f, w) in faces(q) {
            let (n, s, t) = face_axes(f);
            let qn = q.dot(n);
            let (cell, x, y) = match self.faces[f] {
                Some((cell, frac)) => {
                    let cn = cam.dot(n);
                    let k = 0.5 * FACE as f64 / (qn * cn);
                    // a − a_ref = (d_s c_n − c_s d_n) / (q_n c_n), exact for small d.
                    let dx = (d.dot(s) * cn - cam.dot(s) * d.dot(n)) * k;
                    let dy = (d.dot(t) * cn - cam.dot(t) * d.dot(n)) * k;
                    (cell, frac[0] + dx, frac[1] + dy)
                }
                None => ([0, 0], texel_coord(q.dot(s) / qn), texel_coord(q.dot(t) / qn)),
            };
            let (fx, fy) = (x.floor(), y.floor());
            v += w * map.spline(f, cell[0] + fx as i64, cell[1] + fy as i64, x - fx, y - fy, self.at_ref);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn julia() -> FractalRelief {
        FractalRelief { amount: 1.0, ..FractalRelief::default() }
    }

    #[test]
    fn the_field_is_high_on_the_set_and_low_far_from_it() {
        let f = julia();
        // The plane's center (local +x) lies in this Julia set; local −x is infinity.
        assert_eq!(f.field(v3(1.0, 0.0, 0.0)), 1.0);
        assert!(f.field(v3(-1.0, 0.0, 0.0)) < -0.99);
        // The whole far hemisphere is low.
        for k in 0..50 {
            let a = k as f64 * 0.7;
            let u = v3(-0.8, 0.6 * a.cos(), 0.6 * a.sin());
            assert!(f.field(u) < -0.9, "far side high at {u:?}: {}", f.field(u));
        }
        let m = FractalRelief { mandelbrot: true, center: [-0.5, 0.0], ..f };
        assert_eq!(m.field(v3(1.0, 0.0, 0.0)), 1.0);
        assert!(m.field(v3(0.0, 0.0, 1.0)) < 0.0);
    }

    #[test]
    fn the_map_follows_the_field_without_seams() {
        let f = FractalRelief { width: 0.1, ..julia() };
        let map = bake(&f);
        assert!(map.slope > 0.0 && map.slope.is_finite());
        // Smooth field (wide ridges): the spline stays close to it, across edges and corners.
        let mut worst: f64 = 0.0;
        for k in 0..4000 {
            let a = k as f64 * 2.399_963;
            let z = 1.0 - 2.0 * (k as f64 + 0.5) / 4000.0;
            let r = (1.0 - z * z).sqrt();
            let u = v3(r * a.cos(), r * a.sin(), z);
            worst = worst.max((map.value(u) - f.field(u)).abs());
        }
        assert!(worst < 0.1, "spline off the field by {worst}");
        // Continuous across a face edge (x = y) and at a corner.
        for p in [v3(1.0, 1.0, 0.3), v3(1.0, 1.0, 1.0), v3(-1.0, 0.2, 1.0)] {
            let e = 1e-7;
            let a = map.value(p + v3(e, -e, 0.0));
            let b = map.value(p + v3(-e, e, 0.0));
            assert!((a - b).abs() < 1e-5, "step at {p:?}: {a} vs {b}");
        }
    }

    #[test]
    fn the_difference_form_matches_the_value() {
        let f = julia();
        let r = Relief { setting: f, map: Arc::new(bake(&f)) };
        let a = {
            let mut a = [0.0; 16];
            a[0] = 0.03;
            a[12] = 1.0;
            a
        };
        for cam in [v3(0.8, 0.3, 0.52), v3(0.7, 0.7, 0.14), v3(-0.2, 0.1, 0.97)] {
            let cam = cam.normalize() * 1.001;
            let nr = NearRelief::new(&r, &a, cam);
            for k in 0..200 {
                let t = k as f64 * 0.37;
                let d = v3(t.sin(), (t * 1.7).cos(), (t * 0.3).sin()) * (1e-6 * 1.5f64.powi(k % 30));
                let want = r.map.value(cam + d) - nr.at_ref;
                let got = nr.delta(&r.map, cam, d);
                assert!((want - got).abs() < 1e-9, "cam {cam:?}, d {d:?}: {got} vs {want}");
            }
        }
    }
}
