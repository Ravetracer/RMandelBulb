// SPDX-License-Identifier: LGPL-2.1-or-later

//! Flocks and swarms: birds, bats and insects in the air, fish under the water.
//!
//! Every flock is a boid simulation (separation from the nearest neighbors, alignment with
//! them, cohesion toward them, a little wandering) that runs on the CPU in fixed steps of
//! [`STEP`] seconds from time 0, deterministic from the flock's seed: the same scene and time
//! give the same flock on every computer, in every frame order. The boids keep their
//! clearance from the scene's surfaces (the distance estimate ahead of them and its gradient),
//! stay above the sea (fish below it), and roam a box, fly to a target or follow a path.
//!
//! States are cached per simulation (flock settings and obstacles) with checkpoints every
//! [`CHECKPOINT`] steps, so frames of an animation continue from the previous ones. Short
//! steps run where they are asked for (deterministic for renders); long ones run in the
//! background like the plant bakes ([`generation`] changes when one finishes; [`load`] waits
//! for them).
//!
//! The boids are small distance-field shapes (body, wings or fins) joined to the scene after
//! the objects and the plants, before the water ([`FlockField::nearest`], mirrored by
//! march.wgsl `flock_de`); their pose (heading, banking, wing beat or tail swing) comes from
//! the simulation at the frame's time.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::fractal::{Evaluator, Program};
use crate::math::{V3, v3};
use crate::render::{hash3, value_noise};

/// Most flocks drawn in a scene.
pub const MAX_FLOCKS: usize = 4;
/// Most boids of one flock.
pub const MAX_BOIDS: u32 = 2000;
/// Simulation step (seconds).
pub const STEP: f64 = 1.0 / 60.0;
/// Steps between cached states.
pub const CHECKPOINT: u64 = 60;
/// Longest simulated time (seconds).
pub const MAX_TIME: f64 = 3600.0;
/// Neighbors each boid follows (starlings watch about seven).
const NEIGHBORS: usize = 7;
/// Color values from here on are flock colors: `FLOCK_COLOR + 2 × flock + part + shade`
/// (below `plants::PLANT_COLOR`; march.wgsl `FLOCK_COLOR`).
pub const FLOCK_COLOR: f64 = 60_000.0;

/// What a flock is made of: the shape and its motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlockKind {
    #[default]
    Birds,
    Bats,
    Insects,
    Fish,
}

impl FlockKind {
    pub const ALL: [FlockKind; 4] = [FlockKind::Birds, FlockKind::Bats, FlockKind::Insects, FlockKind::Fish];

    pub fn index(self) -> u32 {
        self as u32
    }

    pub fn label(self) -> &'static str {
        match self {
            FlockKind::Birds => "Birds",
            FlockKind::Bats => "Bats",
            FlockKind::Insects => "Insects",
            FlockKind::Fish => "Fish",
        }
    }

    /// Farthest point of the shape from its center, in body lengths (wings at any beat).
    pub fn reach(self) -> f64 {
        match self {
            FlockKind::Birds | FlockKind::Bats => 1.0,
            FlockKind::Insects => 0.7,
            FlockKind::Fish => 0.72,
        }
    }

    /// Lives in the water (stays below the sea).
    pub fn swims(self) -> bool {
        self == FlockKind::Fish
    }

    /// A typical body length in metres (flocks added around a planet).
    pub fn metres(self) -> f64 {
        match self {
            FlockKind::Birds => 0.35,
            FlockKind::Bats => 0.25,
            FlockKind::Insects => 0.015,
            FlockKind::Fish => 0.4,
        }
    }
}

/// Where a flock goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Follow {
    /// Roams the box (`center`, `extent`).
    #[default]
    Roam,
    /// Flies toward `target` (keyframe it to lead the flock).
    Target,
    /// Follows a closed path through `path` at `path_speed`.
    Path,
}

impl Follow {
    pub const ALL: [Follow; 3] = [Follow::Roam, Follow::Target, Follow::Path];

    pub fn label(self) -> &'static str {
        match self {
            Follow::Roam => "Roam the box",
            Follow::Target => "Fly to a target",
            Follow::Path => "Follow a path",
        }
    }
}

/// A flock or swarm (`Scene::flocks`). Distances in body lengths unless noted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flock {
    pub enabled: bool,
    pub name: String,
    pub kind: FlockKind,
    pub count: u32,
    pub seed: u32,
    /// Body length (scene units) and its variation (0..1, smaller ones).
    pub size: f64,
    pub size_variation: f64,
    /// Cruising speed (body lengths per second) and how quickly a boid turns (accelerations
    /// up to this many speeds per second).
    pub speed: f64,
    pub agility: f64,
    /// Rule weights.
    pub separation: f64,
    pub alignment: f64,
    pub cohesion: f64,
    pub wander: f64,
    /// Distance kept from the neighbors and how far a boid sees them.
    pub spacing: f64,
    pub view: f64,
    /// Distance kept from surfaces (and the sea).
    pub clearance: f64,
    /// The box the flock starts in and roams (scene units: center and half sizes).
    pub center: [f64; 3],
    pub extent: [f64; 3],
    pub follow: Follow,
    /// Target (scene units) and how strongly the boids head for it.
    pub target: [f64; 3],
    pub pull: f64,
    /// Path points (scene units, a closed loop) and the leader's speed along it (units per
    /// second).
    pub path: Vec<[f64; 3]>,
    pub path_speed: f64,
    /// Wing beats (tail swings) per second and their size (0..1).
    pub beat: f64,
    pub flap: f64,
    /// Body and wing (fin) colors, and how much darker single boids may be (0..1).
    pub body_color: [f32; 3],
    pub wing_color: [f32; 3],
    pub shade: f64,
    /// Seconds since the flock started (animations advance it by 1 per second).
    pub time: f64,
    /// An animal of the built-in model library ([`crate::assets`], by name) drawn instead of
    /// the simple shape; its poses follow the wing or tail beats. Empty: the simple shape.
    pub model: String,
}

impl Default for Flock {
    fn default() -> Self {
        Flock::preset(FlockKind::Birds)
    }
}

impl Flock {
    /// Settings that suit `kind`.
    pub fn preset(kind: FlockKind) -> Flock {
        let base = Flock {
            enabled: true,
            name: kind.label().into(),
            kind,
            count: 120,
            seed: 1,
            size: 0.03,
            size_variation: 0.2,
            speed: 12.0,
            agility: 1.5,
            separation: 1.5,
            alignment: 1.0,
            cohesion: 0.8,
            wander: 0.3,
            spacing: 2.5,
            view: 12.0,
            clearance: 6.0,
            center: [0.0, 0.0, 1.8],
            // About 20 body lengths across sideways: wider boxes scatter the boids beyond each
            // other's view, and they fly as several separate groups.
            extent: [0.6, 0.6, 0.2],
            follow: Follow::Roam,
            target: [0.0, 0.0, 1.8],
            pull: 1.0,
            path: Vec::new(),
            path_speed: 0.3,
            beat: 4.0,
            flap: 1.0,
            body_color: [0.16, 0.15, 0.14],
            wing_color: [0.09, 0.09, 0.1],
            shade: 0.3,
            time: 8.0,
            model: String::new(),
        };
        match kind {
            FlockKind::Birds => base,
            FlockKind::Bats => Flock { count: 80, size: 0.025, speed: 10.0, agility: 2.5, alignment: 0.5, wander: 0.8, beat: 8.0, body_color: [0.12, 0.09, 0.08], wing_color: [0.07, 0.05, 0.05], ..base },
            FlockKind::Insects => Flock {
                count: 300,
                size: 0.006,
                size_variation: 0.3,
                speed: 15.0,
                agility: 4.0,
                separation: 1.0,
                alignment: 0.2,
                cohesion: 1.5,
                wander: 1.5,
                spacing: 3.0,
                view: 20.0,
                extent: [0.3, 0.3, 0.3],
                beat: 60.0,
                body_color: [0.08, 0.07, 0.05],
                wing_color: [0.7, 0.75, 0.8],
                ..base
            },
            FlockKind::Fish => Flock {
                count: 150,
                size: 0.04,
                speed: 4.0,
                agility: 1.2,
                alignment: 1.5,
                cohesion: 1.0,
                wander: 0.2,
                spacing: 2.0,
                view: 8.0,
                clearance: 4.0,
                center: [0.0, 0.0, -0.8],
                extent: [1.5, 1.5, 0.4],
                target: [0.0, 0.0, -0.8],
                beat: 2.5,
                body_color: [0.55, 0.6, 0.65],
                wing_color: [0.35, 0.4, 0.5],
                ..base
            },
        }
    }

    /// Drawn at all.
    pub fn active(&self) -> bool {
        self.enabled && self.count > 0 && self.size > 0.0
    }

    fn boids(&self) -> usize {
        self.count.clamp(1, MAX_BOIDS) as usize
    }

    /// The settings the motion depends on (looks left out).
    fn motion(&self) -> Flock {
        let d = Flock::preset(self.kind);
        Flock { name: String::new(), time: 0.0, size_variation: 0.0, beat: 0.0, flap: 0.0, body_color: d.body_color, wing_color: d.wing_color, shade: 0.0, model: String::new(), ..self.clone() }
    }
}

/// The flocks of a scene that are drawn: (index into `Scene::flocks`, flock).
pub fn drawn(scene: &crate::Scene) -> Vec<(usize, &Flock)> {
    scene.flocks.iter().enumerate().filter(|(_, f)| f.active()).take(MAX_FLOCKS).collect()
}

// ---------------------------------------------------------------------------------------------
// Simulation

/// The boids at one step.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub step: u64,
    pub pos: Vec<V3>,
    pub vel: Vec<V3>,
    /// Smoothed steering acceleration (for banking).
    pub acc: Vec<V3>,
}

/// The sea the boids keep above (fish below it).
#[derive(Clone, Copy, Debug)]
enum Sea {
    /// A flat sea: a point on its mean plane and its up direction.
    Plane(V3, V3),
    /// A planet's sea: its center and radius.
    Sphere(V3, f64),
}

impl Sea {
    /// The height of `p` over the sea and the up direction there.
    fn height(self, p: V3) -> (f64, V3) {
        match self {
            Sea::Plane(c, n) => ((p - c).dot(n), n),
            Sea::Sphere(c, r) => {
                let d = p - c;
                let l = d.length().max(1e-300);
                (l - r, d * (1.0 / l))
            }
        }
    }
}

/// What a flock moves through: the scene's surfaces without flocks, plants and water.
struct Sim {
    flock: Flock,
    prog: Program,
    sea: Option<Sea>,
    /// The center of the scene's planet: up points away from it (else up is +z).
    planet: Option<V3>,
}

/// The scene the boids avoid: no flocks (no recursion), no plants (baked in the background, so
/// they would make the motion depend on timing), no water (the sea is a plane of its own).
fn obstacle_scene(scene: &crate::Scene, water: bool) -> crate::Scene {
    let mut s = scene.clone();
    s.flocks.clear();
    s.animation = None;
    s.plant_cover = Default::default();
    for o in &mut s.objects {
        o.cover = Default::default();
        o.plants.clear();
    }
    if !water {
        s.objects.retain(|o| !matches!(o.shape, crate::compose::Shape::Primitive(crate::compose::Primitive::Water { .. })));
    }
    s
}

/// Hash of what a flock's motion depends on.
fn sim_key(scene: &crate::Scene, k: usize) -> Option<u64> {
    let f = scene.flocks.get(k)?;
    let mut s = obstacle_scene(scene, true);
    // Looks and the view do not move the boids.
    for o in &mut s.objects {
        o.material = Default::default();
        o.name.clear();
    }
    let shape = serde_json::to_string(&(&s.fractal, &s.objects, &s.groups, &s.cut)).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    shape.hash(&mut h);
    serde_json::to_string(&f.motion()).ok()?.hash(&mut h);
    Some(h.finish())
}

/// Unit gradient of the estimate at `p` (tetrahedron differences, offset `e`).
fn gradient(ev: &mut Evaluator, p: V3, e: f64, h: f64) -> Option<V3> {
    let ks = [v3(1.0, -1.0, -1.0), v3(-1.0, -1.0, 1.0), v3(-1.0, 1.0, -1.0), v3(1.0, 1.0, 1.0)];
    let mut g = V3::ZERO;
    for k in ks {
        g += k * ev.de(p + k * e, h);
    }
    let l = g.length();
    (l > 1e-300 && l.is_finite()).then(|| g * (1.0 / l))
}

/// A random number 0..1 for boid `i`, draw `m` of the flock (`seed`).
fn rnd(seed: u32, i: usize, m: i32) -> f64 {
    hash3(i as i32, m, (seed as i32).wrapping_mul(7919) ^ 0x51ed) as f64
}

/// Point at `s` of a closed Catmull-Rom loop through `pts`, `s` in path lengths along the
/// chords.
pub fn path_point(pts: &[[f64; 3]], s: f64) -> V3 {
    let n = pts.len();
    match n {
        0 => return V3::ZERO,
        1 => return V3::from(pts[0]),
        _ => {}
    }
    let p = |i: usize| V3::from(pts[i % n]);
    let lens: Vec<f64> = (0..n).map(|i| (p(i + 1) - p(i)).length()).collect();
    let total: f64 = lens.iter().sum();
    if total <= 1e-12 {
        return p(0);
    }
    let mut s = s.rem_euclid(total);
    let mut i = 0;
    while i + 1 < n && s > lens[i] {
        s -= lens[i];
        i += 1;
    }
    let t = if lens[i] > 1e-12 { (s / lens[i]).clamp(0.0, 1.0) } else { 0.0 };
    let (p0, p1, p2, p3) = (p(i + n - 1), p(i), p(i + 1), p(i + 2));
    let (t2, t3) = (t * t, t * t * t);
    (p1 * 2.0 + (p2 - p0) * t + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2 + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3) * 0.5
}

/// The boids within `view` sorted into cells of that size (filled in index order, so the
/// neighbor search is deterministic).
struct Neighbors {
    cell: f64,
    cells: HashMap<[i64; 3], Vec<u32>>,
}

impl Neighbors {
    fn new(pos: &[V3], cell: f64) -> Neighbors {
        let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
        for (i, p) in pos.iter().enumerate() {
            cells.entry(Self::key(*p, cell)).or_default().push(i as u32);
        }
        Neighbors { cell, cells }
    }

    fn key(p: V3, cell: f64) -> [i64; 3] {
        [p.x, p.y, p.z].map(|v| (v / cell).floor() as i64)
    }

    /// The nearest `NEIGHBORS` boids to boid `i` within one cell size: (squared distance,
    /// index), nearest first, ties by index.
    fn nearest(&self, pos: &[V3], i: usize) -> ([(f64, u32); NEIGHBORS], usize) {
        let p = pos[i];
        let c = Self::key(p, self.cell);
        let r2 = self.cell * self.cell;
        let mut best = [(f64::MAX, u32::MAX); NEIGHBORS];
        let mut n = 0;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(list) = self.cells.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else { continue };
                    for &j in list {
                        if j as usize == i {
                            continue;
                        }
                        let d = pos[j as usize] - p;
                        let d2 = d.dot(d);
                        if d2 >= r2 || (n == NEIGHBORS && (d2, j) >= best[NEIGHBORS - 1]) {
                            continue;
                        }
                        // Insert sorted.
                        let mut k = n.min(NEIGHBORS - 1);
                        best[k] = (d2, j);
                        while k > 0 && best[k] < best[k - 1] {
                            best.swap(k, k - 1);
                            k -= 1;
                        }
                        n = (n + 1).min(NEIGHBORS);
                    }
                }
            }
        }
        (best, n)
    }
}

impl Sim {
    fn new(scene: &crate::Scene, k: usize) -> Result<Sim, String> {
        let flock = scene.flocks.get(k).ok_or("no such flock")?.clone();
        for o in scene.objects.iter().filter(|o| o.enabled) {
            if let crate::compose::Shape::Model(m) = &o.shape {
                crate::mesh::get(&m.path, &m.options)?;
            }
        }
        let wet = Program::for_scene(&obstacle_scene(scene, true));
        let sea = wet.sea_plane().map(|(c, n, _)| Sea::Plane(c, n)).or_else(|| wet.planet_sea().map(|(c, r)| Sea::Sphere(c, r)));
        let prog = Program::for_scene(&obstacle_scene(scene, false));
        Ok(Sim { flock, prog, sea, planet: planet_center(scene) })
    }

    /// The box's axes around a planet: the ground frame at its center (east, north, up).
    /// Without a planet the box keeps the world axes.
    fn box_axes(&self) -> Option<[V3; 3]> {
        self.planet?;
        let up = self.up(V3::from(self.flock.center));
        let (e1, e2) = crate::planet::tangents(up);
        Some([e1, e2, up])
    }

    /// Up at `p`: away from the planet's center, else +z.
    fn up(&self, p: V3) -> V3 {
        up_at(self.planet, p)
    }

    /// Body length (scene units).
    fn len(&self) -> f64 {
        self.flock.size.abs().max(1e-9)
    }

    /// Cruising speed (scene units per second).
    fn cruise(&self) -> f64 {
        (self.flock.speed.abs() * self.len()).max(1e-9)
    }

    /// The point the flock heads for at time `t` (Target / Path).
    /// The point the flock heads for at time `t` (Target / Path) and its velocity.
    fn goal(&self, t: f64) -> Option<(V3, V3)> {
        let f = &self.flock;
        match f.follow {
            Follow::Roam => None,
            Follow::Target => Some((V3::from(f.target), V3::ZERO)),
            Follow::Path if f.path.len() < 2 => Some((V3::from(f.path.first().copied().unwrap_or(f.target)), V3::ZERO)),
            Follow::Path => {
                let (s, ds) = (t * f.path_speed, 0.01 * f.path_speed.abs().max(1e-6));
                let g = path_point(&f.path, s);
                Some((g, (path_point(&f.path, s + ds) - g) * (f.path_speed.abs() / ds)))
            }
        }
    }

    /// Radius of the flock packed at its spacing: the goal pulls only beyond it.
    fn radius(&self) -> f64 {
        let f = &self.flock;
        f.spacing.abs().max(1.0) * self.len() * (f.boids() as f64).cbrt()
    }

    /// Surface clearance at `p` (the distance estimate; the sea counts too).
    fn clear(&self, ev: &mut Evaluator, p: V3) -> f64 {
        let mut d = ev.de(p, 0.02 * self.len());
        if let Some(sea) = self.sea {
            let h = sea.height(p).0;
            d = d.min(if self.flock.kind.swims() { -h - self.len() } else { h });
        }
        d
    }

    fn start(&self) -> State {
        let f = &self.flock;
        let n = f.boids();
        let (c, e) = (V3::from(f.center), V3::from(f.extent.map(f64::abs)));
        let axes = self.box_axes();
        let speed = self.cruise();
        let pos: Vec<V3> = (0..n)
            .into_par_iter()
            .map_init(
                || self.prog.evaluator(),
                |ev, i| {
                    // The candidate farthest from the surfaces (an escape-time fractal has no
                    // distance inside).
                    let mut best = (f64::MIN, c);
                    for a in 0..6 {
                        let u = |m: i32| 2.0 * rnd(f.seed, i, 3 * a + m) - 1.0;
                        let p = match axes {
                            Some([a, b, up]) => c + a * (u(0) * e.x) + b * (u(1) * e.y) + up * (u(2) * e.z),
                            None => c + v3(u(0) * e.x, u(1) * e.y, u(2) * e.z),
                        };
                        let d = self.clear(ev, p);
                        if d > best.0 {
                            best = (d, p);
                        }
                        if d > f.clearance * self.len() {
                            break;
                        }
                    }
                    best.1
                },
            )
            .collect();
        let vel = (0..n)
            .map(|i| {
                let yaw = std::f64::consts::TAU * rnd(f.seed, i, 40);
                let pitch = 0.4 * (rnd(f.seed, i, 41) - 0.5);
                // Along the ground around a planet.
                let (e1, e2, up) = match self.planet {
                    Some(_) => {
                        let up = self.up(pos[i]);
                        let (e1, e2) = crate::planet::tangents(up);
                        (e1, e2, up)
                    }
                    None => (v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)),
                };
                (e1 * (pitch.cos() * yaw.cos()) + e2 * (pitch.cos() * yaw.sin()) + up * pitch.sin()) * speed
            })
            .collect();
        State { step: 0, pos, vel, acc: vec![V3::ZERO; n] }
    }

    fn step(&self, s: &State) -> State {
        let f = &self.flock;
        let len = self.len();
        let speed = self.cruise();
        let view = f.view.abs().max(0.1) * len;
        let spacing = f.spacing.abs() * len;
        let clearance = f.clearance.abs() * len;
        let t = s.step as f64 * STEP;
        let goal = self.goal(t);
        let grid = Neighbors::new(&s.pos, view);
        let (c, e) = (V3::from(f.center), V3::from(f.extent.map(|v| v.abs().max(1e-9))));
        let axes = self.box_axes();
        let max_acc = f.agility.abs() * speed;
        let radius = self.radius();
        let next: Vec<(V3, V3, V3)> = (0..s.pos.len())
            .into_par_iter()
            .map_init(
                || self.prog.evaluator(),
                |ev, i| {
                    let (p, v) = (s.pos[i], s.vel[i]);
                    let vn = if v.length() > 1e-12 { v.normalize() } else { v3(1.0, 0.0, 0.0) };
                    let mut steer = V3::ZERO;
                    // The nearest neighbors: apart, along, together.
                    let (near, n) = grid.nearest(&s.pos, i);
                    if n > 0 {
                        let (mut sep, mut avg_v, mut avg_p) = (V3::ZERO, V3::ZERO, V3::ZERO);
                        for &(d2, j) in &near[..n] {
                            let (q, w) = (s.pos[j as usize], s.vel[j as usize]);
                            avg_v += w;
                            avg_p += q;
                            let d = d2.sqrt();
                            if d < spacing && d > 1e-12 {
                                sep += (p - q) * ((spacing - d) / (spacing * d));
                            }
                        }
                        let inv = 1.0 / n as f64;
                        steer += sep * f.separation;
                        steer += (avg_v * inv - v) * (f.alignment / speed);
                        steer += (avg_p * inv - p) * (f.cohesion / view);
                    }
                    // Wandering: slow noise per boid.
                    if f.wander != 0.0 {
                        let w = t * 0.8;
                        let nz = |m: f64| 2.0 * value_noise([w + i as f64 * 7.31, m * 13.7 + i as f64 * 0.19, f.seed as f64 * 0.37]) - 1.0;
                        // Half as much up and down.
                        let (wn, up) = (v3(nz(1.0), nz(2.0), nz(3.0)), self.up(p));
                        steer += (wn - up * (0.5 * wn.dot(up))) * f.wander;
                    }
                    // The box or the goal.
                    match goal {
                        None => {
                            let back = |a: f64| -(a.abs() - 0.75).max(0.0) * 4.0 * a.signum();
                            match axes {
                                // Around a planet the box lies along the ground.
                                Some([a, b, up]) => {
                                    let d = p - c;
                                    steer += a * back(d.dot(a) / e.x) + b * back(d.dot(b) / e.y) + up * back(d.dot(up) / e.z);
                                }
                                None => {
                                    let u = [(p.x - c.x) / e.x, (p.y - c.y) / e.y, (p.z - c.z) / e.z];
                                    steer += V3::from(u.map(back));
                                }
                            }
                        }
                        Some((g, gv)) => {
                            // Toward the goal from beyond the flock's radius, along its motion.
                            let d = g - p;
                            let l = d.length();
                            if l > radius {
                                steer += d * (f.pull / l * ((l - radius) / view).min(1.0));
                            }
                            if gv.length() > 1e-12 {
                                steer += (gv.normalize() * speed - v) * (0.5 * f.pull / speed);
                            }
                        }
                    }
                    // Surfaces ahead.
                    if clearance > 0.0 {
                        let ahead = p + vn * (0.5 * clearance);
                        let d = ev.de(ahead, 0.02 * len);
                        if d < clearance {
                            let k = (1.0 - d / clearance).powi(2) * 6.0;
                            match gradient(ev, ahead, 0.1 * clearance, 0.02 * len) {
                                Some(nrm) => {
                                    steer += nrm * k;
                                    let into = vn.dot(nrm);
                                    if into < 0.0 {
                                        steer += nrm * (-into * k);
                                    }
                                }
                                None => steer += vn * -k,
                            }
                        }
                        // The sea: birds above, fish below.
                        if let Some(sea) = self.sea {
                            let (hs, sn) = sea.height(p);
                            let (h, up) = if f.kind.swims() { (-hs - len, sn * -1.0) } else { (hs, sn) };
                            if h < clearance {
                                steer += up * ((1.0 - h / clearance).powi(2) * 6.0);
                            }
                        }
                    }
                    let mut acc = steer * max_acc;
                    let al = acc.length();
                    if al > 3.0 * max_acc {
                        acc = acc * (3.0 * max_acc / al);
                    }
                    let mut nv = v + acc * STEP;
                    // Back toward the cruising speed, within 0.6..1.4 of it.
                    let l = nv.length();
                    if l < 1e-12 {
                        nv = vn * speed;
                    } else {
                        let target = (l + (speed - l) * (STEP * 2.0)).clamp(0.6 * speed, 1.4 * speed);
                        nv = nv * (target / l);
                    }
                    let a = s.acc[i] + (acc - s.acc[i]) * 0.1;
                    (p + nv * STEP, nv, a)
                },
            )
            .collect();
        let mut out = State { step: s.step + 1, pos: Vec::with_capacity(next.len()), vel: Vec::with_capacity(next.len()), acc: Vec::with_capacity(next.len()) };
        for (p, v, a) in next {
            out.pos.push(p);
            out.vel.push(v);
            out.acc.push(a);
        }
        out
    }
}

/// The step of time `t` and the fraction toward the next.
fn step_of(t: f64) -> (u64, f64) {
    let x = t.clamp(0.0, MAX_TIME) / STEP;
    let n = (x + 1e-9).floor();
    (n as u64, (x - n).max(0.0))
}

// ---------------------------------------------------------------------------------------------
// Poses

/// A boid ready to draw: position (f64: around a planet the GPU takes it relative to the
/// camera), body length, heading (`x`, unit), wing angle (radians; fish: tail phase), up (`z`,
/// unit), shade (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pos: [f64; 3],
    pub size: f32,
    pub x: [f32; 3],
    pub angle: f32,
    pub z: [f32; 3],
    pub shade: f32,
}

/// The center of the scene's planet (world).
fn planet_center(scene: &crate::Scene) -> Option<V3> {
    crate::planet::scene_planet(scene).map(|(o, _)| o.transform.position)
}

/// Up at `p`: away from the planet's center `planet`, else +z.
fn up_at(planet: Option<V3>, p: V3) -> V3 {
    match planet {
        Some(c) if (p - c).length() > 0.0 => (p - c).normalize(),
        _ => v3(0.0, 0.0, 1.0),
    }
}

/// The poses of `flock` at its time from the state of its step (`planet`: the center of the
/// scene's planet, which sets up).
fn poses(flock: &Flock, s: &State, frac: f64, planet: Option<V3>) -> Vec<Pose> {
    let model = flock_model(&flock.model);
    let t = flock.time.clamp(0.0, MAX_TIME);
    let len = flock.size.abs().max(1e-9);
    let speed = (flock.speed.abs() * len).max(1e-9);
    let max_acc = (flock.agility.abs() * speed).max(1e-9);
    let tau = std::f64::consts::TAU;
    (0..s.pos.len())
        .map(|i| {
            let (p, v, a) = (s.pos[i], s.vel[i], s.acc[i]);
            let pos = p + v * (frac * STEP);
            let x = if v.length() > 1e-12 { v.normalize() } else { v3(1.0, 0.0, 0.0) };
            // Banking into turns.
            let lat = a - x * a.dot(x);
            let ll = lat.length() / max_acc;
            let bank = if ll > 1e-12 { lat * (ll.min(1.0) * 1.2 / (ll * max_acc)) } else { V3::ZERO };
            let up0 = up_at(planet, pos);
            let up = up0 + bank;
            let mut z = up - x * up.dot(x);
            if z.length() < 1e-6 {
                z = x.cross(v3(1.0, 0.0, 0.0));
                if z.length() < 1e-6 {
                    z = x.cross(v3(0.0, 1.0, 0.0));
                }
            }
            let z = z.normalize();
            let ph = rnd(flock.seed, i, 50);
            let beat = (tau * (flock.beat * t + ph)).sin();
            let amp = flock.flap.clamp(0.0, 1.0);
            let angle = match flock.kind {
                FlockKind::Birds => {
                    // Flapping when climbing, gliding when diving, now and then by itself.
                    let mood = value_noise([t * 0.4 + i as f64 * 3.7, 0.5, flock.seed as f64 * 0.21]) - 0.5;
                    let g = (0.45 + 2.0 * x.dot(up0) + 1.6 * mood).clamp(0.0, 1.0);
                    0.12 + 0.9 * amp * g * beat
                }
                FlockKind::Bats => 0.1 + 1.05 * amp * beat,
                FlockKind::Insects => 0.3 + 0.9 * amp * beat,
                FlockKind::Fish => (tau * (flock.beat * t + ph)).rem_euclid(tau),
            };
            // Models: the pose of the beat (an index; poses are evenly spaced over one beat).
            let angle = match &model {
                Some(m) if amp > 0.0 => ((tau * (flock.beat * t + ph)).rem_euclid(tau) / tau * m.poses.len() as f64).floor().min(m.poses.len() as f64 - 1.0),
                Some(_) => 0.0,
                None => angle,
            };
            let size = len * (1.0 - flock.size_variation.clamp(0.0, 0.9) * rnd(flock.seed, i, 51));
            Pose { pos: pos.to_array(), size: size as f32, x: x.to_f32(), angle: angle.clamp(-1.4, 7.0) as f32, z: z.to_f32(), shade: (rnd(flock.seed, i, 52) * 0.98) as f32 }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Cache

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Changes whenever a background simulation finishes (renderers then build their program
/// again).
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// State of a flock's simulation.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Ready,
    /// Simulating in the background (0..1).
    Running(f32),
    Failed(String),
}

#[derive(Default)]
struct Entry {
    clock: u64,
    sim: Option<Arc<Sim>>,
    /// Checkpoints (multiples of `CHECKPOINT`) and the latest state.
    states: BTreeMap<u64, Arc<State>>,
    /// A background job runs (its progress).
    job: Option<Arc<AtomicU32>>,
    failed: Option<String>,
}

impl Entry {
    /// The latest state at or before step `n`.
    fn before(&self, n: u64) -> Option<Arc<State>> {
        self.states.range(..=n).next_back().map(|(_, s)| s.clone())
    }

    fn keep(&mut self, s: Arc<State>) {
        if !s.step.is_multiple_of(CHECKPOINT) {
            self.states.retain(|k, _| k.is_multiple_of(CHECKPOINT));
        }
        self.states.insert(s.step, s);
    }
}

struct Cache {
    map: Mutex<HashMap<u64, Entry>>,
    done: Condvar,
    clock: AtomicU64,
}

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Cache { map: Mutex::new(HashMap::new()), done: Condvar::new(), clock: AtomicU64::new(0) })
}

fn lock(c: &Cache) -> MutexGuard<'_, HashMap<u64, Entry>> {
    c.map.lock().unwrap_or_else(|e| e.into_inner())
}

/// Simulations kept.
const KEEP: usize = 8;

fn entry(map: &mut HashMap<u64, Entry>, key: u64) -> &mut Entry {
    if !map.contains_key(&key) {
        while map.len() >= KEEP {
            let oldest = map.iter().filter(|(_, e)| e.job.is_none()).min_by_key(|(_, e)| e.clock).map(|(k, _)| *k);
            match oldest {
                Some(k) => {
                    map.remove(&k);
                }
                None => break,
            }
        }
    }
    let e = map.entry(key).or_default();
    e.clock = cache().clock.fetch_add(1, Ordering::Relaxed);
    e
}

/// Steps `from` on to step `to`, keeping the checkpoints on the way (None: cancelled).
fn advance(key: u64, sim: &Sim, from: Arc<State>, to: u64, progress: Option<&AtomicU32>, cancel: &AtomicBool) -> Option<Arc<State>> {
    let first = from.step;
    let mut s = from;
    while s.step < to {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        s = Arc::new(sim.step(&s));
        if s.step.is_multiple_of(CHECKPOINT) {
            let c = cache();
            if let Some(e) = lock(c).get_mut(&key) {
                e.keep(s.clone());
            }
        }
        if let Some(p) = progress {
            p.store((((s.step - first) as f32) / ((to - first).max(1) as f32)).to_bits(), Ordering::Relaxed);
        }
    }
    let c = cache();
    if let Some(e) = lock(c).get_mut(&key) {
        e.keep(s.clone());
    }
    Some(s)
}

/// The state of flock `k` at step `n`: from the cache, stepped here when it is near a cached
/// state (or `wait`), else None while a background job gets there.
fn state_at(scene: &crate::Scene, k: usize, n: u64, wait: bool) -> Option<Result<Arc<State>, String>> {
    let key = sim_key(scene, k)?;
    let c = cache();
    let mut map = lock(c);
    loop {
        let e = entry(&mut map, key);
        if let Some(err) = &e.failed {
            return Some(Err(err.clone()));
        }
        if e.job.is_none() {
            if let Some(sim) = e.sim.clone() {
                let from = e.before(n).unwrap_or_else(|| Arc::new(State { step: u64::MAX, pos: Vec::new(), vel: Vec::new(), acc: Vec::new() }));
                let near = from.step != u64::MAX && n - from.step <= CHECKPOINT;
                if near || wait {
                    drop(map);
                    let from = if from.step == u64::MAX { Arc::new(sim.start()) } else { from };
                    if from.step == 0
                        && let Some(e) = lock(c).get_mut(&key)
                    {
                        e.keep(from.clone());
                    }
                    return advance(key, &sim, from, n, None, &AtomicBool::new(false)).map(Ok);
                }
            } else if wait {
                // Prepare the simulation here.
                drop(map);
                let sim = Sim::new(scene, k).map(Arc::new);
                map = lock(c);
                let e = entry(&mut map, key);
                match sim {
                    Ok(s) => e.sim = Some(s),
                    Err(err) => e.failed = Some(err),
                }
                continue;
            }
        }
        if wait {
            map = c.done.wait(map).unwrap_or_else(|e| e.into_inner());
            continue;
        }
        if e.job.is_none() {
            let progress = Arc::new(AtomicU32::new(0f32.to_bits()));
            e.job = Some(progress.clone());
            drop(map);
            spawn(scene, k, key, n, progress);
        }
        return None;
    }
}

/// A background job that brings flock `k` to step `n`.
fn spawn(scene: &crate::Scene, k: usize, key: u64, n: u64, progress: Arc<AtomicU32>) {
    // A newer setting of the same flock stops the older job.
    let cancel = Arc::new(AtomicBool::new(false));
    {
        static RUNNING: OnceLock<Mutex<HashMap<usize, Arc<AtomicBool>>>> = OnceLock::new();
        let mut running = RUNNING.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = running.insert(k, cancel.clone()) {
            old.store(true, Ordering::Relaxed);
        }
    }
    let scene = scene.clone();
    let job = move || {
        let c = cache();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
            let cached = lock(c).get(&key).and_then(|e| e.sim.clone());
            let sim = match cached {
                Some(s) => s,
                None => Arc::new(Sim::new(&scene, k)?),
            };
            if let Some(e) = lock(c).get_mut(&key) {
                e.sim = Some(sim.clone());
            }
            let from = lock(c).get(&key).and_then(|e| e.before(n));
            let from = match from {
                Some(s) => s,
                None => {
                    let s = Arc::new(sim.start());
                    if let Some(e) = lock(c).get_mut(&key) {
                        e.keep(s.clone());
                    }
                    s
                }
            };
            advance(key, &sim, from, n, Some(&progress), &cancel);
            Ok(())
        }))
        .unwrap_or_else(|_| Err("the flock simulation failed".into()));
        let mut map = lock(c);
        if let Some(e) = map.get_mut(&key) {
            e.job = None;
            if let Err(err) = result {
                e.failed = Some(err);
            }
        }
        drop(map);
        GENERATION.fetch_add(1, Ordering::Relaxed);
        c.done.notify_all();
    };
    if std::thread::Builder::new().name("rmb-flock".into()).spawn(job).is_err() {
        let c = cache();
        if let Some(e) = lock(c).get_mut(&key) {
            e.job = None;
            e.failed = Some("cannot start the flock simulation".into());
        }
    }
}

/// The poses of flock `k` (an index into `Scene::flocks`) at its time. Without `wait` a long
/// simulation runs in the background and the last poses drawn of this flock stand in.
pub fn flock_poses(scene: &crate::Scene, k: usize, wait: bool) -> Option<Arc<Vec<Pose>>> {
    let f = scene.flocks.get(k).filter(|f| f.active())?;
    let (n, frac) = step_of(f.time);
    static LAST: OnceLock<Mutex<HashMap<usize, Arc<Vec<Pose>>>>> = OnceLock::new();
    let last = LAST.get_or_init(Default::default);
    match state_at(scene, k, n, wait) {
        Some(Ok(s)) => {
            let p = Arc::new(poses(f, &s, frac, planet_center(scene)));
            last.lock().unwrap_or_else(|e| e.into_inner()).insert(k, p.clone());
            Some(p)
        }
        Some(Err(_)) => None,
        None => last.lock().unwrap_or_else(|e| e.into_inner()).get(&k).cloned(),
    }
}

/// State of flock `k`'s simulation at its time (starts it like [`flock_poses`]).
pub fn status(scene: &crate::Scene, k: usize) -> Option<Status> {
    scene.flocks.get(k).filter(|f| f.active())?;
    let key = sim_key(scene, k)?;
    let c = cache();
    {
        let map = lock(c);
        if let Some(e) = map.get(&key) {
            if let Some(err) = &e.failed {
                return Some(Status::Failed(err.clone()));
            }
            if let Some(p) = &e.job {
                return Some(Status::Running(f32::from_bits(p.load(Ordering::Relaxed))));
            }
        }
    }
    Some(Status::Ready)
}

/// Simulates every drawn flock to its time (blocking); returns the failures.
pub fn load(scene: &crate::Scene) -> Vec<String> {
    let mut failed = Vec::new();
    for (k, f) in drawn(scene) {
        let (n, _) = step_of(f.time);
        if let Some(Err(e)) = state_at(scene, k, n, true) {
            failed.push(format!("flock {}: {e}", f.name));
        }
    }
    failed
}

// ---------------------------------------------------------------------------------------------
// Shapes

/// Sign as WGSL's `sign` (0 for 0).
fn sgn(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// Exact distance to a round cone from `a` (radius `ra`) to `b` (radius `rb`) (Inigo Quilez;
/// march.wgsl `round_cone`).
fn round_cone(p: V3, a: V3, b: V3, ra: f64, rb: f64) -> f64 {
    let ba = b - a;
    let l2 = ba.dot(ba);
    let rr = ra - rb;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = pa.dot(ba);
    let z = y - l2;
    let xv = pa * l2 - ba * y;
    let x2 = xv.dot(xv);
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = sgn(rr) * rr * rr * x2;
    if sgn(z) * a2 * z2 > k {
        return (x2 + z2).sqrt() * il2 - rb;
    }
    if sgn(y) * a2 * y2 < k {
        return (x2 + y2).sqrt() * il2 - ra;
    }
    ((x2 * a2 * il2).sqrt() + y * rr) * il2 - ra
}

/// Distance to a thin plate: the convex quad `q` in the xy plane, `t` thick (march.wgsl
/// `plate`).
fn plate(p: V3, q: [[f64; 2]; 4], t: f64) -> f64 {
    let mut d2 = f64::MAX;
    let (mut pos, mut neg) = (false, false);
    for k in 0..4 {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        let e = [b[0] - a[0], b[1] - a[1]];
        let w = [p.x - a[0], p.y - a[1]];
        let h = ((w[0] * e[0] + w[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        let d = [w[0] - e[0] * h, w[1] - e[1] * h];
        d2 = d2.min(d[0] * d[0] + d[1] * d[1]);
        let c = e[0] * w[1] - e[1] * w[0];
        pos |= c > 0.0;
        neg |= c < 0.0;
    }
    let d = if pos && neg { d2.sqrt() } else { 0.0 };
    (d * d + p.z * p.z).sqrt() - t
}

/// A wing on the shoulder `s` (left side, `q.y` mirrored), raised by `a` about the body's
/// axis: the quad `w` in (chord, span).
fn wing(q: V3, s: V3, a: f64, w: [[f64; 2]; 4], t: f64) -> f64 {
    let m = v3(q.x, q.y.abs(), q.z) - s;
    let (sn, cs) = a.sin_cos();
    plate(v3(m.x, m.y * cs + m.z * sn, m.z * cs - m.y * sn), w, t)
}

/// A wing with an elbow: the arm (`arm`, `elbow` long in span) raised by `a`, the hand
/// (`hand`, from the elbow) by `HAND_GAIN × a - HAND_DROP` (march.wgsl `boid_wing2`).
fn wing2(q: V3, s: V3, a: f64, arm: [[f64; 2]; 4], elbow: f64, hand: [[f64; 2]; 4], t: f64) -> f64 {
    let a2 = (HAND_GAIN * a - HAND_DROP).clamp(-1.45, 1.45);
    let (sn, cs) = a.sin_cos();
    let e = s + v3(0.0, elbow * cs, elbow * sn);
    wing(q, s, a, arm, t).min(wing(q, e, a2, hand, t))
}

/// The hand moves more than the arm and droops a little.
const HAND_GAIN: f64 = 1.4;
const HAND_DROP: f64 = 0.15;

/// Fish bend: sideways swing growing toward the tail (march.wgsl `fish_bend`).
const FISH_SWING: f64 = 0.08;
/// Distance divisor of the bend (1 + its steepest slope², rooted) and of the flattening.
const FISH_WARP: f64 = 1.233;
const FISH_FLAT: f64 = 1.4;

/// Distance (body lengths) and part (0 body, 1 wings or fins) of a boid of `kind` at the
/// local point `q` (x ahead, y left, z up; body lengths), wing angle / tail phase `a`
/// (march.wgsl `boid_shape`).
pub fn boid_shape(kind: FlockKind, q: V3, a: f64) -> (f64, u32) {
    let pick = |body: f64, wing: f64| if wing < body { (wing, 1) } else { (body, 0) };
    match kind {
        FlockKind::Birds => {
            let body = round_cone(q, v3(-0.28, 0.0, 0.0), v3(0.16, 0.0, 0.01), 0.05, 0.095);
            let head = (q - v3(0.3, 0.0, 0.05)).length() - 0.065;
            let beak = round_cone(q, v3(0.34, 0.0, 0.045), v3(0.45, 0.0, 0.03), 0.022, 0.004);
            let tail = plate(q, [[-0.22, -0.035], [-0.5, -0.12], [-0.5, 0.12], [-0.22, 0.035]], 0.008);
            let w = wing2(q, v3(0.04, 0.05, 0.03), a, [[0.12, 0.0], [0.08, 0.42], [-0.14, 0.42], [-0.15, 0.0]], 0.4, [[0.08, -0.02], [0.0, 0.42], [-0.08, 0.38], [-0.14, -0.02]], 0.01);
            pick(body.min(head).min(beak).min(tail), w)
        }
        FlockKind::Bats => {
            let body = round_cone(q, v3(-0.22, 0.0, 0.0), v3(0.1, 0.0, 0.0), 0.05, 0.075);
            let head = (q - v3(0.2, 0.0, 0.02)).length() - 0.07;
            let ear = round_cone(v3(q.x, q.y.abs(), q.z), v3(0.22, 0.035, 0.07), v3(0.2, 0.05, 0.14), 0.025, 0.008);
            let w = wing2(q, v3(0.04, 0.05, 0.02), a, [[0.1, 0.0], [0.07, 0.42], [-0.2, 0.4], [-0.28, 0.0]], 0.4, [[0.07, -0.02], [0.02, 0.46], [-0.1, 0.36], [-0.2, -0.02]], 0.008);
            pick(body.min(head).min(ear), w)
        }
        FlockKind::Insects => {
            let thorax = (q - v3(0.05, 0.0, 0.0)).length() - 0.1;
            let abdomen = round_cone(q, v3(-0.02, 0.0, 0.0), v3(-0.42, 0.0, -0.03), 0.09, 0.035);
            let head = (q - v3(0.21, 0.0, 0.0)).length() - 0.07;
            let w = wing(q, v3(0.06, 0.04, 0.08), a, [[0.04, 0.0], [-0.02, 0.55], [-0.16, 0.58], [-0.12, 0.0]], 0.006);
            pick(thorax.min(abdomen).min(head), w)
        }
        FlockKind::Fish => {
            let u = (0.45 - q.x).clamp(0.0, 1.0);
            let qb = v3(q.x, q.y - FISH_SWING * u * u * (a - 7.0 * q.x).sin(), q.z);
            let flat = v3(qb.x, qb.y * FISH_FLAT, qb.z);
            let body = round_cone(flat, v3(0.42, 0.0, 0.0), v3(0.05, 0.0, 0.0), 0.04, 0.12).min(round_cone(flat, v3(0.05, 0.0, 0.0), v3(-0.4, 0.0, 0.0), 0.12, 0.022)) / FISH_FLAT;
            let side = v3(qb.x, qb.z, qb.y);
            let tail = plate(side, [[-0.36, -0.03], [-0.57, -0.18], [-0.57, 0.18], [-0.36, 0.03]], 0.008);
            let fin = plate(side, [[0.14, 0.08], [0.02, 0.2], [-0.06, 0.19], [-0.12, 0.08]], 0.006);
            let (d, part) = pick(body, tail.min(fin));
            (d / FISH_WARP, part)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Models

/// An animal of the model library ready to draw: one template per pose (heading +x, up +z,
/// body length 1 along x, centered on its bounds), and the farthest reach from the center over
/// all poses (body lengths).
#[derive(Debug)]
pub struct FlockModel {
    pub name: String,
    pub poses: Vec<crate::plants::PlantTemplate>,
    pub reach: f64,
}

/// Where the animals of the library look (their files differ): the model axis that points
/// ahead (0 x, 1 y) and its sign.
fn model_heading(name: &str) -> (usize, f32) {
    match name {
        "Piranha" => (0, 1.0),
        "Shrike" | "Pike" | "Rudd" | "Urho" => (1, -1.0),
        _ => (1, 1.0),
    }
}

/// The animal `name` of the library (cached; None for an empty name or no such animal).
pub fn flock_model(name: &str) -> Option<Arc<FlockModel>> {
    if name.is_empty() {
        return None;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<FlockModel>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(m) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return m.clone();
    }
    let m = (|| {
        let a = crate::assets::asset(name)?;
        let [lo, hi] = a.bounds();
        let (axis, sign) = model_heading(name);
        let side = 1 - axis;
        let c: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
        let len = (hi[axis] - lo[axis]).max(1e-6);
        // Model (ahead, side, up) → boid (x ahead, y left, z up): a right-handed turn.
        let map = move |v: [f32; 3]| -> [f32; 3] {
            let d: [f32; 3] = std::array::from_fn(|k| (v[k] - c[k]) / len);
            let x = d[axis] * sign;
            let y = if axis == 0 { d[side] * sign } else { -d[side] * sign };
            [x, y, d[2]]
        };
        let poses: Vec<_> = (0..a.poses.len()).filter_map(|i| crate::plants::PlantTemplate::from_mesh(a.clone(), i, &map, false)).collect();
        if poses.is_empty() {
            return None;
        }
        let reach = poses.iter().map(|t| t.extent).fold(0.0, f64::max);
        Some(Arc::new(FlockModel { name: name.to_string(), poses, reach }))
    })();
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), m.clone());
    m
}

/// Names of the library's animals that suit `kind` (birds, bats, insects or fish).
pub fn model_names(kind: FlockKind) -> Vec<&'static str> {
    use crate::assets::Category;
    let cat = match kind {
        FlockKind::Birds => Category::Bird,
        FlockKind::Bats => Category::Bat,
        FlockKind::Insects => Category::Insect,
        FlockKind::Fish => Category::Fish,
    };
    crate::assets::library().entries.iter().filter(|e| e.category == cat).map(|e| e.name.as_str()).collect()
}

// ---------------------------------------------------------------------------------------------
// Field

/// The look of a drawn flock.
#[derive(Clone, Debug)]
pub struct FlockLook {
    pub kind: FlockKind,
    pub body: [f32; 3],
    pub wing: [f32; 3],
    pub shade: f32,
    /// The animal model drawn instead of the simple shape.
    pub model: Option<Arc<FlockModel>>,
}

impl FlockLook {
    /// Farthest reach of a boid from its center (body lengths).
    pub fn reach(&self) -> f64 {
        self.model.as_ref().map_or(self.kind.reach(), |m| m.reach)
    }
}

/// The boids of one flock sorted into a grid (as `plant_cover::SpeciesGrid`): the boids of
/// cell c are `boids[starts[c]..starts[c + 1]]` (cells x fastest).
#[derive(Clone, Debug)]
pub struct FlockGrid {
    pub origin: V3,
    pub cell: f64,
    pub n: [usize; 3],
    pub starts: Vec<u32>,
    pub boids: Vec<Pose>,
    /// Farthest reach of a boid from its center (scene units).
    pub r_max: f64,
}

/// Most grid cells per flock.
const MAX_GRID: usize = 1 << 20;

impl FlockGrid {
    fn new(boids: &[Pose], reach: f64) -> Option<FlockGrid> {
        if boids.is_empty() {
            return None;
        }
        let r_max = boids.iter().map(|b| b.size as f64).fold(0.0, f64::max) * reach;
        let (mut lo, mut hi) = (V3::from([f64::MAX; 3]), V3::from([f64::MIN; 3]));
        for b in boids {
            let p = V3::from(b.pos);
            lo = v3(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
            hi = v3(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
        }
        let pad = v3(r_max, r_max, r_max);
        let (lo, hi) = (lo - pad, hi + pad);
        let ext = hi - lo;
        let mut cell = (2.0 * r_max).max(ext.x.max(ext.y).max(ext.z) / 256.0).max(1e-9);
        let count = |c: f64| [ext.x, ext.y, ext.z].map(|e| ((e / c).ceil() as usize).max(1));
        while count(cell).iter().product::<usize>() > MAX_GRID {
            cell *= 1.25;
        }
        let n = count(cell);
        let index = |b: &Pose| {
            let c = [0, 1, 2].map(|k| (((b.pos[k] - [lo.x, lo.y, lo.z][k]) / cell).floor().max(0.0) as usize).min(n[k] - 1));
            c[0] + n[0] * (c[1] + n[1] * c[2])
        };
        let mut starts = vec![0u32; n[0] * n[1] * n[2] + 1];
        for b in boids {
            starts[index(b) + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut fill = starts.clone();
        let mut sorted = vec![boids[0]; boids.len()];
        for b in boids {
            let c = index(b);
            sorted[fill[c] as usize] = *b;
            fill[c] += 1;
        }
        Some(FlockGrid { origin: lo, cell, n, starts, boids: sorted, r_max })
    }
}

/// The nearest boid: distance bound (scene units), drawn flock, part, shade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlockHit {
    pub d: f64,
    pub flock: usize,
    pub part: u32,
    pub shade: f64,
    /// Models: the color code of the surface (`plants::mesh_code`).
    pub mesh: Option<u32>,
}

impl FlockHit {
    /// The color value of the hit (see [`FLOCK_COLOR`]).
    pub fn color_value(&self) -> f64 {
        if let Some(m) = self.mesh {
            return crate::plants::MESH_COLOR + m as f64;
        }
        FLOCK_COLOR + 2.0 * self.flock as f64 + self.part as f64 + self.shade.clamp(0.0, 0.98)
    }
}

/// Flock, part and shade of a flock color value.
pub fn decode_color(v: f64) -> (usize, u32, f64) {
    let x = v - FLOCK_COLOR;
    let k = x.floor().max(0.0);
    ((k as usize) / 2, (k as u32) % 2, x - k)
}

/// The drawn flocks of a frame (`Program::flocks`).
#[derive(Clone, Debug)]
pub struct FlockField {
    pub looks: Vec<FlockLook>,
    /// One per drawn flock (None: no boids).
    pub grids: Vec<Option<FlockGrid>>,
    /// Hash of the looks and poses (renderers upload again when it changes).
    pub key: u64,
}

impl FlockField {
    /// The flocks of `scene` at their time (None: none drawn). `wait`: see [`flock_poses`].
    pub fn for_scene(scene: &crate::Scene, wait: bool) -> Option<FlockField> {
        let mut looks = Vec::new();
        let mut grids = Vec::new();
        for (k, f) in drawn(scene) {
            let poses = flock_poses(scene, k, wait);
            let look = FlockLook { kind: f.kind, body: f.body_color, wing: f.wing_color, shade: f.shade.clamp(0.0, 1.0) as f32, model: flock_model(&f.model) };
            grids.push(poses.and_then(|p| FlockGrid::new(&p, look.reach())));
            looks.push(look);
        }
        if !grids.iter().any(Option::is_some) {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (l, g) in looks.iter().zip(&grids) {
            (l.kind.index(), l.body.map(f32::to_bits), l.wing.map(f32::to_bits), l.shade.to_bits(), l.model.as_ref().map(|m| m.name.clone())).hash(&mut h);
            for b in g.iter().flat_map(|g| &g.boids) {
                (b.pos.map(f64::to_bits), b.size.to_bits(), b.x.map(f32::to_bits), b.angle.to_bits(), b.z.map(f32::to_bits), b.shade.to_bits()).hash(&mut h);
            }
        }
        Some(FlockField { looks, grids, key: h.finish() })
    }

    /// The color of a part of a flock with a boid's shade.
    pub fn color(&self, flock: usize, part: u32, shade: f64) -> [f64; 3] {
        let Some(l) = self.looks.get(flock) else { return [0.5; 3] };
        let c = if part == 1 { l.wing } else { l.body };
        let k = 1.0 - l.shade as f64 * shade;
        c.map(|v| v as f64 * k)
    }

    /// Nearest boid to the world point `p` within `limit` (mirrors march.wgsl `flock_de`).
    pub fn nearest(&self, p: V3, limit: f64) -> Option<FlockHit> {
        let pa = [p.x, p.y, p.z];
        let mut best = FlockHit { d: limit, flock: 0, part: 0, shade: 0.0, mesh: None };
        for (fi, g) in self.grids.iter().enumerate() {
            let Some(g) = g else { continue };
            let kind = self.looks[fi].kind;
            let model = self.looks[fi].model.as_deref();
            let reach = self.looks[fi].reach();
            let o = [g.origin.x, g.origin.y, g.origin.z];
            let c = g.cell;
            let mut out2 = 0.0;
            for k in 0..3 {
                let hi = o[k] + g.n[k] as f64 * c;
                let d = (o[k] - pa[k]).max(pa[k] - hi).max(0.0);
                out2 += d * d;
            }
            let out = out2.sqrt();
            if out >= best.d {
                continue;
            }
            if out > 2.0 * c {
                best = FlockHit { d: out, flock: 0, part: 0, shade: 0.0, mesh: None };
                continue;
            }
            let ci = [0, 1, 2].map(|k| (((pa[k] - o[k]) / c).floor() as i64).clamp(0, g.n[k] as i64 - 1));
            let r = best.d + g.r_max;
            let span = crate::plant_cover::COVER_SPAN;
            let lo = [0, 1, 2].map(|k| (((pa[k] - r - o[k]) / c).floor() as i64).max(ci[k] - span).max(0));
            let hi = [0, 1, 2].map(|k| (((pa[k] + r - o[k]) / c).floor() as i64).min(ci[k] + span).min(g.n[k] as i64 - 1));
            let mut edge = f64::MAX;
            for k in 0..3 {
                if lo[k] > 0 {
                    edge = edge.min(pa[k] - (o[k] + lo[k] as f64 * c));
                }
                if hi[k] < g.n[k] as i64 - 1 {
                    edge = edge.min(o[k] + (hi[k] + 1) as f64 * c - pa[k]);
                }
            }
            let far = (edge - g.r_max).max(out);
            if far < best.d {
                best = FlockHit { d: far, flock: 0, part: 0, shade: 0.0, mesh: None };
            }
            for z in lo[2]..=hi[2] {
                for y in lo[1]..=hi[1] {
                    for x in lo[0]..=hi[0] {
                        let cc = [x, y, z];
                        let mut g2 = 0.0;
                        for k in 0..3 {
                            let a = o[k] + cc[k] as f64 * c;
                            let d = (a - pa[k]).max(pa[k] - a - c).max(0.0);
                            g2 += d * d;
                        }
                        if g2.sqrt() - g.r_max >= best.d {
                            continue;
                        }
                        let idx = x as usize + g.n[0] * (y as usize + g.n[1] * z as usize);
                        for b in &g.boids[g.starts[idx] as usize..g.starts[idx + 1] as usize] {
                            let size = b.size as f64;
                            let d = p - V3::from(b.pos);
                            if d.length() - size * reach >= best.d {
                                continue;
                            }
                            let bx = V3::from(b.x.map(|v| v as f64));
                            let bz = V3::from(b.z.map(|v| v as f64));
                            let by = bz.cross(bx);
                            let q = v3(d.dot(bx), d.dot(by), d.dot(bz)) * (1.0 / size);
                            if let Some(m) = model {
                                // The model in the pose of the beat (march.wgsl flock_de).
                                let t = &m.poses[(b.angle as usize).min(m.poses.len() - 1)];
                                if let Some((dd, seg)) = t.distance(q, best.d / size, 0.0) {
                                    let dd = dd * size;
                                    if dd < best.d {
                                        best = FlockHit { d: dd, flock: fi, part: 0, shade: b.shade as f64, mesh: t.seg_look(seg, q).1 };
                                    }
                                }
                                continue;
                            }
                            let (dd, part) = boid_shape(kind, q, b.angle as f64);
                            let dd = dd * size;
                            if dd < best.d {
                                best = FlockHit { d: dd, flock: fi, part, shade: b.shade as f64, mesh: None };
                            }
                        }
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

    /// A sphere (radius 0.5) at the origin with the main fractal moved far away, and a flock
    /// roaming around it.
    fn sphere_scene(kind: FlockKind) -> crate::Scene {
        let mut s = crate::Scene::default();
        s.fractal.transform.position = v3(40.0, 0.0, 0.0);
        s.objects.push(crate::compose::SceneObject { shape: crate::compose::Shape::Primitive(crate::compose::Primitive::Sphere { radius: 0.5 }), ..Default::default() });
        let mut f = Flock::preset(kind);
        (f.count, f.size, f.center, f.extent, f.time) = (60, 0.03, [0.0, 0.0, 0.0], [0.8, 0.8, 0.8], 2.0);
        s.flocks.push(f);
        s
    }

    #[test]
    fn simulation_is_deterministic_and_resumable() {
        let s = sphere_scene(FlockKind::Birds);
        let sim = Sim::new(&s, 0).unwrap();
        let mut a = sim.start();
        for _ in 0..130 {
            a = sim.step(&a);
        }
        // Again, through the cache in two parts (checkpoints, then the rest).
        let key = sim_key(&s, 0).unwrap();
        lock(cache()).remove(&key);
        let mut part = s.clone();
        part.flocks[0].time = 70.0 * STEP;
        assert!(load(&part).is_empty());
        let (n, _) = step_of(130.0 * STEP);
        assert_eq!(n, 130);
        let b = state_at(&s, 0, 130, false).unwrap().unwrap();
        assert_eq!(*b, a);
    }

    #[test]
    fn boids_keep_clear_of_surfaces() {
        let s = sphere_scene(FlockKind::Birds);
        let sim = Sim::new(&s, 0).unwrap();
        let mut st = sim.start();
        let mut ev = sim.prog.evaluator();
        let mut closest = f64::MAX;
        for k in 0..600 {
            st = sim.step(&st);
            if k > 30 {
                for p in &st.pos {
                    closest = closest.min(ev.de(*p, 1e-4));
                }
            }
        }
        assert!(closest > 0.03, "a boid came within {closest} of the sphere");
        // They stay near the box and flock: their mean nearest-neighbor distance is small.
        assert!(st.pos.iter().all(|p| p.length() < 2.0));
    }

    #[test]
    fn fish_stay_under_the_sea() {
        let mut s = sphere_scene(FlockKind::Fish);
        s.objects.push(crate::compose::SceneObject { shape: crate::compose::Shape::Primitive(crate::compose::Primitive::water()), ..Default::default() });
        s.objects[1].transform.position = v3(0.0, 0.0, 0.3);
        let sim = Sim::new(&s, 0).unwrap();
        assert!(sim.sea.is_some());
        let mut st = sim.start();
        for _ in 0..300 {
            st = sim.step(&st);
        }
        let above = st.pos.iter().filter(|p| p.z > 0.3).count();
        assert_eq!(above, 0, "{above} fish above the water");
    }

    /// Birds over the land and fish in the sea of a planet (radius 3, its fractal far away).
    #[test]
    fn flocks_fly_around_a_planet() {
        use crate::planet::{OCTAVES, PLANET_METRE, PlanetPreset, planet_height};
        let a = PlanetPreset::Earthlike.primitive().params();
        let mut s = crate::Scene::default();
        s.fractal.transform.position = v3(40.0, 0.0, 0.0);
        s.objects.push(crate::compose::SceneObject { shape: crate::compose::Shape::Primitive(PlanetPreset::Earthlike.primitive()), transform: crate::compose::Transform { scale: 3.0, ..Default::default() }, ..Default::default() });
        s.objects.push(crate::compose::SceneObject { shape: crate::compose::Shape::Primitive(crate::compose::Primitive::water()), ..Default::default() });
        let spot = |land: bool| {
            (0..400)
                .map(|i| v3((i as f64 * 0.37).sin(), (i as f64 * 0.53).cos(), (i as f64 * 0.11).sin()).normalize())
                .find(|u| {
                    let h = planet_height(&a, *u, OCTAVES as f64) - a[7];
                    if land { h > 0.002 } else { h < -0.002 }
                })
                .expect("spot")
        };
        let metre = 3.0 * PLANET_METRE;
        for kind in [FlockKind::Birds, FlockKind::Fish] {
            let up = spot(kind == FlockKind::Birds);
            let ground = 3.0 * (1.0 + planet_height(&a, up, OCTAVES as f64));
            let sea = 3.0 * (1.0 + a[7]);
            let mut f = Flock::preset(kind);
            let len = kind.metres() * metre;
            let scale = len / f.size;
            f.size = len;
            f.extent = f.extent.map(|e| e * scale);
            f.count = 60;
            let lift = if kind.swims() { -10.0 * len } else { (f.clearance + 10.0) * len };
            f.center = (up * (ground.max(sea) + lift)).to_array();
            s.flocks = vec![f];
            let sim = Sim::new(&s, 0).unwrap();
            assert!(matches!(sim.sea, Some(Sea::Sphere(..))));
            let mut st = sim.start();
            // Upright about the planet's up, counted over a few moments: one flock banks into
            // a turn as a whole.
            let (mut upright, mut all) = (0, 0);
            for i in 1..=600 {
                st = sim.step(&st);
                if i >= 300 && i % 60 == 0 {
                    let poses = poses(&s.flocks[0], &st, 0.0, Some(V3::ZERO));
                    upright += poses.iter().filter(|b| V3::from(b.z.map(|v| v as f64)).dot(V3::from(b.pos).normalize()) > 0.5).count();
                    all += poses.len();
                }
            }
            assert!(upright * 10 > all * 8, "{upright} of {all} {kind:?} upright");
            let mut ev = sim.prog.evaluator();
            for p in &st.pos {
                let r = p.length();
                if kind.swims() {
                    assert!(r < sea, "a fish {} m above the sea", (r - sea) / metre);
                } else {
                    assert!(r > sea && ev.de(*p, 1e-9) > 0.0, "a bird {} m over the sea, in the ground", (r - sea) / metre);
                }
            }
            // The flock still together.
            let mid = st.pos.iter().fold(V3::ZERO, |m, p| m + *p) * (1.0 / st.pos.len() as f64);
            assert!(st.pos.iter().all(|p| (*p - mid).length() < 400.0 * len), "the {kind:?} scattered");
        }
    }

    #[test]
    fn boid_shapes_stay_distance_bounds() {
        for kind in FlockKind::ALL {
            for a in [-0.6, 0.12, 0.9, 1.3, 4.0] {
                let mut checked = 0;
                for i in 0..4000 {
                    let f = |m: f64| (i as f64 * m) % 1.0 * 2.0 - 1.0;
                    let p = v3(f(0.6180339), f(0.7548776), f(0.5698403)) * 1.1;
                    let (d, _) = boid_shape(kind, p, a);
                    assert!(d.is_finite());
                    if d <= 1e-4 {
                        continue;
                    }
                    checked += 1;
                    for k in 0..26 {
                        let dir = v3(((k % 3) as f64) - 1.0, ((k / 3 % 3) as f64) - 1.0, ((k / 9) as f64) - 1.0 + if k == 13 { 1.0 } else { 0.0 });
                        let q = p + dir.normalize() * (d * 0.98);
                        assert!(boid_shape(kind, q, a).0 > 0.0, "{kind:?} angle {a}: bound {d} at {p:?} reaches into the shape at {q:?}");
                    }
                }
                assert!(checked > 2000);
                // The shape is not empty and lies within its reach.
                assert!(boid_shape(kind, V3::ZERO, a).0 < 0.0, "{kind:?}");
                for i in 0..2000 {
                    let f = |m: f64| (i as f64 * m) % 1.0 * 2.0 - 1.0;
                    let dir = v3(f(0.31), f(0.77), f(0.53));
                    if dir.length() < 1e-3 {
                        continue;
                    }
                    let p = dir.normalize() * kind.reach();
                    assert!(boid_shape(kind, p, a).0 > -1e-9, "{kind:?} angle {a}: inside at its reach {p:?}");
                }
            }
        }
    }

    #[test]
    fn flocks_join_the_scene() {
        let s = sphere_scene(FlockKind::Birds);
        assert!(load(&s).is_empty());
        let prog = Program::for_scene(&s);
        let field = prog.flocks.as_ref().expect("flock field");
        let b = field.grids[0].as_ref().unwrap().boids[0];
        let p = V3::from(b.pos);
        let o = prog.evaluator().orbit(p, 1e-5);
        assert!(o.de <= 0.0, "{o:?}");
        assert!(o.plant >= FLOCK_COLOR && o.plant < crate::plants::PLANT_COLOR, "{o:?}");
        let (f, part, shade) = decode_color(o.plant);
        assert_eq!((f, part), (0, 0));
        assert!((shade - b.shade as f64).abs() < 1e-6);
        // The field is a distance bound.
        let mut checked = 0;
        for i in 0..3000 {
            let f = |m: f64| (i as f64 * m) % 1.0 * 2.0 - 1.0;
            let q = p + v3(f(0.6180339), f(0.7548776), f(0.5698403)) * 0.1;
            let Some(h) = field.nearest(q, 1e9) else { continue };
            if h.d <= 1e-5 {
                continue;
            }
            checked += 1;
            for k in 0..26 {
                let dir = v3(((k % 3) as f64) - 1.0, ((k / 3 % 3) as f64) - 1.0, ((k / 9) as f64) - 1.0 + if k == 13 { 1.0 } else { 0.0 });
                let r = q + dir.normalize() * (h.d * 0.98);
                assert!(field.nearest(r, 1e9).is_none_or(|g| g.d > 0.0), "bound {} at {q:?} reaches into a boid at {r:?}", h.d);
            }
        }
        assert!(checked > 500, "{checked}");
    }

    #[test]
    fn paths_loop_through_their_points() {
        let pts = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        assert!((path_point(&pts, 0.0) - v3(0.0, 0.0, 0.0)).length() < 1e-12);
        assert!((path_point(&pts, 1.0) - v3(1.0, 0.0, 0.0)).length() < 1e-12);
        assert!((path_point(&pts, 4.0) - path_point(&pts, 0.0)).length() < 1e-12);
        assert!((path_point(&pts, 2.5) - v3(0.5, 1.0, 0.0)).length() < 0.2);
    }
}
