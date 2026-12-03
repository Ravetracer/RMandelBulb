//! Writes flock demo scenes (.rmb) into a folder: birds over the bulb at sunset
//! (`birds.rmb`), a close-up of every kind side by side (`kinds.rmb`) and a fish school under
//! the water (`fish.rmb`).
use rmb_core::compose::{ObjectMaterial, Primitive, SceneObject, Shape, Transform};
use rmb_core::flock::{Flock, FlockKind, Follow};
use rmb_core::scene::ColorStop;
use rmb_core::{Scene, v3};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    // Birds circling over the bulb along a path.
    let mut s = Scene::default();
    s.background.mode = rmb_core::scene::BackgroundMode::Sky;
    s.sky.hour = 18.2;
    let mut birds = Flock::preset(FlockKind::Birds);
    (birds.count, birds.size, birds.follow, birds.path_speed, birds.time) = (160, 0.035, Follow::Path, 0.3, 12.0);
    birds.path = vec![[1.8, 0.0, 1.5], [0.0, 1.8, 1.9], [-1.8, 0.0, 1.6], [0.0, -1.8, 1.3]];
    birds.center = [1.8, 0.0, 1.5];
    birds.extent = [0.4, 0.4, 0.2];
    let lead = rmb_core::flock::path_point(&birds.path, birds.time * birds.path_speed);
    s.flocks.push(birds);
    s.camera.position = lead * 1.6 + v3(0.0, 0.0, -0.9);
    s.camera.look_at(lead * 0.5, v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&s, &dir.join("birds.rmb")).unwrap();

    // Every kind close up: one boid each, frozen in the air (no sky, plain light).
    let mut s = Scene::default();
    s.fractal.transform.position = v3(0.0, 0.0, -30.0);
    for (k, kind) in FlockKind::ALL.into_iter().enumerate() {
        let mut f = Flock::preset(kind);
        (f.count, f.size, f.speed, f.wander, f.time) = (1, 0.8, 0.0001, 0.0, 0.2);
        f.center = [k as f64 * 1.1 - 1.65, 0.0, 0.0];
        f.extent = [0.0, 0.0, 0.0];
        f.clearance = 0.0;
        s.flocks.push(f);
    }
    s.camera.position = v3(0.3, -3.2, 1.6);
    s.camera.look_at(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&s, &dir.join("kinds.rmb")).unwrap();

    // A fish school under the water around the bulb.
    let mut s = Scene::default();
    let two = |a: [f32; 3], b: [f32; 3]| vec![ColorStop::new(0.0, a), ColorStop::new(1.0, b)];
    s.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: v3(0.0, 0.0, 1.6), ..Default::default() }, material: ObjectMaterial { gradient: two([0.05, 0.2, 0.3], [0.05, 0.2, 0.3]), ..Default::default() }, ..Default::default() }];
    let mut fish = Flock::preset(FlockKind::Fish);
    (fish.count, fish.size, fish.time) = (200, 0.05, 10.0);
    fish.center = [0.0, 0.0, 0.2];
    fish.extent = [1.6, 1.6, 0.9];
    s.flocks.push(fish);
    s.march.max_distance = 40.0;
    s.camera.position = v3(2.8, -2.6, 0.3);
    s.camera.look_at(v3(0.0, 0.0, 0.2), v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&s, &dir.join("fish.rmb")).unwrap();
}
