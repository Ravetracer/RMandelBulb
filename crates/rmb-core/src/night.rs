// SPDX-License-Identifier: LGPL-2.1-or-later

//! Night scenes: the moon (phase, glow, its light on the air and on the scene), the Milky Way
//! (a glowing band with dust lanes and a denser star field), the aurora (curtains along the
//! magnetic field lines, colored by height) and window lights (lit windows in a grid of cells
//! on the surfaces, switched on as the sky darkens).
//!
//! The sky parts are evaluated in `sky::radiance` from the values of [`NightFrame`] (part of
//! `sky::SkyFrame`); the window lights in the surface shading from [`WindowFrame`]. march.wgsl
//! mirrors all of them (`night_*`, `aurora`, `window_light`).

use serde::{Deserialize, Serialize};

use crate::math::{V3, v3};
use crate::render::{hash3, value_noise};

/// The moon (`Sky::moon`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moon {
    pub enabled: bool,
    /// Age in cycles: 0 new moon, 0.25 first quarter, 0.5 full moon, 0.75 last quarter.
    pub phase: f64,
    /// With the sun placed by the time of day: the moon follows it by its phase (a full moon
    /// rises at sunset). Otherwise (or with a manually placed sun) azimuth and elevation.
    pub follow_sun: bool,
    pub azimuth: f64,
    pub elevation: f64,
    /// Angular diameter in degrees (the real moon: 0.52).
    pub size: f64,
    pub brightness: f64,
    pub color: [f32; 3],
    /// How strongly the dark patches (maria) show.
    pub detail: f64,
    /// Halo of moonlight in the air around the disk.
    pub glow: f64,
    /// At night the moon lights the scene as light 1 (with the sun lighting the scene).
    pub light: bool,
    pub light_strength: f64,
}

impl Default for Moon {
    fn default() -> Self {
        Moon {
            enabled: false,
            phase: 0.5,
            follow_sun: true,
            azimuth: 120.0,
            elevation: 30.0,
            size: 2.0,
            brightness: 1.0,
            color: [0.92, 0.95, 1.0],
            detail: 0.6,
            glow: 0.5,
            light: true,
            light_strength: 1.0,
        }
    }
}

impl Moon {
    /// Share of the disk that is lit (0 new .. 1 full).
    pub fn lit_share(&self) -> f64 {
        (1.0 - (std::f64::consts::TAU * self.phase).cos()) * 0.5
    }
}

/// The Milky Way (`Sky::milky_way`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MilkyWay {
    /// Brightness of the band (0: none).
    pub amount: f64,
    /// Where the band lies: the direction of its pole (degrees from +x, above the horizon).
    pub pole_azimuth: f64,
    pub pole_elevation: f64,
    /// Where along the band its bright core is (degrees).
    pub center: f64,
    /// Half width of the band in degrees.
    pub width: f64,
    /// How much the dark dust lanes hide.
    pub dust: f64,
    /// More and fainter stars along the band.
    pub stars: f64,
    pub color: [f32; 3],
}

impl Default for MilkyWay {
    fn default() -> Self {
        MilkyWay { amount: 0.0, pole_azimuth: 200.0, pole_elevation: 25.0, center: 30.0, width: 12.0, dust: 0.7, stars: 1.0, color: [1.0, 1.0, 1.0] }
    }
}

/// The aurora (`Sky::aurora`): curtains of light high above the ground, in the direction of
/// the magnetic pole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aurora {
    /// Brightness (0: none).
    pub amount: f64,
    /// Direction of its middle, degrees from north (`Sky::north`).
    pub direction: f64,
    /// How far away its middle is, in heights of its lower edge (far: low above the horizon).
    pub distance: f64,
    /// Width of the area with curtains (same units).
    pub spread: f64,
    /// Height of the curtains over their lower edge (same units).
    pub height: f64,
    /// Size of the folds.
    pub scale: f64,
    /// Color at the lower edge and at the top.
    pub color_low: [f32; 3],
    pub color_high: [f32; 3],
    /// How fast the curtains move and change.
    pub speed: f64,
    pub seed: u32,
    /// Seconds (animations advance it by one per second).
    pub time: f64,
}

impl Default for Aurora {
    fn default() -> Self {
        Aurora {
            amount: 0.0,
            direction: 0.0,
            distance: 3.0,
            spread: 2.0,
            height: 0.8,
            scale: 1.0,
            color_low: [0.25, 1.0, 0.5],
            color_high: [0.85, 0.2, 0.75],
            speed: 1.0,
            seed: 1,
            time: 0.0,
        }
    }
}

/// Lit windows on the surfaces (`Scene::windows`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowLights {
    pub enabled: bool,
    /// Width of a window's cell (world units) and the height of a floor over it.
    pub size: f64,
    pub aspect: f64,
    /// Share of the cell taken by the glass.
    pub window: f64,
    /// Share of the windows that are lit.
    pub share: f64,
    /// Share of the warm windows; their color and the cold windows' color.
    pub warm: f64,
    pub warm_color: [f32; 3],
    pub cold_color: [f32; 3],
    pub brightness: f64,
    /// How much darker single windows may be.
    pub variation: f64,
    /// Share of the lit windows that flicker like a television (in animations).
    pub flicker: f64,
    /// How often a window switches on or off, per minute (in animations).
    pub switching: f64,
    /// With the sky: the windows light up one by one as the sun sets.
    pub dusk: bool,
    /// On the other objects too (not only the main fractal).
    pub objects: bool,
    pub seed: u32,
    /// Seconds (animations advance it by one per second).
    pub time: f64,
}

impl WindowLights {
    pub fn is_default(&self) -> bool {
        *self == WindowLights::default()
    }
}

impl Default for WindowLights {
    fn default() -> Self {
        WindowLights {
            enabled: false,
            size: 0.02,
            aspect: 1.3,
            window: 0.55,
            share: 0.35,
            warm: 0.75,
            warm_color: [1.0, 0.62, 0.3],
            cold_color: [0.62, 0.78, 1.0],
            brightness: 3.0,
            variation: 0.6,
            flicker: 0.05,
            switching: 0.0,
            dusk: true,
            objects: false,
            seed: 1,
            time: 0.0,
        }
    }
}

pub(crate) fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A unit vector from azimuth (degrees from +x) and elevation (degrees).
fn direction(azimuth: f64, elevation: f64) -> V3 {
    let (az, el) = (azimuth.to_radians(), elevation.to_radians());
    v3(el.cos() * az.cos(), el.cos() * az.sin(), el.sin())
}

/// Two unit vectors perpendicular to `n` and to each other (the first one horizontal when
/// it can be).
fn basis(n: V3) -> (V3, V3) {
    let a = n.cross(v3(0.0, 0.0, 1.0));
    let a = if a.length() > 1e-6 { a.normalize() } else { v3(1.0, 0.0, 0.0) };
    (a, a.cross(n))
}

/// Fractal value noise (0..1 on average 0.5) of `octaves` octaves.
fn fbm(p: V3, octaves: u32) -> f64 {
    let (mut s, mut w, mut sum, mut q) = (0.0, 1.0, 0.0, p);
    for _ in 0..octaves {
        s += value_noise(q.to_array()) * w;
        sum += w;
        w *= 0.5;
        q = q * 2.03;
    }
    s / sum
}

/// The direction toward the moon (world; z up).
pub fn moon_dir(sky: &crate::sky::Sky) -> V3 {
    let m = &sky.moon;
    if m.follow_sun && sky.placement == crate::sky::SunPlacement::TimeOfDay {
        // On the ecliptic `phase` turns behind the sun: it crosses the sky that many days
        // later in the year and that many hours later in the day.
        let (e, n, u) = crate::sky::solar_enu(sky.latitude, sky.day + m.phase * 365.25, sky.hour - m.phase * 24.0);
        let a = sky.north.to_radians();
        let north = v3(a.cos(), a.sin(), 0.0);
        let east = v3(a.sin(), -a.cos(), 0.0);
        (east * e + north * n + v3(0.0, 0.0, u)).normalize()
    } else {
        direction(m.azimuth, m.elevation)
    }
}

/// Radiance of the moon's disk per unit of brightness at night.
const MOON_DISK: f64 = 2.0;
/// Its share by day (the eye adapts to the bright sky).
const MOON_DAY: f64 = 0.35;
/// The moonlit air per unit of brightness (the sun's is `sky::SUN_SCALE`).
const MOON_AIR: f64 = 0.03;
/// Moonlight at the ground per unit of brightness (the sun's at noon is about 1).
const MOON_LIGHT: f64 = 0.04;
/// The earth's light on the moon's dark part.
const EARTHSHINE: f64 = 0.025;
/// Milky Way radiance per unit of amount.
const MILKY: f64 = 0.04;
/// Aurora radiance per unit of amount, samples along a ray.
pub const AURORA: f64 = 0.8;
pub const AURORA_STEPS: u32 = 32;
/// Second star layer along the Milky Way: cells per unit of direction.
pub const FAINT_STAR_CELLS: f64 = 330.0;

/// The night sky prepared for a frame (part of `sky::SkyFrame`; renderer.rs `night_gpu`
/// sends the same values).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NightFrame {
    /// The moon: on, direction, cosine and sine of its radius, disk color × brightness, the
    /// direction its light comes from (toward its lit part), the dark patches, its frame (for
    /// the patches), the light it sends into the air.
    pub moon: bool,
    pub moon_dir: V3,
    pub moon_cos: f64,
    pub moon_sin: f64,
    pub moon_disk: [f64; 3],
    pub moon_lit: V3,
    pub moon_detail: f64,
    pub moon_right: V3,
    pub moon_up: V3,
    pub moon_air: [f64; 3],
    /// Strength of its halo (lit share, above the horizon).
    pub moon_halo: f64,
    /// The moon's light at the ground (light 1 at night), before its strength.
    pub moon_light: [f64; 3],
    /// The Milky Way: amount × brightness (0: none), its pole, the axis toward its core, the
    /// band's half width (radians), dust, faint star share, color.
    pub milky: f64,
    pub milky_pole: V3,
    pub milky_a: V3,
    pub milky_b: V3,
    pub milky_width: f64,
    pub milky_dust: f64,
    pub milky_stars: f64,
    pub milky_color: [f64; 3],
    /// The aurora: amount × brightness (0: none), the horizontal axes toward its middle and
    /// across, distance, spread, height, fold size, colors, time.
    pub aurora: f64,
    pub aurora_n: [f64; 2],
    pub aurora_e: [f64; 2],
    pub aurora_distance: f64,
    pub aurora_spread: f64,
    pub aurora_height: f64,
    pub aurora_scale: f64,
    pub aurora_low: [f64; 3],
    pub aurora_high: [f64; 3],
    pub aurora_time: f64,
    /// Around a planet the aurora rings its poles (`PlanetFrame::aurora_light`), not the sky.
    pub aurora_planet: bool,
}

impl NightFrame {
    /// `scale`: the sky's brightness scale; `night`: 0 by day .. 1 at night (the sun's
    /// twilight fade); `ext`: the air's optical depth per channel at the zenith.
    /// `space`: seen from space around a planet (no air: no halo, no light in the air, no
    /// aurora; the moon is never below a horizon).
    pub fn new(sky: &crate::sky::Sky, sun: V3, scale: f64, night: f64, ext: [f64; 3], space: bool) -> NightFrame {
        let mut f = NightFrame::default();
        let m = &sky.moon;
        if m.enabled && m.brightness > 0.0 {
            let d = moon_dir(sky);
            let half = (m.size.max(0.01) * 0.5).to_radians();
            // Toward the lit part: from the viewer's side (full moon) to behind the moon
            // (new moon), turned toward the sun.
            let alpha = std::f64::consts::PI * (1.0 - 2.0 * m.phase.rem_euclid(1.0)).abs();
            let s = sun - d * sun.dot(d);
            let s = if s.length() > 1e-6 { s.normalize() } else { basis(d).1 };
            let (right, up) = basis(d);
            let b = m.brightness.max(0.0) * scale / crate::sky::SUN_SCALE;
            let color = m.color.map(|c| c as f64);
            let lit = m.lit_share();
            // Light from the moon through the air above the horizon (half the air mass for
            // the air it lights, all of it for the ground).
            let above = if space { 1.0 } else { smoothstep(-1.0, 1.0, d.z.clamp(-1.0, 1.0).asin().to_degrees()) };
            let mass = crate::sky::air_mass(d.z.max(0.005));
            let through = |share: f64| [0, 1, 2].map(|k| (-ext[k] * mass * share).exp());
            let (ta, tg) = (through(0.5), through(1.0));
            f = NightFrame {
                moon: true,
                moon_dir: d,
                moon_cos: half.cos(),
                moon_sin: half.sin(),
                moon_disk: color.map(|c| c * b * MOON_DISK * (MOON_DAY + (1.0 - MOON_DAY) * night)),
                moon_lit: d * -alpha.cos() + s * alpha.sin(),
                moon_detail: m.detail.clamp(0.0, 1.0),
                moon_right: right,
                moon_up: up,
                moon_air: if space { [0.0; 3] } else { [0, 1, 2].map(|k| color[k] * b * crate::sky::SUN_SCALE * MOON_AIR * lit * ta[k] * above) },
                moon_light: [0, 1, 2].map(|k| color[k] * b * MOON_LIGHT * lit * tg[k] * above),
                moon_halo: if space { 0.0 } else { m.glow.max(0.0) * lit * above },
                ..f
            };
        }
        let mw = &sky.milky_way;
        if mw.amount > 0.0 {
            let pole = direction(mw.pole_azimuth, mw.pole_elevation);
            let (a, b) = basis(pole);
            let c = mw.center.to_radians();
            let (a, b) = (a * c.cos() + b * c.sin(), b * c.cos() - a * c.sin());
            f.milky = mw.amount * scale / crate::sky::SUN_SCALE;
            f.milky_pole = pole;
            f.milky_a = a;
            f.milky_b = b;
            f.milky_width = mw.width.max(1.0).to_radians();
            f.milky_dust = mw.dust.clamp(0.0, 1.0);
            f.milky_stars = mw.stars.max(0.0);
            f.milky_color = mw.color.map(|c| c as f64);
        }
        let au = &sky.aurora;
        if au.amount > 0.0 {
            f.aurora_planet = space;
            let a = (sky.north + au.direction).to_radians();
            f.aurora = au.amount * scale / crate::sky::SUN_SCALE;
            f.aurora_n = [a.cos(), a.sin()];
            f.aurora_e = [a.sin(), -a.cos()];
            f.aurora_distance = au.distance.max(0.0);
            f.aurora_spread = au.spread.max(0.05);
            f.aurora_height = au.height.max(0.05);
            f.aurora_scale = au.scale.max(0.05);
            f.aurora_low = au.color_low.map(|c| c as f64);
            f.aurora_high = au.color_high.map(|c| c as f64);
            // The seed moves the pattern far away in the noise.
            f.aurora_time = au.time * au.speed + (au.seed % 1000) as f64 * 17.0;
        }
        f
    }
}

/// The moon's disk seen along `d` (`None` beside it): its radiance before the atmosphere's
/// transmittance (mirrors march.wgsl `night_moon`).
pub fn moon_disk(f: &NightFrame, d: V3) -> Option<[f64; 3]> {
    let mu = d.dot(f.moon_dir);
    if !f.moon || mu <= f.moon_cos {
        return None;
    }
    // The point of the sphere seen there (its near side faces the viewer).
    let o = (d - f.moon_dir * mu) * (1.0 / f.moon_sin);
    let r2 = o.dot(o).min(1.0);
    let n = o - f.moon_dir * (1.0 - r2).sqrt();
    let ndl = n.dot(f.moon_lit);
    // An even disk (Lommel-Seeliger more than Lambert) with a sharp terminator.
    let light = smoothstep(-0.04, 0.06, ndl) * (0.6 + 0.4 * ndl.max(0.0).sqrt()) + EARTHSHINE;
    // Dark patches fixed on the moon.
    let q = v3(n.dot(f.moon_right), n.dot(f.moon_up), -n.dot(f.moon_dir));
    let maria = smoothstep(0.45, 0.62, fbm(q * 2.2 + v3(3.1, 1.7, 5.3), 3));
    let craters = fbm(q * 9.0, 2);
    let albedo = 1.0 - f.moon_detail * (0.42 * maria + 0.25 * (craters - 0.5));
    let edge = smoothstep(1.0, 0.94, r2.sqrt());
    Some(f.moon_disk.map(|c| c * light * albedo * edge))
}

/// The moon's halo in the air along `d` (mirrors march.wgsl `night_glow`).
pub fn moon_glow(f: &NightFrame, d: V3) -> [f64; 3] {
    if f.moon_halo <= 0.0 {
        return [0.0; 3];
    }
    // Angle from the moon's middle in radii.
    let x = (1.0 - d.dot(f.moon_dir)).max(0.0).sqrt() / (1.0 - f.moon_cos).max(1e-12).sqrt();
    let h = f.moon_halo * (0.06 * (-(x - 1.0).max(0.0) / 2.0).exp() + 0.02 / (1.0 + 0.01 * x * x));
    f.moon_disk.map(|c| c * h)
}

/// The Milky Way along `d`: its glow and how much of the band is there (0..1, for the
/// stars) (mirrors march.wgsl `night_milky`).
pub fn milky(f: &NightFrame, d: V3) -> ([f64; 3], f64) {
    if f.milky <= 0.0 {
        return ([0.0; 3], 0.0);
    }
    let lat = d.dot(f.milky_pole).clamp(-1.0, 1.0).asin();
    let band = (-(lat / f.milky_width).powi(2)).exp();
    if band < 1e-3 {
        return ([0.0; 3], 0.0);
    }
    let lon = d.dot(f.milky_b).atan2(d.dot(f.milky_a));
    let core = (-(lon / 0.7).powi(2)).exp() * (-(lat / (f.milky_width * 1.4)).powi(2)).exp();
    let mottle = fbm(d * 7.0, 4);
    // Dust lanes stretched along the band.
    let q = v3(d.dot(f.milky_a) * 8.0, d.dot(f.milky_b) * 8.0, lat / f.milky_width * 2.5);
    let lanes = smoothstep(0.42, 0.7, fbm(q + v3(5.2, 1.3, 7.7), 3)) * (-(lat / (f.milky_width * 0.45)).powi(2)).exp();
    let glow = (band * (0.3 + 1.2 * mottle) + 1.5 * core) * (1.0 - f.milky_dust * lanes);
    // Bluish white along the band, warmer toward the core.
    let tint = [0.82 + 0.18 * core, 0.86 + 0.02 * core, 1.0 - 0.3 * core];
    ([0, 1, 2].map(|k| glow * tint[k] * f.milky_color[k] * f.milky * MILKY), band * (1.0 - f.milky_dust * 0.6 * lanes))
}

/// The aurora's light along `d` (above the horizon) (mirrors march.wgsl `night_aurora`).
pub fn aurora(f: &NightFrame, d: V3) -> [f64; 3] {
    if f.aurora <= 0.0 || f.aurora_planet || d.z <= 0.0 {
        return [0.0; 3];
    }
    let horizon = smoothstep(0.0, 0.06, d.z);
    // The curtains hang from height 1 to 1 + height; the ray crosses that slab from t0 to t1.
    let (t0, t1) = (1.0 / d.z, (1.0 + f.aurora_height) / d.z);
    let reach = f.aurora_distance + 3.0 * f.aurora_spread;
    let flat = (d.x * d.x + d.y * d.y).sqrt();
    if t0 * flat > reach * 1.5 {
        return [0.0; 3];
    }
    let n = AURORA_STEPS;
    let dt = (t1 - t0) / n as f64;
    // A dither per direction (antialiasing samples get others).
    let j = hash3((d.x * 20000.0).floor() as i32, (d.y * 20000.0).floor() as i32, (d.z * 20000.0).floor() as i32) as f64;
    let s = 1.0 / f.aurora_scale;
    let tm = f.aurora_time;
    let mut c = [0.0; 3];
    for i in 0..n {
        let t = t0 + dt * (i as f64 + j);
        let (x, y) = (d.x * t, d.y * t);
        let along = x * f.aurora_e[0] + y * f.aurora_e[1];
        let across = x * f.aurora_n[0] + y * f.aurora_n[1] - f.aurora_distance;
        let mask = (-(across / f.aurora_spread).powi(2) - (along / (3.0 * f.aurora_spread)).powi(2)).exp();
        if mask < 1e-3 {
            continue;
        }
        let z = (d.z * t - 1.0) / f.aurora_height;
        // Folded sheets: ridges of a noise stretched along the curtains, bent by a slower one.
        let bend = value_noise([along * 0.35 * s, tm * 0.03, 7.1]) * 3.0;
        let v = value_noise([along * 0.25 * s, (across + bend) * 1.6 * s, tm * 0.05]);
        let ridge = (1.0 - (2.0 * v - 1.0).abs()).powi(5);
        // Rays along the field lines (vertical: the pattern does not depend on the height).
        let r = value_noise([along * 18.0 * s, across * 4.0 * s, tm * 0.3]);
        let rays = 0.2 + 0.8 * r * r;
        // A sharp lower edge, fading upward.
        let profile = smoothstep(0.0, 0.08, z) * (-2.5 * z).exp();
        let w = ridge * rays * mask * profile * dt;
        let high = smoothstep(0.15, 0.85, z);
        for (k, ck) in c.iter_mut().enumerate() {
            *ck += w * (f.aurora_low[k] + (f.aurora_high[k] - f.aurora_low[k]) * high);
        }
    }
    c.map(|v| v * f.aurora * AURORA * horizon)
}

/// The window lights prepared for a frame (renderer.rs `windows_gpu` sends the same values).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowFrame {
    pub size: f64,
    pub aspect: f64,
    pub window: f64,
    /// Share lit now (the dusk included).
    pub share: f64,
    pub warm: f64,
    pub warm_color: [f64; 3],
    pub cold_color: [f64; 3],
    pub brightness: f64,
    pub variation: f64,
    pub flicker: f64,
    /// Switch epochs per second, time, seed.
    pub switching: f64,
    pub time: f64,
    pub seed: i32,
    pub objects: bool,
    /// Around a planet the lights come on where the sun sets there (the share above is the
    /// full one).
    pub planet_dusk: bool,
}

impl WindowFrame {
    pub fn for_scene(scene: &crate::Scene) -> Option<WindowFrame> {
        let w = &scene.windows;
        if !w.enabled || w.share <= 0.0 || w.brightness <= 0.0 || w.size <= 0.0 {
            return None;
        }
        // The lights come on between the sun 4° above and 8° below the horizon.
        let planet = crate::planet::scene_planet(scene).is_some();
        let dusk = if w.dusk && scene.background.mode == crate::scene::BackgroundMode::Sky && !planet {
            let el = scene.sky.sun_dir().z.clamp(-1.0, 1.0).asin().to_degrees();
            smoothstep(4.0, -8.0, el)
        } else {
            1.0
        };
        let share = w.share.clamp(0.0, 1.0) * dusk;
        if share <= 0.0 {
            return None;
        }
        Some(WindowFrame {
            size: w.size,
            aspect: w.aspect.max(0.1),
            window: w.window.clamp(0.05, 0.98),
            share,
            warm: w.warm.clamp(0.0, 1.0),
            warm_color: w.warm_color.map(|c| c as f64),
            cold_color: w.cold_color.map(|c| c as f64),
            brightness: w.brightness,
            variation: w.variation.clamp(0.0, 1.0),
            flicker: w.flicker.clamp(0.0, 1.0),
            switching: w.switching.max(0.0) / 60.0,
            time: w.time,
            seed: (w.seed % 100_000) as i32,
            objects: w.objects,
            planet_dusk: planet && w.dusk,
        })
    }
}

/// Light of the windows at surface point `p` with the geometric normal `n`; `eps` is the
/// size of a pixel there (mirrors march.wgsl `window_light`).
pub fn window_light(f: &WindowFrame, p: V3, n: V3, eps: f64) -> [f64; 3] {
    // Only on steep faces.
    let steep = smoothstep(0.8, 0.5, n.z.abs());
    if steep <= 0.0 {
        return [0.0; 3];
    }
    // The face's axis: along x or y; its cells run across it and up.
    let (u, face) = if n.x.abs() >= n.y.abs() { (p.y * n.x.signum(), if n.x >= 0.0 { 0 } else { 1 }) } else { (-p.x * n.y.signum(), if n.y >= 0.0 { 2 } else { 3 }) };
    let (cu, cv) = (u / f.size, p.z / (f.size * f.aspect));
    let (iu, iv) = (cu.floor(), cv.floor());
    let (fu, fv) = (cu - iu, cv - iv);
    let (iu, iv) = (iu as i32, iv as i32);
    let h = |m: i32| hash3(iu.wrapping_add(m.wrapping_mul(7919)), iv.wrapping_add(f.seed.wrapping_mul(31)), face) as f64;
    // Switching: a new draw per epoch, the epochs of the windows offset from each other.
    let epoch = if f.switching > 0.0 { (f.time * f.switching + h(1)).floor() as i32 } else { 0 };
    let on = hash3(iu.wrapping_add(epoch.wrapping_mul(104_729)), iv.wrapping_add(f.seed.wrapping_mul(31)), face.wrapping_add(8)) as f64;
    // The mean light of a cell (far away the windows are smaller than a pixel).
    let mean = |b: f64| [0, 1, 2].map(|k| b * (f.warm * f.warm_color[k] + (1.0 - f.warm) * f.cold_color[k]));
    let fw = (eps * 1.5 / f.size).min(1.0);
    let far = smoothstep(0.12, 0.45, fw);
    let area = f.window * f.window;
    let far_light = mean(f.share * area * f.brightness * (1.0 - 0.5 * f.variation));
    let near = if far < 1.0 && on < f.share {
        // The glass: a rectangle in the middle of the cell, split by a bar.
        let half = f.window * 0.5;
        let a = smoothstep(half + fw, half - fw, (fu - 0.5).abs()) * smoothstep(half + fw / f.aspect, half - fw / f.aspect, (fv - 0.5).abs());
        let bar = smoothstep(0.02, 0.02 + 2.0 * fw, (fu - 0.5).abs());
        let mut b = f.brightness * (1.0 - f.variation * h(2)) * a * (0.35 + 0.65 * bar);
        let warm = h(3) < f.warm;
        let mut col = if warm { f.warm_color } else { f.cold_color };
        if h(4) < f.flicker {
            // A television: its light changes fast and turns bluish.
            let t = value_noise([f.time * 6.0 + h(5) * 100.0, iu as f64 * 0.1, iv as f64 * 0.1]);
            b *= 0.5 + 0.8 * t;
            col = [0.55, 0.7, 1.0];
        }
        // Lighter near the top of the window (a lamp on the ceiling).
        b *= 0.8 + 0.4 * fv;
        col.map(|c| c * b)
    } else {
        [0.0; 3]
    };
    [0, 1, 2].map(|k| (near[k] * (1.0 - far) + far_light[k] * far) * steep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::{Sky, SkyFrame, radiance};

    fn lum(c: [f64; 3]) -> f64 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    fn night_sky() -> Sky {
        Sky { hour: 23.0, latitude: 45.0, day: 172.0, stars: 0.0, ..Sky::default() }
    }

    #[test]
    fn a_full_moon_rises_at_sunset_and_lights_the_night() {
        let mut s = night_sky();
        s.moon.enabled = true;
        s.moon.phase = 0.5;
        // Opposite the sun.
        let m = moon_dir(&s);
        assert!(m.dot(s.sun_dir()) < -0.9, "{m:?} {:?}", s.sun_dir());
        let f = SkyFrame::new(&s);
        // The disk is bright, the sky around it glows, the sky far away is dark blue.
        let disk = radiance(&f, m);
        assert!(lum(disk) > 0.8, "{disk:?}");
        let near = radiance(&f, (m + v3(0.0, 0.0, 0.08)).normalize());
        let far = radiance(&f, (-m + v3(0.0, 0.0, 1.5)).normalize());
        assert!(lum(near) > lum(far), "{near:?} {far:?}");
        assert!(far[2] > far[0], "moonlit sky is bluish: {far:?}");
        // Without the moon the night is far darker.
        let dark = radiance(&SkyFrame::new(&night_sky()), (-m + v3(0.0, 0.0, 1.5)).normalize());
        assert!(lum(far) > 3.0 * lum(dark) + 1e-5, "{far:?} {dark:?}");
        // It drives light 1.
        let mut scene = crate::Scene::default();
        scene.background.mode = crate::scene::BackgroundMode::Sky;
        scene.sky = s;
        crate::sky::sync_sun(&mut scene);
        let l = &scene.lighting.lights[0];
        assert!((l.direction(&scene.camera) - m).length() < 1e-9 && l.intensity > 0.05 && l.intensity < 1.0, "{}", l.intensity);
    }

    #[test]
    fn the_phase_lights_the_side_toward_the_sun() {
        let mut s = night_sky();
        s.placement = crate::sky::SunPlacement::Manual;
        s.azimuth = 0.0;
        s.elevation = -20.0;
        s.moon = Moon { enabled: true, follow_sun: false, azimuth: 90.0, elevation: 40.0, phase: 0.25, detail: 0.0, glow: 0.0, ..Moon::default() };
        let f = SkyFrame::new(&s);
        let m = f.night.moon_dir;
        let (right, _) = basis(m);
        let off = f.night.moon_sin * 0.6;
        let side = |k: f64| lum(moon_disk(&f.night, (m + right * (off * k)).normalize()).unwrap());
        // The sun is at +x; `right` of a moon at +y points to +x or -x.
        let toward = if right.x > 0.0 { 1.0 } else { -1.0 };
        assert!(side(toward) > 5.0 * side(-toward), "{} {}", side(toward), side(-toward));
        // A new moon is dark, a full one lit across.
        s.moon.phase = 0.0;
        let f0 = SkyFrame::new(&s);
        assert!(lum(moon_disk(&f0.night, m).unwrap()) < 0.1);
        s.moon.phase = 0.5;
        let f1 = SkyFrame::new(&s);
        assert!(lum(moon_disk(&f1.night, (m + right * off).normalize()).unwrap()) > 0.5);
    }

    #[test]
    fn the_milky_way_and_the_aurora_show_at_night() {
        let mut s = night_sky();
        s.milky_way.amount = 1.0;
        s.milky_way.pole_elevation = 0.0;
        s.aurora.amount = 1.0;
        let f = SkyFrame::new(&s);
        // The band passes through the zenith (its pole lies on the horizon).
        let (glow, band) = milky(&f.night, v3(0.0, 0.0, 1.0));
        assert!(band > 0.5 && lum(glow) > 0.002, "{glow:?} {band}");
        let (off, _) = milky(&f.night, f.night.milky_pole);
        assert_eq!(off, [0.0; 3]);
        // The aurora lies toward north, low above the horizon; green below, none behind.
        let north = (s.north).to_radians();
        let mut best = 0.0f64;
        for i in 0..200 {
            let el = (5.0 + i as f64 * 0.2f64).to_radians();
            let d = v3(el.cos() * north.cos(), el.cos() * north.sin(), el.sin());
            let a = aurora(&f.night, d);
            if lum(a) > best {
                best = lum(a);
                assert!(a[1] >= a[0], "{a:?}");
            }
        }
        assert!(best > 0.01, "{best}");
        let south = v3(-north.cos(), -north.sin(), 0.5).normalize();
        assert!(lum(aurora(&f.night, south)) < 1e-3 * best);
    }

    #[test]
    fn windows_light_up_at_dusk() {
        let mut scene = crate::Scene::default();
        scene.windows.enabled = true;
        scene.windows.size = 0.1;
        scene.background.mode = crate::scene::BackgroundMode::Sky;
        scene.sky.hour = 12.0;
        assert!(WindowFrame::for_scene(&scene).is_none(), "off by day");
        scene.sky.hour = 23.0;
        let f = WindowFrame::for_scene(&scene).unwrap();
        // About the lit share of the glass of a wall lights up; none on a floor.
        let (mut lit, n) = (0, 20000);
        for i in 0..n {
            let p = v3(0.3, (i % 200) as f64 * 0.0137, (i / 200) as f64 * 0.0211);
            if lum(window_light(&f, p, v3(1.0, 0.0, 0.0), 1e-5)) > 0.01 {
                lit += 1;
            }
            assert_eq!(window_light(&f, p, v3(0.0, 0.0, 1.0), 1e-5), [0.0; 3]);
        }
        let expect = f.share * f.window * f.window;
        let got = lit as f64 / n as f64;
        assert!((got - expect).abs() < expect * 0.5, "{got} vs {expect}");
        // Far away (cells under a pixel) the mean light stays about the same.
        let mean_near: f64 = (0..n).map(|i| lum(window_light(&f, v3(0.3, (i % 200) as f64 * 0.0137, (i / 200) as f64 * 0.0211), v3(1.0, 0.0, 0.0), 1e-5))).sum::<f64>() / n as f64;
        let far = lum(window_light(&f, v3(0.3, 0.5, 0.5), v3(1.0, 0.0, 0.0), 1.0));
        assert!((far - mean_near).abs() < mean_near * 0.6, "{far} vs {mean_near}");
    }
}
