//! Plants on a planet (march.wgsl `plant_de_planet`).
//!
//! The roots lie on a lattice per cube face (the faces of `planet_relief::face_axes`): a
//! direction with the face coordinates a = s/n, b = t/n has the lattice coordinates
//! U = R·atan(a), V = R·atan(b) (R the mean ground's radius), so the cells keep their size
//! within a factor of about 1.5 over the face and the lattice is fixed to the ground. A face
//! owns the roots whose direction lies on it (|U|, |V| < R·π/4); near an edge the neighbouring
//! face's lattice is searched too.
//!
//! The offset from a point to a root along the ground comes from the lattice offset and the
//! lattice's axes at the point ([`lattice_axes`]), the root's height from the planet (or the
//! root cache near the camera). The GPU takes the point's lattice position as the camera's
//! (f64 here) plus a small difference, so it stays exact near the camera.

use super::*;
use crate::planet_relief::face_axes;

/// Smallest and largest stretch of a face's lattice (lattice length to length along the
/// ground) on the face and just beyond its edges (test `the_lattice_stretch_stays_in_its_bounds`;
/// march.wgsl `LATTICE_SHRINK`, `LATTICE_STRETCH`).
pub const LATTICE_SHRINK: f64 = 0.65;
pub const LATTICE_STRETCH: f64 = 1.2;
/// Patches of clumping plants are about this many metres across.
const CLUMP_METRES: f64 = 40.0;
/// Salt step per face (march.wgsl `PLANET_FACE_SALT`).
pub const FACE_SALT: i32 = 1009;

/// The parts of `v` along face `f`'s normal and its two lattice axes.
pub fn face_parts(f: usize, v: V3) -> (f64, f64, f64) {
    let (n, s, t) = face_axes(f);
    (v.dot(n), v.dot(s), v.dot(t))
}

/// The face a direction lies on (its largest component).
pub fn face_of(u: V3) -> usize {
    let m = v3(u.x.abs(), u.y.abs(), u.z.abs());
    let axis = if m.x >= m.y && m.x >= m.z {
        0
    } else if m.y >= m.z {
        1
    } else {
        2
    };
    2 * axis + usize::from(u.to_array()[axis] < 0.0)
}

/// Lattice coordinates (local lengths) of the direction `v` on face `f` (its normal part must
/// be positive), on a planet whose mean ground has the radius `rg`.
pub fn lattice(rg: f64, f: usize, v: V3) -> [f64; 2] {
    let (n, s, t) = face_parts(f, v);
    [rg * (s / n).atan(), rg * (t / n).atan()]
}

/// The direction of the lattice point (`u`, `v`) of face `f`.
fn lattice_dir(rg: f64, f: usize, u: f64, v: f64) -> V3 {
    let (n, s, t) = face_axes(f);
    (n + s * (u / rg).tan() + t * (v / rg).tan()).normalize()
}

/// The offsets along the ground per lattice length along face `f`'s two axes at the unit
/// direction `u` (march.wgsl `planet_lattice_axes`).
pub fn lattice_axes(f: usize, u: V3) -> (V3, V3) {
    let (n, s, t) = face_axes(f);
    let (un, us, ut) = (u.dot(n), u.dot(s), u.dot(t));
    let (a, b) = (us / un, ut / un);
    let l = (1.0 + a * a + b * b).sqrt();
    ((s - u * us) * ((1.0 + a * a) / l), (t - u * ut) * ((1.0 + b * b) / l))
}

/// The face's edge in cells of size `c`: whole cells and the fraction (march.wgsl reads them
/// from `u.pnear`).
pub fn edge_cells(rg: f64, c: f64) -> (i64, f64) {
    let e = rg * std::f64::consts::FRAC_PI_4 / c;
    (e.floor() as i64, e - e.floor())
}

/// Whether a face owns the root at `i + w` cells (w in 0..1) along one axis, its edge at
/// (`ie`, `fe`) cells (march.wgsl `planet_owned`): in whole cells and fractions, so the GPU
/// decides as here.
pub fn owned(i: i64, w: f64, ie: i64, fe: f64) -> bool {
    let (k, x) = if i >= 0 { (i, w) } else { (-i - 1, 1.0 - w) };
    k < ie || (k == ie && x < fe)
}

/// The lattice split of a point: per species the cell and the fraction along both axes.
pub fn split(c: f64, uv: [f64; 2]) -> ([i64; 2], [f64; 2]) {
    let x = [uv[0] / c, uv[1] / c];
    ([x[0].floor() as i64, x[1].floor() as i64], [x[0] - x[0].floor(), x[1] - x[1].floor()])
}

impl RootCache {
    /// Bakes the cells from (`i0`, `j0`) of face `f` of species `s` on the planet `a` (the
    /// ground at full detail, relative to the ground at the middle of the cache).
    #[allow(clippy::too_many_arguments)]
    fn bake_planet(s: &PlacedSpecies, a: &[f64; 16], zone_size: f64, f: usize, i0: i32, j0: i32, n: usize) -> RootCache {
        use rayon::prelude::*;
        let rg = crate::planet::radius(a);
        let c = s.cell;
        let detail = crate::planet::planet_detail(a, 0.0);
        let (ie, fe) = edge_cells(rg, c);
        let mid = |i: i32| (i as f64 + n as f64 * 0.5) * c;
        let base = crate::planet::planet_height(a, lattice_dir(rg, f, mid(i0), mid(j0)), detail);
        let salt = s.salt + FACE_SALT * (f as i32 + 1);
        let gz: Vec<f32> = (0..n * n)
            .into_par_iter()
            .map(|v| {
                let (i, j) = (i0 + (v % n) as i32, j0 + (v / n) as i32);
                let h = |m: i32| crate::render::hash3(i.wrapping_add(m.wrapping_mul(613)), j, salt) as f64;
                if h(0) >= s.share {
                    return NO_ROOT;
                }
                let (wx, wy) = (0.25 + 0.5 * h(2), 0.25 + 0.5 * h(3));
                if !owned(i as i64, wx, ie, fe) || !owned(j as i64, wy, ie, fe) {
                    return NO_ROOT;
                }
                let dir = lattice_dir(rg, f, (i as f64 + wx) * c, (j as f64 + wy) * c);
                planet_root(s, a, dir, zone_size, detail).map_or(NO_ROOT, |g| (g - base) as f32)
            })
            .collect();
        RootCache { i0, j0, n, gz, face: f as u32, base }
    }
}

/// On a planet: the ground under the root in the direction `dir` if the species grows there
/// (within its height range above the sea, on its zones, not too steep), else None.
fn planet_root(s: &PlacedSpecies, a: &[f64; 16], dir: V3, zone_size: f64, detail: f64) -> Option<f64> {
    let g = crate::planet::planet_height(a, dir, detail);
    if g - a[7] < s.min_height || g - a[7] > s.max_height {
        return None;
    }
    if s.zones & ALL_ZONES != ALL_ZONES || s.max_slope < 1.0e8 {
        let (zone, _, slope) = crate::planet::planet_zone(a, dir * (crate::planet::radius(a) + g), g, zone_size, detail);
        if s.zones & (1 << zone) == 0 || slope > s.max_slope {
            return None;
        }
    }
    Some(g)
}

impl PlantField {
    /// Planets (`a`: the final parameters): asks for the root caches around the local point
    /// `cam` (the camera) on the face below it and keeps the ready ones.
    pub fn attach_planet_root_caches(&mut self, a: &[f64; 16], cam: V3) {
        if self.kind != crate::compose::PLANET_KIND || cam.length() <= 0.0 {
            return;
        }
        let rg = crate::planet::radius(a);
        let f = face_of(cam);
        let uv = lattice(rg, f, cam);
        let n = ROOT_CACHE_CELLS;
        let step = (n / 4) as i32;
        let mut list = Vec::new();
        for s in &self.species {
            let c = s.cell;
            let snap = |x: f64| ((x / c).floor() as i32).div_euclid(step) * step - (n as i32) / 2 + step / 2;
            let (i0, j0) = (snap(uv[0]), snap(uv[1]));
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            for v in a.iter().chain([&c, &s.share, &s.min_height, &s.max_height, &s.max_slope, &self.zone_size]) {
                v.to_bits().hash(&mut hs);
            }
            ("planet", s.salt, s.zones, f, i0, j0, n).hash(&mut hs);
            let (sc, a2, zone) = (s.clone(), *a, self.zone_size);
            list.push(root_bakes::request(hs.finish(), move || RootCache::bake_planet(&sc, &a2, zone, f, i0, j0, n)));
        }
        self.roots = Some(list);
    }

    /// Nearest plant on the planet `a` to its local point `q` within `limit`, the ground with
    /// `detail` octaves (mirrors march.wgsl `plant_de_planet`; the rest as
    /// [`PlantField::nearest`]). Per species and per face near the point the 5 × 5 lattice
    /// cells around it; the lattice's stretch ([`LATTICE_SHRINK`], [`LATTICE_STRETCH`]) keeps
    /// the culls lower bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn nearest_planet(&self, a: &[f64; 16], q: V3, detail: f64, phase: f64, limit: f64, min_size: f64, far_size: f64) -> Option<PlantHit> {
        let level = ((sample_u() * FAR_LEVELS.len() as f64) as usize).min(FAR_LEVELS.len() - 1);
        let mut best = PlantHit { d: limit, species: 0, leaf: false, height: 0.0, mesh: None };
        let rg = crate::planet::radius(a);
        let r = q.length().max(rg * 1e-6);
        let u = q * (1.0 / r);
        let alt = r - rg;
        let (steep, top) = crate::planet::bounds(a, detail);
        let tallest = self.species.iter().map(|s| s.height * s.template.top).fold(0.0, f64::max);
        if alt - top - tallest >= limit {
            return None;
        }
        let hq = crate::planet::planet_height(a, u, detail);
        let top_at = |x: f64| top.min(hq + steep * x);
        // Points on the ground and the point: the way between two directions is at least this
        // radius times the sine of their angle.
        let near = (rg - top).min(r);
        let umax = u.x.abs().max(u.y.abs()).max(u.z.abs());
        let caches = self.roots.as_ref();
        for (k, s) in self.species.iter().enumerate() {
            let t = &s.template;
            if t.segs.is_empty() {
                continue;
            }
            let above = alt - top - s.height * t.top;
            if above >= best.d {
                continue;
            }
            let c = s.cell;
            let (ie, fe) = edge_cells(rg, c);
            let reach_max = s.height * (t.radius + PLANT_SWAY * s.sway * t.top * t.top);
            let cache = caches.and_then(|r| r.get(k)).and_then(|r| r.as_ref());
            for f in 0..6 {
                let (un, us, ut) = face_parts(f, u);
                if un <= 0.0 {
                    continue;
                }
                // The face's ground is at least this far (0 on the point's own face): beyond the
                // plane between the two faces.
                let gap = near * (umax - un) / std::f64::consts::SQRT_2;
                if (gap - reach_max).max(above) >= best.d {
                    continue;
                }
                let (uq, vq) = (rg * (us / un).atan(), rg * (ut / un).atan());
                let (ci, cj) = ((uq / c).floor() as i64, (vq / c).floor() as i64);
                let edge = (uq - (ci - 2) as f64 * c).min((ci + 3) as f64 * c - uq).min(vq - (cj - 2) as f64 * c).min((cj + 3) as f64 * c - vq);
                // The slope bound along the lattice, stretched like the other culls.
                let local = super::local_gap(alt - hq - s.height * t.top, steep * LATTICE_STRETCH, reach_max);
                let far = (LATTICE_SHRINK * (edge + 0.25 * c) - reach_max).max(above).max(gap - reach_max).max(local);
                if far < best.d {
                    best = PlantHit { d: far, species: k, leaf: false, height: 0.0, mesh: None };
                }
                if alt - top_at(LATTICE_STRETCH * 3.6 * c) - s.height * t.top >= best.d {
                    continue;
                }
                let (ax, ay) = lattice_axes(f, u);
                let e1 = (face_axes(f).1 - u * us).normalize();
                let e2 = u.cross(e1);
                let salt = s.salt + FACE_SALT * (f as i32 + 1);
                for &(di, dj) in &CELL_ORDER {
                    let (i, j) = (ci + di as i64, cj + dj as i64);
                    let (ox, oy) = ((uq - (i as f64 + 0.5) * c).abs(), (vq - (j as f64 + 0.5) * c).abs());
                    let gx = (ox - 0.25 * c).max(0.0);
                    let gy = (oy - 0.25 * c).max(0.0);
                    let up = alt - top_at(LATTICE_STRETCH * ((ox + 0.25 * c).powi(2) + (oy + 0.25 * c).powi(2)).sqrt()) - s.height * t.top;
                    if (LATTICE_SHRINK * (gx * gx + gy * gy).sqrt() - reach_max).max(up) >= best.d {
                        continue;
                    }
                    let (ii, jj) = (i as i32, j as i32);
                    let h = |m: i32| crate::render::hash3(ii.wrapping_add(m.wrapping_mul(613)), jj, salt) as f64;
                    let h0 = h(0);
                    if h0 >= s.share {
                        continue;
                    }
                    if s.clumping > 0.0 {
                        let pc = c / (CLUMP_METRES * self.unit);
                        let clump = (2.5 * crate::compose::water_noise(i as f64 * pc + 3.7, j as f64 * pc + 9.1) - 1.0).clamp(0.0, 1.0);
                        if h0 >= s.share * (1.0 + (clump - 1.0) * s.clumping) {
                            continue;
                        }
                    }
                    let (wx, wy) = (0.25 + 0.5 * h(2), 0.25 + 0.5 * h(3));
                    if !owned(i, wx, ie, fe) || !owned(j, wy, ie, fe) {
                        continue;
                    }
                    let size = s.height * (1.0 - s.variation * h(1));
                    // From the point to the root along the ground.
                    let tv = ax * ((i as f64 + wx) * c - uq) + ay * ((j as f64 + wy) * c - vq);
                    let reach = size * (t.radius + PLANT_SWAY * s.sway * t.top * t.top);
                    let side = tv.length();
                    if (side - reach).max(alt - top_at(side) - size * t.top) >= best.d {
                        continue;
                    }
                    let cached = cache.filter(|rc| rc.face == f as u32).and_then(|rc| rc.at(ii, jj).map(|g| (g, rc.base)));
                    let ground = match cached {
                        Some((g, _)) if (g as f64) <= NO_ROOT_BELOW => continue,
                        Some((g, base)) => base + g as f64,
                        None => match planet_root(s, a, (q + tv).normalize(), self.zone_size, detail) {
                            Some(g) => g,
                            None => continue,
                        },
                    };
                    let o = v3(-tv.dot(e1), -tv.dot(e2), alt - ground);
                    if let Some(hit) = self.plant_hit(k, size, o, h(4), h(5), phase, best.d, level, min_size, far_size) {
                        best = hit;
                    }
                }
            }
        }
        (best.d < limit).then_some(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lattice_stretch_stays_in_its_bounds() {
        let rg = 1.0;
        let n = 81;
        let (mut lo, mut hi) = (f64::MAX, 0.0f64);
        for f in 0..6 {
            for i in 0..n {
                for j in 0..n {
                    let e = 0.8;
                    let (uu, vv) = (-e + 2.0 * e * i as f64 / (n - 1) as f64, -e + 2.0 * e * j as f64 / (n - 1) as f64);
                    let u = lattice_dir(rg, f, uu, vv);
                    let (ax, ay) = lattice_axes(f, u);
                    // Singular values of the 3 × 2 map from the Gram matrix.
                    let (p, qq, r) = (ax.dot(ax), ay.dot(ay), ax.dot(ay));
                    let m = 0.5 * (p + qq);
                    let d = (0.25 * (p - qq).powi(2) + r * r).sqrt();
                    lo = lo.min((m - d).sqrt());
                    hi = hi.max((m + d).sqrt());
                    // The axes match the lattice's derivative.
                    let h = 1e-6;
                    let du = (lattice_dir(rg, f, uu + h, vv) - lattice_dir(rg, f, uu - h, vv)) * (rg / (2.0 * h));
                    assert!((du - ax).length() < 1e-6, "{du:?} {ax:?}");
                    let back = lattice(rg, f, u);
                    assert!((back[0] - uu).abs() < 1e-12 && (back[1] - vv).abs() < 1e-12);
                }
            }
        }
        assert!(lo >= LATTICE_SHRINK && hi <= LATTICE_STRETCH, "{lo} {hi}");
    }

    #[test]
    fn every_direction_has_one_face() {
        let rg = 2.0;
        for k in 1..20000 {
            let x = k as f64;
            let u = v3((x * 0.618034).fract() * 2.0 - 1.0, (x * 0.754878).fract() * 2.0 - 1.0, (x * 0.569840).fract() * 2.0 - 1.0).normalize();
            let c = 0.013;
            let (ie, fe) = edge_cells(rg, c);
            let owners = (0..6)
                .filter(|&f| {
                    let (n, _, _) = face_parts(f, u);
                    if n <= 0.0 {
                        return false;
                    }
                    let uv = lattice(rg, f, u);
                    let (cl, fr) = split(c, uv);
                    owned(cl[0], fr[0], ie, fe) && owned(cl[1], fr[1], ie, fe)
                })
                .count();
            assert_eq!(owners, 1, "{u:?}");
            let f = face_of(u);
            assert!(face_parts(f, u).0 > 0.0);
        }
    }

    /// The planet's plants keep a distance bound, also across the cube's edges and corners.
    #[test]
    fn planet_plants_stay_a_distance_bound() {
        let a = crate::compose::Primitive::defaults().into_iter().find(|p| p.index() == crate::compose::PLANET_KIND).unwrap().params();
        let rg = crate::planet::radius(&a);
        let unit = rg * crate::planet::PLANET_METRE;
        let mut species: Vec<PlantSpecies> = ["Pine", "Grass tuft", "Bush"].iter().map(|n| PlantSpecies::preset(n).unwrap()).collect();
        for (s, (h, sp)) in species.iter_mut().zip([(12.0, 6.0), (0.6, 0.5), (2.0, 2.5)]) {
            s.height = h;
            s.spacing = sp;
            s.zones = ALL_ZONES;
            s.max_slope = 90.0;
            s.density = 0.9;
        }
        let field = PlantField::scaled(&species, crate::compose::PLANET_KIND, 1.0, 0.0, unit).unwrap();
        let detail = crate::planet::planet_detail(&a, 0.0);
        // Around a face's middle, an edge and a corner.
        let spots = [v3(1.0, 0.1, 0.2), v3(1.0, 1.0, 0.3), v3(1.0, -1.0, 1.0)];
        let mut checked = 0;
        for (n, spot) in spots.iter().enumerate() {
            let base = spot.normalize();
            let (t1, t2) = crate::planet::tangents(base);
            for i in 0..600 {
                let x = (i + 1000 * n) as f64;
                let (sx, sy) = (((x * 0.618034).fract() - 0.5) * 30.0, ((x * 0.754878).fract() - 0.5) * 30.0);
                let dir = (base + (t1 * sx + t2 * sy) * (unit / rg)).normalize();
                let g = crate::planet::planet_height(&a, dir, detail);
                let p = dir * (rg + g + (x * 0.569840).fract() * 14.0 * unit);
                let Some(h) = field.nearest_planet(&a, p, detail, 1.3, 1e9, 0.0, 0.0) else { continue };
                if h.d <= 1e-3 * unit {
                    continue;
                }
                checked += 1;
                for k in 0..26 {
                    let dv = v3(((k % 3) as f64) - 1.0, ((k / 3 % 3) as f64) - 1.0, ((k / 9) as f64) - 1.0 + if k == 13 { 1.0 } else { 0.0 });
                    let qp = p + dv.normalize() * (h.d * 0.98);
                    let inside = field.nearest_planet(&a, qp, detail, 1.3, 1e9, 0.0, 0.0).is_some_and(|g| g.d < -1e-12);
                    assert!(!inside, "bound {} at {p:?} reaches into a plant at {qp:?}", h.d / unit);
                }
            }
        }
        assert!(checked > 600, "{checked}");
    }
}
