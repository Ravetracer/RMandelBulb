//! The landscape primitive (`compose::Primitive::Landscape`): eroded value-noise relief over
//! the local x/y plane, an optional island, and colors by height and slope. Mirrored in
//! march.wgsl (`landscape_height`, `landscape_distance`, `landscape_color`).
//!
//! Parameters (`Primitive::params`): 0 height, 1 size, 2 detail, 3 erosion, 4 ridges, 5 warp,
//! 6 seed, 7 sea level, 8 sand, 9 snow line, 10 rock slope, 11 snow, 12 island radius,
//! 13 coast width, 14 terrace step height, 15 terrace sharpness.

use crate::compose::Primitive;
use crate::math::V3;
use crate::scene::ColorStop;

/// Most noise octaves.
pub const OCTAVES: usize = 10;
/// Amplitude factor from one octave to the next (the frequency doubles).
const GAIN: f64 = 0.5;
/// Strength of the erosion term at erosion 1.
const EROSION: f64 = 0.35;
/// Largest gradient of the value noise (-1..1, quintic fade): 2 × 1.875 per axis.
const NOISE_SLOPE: f64 = 3.75 * std::f64::consts::SQRT_2;
/// Share of the worst-case slope sum the relief reaches (measured over random settings, with
/// margin; test `landscape_stays_a_distance_bound`).
const SLOPE_SHARE: f64 = 0.35;
/// The island's coast: jagged by noise of this many coast widths across, by this share.
const COAST_NOISE: f64 = 1.5;
const COAST_JAG: f64 = 0.4;
/// The sea floor around an island lies this share of the height below the sea level.
const FLOOR_DEPTH: f64 = 0.6;
/// Terraces step the sum of this many octaves; the finer ones are added on top.
const BASE_OCTAVES: usize = 3;
/// Terraces keep this share of the relief between the steps (the rest follows the steps).
const TERRACE_SHARE: f64 = 0.85;
/// Slopes for the colors are measured over this share of the size (the large shapes).
const SLOPE_STEP: f64 = 0.01;

/// Value noise -1..1 with its gradient (quintic fade; corner values from `hash3`).
fn noise_d(x: f64, y: f64, salt: i32) -> (f64, f64, f64) {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
    let dux = 30.0 * fx * fx * (fx * (fx - 2.0) + 1.0);
    let duy = 30.0 * fy * fy * (fy * (fy - 2.0) + 1.0);
    let (i, j) = (ix as i32, iy as i32);
    let h = |dx: i32, dy: i32| {
        crate::render::hash3(i.wrapping_add(dx), j.wrapping_add(dy), salt) as f64
    };
    let (a, b, c, d) = (h(0, 0), h(1, 0), h(0, 1), h(1, 1));
    let (k1, k2, k4) = (b - a, c - a, a - b - c + d);
    let n = a + k1 * ux + k2 * uy + k4 * ux * uy;
    (
        2.0 * n - 1.0,
        2.0 * dux * (k1 + k4 * uy),
        2.0 * duy * (k2 + k4 * ux),
    )
}

fn salt(a: &[f64; 16]) -> i32 {
    31 + (a[6].round().clamp(-1.0e6, 1.0e6) as i32).wrapping_mul(16)
}

/// The octave sum -1..1-ish at the noise point (`px`, `py`) (= local x, y / size), and its
/// part from the first `BASE_OCTAVES` octaves.
fn relief(a: &[f64; 16], px: f64, py: f64) -> (f64, f64) {
    let detail = a[2].clamp(1.0, OCTAVES as f64);
    let erosion = a[3].clamp(0.0, 1.0) * EROSION;
    let ridges = a[4].clamp(0.0, 1.0);
    let salt = salt(a);
    let (mut sum, mut amp, mut base) = (0.0, 1.0, 0.0);
    // Gradient of the octaves so far (each in its own units, turned back to the x/y frame):
    // where the relief is steep, the finer octaves are damped (eroded look).
    let (mut gx, mut gy) = (0.0, 0.0);
    let (mut ox, mut oy) = (px, py);
    let (mut c, mut s) = (1.0, 0.0);
    for o in 0..OCTAVES {
        let w = (detail - o as f64).clamp(0.0, 1.0);
        if w <= 0.0 {
            break;
        }
        let off = o as f64 * 17.31;
        let (n, nx, ny) = noise_d(ox + off, oy - off, salt);
        // Ridges: 1 - 2|n| (sharp crests where n crosses 0). The erosion follows the smooth
        // noise (the ridges' kink would make it jump).
        let v = n + ridges * (1.0 - 2.0 * n.abs() - n);
        gx += c * nx + s * ny;
        gy += -s * nx + c * ny;
        sum += w * amp * v / (1.0 + erosion * (gx * gx + gy * gy));
        if o < BASE_OCTAVES {
            base = sum;
        }
        amp *= GAIN;
        (ox, oy) = (2.0 * (0.8 * ox - 0.6 * oy), 2.0 * (0.6 * ox + 0.8 * oy));
        (c, s) = (0.8 * c - 0.6 * s, 0.6 * c + 0.8 * s);
    }
    (sum, base)
}

/// Height of the landscape at local (`x`, `y`): the octave sum (warped) mapped to
/// 0..height around its middle, sunk to the sea floor outside the island.
pub fn landscape_height(a: &[f64; 16], x: f64, y: f64) -> f64 {
    let size = a[1].abs().max(1e-6);
    let height = a[0].abs();
    let (mut px, mut py) = (x / size, y / size);
    let warp = a[5].clamp(0.0, 1.0);
    if warp > 0.0 {
        let salt = salt(a);
        let wx = noise_d(px * 0.5 + 5.2, py * 0.5 + 1.3, salt + 5).0;
        let wy = noise_d(px * 0.5 + 1.7, py * 0.5 + 9.2, salt + 6).0;
        px += warp * 0.5 * wx;
        py += warp * 0.5 * wy;
    }
    let (sum, base) = relief(a, px, py);
    let mut h = height * (0.5 + 0.5 * sum);
    if a[14] > 0.0 {
        // Terraces of the large shapes (flat treads, risers of the share `rise` of a step),
        // the fine detail on top.
        let hb = height * (0.5 + 0.5 * base);
        let step = a[14].max(1e-6);
        let rise = terrace_rise(a);
        let x = hb / step;
        let k = x.floor();
        let t = ((x - k - (1.0 - rise)) / rise).clamp(0.0, 1.0);
        let stepped = step * (k + t * t * (3.0 - 2.0 * t));
        h += (stepped - hb) * TERRACE_SHARE;
    }
    if a[12] > 0.0 {
        let coast = a[13].abs().max(1e-6);
        let jag = noise_d(
            x / (coast * COAST_NOISE) + 3.3,
            y / (coast * COAST_NOISE) + 7.1,
            salt(a) + 9,
        )
        .0;
        let r = (x * x + y * y).sqrt() + coast * COAST_JAG * jag;
        let t = ((r - (a[12] - coast)) / (2.0 * coast)).clamp(0.0, 1.0);
        let m = 1.0 - t * t * (3.0 - 2.0 * t);
        let floor = a[7] - FLOOR_DEPTH * height;
        h = floor + (h - floor) * m;
    }
    h
}

/// Share of a terrace step that rises (sharpness 0: 0.6, 1: 0.08).
fn terrace_rise(a: &[f64; 16]) -> f64 {
    0.6 - 0.52 * a[15].clamp(0.0, 1.0)
}

/// The steepest slope (height per distance) and the highest point of the settings.
pub fn bounds(a: &[f64; 16]) -> (f64, f64) {
    let size = a[1].abs().max(1e-6);
    let height = a[0].abs();
    let detail = a[2].clamp(1.0, OCTAVES as f64);
    let ridges = a[4].clamp(0.0, 1.0);
    // Octave sum: |sum| ≤ Σ w amp (`top`); slope ≤ Σ w amp 2^o × the noise's (1 + ridges).
    let (mut top, mut slope, mut amp, mut f, mut base) = (0.0, 0.0, 1.0, 1.0, 0.0);
    for o in 0..OCTAVES {
        let w = (detail - o as f64).clamp(0.0, 1.0);
        top += w * amp;
        slope += w * amp * f;
        if o < BASE_OCTAVES {
            base = slope;
        }
        amp *= GAIN;
        f *= 2.0;
    }
    // The warp moves the noise point by up to warp × 0.5 × noise of half the frequency.
    let warp = 1.0 + a[5].clamp(0.0, 1.0) * 0.5 * 0.5 * NOISE_SLOPE * std::f64::consts::SQRT_2;
    // Terraces steepen the base octaves' slopes by the risers.
    if a[14] > 0.0 {
        slope += base * TERRACE_SHARE * (1.5 / terrace_rise(a) - 1.0);
    }
    let mut steep = height * 0.5 / size * slope * NOISE_SLOPE * (1.0 + ridges) * warp * SLOPE_SHARE;
    let mut high = height * (0.5 + 0.5 * top);
    if a[14] > 0.0 {
        high += a[14];
    }
    if a[12] > 0.0 {
        let coast = a[13].abs().max(1e-6);
        let floor = a[7] - FLOOR_DEPTH * height;
        let low = height * (0.5 - 0.5 * top) - a[14].max(0.0);
        let range = (high - floor).abs().max((low - floor).abs());
        let rate = 1.5 / (2.0 * coast) * (1.0 + COAST_JAG * NOISE_SLOPE / COAST_NOISE);
        steep += range * rate;
        high = high.max(floor);
    }
    (steep, high)
}

/// Distance bound of the landscape (negative below its surface).
pub fn landscape_distance(a: &[f64; 16], q: V3) -> f64 {
    let (steep, top) = bounds(a);
    let above = q.z - top;
    if above > top.abs().max(1e-6) {
        return above;
    }
    let d = (q.z - landscape_height(a, q.x, q.y)) / (1.0 + steep * steep).sqrt();
    if above > 0.0 { d.max(above) } else { d }
}

/// Zones of the landscape's colors (bits of `PlantSpecies::zones`).
pub const ZONE_SAND: u32 = 0;
pub const ZONE_GRASS: u32 = 1;
pub const ZONE_ROCK: u32 = 2;
pub const ZONE_SNOW: u32 = 3;

/// Color value of the landscape's own pattern (`Pattern::Landscape`, march.wgsl
/// `landscape_color`) at the local point `q` (`size`: the pattern size, width of the color
/// patches): sand 0..0.2, grass 0.25..0.5, rock 0.55..0.75, snow 0.8..1.
pub fn landscape_color(a: &[f64; 16], q: V3, size: f64) -> f64 {
    landscape_zone(a, q, landscape_height(a, q.x, q.y), size).1
}

/// The zone (`ZONE_*`), color value and large-scale slope of the landscape at the local point
/// `q` whose ground height is `h0` (march.wgsl `landscape_zone`).
pub fn landscape_zone(a: &[f64; 16], q: V3, h0: f64, size: f64) -> (u32, f64, f64) {
    let e = a[1].abs().max(1e-6) * SLOPE_STEP;
    let hx = landscape_height(a, q.x + e, q.y) - h0;
    let hy = landscape_height(a, q.x, q.y + e) - h0;
    let slope = (hx * hx + hy * hy).sqrt() / e;
    let ps = size.abs().max(1e-6);
    let n1 = 0.5 + 0.5 * noise_d(q.x / ps, q.y / ps, 77).0;
    let n2 = 0.5 + 0.5 * noise_d(q.x / ps * 4.0 + 11.0, q.y / ps * 4.0, 78).0;
    let height = a[0].abs().max(1e-6);
    let (z, sea, sand, line, rock, snow) = (
        q.z,
        a[7],
        a[8].max(0.0),
        a[9],
        a[10].abs().max(1e-6),
        a[11].clamp(0.0, 1.0),
    );
    if snow > 0.0
        && z > line - (n1 - 0.5) * 0.2 * height
        && slope < rock * (0.4 + 1.2 * snow) * (0.8 + 0.4 * n2)
    {
        return (ZONE_SNOW, 0.82 + 0.16 * n2, slope);
    }
    if slope > rock * (0.8 + 0.4 * n1) {
        let strata = 0.5 + 0.5 * ((z / (height * 0.035) + 3.0 * n1) * std::f64::consts::TAU).sin();
        return (ZONE_ROCK, 0.55 + 0.2 * (0.35 * strata + 0.65 * n2), slope);
    }
    if z < sea + sand * (0.6 + 0.8 * n1) {
        let t = ((z - sea + sand) / (2.0 * sand + 1e-9)).clamp(0.0, 1.0);
        return (ZONE_SAND, 0.02 + 0.16 * (0.7 * t + 0.3 * n2), slope);
    }
    let t = ((z - sea) / (line - sea).max(1e-6)).clamp(0.0, 1.0);
    (ZONE_GRASS, 0.25 + 0.25 * (0.55 * t + 0.45 * n1), slope)
}

fn stops(list: &[(f64, [f32; 3])]) -> Vec<ColorStop> {
    list.iter().map(|&(p, c)| ColorStop::new(p, c)).collect()
}

/// A gradient for `Pattern::Landscape`: wet to dry sand, lush to dry grass, dark to light rock,
/// shaded to bright snow.
pub fn landscape_gradient() -> Vec<ColorStop> {
    LandscapePreset::Mountains.gradient()
}

/// Start settings of the landscape (relief and gradient).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandscapePreset {
    Mountains,
    Hills,
    Canyons,
    Island,
    Alien,
}

impl LandscapePreset {
    pub const ALL: [LandscapePreset; 5] = [
        LandscapePreset::Mountains,
        LandscapePreset::Hills,
        LandscapePreset::Canyons,
        LandscapePreset::Island,
        LandscapePreset::Alien,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LandscapePreset::Mountains => "Mountains",
            LandscapePreset::Hills => "Rolling hills",
            LandscapePreset::Canyons => "Desert canyons",
            LandscapePreset::Island => "Island",
            LandscapePreset::Alien => "Alien",
        }
    }

    pub fn hover(self) -> &'static str {
        match self {
            LandscapePreset::Mountains => "High, eroded mountains with rock faces and snowy peaks",
            LandscapePreset::Hills => "Low, green hills with soft tops",
            LandscapePreset::Canyons => "Red rock, steep cliffs with layers, sand in the valleys",
            LandscapePreset::Island => {
                "Mountains rising from the sea, sinking below it at the coast"
            }
            LandscapePreset::Alien => "Sharp ridges in strange colors",
        }
    }

    pub fn primitive(self) -> Primitive {
        let p = |height,
                 size,
                 detail,
                 erosion,
                 ridges,
                 warp,
                 sea_level,
                 sand,
                 snow_line,
                 rock_slope,
                 snow,
                 island,
                 terraces| Primitive::Landscape {
            height,
            size,
            detail,
            erosion,
            ridges,
            warp,
            seed: 0.0,
            sea_level,
            sand,
            snow_line,
            rock_slope,
            snow,
            island,
            coast: 1.5,
            terraces,
            terrace_sharpness: 0.7,
            sway_speed: 1.0,
            phase: 0.0,
        };
        match self {
            LandscapePreset::Mountains => p(
                2.2, 5.0, 8.0, 0.7, 0.35, 0.3, 0.2, 0.05, 1.7, 0.55, 0.5, 0.0, 0.0,
            ),
            LandscapePreset::Hills => p(
                0.8, 5.0, 6.0, 0.3, 0.0, 0.2, 0.05, 0.03, 9.0, 0.6, 0.0, 0.0, 0.0,
            ),
            LandscapePreset::Canyons => p(
                1.4, 4.0, 7.0, 1.0, 0.0, 0.6, 0.0, 0.3, 9.0, 0.7, 0.0, 0.0, 0.18,
            ),
            LandscapePreset::Island => p(
                1.8, 4.0, 8.0, 0.6, 0.3, 0.3, 0.2, 0.05, 1.55, 0.55, 0.4, 5.0, 0.0,
            ),
            LandscapePreset::Alien => p(
                1.6, 5.0, 8.0, 0.4, 0.9, 0.7, 0.1, 0.05, 1.4, 0.6, 0.6, 0.0, 0.0,
            ),
        }
    }

    pub fn gradient(self) -> Vec<ColorStop> {
        match self {
            LandscapePreset::Mountains | LandscapePreset::Island => stops(&[
                (0.0, [0.42, 0.37, 0.28]),
                (0.2, [0.82, 0.76, 0.6]),
                (0.22, [0.16, 0.3, 0.08]),
                (0.38, [0.27, 0.4, 0.12]),
                (0.5, [0.45, 0.43, 0.25]),
                (0.52, [0.24, 0.22, 0.2]),
                (0.75, [0.55, 0.53, 0.5]),
                (0.77, [0.78, 0.82, 0.9]),
                (1.0, [0.97, 0.97, 1.0]),
            ]),
            LandscapePreset::Hills => stops(&[
                (0.0, [0.42, 0.37, 0.28]),
                (0.2, [0.8, 0.74, 0.58]),
                (0.22, [0.2, 0.38, 0.1]),
                (0.38, [0.33, 0.5, 0.16]),
                (0.5, [0.5, 0.55, 0.24]),
                (0.52, [0.36, 0.33, 0.28]),
                (0.75, [0.58, 0.55, 0.5]),
                (0.77, [0.85, 0.88, 0.94]),
                (1.0, [0.97, 0.97, 1.0]),
            ]),
            LandscapePreset::Canyons => stops(&[
                (0.0, [0.62, 0.36, 0.2]),
                (0.2, [0.86, 0.62, 0.4]),
                (0.22, [0.35, 0.36, 0.16]),
                (0.5, [0.55, 0.48, 0.28]),
                (0.52, [0.45, 0.2, 0.1]),
                (0.62, [0.72, 0.4, 0.22]),
                (0.68, [0.58, 0.3, 0.17]),
                (0.75, [0.85, 0.62, 0.45]),
                (0.77, [0.9, 0.88, 0.86]),
                (1.0, [1.0, 1.0, 1.0]),
            ]),
            LandscapePreset::Alien => stops(&[
                (0.0, [0.12, 0.1, 0.25]),
                (0.2, [0.35, 0.3, 0.6]),
                (0.22, [0.45, 0.08, 0.3]),
                (0.38, [0.7, 0.2, 0.35]),
                (0.5, [0.85, 0.5, 0.3]),
                (0.52, [0.08, 0.15, 0.18]),
                (0.75, [0.2, 0.42, 0.45]),
                (0.77, [0.6, 0.95, 0.85]),
                (1.0, [0.9, 1.0, 0.95]),
            ]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;

    fn params(p: Primitive) -> [f64; 16] {
        p.params()
    }

    /// A random landscape: every setting within its slider range.
    fn random_params(k: i32) -> [f64; 16] {
        let r = |i: i32| crate::render::hash3(k, i, 991) as f64;
        let mut a = params(Primitive::landscape());
        a[0] = 0.2 + 2.0 * r(0);
        a[1] = 1.0 + 8.0 * r(1);
        a[2] = 3.0 + 7.0 * r(2);
        a[3] = r(3);
        a[4] = r(4);
        a[5] = r(5);
        a[6] = (r(6) * 20.0).floor();
        a[12] = if r(7) < 0.5 { 0.0 } else { 2.0 + 6.0 * r(8) };
        a[13] = 0.5 + 2.0 * r(9);
        a[14] = if r(10) < 0.5 { 0.0 } else { 0.05 + 0.4 * r(11) };
        a[15] = r(12);
        a
    }

    /// Largest slope found by finite differences, over the bound.
    fn worst_ratio(a: &[f64; 16], n: usize) -> f64 {
        let size = a[1].abs();
        let e = size * 1e-4;
        let mut worst: f64 = 0.0;
        for i in 0..n {
            let x = (crate::render::hash3(i as i32, 1, 5) as f64 - 0.5) * size * 4.0;
            let y = (crate::render::hash3(i as i32, 2, 5) as f64 - 0.5) * size * 4.0;
            let h = landscape_height(a, x, y);
            let gx = (landscape_height(a, x + e, y) - h) / e;
            let gy = (landscape_height(a, x, y + e) - h) / e;
            worst = worst.max((gx * gx + gy * gy).sqrt() / bounds(a).0);
        }
        worst
    }

    #[test]
    fn landscape_stays_a_distance_bound() {
        let mut worst: f64 = 0.0;
        for k in 0..60 {
            let a = random_params(k);
            worst = worst.max(worst_ratio(&a, 4000));
        }
        for p in LandscapePreset::ALL {
            worst = worst.max(worst_ratio(&params(p.primitive()), 20000));
        }
        eprintln!("largest slope / bound: {worst:.3}");
        assert!(worst < 1.0, "slope {worst} of the bound");
    }

    #[test]
    fn landscape_stays_below_its_top() {
        for k in 0..40 {
            let a = random_params(k);
            for i in 0..2000 {
                let x = (crate::render::hash3(i, 3, 5) as f64 - 0.5) * 40.0;
                let y = (crate::render::hash3(i, 4, 5) as f64 - 0.5) * 40.0;
                assert!(landscape_height(&a, x, y) <= bounds(&a).1 + 1e-9);
            }
        }
    }

    #[test]
    fn island_sinks_below_the_sea() {
        let a = params(LandscapePreset::Island.primitive());
        let far = landscape_height(&a, 20.0, 3.0);
        assert!((far - (a[7] - FLOOR_DEPTH * a[0])).abs() < 1e-9);
    }

    #[test]
    fn colors_follow_height_and_slope() {
        let a = params(LandscapePreset::Mountains.primitive());
        let mut seen = [0; 4];
        for i in 0..4000 {
            let x = (crate::render::hash3(i, 6, 5) as f64 - 0.5) * 30.0;
            let y = (crate::render::hash3(i, 7, 5) as f64 - 0.5) * 30.0;
            let v = landscape_color(&a, v3(x, y, landscape_height(&a, x, y)), 1.0);
            seen[((v / 0.25) as usize).min(3)] += 1;
        }
        assert!(seen.iter().all(|&n| n > 20), "{seen:?}");
    }
}
