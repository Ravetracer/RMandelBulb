// SPDX-License-Identifier: LGPL-2.1-or-later

//! Editors of the night scenes: the moon, the Milky Way and the aurora (part of the sky
//! editor) and the window lights (Effects tab).

use egui::{RichText, Ui};

use rmb_core::Scene;
use rmb_core::night::{Aurora, MilkyWay, Moon, WindowLights};
use rmb_core::sky::{Sky, SunPlacement};

use crate::{theme, widgets};

/// The moon, the Milky Way and the aurora (sky editor, after the sun and stars).
/// `planet`: the sky is space around a planet (the aurora rings its poles, no air around the
/// moon).
pub fn sky(ui: &mut Ui, sky: &mut Sky, planet: bool) {
    sub(ui, "Night sky");
    let d = Moon::default();
    let by_time = sky.placement == SunPlacement::TimeOfDay;
    let m = &mut sky.moon;
    widgets::grid(ui, "sky-moon", |ui| {
        widgets::checkbox(ui, "Moon", "The moon: its phase, a halo, the moonlit air and, at night, its light on the scene", &mut m.enabled);
        if m.enabled {
            widgets::slider(ui, "Phase", "0 new moon, 0.25 first quarter, 0.5 full moon, 0.75 last quarter; the lit side faces the sun", &mut m.phase, 0.0..=1.0, d.phase);
            if by_time {
                widgets::checkbox(ui, "Follows the sun", "The moon crosses the sky behind the sun by its phase (a full moon rises at sunset); off: place it yourself", &mut m.follow_sun);
            }
            if !by_time || !m.follow_sun {
                widgets::slider(ui, "Moon direction", "Direction of the moon in degrees from the x axis", &mut m.azimuth, -180.0..=180.0, d.azimuth);
                widgets::slider(ui, "Moon height", "Height of the moon above the horizon in degrees", &mut m.elevation, -10.0..=90.0, d.elevation);
            }
            widgets::slider_log(ui, "Moon size", "Angular diameter of the moon in degrees (ours: 0.52)", &mut m.size, 0.1..=30.0, d.size);
            widgets::slider_log(ui, "Moon brightness", "Brightness of the disk, the moonlit air and the moonlight", &mut m.brightness, 0.0..=10.0, d.brightness);
            widgets::color(ui, "Moon color", "Color of the moon and its light", &mut m.color);
            widgets::slider(ui, "Moon detail", "How strongly the dark patches show", &mut m.detail, 0.0..=1.0, d.detail);
            if !planet {
                widgets::slider_log(ui, "Halo", "Glow of moonlight in the air around the disk", &mut m.glow, 0.0..=5.0, d.glow);
            }
            widgets::checkbox(ui, "Moonlight", "At night the moon lights the scene: light 1 follows the moon once its light is stronger than the sun's (with \"Sun lights the scene\")", &mut m.light);
            if m.light {
                widgets::slider_log(ui, "Moonlight strength", "Intensity of the moonlight relative to the moon's brightness", &mut m.light_strength, 0.0..=10.0, d.light_strength);
            }
        }
    });
    let d = MilkyWay::default();
    let w = &mut sky.milky_way;
    widgets::grid(ui, "sky-milky", |ui| {
        widgets::slider_log(ui, "Milky Way", "Brightness of the Milky Way: a glowing band with dark dust lanes and more stars along it (0 = none); it shows where the sky is dark", &mut w.amount, 0.0..=10.0, d.amount);
        if w.amount > 0.0 {
            widgets::slider(ui, "Band direction", "Direction of the band's pole in degrees from the x axis: turns the band around the sky", &mut w.pole_azimuth, -180.0..=360.0, d.pole_azimuth);
            widgets::slider(ui, "Band tilt", "Height of the band's pole above the horizon: 90 lays the band along the horizon, 0 sends it through the zenith", &mut w.pole_elevation, -90.0..=90.0, d.pole_elevation);
            widgets::slider(ui, "Core", "Where along the band its bright core is (degrees)", &mut w.center, -180.0..=180.0, d.center);
            widgets::slider_log(ui, "Band width", "Half width of the band in degrees", &mut w.width, 1.0..=60.0, d.width);
            widgets::slider(ui, "Dust lanes", "How much the dark dust lanes hide of the band", &mut w.dust, 0.0..=1.0, d.dust);
            widgets::slider_log(ui, "Band stars", "More and fainter stars along the band", &mut w.stars, 0.0..=5.0, d.stars);
            widgets::color(ui, "Band color", "Tint of the band (its core is warmer)", &mut w.color);
        }
    });
    let d = Aurora::default();
    let a = &mut sky.aurora;
    widgets::grid(ui, "sky-aurora", |ui| {
        let what = if planet {
            "Brightness of the aurora: rings of light curtains around both poles of the planet, 20 km up, with rays along the magnetic field lines, green below and red above (0 = none). Animations move them"
        } else {
            "Brightness of the aurora: curtains of light high above the ground, with rays along the magnetic field lines, green below and red above (0 = none). Animations move them"
        };
        widgets::slider_log(ui, "Aurora", what, &mut a.amount, 0.0..=10.0, d.amount);
        if a.amount > 0.0 {
            if planet {
                widgets::slider_log(ui, "Ring size", "How far the rings lie from the poles: 1 = 7° (Earth's: about 3)", &mut a.distance, 0.0..=12.0, d.distance);
                widgets::slider_log(ui, "Ring width", "Width of the rings: 1 = 2°", &mut a.spread, 0.1..=20.0, d.spread);
                widgets::slider_log(ui, "Curtain height", "Height of the curtains over their lower edge (20 km up), in 20 km", &mut a.height, 0.1..=5.0, d.height);
            } else {
                widgets::slider(ui, "Aurora direction", "Where the aurora's middle lies, in degrees from north (North in the sun settings)", &mut a.direction, -180.0..=180.0, d.direction);
                widgets::slider_log(ui, "Aurora distance", "How far away its middle is, in heights of its lower edge: far lies low above the horizon, 0 is overhead", &mut a.distance, 0.0..=20.0, d.distance);
                widgets::slider_log(ui, "Aurora spread", "Width of the area with curtains (same units)", &mut a.spread, 0.1..=20.0, d.spread);
                widgets::slider_log(ui, "Curtain height", "Height of the curtains over their lower edge (same units)", &mut a.height, 0.1..=5.0, d.height);
            }
            widgets::slider_log(ui, "Fold size", "Size of the curtains' folds", &mut a.scale, 0.1..=10.0, d.scale);
            widgets::color(ui, "Lower color", "Color at the curtains' lower edge (oxygen green on Earth)", &mut a.color_low);
            widgets::color(ui, "Upper color", "Color toward the top (red and purple on Earth)", &mut a.color_high);
            widgets::slider_log(ui, "Aurora speed", "How fast the curtains move and change in animations", &mut a.speed, 0.0..=20.0, d.speed);
            widgets::slider_u32(ui, "Aurora seed", "Another number gives other curtains", &mut a.seed, 0..=999, d.seed);
            widgets::slider(ui, "Aurora time", "Seconds since the curtains started moving: where they are in a still image (animations advance it)", &mut a.time, 0.0..=600.0, d.time);
        }
    });
}

/// The window lights section (Effects tab).
pub fn windows(ui: &mut Ui, scene: &mut Scene) {
    let sec = widgets::section(ui, "Window lights", true);
    if sec.reset {
        scene.windows = WindowLights::default();
    }
    if !sec.open {
        return;
    }
    let d = WindowLights::default();
    let mut size_to_view = false;
    let sky = scene.background.mode == rmb_core::scene::BackgroundMode::Sky;
    let planet = rmb_core::planet::scene_planet(scene).is_some();
    let w = &mut scene.windows;
    widgets::grid(ui, "windows", |ui| {
        widgets::checkbox(ui, "Window lights", "Lit windows on the steep faces of the surfaces, in a grid of floors and rooms: a fractal city at night. Not on water, plants or flocks", &mut w.enabled);
        if !w.enabled {
            return;
        }
        widgets::slider_log(ui, "Window size", "Width of a window's cell (world units)", &mut w.size, 0.00001..=10.0, d.size);
        widgets::slider_log(ui, "Floor height", "Height of a floor over the cell's width", &mut w.aspect, 0.3..=4.0, d.aspect);
        widgets::slider(ui, "Glass", "Share of the cell taken by the glass", &mut w.window, 0.05..=0.98, d.window);
        widgets::slider(ui, "Lit", "Share of the windows that are lit", &mut w.share, 0.0..=1.0, d.share);
        widgets::slider_log(ui, "Brightness", "Brightness of the lit windows", &mut w.brightness, 0.0..=50.0, d.brightness);
        widgets::slider(ui, "Variation", "How much darker single windows may be", &mut w.variation, 0.0..=1.0, d.variation);
        widgets::slider(ui, "Warm", "Share of the windows with warm light (the others are cold)", &mut w.warm, 0.0..=1.0, d.warm);
        widgets::color(ui, "Warm color", "Color of the warm windows (lamps)", &mut w.warm_color);
        widgets::color(ui, "Cold color", "Color of the cold windows (fluorescent light)", &mut w.cold_color);
        widgets::slider(ui, "Flicker", "Share of the lit windows that flicker like a television (in animations)", &mut w.flicker, 0.0..=1.0, d.flicker);
        widgets::slider_log(ui, "Switching", "How often a window switches on or off, per minute (in animations; 0 = never)", &mut w.switching, 0.0..=60.0, d.switching);
        widgets::slider_u32(ui, "Seed", "Another number lights other windows", &mut w.seed, 0..=999, d.seed);
        widgets::slider(ui, "Time", "Seconds since the flickering and switching started: where they are in a still image (animations advance it)", &mut w.time, 0.0..=600.0, d.time);
        widgets::checkbox(ui, "At dusk", "With the sky: the windows light up one by one as the sun goes down (from 4° above to 8° below the horizon); on a planet the city lights come on where the sun sets there. Off: always lit", &mut w.dusk);
        widgets::checkbox(ui, "On objects", "Also on the other objects (landscapes, shapes, models), not only the main fractal", &mut w.objects);
    });
    if !scene.windows.enabled {
        return;
    }
    if ui.button("Size to view").on_hover_text("Sets the window size from the distance to the surface in the middle of the view").clicked() {
        size_to_view = true;
    }
    if size_to_view {
        let t = rmb_core::render::cpu::pick_center(scene).map(|(t, _)| t).unwrap_or_else(|| rmb_core::render::cpu::distance_at_camera(scene).max(1e-6));
        scene.windows.size = t / 30.0;
    }
    if planet {
        ui.label(RichText::new("On the planet: city lights on the low land near the coasts (Lit, Brightness, Variation, Warm, the colors, Seed and At dusk apply).").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
    }
    if scene.windows.dusk && sky && !planet && rmb_core::night::WindowFrame::for_scene(scene).is_none() {
        ui.label(RichText::new("The sun is up: the windows light up at dusk.").size(theme::fs(11.0)).color(theme::TEXT_MUTED));
    }
}

fn sub(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).color(theme::TEXT_MUTED).size(theme::fs(11.0)));
}
