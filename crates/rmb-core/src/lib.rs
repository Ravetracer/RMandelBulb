// SPDX-License-Identifier: LGPL-2.1-or-later

//! RMandelbulb3D core: scene model, formula language and library, hybrid evaluation, CPU
//! renderer and file formats.

pub mod animation;
pub mod audio;
pub mod clouds;
pub mod compose;
pub mod explore;
pub mod expr;
pub mod files;
pub mod flare;
pub mod formula;
pub mod fractal;
pub mod gradient;
pub mod io;
pub mod landscape;
pub mod maps;
pub mod math;
pub mod mesh;
pub mod mesh_export;
pub mod mesh_simplify;
pub mod palette;
pub mod paths;
pub mod plant_cover;
pub mod plants;
pub mod queue;
pub mod render;
pub mod scene;
pub mod sky;
pub mod sky_env;
pub mod storm;
pub mod texture;
pub mod video;
pub mod voxel_export;
pub mod weather;

pub use fractal::Program;
pub use math::{Quat, V3, v3};
pub use scene::Scene;
