// SPDX-License-Identifier: LGPL-2.1-or-later

//! Writes landscape example scenes into a folder (`landscape_demo dir`): the bulb over a
//! mountain lake (`mountains.rmb`), an island in the sea (`island.rmb`), desert canyons
//! (`canyons.rmb`), rolling hills (`hills.rmb`), an alien world (`alien.rmb`), each under
//! the sky, and a forest on the hills (`forest.rmb`: pines, broadleaf trees, bushes,
//! flowers; `forest-wide.rmb` from high above).
use rmb_core::compose::{
    LandscapePreset, ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform,
};
use rmb_core::scene::{BackgroundMode, ColorStop};
use rmb_core::{Scene, v3};

/// The landscape `scale` times its size, moved so that its lowest point near the middle lies
/// under the origin (the bulb floats over a valley), `z` the object's height.
fn land(preset: LandscapePreset, z: f64, scale: f64) -> SceneObject {
    let shape = preset.primitive();
    let a = shape.params();
    let mut low = (f64::MAX, 0.0, 0.0);
    for i in 0..40 {
        for j in 0..40 {
            let (x, y) = ((i as f64 - 20.0) * 0.1, (j as f64 - 20.0) * 0.1);
            let h = rmb_core::compose::landscape_height(&a, x, y);
            if h < low.0 {
                low = (h, x, y);
            }
        }
    }
    SceneObject {
        name: "Landscape".into(),
        shape: Shape::Primitive(shape),
        transform: Transform {
            position: v3(-low.1 * scale, -low.2 * scale, z),
            scale,
            ..Default::default()
        },
        material: ObjectMaterial {
            gradient: preset.gradient(),
            pattern: Pattern::Landscape,
            pattern_size: 1.0,
            color_scale: 1.0,
            repeat: false,
            own: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn sea(z: f64) -> SceneObject {
    let mut water = Primitive::water();
    if let Primitive::Water {
        spray, amplitude, ..
    } = &mut water
    {
        *spray = 0.0;
        *amplitude = 0.03;
    }
    let color = vec![
        ColorStop::new(0.0, [0.02, 0.07, 0.09]),
        ColorStop::new(1.0, [0.03, 0.09, 0.1]),
    ];
    SceneObject {
        name: "Sea".into(),
        shape: Shape::Primitive(water),
        transform: Transform {
            position: v3(0.0, 0.0, z),
            ..Default::default()
        },
        material: ObjectMaterial {
            gradient: color,
            own: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The camera at (`x`, `y`), `up` above the landscape (the first object), looking at `at`.
fn place(s: &mut Scene, x: f64, y: f64, up: f64, at: rmb_core::V3) {
    let o = &s.objects[0];
    let Shape::Primitive(p) = &o.shape else {
        return;
    };
    let t = &o.transform;
    let ground = t.position.z
        + t.scale
            * rmb_core::compose::landscape_height(
                &p.params(),
                (x - t.position.x) / t.scale,
                (y - t.position.y) / t.scale,
            );
    let sea = s
        .objects
        .get(1)
        .map_or(f64::MIN, |w| w.transform.position.z);
    s.camera.position = v3(x, y, ground.max(sea) + up);
    s.camera.look_at(at, v3(0.0, 0.0, 1.0));
}

fn base(hour: f64) -> Scene {
    let mut s = Scene::default();
    s.background.mode = BackgroundMode::Sky;
    s.sky.hour = hour;
    s.sky.clouds.enabled = true;
    s.sky.clouds.apply_preset("Cumulus");
    s.lighting.ambient = 1.0;
    s.fog.density = 0.01;
    s.fog.from_background = true;
    s.march.max_distance = 200.0;
    s.march.max_steps = 1000;
    s
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let save = |s: &mut Scene, name: &str| {
        rmb_core::sky::sync_sun(s);
        let p = dir.join(name);
        rmb_core::io::save(s, &p).unwrap();
        println!("{}", p.display());
    };

    // The bulb above a mountain lake.
    let mut s = base(16.0);
    s.objects = vec![land(LandscapePreset::Mountains, -3.0, 2.0), sea(-1.6)];
    place(&mut s, 4.6, -4.4, 1.4, v3(0.0, 0.0, -0.6));
    save(&mut s, "mountains.rmb");

    // An island in the sea, from above.
    let mut s = base(10.0);
    s.objects = vec![land(LandscapePreset::Island, -2.2, 1.0), sea(-1.5)];
    s.camera.position = v3(1.0, -9.0, 3.5);
    s.camera.look_at(v3(0.0, 0.0, -1.0), v3(0.0, 0.0, 1.0));
    save(&mut s, "island.rmb");

    // Desert canyons in the afternoon, no water.
    let mut s = base(17.0);
    s.sky.clouds.enabled = false;
    s.objects = vec![land(LandscapePreset::Canyons, -2.2, 2.0)];
    place(&mut s, 3.0, -3.0, 0.5, v3(0.0, 0.0, -0.6));
    save(&mut s, "canyons.rmb");

    // Rolling hills.
    let mut s = base(9.0);
    s.objects = vec![land(LandscapePreset::Hills, -1.6, 2.0)];
    place(&mut s, 3.0, -3.0, 0.4, v3(0.0, 0.0, -0.5));
    save(&mut s, "hills.rmb");

    // An alien world under a strange sky.
    let mut s = base(18.0);
    s.sky.apply_preset("Alien violet");
    s.objects = vec![land(LandscapePreset::Alien, -2.4, 2.0)];
    place(&mut s, 4.2, -4.0, 1.2, v3(0.0, 0.0, -0.5));
    save(&mut s, "alien.rmb");

    // A forest on the hills: pines higher up, broadleaf trees and bushes lower down, flowers
    // in the meadows.
    let mut s = base(15.0);
    let mut hills = land(LandscapePreset::Hills, -1.6, 2.0);
    hills.plants = ["Pine", "Broadleaf tree", "Bush", "Flowers"]
        .iter()
        .filter_map(|n| rmb_core::plants::PlantSpecies::preset(n))
        .collect();
    hills.plants[0].min_height = 0.25;
    hills.plants[1].max_height = 0.3;
    s.objects = vec![hills];
    place(&mut s, 2.6, -2.4, 0.25, v3(0.0, 0.0, -1.0));
    save(&mut s, "forest.rmb");
    // The same forest from high above: mostly far plants.
    place(&mut s, 6.0, -5.5, 2.2, v3(0.0, 0.0, -1.2));
    save(&mut s, "forest-wide.rmb");
}
