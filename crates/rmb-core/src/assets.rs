// SPDX-License-Identifier: LGPL-2.1-or-later

//! The built-in model library: low-poly plants, trees, rocks and animals (CC0 and CC-BY,
//! see [`CREDITS`]) converted by `tools/assets/convert.py` into one compressed pack that the
//! app embeds (`assets/library.rmbp`).
//!
//! An asset is an indexed triangle mesh (Z-up, model units of its source) with texture
//! coordinates and a material per triangle, one or more poses (animals: their positions at
//! evenly spaced moments of one wing beat or tail swing) and its textures: the color as JPEG
//! (colors bled into the transparent parts) and, for textures with transparency (leaves drawn
//! on flat cards), a map of the distance to the nearest opaque texel in texture coordinates
//! ([`AlphaMap`]), so ray marching can step through the cards' empty parts.
//!
//! Pack layout: `RMBP`, version, deflated body: credit list, asset count, per asset its name,
//! category, credit and the byte range of its own deflated record (decoded on first use).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// What an asset is (its place in the library and where it can be used).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Category {
    Plant,
    Grass,
    Tree,
    Rock,
    Bird,
    Bat,
    Insect,
    Fish,
}

impl Category {
    pub const ALL: [Category; 8] = [Category::Plant, Category::Grass, Category::Tree, Category::Rock, Category::Bird, Category::Bat, Category::Insect, Category::Fish];

    pub fn label(self) -> &'static str {
        match self {
            Category::Plant => "Plants",
            Category::Grass => "Grass",
            Category::Tree => "Trees",
            Category::Rock => "Rocks",
            Category::Bird => "Birds",
            Category::Bat => "Bats",
            Category::Insect => "Insects",
            Category::Fish => "Fish",
        }
    }

    fn code(self) -> u8 {
        Category::ALL.iter().position(|c| *c == self).unwrap() as u8
    }

    fn from_code(c: u8) -> Option<Category> {
        Category::ALL.get(c as usize).copied()
    }
}

/// Who made a set of assets and under which license.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    /// The set as published (e.g. "Bushes").
    pub work: String,
    pub author: String,
    pub license: String,
    /// Where it was published, and the link the author asks for.
    pub source: String,
    pub link: String,
}

/// A material of an asset.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetMaterial {
    /// Color (linear RGB; multiplies the texture).
    pub color: [f32; 3],
    /// Index into [`Asset::textures`].
    pub texture: Option<u32>,
}

/// Distance from a texel to the nearest opaque texel (alpha ≥ 0.5) in texture coordinates,
/// quantized to `u8` over 0..[`ALPHA_RANGE`] (rounded down: never more than the true
/// distance at the texel's center).
#[derive(Clone, Debug, PartialEq)]
pub struct AlphaMap {
    pub width: u32,
    pub height: u32,
    pub dist: Vec<u8>,
}

/// Largest distance an [`AlphaMap`] holds (texture coordinates).
pub const ALPHA_RANGE: f64 = 0.25;
/// Largest side of an [`AlphaMap`].
pub const ALPHA_SIZE: u32 = 256;
/// Largest side of a color texture.
pub const TEXTURE_SIZE: u32 = 512;

/// A texture of an asset: its colors and, with transparency, its alpha distance map.
#[derive(Clone, Debug)]
pub struct AssetTexture {
    pub width: u32,
    pub height: u32,
    /// sRGB colors, top row first (v = 0 is the bottom row).
    pub texels: Vec<[u8; 3]>,
    pub alpha: Option<AlphaMap>,
}

impl AlphaMap {
    /// A lower bound of the distance (texture coordinates) from (u, v) to the opaque parts:
    /// bilinear between the texels, less the reach of half a texel's diagonal. Repeats
    /// outside 0..1.
    pub fn distance(&self, u: f64, v: f64) -> f64 {
        let (w, h) = (self.width as f64, self.height as f64);
        let x = (u - u.floor()) * w - 0.5;
        let y = (1.0 - (v - v.floor())) * h - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |i: f64, j: f64| {
            let i = (i as i64).rem_euclid(self.width as i64) as usize;
            let j = (j as i64).rem_euclid(self.height as i64) as usize;
            self.dist[j * self.width as usize + i] as f64
        };
        let top = at(x0, y0) + (at(x0 + 1.0, y0) - at(x0, y0)) * fx;
        let bottom = at(x0, y0 + 1.0) + (at(x0 + 1.0, y0 + 1.0) - at(x0, y0 + 1.0)) * fx;
        let d = (top + (bottom - top) * fy) / 255.0 * ALPHA_RANGE;
        d - 0.5 * ((1.0 / w).powi(2) + (1.0 / h).powi(2)).sqrt()
    }
}

/// A decoded asset.
#[derive(Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub category: Category,
    pub credit: usize,
    /// Vertex positions per pose (all poses have the same vertices).
    pub poses: Vec<Vec<[f32; 3]>>,
    pub uv: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub material: Vec<u8>,
    pub materials: Vec<AssetMaterial>,
    pub textures: Vec<AssetTexture>,
}

impl Asset {
    /// Bounds of pose 0.
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        let mut b = [[f32::MAX; 3], [f32::MIN; 3]];
        for p in &self.poses[0] {
            for k in 0..3 {
                b[0][k] = b[0][k].min(p[k]);
                b[1][k] = b[1][k].max(p[k]);
            }
        }
        b
    }

    /// The color of texture `t` at (u, v), linear RGB (bilinear, repeating).
    pub fn texture_color(&self, t: usize, u: f64, v: f64) -> [f64; 3] {
        let tx = &self.textures[t];
        let (w, h) = (tx.width as f64, tx.height as f64);
        let x = (u - u.floor()) * w - 0.5;
        let y = (1.0 - (v - v.floor())) * h - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let lut = srgb_table();
        let at = |i: f64, j: f64| {
            let i = (i as i64).rem_euclid(tx.width as i64) as usize;
            let j = (j as i64).rem_euclid(tx.height as i64) as usize;
            tx.texels[j * tx.width as usize + i].map(|c| lut[c as usize])
        };
        let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        std::array::from_fn(|k| {
            let top = a[k] + (b[k] - a[k]) * fx;
            let bottom = c[k] + (d[k] - c[k]) * fx;
            top + (bottom - top) * fy
        })
    }
}

fn srgb_table() -> &'static [f64; 256] {
    static T: OnceLock<[f64; 256]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| crate::render::srgb_decode(i as f64 / 255.0)))
}

// ---- Byte encoding ----

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    pub fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.b.get(self.at..self.at + n).ok_or("asset data ends early")?;
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn str(&mut self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.bytes()?).into_owned())
    }
}

pub fn deflate(b: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(b, 10)
}

fn inflate(b: &[u8]) -> Result<Vec<u8>, String> {
    miniz_oxide::inflate::decompress_to_vec(b).map_err(|e| format!("asset data: {e:?}"))
}

/// Quantizes `v` in `lo..hi` to 16 bits.
fn quant(v: f32, lo: f32, hi: f32) -> u16 {
    if hi <= lo { 0 } else { (((v - lo) / (hi - lo)) * 65535.0).round().clamp(0.0, 65535.0) as u16 }
}

fn dequant(q: u16, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * q as f32 / 65535.0
}

/// Encodes an asset's own record (deflated): positions per pose and texture coordinates
/// quantized to 16 bits in their bounds, indices, materials, textures (JPEG and alpha map).
pub fn encode_asset(a: &Asset, jpeg_quality: u8) -> Vec<u8> {
    let mut w = Writer::default();
    let n = a.uv.len();
    w.u32(n as u32);
    w.u32(a.poses.len() as u32);
    for pose in &a.poses {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in pose {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        for k in 0..3 {
            w.f32(lo[k]);
            w.f32(hi[k]);
        }
        // Component planes compress better than interleaved values.
        for k in 0..3 {
            for p in pose {
                w.u16(quant(p[k], lo[k], hi[k]));
            }
        }
    }
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for t in &a.uv {
        for k in 0..2 {
            lo[k] = lo[k].min(t[k]);
            hi[k] = hi[k].max(t[k]);
        }
    }
    for k in 0..2 {
        w.f32(lo[k]);
        w.f32(hi[k]);
    }
    for k in 0..2 {
        for t in &a.uv {
            w.u16(quant(t[k], lo[k], hi[k]));
        }
    }
    w.u32(a.triangles.len() as u32);
    let wide = n > 65535;
    for t in &a.triangles {
        for &i in t {
            if wide { w.u32(i) } else { w.u16(i as u16) }
        }
    }
    w.0.extend_from_slice(&a.material);
    w.u32(a.materials.len() as u32);
    for m in &a.materials {
        for c in m.color {
            w.f32(c);
        }
        w.u32(m.texture.unwrap_or(u32::MAX));
    }
    w.u32(a.textures.len() as u32);
    for t in &a.textures {
        let mut jpeg = Vec::new();
        let img = image::RgbImage::from_raw(t.width, t.height, t.texels.iter().flatten().copied().collect()).unwrap();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, jpeg_quality).encode_image(&img).unwrap();
        w.bytes(&jpeg);
        match &t.alpha {
            Some(m) => {
                w.u32(m.width);
                w.u32(m.height);
                w.0.extend_from_slice(&m.dist);
            }
            None => {
                w.u32(0);
                w.u32(0);
            }
        }
    }
    deflate(&w.0)
}

fn decode_asset(name: &str, category: Category, credit: usize, data: &[u8]) -> Result<Asset, String> {
    let body = inflate(data)?;
    let mut r = Reader { b: &body, at: 0 };
    let n = r.u32()? as usize;
    let pose_count = r.u32()? as usize;
    let mut poses = Vec::with_capacity(pose_count);
    for _ in 0..pose_count {
        let mut b = [[0.0f32; 2]; 3];
        for bk in &mut b {
            *bk = [r.f32()?, r.f32()?];
        }
        let mut pose = vec![[0.0f32; 3]; n];
        for (k, bk) in b.iter().enumerate() {
            for p in pose.iter_mut() {
                p[k] = dequant(r.u16()?, bk[0], bk[1]);
            }
        }
        poses.push(pose);
    }
    let mut b = [[0.0f32; 2]; 2];
    for bk in &mut b {
        *bk = [r.f32()?, r.f32()?];
    }
    let mut uv = vec![[0.0f32; 2]; n];
    for (k, bk) in b.iter().enumerate() {
        for t in uv.iter_mut() {
            t[k] = dequant(r.u16()?, bk[0], bk[1]);
        }
    }
    let tri_count = r.u32()? as usize;
    let mut triangles = Vec::with_capacity(tri_count);
    for _ in 0..tri_count {
        let mut t = [0u32; 3];
        for i in &mut t {
            *i = if n > 65535 { r.u32()? } else { r.u16()? as u32 };
            if *i as usize >= n {
                return Err(format!("{name}: vertex index out of range"));
            }
        }
        triangles.push(t);
    }
    let material = r.take(tri_count)?.to_vec();
    let mut materials = Vec::new();
    for _ in 0..r.u32()? {
        let color = [r.f32()?, r.f32()?, r.f32()?];
        let t = r.u32()?;
        materials.push(AssetMaterial { color, texture: (t != u32::MAX).then_some(t) });
    }
    let mut textures = Vec::new();
    for _ in 0..r.u32()? {
        let jpeg = r.bytes()?;
        let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).map_err(|e| format!("{name}: {e}"))?.to_rgb8();
        let (width, height) = img.dimensions();
        let (aw, ah) = (r.u32()?, r.u32()?);
        let alpha = if aw > 0 { Some(AlphaMap { width: aw, height: ah, dist: r.take((aw * ah) as usize)?.to_vec() }) } else { None };
        textures.push(AssetTexture { width, height, texels: img.pixels().map(|p| p.0).collect(), alpha });
    }
    if material.iter().any(|m| *m as usize >= materials.len()) || materials.iter().any(|m| m.texture.is_some_and(|t| t as usize >= textures.len())) {
        return Err(format!("{name}: material index out of range"));
    }
    Ok(Asset { name: name.to_string(), category, credit, poses, uv, triangles, material, materials, textures })
}

/// An entry of the library's table.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub category: Category,
    pub credit: usize,
    start: usize,
    len: usize,
}

/// Encodes a pack: credits, then per asset its name, category, credit and record.
pub fn encode_pack(credits: &[Credit], assets: &[(String, Category, usize, Vec<u8>)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(credits.len() as u32);
    for c in credits {
        for s in [&c.work, &c.author, &c.license, &c.source, &c.link] {
            w.str(s);
        }
    }
    w.u32(assets.len() as u32);
    for (name, cat, credit, rec) in assets {
        w.str(name);
        w.u8(cat.code());
        w.u16(*credit as u16);
        w.bytes(rec);
    }
    let mut out = b"RMBP".to_vec();
    out.push(1);
    out.extend_from_slice(&w.0);
    out
}

/// The decoded table of a pack (records stay compressed until used).
pub struct Library {
    pub credits: Vec<Credit>,
    pub entries: Vec<Entry>,
    data: &'static [u8],
    cache: Mutex<HashMap<usize, Arc<Asset>>>,
}

impl Library {
    pub fn parse(data: &'static [u8]) -> Result<Library, String> {
        if data.len() < 5 || &data[..4] != b"RMBP" || data[4] != 1 {
            return Err("not a model library".into());
        }
        let mut r = Reader { b: data, at: 5 };
        let mut credits = Vec::new();
        for _ in 0..r.u32()? {
            credits.push(Credit { work: r.str()?, author: r.str()?, license: r.str()?, source: r.str()?, link: r.str()? });
        }
        let mut entries = Vec::new();
        for _ in 0..r.u32()? {
            let name = r.str()?;
            let category = Category::from_code(r.u8()?).ok_or("unknown asset category")?;
            let credit = r.u16()? as usize;
            let len = r.u32()? as usize;
            let start = r.at;
            r.take(len)?;
            entries.push(Entry { name, category, credit, start, len });
        }
        Ok(Library { credits, entries, data, cache: Mutex::new(HashMap::new()) })
    }

    /// The index of the asset named `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    /// Asset `i`, decoded once.
    pub fn get(&self, i: usize) -> Result<Arc<Asset>, String> {
        if let Some(a) = self.cache.lock().unwrap().get(&i) {
            return Ok(a.clone());
        }
        let e = self.entries.get(i).ok_or("no such asset")?;
        let a = Arc::new(decode_asset(&e.name, e.category, e.credit, &self.data[e.start..e.start + e.len])?);
        self.cache.lock().unwrap().insert(i, a.clone());
        Ok(a)
    }
}

static PACK: &[u8] = include_bytes!("../assets/library.rmbp");

/// The built-in library.
pub fn library() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| Library::parse(PACK).expect("built-in model library"))
}

/// The asset named `name` from the built-in library.
pub fn asset(name: &str) -> Option<Arc<Asset>> {
    let lib = library();
    lib.find(name).and_then(|i| lib.get(i).ok())
}

// ---- Building (tools/assets) ----

/// The alpha distance map of an RGBA image (alpha ≥ 128 is opaque): exact Euclidean distance
/// transform at the image's resolution (at most 1024), in texture units (a pixel step is
/// 1 / width across and 1 / height up; the smaller counts, so the map stays a lower bound),
/// sampled down to at most [`ALPHA_SIZE`] per side by the minimum over each block. `None`
/// when the image is opaque.
pub fn alpha_map(alpha: &image::GrayImage) -> Option<AlphaMap> {
    if alpha.pixels().all(|p| p.0[0] >= 128) {
        return None;
    }
    let (w, h) = alpha.dimensions();
    let big = 1024.0 / w.max(h) as f64;
    let (w, h, alpha) = if big < 1.0 {
        let (nw, nh) = (((w as f64 * big).round() as u32).max(1), ((h as f64 * big).round() as u32).max(1));
        (nw, nh, image::imageops::resize(alpha, nw, nh, image::imageops::FilterType::Triangle))
    } else {
        (w, h, alpha.clone())
    };
    let inf = 1e20;
    let mut f: Vec<f64> = alpha.pixels().map(|p| if p.0[0] >= 128 { 0.0 } else { inf }).collect();
    // Felzenszwalb and Huttenlocher: squared distances, columns then rows (wrapping is left
    // out: a lower bound needs none, the far side only lowers the distances).
    let (wu, hu) = (w as usize, h as usize);
    let mut col = vec![0.0; hu];
    for x in 0..wu {
        for y in 0..hu {
            col[y] = f[y * wu + x];
        }
        let d = edt_1d(&col);
        for y in 0..hu {
            f[y * wu + x] = d[y];
        }
    }
    for y in 0..hu {
        let d = edt_1d(&f[y * wu..(y + 1) * wu]);
        f[y * wu..(y + 1) * wu].copy_from_slice(&d);
    }
    let unit = 1.0 / w.max(h) as f64;
    let dist: Vec<f64> = f.iter().map(|d2| d2.sqrt() * unit).collect();
    let s = (ALPHA_SIZE as f64 / w.max(h) as f64).min(1.0);
    let (aw, ah) = (((w as f64 * s).ceil() as u32).max(1), ((h as f64 * s).ceil() as u32).max(1));
    let mut out = vec![0u8; (aw * ah) as usize];
    for j in 0..ah {
        for i in 0..aw {
            // The block of source pixels around the map texel's center; its minimum,
            // less the way from the texel's center to the block's farthest pixel.
            let (cx, cy) = ((i as f64 + 0.5) / aw as f64 * w as f64, (j as f64 + 0.5) / ah as f64 * h as f64);
            let (rx, ry) = (w as f64 / aw as f64 * 0.5, h as f64 / ah as f64 * 0.5);
            let mut m = f64::MAX;
            for y in ((cy - ry).floor().max(0.0) as usize)..((cy + ry).ceil() as usize).min(hu) {
                for x in ((cx - rx).floor().max(0.0) as usize)..((cx + rx).ceil() as usize).min(wu) {
                    m = m.min(dist[y * wu + x]);
                }
            }
            let m = (m - (rx * rx + ry * ry).sqrt() * unit).max(0.0);
            out[(j * aw + i) as usize] = ((m.min(ALPHA_RANGE) / ALPHA_RANGE) * 255.0).floor() as u8;
        }
    }
    Some(AlphaMap { width: aw, height: ah, dist: out })
}

fn edt_1d(f: &[f64]) -> Vec<f64> {
    let n = f.len();
    let mut v = vec![0usize; n];
    let mut z = vec![0.0; n + 1];
    let mut k = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    let cut = |q: usize, p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
    for q in 1..n {
        let mut s = cut(q, v[k]);
        while s <= z[k] {
            k -= 1;
            s = cut(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    (0..n)
        .map(|q| {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            (q as f64 - v[k] as f64).powi(2) + f[v[k]]
        })
        .collect()
}

/// Colors of the transparent texels taken from their nearest opaque neighbors (repeated
/// growing), so filtering and JPEG do not darken the cards' edges.
pub fn bleed(rgba: &image::RgbaImage) -> image::RgbImage {
    let (w, h) = rgba.dimensions();
    let mut col: Vec<[u8; 3]> = rgba.pixels().map(|p| [p.0[0], p.0[1], p.0[2]]).collect();
    let mut known: Vec<bool> = rgba.pixels().map(|p| p.0[3] >= 128).collect();
    if !known.iter().any(|k| *k) {
        return image::RgbImage::from_raw(w, h, col.into_iter().flatten().collect()).unwrap();
    }
    let (wu, hu) = (w as usize, h as usize);
    for _ in 0..wu.max(hu) {
        let mut changed = false;
        let prev = known.clone();
        let src = col.clone();
        for y in 0..hu {
            for x in 0..wu {
                if prev[y * wu + x] {
                    continue;
                }
                let (mut s, mut c) = ([0u32; 3], 0);
                for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < wu && (ny as usize) < hu && prev[ny as usize * wu + nx as usize] {
                        let p = src[ny as usize * wu + nx as usize];
                        for k in 0..3 {
                            s[k] += p[k] as u32;
                        }
                        c += 1;
                    }
                }
                if c > 0 {
                    col[y * wu + x] = s.map(|v| (v / c) as u8);
                    known[y * wu + x] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    image::RgbImage::from_raw(w, h, col.into_iter().flatten().collect()).unwrap()
}

/// A small picture of an asset (pose 0): a three-quarter view from the front and a little
/// above, z-buffered, the alpha maps' transparent parts left out, lit from the upper left.
/// RGBA, transparent background.
pub fn thumbnail(a: &Asset, size: u32) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(size, size);
    let (yaw, pitch) = (-0.5f64, 0.3f64);
    let view = |p: [f32; 3]| {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        let (x, y) = (x * yaw.cos() - y * yaw.sin(), x * yaw.sin() + y * yaw.cos());
        // Screen: x right, up = z tilted toward the viewer, depth along y.
        let (sy, depth) = (z * pitch.cos() + y * pitch.sin(), y * pitch.cos() - z * pitch.sin());
        [x, sy, depth]
    };
    let pts: Vec<[f64; 3]> = a.poses[0].iter().map(|p| view(*p)).collect();
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in &pts {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1e-9);
    let s = size as f64 * 0.92 / span;
    let (cx, cy) = ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
    let to_px = |p: [f64; 3]| [(p[0] - cx) * s + size as f64 * 0.5, size as f64 * 0.5 - (p[1] - cy) * s, p[2]];
    let mut depth = vec![f64::MAX; (size * size) as usize];
    let light = {
        let l = [-0.5f64, -0.6, 0.8];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        l.map(|v| v / n)
    };
    for (t, tri) in a.triangles.iter().enumerate() {
        let w = tri.map(|i| a.poses[0][i as usize].map(|v| v as f64));
        let e1 = [w[1][0] - w[0][0], w[1][1] - w[0][1], w[1][2] - w[0][2]];
        let e2 = [w[2][0] - w[0][0], w[2][1] - w[0][1], w[2][2] - w[0][2]];
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        let shade = 0.35 + 0.65 * ((n[0] * light[0] + n[1] * light[1] + n[2] * light[2]) / nl).abs();
        let p = tri.map(|i| to_px(pts[i as usize]));
        let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area.abs() < 1e-12 {
            continue;
        }
        let m = &a.materials[a.material[t] as usize];
        let (x0, x1) = (p.iter().map(|q| q[0]).fold(f64::MAX, f64::min).floor().max(0.0) as u32, p.iter().map(|q| q[0]).fold(f64::MIN, f64::max).ceil().min(size as f64 - 1.0) as u32);
        let (y0, y1) = (p.iter().map(|q| q[1]).fold(f64::MAX, f64::min).floor().max(0.0) as u32, p.iter().map(|q| q[1]).fold(f64::MIN, f64::max).ceil().min(size as f64 - 1.0) as u32);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let b1 = ((px - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (py - p[0][1])) / area;
                let b2 = ((p[1][0] - p[0][0]) * (py - p[0][1]) - (px - p[0][0]) * (p[1][1] - p[0][1])) / area;
                let b0 = 1.0 - b1 - b2;
                if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                    continue;
                }
                let z = b0 * p[0][2] + b1 * p[1][2] + b2 * p[2][2];
                let k = (y * size + x) as usize;
                if z >= depth[k] {
                    continue;
                }
                let uv = [0, 1].map(|c| b0 * a.uv[tri[0] as usize][c] as f64 + b1 * a.uv[tri[1] as usize][c] as f64 + b2 * a.uv[tri[2] as usize][c] as f64);
                let mut col = m.color.map(|c| c as f64);
                if let Some(ti) = m.texture {
                    if a.textures[ti as usize].alpha.as_ref().is_some_and(|am| am.distance(uv[0], uv[1]) > 0.0) {
                        continue;
                    }
                    let c = a.texture_color(ti as usize, uv[0], uv[1]);
                    col = [0, 1, 2].map(|k| col[k] * c[k]);
                }
                depth[k] = z;
                let enc = |v: f64| ((v * shade).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
                img.put_pixel(x, y, image::Rgba([enc(col[0]), enc(col[1]), enc(col[2]), 255]));
            }
        }
    }
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_maps_are_lower_bounds() {
        // A disk of radius 0.2 in the middle of a 200 × 100 image.
        let (w, h) = (200u32, 100u32);
        let img = image::GrayImage::from_fn(w, h, |x, y| {
            let (u, v) = ((x as f64 + 0.5) / w as f64, (y as f64 + 0.5) / h as f64);
            image::Luma([if ((u - 0.5) * 2.0).hypot(v - 0.5) < 0.2 { 255 } else { 0 }])
        });
        let m = alpha_map(&img).unwrap();
        for i in 0..400 {
            let (u, v) = ((i % 20) as f64 / 20.0 + 0.013, (i / 20) as f64 / 20.0 + 0.007);
            // True distance in texture units (the image's smaller pixel step counts for both
            // axes, so a step across is 1/200 in u: the disk is 0.2 tall and 0.1 wide).
            let (x, y) = ((u - 0.5) * w as f64, (0.5 - (1.0 - v)) * h as f64);
            let r_px = 0.2 * h as f64;
            let truth = ((x.hypot(y) - r_px).max(0.0)) / w.max(h) as f64;
            let d = m.distance(u, v);
            assert!(d <= truth + 1e-9, "{u} {v}: {d} > {truth}");
            assert!(d >= truth.min(ALPHA_RANGE) - 0.03, "{u} {v}: {d} far below {truth}");
        }
    }

    #[test]
    fn assets_survive_encoding() {
        let tex = AssetTexture { width: 4, height: 2, texels: vec![[200, 100, 50]; 8], alpha: Some(AlphaMap { width: 2, height: 1, dist: vec![0, 255] }) };
        let a = Asset {
            name: "t".into(),
            category: Category::Plant,
            credit: 0,
            poses: vec![vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.5], [0.0, 2.0, 1.0]]; 2],
            uv: vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
            triangles: vec![[0, 1, 2]],
            material: vec![0],
            materials: vec![AssetMaterial { color: [1.0, 0.5, 0.25], texture: Some(0) }],
            textures: vec![tex],
        };
        let rec = encode_asset(&a, 90);
        let pack: &'static [u8] = Box::leak(encode_pack(&[Credit { work: "w".into(), author: "a".into(), license: "CC0".into(), source: "s".into(), link: "l".into() }], &[("t".into(), Category::Plant, 0, rec)]).into_boxed_slice());
        let lib = Library::parse(pack).unwrap();
        let b = lib.get(0).unwrap();
        assert_eq!(b.triangles, a.triangles);
        assert_eq!(b.poses.len(), 2);
        for (p, q) in a.poses[1].iter().zip(&b.poses[1]) {
            for k in 0..3 {
                assert!((p[k] - q[k]).abs() < 1e-4);
            }
        }
        assert_eq!(b.materials, a.materials);
        assert_eq!(b.textures[0].alpha, a.textures[0].alpha);
        assert!((b.texture_color(0, 0.3, 0.3)[0] - crate::render::srgb_decode(200.0 / 255.0)).abs() < 0.03);
    }
}
