// SPDX-License-Identifier: LGPL-2.1-or-later

//! Progressive GPU renderer.
//!
//! Every pass adds one sample per pixel to an accumulation buffer. A pass is split into bands
//! of rows (one submission each) so a single dispatch never runs long enough to stall the
//! desktop or trigger a driver timeout; the band height adapts to the measured time. Shaders
//! are compiled on a background thread; the previous image stays visible meanwhile.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};
use rmb_core::fractal::Program;
use rmb_core::render::Frame;
use rmb_core::render::denoise::HdrImage;
use rmb_core::scene::{AoMode, BackgroundMode, FogMode, Post, Scene};

/// A wgpu device + queue pair.
#[derive(Clone)]
pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
}

impl GpuContext {
    /// Creates a headless context on the best available adapter.
    pub fn new_headless() -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rmb-gpu"),
            required_features: wgpu::Features::empty(),
            required_limits: Self::required_limits(&adapter),
            ..Default::default()
        }))
        .map_err(|e| format!("request_device failed: {e}"))?;
        Ok(Self { device, queue, adapter_name: adapter.get_info().name })
    }

    /// Limits we want: the adapter's storage buffer sizes (big images need big buffers).
    pub fn required_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
        let al = adapter.limits();
        wgpu::Limits {
            max_storage_buffer_binding_size: al.max_storage_buffer_binding_size,
            max_buffer_size: al.max_buffer_size,
            max_texture_dimension_2d: al.max_texture_dimension_2d.min(16384),
            ..wgpu::Limits::default()
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GLight {
    dir: [f32; 4],
    color: [f32; 4],
    opts: [f32; 4],
    glow: [f32; 4],
    glow_col: [f32; 4],
    shape0: [f32; 4],
    shape1: [f32; 4],
    shape2: [f32; 4],
}

/// Size of march.wgsl's uniform struct `U` in bytes.
pub fn uniforms_size() -> usize {
    std::mem::size_of::<Uniforms>()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cam_pos: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    cam_fwd: [f32; 4],
    size: [u32; 4],
    band: [u32; 4],
    march: [f32; 4],
    frac: [f32; 4],
    julia: [f32; 4],
    ao: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    bg_top: [f32; 4],
    bg_horizon: [f32; 4],
    bg_bottom: [f32; 4],
    fog: [f32; 4],
    glow: [f32; 4],
    dof: [f32; 4],
    color: [f32; 4],
    color2: [f32; 4],
    cuts: [[f32; 4]; 3],
    slots: [[u32; 4]; 16],
    lights: [GLight; rmb_core::scene::MAX_LIGHTS],
    comb: [f32; 4],
    scales: [f32; 4],
    rot4: [[f32; 4]; 4],
    amb_up: [f32; 4],
    fog2: [f32; 4],
    fog3: [f32; 4],
    glow2: [f32; 4],
    glow3: [f32; 4],
    bg_rot: [[f32; 4]; 3],
    blend: [f32; 4],
    interior: [f32; 4],
    cmap0: [f32; 4],
    cmap1: [f32; 4],
    cmap2: [f32; 4],
    cmap_rot: [[f32; 4]; 3],
    glass: [f32; 4],
    glass2: [f32; 4],
    bg2: [f32; 4],
    emis: [f32; 4],
    emis2: [f32; 4],
    emis3: [f32; 4],
    path: [f32; 4],
    ccenter: [f32; 4],
    cdir: [f32; 4],
    c2opt: [f32; 4],
    deep_hi: [f32; 4],
    deep_lo: [f32; 4],
    julia_lo: [f32; 4],
    blend_lo: [f32; 4],
    mot_pos: [f32; 4],
    mot_fwd: [f32; 4],
    mot_right: [f32; 4],
    mot_up: [f32; 4],
    fog4: [f32; 4],
    gloss: [f32; 4],
    shim: [f32; 4],
    film: [f32; 4],
    film2: [f32; 4],
    transl: [f32; 4],
    transl_col: [f32; 4],
    mt0: [f32; 4],
    mt1: [f32; 4],
    mt2: [f32; 4],
    mt_pos: [f32; 4],
    haze: [f32; 4],
    haze_col: [f32; 4],
    haze2: [f32; 4],
    slotw: [[f32; 4]; 4],
    cfac: [f32; 4],
    view: [f32; 4],
    view2: [f32; 4],
    grid: [f32; 4],
    grid2: [f32; 4],
    tile: [u32; 4],
    dof2: [f32; 4],
    wmed: [[f32; 4]; 14],
    /// Sway phases of the baked plants (`Program::covers`, four per entry).
    cover: [[f32; 4]; 4],
    /// The sky (`sky_gpu`).
    atmo: [[f32; 4]; 8],
    /// The clouds (`clouds_gpu`).
    cloud: [[f32; 4]; 12],
    /// The storm (`storm_gpu`).
    storm: [[f32; 4]; 7],
    /// Environment light and the open sea (`env_gpu`).
    env: [[f32; 4]; 4],
    /// Weather (`weather_gpu`).
    weather: [[f32; 4]; 21],
    /// The water spray's light (`spray_gpu`).
    spray: [[f32; 4]; 3],
    /// Light maps (`light_maps_gpu`).
    lmap: [[f32; 4]; 16],
    /// Boolean groups: operation and blend distance, two per entry.
    grp: [[f32; 4]; 4],
    /// Moon, Milky Way, aurora and window lights (`night_gpu`).
    night: [[f32; 4]; 19],
    vol: [[f32; 4]; 2],
    /// The planet and its air (`planet_gpu`).
    planet: [[f32; 4]; 9],
    /// The planet seen from the GPU's origin (`near_gpu`).
    pnear: [[f32; 4]; NEAR_VEC4],
    pcell: [[u32; 4]; NEAR_CELLS],
    origin: [f32; 4],
}

/// The planet (march.wgsl `u.planet`, mirrors `planet::PlanetFrame`; zeros without one).
fn planet_gpu(scene: &Scene, fr: &rmb_core::render::Frame) -> [[f32; 4]; 9] {
    let Some(p) = &fr.planet else { return [[0.0; 4]; 9] };
    let c = scene.camera.position;
    let a = p.aurora.unwrap_or(rmb_core::planet::AuroraShell { axis: rmb_core::v3(0.0, 0.0, 1.0), e1: rmb_core::v3(1.0, 0.0, 0.0), ring: 0.0, width: 1.0, lo: 0.0, hi: 1.0, unit: 1.0 });
    let on = if p.aurora.is_some() { 1.0 } else { 0.0 };
    [
        [p.center.x as f32, p.center.y as f32, p.center.z as f32, p.ground as f32],
        [c.x as f32, c.y as f32, c.z as f32, fr.pixel_angle as f32],
        [p.top as f32, p.gas_h as f32, p.haze_h as f32, p.steps as f32],
        [p.gas[0] as f32, p.gas[1] as f32, p.gas[2] as f32, p.haze as f32],
        [p.sun_dir.x as f32, p.sun_dir.y as f32, p.sun_dir.z as f32, p.sun.map_or(-1.0, |i| i as f32)],
        [p.sun_light[0] as f32, p.sun_light[1] as f32, p.sun_light[2] as f32, p.night as f32],
        [a.axis.x as f32, a.axis.y as f32, a.axis.z as f32, a.ring as f32],
        [a.e1.x as f32, a.e1.y as f32, a.e1.z as f32, a.width as f32],
        [a.lo as f32, a.hi as f32, a.unit as f32, on],
    ]
}

/// Entries of the near frame (march.wgsl `u.pnear`, `u.pcell`).
const NEAR_VEC4: usize = 235;
const NEAR_CELLS: usize = 3 + rmb_core::planet::OCTAVES + 6 + 25;

/// The planet seen from the GPU's origin (march.wgsl `planet_distance_near`, layout in the
/// `pnear` field of `U`; zeros without a planet). The reference point is the scene's camera
/// (the origin of the camera-relative renders around a planet), rounded to f32 as the shader
/// subtracts it; when the camera is near the planet's center (mesh exports render in world
/// coordinates), a point on its mean ground.
fn near_gpu(scene: &Scene, prog: &Program) -> ([[f32; 4]; NEAR_VEC4], [[u32; 4]; NEAR_CELLS]) {
    use rmb_core::planet::{NEAR_TAYLOR, NearFrame};
    let mut v = [[0.0f32; 4]; NEAR_VEC4];
    let mut c = [[0u32; 4]; NEAR_CELLS];
    let f32r = |p: rmb_core::V3| rmb_core::v3(p.x as f32 as f64, p.y as f32 as f64, p.z as f32 as f64);
    let Some(mut nf) = NearFrame::new(scene, f32r(scene.camera.position)) else { return (v, c) };
    let mut origin = f32r(scene.camera.position);
    if nf.cam.length() < nf.ground * 0.01
        && let Some((o, _)) = rmb_core::planet::scene_planet(scene)
    {
        let r = o.transform.rotation_matrix();
        origin = f32r(o.transform.position + rmb_core::v3(r[0][2], r[1][2], r[2][2]) * rmb_core::planet::ground_radius(scene).unwrap_or(1.0));
        nf = NearFrame::new(scene, origin).unwrap_or(nf);
    }
    let f = |x: f64| x as f32;
    let q = |p: rmb_core::V3, w: f64| [f(p.x), f(p.y), f(p.z), f(w)];
    let cell = |k: [i32; 3]| [k[0] as u32, k[1] as u32, k[2] as u32, 0];
    v[0] = q(nf.cam, 0.0);
    v[1] = q(nf.rows[0], nf.ground);
    v[2] = q(nf.rows[1], nf.a);
    v[3] = q(nf.rows[2], nf.r);
    v[4] = [f(nf.base), f(nf.alt), f(nf.zone), f(nf.warp_zone)];
    v[5] = q(nf.w, 0.0);
    for i in 0..3 {
        v[6 + i] = q(nf.w_jac[i], 0.0);
        let h = nf.w_hess[i];
        v[9 + 2 * i] = [f(h[0]), f(h[1]), f(h[2]), f(h[3])];
        v[10 + 2 * i] = [f(h[4]), f(h[5]), 0.0, 0.0];
        v[15 + i] = q(nf.warp_cells[i].1, 0.0);
        c[i] = cell(nf.warp_cells[i].0);
    }
    for (k, (cl, fr)) in nf.octaves.iter().enumerate() {
        v[18 + k] = q(*fr, 0.0);
        c[3 + k] = cell(*cl);
    }
    for (n, t) in nf.taylor.iter().enumerate().take(NEAR_TAYLOR) {
        let e = 42 + 13 * n;
        v[e] = q(t.grad, t.n);
        v[e + 1] = [f(t.hess[0]), f(t.hess[1]), f(t.hess[2]), f(t.hess[3])];
        v[e + 2] = [f(t.hess[4]), f(t.hess[5]), f(t.above), 0.0];
        v[e + 3] = q(t.g, 0.0);
        for i in 0..3 {
            v[e + 4 + i] = q(t.g_jac[i], 0.0);
            let h = t.g_hess[i];
            v[e + 7 + 2 * i] = [f(h[0]), f(h[1]), f(h[2]), f(h[3])];
            v[e + 8 + 2 * i] = [f(h[4]), f(h[5]), 0.0, 0.0];
        }
    }
    v[198] = q(origin, 0.0);
    if let Some(r) = nf.relief {
        for (k, face) in r.faces.iter().enumerate() {
            if let Some((cl, fr)) = face {
                v[199 + k] = [f(fr[0]), f(fr[1]), 1.0, 0.0];
                c[27 + k] = [cl[0] as i32 as u32, cl[1] as i32 as u32, 0, 0];
            }
        }
        v[205] = [f(r.height), f(r.steep), f(r.at_ref), f(nf.above)];
    } else {
        v[205] = [0.0, 0.0, 0.0, f(nf.above)];
    }
    // The planet's plants (march.wgsl plant_de_planet): per face the reference point's lattice
    // cell and fraction per species where the face is in use (as the relief's), the faces'
    // edges, the reference point's height over each root cache's ground.
    let planet = prog.planet.and_then(|i| prog.objects.get(i));
    if let Some((rmb_core::fractal::ObjectShape::Primitive(_, a), Some(field))) = planet.map(|o| (&o.shape, o.plants.as_ref())) {
        use rmb_core::plants::planet::{edge_cells, face_parts, lattice, split};
        let rg = rmb_core::planet::radius(a);
        let cam = nf.cam;
        let mut mask = 0u32;
        for fc in 0..6 {
            if face_parts(fc, cam).0 <= 0.05 * cam.length() {
                continue;
            }
            mask |= 1 << fc;
            for (k, s) in field.species.iter().enumerate() {
                let (cl, fr) = split(s.cell, lattice(rg, fc, cam));
                v[206 + 4 * fc + k] = [f(fr[0]), f(fr[1]), 0.0, 0.0];
                c[33 + 4 * fc + k] = [cl[0] as i32 as u32, cl[1] as i32 as u32, 0, 0];
            }
        }
        for (k, s) in field.species.iter().enumerate() {
            let (ie, fe) = edge_cells(rg, s.cell);
            let base = field.roots.as_ref().and_then(|r| r.get(k)).and_then(|r| r.as_ref()).map_or(0.0, |r| nf.alt - r.base);
            v[230 + k] = [f(fe), f(base), 0.0, 0.0];
            c[57][k] = ie as i32 as u32;
        }
        v[234] = [mask as f32, f(field.unit), 0.0, 0.0];
    }
    (v, c)
}

/// Splits an f64 into the high and low f32 of a double-float.
fn split_dd(v: f64) -> (f32, f32) {
    let hi = v as f32;
    (hi, if hi.is_finite() { (v - hi as f64) as f32 } else { 0.0 })
}

/// The water medium (march.wgsl `u.wmed`): extinction and refraction index, depth fade and
/// the lights under the water (bits), its color, its up axis; caustics, their step, light
/// rays, scattering; bubbles and particles (cell, share, radii), their rise.
/// The sky for march.wgsl `sky_radiance` (layout in the `atmo` field of `U`).
fn sky_gpu(f: &rmb_core::sky::SkyFrame) -> [[f32; 4]; 8] {
    let v = |a: [f64; 3], w: f64| [a[0] as f32, a[1] as f32, a[2] as f32, w as f32];
    [
        v(f.sun.to_array(), f.sun_cos),
        v(f.beta_r, f.stars),
        v(f.beta_m, f.star_brightness),
        v(f.mie_g, if f.space { 1.0 } else { 0.0 }),
        v(f.sun_light, 0.0),
        v(f.sun_disk, 0.0),
        v(f.ground, 0.0),
        v(f.sun_air, 0.0),
    ]
}

/// The night sky and the window lights for march.wgsl `night_*` and `window_light` (layout
/// in the `night` field of `U`).
fn night_gpu(scene: &Scene, f: &rmb_core::sky::SkyFrame) -> [[f32; 4]; 19] {
    let n = &f.night;
    let v = |a: [f64; 3], w: f64| [a[0] as f32, a[1] as f32, a[2] as f32, w as f32];
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    let mut out = [
        // Without a moon its cosine stays above every dot product.
        v(n.moon_dir.to_array(), if n.moon { n.moon_cos } else { 2.0 }),
        v(n.moon_disk, n.moon_sin),
        v(n.moon_lit.to_array(), n.moon_halo),
        v(n.moon_air, n.moon_detail),
        v(n.moon_right.to_array(), on(n.moon)),
        v(n.moon_up.to_array(), n.milky),
        v(n.milky_pole.to_array(), n.milky_width),
        v(n.milky_a.to_array(), n.milky_dust),
        v(n.milky_b.to_array(), n.milky_stars),
        v(n.milky_color, n.aurora),
        [n.aurora_n[0] as f32, n.aurora_n[1] as f32, n.aurora_e[0] as f32, n.aurora_e[1] as f32],
        [n.aurora_distance as f32, n.aurora_spread as f32, n.aurora_height as f32, n.aurora_scale as f32],
        v(n.aurora_low, n.aurora_time),
        v(n.aurora_high, if n.aurora_planet { 1.0 } else { 0.0 }),
        [0.0; 4],
        [0.0; 4],
        [0.0; 4],
        [0.0; 4],
        [0.0; 4],
    ];
    if let Some(w) = rmb_core::night::WindowFrame::for_scene(scene) {
        out[14] = [w.size as f32, w.aspect as f32, w.window as f32, w.share as f32];
        out[15] = v(w.warm_color, w.warm);
        out[16] = v(w.cold_color, w.brightness);
        out[17] = [w.variation as f32, w.flicker as f32, w.switching as f32, w.time as f32];
        out[18] = [w.seed as f32, on(w.objects) as f32, on(w.planet_dusk) as f32, 0.0];
    }
    out
}

/// The clouds for march.wgsl `cloud_*` (layout in the `cloud` field of `U`; zero without
/// clouds).
fn clouds_gpu(scene: &Scene) -> [[f32; 4]; 12] {
    let Some(c) = rmb_core::clouds::CloudFrame::for_scene(scene, &rmb_core::sky::SkyFrame::for_scene(scene)) else { return [[0.0; 4]; 12] };
    let sun_shadow = c.shadows && scene.sky.sun_light;
    let v = |a: [f64; 3], w: f64| [a[0] as f32, a[1] as f32, a[2] as f32, w as f32];
    [
        [c.base as f32, c.top as f32, c.reach as f32, c.sigma as f32],
        [c.shape_scale as f32, c.cover_scale as f32, c.detail_scale as f32, c.light_step as f32],
        [c.wind[0] as f32, c.wind[1] as f32, c.evolve as f32, c.coverage as f32],
        [c.kind as f32, c.detail as f32, c.cirrus as f32, c.cirrus_height as f32],
        v(c.sun.to_array(), if sun_shadow { 1.0 } else { 0.0 }),
        v(c.sun_light, c.size),
        v(c.amb_up, 0.0),
        v(c.amb_down, 0.0),
        v(c.tint, 0.0),
        v(c.origin.to_array(), c.curve),
        v(c.center.to_array(), c.radius),
        v(c.axis.to_array(), c.far_col),
    ]
}

fn medium_gpu(prog: &Program, lights: &[rmb_core::render::FrameLight]) -> [[f32; 4]; 14] {
    let Some(m) = rmb_core::render::cpu::MediumFrame::new(prog, lights) else { return [[0.0; 4]; 14] };
    let wet = m.wet_lights.iter().enumerate().filter(|(_, w)| **w).fold(0u32, |b, (i, _)| b | 1 << i);
    let f = |a: [f64; 3], w: f32| [a[0] as f32, a[1] as f32, a[2] as f32, w];
    let drop = |g: &rmb_core::render::cpu::DropKind| [g.cell as f32, g.share as f32, g.r_min as f32, g.r_max as f32];
    let base = [f(m.ext, m.ior as f32), f(m.fade, wet as f32), f(m.color, m.time as f32), f(m.up.to_array(), m.lens_drops as f32), [m.caustics as f32, m.caustic_step as f32, m.rays as f32, m.scatter as f32], drop(&m.drops[0]), drop(&m.drops[1]), [m.drops[0].rise as f32, m.drops[1].rise as f32, m.lens as f32, if m.flat_lens { 1.0 } else { 0.0 }]];
    let mut out = [[0.0f32; 4]; 14];
    out[..8].copy_from_slice(&base);
    out[9][1] = m.drop_trails as f32;
    out[9][2] = m.bubble_ior as f32;
    let pl = m.plumes;
    out[8] = [m.drop_focus as f32, if pl.is_some() { 1.0 } else { 0.0 }, pl.map_or(0.0, |p| p.spacing as f32), pl.map_or(1.0, |p| p.width as f32)];
    if let Some(p) = pl {
        out[9][0] = p.count as f32;
        for (k, s) in p.sources.iter().take(p.count).enumerate() {
            out[10 + k / 2][(k % 2) * 2] = s[0] as f32;
            out[10 + k / 2][(k % 2) * 2 + 1] = s[1] as f32;
        }
    }
    out
}

/// A composed object (march.wgsl `Obj`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjGpu {
    inv: [[f32; 4]; 3],
    pos: [f32; 4],
    prim: [f32; 4],
    prim2: [f32; 4],
    prim3: [f32; 4],
    frac: [f32; 4],
    julia: [f32; 4],
    misc: [f32; 4],
    mat: [f32; 4],
    mat2: [f32; 4],
    slots: [[u32; 4]; 4],
    size: [f32; 4],
    rep: [f32; 4],
    rep_lim: [f32; 4],
    comb: [f32; 4],
    comb2: [f32; 4],
    rot4: [[f32; 4]; 4],
    xstart: [[u32; 4]; 4],
    xstop: [[u32; 4]; 4],
    xflags: [[u32; 4]; 4],
    xweight: [[f32; 4]; 4],
    cfac: [f32; 4],
}

/// Words per model header in the `vols` buffer (march.wgsl `MODEL_HEADER`).
const MODEL_HEADER: usize = 32;

/// The baked models of the objects with their looks (march.wgsl `vols`: a header of
/// `MODEL_HEADER` words per object, then the data).
fn volumes_gpu(prog: &Program) -> Vec<u32> {
    use rmb_core::fractal::ObjectShape;
    let n = prog.objects.len().max(1);
    let mut out = vec![0u32; MODEL_HEADER * n];
    let f = |x: f64| (x as f32).to_bits();
    for (j, o) in prog.objects.iter().enumerate() {
        let ObjectShape::Model(Some(m)) = &o.shape else { continue };
        let (v, look) = (&m.vol, &m.look);
        let h = MODEL_HEADER * j;
        out[h..h + 3].copy_from_slice(&v.res);
        out[h + 3] = out.len() as u32;
        for k in 0..3 {
            out[h + 4 + k] = f(v.min[k]);
            out[h + 8 + k] = f(v.bounds[0][k]);
            out[h + 11 + k] = f(v.bounds[1][k]);
        }
        out[h + 7] = f(v.voxel);
        out.extend(v.dist.chunks(2).map(|c| c[0] as u16 as u32 | (c.get(1).copied().unwrap_or(0) as u16 as u32) << 16));
        out[h + 14] = out.len() as u32;
        out.extend(v.tris.iter().flatten().map(|x| x.to_bits()));
        out[h + 15] = out.len() as u32;
        out[h + 16] = v.nodes.len() as u32;
        for nd in &v.nodes {
            out.extend(nd.lo.iter().chain(&nd.hi).map(|x| x.to_bits()));
            out.extend([nd.start, nd.count]);
        }
        if !look.colored && !look.maps {
            continue;
        }
        out[h + 23] = look.colored as u32;
        out[h + 17] = out.len() as u32;
        for (mat, uv) in v.tri_material.iter().zip(&v.tri_uv) {
            out.push(*mat);
            out.extend(uv.iter().map(|x| x.to_bits()));
        }
        if !v.tri_colors.is_empty() {
            out[h + 18] = out.len() as u32;
            out.extend(v.tri_colors.iter().flatten());
        }
        out[h + 19] = out.len() as u32;
        out[h + 20] = look.materials.len() as u32;
        // 16 words per material: color, texture, bump map, bump height, specular map, normal
        // map, normal strength, emission (3), emission texture, 3 unused.
        for lm in &look.materials {
            out.extend(lm.color.map(|c| c.to_bits()));
            let none = u32::MAX;
            out.extend([lm.texture.unwrap_or(none), lm.bump.unwrap_or(none), lm.bump_height.to_bits(), lm.specular.unwrap_or(none), lm.normal.unwrap_or(none), lm.normal_strength.to_bits()]);
            out.extend(lm.emissive.map(|c| c.to_bits()));
            out.extend([lm.emissive_texture.unwrap_or(none), 0, 0, 0]);
        }
        out[h + 21] = out.len() as u32;
        out[h + 22] = look.textures.len() as u32;
        let table = out.len();
        out.resize(table + 4 * look.textures.len(), 0);
        for (k, t) in look.textures.iter().enumerate() {
            let e = table + 4 * k;
            out[e] = out.len() as u32;
            out[e + 1] = t.width;
            out[e + 2] = t.height;
            out[e + 3] = t.wrap[0] as u32 | (t.wrap[1] as u32) << 2 | (t.v_up as u32) << 4;
            out.extend(t.texels.iter().map(|p| p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16));
        }
    }
    plants_gpu(prog, &mut out);
    flocks_gpu(prog, &mut out);
    out
}

/// Words per flock block (march.wgsl `flock_de`).
const FLOCK_BLOCK: usize = 22;

/// The flocks (march.wgsl `flock_de`): word 30 of the first header points to a directory
/// (count, then one block offset per drawn flock). A block: kind, grid corner (3), cell, cells
/// per axis (3), cell starts offset, boids offset, largest reach, shape reach, body color (3),
/// wing color (3), shade, has boids; boids of 12 words (position, size, heading, wing angle,
/// up, shade).
fn flocks_gpu(prog: &Program, out: &mut Vec<u32>) {
    let Some(field) = &prog.flocks else { return };
    let f = |x: f64| (x as f32).to_bits();
    // Positions relative to the GPU's origin.
    let o = prog.origin;
    let dir = out.len();
    out[30] = dir as u32;
    out.push(field.looks.len() as u32);
    out.resize(dir + 1 + field.looks.len(), 0);
    for (k, look) in field.looks.iter().enumerate() {
        let b = out.len();
        out[dir + 1 + k] = b as u32;
        out.resize(b + FLOCK_BLOCK, 0);
        out[b] = look.kind.index();
        for i in 0..3 {
            out[b + 12 + i] = look.body[i].to_bits();
            out[b + 15 + i] = look.wing[i].to_bits();
        }
        out[b + 18] = look.shade.to_bits();
        out[b + 11] = f(look.reach());
        // Models: a table of the poses' templates (nodes, node count, segments) at word 20,
        // the pose count at 21.
        if let Some(m) = &look.model {
            let tex_at = model_textures_gpu(out, &m.poses[0]);
            let mut table = Vec::new();
            for t in &m.poses {
                let (nodes, segs) = template_gpu(out, t, &tex_at);
                table.extend([nodes as u32, t.nodes.len() as u32, segs as u32]);
            }
            out[b + 20] = out.len() as u32;
            out[b + 21] = m.poses.len() as u32;
            out.extend(table);
        }
        let Some(g) = &field.grids[k] else { continue };
        let starts = out.len();
        out.extend(&g.starts);
        let boids = out.len();
        for p in &g.boids {
            out.extend([0, 1, 2].map(|i| f(p.pos[i] as f64 - o[i])));
            out.push(p.size.to_bits());
            out.extend(p.x.map(f32::to_bits));
            out.push(p.angle.to_bits());
            out.extend(p.z.map(f32::to_bits));
            out.push(p.shade.to_bits());
        }
        let head = [f(g.origin.x - o[0]), f(g.origin.y - o[1]), f(g.origin.z - o[2]), f(g.cell), g.n[0] as u32, g.n[1] as u32, g.n[2] as u32, starts as u32, boids as u32, f(g.r_max)];
        out[b + 1..b + 11].copy_from_slice(&head);
        out[b + 19] = 1;
    }
}

/// A hash of the plants' settings and templates (the `vols` buffer is uploaded again when it
/// changes).
fn plants_key(p: &rmb_core::plants::PlantField) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for s in &p.species {
        (std::sync::Arc::as_ptr(&s.template) as usize).hash(&mut h);
        for v in [s.cell, s.share, s.clumping, s.height, s.variation, s.sway] {
            v.to_bits().hash(&mut h);
        }
        for c in s.branch_colors.iter().chain(&s.leaf_colors).flatten() {
            c.to_bits().hash(&mut h);
        }
    }
    (h.finish() as usize) | 1
}

/// Words per plant species block (march.wgsl `PLANT_BLOCK`).
const PLANT_BLOCK: usize = 32;

/// The plants of the seabeds (march.wgsl `plant_de`): in the object's header the number of
/// species and the offset of their blocks; each block points to its template's nodes and
/// segments.
fn plants_gpu(prog: &Program, out: &mut Vec<u32>) {
    for (j, o) in prog.objects.iter().enumerate() {
        let Some(field) = &o.plants else { continue };
        let h = MODEL_HEADER * j;
        out[h] = field.species.len() as u32;
        let blocks = out.len();
        out[h + 1] = blocks as u32;
        out.resize(blocks + PLANT_BLOCK * field.species.len(), 0);
        for (k, s) in field.species.iter().enumerate() {
            species_block(out, blocks + PLANT_BLOCK * k, s, 0.0);
            // The root cache near the camera (word 31; 0: none): first cell, cells per axis,
            // cube face (planets), ground heights.
            if let Some(rc) = field.roots.as_ref().and_then(|r| r.get(k)).and_then(|r| r.as_ref()) {
                out[blocks + PLANT_BLOCK * k + 31] = out.len() as u32;
                out.extend([rc.i0 as u32, rc.j0 as u32, rc.n as u32, rc.face]);
                out.extend(rc.gz.iter().map(|v| v.to_bits()));
            }
        }
    }
    covers_gpu(prog, out);
}

/// Model plants and flocks: the model's textures (march.wgsl `plant_tri`): width, height,
/// alpha width, alpha height, alpha offset (0: none), texels (r | g << 8 | b << 16), alpha
/// distances. Returns each texture's offset.
fn model_textures_gpu(out: &mut Vec<u32>, t: &rmb_core::plants::PlantTemplate) -> Vec<u32> {
    let mut tex_at = Vec::new();
    if let Some(m) = &t.model {
        for tx in &m.0.textures {
            tex_at.push(out.len() as u32);
            let (aw, ah) = tx.alpha.as_ref().map_or((0, 0), |a| (a.width, a.height));
            let at = out.len();
            out.extend([tx.width, tx.height, aw, ah, 0]);
            out.extend(tx.texels.iter().map(|c| c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16));
            if let Some(a) = &tx.alpha {
                out[at + 4] = out.len() as u32;
                out.extend(a.dist.iter().map(|&d| d as u32));
            }
        }
    }
    tex_at
}

/// Appends a plant template (march.wgsl `plant_tpl`): its nodes, the triangles' extras (8
/// words: texture coordinates, alpha scale, texture offset from `tex_at` or the color code |
/// 1 << 31) and the segments (12 words; triangles: corners a, b, side, kind 2 in word 3, the
/// extras' offset in word 11). Returns the offsets of the nodes and of the segments.
fn template_gpu(out: &mut Vec<u32>, t: &rmb_core::plants::PlantTemplate, tex_at: &[u32]) -> (usize, usize) {
    let nodes = out.len();
    for n in &t.nodes {
        out.extend(n.lo.iter().chain(&n.hi).map(|x| x.to_bits()));
        out.extend([n.start, n.count, n.size.to_bits()]);
    }
    let extras = out.len();
    for tri in &t.tris {
        out.extend(tri.uv.iter().flatten().map(|x| x.to_bits()));
        out.push(tri.alpha_scale.to_bits());
        out.push(tex_at.get(tri.texture as usize).copied().unwrap_or(tri.code | 1 << 31));
    }
    let segs = out.len();
    for g in &t.segs {
        let tri = g.tri != rmb_core::plants::NO_TRI;
        out.extend(g.a.map(f32::to_bits));
        out.push(if tri { 2.0f32 } else if g.leaf { 1.0 } else { 0.0 }.to_bits());
        out.extend(g.b.map(f32::to_bits));
        out.push(g.ra.to_bits());
        out.extend(g.side.map(f32::to_bits));
        out.push(if tri { (extras + g.tri as usize * 8) as u32 } else { g.rb.to_bits() });
    }
    (nodes, segs)
}

/// Writes species `s` into the block at `b` (march.wgsl `PLANT_BLOCK`; its template's nodes
/// and segments are appended): cell, share, clumping, height, variation, sway, salt, radius,
/// top, nodes, node count, segments, colors at 12..23, norm at 24, reach at 25.
fn species_block(out: &mut Vec<u32>, b: usize, s: &rmb_core::plants::PlacedSpecies, reach: f64) {
    let f = |x: f64| (x as f32).to_bits();
    let t = &s.template;
    let tex_at = model_textures_gpu(out, t);
    let (nodes, segs) = template_gpu(out, t, &tex_at);
    let head = [f(s.cell), f(s.share), f(s.clumping), f(s.height), f(s.variation), f(s.sway), s.salt as u32, f(t.radius), f(t.top), nodes as u32, t.nodes.len() as u32, segs as u32];
    out[b..b + head.len()].copy_from_slice(&head);
    let colors = s.branch_colors.iter().chain(&s.leaf_colors).flatten().map(|c| c.to_bits());
    for (i, c) in colors.enumerate() {
        out[b + 12 + i] = c;
    }
    out[b + 24] = f(t.norm);
    out[b + 25] = f(reach);
    out[b + 26] = s.zones;
    out[b + 27] = f(s.min_height);
    out[b + 28] = f(s.max_height);
    out[b + 29] = f(s.max_slope);
    // The far volume: lo, cell, thickenings per level, sampled distances, codes.
    let fv = &t.far;
    out[b + 30] = out.len() as u32;
    out.extend(fv.lo.iter().chain(&fv.cell).chain(&fv.radius).map(|&x| f(x)));
    out.extend(fv.dist.iter().chain(&fv.code).map(|x| x.to_bits()));
}

/// The baked plants (march.wgsl `cover_union`): word 31 of the first header points to a
/// directory (count, then one host block offset per cover). A host block: host, species
/// count, species blocks offset, grid count, then per grid (one per species, 12 words) its
/// corner (3), cell, cells per axis (3), cell starts offset, roots offset, largest reach;
/// roots of 8 words (position, size, axis, bits).
fn covers_gpu(prog: &Program, out: &mut Vec<u32>) {
    if prog.covers.is_empty() {
        return;
    }
    let f = |x: f64| (x as f32).to_bits();
    let dir = out.len();
    out[31] = dir as u32;
    out.push(prog.covers.len() as u32);
    out.resize(dir + 1 + prog.covers.len(), 0);
    for (c, hc) in prog.covers.iter().enumerate() {
        let field = &hc.field;
        let hb = out.len();
        out[dir + 1 + c] = hb as u32;
        out.resize(hb + 4 + 12 * field.grids.len(), 0);
        let blocks = out.len();
        out.resize(blocks + PLANT_BLOCK * field.species.len(), 0);
        for (k, s) in field.species.iter().enumerate() {
            species_block(out, blocks + PLANT_BLOCK * k, s, field.reach[k]);
        }
        out[hb..hb + 4].copy_from_slice(&[hc.host as u32, field.species.len() as u32, blocks as u32, field.grids.len() as u32]);
        for (gi, g) in field.grids.iter().enumerate() {
            let starts = out.len();
            out.extend(&g.starts);
            let roots = out.len();
            for r in &g.roots {
                out.extend(r.pos.map(f32::to_bits));
                out.push(r.size.to_bits());
                out.extend(r.axis.map(f32::to_bits));
                out.push(r.bits);
            }
            let head = [f(g.origin.x), f(g.origin.y), f(g.origin.z), f(g.cell), g.n[0] as u32, g.n[1] as u32, g.n[2] as u32, starts as u32, roots as u32, f(g.r_max)];
            let gb = hb + 4 + 12 * gi;
            out[gb..gb + head.len()].copy_from_slice(&head);
        }
    }
}

/// LUT entries before the material blocks of the objects.
const LUT_OBJECTS: usize = 1152;
/// LUT entries before the texture layers (march.wgsl `LUT_LAYERS`): after 8 object blocks.
const LUT_LAYERS: usize = LUT_OBJECTS + 512 * 8;

/// Image files of the texture layers of all materials (march.wgsl `layer_map`: stored in the
/// maps buffer under 0xffffffef - index).
fn layer_images(scene: &Scene) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let lists = std::iter::once(&scene.material.layers).chain(scene.objects.iter().map(|o| &o.material.layers));
    for l in lists.flatten().filter(|l| l.enabled) {
        for name in [l.image.trim(), l.mask.trim()] {
            if !name.is_empty() && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// The texture layers of the main material and the objects' own ones (appended to `lut` at
/// `LUT_LAYERS`: per material 4 layers of 11 entries, see march.wgsl).
fn layers_gpu(scene: &Scene, lut: &mut Vec<[f32; 4]>) {
    let images = layer_images(scene);
    let index = |m: &Option<std::sync::Arc<rmb_core::maps::Map>>, name: &str| match m {
        Some(_) => images.iter().position(|n| n == name.trim()).map_or(-1.0, |i| i as f32),
        None => -1.0,
    };
    lut.resize(LUT_LAYERS, [0.0; 4]);
    let lists = std::iter::once(&scene.material.layers).chain(scene.objects.iter().map(|o| &o.material.layers));
    for (m, layers) in lists.take(9).enumerate() {
        let prepared = rmb_core::texture::prepare(layers);
        for i in 0..rmb_core::texture::MAX_LAYERS {
            let base = LUT_LAYERS + (m * 4 + i) * 11;
            lut.resize(base + 11, [0.0; 4]);
            let Some(p) = prepared.get(i) else {
                lut[base][0] = -1.0;
                continue;
            };
            let l = &p.layer;
            let r = p.rot;
            let texels = p.image.as_ref().map_or(1.0, |m| m.width.max(m.height) as f32);
            let f = |v: f64| v as f32;
            lut[base] = [l.mapping.index() as f32, if l.space == rmb_core::texture::Space::World { 1.0 } else { 0.0 }, l.blend.index() as f32, l.target.index() as f32];
            lut[base + 1] = [f(l.scale), f(l.opacity), f(l.strength), f(l.mask_contrast)];
            lut[base + 2] = [f(l.offset[0]), f(l.offset[1]), f(l.offset[2]), index(&p.image, &l.image)];
            lut[base + 3] = [l.color[0], l.color[1], l.color[2], index(&p.mask, &l.mask)];
            lut[base + 4] = [f(r[0][0]), f(r[0][1]), f(r[0][2]), if l.mask_invert { 1.0 } else { 0.0 }];
            lut[base + 5] = [f(r[1][0]), f(r[1][1]), f(r[1][2]), texels];
            lut[base + 6] = [f(r[2][0]), f(r[2][1]), f(r[2][2]), if l.use_alpha { 1.0 } else { 0.0 }];
            lut[base + 7] = [l.mask_kind.index() as f32, f(l.mask_scale), f(l.mask_level.clamp(0.0, 1.0)), f(l.mask_softness.clamp(0.0, 1.0))];
            let d = rmb_core::v3(l.mask_dir[0], l.mask_dir[1], l.mask_dir[2]);
            let d = if d.length() > 1e-12 { d.normalize() } else { rmb_core::v3(0.0, 0.0, 1.0) };
            lut[base + 8] = [f(l.mask_warp), f(d.x), f(d.y), f(d.z)];
            lut[base + 9] = [f(l.shine), f(l.roughness), f(l.glow), f(l.mix_noise_size)];
            lut[base + 10] = l.mix.map(|w| f(w.clamp(-1.0, 1.0)));
        }
    }
}

/// LUT entries before the glow bands (march.wgsl `LUT_BANDS`): after the texture layers of 9
/// materials.
const LUT_BANDS: usize = LUT_LAYERS + 9 * rmb_core::texture::MAX_LAYERS * 11;

/// The glow bands of the main material and the objects' own ones (appended to `lut` at
/// `LUT_BANDS`: per material `MAX_BANDS` bands of 2 entries: position, half width, core half
/// width, emission; color, 1 = in use).
/// LUT entries before the sky's environment maps (`env_lut`): after the glow bands of 9
/// materials; radiance map then irradiance map, one entry per texel.
const LUT_ENV: usize = LUT_BANDS + 9 * rmb_core::gradient::MAX_BANDS * 2;
const LUT_IRR: usize = LUT_ENV + rmb_core::sky_env::ENV_W * rmb_core::sky_env::ENV_H;
/// LUT entries before the lightning bolts (`bolts_gpu`).
const LUT_BOLTS: usize = LUT_IRR + rmb_core::sky_env::IRR_W * rmb_core::sky_env::IRR_H;

/// The sky's environment maps for march.wgsl `env_lookup` (from `LUT_ENV`).
fn env_lut(scene: &Scene, lut: &mut Vec<[f32; 4]>) {
    let Some(env) = rmb_core::sky_env::for_scene(scene) else { return };
    lut.resize(LUT_ENV, [0.0; 4]);
    lut.extend(env.radiance.iter().chain(&env.irradiance).map(|c| [c[0], c[1], c[2], 0.0]));
}
/// LUT entries per bolt chunk: center + radius, segment count, then per segment (a, radius),
/// (b, brightness).
const BOLT_CHUNK: usize = 2 + 2 * rmb_core::storm::CHUNK;

/// The active lightning bolts for march.wgsl `bolt_glow`, appended from `LUT_BOLTS`.
fn bolts_gpu(scene: &Scene, lut: &mut Vec<[f32; 4]>) {
    let Some(f) = rmb_core::storm::StormFrame::for_scene(scene) else { return };
    lut.resize(LUT_BOLTS, [0.0; 4]);
    let v = |p: rmb_core::V3, w: f64| [p.x as f32, p.y as f32, p.z as f32, w as f32];
    for c in &f.chunks {
        let start = lut.len();
        lut.push(v(c.center, c.radius));
        lut.push([c.segs.len() as f32, c.split as f32, 0.0, 0.0]);
        for k in 0..rmb_core::storm::CHUNK {
            match c.segs.get(k) {
                Some(g) => {
                    lut.push(v(g.a, g.r));
                    lut.push(v(g.b, g.w));
                }
                None => lut.extend([[0.0; 4]; 2]),
            }
        }
        debug_assert_eq!(lut.len() - start, BOLT_CHUNK, "march.wgsl BOLT_CHUNK");
    }
}

/// The storm for march.wgsl (layout in the `storm` field of `U`; zero without lightning).
fn storm_gpu(scene: &Scene) -> [[f32; 4]; 7] {
    let Some(f) = rmb_core::storm::StormFrame::for_scene(scene) else { return [[0.0; 4]; 7] };
    let v = |a: [f64; 3], w: f64| [a[0] as f32, a[1] as f32, a[2] as f32, w as f32];
    let mut out = [[0.0f32; 4]; 7];
    if let Some((c, g)) = f.planet {
        out[6] = v(c.to_array(), g);
    }
    out[0] = [LUT_BOLTS as f32, f.chunks.len() as f32, f.split as f32, f.halo_width as f32];
    out[1] = v(f.color, f.cloud_lights.len().min(2) as f64);
    for (i, l) in f.cloud_lights.iter().take(2).enumerate() {
        out[2 + 2 * i] = v(l.pos.to_array(), 0.0);
        out[3 + 2 * i] = v(l.color, 0.0);
    }
    out
}

/// The open sea (`Program::sea_plane`) for march.wgsl `sea_hit` and the environment light
/// (layout in the `env` field of `U`).
fn env_gpu(scene: &Scene, prog: &Program) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    if rmb_core::sky_env::active(scene) {
        out[0] = [1.0, LUT_ENV as f32, LUT_IRR as f32, 0.0];
    }
    if let Some((c, n, obj)) = prog.sea_plane() {
        out[1] = [c.x as f32, c.y as f32, c.z as f32, 1.0];
        out[2] = [n.x as f32, n.y as f32, n.z as f32, obj as f32];
    }
    out
}

/// Light maps for march.wgsl `light_map_read` (`render::LightMapFrame`), four entries each:
/// [0..2] rows of the matrix from a world direction to the image's frame (camera axes and
/// rotation), [0].w: on; [3] color × intensity, w: occlusion. The images are in the maps
/// buffer under `LIGHT_MAP_KEY - k` (shading) and `LIGHT_MAP_KEY - 4 - k` (bounces).
fn light_maps_gpu(maps: &[rmb_core::render::LightMapFrame]) -> [[f32; 4]; 16] {
    let mut out = [[0.0; 4]; 16];
    for (k, m) in maps.iter().take(rmb_core::scene::MAX_LIGHT_MAPS).enumerate() {
        let axes = m.axes.map_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], |a| a.map(|v| v.to_array()));
        for j in 0..3 {
            // Row j of rotᵀ · axes.
            let row = [0, 1, 2].map(|c| (0..3).map(|i| m.rot[i][j] * axes[i][c]).sum::<f64>());
            out[4 * k + j] = [row[0] as f32, row[1] as f32, row[2] as f32, if j == 0 { 1.0 } else { 0.0 }];
        }
        out[4 * k + 3] = [m.color[0] as f32, m.color[1] as f32, m.color[2] as f32, m.occlusion as f32];
    }
    out
}

/// Maps-buffer key of light map 0's shading image (march.wgsl `LIGHT_MAP_KEY`).
const LIGHT_MAP_KEY: u32 = u32::MAX - 3;

/// The water spray's light for march.wgsl `spray_white` / `spray_lit` / `spray_glint` and its
/// shadow (`render::SprayLight`; w of the direction: the light's index, -1 none).
fn spray_gpu(scene: &Scene, lights: &[rmb_core::render::FrameLight]) -> [[f32; 4]; 3] {
    let l = rmb_core::render::spray_light(scene, lights);
    let v = |c: [f64; 3]| [c[0] as f32, c[1] as f32, c[2] as f32, 0.0];
    let index = l.index.map_or(-1.0, |i| i as f32);
    [v(l.ambient), [l.dir.x as f32, l.dir.y as f32, l.dir.z as f32, index], v(l.color)]
}

/// The weather for march.wgsl `weather_*` (layout in the `weather` field of `U`; zero
/// without weather).
fn weather_gpu(scene: &Scene, lights: &[rmb_core::render::FrameLight]) -> [[f32; 4]; 21] {
    let light = rmb_core::weather::light_level(scene, lights);
    let Some(w) = rmb_core::weather::WeatherFrame::for_scene(scene, light) else { return [[0.0; 4]; 21] };
    let bits = |c: [i32; 3], x: f32| [f32::from_bits(c[0] as u32), f32::from_bits(c[1] as u32), f32::from_bits(c[2] as u32), x];
    let l = &w.lat;
    let v = |a: [f64; 3], x: f64| [a[0] as f32, a[1] as f32, a[2] as f32, x as f32];
    let (b, c, r, on) = w.local.map_or(([rmb_core::V3::ZERO; 3], rmb_core::V3::ZERO, 0.0, 0.0), |(b, c, r)| (b, c, r, 1.0));
    [
        [w.kind.index() as f32, w.share as f32, w.radius as f32, w.cell as f32],
        v(w.fall.to_array(), w.streak),
        v(w.offset.to_array(), w.reach),
        v(w.light, w.opacity),
        [w.haze as f32, w.haze_top as f32, w.wetness as f32, w.snow_cover as f32],
        v(w.haze_light, w.splashes),
        [w.mist as f32, w.mist_base as f32, w.mist_height as f32, w.snow_slope as f32],
        v(w.mist_light, w.ripple_cell),
        v(w.snow_color, w.time),
        v(w.origin.to_array(), w.lens_drops),
        v(b[0].to_array(), r),
        v(b[1].to_array(), on),
        v(b[2].to_array(), 0.0),
        v(c.to_array(), 0.0),
        v(l.basis[0].to_array(), l.patch.1.x),
        v(l.basis[1].to_array(), l.patch.1.y),
        v(l.basis[2].to_array(), l.patch.1.z),
        v(l.cam.to_array(), l.ring.1.y),
        bits(l.part.0, f32::from_bits(l.ring.0[0] as u32)),
        // Integer bits go in as they are (a round trip through f64 could change NaN patterns).
        {
            let mut r = v(l.part.1.to_array(), 0.0);
            r[3] = f32::from_bits(l.ring.0[1] as u32);
            r
        },
        bits(l.patch.0, l.ring.1.x as f32),
    ]
}

fn bands_gpu(scene: &Scene, lut: &mut Vec<[f32; 4]>) {
    use rmb_core::gradient::{MAX_BANDS, active_bands};
    lut.resize(LUT_BANDS, [0.0; 4]);
    let lists = std::iter::once(&scene.material.bands).chain(scene.objects.iter().map(|o| &o.material.bands));
    for (m, bands) in lists.take(9).enumerate() {
        let base = LUT_BANDS + m * MAX_BANDS * 2;
        lut.resize(base + MAX_BANDS * 2, [0.0; 4]);
        for (i, b) in active_bands(bands).iter().enumerate() {
            let (half, inner) = b.extent();
            lut[base + 2 * i] = [b.pos as f32, half as f32, inner as f32, b.emission];
            lut[base + 2 * i + 1] = [b.color[0], b.color[1], b.color[2], 1.0];
        }
    }
}

const _: () = assert!(LUT_BANDS == 5644, "march.wgsl LUT_BANDS");

/// The object buffer and the LUT blocks of their materials (appended to `lut`).
fn objects_gpu(scene: &Scene, prog: &Program, lut: &mut Vec<[f32; 4]>) -> Vec<ObjGpu> {
    use rmb_core::fractal::ObjectShape;
    let m = &scene.material;
    let mut out = Vec::new();
    for (j, o) in prog.objects.iter().enumerate() {
        let mut g = ObjGpu::zeroed();
        for r in 0..3 {
            g.inv[r] = [o.inv[r][0] as f32, o.inv[r][1] as f32, o.inv[r][2] as f32, 0.0];
        }
        g.inv[0][3] = o.scale as f32;
        g.size = [o.size.x as f32, o.size.y as f32, o.size.z as f32, 0.0];
        g.rep = [o.repeat[0] as f32, o.repeat[1] as f32, o.repeat[2] as f32, 0.0];
        g.rep_lim = [o.repeat_limit[0] as f32, o.repeat_limit[1] as f32, o.repeat_limit[2] as f32, 0.0];
        g.inv[1][3] = o.op as f32;
        g.inv[2][3] = o.smooth as f32;
        g.pos = v4(o.pos, 0.0);
        g.pos[3] = o.material as f32;
        match &o.shape {
            ObjectShape::Fractal(f) => {
                g.frac = [f.w_slice as f32, if f.julia { 1.0 } else { 0.0 }, f.max_iterations as f32, f.repeat_from as f32];
                g.julia = f.julia_c.map(|v| v as f32);
                g.misc = [f.bailout2 as f32, f.de_scale as f32, f.scene_de_scale as f32, 0.0];
                // Both chains of a DE combination share the sixteen slot entries.
                let p2 = f.part2.as_deref();
                for (i, s) in f.slots.iter().chain(p2.map(|p| p.slots.iter()).into_iter().flatten()).take(16).enumerate() {
                    let (r, c) = (i / 4, i % 4);
                    g.slots[r][c] = s.iterations;
                    g.xstart[r][c] = s.start;
                    g.xstop[r][c] = s.stop;
                    g.xflags[r][c] = u32::from(!s.add_c) | (u32::from(!s.check_bailout) << 1);
                    g.xweight[r][c] = s.weight as f32;
                }
                let rot = f.rotation_4d.unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
                g.rot4 = rot.map(|r| r.map(|v| v as f32));
                g.cfac = [f.c_factor[0] as f32, f.c_factor[1] as f32, f.c_factor[2] as f32, f.min_iterations as f32];
                let [w1, w2] = f.blend.unwrap_or([0.0; 2]);
                g.comb = [f.combine_mode.index() as f32, p2.map_or(0.0, |p| p.max_iterations as f32), p2.map_or(0.0, |p| p.repeat_from as f32), f.combine_smooth as f32];
                g.comb2 = [p2.map_or(1.0, |p| p.de_scale as f32), f.mix_pow as f32, w1 as f32, w2 as f32];
            }
            ObjectShape::Primitive(kind, a) => {
                g.prim = [a[0], a[1], a[2], a[3]].map(|v| v as f32);
                g.prim2 = [a[4], a[5], a[6], a[7]].map(|v| v as f32);
                g.prim3 = [a[8], a[9], a[10], a[11]].map(|v| v as f32);
                // Primitives use the fractal fields for their kind and four more parameters.
                g.frac[0] = *kind as f32;
                g.julia = [a[12], a[13], a[14], a[15]].map(|v| v as f32);
                // Plants: the swaying's moment.
                g.comb[0] = o.plants.as_ref().map_or(0.0, |f| f.phase as f32);
                g.misc[3] = 1.0;
            }
            ObjectShape::Model(_) => g.misc[3] = 2.0,
        }
        // The material: the object's own one (its LUT block), or the main one.
        let base = LUT_OBJECTS + 512 * j;
        lut.resize(base, [0.0; 4]);
        match scene.objects.get(o.material.wrapping_sub(1)).filter(|_| o.material > 0) {
            Some(so) => {
                let om = &so.material;
                let gr = &om.gradient;
                lut.extend(rmb_core::gradient::lut(gr).iter().zip(rmb_core::gradient::lut_emission(gr)).map(|(c, e)| [c[0], c[1], c[2], e]));
                lut.extend(rmb_core::gradient::lut_specular(gr).iter().zip(rmb_core::gradient::lut_transparency(gr)).map(|(c, t)| [c[0], c[1], c[2], t]));
                g.mat = [om.color_mode.index() as f32, om.color_scale as f32, om.color_offset as f32, if om.repeat { 1.0 } else { 0.0 }];
                g.mat2 = [1.0, om.pattern.index() as f32, om.pattern_size as f32, base as f32];
            }
            None => {
                lut.resize(base + 512, [0.0; 4]);
                g.mat = [m.color_mode.index() as f32, m.color_scale as f32, m.color_offset as f32, if m.repeat { 1.0 } else { 0.0 }];
                g.mat2 = [m.saturation as f32, 0.0, 1.0, 0.0];
            }
        }
        out.push(g);
    }
    if out.is_empty() {
        // The buffer must not be empty.
        out.push(ObjGpu::zeroed());
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniforms {
    a: [f32; 4],
    b: [f32; 4],
    size: [u32; 4],
    bloom: [f32; 4],
    lv: [[u32; 4]; 6],
    lw: [[f32; 4]; 6],
    streak: [f32; 4],
    slv: [u32; 4],
    /// Streak threshold, length, angle, directions (used by the bloom passes).
    sprm: [f32; 4],
    /// White balance factors, w: chromatic aberration (share of the distance from the center).
    wb: [f32; 4],
    /// Split toning: shadow color, w: amount; highlight color, w: amount.
    shadow: [f32; 4],
    highlight: [f32; 4],
}

/// Streak regions after the bloom pyramid: source, two scratch levels, the sum (first texel,
/// width, height each) and the texels of pyramid and regions.
fn streak_regions(w: u32, h: u32) -> ([[u32; 4]; 4], u32) {
    let (levels, total) = bloom_levels(w, h);
    let (lw, lh) = (levels[0][1], levels[0][2]);
    let n = lw * lh;
    (std::array::from_fn(|k| [total + k as u32 * n, lw, lh, 0]), total + 4 * n)
}

/// The bloom pyramid of a `w` × `h` image: per level its first texel, width and height, and
/// the texels of all levels.
fn bloom_levels(w: u32, h: u32) -> (Vec<[u32; 4]>, u32) {
    let mut off = 0;
    let mut out = Vec::new();
    for (lw, lh) in rmb_core::render::bloom::level_sizes(w, h) {
        out.push([off, lw, lh, 0]);
        off += lw * lh;
    }
    (out, off)
}

/// Uniforms of one bloom pass (bloom.wgsl `BP`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BloomPass {
    dst: [u32; 4],
    src: [u32; 4],
    img: [u32; 4],
    prm: [f32; 4],
    prm2: [f32; 4],
}

fn v4(v: rmb_core::V3, w: f64) -> [f32; 4] {
    [v.x as f32, v.y as f32, v.z as f32, w as f32]
}

fn c4(c: [f32; 3], w: f64) -> [f32; 4] {
    [c[0], c[1], c[2], w as f32]
}

/// Whether a material in use (the main one and the objects' own ones) emits light.
fn emissive_any(scene: &Scene, prog: &Program) -> bool {
    let m = &scene.material;
    let own: Vec<_> = prog.objects.iter().filter_map(|o| scene.objects.get(o.material.wrapping_sub(1)).filter(|_| o.material > 0)).collect();
    let glow_layer = |l: &[rmb_core::texture::TextureLayer]| l.iter().any(|l| l.enabled && l.target == rmb_core::texture::Target::Emission);
    let band = |b: &[rmb_core::gradient::GlowBand]| rmb_core::gradient::active_bands(b).iter().any(|b| b.emission > 0.0);
    m.gradient.iter().chain(own.iter().flat_map(|so| so.material.gradient.iter())).any(|s| s.emission > 0.0)
        || band(&m.bands)
        || own.iter().any(|so| band(&so.material.bands))
        || glow_layer(&m.layers)
        || own.iter().any(|so| glow_layer(&so.material.layers))
}

/// `tile`: the rendered part of a larger image (left, top, full width, full height).
fn uniforms(scene: &Scene, prog: &Program, w: u32, h: u32, fast: bool, tile: Option<[u32; 4]>) -> Uniforms {
    let tile = tile.unwrap_or([0, 0, w, h]);
    // Camera and pixel size follow the full image.
    let fr = Frame::new(scene, tile[2], tile[3]);
    let cam = &scene.camera;
    let l = &scene.lighting;
    let bg = &scene.background;
    let mut lights = [GLight::zeroed(); rmb_core::scene::MAX_LIGHTS];
    for (g, fl) in lights.iter_mut().zip(&fr.lights) {
        g.dir = v4(fl.point.unwrap_or(fl.dir), fl.specular);
        use rmb_core::render::LightShape;
        // w: the kind (0 directional, 1 point, 2 spot, 3 area, 4 line; above 0.5 positional).
        let kind = match fl.shape {
            LightShape::Directional => 0.0,
            LightShape::Point => 1.0,
            LightShape::Spot { axis, cos_outer, cos_inner } => {
                g.shape0 = v4(axis, cos_outer);
                g.shape1 = [cos_inner as f32, 0.0, 0.0, 0.0];
                2.0
            }
            LightShape::Area { n, u, v } => {
                g.shape0 = v4(n, 0.0);
                g.shape1 = v4(u, 0.0);
                g.shape2 = v4(v, 0.0);
                3.0
            }
            LightShape::Line { end } => {
                g.shape0 = v4(end, 0.0);
                4.0
            }
        };
        g.color = [fl.color[0] as f32, fl.color[1] as f32, fl.color[2] as f32, if fl.point.is_some() { kind } else { 0.0 }];
        g.opts = [if fl.shadows { 1.0 } else { 0.0 }, fl.softness as f32, fl.diffuse.index() as f32, fl.occlusion as f32];
        if let Some(gl) = &fl.glow {
            g.glow = [gl.shape.index() as f32 + 1.0, gl.r2 as f32, if gl.additive { 1.0 } else { 0.0 }, 0.0];
            g.glow_col = [gl.color[0] as f32, gl.color[1] as f32, gl.color[2] as f32, 0.0];
        }
        g.glow[3] = fl.volumetric as f32;
    }
    let mut cuts = [[0.0f32; 4]; 3];
    for (c, (axis, pos, above)) in cuts.iter_mut().zip(&prog.cuts) {
        *c = [*axis as f32, *pos as f32, if *above { 1.0 } else { 0.0 }, 0.0];
    }
    // Per slot: iterations, iteration range, flags (1: no constant, 2: no escape test) and
    // weight (Mandelbulber per-slot settings).
    let mut slots = [[0u32; 4]; 16];
    let mut slotw = [[1.0f32; 4]; 4];
    let all = prog.slots.iter().chain(prog.part2.iter().flat_map(|p| p.slots.iter()));
    for (i, (s, ps)) in slots.iter_mut().zip(all).enumerate() {
        *s = [ps.iterations, ps.start, ps.stop, u32::from(!ps.add_c) | (u32::from(!ps.check_bailout) << 1)];
        slotw[i / 4][i % 4] = ps.weight as f32;
    }
    let cfac = [prog.c_factor[0] as f32, prog.c_factor[1] as f32, prog.c_factor[2] as f32, prog.min_iterations as f32];
    let p2 = prog.part2.as_deref();
    let comb = [prog.combine_mode.index() as f32, p2.map(|p| p.max_iterations).unwrap_or(1) as f32, p2.map(|p| p.repeat_from).unwrap_or(0) as f32, prog.combine_smooth as f32];
    let scales = [
        prog.de_scale as f32,
        p2.map(|p| p.de_scale).unwrap_or(1.0) as f32,
        if prog.inside { 1.0 } else { 0.0 },
        rmb_core::render::start_distance(scene) as f32,
    ];
    let rot = prog.rotation_4d.unwrap_or([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    let rot4 = rot.map(|r| r.map(|v| v as f32));
    let ao_mode = match l.ao_mode {
        AoMode::Off => 0.0,
        AoMode::Fast => 1.0,
        AoMode::Raytraced => 2.0,
    };
    let m = &scene.material;
    let fog = &scene.fog;
    let (pnear, pcell) = if prog.planet.is_some() { near_gpu(scene, prog) } else { ([[0.0; 4]; NEAR_VEC4], [[0; 4]; NEAR_CELLS]) };
    Uniforms {
        cam_pos: v4(cam.position, fr.tan_half),
        cam_right: v4(cam.right, fr.aspect),
        cam_up: v4(cam.up, fr.pixel_angle),
        cam_fwd: v4(cam.forward, scene.march.max_distance),
        size: [w, h, 0, fr.lights.len() as u32],
        band: [0, 0, scene.march.max_steps.max(1), scene.march.refine_steps],
        march: [scene.march.detail as f32, scene.march.step as f32, prog.bailout2.min(3.0e38) as f32, prog.scene_de_scale as f32],
        frac: [prog.w_slice as f32, if prog.julia { 1.0 } else { 0.0 }, prog.max_iterations as f32, prog.repeat_from as f32],
        julia: prog.julia_c.map(|v| v as f32),
        ao: [ao_mode, l.ao_strength as f32, l.ao_radius as f32, l.ambient as f32],
        sky: c4(l.sky_color, l.shininess),
        ground: c4(l.ground_color, m.specular),
        bg_top: c4(
            bg.top,
            match bg.mode {
                BackgroundMode::Solid => 0.0,
                BackgroundMode::Gradient => 1.0,
                BackgroundMode::Vertical => 2.0,
                BackgroundMode::Sky => 3.0,
            },
        ),
        bg_horizon: c4(bg.horizon, 0.0),
        bg_bottom: c4(bg.bottom, 0.0),
        fog: c4(scene.fog.color, scene.fog.density),
        glow: c4(scene.fog.glow_color, scene.fog.glow),
        dof: [if scene.dof.enabled { 1.0 } else { 0.0 }, scene.dof.aperture as f32, scene.dof.focus_distance as f32, if fast { 1.0 } else { 0.0 }],
        color: [m.color_mode.index() as f32, m.color_scale as f32, m.color_offset as f32, if m.repeat { 1.0 } else { 0.0 }],
        color2: [m.saturation as f32, prog.cuts.len() as f32, m.depth_shift as f32, m.depth_reference as f32],
        cuts,
        slots,
        lights,
        comb,
        scales,
        rot4,
        amb_up: v4(fr.ambient_up, bg.curve),
        fog2: [if fog.mode == FogMode::Range { 1.0 } else { 0.0 }, fog.strength as f32, fog.start as f32, fog.curve as f32],
        fog3: [if fog.squared { 1.0 } else { 0.0 }, if fog.from_background { 1.0 } else { 0.0 }, m.detail_shift as f32, m.reflection_bounces as f32],
        glow2: c4(fog.glow_color2, fog.glow_mix_steps),
        glow3: [fog.glow_offset as f32, if fog.glow_blend { 1.0 } else { 0.0 }, fog.glow_iteration as f32, m.reflection as f32],
        bg_rot: {
            let m = rmb_core::maps::rotation_matrix(bg.image_rotation);
            let has = !bg.image.trim().is_empty() && rmb_core::render::background_image(scene).is_some();
            let flags = [if has { 1.0 } else { 0.0 }, if scene.post.display_space { 1.0 } else { 0.0 }, 0.0];
            [0, 1, 2].map(|i| [m[i][0] as f32, m[i][1] as f32, m[i][2] as f32, flags[i]])
        },
        blend: {
            let [a, b] = prog.blend.unwrap_or([0.0; 2]);
            [a as f32, b as f32, scene.march.smooth_normals.min(8) as f32, l.roughness as f32]
        },
        interior: [if m.interior.is_empty() { 0.0 } else { 1.0 }, m.interior_scale as f32, m.interior_offset as f32, prog.mix_pow as f32],
        cmap0: {
            let on = rmb_core::maps::get_any(&m.color_map.image).is_some();
            let cm = &m.color_map;
            [if on { cm.mode.index() as f32 + 1.0 } else { 0.0 }, cm.scale as f32, cm.offset[0] as f32, cm.offset[1] as f32]
        },
        cmap1: {
            let (s, c) = m.color_map.rotation[2].to_radians().sin_cos();
            [c as f32, s as f32, m.color_map.iter_scale as f32, m.color_map.iter_offset as f32]
        },
        cmap2: {
            let avg = rmb_core::maps::get_any(&m.color_map.image).map(|m| m.average()).unwrap_or([0.0; 3]);
            [if m.color_map.luminance_only { 1.0 } else { 0.0 }, avg[0] as f32, avg[1] as f32, avg[2] as f32]
        },
        cmap_rot: {
            let r = rmb_core::maps::rotation_matrix(m.color_map.rotation);
            [0, 1, 2].map(|i| [r[i][0] as f32, r[i][1] as f32, r[i][2] as f32, 0.0])
        },
        glass: [if m.transmission && m.reflection > 0.0 { 1.0 } else { 0.0 }, m.refraction_index as f32, m.absorption as f32, m.scattering as f32],
        glass2: [rmb_core::spectrum::cauchy_b(m.dispersion) as f32, 0.0, 0.0, 0.0],
        emis: {
            let any = emissive_any(scene, prog);
            let on = |v: f64| if any { v.max(0.0) as f32 } else { 0.0 };
            [on(m.emission_light), m.emission_reach as f32, on(m.emission_glow), m.emission_glow_size as f32]
        },
        emis2: {
            let any = emissive_any(scene, prog);
            [m.emission_rays.clamp(1, 8) as f32, if any { m.steam.max(0.0) as f32 } else { 0.0 }, m.steam_size as f32, m.steam_grain as f32]
        },
        c2opt: [m.second_choice.index() as f32, m.lli_multiplier as f32, m.color_on_iteration as f32, 0.0],
        deep_hi: {
            let r = prog.deep.unwrap_or([0.0; 3]);
            [split_dd(r[0]).0, split_dd(r[1]).0, split_dd(r[2]).0, 1.0]
        },
        deep_lo: {
            let r = prog.deep.unwrap_or([0.0; 3]);
            [split_dd(r[0]).1, split_dd(r[1]).1, split_dd(r[2]).1, split_dd(prog.w_slice).1]
        },
        julia_lo: prog.julia_c.map(|v| split_dd(v).1),
        blend_lo: {
            let [a, b] = prog.blend.unwrap_or([0.0; 2]);
            [split_dd(a).1, split_dd(b).1, 0.0, 0.0]
        },
        ccenter: [m.color_center[0] as f32, m.color_center[1] as f32, m.color_center[2] as f32, 0.0],
        cdir: {
            let d = m.color_direction;
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if len > 0.0 { [(d[0] / len) as f32, (d[1] / len) as f32, (d[2] / len) as f32, 0.0] } else { [0.0, 0.0, 1.0, 0.0] }
        },
        path: {
            let on = l.render_mode == rmb_core::scene::RenderMode::PathTraced;
            [if on { 1.0 } else { 0.0 }, l.path_bounces.clamp(1, 16) as f32, l.path_clamp.max(0.0) as f32, l.path_reach.max(0.0) as f32]
        },
        emis3: [m.steam_offset[0] as f32, m.steam_offset[1] as f32, m.steam_offset[2] as f32, m.steam_cover as f32],
        bg2: [
            bg.image_intensity as f32,
            if bg.image_screen { 1.0 } else { 0.0 },
            if l.ambient_from_background { 1.0 } else { 0.0 },
            if bg.image_fog_add { 1.0 } else { 0.0 },
        ],
        mot_pos: scene.motion_end.as_ref().map_or([0.0; 4], |c| v4(c.position, 1.0)),
        mot_fwd: scene.motion_end.as_ref().map_or([0.0; 4], |c| v4(c.forward, c.tan_half_fov())),
        mot_right: scene.motion_end.as_ref().map_or([0.0; 4], |c| v4(c.right, 0.0)),
        mot_up: scene.motion_end.as_ref().map_or([0.0; 4], |c| v4(c.up, 0.0)),
        fog4: [scene.fog.scatter.max(0.0) as f32, scene.fog.scatter_forward as f32, scene.fog.glow_offset_depth as f32, 0.0],
        gloss: [scene.material.gloss.clamp(0.0, 1.0) as f32, fr.step_cap as f32, fr.step_sub as f32, fr.march_step as f32],
        shim: [m.shimmer.max(0.0) as f32, m.shimmer_size as f32, m.shimmer_phase as f32, m.color_map.emission.max(0.0) as f32],
        film: [m.film.clamp(0.0, 1.0) as f32, m.film_thickness as f32, m.film_variation as f32, m.film_size as f32],
        film2: [m.film_ior as f32, m.film_phase as f32, 0.0, 0.0],
        transl: [m.translucency.clamp(0.0, rmb_core::render::cpu::TRANSLUCENCY_MAX) as f32, m.translucency_depth.max(1e-9) as f32, 0.0, 0.0],
        transl_col: [m.translucency_color[0], m.translucency_color[1], m.translucency_color[2], 0.0],
        // Placement of the main fractal: inverse rotation rows divided by the scale per axis
        // (w of the first: the smallest scale), position (deep zoom: in the reference point).
        mt0: prog.main_transform.map_or([0.0; 4], |t| v4(rmb_core::v3(t.inv[0][0], t.inv[0][1], t.inv[0][2]) * (1.0 / t.size.x), t.scale)),
        mt1: prog.main_transform.map_or([0.0; 4], |t| v4(rmb_core::v3(t.inv[1][0], t.inv[1][1], t.inv[1][2]) * (1.0 / t.size.y), 0.0)),
        mt2: prog.main_transform.map_or([0.0; 4], |t| v4(rmb_core::v3(t.inv[2][0], t.inv[2][1], t.inv[2][2]) * (1.0 / t.size.z), 0.0)),
        mt_pos: prog.main_transform.filter(|_| prog.deep.is_none()).map_or([0.0; 4], |t| v4(t.pos, 0.0)),
        haze: [scene.fog.haze.max(0.0) as f32, scene.fog.haze_start as f32, scene.fog.haze_glow as f32, if scene.fog.haze_gradient { 1.0 } else { 0.0 }],
        haze_col: c4(scene.fog.haze_color, scene.fog.haze_end),
        slotw,
        cfac,
        view: [fr.view.projection.index() as f32, fr.view.fisheye_half as f32, fr.view.stereo.index() as f32, if fr.view.swap { 1.0 } else { 0.0 }],
        view2: [fr.view.half_eye as f32, fr.view.convergence as f32, if fr.view.anaglyph_color { 1.0 } else { 0.0 }, fr.view.eye_count() as f32],
        grid: [0.0; 4],
        grid2: [0.0; 4],
        tile,
        dof2: [scene.dof.blades.min(9) as f32, scene.dof.blade_rotation.to_radians() as f32, 0.0, 0.0],
        wmed: medium_gpu(prog, &fr.lights),
        cover: {
            let mut c = [[0.0f32; 4]; 4];
            for (i, hc) in prog.covers.iter().enumerate().take(10) {
                c[i / 4][i % 4] = hc.phase as f32;
            }
            // Level of detail of plants (mirrors cpu::plant_lod): detail × pixel angle.
            c[2][3] = (scene.march.plant_detail.max(0.0) * fr.pixel_angle) as f32;
            // Far plants (mirrors cpu::plant_far): far pixels × pixel angle.
            c[2][2] = (scene.march.plant_far.max(0.0) * fr.pixel_angle) as f32;
            c[3][0] = if prog.plant_simple_shading { 1.0 } else { 0.0 };
            c
        },
        atmo: sky_gpu(&rmb_core::sky::SkyFrame::for_scene(scene)),
        night: night_gpu(scene, &rmb_core::sky::SkyFrame::for_scene(scene)),
        planet: planet_gpu(scene, &fr),
        pnear,
        pcell,
        origin: [prog.origin[0] as f32, prog.origin[1] as f32, prog.origin[2] as f32, 0.0],
        vol: match &fr.volumetric {
            Some(v) => [[v.steps as f32, v.reach as f32, v.forward as f32, v.dust as f32], [v.dust_size as f32, v.lights.len() as f32, 0.0, 0.0]],
            None => [[0.0; 4]; 2],
        },
        cloud: clouds_gpu(scene),
        storm: storm_gpu(scene),
        env: env_gpu(scene, prog),
        weather: weather_gpu(scene, &fr.lights),
        spray: spray_gpu(scene, &fr.lights),
        lmap: light_maps_gpu(&fr.light_maps),
        grp: {
            let mut g = [[0.0; 4]; 4];
            for (i, (op, k)) in prog.groups.iter().take(rmb_core::compose::MAX_GROUPS).enumerate() {
                g[i / 2][2 * (i % 2)] = *op as f32;
                g[i / 2][2 * (i % 2) + 1] = *k as f32;
            }
            g
        },
        haze2: [if scene.fog.haze_shape == rmb_core::scene::HazeShape::Iterations { 1.0 } else { 0.0 }, scene.fog.haze_size as f32, 0.0, 0.0],
    }
}

fn post_uniforms(scene: &Scene, w: u32, h: u32) -> PostUniforms {
    let p = &scene.post;
    PostUniforms {
        a: [p.exposure as f32, p.gamma as f32, p.contrast as f32, p.saturation as f32],
        b: [if p.tone_map { 1.0 } else { 0.0 }, p.vignette as f32, if p.display_space { 1.0 } else { 0.0 }, 0.0],
        size: [w, h, 0, 0],
        bloom: {
            let n = bloom_levels(w, h).0.len();
            [if p.bloom > 0.0 { p.bloom as f32 } else { 0.0 }, n as f32, p.bloom_threshold as f32, 0.0]
        },
        lv: {
            let mut lv = [[0u32; 4]; 6];
            for (d, l) in lv.iter_mut().zip(bloom_levels(w, h).0) {
                *d = l;
            }
            lv
        },
        lw: {
            let (levels, _) = bloom_levels(w, h);
            let mut lw = [[0f32; 4]; 6];
            for (d, wt) in lw.iter_mut().zip(rmb_core::render::bloom::level_weights(p.bloom_size, levels.len())) {
                d[0] = wt;
            }
            lw
        },
        streak: {
            let s = p.streak.max(0.0) as f32;
            [p.streak_tint[0] * s, p.streak_tint[1] * s, p.streak_tint[2] * s, if p.streak > 0.0 { 1.0 } else { 0.0 }]
        },
        slv: streak_regions(w, h).0[3],
        sprm: [p.streak_threshold as f32, p.streak_length as f32, p.streak_angle as f32, p.streak_count.clamp(1, 4) as f32],
        wb: {
            let f = rmb_core::render::white_balance(p);
            [f[0] as f32, f[1] as f32, f[2] as f32, (p.chromatic * 0.01) as f32]
        },
        shadow: c4(p.shadow_color, p.shadow_amount.clamp(0.0, 1.0)),
        highlight: c4(p.highlight_color, p.highlight_amount.clamp(0.0, 1.0)),
    }
}

/// The program the GPU renders for `scene` (`prog` = `Program::for_scene(scene)`), and in deep
/// zoom the scene shifted relative to the camera that it renders instead.
fn render_program(scene: &Scene, mut prog: Program, deep: bool, relative: bool) -> (Option<Scene>, Program) {
    let mut shifted = None;
    if deep {
        // Deep zoom: everything relative to the camera, the fractal in double-float.
        let r = scene.camera.position;
        let s = rmb_core::render::shifted_scene(scene, r);
        prog = Program::for_scene(&s);
        prog.origin = r.to_array();
        // A placed main fractal iterates from the camera in its own coordinates; the shader then
        // only turns and scales the local position (uniforms: no offset).
        prog.deep = Some(prog.main_transform.map_or(r, |t| t.local(rmb_core::V3::ZERO)).to_array());
        // Plants on the main fractal are not drawn in deep zooms (f32 roots).
        prog.covers.retain(|c| c.host != 0);
        // Nor flocks (world positions in f32), nor window lights.
        prog.flocks = None;
        prog.windows = false;
        shifted = Some(s);
    } else if relative && prog.planet.is_some() {
        // Around a planet: relative to the camera too, so f32 stays exact near it
        // (planet::NearFrame); everything else keeps f32 as before.
        let r = scene.camera.position;
        let s = rmb_core::render::shifted_scene(scene, r);
        // The flocks keep their simulation (cached by the scene's positions) and move with
        // the shift when they are uploaded.
        let (flocks, mesh_plants) = (prog.flocks.take(), prog.mesh_plants);
        let mut bare = s.clone();
        bare.flocks.clear();
        prog = Program::for_scene(&bare);
        prog.flocks = flocks;
        prog.mesh_plants |= mesh_plants;
        prog.origin = r.to_array();
        shifted = Some(s);
    }
    let s = shifted.as_ref().unwrap_or(scene);
    // Path tracing needs the bounce loop too.
    prog.reflections = s.material.reflection > 0.0 || s.lighting.render_mode == rmb_core::scene::RenderMode::PathTraced || prog.has_water();
    (shifted, prog)
}

/// The uniforms of a final render of `scene` as 4-byte words (`prog` = `Program::for_scene`).
fn render_uniform_words(scene: &Scene, prog: Program, width: u32, height: u32) -> Vec<u32> {
    use rmb_core::scene::Precision;
    let deep = match scene.march.precision {
        Precision::Single => false,
        Precision::Double => true,
        Precision::Auto => rmb_core::render::zoom_ratio(scene, &prog, height) < rmb_core::render::DEEP_ZOOM_RATIO,
    };
    let (shifted, prog) = render_program(scene, prog, deep, true);
    let shade = rmb_core::render::shading_scene(shifted.as_ref().unwrap_or(scene));
    let un = uniforms(&shade, &prog, width, height, false, None);
    bytemuck::cast_slice(bytemuck::bytes_of(&un)).to_vec()
}

fn storage_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16).next_multiple_of(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

struct Target {
    width: u32,
    height: u32,
    accum: wgpu::Buffer,
    /// Helper images (albedo, normal, emission; three vec4 per pixel).
    aux: wgpu::Buffer,
    output: wgpu::Texture,
    view: wgpu::TextureView,
}

type Compiled = Result<wgpu::ComputePipeline, String>;

/// What the accumulation was rendered with; any change restarts it.
#[derive(Clone, PartialEq)]
struct Key {
    scene: Scene,
    width: u32,
    height: u32,
    fast: bool,
    tile: Option<[u32; 4]>,
}

pub struct GpuRenderer {
    ctx: GpuContext,
    display_pipeline: wgpu::ComputePipeline,
    /// Bloom passes (bloom.wgsl): bright, down, blur_h, blur_v, streak.
    bloom_pipelines: [wgpu::ComputePipeline; 5],
    /// Bloom pyramid, its blur scratch and one uniform buffer per pass.
    bloom_levels: wgpu::Buffer,
    bloom_tmp: wgpu::Buffer,
    bloom_passes: Vec<wgpu::Buffer>,
    /// Explicit layout of the march bindings: a shader that does not read a binding (formulas
    /// without parameters never touch `prm`) must still accept the full bind group.
    march_layout: wgpu::BindGroupLayout,
    march_pipeline_layout: wgpu::PipelineLayout,
    /// Current march pipeline and its signature.
    pipeline: Option<(String, wgpu::ComputePipeline)>,
    /// Recently used pipelines (switching formulas back and forth).
    cache: Vec<(String, wgpu::ComputePipeline)>,
    pending: Option<(String, mpsc::Receiver<Compiled>)>,
    uniform_buf: wgpu::Buffer,
    post_buf: wgpu::Buffer,
    prm: wgpu::Buffer,
    lut: wgpu::Buffer,
    /// Mandelbulb3D maps of the scene (march.wgsl `maps`) and their numbers.
    maps: wgpu::Buffer,
    /// Composed objects (march.wgsl binding 6).
    objs: wgpu::Buffer,
    /// Baked 3D models (binding 7) and which volumes they hold.
    vols: wgpu::Buffer,
    vols_key: Vec<usize>,
    mesh_generation: u64,
    /// Lens flare layer added before the post processing (RGB + pad per pixel) and its size.
    flare: wgpu::Buffer,
    flare_size: (u32, u32),
    map_numbers: Vec<i32>,
    /// Background image file in the maps buffer.
    map_background: String,
    maps_generation: u64,
    target: Option<Target>,
    key: Option<Key>,
    uniforms: Option<Uniforms>,
    post: Option<PostUniforms>,
    /// Completed passes (samples per pixel).
    samples: u32,
    /// Next row of the running pass.
    row: u32,
    band_rows: u32,
    /// Time per submission the band height adapts to.
    band_target: Duration,
    dirty_display: bool,
    generation: u64,
    last_error: Option<String>,
    /// The scene has more formula parameters than the parameter buffer holds.
    prm_error: Option<String>,
    /// Which formula parameters go into the shader as constants (see `set_baking`).
    bake: Option<Vec<bool>>,
    /// Which words of the uniforms go into the shader as constants (see `set_uniform_baking`).
    bake_uniforms: Option<Vec<bool>>,
    /// The scene renders in double precision (deep zoom).
    deep: bool,
    /// Validation errors outside error scopes (instead of the default panic).
    device_error: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    compiling: bool,
    signature: String,
    /// Resting view (see `set_rest_baking`): after how long a shader with everything baked is
    /// compiled in the background.
    rest_delay: Option<Duration>,
    /// When the scene last changed.
    key_time: Instant,
    /// The program of the current scene (for the resting view's shader).
    prog: Option<Program>,
    /// Mesh export only: no march shader is compiled (see `GridField`).
    grid_only: bool,
    /// Renders one tile of a larger image (left, top, full width, full height; see
    /// `render_tiled_hdr`).
    tile: Option<[u32; 4]>,
    /// The resting view's shader: its signature, the one wanted for the current scene (`None`:
    /// not requested yet), and the compile in flight.
    rest: Option<(String, wgpu::ComputePipeline)>,
    rest_wanted: Option<String>,
    rest_pending: Option<(String, mpsc::Receiver<Compiled>)>,
}

const CACHE_SIZE: usize = 8;
/// Time per band submission we aim for.
/// Size of the formula parameter buffer (march.wgsl `prm`): high parts, then the low parts
/// from value `PRM_LO` on.
const PRM_BYTES: usize = 32768;
const PRM_LO: usize = 4096;
const BAND_TARGET: Duration = Duration::from_millis(12);
/// Submission time of renders without a window.
const OFFLINE_BAND_TARGET: Duration = Duration::from_millis(50);

impl GpuRenderer {
    pub fn new(ctx: GpuContext) -> Self {
        let device = &ctx.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("display"), source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("display.wgsl"))) });
        let display_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("display"),
            layout: None,
            module: &module,
            entry_point: Some("display_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bloom_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bloom"), source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("bloom.wgsl"))) });
        let bloom_pipelines = ["bloom_bright", "bloom_down", "bloom_blur_h", "bloom_blur_v", "bloom_streak"].map(|entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &bloom_module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let uniform = |label: &str, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let entry = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
        let storage = |read_only: bool| wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None };
        let march_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("march"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(2, storage(true)),
                entry(3, storage(false)),
                entry(4, storage(false)),
                entry(5, storage(true)),
                entry(6, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                entry(7, storage(true)),
            ],
        });
        let device_error = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let sink = device_error.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |e: wgpu::Error| {
            eprintln!("wgpu error: {e}");
            if let Ok(mut g) = sink.lock() {
                *g = Some(format!("GPU error: {}", e.to_string().lines().next().unwrap_or("")));
            }
        }));
        GpuRenderer {
            uniform_buf: uniform("march-uniforms", std::mem::size_of::<Uniforms>()),
            post_buf: uniform("post-uniforms", std::mem::size_of::<PostUniforms>()),
            prm: uniform("prm", PRM_BYTES),
            lut: storage_buffer(device, "lut", ((rmb_core::gradient::LUT_SIZE * 4 + 128) * 16) as u64),
            maps: storage_buffer(device, "maps", 16),
            objs: uniform("objs", std::mem::size_of::<ObjGpu>() * rmb_core::compose::MAX_OBJECTS),
            vols: storage_buffer(device, "vols", 80),
            vols_key: Vec::new(),
            mesh_generation: rmb_core::mesh::generation() + rmb_core::plant_cover::generation() + rmb_core::plants::root_generation() + rmb_core::flock::generation(),
            flare: storage_buffer(device, "flare", 16),
            flare_size: (0, 0),
            map_numbers: Vec::new(),
            map_background: String::new(),
            maps_generation: rmb_core::maps::generation(),
            display_pipeline,
            bloom_pipelines,
            bloom_levels: storage_buffer(device, "bloom-levels", 16),
            bloom_tmp: storage_buffer(device, "bloom-tmp", 16),
            bloom_passes: Vec::new(),
            march_pipeline_layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("march"), bind_group_layouts: &[Some(&march_layout)], immediate_size: 0 }),
            march_layout,
            pipeline: None,
            cache: Vec::new(),
            pending: None,
            target: None,
            key: None,
            uniforms: None,
            post: None,
            samples: 0,
            row: 0,
            band_rows: 16,
            band_target: BAND_TARGET,
            dirty_display: false,
            generation: 0,
            last_error: None,
            prm_error: None,
            bake: None,
            bake_uniforms: None,
            deep: false,
            device_error,
            compiling: false,
            signature: String::new(),
            rest_delay: None,
            key_time: Instant::now(),
            prog: None,
            grid_only: false,
            tile: None,
            rest: None,
            rest_wanted: None,
            rest_pending: None,
            ctx,
        }
    }

    /// Starts again at sample `first` with empty sums: the next passes are samples `first`,
    /// `first + 1` … of a whole render (same random numbers; network renders split the
    /// samples). `read_hdr` averages them by themselves. Call after `set_scene`.
    pub fn start_at_sample(&mut self, first: u32) {
        if let Some(t) = &self.target {
            let mut enc = self.ctx.device.create_command_encoder(&Default::default());
            enc.clear_buffer(&t.accum, 0, None);
            enc.clear_buffer(&t.aux, 0, None);
            self.ctx.queue.submit(Some(enc.finish()));
        }
        self.samples = first;
        self.row = 0;
    }

    /// Renders only a part of a larger image from the next `set_scene` on: the part's left and
    /// top pixel and the full image's size (`None`: the whole image).
    pub fn set_tile(&mut self, tile: Option<[u32; 4]>) {
        self.tile = tile;
    }

    /// Sets the time per submission (default 12 ms, which keeps a window responsive). Renders
    /// without a window use longer submissions: fewer round trips to the GPU.
    pub fn set_band_target(&mut self, target: Duration) {
        self.band_target = target;
    }

    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    pub fn last_error(&self) -> Option<String> {
        self.prm_error.clone().or_else(|| self.last_error.clone()).or_else(|| self.device_error.lock().ok().and_then(|g| g.clone()))
    }

    /// A shader for the current formulas is being compiled.
    pub fn compiling(&self) -> bool {
        self.compiling
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Progress of the running pass (0..1).
    pub fn pass_progress(&self) -> f32 {
        self.target.as_ref().map(|t| self.row as f32 / t.height.max(1) as f32).unwrap_or(0.0)
    }

    pub fn output_view(&self) -> Option<&wgpu::TextureView> {
        self.target.as_ref().map(|t| &t.view)
    }

    pub fn output_size(&self) -> Option<(u32, u32)> {
        self.target.as_ref().map(|t| (t.width, t.height))
    }

    /// Changes whenever the output texture was replaced or redrawn.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Sets what to render. Restarts the accumulation when anything but the post processing
    /// changed. `fast` renders a quicker preview (no shadows, fast AO) for navigation.
    pub fn set_scene(&mut self, scene: &Scene, width: u32, height: u32, fast: bool) {
        let (width, height) = (width.max(1), height.max(1));
        let driven = rmb_core::animation::still_scene(scene);
        let scene = driven.as_ref().unwrap_or(scene);
        let mut render_scene = scene.clone();
        // Only the color space of the post settings changes the shading.
        render_scene.post = Post { display_space: scene.post.display_space, ..Default::default() };
        render_scene.notes.clear();
        render_scene.animation = None;
        let key = Key { scene: render_scene, width, height, fast, tile: self.tile };
        // Other map folders: reload the maps and render again.
        if self.maps_generation != rmb_core::maps::generation() {
            self.maps_generation = rmb_core::maps::generation();
            self.map_numbers.clear();
            self.map_background = "\u{0}".into();
            self.key = None;
        }
        let mut post = post_uniforms(scene, width, height);
        post.size[2] = self.flare_size.0;
        post.size[3] = self.flare_size.1;
        if self.post.is_none_or(|p| bytemuck::bytes_of(&p) != bytemuck::bytes_of(&post)) {
            self.ctx.queue.write_buffer(&self.post_buf, 0, bytemuck::bytes_of(&post));
            self.post = Some(post);
            self.dirty_display = true;
        }
        // A model finished baking: build the program again (it picks the model up).
        let generation = rmb_core::mesh::generation() + rmb_core::plant_cover::generation() + rmb_core::plants::root_generation() + rmb_core::flock::generation();
        if self.mesh_generation != generation {
            self.mesh_generation = generation;
            self.key = None;
        }
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let prog = Program::for_scene(scene);
        let deep = self.deep_mode(scene, &prog, self.tile.map_or(height, |t| t[3]));
        // Mesh exports sample the world's grid (no shift).
        let (shifted, prog) = render_program(scene, prog, deep, !self.grid_only);
        let scene = shifted.as_ref().unwrap_or(scene);
        self.ensure_target(width, height);
        // Parameters
        // High parts, then from PRM_LO on the low parts (double-float deep zoom).
        let consts: Vec<f32> = prog.constants.iter().map(|v| split_dd(*v).0).collect();
        let lows: Vec<f32> = prog.constants.iter().map(|v| split_dd(*v).1).collect();
        self.prm_error = (consts.len() > PRM_LO).then(|| format!("too many formula parameters ({} of at most {PRM_LO})", consts.len()));
        if self.prm_error.is_none() && !consts.is_empty() {
            self.ctx.queue.write_buffer(&self.prm, 0, bytemuck::cast_slice(&consts));
            self.ctx.queue.write_buffer(&self.prm, (PRM_LO * 4) as u64, bytemuck::cast_slice(&lows));
        }
        self.upload_maps(&prog, scene);
        self.upload_volumes(&prog);
        let shade = rmb_core::render::shading_scene(scene);
        let g = &shade.material.gradient;
        // Highlight entries carry the transparency in w.
        // Surface entries carry the emission strength in w.
        let mut lut: Vec<[f32; 4]> = rmb_core::gradient::lut(g).iter().zip(rmb_core::gradient::lut_emission(g)).map(|(c, e)| [c[0], c[1], c[2], e]).collect();
        lut.extend(rmb_core::gradient::lut_specular(g).iter().zip(rmb_core::gradient::lut_transparency(g)).map(|(c, t)| [c[0], c[1], c[2], t]));
        let rough = rmb_core::render::rough_tables();
        lut.extend((0..128).map(|i| [0, 1, 2, 3].map(|k| rough[k][i] as f32)));
        // Interior colors (when there are none the shader does not read them).
        let interior = &shade.material.interior;
        let (ib, is) = if interior.is_empty() { (vec![[0.0; 3]; 256], vec![[0.0; 3]; 256]) } else { (rmb_core::gradient::lut(interior), rmb_core::gradient::lut_specular(interior)) };
        lut.extend(ib.iter().chain(&is).map(|c| [c[0], c[1], c[2], 1.0]));
        let objs = objects_gpu(&shade, &prog, &mut lut);
        layers_gpu(&shade, &mut lut);
        bands_gpu(&shade, &mut lut);
        env_lut(&shade, &mut lut);
        bolts_gpu(&shade, &mut lut);
        let device = self.ctx.device.clone();
        let device = &device;
        let n = objs.len().min(rmb_core::compose::MAX_OBJECTS);
        self.ctx.queue.write_buffer(&self.objs, 0, bytemuck::cast_slice(&objs[..n]));
        let lut_bytes = (lut.len() * 16) as u64;
        if self.lut.size() < lut_bytes {
            self.lut = storage_buffer(device, "lut", lut_bytes.next_power_of_two());
        }
        self.ctx.queue.write_buffer(&self.lut, 0, bytemuck::cast_slice(&lut));
        self.uniforms = Some(uniforms(&shade, &prog, width, height, fast, self.tile));
        if !self.grid_only {
            self.request_pipeline(&prog);
        }
        self.prog = Some(prog);
        self.key = Some(key);
        self.key_time = Instant::now();
        self.rest_wanted = None;
        self.samples = 0;
        self.row = 0;
    }

    /// Like [`set_scene`](Self::set_scene) for the next passes, but keeps the samples so far
    /// (motion blur: the scene moves within one frame). The formulas must stay the same.
    pub fn set_scene_keep(&mut self, scene: &Scene, width: u32, height: u32) {
        let (samples, row) = (self.samples, self.row);
        self.set_scene(scene, width, height, false);
        // Same shader (nothing compiling): keep accumulating.
        if self.pending.is_none() {
            self.samples = samples;
            self.row = row;
        }
    }

    /// Uploads the baked models (only when they change).
    fn upload_volumes(&mut self, prog: &Program) {
        use rmb_core::fractal::ObjectShape;
        let key: Vec<usize> = prog
            .objects
            .iter()
            .flat_map(|o| match &o.shape {
                ObjectShape::Model(Some(m)) => [std::sync::Arc::as_ptr(&m.vol) as usize, std::sync::Arc::as_ptr(&m.look) as usize],
                // Plants: their settings (the program is rebuilt with every change).
                _ => [o.plants.as_ref().map_or(0, |p| plants_key(p)), 0],
            })
            .chain(prog.covers.iter().map(|c| std::sync::Arc::as_ptr(&c.field) as usize ^ c.host))
            .chain(prog.flocks.iter().map(|f| f.key as usize))
            // Boids move with the GPU's origin.
            .chain(prog.flocks.iter().flat_map(|_| prog.origin.map(|v| v.to_bits() as usize)))
            .collect();
        if key == self.vols_key && self.vols.size() >= (4 * MODEL_HEADER * prog.objects.len().max(1)) as u64 {
            return;
        }
        let data = volumes_gpu(prog);
        let bytes = (data.len() * 4) as u64;
        if self.vols.size() < bytes {
            self.vols = storage_buffer(&self.ctx.device, "vols", bytes.next_power_of_two());
        }
        self.ctx.queue.write_buffer(&self.vols, 0, bytemuck::cast_slice(&data));
        self.vols_key = key;
    }

    /// Uploads the maps the formulas read (only when the set of map numbers changes).
    fn upload_maps(&mut self, prog: &Program, scene: &Scene) {
        let numbers = prog.map_numbers();
        let b = &scene.background;
        let layers = layer_images(scene);
        let light_maps: Vec<String> = scene.lighting.light_maps.iter().filter(|m| m.enabled && m.intensity > 0.0).take(rmb_core::scene::MAX_LIGHT_MAPS).map(|m| format!("{}:{}", m.image.trim(), m.spread)).collect();
        // The planet's fractal relief (planet_relief; only with a planet in the program).
        let relief_id = if prog.planet.is_some() { rmb_core::planet::scene_planet(scene).map_or(0, |(_, p)| p.params()[15].round().max(0.0) as u32) } else { 0 };
        let relief = rmb_core::planet_relief::get(relief_id);
        let background = format!("{}|{}|{}|{}|{}|{}|{}|{}|{}|{}", b.image.trim(), b.image_smooth, b.image_spherical, b.image_fit_border, scene.material.color_map.image.trim(), layers.join("|"), prog.clouds, light_maps.join("|"), rmb_core::maps::generation(), relief.as_ref().map_or(0, |r| std::sync::Arc::as_ptr(&r.map) as usize));
        // New buffers are zeroed: no maps (count 0) until the first upload.
        let none = b.image.trim().is_empty() && scene.material.color_map.image.trim().is_empty() && layers.is_empty() && !prog.clouds && light_maps.is_empty() && relief.is_none();
        if numbers == self.map_numbers && background == self.map_background && !(numbers.is_empty() && none && self.maps.size() > 16) {
            return;
        }
        // The background image goes in under the number 0xffffffff, its ambient copy under
        // 0xfffffffd (march.wgsl).
        let mut maps: Vec<(u32, std::sync::Arc<rmb_core::maps::Map>)> = numbers.iter().filter_map(|n| rmb_core::maps::get(*n).map(|m| (*n as u32, m))).collect();
        if let Some((m, small, _)) = rmb_core::render::background_maps(scene) {
            maps.push((u32::MAX, m));
            maps.push((u32::MAX - 2, small));
        }
        if let Some(m) = rmb_core::maps::get_any(&scene.material.color_map.image) {
            maps.push((u32::MAX - 1, m));
        }
        for (i, name) in layers.iter().enumerate() {
            if let Some(m) = rmb_core::maps::get_any(name) {
                maps.push((u32::MAX - 16 - i as u32, m));
            }
        }
        // Light maps: the shading image and the image for bounces (stored once when they
        // are the same image).
        for (k, m) in rmb_core::render::LightMapFrame::for_scene(scene).into_iter().enumerate() {
            maps.push((LIGHT_MAP_KEY - k as u32, m.shade.clone()));
            maps.push((LIGHT_MAP_KEY - 4 - k as u32, m.sharp));
        }
        // The clouds' noise volume (64 × 4096 texels, already packed) under its own key.
        let cloud = prog.clouds.then(rmb_core::clouds::volume);
        let count = maps.len() + cloud.is_some() as usize + relief.is_some() as usize;
        let mut data: Vec<u32> = vec![count as u32];
        let mut offset = 1 + 4 * count as u32;
        // Pixels of each distinct image once: (index of the first map with the image, offset).
        let mut stored: Vec<(usize, u32)> = Vec::new();
        for (i, (n, m)) in maps.iter().enumerate() {
            match stored.iter().find(|(j, _)| std::sync::Arc::ptr_eq(&maps[*j].1, m)) {
                Some((_, at)) => data.extend_from_slice(&[*n, m.width, m.height, *at]),
                None => {
                    data.extend_from_slice(&[*n, m.width, m.height, offset]);
                    stored.push((i, offset));
                    offset += m.width * m.height;
                }
            }
        }
        if let Some(v) = cloud {
            let n = rmb_core::clouds::NOISE_N as u32;
            data.extend_from_slice(&[rmb_core::clouds::NOISE_KEY, n, n * n, offset]);
            offset += v.len() as u32;
        }
        if relief.is_some() {
            let side = rmb_core::planet_relief::SIDE as u32;
            data.extend_from_slice(&[rmb_core::planet_relief::RELIEF_KEY, side, 6 * side, offset]);
        }
        // Blue | green << 8 | red << 16 | alpha << 24 (255 without an alpha channel).
        for (_, m) in stored.iter().map(|(i, _)| &maps[*i]) {
            match &m.alpha {
                Some(a) => data.extend(m.pixels.iter().zip(a).map(|(p, a)| p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | (*a as u32) << 24)),
                None => data.extend(m.pixels.iter().map(|p| p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16 | 255 << 24)),
            }
        }
        if let Some(v) = cloud {
            data.extend_from_slice(v);
        }
        if let Some(r) = &relief {
            data.extend(r.map.texels.iter().map(|t| t.to_bits()));
        }
        let bytes = (data.len() * 4) as u64;
        if self.maps.size() < bytes {
            self.maps = storage_buffer(&self.ctx.device, "maps", bytes.next_power_of_two());
        }
        self.ctx.queue.write_buffer(&self.maps, 0, bytemuck::cast_slice(&data));
        self.map_numbers = numbers;
        self.map_background = background;
    }

    fn ensure_target(&mut self, width: u32, height: u32) {
        if self.target.as_ref().is_some_and(|t| t.width == width && t.height == height) {
            return;
        }
        let device = &self.ctx.device;
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("output"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = output.create_view(&Default::default());
        let accum = storage_buffer(device, "accum", width as u64 * height as u64 * 16);
        let aux = storage_buffer(device, "aux", width as u64 * height as u64 * 48);
        self.target = Some(Target { width, height, accum, aux, output, view });
        self.generation += 1;
        self.samples = 0;
        self.row = 0;
    }

    /// Whether to render `scene` in double precision (`Precision::Auto`: by the zoom, switching
    /// back to single precision only at twice the threshold, so flying around it does not
    /// recompile the shader again and again).
    fn deep_mode(&mut self, scene: &Scene, prog: &Program, height: u32) -> bool {
        use rmb_core::scene::Precision;
        self.deep = match scene.march.precision {
            Precision::Single => false,
            Precision::Double => true,
            Precision::Auto => {
                let limit = rmb_core::render::DEEP_ZOOM_RATIO * if self.deep { 2.0 } else { 1.0 };
                rmb_core::render::zoom_ratio(scene, prog, height) < limit
            }
        };
        self.deep
    }

    /// Whether the current scene renders in double precision (deep zoom).
    pub fn double_precision(&self) -> bool {
        self.deep
    }

    /// Formula parameters to write into the shader as constants (see
    /// [`crate::codegen::march_shader_baked`]): `None` none (the default; changing parameters never
    /// recompiles), else per constant of the program whether to bake it (`true` beyond the
    /// slice). Renders without a window compile their own shader anyway and bake all parameters;
    /// animations bake the ones that stay the same in all frames.
    pub fn set_baking(&mut self, mask: Option<Vec<bool>>) {
        self.bake = mask;
    }

    /// Uniform settings to write into the shader as constants (see
    /// [`crate::codegen::bake_uniforms`]): `None` none (the default), else per 4-byte word of the
    /// uniforms whether to bake it (`true` beyond the slice). Switched-off features then drop out
    /// of the shader. The sample index and band rows always stay run-time values.
    pub fn set_uniform_baking(&mut self, mask: Option<Vec<bool>>) {
        self.bake_uniforms = mask;
    }

    /// The uniform words to bake (`None`: none).
    fn baked_uniforms(&self) -> Option<(Vec<u32>, Vec<bool>)> {
        let mask = self.bake_uniforms.as_ref()?;
        let un = self.uniforms.as_ref()?;
        let words: Vec<u32> = bytemuck::cast_slice(bytemuck::bytes_of(un)).to_vec();
        let never = crate::codegen::uniform_words_never_baked();
        let mask: Vec<bool> = (0..words.len()).map(|i| mask.get(i).copied().unwrap_or(true) && !never.contains(&i)).collect();
        Some((words, mask))
    }

    /// The parameter values to bake for `prog` (see [`GpuRenderer::set_baking`]).
    fn baked(&self, prog: &Program) -> Vec<Option<f64>> {
        let Some(mask) = &self.bake else { return Vec::new() };
        prog.constants.iter().enumerate().map(|(i, v)| mask.get(i).copied().unwrap_or(true).then_some(*v)).collect()
    }

    /// The signature and (on demand) the source of the shader for `prog` with the parameters
    /// `baked` and the uniform words `baked_u` as constants.
    fn shader_signature(prog: &Program, baked: &[Option<f64>], baked_u: Option<&(Vec<u32>, Vec<bool>)>) -> String {
        let mut sig = prog.signature();
        if baked.iter().any(Option::is_some) {
            // Baked values are part of the shader.
            sig.push_str("|baked:");
            for v in baked {
                let _ = write!(sig, "{},", v.map_or(String::new(), |x| format!("{:016x}", x.to_bits())));
            }
        }
        if let Some((words, mask)) = baked_u {
            sig.push_str("|uniforms:");
            for (w, m) in words.iter().zip(mask) {
                if *m {
                    let _ = write!(sig, "{w:x},");
                } else {
                    sig.push(',');
                }
            }
        }
        sig
    }

    fn shader_source(prog: &Program, baked: &[Option<f64>], baked_u: Option<&(Vec<u32>, Vec<bool>)>) -> String {
        let src = crate::codegen::march_shader_baked(prog, baked);
        match baked_u {
            Some((words, mask)) => crate::codegen::bake_uniforms(&src, words, mask),
            None => src,
        }
    }

    /// Compiles `src` on a background thread.
    fn spawn_compile(&self, src: String) -> mpsc::Receiver<Compiled> {
        let device = self.ctx.device.clone();
        let layout = self.march_pipeline_layout.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(compile(&device, &layout, &src));
        });
        rx
    }

    fn request_pipeline(&mut self, prog: &Program) {
        let baked = self.baked(prog);
        let baked_u = self.baked_uniforms();
        let sig = Self::shader_signature(prog, &baked, baked_u.as_ref());
        if self.signature == sig {
            return;
        }
        self.signature = sig.clone();
        if let Some(i) = self.cache.iter().position(|(s, _)| *s == sig) {
            let p = self.cache.remove(i);
            if let Some(old) = self.pipeline.replace(p) {
                self.cache.push(old);
            }
            self.pending = None;
            self.compiling = false;
            self.last_error = None;
            return;
        }
        let rx = self.spawn_compile(Self::shader_source(prog, &baked, baked_u.as_ref()));
        self.pending = Some((sig, rx));
        self.compiling = true;
    }

    /// Lets a window's preview compile a shader with all parameters and settings baked in once
    /// the scene stayed the same for `delay` (`None`: never, the default). It takes over the
    /// accumulation without restarting it (same image, faster passes); any change goes back to
    /// the shader that reads the buffers.
    pub fn set_rest_baking(&mut self, delay: Option<Duration>) {
        self.rest_delay = delay;
        if delay.is_none() {
            self.rest_wanted = None;
        }
    }

    /// The resting view's shader is in use.
    pub fn rest_baked(&self) -> bool {
        self.rest_pipeline().is_some()
    }

    fn rest_pipeline(&self) -> Option<&wgpu::ComputePipeline> {
        let want = self.rest_wanted.as_ref()?;
        self.rest.as_ref().filter(|(s, _)| s == want).map(|(_, p)| p)
    }

    /// Starts the resting view's shader when due, and picks up a finished one.
    fn update_rest(&mut self, max_samples: u32) {
        if let Some((sig, rx)) = &self.rest_pending {
            match rx.try_recv() {
                Ok(Ok(p)) => {
                    self.rest = Some((sig.clone(), p));
                    self.rest_pending = None;
                }
                // A failed bake keeps the buffer shader (it renders the same image).
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => self.rest_pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(delay) = self.rest_delay else { return };
        let fast = self.key.as_ref().is_some_and(|k| k.fast);
        // One compile at a time; only for a view that rests and still has passes to go.
        if self.rest_wanted.is_some() || self.rest_pending.is_some() || fast || self.prm_error.is_some() {
            return;
        }
        if self.key_time.elapsed() < delay || self.samples >= max_samples || self.current_pipeline().is_none() {
            return;
        }
        let Some(prog) = self.prog.as_ref() else { return };
        let baked: Vec<Option<f64>> = prog.constants.iter().map(|v| Some(*v)).collect();
        let Some(un) = self.uniforms.as_ref() else { return };
        let words: Vec<u32> = bytemuck::cast_slice(bytemuck::bytes_of(un)).to_vec();
        let never = crate::codegen::uniform_words_never_baked();
        let mask: Vec<bool> = (0..words.len()).map(|i| !never.contains(&i)).collect();
        let baked_u = Some((words, mask));
        let sig = Self::shader_signature(prog, &baked, baked_u.as_ref());
        self.rest_wanted = Some(sig.clone());
        if self.rest.as_ref().is_some_and(|(s, _)| *s == sig) {
            return;
        }
        let rx = self.spawn_compile(Self::shader_source(prog, &baked, baked_u.as_ref()));
        self.rest_pending = Some((sig, rx));
    }

    fn poll_pipeline(&mut self) {
        let Some((sig, rx)) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok(p)) => {
                let sig = sig.clone();
                if let Some(old) = self.pipeline.replace((sig, p)) {
                    self.cache.push(old);
                    if self.cache.len() > CACHE_SIZE {
                        self.cache.remove(0);
                    }
                }
                self.last_error = None;
                self.pending = None;
                self.compiling = false;
                self.samples = 0;
                self.row = 0;
            }
            Ok(Err(e)) => {
                self.last_error = Some(e);
                self.pending = None;
                self.compiling = false;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.last_error = Some("shader compilation thread failed".into());
                self.pending = None;
                self.compiling = false;
            }
        }
    }

    /// The pipeline for the current scene (None while it compiles or after an error).
    fn current_pipeline(&self) -> Option<&wgpu::ComputePipeline> {
        self.pipeline.as_ref().filter(|(s, _)| *s == self.signature && self.pending.is_none()).map(|(_, p)| p)
    }

    /// Renders bands until `budget` is used up or `max_samples` passes are complete.
    /// Returns true if anything was rendered.
    pub fn work(&mut self, budget: Duration, max_samples: u32) -> bool {
        self.poll_pipeline();
        self.update_rest(max_samples);
        if self.samples >= max_samples {
            return false;
        }
        let (Some(t), Some(mut un)) = (self.target.as_ref(), self.uniforms) else { return false };
        let (accum, aux, width, height) = (t.accum.clone(), t.aux.clone(), t.width, t.height);
        let Some(pipeline) = self.current_pipeline().cloned() else { return false };
        // A resting view renders with everything baked in (the same image, faster).
        let pipeline = self.rest_pipeline().cloned().unwrap_or(pipeline);
        let device = self.ctx.device.clone();
        let bind = self.march_bind(&accum, &aux);
        let start = Instant::now();
        let mut worked = false;
        while self.samples < max_samples {
            let rows = self.band_rows.min(height - self.row);
            un.size[2] = self.samples;
            un.band[0] = self.row;
            un.band[1] = rows;
            self.ctx.queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&un));
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups(width.div_ceil(8), rows.div_ceil(8), 1);
            }
            let t0 = Instant::now();
            self.ctx.queue.submit(Some(enc.finish()));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            let dt = t0.elapsed();
            worked = true;
            // Adapt the band height toward the target time per submission.
            let ratio = self.band_target.as_secs_f64() / dt.as_secs_f64().max(1e-5);
            let wanted = (rows as f64 * ratio.clamp(0.5, 2.0)).round() as u32;
            self.band_rows = wanted.clamp(8, height.max(8)).next_multiple_of(8);
            self.row += rows;
            if self.row >= height {
                self.row = 0;
                self.samples += 1;
            }
            if start.elapsed() >= budget {
                break;
            }
        }
        if worked {
            self.dirty_display = true;
        }
        worked
    }

    /// The march bind group with the accumulation buffers `accum` and `aux`.
    fn march_bind(&self, accum: &wgpu::Buffer, aux: &wgpu::Buffer) -> wgpu::BindGroup {
        self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("march"),
            layout: &self.march_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: self.prm.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.lut.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: accum.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: aux.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: self.maps.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: self.objs.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: self.vols.as_entire_binding() },
            ],
        })
    }

    /// Sets the lens flare layer added to the image before the post processing (`None`: no
    /// flares); it is stretched over the image if its size differs.
    pub fn set_flare(&mut self, layer: Option<(u32, u32, &[[f32; 3]])>) {
        let size = match layer {
            Some((w, h, px)) if px.len() == (w * h) as usize && w > 0 && h > 0 => {
                let data: Vec<[f32; 4]> = px.iter().map(|c| [c[0], c[1], c[2], 0.0]).collect();
                let bytes = (data.len() * 16) as u64;
                if self.flare.size() < bytes {
                    self.flare = storage_buffer(&self.ctx.device, "flare", bytes.next_power_of_two());
                }
                self.ctx.queue.write_buffer(&self.flare, 0, bytemuck::cast_slice(&data));
                (w, h)
            }
            _ => (0, 0),
        };
        self.flare_size = size;
        if let Some(mut p) = self.post {
            p.size[2] = size.0;
            p.size[3] = size.1;
            self.ctx.queue.write_buffer(&self.post_buf, 0, bytemuck::bytes_of(&p));
            self.post = Some(p);
        }
        self.dirty_display = true;
    }

    /// Updates the output texture from the accumulation if needed.
    pub fn display(&mut self) {
        if !self.dirty_display {
            return;
        }
        let Some(t) = self.target.as_ref() else { return };
        if self.samples == 0 && self.row == 0 {
            // Nothing rendered for the current scene yet: keep showing the old image.
            return;
        }
        self.dirty_display = false;
        let (width, height) = (t.width, t.height);
        let mut enc = self.ctx.device.create_command_encoder(&Default::default());
        self.bloom_passes(&mut enc, width, height);
        let Some(t) = self.target.as_ref() else { return };
        let device = &self.ctx.device;
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("display"),
            layout: &self.display_pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.post_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: t.accum.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&t.view) },
                wgpu::BindGroupEntry { binding: 3, resource: self.flare.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: self.bloom_levels.as_entire_binding() },
            ],
        });
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.display_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(t.width.div_ceil(8), t.height.div_ceil(8), 1);
        }
        self.ctx.queue.submit(Some(enc.finish()));
        self.generation += 1;
    }

    /// Records the bloom pyramid passes (bloom.wgsl) when the post processing has bloom.
    fn bloom_passes(&mut self, enc: &mut wgpu::CommandEncoder, width: u32, height: u32) {
        let Some(post) = self.post else { return };
        let (bloom_on, streak_on) = (post.bloom[0] > 0.0, post.streak[3] > 0.5);
        if !bloom_on && !streak_on {
            return;
        }
        let Some(t) = self.target.as_ref() else { return };
        let device = &self.ctx.device;
        let (levels, _) = bloom_levels(width, height);
        let (regions, texels) = streak_regions(width, height);
        let bytes = texels as u64 * 16;
        if self.bloom_levels.size() < bytes {
            self.bloom_levels = storage_buffer(device, "bloom-levels", bytes.next_power_of_two());
            self.bloom_tmp = storage_buffer(device, "bloom-tmp", bytes.next_power_of_two());
        }
        // Passes: bright into level 0, down into each further level, then blur h + v per level.
        let mut passes: Vec<(usize, BloomPass)> = Vec::new();
        let img = [width, height, post.size[2], post.size[3]];
        let prm = [post.a[0].exp2(), post.bloom[2], 0.0, 0.0];
        let prm2 = [0.0; 4];
        if bloom_on {
            for (k, l) in levels.iter().enumerate() {
                let src = if k == 0 { [0; 4] } else { levels[k - 1] };
                passes.push((if k == 0 { 0 } else { 1 }, BloomPass { dst: *l, src, img, prm, prm2 }));
            }
            for l in &levels {
                passes.push((2, BloomPass { dst: *l, src: *l, img, prm, prm2 }));
                passes.push((3, BloomPass { dst: *l, src: *l, img, prm, prm2 }));
            }
        }
        if streak_on {
            // Bright part into the source region, then per direction three passes through the
            // scratch regions into the sum (the first direction writes, the others add).
            let [src, t1, t2, sum] = regions;
            passes.push((0, BloomPass { dst: src, src: [0; 4], img, prm: [prm[0], post.sprm[0], 0.0, 0.0], prm2 }));
            let (step0, a) = rmb_core::render::bloom::streak_params(post.sprm[1] as f64, src[1]);
            for (i, dir) in rmb_core::render::bloom::streak_dirs(post.sprm[2] as f64, post.sprm[3] as u32).into_iter().enumerate() {
                let chain = [(src, t1), (t1, t2), (t2, sum)];
                for (p, (from, to)) in chain.into_iter().enumerate() {
                    let add = p == 2 && i > 0;
                    let step = step0 * 4f32.powi(p as i32);
                    passes.push((4, BloomPass { dst: to, src: from, img, prm: [prm[0], 0.0, if add { 1.0 } else { 0.0 }, 0.0], prm2: [dir[0], dir[1], step, a] }));
                }
            }
        }
        while self.bloom_passes.len() < passes.len() {
            self.bloom_passes.push(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("bloom-pass"),
                size: std::mem::size_of::<BloomPass>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        for (i, (kind, bp)) in passes.iter().enumerate() {
            self.ctx.queue.write_buffer(&self.bloom_passes[i], 0, bytemuck::bytes_of(bp));
            let pipe = &self.bloom_pipelines[*kind];
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: self.bloom_passes[i].as_entire_binding() }];
            if *kind == 0 {
                entries.push(wgpu::BindGroupEntry { binding: 1, resource: t.accum.as_entire_binding() });
                entries.push(wgpu::BindGroupEntry { binding: 2, resource: self.flare.as_entire_binding() });
            }
            entries.push(wgpu::BindGroupEntry { binding: 3, resource: self.bloom_levels.as_entire_binding() });
            if *kind == 2 || *kind == 3 {
                entries.push(wgpu::BindGroupEntry { binding: 4, resource: self.bloom_tmp.as_entire_binding() });
            }
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("bloom"), layout: &pipe.get_bind_group_layout(0), entries: &entries });
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(bp.dst[1].div_ceil(8), bp.dst[2].div_ceil(8), 1);
        }
    }

    /// Blocks until the current shader is compiled (headless rendering). Returns the error, if any.
    pub fn wait_for_pipeline(&mut self) -> Result<(), String> {
        while self.pending.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            self.poll_pipeline();
        }
        match &self.last_error {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    /// Reads the averaged image and the denoiser's helper images back (blocking).
    pub fn read_hdr(&mut self) -> Option<HdrImage> {
        let t = self.target.as_ref()?;
        let n = (t.width * t.height) as usize;
        let accum = read_buffer_f32(&self.ctx, &t.accum, n * 4)?;
        let aux = read_buffer_f32(&self.ctx, &t.aux, n * 12)?;
        let mut img = HdrImage { width: t.width, height: t.height, color: Vec::with_capacity(n * 3), albedo: Vec::with_capacity(n * 3), normal: Vec::with_capacity(n * 3), emission: Vec::with_capacity(n * 3), alpha: Vec::with_capacity(n), depth: Vec::with_capacity(n), denoised: None };
        for i in 0..n {
            let a = &accum[i * 4..i * 4 + 4];
            let k = 1.0 / a[3].max(1.0);
            img.color.extend(a[..3].iter().map(|v| v * k));
            let x = &aux[i * 12..i * 12 + 12];
            img.albedo.extend(x[..3].iter().map(|v| v * k));
            img.normal.extend(x[4..7].iter().map(|v| v * k));
            img.emission.extend(x[8..11].iter().map(|v| v * k));
            // w: summed hit distances and hit count (march.wgsl aux_depth, aux_hit).
            let hits = x[7];
            img.alpha.push(hits * k);
            img.depth.push(if hits > 0.0 { x[3] / hits } else { f32::INFINITY });
        }
        Some(img)
    }

    /// Reads the displayed image back as tightly packed RGBA8 (blocking).
    pub fn read_rgba8(&mut self) -> Option<Vec<u8>> {
        self.dirty_display = true;
        self.display();
        let t = self.target.as_ref()?;
        read_texture_rgba8(&self.ctx, &t.output, t.width, t.height)
    }
}

fn compile(device: &wgpu::Device, layout: &wgpu::PipelineLayout, src: &str) -> Compiled {
    compile_entry(device, layout, src, "march_main")
}

fn compile_entry(device: &wgpu::Device, layout: &wgpu::PipelineLayout, src: &str, entry: &str) -> Compiled {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("march"), source: wgpu::ShaderSource::Wgsl(Cow::Owned(src.to_string())) });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("march"),
        layout: Some(layout),
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    match pollster::block_on(scope.pop()) {
        Some(err) => Err(format!("shader compilation failed: {err}")),
        None => Ok(pipeline),
    }
}

/// Reads the first `count` floats of a storage buffer (blocking).
fn read_buffer_f32(ctx: &GpuContext, buffer: &wgpu::Buffer, count: usize) -> Option<Vec<f32>> {
    let size = (count * 4) as u64;
    let device = &ctx.device;
    let staging = device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    ctx.queue.submit(Some(enc.finish()));
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let out = bytemuck::cast_slice::<u8, f32>(&slice.get_mapped_range().ok()?).to_vec();
    staging.unmap();
    Some(out)
}

/// Reads an RGBA8 texture back as tightly packed RGBA8 (blocking).
pub fn read_texture_rgba8(ctx: &GpuContext, texture: &wgpu::Texture, w: u32, h: u32) -> Option<Vec<u8>> {
    let row = (w * 4).next_multiple_of(256);
    let device = &ctx.device;
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: row as u64 * h as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    ctx.queue.submit(Some(enc.finish()));
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = slice.get_mapped_range().ok()?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        let start = y * row as usize;
        out.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    drop(data);
    staging.unmap();
    Some(out)
}

/// Renders `scene` at `width` × `height` with `samples` passes (blocking, headless use).
/// `progress` gets the completed fraction and returns false to cancel.
pub fn render_blocking(ctx: GpuContext, scene: &Scene, width: u32, height: u32, samples: u32, progress: impl FnMut(f32) -> bool) -> Result<Vec<u8>, String> {
    let mut r = render_to(ctx, scene, width, height, samples, progress)?;
    r.read_rgba8().ok_or_else(|| "reading the image back failed".to_string())
}

/// [`render_blocking`] that returns the averaged image with the denoiser's helper images
/// (finish it with [`HdrImage::finish`]).
/// With the scene's supersampling the image renders at twice the size and comes back denoised
/// and scaled down.
pub fn render_blocking_hdr(ctx: GpuContext, scene: &Scene, width: u32, height: u32, samples: u32, progress: impl FnMut(f32) -> bool) -> Result<HdrImage, String> {
    let s = scene.post.output_scale();
    let mut r = render_to(ctx, scene, width * s, height * s, samples, progress)?;
    let img = r.read_hdr().ok_or_else(|| "reading the image back failed".to_string())?;
    Ok(if s > 1 { img.finish_supersampled(&scene.post) } else { img })
}

/// Renders the frames `frames` of an animation at `width` × `height` with `samples` passes each
/// and hands every finished frame (RGBA, post-processed and denoised as its scene says) to
/// `on_frame`. `frame_scene` gives the scene at a time in frames (fractional within a frame's
/// exposure). `shutter` is the exposure as a fraction of the frame time (motion blur; 0: none):
/// each pass then renders a slice of the exposure, and every sample a random time within it.
/// Uses the GPU when `ctx` is given (one renderer for all frames: shaders compile only when the
/// formulas change), else the CPU.
/// `progress` gets the finished fraction; `cancel` stops after the current pass.
#[allow(clippy::too_many_arguments)]
pub fn render_animation(
    ctx: Option<GpuContext>,
    frames: std::ops::Range<usize>,
    width: u32,
    height: u32,
    samples: u32,
    shutter: f64,
    frame_scene: impl Fn(f64) -> Scene,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(f32),
    hdr: bool,
    mut on_frame: impl FnMut(usize, rmb_core::video::Frame) -> Result<(), String> + Send,
) -> Result<(), String> {
    // `on_frame` (encoding, writing) runs on a second thread while the next frame renders.
    std::thread::scope(|s| {
        let (tx, rx) = mpsc::sync_channel::<(usize, rmb_core::video::Frame)>(1);
        let writer = s.spawn(move || -> Result<(), String> {
            for (f, frame) in rx {
                on_frame(f, frame)?;
            }
            Ok(())
        });
        let rendered = render_frames(ctx, frames, width, height, samples, shutter, frame_scene, cancel, &mut progress, hdr, &tx);
        drop(tx);
        let written = writer.join().unwrap_or_else(|_| Err("writing a frame failed".into()));
        // A writer error ends the rendering too (the channel closes): report it first.
        written.and(rendered)
    })
}

/// What can be baked into one shader for a whole animation: per formula constant whether it is
/// the same in all `scenes` (all false where the formulas themselves change), and per word of
/// the uniforms whether it is the same.
fn invariant_bakes(scenes: impl Iterator<Item = Scene>, width: u32, height: u32) -> (Vec<bool>, Vec<bool>) {
    let mut first: Option<(String, Vec<f64>, Vec<u32>)> = None;
    let (mut mask, mut umask) = (Vec::new(), Vec::new());
    let mut formulas_change = false;
    for scene in scenes {
        let p = Program::for_scene(&scene);
        let words = render_uniform_words(&scene, Program::for_scene(&scene), width, height);
        match &first {
            None => {
                mask = vec![true; p.constants.len()];
                umask = vec![true; words.len()];
                first = Some((p.signature(), p.constants, words));
            }
            Some((sig, c, w)) => {
                if p.signature() != *sig || p.constants.len() != c.len() {
                    formulas_change = true;
                    mask = vec![false; c.len().max(p.constants.len())];
                }
                if !formulas_change {
                    for (m, (a, b)) in mask.iter_mut().zip(c.iter().zip(&p.constants)) {
                        *m &= a == b;
                    }
                }
                for (m, (a, b)) in umask.iter_mut().zip(w.iter().zip(&words)) {
                    *m &= a == b;
                }
            }
        }
    }
    (mask, umask)
}

/// The time (in frames) of pass `k` of `samples` of frame `f`: the start of its slice of the
/// exposure, and the slice's length.
fn pass_time(f: usize, k: u32, samples: u32, shutter: f64) -> (f64, f64) {
    let slice = shutter / samples as f64;
    (f as f64 - 0.5 * shutter + k as f64 * slice, slice)
}

/// The scene of pass `k` of frame `f`: settings at the middle of the pass's slice of the
/// exposure, the camera moving over the slice.
fn pass_scene(frame_scene: &impl Fn(f64) -> Scene, f: usize, k: u32, samples: u32, shutter: f64) -> Scene {
    if shutter <= 0.0 {
        return frame_scene(f as f64);
    }
    let (t0, slice) = pass_time(f, k, samples, shutter);
    let mut s = frame_scene(t0 + 0.5 * slice);
    s.camera = frame_scene(t0).camera;
    s.motion_end = Some(frame_scene(t0 + slice).camera);
    s
}

/// The rendering part of [`render_animation`]: hands each frame to `tx`.
#[allow(clippy::too_many_arguments)]
fn render_frames(
    ctx: Option<GpuContext>,
    frames: std::ops::Range<usize>,
    width: u32,
    height: u32,
    samples: u32,
    shutter: f64,
    frame_scene: impl Fn(f64) -> Scene,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut impl FnMut(f32),
    hdr: bool,
    tx: &mpsc::SyncSender<(usize, rmb_core::video::Frame)>,
) -> Result<(), String> {
    let total = frames.len().max(1) as f32;
    let mut r = FrameRenderer::new(ctx, frames.clone(), width, height, samples, shutter, &frame_scene);
    for (done, f) in frames.enumerate() {
        let frame = r.render_frame(f, &frame_scene, cancel, &mut |p| progress((done as f32 + p) / total), hdr)?;
        if tx.send((f, frame)).is_err() {
            // The writer stopped with an error.
            return Ok(());
        }
        progress((done + 1) as f32 / total);
    }
    Ok(())
}

/// Renders single frames of an animation (GPU, or CPU without a context) with one renderer:
/// the shader compiles once, with the settings baked in that stay the same in all frames of
/// the range given to [`FrameRenderer::new`]. Used by the animation export and the network
/// render clients.
pub struct FrameRenderer {
    gpu: Option<GpuRenderer>,
    width: u32,
    height: u32,
    samples: u32,
    shutter: f64,
    /// Tile size (frames above about 16 megapixels: `io::image::auto_tile`).
    tile: Option<u32>,
}

impl FrameRenderer {
    /// `frames`: the frames that will be rendered (for the baked settings); `frame_scene` gives
    /// the scene at a time in frames.
    pub fn new(ctx: Option<GpuContext>, frames: std::ops::Range<usize>, width: u32, height: u32, samples: u32, shutter: f64, frame_scene: &impl Fn(f64) -> Scene) -> FrameRenderer {
        let samples = samples.max(1);
        let shutter = shutter.clamp(0.0, 1.0);
        let mut gpu = ctx.map(GpuRenderer::new);
        if let Some(r) = gpu.as_mut() {
            r.set_band_target(OFFLINE_BAND_TARGET);
            // With motion blur the settings also change within a frame's exposure: the first,
            // middle and last pass.
            let scenes = frames.flat_map(|f| {
                let passes = if shutter > 0.0 { vec![0, samples / 2, samples - 1] } else { vec![0] };
                passes.into_iter().map(|k| pass_scene(frame_scene, f, k, samples, shutter)).collect::<Vec<_>>()
            });
            let (constants, words) = invariant_bakes(scenes, width, height);
            r.set_baking(Some(constants));
            r.set_uniform_baking(Some(words));
        }
        FrameRenderer { gpu, width, height, samples, shutter, tile: rmb_core::io::image::auto_tile(width, height) }
    }

    /// All samples of frame `f` at `width` × `height`, or of the region `tile` ([left, top,
    /// full width, full height]) of a tiled frame, not denoised. `progress` gets 0..1 and
    /// returns false to cancel.
    fn render_region(&mut self, f: usize, frame_scene: &impl Fn(f64) -> Scene, width: u32, height: u32, tile: Option<[u32; 4]>, progress: &mut dyn FnMut(f32) -> bool) -> Result<HdrImage, String> {
        let (samples, shutter) = (self.samples, self.shutter);
        match self.gpu.as_mut() {
            Some(r) => {
                r.set_tile(tile);
                r.set_scene(&pass_scene(frame_scene, f, 0, samples, shutter), width, height, false);
                r.wait_for_pipeline()?;
                while r.samples() < samples {
                    if shutter > 0.0 && r.samples() > 0 {
                        r.set_scene_keep(&pass_scene(frame_scene, f, r.samples(), samples, shutter), width, height);
                        r.wait_for_pipeline()?;
                    }
                    // With motion blur one pass at a time (each pass is a slice of the exposure).
                    let target = if shutter > 0.0 { r.samples() + 1 } else { samples };
                    while r.samples() < target {
                        r.work(Duration::from_millis(100), target);
                        if let Some(e) = r.last_error() {
                            return Err(e);
                        }
                        if !progress((r.samples() as f32 + r.pass_progress()) / samples as f32) {
                            return Err("cancelled".into());
                        }
                    }
                }
                r.read_hdr().ok_or_else(|| "reading the image back failed".to_string())
            }
            None => {
                let mut r = rmb_core::render::cpu::CpuRenderer::new(pass_scene(frame_scene, f, 0, samples, shutter), width, height);
                if tile.is_some() {
                    r.set_tile(tile);
                }
                for i in 0..samples {
                    if shutter > 0.0 && i > 0 {
                        r.set_scene_keep(pass_scene(frame_scene, f, i, samples, shutter));
                    }
                    r.render_pass();
                    if !progress((i + 1) as f32 / samples as f32) {
                        return Err("cancelled".into());
                    }
                }
                Ok(r.hdr_image())
            }
        }
    }

    /// Renders the frames in tiles of about `tile` pixels per side (None: whole).
    pub fn set_tiles(&mut self, tile: Option<u32>) {
        self.tile = tile;
    }

    /// Renders frame `f` and returns it finished (denoised and post processed as its scene
    /// says) as RGBA8. `progress` gets the frame's completed fraction.
    pub fn render(&mut self, f: usize, frame_scene: &impl Fn(f64) -> Scene, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<Vec<u8>, String> {
        self.render_frame(f, frame_scene, cancel, progress, false).map(|fr| fr.into_rgba())
    }

    /// Renders frame `f`: finished as RGBA8, or (`hdr`) the image before the 8-bit conversion
    /// with the frame's scene (16-bit PNG and EXR sequences).
    pub fn render_frame(&mut self, f: usize, frame_scene: &impl Fn(f64) -> Scene, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(f32), hdr: bool) -> Result<rmb_core::video::Frame, String> {
        use std::sync::atomic::Ordering;
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        // The frame's own scene: models, post processing and flares.
        let scene = frame_scene(f as f64);
        rmb_core::compose::load_models(&scene);
        // Frames above about 16 megapixels render in tiles (as big stills do).
        let image = match self.tile {
            Some(tile) => {
                let mut src = FrameTiles { r: self, frame_scene, f };
                let mut report = |p: f32| {
                    progress(p);
                    !cancel.load(Ordering::Relaxed)
                };
                rmb_core::render::tiled::render(&scene, src.r.width, src.r.height, tile, hdr, &mut src, &mut report)?.0
            }
            None => {
                // Supersampling: twice the size, denoised and scaled down.
                let ss = scene.post.output_scale();
                let image = self.render_region(f, frame_scene, self.width * ss, self.height * ss, None, &mut |p| {
                    progress(p);
                    !cancel.load(Ordering::Relaxed)
                })?;
                if ss > 1 { image.finish_supersampled(&scene.post) } else { image }
            }
        };
        if hdr {
            return Ok(rmb_core::video::Frame::Hdr(Box::new(image), Box::new(scene)));
        }
        let (rgba, _) = image.finish_scene(&scene);
        Ok(rmb_core::video::Frame::Rgba(rgba))
    }
}

/// The tiles of frame `f` of a [`FrameRenderer`] (frames above about 16 megapixels).
struct FrameTiles<'a, F: Fn(f64) -> Scene> {
    r: &'a mut FrameRenderer,
    frame_scene: &'a F,
    f: usize,
}

impl<F: Fn(f64) -> Scene> rmb_core::render::tiled::TileSource for FrameTiles<'_, F> {
    fn render(&mut self, layout: &rmb_core::render::denoise::TileLayout, t: &rmb_core::render::denoise::TileRect, progress: &mut dyn FnMut(f32) -> bool) -> Result<HdrImage, String> {
        self.r.render_region(self.f, self.frame_scene, layout.rw, layout.rh, Some([t.ox, t.oy, layout.width, layout.height]), progress)
    }
}

/// Renders like [`render_blocking_hdr`] and hands intermediate images to `snapshot` (the image
/// and the samples in it) after 1, 2, 4, 8 … samples, at most about once a second after the
/// first. `progress` gets the finished fraction and returns false to cancel.
pub fn render_progressive(ctx: GpuContext, scene: &Scene, width: u32, height: u32, samples: u32, mut progress: impl FnMut(f32) -> bool, mut snapshot: impl FnMut(HdrImage, u32)) -> Result<HdrImage, String> {
    rmb_core::compose::load_models(scene);
    let mut r = GpuRenderer::new(ctx);
    // Its own shader anyway: with the parameters and settings as constants.
    r.set_baking(Some(Vec::new()));
    r.set_uniform_baking(Some(Vec::new()));
    r.set_scene(scene, width, height, false);
    r.wait_for_pipeline()?;
    let samples = samples.max(1);
    let mut next = 1;
    let mut last = std::time::Instant::now();
    while r.samples() < samples {
        r.work(Duration::from_millis(100), samples);
        if let Some(e) = r.last_error() {
            return Err(e);
        }
        let done = r.samples();
        if done >= next && done < samples && (done == 1 || last.elapsed() >= Duration::from_millis(900)) {
            if let Some(img) = r.read_hdr() {
                snapshot(img, done);
            }
            last = std::time::Instant::now();
            while next <= done {
                next *= 2;
            }
        }
        if !progress((done as f32 + r.pass_progress()) / samples as f32) {
            return Err("cancelled".into());
        }
    }
    r.read_hdr().ok_or_else(|| "reading the image back failed".to_string())
}

fn render_to(ctx: GpuContext, scene: &Scene, width: u32, height: u32, samples: u32, mut progress: impl FnMut(f32) -> bool) -> Result<GpuRenderer, String> {
    // Final renders wait for the 3D models to bake.
    rmb_core::compose::load_models(scene);
    let mut r = GpuRenderer::new(ctx);
    r.set_band_target(OFFLINE_BAND_TARGET);
    r.set_baking(Some(Vec::new()));
    r.set_uniform_baking(Some(Vec::new()));
    r.set_scene(scene, width, height, false);
    r.wait_for_pipeline()?;
    let samples = samples.max(1);
    while r.samples() < samples {
        r.work(Duration::from_millis(100), samples);
        if let Some(e) = r.last_error() {
            return Err(e);
        }
        let p = (r.samples() as f32 + r.pass_progress()) / samples as f32;
        if !progress(p) {
            return Err("cancelled".into());
        }
    }
    Ok(r)
}

/// Renders `scene` at `width` × `height` on the GPU in tiles of about `tile` pixels per side
/// (images larger than the GPU memory holds; see `rmb_core::render::tiled::render`).
/// `progress` gets the completed fraction and returns false to cancel.
#[allow(clippy::too_many_arguments)]
pub fn render_tiled_hdr(ctx: GpuContext, scene: &Scene, width: u32, height: u32, samples: u32, tile: u32, passes: bool, mut progress: impl FnMut(f32) -> bool) -> Result<(HdrImage, rmb_core::render::denoise::Outcome), String> {
    rmb_core::compose::load_models(scene);
    rmb_core::render::tiled::render(scene, width, height, tile, passes, &mut GpuTiles::new(ctx, scene, samples), &mut progress)
}

/// Renders `scene` on the GPU in tiles and saves it to `path` (PNG band by band where
/// possible; see `rmb_core::render::tiled::save`).
#[allow(clippy::too_many_arguments)]
pub fn save_tiled(ctx: GpuContext, path: &std::path::Path, scene: &Scene, kind: rmb_core::io::image::ImageKind, width: u32, height: u32, samples: u32, tile: u32, mut progress: impl FnMut(f32) -> bool) -> Result<rmb_core::render::denoise::Outcome, String> {
    rmb_core::compose::load_models(scene);
    rmb_core::render::tiled::save(path, scene, kind, width, height, tile, &mut GpuTiles::new(ctx, scene, samples), &mut progress)
}

/// Tile regions rendered on the GPU (one [`TileRenderer`], made at the first tile).
pub struct GpuTiles {
    ctx: GpuContext,
    scene: Scene,
    samples: u32,
    r: Option<TileRenderer>,
}

impl GpuTiles {
    pub fn new(ctx: GpuContext, scene: &Scene, samples: u32) -> GpuTiles {
        GpuTiles { ctx, scene: scene.clone(), samples, r: None }
    }
}

impl rmb_core::render::tiled::TileSource for GpuTiles {
    fn render(&mut self, layout: &rmb_core::render::denoise::TileLayout, t: &rmb_core::render::denoise::TileRect, progress: &mut dyn FnMut(f32) -> bool) -> Result<HdrImage, String> {
        if self.r.is_none() {
            self.r = Some(TileRenderer::new(self.ctx.clone(), &self.scene, layout)?);
        }
        let r = self.r.as_mut().expect("tile renderer");
        let cancel = AtomicBool::new(false);
        r.render(t, self.samples, &cancel, &mut |p| {
            if !progress(p) {
                cancel.store(true, Ordering::Relaxed);
            }
        })
    }
}

/// Renders the regions of a [`TileLayout`] one at a time with one shader (tiled renders,
/// network tiles).
pub struct TileRenderer {
    r: GpuRenderer,
    scene: Scene,
    width: u32,
    height: u32,
    rw: u32,
    rh: u32,
}

impl TileRenderer {
    pub fn new(ctx: GpuContext, scene: &Scene, layout: &rmb_core::render::denoise::TileLayout) -> Result<TileRenderer, String> {
        let mut r = GpuRenderer::new(ctx);
        r.set_band_target(OFFLINE_BAND_TARGET);
        r.set_baking(Some(Vec::new()));
        r.set_uniform_baking(Some(Vec::new()));
        Ok(TileRenderer { r, scene: scene.clone(), width: layout.width, height: layout.height, rw: layout.rw, rh: layout.rh })
    }

    /// The region of tile `t` with all `samples` (with the denoiser's helper images; not
    /// denoised). `progress` gets 0..1; setting `cancel` stops early.
    pub fn render(&mut self, t: &rmb_core::render::denoise::TileRect, samples: u32, cancel: &AtomicBool, progress: &mut dyn FnMut(f32)) -> Result<HdrImage, String> {
        let samples = samples.max(1);
        self.r.set_tile(Some([t.ox, t.oy, self.width, self.height]));
        self.r.set_scene(&self.scene, self.rw, self.rh, false);
        self.r.wait_for_pipeline()?;
        while self.r.samples() < samples && !cancel.load(Ordering::Relaxed) {
            self.r.work(Duration::from_millis(100), samples);
            if let Some(e) = self.r.last_error() {
                return Err(e);
            }
            progress((self.r.samples() as f32 + self.r.pass_progress()) / samples as f32);
        }
        self.r.read_hdr().ok_or_else(|| "reading a tile back failed".to_string())
    }
}

/// Distance estimates for the mesh export, computed on the GPU (rmb-core `mesh_export::Field`).
pub struct GridField {
    r: GpuRenderer,
    pipeline: wgpu::ComputePipeline,
    grid: rmb_core::mesh_export::Grid,
}

impl GridField {
    /// Prepares the scene's distance estimate on `grid` (compiles its shader; blocking).
    pub fn new(ctx: GpuContext, scene: &Scene, grid: rmb_core::mesh_export::Grid) -> Result<GridField, String> {
        let driven = rmb_core::animation::still_scene(scene);
        let scene = driven.as_ref().unwrap_or(scene);
        let mut r = GpuRenderer::new(ctx);
        r.grid_only = true;
        r.set_band_target(Duration::from_millis(50));
        // World coordinates in single precision (no camera-relative deep zoom shift).
        let mut s = scene.clone();
        s.march.precision = rmb_core::scene::Precision::Single;
        let [nx, ny, _] = grid.n;
        // Four values per accumulation entry: a target of nx × ny / 4 holds a slice.
        let (w, h) = (nx as u32, (ny as u32).div_ceil(4));
        r.set_scene(&s, w, h, false);
        if let Some(e) = r.prm_error.clone() {
            return Err(e);
        }
        let prog = r.prog.as_ref().ok_or("no program")?;
        let src = GpuRenderer::shader_source(prog, &[], None);
        let pipeline = compile_entry(&r.ctx.device, &r.march_pipeline_layout, &src, "grid_main")?;
        Ok(GridField { r, pipeline, grid })
    }
}

impl GridField {
    /// Computes the rectangles `rects` of slice `z` and reads the slice back (values outside the
    /// rectangles are left from earlier slices). Each rectangle is dispatched in bands (first
    /// column in `grid2.y`); the queue waits once the dispatched samples reach a band of the
    /// full width, whose height adapts to the band target as for whole slices.
    fn run(&mut self, g: &rmb_core::mesh_export::Grid, z: usize, rects: &[rmb_core::mesh_export::Rect]) -> Result<Vec<f32>, String> {
        let [nx, ny, _] = g.n;
        if g.n != self.grid.n {
            return Err("grid changed".into());
        }
        let r = &mut self.r;
        let (Some(t), Some(mut un)) = (r.target.as_ref(), r.uniforms) else { return Err("no render target".into()) };
        let (accum, aux) = (t.accum.clone(), t.aux.clone());
        let bind = r.march_bind(&accum, &aux);
        let device = r.ctx.device.clone();
        un.size[0] = nx as u32;
        un.size[1] = ny as u32;
        un.grid = [g.origin.x as f32, g.origin.y as f32, g.origin.z as f32, g.step as f32];
        // Mesh exports: every branch, whatever the camera.
        un.cover[2][3] = 0.0;
        un.cover[2][2] = 0.0;
        // And a planet's full relief.
        un.planet[1][3] = 0.0;
        let height = ny as u32;
        let (mut pending, mut t0) = (0usize, Instant::now());
        for rect in rects {
            let [x0, y0, w, h] = *rect;
            if w == 0 || h == 0 || x0 + w > nx || y0 + h > ny {
                return Err("sample rectangle outside the grid".into());
            }
            un.grid2 = [z as f32, x0 as f32, 0.0, 0.0];
            let end = (y0 + h) as u32;
            let mut row = y0 as u32;
            while row < end {
                // As many samples as a band of the full width.
                let rows = ((r.band_rows as usize * nx).div_ceil(w) as u32).min(end - row);
                un.band[0] = row;
                un.band[1] = rows;
                r.ctx.queue.write_buffer(&r.uniform_buf, 0, bytemuck::bytes_of(&un));
                let mut enc = device.create_command_encoder(&Default::default());
                {
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.dispatch_workgroups((w as u32).div_ceil(8), rows.div_ceil(8), 1);
                }
                r.ctx.queue.submit(Some(enc.finish()));
                pending += rows as usize * w;
                row += rows;
                if pending >= r.band_rows as usize * nx {
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                    let ratio = r.band_target.as_secs_f64() / t0.elapsed().as_secs_f64().max(1e-5);
                    let done_rows = pending as f64 / nx as f64;
                    r.band_rows = ((done_rows * ratio.clamp(0.5, 2.0)).round() as u32).clamp(8, height.max(8)).next_multiple_of(8);
                    (pending, t0) = (0, Instant::now());
                }
            }
        }
        if let Some(e) = r.device_error.lock().ok().and_then(|mut g| g.take()) {
            return Err(e);
        }
        read_buffer_f32(&r.ctx, &accum, nx * ny).ok_or_else(|| "reading the distances back failed".to_string())
    }
}

impl rmb_core::mesh_export::Field for GridField {
    fn slice(&mut self, grid: &rmb_core::mesh_export::Grid, z: usize, out: &mut [f32]) -> Result<(), String> {
        let v = self.run(grid, z, &[[0, 0, grid.n[0], grid.n[1]]])?;
        out.copy_from_slice(&v);
        Ok(())
    }

    fn rects(&mut self, grid: &rmb_core::mesh_export::Grid, z: usize, rects: &[rmb_core::mesh_export::Rect], out: &mut [f32]) -> Result<(), String> {
        let v = self.run(grid, z, rects)?;
        let nx = grid.n[0];
        for &[x0, y0, w, h] in rects {
            for y in y0..y0 + h {
                let o = y * nx + x0;
                out[o..o + w].copy_from_slice(&v[o..o + w]);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod cover_layout_tests {
    use super::*;

    #[test]
    fn cover_colors_are_where_the_shader_reads_them() {
        let mut scene = Scene::default();
        let mut k = rmb_core::plants::PlantSpecies::preset("Kelp").unwrap();
        (k.spacing, k.height) = (0.08, 0.12);
        scene.plant_cover.species = vec![k];
        assert!(rmb_core::compose::load_models(&scene).is_empty());
        let prog = Program::for_scene(&scene);
        let out = volumes_gpu(&prog);
        let dir = out[31] as usize;
        assert_eq!(out[dir], 1);
        let hb = out[dir + 1] as usize;
        assert_eq!(out[hb], 0);
        let blocks = out[hb + 2] as usize;
        let c: Vec<f32> = out[blocks + 12..blocks + 24].iter().map(|w| f32::from_bits(*w)).collect();
        let s = &prog.covers[0].field.species[0];
        let want: Vec<f32> = s.branch_colors.iter().chain(&s.leaf_colors).flatten().copied().collect();
        assert_eq!(c, want);
    }
}

#[cfg(test)]
mod frame_tile_tests {
    use super::*;

    #[test]
    fn tiled_cpu_frames_match_whole_frames_with_motion_blur() {
        let mut scene = Scene::default();
        scene.post.denoise = false;
        let fs = |t: f64| {
            let mut s = scene.clone();
            s.camera.position.x += 0.01 * t;
            s
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let frame = |tile: Option<u32>| -> HdrImage {
            let mut r = FrameRenderer::new(None, 0..2, 150, 90, 2, 0.5, &fs);
            r.set_tiles(tile);
            match r.render_frame(1, &fs, &cancel, &mut |_| {}, true).unwrap() {
                rmb_core::video::Frame::Hdr(img, _) => *img,
                _ => panic!("no HDR frame"),
            }
        };
        let (whole, tiled) = (frame(None), frame(Some(64)));
        assert_eq!(whole.color, tiled.color);
        assert_eq!(whole.depth, tiled.depth);
    }
}
