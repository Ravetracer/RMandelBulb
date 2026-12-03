// SPDX-License-Identifier: LGPL-2.1-or-later

//! Writes night demo scenes (.rmb) into a folder: the bulb over the sea at night with lit
//! windows, a rising moon, the Milky Way and an aurora (`night.rmb`), and the windows
//! lighting up at dusk (`dusk.rmb`).
use rmb_core::compose::{ObjectMaterial, Primitive, SceneObject, Shape, Transform};
use rmb_core::scene::{BackgroundMode, ColorStop};
use rmb_core::{Scene, v3};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let mut s = Scene::default();
    s.background.mode = BackgroundMode::Sky;
    (s.sky.hour, s.sky.latitude, s.sky.day) = (21.5, 62.0, 290.0);
    (s.sky.stars, s.sky.star_brightness) = (0.8, 1.5);
    s.sky.moon.enabled = true;
    s.sky.moon.phase = 0.45;
    s.sky.milky_way.amount = 1.0;
    s.sky.aurora.amount = 1.2;
    s.windows.enabled = true;
    s.windows.size = 0.06;
    let sea_color = vec![ColorStop::new(0.0, [0.03, 0.06, 0.08]), ColorStop::new(1.0, [0.03, 0.06, 0.08])];
    let mut sea = Primitive::water();
    if let Primitive::Water { spray, .. } = &mut sea {
        *spray = 0.0;
    }
    s.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(sea), transform: Transform { position: v3(0.0, 0.0, -1.35), ..Default::default() }, material: ObjectMaterial { gradient: sea_color, ..Default::default() }, ..Default::default() }];
    s.march.max_distance = 200.0;
    // Low over the water, looking north toward the aurora, the moon to the side.
    let a = s.sky.north.to_radians();
    let north = v3(a.cos(), a.sin(), 0.0);
    s.camera.position = north * -3.4 + v3(0.4, 0.0, -0.75);
    s.camera.look_at(v3(0.0, 0.0, -0.05), v3(0.0, 0.0, 1.0));
    s.camera.fov = 70.0;
    rmb_core::io::save(&s, &dir.join("night.rmb")).unwrap();
    let m = rmb_core::night::moon_dir(&s.sky);
    println!("moon az {:.1} el {:.1}", m.y.atan2(m.x).to_degrees(), m.z.asin().to_degrees());

    // Dusk: the sun just set, some windows already lit.
    let mut d = s.clone();
    d.sky.hour = 18.3;
    d.sky.aurora.amount = 0.0;
    d.sky.milky_way.amount = 0.0;
    rmb_core::io::save(&d, &dir.join("dusk.rmb")).unwrap();
}
