// SPDX-License-Identifier: LGPL-2.1-or-later

//! The explore lane at the bottom: presets to start from, random scenes, mutations of the
//! current scene, snapshots and breeding (children of chosen parent scenes), as thumbnails
//! rendered one after another on a background thread (GPU, or CPU without one). A click on a
//! thumbnail takes its scene (one undo step).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Condvar, Mutex};

use egui::{Color32, CornerRadius, RichText, Sense, Stroke, vec2};
use rmb_core::Scene;
use rmb_core::explore::{Mutation, RandomKind};
use rmb_gpu::{GpuContext, GpuRenderer};

use crate::{icons, theme};

const THUMB_W: u32 = 192;
const THUMB_H: u32 = 108;
const THUMB_SAMPLES: u32 = 6;
/// Most thumbnails a strip keeps.
const MAX_THUMBS: usize = 96;
/// Random scenes and mutations noisier than this (`explore::thumb_quality`) are made again
/// with another seed (dust and grain; measured on random batches).
const MAX_NOISE: f64 = 0.22;
/// Tries per thumbnail with the filter on.
const FILTER_TRIES: u64 = 4;
/// Strips of the lane (one per mode).
const STRIPS: usize = 5;
/// Batch counter of the jobs for parent thumbnails on the Breeding page (they live in the
/// Breeding strip, but a new generation must not drop them).
const PARENT_JOBS: usize = STRIPS;

/// The presets: (name, scene).
const PRESETS: &[(&str, &str)] = &[
    ("Mandelbulb", include_str!("../presets/mandelbulb.rmb")),
    ("Amazing Box", include_str!("../presets/amazing-box.rmb")),
    ("Menger sponge", include_str!("../presets/menger.rmb")),
    ("Kaleidoscopic IFS", include_str!("../presets/kifs.rmb")),
    ("Quaternion Julia", include_str!("../presets/quaternion-julia.rmb")),
    ("Neon box city", include_str!("../presets/neon-box-city.rmb")),
    ("Glass bulb", include_str!("../presets/glass-bulb.rmb")),
    ("Hybrid", include_str!("../presets/hybrid.rmb")),
    ("Alternating hybrid", include_str!("../presets/hybrid-alternating.rmb")),
    ("Twisted bulb", include_str!("../presets/twisted-bulb.rmb")),
    ("Deep zoom", include_str!("../presets/deep-zoom.rmb")),
    ("Jos Kleinian", include_str!("../presets/jos-kleinian.rmb")),
    ("Sunset sea", include_str!("../presets/sunset-sea.rmb")),
    ("Island", include_str!("../presets/island.rmb")),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Presets,
    Random,
    Mutations,
    Snapshots,
    Breeding,
}

impl Mode {
    fn index(self) -> usize {
        match self {
            Mode::Presets => 0,
            Mode::Random => 1,
            Mode::Mutations => 2,
            Mode::Snapshots => 3,
            Mode::Breeding => 4,
        }
    }
}

/// What a thumbnail job makes.
#[derive(Clone)]
enum Source {
    Scene(Arc<Scene>),
    Random(RandomKind, u64),
    Mutation(Arc<Scene>, Mutation, f64, u64),
    /// A child of two of the parents (`breed::cross`): (shape parent, other parent), mutation
    /// amount, seed. The quality filter varies the seed, not the pair.
    Child(Arc<Vec<Scene>>, (usize, usize), f64, u64),
}

struct Job {
    key: u64,
    /// Remakes noisy random scenes and mutations (`MAX_NOISE`).
    filter: bool,
    /// The strip's batch number when the job was made (stale jobs are skipped).
    batch: u64,
    strip: usize,
    source: Source,
}

/// Thumbnail jobs for the worker: the page in view goes first.
#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    ready: Condvar,
    /// Strip of the page in view.
    active: AtomicUsize,
    /// The lane is gone: the worker stops.
    closed: AtomicBool,
}

impl Queue {
    fn push(&self, job: Job) {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).push_back(job);
        self.ready.notify_one();
    }

    /// The next job: the oldest of the page in view (parents count to the Breeding page), else
    /// the oldest of all. None when the lane is gone.
    fn next(&self) -> Option<Job> {
        let mut q = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.closed.load(Ordering::Relaxed) {
                return None;
            }
            if !q.is_empty() {
                let active = self.active.load(Ordering::Relaxed);
                let shown = |strip: usize| strip == active || (strip == PARENT_JOBS && active == Mode::Breeding.index());
                let i = q.iter().position(|j| shown(j.strip)).unwrap_or(0);
                return q.remove(i);
            }
            q = self.ready.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }
}

struct Thumb {
    key: u64,
    name: String,
    done: Option<(Scene, egui::TextureHandle)>,
    /// File of a snapshot (kept in the config folder across sessions).
    file: Option<PathBuf>,
    /// A parent on the Breeding page.
    parent: bool,
    /// A child on the Breeding page chosen as a parent of the next generation.
    chosen: bool,
}

impl Thumb {
    fn new(key: u64, name: String) -> Thumb {
        Thumb { key, name, done: None, file: None, parent: false, chosen: false }
    }
}

pub struct Explorer {
    pub open: bool,
    mode: Mode,
    kind: RandomKind,
    pub batch_size: usize,
    /// Quality filter: noisy random scenes and mutations are made again.
    pub filter: bool,
    mutation: Mutation,
    strength: f64,
    strips: [Vec<Thumb>; STRIPS],
    batches: Arc<[AtomicU64; STRIPS + 1]>,
    /// Chance and strength of a mutation on top of each child (Breeding).
    breed_mutation: f64,
    /// Generation of the children on the Breeding page (0: none yet).
    generation: u32,
    next_key: u64,
    seed: u64,
    queue: Arc<Queue>,
    /// The worker thread runs.
    started: bool,
    /// Scroll the Breeding strip back to its start (new generation).
    scroll_home: bool,
    results: Option<Receiver<(u64, Scene, Vec<u8>)>>,
    /// Height of the header row(s) in the last frame (it wraps in narrow windows).
    header_h: f32,
    /// Snapshots from earlier sessions are loaded (once, when the lane is first shown).
    snapshots_loaded: bool,
    /// Outcome of the last snapshot action (shown in the header).
    message: Option<String>,
    /// Outcome of the last breeding action (shown in the header).
    breed_message: Option<String>,
}

impl Default for Explorer {
    fn default() -> Self {
        Explorer {
            open: false,
            mode: Mode::Presets,
            kind: RandomKind::Any,
            batch_size: 12,
            filter: true,
            mutation: Mutation::All,
            strength: 0.5,
            strips: Default::default(),
            batches: Arc::new(Default::default()),
            breed_mutation: 0.2,
            generation: 0,
            next_key: 1,
            seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64),
            queue: Arc::new(Queue::default()),
            started: false,
            scroll_home: false,
            results: None,
            header_h: 24.0,
            snapshots_loaded: false,
            message: None,
            breed_message: None,
        }
    }
}

/// The scene of a thumbnail job (random scenes are framed on the way); `attempt` > 0 varies
/// the seed (quality filter).
fn scene_of(source: &Source, attempt: u64) -> Scene {
    let vary = |seed: u64| seed ^ attempt.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    match source {
        Source::Scene(s) => (**s).clone(),
        Source::Random(kind, seed) => rmb_core::explore::random_framed(*kind, vary(*seed), 6),
        Source::Mutation(base, what, strength, seed) => rmb_core::explore::mutate(base, *what, *strength, vary(*seed)),
        Source::Child(parents, (i, j), mutation, seed) => rmb_core::breed::cross(&parents[*i], &parents[*j], *mutation, vary(*seed)),
    }
}

/// Renders a thumbnail (RGBA8) and its noise (`explore::thumb_quality`; 0 on the CPU).
fn render(r: &mut Option<GpuRenderer>, scene: &Scene) -> (Vec<u8>, f64) {
    let mut s = scene.clone();
    // Thumbnails: no denoiser, no flares. The surface threshold is in pixels: scaled to the
    // scene's image height, the rays stop where they do in the full image (the iteration
    // count there picks the colors, which would shift at the thumbnail's coarser threshold).
    s.march.detail *= THUMB_H as f64 / s.height.max(1) as f64;
    s.post.denoise = false;
    s.lighting.lights.iter_mut().for_each(|l| l.flare.enabled = false);
    rmb_core::compose::load_models(&s);
    if let Some(r) = r.as_mut() {
        r.set_scene(&s, THUMB_W, THUMB_H, false);
        if r.wait_for_pipeline().is_ok() {
            // Read back at half the samples too: the change shows dust and grain.
            let mut half = None;
            for target in [THUMB_SAMPLES / 2, THUMB_SAMPLES] {
                while r.samples() < target {
                    if !r.work(std::time::Duration::from_millis(200), target) && r.last_error().is_some() {
                        break;
                    }
                }
                if target < THUMB_SAMPLES {
                    half = r.read_rgba8();
                }
            }
            if let Some(img) = r.read_rgba8() {
                let noise = half.map_or(0.0, |h| rmb_core::explore::thumb_quality(&h, &img).1);
                return (img, noise);
            }
        }
    }
    let mut cpu = rmb_core::render::cpu::CpuRenderer::new(s, THUMB_W, THUMB_H);
    cpu.render_pass();
    (cpu.rgba8(), 0.0)
}

impl Explorer {
    /// Starts the background worker (once); returns the job queue.
    fn worker(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>) -> Arc<Queue> {
        if self.started {
            return self.queue.clone();
        }
        self.started = true;
        let queue = self.queue.clone();
        let (rtx, rrx) = channel();
        let batches = self.batches.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            // One renderer for all thumbnails: formulas seen before reuse their shader.
            let mut r = gpu.map(GpuRenderer::new);
            while let Some(job) = queue.next() {
                if batches[job.strip].load(Ordering::Relaxed) != job.batch {
                    continue;
                }
                // The quality filter remakes noisy random scenes and mutations; the least noisy
                // try stays.
                let tries = if job.filter && !matches!(job.source, Source::Scene(_)) { FILTER_TRIES } else { 1 };
                let mut best: Option<(Scene, Vec<u8>, f64)> = None;
                for attempt in 0..tries {
                    if batches[job.strip].load(Ordering::Relaxed) != job.batch {
                        break;
                    }
                    let scene = scene_of(&job.source, attempt);
                    let (img, noise) = render(&mut r, &scene);
                    if best.as_ref().is_none_or(|b| noise < b.2) {
                        best = Some((scene, img, noise));
                    }
                    if noise <= MAX_NOISE {
                        break;
                    }
                }
                let Some((scene, img, _)) = best else { continue };
                if rtx.send((job.key, scene, img)).is_err() {
                    return;
                }
                repaint.request_repaint();
            }
        });
        self.results = Some(rrx);
        self.queue.clone()
    }

    /// Queues thumbnails for `strip` (replacing it).
    fn start(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>, strip: usize, items: Vec<(String, Source)>) {
        let tx = self.worker(ctx, gpu);
        let batch = self.batches[strip].fetch_add(1, Ordering::Relaxed) + 1;
        let mut list = Vec::new();
        for (name, source) in items.into_iter().take(MAX_THUMBS) {
            let key = self.next_key;
            self.next_key += 1;
            list.push(Thumb::new(key, name));
            tx.push(Job { key, filter: self.filter, batch, strip, source });
        }
        self.strips[strip] = list;
    }

    /// Queues one snapshot thumbnail.
    fn queue_snapshot(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>, scene: Scene, file: PathBuf) {
        let tx = self.worker(ctx, gpu);
        let strip = Mode::Snapshots.index();
        let batch = self.batches[strip].load(Ordering::Relaxed);
        let key = self.next_key;
        self.next_key += 1;
        let n = self.strips[strip].len() + 1;
        self.strips[strip].push(Thumb { file: Some(file), ..Thumb::new(key, format!("Snapshot {n}")) });
        tx.push(Job { key, filter: false, batch, strip, source: Source::Scene(Arc::new(scene)) });
    }

    /// Saves the current scene as a snapshot in the config folder and adds it to the strip.
    fn snapshot(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>, current: &Scene) {
        let dir = snapshot_dir();
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let file = (0..).map(|i| dir.join(format!("snapshot-{stamp:015}-{i}.rmb"))).find(|f| !f.exists()).unwrap_or_default();
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, current.to_json())) {
            Ok(()) => {
                self.message = None;
                self.queue_snapshot(ctx, gpu, current.clone(), file);
            }
            Err(e) => self.message = Some(format!("Snapshot not saved: {e}")),
        }
    }

    /// Loads the snapshots of earlier sessions (oldest first).
    fn load_snapshots(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>) {
        self.snapshots_loaded = true;
        let (scenes, failed) = read_snapshots(&snapshot_dir());
        for (file, scene) in scenes {
            self.queue_snapshot(ctx, gpu.clone(), scene, file);
        }
        if failed > 0 {
            self.message = Some(format!("{failed} snapshot file(s) could not be read"));
        }
    }

    /// Removes snapshots (and their files) for which `remove` is true.
    fn remove_snapshots(&mut self, remove: impl Fn(&Thumb) -> bool) {
        let strip = Mode::Snapshots.index();
        let mut errors = 0;
        let mut removed = 0;
        self.strips[strip].retain(|t| {
            if !remove(t) {
                return true;
            }
            removed += 1;
            if let Some(f) = &t.file
                && std::fs::remove_file(f).is_err()
                && f.exists()
            {
                errors += 1;
            }
            false
        });
        for (i, t) in self.strips[strip].iter_mut().enumerate() {
            t.name = format!("Snapshot {}", i + 1);
        }
        self.message = Some(if errors > 0 { format!("{removed} snapshot(s) removed, {errors} file(s) could not be deleted") } else { format!("{removed} snapshot(s) removed") });
    }

    /// Number of parents on the Breeding page.
    fn parent_count(&self) -> usize {
        self.strips[Mode::Breeding.index()].iter().filter(|t| t.parent).count()
    }

    /// Puts a scene on the Breeding page as a parent, in front of the children (with its
    /// thumbnail when there is one, else one is rendered).
    fn add_parent(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>, scene: Scene, tex: Option<egui::TextureHandle>) {
        let key = self.next_key;
        self.next_key += 1;
        let mut t = Thumb { parent: true, ..Thumb::new(key, "Parent".to_string()) };
        match tex {
            Some(tex) => t.done = Some((scene, tex)),
            None => {
                let tx = self.worker(ctx, gpu);
                let batch = self.batches[PARENT_JOBS].load(Ordering::Relaxed);
                tx.push(Job { key, filter: false, batch, strip: PARENT_JOBS, source: Source::Scene(Arc::new(scene)) });
            }
        }
        let list = &mut self.strips[Mode::Breeding.index()];
        let at = list.iter().take_while(|t| t.parent).count();
        list.insert(at, t);
        self.breed_message = None;
    }

    /// Makes a new generation on the Breeding page: children chosen with the heart become the
    /// parents (the old parents go), then `batch_size` children of the parents are queued.
    fn breed(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>) {
        let strip = Mode::Breeding.index();
        let chosen = self.strips[strip].iter().filter(|t| t.chosen && t.done.is_some()).count();
        if chosen == 1 {
            self.breed_message = Some("Choose at least two children with the heart, or none to breed the same parents again".to_string());
            return;
        }
        let parents: Vec<Scene> = self.strips[strip].iter().filter(|t| if chosen > 0 { t.chosen } else { t.parent }).filter_map(|t| t.done.as_ref().map(|(s, _)| s.clone())).collect();
        if parents.len() < 2 {
            let waiting = self.strips[strip].iter().any(|t| t.parent && t.done.is_none());
            self.breed_message = Some(if waiting {
                "Wait until the parent thumbnails are done".to_string()
            } else {
                "Breeding needs two parents (right-click a thumbnail: Use as parent)".to_string()
            });
            return;
        }
        let list = &mut self.strips[strip];
        if chosen > 0 {
            list.retain(|t| t.chosen && t.done.is_some());
            for t in list.iter_mut() {
                t.parent = true;
                t.chosen = false;
                t.name = "Parent".to_string();
            }
            // Old parents still rendering are gone.
            self.batches[PARENT_JOBS].fetch_add(1, Ordering::Relaxed);
            self.generation += 1;
        } else {
            list.retain(|t| t.parent);
            self.generation = self.generation.max(1);
        }
        let tx = self.worker(ctx, gpu);
        let batch = self.batches[strip].fetch_add(1, Ordering::Relaxed) + 1;
        let count = self.batch_size.min(MAX_THUMBS);
        let pairs = rmb_core::breed::generation_pairs(parents.len(), count, self.next_seed());
        let parents = Arc::new(parents);
        for pair in pairs {
            let key = self.next_key;
            self.next_key += 1;
            let seed = self.next_seed();
            self.strips[strip].push(Thumb::new(key, format!("Generation {}", self.generation)));
            self.scroll_home = true;
            tx.push(Job { key, filter: self.filter, batch, strip, source: Source::Child(parents.clone(), pair, self.breed_mutation, seed) });
        }
        self.breed_message = None;
    }

    /// Removes all parents and children from the Breeding page.
    fn clear_breeding(&mut self) {
        self.batches[Mode::Breeding.index()].fetch_add(1, Ordering::Relaxed);
        self.batches[PARENT_JOBS].fetch_add(1, Ordering::Relaxed);
        self.strips[Mode::Breeding.index()].clear();
        self.generation = 0;
        self.breed_message = None;
    }

    fn next_seed(&mut self) -> u64 {
        self.seed = rmb_core::math::pcg(self.seed as u32) as u64 ^ self.seed.rotate_left(21).wrapping_add(0x9e37_79b9);
        self.seed
    }

    fn fill(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>, current: &Scene) {
        let items: Vec<(String, Source)> = match self.mode {
            Mode::Presets => PRESETS.iter().filter_map(|(name, json)| Scene::from_json(json).ok().map(|s| (name.to_string(), Source::Scene(Arc::new(s))))).collect(),
            Mode::Random => (0..self.batch_size).map(|_| ("Random".to_string(), Source::Random(self.kind, self.next_seed()))).collect(),
            Mode::Mutations => {
                let base = Arc::new(current.clone());
                (0..self.batch_size).map(|_| ("Mutation".to_string(), Source::Mutation(base.clone(), self.mutation, self.strength, self.next_seed()))).collect()
            }
            Mode::Snapshots => return,
            Mode::Breeding => return self.breed(ctx, gpu),
        };
        self.start(ctx, gpu, self.mode.index(), items);
    }

    /// A batch is being made (parents rendering on the Breeding page do not count).
    fn busy(&self, strip: usize) -> bool {
        self.strips[strip].iter().any(|t| t.done.is_none() && !t.parent)
    }

    fn cancel(&mut self, strip: usize) {
        self.batches[strip].fetch_add(1, Ordering::Relaxed);
        self.strips[strip].retain(|t| t.done.is_some() || t.parent);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.results else { return };
        while let Ok((key, scene, img)) = rx.try_recv() {
            let Some(t) = self.strips.iter_mut().flatten().find(|t| t.key == key) else { continue };
            let color = egui::ColorImage::from_rgba_unmultiplied([THUMB_W as usize, THUMB_H as usize], &img);
            let tex = ctx.load_texture(format!("explore-{key}"), color, egui::TextureOptions::LINEAR);
            t.done = Some((scene, tex));
        }
    }

    /// Height the lane needs (thumbnails, scroll bar, margins and the header as last laid out).
    pub fn lane_height(&self) -> f32 {
        self.header_h.max(20.0) + THUMB_H as f32 * 0.85 + 34.0
    }

    /// Shows the lane; returns a scene the user picked.
    pub fn show(&mut self, ui: &mut egui::Ui, current: &Scene, gpu: Option<GpuContext>) -> Option<Scene> {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let strip = self.mode.index();
        self.queue.active.store(strip, Ordering::Relaxed);
        if self.mode == Mode::Presets && self.strips[0].is_empty() {
            self.fill(&ctx, gpu.clone(), current);
        }
        if !self.snapshots_loaded {
            self.load_snapshots(&ctx, gpu.clone());
        }
        let mut picked = None;
        let header = ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("EXPLORE").size(theme::fs(10.5)).color(theme::TEXT_MUTED).strong());
            ui.add_space(8.0);
            ui.selectable_value(&mut self.mode, Mode::Presets, "Presets").on_hover_text("Scenes to start from");
            ui.selectable_value(&mut self.mode, Mode::Random, "Random").on_hover_text("Batches of random fractals with random colors");
            ui.selectable_value(&mut self.mode, Mode::Mutations, "Mutations").on_hover_text("Variants of the current scene");
            let n = self.strips[Mode::Snapshots.index()].len();
            let label = if n > 0 { format!("Snapshots ({n})") } else { "Snapshots".to_string() };
            ui.selectable_value(&mut self.mode, Mode::Snapshots, label).on_hover_text("Scenes you kept with Snapshot (saved in the config folder, kept across sessions): go back to one by clicking it, right-click to remove it");
            ui.selectable_value(&mut self.mode, Mode::Breeding, "Breeding").on_hover_text("Children of parent scenes: their formulas, parameters, colors, lighting and sky mixed. Right-click thumbnails on the other pages to use them as parents");
            if ui.button(icons::CAMERA).on_hover_text("Snapshot: keeps the current scene in the Snapshots strip (also after a restart), to come back to it after trying mutations or edits").clicked() {
                self.snapshot(&ctx, gpu.clone(), current);
            }
            ui.separator();
            let busy = self.busy(self.mode.index());
            let start = match self.mode {
                Mode::Breeding => {
                    if ui.button(format!("{}  Current", icons::PLUS)).on_hover_text("Adds the current scene as a parent").clicked() {
                        self.add_parent(&ctx, gpu.clone(), current.clone(), None);
                    }
                    if !self.strips[Mode::Breeding.index()].is_empty() && ui.button(format!("{}  Clear", icons::TRASH)).on_hover_text("Removes all parents and children from this page").clicked() {
                        self.clear_breeding();
                    }
                    ui.label(RichText::new("Count").color(theme::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut self.batch_size).range(1..=48)).on_hover_text("Children per generation");
                    ui.label(RichText::new("Mutation").color(theme::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut self.breed_mutation).speed(0.01).range(0.0..=1.0)).on_hover_text("Chance and strength of a mutation on top of each child (0: only mixed from the parents)");
                    ui.checkbox(&mut self.filter, "Filter").on_hover_text("Makes dusty, grainy or washed-out children again with another seed (up to four tries each; slower generations)");
                    batch_button(
                        ui,
                        busy,
                        &format!("{}  Breed", icons::DNA),
                        "A generation of children of the parents. Children chosen with the heart become the parents first (the old ones go); with none chosen, the same parents breed again",
                    )
                }
                Mode::Presets => false,
                Mode::Snapshots => {
                    if n > 0 && ui.button(format!("{}  Clear", icons::TRASH)).on_hover_text("Removes all snapshots and deletes their files").clicked() {
                        self.batches[Mode::Snapshots.index()].fetch_add(1, Ordering::Relaxed);
                        self.remove_snapshots(|_| true);
                    }
                    false
                }
                Mode::Random => {
                    egui::ComboBox::from_id_salt("explore-kind").selected_text(self.kind.label()).show_ui(ui, |ui| {
                        for k in RandomKind::ALL {
                            ui.selectable_value(&mut self.kind, k, k.label());
                        }
                    });
                    ui.checkbox(&mut self.filter, "Filter").on_hover_text("Makes dusty, grainy or washed-out scenes again with another seed (up to four tries each; slower batches)");
                    ui.label(RichText::new("Count").color(theme::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut self.batch_size).range(1..=48)).on_hover_text("Random scenes per batch");
                    batch_button(ui, busy, &format!("{}  New batch", icons::REFRESH), "Random fractals of the chosen kind, framed by the camera; click one to take it")
                }
                Mode::Mutations => {
                    egui::ComboBox::from_id_salt("explore-mutation").selected_text(self.mutation.label()).show_ui(ui, |ui| {
                        for m in Mutation::ALL {
                            ui.selectable_value(&mut self.mutation, m, m.label());
                        }
                    });
                    ui.label(RichText::new("Count").color(theme::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut self.batch_size).range(1..=48)).on_hover_text("Variants per click");
                    ui.label(RichText::new("Strength").color(theme::TEXT_MUTED));
                    ui.add(egui::DragValue::new(&mut self.strength).speed(0.01).range(0.0..=1.0)).on_hover_text("How far the variants go from the current scene");
                    ui.checkbox(&mut self.filter, "Filter").on_hover_text("Makes dusty, grainy or washed-out variants again with another seed (up to four tries each; slower batches)");
                    batch_button(ui, busy, &format!("{}  Mutate", icons::REFRESH), "Variants of the current scene; click one to take it")
                }
            };
            if start && busy {
                self.cancel(self.mode.index());
            } else if start {
                self.fill(&ctx, gpu.clone(), current);
            }
            if self.busy(self.mode.index()) {
                ui.spinner();
            }
            if self.mode == Mode::Snapshots
                && let Some(m) = &self.message
            {
                ui.label(RichText::new(m).color(theme::TEXT_MUTED));
            }
            if self.mode == Mode::Breeding {
                let parents = self.parent_count();
                let chosen = self.strips[Mode::Breeding.index()].iter().filter(|t| t.chosen).count();
                let mut status = if self.generation > 0 { format!("Generation {}, {parents} parent(s)", self.generation) } else { format!("{parents} parent(s)") };
                if chosen > 0 {
                    status += &format!(", {chosen} chosen");
                }
                ui.label(RichText::new(status).color(theme::TEXT_MUTED));
                if let Some(m) = &self.breed_message {
                    ui.label(RichText::new(m).color(theme::TEXT_MUTED));
                }
            }
        });
        self.header_h = header.response.rect.height();
        ui.add_space(4.0);
        let size = vec2(THUMB_W as f32, THUMB_H as f32) * 0.85;
        // Actions of the thumbnails, applied after the strip is drawn.
        let mut remove = None;
        let mut to_parent: Option<(Scene, egui::TextureHandle)> = None;
        let mut unparent = None;
        let mut toggle = None;
        let list = &self.strips[strip];
        if list.is_empty() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
            let text = match self.mode {
                Mode::Presets => "Loading presets…",
                Mode::Random => "Empty: start a new batch of random fractals.",
                Mode::Mutations => "Mutate makes variants of the current scene.",
                Mode::Snapshots => "Snapshot keeps the current scene here.",
                Mode::Breeding => "No parents yet: right-click thumbnails on the other pages and choose Use as parent, or add the current scene with Current.",
            };
            ui.painter().text(rect.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(theme::fs(13.0)), theme::TEXT_MUTED);
            return None;
        }
        ui.style_mut().always_scroll_the_only_direction = true;
        let mut area = egui::ScrollArea::horizontal().id_salt(("explore-strip", strip));
        if self.mode == Mode::Breeding && std::mem::take(&mut self.scroll_home) {
            area = area.horizontal_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            ui.horizontal(|ui| {
                for t in list {
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(6), theme::BG);
                    match &t.done {
                        Some((_, tex)) => {
                            p.image(tex.id(), rect.shrink(1.0), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        None => {
                            p.text(rect.center(), egui::Align2::CENTER_CENTER, "…", egui::FontId::proportional(theme::fs(18.0)), theme::TEXT_MUTED);
                        }
                    }
                    if matches!(self.mode, Mode::Presets | Mode::Snapshots) || t.parent {
                        let bar = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 18.0), rect.max);
                        p.rect_filled(bar, CornerRadius::same(4), Color32::from_black_alpha(150));
                        p.text(bar.left_center() + vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, &t.name, egui::FontId::proportional(theme::fs(11.0)), theme::TEXT);
                    }
                    // Children on the Breeding page: a heart in the corner chooses them as parents.
                    let child = self.mode == Mode::Breeding && !t.parent;
                    let heart = egui::Rect::from_min_size(egui::pos2(rect.right() - 24.0, rect.top() + 4.0), vec2(20.0, 20.0));
                    if child && t.done.is_some() {
                        let on_heart = resp.hover_pos().is_some_and(|pos| heart.contains(pos));
                        p.circle_filled(heart.center(), 10.0, Color32::from_black_alpha(if t.chosen || on_heart { 190 } else { 120 }));
                        let color = if t.chosen { theme::ACCENT } else { theme::TEXT };
                        p.text(heart.center(), egui::Align2::CENTER_CENTER, icons::HEART, egui::FontId::proportional(theme::fs(13.0)), color);
                    }
                    let stroke = if resp.hovered() || t.chosen {
                        Stroke::new(2.0, theme::ACCENT)
                    } else if t.parent {
                        Stroke::new(1.5, theme::TEXT_MUTED)
                    } else {
                        Stroke::new(1.0, theme::BORDER)
                    };
                    p.rect_stroke(rect, CornerRadius::same(6), stroke, egui::StrokeKind::Inside);
                    let snapshot = self.mode == Mode::Snapshots;
                    let resp = match &t.done {
                        Some((scene, _)) => {
                            let extra = match self.mode {
                                Mode::Snapshots => "\nRight-click to use it as a parent or remove it",
                                Mode::Breeding if t.parent => "\nRight-click to remove it from the parents",
                                Mode::Breeding => "\nClick the heart to choose it as a parent of the next generation",
                                _ => "\nRight-click to use it as a parent (Breeding)",
                            };
                            let resp = resp.on_hover_text(format!("{}\n{}\nClick to take this scene{extra}", t.name, formula_list(scene)));
                            if resp.clicked() {
                                if child && resp.interact_pointer_pos().is_some_and(|pos| heart.contains(pos)) {
                                    toggle = Some(t.key);
                                } else {
                                    picked = Some(scene.clone());
                                }
                            }
                            resp
                        }
                        None => resp,
                    };
                    if t.done.is_none() && !snapshot {
                        continue;
                    }
                    resp.context_menu(|ui| {
                        if let Some((scene, tex)) = &t.done {
                            if self.mode != Mode::Breeding {
                                if ui.button(format!("{}  Use as parent", icons::DNA)).on_hover_text("Puts this scene on the Breeding page as a parent").clicked() {
                                    to_parent = Some((scene.clone(), tex.clone()));
                                    ui.close();
                                }
                            } else if t.parent {
                                if ui.button(format!("{}  Remove parent", icons::X)).on_hover_text("Takes this scene off the parents").clicked() {
                                    unparent = Some(t.key);
                                    ui.close();
                                }
                            } else {
                                let label = if t.chosen { "Do not choose as parent" } else { "Choose as parent" };
                                if ui.button(format!("{}  {label}", icons::HEART)).on_hover_text("Chosen children become the parents of the next generation when you click Breed").clicked() {
                                    toggle = Some(t.key);
                                    ui.close();
                                }
                            }
                        }
                        if snapshot && ui.button(format!("{}  Remove", icons::TRASH)).on_hover_text("Removes this snapshot and deletes its file").clicked() {
                            remove = Some(t.key);
                            ui.close();
                        }
                    });
                }
            });
        });
        if let Some(key) = remove {
            self.remove_snapshots(|t| t.key == key);
        }
        if let Some((scene, tex)) = to_parent {
            self.add_parent(&ctx, gpu.clone(), scene, Some(tex));
        }
        let breeding = &mut self.strips[Mode::Breeding.index()];
        if let Some(key) = unparent {
            breeding.retain(|t| t.key != key);
            self.breed_message = None;
        }
        if let Some(t) = toggle.and_then(|key| breeding.iter_mut().find(|t| t.key == key)) {
            t.chosen = !t.chosen;
        }
        if self.busy(strip) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        picked
    }
}

impl Drop for Explorer {
    fn drop(&mut self) {
        self.queue.closed.store(true, Ordering::Relaxed);
        self.queue.ready.notify_all();
    }
}

/// Folder of the snapshots (inside the config folder).
fn snapshot_dir() -> PathBuf {
    crate::prefs::config_dir().join("snapshots")
}

/// The snapshot scenes in `dir`, oldest first (file names carry the time), and the number of
/// files that could not be read.
fn read_snapshots(dir: &Path) -> (Vec<(PathBuf, Scene)>, usize) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rmb")).collect()).unwrap_or_default();
    files.sort();
    let mut failed = 0;
    let scenes = files
        .into_iter()
        .filter_map(|f| match std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|s| Scene::from_json(&s)) {
            Ok(scene) => Some((f, scene)),
            Err(_) => {
                failed += 1;
                None
            }
        })
        .collect();
    (scenes, failed)
}

/// The formulas of a scene, for the hover text.
fn formula_list(scene: &Scene) -> String {
    scene.fractal.slots.iter().map(|s| s.formula.as_str()).collect::<Vec<_>>().join(" + ")
}

/// The button that starts a batch; "Cancel" while the strip's batch runs. True when clicked.
fn batch_button(ui: &mut egui::Ui, busy: bool, label: &str, tip: &str) -> bool {
    if busy {
        ui.button(format!("{}  Cancel", icons::X)).on_hover_text("Stops making thumbnails; finished ones stay").clicked()
    } else {
        ui.button(label).on_hover_text(tip).clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_load() {
        for (name, json) in PRESETS {
            assert!(Scene::from_json(json).is_ok(), "preset {name}");
        }
    }

    #[test]
    fn snapshots_are_read_oldest_first_and_bad_files_are_counted() {
        let dir = std::env::temp_dir().join(format!("rmb-snapshots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = Scene::default();
        a.camera.fov = 41.0;
        std::fs::write(dir.join("snapshot-000000000000002-0.rmb"), Scene::default().to_json()).unwrap();
        std::fs::write(dir.join("snapshot-000000000000001-0.rmb"), a.to_json()).unwrap();
        std::fs::write(dir.join("snapshot-000000000000003-0.rmb"), "not json").unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let (scenes, failed) = read_snapshots(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(failed, 1);
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].1.camera.fov, 41.0);
    }
}
