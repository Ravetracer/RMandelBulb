// SPDX-License-Identifier: LGPL-2.1-or-later

//! The built-in model library in the editors: thumbnails, a picker by category and the
//! credit line of a model.

use std::collections::HashMap;

use egui::{RichText, Ui, vec2};
use rmb_core::assets::{self, Category};

use crate::theme;

/// Thumbnails made so far (None: the model could not be decoded) and how many were made in
/// the current frame (a few per frame, so opening the picker does not stall).
#[derive(Clone, Default)]
struct Thumbs {
    map: HashMap<String, Option<egui::TextureHandle>>,
    frame: u64,
    made: u32,
}

const THUMB: u32 = 96;
const PER_FRAME: u32 = 4;

/// The thumbnail of model `name` (None while it is still waiting for its turn).
pub fn thumbnail(ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("model-thumbs");
    let mut t = ctx.data(|d| d.get_temp::<Thumbs>(id)).unwrap_or_default();
    if let Some(tex) = t.map.get(name) {
        return tex.clone();
    }
    let frame = ctx.cumulative_frame_nr();
    if t.frame != frame {
        (t.frame, t.made) = (frame, 0);
    }
    if t.made >= PER_FRAME {
        ctx.request_repaint();
        return None;
    }
    t.made += 1;
    let tex = assets::asset(name).map(|a| {
        let img = assets::thumbnail(&a, THUMB);
        let img = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        ctx.load_texture(format!("model-thumb-{name}"), img, egui::TextureOptions::LINEAR)
    });
    t.map.insert(name.to_string(), tex.clone());
    ctx.data_mut(|d| d.insert_temp(id, t));
    tex
}

/// Who made model `name` and under which license.
pub fn credit_line(name: &str) -> Option<String> {
    let lib = assets::library();
    let e = &lib.entries[lib.find(name)?];
    let c = lib.credits.get(e.credit)?;
    if c.author.is_empty() {
        return Some(format!("{}, {}", c.license, c.source));
    }
    Some(format!("\"{}\" by {}, {} ({})", c.work, c.author, c.license, c.link))
}

/// A grid of the models of `categories` with their thumbnails; returns the one clicked.
pub fn picker(ui: &mut Ui, categories: &[Category], size: f32) -> Option<String> {
    let lib = assets::library();
    let mut picked = None;
    egui::ScrollArea::vertical().max_height(420.0).auto_shrink([true, true]).show(ui, |ui| {
        for &cat in categories {
            ui.label(RichText::new(cat.label().to_uppercase()).size(theme::fs(10.5)).color(theme::TEXT_MUTED).strong());
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(size * 5.0 + 30.0);
                for e in lib.entries.iter().filter(|e| e.category == cat) {
                    let tip = format!("{}\n{}", e.name, credit_line(&e.name).unwrap_or_default());
                    let resp = match thumbnail(ui.ctx(), &e.name) {
                        Some(tex) => ui.add(egui::Button::image(egui::Image::new(&tex).fit_to_exact_size(vec2(size, size)))),
                        None => ui.add_sized(vec2(size + 8.0, size + 8.0), egui::Button::new(RichText::new("…").color(theme::TEXT_MUTED))),
                    };
                    if resp.on_hover_text(tip).clicked() {
                        picked = Some(e.name.clone());
                    }
                }
            });
            ui.add_space(4.0);
        }
    });
    picked
}

/// The credits of the library's attributed sets (About): work, author, license, link. The
/// other sets are public domain (CC0) and named by their source only.
pub fn credits(ui: &mut Ui) {
    for c in assets::library().credits.iter().filter(|c| !c.author.is_empty()) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&c.work).strong());
            ui.label(format!("by {}, {}", c.author, c.license));
            ui.hyperlink(&c.link);
        });
    }
}
