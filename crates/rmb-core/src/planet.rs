//! The planet primitive (`compose::Primitive::Planet`): a sphere with eroded value-noise
//! relief on 3D noise (no seams, no poles), colors by height, slope and latitude, and fewer
//! noise octaves where one pixel covers more ground (level of detail). Its air
//! ([`Atmosphere`]) is single scattering marched along the rays ([`PlanetFrame::air`]).
//! Mirrored in march.wgsl (`planet_height`, `planet_distance`, `planet_zone`, `planet_air`).
//!
//! Parameters (`Primitive::params`): 0 height, 1 size, 2 detail, 3 erosion, 4 ridges, 5 warp,
//! 6 seed, 7 sea level, 8 sand, 9 snow line, 10 rock slope, 11 snow, 12 radius, 13 polar caps,
//! 14 roughness, 15 unused. Heights are measured from the radius (the mean ground).

use crate::compose::Primitive;
use crate::math::{V3, v3};
use crate::scene::ColorStop;
use serde::{Deserialize, Serialize};

/// Most noise octaves (24: down to about 1/8,000,000 of the size, centimetres on the
/// default planet).
pub const OCTAVES: usize = 24;
/// Strength of the erosion term at erosion 1.
const EROSION: f64 = 0.35;
/// Largest gradient of the 3D value noise (-1..1, quintic fade): 2 × 1.875 per axis.
const NOISE_SLOPE: f64 = 3.75 * 1.732_050_807_568_877_2;
/// Share of the worst-case slope sum the relief reaches (measured over random settings, with
/// margin; test `planet_stays_a_distance_bound`).
const SLOPE_SHARE: f64 = 0.2;
/// Slopes for the colors are measured over this share of the size (the large shapes).
const SLOPE_STEP: f64 = 0.01;
/// Level of detail: octaves whose features are shorter than this many pixels are left out
/// (blended out over one octave).
pub const LOD_PIXELS: f64 = 2.0;
/// The turn between octaves (rows of an orthonormal matrix).
const TURN: [[f64; 3]; 3] = [[0.0, 0.8, 0.6], [-0.8, 0.36, -0.48], [-0.6, -0.48, 0.64]];

fn turn(m: &[[f64; 3]; 3], p: V3) -> V3 {
    v3(m[0][0] * p.x + m[0][1] * p.y + m[0][2] * p.z, m[1][0] * p.x + m[1][1] * p.y + m[1][2] * p.z, m[2][0] * p.x + m[2][1] * p.y + m[2][2] * p.z)
}

/// The integer lattice cell of the floored coordinate `x` (wrapping beyond the i32 range: far
/// out the cells repeat, which the hashes do not mind; march.wgsl gets the cells the same way
/// from the CPU).
fn cell(x: f64) -> i32 {
    x as i64 as i32
}

/// 3D value noise -1..1 with its gradient (quintic fade; corner values from `hash3`, the
/// seed's salt added to z).
pub(crate) fn noise3_d(p: V3, salt: i32) -> (f64, V3) {
    let f = v3(p.x.floor(), p.y.floor(), p.z.floor());
    noise3_at([cell(f.x), cell(f.y), cell(f.z)], p - f, salt)
}

/// [`noise3_d`] in the lattice cell `c` at the fraction `f` (0..1 per axis).
pub(crate) fn noise3_at(c: [i32; 3], f: V3, salt: i32) -> (f64, V3) {
    let (fx, fy, fz) = (f.x, f.y, f.z);
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let dfade = |t: f64| 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let (du, dv, dw) = (dfade(fx), dfade(fy), dfade(fz));
    let (i, j, k) = (c[0], c[1], c[2].wrapping_add(salt));
    let h = |a: i32, b: i32, c: i32| crate::render::hash3(i.wrapping_add(a), j.wrapping_add(b), k.wrapping_add(c)) as f64;
    let (c000, c100, c010, c110) = (h(0, 0, 0), h(1, 0, 0), h(0, 1, 0), h(1, 1, 0));
    let (c001, c101, c011, c111) = (h(0, 0, 1), h(1, 0, 1), h(0, 1, 1), h(1, 1, 1));
    let k1 = c100 - c000;
    let k2 = c010 - c000;
    let k3 = c001 - c000;
    let k4 = c000 - c100 - c010 + c110;
    let k5 = c000 - c010 - c001 + c011;
    let k6 = c000 - c100 - c001 + c101;
    let k7 = -c000 + c100 + c010 - c110 + c001 - c101 - c011 + c111;
    let n = c000 + k1 * u + k2 * v + k3 * w + k4 * u * v + k5 * v * w + k6 * w * u + k7 * u * v * w;
    let g = v3(du * (k1 + k4 * v + k6 * w + k7 * v * w), dv * (k2 + k5 * w + k4 * u + k7 * w * u), dw * (k3 + k6 * u + k5 * v + k7 * u * v));
    (2.0 * n - 1.0, g * 2.0)
}

fn salt(a: &[f64; 16]) -> i32 {
    31 + (a[6].round().clamp(-1.0e5, 1.0e5) as i32) * 1009
}

/// Radius of the mean ground (local units).
pub fn radius(a: &[f64; 16]) -> f64 {
    a[12].abs().max(1e-6)
}

/// Amplitude factor from one octave to the next (roughness 0.35..0.65; the frequency doubles).
fn gain(a: &[f64; 16]) -> f64 {
    a[14].clamp(0.35, 0.65)
}

/// Octaves at a point where one pixel covers `footprint` (local units; 0 = all of them):
/// features of octave o are `size` / 2^o long; those shorter than `LOD_PIXELS` pixels are left
/// out, the last one blended (fractional count).
pub fn planet_detail(a: &[f64; 16], footprint: f64) -> f64 {
    let d = a[2].clamp(1.0, OCTAVES as f64);
    if footprint <= 0.0 {
        return d;
    }
    let size = a[1].abs().max(1e-6);
    d.min((size / (LOD_PIXELS * footprint)).log2() + 1.0).max(1.0)
}

/// The octave sum -1..1-ish at the noise point `p` (= the point on the sphere / size), `up` the
/// outward direction (the erosion damps by the slope along the ground).
fn relief(a: &[f64; 16], p: V3, up: V3, detail: f64) -> f64 {
    relief_walk(a, p, up, detail, OCTAVES, |_, _, _, _| {})
}

/// [`relief`] over at most `octaves` octaves, calling `each(k, sum, g, n)` after octave `k`
/// with the sum so far, the summed gradient (in the base frame) the erosion uses and the
/// octave's noise value.
fn relief_walk(a: &[f64; 16], p: V3, up: V3, detail: f64, octaves: usize, mut each: impl FnMut(usize, f64, V3, f64)) -> f64 {
    let erosion = a[3].clamp(0.0, 1.0) * EROSION;
    let ridges = a[4].clamp(0.0, 1.0);
    let (salt, gain) = (salt(a), gain(a));
    let (mut sum, mut amp) = (0.0, 1.0);
    // Gradient of the octaves so far (each in its own units, turned back to the base frame).
    let mut g = V3::ZERO;
    let mut o = p;
    // Rows of the turn from the base frame to this octave's.
    let mut b = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for k in 0..octaves.min(OCTAVES) {
        let w = (detail - k as f64).clamp(0.0, 1.0);
        if w <= 0.0 {
            break;
        }
        let (n, dn) = noise3_d(o + octave_offset(k), salt);
        let v = n + ridges * (1.0 - 2.0 * n.abs() - n);
        // Bᵀ · ∇n: the gradient in the base frame.
        g += v3(b[0][0] * dn.x + b[1][0] * dn.y + b[2][0] * dn.z, b[0][1] * dn.x + b[1][1] * dn.y + b[2][1] * dn.z, b[0][2] * dn.x + b[1][2] * dn.y + b[2][2] * dn.z);
        let gt = g - up * g.dot(up);
        sum += w * amp * v / (1.0 + erosion * gt.dot(gt));
        each(k, sum, g, n);
        amp *= gain;
        o = turn(&TURN, o) * 2.0;
        b = [0, 1, 2].map(|r| [0, 1, 2].map(|c| TURN[r][0] * b[0][c] + TURN[r][1] * b[1][c] + TURN[r][2] * b[2][c]));
    }
    sum
}

/// Where octave `k` samples its noise: its point plus this offset.
fn octave_offset(k: usize) -> V3 {
    let off = k as f64 * 17.31;
    v3(off, -off, 0.5 * off)
}

/// Offsets of the warp's three noises (at half the base frequency).
const WARP_OFFSETS: [[f64; 3]; 3] = [[5.2, 1.3, 7.7], [1.7, 9.2, 3.4], [8.3, 2.8, 6.1]];

/// The warp's shift of the base point `b` (the point on the sphere / size) and the gradients
/// (by `b`) of its three components.
fn warp_shift(a: &[f64; 16], b: V3) -> (V3, [V3; 3]) {
    let warp = a[5].clamp(0.0, 1.0);
    if warp <= 0.0 {
        return (V3::ZERO, [V3::ZERO; 3]);
    }
    let s = salt(a);
    let h = b * 0.5;
    let k = warp * 0.5;
    let n = [0, 1, 2].map(|i| noise3_d(h + V3::from_array(WARP_OFFSETS[i]), s + 5 + i as i32));
    (v3(n[0].0, n[1].0, n[2].0) * k, n.map(|(_, g)| g * (k * 0.5)))
}

/// Height of the ground above the radius in the direction `u` (unit vector, local), with
/// `detail` octaves.
pub fn planet_height(a: &[f64; 16], u: V3, detail: f64) -> f64 {
    let size = a[1].abs().max(1e-6);
    let b = u * (radius(a) / size);
    let p = b + warp_shift(a, b).0;
    let fractal = crate::planet_relief::of(a).map_or(0.0, |r| r.setting.amount * r.map.value(u));
    a[0].abs() * 0.5 * (relief(a, p, u, detail) + fractal)
}

/// The steepest slope (height per distance along the ground) and the highest point above the
/// radius with `detail` octaves (the lowest is its negative).
pub fn bounds(a: &[f64; 16], detail: f64) -> (f64, f64) {
    let size = a[1].abs().max(1e-6);
    let height = a[0].abs();
    let ridges = a[4].clamp(0.0, 1.0);
    let gain = gain(a);
    let (mut top, mut slope, mut amp, mut f) = (0.0, 0.0, 1.0, 1.0);
    for o in 0..OCTAVES {
        let w = (detail - o as f64).clamp(0.0, 1.0);
        top += w * amp;
        slope += w * amp * f;
        amp *= gain;
        f *= 2.0;
    }
    // The warp moves the noise point by up to warp × 0.5 × noise of half the frequency.
    let warp = 1.0 + a[5].clamp(0.0, 1.0) * 0.5 * 0.5 * NOISE_SLOPE * 1.732_050_807_568_877_2;
    let steep = height * 0.5 / size * slope * NOISE_SLOPE * (1.0 + ridges) * warp * SLOPE_SHARE;
    // The fractal relief: within ±amount, its slope from the map (per radian, so / radius).
    let (fs, ft) = crate::planet_relief::of(a).map_or((0.0, 0.0), |r| (r.setting.amount * r.map.slope / radius(a), r.setting.amount));
    (steep + height * 0.5 * fs, height * 0.5 * (top + ft))
}

/// Distance bound of the planet at the local point `q` where a pixel covers `footprint`
/// (local units; 0 = full detail). Negative inside.
pub fn planet_distance(a: &[f64; 16], q: V3, footprint: f64) -> f64 {
    let rg = radius(a);
    let r = q.length();
    let detail = planet_detail(a, footprint);
    let (steep, high) = bounds(a, detail);
    let above = r - (rg + high);
    if above > high.max(rg * 1e-4) {
        return above;
    }
    let below = r - (rg - high);
    if r < rg * 1e-6 {
        return below;
    }
    let h = planet_height(a, q * (1.0 / r), detail);
    // The relief's slope along the ground at radius r: the noise point moves by rg / r.
    let k = steep * rg / r.max(rg - high).max(rg * 1e-3);
    let d = (r - rg - h) / (1.0 + k * k).sqrt();
    if above > 0.0 {
        d.max(above)
    } else if below < 0.0 {
        d.min(below)
    } else {
        d
    }
}

/// Octave sums the GPU can take from a Taylor expansion at the camera ([`NearFrame::taylor`]).
pub const NEAR_TAYLOR: usize = 12;
/// Octave k's sum comes from the expansion while the point lies closer to the camera than
/// this share of the octave's lattice cell (stretched by the warp), where the expansion's error
/// stays at f32 rounding (test `near_taylor_stays_at_rounding`).
const NEAR_ZONE: f64 = 5.0e-4;
/// The same for the warp's noises.
const NEAR_WARP_ZONE: f64 = 5.0e-4;

/// One octave near the camera, as functions of the base point (the point on the sphere /
/// size): second-order expansions of its noise (smooth; the ridges' crease and the erosion are
/// applied to it exactly) and of the erosion's summed gradient after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NearTaylor {
    /// The noise value at the camera, its gradient and Hessian (xx, yy, zz, xy, yz, zx).
    pub n: f64,
    pub grad: V3,
    pub hess: [f64; 6],
    /// The erosion's summed gradient after this octave, the rows of its Jacobian and the
    /// Hessians of its components.
    pub g: V3,
    pub g_jac: [V3; 3],
    pub g_hess: [[f64; 6]; 3],
    /// The camera's height over the ground of the octaves up to this one (local units).
    pub above: f64,
}

/// The planet seen from a reference point (the GPU's origin; around a planet the GPU renders
/// relative to the camera). The GPU takes positions, the octaves' lattice points and the height
/// as the reference point's values (computed here in f64) plus small differences, so f32 stays
/// exact near the camera however far it is from the planet's center (march.wgsl
/// `planet_distance_near`, uniforms `pnear` / `pcell`).
#[derive(Clone, Debug, PartialEq)]
pub struct NearFrame {
    /// Local position of the reference point.
    pub cam: V3,
    /// Rows of the map from a world offset (from the reference point) to a local offset.
    pub rows: [V3; 3],
    /// Radius of the mean ground, |cam|² − radius², |cam| and |cam| − radius (local units).
    pub ground: f64,
    pub a: f64,
    pub r: f64,
    pub alt: f64,
    /// Base units per local unit along the sphere (radius / size).
    pub base: f64,
    /// 1 / the Taylor zone of octave 0 and of the warp (in base units).
    pub zone: f64,
    pub warp_zone: f64,
    /// The warp's shift at the reference point, its Jacobian rows and Hessians.
    pub w: V3,
    pub w_jac: [V3; 3],
    pub w_hess: [[f64; 6]; 3],
    /// Lattice cell and fraction of the warp's noises and of every octave at the reference point.
    pub warp_cells: [([i32; 3], V3); 3],
    pub octaves: [([i32; 3], V3); OCTAVES],
    /// Expansions of the sums of the first 1, 2, … octaves.
    pub taylor: [NearTaylor; NEAR_TAYLOR],
    /// The fractal relief seen from the reference point.
    pub relief: Option<crate::planet_relief::NearRelief>,
    /// The reference point's height over the ground before any octave (with the fractal
    /// relief at its f32 value, `NearRelief::at_ref`).
    pub above: f64,
}

/// The cell and fraction of a lattice point.
fn split_point(p: V3) -> ([i32; 3], V3) {
    let f = v3(p.x.floor(), p.y.floor(), p.z.floor());
    ([cell(f.x), cell(f.y), cell(f.z)], p - f)
}

/// Five-point central difference of `f` along `axis` at step `h` (error of order h⁴).
fn diff5<T: Copy + std::ops::Add<Output = T> + std::ops::Sub<Output = T> + std::ops::Mul<f64, Output = T>>(f: &mut impl FnMut(V3) -> T, at: V3, axis: usize, h: f64) -> T {
    let mut e = V3::ZERO;
    match axis {
        0 => e.x = h,
        1 => e.y = h,
        _ => e.z = h,
    }
    let (p1, m1, p2, m2) = (f(at + e), f(at - e), f(at + e * 2.0), f(at - e * 2.0));
    (p1 - m1) * (8.0 / (12.0 * h)) - (p2 - m2) * (1.0 / (12.0 * h))
}

/// Hessian pairs in the order of [`NearTaylor::hess`].
const HESS_PAIRS: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (2, 0)];

impl NearFrame {
    /// The scene's planet seen from the world point `origin` (None without a planet).
    pub fn new(scene: &crate::scene::Scene, origin: V3) -> Option<NearFrame> {
        let (o, prim) = scene_planet(scene)?;
        let t = &o.transform;
        let inv = t.inverse_rotation();
        let size = t.size();
        let cam = crate::compose::to_local(&inv, t.position, size, origin);
        let rows = [0, 1, 2].map(|i| V3::from_array(inv[i]) * (1.0 / [size.x, size.y, size.z][i]));
        Some(NearFrame::local(&prim.params(), cam, rows))
    }

    /// The planet with the parameters `a` seen from the local point `cam`.
    pub fn local(a: &[f64; 16], cam: V3, rows: [V3; 3]) -> NearFrame {
        let rg = radius(a);
        let r = cam.length().max(rg * 1e-6);
        let base = rg / a[1].abs().max(1e-6);
        let bc = if cam.length() > 0.0 { cam * (base / cam.length()) } else { v3(0.0, 0.0, base) };
        // The warp at the camera: shift, gradients, Hessians (differences of the gradients).
        let (w, w_jac) = warp_shift(a, bc);
        let hw = NEAR_WARP_ZONE * 2.0 / 4.0;
        let mut w_hess = [[0.0; 6]; 3];
        for (n, &(j, k)) in HESS_PAIRS.iter().enumerate() {
            let mut grads = |b: V3| {
                let g = warp_shift(a, b).1;
                v3(g[0].to_array()[j], g[1].to_array()[j], g[2].to_array()[j])
            };
            let d = diff5(&mut grads, bc, k, hw);
            for (i, h) in w_hess.iter_mut().enumerate() {
                h[n] = d.to_array()[i];
            }
        }
        // The warp stretches the lattice by up to this factor.
        let stretch = 1.0 + w_jac.iter().map(|g| g.dot(*g)).sum::<f64>().sqrt();
        let pc = bc + w;
        let mut octaves = [([0; 3], V3::ZERO); OCTAVES];
        let mut o = pc;
        for (k, oct) in octaves.iter_mut().enumerate() {
            *oct = split_point(o + octave_offset(k));
            o = turn(&TURN, o) * 2.0;
        }
        let warp_cells = [0, 1, 2].map(|i| split_point(bc * 0.5 + V3::from_array(WARP_OFFSETS[i])));
        let hh = a[0].abs() * 0.5;
        let relief = crate::planet_relief::of(a).map(|r| crate::planet_relief::NearRelief::new(&r, a, cam));
        let lift = relief.map_or(0.0, |r| r.height * r.at_ref);
        let alt = cam.length() - rg;
        let mut taylor = [NearTaylor::default(); NEAR_TAYLOR];
        for (n, t) in taylor.iter_mut().enumerate() {
            // Octave n's noise, the erosion's gradient after it and the sum up to it at the base
            // point b + d (off the sphere too: smooth functions of d).
            let f = |d: V3| {
                let b = bc + d;
                let (mut s, mut g, mut nv) = (0.0, V3::ZERO, 0.0);
                relief_walk(a, b + warp_shift(a, b).0, b.normalize(), (n + 1) as f64, n + 1, |k, sum, gk, nk| {
                    if k == n {
                        (s, g, nv) = (sum, gk, nk);
                    }
                });
                (nv, g, s)
            };
            let h = NEAR_ZONE / (stretch * (1u64 << n) as f64) / 4.0;
            let (n0, g0, s0) = f(V3::ZERO);
            let mut val = |d: V3| f(d).0;
            let grad = v3(diff5(&mut val, V3::ZERO, 0, h), diff5(&mut val, V3::ZERO, 1, h), diff5(&mut val, V3::ZERO, 2, h));
            let mut gv = |d: V3| f(d).1;
            let cols = [0, 1, 2].map(|j| diff5(&mut gv, V3::ZERO, j, h));
            let hess = HESS_PAIRS.map(|(j, k)| {
                let mut dj = |d: V3| diff5(&mut val, d, j, h);
                diff5(&mut dj, V3::ZERO, k, h)
            });
            let ghess = HESS_PAIRS.map(|(j, k)| {
                let mut dj = |d: V3| diff5(&mut gv, d, j, h);
                diff5(&mut dj, V3::ZERO, k, h).to_array()
            });
            *t = NearTaylor {
                n: n0,
                grad,
                hess,
                g: g0,
                g_jac: [0, 1, 2].map(|i| v3(cols[0].to_array()[i], cols[1].to_array()[i], cols[2].to_array()[i])),
                g_hess: [0, 1, 2].map(|i| ghess.map(|h| h[i])),
                above: alt - hh * s0 - lift,
            };
        }
        NearFrame {
            cam,
            rows,
            ground: rg,
            a: (cam.length() - rg) * (cam.length() + rg),
            r,
            alt,
            base,
            zone: stretch / NEAR_ZONE,
            warp_zone: 0.5 / NEAR_WARP_ZONE,
            w,
            w_jac,
            w_hess,
            warp_cells,
            octaves,
            taylor,
            relief,
            above: alt - lift,
        }
    }
}

/// Two directions along the ground at the unit vector `u` (march.wgsl `planet_tangents`).
pub(crate) fn tangents(u: V3) -> (V3, V3) {
    let axis = if u.z.abs() < 0.9 { v3(0.0, 0.0, 1.0) } else { v3(1.0, 0.0, 0.0) };
    let t1 = u.cross(axis).normalize();
    (t1, u.cross(t1))
}

/// The snow line lowered toward the poles (local z): polar caps reach down to the latitude
/// 90° − 60° × caps; `n` (0..1) frays their edge.
fn polar_line(a: &[f64; 16], uz: f64, n: f64) -> f64 {
    let caps = a[13].clamp(0.0, 1.0);
    if caps <= 0.0 {
        return a[9];
    }
    let edge = (caps * 60.0f64).to_radians().cos();
    let t = ((uz.abs() - edge) / 0.08 + (n - 0.5) * 1.6).clamp(0.0, 1.0);
    let t = t * t * (3.0 - 2.0 * t);
    a[9] + (a[7] - a[0].abs() - a[9]) * t
}

/// The zone (`landscape::ZONE_*`), color value and large-scale slope of the planet at the local
/// point `q` whose ground lies `h0` above the radius, with `detail` octaves (march.wgsl
/// `planet_zone`).
pub fn planet_zone(a: &[f64; 16], q: V3, h0: f64, size: f64, detail: f64) -> (u32, f64, f64) {
    let rg = radius(a);
    let r = q.length().max(rg * 1e-6);
    let u = q * (1.0 / r);
    let e = a[1].abs().max(1e-6) * SLOPE_STEP;
    let (t1, t2) = tangents(u);
    let hx = planet_height(a, (u + t1 * (e / rg)).normalize(), detail) - h0;
    let hy = planet_height(a, (u + t2 * (e / rg)).normalize(), detail) - h0;
    let slope = (hx * hx + hy * hy).sqrt() / e;
    let ps = size.abs().max(1e-6);
    let n1 = 0.5 + 0.5 * noise3_d(q * (1.0 / ps), 77).0;
    let n2 = 0.5 + 0.5 * noise3_d(q * (4.0 / ps) + v3(11.0, 0.0, 0.0), 78).0;
    let line = polar_line(a, u.z, n1);
    // By the ground's height, not the point's: from far away the hit stops up to a pixel above
    // the ground, which can be higher than the whole relief.
    let (zone, value) = crate::landscape::zone_rules(a, h0, line, slope, n1, n2);
    (zone, value, slope)
}

/// Color value of the planet's pattern (`Pattern::Landscape` on a planet) at the local point
/// `q` with `detail` octaves.
pub fn planet_color(a: &[f64; 16], q: V3, size: f64, detail: f64) -> f64 {
    let u = q.normalize();
    planet_zone(a, q, planet_height(a, u, detail), size, detail).1
}

/// Size of a city light's cell (share of the radius).
const CITY_CELL: f64 = 2.0e-5;
/// Radius of a city light (share of its cell) and its brightness at the window lights'
/// brightness 1.
const CITY_DOT: f64 = 0.18;
const CITY_BRIGHT: f64 = 8.0;

/// City lights on a planet (Effects › Window lights; march.wgsl `planet_city_light`): clusters
/// on the low land near the sea, single lights up close, their mean glow from far away (`fp`:
/// the ground one pixel covers, local units). `sun_up`: the sun's height over the local
/// horizon (cosine); with dusk the lights come on as the sun sets there.
pub fn city_light(a: &[f64; 16], q: V3, fp: f64, wf: &crate::night::WindowFrame, sun_up: f64) -> [f64; 3] {
    let st = |e0: f64, e1: f64, x: f64| {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let on = if wf.planet_dusk { st(0.07, -0.14, sun_up) } else { 1.0 };
    if on <= 0.0 {
        return [0.0; 3];
    }
    let rg = radius(a);
    let u = q.normalize();
    let h0 = planet_height(a, u, planet_detail(a, fp));
    let sea = a[7];
    let span = (polar_line(a, u.z, 0.5) - sea).max(1e-6);
    let low = st(sea, sea + 0.05 * span, h0) * st(sea + 0.6 * span, sea + 0.25 * span, h0);
    if low <= 0.0 {
        return [0.0; 3];
    }
    // Clusters: regions, cities, quarters. From afar the finer ones fade out and widen the
    // threshold instead (the mean of the edge over what they would add); more near the coast.
    let fr = fp / rg;
    let salt = 601 + wf.seed.wrapping_mul(7);
    let (mut c, mut spread) = (0.0, 0.0);
    for (k, (f, amp)) in [(40.0, 0.5), (200.0, 0.3), (1000.0, 0.2)].into_iter().enumerate() {
        let vis = 1.0 - st(0.25 / f, 0.5 / f, fr);
        if vis > 0.0 {
            c += amp * vis * noise3_d(u * f, salt.wrapping_add(k as i32)).0;
        }
        spread += amp * (1.0 - vis) * 0.6;
    }
    let coast = (-(h0 - sea) / (0.15 * span)).exp();
    let mask = st(0.2 - spread, 0.55 + spread, c) * low * (0.35 + 0.65 * coast);
    if mask <= 0.0 {
        return [0.0; 3];
    }
    let share = wf.share * mask;
    let mean_col = [0, 1, 2].map(|k| wf.warm * wf.warm_color[k] + (1.0 - wf.warm) * wf.cold_color[k]);
    let b0 = wf.brightness * CITY_BRIGHT;
    // The mean of the dots (∫ (1 - d/r)² over the disk = π r² / 6 per cell).
    let mean = share * b0 * std::f64::consts::PI * CITY_DOT * CITY_DOT / 6.0;
    let cell = rg * CITY_CELL;
    let fw = fp / cell;
    let far = st(0.15, 0.5, fw);
    let mut near = [0.0; 3];
    if far < 1.0 {
        let p = q * (1.0 / cell);
        let (ix, iy, iz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        let h = |m: i32| crate::render::hash3(ix.wrapping_add(m.wrapping_mul(7919)), iy.wrapping_add(wf.seed.wrapping_mul(31)), iz) as f64;
        if h(0) < share {
            let c = v3(ix as f64 + 0.2 + 0.6 * h(1), iy as f64 + 0.2 + 0.6 * h(2), iz as f64 + 0.2 + 0.6 * h(3));
            // Along the ground only.
            let e = p - c;
            let dist = (e - u * e.dot(u)).length();
            let r = CITY_DOT.max(fw);
            if dist < r {
                let b = b0 * (1.0 - dist / r).powi(2) * (CITY_DOT / r).powi(2) * (1.0 - wf.variation * h(4));
                let col = if h(5) < wf.warm { wf.warm_color } else { wf.cold_color };
                near = col.map(|c| c * b);
            }
        }
    }
    [0, 1, 2].map(|k| (near[k] * (1.0 - far) + mean_col[k] * mean * far) * on)
}

/// The air of a planet: light of the sun scattered by the gas (blue sky, red sunsets) and by
/// haze, a bright rim seen from space and the blue fading of far ground.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Atmosphere {
    pub enabled: bool,
    /// Height of the air (share of the radius); the gas thins out over it.
    pub thickness: f64,
    /// Amount of gas (1 = like the Earth's air: a light blue sky).
    pub density: f64,
    /// Dust and droplets (0 = clear, 1 = hazy): a whiter sky, a halo around the sun.
    pub haze: f64,
    /// Color of the scattering relative to the Earth's air (white = blue sky, red sunsets).
    pub tint: [f32; 3],
    /// Brightness of the scattered light.
    pub brightness: f64,
    /// Ambient light left on the night side (share of the scene's ambient light).
    pub night_light: f64,
    /// Steps along each ray through the air.
    pub steps: u32,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Atmosphere { enabled: true, thickness: 0.03, density: 1.0, haze: 0.3, tint: [1.0; 3], brightness: 1.0, night_light: 0.03, steps: 16 }
    }
}

/// Vertical optical depth of the Earth's gas per channel (Rayleigh: β × 8 km).
const RAYLEIGH_DEPTH: [f64; 3] = [0.0464, 0.1085, 0.2648];
/// Vertical optical depth of the haze: clear air + haze × this.
const MIE_CLEAR: f64 = 0.004;
const MIE_HAZE: f64 = 0.1;
/// Haze absorbs a little besides scattering (extinction / scattering).
const MIE_EXTINCTION: f64 = 1.1;
/// Forward scattering of the haze (Henyey-Greenstein g).
const MIE_G: f64 = 0.76;
/// Scale heights as shares of the air's thickness (gas, haze).
const GAS_SCALE: f64 = 1.0 / 8.0;

/// Under the day sky the stars show only where the air above is thinner than 1 / this of the
/// air at the ground of an Earthlike planet.
const STAR_HIDE: f64 = 10.0;
const HAZE_SCALE: f64 = 1.0 / 40.0;
/// Most steps along a ray through the air.
pub const MAX_AIR_STEPS: u32 = 64;
/// Steps of the march toward the sun.
const SUN_STEPS: usize = 6;

/// The planet as the renderers use it (world units): its ground sphere, its air and the sun
/// that lights it (the first directional light), and the level of detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanetFrame {
    pub center: V3,
    /// Radius of the mean ground and of the air's top (= ground: no air).
    pub ground: f64,
    pub top: f64,
    /// Scale heights of the gas and the haze.
    pub gas_h: f64,
    pub haze_h: f64,
    /// Scattering per unit of length at the ground: gas per channel, haze.
    pub gas: [f64; 3],
    pub haze: f64,
    /// Index into `Frame::lights` of the sun, its direction (toward it) and light (× π ×
    /// brightness: the radiance scale of the scattered light).
    pub sun: Option<usize>,
    pub sun_dir: V3,
    pub sun_light: [f64; 3],
    pub night: f64,
    pub steps: u32,
    /// The aurora's rings around the poles (`Sky::aurora` on the sky background).
    pub aurora: Option<AuroraShell>,
}

/// The aurora around a planet: curtains in a shell from `lo` to `hi` (radii, world units)
/// along a ring around each pole of `axis`, `ring` radians from it, `width` radians wide
/// (Gaussian), with `e1` a unit vector across the axis. `unit` is the world length of the
/// lower edge's height ([`AURORA_LOW`]), the unit of the curtains' pattern (the flat sky's
/// aurora measures in heights of its lower edge too).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuroraShell {
    pub axis: V3,
    pub e1: V3,
    pub ring: f64,
    pub width: f64,
    pub lo: f64,
    pub hi: f64,
    pub unit: f64,
}

/// Height of the aurora's lower edge over a planet's mean ground (planet kilometres).
pub const AURORA_LOW: f64 = 20.0;
/// Degrees from the pole to the aurora's ring per unit of `Aurora::distance`, and of the
/// ring's width per unit of `Aurora::spread`.
pub const AURORA_RING: f64 = 7.0;
pub const AURORA_WIDTH: f64 = 2.0;

/// The scene's planet (the first enabled one): its object and primitive.
pub fn scene_planet(scene: &crate::scene::Scene) -> Option<(&crate::compose::SceneObject, &Primitive)> {
    scene.objects.iter().find_map(|o| match &o.shape {
        crate::compose::Shape::Primitive(p @ Primitive::Planet { .. }) if o.enabled => Some((o, p)),
        _ => None,
    })
}

/// How much of the stars shows around a planet (`SkyFrame::for_scene`): all of them in space
/// and at night, fewer under the day sky (by the air above the camera). None without a planet.
pub fn star_visibility(scene: &crate::scene::Scene) -> Option<f64> {
    let (o, p) = scene_planet(scene)?;
    let Primitive::Planet { atmosphere: air, .. } = p else { return None };
    if !air.enabled || air.density <= 0.0 || air.thickness <= 0.0 {
        return Some(1.0);
    }
    let size = o.transform.size();
    let ground = radius(&p.params()) * size.x.min(size.y).min(size.z);
    let q = scene.camera.position - o.transform.position;
    let above = ((q.length() - ground) / (air.thickness.clamp(0.001, 1.0) * ground)).max(0.0);
    let up = if q.length() > 0.0 { q.normalize() } else { v3(0.0, 0.0, 1.0) };
    let t = ((up.dot(scene.sky.sun_dir()) + 0.1) / 0.15).clamp(0.0, 1.0);
    let day = t * t * (3.0 - 2.0 * t);
    // The bright day sky hides them until little air is left above (a tenth of the ground's).
    Some(1.0 - day * (STAR_HIDE * air.density * (-above / GAS_SCALE).exp()).min(1.0))
}

impl PlanetFrame {
    /// The first planet of the scene (None: none, or hidden) lit by the first directional
    /// light of `lights`.
    pub fn for_scene(scene: &crate::scene::Scene, lights: &[crate::render::FrameLight]) -> Option<PlanetFrame> {
        let sun = lights.iter().position(|l| l.point.is_none());
        let (sun_dir, light) = sun.map_or((v3(0.0, 0.0, 1.0), [0.0; 3]), |i| (lights[i].dir.normalize(), lights[i].color));
        PlanetFrame::with_sun(scene, sun, sun_dir, light)
    }

    /// The first planet of the scene lit by a sun in the direction `sun_dir` with the light
    /// `light` (`sun`: its index in the frame's lights, if it is one).
    pub fn with_sun(scene: &crate::scene::Scene, sun: Option<usize>, sun_dir: V3, light: [f64; 3]) -> Option<PlanetFrame> {
        let (o, p) = scene_planet(scene)?;
        let Primitive::Planet { atmosphere, .. } = p else { return None };
        let a = p.params();
        let size = o.transform.size();
        let scale = size.x.min(size.y).min(size.z);
        let ground = radius(&a) * scale;
        let air = atmosphere.enabled && atmosphere.thickness > 0.0 && atmosphere.density > 0.0;
        let thick = if air { atmosphere.thickness.clamp(0.001, 1.0) * ground } else { 0.0 };
        let (gas_h, haze_h) = ((thick * GAS_SCALE).max(1e-12), (thick * HAZE_SCALE).max(1e-12));
        let k = std::f64::consts::PI * atmosphere.brightness.max(0.0);
        let au = &scene.sky.aurora;
        let aurora = (scene.background.mode == crate::scene::BackgroundMode::Sky && au.amount > 0.0).then(|| {
            let r = o.transform.rotation_matrix();
            let axis = v3(r[0][2], r[1][2], r[2][2]).normalize();
            let unit = AURORA_LOW * planet_km(ground);
            AuroraShell {
                axis,
                e1: ground_frame(axis)[0],
                ring: (au.distance.max(0.0) * AURORA_RING).clamp(1.0, 80.0).to_radians(),
                width: (au.spread.max(0.05) * AURORA_WIDTH).to_radians(),
                lo: ground + unit,
                hi: ground + unit * (1.0 + au.height.max(0.05)),
                unit,
            }
        });
        Some(PlanetFrame {
            center: o.transform.position,
            ground,
            top: ground + thick,
            gas_h,
            haze_h,
            gas: [0, 1, 2].map(|c| if air { atmosphere.density * RAYLEIGH_DEPTH[c] * (atmosphere.tint[c] as f64).max(0.0) / gas_h } else { 0.0 }),
            haze: if air { atmosphere.density * (MIE_CLEAR + MIE_HAZE * atmosphere.haze.clamp(0.0, 1.0)) / haze_h } else { 0.0 },
            sun,
            sun_dir,
            sun_light: light.map(|c| c * k),
            night: atmosphere.night_light.clamp(0.0, 1.0),
            steps: atmosphere.steps.clamp(1, MAX_AIR_STEPS),
            aurora,
        })
    }

    /// The aurora's light along the ray part from `o` in the unit direction `d` up to `end`
    /// (march.wgsl `planet_aurora`): the shell's one or two stretches (the lower edge's sphere
    /// cuts it), [`crate::night::AURORA_STEPS`] dithered samples each. The curtains fold along
    /// the rings: ridges across them, slow changes along them (noise over the plane across
    /// the axis, so there is no seam), rays along the field lines independent of the height.
    pub fn aurora_light(&self, nf: &crate::night::NightFrame, o: V3, d: V3, end: f64) -> [f64; 3] {
        let mut c = [0.0; 3];
        let Some(a) = self.aurora.as_ref() else { return c };
        if nf.aurora <= 0.0 {
            return c;
        }
        let oc = o - self.center;
        let b = oc.dot(d);
        let cc = oc.dot(oc);
        let disc = b * b - (cc - a.hi * a.hi);
        if disc <= 0.0 {
            return c;
        }
        let (t_in, t_out) = (-b - disc.sqrt(), -b + disc.sqrt());
        let inner = b * b - (cc - a.lo * a.lo);
        let (l_in, l_out) = if inner > 0.0 { (-b - inner.sqrt(), -b + inner.sqrt()) } else { (t_out, t_out) };
        let e2 = a.axis.cross(a.e1);
        let s = 1.0 / nf.aurora_scale;
        let tm = nf.aurora_time;
        let spread = a.width * self.ground / a.unit;
        let j = crate::render::hash3((d.x * 20000.0).floor() as i32, (d.y * 20000.0).floor() as i32, (d.z * 20000.0).floor() as i32 ^ 0x2c41) as f64;
        let n = crate::night::AURORA_STEPS;
        for (t0, t1) in [(t_in, l_in), (l_out, t_out)] {
            let (t0, t1) = (t0.max(0.0), t1.min(end));
            if t1 <= t0 {
                continue;
            }
            let dt = (t1 - t0) / n as f64;
            for i in 0..n {
                let p = oc + d * (t0 + dt * (i as f64 + j));
                let r = p.length();
                let up = p.dot(a.axis) / r.max(1e-30);
                // Across the nearer ring, in units of the lower edge's height.
                let across = (up.abs().clamp(0.0, 1.0).acos() - a.ring) * self.ground / a.unit;
                let mask = (-(across / spread) * (across / spread)).exp();
                if mask < 1e-3 {
                    continue;
                }
                let z = ((r - a.lo) / (a.hi - a.lo)).clamp(0.0, 1.0);
                let south = if up < 0.0 { 61.0 } else { 0.0 };
                let (px, py) = (p.dot(a.e1) / a.unit + south, p.dot(e2) / a.unit);
                let bend = crate::render::value_noise([px * 0.35 * s, py * 0.35 * s, tm * 0.03 + 7.1]) * 3.0;
                let v = crate::render::value_noise([px * 0.25 * s + tm * 0.05, py * 0.25 * s, (across + bend) * 1.6 * s]);
                let ridge = (1.0 - (2.0 * v - 1.0).abs()).powi(5);
                let rv = crate::render::value_noise([px * 9.0 * s, py * 9.0 * s, across * 4.0 * s + tm * 0.3]);
                let rays = 0.2 + 0.8 * rv * rv;
                let profile = crate::night::smoothstep(0.0, 0.08, z) * (-2.5 * z).exp();
                let w = ridge * rays * mask * profile * dt / a.unit;
                let high = crate::night::smoothstep(0.15, 0.85, z);
                for (k, ck) in c.iter_mut().enumerate() {
                    *ck += w * (nf.aurora_low[k] + (nf.aurora_high[k] - nf.aurora_low[k]) * high);
                }
            }
        }
        c.map(|v| v * nf.aurora * crate::night::AURORA)
    }

    /// The planet has air.
    pub fn has_air(&self) -> bool {
        self.top > self.ground
    }

    /// Gas and haze density (1 at the ground) at `p` (relative to the center).
    fn density(&self, p: V3) -> (f64, f64) {
        let h = (p.length() - self.ground).max(0.0);
        ((-h / self.gas_h).exp(), (-h / self.haze_h).exp())
    }

    /// Gas and haze along the way from `p` (relative to the center) toward the sun to the top
    /// of the air (density × length); None where the planet is in the way.
    fn sun_depth(&self, p: V3) -> Option<(f64, f64)> {
        let s = self.sun_dir;
        let b = p.dot(s);
        let len = p.length();
        let cg = (len - self.ground) * (len + self.ground);
        if b < 0.0 && b * b > cg {
            return None;
        }
        let ct = (len - self.top) * (len + self.top);
        let exit = (-b + (b * b - ct).max(0.0).sqrt()).max(0.0);
        let (mut gas, mut haze) = (0.0, 0.0);
        for k in 0..SUN_STEPS {
            // Denser near the start, where the air is thickest.
            let (x0, x1) = (k as f64 / SUN_STEPS as f64, (k + 1) as f64 / SUN_STEPS as f64);
            let x = 0.5 * (x0 + x1);
            let (g, h) = self.density(p + s * (exit * x * x));
            let dt = exit * (x1 * x1 - x0 * x0);
            gas += g * dt;
            haze += h * dt;
        }
        Some((gas, haze))
    }

    fn extinction(&self, gas: f64, haze: f64) -> [f64; 3] {
        [0, 1, 2].map(|c| (-(self.gas[c] * gas + self.haze * MIE_EXTINCTION * haze)).exp())
    }

    /// Share of the sun's light reaching the world point `p` through the air (0 in the
    /// planet's shadow).
    pub fn sun_transmittance(&self, p: V3) -> [f64; 3] {
        let q = p - self.center;
        if !self.has_air() || q.length() >= self.top {
            return [1.0; 3];
        }
        match self.sun_depth(q) {
            Some((g, h)) => self.extinction(g, h),
            None => [0.0; 3],
        }
    }

    /// Ambient light factor at the world point `p` with the normal `n`: 1 by day, the night
    /// light on the night side, a smooth dusk between (by the sun's height over the local
    /// horizon). Points outside the air keep the full ambient light.
    pub fn daylight(&self, p: V3) -> f64 {
        let q = p - self.center;
        if !self.has_air() || self.sun.is_none() || q.length() >= self.top {
            return 1.0;
        }
        let up = q.normalize().dot(self.sun_dir);
        let t = ((up + 0.15) / 0.35).clamp(0.0, 1.0);
        self.night + (1.0 - self.night) * t * t * (3.0 - 2.0 * t)
    }

    /// The day sky's average light over the ground under the sun (cosine-weighted, 24
    /// directions): the ambient light's sky color around a planet (`sky::sync_sun`).
    pub fn noon_sky(&self) -> [f64; 3] {
        const N: usize = 24;
        let up = self.sun_dir;
        let (t1, t2) = tangents(up);
        let o = self.center + up * (self.ground * (1.0 + 1e-4));
        let mut sum = [0.0; 3];
        for i in 0..N {
            let z = ((i as f64 + 0.5) / N as f64).sqrt();
            let a = i as f64 * 2.399_963_229_728_653;
            let r = (1.0 - z * z).sqrt();
            let d = (t1 * (r * a.cos()) + t2 * (r * a.sin()) + up * z).normalize();
            let (add, _) = self.air(o, d, f64::MAX, 0.5);
            for k in 0..3 {
                sum[k] += add[k] / N as f64;
            }
        }
        sum
    }

    /// The air along the ray from `o` (world) in the unit direction `d` up to `end`: the light
    /// it scatters toward `o` and the share of the light behind that passes. `jitter` (0..1)
    /// offsets the steps.
    pub fn air(&self, o: V3, d: V3, end: f64, jitter: f64) -> ([f64; 3], [f64; 3]) {
        let none = ([0.0; 3], [1.0; 3]);
        if !self.has_air() {
            return none;
        }
        let oc = o - self.center;
        let b = oc.dot(d);
        let len = oc.length();
        let c = (len - self.top) * (len + self.top);
        let disc = b * b - c;
        if disc <= 0.0 {
            return none;
        }
        let sq = disc.sqrt();
        let t0 = (-b - sq).max(0.0);
        let t1 = (-b + sq).min(end);
        if t1 <= t0 {
            return none;
        }
        let n = self.steps.clamp(1, MAX_AIR_STEPS);
        let dt = (t1 - t0) / n as f64;
        let mu = d.dot(self.sun_dir);
        let gas_phase = 3.0 / (16.0 * std::f64::consts::PI) * (1.0 + mu * mu);
        let haze_phase = crate::scene::hg_phase(MIE_G, mu) / (4.0 * std::f64::consts::PI);
        let (mut gas, mut haze) = (0.0, 0.0);
        let mut light = [0.0; 3];
        for i in 0..n {
            let p = oc + d * (t0 + (i as f64 + jitter) * dt);
            let (g, h) = self.density(p);
            // The way from the origin to this point: the steps before and half of this one.
            let (vg, vh) = (gas + 0.5 * g * dt, haze + 0.5 * h * dt);
            gas += g * dt;
            haze += h * dt;
            if let Some((sg, sh)) = self.sun_depth(p) {
                let t = self.extinction(vg + sg, vh + sh);
                for k in 0..3 {
                    light[k] += t[k] * (self.gas[k] * g * gas_phase + self.haze * h * haze_phase) * dt;
                }
            }
        }
        (std::array::from_fn(|k| light[k] * self.sun_light[k]), self.extinction(gas, haze))
    }
}

/// World radius of the mean ground of the scene's planet.
pub fn ground_radius(scene: &crate::scene::Scene) -> Option<f64> {
    let (o, p) = scene_planet(scene)?;
    let size = o.transform.size();
    Some(radius(&p.params()) * size.x.min(size.y).min(size.z))
}

/// One metre on a planet (share of the radius: a world of 500 km, like the relief's
/// heights). Around a planet the weather's lengths are metres (its mist's base measured from
/// the sea level) and the clouds' kilometres.
pub const PLANET_METRE: f64 = 2.0e-6;

/// One kilometre in world units on a planet whose mean ground has the world radius `ground`.
pub fn planet_km(ground: f64) -> f64 {
    ground * PLANET_METRE * 1000.0
}

/// Sets the scene up for its planet: the sky becomes space (stars, the sun lights the scene and
/// the ambient light comes from the planet's day sky).
pub fn space_sky(scene: &mut crate::scene::Scene) {
    if scene_planet(scene).is_none() {
        return;
    }
    scene.background.mode = crate::scene::BackgroundMode::Sky;
    let sky = &mut scene.sky;
    sky.sun_light = true;
    sky.environment = false;
    sky.stars = sky.stars.max(0.5);
    scene.lighting.ambient = 1.0;
}

/// Below this altitude (share of the ground radius: 50 km on the 500 km world) navigation
/// keeps the horizon level: turns go about the planet's up and moves carry it along the curve.
pub const LEVEL_ALTITUDE: f64 = 0.1;

/// How far the landing view looks down from the horizon (degrees).
pub const LANDING_PITCH: f64 = 8.0;

/// A point's place over the scene's planet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanetSpot {
    /// The planet's center (world).
    pub center: V3,
    /// Up there: away from the center (unit vector).
    pub up: V3,
    /// World radius of the surface below the point: the ground with all octaves, or the sea
    /// where it lies higher.
    pub surface: f64,
    /// World radius of the mean ground.
    pub ground: f64,
    /// Height above that surface (world units; negative below it).
    pub altitude: f64,
}

impl PlanetSpot {
    /// One planet metre in world units.
    pub fn metre(&self) -> f64 {
        self.ground * PLANET_METRE
    }

    /// The altitude in planet metres.
    pub fn metres(&self) -> f64 {
        self.altitude / self.metre()
    }

    /// Close enough to keep the horizon level (`LEVEL_ALTITUDE`).
    pub fn level(&self) -> bool {
        self.altitude < LEVEL_ALTITUDE * self.ground
    }
}

/// Where the world point `p` lies over the scene's planet (None without one).
pub fn planet_spot(scene: &crate::scene::Scene, p: V3) -> Option<PlanetSpot> {
    let (o, prim) = scene_planet(scene)?;
    let a = prim.params();
    let size = o.transform.size();
    let scale = size.x.min(size.y).min(size.z);
    let center = o.transform.position;
    let rel = p - center;
    let r = rel.length();
    let up = if r > 0.0 { rel * (1.0 / r) } else { v3(0.0, 0.0, 1.0) };
    let inv = o.transform.inverse_rotation();
    let ul = v3(inv[0][0] * up.x + inv[0][1] * up.y + inv[0][2] * up.z, inv[1][0] * up.x + inv[1][1] * up.y + inv[1][2] * up.z, inv[2][0] * up.x + inv[2][1] * up.y + inv[2][2] * up.z);
    let rg = radius(&a);
    let mut top = rg + planet_height(&a, ul, OCTAVES as f64);
    let sea = scene.objects.iter().any(|w| w.enabled && matches!(w.shape, crate::compose::Shape::Primitive(Primitive::Water { .. })));
    if sea {
        top = top.max(rg + a[7]);
    }
    let surface = top * scale;
    Some(PlanetSpot { center, up, surface, ground: rg * scale, altitude: r - surface })
}

/// Grid of the anchor of local frames on the planet (weather lattice, storm), in planet
/// metres: their axes turn only when the camera crosses it.
pub const ANCHOR_GRID: f64 = 50_000.0;

/// The frame of the ground (rows east, north, up) at the unit vector `up`.
pub fn ground_frame(up: V3) -> [V3; 3] {
    let axis = if up.z.abs() < 0.9 { v3(0.0, 0.0, 1.0) } else { v3(1.0, 0.0, 0.0) };
    let east = axis.cross(up).normalize();
    [east, up.cross(east), up]
}

/// A flat frame laid on the planet near the camera, which stays in place while the camera
/// moves (its anchor snaps to `ANCHOR_GRID`): center and mean ground radius (world), the
/// frame of the ground at the anchor and one planet kilometre in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub center: V3,
    pub ground: f64,
    pub basis: [V3; 3],
    pub km: f64,
}

impl Anchor {
    /// The scene's anchor (None without a planet).
    pub fn for_scene(scene: &crate::scene::Scene) -> Option<Anchor> {
        let ground = ground_radius(scene)?;
        let (o, _) = scene_planet(scene)?;
        let center = o.transform.position;
        let q = scene.camera.position - center;
        let g = ANCHOR_GRID * ground * PLANET_METRE;
        let a = v3((q.x / g).round(), (q.y / g).round(), (q.z / g).round()) * g;
        let up = if a.length() > 0.0 { a.normalize() } else if q.length() > 0.0 { q.normalize() } else { v3(0.0, 0.0, 1.0) };
        Some(Anchor { center, ground, basis: ground_frame(up), km: planet_km(ground) })
    }

    /// The world point at (`x` east, `y` north) planet kilometres from the anchor along the
    /// ground, `z` kilometres over the mean ground (the flat frame bent onto the sphere).
    pub fn world(&self, p: V3) -> V3 {
        let [e, n, u] = self.basis;
        let dir = (u * self.ground + e * (p.x * self.km) + n * (p.y * self.km)).normalize();
        self.center + dir * (self.ground + p.z * self.km)
    }

    /// The flat frame's (`x` east, `y` north) kilometres of the ground under the world point
    /// `p` (the inverse of [`Anchor::world`] on the ground).
    pub fn flat(&self, p: V3) -> (f64, f64) {
        let [e, n, u] = self.basis;
        let q = p - self.center;
        let up = q.dot(u).max(1e-30);
        let k = self.ground / self.km / up;
        (q.dot(e) * k, q.dot(n) * k)
    }

    /// Height of the surface (ground, or the sea where it lies higher) over the mean ground
    /// at (`x`, `y`) kilometres from the anchor, in kilometres.
    pub fn surface(&self, scene: &crate::scene::Scene, x: f64, y: f64) -> f64 {
        let p = self.world(v3(x, y, 0.0));
        planet_spot(scene, p).map_or(0.0, |s| (s.surface - s.ground) / self.km)
    }
}

/// Turns `cam` with the rotation that carries the direction `from` to `to` (both unit
/// vectors): moving over the curved ground, the horizon stays where it was in the image.
pub fn carry_horizon(cam: &mut crate::scene::Camera, from: V3, to: V3) {
    let axis = from.cross(to);
    let s = axis.length();
    if s < 1e-15 {
        return;
    }
    let (k, angle) = (axis * (1.0 / s), s.atan2(from.dot(to)));
    cam.right = cam.right.rotate(k, angle);
    cam.up = cam.up.rotate(k, angle);
    cam.forward = cam.forward.rotate(k, angle);
    cam.orthonormalize();
}

/// The camera `metres` planet metres above the surface at the world point `target` (on or
/// near the planet), looking along the ground in the direction the camera `from` looked, a
/// little down (`LANDING_PITCH`). None without a planet.
pub fn landing(scene: &crate::scene::Scene, from: &crate::scene::Camera, target: V3, metres: f64) -> Option<crate::scene::Camera> {
    let s = planet_spot(scene, target)?;
    let up = s.up;
    let position = s.center + up * (s.surface + metres.max(0.0) * s.metre());
    let flat = |v: V3| v - up * v.dot(up);
    let mut heading = flat(from.forward);
    if heading.length() < 1e-6 {
        heading = flat(from.up);
    }
    if heading.length() < 1e-6 {
        heading = tangents(up).0;
    }
    let (sp, cp) = LANDING_PITCH.to_radians().sin_cos();
    let forward = heading.normalize() * cp - up * sp;
    let mut cam = crate::scene::Camera { position, ..from.clone() };
    cam.look_at(position + forward, up);
    Some(cam)
}

/// The camera far out over the point under `from`, the planet whole in view (about three
/// radii from its center), its image up kept. None without a planet.
pub fn orbit_view(scene: &crate::scene::Scene, from: &crate::scene::Camera) -> Option<crate::scene::Camera> {
    let s = planet_spot(scene, from.position)?;
    let tan = from.tan_half_fov().max(0.05);
    // The whole disc (and its air rim) fills about 80 % of the image height.
    let dist = s.ground * (1.2 / (0.8 * tan)).max(1.5);
    let position = s.center + s.up * dist;
    let mut cam = crate::scene::Camera { position, ..from.clone() };
    let hint = if from.forward.cross(s.up).length() > 1e-3 { s.up.cross(from.right) } else { from.up };
    cam.look_at(s.center, if hint.length() > 1e-6 { hint } else { tangents(s.up).0 });
    Some(cam)
}

/// Altitude factor from one fly-down keyframe to the next.
pub const FLY_DOWN_STEP: f64 = 3.0;

/// Keyframe cameras of a flight from `from` down to `metres` above the ground at the world
/// point `target`: the altitude falls by `FLY_DOWN_STEP` per keyframe (even keyframe times give
/// a steady feel from orbit to the ground), the way over the ground is mostly flown high up,
/// the view looks at the landing place and rises to the horizon at the end. The first camera
/// is `from`, the last [`landing`]. None without a planet.
pub fn fly_down(scene: &crate::scene::Scene, from: &crate::scene::Camera, target: V3, metres: f64) -> Option<Vec<crate::scene::Camera>> {
    let end = landing(scene, from, target, metres)?;
    let s0 = planet_spot(scene, from.position)?;
    let s1 = planet_spot(scene, end.position)?;
    let (a0, a1) = (s0.altitude, s1.altitude.max(s1.metre() * 0.01));
    if a0 <= a1 * 1.5 {
        return Some(vec![from.clone(), end]);
    }
    let n = ((a0 / a1).ln() / FLY_DOWN_STEP.ln()).ceil().clamp(2.0, 40.0) as usize;
    let heading = {
        let f = end.forward - s1.up * end.forward.dot(s1.up);
        if f.length() > 1e-9 { f.normalize() } else { tangents(s1.up).0 }
    };
    let angle = s0.up.dot(s1.up).clamp(-1.0, 1.0).acos();
    let mut keys = vec![from.clone()];
    for k in 1..n {
        let t = k as f64 / n as f64;
        let alt = a0 * (a1 / a0).powf(t);
        let w = ((a0 - alt) / (a0 - a1)).clamp(0.0, 1.0);
        // The up direction along the great circle from the start to the landing place.
        let u = if angle < 1e-9 { s1.up } else { (s0.up * ((1.0 - w) * angle).sin() + s1.up * (w * angle).sin()) * (1.0 / angle.sin()) };
        let u = u.normalize();
        let under = planet_spot(scene, s0.center + u * s0.ground)?;
        let position = s0.center + u * (under.surface + alt);
        // Looking at the landing place, rising toward the landing view in the second half.
        let e = ((t - 0.4) / 0.6).clamp(0.0, 1.0);
        let e = e * e * (3.0 - 2.0 * e);
        let look = (target - position).normalize();
        let forward = (look * (1.0 - e) + end.forward * e).normalize();
        let hint = (heading * (1.0 - e) + u * e).normalize();
        let mut cam = crate::scene::Camera { position, ..from.clone() };
        cam.look_at(position + forward, hint);
        keys.push(cam);
    }
    keys.push(end);
    Some(keys)
}

/// A dither per ray direction for the air's steps (antialiasing samples get others; march.wgsl
/// the same).
pub fn air_jitter(d: V3) -> f64 {
    crate::render::hash3((d.x * 20000.0).floor() as i32, (d.y * 20000.0).floor() as i32, (d.z * 20000.0).floor() as i32 ^ 0x5bd1) as f64
}

/// Start settings of the planet (relief, colors and air).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanetPreset {
    Earthlike,
    Ocean,
    Desert,
    Ice,
    Alien,
}

impl PlanetPreset {
    pub const ALL: [PlanetPreset; 5] = [PlanetPreset::Earthlike, PlanetPreset::Ocean, PlanetPreset::Desert, PlanetPreset::Ice, PlanetPreset::Alien];

    pub fn label(self) -> &'static str {
        match self {
            PlanetPreset::Earthlike => "Earthlike",
            PlanetPreset::Ocean => "Ocean world",
            PlanetPreset::Desert => "Desert",
            PlanetPreset::Ice => "Ice world",
            PlanetPreset::Alien => "Alien",
        }
    }

    pub fn hover(self) -> &'static str {
        match self {
            PlanetPreset::Earthlike => "Continents and oceans, green lowlands, mountains with snow, polar caps, blue air",
            PlanetPreset::Ocean => "Mostly sea with island chains",
            PlanetPreset::Desert => "Dry red rock and sand, no sea, thin dusty air",
            PlanetPreset::Ice => "Frozen land under a cold, pale sky",
            PlanetPreset::Alien => "Sharp ridges in strange colors under a violet sky",
        }
    }

    pub fn primitive(self) -> Primitive {
        let p = |height, size, erosion, ridges, warp, sea_level, sand, snow_line, rock_slope, snow, polar, roughness, atmosphere| Primitive::Planet {
            radius: 1.0,
            height,
            size,
            detail: OCTAVES as f64,
            erosion,
            ridges,
            warp,
            seed: 0.0,
            sea_level,
            sand,
            snow_line,
            rock_slope,
            snow,
            polar_caps: polar,
            roughness,
            atmosphere,
            fractal: crate::planet_relief::FractalRelief::default(),
            sway_speed: 1.0,
            phase: 0.0,
        };
        let air = Atmosphere::default();
        match self {
            PlanetPreset::Earthlike => p(0.03, 0.5, 0.6, 0.3, 0.4, 0.002, 0.0006, 0.009, 0.35, 0.5, 0.35, 0.52, air),
            PlanetPreset::Ocean => p(0.03, 0.35, 0.5, 0.4, 0.5, 0.008, 0.0005, 0.011, 0.35, 0.5, 0.25, 0.55, air),
            PlanetPreset::Desert => p(0.04, 0.45, 1.0, 0.1, 0.6, -1.0, 0.004, 1.0, 0.3, 0.0, 0.15, 0.52, Atmosphere { density: 0.15, haze: 0.8, tint: [2.2, 1.5, 1.0], ..air }),
            PlanetPreset::Ice => p(0.025, 0.5, 0.4, 0.5, 0.3, -0.004, 0.0005, -0.004, 0.5, 1.0, 1.0, 0.5, Atmosphere { density: 0.6, haze: 0.1, ..air }),
            PlanetPreset::Alien => p(0.04, 0.4, 0.4, 0.9, 0.7, 0.004, 0.0008, 0.012, 0.4, 0.6, 0.3, 0.55, Atmosphere { tint: [1.6, 0.6, 1.4], haze: 0.4, ..air }),
        }
    }

    /// The colors (`Pattern::Landscape` ranges: sand, grass, rock, snow).
    pub fn gradient(self) -> Vec<ColorStop> {
        use crate::landscape::LandscapePreset as L;
        match self {
            PlanetPreset::Earthlike | PlanetPreset::Ocean => L::Mountains.gradient(),
            PlanetPreset::Desert => L::Canyons.gradient(),
            PlanetPreset::Ice => L::Hills.gradient(),
            PlanetPreset::Alien => L::Alien.gradient(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A random planet: every setting within its slider range.
    fn random_params(k: i32) -> [f64; 16] {
        let r = |i: i32| crate::render::hash3(k, i, 993) as f64;
        let mut a = PlanetPreset::Earthlike.primitive().params();
        a[0] = 0.005 + 0.08 * r(0);
        a[1] = 0.1 + 0.9 * r(1);
        a[2] = 4.0 + 12.0 * r(2);
        a[3] = r(3);
        a[4] = r(4);
        a[5] = r(5);
        a[6] = (r(6) * 20.0).floor();
        a[14] = 0.35 + 0.3 * r(7);
        a
    }

    fn random_dir(i: i32, salt: i32) -> V3 {
        let z = crate::render::hash3(i, 1, salt) as f64 * 2.0 - 1.0;
        let phi = crate::render::hash3(i, 2, salt) as f64 * std::f64::consts::TAU;
        let s = (1.0 - z * z).sqrt();
        v3(s * phi.cos(), s * phi.sin(), z)
    }

    fn quad(h: [f64; 6], v: V3) -> f64 {
        h[0] * v.x * v.x + h[1] * v.y * v.y + h[2] * v.z * v.z + 2.0 * (h[3] * v.x * v.y + h[4] * v.y * v.z + h[5] * v.z * v.x)
    }

    fn near_noise((c, f): ([i32; 3], V3), d: V3, salt: i32) -> (f64, V3) {
        let x = f + d;
        let fl = v3(x.x.floor(), x.y.floor(), x.z.floor());
        noise3_at([c[0].wrapping_add(cell(fl.x)), c[1].wrapping_add(cell(fl.y)), c[2].wrapping_add(cell(fl.z))], x - fl, salt)
    }

    /// march.wgsl `planet_distance_near` in f64: the distance at the world offset `pr` from the
    /// reference point, and the number of octaves taken from the Taylor expansions.
    fn near_distance(nf: &NearFrame, a: &[f64; 16], pr: V3, footprint: f64) -> (f64, usize) {
        let c = nf.cam;
        let d = v3(nf.rows[0].dot(pr), nf.rows[1].dot(pr), nf.rows[2].dot(pr));
        let rg = nf.ground;
        let rc = nf.r.max(rg * 1e-6);
        let q = c + d;
        let r = q.length();
        let s2 = 2.0 * c.dot(d) + d.dot(d);
        let alt = (nf.a + s2) / (r + rg);
        let detail = planet_detail(a, footprint);
        let (steep, high) = bounds(a, detail);
        let above = alt - high;
        if above > high.max(rg * 1e-4) {
            return (above, 0);
        }
        let below = alt + high;
        if r < rg * 1e-6 {
            return (below, 0);
        }
        let dr = s2 / (r + rc);
        let dalt = (s2 - nf.alt * dr) / (r + rg);
        let up = q * (1.0 / r);
        let db = (d * (1.0 / r) - c * (dr / (r * rc))) * nf.base;
        let lb = db.length();
        let mut dp = db;
        let warp = a[5].clamp(0.0, 1.0);
        if warp > 0.0 {
            if lb * nf.warp_zone < 1.0 {
                let lin = v3(nf.w_jac[0].dot(db), nf.w_jac[1].dot(db), nf.w_jac[2].dot(db));
                let qd = v3(quad(nf.w_hess[0], db), quad(nf.w_hess[1], db), quad(nf.w_hess[2], db));
                dp += lin + qd * 0.5;
            } else {
                let s = salt(a);
                let w = [0, 1, 2].map(|i| near_noise(nf.warp_cells[i], db * 0.5, s + 5 + i as i32).0);
                dp += v3(w[0], w[1], w[2]) * (warp * 0.5) - nf.w;
            }
        }
        let kcap = NEAR_TAYLOR.min(detail.floor() as usize);
        let x = lb * nf.zone;
        let kt = if x >= 1.0 {
            0
        } else if x > 0.0 {
            kcap.min((-x.log2()).ceil() as usize)
        } else {
            kcap
        };
        let erosion = a[3].clamp(0.0, 1.0) * EROSION;
        let ridges = a[4].clamp(0.0, 1.0);
        let (salt, gain) = (salt(a), gain(a));
        let (mut amp, mut o, mut fine) = (1.0, dp, 0.0);
        // The expanded octaves: each term's change from the camera's, exact in its parts.
        let (mut base, mut g) = (nf.above, V3::ZERO);
        let du = db * (1.0 / nf.base);
        let uc = c * (1.0 / rc);
        for t in &nf.taylor[..kt] {
            let dn = t.grad.dot(db) + 0.5 * quad(t.hess, db);
            let n = t.n + dn;
            let dg = v3(t.g_jac[0].dot(db), t.g_jac[1].dot(db), t.g_jac[2].dot(db)) + v3(quad(t.g_hess[0], db), quad(t.g_hess[1], db), quad(t.g_hess[2], db)) * 0.5;
            g = t.g + dg;
            let gtc = t.g - uc * t.g.dot(uc);
            let dgt = dg - (du * g.dot(up) + uc * (dg.dot(up) + t.g.dot(du)));
            let gt = gtc + dgt;
            let (e, ec) = (1.0 / (1.0 + erosion * gt.dot(gt)), 1.0 / (1.0 + erosion * gtc.dot(gtc)));
            let de = -erosion * dgt.dot(gt + gtc) * e * ec;
            let s = n.abs() + t.n.abs();
            let dabs = if s > 0.0 { dn * (n + t.n) / s } else { 0.0 };
            let vc = t.n + ridges * (1.0 - 2.0 * t.n.abs() - t.n);
            let dv = dn + ridges * (-2.0 * dabs - dn);
            fine += amp * (dv * e + vc * de);
            base = t.above;
            amp *= gain;
        }
        o = (0..kt).fold(o, |o, _| turn(&TURN, o) * 2.0);
        let mut b = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for _ in 0..kt {
            b = [0, 1, 2].map(|r| [0, 1, 2].map(|c| TURN[r][0] * b[0][c] + TURN[r][1] * b[1][c] + TURN[r][2] * b[2][c]));
        }
        for k in kt..OCTAVES {
            let w = (detail - k as f64).clamp(0.0, 1.0);
            if w <= 0.0 {
                break;
            }
            {
                let (n, dn) = near_noise(nf.octaves[k], o, salt);
                let v = n + ridges * (1.0 - 2.0 * n.abs() - n);
                g += v3(b[0][0] * dn.x + b[1][0] * dn.y + b[2][0] * dn.z, b[0][1] * dn.x + b[1][1] * dn.y + b[2][1] * dn.z, b[0][2] * dn.x + b[1][2] * dn.y + b[2][2] * dn.z);
                let gt = g - up * g.dot(up);
                fine += w * amp * v / (1.0 + erosion * gt.dot(gt));
            }
            amp *= gain;
            o = turn(&TURN, o) * 2.0;
            b = [0, 1, 2].map(|r| [0, 1, 2].map(|c| TURN[r][0] * b[0][c] + TURN[r][1] * b[1][c] + TURN[r][2] * b[2][c]));
        }
        let k = steep * rg / r.max(rg - high).max(rg * 1e-3);
        let lift = match (nf.relief, crate::planet_relief::of(a)) {
            (Some(nr), Some(r)) => nr.height * nr.delta(&r.map, c, d),
            _ => 0.0,
        };
        let dd = (base + dalt - a[0].abs() * 0.5 * fine - lift) / (1.0 + k * k).sqrt();
        let dd = if above > 0.0 {
            dd.max(above)
        } else if below < 0.0 {
            dd.min(below)
        } else {
            dd
        };
        (dd, kt)
    }

    /// A fractal relief setting (Julia and Mandelbrot, narrow and wide ridges), registered.
    fn fractal_id(k: i32) -> u32 {
        let k = k as usize;
        let f = crate::planet_relief::FractalRelief {
            amount: 0.5 + (k % 3) as f64 * 0.5,
            mandelbrot: k % 2 == 1,
            c: [-0.8 + (k % 5) as f64 * 0.05, 0.156],
            center: if k % 2 == 1 { [-0.5, 0.0] } else { [0.0, 0.0] },
            zoom: 0.8 + (k % 4) as f64 * 0.3,
            width: [0.01, 0.03, 0.1][k % 3],
            iterations: 150,
        };
        crate::planet_relief::id(&f)
    }

    /// A camera `alt` above the ground of the planet `a` in the direction `u`, its near frame
    /// (identity map from world to local offsets) and the planet's parameters at full detail.
    fn landed(a: &[f64; 16], u: V3, alt: f64) -> NearFrame {
        let cam = u * (radius(a) + planet_height(a, u, OCTAVES as f64) + alt);
        NearFrame::local(a, cam, [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)])
    }

    #[test]
    fn near_frame_matches_the_distance() {
        // The camera's values plus differences give the planet's distance near the camera and
        // far from it (the expansions' error stays far below the needed precision).
        let mut worst: f64 = 0.0;
        let mut taylor = 0;
        for k in 0..16 {
            let mut a = if k < 5 { PlanetPreset::ALL[k as usize].primitive().params() } else { random_params(k) };
            a[2] = OCTAVES as f64;
            if k >= 12 {
                a[15] = fractal_id(k) as f64;
            }
            let rg = radius(&a);
            for i in 0..40 {
                let u = random_dir(i, 300 + k);
                let alt = rg * PLANET_METRE * [1.0, 10.0, 300.0, 5000.0][i as usize % 4];
                let nf = landed(&a, u, alt);
                for j in 0..30 {
                    // Points along the ground and down to it, from a centimetre to far away.
                    let dist = rg * PLANET_METRE * 0.01 * 10f64.powf(j as f64 / 30.0 * 7.0);
                    let dir = (random_dir(j + 100 * i, 400 + k) - u * 0.5).normalize();
                    let pr = dir * dist;
                    let fp = 1e-3 * dist;
                    let exact = planet_distance(&a, nf.cam + pr, fp);
                    let (near, kt) = near_distance(&nf, &a, pr, fp);
                    if kt > 0 {
                        taylor += 1;
                    }
                    // Relative to a pixel there (1e-3 of the distance).
                    worst = worst.max((near - exact).abs() / fp);
                }
            }
        }
        assert!(taylor > 1000, "expansions used {taylor} times");
        assert!(worst < 1e-3, "near frame off by {worst} pixels");
    }

    #[test]
    fn noise_gradient_matches_differences() {
        for i in 0..200 {
            let p = random_dir(i, 4) * 37.3;
            let (n, g) = noise3_d(p, 31);
            let e = 1e-6;
            let fd = v3((noise3_d(p + v3(e, 0.0, 0.0), 31).0 - n) / e, (noise3_d(p + v3(0.0, e, 0.0), 31).0 - n) / e, (noise3_d(p + v3(0.0, 0.0, e), 31).0 - n) / e);
            assert!((fd - g).length() < 1e-3 * (1.0 + g.length()), "{fd:?} vs {g:?}");
            assert!(n.abs() <= 1.0);
        }
    }

    #[test]
    fn planet_stays_a_distance_bound() {
        // The slope along the ground never exceeds the bound (finite differences over
        // random planets and points).
        let mut worst: f64 = 0.0;
        for k in 0..46 {
            let mut a = random_params(k);
            if k >= 40 {
                a[15] = fractal_id(k) as f64;
            }
            let rg = radius(&a);
            let detail = a[2];
            let (steep, high) = bounds(&a, detail);
            let e = 1e-6;
            for i in 0..600 {
                let u = random_dir(i, 7 + k);
                let h = planet_height(&a, u, detail);
                assert!(h.abs() <= high + 1e-12, "height {h} above the bound {high}");
                let (t1, t2) = tangents(u);
                let gx = (planet_height(&a, (u + t1 * e).normalize(), detail) - h) / (e * rg);
                let gy = (planet_height(&a, (u + t2 * e).normalize(), detail) - h) / (e * rg);
                worst = worst.max((gx * gx + gy * gy).sqrt() / steep);
            }
        }
        assert!(worst < 0.9, "slope reaches {worst} of the bound");
        assert!(worst > 0.2, "bound too loose: {worst}");
    }

    #[test]
    fn distance_never_overshoots_the_surface() {
        // March along random rays toward the planet: every step stays within the free space.
        for k in 0..16 {
            let mut a = random_params(k);
            if k >= 12 {
                a[15] = fractal_id(k) as f64;
            }
            let rg = radius(&a);
            for i in 0..40 {
                let target = random_dir(i, 50 + k);
                let o = target * (rg * 1.3) + random_dir(i, 90 + k) * (rg * 0.2);
                let d = (target * rg - o).normalize();
                let mut t = 0.0;
                for _ in 0..400 {
                    let p = o + d * t;
                    let dist = planet_distance(&a, p, 0.0);
                    if dist < rg * 1e-7 {
                        break;
                    }
                    // Sample the segment the step skips: no point of it is inside.
                    for s in 1..=4 {
                        let x = o + d * (t + dist * s as f64 / 4.0);
                        let r = x.length();
                        let h = planet_height(&a, x * (1.0 / r), a[2]);
                        assert!(r - rg - h > -rg * 1e-9, "step through the ground");
                    }
                    t += dist;
                }
            }
        }
    }

    #[test]
    fn fewer_octaves_for_larger_pixels() {
        let a = PlanetPreset::Earthlike.primitive().params();
        assert_eq!(planet_detail(&a, 0.0), OCTAVES as f64);
        let near = planet_detail(&a, 1e-6);
        let far = planet_detail(&a, 1e-2);
        assert!(near > far && far >= 1.0, "{near} {far}");
        // One octave less per doubling of the footprint.
        assert!((planet_detail(&a, 2e-3) - planet_detail(&a, 4e-3) - 1.0).abs() < 1e-9);
    }

    fn frame() -> PlanetFrame {
        let air = Atmosphere::default();
        let ground = 1.0;
        let thick = air.thickness;
        let (gas_h, haze_h) = (thick * GAS_SCALE, thick * HAZE_SCALE);
        PlanetFrame {
            center: V3::ZERO,
            ground,
            top: ground + thick,
            gas_h,
            haze_h,
            gas: RAYLEIGH_DEPTH.map(|t| t / gas_h),
            haze: (MIE_CLEAR + MIE_HAZE * air.haze) / haze_h,
            sun: Some(0),
            sun_dir: v3(0.0, 0.0, 1.0),
            sun_light: [std::f64::consts::PI; 3],
            night: air.night_light,
            steps: 32,
            aurora: None,
        }
    }

    #[test]
    fn the_sky_is_blue_by_day_and_the_sunset_red() {
        let f = frame();
        let ground = v3(0.0, 0.0, 1.0001);
        // Noon, looking up at 45°: blue dominates.
        let (sky, _) = f.air(ground, v3(1.0, 0.0, 1.0).normalize(), f64::MAX, 0.5);
        assert!(sky[2] > sky[1] && sky[1] > sky[0], "{sky:?}");
        // The sun at the horizon, seen through the air: red passes best.
        let mut f2 = f;
        f2.sun_dir = v3(1.0, 0.0, 0.0);
        let t = f2.sun_transmittance(ground);
        assert!(t[0] > t[1] && t[1] > t[2], "{t:?}");
        // Night: the sun below the horizon lights nothing near the ground, no ambient.
        f2.sun_dir = v3(0.0, 0.0, -1.0);
        assert_eq!(f2.sun_transmittance(ground), [0.0; 3]);
        assert!((f2.daylight(ground) - f2.night).abs() < 1e-12);
        let (night_sky, _) = f2.air(ground, v3(0.0, 0.0, 1.0), f64::MAX, 0.5);
        assert!(night_sky.iter().all(|&v| v < 1e-9), "{night_sky:?}");
    }

    #[test]
    fn from_space_the_rim_glows_and_misses_see_nothing() {
        let f = frame();
        let cam = v3(-5.0, 0.0, 0.0);
        // A ray grazing the lit limb (sun from above: the top limb is lit from the side).
        let limb = (v3(0.0, 0.0, 1.01) - cam).normalize();
        let (rim, keep) = f.air(cam, limb, f64::MAX, 0.5);
        assert!(rim[2] > 0.01 && keep[2] < 1.0, "{rim:?} {keep:?}");
        // A ray missing the air entirely.
        let away = v3(-1.0, 0.0, 0.0);
        assert_eq!(f.air(cam, away, f64::MAX, 0.5), ([0.0; 3], [1.0; 3]));
    }

    /// A scene around an Earthlike planet of world radius 3 at the origin, set up for space.
    fn space_scene() -> crate::scene::Scene {
        let preset = PlanetPreset::Earthlike;
        let mut scene = crate::scene::Scene {
            objects: vec![crate::compose::SceneObject {
                shape: crate::compose::Shape::Primitive(preset.primitive()),
                transform: crate::compose::Transform { scale: 3.0, ..Default::default() },
                ..Default::default()
            }],
            ..Default::default()
        };
        space_sky(&mut scene);
        scene.sky.placement = crate::sky::SunPlacement::Manual;
        (scene.sky.azimuth, scene.sky.elevation) = (0.0, 30.0);
        scene.camera.position = v3(-11.0, 0.0, 0.0);
        scene
    }

    #[test]
    fn navigation_speed_follows_the_altitude() {
        // The fly speed comes from the distance estimate at the camera: near a planet it must
        // shrink with the altitude, from orbit down to a few metres.
        let scene = space_scene();
        let s0 = planet_spot(&scene, v3(0.3, 0.8, 0.5).normalize() * 3.0).unwrap();
        for m in [10.0, 1000.0, 100000.0] {
            let mut sc = scene.clone();
            sc.camera.position = s0.center + s0.up * (s0.surface + m * s0.metre());
            let spot = planet_spot(&sc, sc.camera.position).unwrap();
            assert!((spot.metres() - m).abs() < m * 1e-6, "{m}: {}", spot.metres());
            let ratio = crate::render::cpu::distance_at_camera(&sc) / spot.altitude;
            assert!((0.2..=1.0).contains(&ratio), "{m} m: {ratio}");
        }
    }

    #[test]
    fn moving_over_the_planet_keeps_the_horizon() {
        let scene = space_scene();
        let s = planet_spot(&scene, v3(0.0, -1.0, 0.0) * 3.0).unwrap();
        let mut cam = landing(&scene, &scene.camera, s.center + s.up * s.surface, 500.0).unwrap();
        let spot = planet_spot(&scene, cam.position).unwrap();
        assert!(spot.level());
        assert!((spot.metres() - 500.0).abs() < 1e-3, "{}", spot.metres());
        // No roll; looking down by the landing pitch.
        assert!(cam.right.dot(spot.up).abs() < 1e-9);
        assert!((cam.forward.dot(spot.up) + LANDING_PITCH.to_radians().sin()).abs() < 1e-9);
        // Flying 200 km along the view: carried along, the horizon stays as it was.
        let (pitch, roll) = (cam.forward.dot(spot.up), cam.right.dot(spot.up));
        for _ in 0..20 {
            let before = planet_spot(&scene, cam.position).unwrap().up;
            cam.position += cam.forward.cross(spot.up).cross(before).normalize() * (10.0 * planet_km(s.ground));
            let after = planet_spot(&scene, cam.position).unwrap().up;
            carry_horizon(&mut cam, before, after);
        }
        let up = planet_spot(&scene, cam.position).unwrap().up;
        assert!((cam.forward.dot(up) - pitch).abs() < 1e-9 && (cam.right.dot(up) - roll).abs() < 1e-9);
    }

    #[test]
    fn the_fly_down_descends_from_orbit_to_the_landing_place() {
        let mut scene = space_scene();
        scene.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
        let (_, hit) = crate::render::cpu::pick(&scene, 0.3, 0.2, 640, 360).expect("planet");
        let keys = fly_down(&scene, &scene.camera, hit, 300.0).unwrap();
        assert!(keys.len() >= 8 && keys.len() <= 40, "{}", keys.len());
        assert_eq!(keys[0], scene.camera);
        let alt = |c: &crate::scene::Camera| planet_spot(&scene, c.position).unwrap().altitude;
        let last = keys.last().unwrap();
        let spot = planet_spot(&scene, last.position).unwrap();
        assert!((spot.metres() - 300.0).abs() < 1e-3);
        assert!((spot.up - planet_spot(&scene, hit).unwrap().up).length() < 1e-9);
        for w in keys.windows(2) {
            // Steadily lower, never into the ground, also halfway between the keys.
            assert!(alt(&w[1]) < alt(&w[0]));
            let mid = (w[0].position + w[1].position) * 0.5;
            assert!(planet_spot(&scene, mid).unwrap().altitude > 0.0);
            assert!(w[1].right.length() > 0.99);
        }
        // Back up: the whole planet in view.
        let up = orbit_view(&scene, last).unwrap();
        assert!((up.position - spot.center).length() > 2.0 * spot.ground);
        assert!((up.forward + planet_spot(&scene, up.position).unwrap().up).length() < 1e-9);
    }

    #[test]
    fn lightning_strikes_the_planet_ground_and_stays_in_place() {
        let mut scene = space_scene();
        scene.sky.clouds.enabled = true;
        scene.sky.clouds.base = 3.0;
        let st = &mut scene.sky.storm;
        st.enabled = true;
        st.mode = crate::storm::StrikeMode::Fixed;
        (st.direction, st.distance) = (30.0, 6.0);
        let up = v3(0.3, -0.5, 0.8).normalize();
        let s = planet_spot(&scene, up * 3.0).unwrap();
        scene.camera.position = s.center + s.up * (s.surface + 300.0 * s.metre());
        let f = crate::storm::StormFrame::for_scene(&scene).expect("a strike");
        let km = planet_km(3.0);
        // The bolt ends on the ground (or the sea) under it and starts at the cloud base.
        let (top, ground, _) = f.scene_light.expect("bolt light");
        let end = planet_spot(&scene, ground).unwrap();
        assert!(end.altitude.abs() < 1e-9, "{}", end.metres());
        assert!((f.height(top) - 3.0 * km).abs() < 0.2 * km, "{}", f.height(top) / km);
        assert!(f.chunks.iter().all(|c| (c.split - 3.0 * km).abs() < 1e-12));
        // A fixed bolt stands 6 km from the ground under the camera, in its direction (degrees
        // from east).
        let a = Anchor::for_scene(&scene).unwrap();
        let foot = s.center + s.up * s.ground;
        let along = s.up.dot((ground - s.center).normalize()).clamp(-1.0, 1.0).acos() * s.ground / km;
        assert!((along - 6.0).abs() < 0.3, "{along}");
        let [e, n, _] = a.basis;
        let way = (ground - s.center).normalize() * s.ground - (foot - s.center);
        let way = way.normalize();
        let angle = way.dot(n).atan2(way.dot(e)).to_degrees();
        assert!((angle - 30.0).abs() < 3.0, "{angle}");
        // Random strikes stay where they are while the camera flies 2 km on.
        scene.sky.storm.mode = crate::storm::StrikeMode::Random;
        scene.sky.storm.rate = 30.0;
        let time = (0..400).map(|k| k as f64 * 0.25).find(|t| {
            scene.sky.storm.time = *t;
            crate::storm::StormFrame::for_scene(&scene).is_some_and(|f| !f.chunks.is_empty())
        });
        scene.sky.storm.time = time.expect("an active strike");
        let f = crate::storm::StormFrame::for_scene(&scene);
        let mut moved = scene.clone();
        moved.camera.position = s.center + (s.up + tangents(s.up).0 * (2.0 * km / 3.0)).normalize() * (s.surface + 300.0 * s.metre());
        assert_eq!(crate::storm::StormFrame::for_scene(&moved), f);
    }

    #[test]
    fn the_environment_light_works_near_the_ground() {
        let mut scene = space_scene();
        scene.sky.environment = true;
        scene.sky.clouds.enabled = true;
        // From orbit: no environment (the light depends on the place).
        assert!(!crate::sky_env::active(&scene));
        // On the day side near the ground: the sky above is blue and brighter than the ground.
        let sun = scene.sky.sun_dir();
        let s = planet_spot(&scene, sun * 3.0).unwrap();
        scene.camera.position = s.center + s.up * (s.surface + 300.0 * s.metre());
        crate::sky::sync_sun(&mut scene);
        assert!(crate::sky_env::active(&scene));
        assert_eq!(scene.lighting.sky_color, [0.0; 3]);
        let env = crate::sky_env::for_scene(&scene).expect("environment");
        let up = crate::sky_env::irradiance(&env, s.up);
        let down = crate::sky_env::irradiance(&env, -s.up);
        let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        // Without the environment the ambient sky is the day sky over the ground under the
        // sun: the same order of light.
        let mut plain = scene.clone();
        plain.sky.environment = false;
        crate::sky::sync_sun(&mut plain);
        let noon = plain.lighting.sky_color.map(|c| c as f64);
        assert!(lum(up) > 0.2 * lum(noon) && lum(up) < 3.0 * lum(noon), "{up:?} {noon:?}");
        assert!(lum(down) > 0.0 && up[2] / up[0] > down[2] / down[0], "{up:?} {down:?}");
        // Small moves keep the bake.
        let mut moved = scene.clone();
        moved.camera.position += tangents(s.up).0 * (20.0 * s.metre());
        assert!(std::sync::Arc::ptr_eq(&env, &crate::sky_env::for_scene(&moved).unwrap()));
    }

    #[test]
    fn the_aurora_rings_the_poles() {
        let mut scene = space_scene();
        scene.sky.aurora.amount = 1.0;
        assert!(crate::Program::for_scene(&scene).aurora);
        let sky = crate::sky::SkyFrame::for_scene(&scene);
        // Not in the sky behind the planet: the rings carry it.
        assert!(sky.night.aurora_planet);
        assert_eq!(crate::night::aurora(&sky.night, v3(0.0, 0.0, 1.0)), [0.0; 3]);
        let pf = PlanetFrame::for_scene(&scene, &[]).unwrap();
        let a = pf.aurora.unwrap();
        // Looking straight down onto the rings (both poles) from above: light; onto the
        // equator: none.
        let look = |colat: f64, lon: f64| {
            let (s, c) = colat.to_radians().sin_cos();
            let (sl, cl) = lon.to_radians().sin_cos();
            let dir = v3(s * cl, s * sl, c);
            pf.aurora_light(&sky.night, pf.center + dir * (pf.ground * 1.5), -dir, f64::MAX)
        };
        let ring = a.ring.to_degrees();
        let brightest = |colat: f64| (0..36).map(|k| look(colat, k as f64 * 10.0)[1]).fold(0.0, f64::max);
        assert!(brightest(ring) > 0.0 && brightest(180.0 - ring) > 0.0);
        assert_eq!(brightest(90.0), 0.0);
        // The ground in front of the shell hides it.
        let dir = v3(a.ring.sin(), 0.0, a.ring.cos());
        assert_eq!(pf.aurora_light(&sky.night, pf.center + dir * (pf.ground * 1.5), -dir, pf.ground * 0.4), [0.0; 3]);
    }

    #[test]
    fn close_to_a_planet_auto_stays_in_single_precision() {
        // Double precision only refines the main fractal: near the planet ground (a composed
        // object) Auto must not switch the shader, neither looking at the ground nor at the sky.
        let mut scene = space_scene();
        scene.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
        let prog = crate::Program::for_scene(&scene);
        for _ in 0..6 {
            let (t, _) = crate::render::cpu::pick(&scene, 0.0, 0.0, 1024, 1024).expect("ground");
            scene.camera.position += scene.camera.forward * (t * 0.9);
        }
        assert!(crate::render::zoom_ratio(&scene, &prog, 720) >= 1.0);
        assert!(!crate::render::wants_double(&scene, &prog, 720));
        scene.camera.look_at(scene.camera.position * 2.0, v3(0.0, 0.0, 1.0));
        assert!(!crate::render::wants_double(&scene, &prog, 720));
    }

    #[test]
    fn around_a_planet_the_sky_is_space() {
        let mut scene = space_scene();
        let f = crate::sky::SkyFrame::for_scene(&scene);
        assert!(f.space);
        // No flat air and no ground below the horizon: only the sources remain.
        assert_eq!(crate::sky::air(&f, v3(0.3, 0.2, 0.5).normalize()), [0.0; 3]);
        assert_eq!(crate::sky::air(&f, v3(0.3, 0.2, -0.5).normalize()), [0.0; 3]);
        // All stars from space; none under the day sky on the ground under the sun, nor a few
        // kilometres up; some again high up in thin air.
        assert_eq!(star_visibility(&scene), Some(1.0));
        let sun = scene.sky.sun_dir();
        let km = planet_km(3.0);
        for (alt, lo, hi) in [(0.3, 0.0, 0.0), (3.0, 0.0, 0.0), (14.0, 0.5, 1.0)] {
            scene.camera.position = sun * (3.0 + alt * km);
            let v = star_visibility(&scene).unwrap();
            assert!((lo..=hi).contains(&v), "{alt} km: {v}");
        }
        // The sun lights the scene unreddened, the ambient light is the planet's blue day sky.
        assert!(crate::sky::sync_sun(&mut scene));
        let l = &scene.lighting;
        assert!(l.lights[0].intensity > 2.0);
        assert!(l.sky_color[2] > l.sky_color[0] && l.sky_color[0] > 0.0);
    }

    #[test]
    fn city_lights_lie_on_low_land_and_shine_at_night() {
        let a = PlanetPreset::Earthlike.primitive().params();
        let wf = crate::night::WindowFrame::for_scene(&crate::scene::Scene {
            windows: crate::night::WindowLights { enabled: true, ..Default::default() },
            objects: space_scene().objects,
            ..Default::default()
        })
        .expect("window lights");
        assert!(wf.planet_dusk);
        let (mut lit, mut sea_lit, mut day_lit) = (0, 0, 0);
        for i in 0..4000 {
            let u = random_dir(i, 9);
            let h0 = planet_height(&a, u, 16.0);
            // From afar (a pixel of 0.002 radii): their mean glow.
            let w = city_light(&a, u * (1.0 + h0), 0.002, &wf, -0.5);
            if w.iter().any(|v| *v > 0.0) {
                lit += 1;
                if h0 < a[7] {
                    sea_lit += 1;
                }
            }
            if city_light(&a, u * (1.0 + h0), 0.002, &wf, 0.5).iter().any(|v| *v > 0.0) {
                day_lit += 1;
            }
        }
        assert!(lit > 100, "{lit} lit");
        assert_eq!(sea_lit, 0);
        assert_eq!(day_lit, 0);
    }

    #[test]
    fn the_clouds_wrap_the_planet_as_a_shell() {
        let mut scene = space_scene();
        scene.sky.clouds.enabled = true;
        scene.sky.clouds.coverage = 0.8;
        let f = crate::sky::SkyFrame::for_scene(&scene);
        let cf = crate::clouds::CloudFrame::for_scene(&scene, &f).expect("clouds");
        assert!(cf.shell());
        let km = planet_km(3.0);
        assert!((cf.base - scene.sky.clouds.base * km).abs() < 1e-12);
        let (mut inside, mut found) = (0, 0);
        for i in 0..400 {
            let u = random_dir(i, 4);
            // Never below the base or above the top.
            for h in [cf.base * 0.9, cf.top * 1.05] {
                assert_eq!(crate::clouds::density(&cf, u * (3.0 + h), true, 0.0), 0.0);
            }
            let mid = u * (3.0 + 0.5 * (cf.base + cf.top));
            if crate::clouds::density(&cf, mid, true, 0.0) > 0.0 {
                inside += 1;
            }
            // From far outside, toward the middle of the shell, the march finds them.
            let o = u * 12.0;
            let (keep, _) = crate::clouds::march(&cf, o, (mid - o).normalize(), f64::MAX, 0.5, [0.0; 3], &[]);
            if keep < 1.0 {
                found += 1;
            }
        }
        assert!(inside > 50 && found > 50, "{inside} inside, {found} found");
        // From afar the shapes blend into their mean: no noise left between close points.
        let p = random_dir(1, 4) * (3.0 + 0.4 * cf.base + 0.6 * cf.top);
        let e = random_dir(2, 5).cross(p).normalize() * (cf.size * 0.05);
        let (a, b) = (crate::clouds::density(&cf, p, true, 5.0), crate::clouds::density(&cf, p + e, true, 5.0));
        assert!((a - b).abs() < 0.05, "{a} {b}");
    }

    #[test]
    fn the_cirrus_forms_a_shell_seen_from_orbit_and_from_the_ground() {
        let mut scene = space_scene();
        scene.sky.clouds.enabled = true;
        scene.sky.clouds.coverage = 0.0;
        scene.sky.clouds.cirrus = 1.0;
        let f = crate::sky::SkyFrame::for_scene(&scene);
        let mut cf = crate::clouds::CloudFrame::for_scene(&scene, &f).expect("clouds");
        let rc = 3.0 + cf.cirrus_height;
        // Patches of streaks: some rays from orbit and from the ground meet them, others not.
        let (mut orbit, mut ground) = (Vec::new(), Vec::new());
        for i in 0..300 {
            let u = random_dir(i, 7);
            let o = u * 12.0;
            orbit.push(crate::clouds::march(&cf, o, (u * rc - o).normalize(), f64::MAX, 0.5, [0.0; 3], &[]).0);
            let g = u * 3.01;
            ground.push(crate::clouds::march(&cf, g, (u + random_dir(i, 8) * 0.3).normalize(), f64::MAX, 0.5, [0.0; 3], &[]).0);
        }
        for keeps in [&orbit, &ground] {
            let hit = keeps.iter().filter(|k| **k < 0.95).count();
            assert!(hit > 15 && hit < 285, "{hit} of 300");
        }
        // A ray that ends before the shell (on the ground, from below) does not meet it.
        assert_eq!(crate::clouds::march(&cf, v3(0.0, 0.0, 3.01), v3(0.0, 0.0, 1.0), 0.001, 0.5, [0.0; 3], &[]).0, 1.0);
        // Far away the streaks blend into their mean.
        cf.camera = v3(0.0, 0.0, 30.0);
        cf.lod = 1e-2;
        let p = random_dir(3, 9) * rc;
        let e = random_dir(4, 9).cross(p).normalize() * (cf.size * 0.1);
        let (a, b) = [p, p + e].map(|p| crate::clouds::march(&cf, p * 1.001 + p.normalize() * 0.01, -p.normalize(), 0.02, 0.5, [0.0; 3], &[]).0).into();
        assert!((a - b).abs() < 0.05, "{a} {b}");
    }

    #[test]
    fn the_weather_works_over_the_ground_under_the_camera() {
        let mut scene = space_scene();
        scene.sky.weather.apply_preset("Downpour");
        // From orbit: no weather.
        assert!(crate::weather::WeatherFrame::for_scene(&scene, [1.0; 3]).is_none());
        // On the ground: its frame has z up over the mean ground.
        let up = v3(0.3, -0.5, 0.8).normalize();
        scene.camera.position = up * (3.0 + 0.01);
        let wf = crate::weather::WeatherFrame::for_scene(&scene, [1.0; 3]).expect("weather");
        // The frame of the ground at the camera, z the height over the mean ground.
        let q = wf.to_local(up * 3.02);
        let km = planet_km(3.0);
        assert!((q.z - 0.02).abs() < 1e-6 * km && q.x.abs() < 1e-6 * km && q.y.abs() < 1e-6 * km, "{q:?}");
        assert!((wf.dir_local(up).z - 1.0).abs() < 1e-12);
        // The particles, the snow patches and the rain rings stay where they are while the
        // camera flies: seen from 1.3 and 7 km away the same ray meets the same drops.
        let mut snowy = scene.clone();
        snowy.sky.weather.snow_cover = 0.6;
        let from = |s: &crate::Scene, east: f64| {
            let mut s = s.clone();
            let (t, _) = tangents(up);
            s.camera.position = (up + t * (east * km / 3.0)).normalize() * (3.0 + 0.01);
            // Without the streaks: they turn with the down at the camera (a slow, steady turn).
            // Larger drops in every cell, so the ray surely meets some.
            let f = crate::weather::WeatherFrame::for_scene(&s, [1.0; 3]).expect("weather");
            crate::weather::WeatherFrame { streak: 0.0, share: 1.0, opacity: 1.0, radius: f.radius * 8.0, ..f }
        };
        let p = up * (3.0 + 0.002) + tangents(up).1 * (0.3 * km);
        let d = v3(0.2, 0.7, -0.3).normalize();
        let (a, b, c) = (from(&snowy, 0.0), from(&snowy, 1.3), from(&snowy, 7.0));
        let look = |f: &crate::weather::WeatherFrame| {
            let (keep, _) = crate::weather::particles(f, p, d, 0.05 * km, 1e-5);
            let (sn, rp) = (crate::weather::snow(f, p, v3(0.0, 0.0, 1.0)), crate::weather::ripples(f, p));
            (keep, sn, f.lat.world(v3(rp.0, rp.1, 0.0)), rp.2)
        };
        let (la, lb, lc) = (look(&a), look(&b), look(&c));
        assert!(la.0 < 1.0 - 1e-6, "the test ray meets drops: {}", la.0);
        for l in [lb, lc] {
            assert!((l.0 - la.0).abs() < 1e-6 && (l.1 - la.1).abs() < 1e-6 && (l.2 - la.2).length() < 1e-6 && (l.3 - la.3).abs() < 1e-6, "{la:?} vs {l:?}");
        }
        // Drops in metres of the planet.
        assert!(wf.radius < 1e-6);
    }
}
