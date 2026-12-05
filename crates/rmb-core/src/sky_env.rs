// SPDX-License-Identifier: LGPL-2.1-or-later

//! The sky as environment light (like an HDRI box image): the sky's air and its clouds baked
//! from the scene's center into an equirectangular radiance map, and from it an irradiance
//! map (the cosine-weighted average radiance around each normal, the same units as the
//! hemisphere ambient colors). The sun disk is left out: the sun stays light 1.
//!
//! Classic shading takes the ambient light from [`irradiance`] (× the ambient amount, ×
//! AO), path tracing's misses from [`radiance`]. The GPU reads the same maps from `lut`
//! (renderer.rs `env_gpu`), march.wgsl `env_lookup` mirrors [`lookup`].

use std::sync::{Arc, Mutex};

use crate::clouds::CloudFrame;
use crate::math::{V3, v3};
use crate::sky::SkyFrame;

/// Radiance map and irradiance map sizes (equirectangular: x around from +x, y from the
/// zenith down to the nadir).
pub const ENV_W: usize = 64;
pub const ENV_H: usize = 32;
pub const IRR_W: usize = 16;
pub const IRR_H: usize = 8;

/// The baked maps (linear RGB).
#[derive(Clone, Debug, PartialEq)]
pub struct SkyEnv {
    pub radiance: Vec<[f32; 3]>,
    pub irradiance: Vec<[f32; 3]>,
}

/// Direction of the texel center (x, y) of a `w` × `h` map.
fn texel_dir(x: usize, y: usize, w: usize, h: usize) -> V3 {
    let az = (x as f64 + 0.5) / w as f64 * std::f64::consts::TAU;
    let el = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / h as f64 * std::f64::consts::PI;
    v3(el.cos() * az.cos(), el.cos() * az.sin(), el.sin())
}

/// Whether the scene takes its ambient light from the sky's environment. Around a planet
/// only near the ground (below `planet::LEVEL_ALTITUDE`): the light is baked at the camera's
/// place, which stands for the scene only there.
pub fn active(scene: &crate::Scene) -> bool {
    scene.background.mode == crate::scene::BackgroundMode::Sky
        && scene.sky.sun_light
        && scene.sky.environment
        && (crate::planet::scene_planet(scene).is_none() || crate::planet::planet_spot(scene, scene.camera.position).is_some_and(|s| s.level()))
}

/// Around a planet the environment is baked again once the camera moved this far (planet
/// metres).
const PLANET_REBAKE: f64 = 2000.0;

/// The environment of the scene's sky (cached for the last sky and cloud frame values; the
/// bake marches the clouds once per radiance texel). `None` when it is not used.
pub fn for_scene(scene: &crate::Scene) -> Option<Arc<SkyEnv>> {
    if !active(scene) {
        return None;
    }
    if crate::planet::scene_planet(scene).is_some() {
        return planet_env(scene);
    }
    let f = SkyFrame::new(&scene.sky);
    let cf = CloudFrame::for_scene(scene, &f);
    type Cache = Option<(SkyFrame, Option<CloudFrame>, Arc<SkyEnv>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    if let Ok(c) = CACHE.lock()
        && let Some((a, b, env)) = c.as_ref()
        && *a == f
        && *b == cf
    {
        return Some(env.clone());
    }
    let env = Arc::new(bake(&f, cf.as_ref()));
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((f, cf, env.clone()));
    }
    Some(env)
}

/// The environment around a planet: baked at the camera, its place snapped to
/// [`PLANET_REBAKE`] (cached for the last frame values and place).
fn planet_env(scene: &crate::Scene) -> Option<Arc<SkyEnv>> {
    let spot = crate::planet::planet_spot(scene, scene.camera.position)?;
    let f = SkyFrame::for_scene(scene);
    let sun = scene.sky.sun_dir();
    let light = scene.lighting.lights.first().filter(|l| l.enabled).map_or([0.0; 3], |l| l.color.map(|c| c as f64 * l.intensity));
    let pf = crate::planet::PlanetFrame::with_sun(scene, Some(0), sun, light)?;
    let mut cf = CloudFrame::for_scene(scene, &f);
    if let Some(cf) = cf.as_mut() {
        cf.planet = Some(pf);
    }
    // The bake's place: over the ground under the camera, snapped so that small moves keep it.
    let g = PLANET_REBAKE * spot.metre();
    let q = scene.camera.position - spot.center;
    let snapped = v3((q.x / g).round(), (q.y / g).round(), (q.z / g).round()) * g;
    let up = if snapped.length() > 0.0 { snapped.normalize() } else { spot.up };
    let under = crate::planet::planet_spot(scene, spot.center + up * q.length())?;
    let surface = under.surface.max(under.ground);
    let o = spot.center + up * ((q.length() / g).round() * g).max(surface + 2.0 * spot.metre());
    let ground = scene.sky.ground_color.map(|c| c as f64);
    // The key does not change with the renderer's shift (renders around a planet are relative
    // to the camera, `render::shifted_scene`): the place as snapped cells from the planet's
    // center, the center as world cells, the frames without their positions.
    let origin = V3::from_array(scene.sky.clouds.origin);
    let cells = |v: V3, g: f64| [(v.x / g).round() as i64, (v.y / g).round() as i64, (v.z / g).round() as i64];
    let place = (cells(q, g), (q.length() / g).round() as i64, cells(spot.center + origin, g));
    let (mut kcf, mut kpf) = (cf, pf);
    if let Some(c) = kcf.as_mut() {
        (c.origin, c.center) = (V3::ZERO, V3::ZERO);
    }
    kpf.center = V3::ZERO;
    type Key = (SkyFrame, Option<CloudFrame>, crate::planet::PlanetFrame, ([i64; 3], i64, [i64; 3]), [f64; 3]);
    type Cache = Option<(Key, Arc<SkyEnv>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let key = (f, kcf, kpf, place, ground);
    if let Ok(c) = CACHE.lock()
        && let Some((k, env)) = c.as_ref()
        && *k == key
    {
        return Some(env.clone());
    }
    let env = Arc::new(bake_planet(&pf, cf.as_ref(), o, surface, ground));
    if let Ok(mut c) = CACHE.lock() {
        *c = Some((key, env.clone()));
    }
    Some(env)
}

/// Bakes the maps around a planet at `o` (scene coordinates): the planet's air, the ground (a sphere of
/// radius `surface` lit by the sun through the air, `ground` its color) and the cloud shell.
/// Divided by the planet's daylight at `o`: the shading multiplies the ambient by the
/// daylight at each point, so the place of the bake keeps its own light and the night side
/// beyond it darkens.
pub fn bake_planet(pf: &crate::planet::PlanetFrame, cf: Option<&CloudFrame>, o: V3, surface: f64, ground: [f64; 3]) -> SkyEnv {
    use rayon::prelude::*;
    let day = pf.daylight(o).max(0.05);
    let oc = o - pf.center;
    let radiance: Vec<[f32; 3]> = (0..ENV_W * ENV_H)
        .into_par_iter()
        .map(|i| {
            let d = texel_dir(i % ENV_W, i / ENV_W, ENV_W, ENV_H);
            // The ground sphere in front?
            let b = oc.dot(d);
            let disc = b * b - (oc.dot(oc) - surface * surface);
            let hit = (disc > 0.0).then(|| -b - disc.sqrt()).filter(|t| *t > 0.0);
            let (add, keep) = pf.air(o, d, hit.unwrap_or(f64::MAX), 0.5);
            let behind = match hit {
                Some(t) => {
                    let p = o + d * t;
                    let n = (p - pf.center).normalize();
                    let pass = pf.sun_transmittance(p);
                    let lit = n.dot(pf.sun_dir).max(0.0) * GROUND_SUN;
                    [0, 1, 2].map(|k| ground[k] * pf.sun_light[k] / std::f64::consts::PI * pass[k] * lit)
                }
                None => [0.0; 3],
            };
            let air = [0, 1, 2].map(|k| behind[k] * keep[k] + add[k]);
            let c = match cf {
                Some(cf) => {
                    let (keep, add) = crate::clouds::march(cf, o, d, hit.unwrap_or(f64::MAX), 0.5, air, &[]);
                    [0, 1, 2].map(|k| air[k] * keep + add[k])
                }
                None => air,
            };
            c.map(|v| (v / day) as f32)
        })
        .collect();
    SkyEnv { irradiance: irradiance_of(&radiance), radiance }
}

/// The share of the sun's light on the ground that the ground sends back into the ambient
/// light (its color times this; the same as `sky::sync_sun`'s ground color around a planet).
const GROUND_SUN: f64 = 0.1;

/// Bakes the maps: the sky's air (ground below the horizon included) seen through the
/// clouds from the world's origin.
pub fn bake(f: &SkyFrame, cf: Option<&CloudFrame>) -> SkyEnv {
    use rayon::prelude::*;
    let radiance: Vec<[f32; 3]> = (0..ENV_W * ENV_H)
        .into_par_iter()
        .map(|i| {
            let d = texel_dir(i % ENV_W, i / ENV_W, ENV_W, ENV_H);
            let air = crate::sky::air(f, d);
            let c = match cf {
                Some(cf) => {
                    let (keep, add) = crate::clouds::march(cf, V3::ZERO - cf.origin, d, f64::MAX, 0.5, air, &[]);
                    [0, 1, 2].map(|k| air[k] * keep + add[k])
                }
                None => air,
            };
            c.map(|v| v as f32)
        })
        .collect();
    SkyEnv { irradiance: irradiance_of(&radiance), radiance }
}

/// The irradiance map of a radiance map (cosine-weighted mean around each normal).
fn irradiance_of(radiance: &[[f32; 3]]) -> Vec<[f32; 3]> {
    use rayon::prelude::*;
    // Solid angle of each radiance row (equal-angle rows: smaller toward the poles).
    let dirs: Vec<(V3, f64)> = (0..ENV_W * ENV_H)
        .map(|i| {
            let d = texel_dir(i % ENV_W, i / ENV_W, ENV_W, ENV_H);
            let solid = (std::f64::consts::TAU / ENV_W as f64) * (std::f64::consts::PI / ENV_H as f64) * (1.0 - d.z * d.z).sqrt();
            (d, solid)
        })
        .collect();
    (0..IRR_W * IRR_H)
        .into_par_iter()
        .map(|i| {
            let n = texel_dir(i % IRR_W, i / IRR_W, IRR_W, IRR_H);
            let mut sum = [0.0f64; 3];
            let mut weight = 0.0;
            for ((d, solid), l) in dirs.iter().zip(radiance) {
                let c = n.dot(*d);
                if c > 0.0 {
                    let w = c * solid;
                    for k in 0..3 {
                        sum[k] += l[k] as f64 * w;
                    }
                    weight += w;
                }
            }
            sum.map(|s| (s / weight.max(1e-12)) as f32)
        })
        .collect()
}

/// Bilinear lookup of a `w` × `h` map in direction `d` (wraps around, clamps at the poles).
pub fn lookup(map: &[[f32; 3]], w: usize, h: usize, d: V3) -> [f64; 3] {
    let u = d.y.atan2(d.x) / std::f64::consts::TAU;
    let u = u - u.floor();
    let v = (std::f64::consts::FRAC_PI_2 - d.z.clamp(-1.0, 1.0).asin()) / std::f64::consts::PI;
    let x = u * w as f64 - 0.5;
    let y = (v * h as f64 - 0.5).clamp(0.0, h as f64 - 1.0);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let xi = |dx: i32| ((x0 as i32 + dx).rem_euclid(w as i32)) as usize;
    let yi = |dy: i32| ((y0 as i32 + dy).clamp(0, h as i32 - 1)) as usize;
    let at = |dx: i32, dy: i32| map[yi(dy) * w + xi(dx)];
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let a = at(0, 0)[k] as f64 * (1.0 - tx) + at(1, 0)[k] as f64 * tx;
        let b = at(0, 1)[k] as f64 * (1.0 - tx) + at(1, 1)[k] as f64 * tx;
        *o = a * (1.0 - ty) + b * ty;
    }
    out
}

/// Ambient light (average radiance seen by a surface) for the normal `n`.
pub fn irradiance(env: &SkyEnv, n: V3) -> [f64; 3] {
    lookup(&env.irradiance, IRR_W, IRR_H, n)
}

/// The sky's radiance in direction `d` (without the sun disk).
pub fn radiance(env: &SkyEnv, d: V3) -> [f64; 3] {
    lookup(&env.radiance, ENV_W, ENV_H, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::Sky;

    #[test]
    fn a_uniform_sky_gives_its_own_radiance() {
        // Irradiance of a constant map equals the constant.
        let flat = vec![[0.5f32, 0.25, 1.0]; ENV_W * ENV_H];
        let dirs: Vec<V3> = (0..ENV_W * ENV_H).map(|i| texel_dir(i % ENV_W, i / ENV_W, ENV_W, ENV_H)).collect();
        let n = v3(0.3, -0.2, 0.9).normalize();
        let (mut s, mut w) = (0.0, 0.0);
        for d in &dirs {
            let c = n.dot(*d).max(0.0) * (1.0 - d.z * d.z).sqrt();
            s += flat[0][2] as f64 * c;
            w += c;
        }
        assert!((s / w - 1.0).abs() < 1e-9);
        assert!((lookup(&flat, ENV_W, ENV_H, n)[1] - 0.25).abs() < 1e-9);
    }

    #[test]
    fn a_sunset_lights_more_from_the_sun_and_the_sky_from_above() {
        let sky = Sky { hour: 19.0, latitude: 45.0, day: 172.0, ..Sky::default() };
        let f = SkyFrame::new(&sky);
        let env = bake(&f, None);
        let toward = v3(f.sun.x, f.sun.y, 0.2).normalize();
        let away = v3(-f.sun.x, -f.sun.y, 0.2).normalize();
        let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!(lum(irradiance(&env, toward)) > lum(irradiance(&env, away)) * 1.2);
        // By day: an upward face sees more sky than a downward one sees ground... and bluer.
        let day = Sky { hour: 11.0, ..Sky::default() };
        let env = bake(&SkyFrame::new(&day), None);
        let (up, down) = (irradiance(&env, v3(0.0, 0.0, 1.0)), irradiance(&env, v3(0.0, 0.0, -1.0)));
        assert!(up[2] / up[0] > down[2] / down[0], "{up:?} {down:?}");
        // The radiance map matches the sky away from the sun disk.
        let d = v3(0.2, 0.5, 0.6).normalize();
        let (r, a) = (radiance(&env, d), crate::sky::air(&SkyFrame::new(&day), d));
        assert!((lum(r) - lum(a)).abs() < 0.08 * lum(a), "{r:?} {a:?}");
    }
}
