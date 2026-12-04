// SPDX-License-Identifier: LGPL-2.1-or-later

//! Builds the built-in model library (`assets/library.rmbp`) from the manifest
//! (`tools/assets/library.json`) and the meshes `tools/assets/convert.py` exported through
//! Blender: `make_assets <manifest> <sources folder> <export folder> <out.rmbp>`.
//!
//! Per asset: vertices shared by position (every pose) and texture coordinates, textures
//! from the export or from the files the manifest names (color with alpha, or a separate
//! opacity image), scaled to at most `assets::TEXTURE_SIZE`, colors bled into the
//! transparent parts, the alpha distance map, JPEG.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rmb_core::assets::{self, Asset, AssetMaterial, AssetTexture, Category, Credit};
use serde::Deserialize;

#[derive(Deserialize)]
struct Manifest {
    credits: Vec<Credit>,
    assets: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    category: Category,
    credit: String,
    /// Color images by material name ("*": every material), relative to the sources folder;
    /// they replace the exported ones.
    #[serde(default)]
    textures: HashMap<String, String>,
    /// Opacity images by material name ("*": every material) when the color image has no
    /// alpha.
    #[serde(default)]
    opacity: HashMap<String, String>,
    /// Colors by material name ("*": every material), for materials without a texture.
    #[serde(default)]
    colors: HashMap<String, [f32; 3]>,
    #[serde(default)]
    texture_size: Option<u32>,
    #[serde(default)]
    quality: Option<u8>,
}

#[derive(Deserialize)]
struct Exported {
    materials: Vec<ExportedMaterial>,
    uv: Vec<f32>,
    material: Vec<u32>,
    poses: Vec<Vec<f32>>,
}

#[derive(Deserialize)]
struct ExportedMaterial {
    name: String,
    color: [f32; 3],
    image: String,
    alpha_image: String,
}

pub fn slug(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

fn pick<'a>(m: &'a HashMap<String, String>, material: &str) -> Option<&'a String> {
    m.get(material).or_else(|| m.get("*"))
}

fn load_rgba(path: &Path) -> Result<image::RgbaImage, String> {
    image::open(path).map(|i| i.to_rgba8()).map_err(|e| format!("{}: {e}", path.display()))
}

fn build(e: &Entry, credit: usize, src: &Path, export: &Path) -> Result<Asset, String> {
    let id = slug(&e.name);
    let json = export.join(format!("{id}.json"));
    let x: Exported = serde_json::from_str(&std::fs::read_to_string(&json).map_err(|err| format!("{}: {err}", json.display()))?).map_err(|err| err.to_string())?;
    let corners = x.uv.len() / 2;
    // UDIM textures (tiles 1001, 1002, … along u): one atlas of the tiles side by side, u
    // scaled into it.
    let mut x = x;
    let mut udim: HashMap<u32, (PathBuf, u32)> = HashMap::new();
    for (mi, m) in x.materials.iter().enumerate() {
        if let Some(p) = pick(&e.textures, &m.name).filter(|p| p.contains("<UDIM>")) {
            let tiles = (0..corners).filter(|k| x.material[k / 3] as usize == mi).map(|k| x.uv[k * 2]).fold(0.0f32, f32::max).ceil().max(1.0) as u32;
            let atlas = export.join(format!("{id}_udim{mi}.png"));
            let first = load_rgba(&src.join(p.replace("<UDIM>", "1001")))?;
            let (w, h) = first.dimensions();
            let mut img = image::RgbaImage::new(w * tiles, h);
            for t in 0..tiles {
                let tile = load_rgba(&src.join(p.replace("<UDIM>", &(1001 + t).to_string())))?;
                image::imageops::overlay(&mut img, &image::imageops::resize(&tile, w, h, image::imageops::FilterType::Triangle), (t * w) as i64, 0);
            }
            img.save(&atlas).map_err(|err| err.to_string())?;
            udim.insert(mi as u32, (atlas, tiles));
        }
    }
    for k in 0..corners {
        if let Some((_, tiles)) = udim.get(&x.material[k / 3]) {
            x.uv[k * 2] /= *tiles as f32;
        }
    }
    // Shared vertices: equal positions in every pose and equal texture coordinates.
    let mut index: HashMap<Vec<u32>, u32> = HashMap::new();
    let mut poses: Vec<Vec<[f32; 3]>> = vec![Vec::new(); x.poses.len()];
    let mut uv = Vec::new();
    let mut tris = Vec::new();
    for t in 0..corners / 3 {
        let mut tri = [0u32; 3];
        for (c, ti) in tri.iter_mut().enumerate() {
            let k = t * 3 + c;
            let mut key: Vec<u32> = x.poses.iter().flat_map(|p| p[k * 3..k * 3 + 3].iter().map(|v| v.to_bits())).collect();
            key.push(x.uv[k * 2].to_bits());
            key.push(x.uv[k * 2 + 1].to_bits());
            let next = uv.len() as u32;
            *ti = *index.entry(key).or_insert_with(|| {
                for (pi, p) in x.poses.iter().enumerate() {
                    poses[pi].push([p[k * 3], p[k * 3 + 1], p[k * 3 + 2]]);
                }
                uv.push([x.uv[k * 2], x.uv[k * 2 + 1]]);
                next
            });
        }
        // Degenerate triangles add nothing.
        if tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
            tris.push((tri, x.material[t]));
        }
    }
    // Materials and their textures (one texture per distinct image pair).
    let size = e.texture_size.unwrap_or(assets::TEXTURE_SIZE);
    let mut textures: Vec<AssetTexture> = Vec::new();
    let mut tex_index: HashMap<(PathBuf, Option<PathBuf>), u32> = HashMap::new();
    let mut materials = Vec::new();
    for (mi, m) in x.materials.iter().enumerate() {
        let color_path = udim.get(&(mi as u32)).map(|u| u.0.clone()).or_else(|| pick(&e.textures, &m.name).map(|p| src.join(p))).or_else(|| (!m.image.is_empty()).then(|| export.join(&m.image)));
        let alpha_path = pick(&e.opacity, &m.name).map(|p| src.join(p)).or_else(|| (!m.alpha_image.is_empty()).then(|| export.join(&m.alpha_image)));
        let texture = match color_path {
            Some(cp) => {
                let key = (cp.clone(), alpha_path.clone());
                if let Some(t) = tex_index.get(&key) {
                    Some(*t)
                } else {
                    let mut rgba = load_rgba(&cp)?;
                    if let Some(ap) = &alpha_path {
                        let a = load_rgba(ap)?;
                        let a = image::imageops::resize(&a, rgba.width(), rgba.height(), image::imageops::FilterType::Triangle);
                        // An opacity image: its alpha when it has one, else its brightness.
                        let has_alpha = a.pixels().any(|p| p.0[3] < 255);
                        for (p, q) in rgba.pixels_mut().zip(a.pixels()) {
                            p.0[3] = if has_alpha { q.0[3] } else { ((q.0[0] as u32 + q.0[1] as u32 + q.0[2] as u32) / 3) as u8 };
                        }
                    }
                    let alpha = image::GrayImage::from_fn(rgba.width(), rgba.height(), |i, j| image::Luma([rgba.get_pixel(i, j).0[3]]));
                    let amap = assets::alpha_map(&alpha);
                    let rgb = assets::bleed(&rgba);
                    let s = (size as f64 / rgb.width().max(rgb.height()) as f64).min(1.0);
                    let rgb = if s < 1.0 { image::imageops::resize(&rgb, ((rgb.width() as f64 * s).round() as u32).max(1), ((rgb.height() as f64 * s).round() as u32).max(1), image::imageops::FilterType::Lanczos3) } else { rgb };
                    let (width, height) = rgb.dimensions();
                    textures.push(AssetTexture { width, height, texels: rgb.pixels().map(|p| p.0).collect(), alpha: amap });
                    let t = textures.len() as u32 - 1;
                    tex_index.insert(key, t);
                    Some(t)
                }
            }
            None => None,
        };
        // With a texture the material's own color is left out (exporters often leave grey).
        let color = if texture.is_some() { [1.0; 3] } else { e.colors.get(&m.name).or_else(|| e.colors.get("*")).copied().unwrap_or(m.color) };
        materials.push(AssetMaterial { color, texture });
    }
    if materials.is_empty() {
        materials.push(AssetMaterial { color: [0.8; 3], texture: None });
    }
    Ok(Asset {
        name: e.name.clone(),
        category: e.category,
        credit,
        poses,
        uv,
        triangles: tris.iter().map(|t| t.0).collect(),
        material: tris.iter().map(|t| t.1.min(materials.len() as u32 - 1) as u8).collect(),
        materials,
        textures,
    })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("make_assets <manifest> <sources folder> <export folder> <out.rmbp> [contact sheet.png]");
        std::process::exit(2);
    }
    let m: Manifest = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let (src, export) = (PathBuf::from(&a[2]), PathBuf::from(&a[3]));
    let mut out = Vec::new();
    let mut total = 0;
    for e in &m.assets {
        let credit = m.credits.iter().position(|c| c.work == e.credit).unwrap_or_else(|| panic!("{}: no credit {}", e.name, e.credit));
        match build(e, credit, &src, &export) {
            Ok(asset) => {
                let rec = assets::encode_asset(&asset, e.quality.unwrap_or(88));
                let alpha = asset.textures.iter().filter(|t| t.alpha.is_some()).count();
                println!("{:28} {:6} tris {:5} verts {} poses {} textures ({} with alpha) {:7.1} KB", e.name, asset.triangles.len(), asset.uv.len(), asset.poses.len(), asset.textures.len(), alpha, rec.len() as f64 / 1024.0);
                total += rec.len();
                out.push((e.name.clone(), e.category, credit, rec));
            }
            Err(err) => eprintln!("{}: {err}", e.name),
        }
    }
    // A contact sheet of all assets (to check them), when asked for.
    if let Some(sheet) = a.get(5) {
        let lib: &'static [u8] = Box::leak(assets::encode_pack(&m.credits, &out).into_boxed_slice());
        let lib = assets::Library::parse(lib).unwrap();
        let (cols, cell) = (10u32, 160u32);
        let rows = (lib.entries.len() as u32).div_ceil(cols);
        let mut img = image::RgbaImage::from_pixel(cols * cell, rows * cell, image::Rgba([60, 60, 66, 255]));
        for i in 0..lib.entries.len() {
            let t = assets::thumbnail(&lib.get(i).unwrap(), cell);
            image::imageops::overlay(&mut img, &t, ((i as u32 % cols) * cell) as i64, ((i as u32 / cols) * cell) as i64);
        }
        img.save(sheet).unwrap();
    }
    let pack = assets::encode_pack(&m.credits, &out);
    std::fs::write(&a[4], &pack).unwrap();
    println!("{} assets, {:.1} MB", out.len(), total as f64 / 1048576.0);
}
