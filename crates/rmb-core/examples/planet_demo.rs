// SPDX-License-Identifier: LGPL-2.1-or-later

//! Writes planet example scenes into a folder (`planet_demo dir`): the whole planet from space
//! with its night side (`orbit.rmb`), its rim over the horizon from a low orbit (`limb.rmb`),
//! the coast at sunset from a plane's height (`coast.rmb`), and the other presets from space
//! (`ocean.rmb`, `desert.rmb`, `ice.rmb`, `alien.rmb`). The main fractal stays inside the
//! planet, out of sight.
use rmb_core::compose::{ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
use rmb_core::planet::PlanetPreset;
use rmb_core::scene::{BackgroundMode, ColorStop, Light};
use rmb_core::{Scene, V3, v3};

/// World radius of the planets.
const RADIUS: f64 = 3.0;

fn planet(preset: PlanetPreset) -> SceneObject {
    SceneObject {
        name: "Planet".into(),
        shape: Shape::Primitive(preset.primitive()),
        transform: Transform { scale: RADIUS, ..Default::default() },
        material: ObjectMaterial { gradient: preset.gradient(), pattern: Pattern::Landscape, pattern_size: 0.02, color_scale: 1.0, repeat: false, own: true, ..Default::default() },
        ..Default::default()
    }
}

fn sea() -> SceneObject {
    let mut water = Primitive::water();
    if let Primitive::Water { amplitude, wavelength, spray, speed, .. } = &mut water {
        *amplitude = 0.0004;
        *wavelength = 0.01;
        *spray = 0.0;
        *speed = 0.0;
    }
    let color = vec![ColorStop::new(0.0, [0.01, 0.04, 0.08]), ColorStop::new(1.0, [0.02, 0.07, 0.11])];
    SceneObject { name: "Sea".into(), shape: Shape::Primitive(water), material: ObjectMaterial { gradient: color, own: true, ..Default::default() }, ..Default::default() }
}

fn base(objects: Vec<SceneObject>, sun_az: f64, sun_el: f64) -> Scene {
    let mut s = Scene::default();
    s.background.mode = BackgroundMode::Solid;
    s.background.top = [0.0; 3];
    s.background.horizon = [0.0; 3];
    s.background.bottom = [0.0; 3];
    s.lighting.lights = vec![Light { azimuth: sun_az, elevation: sun_el, camera_relative: false, intensity: 1.6, color: [1.0, 0.97, 0.92], ..Light::default() }];
    s.lighting.ambient = 0.15;
    s.material.specular = 0.1;
    s.lighting.sky_color = [0.6, 0.75, 1.0];
    s.lighting.ground_color = [0.3, 0.3, 0.3];
    s.objects = objects;
    s.march.max_distance = 40.0;
    s.march.max_steps = 1000;
    s
}

/// A view from `alt` above the ground over the direction `up` (from the planet's center),
/// heading toward `ahead` (turned along the ground), looking `pitch` degrees down; the sun
/// `sun_el` degrees above the local horizon, `sun_az` degrees to the right of the heading.
fn view(s: &mut Scene, up: V3, alt: f64, ahead: V3, pitch: f64, sun_az: f64, sun_el: f64) {
    let up = up.normalize();
    let fwd = (ahead - up * ahead.dot(up)).normalize();
    let right = fwd.cross(up);
    let p = pitch.to_radians();
    // Above the ground (or the sea) under the camera.
    let a = PlanetPreset::Earthlike.primitive().params();
    let ground = rmb_core::planet::planet_height(&a, up, a[2]).max(a[7]) * RADIUS;
    s.camera.position = up * (RADIUS + ground + alt);
    s.camera.look_at(s.camera.position + fwd * p.cos() - up * p.sin(), up);
    let (az, el) = (sun_az.to_radians(), sun_el.to_radians());
    let sun = (fwd * az.cos() + right * az.sin()) * el.cos() + up * el.sin();
    let l = &mut s.lighting.lights[0];
    l.azimuth = sun.y.atan2(sun.x).to_degrees();
    l.elevation = sun.z.clamp(-1.0, 1.0).asin().to_degrees();
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let save = |s: &Scene, name: &str| {
        let p = dir.join(name);
        rmb_core::io::save(s, &p).unwrap();
        println!("{}", p.display());
    };

    // The whole planet, the sun from the side: day, dusk and night side.
    let mut s = base(vec![planet(PlanetPreset::Earthlike), sea()], 140.0, 20.0);
    s.camera.position = v3(-11.0, -6.0, 3.0);
    s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
    save(&s, "orbit.rmb");

    // From a low orbit: the air's rim over the horizon, the sun low ahead.
    let mut s = base(vec![planet(PlanetPreset::Earthlike), sea()], 0.0, 0.0);
    view(&mut s, v3(-0.3, -1.0, 0.25), 0.25, v3(1.0, 0.0, 0.3), 16.0, 35.0, 8.0);
    save(&s, "limb.rmb");

    // A coast at sunset, seen from a plane's height.
    let mut s = base(vec![planet(PlanetPreset::Earthlike), sea()], 0.0, 0.0);
    view(&mut s, v3(-0.2, -0.55, 0.81), 0.012, v3(1.0, 0.0, 0.0), 4.0, -25.0, 4.0);
    save(&s, "coast.rmb");

    for (preset, name) in [(PlanetPreset::Ocean, "ocean.rmb"), (PlanetPreset::Desert, "desert.rmb"), (PlanetPreset::Ice, "ice.rmb"), (PlanetPreset::Alien, "alien.rmb")] {
        let mut objects = vec![planet(preset)];
        if !matches!(preset, PlanetPreset::Desert) {
            objects.push(sea());
        }
        let mut s = base(objects, 140.0, 20.0);
        s.camera.position = v3(-11.0, -6.0, 3.0);
        s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
        save(&s, name);
    }
}
