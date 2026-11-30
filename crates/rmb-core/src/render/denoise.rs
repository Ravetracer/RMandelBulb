// SPDX-License-Identifier: LGPL-2.1-or-later

//! Finished images: the averaged radiance of a render with its helper images (albedo and
//! normals of the first hit), the AI denoiser (Intel Open Image Denoise, see [`super::oidn`])
//! and the post processing into 8-bit RGBA.

use rayon::prelude::*;

use super::oidn::{self, DeviceType};
use super::post_process;
use crate::scene::{DenoiseDevice, DenoiseQuality, Post};

/// Averaged render result before post processing; RGB triples, top row first.
#[derive(Clone, Debug, Default)]
pub struct HdrImage {
    pub width: u32,
    pub height: u32,
    /// Radiance (linear, or display values with `Post::display_space`).
    pub color: Vec<f32>,
    /// Surface color of the first hit (0..1; the background color for misses).
    pub albedo: Vec<f32>,
    /// World normal of the first hit (zero for misses).
    pub normal: Vec<f32>,
    /// Share of the samples that hit a surface (0..1, one value per pixel; empty if unknown).
    pub alpha: Vec<f32>,
    /// Mean distance of the hits from the camera (infinity without hits; empty if unknown).
    pub depth: Vec<f32>,
    /// Set when the image is denoised already (tiles, supersampled renders): finishing it
    /// skips the denoiser and reports this.
    pub denoised: Option<Outcome>,
}

/// Overlap of tiles that are denoised one by one (the denoiser needs the surroundings).
pub const TILE_MARGIN: u32 = 64;

/// One tile of a [`TileLayout`]: its own part `x0..x1` × `y0..y1` and the corner of the
/// rendered region (`rw` × `rh` of the layout, with the margin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub ox: u32,
    pub oy: u32,
}

/// An image split into tiles of `tile` pixels per side. Every rendered region has the same
/// size `rw` × `rh` (one shader); regions at the edges move inward.
#[derive(Clone, Debug)]
pub struct TileLayout {
    pub width: u32,
    pub height: u32,
    pub rw: u32,
    pub rh: u32,
    pub tiles: Vec<TileRect>,
}

impl TileLayout {
    pub fn new(width: u32, height: u32, tile: u32, margin: u32) -> TileLayout {
        let (w, h) = (width.max(1), height.max(1));
        let inner = tile.clamp(64, 16384);
        let (rw, rh) = ((inner + 2 * margin).min(w), (inner + 2 * margin).min(h));
        let mut tiles = Vec::new();
        for ty in 0..h.div_ceil(inner) {
            for tx in 0..w.div_ceil(inner) {
                let (x0, y0) = (tx * inner, ty * inner);
                tiles.push(TileRect {
                    x0,
                    y0,
                    x1: (x0 + inner).min(w),
                    y1: (y0 + inner).min(h),
                    ox: x0.saturating_sub(margin).min(w - rw),
                    oy: y0.saturating_sub(margin).min(h - rh),
                });
            }
        }
        TileLayout {
            width: w,
            height: h,
            rw,
            rh,
            tiles,
        }
    }
}

impl HdrImage {
    /// An empty image to paste tiles into (`passes`: with albedo, normal, coverage and depth).
    pub fn blank(width: u32, height: u32, passes: bool) -> HdrImage {
        let n = (width * height) as usize;
        let mut img = HdrImage {
            width,
            height,
            color: vec![0.0; n * 3],
            ..Default::default()
        };
        if passes {
            img.albedo = vec![0.0; n * 3];
            img.normal = vec![0.0; n * 3];
            img.alpha = vec![0.0; n];
            img.depth = vec![0.0; n];
        }
        img
    }

    /// Copies the own part of tile `t` from its rendered region `part` into this image (the
    /// passes only when this image has them).
    pub fn paste_tile(&mut self, part: &HdrImage, t: &TileRect) {
        let (w, rw) = (self.width, part.width);
        let passes = !self.albedo.is_empty();
        for y in t.y0..t.y1 {
            let (src, dst) = (
                ((y - t.oy) * rw + (t.x0 - t.ox)) as usize,
                (y * w + t.x0) as usize,
            );
            let len = (t.x1 - t.x0) as usize;
            self.color[dst * 3..(dst + len) * 3]
                .copy_from_slice(&part.color[src * 3..(src + len) * 3]);
            if passes {
                self.albedo[dst * 3..(dst + len) * 3]
                    .copy_from_slice(&part.albedo[src * 3..(src + len) * 3]);
                self.normal[dst * 3..(dst + len) * 3]
                    .copy_from_slice(&part.normal[src * 3..(src + len) * 3]);
                self.alpha[dst..dst + len].copy_from_slice(&part.alpha[src..src + len]);
                self.depth[dst..dst + len].copy_from_slice(&part.depth[src..src + len]);
            }
        }
    }
}

/// What happened to the denoiser when finishing an image.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Not asked for (or blend 0).
    Off,
    /// Denoised on this device.
    Denoised(DeviceType),
    /// Asked for but not done.
    Failed(String),
}

impl Outcome {
    pub fn describe(&self) -> String {
        match self {
            Outcome::Off => "not denoised".into(),
            Outcome::Denoised(d) => format!("denoised on the {}", d.label()),
            Outcome::Failed(e) => format!("not denoised: {e}"),
        }
    }
}

impl HdrImage {
    /// Denoises the color in place with the settings of `post` (device, quality), keeps the
    /// original at fine detail (`denoise_detail`), sharpens (`denoise_sharpen`) and mixes
    /// `denoise_blend` (0..1) of the result with the original.
    pub fn denoise(&mut self, post: &Post) -> Result<DeviceType, String> {
        let (w, h) = (self.width as usize, self.height as usize);
        let clean = |v: &[f32], lo: f32, hi: f32| {
            v.iter()
                .map(|x| if x.is_finite() { x.clamp(lo, hi) } else { 0.0 })
                .collect::<Vec<f32>>()
        };
        let mut out = clean(&self.color, 0.0, 65504.0);
        let have_aux = self.albedo.len() == out.len() && self.normal.len() == out.len();
        let albedo = have_aux.then(|| clean(&self.albedo, 0.0, 1.0));
        let normal = have_aux.then(|| clean(&self.normal, -1.0, 1.0));
        let device = match post.denoise_device {
            DenoiseDevice::Auto => DeviceType::Default,
            DenoiseDevice::Cpu => DeviceType::Cpu,
            DenoiseDevice::NvidiaGpu => DeviceType::Cuda,
        };
        let quality = match post.denoise_quality {
            DenoiseQuality::High => oidn::QUALITY_HIGH,
            DenoiseQuality::Balanced => oidn::QUALITY_BALANCED,
            DenoiseQuality::Fast => oidn::QUALITY_FAST,
        };
        let used = oidn::denoise(
            &mut out,
            w,
            h,
            true,
            false,
            device,
            albedo.as_deref(),
            normal.as_deref(),
            quality,
        )?;
        if post.denoise_sharpen > 0.0 {
            sharpen_cas(&mut out, w, h, post.denoise_sharpen.clamp(0.0, 1.0) as f32);
        }
        let keep = match (&albedo, &normal) {
            (Some(a), Some(n)) if post.denoise_detail > 0.0 => Some(detail_weights(
                a,
                n,
                w,
                h,
                post.denoise_detail.clamp(0.0, 1.0) as f32,
            )),
            _ => None,
        };
        let b = post.denoise_blend.clamp(0.0, 1.0) as f32;
        for (i, (c, d)) in self.color.iter_mut().zip(&out).enumerate() {
            let b = keep.as_ref().map_or(b, |k| b * (1.0 - k[i / 3]));
            *c = if c.is_finite() { *c + (d - *c) * b } else { *d };
        }
        Ok(used)
    }

    /// Halves the width and height (2 × 2 pixels averaged; depth over the hits only).
    pub fn downscale2(&self) -> HdrImage {
        let (w, h) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let sw = self.width as usize;
        let src = |x: usize, y: usize| y.min(self.height as usize - 1) * sw + x.min(sw - 1);
        let quad = |x: usize, y: usize| {
            [
                src(2 * x, 2 * y),
                src(2 * x + 1, 2 * y),
                src(2 * x, 2 * y + 1),
                src(2 * x + 1, 2 * y + 1),
            ]
        };
        let avg3 = |v: &[f32]| -> Vec<f32> {
            if v.is_empty() {
                return Vec::new();
            }
            let mut o = Vec::with_capacity((w * h * 3) as usize);
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let q = quad(x, y);
                    for k in 0..3 {
                        o.push(q.iter().map(|i| v[i * 3 + k]).sum::<f32>() * 0.25);
                    }
                }
            }
            o
        };
        let avg1 = |v: &[f32], hits_only: bool| -> Vec<f32> {
            if v.is_empty() {
                return Vec::new();
            }
            let mut o = Vec::with_capacity((w * h) as usize);
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let q = quad(x, y).map(|i| v[i]);
                    o.push(if hits_only {
                        let f: Vec<f32> = q.into_iter().filter(|d| d.is_finite()).collect();
                        if f.is_empty() {
                            f32::INFINITY
                        } else {
                            f.iter().sum::<f32>() / f.len() as f32
                        }
                    } else {
                        q.iter().sum::<f32>() * 0.25
                    });
                }
            }
            o
        };
        HdrImage {
            width: w,
            height: h,
            color: avg3(&self.color),
            albedo: avg3(&self.albedo),
            normal: avg3(&self.normal),
            alpha: avg1(&self.alpha, false),
            depth: avg1(&self.depth, true),
            denoised: self.denoised.clone(),
        }
    }

    /// A supersampled render (twice the output size): denoised there as `post` says, then
    /// scaled down; finishing it skips the denoiser.
    pub fn finish_supersampled(mut self, post: &Post) -> HdrImage {
        let outcome = self.denoise_as(post);
        let mut img = self.downscale2();
        img.denoised = Some(outcome);
        img
    }

    /// Post processing into tightly packed 16-bit RGBA.
    pub fn to_rgba16(&self, post: &Post) -> Vec<u16> {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = vec![0u16; w * h * 4];
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let c = [
                    self.color[i] as f64,
                    self.color[i + 1] as f64,
                    self.color[i + 2] as f64,
                ]
                .map(|v| if v.is_finite() { v } else { 0.0 });
                let c = post_process(
                    c,
                    post,
                    (x as f64 + 0.5) / w as f64,
                    (y as f64 + 0.5) / h as f64,
                );
                let q = |v: f64| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                row[x * 4..x * 4 + 4].copy_from_slice(&[q(c[0]), q(c[1]), q(c[2]), 65535]);
            }
        });
        out
    }

    /// Post processing into tightly packed RGBA8 (same as the GPU display pass).
    pub fn to_rgba8(&self, post: &Post) -> Vec<u8> {
        let (w, h) = (self.width as usize, self.height as usize);
        let mut out = vec![0u8; w * h * 4];
        out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let c = [
                    self.color[i] as f64,
                    self.color[i + 1] as f64,
                    self.color[i + 2] as f64,
                ]
                .map(|v| if v.is_finite() { v } else { 0.0 });
                let c = post_process(
                    c,
                    post,
                    (x as f64 + 0.5) / w as f64,
                    (y as f64 + 0.5) / h as f64,
                );
                let o = &mut row[x * 4..x * 4 + 4];
                o.copy_from_slice(&[
                    (c[0] * 255.0 + 0.5) as u8,
                    (c[1] * 255.0 + 0.5) as u8,
                    (c[2] * 255.0 + 0.5) as u8,
                    255,
                ]);
            }
        });
        out
    }

    /// Denoises if `post` asks for it, then post processes into RGBA8.
    /// Adds the lens flares of `scene`'s lights (after denoising: they are clean already).
    pub fn add_flares(&mut self, scene: &crate::Scene) {
        if let Some(fl) = crate::flare::layer(scene, self.width, self.height) {
            for (c, f) in self.color.as_chunks_mut::<3>().0.iter_mut().zip(&fl) {
                for i in 0..3 {
                    c[i] += f[i];
                }
            }
        }
    }

    /// Like [`HdrImage::finish`] with the scene's post processing and its lens flares.
    pub fn finish_scene(self, scene: &crate::Scene) -> (Vec<u8>, Outcome) {
        let (img, outcome) = self.finish_scene_hdr(scene);
        (img.to_rgba8(&scene.post), outcome)
    }

    /// [`finish_scene`](Self::finish_scene) into 16-bit RGBA (16-bit PNG).
    pub fn finish_scene16(self, scene: &crate::Scene) -> (Vec<u16>, Outcome) {
        let (img, outcome) = self.finish_scene_hdr(scene);
        (img.to_rgba16(&scene.post), outcome)
    }

    /// Denoising (as the scene says), lens flares, bloom and chromatic aberration: the image
    /// before the per-pixel post processing.
    pub fn finish_scene_hdr(mut self, scene: &crate::Scene) -> (HdrImage, Outcome) {
        let post = &scene.post;
        let outcome = self.denoise_as(post);
        self.add_flares(scene);
        super::bloom::apply(&mut self.color, self.width, self.height, post);
        super::chromatic_aberration(&mut self.color, self.width, self.height, post.chromatic);
        (self, outcome)
    }

    /// The image for an EXR file: denoised as the scene says, in linear light (display values
    /// of `Post::display_space` scenes decoded), without lens flares and post processing.
    pub fn finish_linear(mut self, scene: &crate::Scene) -> (HdrImage, Outcome) {
        let outcome = self.denoise_as(&scene.post);
        if scene.post.display_space {
            for c in self.color.iter_mut() {
                *c = super::srgb_decode(c.max(0.0) as f64) as f32;
            }
            for c in self.albedo.iter_mut() {
                *c = super::srgb_decode(c.max(0.0) as f64) as f32;
            }
        }
        (self, outcome)
    }

    /// Denoises as `post` says (unless the image is denoised already) and tells what happened.
    pub fn denoise_as(&mut self, post: &Post) -> Outcome {
        if let Some(o) = &self.denoised {
            return o.clone();
        }
        let outcome = if !post.denoises() {
            Outcome::Off
        } else {
            match self.denoise(post) {
                Ok(d) => Outcome::Denoised(d),
                Err(e) => Outcome::Failed(e),
            }
        };
        self.denoised = Some(outcome.clone());
        outcome
    }

    pub fn finish(mut self, post: &Post) -> (Vec<u8>, Outcome) {
        let outcome = self.denoise_as(post);
        super::bloom::apply(&mut self.color, self.width, self.height, post);
        super::chromatic_aberration(&mut self.color, self.width, self.height, post.chromatic);
        (self.to_rgba8(post), outcome)
    }
}

/// Share of the original image to keep per pixel for [`Post::denoise_detail`]: high where the
/// surface has fine detail, i.e. the normals and surface colors change from pixel to pixel
/// (the denoiser takes such detail for noise and smooths it), 0 on smooth surfaces and the
/// background. `strength` 0..1.
pub fn detail_weights(
    albedo: &[f32],
    normal: &[f32],
    w: usize,
    h: usize,
    strength: f32,
) -> Vec<f32> {
    let mut edge = vec![0f32; w * h];
    edge.par_chunks_mut(w.max(1))
        .enumerate()
        .for_each(|(y, row)| {
            for (x, e) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let mut m = 0f32;
                for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    // Turn of the normal (0 same .. 1 at 90 degrees) and change of the surface color.
                    let dn = (0..3)
                        .map(|k| (normal[i * 3 + k] - normal[j * 3 + k]).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    let da = (0..3)
                        .map(|k| (albedo[i * 3 + k] - albedo[j * 3 + k]).abs())
                        .fold(0f32, f32::max);
                    m = m.max(dn * 1.4).max(da * 2.0);
                }
                *e = m;
            }
        });
    // Strength: more of the original, and already at smaller changes.
    let s = strength.clamp(0.0, 1.0);
    edge.iter()
        .map(|e| ((e * (0.5 + 2.5 * s)).min(1.0) * s).clamp(0.0, 1.0))
        .collect()
}

/// Contrast adaptive sharpening (after AMD FidelityFX CAS) of RGB values `rgb` (`width` ×
/// `height`), `amount` 0..1. Sharpens little where the contrast is high already (few halos).
/// HDR values are sharpened in a compressed range (x / (1 + x)).
pub fn sharpen_cas(rgb: &mut [f32], width: usize, height: usize, amount: f32) {
    if amount <= 0.0 || width < 3 || height < 3 {
        return;
    }
    let src: Vec<f32> = rgb
        .iter()
        .map(|v| v.max(0.0) / (1.0 + v.max(0.0)))
        .collect();
    // Peak: -1/8 (soft) .. -1/5 (strong).
    let peak = -1.0 / (8.0 - 3.0 * amount.clamp(0.0, 1.0));
    rgb.par_chunks_mut(width * 3)
        .enumerate()
        .for_each(|(y, row)| {
            let at = |x: usize, y: usize, k: usize| src[(y * width + x) * 3 + k];
            for x in 0..width {
                let (xl, xr, yu, yd) = (
                    x.saturating_sub(1),
                    (x + 1).min(width - 1),
                    y.saturating_sub(1),
                    (y + 1).min(height - 1),
                );
                for k in 0..3 {
                    let (c, l, r, u, d) = (
                        at(x, y, k),
                        at(xl, y, k),
                        at(xr, y, k),
                        at(x, yu, k),
                        at(x, yd, k),
                    );
                    let mn = c.min(l).min(r).min(u).min(d);
                    let mx = c.max(l).max(r).max(u).max(d);
                    let amp = if mx > 0.0 {
                        (mn.min(1.0 - mx) / mx).clamp(0.0, 1.0).sqrt()
                    } else {
                        0.0
                    };
                    let wgt = amp * peak;
                    let v = ((c + (l + r + u + d) * wgt) / (1.0 + 4.0 * wgt)).clamp(0.0, 0.9999);
                    row[x * 3 + k] = v / (1.0 - v);
                }
            }
        });
}

/// Path of the denoiser library, or why it is not available.
pub fn available() -> Result<std::path::PathBuf, String> {
    oidn::library()
}

#[cfg(test)]
mod tests {
    use crate::Scene;
    use crate::render::cpu::CpuRenderer;

    fn small_render(samples: u32) -> (CpuRenderer, Scene) {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = crate::scene::AoMode::Raytraced;
        let mut r = CpuRenderer::new(scene.clone(), 64, 48);
        for _ in 0..samples {
            r.render_pass();
        }
        (r, scene)
    }

    #[test]
    fn hdr_image_post_processes_like_rgba8() {
        let (r, scene) = small_render(1);
        assert_eq!(r.hdr_image().to_rgba8(&scene.post), r.rgba8());
    }

    #[test]
    fn denoiser_smooths_a_noisy_render() {
        if let Err(e) = super::available() {
            eprintln!("OIDN not available, skipped ({e})");
            return;
        }
        let (noisy, scene) = small_render(2);
        let (clean, _) = small_render(64);
        let rms = |a: &[f32], b: &[f32]| {
            (a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>() / a.len() as f32).sqrt()
        };
        let reference = clean.hdr_image().color;
        let mut img = noisy.hdr_image();
        let before = rms(&img.color, &reference);
        let used = img.denoise(&scene.post).expect("denoise");
        let after = rms(&img.color, &reference);
        eprintln!("{used:?}: rms {before:.4} -> {after:.4}");
        assert!(after < before, "no improvement ({before} -> {after})");
        let _ = scene;
    }

    #[test]
    fn downscale_halves_and_averages() {
        let mut img = super::HdrImage::blank(4, 2, true);
        for (i, c) in img.color.iter_mut().enumerate() {
            *c = (i / 3) as f32;
        }
        img.depth = vec![1.0, f32::INFINITY, 3.0, 3.0, 1.0, 1.0, 3.0, 3.0];
        let d = img.downscale2();
        assert_eq!((d.width, d.height), (2, 1));
        // Pixels 0, 1, 4, 5 average to 2.5.
        assert_eq!(&d.color[0..3], &[2.5, 2.5, 2.5]);
        // Depth over the hits only.
        assert_eq!(d.depth[0], 1.0);
        assert_eq!(d.depth[1], 3.0);
    }

    #[test]
    fn sharpening_keeps_flat_areas_and_detail_weights_skip_smooth_surfaces() {
        let (w, h) = (8, 8);
        let mut flat = vec![0.4f32; w * h * 3];
        super::sharpen_cas(&mut flat, w, h, 1.0);
        assert!(flat.iter().all(|v| (v - 0.4).abs() < 1e-4));
        let albedo = vec![0.5f32; w * h * 3];
        let normal: Vec<f32> = (0..w * h)
            .flat_map(|i| {
                if i % w < 4 {
                    [0.0, 0.0, 1.0]
                } else {
                    [1.0, 0.0, 0.0]
                }
            })
            .collect();
        let k = super::detail_weights(&albedo, &normal, w, h, 1.0);
        assert_eq!(k[0], 0.0, "smooth surface");
        assert!(
            k[3] > 0.5 && k[4] > 0.5,
            "edge between the normals: {} {}",
            k[3],
            k[4]
        );
    }
}
