// SPDX-License-Identifier: LGPL-2.1-or-later

//! Renders in tiles (images larger than the memory of one render holds): the regions of a
//! [`TileLayout`] one after the other, each denoised with its margin, then either stitched
//! into one image or, for PNG files without whole-image effects, written band by band.

use std::path::Path;

use super::denoise::{HdrImage, Outcome, TILE_MARGIN, TileLayout, TileRect};
use crate::Scene;
use crate::io::image::ImageKind;

/// Renders tile regions: all samples of the region of `t` (`layout.rw` × `layout.rh`, the
/// pixels of the full image), with the helper images and not denoised. `progress` gets 0..1
/// and returns false to cancel.
pub trait TileSource {
    fn render(&mut self, layout: &TileLayout, t: &TileRect, progress: &mut dyn FnMut(f32) -> bool) -> Result<HdrImage, String>;
}

/// The tiles of `scene` at `width` × `height` with tiles of about `tile` pixels per side
/// (supersampled scenes: of the image twice the size; a margin when the denoiser runs).
pub fn layout(scene: &Scene, width: u32, height: u32, tile: u32) -> TileLayout {
    let s = scene.post.output_scale();
    TileLayout::new(width * s, height * s, tile, if scene.post.denoises() { TILE_MARGIN } else { 0 })
}

/// Renders every tile of `layout`, denoises it as `scene` says and hands its own part to `put`.
/// Returns the denoiser's outcome (the first tile's device; any failure wins).
fn each_tile(scene: &Scene, layout: &TileLayout, src: &mut dyn TileSource, progress: &mut dyn FnMut(f32) -> bool, mut put: impl FnMut(&HdrImage, &TileRect) -> Result<(), String>) -> Result<Outcome, String> {
    let denoise = scene.post.denoises();
    let mut outcome = if denoise { None } else { Some(Outcome::Off) };
    let count = layout.tiles.len() as f32;
    for (i, t) in layout.tiles.iter().enumerate() {
        let done = i as f32;
        let mut go = true;
        let mut part = src.render(layout, t, &mut |p| {
            go &= progress((done + p) / count);
            go
        })?;
        if !go {
            return Err("cancelled".into());
        }
        if denoise {
            let res = part.denoise(&scene.post);
            outcome = match (outcome.take(), res) {
                (_, Err(e)) => Some(Outcome::Failed(e)),
                (Some(Outcome::Failed(e)), _) => Some(Outcome::Failed(e)),
                (None, Ok(d)) => Some(Outcome::Denoised(d)),
                (o, Ok(_)) => o,
            };
        }
        put(&part, t)?;
    }
    Ok(outcome.unwrap_or(Outcome::Off))
}

/// Renders `scene` at `width` × `height` in tiles of about `tile` pixels per side. Every tile
/// renders the same pixels as a render of the whole image would; with the scene's denoiser on,
/// each tile is denoised with a margin that is cut off. Returns the stitched image (already
/// denoised: finish it with the denoiser off) and the denoiser's outcome. `passes`: also keep
/// albedo, normal, emission, coverage and depth (EXR).
pub fn render(scene: &Scene, width: u32, height: u32, tile: u32, passes: bool, src: &mut dyn TileSource, progress: &mut dyn FnMut(f32) -> bool) -> Result<(HdrImage, Outcome), String> {
    let layout = layout(scene, width, height, tile);
    let mut img = HdrImage::blank(layout.width, layout.height, passes);
    let outcome = each_tile(scene, &layout, src, progress, |part, t| {
        img.paste_tile(part, t, 0);
        Ok(())
    })?;
    if scene.post.output_scale() > 1 {
        img = img.downscale2();
    }
    img.denoised = Some(outcome.clone());
    Ok((img, outcome))
}

/// Whether a tiled render of `scene` can go into a `kind` file band by band: PNG without lens
/// flares, bloom, streaks or chromatic aberration (they work on the whole image) and without
/// supersampling.
pub fn streams(scene: &Scene, kind: ImageKind) -> bool {
    let p = &scene.post;
    kind != ImageKind::Exr && p.output_scale() == 1 && p.bloom <= 0.0 && p.streak <= 0.0 && p.chromatic == 0.0 && !crate::flare::any(scene)
}

/// Renders `scene` in tiles (as [`render`]) and saves it to `path` like
/// `io::image::save_render`. PNG files that [`streams`] allows are written one band of tiles
/// at a time, so only one band is in memory; the rest is stitched first.
#[allow(clippy::too_many_arguments)]
pub fn save(path: &Path, scene: &Scene, kind: ImageKind, width: u32, height: u32, tile: u32, src: &mut dyn TileSource, progress: &mut dyn FnMut(f32) -> bool) -> Result<Outcome, String> {
    // Post processing and flares with the still image's driven values.
    let driven = crate::animation::still_scene(scene);
    let post_scene = driven.as_ref().unwrap_or(scene);
    if !streams(post_scene, kind) {
        let (img, outcome) = render(scene, width, height, tile, kind == ImageKind::Exr, src, progress)?;
        crate::io::image::save_render_ex(path, img, scene, kind, true)?;
        return Ok(outcome);
    }
    let layout = layout(scene, width, height, tile);
    let mut file = crate::io::image::PngRows::create(path, width, height, kind == ImageKind::Png16, post_scene)?;
    let mut band = HdrImage::default();
    let mut top = 0;
    let post = &post_scene.post;
    each_tile(scene, &layout, src, progress, |part, t| {
        if t.x0 == 0 {
            band = HdrImage::blank(width, t.y1 - t.y0, false);
            top = t.y0;
        }
        band.paste_tile(part, t, top);
        // The band's last tile: post process its rows and write them.
        if t.x1 == width {
            if kind == ImageKind::Png16 {
                file.write_rows16(&band.rows_rgba16(post, top, height))?;
            } else {
                file.write_rows8(&band.rows_rgba8(post, top, height))?;
            }
        }
        Ok(())
    })
    .and_then(|outcome| file.finish().map(|_| outcome))
    .inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

/// Tile regions rendered on the CPU ([`super::cpu::CpuRenderer::set_tile`]).
pub struct CpuTiles {
    scene: Scene,
    samples: u32,
    r: Option<super::cpu::CpuRenderer>,
}

impl CpuTiles {
    pub fn new(scene: &Scene, samples: u32) -> CpuTiles {
        CpuTiles { scene: scene.clone(), samples: samples.max(1), r: None }
    }
}

impl TileSource for CpuTiles {
    fn render(&mut self, layout: &TileLayout, t: &TileRect, progress: &mut dyn FnMut(f32) -> bool) -> Result<HdrImage, String> {
        let r = self.r.get_or_insert_with(|| super::cpu::CpuRenderer::new(self.scene.clone(), layout.rw, layout.rh));
        r.set_tile(Some([t.ox, t.oy, layout.width, layout.height]));
        for i in 0..self.samples {
            r.render_pass();
            if !progress((i + 1) as f32 / self.samples as f32) {
                break;
            }
        }
        Ok(r.hdr_image())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_tiles_match_the_whole_image_and_png_bands_match_the_stitched_file() {
        let mut scene = Scene::default();
        scene.post.denoise = false;
        let (w, h) = (150, 90);
        let mut whole = super::super::cpu::CpuRenderer::new(scene.clone(), w, h);
        whole.render_pass();
        let whole = whole.hdr_image();
        let (img, outcome) = render(&scene, w, h, 64, true, &mut CpuTiles::new(&scene, 1), &mut |_| true).unwrap();
        assert_eq!(outcome, Outcome::Off);
        assert_eq!(img.color, whole.color);
        assert_eq!(img.emission, whole.emission);
        assert_eq!(img.depth, whole.depth);
        // Band by band into a PNG: the same pixels as the image finished as a whole.
        assert!(streams(&scene, ImageKind::Png8));
        let dir = std::env::temp_dir().join(format!("rmb-tiled-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for kind in [ImageKind::Png8, ImageKind::Png16] {
            let path = dir.join("t.png");
            save(&path, &scene, kind, w, h, 64, &mut CpuTiles::new(&scene, 1), &mut |_| true).unwrap();
            let back = image::open(&path).unwrap();
            if kind == ImageKind::Png16 {
                assert_eq!(back.to_rgba16().into_raw(), whole.to_rgba16(&scene.post));
            } else {
                assert_eq!(back.to_rgba8().into_raw(), whole.to_rgba8(&scene.post));
            }
            assert!(crate::io::image::scene_from_png(&std::fs::read(&path).unwrap()).is_some());
        }
        // Cancelling stops and leaves no file.
        let path = dir.join("c.png");
        assert!(save(&path, &scene, ImageKind::Png8, w, h, 64, &mut CpuTiles::new(&scene, 2), &mut |p| p < 0.3).is_err());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
