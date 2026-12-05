// SPDX-License-Identifier: LGPL-2.1-or-later

//! RMandelbulb3D core: scene model, formula language and library, hybrid evaluation, CPU
//! renderer and file formats.

pub mod animation;
pub mod assets;
pub mod audio;
pub mod breed;
pub mod compose;
pub mod explore;
pub mod expr;
pub mod files;
pub mod flare;
pub mod flock;
pub mod night;
pub mod formula;
pub mod fractal;
pub mod gradient;
pub mod io;
pub mod landscape;
pub mod planet;
pub mod planet_relief;
pub mod maps;
pub mod material_look;
pub mod mesh;
pub mod mesh_export;
pub mod mesh_simplify;
pub mod mesh_texture;
pub mod paths;
pub mod plant_cover;
pub mod plants;
pub mod palette;
pub mod queue;
pub mod math;
pub mod render;
pub mod scene;
pub mod sky;
pub mod spectrum;
pub mod clouds;
pub mod storm;
pub mod sky_env;
pub mod weather;
pub mod texture;
pub mod video;
pub mod voxel_export;

pub use fractal::Program;
pub use math::{Quat, V3, v3};
pub use scene::Scene;
