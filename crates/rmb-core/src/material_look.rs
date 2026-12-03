//! Material looks: the part of a [`Material`] that makes a surface gold, glass or jade (colors,
//! highlights, reflections, glass, translucency, thin film, emission), apart from how the
//! colors are mapped onto the fractal. Built-in presets, a saved form for the user's library
//! and a small preview scene (a sphere on a checker floor).

use crate::compose::{ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
use crate::scene::{ColorStop, Material, Scene};
use crate::texture::{MaskKind, Target, TextureLayer};
use crate::v3;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Colors of a look: the gradient with its stop settings, the glow bands and texture layers.
pub const COLOR_KEYS: [&str; 3] = ["gradient", "bands", "layers"];

/// Surface settings of a look (the inspector's Surface section).
pub const SURFACE_KEYS: [&str; 20] = [
    "saturation",
    "specular",
    "reflection",
    "reflection_bounces",
    "gloss",
    "transmission",
    "refraction_index",
    "dispersion",
    "absorption",
    "scattering",
    "glass_shadows",
    "translucency",
    "translucency_color",
    "translucency_depth",
    "film",
    "film_thickness",
    "film_variation",
    "film_size",
    "film_ior",
    "film_speed",
];

/// Settings of the emissive colors that belong to a look (pattern positions stay with the
/// scene).
pub const EMISSIVE_KEYS: [&str; 13] = [
    "emission_light",
    "emission_reach",
    "emission_glow",
    "emission_glow_size",
    "emission_rays",
    "steam",
    "steam_size",
    "steam_grain",
    "steam_cover",
    "steam_drift",
    "shimmer",
    "shimmer_size",
    "shimmer_speed",
];

/// Every key of a look.
pub fn look_keys() -> impl Iterator<Item = &'static str> {
    COLOR_KEYS.iter().chain(SURFACE_KEYS.iter()).chain(EMISSIVE_KEYS.iter()).copied()
}

/// A named look: the material's look settings as JSON values (keys of [`look_keys`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialLook {
    pub name: String,
    pub values: Map<String, Value>,
}

impl MaterialLook {
    /// The look of `m`.
    pub fn of(name: &str, m: &Material) -> MaterialLook {
        let all = to_map(m);
        let values = look_keys().filter_map(|k| all.get(k).map(|v| (k.to_string(), v.clone()))).collect();
        MaterialLook { name: name.to_string(), values }
    }

    /// Gives `m` this look: every look setting comes from the look (missing ones from the
    /// defaults); the mapping, color map and pattern positions stay.
    pub fn apply(&self, m: &mut Material) {
        set_keys(m, look_keys(), &self.values);
    }
}

/// Sets the given keys of `m` from `values`, the missing ones to the defaults.
fn set_keys<'a>(m: &mut Material, keys: impl Iterator<Item = &'a str>, values: &Map<String, Value>) {
    let defaults = to_map(&Material::default());
    let mut all = to_map(m);
    for k in keys {
        if let Some(v) = values.get(k).or_else(|| defaults.get(k)) {
            all.insert(k.to_string(), v.clone());
        }
    }
    if let Ok(new) = serde_json::from_value::<Material>(Value::Object(all)) {
        *m = new;
    }
}

/// Resets the given keys of `m` to the defaults.
pub fn reset_keys<'a>(m: &mut Material, keys: impl Iterator<Item = &'a str>) {
    set_keys(m, keys, &Map::new());
}

fn to_map(m: &Material) -> Map<String, Value> {
    match serde_json::to_value(m) {
        Ok(Value::Object(o)) => o,
        _ => Map::new(),
    }
}

/// A color stop from an sRGB color with its highlight color, transparency and emission.
fn stop(pos: f64, srgb: [f32; 3], specular: [f32; 3], transparency: f32, emission: f32) -> ColorStop {
    let lin = |c: [f32; 3]| c.map(|v| crate::gradient::srgb_to_linear((v.clamp(0.0, 1.0) * 255.0).round() as u8));
    ColorStop { pos, color: lin(srgb), specular: lin(specular), transparency, emission }
}

/// Opaque stops with one highlight color.
fn opaque(colors: &[(f64, [f32; 3])], specular: [f32; 3]) -> Vec<ColorStop> {
    colors.iter().map(|(p, c)| stop(*p, *c, specular, 0.0, 0.0)).collect()
}

/// Names of the built-in looks, in menu order.
pub const PRESET_NAMES: [&str; 19] = [
    "Gold",
    "Chrome",
    "Copper",
    "Brushed steel",
    "Obsidian",
    "Jade",
    "Wax",
    "Marble",
    "Clear glass",
    "Diamond",
    "Ruby glass",
    "Soap bubble",
    "Beetle shell",
    "Oil slick",
    "Rust",
    "Hot iron",
    "Rusty iron",
    "Hot forge iron",
    "Tarnished copper",
];

/// A material layer (texture layer with the Material target) under a procedural mask.
fn material_layer(kind: MaskKind, size: f64, level: f64, softness: f64, color: [f32; 3], shine: f64, roughness: f64) -> TextureLayer {
    TextureLayer { target: Target::Material, mask_kind: kind, mask_scale: size, mask_level: level, mask_softness: softness, color, shine, roughness, ..TextureLayer::default() }
}

/// A built-in look by name.
pub fn preset(name: &str) -> Option<MaterialLook> {
    let mut m = Material { gradient: Vec::new(), ..Material::default() };
    let white = [1.0; 3];
    match name {
        "Gold" => {
            let tint = [1.0, 0.82, 0.45];
            m.gradient = opaque(&[(0.0, [0.55, 0.36, 0.1]), (0.5, [0.85, 0.62, 0.24]), (1.0, [0.98, 0.82, 0.45])], tint);
            m.specular = 1.6;
            m.reflection = 0.8;
            m.gloss = 0.12;
        }
        "Chrome" => {
            m.gradient = opaque(&[(0.0, [0.3, 0.31, 0.33]), (1.0, [0.42, 0.43, 0.45])], white);
            m.specular = 2.0;
            m.reflection = 1.0;
            m.reflection_bounces = 3;
        }
        "Copper" => {
            let tint = [1.0, 0.62, 0.45];
            m.gradient = opaque(&[(0.0, [0.45, 0.2, 0.1]), (0.5, [0.72, 0.38, 0.22]), (1.0, [0.9, 0.55, 0.38])], tint);
            m.specular = 1.4;
            m.reflection = 0.7;
            m.gloss = 0.2;
        }
        "Brushed steel" => {
            m.gradient = opaque(&[(0.0, [0.45, 0.46, 0.48]), (1.0, [0.62, 0.63, 0.65])], white);
            m.specular = 1.0;
            m.reflection = 0.6;
            m.gloss = 0.45;
        }
        "Obsidian" => {
            m.gradient = opaque(&[(0.0, [0.02, 0.02, 0.03]), (0.6, [0.05, 0.04, 0.07]), (1.0, [0.09, 0.07, 0.12])], white);
            m.specular = 2.0;
            m.reflection = 0.6;
            m.gloss = 0.03;
        }
        "Jade" => {
            m.gradient = opaque(&[(0.0, [0.12, 0.42, 0.26]), (0.5, [0.3, 0.62, 0.42]), (1.0, [0.55, 0.8, 0.6])], white);
            m.specular = 0.8;
            m.reflection = 0.15;
            m.gloss = 0.1;
            m.translucency = 2.0;
            m.translucency_color = [0.4, 1.0, 0.6];
            m.translucency_depth = 0.3;
        }
        "Wax" => {
            m.gradient = opaque(&[(0.0, [0.9, 0.78, 0.55]), (1.0, [0.98, 0.9, 0.72])], [0.6; 3]);
            m.specular = 0.4;
            m.translucency = 3.0;
            m.translucency_color = [1.0, 0.65, 0.35];
            m.translucency_depth = 0.4;
        }
        "Marble" => {
            m.gradient = opaque(&[(0.0, [0.92, 0.91, 0.88]), (0.42, [0.85, 0.84, 0.82]), (0.48, [0.35, 0.36, 0.4]), (0.53, [0.82, 0.81, 0.79]), (1.0, [0.95, 0.94, 0.92])], white);
            m.specular = 1.0;
            m.reflection = 0.2;
            m.gloss = 0.1;
            m.translucency = 1.0;
            m.translucency_color = [1.0, 0.95, 0.9];
            m.translucency_depth = 0.15;
        }
        "Clear glass" => {
            m.gradient = vec![stop(0.0, [0.92, 0.96, 1.0], white, 0.95, 0.0)];
            m.specular = 1.5;
            m.reflection = 1.0;
            m.reflection_bounces = 6;
            m.transmission = true;
            m.refraction_index = 1.5;
            m.absorption = 0.3;
            m.glass_shadows = true;
        }
        "Diamond" => {
            m.gradient = vec![stop(0.0, [1.0, 1.0, 1.0], white, 1.0, 0.0)];
            m.specular = 2.0;
            m.reflection = 1.0;
            m.reflection_bounces = 8;
            m.transmission = true;
            m.refraction_index = 2.42;
            m.dispersion = 0.044;
            m.absorption = 0.0;
            m.glass_shadows = true;
        }
        "Ruby glass" => {
            m.gradient = vec![stop(0.0, [0.95, 0.25, 0.3], white, 0.93, 0.0)];
            m.specular = 1.5;
            m.reflection = 1.0;
            m.reflection_bounces = 6;
            m.transmission = true;
            m.refraction_index = 1.76;
            m.absorption = 0.8;
            m.glass_shadows = true;
        }
        "Soap bubble" => {
            m.gradient = vec![stop(0.0, [0.92, 0.92, 0.95], white, 0.97, 0.0)];
            m.specular = 1.5;
            m.reflection = 1.0;
            m.reflection_bounces = 4;
            m.transmission = true;
            m.refraction_index = 1.0;
            m.absorption = 0.0;
            m.film = 1.0;
            m.film_thickness = 450.0;
            m.film_variation = 300.0;
            m.film_size = 0.3;
            m.film_ior = 1.33;
        }
        "Beetle shell" => {
            m.gradient = opaque(&[(0.0, [0.03, 0.07, 0.04]), (1.0, [0.06, 0.12, 0.08])], white);
            m.specular = 1.5;
            m.reflection = 0.5;
            m.gloss = 0.1;
            m.film = 1.0;
            m.film_thickness = 550.0;
            m.film_variation = 150.0;
            m.film_size = 0.5;
            m.film_ior = 1.56;
        }
        "Oil slick" => {
            m.gradient = opaque(&[(0.0, [0.02, 0.02, 0.02]), (1.0, [0.05, 0.05, 0.06])], white);
            m.specular = 1.2;
            m.reflection = 0.4;
            m.film = 1.0;
            m.film_thickness = 300.0;
            m.film_variation = 400.0;
            m.film_size = 0.2;
            m.film_ior = 1.47;
        }
        "Rust" => {
            m.gradient = opaque(
                &[(0.0, [0.3, 0.12, 0.05]), (0.25, [0.55, 0.25, 0.08]), (0.45, [0.42, 0.2, 0.1]), (0.6, [0.68, 0.36, 0.12]), (0.8, [0.36, 0.17, 0.08]), (1.0, [0.5, 0.3, 0.18])],
                [0.3; 3],
            );
            m.specular = 0.2;
        }
        "Hot iron" => {
            m.gradient = vec![stop(0.0, [0.12, 0.02, 0.01], [0.3; 3], 0.0, 0.0), stop(0.4, [0.7, 0.08, 0.02], [0.3; 3], 0.0, 1.0), stop(0.75, [1.0, 0.45, 0.05], [0.3; 3], 0.0, 2.5), stop(1.0, [1.0, 0.85, 0.4], [0.3; 3], 0.0, 4.0)];
            m.specular = 0.3;
            m.emission_light = 1.0;
            m.emission_glow = 0.3;
            m.emission_glow_size = 0.01;
            m.shimmer = 0.3;
        }
        "Rusty iron" => {
            // Polished iron with patches of rust and darker rust in the hollows.
            m.gradient = opaque(&[(0.0, [0.22, 0.22, 0.23]), (1.0, [0.38, 0.38, 0.4])], white);
            m.specular = 1.4;
            m.reflection = 0.6;
            m.gloss = 0.12;
            let mut patches = material_layer(MaskKind::Noise, 0.35, 0.45, 0.25, [0.5, 0.2, 0.06], 0.08, 0.9);
            patches.mask_warp = 0.6;
            let hollows = material_layer(MaskKind::Crevices, 0.15, 0.4, 0.4, [0.28, 0.09, 0.03], 0.0, 1.0);
            m.layers = vec![patches, hollows];
        }
        "Hot forge iron" => {
            // Dark scaled iron with glowing veins: two temperatures blend into each other.
            m.gradient = opaque(&[(0.0, [0.07, 0.07, 0.075]), (1.0, [0.16, 0.15, 0.15])], [0.5; 3]);
            m.specular = 0.6;
            m.reflection = 0.2;
            m.gloss = 0.4;
            m.emission_light = 1.0;
            let mut warm = material_layer(MaskKind::Noise, 0.4, 0.5, 0.6, white, 0.2, 0.8);
            warm.mask_warp = 0.8;
            warm.temperature = 1000.0;
            let mut hot = material_layer(MaskKind::Noise, 0.2, 0.2, 0.5, white, 0.2, 0.8);
            hot.mask_warp = 0.5;
            hot.offset = [3.1, 7.4, 1.9];
            hot.temperature = 1400.0;
            m.layers = vec![warm, hot];
        }
        "Tarnished copper" => {
            // Copper with dark tarnish and verdigris in the hollows.
            let tint = [1.0, 0.62, 0.45];
            m.gradient = opaque(&[(0.0, [0.45, 0.2, 0.1]), (0.5, [0.72, 0.38, 0.22]), (1.0, [0.9, 0.55, 0.38])], tint);
            m.specular = 1.4;
            m.reflection = 0.7;
            m.gloss = 0.2;
            let mut tarnish = material_layer(MaskKind::Noise, 0.3, 0.4, 0.4, [0.28, 0.13, 0.07], 0.4, 0.5);
            tarnish.mask_warp = 0.4;
            let verdigris = material_layer(MaskKind::Crevices, 0.2, 0.55, 0.5, [0.27, 0.56, 0.46], 0.05, 0.85);
            m.layers = vec![tarnish, verdigris];
        }
        _ => return None,
    }
    Some(MaterialLook::of(name, &m))
}

/// Size of the preview images (square).
pub const PREVIEW_SIZE: u32 = 256;

/// A scene that shows `m` on a sphere of radius 1 standing on a checker floor, lit from the
/// front and from behind (so translucency shows). The sphere takes the colors from bottom to
/// top; the main fractal is shrunk to a speck under the floor.
pub fn preview_scene(m: &Material) -> Scene {
    let mut scene = Scene { width: PREVIEW_SIZE, height: PREVIEW_SIZE, ..Scene::default() };
    let mut mat = m.clone();
    mat.color_map = Default::default();
    mat.interior.clear();
    scene.material = mat;
    scene.fractal.transform = Transform { position: v3(0.0, 0.0, -50.0), scale: 0.001, ..Transform::default() };
    let sphere = SceneObject {
        name: "Preview".into(),
        shape: Shape::Primitive(Primitive::Sphere { radius: 1.0 }),
        smooth: 0.0,
        material: ObjectMaterial {
            own: true,
            gradient: m.gradient.clone(),
            bands: m.bands.clone(),
            // Once from bottom to top (repeating would wrap the top pole to the first color).
            repeat: false,
            pattern: Pattern::Height,
            pattern_size: 2.0,
            color_scale: 1.0,
            color_offset: 0.5,
            layers: m.layers.clone(),
            ..ObjectMaterial::default()
        },
        ..SceneObject::default()
    };
    // Dull floor stops: no highlights, so it neither shines nor mirrors.
    let dull = [0.03; 3];
    let floor = SceneObject {
        name: "Floor".into(),
        shape: Shape::Primitive(Primitive::Plane),
        transform: Transform { position: v3(0.0, 0.0, -1.0), ..Transform::default() },
        smooth: 0.0,
        material: ObjectMaterial {
            own: true,
            gradient: vec![stop(0.0, [0.55, 0.55, 0.57], dull, 0.0, 0.0), stop(1.0, [0.22, 0.22, 0.24], dull, 0.0, 0.0)],
            repeat: false,
            pattern: Pattern::Checker,
            pattern_size: 0.5,
            color_scale: 1.0,
            ..ObjectMaterial::default()
        },
        ..SceneObject::default()
    };
    scene.objects = vec![sphere, floor];
    scene.camera.position = v3(2.9, -3.6, 1.5);
    scene.camera.fov = 38.0;
    scene.camera.look_at(v3(0.0, 0.0, -0.15), v3(0.0, 0.0, 1.0));
    scene.lighting.ao_mode = crate::scene::AoMode::Fast;
    if let Some(key) = scene.lighting.lights.first().cloned() {
        let mut back = key;
        back.azimuth = 160.0;
        back.elevation = 25.0;
        back.intensity *= 0.7;
        back.shadows = false;
        scene.lighting.lights.push(back);
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_exists_and_differs_from_the_default() {
        let plain = MaterialLook::of("", &Material::default());
        for name in PRESET_NAMES {
            let look = preset(name).unwrap_or_else(|| panic!("missing preset {name}"));
            assert_eq!(look.name, name);
            assert_ne!(look.values, plain.values, "{name} looks like the default");
        }
        assert!(preset("No such look").is_none());
    }

    #[test]
    fn a_look_round_trips_and_keeps_the_mapping() {
        let mut source = Material::default();
        preset("Jade").unwrap().apply(&mut source);
        let look = MaterialLook::of("mine", &source);
        let json = serde_json::to_string(&look).unwrap();
        let back: MaterialLook = serde_json::from_str(&json).unwrap();
        assert_eq!(back, look);

        let mut target = Material { color_scale: 0.7, color_offset: 0.3, film_phase: 2.0, ..Material::default() };
        back.apply(&mut target);
        assert_eq!(target.translucency, source.translucency);
        assert_eq!(target.gradient, source.gradient);
        assert_eq!(target.color_scale, 0.7);
        assert_eq!(target.color_offset, 0.3);
        assert_eq!(target.film_phase, 2.0);
    }

    #[test]
    fn missing_look_values_take_the_defaults() {
        let mut m = Material { reflection: 0.9, film: 1.0, ..Material::default() };
        MaterialLook { name: "empty".into(), values: Map::new() }.apply(&mut m);
        assert_eq!(m.reflection, 0.0);
        assert_eq!(m.film, 0.0);
        reset_keys(&mut m, ["specular"].into_iter());
        assert_eq!(m.specular, Material::default().specular);
    }

    #[test]
    fn the_preview_shows_the_sphere() {
        let mut m = Material::default();
        preset("Gold").unwrap().apply(&mut m);
        let scene = preview_scene(&m);
        let hit = crate::render::cpu::pick_center(&scene).map(|(_, h)| h).expect("the view center hits");
        assert!(hit.length() < 1.2, "the view center is off the sphere: {hit:?}");
    }
}
