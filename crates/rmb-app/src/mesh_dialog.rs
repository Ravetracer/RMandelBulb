// SPDX-License-Identifier: LGPL-2.1-or-later

//! Mesh and voxel export window: samples the scene's distance estimate in a box (GPU when
//! available) and saves a closed triangle mesh (PLY, OBJ, STL) or voxels (PNG slices,
//! MagicaVoxel) in the background, or adds the export to the render queue.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use egui::RichText;
use rmb_core::Scene;
use rmb_core::math::V3;
use rmb_core::mesh_export::{Estimate, Grid, MeshFormat, MeshSettings, duration_text};
use rmb_core::voxel_export::{VoxelFormat, VoxelSettings};
use rmb_gpu::GpuContext;

use crate::{theme, widgets};

struct Job {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<String, String>>,
    started: Instant,
}

/// The parts of a scene that decide its surfaces.
fn shapes(scene: &Scene) -> String {
    serde_json::to_string(&(&scene.fractal, &scene.objects, &scene.cut)).unwrap_or_default()
}

/// What the estimate of an export depends on: the surfaces, the march settings (trust of the
/// estimates) and the grid.
fn estimate_key(scene: &Scene, s: &MeshSettings) -> String {
    let grid = (s.min, s.max, s.resolution, s.thickness, s.sparse);
    format!("{}|{}", shapes(scene), serde_json::to_string(&(&scene.march, grid)).unwrap_or_default())
}

pub struct MeshDialog {
    pub open: bool,
    settings: MeshSettings,
    path: Option<PathBuf>,
    /// Voxel mode, its settings and output (folder for PNG slices, file for MagicaVoxel).
    voxels: bool,
    vox: VoxelSettings,
    vox_path: Option<PathBuf>,
    job: Option<Job>,
    /// Box fitting running in the background.
    fitting: Option<mpsc::Receiver<Option<(V3, V3)>>>,
    /// The shapes the box was fitted to (fitted again when they change).
    fitted: Option<String>,
    message: Option<String>,
    /// The scene file (names queue jobs).
    doc_path: Option<PathBuf>,
    /// A job for the render queue ("Add to queue"), taken by the app.
    pub queued: Option<rmb_core::queue::QueueJob>,
    /// The estimate of the export and what it was made for; a probe running in the background.
    estimate: Option<(String, Estimate)>,
    estimating: Option<(String, mpsc::Receiver<Estimate>)>,
}

impl MeshDialog {
    pub fn new() -> Self {
        MeshDialog { open: false, settings: MeshSettings::default(), path: None, voxels: false, vox: VoxelSettings::default(), vox_path: None, job: None, fitting: None, fitted: None, message: None, doc_path: None, queued: None, estimate: None, estimating: None }
    }

    /// The box to show in the view while the window is open.
    pub fn shown_box(&self) -> Option<(V3, V3)> {
        self.open.then_some((self.settings.min, self.settings.max))
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Opens the window for a mesh (`voxels` false) or voxel export.
    pub fn open_for(&mut self, scene: &Scene, doc_path: Option<&PathBuf>, voxels: bool) {
        self.open = true;
        self.voxels = voxels;
        self.doc_path = doc_path.cloned();
        if self.path.is_none() {
            self.path = doc_path.map(|p| p.with_extension(self.settings.format.extension()));
        }
        if self.vox_path.is_none() {
            self.vox_path = doc_path.map(|p| self.vox_target(p));
        }
        if self.fitted.as_deref() != Some(shapes(scene).as_str()) {
            self.fit(scene);
        }
    }

    /// The voxel output next to `p`: a folder for PNG slices, a .vox file.
    fn vox_target(&self, p: &std::path::Path) -> PathBuf {
        match self.vox.format {
            VoxelFormat::PngStack => p.with_extension(""),
            VoxelFormat::MagicaVoxel => p.with_extension("vox"),
        }
    }

    /// Fits the box to the scene's surfaces (background thread).
    fn fit(&mut self, scene: &Scene) {
        let (tx, rx) = mpsc::channel();
        let sc = scene.clone();
        std::thread::spawn(move || {
            let _ = tx.send(rmb_core::mesh_export::fit_bounds(&sc));
        });
        self.fitting = Some(rx);
        self.fitted = Some(shapes(scene));
    }

    /// Shows the window; returns a status message when an export finished.
    pub fn show(&mut self, ctx: &egui::Context, scene: &Scene, gpu: Option<GpuContext>) -> Option<String> {
        let mut finished = None;
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(r) => {
                    let msg = match r {
                        Ok(m) => format!("{m} ({:.1} s)", job.started.elapsed().as_secs_f64()),
                        Err(e) => format!("Mesh export failed: {e}"),
                    };
                    self.message = Some(msg.clone());
                    finished = Some(msg);
                    self.job = None;
                }
                Err(_) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(rx) = &self.fitting {
            match rx.try_recv() {
                Ok(Some((lo, hi))) => {
                    (self.settings.min, self.settings.max) = (lo, hi);
                    self.fitting = None;
                }
                Ok(None) => {
                    self.message = Some("No surface found within ±64: set the box by hand".into());
                    self.fitting = None;
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => self.fitting = None,
            }
        }
        if let Some((key, rx)) = &self.estimating {
            match rx.try_recv() {
                Ok(e) => {
                    self.estimate = Some((key.clone(), e));
                    self.estimating = None;
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => self.estimating = None,
            }
        }
        if !self.open {
            return finished;
        }
        let mut open = self.open;
        let idle = self.job.is_none();
        let title = if self.voxels { "Export voxels" } else { "Export mesh" };
        egui::Window::new(title).id(egui::Id::new("mesh-export")).open(&mut open).resizable(false).collapsible(false).default_width(400.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(idle, |ui| {
                    ui.selectable_value(&mut self.voxels, false, "Mesh").on_hover_text("A closed triangle mesh for 3D printing and 3D programs");
                    ui.selectable_value(&mut self.voxels, true, "Voxels").on_hover_text("Voxels: PNG images per layer, or a MagicaVoxel model");
                });
            });
            let text = if self.voxels {
                "Saves the grid as voxels: one PNG image per z layer (bottom first), or a MagicaVoxel model."
            } else {
                "Saves the surface as a closed triangle mesh for 3D printing and 3D programs."
            };
            ui.label(RichText::new(text).size(theme::fs(11.5)).color(theme::TEXT_MUTED));
            ui.add_space(4.0);
            let d = MeshSettings::default();
            ui.add_enabled_ui(idle, |ui| {
                widgets::grid(ui, "mesh", |ui| {
                    let s = &mut self.settings;
                    for (name, lo, hi) in [("X", &mut s.min.x, &mut s.max.x), ("Y", &mut s.min.y, &mut s.max.y), ("Z", &mut s.min.z, &mut s.max.z)] {
                        widgets::label(ui, &format!("Box {name}"), "The sampled box: from, to (world units). Where the surface reaches the box, the mesh is closed by a flat cap");
                        ui.horizontal(|ui| {
                            let speed = ((*hi - *lo).abs() * 0.002).max(1e-9);
                            ui.add(egui::DragValue::new(lo).speed(speed).max_decimals(6));
                            ui.add(egui::DragValue::new(hi).speed(speed).max_decimals(6));
                        });
                        ui.end_row();
                    }
                    widgets::slider_u32(ui, "Resolution", "Grid cells along the longest side of the box (up to 2048; the command line takes up to 4096): finer detail, more triangles (they grow with the square), longer export. The estimate below shows the expected size, memory and time", &mut s.resolution, 32..=2048, d.resolution);
                    widgets::slider(ui, "Thickness", "How far outside the fractal the surface lies, in grid cells: 0.5 keeps the shape; more thickens thin parts so they survive 3D printing", &mut s.thickness, 0.0..=4.0, d.thickness);
                    widgets::checkbox(ui, "Skip empty space", "Samples only the blocks of 16³ grid points that the distance estimate shows to be near the surface or inside: the same result, much faster when the fractal fills little of the box (large grids). Off computes every sample, for formulas whose distance estimates are far too large (parts missing)", &mut s.sparse);
                    if self.voxels {
                        let v = &mut self.vox;
                        widgets::checkbox(ui, "Colors", "The scene's colors (gradient, color maps, texture layers, model colors; no lighting) on the voxels next to empty space; the hidden inside gets each layer's mean color. Off: white on black", &mut v.colors);
                        widgets::checkbox(ui, "Hollow", "Only the voxels next to empty space (the visible shell): far fewer voxels, faster in MagicaVoxel", &mut v.hollow);
                        widgets::label(ui, "Format", "PNG slices: a folder with one image per z layer, bottom first, seen from above (3D printing, image tools, volume programs). MagicaVoxel: one .vox file, colors in a palette of 255; grids larger than 256 per side become several models of at most 256³, placed side by side in the file's scene (up to 2048 per side)");
                        let before = v.format;
                        egui::ComboBox::from_id_salt("vox-format").selected_text(v.format.label()).show_ui(ui, |ui| {
                            for f in VoxelFormat::ALL {
                                ui.selectable_value(&mut v.format, f, f.label());
                            }
                        });
                        ui.end_row();
                        if v.format != before
                            && let Some(p) = self.vox_path.clone()
                        {
                            self.vox_path = Some(self.vox_target(&p));
                        }
                        return;
                    }
                    let s = &mut self.settings;
                    widgets::slider(ui, "Remove pieces under", "Removes loose pieces with fewer triangles than this share of the mesh, in percent (the dust around fractal surfaces, which 3D printers cannot print; 0 keeps everything)", &mut s.min_piece, 0.0..=5.0, d.min_piece);
                    widgets::slider(ui, "Keep triangles", "Reduces the mesh to this share of its triangles, in percent, by merging vertices where the surface is flat; fine detail keeps its triangles (100 = all; smaller files for viewers and printers)", &mut s.reduce, 1.0..=100.0, d.reduce);
                    widgets::checkbox(ui, "Refine", "Moves every vertex onto the surface after the grid placed it: sharper edges, a little slower", &mut s.refine);
                    widgets::label(ui, "Colors", "The scene's colors without lighting (PLY and OBJ; STL has none). Vertex colors: one color per vertex, in the mesh file. Texture: baked into a PNG image next to the mesh (name_color.png; OBJ also gets a .mtl file), much finer than the vertices, above all with Keep triangles; every triangle takes a small cell of the image, so large textures or fewer triangles are needed for big meshes");
                    let name = |colors: bool, texture: u32| if !colors { "None".to_string() } else if texture == 0 { "Vertex colors".to_string() } else { format!("Texture {texture} × {texture}") };
                    egui::ComboBox::from_id_salt("mesh-colors").selected_text(name(s.colors, s.texture)).show_ui(ui, |ui| {
                        let options = [(false, 0), (true, 0)].into_iter().chain(rmb_core::mesh_texture::SIZES.map(|t| (true, t)));
                        for (colors, texture) in options {
                            if ui.selectable_label(s.colors == colors && (s.texture == texture || !colors), name(colors, texture)).clicked() {
                                (s.colors, s.texture) = (colors, texture);
                            }
                        }
                    });
                    ui.end_row();
                    widgets::checkbox(ui, "Y up", "Write y as the up axis (many 3D programs; RMandelbulb3D uses z up)", &mut s.y_up);
                    widgets::label(ui, "Format", "PLY: binary, small, with colors (Blender, MeshLab). OBJ: text, colors as an extension many programs read. STL: binary, for slicers of 3D printers, no colors");
                    let before = s.format;
                    egui::ComboBox::from_id_salt("mesh-format").selected_text(s.format.label()).show_ui(ui, |ui| {
                        for f in MeshFormat::ALL {
                            ui.selectable_value(&mut s.format, f, f.label());
                        }
                    });
                    if s.format != before
                        && let Some(p) = &mut self.path
                    {
                        *p = p.with_extension(s.format.extension());
                    }
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    let fitting = self.fitting.is_some();
                    if ui.add_enabled(!fitting, egui::Button::new(if fitting { "Fitting…" } else { "Fit box to surface" })).on_hover_text("Finds the box around the scene's surfaces (a coarse search)").clicked() {
                        self.fit(scene);
                    }
                    let shown = if self.voxels { &self.vox_path } else { &self.path };
                    let label = shown.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "No file chosen".into());
                    if self.voxels {
                        let folder = self.vox.format == VoxelFormat::PngStack;
                        if ui.button(if folder { "Folder…" } else { "File…" }).on_hover_text(if folder { "The folder for the PNG images (created if needed)" } else { "Where to save the .vox file" }).clicked() {
                            let mut dlg = crate::prefs::dialog(crate::prefs::Folder::Models);
                            if let Some(dir) = self.vox_path.as_ref().and_then(|p| p.parent()) {
                                dlg = dlg.set_directory(dir);
                            }
                            let picked = if folder { dlg.pick_folder() } else { dlg.add_filter("MagicaVoxel", &["vox"]).set_file_name("fractal.vox").save_file() };
                            if let Some(p) = picked {
                                self.vox_path = Some(if folder { p } else { p.with_extension("vox") });
                            }
                        }
                    } else if ui.button("File…").on_hover_text("Where to save the mesh").clicked() {
                        let f = self.settings.format;
                        let mut dlg = crate::prefs::dialog(crate::prefs::Folder::Models).add_filter(f.label(), &[f.extension()]).set_file_name(format!("fractal.{}", f.extension()));
                        if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                            dlg = dlg.set_directory(dir);
                        }
                        if let Some(p) = dlg.save_file() {
                            self.path = Some(match MeshFormat::of_path(&p) {
                                Some(f) => {
                                    self.settings.format = f;
                                    p
                                }
                                None => p.with_extension(f.extension()),
                            });
                        }
                    }
                    ui.label(RichText::new(label).size(theme::fs(11.5)).color(theme::TEXT_MUTED));
                });
            });
            let used = if self.voxels { rmb_core::voxel_export::limited(&self.settings, &self.vox) } else { self.settings.clone() };
            let g = Grid::new(&used);
            let samples = g.samples() as f64;
            let device = if gpu.is_some() { "GPU" } else { "CPU" };
            let what = if self.voxels { "voxels" } else { "samples" };
            ui.label(RichText::new(format!("Grid {} × {} × {} ({:.1} million {what}, on the {device})", g.n[0], g.n[1], g.n[2], samples / 1e6)).size(theme::fs(11.5)).color(theme::TEXT_MUTED));
            if used.resolution < self.settings.resolution {
                let max = rmb_core::voxel_export::VOX_SCENE_MAX;
                ui.label(RichText::new(format!("MagicaVoxel: resolution {} ({} voxels per side fill whole models of 256; at most {max}).", used.resolution, used.resolution + 1)).size(theme::fs(11.5)).color(theme::WARN));
            }
            if self.voxels && self.vox.format == VoxelFormat::MagicaVoxel {
                let m = rmb_core::voxel_export::vox_models(g.n);
                let n = m[0] * m[1] * m[2];
                let text = if n == 1 { "One MagicaVoxel model".to_string() } else { format!("Up to {n} MagicaVoxel models ({} × {} × {} of at most 256³; empty ones are left out)", m[0], m[1], m[2]) };
                ui.label(RichText::new(text).size(theme::fs(11.5)).color(theme::TEXT_MUTED));
            }
            self.show_estimate(ui, ctx, scene, &used, &g, gpu.is_some());
            ui.add_space(6.0);
            if let Some(job) = &self.job {
                let p = f32::from_bits(job.progress.load(Ordering::Relaxed));
                ui.add(egui::ProgressBar::new(p).show_percentage().animate(true));
                let el = job.started.elapsed().as_secs_f64();
                let eta = if p > 0.02 { format!(" · about {:.0} s left", el / p as f64 - el) } else { String::new() };
                ui.label(RichText::new(format!("{el:.0} s{eta}")).color(theme::TEXT_MUTED));
                if ui.button("Cancel").clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                let has_target = if self.voxels { self.vox_path.is_some() } else { self.path.is_some() };
                let ready = has_target && self.fitting.is_none();
                let label = if self.voxels { "Export voxels" } else { "Export mesh" };
                ui.horizontal(|ui| {
                    if ui.add_enabled(ready, egui::Button::new(RichText::new(format!("{}  {label}", crate::icons::EXPORT)).strong()).fill(theme::ACCENT_DIM)).clicked() {
                        self.start(scene, gpu.clone());
                    }
                    if ui.add_enabled(ready, egui::Button::new("Add to queue")).on_hover_text("Adds an export with these settings (box, resolution, format, file) and a copy of the scene as it is now to the render queue (File › Render queue)").clicked() {
                        self.queued = self.queue_job(scene);
                    }
                    if !has_target {
                        ui.label(RichText::new("Choose where to save first").color(theme::TEXT_MUTED));
                    } else if self.fitting.is_some() {
                        ui.label(RichText::new("Fitting the box…").color(theme::TEXT_MUTED));
                    }
                });
                if let Some(m) = &self.message {
                    ui.label(RichText::new(m).size(theme::fs(11.5)).color(theme::TEXT_MUTED));
                }
            }
        });
        self.open = open;
        finished
    }

    /// The estimate line (size, memory, time); starts a probe when the settings changed.
    fn show_estimate(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, scene: &Scene, used: &MeshSettings, g: &Grid, gpu: bool) {
        let key = estimate_key(scene, used);
        let current = self.estimate.as_ref().filter(|(k, _)| *k == key).map(|(_, e)| *e);
        if current.is_none() && self.estimating.is_none() && self.job.is_none() && self.fitting.is_none() {
            let (tx, rx) = mpsc::channel();
            let (sc, s) = (scene.clone(), used.clone());
            std::thread::spawn(move || {
                let _ = tx.send(rmb_core::mesh_export::estimate(&sc, &s));
            });
            self.estimating = Some((key, rx));
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let small = |ui: &mut egui::Ui, t: String| {
            ui.label(RichText::new(t).size(theme::fs(11.5)).color(theme::TEXT_MUTED)).on_hover_text("A rough estimate from a coarse probe of the box: fractal surfaces gain detail with the resolution, so sizes and times tend to come out higher. The time is for this computer's processor; on the GPU the distances take a fraction of it");
        };
        let Some(e) = current else {
            if self.estimating.is_some() {
                small(ui, "Estimating size and time…".into());
            }
            return;
        };
        let sampled = if used.sparse { format!("about {:.0} % of the grid sampled", e.sampled_share * 100.0) } else { "every sample computed".into() };
        let (output, memory, cpu, surface) = if self.voxels {
            let n = e.voxels(self.vox.hollow);
            let file = if self.vox.format == VoxelFormat::MagicaVoxel { format!(", .vox file about {:.0} MB", n * 4.0 / 1e6) } else { String::new() };
            (format!("about {:.1} million voxels{file}", n / 1e6), e.voxel_memory(g), e.voxel_seconds(&self.vox), e.voxel_seconds(&self.vox) - e.sample_seconds)
        } else {
            (format!("about {:.1} million triangles", e.surface_cells * 2.0 / 1e6), e.mesh_memory(g, used), e.mesh_seconds(used), e.mesh_seconds(used) - e.sample_seconds)
        };
        // A texture holds a limited number of triangles.
        if !self.voxels && used.colors && used.texture > 0 && used.format != MeshFormat::Stl {
            let tris = e.surface_cells * 2.0 * if used.reduce < 100.0 { used.reduce / 100.0 } else { 1.0 };
            let max = rmb_core::mesh_texture::max_triangles(used.texture);
            if tris > max as f64 * 0.8 {
                ui.label(RichText::new(format!("A {0} × {0} texture holds at most {1:.1} million triangles: lower Keep triangles or choose a larger texture.", used.texture, max as f64 / 1e6)).size(theme::fs(11.5)).color(theme::WARN));
            }
        }
        let cpu_part = if self.voxels { "colors" } else { "refinement and colors" };
        let time = if gpu { format!("{cpu_part} about {} on the CPU", duration_text(surface)) } else { format!("about {}", duration_text(cpu)) };
        small(ui, format!("Estimate: {sampled}, {output}, {:.0} MB of memory, {time}", memory / 1e6));
    }

    /// A render queue job with the current settings and a copy of `scene`.
    fn queue_job(&mut self, scene: &Scene) -> Option<rmb_core::queue::QueueJob> {
        use rmb_core::queue::{JobWhat, QueueJob};
        let output = if self.voxels { self.vox_path.clone() } else { self.path.clone() };
        let Some(output) = output else {
            self.message = Some("Not added: choose where to save first".into());
            return None;
        };
        let what = if self.voxels { JobWhat::Voxels { mesh: self.settings.clone(), voxels: self.vox.clone() } } else { JobWhat::Mesh { mesh: self.settings.clone() } };
        let name = self.doc_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        let sc = scene;
        self.message = Some(format!("Added to the render queue: {}", output.display()));
        Some(QueueJob {
            id: rmb_core::queue::new_id(),
            name: format!("{name} ({})", if self.voxels { "voxels" } else { "mesh" }),
            scene_file: self.doc_path.clone(),
            scene: Some(sc.to_json()),
            what,
            output,
            ..Default::default()
        })
    }

    fn start(&mut self, scene: &Scene, gpu: Option<GpuContext>) {
        let voxels = self.voxels;
        let Some(path) = (if voxels { self.vox_path.clone() } else { self.path.clone() }) else { return };
        let vox = self.vox.clone();
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (sc, settings) = (scene.clone(), self.settings.clone());
        let (pr, ca) = (progress.clone(), cancel.clone());
        std::thread::spawn(move || {
            let mut report = |p: f32| {
                pr.store(p.to_bits(), Ordering::Relaxed);
                !ca.load(Ordering::Relaxed)
            };
            // The GPU computes the distances when there is one; the CPU otherwise.
            let res = rmb_gpu::batch::export_mesh(&sc, &settings, voxels.then_some(&vox), gpu, &path, &mut report).map(|s| format!("Saved {s}"));
            let _ = tx.send(res);
        });
        self.message = None;
        self.job = Some(Job { progress, cancel, rx, started: Instant::now() });
    }
}
