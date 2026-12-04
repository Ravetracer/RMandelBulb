// SPDX-License-Identifier: LGPL-2.1-or-later

//! Writes planet example scenes into a folder (`planet_demo dir`): the whole planet from space
//! with its night side (`orbit.rmb`), its rim over the horizon from a low orbit (`limb.rmb`),
//! the coast at sunset from a plane's height (`coast.rmb`), the other presets from space
//! (`ocean.rmb`, `desert.rmb`, `ice.rmb`, `alien.rmb`), the clouds from space (`clouds.rmb`),
//! the night side with city lights (`night.rmb`), rain under the clouds (`rain.rmb`) and a
//! fly-down animation from orbit to 300 m over a coast (`flydown.rmb`). The main fractal stays
//! inside the planet, out of sight.
use rmb_core::compose::{ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
use rmb_core::planet::PlanetPreset;
use rmb_core::scene::{ColorStop, Light};
use rmb_core::sky::SunPlacement;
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

/// A scene in space around the planet: the sky's sun from `sun_az` / `sun_el` (world).
fn base(objects: Vec<SceneObject>, sun_az: f64, sun_el: f64) -> Scene {
    let mut s = Scene::default();
    s.lighting.lights = vec![Light { camera_relative: false, ..Light::default() }];
    s.material.specular = 0.1;
    s.objects = objects;
    s.march.max_distance = 40.0;
    s.march.max_steps = 1000;
    rmb_core::planet::space_sky(&mut s);
    s.sky.placement = SunPlacement::Manual;
    s.sky.azimuth = sun_az;
    s.sky.elevation = sun_el;
    s.sky.sun_light_strength = 0.7;
    s.lighting.ambient = 0.6;
    rmb_core::sky::sync_sun(&mut s);
    s
}

/// The clouds on.
fn cloudy(mut s: Scene, preset: &str) -> Scene {
    s.sky.clouds.enabled = true;
    s.sky.clouds.apply_preset(preset);
    rmb_core::sky::sync_sun(&mut s);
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
    s.sky.azimuth = sun.y.atan2(sun.x).to_degrees();
    s.sky.elevation = sun.z.clamp(-1.0, 1.0).asin().to_degrees();
    rmb_core::sky::sync_sun(s);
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

    // Clouds from space: weather systems, the sunset light on them at the night side's edge.
    let mut s = cloudy(base(vec![planet(PlanetPreset::Earthlike), sea()], 140.0, 20.0), "Fair weather");
    s.camera.position = v3(-11.0, -6.0, 3.0);
    s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
    save(&s, "clouds.rmb");

    // The night side: city lights, the stars.
    let mut s = base(vec![planet(PlanetPreset::Earthlike), sea()], 160.0, 10.0);
    s.windows.enabled = true;
    s.camera.position = v3(5.5, 4.0, 2.5);
    s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
    save(&s, "night.rmb");

    // Rain under the clouds, seen from a low hill.
    let mut s = cloudy(base(vec![planet(PlanetPreset::Earthlike), sea()], 0.0, 0.0), "Overcast");
    s.sky.clouds.base = 3.0;
    s.sky.weather.apply_preset("Downpour");
    view(&mut s, v3(-0.2, -0.55, 0.81), 0.0004, v3(1.0, 0.0, 0.0), 2.0, 40.0, 25.0);
    save(&s, "rain.rmb");

    // A fly-down from orbit to 300 m over a coast in the afternoon (Camera › Planet ›
    // Fly-down animation).
    let mut s = cloudy(base(vec![planet(PlanetPreset::Earthlike), sea()], 200.0, 35.0), "Fair weather");
    s.camera.position = v3(-11.0, -6.0, 3.0);
    s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
    let spot = rmb_core::planet::planet_spot(&s, v3(-0.2, -0.55, 0.81)).unwrap();
    let cams = rmb_core::planet::fly_down(&s, &s.camera, spot.center + spot.up * spot.surface, 300.0).unwrap();
    let n = cams.len();
    let mut anim = rmb_core::animation::Animation { fps: 30.0, ..Default::default() };
    let frames = (30.0 * 12.0 / (n - 1) as f64).round() as u32;
    for (i, c) in cams.into_iter().enumerate() {
        use rmb_core::animation::Easing;
        let easing = if i == 0 { Easing::EaseIn } else if i + 2 == n { Easing::EaseOut } else { Easing::Linear };
        anim.keyframes.push(rmb_core::animation::Keyframe { scene: Scene { camera: c, ..s.clone() }, frames, easing, time_s: None });
    }
    s.animation = Some(anim);
    save(&s, "flydown.rmb");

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
