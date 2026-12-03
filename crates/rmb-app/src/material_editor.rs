// SPDX-License-Identifier: LGPL-2.1-or-later

//! Material editor window: the look of the scene's material (colors, surface, emission,
//! texture layers) on a preview sphere rendered in the background, built-in looks and the
//! user's saved looks (`materials.json` in the config folder).

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use egui::RichText;
use rmb_core::Scene;
use rmb_core::material_look::{MaterialLook, PRESET_NAMES, PREVIEW_SIZE, preset, preview_scene};
use rmb_core::scene::Material;
use rmb_gpu::{GpuContext, GpuRenderer};

use crate::{icons, theme, widgets};

/// Samples the preview stops at.
const PREVIEW_SAMPLES: u32 = 256;

/// Width of the settings column.
const SETTINGS_WIDTH: f32 = 430.0;

/// Asks the app to open the material editor (from anywhere with the context).
pub fn request_open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), true));
}

fn open_id() -> egui::Id {
    egui::Id::new("material-editor-open")
}

fn library_path() -> std::path::PathBuf {
    crate::prefs::config_dir().join("materials.json")
}

fn load_library() -> Vec<MaterialLook> {
    std::fs::read_to_string(library_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn store_library(list: &[MaterialLook]) -> Result<(), String> {
    let path = library_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())
}

/// A preview image: the job number it belongs to, RGBA pixels, samples so far.
type Preview = (u64, Vec<u8>, u32);

pub struct MaterialEditor {
    pub open: bool,
    jobs: Option<Sender<(u64, Scene)>>,
    results: Option<Receiver<Preview>>,
    texture: Option<egui::TextureHandle>,
    /// The look the last preview job was made for, and that job's number.
    shown: Option<String>,
    job: u64,
    samples: u32,
    library: Option<Vec<MaterialLook>>,
    save_name: String,
    /// The material being edited: presets, saved looks and the controls change only this
    /// (and the preview) until Apply writes its look into the scene.
    draft: Option<Material>,
}

impl MaterialEditor {
    pub fn new() -> Self {
        MaterialEditor { open: false, jobs: None, results: None, texture: None, shown: None, job: 0, samples: 0, library: None, save_name: String::new(), draft: None }
    }

    /// Starts the preview worker (once): renders the newest scene it got, sending images as
    /// the samples add up.
    fn worker(&mut self, ctx: &egui::Context, gpu: Option<GpuContext>) -> Sender<(u64, Scene)> {
        if let Some(tx) = &self.jobs {
            return tx.clone();
        }
        let (tx, rx) = channel::<(u64, Scene)>();
        let (rtx, rrx) = channel::<Preview>();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let mut gpu = gpu.map(GpuRenderer::new);
            let mut next = rx.recv().ok();
            while let Some((mut id, mut scene)) = next.take() {
                // Only the newest look counts.
                while let Ok(newer) = rx.try_recv() {
                    (id, scene) = newer;
                }
                let n = PREVIEW_SIZE;
                if let Some(r) = gpu.as_mut() {
                    r.set_scene(&scene, n, n, false);
                    if r.wait_for_pipeline().is_ok() {
                        while r.samples() < PREVIEW_SAMPLES {
                            if !r.work(Duration::from_millis(80), PREVIEW_SAMPLES) && r.last_error().is_some() {
                                break;
                            }
                            if let Some(img) = r.read_rgba8() {
                                if rtx.send((id, img, r.samples())).is_err() {
                                    return;
                                }
                                repaint.request_repaint();
                            }
                            match rx.try_recv() {
                                Ok(newer) => {
                                    next = Some(newer);
                                    break;
                                }
                                Err(TryRecvError::Disconnected) => return,
                                Err(TryRecvError::Empty) => {}
                            }
                        }
                    }
                } else {
                    // No GPU: a few CPU passes.
                    let mut cpu = rmb_core::render::cpu::CpuRenderer::new(scene, n, n);
                    for _ in 0..8 {
                        cpu.render_pass();
                        if rtx.send((id, cpu.rgba8(), cpu.samples())).is_err() {
                            return;
                        }
                        repaint.request_repaint();
                        if let Ok(newer) = rx.try_recv() {
                            next = Some(newer);
                            break;
                        }
                    }
                }
                if next.is_none() {
                    next = rx.recv().ok();
                }
            }
        });
        self.jobs = Some(tx.clone());
        self.results = Some(rrx);
        tx
    }

    /// Shows the window. Edits change a draft of the material; Apply gives the scene's
    /// material the draft's look. Returns a message for the status line.
    pub fn show(&mut self, ctx: &egui::Context, scene: &mut Scene, gpu: Option<GpuContext>) -> Option<String> {
        if ctx.data_mut(|d| d.remove_temp::<bool>(open_id())).unwrap_or(false) {
            self.open = true;
        }
        if !self.open {
            // Opening again starts from the scene's material.
            self.draft = None;
            return None;
        }
        let mut message = None;
        let mut draft = self.draft.take().unwrap_or_else(|| scene.material.clone());
        let look_key = |m: &Material| serde_json::to_string(&MaterialLook::of("", m).values).unwrap_or_default();
        // A new preview when the look changed.
        let key = look_key(&draft);
        let pending = key != look_key(&scene.material);
        if self.shown.as_deref() != Some(key.as_str()) {
            self.job += 1;
            let mut s = preview_scene(&draft);
            s.post.denoise = false;
            let _ = self.worker(ctx, gpu).send((self.job, s));
            self.shown = Some(key.clone());
            self.samples = 0;
        }
        if let Some(rx) = &self.results {
            let mut newest = None;
            while let Ok(p) = rx.try_recv() {
                newest = Some(p);
            }
            if let Some((id, img, samples)) = newest
                && id == self.job
            {
                let n = PREVIEW_SIZE as usize;
                let image = egui::ColorImage::from_rgba_unmultiplied([n, n], &img);
                match &mut self.texture {
                    Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                    None => self.texture = Some(ctx.load_texture("material-preview", image, egui::TextureOptions::LINEAR)),
                }
                self.samples = samples;
            }
        }
        let library = self.library.get_or_insert_with(load_library);
        let mut open = self.open;
        egui::Window::new("Material editor").id(egui::Id::new("material-editor")).open(&mut open).resizable([false, true]).collapsible(false).default_height(640.0).show(ctx, |ui| {
            let height = ui.available_height().max(300.0);
            ui.horizontal_top(|ui| {
                // Left: preview and looks.
                ui.vertical(|ui| {
                    ui.set_width(PREVIEW_SIZE as f32);
                    ui.set_max_height(height);
                    let size = egui::vec2(PREVIEW_SIZE as f32, PREVIEW_SIZE as f32);
                    match &self.texture {
                        Some(t) => {
                            ui.add(egui::Image::new((t.id(), size)).corner_radius(4.0)).on_hover_text("Preview: the material on a sphere (colors from bottom to top) on a checker floor, lit from the front and from behind. The mapping of the colors onto the fractal stays as set in the Color tab");
                        }
                        None => {
                            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            ui.painter().rect_filled(rect, 4.0, theme::SURFACE);
                            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Rendering…", egui::FontId::proportional(theme::fs(12.0)), theme::TEXT_MUTED);
                        }
                    }
                    let done = self.samples >= PREVIEW_SAMPLES;
                    let text = if done { format!("{} samples", self.samples) } else { format!("Rendering… {} of {PREVIEW_SAMPLES} samples", self.samples) };
                    ui.label(RichText::new(text).size(theme::fs(11.0)).color(theme::TEXT_MUTED));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let apply = egui::Button::new(RichText::new(format!("{}  Apply", egui_phosphor::regular::CHECK)).strong()).min_size(egui::vec2(120.0, 26.0));
                        if ui.add_enabled(pending, apply).on_hover_text("Give the scene's material this look (colors, surface and glow; the mapping stays). Undo with Ctrl+Z").on_disabled_hover_text("The scene's material already has this look").clicked() {
                            MaterialLook::of("", &draft).apply(&mut scene.material);
                            message = Some("Material: look applied to the scene".to_string());
                        }
                        if ui.add_enabled(pending, egui::Button::new("Revert").min_size(egui::vec2(0.0, 26.0))).on_hover_text("Drop the changes made here and start again from the scene's material").on_disabled_hover_text("Nothing to revert: the scene's material has this look").clicked() {
                            draft = scene.material.clone();
                        }
                    });
                    let state = if pending { RichText::new("Not applied yet: the scene keeps its material.").color(theme::WARN) } else { RichText::new("The scene's material has this look.").color(theme::TEXT_MUTED) };
                    ui.label(state.size(theme::fs(11.0)));
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().id_salt("material-looks").auto_shrink([false, true]).max_height(ui.available_height()).show(ui, |ui| {
                        if widgets::section(ui, "Built-in looks", false).open {
                            ui.label(RichText::new("Click to preview a look (colors, surface and glow), then Apply it to the scene. The mapping stays.").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
                            ui.horizontal_wrapped(|ui| {
                                for name in PRESET_NAMES {
                                    if ui.button(name).on_hover_text(format!("Load the look '{name}' into the editor and the preview (gradient, surface and glow settings); Apply gives it to the scene")).clicked()
                                        && let Some(look) = preset(name)
                                    {
                                        look.apply(&mut draft);
                                    }
                                }
                            });
                        }
                        if widgets::section(ui, "My materials", false).open {
                            if library.is_empty() {
                                ui.label(RichText::new("Looks you save appear here (stored in materials.json in the settings folder).").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
                            }
                            let mut remove = None;
                            for (i, look) in library.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    if ui.button(&look.name).on_hover_text(format!("Load the saved look '{}' into the editor and the preview; Apply gives it to the scene", look.name)).clicked() {
                                        look.apply(&mut draft);
                                    }
                                    if widgets::icon_button(ui, icons::TRASH, &format!("Delete the saved look '{}'", look.name)).clicked() {
                                        remove = Some(i);
                                    }
                                });
                            }
                            if let Some(i) = remove {
                                let name = library.remove(i).name;
                                message = Some(match store_library(library) {
                                    Ok(()) => format!("Material: saved look '{name}' deleted"),
                                    Err(e) => format!("Material: deleting '{name}' failed: {e}"),
                                });
                            }
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.save_name).desired_width(150.0).hint_text("name")).on_hover_text("Name of the look to save");
                                let name = self.save_name.trim().to_string();
                                let replaces = library.iter().any(|l| l.name == name);
                                let tip = if replaces { "Replace the saved look of this name with the look in the editor" } else { "Save the look in the editor (colors, surface and glow) under this name" };
                                if ui.add_enabled(!name.is_empty(), egui::Button::new(if replaces { "Replace" } else { "Save" })).on_hover_text(tip).clicked() {
                                    let look = MaterialLook::of(&name, &draft);
                                    match library.iter_mut().find(|l| l.name == name) {
                                        Some(l) => *l = look,
                                        None => library.push(look),
                                    }
                                    message = Some(match store_library(library) {
                                        Ok(()) => format!("Material: look '{name}' saved"),
                                        Err(e) => format!("Material: saving '{name}' failed: {e}"),
                                    });
                                }
                            });
                        }
                    });
                });
                ui.separator();
                // Right: the settings, in a column of fixed width.
                ui.allocate_ui_with_layout(egui::vec2(SETTINGS_WIDTH, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(SETTINGS_WIDTH);
                    egui::ScrollArea::vertical().id_salt("material-settings").auto_shrink([false, false]).show(ui, |ui| {
                        edit(ui, &mut draft);
                    });
                });
            });
        });
        self.open = open;
        // A changed draft needs a frame to start its preview.
        if look_key(&draft) != key {
            ctx.request_repaint();
        }
        self.draft = Some(draft);
        message
    }
}

/// The look settings, shared with the inspector's Color tab.
fn edit(ui: &mut Ui, m: &mut Material) {
    ui.push_id("material-editor", |ui| {
        if widgets::section(ui, "Gradient", false).open {
            crate::inspector::gradient_editor(ui, &mut m.gradient, m.transmission);
            crate::inspector::bands_editor(ui, &m.gradient, &mut m.bands, m.repeat, "material-editor");
        }
        crate::inspector::surface_section(ui, m);
        crate::inspector::emissive(ui, m);
        crate::layers::layers_editor(ui, &mut m.layers, "material-editor");
    });
}

use egui::Ui;
