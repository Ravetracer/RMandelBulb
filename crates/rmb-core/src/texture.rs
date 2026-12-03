// SPDX-License-Identifier: LGPL-2.1-or-later

//! Texture layers of a material: images (or a solid color) put on the surface by a projection,
//! blended over the gradient colors with a blend mode, optionally through a mask: an image or a
//! procedural one (noise, color value, orbit trap, height, facing, crevices, edges). A layer
//! can also bump the surface normal, add emission, or blend in a whole material (color, shine,
//! roughness, glow, black-body heat). Mirrored in march.wgsl (`apply_layers`, `bump_layers`).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::maps::Map;
use crate::math::{V3, v3};

/// Layers per material (the GPU reserves this many).
pub const MAX_LAYERS: usize = 4;

/// How the image is projected onto the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mapping {
    /// Three planar projections blended by the surface normal (no seams; good for fractals).
    #[default]
    Triplanar,
    PlanarXY,
    PlanarXZ,
    PlanarYZ,
    /// Longitude and latitude around the center.
    Spherical,
    /// Around the z axis, height along z.
    Cylindrical,
    /// By the fractal's color value and orbit trap (like Mandelbulb3D's orbit color maps).
    Orbit,
}

impl Mapping {
    pub const ALL: [Mapping; 7] = [Mapping::Triplanar, Mapping::PlanarXY, Mapping::PlanarXZ, Mapping::PlanarYZ, Mapping::Spherical, Mapping::Cylindrical, Mapping::Orbit];

    pub fn label(self) -> &'static str {
        match self {
            Mapping::Triplanar => "Triplanar",
            Mapping::PlanarXY => "Planar XY",
            Mapping::PlanarXZ => "Planar XZ",
            Mapping::PlanarYZ => "Planar YZ",
            Mapping::Spherical => "Spherical",
            Mapping::Cylindrical => "Cylindrical",
            Mapping::Orbit => "Orbit",
        }
    }

    pub fn index(self) -> u32 {
        self as u32
    }
}

/// Coordinates the projection works in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Space {
    /// The object's own coordinates: the texture moves and turns with the object.
    #[default]
    Object,
    World,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Add,
    Subtract,
    Darken,
    Lighten,
    Difference,
    /// The layer's hue and saturation with the brightness below.
    Color,
}

impl BlendMode {
    pub const ALL: [BlendMode; 11] = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::Add,
        BlendMode::Subtract,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::Difference,
        BlendMode::Color,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Multiply => "Multiply",
            BlendMode::Screen => "Screen",
            BlendMode::Overlay => "Overlay",
            BlendMode::SoftLight => "Soft light",
            BlendMode::Add => "Add",
            BlendMode::Subtract => "Subtract",
            BlendMode::Darken => "Darken",
            BlendMode::Lighten => "Lighten",
            BlendMode::Difference => "Difference",
            BlendMode::Color => "Color",
        }
    }

    pub fn index(self) -> u32 {
        self as u32
    }
}

/// What a layer changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Target {
    /// The surface color.
    #[default]
    Color,
    /// The surface relief: the brightness is a height that bends the normal.
    Bump,
    /// Glow: bright parts emit light (adds to the gradient's emission).
    Emission,
    /// Shine: the brightness scales the highlights (white: unchanged, black: none).
    Specular,
    /// Roughness: the brightness replaces the surface roughness (dull highlights, softer
    /// diffuse light where bright).
    Roughness,
    /// Normal map: tangent-space normals (red right, green up, blue out) bend the surface.
    Normal,
    /// Another material: color, shine (highlights and reflections), roughness (highlights and
    /// the blur of reflections) and glow all blend in by the opacity.
    Material,
}

/// Where a layer is drawn: its opacity per point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MaskKind {
    /// The brightness of the mask image (none: everywhere).
    #[default]
    Image,
    /// Patches of 3D noise of `mask_scale` size (warped by `mask_warp`).
    Noise,
    /// Bands of the color value (`mask_scale` color value units per band).
    Value,
    /// The orbit trap (near the trap: 0, `mask_scale` and beyond: 1).
    Trap,
    /// Height along `mask_dir` (over `mask_scale` units around the origin of the layer space).
    Height,
    /// Parts facing `mask_dir` (up-facing parts for snow, dust, moss).
    Facing,
    /// Crevices and hollows: how enclosed the surface is within `mask_scale` (distance probes
    /// along the normal).
    Crevices,
    /// Edges: convex parts (curvature over `mask_scale`, distance probes around the point).
    Edges,
    /// Aging mix: crevices, facing, edges and noise weighed by `mix` (moss in hollows, snow on
    /// top, worn edges); probes over `mask_scale`, noise patches of `mix_noise_size`.
    Mix,
}

impl MaskKind {
    pub const ALL: [MaskKind; 9] = [MaskKind::Image, MaskKind::Noise, MaskKind::Value, MaskKind::Trap, MaskKind::Height, MaskKind::Facing, MaskKind::Crevices, MaskKind::Edges, MaskKind::Mix];

    pub fn label(self) -> &'static str {
        match self {
            MaskKind::Image => "Image",
            MaskKind::Noise => "Noise",
            MaskKind::Value => "Color value",
            MaskKind::Trap => "Orbit trap",
            MaskKind::Height => "Height",
            MaskKind::Facing => "Facing",
            MaskKind::Crevices => "Crevices",
            MaskKind::Edges => "Edges",
            MaskKind::Mix => "Aging mix",
        }
    }

    pub fn index(self) -> u32 {
        self as u32
    }

    /// The mask can need distance probes at the hit (crevices, edges, mix).
    pub fn probes(self) -> bool {
        matches!(self, MaskKind::Crevices | MaskKind::Edges | MaskKind::Mix)
    }
}

/// Raw probe values of a layer: crevices, edges (see [`probe_value`]).
pub type Probe = [f64; 2];

impl Target {
    pub const ALL: [Target; 7] = [Target::Color, Target::Material, Target::Bump, Target::Normal, Target::Emission, Target::Specular, Target::Roughness];

    pub fn label(self) -> &'static str {
        match self {
            Target::Color => "Color",
            Target::Bump => "Bump",
            Target::Emission => "Emission",
            Target::Specular => "Specular",
            Target::Roughness => "Roughness",
            Target::Normal => "Normal map",
            Target::Material => "Material",
        }
    }

    /// The layer bends the normal (bump or normal map).
    pub fn bends(self) -> bool {
        matches!(self, Target::Bump | Target::Normal)
    }

    pub fn index(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureLayer {
    pub enabled: bool,
    /// Image file (path, or name in the map folders, or a Mandelbulb3D map number). Empty: the
    /// solid `color`.
    pub image: String,
    pub color: [f32; 3],
    /// Image whose brightness is the layer's opacity per point (empty: none).
    pub mask: String,
    pub mask_invert: bool,
    /// Sharpens (> 1) or softens (< 1) the mask around its middle gray.
    pub mask_contrast: f64,
    pub mapping: Mapping,
    pub space: Space,
    /// Image tiles per unit (spherical, cylindrical, orbit: repetitions).
    pub scale: f64,
    pub offset: [f64; 3],
    /// Degrees around x, y, z.
    pub rotation: [f64; 3],
    pub blend: BlendMode,
    pub opacity: f64,
    pub target: Target,
    /// Bump: height per brightness step of one texel; emission: brightness of the glow;
    /// normal map: how far its normals bend the surface (1: as drawn).
    pub strength: f64,
    /// The image's alpha channel (if it has one) multiplies the opacity.
    pub use_alpha: bool,
    /// Animations: the offset moves this far per second (texture scrolling).
    pub drift: [f64; 3],
    /// Procedural mask (Image: the `mask` image).
    pub mask_kind: MaskKind,
    /// Size of the procedural mask: noise patches, value bands, trap reach, height range,
    /// probe reach (layer space units).
    pub mask_scale: f64,
    /// Share of the surface the procedural mask covers (0: none, 1: all); animate it to let
    /// rust grow or heat spread.
    pub mask_level: f64,
    /// Width of the mask's edge (0: hard, 1: very soft).
    pub mask_softness: f64,
    /// Noise: how much the noise bends itself (streaks, swirls; 0 = plain patches).
    pub mask_warp: f64,
    /// Height and facing masks: the direction (layer space; z is up).
    pub mask_dir: [f64; 3],
    /// Material layers: factor of the highlights and reflections (0: dull, 1: unchanged).
    pub shine: f64,
    /// Material layers: roughness of the highlights and blur of the reflections (0..1).
    pub roughness: f64,
    /// Material layers: the layer's color shines by itself with this strength.
    pub glow: f64,
    /// Aging mix: weights of crevices, facing (`mask_dir`), edges and noise; negative weights
    /// avoid that part (-1..1 each).
    pub mix: [f64; 4],
    /// Aging mix: size of the noise patches.
    pub mix_noise_size: f64,
    /// Material layers: heat glow in degrees Celsius (0 = off; from about 500 the metal glows
    /// dark red, 1000 orange, 1500 yellow-white): replaces the color by the black-body color
    /// and adds its glow.
    pub temperature: f64,
}

impl TextureLayer {
    /// Which distance probes the layer's mask needs: crevices, edges (never for bumps and
    /// normal maps).
    pub fn probe_needs(&self) -> [bool; 2] {
        if self.target.bends() {
            return [false; 2];
        }
        match self.mask_kind {
            MaskKind::Crevices => [true, false],
            MaskKind::Edges => [false, true],
            MaskKind::Mix => [self.mix[0] != 0.0, self.mix[2] != 0.0],
            _ => [false; 2],
        }
    }
}

impl Default for TextureLayer {
    fn default() -> Self {
        TextureLayer {
            enabled: true,
            image: String::new(),
            color: [1.0, 1.0, 1.0],
            mask: String::new(),
            mask_invert: false,
            mask_contrast: 1.0,
            mapping: Mapping::Triplanar,
            space: Space::Object,
            scale: 1.0,
            offset: [0.0; 3],
            rotation: [0.0; 3],
            blend: BlendMode::Normal,
            opacity: 1.0,
            target: Target::Color,
            strength: 4.0,
            use_alpha: true,
            drift: [0.0; 3],
            mask_kind: MaskKind::Image,
            mask_scale: 0.25,
            mask_level: 0.5,
            mask_softness: 0.2,
            mask_warp: 0.0,
            mask_dir: [0.0, 0.0, 1.0],
            shine: 1.0,
            roughness: 0.5,
            glow: 0.0,
            temperature: 0.0,
            mix: [1.0, 0.0, 0.0, 0.5],
            mix_noise_size: 0.3,
        }
    }
}

/// Ready-made aging layers: material layers with an aging mix mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aging {
    Moss,
    Rust,
    Dust,
    Frost,
    Snow,
    WornEdges,
}

impl Aging {
    pub const ALL: [Aging; 6] = [Aging::Moss, Aging::Rust, Aging::Dust, Aging::Frost, Aging::Snow, Aging::WornEdges];

    pub fn label(self) -> &'static str {
        match self {
            Aging::Moss => "Moss",
            Aging::Rust => "Rust",
            Aging::Dust => "Dust",
            Aging::Frost => "Frost",
            Aging::Snow => "Snow",
            Aging::WornEdges => "Worn edges",
        }
    }

    /// Where the layer settles (hover text).
    pub fn description(self) -> &'static str {
        match self {
            Aging::Moss => "Dull green in hollows and on up-facing parts, in patches",
            Aging::Rust => "Dull brown-orange in crevices and patches, not on the edges",
            Aging::Dust => "A dull gray-beige film on up-facing parts and in hollows",
            Aging::Frost => "Icy white crystals on edges and ridges, in patches",
            Aging::Snow => "White on up-facing parts, a little broken up",
            Aging::WornEdges => "Bright bare metal where the edges are worn",
        }
    }

    /// The layer (a Material layer in world space, Z up; Mask level is the amount).
    pub fn layer(self) -> TextureLayer {
        let (color, shine, roughness, mix, level, softness) = match self {
            Aging::Moss => ([0.2, 0.34, 0.1], 0.0, 1.0, [0.6, 0.6, 0.0, 0.5], 0.45, 0.4),
            Aging::Rust => ([0.45, 0.17, 0.05], 0.1, 0.9, [0.7, 0.0, -0.3, 0.6], 0.5, 0.3),
            Aging::Dust => ([0.55, 0.5, 0.42], 0.2, 0.95, [0.3, 1.0, 0.0, 0.2], 0.5, 0.6),
            Aging::Frost => ([0.85, 0.9, 0.95], 0.6, 0.4, [0.0, 0.0, 0.7, 0.5], 0.45, 0.3),
            Aging::Snow => ([0.95, 0.96, 0.98], 0.5, 0.7, [0.2, 1.0, 0.0, 0.25], 0.42, 0.15),
            Aging::WornEdges => ([0.75, 0.75, 0.78], 1.5, 0.15, [0.0, 0.0, 1.0, 0.3], 0.35, 0.3),
        };
        TextureLayer {
            target: Target::Material,
            space: Space::World,
            mask_kind: MaskKind::Mix,
            mask_scale: 0.1,
            mask_level: level,
            mask_softness: softness,
            mask_dir: [0.0, 0.0, 1.0],
            mix,
            mix_noise_size: 0.25,
            color,
            shine,
            roughness,
            ..TextureLayer::default()
        }
    }
}

/// A layer prepared for shading: its images and rotation.
#[derive(Clone)]
pub struct Prepared {
    pub layer: TextureLayer,
    pub image: Option<Arc<Map>>,
    pub mask: Option<Arc<Map>>,
    /// Rotation applied to the coordinates (rows).
    pub rot: [[f64; 3]; 3],
}

/// The enabled layers of a list that can be drawn (an image layer whose file is missing is
/// left out), at most [`MAX_LAYERS`].
pub fn prepare(layers: &[TextureLayer]) -> Vec<Prepared> {
    layers
        .iter()
        .filter(|l| l.enabled)
        .filter_map(|l| {
            let image = crate::maps::get_any(&l.image);
            if image.is_none() && !l.image.trim().is_empty() {
                return None;
            }
            let mut layer = l.clone();
            let mut image = image;
            if layer.target == Target::Material && layer.temperature > 0.0 {
                // Heat: the black-body color, no image, plus its glow.
                let (color, glow) = blackbody(layer.temperature);
                layer.color = color.map(|v| v as f32);
                layer.glow += glow;
                image = None;
            }
            let mask = if layer.mask_kind == MaskKind::Image { crate::maps::get_any(&layer.mask) } else { None };
            Some(Prepared { rot: crate::maps::rotation_matrix(layer.rotation), layer, image, mask })
        })
        .take(MAX_LAYERS)
        .collect()
}

/// Where a layer is evaluated.
#[derive(Clone, Copy, Debug)]
pub struct Coord {
    /// Position in the material's object coordinates (world for the main fractal).
    pub obj: V3,
    pub world: V3,
    /// Surface normal in object and world coordinates (zero: unknown).
    pub n_obj: V3,
    pub n_world: V3,
    /// Orbit mapping: color value and orbit trap value.
    pub value: f64,
    pub trap: f64,
    /// Raw values of the probe masks (crevices, edges) per prepared layer, from
    /// [`probe_points`] (0 where the layer has none or the normal is unknown).
    pub probe: [Probe; MAX_LAYERS],
}

/// Black-body color (linear, brightest channel 1) and glow strength of a surface at
/// `celsius` degrees: Planck's law over the visible range, through the spectral RGB fit.
pub fn blackbody(celsius: f64) -> ([f64; 3], f64) {
    let rgb = |t_c: f64| {
        let t = t_c + 273.15;
        let mut acc = [0.0; 3];
        for i in 0..64 {
            let l = 380.0 + (i as f64 + 0.5) * 340.0 / 64.0;
            let m = l * 1e-9;
            // Planck (constant factors dropped: only ratios matter).
            let b = 1.0 / (m.powi(5) * ((1.438_776_9e-2 / (m * t)).exp() - 1.0));
            let s = crate::spectrum::spectral_rgb(l);
            for k in 0..3 {
                acc[k] += b * s[k];
            }
        }
        acc
    };
    let c = rgb(celsius.max(1.0));
    let max = c[0].max(c[1]).max(c[2]);
    if max.is_nan() || max <= 0.0 {
        return ([0.0; 3], 0.0);
    }
    let reference = rgb(1000.0);
    let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    // Brightness grows steeply with the heat; compressed so the range stays usable.
    let glow = 2.0 * (lum(c) / lum(reference)).powf(0.4);
    (c.map(|v| v / max), glow)
}

/// Probe points of a probe mask around the surface point `p` with unit normal `n`, in the
/// order the distances are summed by [`probe_value`] (four of them).
pub fn probe_points(kind: MaskKind, p: V3, n: V3, h: f64) -> [V3; 4] {
    match kind {
        MaskKind::Edges => {
            // A tetrahedron of radius h around the point h above the surface.
            let c = p + n * h;
            let k = h / 3f64.sqrt();
            [v3(k, k, k), v3(k, -k, -k), v3(-k, k, -k), v3(-k, -k, k)].map(|o| c + o)
        }
        _ => [1.0, 2.0, 3.0, 4.0].map(|i| p + n * (h * i * 0.25)),
    }
}

/// Raw mask value (0..1) from the distances at the probe points: crevices: how much nearer
/// the surroundings are than open space would be; edges: 0.5 + curvature × reach (flat 0.5,
/// convex above, hollow below).
pub fn probe_value(kind: MaskKind, d: [f64; 4], h: f64) -> f64 {
    match kind {
        MaskKind::Edges => {
            let sum = d[0] + d[1] + d[2] + d[3];
            (0.5 + (sum - 4.0 * h) * 0.75 / h).clamp(0.0, 1.0)
        }
        _ => {
            let mut occ = 0.0;
            for (i, di) in d.iter().enumerate() {
                let t = h * (i as f64 + 1.0) * 0.25;
                occ += ((t - di) / t).clamp(0.0, 1.0) * 0.25;
            }
            occ
        }
    }
}

/// Smooth noise of the noise mask (0..1, spread to about the full range) at `q`.
fn mask_noise(q: V3, warp: f64) -> f64 {
    let vn = crate::render::value_noise;
    let mut p = [q.x, q.y, q.z];
    if warp > 0.0 {
        let w = [vn([p[0] + 5.2, p[1] + 1.3, p[2] + 2.8]), vn([p[0] + 1.7, p[1] + 9.2, p[2] + 4.1]), vn([p[0] + 8.3, p[1] + 2.8, p[2] + 6.5])];
        p = [0, 1, 2].map(|k| p[k] + (w[k] * 2.0 - 1.0) * warp);
    }
    let n = (vn(p) * 4.0 + vn(p.map(|v| v * 2.03)) * 2.0 + vn(p.map(|v| v * 4.01))) / 7.0;
    ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 1.0)
}

/// The procedural mask of layer `p` (1 for image masks: those are part of the opacity in
/// `layer_at`) at `q` with normal `n` (layer space; zero: unknown), with the raw probe value.
pub fn procedural_mask(p: &Prepared, q: V3, n: V3, value: f64, trap: f64, probe: Probe) -> f64 {
    let l = &p.layer;
    let s = l.mask_scale.abs().max(1e-9);
    let dir = v3(l.mask_dir[0], l.mask_dir[1], l.mask_dir[2]);
    let dir = if dir.length() > 1e-12 { dir.normalize() } else { v3(0.0, 0.0, 1.0) };
    let r = match l.mask_kind {
        MaskKind::Image => return 1.0,
        MaskKind::Noise => {
            let d = rotate(&p.rot, q) * (1.0 / s) + v3(l.offset[0], l.offset[1], l.offset[2]);
            mask_noise(d, l.mask_warp)
        }
        MaskKind::Value => (value / s).rem_euclid(1.0),
        MaskKind::Trap => (trap.max(0.0).sqrt() / s).clamp(0.0, 1.0),
        MaskKind::Height => (0.5 + q.dot(dir) / s).clamp(0.0, 1.0),
        MaskKind::Facing => {
            let len = n.length();
            if len > 1e-12 { 0.5 + 0.5 * n.dot(dir) / len } else { 0.5 }
        }
        MaskKind::Crevices => probe[0],
        MaskKind::Edges => probe[1],
        MaskKind::Mix => {
            // Each part from -1 to 1, weighed; 0.5 where the weighted parts balance.
            let facing = if n.length() > 1e-12 { n.dot(dir) / n.length() } else { 0.0 };
            let ns = l.mix_noise_size.abs().max(1e-9);
            let noise = mask_noise(rotate(&p.rot, q) * (1.0 / ns) + v3(l.offset[0], l.offset[1], l.offset[2]), l.mask_warp);
            let parts = [probe[0] * 2.0 - 1.0, facing, probe[1] * 2.0 - 1.0, noise * 2.0 - 1.0];
            let w = l.mix.map(|w| w.clamp(-1.0, 1.0));
            let total: f64 = w.iter().map(|w| w.abs()).sum();
            if total < 1e-9 { 0.5 } else { 0.5 + 0.5 * (0..4).map(|k| w[k] * parts[k]).sum::<f64>() / total }
        }
    };
    let level = l.mask_level.clamp(0.0, 1.0);
    let w = l.mask_softness.clamp(0.0, 1.0) * 0.5;
    let t = (1.0 + w) - level * (1.0 + 2.0 * w);
    // Level 0 covers nothing and level 1 everything, also at the ends of the range.
    let m = if level <= 0.0 || level >= 1.0 {
        level
    } else if w < 1e-6 {
        if r > t { 1.0 } else { 0.0 }
    } else {
        let x = ((r - (t - w)) / (2.0 * w)).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    if l.mask_invert { 1.0 - m } else { m }
}

pub fn rotate(m: &[[f64; 3]; 3], v: V3) -> V3 {
    v3(m[0][0] * v.x + m[0][1] * v.y + m[0][2] * v.z, m[1][0] * v.x + m[1][1] * v.y + m[1][2] * v.z, m[2][0] * v.x + m[2][1] * v.y + m[2][2] * v.z)
}

/// Texture coordinates and weights of a layer at `q` (in the layer's space, not yet rotated) with
/// normal `n` (same space; zero: unknown). Up to three projections.
pub fn uv_sets(p: &Prepared, q: V3, n: V3, value: f64, trap: f64) -> [(f64, f64, f64); 3] {
    let l = &p.layer;
    let d = rotate(&p.rot, q);
    let s = l.scale;
    let o = l.offset;
    let a = d * s + v3(o[0], o[1], o[2]);
    let one = |u: f64, v: f64| [(u, v, 1.0), (0.0, 0.0, 0.0), (0.0, 0.0, 0.0)];
    let tau = std::f64::consts::TAU;
    match l.mapping {
        Mapping::Triplanar => {
            let rn = rotate(&p.rot, n);
            let w = [rn.x, rn.y, rn.z].map(|c| c * c * c * c);
            let sum = w[0] + w[1] + w[2];
            let w = if sum > 1e-12 { w.map(|c| c / sum) } else { [1.0 / 3.0; 3] };
            [(a.y, a.z, w[0]), (a.x, a.z, w[1]), (a.x, a.y, w[2])]
        }
        Mapping::PlanarXY => one(a.x, a.y),
        Mapping::PlanarXZ => one(a.x, a.z),
        Mapping::PlanarYZ => one(a.y, a.z),
        Mapping::Spherical => {
            let len = d.length().max(1e-30);
            one(d.y.atan2(d.x) / tau * s + o[0], (d.z / len).clamp(-1.0, 1.0).acos() / std::f64::consts::PI * s + o[1])
        }
        Mapping::Cylindrical => one(d.y.atan2(d.x) / tau * s + o[0], d.z * s + o[1]),
        Mapping::Orbit => one(value * s + o[0], trap.max(0.0).sqrt() * 4.0 * s + o[1]),
    }
}

/// Bilinear RGB (0..1, display values) of an image at `u`, `v`, tiled in both directions.
pub fn bilinear(m: &Map, u: f64, v: f64) -> [f64; 3] {
    let (w, h) = (m.width as f64, m.height as f64);
    let x = (u - u.floor()) * w - 0.5;
    let y = (v - v.floor()) * h - 0.5;
    let (xf, yf) = (x.floor(), y.floor());
    let (fx, fy) = (x - xf, y - yf);
    let (x0, y0) = (xf as i64, yf as i64);
    let t = |dx: i64, dy: i64| {
        let p = m.pixels[((y0 + dy).rem_euclid(m.height as i64) * m.width as i64 + (x0 + dx).rem_euclid(m.width as i64)) as usize];
        [p[2] as f64, p[1] as f64, p[0] as f64]
    };
    let (a, b, c, d) = (t(0, 0), t(1, 0), t(0, 1), t(1, 1));
    [0, 1, 2].map(|k| ((a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy) / 255.0)
}

/// Bilinear opacity (0..1) of an image at `u`, `v` like [`bilinear`] (1 without alpha).
pub fn bilinear_alpha(m: &Map, u: f64, v: f64) -> f64 {
    let Some(alpha) = &m.alpha else { return 1.0 };
    let (w, h) = (m.width as f64, m.height as f64);
    let x = (u - u.floor()) * w - 0.5;
    let y = (v - v.floor()) * h - 0.5;
    let (xf, yf) = (x.floor(), y.floor());
    let (fx, fy) = (x - xf, y - yf);
    let (x0, y0) = (xf as i64, yf as i64);
    let t = |dx: i64, dy: i64| alpha[((y0 + dy).rem_euclid(m.height as i64) * m.width as i64 + (x0 + dx).rem_euclid(m.width as i64)) as usize] as f64;
    ((t(0, 0) * (1.0 - fx) + t(1, 0) * fx) * (1.0 - fy) + (t(0, 1) * (1.0 - fx) + t(1, 1) * fx) * fy) / 255.0
}

pub fn luminance(c: [f64; 3]) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// Weighted sum of an image over the projections.
fn sample(m: &Map, sets: &[(f64, f64, f64); 3]) -> [f64; 3] {
    let mut out = [0.0; 3];
    for &(u, v, w) in sets {
        if w > 0.0 {
            let c = bilinear(m, u, v);
            for k in 0..3 {
                out[k] += c[k] * w;
            }
        }
    }
    out
}

/// The layer's color (display values) and opacity at a point.
fn layer_at(p: &Prepared, sets: &[(f64, f64, f64); 3]) -> ([f64; 3], f64) {
    let l = &p.layer;
    let c = match &p.image {
        Some(m) => sample(m, sets),
        None => l.color.map(|v| v as f64),
    };
    let mut a = l.opacity;
    if let Some(m) = p.image.as_ref().filter(|m| l.use_alpha && m.alpha.is_some()) {
        a *= sets.iter().filter(|s| s.2 > 0.0).map(|&(u, v, w)| bilinear_alpha(m, u, v) * w).sum::<f64>();
    }
    if let Some(m) = &p.mask {
        let mut v = luminance(sample(m, sets));
        if l.mask_invert {
            v = 1.0 - v;
        }
        a *= ((v - 0.5) * l.mask_contrast + 0.5).clamp(0.0, 1.0);
    }
    (c, a)
}

/// Blends `s` over `b` by `mode` (full strength; the caller mixes by the opacity).
pub fn blend(mode: BlendMode, b: [f64; 3], s: [f64; 3]) -> [f64; 3] {
    let per = |f: &dyn Fn(f64, f64) -> f64| [0, 1, 2].map(|k| f(b[k], s[k]));
    match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => per(&|b, s| b * s),
        BlendMode::Screen => per(&|b, s| 1.0 - (1.0 - b) * (1.0 - s)),
        BlendMode::Overlay => per(&|b, s| if b < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }),
        BlendMode::SoftLight => per(&|b, s| (1.0 - 2.0 * s) * b * b + 2.0 * s * b),
        BlendMode::Add => per(&|b, s| b + s),
        BlendMode::Subtract => per(&|b, s| (b - s).max(0.0)),
        BlendMode::Darken => per(&|b, s| b.min(s)),
        BlendMode::Lighten => per(&|b, s| b.max(s)),
        BlendMode::Difference => per(&|b, s| (b - s).abs()),
        BlendMode::Color => {
            let d = luminance(b) - luminance(s);
            s.map(|v| (v + d).max(0.0))
        }
    }
}

/// Layer coordinates: object or world space.
fn space(p: &Prepared, c: &Coord) -> (V3, V3) {
    match p.layer.space {
        Space::Object => (c.obj, c.n_obj),
        Space::World => (c.world, c.n_world),
    }
}

/// What the color, emission, specular, roughness and material layers make of a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    pub base: [f64; 3],
    pub emis: f64,
    /// Factor of the highlights (and reflections).
    pub spec: f64,
    /// The roughness becomes `rough * rough_keep + rough_add`.
    pub rough_keep: f64,
    pub rough_add: f64,
    /// The blur of reflections becomes `gloss * gloss_keep + gloss_add` (material layers).
    pub gloss_keep: f64,
    pub gloss_add: f64,
}

impl Applied {
    /// No layers: everything as it was.
    pub fn plain(base: [f64; 3], emis: f64) -> Applied {
        Applied { base, emis, spec: 1.0, rough_keep: 1.0, rough_add: 0.0, gloss_keep: 1.0, gloss_add: 0.0 }
    }
}

/// Applies the color, emission, specular and roughness layers to the surface color `base`
/// and emission `emis`. `decode`: turn the image colors into linear values (the gradient is
/// linear).
pub fn apply(layers: &[Prepared], c: &Coord, decode: bool, base: [f64; 3], emis: f64) -> Applied {
    let mut col = base;
    let mut e = emis;
    let (mut spec, mut keep, mut add) = (1.0, 1.0, 0.0);
    let (mut gkeep, mut gadd) = (1.0, 0.0);
    for (i, p) in layers.iter().enumerate() {
        let l = &p.layer;
        if l.target.bends() {
            continue;
        }
        let (q, n) = space(p, c);
        let sets = uv_sets(p, q, n, c.value, c.trap);
        let (mut s, a) = layer_at(p, &sets);
        let a = a * procedural_mask(p, q, n, c.value, c.trap, c.probe[i]);
        if a <= 0.0 {
            continue;
        }
        match l.target {
            Target::Material => {
                if decode && p.image.is_some() {
                    s = s.map(crate::render::srgb_decode);
                }
                let r = blend(l.blend, col, s);
                col = [0, 1, 2].map(|k| col[k] + (r[k] - col[k]) * a);
                spec *= 1.0 + (l.shine - 1.0) * a;
                let rough = l.roughness.clamp(0.0, 1.0);
                keep *= 1.0 - a;
                add = add * (1.0 - a) + rough * a;
                gkeep *= 1.0 - a;
                gadd = gadd * (1.0 - a) + rough * a;
                e = e * (1.0 - a) + l.glow * a;
                continue;
            }
            Target::Emission => {
                e += l.strength * luminance(s) * a;
                continue;
            }
            Target::Specular => {
                spec *= 1.0 + (luminance(s) - 1.0) * a;
                continue;
            }
            Target::Roughness => {
                keep *= 1.0 - a;
                add = add * (1.0 - a) + luminance(s) * a;
                continue;
            }
            _ => {}
        }
        // Images hold display values; the solid color is linear like the gradient.
        if decode && p.image.is_some() {
            s = s.map(crate::render::srgb_decode);
        }
        let r = blend(l.blend, col, s);
        col = [0, 1, 2].map(|k| col[k] + (r[k] - col[k]) * a);
    }
    Applied { base: col, emis: e, spec, rough_keep: keep, rough_add: add, gloss_keep: gkeep, gloss_add: gadd }
}

/// Orthonormal tangents of a unit normal (Duff et al. 2017).
pub fn tangents(n: V3) -> (V3, V3) {
    let sign = if n.z >= 0.0 { 1.0 } else { -1.0 };
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    (v3(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x), v3(b, sign + n.y * n.y * a, -n.y))
}

/// The world normal `n` bent by the bump and normal map layers. `to_world` turns an
/// object-space direction into world space.
pub fn bump(layers: &[Prepared], c: &Coord, to_world: &dyn Fn(V3) -> V3) -> V3 {
    let mut n_out = c.n_world;
    for (i, p) in layers.iter().enumerate() {
        let l = &p.layer;
        if !l.target.bends() || l.mapping == Mapping::Orbit {
            continue;
        }
        let (q, n) = space(p, c);
        if n.length() < 0.5 {
            continue;
        }
        let sets = uv_sets(p, q, n, c.value, c.trap);
        let a = layer_at(p, &sets).1 * procedural_mask(p, q, n, c.value, c.trap, c.probe[i]);
        if a <= 0.0 {
            continue;
        }
        // One texel in the layer's coordinates.
        let size = p.image.as_ref().map_or(1.0, |m| m.width.max(m.height) as f64);
        let e = 1.0 / (l.scale.abs().max(1e-9) * size);
        let (t1, t2) = tangents(n);
        if l.target == Target::Normal {
            // Per projection: the directions in which u and v grow on the surface (one texel
            // steps), the image's normal in that frame (rows go down the image: green is -v).
            let Some(m) = &p.image else { continue };
            let s1 = uv_sets(p, q + t1 * e, n, c.value, c.trap);
            let s2 = uv_sets(p, q + t2 * e, n, c.value, c.trap);
            let mut acc = V3::ZERO;
            for i in 0..3 {
                let (u, v, w) = sets[i];
                if w <= 0.0 {
                    continue;
                }
                let tu = t1 * (s1[i].0 - u) + t2 * (s2[i].0 - u);
                let tv = t1 * (s1[i].1 - v) + t2 * (s2[i].1 - v);
                if tu.length() < 1e-30 || tv.length() < 1e-30 {
                    continue;
                }
                let col = bilinear(m, u, v);
                let (x, y, z) = (col[0] * 2.0 - 1.0, col[1] * 2.0 - 1.0, col[2] * 2.0 - 1.0);
                acc += ((tu.normalize() * x - tv.normalize() * y) * l.strength + n * z.max(0.0)).normalize() * w;
            }
            if acc.length() < 1e-30 {
                continue;
            }
            let d = (acc.normalize() - n) * a;
            n_out += if l.space == Space::Object { to_world(d) } else { d };
            continue;
        }
        let h = |dq: V3| luminance(layer_at(p, &uv_sets(p, q + dq, n, c.value, c.trap)).0);
        let g1 = (h(t1 * e) - h(t1 * -e)) * 0.5;
        let g2 = (h(t2 * e) - h(t2 * -e)) * 0.5;
        let g = (t1 * g1 + t2 * g2) * (l.strength * a);
        let gw = if l.space == Space::Object { to_world(g) } else { g };
        n_out = n_out - gw;
    }
    n_out.normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker() -> Arc<Map> {
        // 2 × 2: black, white / white, black (blue, green, red order).
        Arc::new(Map { number: -1, width: 2, height: 2, pixels: vec![[0; 3], [255; 3], [255; 3], [0; 3]], alpha: None })
    }

    fn prepared(l: TextureLayer, image: Option<Arc<Map>>) -> Prepared {
        Prepared { rot: crate::maps::rotation_matrix(l.rotation), layer: l, image, mask: None }
    }

    #[test]
    fn blend_modes() {
        let b = [0.25, 0.5, 0.75];
        let s = [0.5, 0.5, 0.5];
        assert_eq!(blend(BlendMode::Normal, b, s), s);
        assert_eq!(blend(BlendMode::Multiply, b, s), [0.125, 0.25, 0.375]);
        assert_eq!(blend(BlendMode::Screen, b, s), [0.625, 0.75, 0.875]);
        assert_eq!(blend(BlendMode::Overlay, b, s), [0.25, 0.5, 0.75]);
        assert_eq!(blend(BlendMode::SoftLight, b, s), b);
        assert_eq!(blend(BlendMode::Add, b, s), [0.75, 1.0, 1.25]);
        assert_eq!(blend(BlendMode::Subtract, b, s), [0.0, 0.0, 0.25]);
        assert_eq!(blend(BlendMode::Darken, b, s), [0.25, 0.5, 0.5]);
        assert_eq!(blend(BlendMode::Lighten, b, s), [0.5, 0.5, 0.75]);
        assert_eq!(blend(BlendMode::Difference, b, s), [0.25, 0.0, 0.25]);
        let c = blend(BlendMode::Color, b, [1.0, 0.0, 0.0]);
        assert!((luminance(c) - luminance(b)).abs() < 1e-12);
        assert!(c[0] > c[1] && c[1] == c[2]);
    }

    #[test]
    fn mappings() {
        let n = v3(0.0, 0.0, 1.0);
        let p = prepared(TextureLayer { scale: 2.0, offset: [0.5, 0.0, 0.0], ..Default::default() }, None);
        // Triplanar on a surface facing up: only the xy projection.
        let s = uv_sets(&p, v3(0.25, 0.5, 3.0), n, 0.0, 0.0);
        assert_eq!(s[2], (1.0, 1.0, 1.0));
        assert_eq!(s[0].2, 0.0);
        // Unknown normal: equal weights.
        let s = uv_sets(&p, v3(0.0, 0.0, 0.0), V3::ZERO, 0.0, 0.0);
        assert!((s[0].2 - 1.0 / 3.0).abs() < 1e-12);
        let p = prepared(TextureLayer { mapping: Mapping::Cylindrical, ..Default::default() }, None);
        let s = uv_sets(&p, v3(0.0, 1.0, 0.5), n, 0.0, 0.0);
        assert!((s[0].0 - 0.25).abs() < 1e-12 && (s[0].1 - 0.5).abs() < 1e-12);
        let p = prepared(TextureLayer { mapping: Mapping::Spherical, ..Default::default() }, None);
        let s = uv_sets(&p, v3(0.0, 0.0, -2.0), n, 0.0, 0.0);
        assert!((s[0].1 - 1.0).abs() < 1e-12);
        // Rotation by 90° about z turns x into y.
        let p = prepared(TextureLayer { mapping: Mapping::PlanarXY, rotation: [0.0, 0.0, 90.0], ..Default::default() }, None);
        let s = uv_sets(&p, v3(1.0, 0.0, 0.0), n, 0.0, 0.0);
        assert!(s[0].0.abs() < 1e-12 && (s[0].1 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn bilinear_tiles() {
        let m = checker();
        // Texel centers.
        assert_eq!(bilinear(&m, 0.25, 0.25), [0.0; 3]);
        assert_eq!(bilinear(&m, 0.75, 0.25), [1.0; 3]);
        assert_eq!(bilinear(&m, 1.75, -0.75), [1.0; 3]);
        // Between them.
        assert!((bilinear(&m, 0.5, 0.25)[0] - 0.5).abs() < 1e-12);
    }

    #[test]
    fn color_mask_and_emission_layers() {
        let c = Coord { obj: v3(0.25, 0.25, 0.0), world: v3(0.25, 0.25, 0.0), n_obj: v3(0.0, 0.0, 1.0), n_world: v3(0.0, 0.0, 1.0), value: 0.0, trap: 0.0, probe: [[0.0; 2]; MAX_LAYERS] };
        let base = [0.5, 0.5, 0.5];
        // A red layer at half opacity.
        let red = prepared(TextureLayer { color: [1.0, 0.0, 0.0], opacity: 0.5, mapping: Mapping::PlanarXY, ..Default::default() }, None);
        let r = apply(std::slice::from_ref(&red), &c, false, base, 0.0);
        assert_eq!(r.base, [0.75, 0.25, 0.25]);
        assert_eq!(r.emis, 0.0);
        // Masked by the checker: black at (0.25, 0.25) keeps the base, white at (0.75, 0.25) paints.
        let mut masked = red.clone();
        masked.layer.opacity = 1.0;
        masked.mask = Some(checker());
        assert_eq!(apply(std::slice::from_ref(&masked), &c, false, base, 0.0).base, base);
        let c2 = Coord { obj: v3(0.75, 0.25, 0.0), ..c };
        let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-12);
        assert!(close(apply(std::slice::from_ref(&masked), &c2, false, base, 0.0).base, [1.0, 0.0, 0.0]));
        masked.layer.mask_invert = true;
        assert!(close(apply(std::slice::from_ref(&masked), &c, false, base, 0.0).base, [1.0, 0.0, 0.0]));
        // Emission from a white layer.
        let glow = prepared(TextureLayer { target: Target::Emission, strength: 2.0, ..Default::default() }, None);
        let r = apply(&[glow], &c, false, base, 0.5);
        assert_eq!(r.base, base);
        assert!((r.emis - 2.5).abs() < 1e-12);
        // Specular and roughness from a 25 % gray at half opacity.
        let gray = [0.25f32; 3];
        let spec = prepared(TextureLayer { target: Target::Specular, color: gray, opacity: 0.5, ..Default::default() }, None);
        let rough = prepared(TextureLayer { target: Target::Roughness, color: gray, opacity: 0.5, ..Default::default() }, None);
        let r = apply(&[spec, rough], &c, false, base, 0.0);
        assert!((r.spec - 0.625).abs() < 1e-6 && (r.rough_keep - 0.5).abs() < 1e-12 && (r.rough_add - 0.125).abs() < 1e-6, "{r:?}");
        // The image's alpha channel: transparent texels keep the base.
        let mut m = (*checker()).clone();
        m.alpha = Some(vec![0, 255, 255, 0]);
        let img = prepared(TextureLayer { mapping: Mapping::PlanarXY, ..Default::default() }, Some(Arc::new(m)));
        assert_eq!(apply(std::slice::from_ref(&img), &c, false, base, 0.0).base, base);
        assert!(close(apply(std::slice::from_ref(&img), &c2, false, base, 0.0).base, [1.0, 1.0, 1.0]));
        let mut no_alpha = img;
        no_alpha.layer.use_alpha = false;
        assert!(close(apply(&[no_alpha], &c, false, base, 0.0).base, [0.0, 0.0, 0.0]));
    }

    #[test]
    fn normal_map_bends_the_normal() {
        // A normal map tilted toward +u everywhere (red 230, green 128, blue 255; stored blue,
        // green, red): on a surface facing up with planar xy mapping, +u is +x.
        let w = 4;
        let m = Arc::new(Map { number: -1, width: w, height: w, pixels: vec![[255, 128, 230]; 16], alpha: None });
        let l = TextureLayer { image: "n".into(), target: Target::Normal, mapping: Mapping::PlanarXY, strength: 1.0, ..Default::default() };
        let n = v3(0.0, 0.0, 1.0);
        let c = Coord { obj: v3(0.3, 0.3, 0.0), world: v3(0.3, 0.3, 0.0), n_obj: n, n_world: n, value: 0.0, trap: 0.0, probe: [[0.0; 2]; MAX_LAYERS] };
        let b = bump(&[prepared(l, Some(m))], &c, &|v| v);
        assert!(b.x > 0.5 && b.y.abs() < 0.05 && b.z > 0.3, "{b:?}");
    }

    #[test]
    fn bump_bends_the_normal() {
        // A ramp along x: the normal tilts toward -x (uphill is +x).
        let w = 16;
        let pixels = (0..w * w).map(|i| [((i % w) * 16) as u8; 3]).collect();
        let m = Arc::new(Map { number: -1, width: w as u32, height: w as u32, pixels, alpha: None });
        let l = TextureLayer { image: "ramp".into(), target: Target::Bump, mapping: Mapping::PlanarXY, strength: 8.0, ..Default::default() };
        let p = prepared(l, Some(m));
        let n = v3(0.0, 0.0, 1.0);
        let c = Coord { obj: v3(0.5, 0.5, 0.0), world: v3(0.5, 0.5, 0.0), n_obj: n, n_world: n, value: 0.0, trap: 0.0, probe: [[0.0; 2]; MAX_LAYERS] };
        let b = bump(&[p], &c, &|v| v);
        assert!(b.x < -0.1 && b.y.abs() < 1e-9 && b.z > 0.5, "{b:?}");
        assert!((b.length() - 1.0).abs() < 1e-12);
    }

    fn mask_layer(kind: MaskKind, level: f64, softness: f64) -> Prepared {
        prepared(TextureLayer { mask_kind: kind, mask_level: level, mask_softness: softness, mask_scale: 1.0, ..Default::default() }, None)
    }

    #[test]
    fn mask_level_extremes() {
        let n = v3(0.0, 0.0, 1.0);
        for kind in MaskKind::ALL.into_iter().filter(|&k| k != MaskKind::Image) {
            for soft in [0.0, 0.3, 1.0] {
                for (q, probe) in [(v3(0.3, -0.7, 0.2), 0.0), (v3(-2.0, 1.0, 0.5), 1.0), (v3(0.1, 0.1, -0.4), 0.5)] {
                    let none = procedural_mask(&mask_layer(kind, 0.0, soft), q, n, 0.37, 0.2, [probe, probe]);
                    let all = procedural_mask(&mask_layer(kind, 1.0, soft), q, n, 0.37, 0.2, [probe, probe]);
                    assert_eq!((none, all), (0.0, 1.0), "{kind:?} soft {soft}");
                }
            }
        }
        assert_eq!(procedural_mask(&mask_layer(MaskKind::Image, 0.0, 0.0), V3::ZERO, n, 0.0, 0.0, [0.0; 2]), 1.0);
        // Facing: up-facing parts pass at level 0.5, down-facing ones do not.
        let l = mask_layer(MaskKind::Facing, 0.5, 0.0);
        assert_eq!(procedural_mask(&l, V3::ZERO, n, 0.0, 0.0, [0.0; 2]), 1.0);
        assert_eq!(procedural_mask(&l, V3::ZERO, -n, 0.0, 0.0, [0.0; 2]), 0.0);
        // Invert flips the mask.
        let mut l = mask_layer(MaskKind::Height, 0.5, 0.0);
        l.layer.mask_invert = true;
        assert_eq!(procedural_mask(&l, v3(0.0, 0.0, 0.3), n, 0.0, 0.0, [0.0; 2]), 0.0);
    }

    #[test]
    fn noise_mask_covers_the_level() {
        // About `level` of the surface is covered.
        let l = mask_layer(MaskKind::Noise, 0.3, 0.0);
        let mut on = 0usize;
        let count = 4000;
        for i in 0..count {
            let q = v3((i % 63) as f64 * 0.37, (i / 63) as f64 * 0.41, (i % 7) as f64 * 0.53);
            on += (procedural_mask(&l, q, V3::ZERO, 0.0, 0.0, [0.0; 2]) > 0.5) as usize;
        }
        let frac = on as f64 / count as f64;
        assert!((0.15..0.45).contains(&frac), "{frac}");
    }

    #[test]
    fn blackbody_gets_brighter_and_whiter() {
        let mut last = (0.0, 0.0);
        for t in [600.0, 800.0, 1000.0, 1200.0, 1500.0] {
            let (c, glow) = blackbody(t);
            assert!(c.iter().all(|v| (0.0..=1.0 + 1e-9).contains(v)), "{c:?}");
            assert!((c[0] - 1.0).abs() < 1e-9, "red leads: {c:?}");
            let blue = c[2] / c[0];
            assert!(glow > last.0 && blue >= last.1, "{t}: {glow} {blue}");
            last = (glow, blue);
        }
        assert!((blackbody(1000.0).1 - 2.0).abs() < 1e-9);
    }

    #[test]
    fn probes_on_a_flat_floor() {
        // Distance to the floor z = 0, probes above it: open space and no curvature.
        let n = v3(0.0, 0.0, 1.0);
        let h = 0.2;
        for kind in [MaskKind::Crevices, MaskKind::Edges] {
            let d = probe_points(kind, V3::ZERO, n, h).map(|q| q.z);
            let v = probe_value(kind, d, h);
            let want = if kind == MaskKind::Edges { 0.5 } else { 0.0 };
            assert!((v - want).abs() < 1e-9, "{kind:?}: {v}");
        }
        // In a corner (floor and wall x = 0) the crevice value rises.
        let d = probe_points(MaskKind::Crevices, v3(0.05, 0.0, 0.0), n, h).map(|q| q.z.min(q.x));
        assert!(probe_value(MaskKind::Crevices, d, h) > 0.3);
    }

    #[test]
    fn material_layer_blends_every_property() {
        let l = TextureLayer { target: Target::Material, color: [1.0, 0.0, 0.0], shine: 0.0, roughness: 0.9, glow: 3.0, opacity: 0.5, ..Default::default() };
        let c = Coord { obj: V3::ZERO, world: V3::ZERO, n_obj: V3::ZERO, n_world: V3::ZERO, value: 0.0, trap: 0.0, probe: [[0.0; 2]; MAX_LAYERS] };
        let a = apply(&[prepared(l, None)], &c, false, [0.0, 0.0, 1.0], 1.0);
        assert_eq!(a.base, [0.5, 0.0, 0.5]);
        assert!((a.spec - 0.5).abs() < 1e-12);
        assert!((a.emis - 2.0).abs() < 1e-12);
        assert_eq!((a.rough_keep, a.gloss_keep), (0.5, 0.5));
        assert!((a.rough_add - 0.45).abs() < 1e-12 && (a.gloss_add - 0.45).abs() < 1e-12);
    }

    #[test]
    fn mix_mask_weighs_its_parts() {
        let n = v3(0.0, 0.0, 1.0);
        let mix = |w: [f64; 4]| prepared(TextureLayer { mask_kind: MaskKind::Mix, mix: w, mask_level: 0.5, mask_softness: 0.0, ..Default::default() }, None);
        let m = |l: &Prepared, n: V3, probe: Probe| procedural_mask(l, V3::ZERO, n, 0.0, 0.0, probe);
        let facing = mix([0.0, 1.0, 0.0, 0.0]);
        assert_eq!((m(&facing, n, [0.0, 0.5]), m(&facing, -n, [0.0, 0.5])), (1.0, 0.0));
        let crevices = mix([1.0, 0.0, 0.0, 0.0]);
        assert_eq!((m(&crevices, n, [0.9, 0.5]), m(&crevices, n, [0.1, 0.5])), (1.0, 0.0));
        // Negative edge weight: hollows (edge value below 0.5) pass, ridges do not.
        let hollows = mix([0.0, 0.0, -1.0, 0.0]);
        assert_eq!((m(&hollows, n, [0.0, 0.2]), m(&hollows, n, [0.0, 0.8])), (1.0, 0.0));
        // No weights: balanced, nothing above the middle level.
        assert_eq!(m(&mix([0.0; 4]), n, [1.0, 1.0]), 0.0);
    }

    #[test]
    fn aging_layers_settle_where_they_should() {
        for a in Aging::ALL {
            let l = a.layer();
            assert_eq!((l.target, l.mask_kind), (Target::Material, MaskKind::Mix), "{a:?}");
            assert!(l.mix.iter().any(|w| *w != 0.0), "{a:?}");
            assert_eq!(l.probe_needs(), [l.mix[0] != 0.0, l.mix[2] != 0.0]);
        }
        // Snow covers an open top face and leaves the underside bare, wherever the noise is.
        let snow = prepared(Aging::Snow.layer(), None);
        let n = v3(0.0, 0.0, 1.0);
        for i in 0..50 {
            let q = v3(i as f64 * 0.37, i as f64 * 0.11, 0.0);
            assert_eq!(procedural_mask(&snow, q, n, 0.0, 0.0, [0.0, 0.5]), 1.0);
            assert_eq!(procedural_mask(&snow, q, -n, 0.0, 0.0, [0.0, 0.5]), 0.0);
        }
        // Bumps never probe.
        let bump = TextureLayer { target: Target::Bump, ..Aging::Rust.layer() };
        assert_eq!(bump.probe_needs(), [false, false]);
    }
}
