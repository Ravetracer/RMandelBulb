//! Plants on the seabed grown by L-systems.
//!
//! A [`PlantSpecies`] holds an L-system (start string, rewriting rules with weights, number of
//! generations) and how a turtle draws its result: `F` draws a branch segment, `f` moves
//! without drawing, `+`/`-` turn left/right, `&`/`^` pitch down/up, `\`/`/` roll, `|` turns
//! around, `[`/`]` start and end a side branch (shorter and thinner by the level factors),
//! `!` thins the branch, `L` adds a leaf. Parametric L-systems give symbols arguments
//! (`F(0.5)`, `+(30)`, `A(l*0.7, w)`): a rule with parameters (`A(l,w)`) and an optional
//! condition (`l > 0.1`) computes its replacement's arguments from them, and an argument
//! replaces the turtle's default (segment length, angle in degrees, radius, leaf length).
//! The drawn plant ([`PlantTemplate`]) is normalized to
//! height 1 and kept with a bounding volume hierarchy over its segments; the seabed places
//! copies of it on a grid (turned, sized and swaying per copy, [`PlantField`]). The GPU mirrors
//! the distance and the placement in march.wgsl (`plant_de`), with the templates in the
//! `vols` buffer.
//!
//! A species can take a model of the built-in library ([`crate::assets`]) instead of the
//! L-system (`PlantSpecies::model`): its triangles become the template's segments
//! ([`PlantTri`]); leaves drawn on transparent cards get a distance that reaches through the
//! cards' empty parts (the texture's alpha distance map), and the surface takes the texture's
//! color ([`MESH_COLOR`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::math::{V3, v3};

/// One rewriting rule: `symbol` becomes `replacement`. Several rules for one symbol are picked
/// at random by their weights (stochastic L-system).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlantRule {
    pub symbol: char,
    pub replacement: String,
    pub weight: f64,
    /// Parametric rules: names of the symbol's arguments ("l, w"; empty: any symbol `symbol`,
    /// its arguments unused) and a condition over them ("l > 0.1"; empty: always).
    pub params: String,
    pub condition: String,
}

impl Default for PlantRule {
    fn default() -> Self {
        PlantRule { symbol: 'F', replacement: "F".into(), weight: 1.0, params: String::new(), condition: String::new() }
    }
}

impl PlantRule {
    /// A classic rule (no parameters, no condition).
    pub fn new(symbol: char, replacement: &str, weight: f64) -> PlantRule {
        PlantRule { symbol, replacement: replacement.into(), weight, ..PlantRule::default() }
    }

    /// The parameter names.
    pub fn param_names(&self) -> Vec<String> {
        self.params.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
    }
}

/// A kind of plant: its L-system, how the turtle draws it, where and how large the seabed
/// grows it, and its colors.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlantSpecies {
    pub name: String,
    pub enabled: bool,
    /// Start string of the L-system.
    pub axiom: String,
    pub rules: Vec<PlantRule>,
    /// Generations of rewriting.
    pub iterations: u32,
    /// Turning angle of `+ - & ^ \ /` (degrees) and its random variation (degrees).
    pub angle: f64,
    pub angle_variation: f64,
    /// Length of side branches relative to their parent branch (per `[`).
    pub length_scale: f64,
    /// Radius of the stem relative to a segment's length.
    pub thickness: f64,
    /// Radius of side branches relative to their parent (per `[` and per `!`).
    pub thinning: f64,
    /// Leaves: length relative to a segment's length, width relative to their length.
    pub leaf_length: f64,
    pub leaf_width: f64,
    /// Bending of every segment toward up (positive, like kelp held up by floats) or down
    /// (negative, drooping).
    pub tropism: f64,
    /// Random variant of the growth (stochastic rules, angle variation).
    pub seed: u32,
    /// Share of the grid cells with a plant (0 = none, 1 = all).
    pub density: f64,
    /// How much the plants cluster in patches (0 = spread evenly, 1 = only in patches).
    pub clumping: f64,
    /// Distance between the plants (local units of the seabed; raised so neighbours fit).
    pub spacing: f64,
    /// Height of the tallest plants (local units) and how much smaller some are (0..1).
    pub height: f64,
    pub size_variation: f64,
    /// Swaying in the current (0 = still, 1 = strongly), timed by the seabed's sway.
    pub sway: f64,
    /// Plants on other surfaces ([`crate::plant_cover`]): direction of growth between the
    /// surface normal (0) and straight up (1, the host's own z axis), and the steepest surface
    /// they grow on (degrees from up; 180 = anywhere).
    pub upright: f64,
    pub max_slope: f64,
    /// On a landscape: the zones of its colors it grows on (bits `1 << landscape::ZONE_*`)
    /// and the heights above the sea level between which it grows (the slope limit is
    /// `max_slope`).
    pub zones: u32,
    pub min_height: f64,
    pub max_height: f64,
    /// Colors of the branches and of the leaves, at the root and at the top.
    pub branch_colors: [[f32; 3]; 2],
    pub leaf_colors: [[f32; 3]; 2],
    /// A model of the built-in library ([`crate::assets`], by name) drawn instead of the
    /// L-system; empty: the L-system.
    pub model: String,
}

/// Default zones of plants on a landscape: grass only.
pub const GRASS_ZONES: u32 = 1 << crate::landscape::ZONE_GRASS;
/// All four zones of a landscape.
pub const ALL_ZONES: u32 = 15;
/// Height limits that do not limit.
pub const NO_HEIGHT_LIMIT: f64 = 1.0e6;

impl Default for PlantSpecies {
    fn default() -> Self {
        PlantSpecies::preset("Kelp").unwrap_or_else(|| PlantSpecies {
            name: "Plant".into(),
            enabled: true,
            axiom: "F".into(),
            rules: Vec::new(),
            iterations: 3,
            angle: 25.0,
            angle_variation: 5.0,
            length_scale: 0.7,
            thickness: 0.06,
            thinning: 0.7,
            leaf_length: 1.0,
            leaf_width: 0.3,
            tropism: 0.0,
            seed: 1,
            density: 0.5,
            clumping: 0.5,
            spacing: 0.5,
            height: 0.5,
            size_variation: 0.4,
            sway: 0.5,
            upright: 0.6,
            max_slope: 180.0,
            zones: GRASS_ZONES,
            min_height: -NO_HEIGHT_LIMIT,
            max_height: NO_HEIGHT_LIMIT,
            branch_colors: [[0.2, 0.25, 0.1], [0.3, 0.4, 0.15]],
            leaf_colors: [[0.2, 0.35, 0.1], [0.45, 0.55, 0.2]],
            model: String::new(),
        })
    }
}

/// The preset plants: name, start string, rules (symbol, replacement, weight), generations,
/// angle, angle variation, length scale, thickness, thinning, leaf length, leaf width,
/// tropism, height, spacing, density, clumping, sway, branch colors, leaf colors.
type PresetRow = (&'static str, &'static str, &'static [(&'static str, &'static str, f64)], u32, [f64; 9], [f64; 5], [[f32; 3]; 4]);

const PRESETS: &[PresetRow] = &[
    (
        "Kelp",
        "FFFA",
        &[("A", "F[&&L]///F[^^L]///A", 0.6), ("A", "F[&&L]//F[&L]//A", 0.4)],
        7,
        [22.0, 8.0, 0.8, 0.03, 0.8, 3.0, 0.22, 0.1, 0.0],
        [0.9, 0.7, 0.45, 0.7, 0.8],
        [[0.25, 0.2, 0.06], [0.4, 0.33, 0.1], [0.3, 0.26, 0.06], [0.6, 0.5, 0.15]],
    ),
    (
        "Sea fan",
        "FA",
        &[("A", "F[+A][-A]", 0.6), ("A", "F[+A]A", 0.2), ("A", "F[-A]A", 0.2)],
        8,
        [22.0, 8.0, 0.88, 0.06, 0.75, 0.0, 0.3, 0.04, 0.0],
        [0.5, 0.9, 0.3, 0.4, 0.15],
        [[0.45, 0.08, 0.12], [0.85, 0.3, 0.35], [0.85, 0.3, 0.35], [0.95, 0.5, 0.5]],
    ),
    (
        "Staghorn coral",
        "[&A]///[&A]///[&A]///[A]",
        &[("A", "F[&+A]F[&-A]A", 0.5), ("A", "F[^/A]FA", 0.3), ("A", "FA", 0.2)],
        5,
        [30.0, 10.0, 0.72, 0.1, 0.85, 0.0, 0.3, 0.1, 0.0],
        [0.35, 0.6, 0.4, 0.6, 0.0],
        [[0.75, 0.62, 0.45], [0.95, 0.85, 0.7], [0.95, 0.85, 0.7], [1.0, 0.95, 0.85]],
    ),
    (
        "Algae tuft",
        "[A]//[A]//[A]//[A]//[A]",
        &[("A", "F&A", 0.5), ("A", "F^A", 0.3), ("A", "FL", 0.2)],
        6,
        [14.0, 10.0, 0.9, 0.035, 0.9, 1.4, 0.35, -0.04, 0.0],
        [0.25, 0.25, 0.5, 0.8, 1.0],
        [[0.12, 0.28, 0.08], [0.3, 0.5, 0.12], [0.2, 0.45, 0.1], [0.5, 0.7, 0.2]],
    ),
    (
        "Fern weed",
        "A",
        &[("A", "F[+L][-L]F[+L][-L]A", 0.7), ("A", "F[+A][-A]", 0.3)],
        5,
        [55.0, 8.0, 0.65, 0.025, 0.7, 1.6, 0.3, 0.05, 0.0],
        [0.3, 0.35, 0.6, 0.6, 0.7],
        [[0.15, 0.2, 0.05], [0.25, 0.35, 0.08], [0.15, 0.32, 0.1], [0.4, 0.55, 0.15]],
    ),
    // Parametric: a stem with alternating side branches (lengths and widths shrink by the
    // arguments); tips shorter than 0.08 turn into leaves.
    (
        "Monopodial tree",
        "A(1, 0.06)",
        &[
            ("A(l, w)", "!(w)F(l)[&(45)B(l*0.6, w*0.707)]/(137.5)A(l*0.9, w*0.707)", 1.0),
            ("B(l, w) : l >= 0.08", "!(w)F(l)[-(45)C(l*0.6, w*0.707)]C(l*0.9, w*0.707)", 1.0),
            ("C(l, w) : l >= 0.08", "!(w)F(l)[+(45)B(l*0.6, w*0.707)]B(l*0.9, w*0.707)", 1.0),
            ("B(l, w) : l < 0.08", "L(0.12)", 1.0),
            ("C(l, w) : l < 0.08", "L(0.12)", 1.0),
        ],
        10,
        [0.0, 4.0, 1.0, 0.06, 1.0, 1.0, 0.45, 0.0, 0.0],
        [0.8, 1.0, 0.4, 0.2, 0.1],
        [[0.3, 0.2, 0.12], [0.42, 0.3, 0.18], [0.15, 0.35, 0.08], [0.35, 0.55, 0.12]],
    ),
    // Parametric: three branches per node; old branches grow longer (F) and thicker (!) every
    // generation.
    (
        "Ternary tree",
        "!(1)F(200)/(45)A",
        &[
            ("A", "!(1.732)F(50)[&(18.95)F(50)AL(35)]/(94.74)[&(18.95)F(50)AL(35)]/(132.63)[&(18.95)F(50)AL(35)]", 1.0),
            ("F(l)", "F(l*1.109)", 1.0),
            ("!(w)", "!(w*1.732)", 1.0),
        ],
        5,
        [0.0, 5.0, 1.0, 0.06, 1.0, 1.0, 0.4, -0.05, 0.0],
        [0.6, 0.8, 0.4, 0.3, 0.15],
        [[0.28, 0.2, 0.13], [0.4, 0.3, 0.2], [0.2, 0.4, 0.1], [0.45, 0.6, 0.15]],
    ),
    // Land plants (parametric). A conifer: a stem adds a whorl of five drooping branches per
    // generation, so the lower branches are older and longer; needles along the branches.
    (
        "Pine",
        "!(0.03)F(0.25)A(1)",
        &[
            ("A(l) : l > 0.2", "!(0.025*l)F(0.12)[&(105)B(0.5*l)]/(72)[&(105)B(0.5*l)]/(72)[&(105)B(0.5*l)]/(72)[&(105)B(0.5*l)]/(72)[&(105)B(0.5*l)]/(41)A(l*0.9)", 1.0),
            ("A(l) : l <= 0.2", "!(0.004)F(0.12)L(0.08)", 1.0),
            ("B(l) : l > 0.06", "!(0.016*l)F(l*0.4)[-(50)L(0.06)][+(50)L(0.06)]B(l*0.75)", 1.0),
            ("B(l) : l <= 0.06", "L(0.06)", 1.0),
        ],
        18,
        [0.0, 6.0, 1.0, 0.03, 1.0, 1.0, 0.15, -0.03, 0.0],
        [0.06, 0.05, 0.7, 0.5, 0.08],
        [[0.25, 0.17, 0.1], [0.35, 0.25, 0.15], [0.07, 0.2, 0.08], [0.12, 0.3, 0.12]],
    ),
    // A trunk that forks into two or three branches (or grows on) per generation into a round
    // crown, leaves in threes at the tips.
    (
        "Broadleaf tree",
        "!(0.06)F(0.6)/(30)A(0.35, 0.045)",
        &[
            ("A(l, w) : l >= 0.05", "!(w)F(l)[&(35)A(l*0.78, w*0.72)]/(137)[&(30)A(l*0.75, w*0.72)]", 0.5),
            ("A(l, w) : l >= 0.05", "!(w)F(l)[&(38)A(l*0.78, w*0.72)]/(120)[&(32)A(l*0.76, w*0.72)]/(120)[&(36)A(l*0.72, w*0.72)]", 0.25),
            ("A(l, w) : l >= 0.05", "!(w)F(l)/(90)A(l*0.85, w*0.8)", 0.25),
            ("A(l, w) : l < 0.05", "[&(30)L(0.09)]/(120)[&(30)L(0.09)]/(120)[&(30)L(0.09)]", 1.0),
        ],
        10,
        [0.0, 12.0, 1.0, 0.06, 1.0, 1.0, 0.55, 0.06, 0.0],
        [0.07, 0.06, 0.6, 0.6, 0.08],
        [[0.3, 0.22, 0.15], [0.4, 0.32, 0.22], [0.12, 0.3, 0.06], [0.3, 0.48, 0.1]],
    ),
    // Five stems from the ground, branching densely, leaves at the tips.
    (
        "Bush",
        "[&(20)A(0.3)]/(72)[&(35)A(0.28)]/(72)[&(25)A(0.32)]/(72)[&(40)A(0.26)]/(72)[&(30)A(0.3)]",
        &[
            ("A(l) : l >= 0.07", "!(l*0.06)F(l)[+(35)A(l*0.72)][-(35)L(0.12)]/(90)A(l*0.8)", 0.6),
            ("A(l) : l >= 0.07", "!(l*0.06)F(l)[&(35)A(l*0.72)]/(137)[^(30)A(l*0.7)]", 0.4),
            ("A(l) : l < 0.07", "L(0.12)[+(40)L(0.1)][-(40)L(0.1)]", 1.0),
        ],
        7,
        [0.0, 10.0, 1.0, 0.03, 1.0, 1.0, 0.5, 0.02, 0.0],
        [0.025, 0.03, 0.5, 0.7, 0.12],
        [[0.25, 0.2, 0.12], [0.3, 0.28, 0.15], [0.1, 0.25, 0.06], [0.22, 0.4, 0.1]],
    ),
    // Thin blades bending outward.
    (
        "Grass tuft",
        "[&(8)B]/(40)[&(22)B]/(60)[&(14)B]/(70)[&(30)B]/(50)[&(18)B]/(80)[&(26)B]/(55)[&(12)B]/(45)[&(34)B]/(60)[&(20)B]",
        &[("B", "!(0.012)F(0.3)&(10)!(0.009)F(0.28)&(14)!(0.006)F(0.24)&(20)!(0.003)F(0.18)", 1.0)],
        1,
        [0.0, 8.0, 1.0, 0.012, 1.0, 1.0, 0.2, 0.0, 0.0],
        [0.012, 0.012, 0.8, 0.6, 0.4],
        [[0.18, 0.32, 0.08], [0.45, 0.55, 0.2], [0.18, 0.32, 0.08], [0.45, 0.55, 0.2]],
    ),
    // Three stems with a cup of five petals each (petal colors from the base to the tip).
    (
        "Flowers",
        "[&(6)S(0.9)]/(120)[&(14)S(0.7)]/(120)[&(10)S(0.8)]",
        &[
            ("S(h)", "!(0.012)F(h*0.4)/(137)F(h*0.35)/(137)F(h*0.25)P", 1.0),
            ("P", "[&(55)L(0.14)]/(72)[&(55)L(0.14)]/(72)[&(55)L(0.14)]/(72)[&(55)L(0.14)]/(72)[&(55)L(0.14)]", 1.0),
        ],
        2,
        [0.0, 8.0, 1.0, 0.012, 1.0, 1.0, 0.45, 0.0, 0.0],
        [0.015, 0.025, 0.5, 0.8, 0.3],
        [[0.15, 0.3, 0.08], [0.25, 0.45, 0.12], [0.95, 0.85, 0.25], [0.95, 0.3, 0.5]],
    ),
];

/// A preset rule from its head ("A", "A(l,w)" or "A(l,w) : condition").
fn preset_rule(head: &str, replacement: &str, weight: f64) -> PlantRule {
    let (sym_params, condition) = head.split_once(':').unwrap_or((head, ""));
    let sym_params = sym_params.trim();
    let symbol = sym_params.chars().next().unwrap_or('A');
    let params = sym_params[symbol.len_utf8()..].trim().trim_start_matches('(').trim_end_matches(')').to_string();
    PlantRule { symbol, replacement: replacement.into(), weight, params, condition: condition.trim().into() }
}

impl PlantSpecies {
    /// Names of the presets.
    pub fn preset_names() -> Vec<&'static str> {
        PRESETS.iter().map(|p| p.0).collect()
    }

    /// Names of the presets meant for land (landscapes list them first).
    pub fn land_preset_names() -> Vec<&'static str> {
        vec!["Pine", "Broadleaf tree", "Bush", "Grass tuft", "Flowers", "Monopodial tree", "Ternary tree"]
    }

    /// A preset plant by name.
    pub fn preset(name: &str) -> Option<PlantSpecies> {
        let (n, axiom, rules, iterations, g, p, c) = PRESETS.iter().find(|p| p.0 == name)?;
        let land = Self::land_preset_names();
        Some(PlantSpecies {
            name: n.to_string(),
            enabled: true,
            axiom: axiom.to_string(),
            rules: rules.iter().map(|(head, r, w)| preset_rule(head, r, *w)).collect(),
            iterations: *iterations,
            angle: g[0],
            angle_variation: g[1],
            length_scale: g[2],
            thickness: g[3],
            thinning: g[4],
            leaf_length: g[5],
            leaf_width: g[6],
            tropism: g[7],
            seed: 1,
            height: p[0],
            spacing: p[1],
            density: p[2],
            clumping: p[3],
            sway: p[4],
            upright: 0.6,
            max_slope: if land.contains(&name) { LAND_SLOPE } else { 180.0 },
            zones: GRASS_ZONES,
            min_height: -NO_HEIGHT_LIMIT,
            max_height: NO_HEIGHT_LIMIT,
            size_variation: 0.4,
            branch_colors: [c[0], c[1]],
            leaf_colors: [c[2], c[3]],
            model: String::new(),
        })
    }

    /// A species drawing the library model `name`: size, spacing and density by its
    /// category (None: no such model).
    pub fn model_preset(name: &str) -> Option<PlantSpecies> {
        use crate::assets::Category;
        let lib = crate::assets::library();
        let e = &lib.entries[lib.find(name)?];
        // Height, spacing, density, clumping, sway, slope limit.
        let (height, spacing, density, clumping, sway, slope) = match e.category {
            Category::Tree => (2.5, 1.6, 0.6, 0.4, 0.15, LAND_SLOPE),
            Category::Grass => (0.12, 0.06, 0.8, 0.5, 0.6, LAND_SLOPE),
            Category::Rock => (0.3, 0.8, 0.3, 0.6, 0.0, 180.0),
            _ => (0.4, 0.35, 0.6, 0.5, 0.35, LAND_SLOPE),
        };
        let mut s = PlantSpecies::preset("Bush").unwrap_or_default();
        s.name = name.to_string();
        s.model = name.to_string();
        s.height = height;
        s.spacing = spacing;
        s.density = density;
        s.clumping = clumping;
        s.sway = sway;
        s.max_slope = slope;
        s.size_variation = 0.35;
        Some(s)
    }

    /// Sets height and spacing in metres for a planet (whose plants' lengths are metres), by
    /// the preset or the model's category.
    pub fn in_metres(mut self) -> PlantSpecies {
        use crate::assets::Category;
        let (height, spacing) = if !self.model.is_empty() {
            let lib = crate::assets::library();
            match lib.find(&self.model).map(|i| lib.entries[i].category) {
                Some(Category::Tree) => (15.0, 9.0),
                Some(Category::Grass) => (0.5, 0.35),
                Some(Category::Rock) => (1.5, 5.0),
                _ => (1.0, 1.0),
            }
        } else {
            match self.name.as_str() {
                "Pine" => (20.0, 8.0),
                "Broadleaf tree" => (18.0, 10.0),
                "Bush" => (2.0, 2.5),
                "Grass tuft" => (0.5, 0.5),
                "Flowers" => (0.5, 0.8),
                "Monopodial tree" => (15.0, 12.0),
                "Ternary tree" => (12.0, 10.0),
                _ => (2.0, 2.0),
            }
        };
        self.height = height;
        self.spacing = spacing;
        self
    }

    /// Names of the library models that can grow as plants (plants, grass, trees, rocks).
    pub fn model_names() -> Vec<&'static str> {
        use crate::assets::Category;
        crate::assets::library().entries.iter().filter(|e| matches!(e.category, Category::Plant | Category::Grass | Category::Tree | Category::Rock)).map(|e| e.name.as_str()).collect()
    }

    /// What is wrong with the start string or the rules (None: they grow), cached by the
    /// growth settings (editors ask every frame).
    pub fn check(&self) -> Option<String> {
        if !self.model.is_empty() {
            return crate::assets::library().find(&self.model).is_none().then(|| format!("No model \"{}\" in the library", self.model));
        }
        static CHECKED: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
        let key = self.growth_key();
        let mut map = CHECKED.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = map.get(&key) {
            return e.clone();
        }
        let e = expand(self).err();
        if map.len() > 64 {
            map.clear();
        }
        map.insert(key, e.clone());
        e
    }

    /// The fields that shape the template (not placement or colors), as a cache key.
    fn growth_key(&self) -> String {
        let rules: Vec<String> = self.rules.iter().map(|r| format!("{}({}):{}>{}:{}", r.symbol, r.params, r.condition, r.replacement, r.weight)).collect();
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.model,
            self.axiom,
            rules.join(";"),
            self.iterations,
            self.angle,
            self.angle_variation,
            self.length_scale,
            self.thickness,
            self.thinning,
            self.leaf_length,
            self.leaf_width,
            self.tropism,
            self.seed
        )
    }
}

/// Longest L-system string expanded (later generations are cut there).
pub const MAX_SYMBOLS: usize = 200_000;
/// Most segments of a plant (the turtle stops there).
pub const MAX_SEGMENTS: usize = 4000;
/// Segments per BVH leaf.
const LEAF_SIZE: usize = 4;
/// Most plant species per seabed (march.wgsl `PLANT_SPECIES`).
pub const MAX_SPECIES: usize = 4;
/// Steepest ground (degrees) of the land presets.
const LAND_SLOPE: f64 = 40.0;

/// Small deterministic random numbers (PCG) for the rules and the angle variation.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let x = (((self.0 >> 18) ^ self.0) >> 27) as u32;
        let rot = (self.0 >> 59) as u32;
        x.rotate_right(rot) as f64 / 4_294_967_296.0
    }
}

/// One symbol of an expanded L-system with its arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub sym: char,
    pub args: Vec<f64>,
}

/// A symbol with argument expressions (start string, rule replacements).
struct ModuleExpr {
    sym: char,
    args: Vec<crate::expr::Expr>,
}

/// Parses symbols with optional arguments: `F(l*0.8)[+(30)A(l, w)]`.
fn parse_modules(s: &str) -> Result<Vec<ModuleExpr>, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c.is_whitespace() {
            continue;
        }
        if c == '(' || c == ')' || c == ',' {
            return Err(format!("unexpected '{c}'"));
        }
        let mut args = Vec::new();
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if j < chars.len() && chars[j] == '(' {
            let mut depth = 0;
            let mut cur = String::new();
            let mut parts = Vec::new();
            let mut k = j;
            loop {
                let Some(&d) = chars.get(k) else { return Err(format!("'{c}(' is not closed")) };
                k += 1;
                match d {
                    '(' => {
                        depth += 1;
                        if depth > 1 {
                            cur.push(d);
                        }
                    }
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        cur.push(d);
                    }
                    ',' if depth == 1 => parts.push(std::mem::take(&mut cur)),
                    _ => cur.push(d),
                }
            }
            if !(parts.is_empty() && cur.trim().is_empty()) {
                parts.push(cur);
            }
            for part in parts {
                args.push(crate::expr::Expr::parse(part.trim()).map_err(|e| format!("{c}({}): {e}", part.trim()))?);
            }
            i = k;
        }
        out.push(ModuleExpr { sym: c, args });
    }
    Ok(out)
}

/// Evaluates the arguments of `m` with `vars`.
fn eval_module(m: &ModuleExpr, vars: &dyn Fn(&str) -> Option<f64>) -> Result<Module, String> {
    let args = m.args.iter().map(|e| e.eval(vars, &|_| None).map_err(|err| format!("{}(…): {err}", m.sym))).collect::<Result<Vec<f64>, String>>()?;
    Ok(Module { sym: m.sym, args })
}

/// The expanded L-system after `species.iterations` generations (at most `MAX_SYMBOLS`
/// symbols), or what is wrong with the start string or a rule.
pub fn expand(species: &PlantSpecies) -> Result<Vec<Module>, String> {
    struct Rule {
        params: Vec<String>,
        condition: Option<crate::expr::Expr>,
        replacement: Vec<ModuleExpr>,
        weight: f64,
    }
    let mut rng = Rng(species.seed as u64 * 0x9e37_79b9 + 17);
    let mut by_symbol: HashMap<char, Vec<Rule>> = HashMap::new();
    for (k, r) in species.rules.iter().enumerate() {
        let name = format!("rule {} ({})", k + 1, r.symbol);
        let condition = if r.condition.trim().is_empty() { None } else { Some(crate::expr::Expr::parse(r.condition.trim()).map_err(|e| format!("{name}, condition: {e}"))?) };
        let replacement = parse_modules(&r.replacement).map_err(|e| format!("{name}: {e}"))?;
        by_symbol.entry(r.symbol).or_default().push(Rule { params: r.param_names(), condition, replacement, weight: r.weight.max(0.0) });
    }
    let mut s: Vec<Module> = parse_modules(&species.axiom).map_err(|e| format!("start: {e}"))?.iter().map(|m| eval_module(m, &|_| None)).collect::<Result<_, _>>().map_err(|e| format!("start: {e}"))?;
    for _ in 0..species.iterations.min(12) {
        let mut out = Vec::with_capacity(s.len() * 2);
        for m in &s {
            let rules = by_symbol.get(&m.sym);
            // The rules that apply: the parameter count fits and the condition holds.
            let mut options: Vec<&Rule> = Vec::new();
            for r in rules.into_iter().flatten() {
                if !r.params.is_empty() && r.params.len() != m.args.len() {
                    continue;
                }
                let vars = |n: &str| r.params.iter().position(|p| p == n).map(|i| m.args[i]);
                if let Some(c) = &r.condition
                    && c.eval(&vars, &|_| None).map_err(|e| format!("rule for {}, condition: {e}", m.sym))? == 0.0
                {
                    continue;
                }
                options.push(r);
            }
            if options.is_empty() {
                out.push(m.clone());
            } else {
                let total: f64 = options.iter().map(|o| o.weight).sum();
                let mut pick = rng.next() * total;
                let mut chosen = options[0];
                for o in &options {
                    if pick < o.weight {
                        chosen = o;
                        break;
                    }
                    pick -= o.weight;
                }
                let vars = |n: &str| chosen.params.iter().position(|p| p == n).map(|i| m.args[i]);
                for r in &chosen.replacement {
                    out.push(eval_module(r, &vars).map_err(|e| format!("rule for {}: {e}", m.sym))?);
                }
            }
            if out.len() > MAX_SYMBOLS {
                break;
            }
        }
        s = out;
        if s.len() > MAX_SYMBOLS {
            s.truncate(MAX_SYMBOLS);
            break;
        }
    }
    Ok(s)
}

/// A drawn piece of a plant: a branch (round cone from `a` with radius `ra` to `b` with
/// `rb`) or a leaf (flat blade from `a` to `b`, widest in the middle with half width `ra`,
/// thickness `rb`, its width along the unit vector `side`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantSeg {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub ra: f32,
    pub rb: f32,
    pub side: [f32; 3],
    pub leaf: bool,
    /// Model plants: a triangle (corners `a`, `b`, `side`; `ra` half its longest edge),
    /// its index in [`PlantTemplate::tris`]; [`NO_TRI`] for branches and leaves.
    pub tri: u32,
}

/// `PlantSeg::tri` of branches and leaves.
pub const NO_TRI: u32 = u32::MAX;
/// `PlantTri::texture` of untextured triangles.
pub const NO_TEXTURE: u32 = u32::MAX;

/// Texture coordinates and look of a model plant's triangle (march.wgsl `plant_tri`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantTri {
    pub uv: [[f32; 2]; 3],
    /// Template units per texture unit at least (1 / the largest stretch of the map from
    /// the triangle's plane to the texture): the texture's alpha distances times this are
    /// template distances. 0: no alpha (opaque).
    pub alpha_scale: f32,
    /// Index into the model's textures, or [`NO_TEXTURE`] (then `code` is the color).
    pub texture: u32,
    pub code: u32,
}

/// Color value of a model plant's surface (`Shader::gradient`, march.wgsl `gradient`):
/// `MESH_COLOR` + its color code ([`mesh_code`]). Above every plant color value; f32 holds
/// the integers exactly.
pub const MESH_COLOR: f64 = 4_000_000.0;
/// Model plants' highlight relative to the material's (march.wgsl `MESH_SHINE`): leaves on
/// flat cards caught bright, plastic-looking highlights.
pub const MESH_SHINE: f64 = 0.2;

/// Color code of sRGB values (0..1): 7 bits per channel, red highest.
pub fn mesh_code(srgb: [f64; 3]) -> u32 {
    let q = |v: f64| (v.clamp(0.0, 1.0) * 127.0).round() as u32;
    (q(srgb[0]) << 14) | (q(srgb[1]) << 7) | q(srgb[2])
}

/// Linear color of a color code ([`mesh_code`]).
pub fn mesh_color(code: u32) -> [f64; 3] {
    [14, 7, 0].map(|s| crate::render::srgb_decode(((code >> s) & 127) as f64 / 127.0))
}

/// Closest point of triangle `a b c` to `p` and its barycentric weights (Ericson, Real-Time
/// Collision Detection 5.1.5; march.wgsl `tri_closest`).
pub fn tri_closest(a: V3, b: V3, c: V3, p: V3) -> (V3, [f64; 3]) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc).max(1e-300);
    let (v, w) = (vb * denom, vc * denom);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// Bounding box node (as `mesh::Node`): a leaf holds `count` segments from `start`, an inner
/// node has `count` 0 and its children at `start` and `start + 1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantNode {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    pub start: u32,
    pub count: u32,
    /// Thickest segment below the node (`seg_size`): level of detail skips thinner nodes.
    pub size: f32,
}

/// A drawn plant, normalized to height 1 with its root at the origin.
#[derive(Clone, Debug, PartialEq)]
pub struct PlantTemplate {
    pub segs: Vec<PlantSeg>,
    pub nodes: Vec<PlantNode>,
    /// Farthest reach from the vertical axis through the root, and the top (≥ 1 by the
    /// radii).
    pub radius: f64,
    pub top: f64,
    /// Farthest reach from the root in any direction (with the radii).
    pub extent: f64,
    /// Largest divisor of the segments' distance bounds (see [`seg_norm`]): box distances
    /// divided by it never exceed a segment's bound, so the search may skip boxes by them.
    pub norm: f64,
    /// The simple form for plants far away (a few pixels tall).
    pub far: FarVolume,
    /// Model plants: their triangles' texture coordinates and looks, and the model (for its
    /// textures).
    pub tris: Vec<PlantTri>,
    pub model: Option<ModelRef>,
}

/// A library model held by a template (equal when it is the same model).
#[derive(Clone, Debug)]
pub struct ModelRef(pub Arc<crate::assets::Asset>);

impl PartialEq for ModelRef {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}

/// Voxels per axis of a far plant's volume (march.wgsl `FAR_N`).
pub const FAR_N: usize = 32;
/// Far plants are seen through: each sample sees one of four nested forms, picked by the
/// sample's random number (march.wgsl `FAR_LEVELS`). Form k is thickened until it covers
/// this share of the full plant's views (so on average the far plant covers about as much
/// as the full one; thin parts below a voxel cannot get thinner).
pub const FAR_LEVELS: [f64; 4] = [1.5, 1.15, 0.85, 0.5];
/// Full and far plants blend between 1 and this many times the far size.
pub const FAR_BLEND: f64 = 1.5;


/// A plant reduced to a coarse volume (the ray-marching kind of a game's impostor): the
/// plant's distance sampled at the voxel centers (`dist`, template units; trilinear between
/// them), thickened by one of the four `radius` values per sample, and the color code (leaf 1
/// + height) per voxel. Voxel centers at `lo + i × cell`; two empty layers around the plant.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FarVolume {
    pub lo: [f64; 3],
    pub cell: [f64; 3],
    pub radius: [f64; 4],
    pub dist: Vec<f32>,
    pub code: Vec<f32>,
}

impl FarVolume {
    fn index(i: usize, j: usize, k: usize) -> usize {
        (k * FAR_N + j) * FAR_N + i
    }

    /// Bakes the volume of the template's segments (`t` without its far volume).
    fn bake(t: &PlantTemplate) -> FarVolume {
        let n = FAR_N;
        if t.segs.is_empty() {
            return FarVolume { cell: [1.0; 3], radius: [0.0; 4], dist: vec![1.0e3; n * n * n], code: vec![0.0; n * n * n], ..FarVolume::default() };
        }
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for g in &t.segs {
            let (gl, gh) = seg_box(g);
            for a in 0..3 {
                lo[a] = lo[a].min(gl[a] as f64);
                hi[a] = hi[a].max(gh[a] as f64);
            }
        }
        // Two empty layers around the plant.
        let inner = (n - 5) as f64;
        let cell: [f64; 3] = std::array::from_fn(|a| ((hi[a] - lo[a]) / inner).max(1e-4));
        let lo: [f64; 3] = std::array::from_fn(|a| lo[a] - 2.0 * cell[a]);
        let small = cell[0].min(cell[1]).min(cell[2]);
        let center = |v: usize| v3(lo[0] + (v % n) as f64 * cell[0], lo[1] + (v / n % n) as f64 * cell[1], lo[2] + (v / (n * n)) as f64 * cell[2]);
        // Exact distances everywhere: a capped value would turn the whole box into surface once
        // the hit threshold (a pixel) exceeds the cap.
        use rayon::prelude::*;
        let samples: Vec<(f32, f32)> = (0..n * n * n)
            .into_par_iter()
            .map(|v| {
                let c = center(v);
                t.distance(c, 1.0e9, 0.0).map_or((0.0, 0.0), |(dd, seg)| {
                    let code = match t.seg_look(seg, c) {
                        (_, Some(m)) => 2.0 + m as f32,
                        (leaf, None) => (if leaf { 1.0 } else { 0.0 }) + (c.z / t.top).clamp(0.0, PLANT_HEIGHT_MAX) as f32,
                    };
                    (dd as f32, code)
                })
            })
            .collect();
        let dist: Vec<f32> = samples.iter().map(|s| s.0).collect();
        let mut code: Vec<f32> = samples.iter().map(|s| s.1).collect();
        // The full plant's views along x, y and z (side and top): share of 2 x 2 rays per
        // voxel column that hit it (sphere tracing through the template).
        let rays: usize = (0..3 * 4 * n * n)
            .into_par_iter()
            .filter(|&r| {
                let (axis, a, b) = (r / (4 * n * n), r / (2 * n) % (2 * n), r % (2 * n));
                let (ua, wa) = [(1, 2), (0, 2), (0, 1)][axis];
                let u = lo[ua] + (a as f64 * 0.5 - 0.25) * cell[ua];
                let w = lo[wa] + (b as f64 * 0.5 - 0.25) * cell[wa];
                let (start, len) = (lo[axis], (n - 1) as f64 * cell[axis]);
                let at = |x: f64| match axis {
                    0 => v3(x, u, w),
                    1 => v3(u, x, w),
                    _ => v3(u, w, x),
                };
                // Steps of at most two voxels: searches with that limit skip most of the tree.
                let reach = 2.0 * small;
                let mut x = start;
                while x < start + len {
                    let d = t.distance(at(x), reach, 0.0).map_or(reach, |h| h.0);
                    if d < 1e-4 {
                        return true;
                    }
                    x += d.max(1e-4);
                }
                false
            })
            .count();
        let full = rays as f64 / (3 * 4 * n * n) as f64;
        // The same views of the form thickened by r (voxels nearer than r).
        let views = |r: f64| -> f64 {
            let mut covered = 0usize;
            for axis in 0..3 {
                for a in 0..n {
                    for b in 0..n {
                        covered += (0..n).any(|c| {
                            let v = match axis {
                                0 => Self::index(c, a, b),
                                1 => Self::index(a, c, b),
                                _ => Self::index(a, b, c),
                            };
                            (dist[v] as f64) < r
                        }) as usize;
                    }
                }
            }
            covered as f64 / (3 * n * n) as f64
        };
        // Per level the thickening whose form covers that share of the full plant's views
        // (bisection; at least a tenth of a voxel, at most two voxels).
        let radius: [f64; 4] = std::array::from_fn(|k| {
            let target = full * FAR_LEVELS[k];
            let (mut a, mut b) = (0.1 * small, 2.0 * small);
            for _ in 0..20 {
                let m = 0.5 * (a + b);
                if views(m) > target { b = m } else { a = m }
            }
            0.5 * (a + b)
        });
        // Far hits land up to a pixel (several voxels) off the form: voxels outside the
        // loosest form take the color of the nearest voxel inside it (a flood fill over the
        // grid from the form outward).
        let mut seen: Vec<bool> = dist.iter().map(|&d| (d as f64) < radius[0]).collect();
        let mut front: Vec<usize> = (0..n * n * n).filter(|&v| seen[v]).collect();
        while !front.is_empty() {
            let mut next = Vec::new();
            for &v in &front {
                let (i, j, k) = (v % n, v / n % n, v / (n * n));
                let mut visit = |w: usize| {
                    if !seen[w] {
                        seen[w] = true;
                        code[w] = code[v];
                        next.push(w);
                    }
                };
                if i > 0 { visit(v - 1) }
                if i + 1 < n { visit(v + 1) }
                if j > 0 { visit(v - n) }
                if j + 1 < n { visit(v + n) }
                if k > 0 { visit(v - n * n) }
                if k + 1 < n { visit(v + n * n) }
            }
            front = next;
        }
        FarVolume { lo, cell, radius, dist, code }
    }

    /// Distance (template units) from `p` to the far form at `level` (march.wgsl
    /// `far_distance`): inside the box the trilinear sampled distance minus the level's
    /// thickening; outside, the distance to the box combined with the one at its nearest point
    /// (the form lies inside the box).
    pub fn distance(&self, p: V3, level: usize) -> f64 {
        let n1 = (FAR_N - 1) as f64;
        let mut out = 0.0;
        let mut f = [0.0; 3];
        for (a, x) in [p.x, p.y, p.z].into_iter().enumerate() {
            let hi = self.lo[a] + n1 * self.cell[a];
            let c = x.clamp(self.lo[a], hi);
            out += (x - c) * (x - c);
            f[a] = (c - self.lo[a]) / self.cell[a];
        }
        let d = self.trilinear(f) - self.radius[level];
        if out > 0.0 { (out + d.max(0.0) * d.max(0.0)).sqrt() } else { d }
    }

    /// Trilinear sampled distance at voxel coordinates `f` (inside the grid).
    fn trilinear(&self, f: [f64; 3]) -> f64 {
        let i: [usize; 3] = std::array::from_fn(|a| (f[a].floor().max(0.0) as usize).min(FAR_N - 2));
        let t: [f64; 3] = std::array::from_fn(|a| (f[a] - i[a] as f64).clamp(0.0, 1.0));
        let v = |di: usize, dj: usize, dk: usize| self.dist[Self::index(i[0] + di, i[1] + dj, i[2] + dk)] as f64;
        let x00 = v(0, 0, 0) + (v(1, 0, 0) - v(0, 0, 0)) * t[0];
        let x10 = v(0, 1, 0) + (v(1, 1, 0) - v(0, 1, 0)) * t[0];
        let x01 = v(0, 0, 1) + (v(1, 0, 1) - v(0, 0, 1)) * t[0];
        let x11 = v(0, 1, 1) + (v(1, 1, 1) - v(0, 1, 1)) * t[0];
        let y0 = x00 + (x10 - x00) * t[1];
        let y1 = x01 + (x11 - x01) * t[1];
        y0 + (y1 - y0) * t[2]
    }

    /// Leaf, height (0..1) and model color code of the voxel nearest to `p` (codes: leaf
    /// (1) + height, or 2 + the model's color code).
    pub fn code(&self, p: V3) -> (bool, f64, Option<u32>) {
        let ix: [usize; 3] = std::array::from_fn(|a| ((([p.x, p.y, p.z][a] - self.lo[a]) / self.cell[a]).round().max(0.0) as usize).min(FAR_N - 1));
        let c = self.code[Self::index(ix[0], ix[1], ix[2])] as f64;
        if c >= 2.0 { (false, 0.0, Some((c - 2.0) as u32)) } else { (c >= 1.0, c.fract(), None) }
    }
}

thread_local!(static SAMPLE_U: std::cell::Cell<f64> = const { std::cell::Cell::new(0.5) });

/// The random number of the current sample that decides how far plants are seen through
/// (CPU renderers set it per sample on their thread; march.wgsl `plant_u`).
pub fn set_sample_u(u: f64) {
    SAMPLE_U.with(|c| c.set(u));
}

fn sample_u() -> f64 {
    SAMPLE_U.with(|c| c.get())
}

/// Draws the expanded string with the turtle (see the module documentation). Heading +z.
pub fn draw(species: &PlantSpecies, s: &[Module]) -> Vec<PlantSeg> {
    #[derive(Clone, Copy)]
    struct Turtle {
        pos: V3,
        h: V3,
        l: V3,
        u: V3,
        len: f64,
        radius: f64,
    }
    let mut rng = Rng(species.seed as u64 * 0x2545_f491 + 3);
    let base = species.angle.to_radians();
    let vary = species.angle_variation.to_radians();
    let mut t = Turtle { pos: V3::ZERO, h: v3(0.0, 0.0, 1.0), l: v3(-1.0, 0.0, 0.0), u: v3(0.0, -1.0, 0.0), len: 1.0, radius: species.thickness.max(0.0) };
    let mut stack: Vec<Turtle> = Vec::new();
    let mut segs = Vec::new();
    let up = v3(0.0, 0.0, 1.0);
    for m in s {
        if segs.len() >= MAX_SEGMENTS {
            break;
        }
        let c = m.sym;
        let arg = m.args.first().copied();
        // An argument replaces the default angle (degrees); the variation applies to both.
        let mut angle = || arg.map_or(base, f64::to_radians) + (rng.next() * 2.0 - 1.0) * vary;
        match c {
            'F' | 'f' => {
                let end = t.pos + t.h * arg.unwrap_or(t.len);
                if c == 'F' {
                    // Slight taper along every branch.
                    let rb = t.radius * 0.96;
                    segs.push(PlantSeg { a: t.pos.to_f32(), b: end.to_f32(), ra: t.radius as f32, rb: rb as f32, side: [0.0; 3], leaf: false, tri: NO_TRI });
                    t.radius = rb;
                }
                t.pos = end;
                // Tropism: the heading bends toward up (or down).
                if species.tropism != 0.0 {
                    let bent = t.h + up * species.tropism;
                    if bent.length() > 1e-9 {
                        let nh = bent.normalize();
                        let axis = t.h.cross(nh);
                        if axis.length() > 1e-12 {
                            let ang = t.h.dot(nh).clamp(-1.0, 1.0).acos();
                            let k = axis.normalize();
                            t.l = t.l.rotate(k, ang);
                            t.u = t.u.rotate(k, ang);
                        }
                        t.h = nh;
                    }
                }
            }
            '+' | '-' => {
                let a = if c == '+' { angle() } else { -angle() };
                t.h = t.h.rotate(t.u, a);
                t.l = t.l.rotate(t.u, a);
            }
            '&' | '^' => {
                let a = if c == '&' { angle() } else { -angle() };
                t.h = t.h.rotate(t.l, a);
                t.u = t.u.rotate(t.l, a);
            }
            '\\' | '/' => {
                let a = if c == '\\' { angle() } else { -angle() };
                t.l = t.l.rotate(t.h, a);
                t.u = t.u.rotate(t.h, a);
            }
            '|' => {
                t.h = t.h * -1.0;
                t.l = t.l * -1.0;
            }
            '[' => {
                stack.push(t);
                t.len *= species.length_scale.max(0.0);
                t.radius *= species.thinning.max(0.0);
            }
            ']' => {
                if let Some(o) = stack.pop() {
                    t = o;
                }
            }
            '!' => t.radius = arg.map_or(t.radius * species.thinning.max(0.0), |w| w.max(0.0)),
            'L' => {
                let len = arg.unwrap_or(t.len * species.leaf_length.max(0.0)).max(0.0);
                if len > 0.0 {
                    let end = t.pos + t.h * len;
                    let half = len * species.leaf_width.max(0.0) * 0.5;
                    segs.push(PlantSeg { a: t.pos.to_f32(), b: end.to_f32(), ra: half as f32, rb: (len * 0.01).max(t.radius * 0.2) as f32, side: t.l.normalize().to_f32(), leaf: true, tri: NO_TRI });
                }
            }
            _ => {}
        }
    }
    segs
}

impl PlantTemplate {
    /// Grows, draws and normalizes `species` (see [`template`] for the cached version).
    pub fn grow(species: &PlantSpecies) -> PlantTemplate {
        if !species.model.is_empty()
            && let Some(t) = Self::from_model(&species.model)
        {
            return t;
        }
        let mut segs = draw(species, &expand(species).unwrap_or_default());
        // Height 1 from the root at the origin (or the largest extent for plants that hang).
        let (mut top, mut ext) = (0.0f64, 0.0f64);
        for s in &segs {
            for p in [s.a, s.b] {
                top = top.max(p[2] as f64);
                ext = ext.max((p[0] as f64).abs()).max((p[1] as f64).abs()).max((p[2] as f64).abs());
            }
        }
        let scale = if top > ext * 0.05 { 1.0 / top } else if ext > 0.0 { 1.0 / ext } else { 1.0 };
        for s in &mut segs {
            s.a = s.a.map(|v| v * scale as f32);
            s.b = s.b.map(|v| v * scale as f32);
            s.ra *= scale as f32;
            s.rb *= scale as f32;
        }
        let (mut radius, mut top, mut extent) = (0.0f64, 0.0f64, 0.0f64);
        for s in &segs {
            let r = s.ra.max(s.rb) as f64;
            for p in [s.a, s.b] {
                radius = radius.max(((p[0] * p[0] + p[1] * p[1]) as f64).sqrt() + r);
                top = top.max(p[2] as f64 + r);
                extent = extent.max(f3(p).length() + r);
            }
        }
        let nodes = build_bvh(&mut segs);
        let norm = segs.iter().map(seg_norm).fold(1.0, f64::max);
        let mut t = PlantTemplate { segs, nodes, radius, top: top.max(1e-3), extent: extent.max(1e-3), norm, far: FarVolume::default(), tris: Vec::new(), model: None };
        t.far = FarVolume::bake(&t);
        t
    }

    /// The template of library model `name` (pose 0): its root (the model's origin when it
    /// lies within the footprint, else the footprint's middle) at the origin, its lowest
    /// point at height 0, height 1.
    pub fn from_model(name: &str) -> Option<PlantTemplate> {
        let model = crate::assets::asset(name)?;
        let [lo, hi] = model.bounds();
        let inside = |k: usize| lo[k] <= 0.0 && hi[k] >= 0.0;
        let root = [if inside(0) { 0.0 } else { (lo[0] + hi[0]) * 0.5 }, if inside(1) { 0.0 } else { (lo[1] + hi[1]) * 0.5 }, lo[2]];
        let tall = hi[2] - lo[2];
        let wide = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        let scale = if tall > wide * 0.05 { 1.0 / tall } else { 1.0 / wide.max(1e-6) };
        Self::from_mesh(model, 0, &|v: [f32; 3]| std::array::from_fn(|k| (v[k] - root[k]) * scale), true)
    }

    /// The template of pose `pose` of `model`, its vertices moved by `map`; with the far volume
    /// when `far` (flocks have none).
    pub fn from_mesh(model: Arc<crate::assets::Asset>, pose: usize, map: &dyn Fn([f32; 3]) -> [f32; 3], far: bool) -> Option<PlantTemplate> {
        let pose = model.poses.get(pose)?;
        let at = |i: u32| -> [f32; 3] { map(pose[i as usize]) };
        let mut segs = Vec::new();
        let mut tris = Vec::new();
        for (ti, t) in model.triangles.iter().enumerate() {
            let [a, b, c] = t.map(at);
            let (va, vb, vc) = (f3(a), f3(b), f3(c));
            let n = (vb - va).cross(vc - va);
            if n.length() < 1e-12 {
                continue;
            }
            let mat = &model.materials[(model.material[ti] as usize).min(model.materials.len() - 1)];
            let uv = t.map(|i| model.uv[i as usize]);
            let texture = mat.texture.filter(|&x| (x as usize) < model.textures.len());
            let alpha_scale = match texture.map(|x| &model.textures[x as usize]) {
                Some(tx) if tx.alpha.is_some() => tri_alpha_scale([va, vb, vc], uv) as f32,
                _ => 0.0,
            };
            let code = mesh_code(mat.color.map(|c| crate::render::srgb_encode(c as f64)));
            let half = (vb - va).length().max((vc - vb).length()).max((va - vc).length()) * 0.5;
            segs.push(PlantSeg { a, b, ra: half as f32, rb: 0.0, side: c, leaf: false, tri: tris.len() as u32 });
            tris.push(PlantTri { uv, alpha_scale, texture: texture.unwrap_or(NO_TEXTURE), code });
        }
        if segs.is_empty() {
            return None;
        }
        let (mut radius, mut top, mut extent) = (0.0f64, 0.0f64, 0.0f64);
        for s in &segs {
            for p in [s.a, s.b, s.side] {
                radius = radius.max(((p[0] * p[0] + p[1] * p[1]) as f64).sqrt());
                top = top.max(p[2] as f64);
                extent = extent.max(f3(p).length());
            }
        }
        let nodes = build_bvh(&mut segs);
        let mut t = PlantTemplate { segs, nodes, radius, top: top.max(1e-3), extent: extent.max(1e-3), norm: 1.0, far: FarVolume::default(), tris, model: Some(ModelRef(model)) };
        if far {
            t.far = FarVolume::bake(&t);
        }
        Some(t)
    }

    /// Distance bound from `p` to segment `i` (a branch, a leaf or a model's triangle).
    pub fn seg_distance(&self, i: usize, p: V3) -> f64 {
        let s = &self.segs[i];
        if s.tri == NO_TRI {
            return seg_distance(s, p);
        }
        let t = &self.tris[s.tri as usize];
        let (c, w) = tri_closest(f3(s.a), f3(s.b), f3(s.side), p);
        let d2 = (p - c).dot(p - c);
        if t.alpha_scale > 0.0
            && let Some(am) = self.model.as_ref().and_then(|m| m.0.textures.get(t.texture as usize)).and_then(|x| x.alpha.as_ref())
        {
            // Every opaque point x of the triangle: |p - x|² ≥ |p - c|² + |c - x|² (c is the
            // nearest point of the convex triangle), and |c - x| is at least the alpha
            // distance at c in template units.
            let (u, v) = tri_uv(t, w);
            let a = am.distance(u, v).max(0.0) * t.alpha_scale as f64;
            return (d2 + a * a).sqrt();
        }
        d2.sqrt()
    }

    /// Leaf, and the model color code at `p` for a model's triangle.
    pub fn seg_look(&self, i: usize, p: V3) -> (bool, Option<u32>) {
        let s = &self.segs[i];
        if s.tri == NO_TRI {
            return (s.leaf, None);
        }
        let t = &self.tris[s.tri as usize];
        let Some(tx) = self.model.as_ref().and_then(|m| m.0.textures.get(t.texture as usize)) else { return (false, Some(t.code)) };
        let (_, w) = tri_closest(f3(s.a), f3(s.b), f3(s.side), p);
        let (u, v) = tri_uv(t, w);
        (false, Some(mesh_code(texture_srgb(tx, u, v))))
    }
}

/// Texture coordinates at barycentric weights `w`.
fn tri_uv(t: &PlantTri, w: [f64; 3]) -> (f64, f64) {
    let at = |k: usize| t.uv[0][k] as f64 * w[0] + t.uv[1][k] as f64 * w[1] + t.uv[2][k] as f64 * w[2];
    (at(0), at(1))
}

/// sRGB color (0..1) of a texture at (u, v): bilinear between the texels, repeating
/// (march.wgsl `plant_texture`).
fn texture_srgb(tx: &crate::assets::AssetTexture, u: f64, v: f64) -> [f64; 3] {
    let (w, h) = (tx.width as f64, tx.height as f64);
    let x = (u - u.floor()) * w - 0.5;
    let y = (1.0 - (v - v.floor())) * h - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |i: f64, j: f64| {
        let i = (i as i64).rem_euclid(tx.width as i64) as usize;
        let j = (j as i64).rem_euclid(tx.height as i64) as usize;
        tx.texels[j * tx.width as usize + i].map(|c| c as f64 / 255.0)
    };
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bottom = c[k] + (d[k] - c[k]) * fx;
        top + (bottom - top) * fy
    })
}

/// Template units per texture unit at least for a triangle (`PlantTri::alpha_scale`): 1 /
/// the largest singular value of the map from the triangle's plane to its texture
/// coordinates. 0 when the map is degenerate or the coordinates cross a texture edge (the
/// alpha map does not wrap).
fn tri_alpha_scale(p: [V3; 3], uv: [[f32; 2]; 3]) -> f64 {
    for k in 0..2 {
        let lo = uv.iter().map(|t| t[k] as f64).fold(f64::MAX, f64::min);
        let hi = uv.iter().map(|t| t[k] as f64).fold(f64::MIN, f64::max);
        if lo.floor() != (hi - 1e-6).floor() {
            return 0.0;
        }
    }
    let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
    let x = e1.normalize();
    let y = e1.cross(e2).cross(e1).normalize();
    // Plane coordinates of the edges, and the texture deltas.
    let (a, b, c, d) = (e1.dot(x), e2.dot(x), e1.dot(y), e2.dot(y));
    let det = a * d - b * c;
    if det.abs() < 1e-14 {
        return 0.0;
    }
    let t = |i: usize, k: usize| (uv[i][k] - uv[0][k]) as f64;
    // J = T E⁻¹ with E = [[a, b], [c, d]], T = [[t1u, t2u], [t1v, t2v]].
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    let j = [[t(1, 0) * ia + t(2, 0) * ic, t(1, 0) * ib + t(2, 0) * id], [t(1, 1) * ia + t(2, 1) * ic, t(1, 1) * ib + t(2, 1) * id]];
    // Largest singular value: square root of the largest eigenvalue of JᵀJ.
    let (m00, m01, m11) = (j[0][0] * j[0][0] + j[1][0] * j[1][0], j[0][0] * j[0][1] + j[1][0] * j[1][1], j[0][1] * j[0][1] + j[1][1] * j[1][1]);
    let tr = 0.5 * (m00 + m11);
    let s = (tr + ((0.5 * (m00 - m11)).powi(2) + m01 * m01).sqrt()).sqrt();
    if s > 1e-12 { 1.0 / s } else { 0.0 }
}

impl PlantTemplate {

    /// Distance from `p` (template units) to the plant, if below `limit`: distance and the
    /// segment. Level of detail: nodes and segments thinner than `min_size` are left out.
    pub fn distance(&self, p: V3, limit: f64, min_size: f64) -> Option<(f64, usize)> {
        let root = self.nodes.first()?;
        let min_size = min_size as f32;
        if root.size < min_size {
            return None;
        }
        let mut best = (limit, usize::MAX);
        let box_d = |n: &PlantNode| box_distance(p, n) / self.norm;
        let mut stack: Vec<(u32, f64)> = vec![(0, box_d(root))];
        while let Some((ni, nd)) = stack.pop() {
            if nd >= best.0 {
                continue;
            }
            let n = &self.nodes[ni as usize];
            if n.count > 0 {
                for i in n.start..n.start + n.count {
                    if seg_size(&self.segs[i as usize]) < min_size {
                        continue;
                    }
                    let d = self.seg_distance(i as usize, p);
                    if d < best.0 {
                        best = (d, i as usize);
                    }
                }
                continue;
            }
            let (l, r) = (n.start, n.start + 1);
            let (nl, nr) = (&self.nodes[l as usize], &self.nodes[r as usize]);
            // Thinner than the level of detail: as far as can be (never taken).
            let (dl, dr) = (if nl.size < min_size { f64::MAX } else { box_d(nl) }, if nr.size < min_size { f64::MAX } else { box_d(nr) });
            let (near, far) = if dl <= dr { ((l, dl), (r, dr)) } else { ((r, dr), (l, dl)) };
            if far.1 < best.0 {
                stack.push(far);
            }
            if near.1 < best.0 {
                stack.push(near);
            }
        }
        (best.1 != usize::MAX).then_some(best)
    }
}

fn f3(a: [f32; 3]) -> V3 {
    v3(a[0] as f64, a[1] as f64, a[2] as f64)
}

/// Distance from `p` to the box of node `n` (0 inside).
fn box_distance(p: V3, n: &PlantNode) -> f64 {
    let d = |k: usize, v: f64| (n.lo[k] as f64 - v).max(v - n.hi[k] as f64).max(0.0);
    let (x, y, z) = (d(0, p.x), d(1, p.y), d(2, p.z));
    (x * x + y * y + z * z).sqrt()
}

/// Divisor of a segment's distance bound: the rate of its radius (branches) or width (leaves)
/// change along it.
fn seg_norm(s: &PlantSeg) -> f64 {
    if s.tri != NO_TRI {
        return 1.0;
    }
    let len = (f3(s.b) - f3(s.a)).length().max(1e-10);
    let k = if s.leaf { 4.0 * s.ra as f64 / len } else { (s.ra as f64 - s.rb as f64) / len };
    (1.0 + k * k).sqrt()
}

/// Distance bound of one segment (mirrors march.wgsl `plant_seg`): branches as round cones
/// (divided by the rate of their radius change), leaves as flat blades widest in the middle
/// (divided by the rate of their width change).
pub fn seg_distance(s: &PlantSeg, p: V3) -> f64 {
    let (a, b) = (f3(s.a), f3(s.b));
    let ba = b - a;
    let pa = p - a;
    let len2 = ba.dot(ba).max(1e-20);
    let len = len2.sqrt();
    if !s.leaf {
        let h = (pa.dot(ba) / len2).clamp(0.0, 1.0);
        let r = s.ra as f64 + (s.rb as f64 - s.ra as f64) * h;
        let k = (s.ra as f64 - s.rb as f64) / len;
        return ((pa - ba * h).length() - r) / (1.0 + k * k).sqrt();
    }
    let u = ba * (1.0 / len);
    let side = f3(s.side);
    let n = u.cross(side);
    let along = pa.dot(u);
    let t = (along / len).clamp(0.0, 1.0);
    let w = s.ra as f64 * 4.0 * t * (1.0 - t);
    let out = along - along.clamp(0.0, len);
    let wide = (pa.dot(side).abs() - w).max(0.0);
    let nrm = pa.dot(n);
    let k = 4.0 * s.ra as f64 / len;
    ((out * out + wide * wide + nrm * nrm).sqrt() - s.rb as f64) / (1.0 + k * k).sqrt()
}

/// Thickness of a segment for the level of detail: a branch's larger radius, a leaf's half
/// width (march.wgsl `plant_tpl`).
pub fn seg_size(s: &PlantSeg) -> f32 {
    if s.leaf { s.ra } else { s.ra.max(s.rb) }
}

/// Bounding box of a segment (with its radius or half width).
fn seg_box(s: &PlantSeg) -> ([f32; 3], [f32; 3]) {
    if s.tri != NO_TRI {
        return (std::array::from_fn(|k| s.a[k].min(s.b[k]).min(s.side[k])), std::array::from_fn(|k| s.a[k].max(s.b[k]).max(s.side[k])));
    }
    let r = s.ra.max(s.rb);
    (std::array::from_fn(|k| s.a[k].min(s.b[k]) - r), std::array::from_fn(|k| s.a[k].max(s.b[k]) + r))
}

/// Builds the BVH (median split along the longest centroid axis) and puts `segs` in leaf
/// order.
fn build_bvh(segs: &mut [PlantSeg]) -> Vec<PlantNode> {
    let mut nodes = Vec::new();
    if segs.is_empty() {
        return nodes;
    }
    let centroid = |s: &PlantSeg| -> [f32; 3] { if s.tri != NO_TRI { std::array::from_fn(|k| (s.a[k] + s.b[k] + s.side[k]) / 3.0) } else { std::array::from_fn(|k| (s.a[k] + s.b[k]) * 0.5) } };
    nodes.push(PlantNode { lo: [0.0; 3], hi: [0.0; 3], start: 0, count: 0, size: 0.0 });
    let mut stack = vec![(0usize, 0usize, segs.len())];
    while let Some((ni, s, e)) = stack.pop() {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let (mut clo, mut chi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        nodes[ni].size = segs[s..e].iter().map(seg_size).fold(0.0, f32::max);
        for sg in &segs[s..e] {
            let (a, b) = seg_box(sg);
            let c = centroid(sg);
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(b[k]);
                clo[k] = clo[k].min(c[k]);
                chi[k] = chi[k].max(c[k]);
            }
        }
        nodes[ni].lo = lo;
        nodes[ni].hi = hi;
        let ext = [0, 1, 2].map(|k| chi[k] - clo[k]);
        let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] { 0 } else if ext[1] >= ext[2] { 1 } else { 2 };
        if e - s <= LEAF_SIZE || ext[axis] <= 0.0 {
            nodes[ni].start = s as u32;
            nodes[ni].count = (e - s) as u32;
            continue;
        }
        let mid = (s + e) / 2;
        segs[s..e].select_nth_unstable_by(mid - s, |a, b| centroid(a)[axis].total_cmp(&centroid(b)[axis]));
        let l = nodes.len();
        nodes.push(nodes[ni]);
        nodes.push(nodes[ni]);
        nodes[ni].start = l as u32;
        nodes[ni].count = 0;
        stack.push((l, s, mid));
        stack.push((l + 1, mid, e));
    }
    nodes
}

/// The template of `species`, grown once per growth setting (cached for the process; the
/// placement and colors do not change it).
pub fn template(species: &PlantSpecies) -> Arc<PlantTemplate> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<PlantTemplate>>>> = OnceLock::new();
    let key = species.growth_key();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(t) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return t.clone();
    }
    let t = Arc::new(PlantTemplate::grow(species));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.len() > 64 {
        c.clear();
    }
    c.insert(key, t.clone());
    t
}

/// The 5 × 5 cells around a point, nearest first (march.wgsl `CELL_ORDER`).
pub const CELL_ORDER: [(i32, i32); 25] = [
    (0, 0),
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (-2, 0),
    (2, 0),
    (0, -2),
    (0, 2),
    (-2, -1),
    (2, -1),
    (-2, 1),
    (2, 1),
    (-1, -2),
    (1, -2),
    (-1, 2),
    (1, 2),
    (-2, -2),
    (2, -2),
    (-2, 2),
    (2, 2),
];

/// Swaying sideways offset per unit of plant height at most, per unit of sway (march.wgsl
/// `PLANT_SWAY`).
pub const PLANT_SWAY: f64 = 0.15;

/// One species placed on a seabed (march.wgsl: a species block in `vols`).
#[derive(Clone, Debug)]
pub struct PlacedSpecies {
    pub template: Arc<PlantTemplate>,
    /// Grid cell (raised so a plant never reaches beyond the neighbouring cells).
    pub cell: f64,
    pub share: f64,
    pub clumping: f64,
    pub height: f64,
    pub variation: f64,
    pub sway: f64,
    pub salt: i32,
    /// Landscapes only: zone bits, height range above the sea, steepest slope (height per
    /// distance).
    pub zones: u32,
    pub min_height: f64,
    pub max_height: f64,
    pub max_slope: f64,
    pub branch_colors: [[f32; 3]; 2],
    pub leaf_colors: [[f32; 3]; 2],
}

impl PlacedSpecies {
    pub fn new(s: &PlantSpecies, index: usize) -> PlacedSpecies {
        Self::scaled(s, index, 1.0)
    }

    /// The species with its lengths (height, spacing, height range) given in units of `unit`
    /// local units (planets: metres).
    pub fn scaled(s: &PlantSpecies, index: usize, unit: f64) -> PlacedSpecies {
        let template = template(s);
        let height = s.height.abs() * unit;
        let sway = s.sway.clamp(0.0, 1.0);
        let reach = height * (template.radius + PLANT_SWAY * sway * template.top * template.top);
        PlacedSpecies {
            cell: (s.spacing.abs() * unit).max(reach / 0.45).max(1e-4 * unit),
            share: s.density.clamp(0.0, 1.0),
            clumping: s.clumping.clamp(0.0, 1.0),
            height,
            variation: s.size_variation.clamp(0.0, 0.95),
            sway,
            salt: 200 + index as i32,
            zones: s.zones,
            min_height: s.min_height * unit,
            max_height: s.max_height * unit,
            max_slope: if s.max_slope >= 89.0 { 1.0e9 } else { s.max_slope.max(0.0).to_radians().tan() },
            branch_colors: s.branch_colors,
            leaf_colors: s.leaf_colors,
            template,
        }
    }
}

/// On land: the ground under the root at (`rx`, `ry`) if the species grows there (within its
/// height range, on its zones, not too steep), else None (march.wgsl `plant_de`).
fn land_root(s: &PlacedSpecies, a: &[f64; 16], rx: f64, ry: f64, zone_size: f64) -> Option<f64> {
    let gz = crate::landscape::landscape_height(a, rx, ry);
    if gz - a[7] < s.min_height || gz - a[7] > s.max_height {
        return None;
    }
    // All zones and any slope: no need to look.
    if s.zones & ALL_ZONES != ALL_ZONES || s.max_slope < 1.0e8 {
        let (zone, _, slope) = crate::landscape::landscape_zone(a, v3(rx, ry, gz), gz, zone_size);
        if s.zones & (1 << zone) == 0 || slope > s.max_slope {
            return None;
        }
    }
    Some(gz)
}

/// Cells per axis of a root cache (march.wgsl reads `n` from the data).
pub const ROOT_CACHE_CELLS: usize = 640;
/// Cache value of a cell without a plant.
pub const NO_ROOT: f32 = -3.0e38;
const NO_ROOT_BELOW: f64 = -1.0e38;

/// The roots of one species on a landscape near the camera, baked once (`RootCache::bake`):
/// per cell from (`i0`, `j0`) the ground height under its root, or `NO_ROOT` where the
/// species does not grow (cells failing the share are never read).
#[derive(Clone, Debug, PartialEq)]
pub struct RootCache {
    pub i0: i32,
    pub j0: i32,
    pub n: usize,
    pub gz: Vec<f32>,
    /// Planets: the cube face of the cells and the height the values are relative to (the
    /// ground under a root is `base + gz`); 0 on landscapes.
    pub face: u32,
    pub base: f64,
}

impl RootCache {
    fn at(&self, i: i32, j: i32) -> Option<f32> {
        let (x, y) = (i.wrapping_sub(self.i0), j.wrapping_sub(self.j0));
        (x >= 0 && y >= 0 && (x as usize) < self.n && (y as usize) < self.n).then(|| self.gz[y as usize * self.n + x as usize])
    }

    /// Bakes the cells from (`i0`, `j0`) of species `s` on the landscape `a`.
    fn bake(s: &PlacedSpecies, a: &[f64; 16], zone_size: f64, i0: i32, j0: i32, n: usize) -> RootCache {
        use rayon::prelude::*;
        let c = s.cell;
        let gz: Vec<f32> = (0..n * n)
            .into_par_iter()
            .map(|v| {
                let (i, j) = (i0 + (v % n) as i32, j0 + (v / n) as i32);
                let h = |m: i32| crate::render::hash3(i.wrapping_add(m.wrapping_mul(613)), j, s.salt) as f64;
                if h(0) >= s.share {
                    return NO_ROOT;
                }
                let (rx, ry) = ((i as f64 + 0.25 + 0.5 * h(2)) * c, (j as f64 + 0.25 + 0.5 * h(3)) * c);
                land_root(s, a, rx, ry, zone_size).map_or(NO_ROOT, |g| g as f32)
            })
            .collect();
        RootCache { i0, j0, n, gz, face: 0, base: 0.0 }
    }
}

pub mod planet;

/// Background bakes of root caches (key: landscape, species placement, cells); changes of
/// `root_generation` make renderers build their program again.
mod root_bakes {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) static GENERATION: AtomicU64 = AtomicU64::new(0);

    pub(super) enum Entry {
        Ready(Arc<RootCache>),
        Baking,
    }

    pub(super) struct Bakes {
        pub map: Mutex<HashMap<u64, (u64, Entry)>>,
        pub done: std::sync::Condvar,
        pub clock: AtomicU64,
    }

    pub(super) fn bakes() -> &'static Bakes {
        static B: OnceLock<Bakes> = OnceLock::new();
        B.get_or_init(|| Bakes { map: Mutex::new(HashMap::new()), done: std::sync::Condvar::new(), clock: AtomicU64::new(0) })
    }

    /// Caches kept (several species and camera positions).
    const KEEP: usize = 16;

    /// The cache for `key`, or None while it bakes (starting the bake on a thread).
    pub(super) fn request(key: u64, bake: impl FnOnce() -> RootCache + Send + 'static) -> Option<Arc<RootCache>> {
        let b = bakes();
        let mut map = b.map.lock().unwrap_or_else(|e| e.into_inner());
        let now = b.clock.fetch_add(1, Ordering::Relaxed);
        if let Some((t, e)) = map.get_mut(&key) {
            *t = now;
            return match e {
                Entry::Ready(r) => Some(r.clone()),
                Entry::Baking => None,
            };
        }
        while map.len() >= KEEP {
            let Some(old) = map.iter().filter(|(_, (_, e))| matches!(e, Entry::Ready(_))).min_by_key(|(_, (t, _))| *t).map(|(k, _)| *k) else { break };
            map.remove(&old);
        }
        map.insert(key, (now, Entry::Baking));
        drop(map);
        let spawned = std::thread::Builder::new().name("rmb-root-cache".into()).spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(bake)).ok();
            let b = bakes();
            let mut map = b.map.lock().unwrap_or_else(|e| e.into_inner());
            match r {
                Some(r) => {
                    let t = b.clock.fetch_add(1, Ordering::Relaxed);
                    map.insert(key, (t, Entry::Ready(Arc::new(r))));
                }
                None => {
                    map.remove(&key);
                }
            }
            drop(map);
            GENERATION.fetch_add(1, Ordering::Relaxed);
            b.done.notify_all();
        });
        if spawned.is_err() {
            bakes().map.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        }
        None
    }

    /// Waits until no cache is baking.
    pub(super) fn wait() {
        let b = bakes();
        let mut map = b.map.lock().unwrap_or_else(|e| e.into_inner());
        while map.values().any(|(_, e)| matches!(e, Entry::Baking)) {
            map = b.done.wait(map).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Changes whenever a root cache finishes baking.
pub fn root_generation() -> u64 {
    root_bakes::GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Waits for the root caches being baked (renders without a window call it after building
/// their program once, then build it again).
pub fn wait_root_caches() {
    root_bakes::wait();
}

/// Lower bound of the distance to the plants outside the searched cells from the height `gap`
/// of the point over the tallest plant standing on the ground below it, with the ground's
/// steepest slope `steep` and the plants' sideways reach `reach` (march.wgsl `local_gap`). A
/// plant `s` away sideways stands on ground at most `steep × (s + reach)` higher, so the way
/// to it is at least max(s, gap − steep × (s + reach)), whose smallest value is this. The
/// cell bound alone (about two cells) falls below a pixel far away, and the march then took
/// the whole layer up to the highest peak for plants (a wall at the horizon).
pub fn local_gap(gap: f64, steep: f64, reach: f64) -> f64 {
    (gap - steep * reach) / (1.0 + steep)
}

/// The plants of one seabed or landscape object.
#[derive(Clone, Debug, Default)]
pub struct PlantField {
    pub species: Vec<PlacedSpecies>,
    /// The ground's primitive kind (`compose::SEABED_KIND` or `LANDSCAPE_KIND`).
    pub kind: u32,
    /// Landscapes: the pattern size of their zones (as their colors).
    pub zone_size: f64,
    /// The swaying's moment.
    pub phase: f64,
    /// Landscapes and planets: the root caches near the camera per species
    /// (`attach_root_caches`).
    pub roots: Option<Vec<Option<Arc<RootCache>>>>,
    /// Planets: one metre in local units (the species' lengths are metres); else 1.
    pub unit: f64,
}

/// Where the nearest plant is: its distance, which species, whether a leaf, and how high up
/// the plant (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantHit {
    pub d: f64,
    pub species: usize,
    pub leaf: bool,
    pub height: f64,
    /// Model plants: the color code of the surface ([`mesh_code`]).
    pub mesh: Option<u32>,
}

/// Color value that stands for a plant color (`Shader::gradient` and march.wgsl `gradient`
/// take values from here on as plant colors, in scenes with plants): `PLANT_COLOR + 2 ×
/// (object × MAX_SPECIES + species) + leaf + height` ([`decode_color`]). Far above the color
/// values of fractals (iteration counts) and patterns.
pub const PLANT_COLOR: f64 = 100_000.0;
/// Largest height part of a plant color value (march.wgsl `PLANT_HEIGHT_MAX`); f32 steps are
/// 1/128 there.
pub const PLANT_HEIGHT_MAX: f64 = 0.98;

impl PlantHit {
    /// The color value of this plant on the `object`-th composed object (0-based). The height
    /// stays below `PLANT_HEIGHT_MAX`: in f32 near 1e5 a value closer to the next integer rounds
    /// up to it (the GPU then decoded the next species).
    pub fn color_value(&self, object: usize) -> f64 {
        if let Some(m) = self.mesh {
            return MESH_COLOR + m as f64;
        }
        PLANT_COLOR + 2.0 * (object * MAX_SPECIES + self.species) as f64 + if self.leaf { 1.0 } else { 0.0 } + self.height.clamp(0.0, PLANT_HEIGHT_MAX)
    }
}

/// Object, species, leaf and height of a plant color value (see [`PLANT_COLOR`]).
pub fn decode_color(v: f64) -> (usize, usize, bool, f64) {
    let x = v - PLANT_COLOR;
    let k = x.floor().max(0.0) as usize;
    (k / 2 / MAX_SPECIES, (k / 2) % MAX_SPECIES, k % 2 == 1, x - k as f64)
}

impl PlantField {
    /// The enabled species on a seabed (at most `MAX_SPECIES`).
    pub fn new(species: &[PlantSpecies]) -> Option<PlantField> {
        Self::on(species, crate::compose::SEABED_KIND, 1.0, 0.0)
    }

    /// The enabled species on the ground of primitive `kind` (seabed or landscape), with the
    /// landscape's zone pattern size and the sway phase.
    pub fn on(species: &[PlantSpecies], kind: u32, zone_size: f64, phase: f64) -> Option<PlantField> {
        Self::scaled(species, kind, zone_size, phase, 1.0)
    }

    /// [`PlantField::on`] with the species' lengths in units of `unit` local units (planets:
    /// metres).
    pub fn scaled(species: &[PlantSpecies], kind: u32, zone_size: f64, phase: f64, unit: f64) -> Option<PlantField> {
        let list: Vec<PlacedSpecies> = species.iter().filter(|s| s.enabled && s.density > 0.0 && s.height > 0.0).take(MAX_SPECIES).enumerate().map(|(i, s)| PlacedSpecies::scaled(s, i, unit)).collect();
        let field = PlantField { species: list, kind, zone_size, phase, roots: None, unit };
        field.species.iter().any(|s| !s.template.segs.is_empty()).then_some(field)
    }

    /// Landscapes (`a`: the final parameters, sea level included): asks for the root caches
    /// around the local point `cam` (the camera) and keeps the ready ones. A cache moves on
    /// when the camera has gone a quarter of it.
    pub fn attach_root_caches(&mut self, a: &[f64; 16], cam: V3) {
        if self.kind != crate::compose::LANDSCAPE_KIND {
            return;
        }
        let n = ROOT_CACHE_CELLS;
        let step = (n / 4) as i32;
        let mut list = Vec::new();
        for s in &self.species {
            let c = s.cell;
            let snap = |x: f64| ((x / c).floor() as i32).div_euclid(step) * step - (n as i32) / 2 + step / 2;
            let (i0, j0) = (snap(cam.x), snap(cam.y));
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            for v in a.iter().chain([&c, &s.share, &s.min_height, &s.max_height, &s.max_slope, &self.zone_size]) {
                v.to_bits().hash(&mut hs);
            }
            (s.salt, s.zones, i0, j0, n).hash(&mut hs);
            let (sc, a2, zone) = (s.clone(), *a, self.zone_size);
            list.push(root_bakes::request(hs.finish(), move || RootCache::bake(&sc, &a2, zone, i0, j0, n)));
        }
        self.roots = Some(list);
    }

    /// Species `k`'s plant of height `size` seen from the offset `o` of the point from its root
    /// (x, y along the ground, z up), turned by the hash `turn` and swaying at the time `phase`
    /// with the hash `sway`: its hit if nearer than `best` (march.wgsl `plant_one`).
    #[allow(clippy::too_many_arguments)]
    fn plant_hit(&self, k: usize, size: f64, o: V3, turn: f64, sway: f64, phase: f64, best: f64, level: usize, min_size: f64, far_size: f64) -> Option<PlantHit> {
        let s = &self.species[k];
        let t = &s.template;
        let (sn, cs) = (turn * std::f64::consts::TAU).sin_cos();
        let mut p = v3((o.x * cs + o.y * sn) / size, (o.y * cs - o.x * sn) / size, o.z / size);
        let z = p.z.clamp(0.0, t.top);
        p.x -= PLANT_SWAY * s.sway * z * z * (phase + sway * std::f64::consts::TAU - 2.0 * z).sin();
        // The sway's warp stretches distances by at most 1 + its rate along the height
        // (growing with the height): the rate at the highest point a nearer result
        // can reach (most steps happen low, near the ground).
        let zt = (p.z + best / size).clamp(0.0, t.top);
        let warp = 1.0 + PLANT_SWAY * s.sway * (2.0 * zt + 2.0 * zt * zt);
        // Far away: the coarse volume, blended with the full plant above the far size.
        let r = if far_size > 0.0 { size * t.top / far_size } else { FAR_BLEND };
        let mut full = None;
        if r > 1.0 {
            let lim = best / size * warp;
            full = Some(t.distance(p, lim, min_size / size).map_or((lim, None), |(d, seg)| (d, Some(seg))));
        }
        let (mut d, mut leaf, mut height, mut mesh) = (f64::MAX, false, (p.z / t.top).clamp(0.0, 1.0), None);
        if let Some((df, seg)) = full {
            d = df;
            if let Some(seg) = seg {
                (leaf, mesh) = t.seg_look(seg, p);
            }
        }
        if r < FAR_BLEND {
            let df = t.far.distance(p, level);
            let w = ((r - 1.0) / (FAR_BLEND - 1.0)).clamp(0.0, 1.0);
            let dm = if full.is_some() { df + (d - df) * w } else { df };
            if full.is_none() || df < d {
                (leaf, height, mesh) = t.far.code(p);
            }
            d = dm;
        }
        if full.is_some_and(|f| f.1.is_none()) && r >= FAR_BLEND {
            return None;
        }
        let d = d * size / warp;
        (d < best).then_some(PlantHit { d, species: k, leaf, height, mesh })
    }

    /// The color of a species' branches or leaves at `height` (0 root .. 1 top).
    pub fn color(&self, species: usize, leaf: bool, height: f64) -> [f64; 3] {
        let Some(s) = self.species.get(species) else { return [0.5; 3] };
        let c = if leaf { &s.leaf_colors } else { &s.branch_colors };
        [0, 1, 2].map(|i| c[0][i] as f64 + (c[1][i] as f64 - c[0][i] as f64) * height)
    }

    /// Nearest plant to the seabed's local point `q` within `limit` (mirrors march.wgsl
    /// `plant_de`): per species the 5 × 5 grid cells around, a plant in a cell by the share
    /// (and the patches), standing on the ground below its root, turned, sized and swaying at
    /// the time `phase`; plants whose bounding cylinder is farther than the best so far are
    /// skipped. The result is a distance bound; plants of cells farther away reach at most
    /// 0.2 cells into the block, so the distance to the block's edge minus that covers them
    /// (a tight bound matters: soft shadows and occlusion read it as the distance to the
    /// nearest surface).
    /// `min_size`: level of detail, the thinnest branch drawn (local units; 0 all).
    /// `far_size`: plants shorter than this (local units) take their far volume (0: never).
    pub fn nearest(&self, a: &[f64; 16], q: V3, phase: f64, limit: f64, min_size: f64, far_size: f64) -> Option<PlantHit> {
        let level = ((sample_u() * FAR_LEVELS.len() as f64) as usize).min(FAR_LEVELS.len() - 1);
        let mut best = PlantHit { d: limit, species: 0, leaf: false, height: 0.0, mesh: None };
        let land = self.kind == crate::compose::LANDSCAPE_KIND;
        let (steep, land_top) = if land { crate::landscape::bounds(a) } else { (0.0, 0.0) };
        let ground_top = if land { land_top } else { a[0].abs() + a[2].abs() };
        // On land the highest ground within `r` sideways: the height below the point plus the
        // steepest slope times `r` (the highest peak alone never culls anything on hills).
        let hq = if land { crate::landscape::landscape_height(a, q.x, q.y) } else { 0.0 };
        let top_at = |r: f64| if land { ground_top.min(hq + steep * r) } else { ground_top };
        for (k, s) in self.species.iter().enumerate() {
            let t = &s.template;
            if t.segs.is_empty() {
                continue;
            }
            // Height above the tallest plant on the highest ground: a lower bound for every
            // plant, combined with the sideways gap (alone it would be a flat plane that soft
            // shadows take for a surface).
            let above = q.z - ground_top - s.height * t.top;
            if above >= best.d {
                continue;
            }
            let c = s.cell;
            // Farthest sideways reach of the largest plant.
            let reach_max = s.height * (t.radius + PLANT_SWAY * s.sway * t.top * t.top);
            let (ci, cj) = ((q.x / c).floor() as i32, (q.y / c).floor() as i32);
            let edge = (q.x - (ci - 2) as f64 * c).min((ci + 3) as f64 * c - q.x).min(q.y - (cj - 2) as f64 * c).min((cj + 3) as f64 * c - q.y);
            let far = (edge - 0.2 * c).max(above).max(if land { local_gap(q.z - hq - s.height * t.top, steep, reach_max) } else { above });
            if far < best.d {
                best = PlantHit { d: far, species: k, leaf: false, height: 0.0, mesh: None };
            }
            // Above every plant of the 5 x 5 cells (their roots are within 3.6 cells).
            if q.z - top_at(3.6 * c) - s.height * t.top >= best.d {
                continue;
            }
            for &(di, dj) in &CELL_ORDER {
                let (i, j) = (ci + di, cj + dj);
                // Roots stay in the middle half of their cell: skip cells too far to beat the
                // best before any hashing (nearest cells first, so the best shrinks early).
                let (ox, oy) = ((q.x - (i as f64 + 0.5) * c).abs(), (q.y - (j as f64 + 0.5) * c).abs());
                let gx = (ox - 0.25 * c).max(0.0);
                let gy = (oy - 0.25 * c).max(0.0);
                let up = q.z - top_at(((ox + 0.25 * c).powi(2) + (oy + 0.25 * c).powi(2)).sqrt()) - s.height * t.top;
                if ((gx * gx + gy * gy).sqrt() - reach_max).max(up) >= best.d {
                    continue;
                }
                let h = |m: i32| crate::render::hash3(i.wrapping_add(m.wrapping_mul(613)), j, s.salt) as f64;
                // The patches only thin the plants out: test the share first (cheap).
                let h0 = h(0);
                if h0 >= s.share || (s.clumping > 0.0 && h0 >= s.share * (1.0 + ((2.5 * crate::compose::water_noise(i as f64 * c / 1.5 + 3.7, j as f64 * c / 1.5 + 9.1) - 1.0).clamp(0.0, 1.0) - 1.0) * s.clumping)) {
                    continue;
                }
                let size = s.height * (1.0 - s.variation * h(1));
                let (rx, ry) = ((i as f64 + 0.25 + 0.5 * h(2)) * c, (j as f64 + 0.25 + 0.5 * h(3)) * c);
                let (dx, dy) = (q.x - rx, q.y - ry);
                // Too far sideways to beat the best.
                let reach = size * (t.radius + PLANT_SWAY * s.sway * t.top * t.top);
                let side = (dx * dx + dy * dy).sqrt();
                if (side - reach).max(q.z - top_at(side) - size * t.top) >= best.d {
                    continue;
                }
                let gz = if land {
                    // The root cache near the camera, else the ground and the filters here.
                    let cached = self.roots.as_ref().and_then(|r| r.get(k)).and_then(|r| r.as_ref()).and_then(|r| r.at(i, j));
                    let gz = match cached {
                        Some(v) => v as f64,
                        None => match land_root(s, a, rx, ry, self.zone_size) {
                            Some(gz) => gz,
                            None => continue,
                        },
                    };
                    if gz <= NO_ROOT_BELOW {
                        continue;
                    }
                    gz
                } else {
                    crate::compose::seabed_height(a, rx, ry)
                };
                if let Some(hit) = self.plant_hit(k, size, v3(q.x - rx, q.y - ry, q.z - gz), h(4), h(5), phase, best.d, level, min_size, far_size) {
                    best = hit;
                }
            }
        }
        (best.d < limit).then_some(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Model plants: the distance never exceeds the way to an opaque point of a triangle
    /// (points sampled on the cards where the alpha distance map is 0), and it reaches
    /// through the cards' empty parts.
    #[test]
    fn model_plants_stay_a_distance_bound() {
        for name in ["Grass 1", "Palm straight", "Bush 1", "Rock 2"] {
            let t = PlantTemplate::from_model(name).unwrap_or_else(|| panic!("{name}"));
            assert!((t.top - 1.0).abs() < 1e-3, "{name}: top {}", t.top);
            let model = &t.model.as_ref().unwrap().0;
            let mut rng = Rng(7);
            // Opaque points on the triangles.
            let mut opaque = Vec::new();
            let per = (3000 / t.segs.len()).clamp(12, 600);
            for s in t.segs.iter().step_by((t.segs.len() / 300).max(1)) {
                let tri = &t.tris[s.tri as usize];
                for _ in 0..per {
                    let (mut a, mut b) = (rng.next(), rng.next());
                    if a + b > 1.0 {
                        (a, b) = (1.0 - a, 1.0 - b);
                    }
                    let w = [1.0 - a - b, a, b];
                    let (u, v) = tri_uv(tri, w);
                    let am = model.textures.get(tri.texture as usize).and_then(|x| x.alpha.as_ref());
                    if am.is_some_and(|am| am.distance(u, v) > 0.0) {
                        continue;
                    }
                    // A map texel of 0 only says an opaque texel is within about one map texel.
                    let tol = am.map_or(0.0, |am| 2.0 * ((1.0 / am.width as f64).powi(2) + (1.0 / am.height as f64).powi(2)).sqrt() * tri.alpha_scale as f64);
                    opaque.push((f3(s.a) * w[0] + f3(s.b) * w[1] + f3(s.side) * w[2], tol));
                }
            }
            assert!(opaque.len() > 100, "{name}: {} opaque points", opaque.len());
            let mut through = 0;
            for _ in 0..400 {
                let p = v3((rng.next() - 0.5) * 2.0 * t.radius, (rng.next() - 0.5) * 2.0 * t.radius, rng.next() * 1.2 - 0.1);
                let d = t.distance(p, 1e9, 0.0).map_or(1e9, |h| h.0);
                let near = opaque.iter().map(|(x, tol)| (p - *x).length() + tol).fold(f64::MAX, f64::min);
                assert!(d <= near + 1e-6, "{name}: {d} > {near} at {p:?}");
                let plain = t.segs.iter().map(|s| tri_closest(f3(s.a), f3(s.b), f3(s.side), p).0).map(|c| (p - c).length()).fold(f64::MAX, f64::min);
                if d > plain * 1.05 + 1e-4 {
                    through += 1;
                }
            }
            let cards = t.tris.iter().any(|x| x.alpha_scale > 0.0);
            assert!(!cards || through > 0, "{name}: the alpha reached past the cards at {through} of 400 points");
        }
    }

    #[test]
    fn every_library_plant_makes_a_template() {
        for name in PlantSpecies::model_names() {
            let s = PlantSpecies::model_preset(name).unwrap();
            assert!(s.check().is_none(), "{name}");
            let t = PlantTemplate::grow(&s);
            assert!(!t.tris.is_empty() && t.segs.len() == t.tris.len(), "{name}");
            assert!(t.radius > 0.0 && t.radius < 50.0, "{name}: radius {}", t.radius);
        }
    }

    #[test]
    fn far_volumes_follow_the_plants() {
        for name in PlantSpecies::preset_names() {
            let t = PlantTemplate::grow(&PlantSpecies::preset(name).unwrap());
            let f = &t.far;
            // Nested forms: the loosest is the thickest.
            assert!(f.radius.windows(2).all(|w| w[0] >= w[1]), "{name}: {:?}", f.radius);
            // The loosest form holds about as much as the plant (thin parts cannot get thinner
            // than the voxels), and nothing far from it.
            let (mut far_in, mut plant_in, mut tot) = (0, 0, 0);
            let span = (FAR_N - 1) as f64;
            for a in 0..30 {
                for b in 0..30 {
                    for c in 0..30 {
                        let at = |k: usize, i: usize| f.lo[k] + (i as f64 + 0.5) / 30.0 * span * f.cell[k];
                        let p = v3(at(0, a), at(1, b), at(2, c));
                        tot += 1;
                        far_in += (f.distance(p, 0) < 0.0) as usize;
                        plant_in += t.distance(p, 1e-9, 0.0).is_some_and(|h| h.0 < 0.0) as usize;
                    }
                }
            }
            assert!(far_in > 0 && (far_in as f64) < 0.05 * tot as f64, "{name}: far {far_in}, plant {plant_in} of {tot}");
            // Outside the box: at least the distance to it.
            let out = v3(f.lo[0] - 1.0, 0.0, 0.5);
            assert!(f.distance(out, 0) >= 1.0 - 1e-9, "{name}");
        }
    }

    #[test]
    fn presets_grow_into_plants_of_height_one() {
        for name in PlantSpecies::preset_names() {
            let s = PlantSpecies::preset(name).unwrap();
            let t = PlantTemplate::grow(&s);
            assert!(t.segs.len() > 10 && t.segs.len() <= MAX_SEGMENTS, "{name}: {} segments", t.segs.len());
            assert!(t.top >= 1.0 && t.top < 1.3, "{name}: top {}", t.top);
            assert!(t.radius > 0.05 && t.radius < 3.0, "{name}: radius {}", t.radius);
            // The BVH finds what a brute-force search finds.
            for i in 0..200 {
                let p = v3((i as f64 * 0.618) % 1.0 - 0.5, (i as f64 * 0.755) % 1.0 - 0.5, (i as f64 * 0.569) % 1.0 * 1.2);
                let brute = t.segs.iter().map(|sg| seg_distance(sg, p)).fold(f64::INFINITY, f64::min);
                let found = t.distance(p, 1e9, 0.0).map_or(f64::INFINITY, |h| h.0);
                assert!((brute - found).abs() < 1e-9, "{name}: {brute} vs {found}");
            }
        }
    }

    #[test]
    fn rules_rewrite_by_weight_and_the_turtle_branches() {
        let mut s = PlantSpecies { axiom: "A".into(), rules: vec![PlantRule::new('A', "F[+A][-A]", 1.0)], iterations: 3, ..PlantSpecies::default() };
        let e = expand(&s).unwrap();
        let count = |e: &[Module], c: char| e.iter().filter(|m| m.sym == c).count();
        assert_eq!(count(&e, 'F'), 7);
        let segs = draw(&s, &e);
        assert_eq!(segs.len(), 7);
        // Side branches are shorter and thinner.
        let len = |g: &PlantSeg| (f3(g.b) - f3(g.a)).length();
        assert!(len(&segs[1]) < len(&segs[0]) && segs[1].ra < segs[0].ra);
        // Two rules for one symbol: both are used.
        s.rules.push(PlantRule::new('A', "FL", 1.0));
        s.iterations = 6;
        let e = expand(&s).unwrap();
        assert!(count(&e, 'L') > 0 && count(&e, '[') > 0);
        // Leaves are flat: thin across, wide along their side.
        let leaf = draw(&s, &e).into_iter().find(|g| g.leaf).unwrap();
        let mid = (f3(leaf.a) + f3(leaf.b)) * 0.5;
        assert!(seg_distance(&leaf, mid + f3(leaf.side) * (leaf.ra as f64 * 0.9)) < 0.0);
        assert!(seg_distance(&leaf, mid + f3(leaf.side).cross((f3(leaf.b) - f3(leaf.a)).normalize()) * (leaf.ra as f64 * 0.9)) > 0.0);
    }

    #[test]
    fn classic_presets_grow_as_before() {
        // Fingerprints of the drawn segments before parametric L-systems (examples/plant_fingerprint).
        let want = [("Kelp", 31, 0x18ac124102f694d7u64), ("Sea fan", 256, 0xaebc9682f02c5ada), ("Staghorn coral", 357, 0xcf9d80d70fbb7c21), ("Algae tuft", 23, 0x950736c0f2cbccfe), ("Fern weed", 44, 0x4e3eaf6fb2463595)];
        for (name, n, fp) in want {
            let t = PlantTemplate::grow(&PlantSpecies::preset(name).unwrap());
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for s in &t.segs {
                for v in s.a.iter().chain(&s.b).chain(&s.side).chain([&s.ra, &s.rb]) {
                    h = (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
                }
            }
            assert_eq!((t.segs.len(), h), (n, fp), "{name}");
        }
    }

    #[test]
    fn level_of_detail_leaves_out_thin_branches() {
        let t = PlantTemplate::grow(&PlantSpecies::preset("Sea fan").unwrap());
        let thin = t.segs.iter().map(seg_size).fold(f32::MAX, f32::min) as f64;
        let thick = t.segs.iter().map(seg_size).fold(0.0, f32::max) as f64;
        assert!(thin < thick);
        // Exactly the segments at least min_size thick count.
        let cut = (thin + thick) * 0.5;
        for i in 0..200 {
            let f = |a: f64| (i as f64 * a) % 1.0 * 2.0 - 1.0;
            let p = v3(f(0.618) * 0.4, f(0.755) * 0.4, (f(0.57) + 1.0) * 0.5);
            let want = t.segs.iter().filter(|g| seg_size(g) as f64 >= cut).map(|g| seg_distance(g, p)).fold(f64::MAX, f64::min);
            let got = t.distance(p, 1e9, cut).map_or(f64::MAX, |h| h.0);
            assert!((want - got).abs() < 1e-9, "{want} {got}");
            assert_eq!(t.distance(p, 1e9, 0.0).map(|h| h.0), t.distance(p, 1e9, -1.0).map(|h| h.0));
        }
        assert!(t.distance(v3(0.0, 0.0, 0.5), 1e9, thick * 2.0).is_none());
    }

    #[test]
    fn parametric_rules_compute_their_arguments() {
        // A(l): while l > 0.3 a segment of length l and a shorter tip; else a leaf.
        let s = PlantSpecies {
            axiom: "A(1)".into(),
            rules: vec![
                PlantRule { symbol: 'A', params: "l".into(), condition: "l > 0.3".into(), replacement: "F(l)[+(40)A(l*0.5)]A(l * 0.5)".into(), weight: 1.0 },
                PlantRule { symbol: 'A', params: "l".into(), condition: "l <= 0.3".into(), replacement: "L(l)".into(), weight: 1.0 },
            ],
            iterations: 4,
            angle_variation: 0.0,
            ..PlantSpecies::default()
        };
        let e = expand(&s).unwrap();
        let f: Vec<f64> = e.iter().filter(|m| m.sym == 'F').map(|m| m.args[0]).collect();
        assert_eq!(f, vec![1.0, 0.5, 0.5]);
        assert!(e.iter().filter(|m| m.sym == 'L').all(|m| m.args == vec![0.25]));
        assert_eq!(e.iter().filter(|m| m.sym == 'L').count(), 4);
        // The turtle takes the arguments: segment lengths and the turn angle.
        let segs = draw(&s, &e);
        let len = |g: &PlantSeg| (f3(g.b) - f3(g.a)).length();
        assert!((len(&segs[0]) - 1.0).abs() < 1e-6 && (len(&segs[1]) - 0.5).abs() < 1e-6);
        let a = (f3(segs[1].b) - f3(segs[1].a)).normalize();
        assert!((a.z.acos().to_degrees() - 40.0).abs() < 1e-3, "{a:?}");
        // Errors name the rule.
        let mut bad = s.clone();
        bad.rules[0].replacement = "F(l*)".into();
        assert!(expand(&bad).unwrap_err().contains("rule 1"));
        bad.rules[0].replacement = "F(q)".into();
        assert!(expand(&bad).unwrap_err().contains("q"));
    }

    #[test]
    fn placed_plants_stay_a_distance_bound() {
        let a = crate::compose::Primitive::seabed().params();
        let species: Vec<PlantSpecies> = PlantSpecies::preset_names().iter().map(|n| PlantSpecies::preset(n).unwrap()).collect();
        let field = PlantField::new(&species).unwrap();
        let mut checked = 0;
        for i in 0..4000 {
            let (x, y) = ((i as f64 * 0.6180339) % 1.0 * 4.0, (i as f64 * 0.7548776) % 1.0 * 4.0);
            let z = crate::compose::seabed_height(&a, x, y) + ((i as f64 * 0.5698403) % 1.0) * 1.0;
            let p = v3(x, y, z);
            let Some(h) = field.nearest(&a, p, 1.3, 1e9, 0.0, 0.0) else { continue };
            if h.d <= 1e-4 {
                continue;
            }
            checked += 1;
            for k in 0..26 {
                let dir = v3(((k % 3) as f64) - 1.0, ((k / 3 % 3) as f64) - 1.0, ((k / 9) as f64) - 1.0 + if k == 13 { 1.0 } else { 0.0 });
                let q = p + dir.normalize() * (h.d * 0.98);
                let inside = field.nearest(&a, q, 1.3, 1e9, 0.0, 0.0).is_some_and(|g| g.d < -1e-9);
                assert!(!inside, "bound {} at {p:?} reaches into a plant at {q:?}", h.d);
            }
        }
        assert!(checked > 1000, "{checked}");
    }
}
