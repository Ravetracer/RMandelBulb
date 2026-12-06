// SPDX-License-Identifier: LGPL-2.1-or-later

//! Editor of the flocks and swarms (Effects tab): add a flock of a kind where the view looks,
//! its numbers, flight rules, where it goes, its looks and its time.

use egui::{RichText, Ui};

use rmb_core::Scene;
use rmb_core::flock::{Flock, FlockKind, Follow, MAX_BOIDS, MAX_FLOCKS, Status};
use rmb_core::math::V3;

use crate::{theme, widgets};

/// The point in the middle of the view and its distance (a point ahead when nothing is hit).
fn view_point(scene: &Scene) -> (V3, f64) {
    let cam = &scene.camera;
    match rmb_core::render::cpu::pick_center(scene) {
        Some((t, _)) => (cam.position + cam.forward * (t * 0.6), t),
        None => {
            let t = rmb_core::render::cpu::distance_at_camera(scene).max(0.1) * 2.0;
            (cam.position + cam.forward * t, t)
        }
    }
}

/// A flock of `kind` sized to the view: in front of the surface in the middle of the view.
/// Around a planet: at its real size, just above the ground (fish just below the sea) where
/// the view looks.
fn new_flock(scene: &Scene, kind: FlockKind) -> Flock {
    let (mut p, t) = view_point(scene);
    let mut f = Flock::preset(kind);
    let mut scale = t / 4.0;
    if let (Some(ground), Some((o, _))) = (rmb_core::planet::ground_radius(scene), rmb_core::planet::scene_planet(scene)) {
        scale = kind.metres() * rmb_core::planet::planet_km(ground) / 1000.0 / f.size;
        if let Some((th, _)) = rmb_core::render::cpu::pick_center(scene) {
            let hit = scene.camera.position + scene.camera.forward * th;
            let up = (hit - o.transform.position).normalize();
            let len = f.size * scale;
            p = hit + up * if kind.swims() { -10.0 * len } else { (f.clearance + 10.0) * len };
        }
    }
    f.size *= scale;
    f.extent = f.extent.map(|e| e * scale);
    f.center = p.to_array();
    f.target = p.to_array();
    f.seed = scene.flocks.len() as u32 + 1;
    f
}

pub fn show(ui: &mut Ui, scene: &mut Scene) {
    let sec = widgets::section(ui, "Flocks and swarms", true);
    if sec.reset {
        scene.flocks.clear();
    }
    if !sec.open {
        return;
    }
    ui.horizontal(|ui| {
        widgets::label(ui, "Add", "Adds a flock in front of the surface in the middle of the view, sized to the view (around a planet: at its real size just above the ground). The boids fly by the flocking rules, keep clear of all surfaces and stay above the water (fish below it)");
        egui::ComboBox::from_id_salt("flock-add").selected_text("Choose…").show_ui(ui, |ui| {
            for kind in FlockKind::ALL {
                if ui.selectable_label(false, kind.label()).clicked() {
                    let f = new_flock(scene, kind);
                    scene.flocks.push(f);
                }
            }
        });
    });
    if scene.flocks.len() > MAX_FLOCKS {
        ui.label(RichText::new(format!("Only the first {MAX_FLOCKS} switched-on flocks are drawn.")).size(theme::fs(11.0)).color(theme::WARN));
    }
    let mut remove = None;
    let mut to_view = None;
    for k in 0..scene.flocks.len() {
        let status = rmb_core::flock::status(scene, k);
        let f = &mut scene.flocks[k];
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut f.enabled, "").on_hover_text("Draw this flock");
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(120.0)).on_hover_text("Name of the flock");
            if widgets::icon_button(ui, crate::icons::TRASH, "Remove this flock").clicked() {
                remove = Some(k);
            }
        });
        match status {
            Some(Status::Running(p)) => {
                ui.add(egui::ProgressBar::new(p).show_percentage().text("Simulating…")).on_hover_text("The flight up to the flock's time is computed in the background; the flock appears when it is done");
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            Some(Status::Failed(e)) => {
                ui.label(RichText::new(e).size(theme::fs(11.0)).color(theme::WARN));
            }
            _ => {}
        }
        if let Some(a) = flock(ui, f, k) {
            to_view = Some((k, a));
        }
    }
    // Places taken from the view (a CPU pick: only on a click).
    if let Some((k, a)) = to_view {
        let p = view_point(scene).0.to_array();
        let f = &mut scene.flocks[k];
        match a {
            ToView::Box => (f.center, f.target) = (p, p),
            ToView::PathPoint => f.path.push(p),
        }
    }
    if let Some(k) = remove {
        scene.flocks.remove(k);
    }
}

/// Something placed in the middle of the view.
enum ToView {
    Box,
    PathPoint,
}

fn flock(ui: &mut Ui, f: &mut Flock, k: usize) -> Option<ToView> {
    let mut to_view = None;
    let d = Flock::preset(f.kind);
    let mut kind = f.kind;
    widgets::segmented(
        ui,
        &mut kind,
        &[
            (FlockKind::Birds, "Birds", "Birds that flap when they climb and glide when they dive"),
            (FlockKind::Bats, "Bats", "Bats with fast, deep wing beats and a jittery flight"),
            (FlockKind::Insects, "Insects", "A swarm of small insects buzzing around a spot"),
            (FlockKind::Fish, "Fish", "A school of fish swinging their tails; they stay below the water"),
        ],
    );
    if kind != f.kind {
        // The new kind's flight and looks, sized like the old flock.
        let p = Flock::preset(kind);
        let scale = f.size / Flock::preset(f.kind).size;
        *f = Flock { kind, size: p.size * scale, name: p.name.clone(), center: f.center, extent: f.extent, follow: f.follow, target: f.target, pull: f.pull, path: f.path.clone(), path_speed: f.path_speed, seed: f.seed, time: f.time, enabled: f.enabled, model: String::new(), ..p };
    }
    widgets::grid(ui, &format!("flock-{k}"), |ui| {
        widgets::slider_u32(ui, "Count", "Number of boids (more cost more time per frame and to simulate)", &mut f.count, 1..=MAX_BOIDS, d.count);
        widgets::slider_u32(ui, "Seed", "Another seed starts the boids at other places", &mut f.seed, 0..=999, d.seed);
        widgets::slider_log(ui, "Size", "Body length of a boid (world units)", &mut f.size, 0.0001..=10.0, d.size);
        widgets::slider(ui, "Size variation", "How much smaller single boids may be", &mut f.size_variation, 0.0..=0.9, d.size_variation);
        widgets::slider(ui, "Time", "Seconds since the flock started flying: where it is in a still image. Animations advance it by one per second; long times take longer to simulate", &mut f.time, 0.0..=120.0, d.time);
    });
    egui::CollapsingHeader::new("Flight").id_salt(("flock-flight", k)).show(ui, |ui| {
        widgets::grid(ui, &format!("flock-flight-{k}"), |ui| {
            widgets::slider_log(ui, "Speed", "Cruising speed in body lengths per second", &mut f.speed, 0.1..=100.0, d.speed);
            widgets::slider_log(ui, "Agility", "How quickly a boid turns (accelerations up to this many speeds per second)", &mut f.agility, 0.1..=20.0, d.agility);
            widgets::slider_log(ui, "Separation", "How strongly boids keep their spacing from their nearest neighbors", &mut f.separation, 0.0..=10.0, d.separation);
            widgets::slider_log(ui, "Alignment", "How strongly boids fly the way their neighbors fly (high: an orderly flock, low: a swarm)", &mut f.alignment, 0.0..=10.0, d.alignment);
            widgets::slider_log(ui, "Cohesion", "How strongly boids keep together", &mut f.cohesion, 0.0..=10.0, d.cohesion);
            widgets::slider_log(ui, "Wander", "Random changes of direction of each boid", &mut f.wander, 0.0..=10.0, d.wander);
            widgets::slider_log(ui, "Spacing", "Distance a boid keeps from its neighbors, in body lengths", &mut f.spacing, 0.5..=50.0, d.spacing);
            widgets::slider_log(ui, "View", "How far a boid sees its neighbors, in body lengths (it follows the seven nearest)", &mut f.view, 1.0..=200.0, d.view);
            widgets::slider_log(ui, "Clearance", "Distance kept from all surfaces and the water, in body lengths (0: none)", &mut f.clearance, 0.0..=100.0, d.clearance);
        });
    });
    egui::CollapsingHeader::new("Where it goes").id_salt(("flock-goal", k)).show(ui, |ui| {
        widgets::segmented(
            ui,
            &mut f.follow,
            &[
                (Follow::Roam, "Roam", "The flock starts in the box and keeps within it"),
                (Follow::Target, "Target", "The flock heads for the target and circles around it; keyframe the target to lead it"),
                (Follow::Path, "Path", "The flock follows a point moving along a closed path through the path points"),
            ],
        );
        widgets::grid(ui, &format!("flock-box-{k}"), |ui| {
            vec3(ui, "Box center", "Middle of the box the flock starts in (and roams)", &mut f.center);
            vec3(ui, "Box size", "Half sizes of the box along x, y and z (around a planet: along the ground at the box center, z up). A box much wider than the view distance splits the flock into separate groups", &mut f.extent);
            if f.follow == Follow::Target {
                vec3(ui, "Target", "Point the flock heads for", &mut f.target);
            }
            if f.follow != Follow::Roam {
                widgets::slider_log(ui, "Pull", "How strongly the flock heads for the target or the path", &mut f.pull, 0.0..=10.0, d.pull);
            }
            if f.follow == Follow::Path {
                widgets::slider_log(ui, "Path speed", "Speed of the leading point along the path (world units per second); keep it below the flock's own speed", &mut f.path_speed, 0.001..=100.0, d.path_speed);
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Box to view").on_hover_text("Moves the box (and the target) in front of the surface in the middle of the view").clicked() {
                to_view = Some(ToView::Box);
            }
            if f.follow == Follow::Path && ui.button("Add path point").on_hover_text("Adds a path point in front of the surface in the middle of the view: move the view, then add the next one").clicked() {
                to_view = Some(ToView::PathPoint);
            }
        });
        if f.follow == Follow::Path {
            if f.path.len() < 2 {
                ui.label(RichText::new("A path needs at least two points.").size(theme::fs(11.0)).color(theme::WARN));
            }
            let mut drop = None;
            for (i, p) in f.path.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("{}", i + 1));
                    for v in p.iter_mut() {
                        widgets::fine_drag_value(ui, v, 0.005);
                    }
                    if widgets::icon_button(ui, crate::icons::TRASH, "Remove this point").clicked() {
                        drop = Some(i);
                    }
                });
            }
            if let Some(i) = drop {
                f.path.remove(i);
            }
        }
    });
    egui::CollapsingHeader::new("Looks").id_salt(("flock-look", k)).show(ui, |ui| {
        widgets::grid(ui, &format!("flock-look-{k}"), |ui| {
            let beat = if f.kind == FlockKind::Fish { "Tail beats per second" } else { "Wing beats per second" };
            widgets::slider_log(ui, "Beat", beat, &mut f.beat, 0.1..=300.0, d.beat);
            let names = rmb_core::flock::model_names(f.kind);
            widgets::label(ui, "Model", "Draw an animal of the built-in model library (textured, its wings or tail moving with the beats) instead of the simple shape");
            ui.horizontal(|ui| {
                if !f.model.is_empty()
                    && let Some(tex) = crate::model_library::thumbnail(ui.ctx(), &f.model)
                {
                    ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(32.0, 32.0)));
                }
                egui::ComboBox::from_id_salt(("flock-model", k)).selected_text(if f.model.is_empty() { "Simple shape" } else { f.model.as_str() }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.model, String::new(), "Simple shape").on_hover_text("Round bodies with flat wings or fins in the colors below");
                    for n in names {
                        let tip = crate::model_library::credit_line(n).unwrap_or_default();
                        ui.selectable_value(&mut f.model, n.to_string(), n).on_hover_text(tip);
                    }
                });
            });
            ui.end_row();
            let model = !f.model.is_empty();
            let flap_tip = if model { "0: the model holds its first pose; above 0 it moves with the beats" } else { "How far the wings move (0: held still)" };
            if f.kind != FlockKind::Fish || model {
                widgets::slider(ui, "Flap", flap_tip, &mut f.flap, 0.0..=1.0, d.flap);
            }
            if !model {
                widgets::color(ui, "Body", "Color of the bodies", &mut f.body_color);
                widgets::color(ui, if f.kind == FlockKind::Fish { "Fins" } else { "Wings" }, "Color of the wings or fins", &mut f.wing_color);
                widgets::slider(ui, "Shade", "How much darker single boids may be", &mut f.shade, 0.0..=1.0, d.shade);
            }
        });
        ui.label(RichText::new("Highlights, gloss and texture layers come from the main fractal's material.").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
    });
    to_view
}

fn vec3(ui: &mut Ui, text: &str, tip: &str, v: &mut [f64; 3]) {
    widgets::label(ui, text, tip);
    ui.horizontal(|ui| {
        for c in v.iter_mut() {
            widgets::fine_drag_value(ui, c, 0.005);
        }
    });
    ui.end_row();
}
