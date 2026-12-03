// SPDX-License-Identifier: LGPL-2.1-or-later

//! Renders the preview of every built-in material look as one sheet (four per row), to judge
//! the presets: `material_sheet out.png [samples]`.

use rmb_core::material_look::{PRESET_NAMES, PREVIEW_SIZE, preset, preview_scene};
use rmb_core::scene::Material;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).cloned().unwrap_or_else(|| "material_sheet.png".into());
    let samples: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(64);
    let n = PREVIEW_SIZE;
    let cols = 4u32;
    let rows = PRESET_NAMES.len().div_ceil(cols as usize) as u32;
    let mut sheet = image::RgbaImage::new(n * cols, n * rows);
    for (k, name) in PRESET_NAMES.iter().enumerate() {
        let mut m = Material::default();
        preset(name).expect("preset").apply(&mut m);
        let mut s = preview_scene(&m);
        s.post.denoise = false;
        let ctx = rmb_gpu::GpuContext::new_headless().expect("GPU");
        let img = rmb_gpu::render_blocking(ctx, &s, n, n, samples, |_| true).expect("render");
        let (cx, cy) = (k as u32 % cols * n, k as u32 / cols * n);
        for (i, px) in img.chunks(4).enumerate() {
            sheet.put_pixel(cx + i as u32 % n, cy + i as u32 / n, image::Rgba([px[0], px[1], px[2], 255]));
        }
        eprintln!("{name}");
    }
    sheet.save(&out).expect("save");
    println!("{out}: {PRESET_NAMES:?}");
}
