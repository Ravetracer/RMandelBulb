// SPDX-License-Identifier: LGPL-2.1-or-later

//! Timeline panel: keyframes, playback, flight recording, timing and camera smoothing of the
//! scene's animation (`Scene::animation`).
//!
//! While paused, the document holds the current frame: its keyframe values (blended between
//! the keyframes, see `AnimationPlan::base_at`), so the panels show and edit that frame and the
//! view shows it with the frame's effects added. "Key" stores the edited frame as a keyframe,
//! "Apply to all keys" writes the changed settings into every keyframe, "Revert" drops the
//! changes. Playback shows frames without touching the document.

use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as ph;
use rmb_core::Scene;
use rmb_core::animation::{
    Animation, AnimationPlan, CamSample, Easing, Keyframe, Timing, keyframes_from_flight,
};

use crate::doc::Document;
use crate::viewport::{FrameView, NavMode, PathOverlay, Recording, Viewport};
use crate::{theme, widgets};

/// What the panel asks the app to do.
pub enum TimelineAction {
    ExportAnimation,
    Message(String),
}

pub struct Timeline {
    pub open: bool,
    frame: usize,
    playing: bool,
    play_pos: f64,
    last_tick: Option<Instant>,
    /// The frame the document holds while paused, as it was loaded (or keyed).
    base: Option<FrameBase>,
    /// Load the current frame into the document even when it has changes.
    force_load: bool,
    selected: Option<usize>,
    plan: Option<(Animation, Result<Arc<AnimationPlan>, String>)>,
    /// Counts plan rebuilds (tells the view when the frame's effects change).
    plan_gen: usize,
    /// Search text of the driver value picker.
    driver_filter: String,
    /// Sound analysis running in the background (file, result).
    audio_job: Option<(
        String,
        std::sync::mpsc::Receiver<Result<rmb_core::audio::AudioLevels, String>>,
    )>,
    audio_message: Option<String>,
    /// Driven values over the animation, per driver (sampled frames), for the curve view.
    driver_curves: Option<(Animation, Vec<Vec<f64>>)>,
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline {
            open: false,
            frame: 0,
            playing: false,
            play_pos: 0.0,
            last_tick: None,
            base: None,
            force_load: false,
            selected: None,
            plan: None,
            plan_gen: 0,
            driver_filter: String::new(),
            audio_job: None,
            audio_message: None,
            driver_curves: None,
        }
    }
}

/// The frame loaded into the document: which frame of which animation, and its scene
/// (without animation, the sun synced as the app does every frame).
struct FrameBase {
    frame: usize,
    anim: Animation,
    scene: Scene,
}

/// The document's scene equals `base` (its animation left out).
fn same_scene(doc: &mut Document, base: &Scene) -> bool {
    let anim = doc.scene.animation.take();
    let same = doc.scene == *base;
    doc.scene.animation = anim;
    same
}

/// The scene without its animation (what a keyframe stores).
fn snapshot(scene: &Scene) -> Scene {
    Scene {
        animation: None,
        ..scene.clone()
    }
}

impl Timeline {
    /// The cached plan of `anim` (rebuilt when it changes).
    fn plan(&mut self, anim: &Animation) -> Option<&Arc<AnimationPlan>> {
        if self.plan.as_ref().is_none_or(|(a, _)| a != anim) {
            let p = if anim.keyframes.is_empty() {
                Err("no keyframes".into())
            } else {
                AnimationPlan::new(anim).map(Arc::new)
            };
            self.plan = Some((anim.clone(), p));
            self.plan_gen += 1;
        }
        self.plan.as_ref().and_then(|(_, p)| p.as_ref().ok())
    }

    /// The document holds the current frame and has changes that are not keyed.
    fn frame_changed(&self, doc: &mut Document) -> bool {
        !self.playing
            && self
                .base
                .as_ref()
                .is_some_and(|b| b.frame == self.frame && !same_scene(doc, &b.scene))
    }

    /// While paused: loads the current frame into the document when the frame or the
    /// animation changed. Changes of the frame the document held are kept when only the
    /// animation changed (e.g. a timing setting), dropped when another frame is shown (an undo
    /// step brings them back). Returns whether the document changed, and a message when
    /// changes were dropped.
    fn sync_frame(&mut self, doc: &mut Document) -> (bool, Option<String>) {
        let anim = doc.scene.animation.clone().unwrap_or_default();
        let frame = self.frame;
        if !self.force_load
            && self
                .base
                .as_ref()
                .is_some_and(|b| b.frame == frame && b.anim == anim)
        {
            return (false, None);
        }
        let Some(plan) = self.plan(&anim).cloned() else {
            self.base = None;
            return (false, None);
        };
        let mut scene = plan.base_at(frame);
        rmb_core::sky::sync_sun(&mut scene);
        let mut msg = None;
        let load = match &self.base {
            _ if self.force_load => true,
            // First look at this animation: keep what the document holds (it shows as changed
            // when it differs from the frame).
            None => false,
            Some(b) => {
                let clean = same_scene(doc, &b.scene);
                if !clean && b.frame != frame {
                    msg = Some(format!(
                        "Changes of frame {} were not keyed and are dropped (Ctrl+Z brings them back)",
                        b.frame
                    ));
                    doc.commit();
                }
                clean || b.frame != frame
            }
        };
        if load {
            let anim = doc.scene.animation.take();
            doc.scene = scene.clone();
            doc.scene.animation = anim;
        }
        self.force_load = false;
        self.base = Some(FrameBase { frame, anim, scene });
        (load, msg)
    }

    /// Marks the document's scene as the clean state of the current frame (after keying it).
    fn keyed(&mut self, doc: &Document) {
        let anim = doc.scene.animation.clone().unwrap_or_default();
        self.base = Some(FrameBase {
            frame: self.frame,
            anim,
            scene: snapshot(&doc.scene),
        });
    }

    /// Writes the settings changed on the current frame (not the camera) into every keyframe.
    fn apply_to_all(&mut self, doc: &mut Document) -> String {
        let Some(base) = self.base.as_ref().filter(|b| b.frame == self.frame) else {
            return "No frame loaded; nothing applied".into();
        };
        let changes = rmb_core::animation::scene_changes(&base.scene, &doc.scene, &["camera"]);
        if changes.is_empty() {
            return "Only the camera changed: Key stores it at this frame; nothing applied".into();
        }
        let Some(mut a) = doc.scene.animation.clone() else {
            return "No keyframes; nothing applied".into();
        };
        let mut failed = 0;
        for k in &mut a.keyframes {
            failed += rmb_core::animation::apply_scene_changes(&mut k.scene, &changes);
        }
        let n = a.keyframes.len();
        doc.scene.animation = Some(a);
        // The frame stays clean apart from the camera.
        let mut scene = base.scene.clone();
        rmb_core::animation::apply_scene_changes(&mut scene, &changes);
        let anim = doc.scene.animation.clone().unwrap_or_default();
        self.base = Some(FrameBase {
            frame: self.frame,
            anim,
            scene,
        });
        let what = if changes.len() == 1 {
            format!("1 changed value ({})", changes[0].0.join("."))
        } else {
            format!("{} changed values", changes.len())
        };
        if failed > 0 {
            format!(
                "Applied {what} to {n} keyframes; {failed} could not be applied (keyframes with other objects or slots)"
            )
        } else {
            format!("Applied {what} to all {n} keyframes")
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        view: &mut Viewport,
    ) -> Option<TimelineAction> {
        let mut action = None;
        let anim = doc.scene.animation.clone().unwrap_or_default();
        let fps = anim.fps.clamp(1.0, 240.0);
        let (count, key_frames, path, plan_err) = match self.plan(&anim) {
            Some(p) => (p.frame_count(), p.key_frames(), p.path(), None),
            None => (
                0,
                Vec::new(),
                Vec::new(),
                self.plan
                    .as_ref()
                    .and_then(|(_, p)| p.as_ref().err().cloned()),
            ),
        };
        if let Some(s) = self.selected
            && s >= anim.keyframes.len()
        {
            self.selected = None;
        }
        // Playback clock.
        if self.playing && count > 1 {
            let now = Instant::now();
            let dt = self
                .last_tick
                .map(|t| now.duration_since(t).as_secs_f64())
                .unwrap_or(0.0);
            self.last_tick = Some(now);
            self.play_pos = (self.play_pos + dt * fps) % count as f64;
            self.frame = self.play_pos as usize;
            ui.ctx().request_repaint();
        } else {
            self.last_tick = None;
        }
        // Frames after the end are allowed while not playing (keying there extends the animation).
        if self.playing {
            self.frame = self.frame.min(count.saturating_sub(1));
        }
        let recording = view.recording.is_some();

        // ---- transport row
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(count > 1 && !recording, |ui| {
                if widgets::icon_button(ui, ph::SKIP_BACK, "First frame").clicked() {
                    self.frame = 0;
                    self.playing = false;
                }
                let (icon, tip) = if self.playing { (ph::PAUSE, "Pause (the panels then show and edit the frame)") } else { (ph::PLAY, "Play the animation in the view (fast preview quality)") };
                if widgets::icon_button(ui, icon, tip).clicked() {
                    self.playing = !self.playing;
                    self.play_pos = self.frame as f64;
                }
                if widgets::icon_button(ui, ph::SKIP_FORWARD, "Last frame").clicked() {
                    self.frame = count.saturating_sub(1);
                    self.playing = false;
                }
            });
            ui.label(RichText::new(format!("Frame {} / {}  ·  {:.2} s / {:.2} s", self.frame, count.saturating_sub(1), self.frame as f64 / fps, count.saturating_sub(1) as f64 / fps)).color(theme::TEXT_MUTED).monospace());
            ui.add_enabled_ui(!recording, |ui| {
                let r = ui
                    .add(egui::DragValue::new(&mut self.frame).range(0..=1_000_000).prefix("at "))
                    .on_hover_text("The current frame: drag or type. Frames after the end are allowed: a key there extends the animation (the view shows the last frame)");
                if r.changed() {
                    self.playing = false;
                }
                let typing = ui.ctx().egui_wants_keyboard_input();
                let k_pressed = !typing && ui.input(|i| i.key_pressed(egui::Key::K) && !i.modifiers.any());
                if ui
                    .button(format!("{}  Key", ph::DIAMOND))
                    .on_hover_text("Stores the view and settings as a keyframe at the current frame (K): updates the keyframe there or inserts a new one. While paused the panels show the current frame: change the camera or any setting, press K; then the next frame, change, K")
                    .clicked()
                    || k_pressed
                {
                    let msg = self.key_at_frame(doc, &key_frames);
                    action = Some(TimelineAction::Message(msg));
                }
                if self.frame_changed(doc) {
                    ui.label(RichText::new(format!("{}  changed", ph::DOT_OUTLINE)).color(theme::WARN)).on_hover_text("This frame has changes that are not keyed: Key stores them at this frame, Apply to all keys writes the changed settings into every keyframe. Showing another frame drops them");
                    if ui
                        .button(format!("{}  Apply to all keys", ph::STACK))
                        .on_hover_text("Writes the settings changed on this frame into every keyframe (the camera stays per keyframe): e.g. a different water height or color for the whole animation")
                        .clicked()
                    {
                        let msg = self.apply_to_all(doc);
                        action = Some(TimelineAction::Message(msg));
                    }
                    if ui.button(format!("{}  Revert", ph::ARROW_COUNTER_CLOCKWISE)).on_hover_text("Drops the changes of this frame (loads the frame from the keyframes again)").clicked() {
                        self.force_load = true;
                        action = Some(TimelineAction::Message(format!("Frame {} reverted", self.frame)));
                    }
                }
            });
            ui.separator();
            let rec_text = if recording { RichText::new(format!("{}  Stop recording", ph::STOP)).color(Color32::from_rgb(255, 110, 100)) } else { RichText::new(format!("{}  Record flight", ph::RECORD)) };
            if ui
                .button(rec_text)
                .on_hover_text("Records the camera while you fly (WASD, R/F, Q/E, drag to look). When you stop, keyframes are created along the flight; timing, speed and smoothing are set below")
                .clicked()
            {
                if let Some(rec) = view.recording.take() {
                    action = self.finish_recording(doc, rec.samples);
                } else {
                    self.playing = false;
                    self.base = None;
                    view.mode = NavMode::Fly;
                    view.recording = Some(Recording { start: Instant::now(), samples: Vec::new() });
                }
            }
            ui.separator();
            ui.add_enabled_ui(count > 0 && !recording, |ui| {
                if ui.button(format!("{}  Export animation…", crate::icons::EXPORT)).on_hover_text("Render the animation into a movie or PNG images").clicked() {
                    action = Some(TimelineAction::ExportAnimation);
                }
            });
            if let Some(e) = &plan_err
                && !anim.keyframes.is_empty()
            {
                ui.label(RichText::new(e).color(theme::WARN));
            }
        });

        // ---- scrubber
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, theme::BG);
        let x_of = |f: usize| {
            rect.left()
                + 8.0
                + (rect.width() - 16.0)
                    * if count > 1 {
                        f as f32 / (count - 1) as f32
                    } else {
                        0.0
                    }
        };
        if count > 1 {
            // Seconds ticks.
            let secs = (count - 1) as f64 / fps;
            let step = [1.0, 2.0, 5.0, 10.0, 30.0, 60.0]
                .into_iter()
                .find(|s| secs / s <= 20.0)
                .unwrap_or(120.0);
            let mut s = 0.0;
            while s <= secs {
                let x = x_of((s * fps).round() as usize);
                painter.line_segment(
                    [pos2(x, rect.bottom() - 6.0), pos2(x, rect.bottom())],
                    egui::Stroke::new(1.0, theme::BORDER),
                );
                s += step;
            }
        }
        for (k, f) in key_frames.iter().enumerate() {
            let c = pos2(x_of(*f), rect.center().y);
            let r = if self.selected == Some(k) { 7.0 } else { 5.5 };
            let fill = if self.selected == Some(k) {
                theme::ACCENT
            } else {
                Color32::from_rgb(255, 200, 80)
            };
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + vec2(0.0, -r),
                    c + vec2(r, 0.0),
                    c + vec2(0.0, r),
                    c + vec2(-r, 0.0),
                ],
                fill,
                egui::Stroke::new(1.0, Color32::BLACK),
            ));
        }
        if count > 0 {
            let x = x_of(self.frame.min(count - 1));
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                egui::Stroke::new(2.0, Color32::WHITE),
            );
        }
        if count > 1
            && !recording
            && let Some(p) = resp.interact_pointer_pos()
        {
            let near_key = key_frames.iter().position(|f| (x_of(*f) - p.x).abs() < 7.0);
            if resp.clicked()
                && let Some(k) = near_key
            {
                self.select_key(k, key_frames[k]);
            } else if resp.dragged() || resp.clicked() {
                let t = ((p.x - rect.left() - 8.0) / (rect.width() - 16.0)).clamp(0.0, 1.0);
                self.frame = (t * (count - 1) as f32).round() as usize;
                self.playing = false;
            }
        }
        resp.on_hover_text("Click or drag to go to a frame (the panels show and edit it); click a diamond to select that keyframe");

        // ---- settings
        ui.add_space(4.0);
        // The driven scene at the current frame (for the drivers' values).
        let cur = self.frame;
        let driven = if anim.drivers.is_empty() {
            None
        } else {
            self.plan(&anim)
                .and_then(|p| serde_json::to_value(p.scene_at(cur)).ok())
                .or_else(|| {
                    rmb_core::animation::still_scene(&doc.scene)
                        .and_then(|s| serde_json::to_value(s).ok())
                })
        };
        // The driven values over the whole animation (only when the animation changed).
        if !anim.drivers.is_empty() && self.driver_curves.as_ref().is_none_or(|(a, _)| *a != anim) {
            let paths: Vec<String> = anim
                .drivers
                .iter()
                .map(|d| d.path.trim().to_string())
                .collect();
            let curves = self.plan(&anim).map(|p| {
                let n = p.frame_count();
                let samples = n.clamp(1, 60);
                let mut out = vec![Vec::with_capacity(samples); paths.len()];
                for k in 0..samples {
                    let f = if samples > 1 {
                        k * (n - 1) / (samples - 1)
                    } else {
                        0
                    };
                    let v = serde_json::to_value(p.scene_at(f)).unwrap_or_default();
                    for (c, path) in out.iter_mut().zip(&paths) {
                        c.push(rmb_core::animation::value_at(&v, path).unwrap_or(f64::NAN));
                    }
                }
                out
            });
            self.driver_curves = curves.map(|c| (anim.clone(), c));
        }
        let mut a = anim.clone();
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    self.keyframe_ui(ui, doc, &mut a, &key_frames);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    timing_ui(ui, &mut a);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    camera_ui(ui, &mut a);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(250.0);
                    let base = doc
                        .path
                        .as_ref()
                        .and_then(|p| p.parent())
                        .map(|p| p.to_path_buf());
                    self.movie_ui(ui, &mut a, base.as_deref());
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(250.0);
                    if let Some(m) = self.flight_ui(ui, doc, &mut a) {
                        action = Some(m);
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(520.0);
                    self.drivers_ui(ui, &doc.scene, &mut a, driven.as_ref());
                });
            });
        });
        if a != anim && doc.scene.animation.as_ref() != Some(&a) {
            doc.scene.animation = if a.keyframes.is_empty()
                && a.recording.is_empty()
                && a.drivers.is_empty()
                && doc.scene.animation.is_none()
            {
                None
            } else {
                Some(a)
            };
        }

        // ---- the document follows the playhead while paused
        if !self.playing && !recording {
            let (loaded, msg) = self.sync_frame(doc);
            if let Some(m) = msg {
                action = Some(TimelineAction::Message(m));
            }
            // The panels drew the previous frame's values.
            if loaded {
                ui.ctx().request_repaint();
            }
        }

        // ---- view: frame and path overlay
        let frame = self.frame;
        let plan = doc
            .scene
            .animation
            .clone()
            .and_then(|an| self.plan(&an).cloned());
        view.preview = None;
        view.frame_view = None;
        if let Some(p) = plan.as_ref().filter(|_| !recording) {
            if self.playing {
                view.preview = Some((p.scene_at(frame), true, format!("Frame {frame}")));
            } else if self.base.is_some() {
                let changed = self.frame_changed(doc);
                let end = p.frame_count().saturating_sub(1);
                let label = if frame > end {
                    format!(
                        "Frame {frame}, after the end (shows frame {end})  ·  K extends the animation"
                    )
                } else if changed {
                    format!("Frame {frame}  ·  changed: K keys it, or Apply to all keys")
                } else {
                    format!("Frame {frame}  ·  the panels edit this frame; K keys it")
                };
                let pf = p.clone();
                view.frame_view = Some(FrameView {
                    finish: Box::new(move |s| pf.finish_at(s, frame)),
                    id: (self.plan_gen, frame),
                    label,
                    changed,
                });
            }
        }
        view.overlay = (!recording && path.len() > 1).then(|| PathOverlay {
            path,
            keys: doc
                .scene
                .animation
                .as_ref()
                .map(|a| {
                    a.keyframes
                        .iter()
                        .map(|k| k.scene.camera.position)
                        .collect()
                })
                .unwrap_or_default(),
            selected: self.selected,
            current: plan.map(|p| p.camera(frame).pos),
        });
        action
    }

    /// Scene values computed by expressions in every frame.
    fn drivers_ui(
        &mut self,
        ui: &mut Ui,
        scene: &Scene,
        a: &mut Animation,
        driven: Option<&serde_json::Value>,
    ) {
        use rmb_core::animation::{Driver, compile_drivers, value_at};
        ui.horizontal(|ui| {
            ui.label(RichText::new("DRIVERS").size(theme::fs(11.0)).color(theme::TEXT_MUTED)).on_hover_text(
                "Values computed by an expression in every frame, after the keyframes: for example a power that breathes with 8 + 0.5 * sin(t), or a slow wobble with value + 0.1 * noise(t). Variables: t (seconds), frame, frames, u (0 at the start, 1 at the end), key (keyframe position), fps, value (the value from the keyframes), audio, bass, mid, treble (the sound track's levels 0..1, see MOVIE). Functions: sin cos tan asin acos atan atan2 sqrt abs exp ln log10 pow min max clamp mix step smoothstep floor ceil round fract sign noise if deg rad. @path reads another value of the scene (@camera.fov).",
            );
            if ui.small_button(format!("{}  Driver", ph::PLUS)).on_hover_text("Adds a driver; choose the value with … and write its expression").clicked() {
                a.drivers.push(Driver::default());
            }
            ui.checkbox(&mut a.still_drivers, "Also in stills").on_hover_text(
                "The drivers also act on still images and on the view outside the animation preview: at frame 0 (t = 0), with value = the scene's own value. Useful to tie values together, e.g. a parameter that follows another with @path",
            );
        });
        if a.drivers.is_empty() {
            ui.label(
                RichText::new("No drivers: values follow the keyframes.")
                    .size(theme::fs(11.5))
                    .color(theme::TEXT_MUTED),
            );
            return;
        }
        let (_, compile_errors) = compile_drivers(&a.drivers);
        let frames = self
            .plan
            .as_ref()
            .and_then(|(_, p)| p.as_ref().ok())
            .map_or(1, |p| p.frame_count());
        let mut remove = None;
        egui::ScrollArea::vertical()
            .id_salt("drivers")
            .max_height(200.0)
            .show(ui, |ui| {
                for (i, d) in a.drivers.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut d.enabled, "")
                            .on_hover_text("Driver on or off");
                        ui.add(
                            egui::TextEdit::singleline(&mut d.path)
                                .hint_text("value")
                                .desired_width(170.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .on_hover_text(
                            "The value to drive: a path into the scene; choose it with …",
                        );
                        ui.menu_button("…", |ui| {
                            ui.set_min_width(320.0);
                            // Typing goes straight into the search.
                            ui.add(
                                egui::TextEdit::singleline(&mut self.driver_filter)
                                    .hint_text("search (power, fov, fog…)")
                                    .desired_width(300.0),
                            )
                            .request_focus();
                            let filter = self.driver_filter.to_lowercase();
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .show(ui, |ui| {
                                    for (p, v) in rmb_core::animation::drivable_values(scene)
                                        .into_iter()
                                        .filter(|(p, _)| {
                                            filter.is_empty() || p.to_lowercase().contains(&filter)
                                        })
                                        .take(300)
                                    {
                                        if ui.button(format!("{p}  ({v:.4})")).clicked() {
                                            d.path = p;
                                            ui.close();
                                        }
                                    }
                                });
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut d.expression)
                                .desired_width(250.0)
                                .font(egui::TextStyle::Monospace),
                        )
                        .on_hover_text("Expression (see the hover text of DRIVERS)");
                        if ui
                            .small_button(ph::TRASH)
                            .on_hover_text("Remove the driver")
                            .clicked()
                        {
                            remove = Some(i);
                        }
                    });
                    // The parse error, or the value at the current frame.
                    let error = compile_errors
                        .iter()
                        .find(|e| e.starts_with(&format!("{}:", d.path.trim())));
                    let (text, color) = match (error, driven) {
                        (Some(e), _) if d.enabled => (e.clone(), theme::WARN),
                        _ if !d.enabled => ("off".to_string(), theme::TEXT_MUTED),
                        (_, Some(v)) => match value_at(v, d.path.trim()) {
                            Some(x) => (
                                format!("= {x:.5} at frame {}", self.frame),
                                theme::TEXT_MUTED,
                            ),
                            None => ("no such value in the scene".to_string(), theme::WARN),
                        },
                        _ => (String::new(), theme::TEXT_MUTED),
                    };
                    ui.label(RichText::new(text).size(theme::fs(11.0)).color(color));
                    if let Some(curve) = self
                        .driver_curves
                        .as_ref()
                        .and_then(|(_, c)| c.get(i))
                        .filter(|c| d.enabled && c.iter().any(|v| v.is_finite()))
                    {
                        driver_curve(ui, curve, self.frame, frames);
                    }
                }
            });
        if let Some(i) = remove {
            a.drivers.remove(i);
        }
    }

    /// Selects keyframe `k` and goes to its frame (the document then holds it).
    fn select_key(&mut self, k: usize, frame: usize) {
        self.selected = Some(k);
        self.frame = frame;
        self.playing = false;
    }

    fn keyframe_ui(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        a: &mut Animation,
        key_frames: &[usize],
    ) {
        ui.label(
            RichText::new(format!("KEYFRAMES ({})", a.keyframes.len()))
                .size(theme::fs(11.0))
                .color(theme::TEXT_MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button(format!("{}  Add", crate::icons::PLUS)).on_hover_text("Adds the current view and settings as a keyframe after the selected one (or at the end)").clicked() {
                let at = self.selected.map(|s| s + 1).unwrap_or(a.keyframes.len());
                let frames = (a.fps * 2.0).round().max(1.0) as u32;
                a.keyframes.insert(at, Keyframe { scene: snapshot(&doc.scene), frames, ..Default::default() });
                self.selected = Some(at);
                self.playing = false;
            }
            ui.add_enabled_ui(self.selected.is_some(), |ui| {
                if ui.button(format!("{}  Update", ph::ARROWS_CLOCKWISE)).on_hover_text("Stores the current view and settings into the selected keyframe").clicked()
                    && let Some(k) = self.selected.and_then(|s| a.keyframes.get_mut(s))
                {
                    k.scene = snapshot(&doc.scene);
                }
                if widgets::icon_button(ui, ph::CARET_LEFT, "Move the selected keyframe earlier").clicked()
                    && let Some(s) = self.selected.filter(|s| *s > 0)
                {
                    a.keyframes.swap(s, s - 1);
                    self.selected = Some(s - 1);
                }
                if widgets::icon_button(ui, ph::CARET_RIGHT, "Move the selected keyframe later").clicked()
                    && let Some(s) = self.selected.filter(|s| s + 1 < a.keyframes.len())
                {
                    a.keyframes.swap(s, s + 1);
                    self.selected = Some(s + 1);
                }
                if widgets::icon_button(ui, crate::icons::TRASH, "Delete the selected keyframe").clicked()
                    && let Some(s) = self.selected
                {
                    a.keyframes.remove(s);
                    self.selected = None;
                }
            });
            if !a.keyframes.is_empty() && ui.button("Delete all").on_hover_text("Deletes all keyframes (the recorded flight stays; Ctrl+Z brings them back)").clicked() {
                a.keyframes.clear();
                self.selected = None;
                self.frame = 0;
                self.playing = false;
                self.base = None;
            }
        });
        match self
            .selected
            .and_then(|s| a.keyframes.get_mut(s).map(|k| (s, k)))
        {
            Some((s, k)) => {
                widgets::grid(ui, "kf", |ui| {
                    widgets::label(
                        ui,
                        "Selected",
                        "The keyframe being edited (its frame in the animation)",
                    );
                    ui.label(
                        RichText::new(format!(
                            "#{} · frame {}",
                            s + 1,
                            key_frames.get(s).copied().unwrap_or(0)
                        ))
                        .color(theme::TEXT_MUTED),
                    );
                    ui.end_row();
                    widgets::label(
                        ui,
                        "Frames to next",
                        "Timing \"Per keyframe\": frames from this keyframe to the next",
                    );
                    widgets::reset_on_double_click(
                        ui.add(egui::DragValue::new(&mut k.frames).range(1..=100000))
                            .on_hover_text("Frames to the next keyframe. Double click: 60"),
                        &mut k.frames,
                        60,
                    );
                    ui.end_row();
                    widgets::label(
                        ui,
                        "Easing",
                        "Timing \"Per keyframe\": how the frames to the next keyframe are spread",
                    );
                    egui::ComboBox::from_id_salt("kf-easing")
                        .selected_text(k.easing.label())
                        .show_ui(ui, |ui| {
                            for e in Easing::ALL {
                                ui.selectable_value(&mut k.easing, e, e.label());
                            }
                        });
                    ui.end_row();
                });
            }
            None => {
                ui.label(
                    RichText::new(
                        "Click a diamond to edit a keyframe; Add stores the current view.",
                    )
                    .size(theme::fs(11.5))
                    .color(theme::TEXT_MUTED),
                );
            }
        }
    }

    fn flight_ui(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        a: &mut Animation,
    ) -> Option<TimelineAction> {
        ui.label(
            RichText::new("RECORDED FLIGHT")
                .size(theme::fs(11.0))
                .color(theme::TEXT_MUTED),
        );
        if a.recording.is_empty() {
            ui.label(
                RichText::new("Record flight, fly around, stop: keyframes follow the flight.")
                    .size(theme::fs(11.5))
                    .color(theme::TEXT_MUTED),
            );
            return None;
        }
        let secs = a.recording.last().map(|s| s.t).unwrap_or(0.0) - a.recording[0].t;
        ui.label(
            RichText::new(format!("{secs:.1} s, {} samples", a.recording.len()))
                .color(theme::TEXT_MUTED),
        );
        let mut msg = None;
        widgets::grid(ui, "flight", |ui| {
            widgets::slider_log(
                ui,
                "Key tolerance",
                "How closely the keyframes follow the flight: smaller gives more keyframes and a more exact path",
                &mut a.key_tolerance,
                0.002..=0.5,
                0.05,
            );
        });
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Keyframes again", ph::ARROWS_CLOCKWISE)).on_hover_text("Creates the keyframes from the recorded flight again with this tolerance (replaces the keyframes)").clicked() {
                a.keyframes = keyframes_from_flight(&a.recording, a.key_tolerance, &snapshot(&doc.scene), a.fps);
                self.selected = None;
                msg = Some(TimelineAction::Message(format!("{} keyframes from the flight", a.keyframes.len())));
            }
            if ui.button("Forget").on_hover_text("Removes the recorded flight (the keyframes stay)").clicked() {
                a.recording.clear();
            }
        });
        if ui
            .button(RichText::new(format!("{}  Delete flight and keyframes", crate::icons::TRASH)).color(Color32::from_rgb(255, 110, 100)))
            .on_hover_text("Removes the recorded flight and all keyframes to record again from scratch (Ctrl+Z brings them back)")
            .clicked()
        {
            a.recording.clear();
            a.keyframes.clear();
            self.selected = None;
            self.frame = 0;
            self.playing = false;
            self.base = None;
            msg = Some(TimelineAction::Message("Flight and keyframes deleted".into()));
        }
        msg
    }

    /// Stores the document's scene as a keyframe at the current frame: updates the keyframe
    /// there, or inserts one between its neighbors (with "Per keyframe" timing exactly at that
    /// frame: the previous keyframe's frame count is split), or appends one after the end.
    /// Returns the status message.
    fn key_at_frame(&mut self, doc: &mut Document, key_frames: &[usize]) -> String {
        let f = self.frame;
        let snap = snapshot(&doc.scene);
        let mut a = doc.scene.animation.clone().unwrap_or_default();
        let fps = a.fps.clamp(1.0, 240.0);
        let two_s = (fps * 2.0).round().max(1.0) as u32;
        let msg = if a.keyframes.is_empty() {
            a.keyframes.push(Keyframe {
                scene: snap,
                frames: two_s,
                ..Default::default()
            });
            self.selected = Some(0);
            self.frame = 0;
            "First keyframe at frame 0: go to another frame, move the camera and key again"
                .to_string()
        } else if key_frames.len() != a.keyframes.len() {
            return "The keyframes cannot be timed (see the message above); nothing keyed".into();
        } else if let Some(k) = key_frames.iter().position(|&kf| kf == f) {
            a.keyframes[k].scene = snap;
            self.selected = Some(k);
            format!("Keyframe #{} updated (frame {f})", k + 1)
        } else {
            let n = key_frames
                .iter()
                .position(|&kf| kf > f)
                .unwrap_or(key_frames.len());
            let p = n.saturating_sub(1);
            let fp = key_frames[p].min(f);
            let mut new = Keyframe {
                scene: snap,
                easing: a.keyframes[p].easing,
                ..Default::default()
            };
            if n < key_frames.len() {
                let fnx = key_frames[n];
                new.frames = (fnx - f).max(1) as u32;
                new.time_s = match (a.keyframes[p].time_s, a.keyframes[n].time_s) {
                    (Some(t0), Some(t1)) if fnx > fp => {
                        Some(t0 + (t1 - t0) * (f - fp) as f64 / (fnx - fp) as f64)
                    }
                    _ => None,
                };
            } else {
                new.frames = two_s;
                new.time_s = a.keyframes[p].time_s.map(|t| t + (f - fp) as f64 / fps);
            }
            a.keyframes[p].frames = (f - fp).max(1) as u32;
            a.keyframes.insert(n, new);
            self.selected = Some(n);
            if a.timing == Timing::Keyframes {
                format!("Keyframe #{} at frame {f}", n + 1)
            } else {
                format!(
                    "Keyframe #{} inserted near frame {f} (timing \"{}\" places keyframes by the path; \"Per keyframe\" keeps exact frames)",
                    n + 1,
                    a.timing.label()
                )
            }
        };
        doc.scene.animation = Some(a);
        self.playing = false;
        self.keyed(doc);
        msg
    }

    /// Turns a recorded flight into keyframes.
    fn finish_recording(
        &mut self,
        doc: &mut Document,
        samples: Vec<CamSample>,
    ) -> Option<TimelineAction> {
        // Leave out the time before the first and after the last movement.
        let moved = |a: &CamSample, b: &CamSample| {
            (a.pos - b.pos).length() > 1e-12 || a.rot.angle_to(b.rot) > 1e-9 || a.fov != b.fov
        };
        let first = samples
            .iter()
            .position(|s| moved(s, &samples[0]))
            .map(|i| i.saturating_sub(1));
        let last = samples
            .iter()
            .rposition(|s| moved(s, &samples[samples.len() - 1]))
            .map(|i| (i + 1).min(samples.len() - 1));
        let (Some(first), Some(last)) = (first, last) else {
            return Some(TimelineAction::Message(
                "Nothing recorded: the camera did not move".into(),
            ));
        };
        let t0 = samples[first].t;
        let flight: Vec<CamSample> = samples[first..=last]
            .iter()
            .map(|s| CamSample { t: s.t - t0, ..*s })
            .collect();
        let mut a = doc.scene.animation.clone().unwrap_or_default();
        a.keyframes = keyframes_from_flight(&flight, a.key_tolerance, &snapshot(&doc.scene), a.fps);
        if a.timing == Timing::Keyframes {
            a.timing = Timing::Recorded;
        }
        let msg = format!(
            "Recorded {:.1} s: {} keyframes",
            flight.last().map(|s| s.t).unwrap_or(0.0),
            a.keyframes.len()
        );
        a.recording = flight;
        doc.scene.animation = Some(a);
        self.selected = None;
        self.frame = 0;
        self.playing = false;
        self.force_load = true;
        Some(TimelineAction::Message(msg))
    }
}

fn timing_ui(ui: &mut Ui, a: &mut Animation) {
    let d = Animation::default();
    ui.label(
        RichText::new("TIMING")
            .size(theme::fs(11.0))
            .color(theme::TEXT_MUTED),
    );
    ui.horizontal(|ui| {
        for t in Timing::ALL {
            let tip = match t {
                Timing::Keyframes => "Frames and easing set per keyframe",
                Timing::Recorded => "The pace of the recorded flight, with its speed changes smoothed out",
                Timing::Steady => "One steady pace over the whole length (frames are added or removed between keyframes)",
            };
            ui.selectable_value(&mut a.timing, t, t.label()).on_hover_text(tip);
        }
    });
    widgets::grid(ui, "timing", |ui| {
        widgets::slider(
            ui,
            "Frame rate",
            "Frames per second of the animation",
            &mut a.fps,
            1.0..=120.0,
            d.fps,
        );
        match a.timing {
            Timing::Keyframes => {}
            Timing::Recorded => {
                widgets::slider(
                    ui,
                    "Smooth speed",
                    "Seconds over which speed changes are smoothed (0: exactly as flown)",
                    &mut a.speed_smoothing_s,
                    0.0..=10.0,
                    d.speed_smoothing_s,
                );
            }
            Timing::Steady => {
                widgets::slider(
                    ui,
                    "Length",
                    "Length of the animation in seconds",
                    &mut a.length_s,
                    0.5..=600.0,
                    d.length_s,
                );
                widgets::slider(
                    ui,
                    "Ease in",
                    "Seconds to speed up at the start",
                    &mut a.ease_in_s,
                    0.0..=10.0,
                    d.ease_in_s,
                );
                widgets::slider(
                    ui,
                    "Ease out",
                    "Seconds to slow down at the end",
                    &mut a.ease_out_s,
                    0.0..=10.0,
                    d.ease_out_s,
                );
                widgets::checkbox(
                    ui,
                    "Relative to surface",
                    "Speed relative to the distance to the surface (slower close to it, as it feels; keeps zoom flights even); off: even in world units",
                    &mut a.surface_relative,
                );
            }
        }
    });
}

fn camera_ui(ui: &mut Ui, a: &mut Animation) {
    let d = rmb_core::animation::CameraSmoothing::default();
    let c = &mut a.camera;
    ui.horizontal(|ui| {
        ui.label(RichText::new("CAMERAMAN").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
        ui.checkbox(&mut c.on, "").on_hover_text("Smooths the camera like a professional camera operator: no jerks from keys or mouse, smooth turns and climbs");
    });
    ui.add_enabled_ui(c.on, |ui| {
        widgets::grid(ui, "cameraman", |ui| {
            widgets::slider(
                ui,
                "Smooth moves",
                "Seconds over which the position is smoothed (larger: steadier, rounder path)",
                &mut c.position_s,
                0.0..=5.0,
                d.position_s,
            );
            widgets::slider(
                ui,
                "Smooth turns",
                "Seconds over which turning and tilting are smoothed",
                &mut c.rotation_s,
                0.0..=5.0,
                d.rotation_s,
            );
            widgets::slider(
                ui,
                "Look ahead",
                "Turns the view toward the direction of travel",
                &mut c.look_ahead,
                0.0..=1.0,
                d.look_ahead,
            );
            widgets::slider(
                ui,
                "Level horizon",
                "Removes rolling, keeps the horizon level",
                &mut c.level_horizon,
                0.0..=1.0,
                d.level_horizon,
            );
            widgets::slider(
                ui,
                "Bank in turns",
                "Rolls into turns like a plane or drone",
                &mut c.bank,
                0.0..=1.0,
                d.bank,
            );
        });
    });
}

impl Timeline {
    fn movie_ui(&mut self, ui: &mut Ui, a: &mut Animation, base: Option<&std::path::Path>) {
        ui.label(
            RichText::new("MOVIE")
                .size(theme::fs(11.0))
                .color(theme::TEXT_MUTED),
        );
        widgets::grid(ui, "motion", |ui| {
            widgets::slider(
                ui,
                "Motion blur",
                "How long each frame is exposed, as a fraction of the frame time (0: sharp, 0.5: a film camera's 180° shutter, 1: fully smeared). Blurs camera moves and animated settings in exported animations; needs enough samples for smooth streaks",
                &mut a.shutter,
                0.0..=1.0,
                0.0,
            );
        });
        ui.horizontal(|ui| {
        let name = a.audio.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        if ui.button(format!("{}  Sound…", ph::MUSIC_NOTES)).on_hover_text("Sound file put under exported movies (MP4, MOV, WebM; not GIF). The movie keeps its length: the sound is cut at its end or filled with silence").clicked() {
            let mut dlg = crate::prefs::dialog(crate::prefs::Folder::Sounds).add_filter("Sound", &["wav", "mp3", "flac", "ogg", "opus", "m4a", "aac"]);
            if let Some(d) = a.audio.as_ref().and_then(|p| p.parent()) {
                dlg = dlg.set_directory(d);
            }
            if let Some(p) = dlg.pick_file() {
                a.audio = Some(p);
            }
        }
        match name {
            Some(n) => {
                let missing = a.audio.as_ref().is_some_and(|p| p.is_absolute() && !p.is_file());
                ui.label(RichText::new(n).size(theme::fs(11.5)).color(if missing { theme::WARN } else { theme::TEXT_MUTED }))
                    .on_hover_text(a.audio.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
                if widgets::icon_button(ui, crate::icons::TRASH, "Remove the sound track").clicked() {
                    a.audio = None;
                }
            }
            None => {
                ui.label(RichText::new("No sound").size(theme::fs(11.5)).color(theme::TEXT_MUTED));
            }
        }
    });
        if a.audio.is_some() {
            widgets::grid(ui, "movie", |ui| {
                widgets::drag(
                    ui,
                    "Sound offset",
                    "Where in the sound file frame 0 starts, in seconds (negative: the sound starts later)",
                    &mut a.audio_offset_s,
                    0.01,
                    0.0,
                );
            });
            self.audio_levels_ui(ui, a, base);
        }
    }

    /// Sound levels for audio-reactive drivers: analysed when a sound is chosen (or on request).
    fn audio_levels_ui(&mut self, ui: &mut Ui, a: &mut Animation, base: Option<&std::path::Path>) {
        if let Some((src, rx)) = &self.audio_job
            && let Ok(r) = rx.try_recv()
        {
            match r {
                Ok(l)
                    if a.audio_track(0, base)
                        .is_some_and(|t| t.path.to_string_lossy() == *src) =>
                {
                    self.audio_message = Some(format!(
                        "Sound analysed ({})",
                        rmb_core::queue::duration(l.duration())
                    ));
                    a.audio_levels = Some(l);
                }
                Ok(_) => {}
                Err(e) => self.audio_message = Some(e),
            }
            self.audio_job = None;
        }
        let Some(track) = a.audio_track(0, base) else {
            return;
        };
        let source = track.path.to_string_lossy().into_owned();
        let current = a.audio_levels.as_ref().is_some_and(|l| l.source == source);
        let start = |me: &mut Self| {
            let (tx, rx) = std::sync::mpsc::channel();
            let path = track.path.clone();
            std::thread::spawn(move || {
                let _ = tx.send(rmb_core::audio::analyse(
                    &path,
                    &rmb_core::video::ffmpeg_program(None),
                ));
            });
            me.audio_job = Some((source.clone(), rx));
            me.audio_message = None;
        };
        // A new sound: analyse it right away.
        if !current
            && self.audio_job.is_none()
            && self.audio_message.is_none()
            && track.path.is_file()
        {
            start(self);
        }
        ui.horizontal(|ui| {
        let text = if self.audio_job.is_some() {
            "Analysing the sound…".to_string()
        } else if current {
            self.audio_message.clone().unwrap_or_else(|| "Sound levels ready for drivers".into())
        } else {
            self.audio_message.clone().unwrap_or_else(|| "Sound not analysed".into())
        };
        ui.label(RichText::new(text).size(theme::fs(11.0)).color(theme::TEXT_MUTED)).on_hover_text("Drivers can follow the music: audio (loudness), bass, mid and treble, each 0..1 and smoothed. Analysed once with ffmpeg and stored in the scene");
        if self.audio_job.is_none() && ui.small_button("Analyse").on_hover_text("Analyse the sound again (needs ffmpeg)").clicked() {
            start(self);
        }
    });
    }
}

/// A driver's value over the animation as a small curve, with the current frame marked.
fn driver_curve(ui: &mut Ui, curve: &[f64], frame: usize, frames: usize) {
    let (rect, resp) = ui.allocate_exact_size(vec2(420.0, 34.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, theme::BG);
    let finite: Vec<f64> = curve.iter().copied().filter(|v| v.is_finite()).collect();
    let (lo, hi) = finite
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = (hi - lo).max(1e-12);
    let n = curve.len().max(2) - 1;
    let pt = |k: usize, v: f64| {
        pos2(
            rect.left() + 4.0 + (rect.width() - 8.0) * k as f32 / n as f32,
            rect.bottom() - 4.0 - (rect.height() - 8.0) * ((v - lo) / span) as f32,
        )
    };
    let line: Vec<egui::Pos2> = curve
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .map(|(k, v)| pt(k, *v))
        .collect();
    painter.add(egui::Shape::line(
        line,
        egui::Stroke::new(1.5, theme::ACCENT),
    ));
    let x = rect.left() + 4.0 + (rect.width() - 8.0) * frame as f32 / (frames.max(2) - 1) as f32;
    painter.line_segment(
        [pos2(x, rect.top()), pos2(x, rect.bottom())],
        egui::Stroke::new(1.0, theme::TEXT_MUTED),
    );
    resp.on_hover_text(format!(
        "From {lo:.4} to {hi:.4} over the animation; the line marks the current frame"
    ));
}
