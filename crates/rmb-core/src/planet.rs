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

/// Most noise octaves.
pub const OCTAVES: usize = 16;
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

/// 3D value noise -1..1 with its gradient (quintic fade; corner values from `hash3`, the
/// seed's salt added to z).
fn noise3_d(p: V3, salt: i32) -> (f64, V3) {
    let (ix, iy, iz) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (fx, fy, fz) = (p.x - ix, p.y - iy, p.z - iz);
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let dfade = |t: f64| 30.0 * t * t * (t * (t - 2.0) + 1.0);
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let (du, dv, dw) = (dfade(fx), dfade(fy), dfade(fz));
    let (i, j, k) = (ix as i32, iy as i32, (iz as i32).wrapping_add(salt));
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
    let erosion = a[3].clamp(0.0, 1.0) * EROSION;
    let ridges = a[4].clamp(0.0, 1.0);
    let (salt, gain) = (salt(a), gain(a));
    let (mut sum, mut amp) = (0.0, 1.0);
    // Gradient of the octaves so far (each in its own units, turned back to the base frame).
    let mut g = V3::ZERO;
    let mut o = p;
    // Rows of the turn from the base frame to this octave's.
    let mut b = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for k in 0..OCTAVES {
        let w = (detail - k as f64).clamp(0.0, 1.0);
        if w <= 0.0 {
            break;
        }
        let off = k as f64 * 17.31;
        let (n, dn) = noise3_d(o + v3(off, -off, 0.5 * off), salt);
        let v = n + ridges * (1.0 - 2.0 * n.abs() - n);
        // Bᵀ · ∇n: the gradient in the base frame.
        g += v3(b[0][0] * dn.x + b[1][0] * dn.y + b[2][0] * dn.z, b[0][1] * dn.x + b[1][1] * dn.y + b[2][1] * dn.z, b[0][2] * dn.x + b[1][2] * dn.y + b[2][2] * dn.z);
        let gt = g - up * g.dot(up);
        sum += w * amp * v / (1.0 + erosion * gt.dot(gt));
        amp *= gain;
        o = turn(&TURN, o) * 2.0;
        b = [0, 1, 2].map(|r| [0, 1, 2].map(|c| TURN[r][0] * b[0][c] + TURN[r][1] * b[1][c] + TURN[r][2] * b[2][c]));
    }
    sum
}

/// Height of the ground above the radius in the direction `u` (unit vector, local), with
/// `detail` octaves.
pub fn planet_height(a: &[f64; 16], u: V3, detail: f64) -> f64 {
    let size = a[1].abs().max(1e-6);
    let mut p = u * (radius(a) / size);
    let warp = a[5].clamp(0.0, 1.0);
    if warp > 0.0 {
        let s = salt(a);
        let h = p * 0.5;
        let w = v3(noise3_d(h + v3(5.2, 1.3, 7.7), s + 5).0, noise3_d(h + v3(1.7, 9.2, 3.4), s + 6).0, noise3_d(h + v3(8.3, 2.8, 6.1), s + 7).0);
        p += w * (warp * 0.5);
    }
    a[0].abs() * 0.5 * relief(a, p, u, detail)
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
    (steep, height * 0.5 * top)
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

/// Two directions along the ground at the unit vector `u` (march.wgsl `planet_tangents`).
fn tangents(u: V3) -> (V3, V3) {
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
const HAZE_SCALE: f64 = 1.0 / 40.0;
/// Most steps along a ray through the air.
pub const MAX_AIR_STEPS: u32 = 64;
/// Steps of the march toward the sun.
const SUN_STEPS: usize = 6;

/// The planet as the renderers use it (world units): its ground sphere, its air and the sun
/// that lights it (the first directional light), and the level of detail.
#[derive(Clone, Debug, PartialEq)]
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
}

impl PlanetFrame {
    /// The first planet of the scene (None: none, or hidden) lit by the first directional
    /// light of `lights`.
    pub fn for_scene(scene: &crate::scene::Scene, lights: &[crate::render::FrameLight]) -> Option<PlanetFrame> {
        let o = scene.objects.iter().find(|o| o.enabled && matches!(o.shape, crate::compose::Shape::Primitive(Primitive::Planet { .. })))?;
        let crate::compose::Shape::Primitive(p @ Primitive::Planet { atmosphere, .. }) = &o.shape else { return None };
        let a = p.params();
        let size = o.transform.size();
        let scale = size.x.min(size.y).min(size.z);
        let ground = radius(&a) * scale;
        let air = atmosphere.enabled && atmosphere.thickness > 0.0 && atmosphere.density > 0.0;
        let thick = if air { atmosphere.thickness.clamp(0.001, 1.0) * ground } else { 0.0 };
        let (gas_h, haze_h) = ((thick * GAS_SCALE).max(1e-12), (thick * HAZE_SCALE).max(1e-12));
        let sun = lights.iter().position(|l| l.point.is_none());
        let (sun_dir, light) = sun.map_or((v3(0.0, 0.0, 1.0), [0.0; 3]), |i| (lights[i].dir.normalize(), lights[i].color));
        let k = std::f64::consts::PI * atmosphere.brightness.max(0.0);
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
        })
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
        for k in 0..40 {
            let a = random_params(k);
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
        for k in 0..12 {
            let a = random_params(k);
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
        let mut f2 = f.clone();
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
}
