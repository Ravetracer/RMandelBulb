//! Writes demo scenes with plants from the model library (.rmb) into a folder: a garden of
//! grass, bushes, palms and rocks on a ground plane (`garden.rmb`, `garden_close.rmb`) and
//! a bulb overgrown with ferns (`bulb_ferns.rmb`).
use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
use rmb_core::plants::PlantSpecies;
use rmb_core::{Scene, v3};

fn model(name: &str, spacing: f64, height: f64, density: f64) -> PlantSpecies {
    let mut s = PlantSpecies::model_preset(name).expect("model");
    (s.spacing, s.height, s.density, s.upright) = (spacing, height, density, 1.0);
    s
}

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let mut g = Scene::default();
    g.fractal.transform = Transform { position: v3(0.0, 0.0, 0.3), scale: 0.6, ..Default::default() };
    let mut ground = SceneObject { name: "Ground".into(), shape: Shape::Primitive(Primitive::Plane), transform: Transform { position: v3(0.0, 0.0, -0.4), ..Default::default() }, ..Default::default() };
    ground.material.gradient = vec![rmb_core::scene::ColorStop::new(0.0, [0.35, 0.3, 0.2]), rmb_core::scene::ColorStop::new(1.0, [0.3, 0.27, 0.18])];
    ground.cover.species = vec![model("Grass 1", 0.07, 0.12, 0.9), model("Bush 1", 0.5, 0.35, 0.5), model("Palm straight", 1.4, 1.3, 0.5), model("Rock 2", 0.9, 0.2, 0.4)];
    ground.cover.region = Some([[-4.0, -4.0, -0.1], [4.0, 4.0, 0.1]]);
    g.objects.push(ground);
    g.camera.position = v3(4.2, -4.6, 1.3);
    g.camera.look_at(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&g, &dir.join("garden.rmb")).unwrap();
    g.camera.position = v3(1.6, -2.1, 0.0);
    g.camera.look_at(v3(0.3, -0.6, -0.2), v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&g, &dir.join("garden_close.rmb")).unwrap();
    let mut b = Scene::default();
    let mut fern = PlantSpecies::model_preset("Fern").expect("fern");
    (fern.spacing, fern.height, fern.density, fern.upright) = (0.06, 0.1, 0.9, 0.3);
    b.plant_cover.species = vec![fern];
    b.camera.position = v3(1.9, -2.2, 1.2);
    b.camera.look_at(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0));
    rmb_core::io::save(&b, &dir.join("bulb_ferns.rmb")).unwrap();
}
