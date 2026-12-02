// SPDX-License-Identifier: LGPL-2.1-or-later

//! Spherical (VR) video metadata in MP4 and MOV files, so that video sites and headsets show
//! panoramas as 360° / 180° video and stereo pairs in 3D.
//!
//! - Spherical Video V2: `st3d` (stereo layout) and `sv3d` (`svhd`, `proj` with `prhd` and
//!   `equi`) at the end of the video track's sample entry (`stsd` > `avc1` / `hvc1` / `apch` …).
//! - Spherical Video V1 (older players): a `uuid` box with the spherical XML in the video
//!   `trak`.
//!
//! ffmpeg's command line cannot write these reliably, so the finished file is rewritten:
//! the `moov` box is parsed, the boxes are inserted (replacing earlier ones), the sizes of the
//! parents are recomputed and, when `moov` lies before the media data, every chunk offset
//! (`stco` / `co64`) of every track is moved by the change of the `moov` size. The media data
//! itself is copied unchanged.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::scene::{Projection, StereoMode, View};

/// How much of the sphere an equirectangular image covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// 360° × 180°.
    Full,
    /// 180° × 180° (VR180): the front half.
    Half,
}

/// Arrangement of the eyes in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StereoLayout {
    Mono,
    /// Left eye on top.
    TopBottom,
    /// Left eye on the left.
    LeftRight,
}

/// The metadata written into a movie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spherical {
    /// Equirectangular projection (None: a flat stereo movie, `st3d` only).
    pub sphere: Option<Coverage>,
    pub stereo: StereoLayout,
}

/// V1 box id `ffcc8263-f855-4a93-8814-587a02521fdd`.
const V1_UUID: [u8; 16] = [0xff, 0xcc, 0x82, 0x63, 0xf8, 0x55, 0x4a, 0x93, 0x88, 0x14, 0x58, 0x7a, 0x02, 0x52, 0x1f, 0xdd];
/// Written into `svhd` and the V1 XML.
const SOURCE: &str = "RMandelbulb3D";

impl Spherical {
    /// The metadata a view needs: equirectangular panoramas (360° and 180°) and stereo pairs
    /// side by side or over-under. Err: why the view gets none (flat mono images, fisheyes
    /// without stereo, anaglyphs, swapped eyes).
    pub fn for_view(view: &View) -> Result<Spherical, &'static str> {
        let sphere = match view.projection {
            Projection::Panorama => Some(Coverage::Full),
            Projection::HalfPanorama => Some(Coverage::Half),
            _ => None,
        };
        let stereo = match view.stereo {
            // The metadata cannot say that the right eye comes first.
            StereoMode::SideBySide | StereoMode::OverUnder if view.swap_eyes => return Err("the eyes are swapped (the metadata needs the left eye first)"),
            StereoMode::SideBySide => StereoLayout::LeftRight,
            StereoMode::OverUnder => StereoLayout::TopBottom,
            StereoMode::Off | StereoMode::Anaglyph => StereoLayout::Mono,
        };
        if sphere.is_none() && stereo == StereoLayout::Mono {
            return Err("the view is neither a panorama nor a side-by-side or over-under stereo pair");
        }
        Ok(Spherical { sphere, stereo })
    }

    /// Whether movies of this view get the metadata unless asked otherwise: panoramas.
    pub fn default_on(view: &View) -> bool {
        matches!(view.projection, Projection::Panorama | Projection::HalfPanorama)
    }

    /// The metadata for a movie of `view`: `wanted` turns it on or off, None as
    /// [`Spherical::default_on`]. The note says why it is left out although it was wanted.
    pub fn for_movie(view: &View, wanted: Option<bool>) -> (Option<Spherical>, Option<String>) {
        if !wanted.unwrap_or_else(|| Spherical::default_on(view)) {
            return (None, None);
        }
        match Spherical::for_view(view) {
            Ok(m) => (Some(m), None),
            Err(why) => (None, Some(format!("VR metadata left out: {why}"))),
        }
    }

    /// Short description for messages ("360° equirectangular, over-under stereo").
    pub fn describe(&self) -> String {
        let sphere = match self.sphere {
            Some(Coverage::Full) => Some("360° equirectangular"),
            Some(Coverage::Half) => Some("180° equirectangular"),
            None => None,
        };
        let stereo = match self.stereo {
            StereoLayout::Mono => None,
            StereoLayout::TopBottom => Some("over-under stereo"),
            StereoLayout::LeftRight => Some("side-by-side stereo"),
        };
        [sphere, stereo].into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    fn stereo_code(&self) -> u8 {
        match self.stereo {
            StereoLayout::Mono => 0,
            StereoLayout::TopBottom => 1,
            StereoLayout::LeftRight => 2,
        }
    }

    /// The V1 XML; `w`, `h`: the frame size.
    fn v1_xml(&self, w: u32, h: u32) -> String {
        let stereo = match self.stereo {
            StereoLayout::Mono => "mono",
            StereoLayout::TopBottom => "top-bottom",
            StereoLayout::LeftRight => "left-right",
        };
        let mut xml = format!(
            "<?xml version=\"1.0\"?><rdf:SphericalVideo xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:GSpherical=\"http://ns.google.com/videos/1.0/spherical/\"><GSpherical:Spherical>true</GSpherical:Spherical><GSpherical:Stitched>true</GSpherical:Stitched><GSpherical:StitchingSoftware>{SOURCE}</GSpherical:StitchingSoftware><GSpherical:ProjectionType>equirectangular</GSpherical:ProjectionType><GSpherical:StereoMode>{stereo}</GSpherical:StereoMode>"
        );
        if self.sphere == Some(Coverage::Half) {
            // One eye's image is the middle half of a full panorama.
            let (ew, eh) = match self.stereo {
                StereoLayout::LeftRight => (w / 2, h),
                StereoLayout::TopBottom => (w, h / 2),
                StereoLayout::Mono => (w, h),
            };
            xml += &format!(
                "<GSpherical:CroppedAreaImageWidthPixels>{ew}</GSpherical:CroppedAreaImageWidthPixels><GSpherical:CroppedAreaImageHeightPixels>{eh}</GSpherical:CroppedAreaImageHeightPixels><GSpherical:FullPanoWidthPixels>{}</GSpherical:FullPanoWidthPixels><GSpherical:FullPanoHeightPixels>{eh}</GSpherical:FullPanoHeightPixels><GSpherical:CroppedAreaLeftPixels>{}</GSpherical:CroppedAreaLeftPixels><GSpherical:CroppedAreaTopPixels>0</GSpherical:CroppedAreaTopPixels>",
                ew * 2,
                ew / 2
            );
        }
        xml + "</rdf:SphericalVideo>"
    }
}

/// A box of the `moov` tree: its type, the bytes before its child boxes (full box header,
/// sample entry fields) and either its children or its raw content.
#[derive(Clone, Debug)]
struct Atom {
    kind: [u8; 4],
    prefix: Vec<u8>,
    body: Body,
}

#[derive(Clone, Debug)]
enum Body {
    Raw(Vec<u8>),
    Kids(Vec<Atom>),
}

/// Boxes on the way to the sample entries that only hold boxes.
const CONTAINERS: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];
/// Fields of a visual sample entry before its child boxes (same in MP4 and QuickTime).
const VISUAL_ENTRY: usize = 78;

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    b.get(i..i + 8).map(|s| u64::from_be_bytes(s.try_into().unwrap_or_default()))
}

/// Box header at `i` of `b`: (type, header length, total length).
fn header(b: &[u8], i: usize) -> Result<([u8; 4], usize, usize), String> {
    let size = u32_at(b, i).ok_or("truncated box header")? as u64;
    let kind: [u8; 4] = b.get(i + 4..i + 8).ok_or("truncated box header")?.try_into().unwrap_or_default();
    let (head, total) = match size {
        0 => (8, (b.len() - i) as u64),
        1 => (16, u64_at(b, i + 8).ok_or("truncated box header")?),
        n => (8, n),
    };
    if total < head as u64 || i as u64 + total > b.len() as u64 {
        return Err(format!("box {} has a wrong size", String::from_utf8_lossy(&kind)));
    }
    Ok((kind, head, total as usize))
}

/// The boxes in `b`; containers on the way to the sample entries are parsed as well.
fn parse(b: &[u8]) -> Result<Vec<Atom>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= b.len() {
        let (kind, head, total) = header(b, i)?;
        let content = &b[i + head..i + total];
        let atom = if CONTAINERS.contains(&&kind) {
            Atom { kind, prefix: Vec::new(), body: Body::Kids(parse(content)?) }
        } else if &kind == b"stsd" && content.len() >= 8 {
            Atom { kind, prefix: content[..8].to_vec(), body: Body::Kids(parse_raw(&content[8..])?) }
        } else {
            Atom { kind, prefix: Vec::new(), body: Body::Raw(content.to_vec()) }
        };
        out.push(atom);
        i += total;
    }
    Ok(out)
}

/// The boxes in `b` without looking inside them.
fn parse_raw(b: &[u8]) -> Result<Vec<Atom>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= b.len() {
        let (kind, head, total) = header(b, i)?;
        out.push(Atom { kind, prefix: Vec::new(), body: Body::Raw(b[i + head..i + total].to_vec()) });
        i += total;
    }
    Ok(out)
}

impl Atom {
    fn new(kind: &[u8; 4], prefix: Vec<u8>, body: Body) -> Atom {
        Atom { kind: *kind, prefix, body }
    }

    fn kids(&self) -> &[Atom] {
        match &self.body {
            Body::Kids(k) => k,
            Body::Raw(_) => &[],
        }
    }

    fn kids_mut(&mut self) -> Option<&mut Vec<Atom>> {
        match &mut self.body {
            Body::Kids(k) => Some(k),
            Body::Raw(_) => None,
        }
    }

    fn raw(&self) -> &[u8] {
        match &self.body {
            Body::Raw(r) => r,
            Body::Kids(_) => &[],
        }
    }

    fn child(&self, kind: &[u8; 4]) -> Option<&Atom> {
        self.kids().iter().find(|a| &a.kind == kind)
    }

    fn child_mut(&mut self, kind: &[u8; 4]) -> Option<&mut Atom> {
        self.kids_mut()?.iter_mut().find(|a| &a.kind == kind)
    }

    /// Splits a raw box into `prefix` bytes and child boxes.
    fn split(&mut self, prefix: usize) -> Result<(), String> {
        if let Body::Raw(r) = &self.body {
            if r.len() < prefix {
                return Err(format!("box {} is too short", String::from_utf8_lossy(&self.kind)));
            }
            let kids = parse_raw(&r[prefix..])?;
            self.prefix = r[..prefix].to_vec();
            self.body = Body::Kids(kids);
        }
        Ok(())
    }

    fn content_len(&self) -> u64 {
        self.prefix.len() as u64
            + match &self.body {
                Body::Raw(r) => r.len() as u64,
                Body::Kids(k) => k.iter().map(Atom::len).sum(),
            }
    }

    fn len(&self) -> u64 {
        let c = self.content_len();
        if c + 8 > u32::MAX as u64 { c + 16 } else { c + 8 }
    }

    fn write(&self, out: &mut Vec<u8>) {
        let c = self.content_len();
        if c + 8 > u32::MAX as u64 {
            out.extend_from_slice(&1u32.to_be_bytes());
            out.extend_from_slice(&self.kind);
            out.extend_from_slice(&(c + 16).to_be_bytes());
        } else {
            out.extend_from_slice(&((c + 8) as u32).to_be_bytes());
            out.extend_from_slice(&self.kind);
        }
        out.extend_from_slice(&self.prefix);
        match &self.body {
            Body::Raw(r) => out.extend_from_slice(r),
            Body::Kids(k) => k.iter().for_each(|a| a.write(out)),
        }
    }
}

fn full_box(kind: &[u8; 4], content: &[u8]) -> Atom {
    let mut raw = vec![0u8; 4];
    raw.extend_from_slice(content);
    Atom::new(kind, Vec::new(), Body::Raw(raw))
}

/// The `st3d` and `sv3d` boxes.
fn v2_boxes(meta: &Spherical) -> Vec<Atom> {
    let mut out = vec![full_box(b"st3d", &[meta.stereo_code()])];
    if let Some(cov) = meta.sphere {
        let mut name = SOURCE.as_bytes().to_vec();
        name.push(0);
        let svhd = full_box(b"svhd", &name);
        // Pose yaw, pitch, roll: 0.
        let prhd = full_box(b"prhd", &[0u8; 12]);
        // Bounds top, bottom, left, right (0.32 fixed point): 180° crops a quarter per side.
        let side: u32 = if cov == Coverage::Half { 0x4000_0000 } else { 0 };
        let bounds: Vec<u8> = [0u32, 0, side, side].iter().flat_map(|v| v.to_be_bytes()).collect();
        let equi = full_box(b"equi", &bounds);
        let proj = Atom::new(b"proj", Vec::new(), Body::Kids(vec![prhd, equi]));
        out.push(Atom::new(b"sv3d", Vec::new(), Body::Kids(vec![svhd, proj])));
    }
    out
}

fn is_video_trak(trak: &Atom) -> bool {
    trak.child(b"mdia").and_then(|m| m.child(b"hdlr")).and_then(|h| h.raw().get(8..12)).is_some_and(|t| t == b"vide")
}

/// Adds or replaces the metadata in the parsed `moov` (children of the box).
fn edit_moov(moov: &mut [Atom], meta: &Spherical) -> Result<(), String> {
    let trak = moov.iter_mut().find(|a| &a.kind == b"trak" && is_video_trak(a)).ok_or("no video track")?;
    let entry = trak
        .child_mut(b"mdia")
        .and_then(|a| a.child_mut(b"minf"))
        .and_then(|a| a.child_mut(b"stbl"))
        .and_then(|a| a.child_mut(b"stsd"))
        .and_then(|a| a.kids_mut())
        .and_then(|k| k.first_mut())
        .ok_or("the video track has no sample description")?;
    entry.split(VISUAL_ENTRY)?;
    let w = u16::from_be_bytes([entry.prefix[24], entry.prefix[25]]) as u32;
    let h = u16::from_be_bytes([entry.prefix[26], entry.prefix[27]]) as u32;
    let kids = entry.kids_mut().ok_or("sample entry")?;
    kids.retain(|a| &a.kind != b"st3d" && &a.kind != b"sv3d");
    kids.extend(v2_boxes(meta));
    // V1: only for spherical video.
    let kids = trak.kids_mut().ok_or("track")?;
    kids.retain(|a| !(&a.kind == b"uuid" && a.raw().starts_with(&V1_UUID)));
    if meta.sphere.is_some() {
        let mut raw = V1_UUID.to_vec();
        raw.extend_from_slice(meta.v1_xml(w, h).as_bytes());
        kids.push(Atom::new(b"uuid", Vec::new(), Body::Raw(raw)));
    }
    Ok(())
}

/// Moves every chunk offset at or after `from` by `delta` in all tracks; `stco` tables that
/// would overflow become `co64`.
fn shift_offsets(atoms: &mut [Atom], from: u64, delta: i64) -> Result<(), String> {
    for a in atoms.iter_mut() {
        if let Some(kids) = a.kids_mut() {
            shift_offsets(kids, from, delta)?;
            continue;
        }
        let wide = match &a.kind {
            b"stco" => false,
            b"co64" => true,
            _ => continue,
        };
        let r = a.raw();
        let n = u32_at(r, 4).ok_or("truncated chunk offsets")? as usize;
        let step = if wide { 8 } else { 4 };
        if r.len() < 8 + n * step {
            return Err("truncated chunk offsets".into());
        }
        let offsets: Vec<u64> = (0..n).map(|k| if wide { u64_at(r, 8 + k * 8).unwrap_or(0) } else { u32_at(r, 8 + k * 4).unwrap_or(0) as u64 }).collect();
        let moved: Vec<u64> = offsets.iter().map(|&o| if o >= from { (o as i64 + delta) as u64 } else { o }).collect();
        let wide = wide || moved.iter().any(|&o| o > u32::MAX as u64);
        let mut raw = r[..8].to_vec();
        for o in moved {
            if wide {
                raw.extend_from_slice(&o.to_be_bytes());
            } else {
                raw.extend_from_slice(&(o as u32).to_be_bytes());
            }
        }
        a.kind = if wide { *b"co64" } else { *b"stco" };
        a.body = Body::Raw(raw);
    }
    Ok(())
}

/// Top-level box of a file: (type, start, length).
fn top_level(f: &mut std::fs::File) -> Result<Vec<([u8; 4], u64, u64)>, String> {
    let end = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut pos = 0u64;
    while pos + 8 <= end {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 16];
        let n = f.read(&mut h).map_err(|e| e.to_string())?;
        if n < 8 {
            break;
        }
        let size = u32_at(&h, 0).unwrap_or(0) as u64;
        let kind: [u8; 4] = h[4..8].try_into().unwrap_or_default();
        let len = match size {
            0 => end - pos,
            1 if n >= 16 => u64_at(&h, 8).unwrap_or(0),
            n => n,
        };
        if len < 8 || pos + len > end {
            return Err(format!("box {} at {pos} has a wrong size", String::from_utf8_lossy(&kind)));
        }
        out.push((kind, pos, len));
        pos += len;
    }
    Ok(out)
}

/// Writes the metadata into the MP4 / MOV file at `path` (replacing metadata written before).
pub fn inject(path: &Path, meta: &Spherical) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut f = std::fs::File::open(path).map_err(err)?;
    let boxes = top_level(&mut f)?;
    let &(_, start, len) = boxes.iter().find(|b| &b.0 == b"moov").ok_or("no moov box (not an MP4 or MOV file)")?;
    let mut raw = vec![0u8; len as usize];
    f.seek(SeekFrom::Start(start)).map_err(err)?;
    f.read_exact(&mut raw).map_err(err)?;
    let (_, head, _) = header(&raw, 0)?;
    let mut moov = parse(&raw[head..])?;
    edit_moov(&mut moov, meta)?;
    // Media data after the moov box moves by the change of its size; the table sizes change
    // only when an offset table has to become 64 bits wide, so this settles at once.
    let end = start + len;
    let mut delta = 0i64;
    let mut out = Vec::new();
    for _ in 0..4 {
        let mut m = moov.clone();
        shift_offsets(&mut m, end, delta)?;
        out.clear();
        Atom::new(b"moov", Vec::new(), Body::Kids(m)).write(&mut out);
        let d = out.len() as i64 - len as i64;
        if d == delta {
            break;
        }
        delta = d;
    }
    if out.len() as i64 - len as i64 != delta {
        return Err("chunk offsets did not settle".into());
    }
    let tmp = path.with_extension(format!("{}.vrmeta", path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")));
    let res = (|| -> std::io::Result<()> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        f.seek(SeekFrom::Start(0))?;
        std::io::copy(&mut (&mut f).take(start), &mut w)?;
        w.write_all(&out)?;
        f.seek(SeekFrom::Start(end))?;
        std::io::copy(&mut f, &mut w)?;
        w.into_inner().map_err(|e| e.into_error())?.sync_all()
    })();
    drop(f);
    if let Err(e) = res.and_then(|_| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(e));
    }
    Ok(())
}

/// What a file says: its V2 metadata, and whether it also has the V1 box.
pub fn read(path: &Path) -> Result<Option<(Spherical, bool)>, String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut f = std::fs::File::open(path).map_err(err)?;
    let boxes = top_level(&mut f)?;
    let &(_, start, len) = boxes.iter().find(|b| &b.0 == b"moov").ok_or("no moov box")?;
    let mut raw = vec![0u8; len as usize];
    f.seek(SeekFrom::Start(start)).map_err(err)?;
    f.read_exact(&mut raw).map_err(err)?;
    let (_, head, _) = header(&raw, 0)?;
    let moov = parse(&raw[head..])?;
    let Some(trak) = moov.iter().find(|a| &a.kind == b"trak" && is_video_trak(a)) else { return Ok(None) };
    let v1 = trak.kids().iter().any(|a| &a.kind == b"uuid" && a.raw().starts_with(&V1_UUID));
    let Some(entry) = trak.child(b"mdia").and_then(|a| a.child(b"minf")).and_then(|a| a.child(b"stbl")).and_then(|a| a.child(b"stsd")).and_then(|a| a.kids().first()) else {
        return Ok(None);
    };
    let mut entry = entry.clone();
    entry.split(VISUAL_ENTRY)?;
    let stereo = match entry.child(b"st3d").and_then(|a| a.raw().get(4).copied()) {
        None => None,
        Some(1) => Some(StereoLayout::TopBottom),
        Some(2) => Some(StereoLayout::LeftRight),
        Some(_) => Some(StereoLayout::Mono),
    };
    // sv3d is not one of the parsed containers: look into its raw content.
    let left = entry.child(b"sv3d").map(|s| {
        let proj = parse_raw(s.raw()).unwrap_or_default().into_iter().find(|a| &a.kind == b"proj");
        proj.and_then(|p| parse_raw(p.raw()).ok()).and_then(|k| k.into_iter().find(|a| &a.kind == b"equi")).and_then(|e| u32_at(e.raw(), 12))
    });
    let sphere = left.flatten().map(|l| if l > 0 { Coverage::Half } else { Coverage::Full });
    if stereo.is_none() && sphere.is_none() {
        return Ok(None);
    }
    Ok(Some((Spherical { sphere, stereo: stereo.unwrap_or(StereoLayout::Mono) }, v1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(content);
        v
    }

    fn track(handler: &[u8; 4], entry: &[u8], offsets: &[u64], wide: bool) -> Vec<u8> {
        let hdlr = raw(b"hdlr", &[&[0u8; 8][..], handler, &[0u8; 13]].concat());
        let stsd = raw(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1][..], entry].concat());
        let mut table = vec![0u8; 4];
        table.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
        for &o in offsets {
            if wide {
                table.extend_from_slice(&o.to_be_bytes());
            } else {
                table.extend_from_slice(&(o as u32).to_be_bytes());
            }
        }
        let stco = raw(if wide { b"co64" } else { b"stco" }, &table);
        let stbl = raw(b"stbl", &[stsd, stco].concat());
        let minf = raw(b"minf", &raw(b"vmhd", &[0u8; 12]).into_iter().chain(stbl).collect::<Vec<_>>());
        let mdia = raw(b"mdia", &[raw(b"mdhd", &[0u8; 24]), hdlr, minf].concat());
        raw(b"trak", &[raw(b"tkhd", &[0u8; 84]), mdia].concat())
    }

    fn video_entry() -> Vec<u8> {
        let mut f = vec![0u8; VISUAL_ENTRY];
        f[24..26].copy_from_slice(&640u16.to_be_bytes());
        f[26..28].copy_from_slice(&320u16.to_be_bytes());
        raw(b"avc1", &[f, raw(b"avcC", &[1, 2, 3, 4, 5])].concat())
    }

    /// A movie with a video and an audio track whose chunks hold known bytes; `moov_first`
    /// puts the moov box before the media data (fast start).
    fn movie(moov_first: bool, wide: bool) -> (Vec<u8>, Vec<Vec<u8>>) {
        let ftyp = raw(b"ftyp", b"isom\0\0\0\0isomavc1");
        let chunks: Vec<Vec<u8>> = (0..5u8).map(|k| (0..(7 + k as usize * 3)).map(|i| k * 40 + i as u8).collect()).collect();
        let mdat_content: Vec<u8> = chunks.concat();
        let build = |mdat_at: u64| {
            let mut offs = Vec::new();
            let mut o = mdat_at + 8;
            for c in &chunks {
                offs.push(o);
                o += c.len() as u64;
            }
            raw(b"moov", &[raw(b"mvhd", &[0u8; 100]), track(b"vide", &video_entry(), &offs[..3], wide), track(b"soun", &raw(b"mp4a", &[0u8; 28]), &offs[3..], false)].concat())
        };
        let mdat = raw(b"mdat", &mdat_content);
        let file = if moov_first {
            let len = build(0).len() as u64;
            let moov = build(ftyp.len() as u64 + len);
            [ftyp, moov, mdat].concat()
        } else {
            let moov = build(ftyp.len() as u64);
            [ftyp, mdat, moov].concat()
        };
        (file, chunks)
    }

    /// The chunk offsets of all tracks, in file order of the tracks.
    fn offsets(file: &[u8]) -> Vec<u64> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < file.len() {
            let (kind, head, total) = header(file, i).unwrap();
            if &kind == b"moov" {
                fn walk(a: &[Atom], out: &mut Vec<u64>) {
                    for x in a {
                        match &x.kind {
                            b"stco" => (0..u32_at(x.raw(), 4).unwrap() as usize).for_each(|k| out.push(u32_at(x.raw(), 8 + 4 * k).unwrap() as u64)),
                            b"co64" => (0..u32_at(x.raw(), 4).unwrap() as usize).for_each(|k| out.push(u64_at(x.raw(), 8 + 8 * k).unwrap())),
                            _ => walk(x.kids(), out),
                        }
                    }
                }
                walk(&parse(&file[i + head..i + total]).unwrap(), &mut out);
            }
            i += total;
        }
        out
    }

    #[test]
    fn metadata_goes_in_and_chunks_stay_put() {
        let dir = std::env::temp_dir().join(format!("rmb-vr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let metas = [
            Spherical { sphere: Some(Coverage::Full), stereo: StereoLayout::TopBottom },
            Spherical { sphere: Some(Coverage::Half), stereo: StereoLayout::LeftRight },
            Spherical { sphere: Some(Coverage::Full), stereo: StereoLayout::Mono },
            Spherical { sphere: None, stereo: StereoLayout::LeftRight },
        ];
        for (moov_first, wide) in [(true, false), (false, false), (true, true)] {
            let (file, chunks) = movie(moov_first, wide);
            let path = dir.join("m.mp4");
            std::fs::write(&path, &file).unwrap();
            assert_eq!(read(&path).unwrap(), None);
            for meta in metas {
                inject(&path, &meta).unwrap();
                let (got, v1) = read(&path).unwrap().expect("metadata");
                assert_eq!(got, meta);
                assert_eq!(v1, meta.sphere.is_some());
                let data = std::fs::read(&path).unwrap();
                let offs = offsets(&data);
                assert_eq!(offs.len(), chunks.len());
                for (o, c) in offs.iter().zip(&chunks) {
                    assert_eq!(&data[*o as usize..*o as usize + c.len()], &c[..], "moov first {moov_first}, {meta:?}");
                }
                // Injected once: earlier boxes are replaced, not repeated.
                let text = String::from_utf8_lossy(&data);
                assert!(text.matches("st3d").count() == 1 && text.matches("sv3d").count() == meta.sphere.is_some() as usize);
                assert!(text.matches("SphericalVideo xmlns").count() == meta.sphere.is_some() as usize);
            }
            // The sizes of all top-level boxes add up to the file.
            let data = std::fs::read(&path).unwrap();
            let mut i = 0;
            while i < data.len() {
                i += header(&data, i).unwrap().2;
            }
            assert_eq!(i, data.len());
        }
        // Not a movie.
        std::fs::write(dir.join("x.mp4"), raw(b"ftyp", b"isom")).unwrap();
        assert!(inject(&dir.join("x.mp4"), &metas[0]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn overflowing_offsets_become_64_bit() {
        let (file, _) = movie(true, false);
        let start = header(&file, 0).unwrap().2;
        let (_, head, total) = header(&file, start).unwrap();
        let mut moov = parse(&file[start + head..start + total]).unwrap();
        shift_offsets(&mut moov, 0, u32::MAX as i64).unwrap();
        let mut out = Vec::new();
        Atom::new(b"moov", Vec::new(), Body::Kids(moov)).write(&mut out);
        let text = String::from_utf8_lossy(&out);
        assert_eq!(text.matches("co64").count(), 2);
        assert!(!text.contains("stco"));
    }

    #[test]
    fn views_ask_for_metadata() {
        let mut v = View { projection: Projection::Panorama, stereo: StereoMode::OverUnder, ..Default::default() };
        let pano = Spherical { sphere: Some(Coverage::Full), stereo: StereoLayout::TopBottom };
        assert_eq!(Spherical::for_view(&v), Ok(pano));
        assert_eq!(Spherical::for_movie(&v, None), (Some(pano), None));
        assert_eq!(Spherical::for_movie(&v, Some(false)), (None, None));
        v.swap_eyes = true;
        assert!(Spherical::for_view(&v).is_err() && Spherical::for_movie(&v, None).1.is_some());
        v.swap_eyes = false;
        v.projection = Projection::Fisheye;
        v.stereo = StereoMode::Off;
        assert!(Spherical::for_view(&v).is_err());
        assert_eq!(Spherical::for_movie(&v, None), (None, None));
        assert!(Spherical::for_movie(&v, Some(true)).1.is_some());
        v.stereo = StereoMode::Anaglyph;
        assert!(Spherical::for_view(&v).is_err());
        v.stereo = StereoMode::SideBySide;
        assert_eq!(Spherical::for_view(&v), Ok(Spherical { sphere: None, stereo: StereoLayout::LeftRight }));
        assert!(!Spherical::default_on(&v));
    }

    /// A real H.264 movie from ffmpeg (skipped without it): ffprobe must see the projection
    /// and the stereo layout, and the movie must still decode.
    #[test]
    fn ffmpeg_movie_gets_metadata() {
        use std::process::Command;
        let ffmpeg = super::super::ffmpeg_program(None);
        if !super::super::ffmpeg_available(&ffmpeg) {
            eprintln!("no ffmpeg, skipped");
            return;
        }
        // H.264 with the moov box first (fast start), H.265 and ProRes with it last.
        for format in [super::super::VideoFormat::Mp4, super::super::VideoFormat::Hevc, super::super::VideoFormat::ProRes] {
            let path = std::env::temp_dir().join(format!("rmb-vr-movie-{}.{}", std::process::id(), format.extension().unwrap()));
            let (w, h) = (64u32, 64u32);
            let mut sink = super::super::VideoSink::new(&path, format, w, h, 24.0, &ffmpeg, None).unwrap();
            let meta = Spherical { sphere: Some(Coverage::Half), stereo: StereoLayout::TopBottom };
            sink.set_spherical(Some(meta));
            let mut ok = true;
            for i in 0..6 {
                let rgba: Vec<u8> = (0..w * h).flat_map(|p| [(p * 5 + i * 30) as u8, 90, 200, 255]).collect();
                ok &= sink.write_frame(i as usize, &rgba).is_ok();
            }
            let note = match sink.finish() {
                Ok(n) if ok => n,
                // An ffmpeg without this encoder.
                r => {
                    eprintln!("{format:?} not written ({r:?}), skipped");
                    let _ = std::fs::remove_file(&path);
                    continue;
                }
            };
            assert_eq!(note.as_deref(), Some("VR metadata: 180° equirectangular, over-under stereo"));
            assert_eq!(read(&path).unwrap(), Some((meta, true)));
            let probe = ffmpeg.with_file_name("ffprobe");
            if let Ok(out) = Command::new(&probe).args(["-v", "error", "-show_streams"]).arg(&path).output() {
                let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                assert!(text.contains("equirectangular"), "{format:?}: {text}");
                assert!(text.contains("top and bottom") || text.contains("topbottom") || text.contains("top_bottom"), "{format:?}: {text}");
            }
            // Every frame still decodes.
            let out = Command::new(&ffmpeg).args(["-v", "error", "-i"]).arg(&path).args(["-f", "null", "-"]).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{format:?}: {}", String::from_utf8_lossy(&out.stderr));
            let frames = Command::new(&probe).args(["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"]).arg(&path).output();
            if let Ok(f) = frames {
                assert_eq!(String::from_utf8_lossy(&f.stdout).trim().trim_end_matches(','), "6", "{format:?}");
            }
            std::fs::remove_file(&path).unwrap();
        }
    }
}
