// SPDX-License-Identifier: LGPL-2.1-or-later

//! Spherical (VR) metadata in WebM (Matroska) files: `Projection` (equirectangular, with
//! `ProjectionPrivate` holding the bounds of Spherical Video V2's `equi` box) and `StereoMode`
//! in the `Video` element of the video track.
//!
//! The finished file is rewritten: the level 1 elements before the clusters (`SeekHead`,
//! `Tracks`, …) and the `Cues` are parsed, `Tracks` gets the elements, every position that
//! points into the segment (`SeekPosition`, `CueClusterPosition`, `CueCodecState`) moves with
//! the elements after the change, and `CRC-32` elements of changed parents are computed again.
//! Clusters (the media data) are copied unchanged.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::spherical::{Coverage, Spherical, StereoLayout};

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_POSITION: u32 = 0x53AC;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_TYPE: u32 = 0x83;
const VIDEO: u32 = 0xE0;
const STEREO_MODE: u32 = 0x53B8;
const PROJECTION: u32 = 0x7670;
const PROJECTION_TYPE: u32 = 0x7671;
const PROJECTION_PRIVATE: u32 = 0x7672;
const CUES: u32 = 0x1C53_BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_CLUSTER_POSITION: u32 = 0xF1;
const CUE_CODEC_STATE: u32 = 0xEA;
const CRC32: u32 = 0xBF;

/// Elements whose children are parsed (the rest stays raw bytes).
const MASTERS: [u32; 9] = [SEEK_HEAD, SEEK, TRACKS, TRACK_ENTRY, VIDEO, PROJECTION, CUES, CUE_POINT, CUE_TRACK_POSITIONS];
/// Level 1 elements that are read and written again.
const EDITED: [u32; 3] = [SEEK_HEAD, TRACKS, CUES];
/// `StereoMode` values: side by side with the left eye first, top-bottom with the left eye
/// first.
const STEREO_LEFT_RIGHT: u64 = 1;
const STEREO_TOP_BOTTOM: u64 = 3;
/// `ProjectionType` equirectangular.
const EQUIRECTANGULAR: u64 = 1;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Master(u32, Vec<Node>),
    Leaf(u32, Vec<u8>),
}

impl Node {
    fn id(&self) -> u32 {
        match self {
            Node::Master(id, _) | Node::Leaf(id, _) => *id,
        }
    }

    fn kids(&self) -> &[Node] {
        match self {
            Node::Master(_, k) => k,
            Node::Leaf(..) => &[],
        }
    }

    fn kids_mut(&mut self) -> Option<&mut Vec<Node>> {
        match self {
            Node::Master(_, k) => Some(k),
            Node::Leaf(..) => None,
        }
    }

    fn uint(&self) -> Option<u64> {
        match self {
            Node::Leaf(_, b) if b.len() <= 8 => Some(b.iter().fold(0u64, |a, &x| a << 8 | x as u64)),
            _ => None,
        }
    }

    fn child(&self, id: u32) -> Option<&Node> {
        self.kids().iter().find(|k| k.id() == id)
    }

    fn write(&self, out: &mut Vec<u8>) {
        write_id(self.id(), out);
        match self {
            Node::Leaf(_, b) => {
                write_size(b.len() as u64, out);
                out.extend_from_slice(b);
            }
            Node::Master(_, kids) => {
                let mut body = Vec::new();
                for (i, k) in kids.iter().enumerate() {
                    // A CRC-32 first child covers the rest of the parent's data.
                    if i == 0 && k.id() == CRC32 {
                        let mut rest = Vec::new();
                        kids[1..].iter().for_each(|k| k.write(&mut rest));
                        Node::Leaf(CRC32, crc32(&rest).to_le_bytes().to_vec()).write(&mut body);
                        body.extend(rest);
                        break;
                    }
                    k.write(&mut body);
                }
                write_size(body.len() as u64, out);
                out.extend(body);
            }
        }
    }
}

fn uint_leaf(id: u32, v: u64) -> Node {
    let bytes = v.to_be_bytes();
    let skip = bytes.iter().take(7).take_while(|b| **b == 0).count();
    Node::Leaf(id, bytes[skip..].to_vec())
}

/// CRC-32 (IEEE, as zlib).
fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// An element ID at `b[0..]` (with its length marker) and its length.
fn read_id(b: &[u8]) -> Option<(u32, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || b.len() < len {
        return None;
    }
    Some((b[..len].iter().fold(0u32, |a, &x| a << 8 | x as u32), len))
}

/// An element size at `b[0..]`: value (None: unknown size) and length.
fn read_size(b: &[u8]) -> Option<(Option<u64>, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || b.len() < len {
        return None;
    }
    let mut v = (first as u64) & (0xFF >> len);
    for &x in &b[1..len] {
        v = v << 8 | x as u64;
    }
    let unknown = v == (1u64 << (7 * len)) - 1;
    Some(((!unknown).then_some(v), len))
}

fn write_id(id: u32, out: &mut Vec<u8>) {
    let bytes = id.to_be_bytes();
    let skip = bytes.iter().take(3).take_while(|b| **b == 0).count();
    out.extend_from_slice(&bytes[skip..]);
}

/// The shortest size encoding (never the all-ones "unknown" pattern).
fn write_size(n: u64, out: &mut Vec<u8>) {
    let len = (1..=8).find(|&l| n < (1u64 << (7 * l)) - 1).unwrap_or(8);
    write_size_len(n, len, out);
}

fn write_size_len(n: u64, len: usize, out: &mut Vec<u8>) {
    let v = n | 1u64 << (7 * len);
    out.extend_from_slice(&v.to_be_bytes()[8 - len..]);
}

fn parse(b: &[u8]) -> Result<Vec<Node>, String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < b.len() {
        let (id, il) = read_id(&b[pos..]).ok_or("bad element id")?;
        let (size, sl) = read_size(&b[pos + il..]).ok_or("bad element size")?;
        let size = size.ok_or("element of unknown size")? as usize;
        let start = pos + il + sl;
        let body = b.get(start..start + size).ok_or("element runs past its parent")?;
        out.push(if MASTERS.contains(&id) { Node::Master(id, parse(body)?) } else { Node::Leaf(id, body.to_vec()) });
        pos = start + size;
    }
    Ok(out)
}

/// A level 1 element of the segment: where it starts (relative to the segment data), its
/// length with the header, and its parsed form when it is one of [`EDITED`].
struct Part {
    id: u32,
    start: u64,
    len: u64,
    node: Option<Node>,
}

/// The segment of the file: offset of its data, its data size, and its level 1 elements.
fn segment(f: &mut std::fs::File) -> Result<(u64, u64, Vec<Part>), String> {
    let file_len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut head = [0u8; 12];
    let mut header_at = |f: &mut std::fs::File, pos: u64| -> Result<(u32, usize, Option<u64>, usize), String> {
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let n = f.read(&mut head).map_err(|e| e.to_string())?;
        let (id, il) = read_id(&head[..n]).ok_or("bad element id")?;
        let (size, sl) = read_size(&head[il..n]).ok_or("bad element size")?;
        Ok((id, il, size, sl))
    };
    let (id, il, size, sl) = header_at(f, 0)?;
    if id != EBML {
        return Err("not a Matroska / WebM file".into());
    }
    let mut pos = (il + sl) as u64 + size.ok_or("bad EBML header")?;
    let (id, il, size, sl) = header_at(f, pos)?;
    if id != SEGMENT {
        return Err("no segment after the EBML header".into());
    }
    let data = pos + (il + sl) as u64;
    let end = size.map_or(file_len, |s| data + s);
    let mut parts = Vec::new();
    pos = data;
    while pos < end {
        let (id, il, size, sl) = header_at(f, pos)?;
        let size = size.ok_or("level 1 element of unknown size (a live stream?)")?;
        let len = (il + sl) as u64 + size;
        let node = if EDITED.contains(&id) {
            let mut raw = vec![0u8; len as usize];
            f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
            f.read_exact(&mut raw).map_err(|e| e.to_string())?;
            parse(&raw)?.pop()
        } else {
            None
        };
        parts.push(Part { id, start: pos - data, len, node });
        pos += len;
    }
    if pos != end {
        return Err("the segment's elements overrun it".into());
    }
    Ok((data, end - data, parts))
}

/// The `Video` element of the first video track.
fn video_mut(tracks: &mut Node) -> Option<&mut Node> {
    let entry = tracks.kids_mut()?.iter_mut().find(|e| e.id() == TRACK_ENTRY && e.child(TRACK_TYPE).and_then(Node::uint) == Some(1))?;
    entry.kids_mut()?.iter_mut().find(|k| k.id() == VIDEO)
}

/// `Video` with the metadata (earlier projection and stereo elements replaced).
fn set_video(video: &mut Node, meta: &Spherical) {
    let Some(kids) = video.kids_mut() else { return };
    kids.retain(|k| k.id() != STEREO_MODE && k.id() != PROJECTION);
    match meta.stereo {
        StereoLayout::Mono => {}
        StereoLayout::LeftRight => kids.push(uint_leaf(STEREO_MODE, STEREO_LEFT_RIGHT)),
        StereoLayout::TopBottom => kids.push(uint_leaf(STEREO_MODE, STEREO_TOP_BOTTOM)),
    }
    if let Some(cov) = meta.sphere {
        // Version and flags, then the bounds top, bottom, left, right as in `equi`.
        let side: u32 = if cov == Coverage::Half { 0x4000_0000 } else { 0 };
        let private: Vec<u8> = [0u32, 0, 0, side, side].iter().flat_map(|v| v.to_be_bytes()).collect();
        kids.push(Node::Master(PROJECTION, vec![uint_leaf(PROJECTION_TYPE, EQUIRECTANGULAR), Node::Leaf(PROJECTION_PRIVATE, private)]));
    }
}

/// Moves every segment position in `node` by `map` (old start of a level 1 element → new).
fn remap(node: &mut Node, map: &impl Fn(u64) -> u64) {
    if let Node::Leaf(id, _) = *node {
        if matches!(id, SEEK_POSITION | CUE_CLUSTER_POSITION | CUE_CODEC_STATE)
            && let Some(v) = node.uint()
            && (v > 0 || id != CUE_CODEC_STATE)
        {
            *node = uint_leaf(id, map(v));
        }
        return;
    }
    if let Some(kids) = node.kids_mut() {
        kids.iter_mut().for_each(|k| remap(k, map));
    }
}

/// Writes the metadata into the WebM / Matroska file at `path` (replacing metadata written
/// before).
pub fn inject(path: &Path, meta: &Spherical) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut f = std::fs::File::open(path).map_err(err)?;
    let (data, _, mut parts) = segment(&mut f)?;
    let tracks = parts.iter_mut().find(|p| p.id == TRACKS).and_then(|p| p.node.as_mut()).ok_or("no tracks")?;
    set_video(video_mut(tracks).ok_or("no video track")?, meta);
    // New lengths, then positions, until they settle (a position may need another byte).
    let old: Vec<(u64, Option<Node>)> = parts.iter().map(|p| (p.start, p.node.clone())).collect();
    let mut encoded: Vec<Option<Vec<u8>>> = vec![None; parts.len()];
    let mut starts: Vec<u64> = parts.iter().map(|p| p.start).collect();
    for round in 0..8 {
        let map = |v: u64| match old.binary_search_by_key(&v, |o| o.0) {
            Ok(i) => starts[i],
            // Not the start of an element: moves with the element it lies in.
            Err(i) => (v as i64 + starts[i.saturating_sub(1)] as i64 - old[i.saturating_sub(1)].0 as i64).max(0) as u64,
        };
        let mut next = Vec::with_capacity(parts.len());
        let mut lens = Vec::with_capacity(parts.len());
        for p in &parts {
            if let Some(n) = &p.node {
                let mut n = n.clone();
                remap(&mut n, &map);
                let mut out = Vec::new();
                n.write(&mut out);
                lens.push(out.len() as u64);
                next.push(Some(out));
            } else {
                lens.push(p.len);
                next.push(None);
            }
        }
        let new_starts: Vec<u64> = lens.iter().scan(0u64, |s, l| {
            let at = *s;
            *s += l;
            Some(at)
        }).collect();
        encoded = next;
        if new_starts == starts && round > 0 {
            break;
        }
        if round == 7 {
            return Err("element positions did not settle".into());
        }
        starts = new_starts;
    }
    let total: u64 = parts.iter().zip(&encoded).map(|(p, e)| e.as_ref().map_or(p.len, |e| e.len() as u64)).sum();
    // The segment's header: its ID and the new size in eight bytes.
    let mut seg_head = Vec::new();
    write_id(SEGMENT, &mut seg_head);
    write_size_len(total, 8, &mut seg_head);
    let seg_start = {
        let mut probe = [0u8; 12];
        f.seek(SeekFrom::Start(0)).map_err(err)?;
        let n = f.read(&mut probe).map_err(err)?;
        let (_, il) = read_id(&probe[..n]).ok_or("bad header")?;
        let (size, sl) = read_size(&probe[il..n]).ok_or("bad header")?;
        (il + sl) as u64 + size.unwrap_or(0)
    };
    let tmp = path.with_extension(format!("{}.vrmeta", path.extension().and_then(|e| e.to_str()).unwrap_or("tmp")));
    let res = (|| -> std::io::Result<()> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        f.seek(SeekFrom::Start(0))?;
        std::io::copy(&mut (&mut f).take(seg_start), &mut w)?;
        w.write_all(&seg_head)?;
        for (p, e) in parts.iter_mut().zip(&encoded) {
            match e {
                Some(bytes) => w.write_all(bytes)?,
                None => {
                    f.seek(SeekFrom::Start(data + p.start))?;
                    std::io::copy(&mut (&mut f).take(p.len), &mut w)?;
                }
            }
        }
        w.into_inner().map_err(|e| e.into_error())?.sync_all()
    })();
    drop(f);
    if let Err(e) = res.and_then(|_| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(e));
    }
    Ok(())
}

/// The metadata of the file's video track (None: neither a projection nor a stereo mode).
pub fn read(path: &Path) -> Result<Option<Spherical>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (_, _, mut parts) = segment(&mut f)?;
    let tracks = parts.iter_mut().find(|p| p.id == TRACKS).and_then(|p| p.node.as_mut()).ok_or("no tracks")?;
    let video = video_mut(tracks).ok_or("no video track")?;
    let stereo = match video.child(STEREO_MODE).and_then(Node::uint) {
        Some(STEREO_LEFT_RIGHT) => StereoLayout::LeftRight,
        Some(STEREO_TOP_BOTTOM) => StereoLayout::TopBottom,
        _ => StereoLayout::Mono,
    };
    let sphere = video.child(PROJECTION).filter(|p| p.child(PROJECTION_TYPE).and_then(Node::uint) == Some(EQUIRECTANGULAR)).map(|p| {
        let half = matches!(p.child(PROJECTION_PRIVATE), Some(Node::Leaf(_, b)) if b.len() == 20 && b[12..16] != [0; 4]);
        if half { Coverage::Half } else { Coverage::Full }
    });
    Ok((sphere.is_some() || stereo != StereoLayout::Mono).then_some(Spherical { sphere, stereo }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ids_round_trip() {
        for n in [0u64, 1, 126, 127, 128, 16382, 16383, 1 << 40] {
            let mut out = Vec::new();
            write_size(n, &mut out);
            assert_eq!(read_size(&out), Some((Some(n), out.len())), "{n}");
        }
        for id in [EBML, SEGMENT, TRACK_ENTRY, STEREO_MODE, CUE_CLUSTER_POSITION] {
            let mut out = Vec::new();
            write_id(id, &mut out);
            assert_eq!(read_id(&out), Some((id, out.len())));
        }
        assert_eq!(read_size(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]), Some((None, 8)));
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    /// A real VP9 WebM from ffmpeg (skipped without it or its VP9 encoder): ffprobe must see
    /// the projection and the stereo layout, and every frame must still decode.
    #[test]
    fn ffmpeg_webm_gets_metadata() {
        use std::process::Command;
        let ffmpeg = super::super::ffmpeg_program(None);
        if !super::super::ffmpeg_available(&ffmpeg) {
            eprintln!("no ffmpeg, skipped");
            return;
        }
        let format = super::super::VideoFormat::WebM;
        for meta in [Spherical { sphere: Some(Coverage::Half), stereo: StereoLayout::TopBottom }, Spherical { sphere: Some(Coverage::Full), stereo: StereoLayout::Mono }, Spherical { sphere: None, stereo: StereoLayout::LeftRight }] {
            let path = std::env::temp_dir().join(format!("rmb-vr-webm-{}-{:?}.webm", std::process::id(), meta.stereo));
            let (w, h) = (64u32, 64u32);
            let mut sink = super::super::VideoSink::new(&path, format, w, h, 24.0, &ffmpeg, None).unwrap();
            sink.set_spherical(Some(meta));
            let mut ok = true;
            for i in 0..6 {
                let rgba: Vec<u8> = (0..w * h).flat_map(|p| [(p * 5 + i * 30) as u8, 90, 200, 255]).collect();
                ok &= sink.write_frame(i as usize, &rgba).is_ok();
            }
            let note = match sink.finish() {
                Ok(n) if ok => n,
                r => {
                    eprintln!("WebM not written ({r:?}), skipped");
                    let _ = std::fs::remove_file(&path);
                    return;
                }
            };
            assert_eq!(note, Some(format!("VR metadata: {}", meta.describe())));
            assert_eq!(read(&path).unwrap(), Some(meta));
            // Writing again replaces the elements.
            inject(&path, &meta).unwrap();
            assert_eq!(read(&path).unwrap(), Some(meta));
            let probe = ffmpeg.with_file_name("ffprobe");
            if let Ok(out) = Command::new(&probe).args(["-v", "error", "-show_streams"]).arg(&path).output() {
                let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                assert_eq!(text.contains("equirectangular"), meta.sphere.is_some(), "{text}");
                let stereo = match meta.stereo {
                    StereoLayout::Mono => None,
                    StereoLayout::TopBottom => Some("top and bottom"),
                    StereoLayout::LeftRight => Some("side by side"),
                };
                if let Some(s) = stereo {
                    assert!(text.contains(s), "{s}: {text}");
                }
            }
            // Every frame still decodes, and seeking by the cues still works.
            let out = Command::new(&ffmpeg).args(["-v", "error", "-i"]).arg(&path).args(["-f", "null", "-"]).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            let frames = Command::new(&probe).args(["-v", "error", "-count_frames", "-select_streams", "v:0", "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"]).arg(&path).output();
            if let Ok(fr) = frames {
                assert_eq!(String::from_utf8_lossy(&fr.stdout).trim().trim_end_matches(','), "6");
            }
            let seek = Command::new(&ffmpeg).args(["-v", "error", "-ss", "0.1", "-i"]).arg(&path).args(["-frames:v", "1", "-f", "null", "-"]).output().unwrap();
            assert!(seek.status.success() && seek.stderr.is_empty(), "{}", String::from_utf8_lossy(&seek.stderr));
            std::fs::remove_file(&path).unwrap();
        }
    }
}
