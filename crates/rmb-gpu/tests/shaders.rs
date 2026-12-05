//! Validates the generated WGSL of every library formula with naga, and compares a GPU render
//! with the CPU reference when a GPU is available.

use rmb_core::Scene;
use rmb_core::fractal::Program;
use rmb_core::scene::Slot;

fn validate(src: &str, what: &str) {
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{what}: {}", e.emit_to_string(src)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{what}: {e:?}"));
}

#[test]
fn every_formula_compiles_to_valid_wgsl() {
    let lib = rmb_core::formula::library();
    for f in lib.all() {
        let mut s = Scene::default();
        s.fractal.slots = vec![Slot::new(&f.def.name), Slot::new("Amazing Box")];
        for numeric in [false, true] {
            s.fractal.de_mode = if numeric { rmb_core::scene::DeMode::NumericLog } else { rmb_core::scene::DeMode::Auto };
            let mut prog = Program::for_scene(&s);
            validate(&rmb_gpu::codegen::march_shader(&prog), &f.def.name);
            // Final renders: the parameters as constants.
            let baked: Vec<Option<f64>> = prog.constants.iter().map(|v| Some(*v)).collect();
            validate(&rmb_gpu::codegen::march_shader_baked(&prog, &baked), &f.def.name);
            // Deep zoom: double-float iteration (also baked: the low parts become constants).
            prog.deep = Some([0.1, -0.2, 0.3]);
            validate(&rmb_gpu::codegen::march_shader(&prog), &format!("{} (deep)", f.def.name));
            validate(&rmb_gpu::codegen::march_shader_baked(&prog, &baked), &format!("{} (deep, baked)", f.def.name));
            prog.deep = None;
            prog.reflections = true;
            validate(&rmb_gpu::codegen::march_shader(&prog), &f.def.name);
        }
    }
    validate(include_str!("../src/display.wgsl"), "display");
}

/// A formula written with functions, vectors and an enum parameter: valid WGSL (also in
/// double-float) and the GPU matches the CPU.
#[test]
fn formula_helpers_compile_and_match_the_cpu() {
    let src = r#"
        formula "Vector Box Test" {
            de linear
            param scale "Scale" = -1.5 [-4, 4]
            param fold "Fold" = 1 [0, 3]
            param shape "Shape" = 1 enum("Cube", "Ball")
            fn boxfold(v: vec3, f) = clamp(v, vec3(-f), vec3(f)) * 2.0 - v
            fn ballfold(v: vec3) {
                let r2 = dot(v, v)
                let k = sel(r2 < 0.25, 4.0, sel(r2 < 1.0, 1.0 / r2, 1.0))
                return vec4(v * k, k)
            }
            iter {
                let p = boxfold(xyz, fold)
                if shape == "Ball" {
                    let q = ballfold(p)
                    p = q.xyz
                    dr = dr * q.w
                }
                xyz = p * scale + cxyz
                dr = dr * abs(scale) + 1.0
            }
        }"#;
    rmb_core::formula::add_source(src, "test").expect("formula");
    let mut scene = Scene::default();
    scene.fractal.slots = vec![Slot::new("Vector Box Test")];
    scene.fractal.max_iterations = 12;
    scene.camera.position = rmb_core::v3(0.0, -7.0, 2.5);
    scene.camera.look_at(rmb_core::v3(0.0, 0.0, 0.0), rmb_core::v3(0.0, 0.0, 1.0));
    let mut prog = Program::for_scene(&scene);
    validate(&rmb_gpu::codegen::march_shader(&prog), "formula helpers");
    prog.deep = Some([0.1, -0.2, 0.3]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "formula helpers (deep)");
    parity(scene);
}

fn parity(scene: Scene) {
    if let Some((mean, big, len)) = gpu_cpu_difference(scene) {
        assert!(mean < 4.0, "mean difference {mean}");
        assert!(big < len / 50, "{big} large differences");
    }
}

/// Mean absolute difference of a GPU and a CPU render, the channels off by more than 40 and
/// the channel count (`None` without a GPU).
fn gpu_cpu_difference(scene: Scene) -> Option<(f64, usize, usize)> {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return None;
    };
    let (w, h) = (96, 64);
    let gpu = rmb_gpu::render_blocking(ctx, &scene, w, h, 1, |_| true).expect("gpu render");
    let mut cpu = rmb_core::render::cpu::CpuRenderer::new(scene, w, h);
    cpu.render_pass();
    let cpu = cpu.rgba8();
    if let Ok(dir) = std::env::var("RMB_PARITY_DUMP") {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        for (name, img) in [("gpu", &gpu), ("cpu", &cpu)] {
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            ppm.extend(img.chunks(4).flat_map(|c| [c[0], c[1], c[2]]));
            std::fs::write(format!("{dir}/{n}-{name}.ppm"), ppm).unwrap();
        }
    }
    let diff: Vec<i32> = gpu.iter().zip(&cpu).map(|(a, b)| (*a as i32 - *b as i32).abs()).collect();
    let mean = diff.iter().sum::<i32>() as f64 / diff.len() as f64;
    let big = diff.iter().filter(|d| **d > 40).count();
    eprintln!("mean abs diff {mean:.2}, {big} channels off by more than 40");
    Some((mean, big, diff.len()))
}

/// The default bulb seen from `zoom` times closer to the surface at the image center (ten
/// times closer per step, measuring the distance again each time).
fn deep_zoom(mut s: Scene, zoom: f64) -> Scene {
    let mut left = zoom;
    while left > 1.0 + 1e-9 {
        let f = left.min(10.0);
        let (t, _) = rmb_core::render::cpu::pick(&s, 0.0, 0.0, 1024, 1024).expect("surface at the center");
        s.camera.position += s.camera.forward * (t - t / f);
        left /= f;
    }
    s
}

#[test]
fn gpu_matches_cpu_in_deep_zoom() {
    use rmb_core::scene::{DeMode, Precision};
    // Analytic and numeric distance estimates; zoom 1e7 is far beyond single precision.
    for numeric in [false, true] {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        if numeric {
            scene.fractal.de_mode = DeMode::NumericLog;
        }
        let mut scene = deep_zoom(scene, 1e7);
        let prog = Program::for_scene(&scene);
        assert!(rmb_core::render::zoom_ratio(&scene, &prog, 64) < rmb_core::render::DEEP_ZOOM_RATIO, "Auto must pick double precision");
        scene.march.precision = Precision::Double;
        parity(scene.clone());
        // Single precision fails there (the test can tell).
        scene.march.precision = Precision::Single;
        if let Some((mean, _, _)) = gpu_cpu_difference(scene) {
            assert!(mean > 4.0, "single precision should fail at zoom 1e7 (mean difference {mean})");
        }
    }
}

#[test]
fn gpu_matches_cpu() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_position_coloring() {
    for mode in [rmb_core::scene::ColorMode::Plane, rmb_core::scene::ColorMode::Sphere] {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.material.color_mode = mode;
        scene.material.color_scale = 1.3;
        scene.material.color_center = [0.2, -0.1, 0.3];
        scene.material.color_direction = [1.0, 0.5, 0.2];
        scene.material.bands = vec![rmb_core::gradient::GlowBand { pos: 0.4, width: 0.1, emission: 5.0, ..Default::default() }];
        parity(scene);
    }
}

#[test]
fn gpu_matches_cpu_with_mb3d_second_choice() {
    use rmb_core::scene::SecondChoice;
    for (k, choice) in SecondChoice::ALL.into_iter().enumerate() {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.material.color_mode = rmb_core::scene::ColorMode::SecondChoice;
        scene.material.second_choice = choice;
        scene.material.color_scale = 3.0;
        scene.material.lli_multiplier = 2.0;
        // Color on iteration for some of them (0: the constant).
        scene.material.color_on_iteration = [-1, 3, -1, 0, -1, 5][k];
        parity(scene);
    }
}

#[test]
fn gpu_matches_cpu_path_traced() {
    let mut scene = Scene::default();
    scene.lighting.render_mode = rmb_core::scene::RenderMode::PathTraced;
    scene.lighting.path_bounces = 3;
    scene.material.reflection = 0.3;
    scene.material.bands = vec![rmb_core::gradient::GlowBand { pos: 0.3, width: 0.2, emission: 3.0, ..Default::default() }];
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut classic = scene.clone();
    classic.lighting.render_mode = rmb_core::scene::RenderMode::Classic;
    let changed = cpu(&scene).iter().zip(cpu(&classic)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 300, "path tracing changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_glow_bands_bloom_streaks_and_steam() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.bands = vec![
        // Two halves of the gradient: one glows, one has a hard-edged plain color.
        rmb_core::gradient::GlowBand { pos: 0.25, width: 0.5, emission: 6.0, ..Default::default() },
        rmb_core::gradient::GlowBand { pos: 0.75, width: 0.45, softness: 0.0, color: [1.0, 0.2, 0.05], emission: 0.0, ..Default::default() },
    ];
    scene.material.emission_light = 1.0;
    scene.material.emission_rays = 3;
    scene.post.bloom = 0.8;
    scene.post.bloom_threshold = 0.6;
    scene.post.streak = 0.7;
    scene.post.streak_threshold = 0.5;
    scene.post.streak_count = 2;
    scene.post.streak_angle = 20.0;
    scene.material.steam = 1.5;
    scene.material.steam_size = 0.15;
    scene.material.steam_grain = 0.2;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.bands.clear();
    plain.post.bloom = 0.0;
    plain.post.streak = 0.0;
    plain.material.steam = 0.0;
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 300, "bands and bloom change only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_de_combination_and_4d_rotation() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.fractal.slots = vec![Slot::new("Mandelbulb"), Slot::new("Quaternion"), Slot::new("Menger sponge")];
    scene.fractal.julia = true;
    scene.fractal.julia_c = [-0.2, 0.6, 0.2, 0.1];
    scene.fractal.rotation_4d = [20.0, 10.0, 5.0];
    scene.fractal.combine = Some(rmb_core::scene::DeCombine { mode: rmb_core::scene::CombineMode::Smooth, start: 2, repeat_from: 2, max_iterations: 6, smooth: 0.2, ..Default::default() });
    if rmb_core::maps::get(2).is_some() {
        scene.material.color_map = rmb_core::scene::ColorMap { image: "2".into(), mode: rmb_core::scene::MapMode::Normal, rotation: [30.0, 60.0, 0.0], luminance_only: true, ..Default::default() };
    }
    parity(scene);
}

/// Renders formulas on the GPU (the driver's compiler, beyond naga's validation above).
fn formulas_render_on_the_gpu(pick: impl Fn(usize, &rmb_core::formula::Formula) -> bool) {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let lib = rmb_core::formula::library();
    let mut n = 0;
    for (i, f) in lib.all().iter().enumerate() {
        if !pick(i, f) {
            continue;
        }
        let mut s = Scene::default();
        s.fractal.slots = vec![Slot::new(&f.def.name)];
        if f.def.transform {
            s.fractal.slots.push(Slot::new("Mandelbulb"));
        }
        let img = rmb_gpu::render_blocking(ctx.clone(), &s, 16, 16, 1, |_| true).unwrap_or_else(|e| panic!("{}: {e}", f.def.name));
        assert_eq!(img.len(), 16 * 16 * 4, "{}", f.def.name);
        n += 1;
    }
    eprintln!("{n} formulas rendered");
}

/// A sample of the library on the GPU: the first formula of every kind (DE kind, transform,
/// sets iteration counts, uses maps) and every 25th. Every shader is a full driver compile
/// (seconds each without the disk cache), so the whole library runs only on request:
/// `every_formula_renders_on_the_gpu`.
#[test]
fn formula_sample_renders_on_the_gpu() {
    let seen = std::cell::RefCell::new(std::collections::HashSet::new());
    formulas_render_on_the_gpu(|i, f| {
        let maps = f.text.contains("mapsph") || f.text.contains("mapxy");
        let kind = format!("{:?} {} {} {maps}", f.def.de, f.def.transform, f.def.sets_counts);
        seen.borrow_mut().insert(kind) || i % 25 == 0
    });
}

/// Every library formula on the GPU (slow: run after regenerating or translating formulas,
/// `cargo test --release -p rmb-gpu --test shaders -- --ignored`). `RMB_FORMULAS="a,b"`
/// limits it to those formulas (e.g. the newly translated ones).
#[test]
#[ignore]
fn every_formula_renders_on_the_gpu() {
    let only: Option<Vec<String>> = std::env::var("RMB_FORMULAS").ok().map(|v| v.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect());
    formulas_render_on_the_gpu(|_, f| only.as_ref().is_none_or(|o| o.contains(&f.def.name)));
}

#[test]
fn gpu_matches_cpu_inside_rendering() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.fractal.inside = true;
    scene.camera.position = rmb_core::v3(0.05, -0.1, 0.02);
    scene.march.max_steps = 600;
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_mandelbulb3d_shading() {
    // Display-space shading, range fog from a vertical background, glow with two colors,
    // camera-relative ambient light and Mandelbulb3D's iteration colors.
    use rmb_core::scene::{BackgroundMode, ColorMode, FogMode};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.lighting.ambient_camera_relative = true;
    scene.post.display_space = true;
    scene.post.tone_map = false;
    scene.background.mode = BackgroundMode::Vertical;
    scene.background.bottom = [0.8, 0.5, 0.2];
    scene.background.curve = 2.0;
    scene.fog.mode = FogMode::Range;
    scene.fog.strength = 0.8;
    scene.fog.start = 0.1;
    scene.fog.curve = 40.0;
    scene.fog.squared = true;
    scene.fog.from_background = true;
    scene.fog.glow = 0.6;
    scene.fog.glow_offset = 3.0;
    scene.fog.glow_mix_steps = 40.0;
    scene.fog.glow_color2 = [1.0, 0.2, 0.1];
    scene.fog.glow_iteration = 4;
    scene.lighting.lights[0].diffuse = rmb_core::scene::DiffuseCurve::Squared;
    // A visible directional light in view (behind the camera's view direction).
    scene.lighting.lights[1].visible = true;
    scene.lighting.lights[1].camera_relative = true;
    scene.lighting.lights[1].azimuth = 175.0;
    scene.lighting.lights[1].elevation = 5.0;
    scene.lighting.lights[1].glow_size = 15.0;
    // Smoothed normals with roughness.
    scene.march.smooth_normals = 3;
    scene.lighting.roughness = 1.0;
    // Two bounces of reflections.
    scene.material.reflection = 0.6;
    scene.material.reflection_bounces = 2;
    // A panorama background image, if Mandelbulb3D's maps are there.
    if rmb_core::maps::get_file("1031.jpg").is_some() {
        scene.background.image = "1031.jpg".into();
        scene.background.image_rotation = [20.0, 150.0, 10.0];
    }
    scene.material.color_mode = ColorMode::IterationsRatio;
    scene.material.color_scale = -0.3;
    scene.material.color_offset = 1.7;
    scene.material.detail_shift = 0.24;
    scene.material.depth_shift = 0.3;
    scene.material.depth_reference = 3.0;
    // A color map projected in 3D, softened by roughness.
    if rmb_core::maps::get(12).is_some() {
        scene.material.color_map = rmb_core::scene::ColorMap { image: "12".into(), mode: rmb_core::scene::MapMode::Triplanar, scale: 3.0, ..Default::default() };
    }
    // Interior colors on a cut face.
    scene.material.interior = rmb_core::gradient::preset("Ice").unwrap_or_default();
    scene.material.interior_scale = 0.8;
    scene.material.interior_offset = 0.1;
    scene.cut.z = rmb_core::scene::CutPlane { enabled: true, position: 0.1, keep_above: false };
    // A shadowed point light and highlight colors per gradient stop.
    scene.lighting.lights.push(rmb_core::scene::Light {
        kind: rmb_core::scene::LightKind::Point,
        position: rmb_core::v3(1.2, -1.5, 1.0),
        intensity: 3.0,
        color: [1.0, 0.6, 0.3],
        diffuse: rmb_core::scene::DiffuseCurve::Wrap,
        occlusion: 0.7,
        shadows: false,
        visible: true,
        glow_shape: rmb_core::scene::GlowShape::Ball,
        glow_size: 0.4,
        ..Default::default()
    });
    for (i, st) in scene.material.gradient.iter_mut().enumerate() {
        st.specular = [0.2 * i as f32, 1.0, 0.5];
    }
    parity(scene);
}

#[test]
fn hdr_readback_matches_display_and_cpu_helper_images() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    // Emissive colors for the emission pass.
    scene.material.gradient[0].emission = 1.5;
    let (w, h) = (96, 64);
    // The HDR image post processed on the CPU equals the GPU display pass.
    let shown = rmb_gpu::render_blocking(ctx.clone(), &scene, w, h, 1, |_| true).expect("gpu render");
    let img = rmb_gpu::render_blocking_hdr(ctx, &scene, w, h, 1, |_| true).expect("gpu render");
    let mine = img.to_rgba8(&scene.post);
    let worst = shown.iter().zip(&mine).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
    assert!(worst <= 1, "display differs by {worst}");
    // Albedo and normals agree with the CPU renderer.
    let mut cpu = rmb_core::render::cpu::CpuRenderer::new(scene, w, h);
    cpu.render_pass();
    let c = cpu.hdr_image();
    assert!(c.emission.iter().any(|e| *e > 0.05), "no emission");
    for (name, a, b) in [("albedo", &img.albedo, &c.albedo), ("normal", &img.normal, &c.normal), ("emission", &img.emission, &c.emission)] {
        let mean = a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32;
        eprintln!("{name}: mean difference {mean:.4}");
        assert!(mean < 0.01, "{name} differs by {mean}");
    }
    // Coverage and depth (EXR passes): same hits, same distances.
    let cov = img.alpha.iter().zip(&c.alpha).filter(|(a, b)| (*a - *b).abs() > 0.5).count();
    assert!(cov * 100 <= img.alpha.len(), "{cov} pixels differ in coverage");
    let both: Vec<(f32, f32)> = img.depth.iter().zip(&c.depth).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(a, b)| (*a, *b)).collect();
    assert!(both.len() > img.depth.len() / 4);
    let rel = both.iter().map(|(a, b)| (a - b).abs() / b).sum::<f32>() / both.len() as f32;
    eprintln!("depth: mean relative difference {rel:.5}");
    assert!(rel < 0.002, "depth differs by {rel}");
}

#[test]
fn gpu_matches_cpu_with_a_height_map() {
    // Mandelbulb3D's "dIFS heart shrub": HeightMapIFS reads map 10 (from ../mb3d/M3Maps).
    if rmb_core::maps::get(10).is_none() {
        eprintln!("map 10 not found, skipped");
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mb3d/M3Parameter/dIFS heart shrub.m3p");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("sample not found, skipped");
        return;
    };
    let mut scene = rmb_core::io::m3p::import_binary(&bytes).expect("import").scene;
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    assert!(Program::for_scene(&scene).map_numbers().contains(&10));
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_an_interpolation_hybrid() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    // Two bulb variants (a bulb blended with a box is too chaotic for f32 against f64).
    scene.fractal.slots = vec![Slot::new("Mandelbulb"), Slot::new("Mandelbulb (cosine)")];
    scene.fractal.blend = Some([0.6, 0.4]);
    if rmb_core::maps::get(12).is_some() {
        scene.material.color_map = rmb_core::scene::ColorMap { image: "12".into(), mode: rmb_core::scene::MapMode::Orbit, scale: 2.0, rotation: [0.0, 0.0, 30.0], ..Default::default() };
    }
    assert!(Program::for_scene(&scene).blend.is_some());
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_a_difs_mix() {
    // Mandelbulb3D's "genQuat helix mix": GeneralQuat transforms, helixIFS measures.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mb3d/M3Parameter/genQuat helix mix.m3p");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("sample not found, skipped");
        return;
    };
    let mut scene = rmb_core::io::m3p::import_binary(&bytes).expect("import").scene;
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    assert!(Program::for_scene(&scene).is_mix());
    parity(scene);
}

fn cond_slot(name: &str, iterations: u32, params: &[(&str, f64)]) -> Slot {
    let mut s = Slot::new(name);
    s.iterations = iterations;
    for (k, v) in params {
        s.params.insert(k.to_string(), *v);
    }
    s
}

#[test]
fn gpu_matches_cpu_with_formulas_that_set_iteration_counts() {
    use rmb_core::compose::{SceneObject, Shape, Transform};
    use rmb_core::scene::Fractal;
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    // Mandelbulb3D's _CondItcountSwitch: the cosine bulb (0 iterations in the scene) runs twice
    // after the second bulb iteration. (Bulb and box hybrids are too chaotic for f32 against
    // f64, with or without the switch.)
    let switch = cond_slot("_CondItcountSwitch", 1, &[("exec", 2.0), ("slot", 3.0), ("n_lo", 0.0), ("n_eq", 2.0), ("n_hi", 0.0)]);
    scene.fractal.slots = vec![switch, Slot::new("Mandelbulb"), cond_slot("Mandelbulb (cosine)", 0, &[])];
    // An object fractal alternating the two bulbs by a Lyapunov sequence.
    let lyapunov = cond_slot("_CondLyapunovEx", 1, &[("code", 33964.0), ("slot_a", 2.0), ("slot_b", 3.0), ("n_low", 0.0), ("n_high", 1.0)]);
    let f = Fractal { slots: vec![lyapunov, cond_slot("Mandelbulb", 0, &[]), cond_slot("Mandelbulb (cosine)", 0, &[])], ..Default::default() };
    scene.objects = vec![SceneObject {
        name: "Lyapunov".into(),
        shape: Shape::Fractal(Box::new(f)),
        transform: Transform { position: rmb_core::v3(1.0, -0.6, 0.3), scale: 0.35, ..Default::default() },
        ..Default::default()
    }];
    let mut prog = Program::for_scene(&scene);
    assert!(prog.sets_counts() && prog.slots.len() == 3);
    validate(&rmb_gpu::codegen::march_shader(&prog), "setcount");
    prog.deep = Some([0.1, -0.2, 0.3]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "setcount (deep)");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_object_fractals_with_de_combination() {
    use rmb_core::compose::{SceneObject, Shape, Transform};
    use rmb_core::scene::{CombineMode, DeCombine, Fractal, Slot};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    // Mandelbulb and Amazing Box as one object, smoothly united; a Mandelbulb/Amazing Box
    // interpolation as another.
    let combined = Fractal {
        slots: vec![Slot::new("Mandelbulb"), Slot::new("Amazing Box")],
        bailout: 16.0,
        combine: Some(DeCombine { mode: CombineMode::Smooth, start: 1, smooth: 0.2, ..Default::default() }),
        ..Default::default()
    };
    let blended = Fractal { slots: vec![Slot::new("Mandelbulb"), Slot::new("Amazing Box")], bailout: 16.0, blend: Some([0.7, 0.3]), ..Default::default() };
    scene.objects = vec![
        SceneObject { name: "Combined".into(), shape: Shape::Fractal(Box::new(combined)), transform: Transform { position: p(1.2, -0.5, 0.3), scale: 0.3, ..Default::default() }, ..Default::default() },
        SceneObject { name: "Blended".into(), shape: Shape::Fractal(Box::new(blended)), transform: Transform { position: p(-1.0, -0.8, 0.5), scale: 0.3, ..Default::default() }, ..Default::default() },
    ];
    // A dIFS mix (Mandelbulb3D's "genQuat helix mix") as a third object.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mb3d/M3Parameter/genQuat helix mix.m3p");
    if let Ok(bytes) = std::fs::read(&path) {
        let mix = rmb_core::io::m3p::import_binary(&bytes).expect("import").scene.fractal;
        assert!(mix.combine.as_ref().is_some_and(|c| c.mode == CombineMode::Mix));
        scene.objects.push(SceneObject { name: "Mix".into(), shape: Shape::Fractal(Box::new(mix)), transform: Transform { position: p(0.3, -1.0, -0.6), scale: 0.4, ..Default::default() }, ..Default::default() });
    }
    let prog = Program::for_scene(&scene);
    for o in &prog.objects {
        let rmb_core::fractal::ObjectShape::Fractal(f) = &o.shape else { panic!("fractal objects") };
        assert!(f.part2.is_some() || f.blend.is_some());
    }
    validate(&rmb_gpu::codegen::march_shader(&prog), "object fractals with DE combination");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_glass() {
    // Refraction, Fresnel reflection, absorption and scattering inside the bulb.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    for (i, s) in scene.material.gradient.iter_mut().enumerate() {
        s.transparency = if i % 2 == 0 { 1.0 } else { 0.6 };
    }
    scene.material.reflection = 1.0;
    scene.material.reflection_bounces = 4;
    scene.material.transmission = true;
    scene.material.refraction_index = 1.4;
    scene.material.absorption = 0.8;
    scene.material.scattering = 30.0;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut opaque = scene.clone();
    opaque.material.transmission = false;
    let changed = cpu(&scene).iter().zip(cpu(&opaque)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "glass changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_dispersion() {
    // Glass with dispersion: refracted paths follow one wavelength (one more random number
    // at the first refraction) and take its color.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    for s in &mut scene.material.gradient {
        s.transparency = 1.0;
    }
    scene.material.reflection = 1.0;
    scene.material.reflection_bounces = 4;
    scene.material.transmission = true;
    scene.material.refraction_index = 1.5;
    scene.material.dispersion = 0.3;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.dispersion = 0.0;
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "dispersion changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_thin_film() {
    // Thin film: the specular color (highlights and reflections) by interference.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.specular = 2.0;
    scene.material.reflection = 0.8;
    scene.material.film = 1.0;
    scene.material.film_size = 0.05;
    scene.material.film_phase = 1.3;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.film = 0.0;
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "the film changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_translucency() {
    // Translucency: thickness probes into the solid and light through thin parts.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.translucency = 1.0;
    scene.material.translucency_color = [1.0, 0.4, 0.2];
    scene.material.translucency_depth = 0.15;
    // A light from behind the fractal.
    let mut back = scene.lighting.lights[0].clone();
    back.azimuth = 160.0;
    back.elevation = 15.0;
    scene.lighting.lights.push(back);
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.translucency = 0.0;
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "translucency changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_light_through_glass() {
    // Shadows of a glass bulb on a plane, tinted by the glass color and its absorption.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    for s in scene.material.gradient.iter_mut() {
        s.color = [0.2, 0.5, 1.0];
        s.transparency = 0.9;
    }
    scene.material.reflection = 1.0;
    scene.material.transmission = true;
    scene.material.absorption = 2.0;
    scene.objects.push(rmb_core::compose::SceneObject {
        shape: rmb_core::compose::Shape::Primitive(rmb_core::compose::Primitive::Plane),
        transform: rmb_core::compose::Transform { position: rmb_core::v3(0.0, 0.0, -1.1), ..Default::default() },
        ..Default::default()
    });
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut lit = scene.clone();
    lit.material.glass_shadows = true;
    let changed = cpu(&scene).iter().zip(cpu(&lit)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 20, "light through glass changes only {changed} channels");
    parity(lit);
}

#[test]
fn gpu_matches_cpu_with_mandelbulb3d_glass() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mb3d/M3Parameter/toricaleggs.m3p");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("sample not found, skipped");
        return;
    };
    let mut scene = rmb_core::io::m3p::import_binary(&bytes).expect("import").scene;
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    assert!(scene.material.transmission);
    parity(scene);
}

/// Writes a 24-bit BMP with a colorful pattern.
fn write_test_bmp(path: &std::path::Path, w: u32, h: u32) {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    for v in [size, 0, 54, 40, w, h] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    for v in [0u32, row * h, 2835, 2835, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            b.extend_from_slice(&[(255.0 * fy) as u8, (128.0 + 127.0 * (fx * 12.0).sin()) as u8, (255.0 * fx) as u8]);
        }
        b.resize(b.len() + (row - w * 3) as usize, 0);
    }
    std::fs::write(path, b).expect("write bmp");
}

#[test]
fn gpu_matches_cpu_with_background_image_options() {
    // Ambient light from the image (its 16 × 8 copy), spherical conversion, fitted borders,
    // brightness, fog on top of the image, screen coordinates, reflections that see the image.
    use rmb_core::scene::FogMode;
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rmb_bg_test.bmp");
    write_test_bmp(&path, 96, 48);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.post.display_space = true;
    scene.background.image = path.to_string_lossy().into_owned();
    scene.background.image_rotation = [10.0, 40.0, 0.0];
    scene.background.image_intensity = 1.3;
    scene.background.image_spherical = true;
    scene.background.image_fit_border = true;
    scene.background.image_fog_add = true;
    scene.background.image_screen = true;
    scene.lighting.ambient_from_background = true;
    scene.lighting.ambient = 0.8;
    scene.fog.mode = FogMode::Range;
    scene.fog.strength = 0.4;
    scene.material.reflection = 0.5;
    scene.material.reflection_bounces = 1;
    let (big, small, _) = rmb_core::render::background_maps(&scene).expect("test image loads");
    assert_eq!((big.width, big.height, small.width, small.height), (96, 48, 16, 8));
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_light_maps() {
    // Two light maps (spread and as is, world and camera relative), classic and path traced.
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rmb_light_map_test.bmp");
    write_test_bmp(&path, 64, 32);
    let image = path.to_string_lossy().into_owned();
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.lighting.lights[1].enabled = false;
    scene.lighting.light_maps = vec![
        rmb_core::scene::LightMap { image: image.clone(), rotation: [10.0, 60.0, 0.0], intensity: 0.8, occlusion: 0.7, ..Default::default() },
        rmb_core::scene::LightMap { image, camera_relative: true, spread: false, color: [1.0, 0.6, 0.3], intensity: 0.5, ..Default::default() },
    ];
    let frame = rmb_core::render::Frame::new(&scene, 48, 32);
    assert_eq!(frame.light_maps.len(), 2, "both light maps load");
    // The light maps change the image.
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut without = scene.clone();
    without.lighting.light_maps.clear();
    let changed = cpu(&scene).iter().zip(cpu(&without)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 300, "the light maps change only {changed} channels");
    parity(scene.clone());
    scene.lighting.render_mode = rmb_core::scene::RenderMode::PathTraced;
    scene.lighting.path_bounces = 2;
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_nested_boolean_groups() {
    use rmb_core::compose::{BoolOp, ObjectGroup, Primitive, SceneObject, Shape, Transform};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let obj = |p: Primitive, x: f64, z: f64, op: BoolOp, group: Option<usize>| SceneObject { shape: Shape::Primitive(p), transform: Transform { position: rmb_core::v3(x, -0.6, z), ..Default::default() }, op, smooth: 0.15, group, ..Default::default() };
    // Group 0 (smoothly cut from the bulb): a box minus group 1 (a ball smoothly joined with a
    // torus); a plain ball after the groups.
    scene.groups = vec![ObjectGroup { op: BoolOp::SmoothSubtract, smooth: 0.1, ..Default::default() }, ObjectGroup { op: BoolOp::Subtract, parent: Some(0), ..Default::default() }];
    scene.objects = vec![
        obj(Primitive::Box { size: [0.5, 0.5, 0.5], rounding: 0.05 }, 0.3, 0.3, BoolOp::Union, Some(0)),
        obj(Primitive::Sphere { radius: 0.3 }, 0.4, 0.5, BoolOp::Union, Some(1)),
        obj(Primitive::Torus { major: 0.3, minor: 0.06 }, 0.2, 0.4, BoolOp::SmoothUnion, Some(1)),
        obj(Primitive::Sphere { radius: 0.25 }, -0.8, 0.2, BoolOp::Union, None),
    ];
    let prog = Program::for_scene(&scene);
    assert_eq!(prog.compose.len(), 8, "{:?}", prog.compose);
    validate(&rmb_gpu::codegen::march_shader(&prog), "boolean groups");
    parity(scene);
}

#[test]
fn animation_frames_render_and_differ() {
    use rmb_core::animation::{Animation, AnimationPlan, Keyframe};
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let a = Scene::default();
    let mut b = a.clone();
    b.camera.position = rmb_core::v3(2.6, -0.8, 1.0);
    b.camera.look_at(rmb_core::V3::ZERO, rmb_core::v3(0.0, 0.0, 1.0));
    b.lighting.ambient = 0.6;
    let anim = Animation { keyframes: vec![Keyframe { scene: a, frames: 2, ..Default::default() }, Keyframe { scene: b, ..Default::default() }], ..Default::default() };
    let plan = AnimationPlan::new(&anim).expect("plan");
    assert_eq!(plan.frame_count(), 3);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut frames = Vec::new();
    rmb_gpu::render_animation(Some(ctx), 0..3, 48, 32, 1, 0.0, |t| plan.scene_at_time(t), &cancel, |_| {}, false, |f, frame| {
        let rgba = frame.into_rgba();
        frames.push((f, rgba));
        Ok(())
    })
    .expect("render");
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), vec![0, 1, 2]);
    let diff = |x: &[u8], y: &[u8]| x.iter().zip(y).filter(|(p, q)| p != q).count();
    assert!(diff(&frames[0].1, &frames[1].1) > 100 && diff(&frames[1].1, &frames[2].1) > 100);
}

#[test]
fn gpu_matches_cpu_with_motion_blur() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    // The camera moves sideways, turns a little and zooms during the exposure.
    let mut end = scene.camera.clone();
    end.position += end.right * 0.4;
    end.rotate_local(0.08, 0.02, 0.0);
    end.fov *= 0.9;
    scene.motion_end = Some(end);
    if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
        assert!(mean < 4.0 && big * 100 < n, "mean {mean}, {big} of {n} channels far off");
    }
}

#[test]
fn gpu_matches_cpu_with_light_scattering_in_fog() {
    use rmb_core::scene::{FogMode, Light, LightKind};
    for mode in [FogMode::Exponential, FogMode::Range] {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.fog.mode = mode;
        scene.fog.density = 0.25;
        scene.fog.strength = 0.8;
        scene.fog.curve = 4.0;
        scene.fog.scatter = 3.0;
        // A spot light behind the fractal shines through its gaps.
        let behind = scene.camera.position * -1.0;
        scene.lighting.lights.push(Light { kind: LightKind::Spot, position: behind, target: rmb_core::V3::ZERO, cone_angle: 25.0, intensity: 4.0, ..Default::default() });
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 100 < n, "{mode:?}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_matches_cpu_with_volumetric_light() {
    use rmb_core::scene::{Light, LightKind};
    // A directional light with dust, then a spot light behind the fractal and a line light
    // beside it (equiangular points, sampled light), with a little fog in front.
    for case in 0..2 {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.lighting.volumetric.steps = 8;
        if case == 0 {
            scene.lighting.lights[0].volumetric = 2.0;
            scene.lighting.lights[0].shadows = false;
            scene.lighting.volumetric.dust = 0.6;
        } else {
            let behind = scene.camera.position * -1.0;
            scene.lighting.lights.push(Light { kind: LightKind::Spot, position: behind, target: rmb_core::V3::ZERO, cone_angle: 25.0, intensity: 4.0, volumetric: 3.0, ..Default::default() });
            scene.lighting.lights.push(Light { kind: LightKind::Line, position: rmb_core::v3(1.5, -1.5, -1.0), target: rmb_core::v3(1.5, -1.5, 1.0), intensity: 2.0, volumetric: 1.0, ..Default::default() });
            scene.lighting.volumetric.forward = -0.2;
            scene.fog.density = 0.05;
            scene.fog.strength = 0.5;
        }
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 100 < n, "case {case}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

/// A planet of radius 3 around the main fractal with its sea, lit by one directional light
/// (azimuth, elevation), on black.
fn planet_scene(sun_az: f64, sun_el: f64) -> Scene {
    use rmb_core::compose::{ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
    let preset = rmb_core::planet::PlanetPreset::Earthlike;
    let mut water = Primitive::water();
    if let Primitive::Water { amplitude, wavelength, spray, .. } = &mut water {
        *amplitude = 0.004;
        *wavelength = 0.1;
        *spray = 0.0;
    }
    let mut scene = Scene {
        objects: vec![
            SceneObject {
                name: "Planet".into(),
                shape: Shape::Primitive(preset.primitive()),
                transform: Transform { scale: 3.0, ..Default::default() },
                material: ObjectMaterial { gradient: preset.gradient(), pattern: Pattern::Landscape, pattern_size: 0.02, color_scale: 1.0, repeat: false, own: true, ..Default::default() },
                ..Default::default()
            },
            SceneObject { name: "Sea".into(), shape: Shape::Primitive(water), ..Default::default() },
        ],
        ..Default::default()
    };
    scene.background.mode = rmb_core::scene::BackgroundMode::Solid;
    scene.background.top = [0.0; 3];
    scene.lighting.lights = vec![rmb_core::scene::Light { azimuth: sun_az, elevation: sun_el, camera_relative: false, intensity: 1.6, ..Default::default() }];
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.march.max_distance = 40.0;
    scene.march.max_steps = 600;
    scene
}

#[test]
fn gpu_matches_cpu_with_a_planet() {
    // The whole planet from space (terminator, rim, curved sea), then the horizon from a low
    // height with the sky and the sun low over it.
    for case in 0..2 {
        let mut scene = planet_scene(140.0, 20.0);
        if case == 0 {
            scene.camera.position = rmb_core::v3(-11.0, -6.0, 3.0);
            scene.camera.look_at(rmb_core::V3::ZERO, rmb_core::v3(0.0, 0.0, 1.0));
        } else {
            let up = rmb_core::v3(-0.6, 0.55, 0.58).normalize();
            scene.camera.position = up * 3.2;
            scene.camera.look_at(scene.camera.position + rmb_core::v3(0.0, 0.0, 1.0).cross(up).normalize() - up * 0.15, up);
        }
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 50 < n, "case {case}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_keeps_a_planet_ground_exact_close_up() {
    // A metre and a half above the ground, looking at it a few metres ahead: in world
    // coordinates f32 steps there are centimetres (the planet's radius is 3); the camera-relative
    // render keeps the finest octaves as sharp as the CPU's.
    use rmb_core::planet::{OCTAVES, PLANET_METRE, PlanetPreset, planet_height};
    let a = PlanetPreset::Earthlike.primitive().params();
    let up = (0..200)
        .map(|i| rmb_core::v3((i as f64 * 0.37).sin(), (i as f64 * 0.53).cos(), (i as f64 * 0.11).sin()).normalize())
        .find(|u| planet_height(&a, *u, OCTAVES as f64) > a[7] + 0.002)
        .expect("land");
    let mut scene = planet_scene(120.0, 35.0);
    let ground = planet_height(&a, up, OCTAVES as f64);
    scene.camera.position = up * (3.0 * (1.0 + ground + 1.5 * PLANET_METRE));
    let fwd = rmb_core::v3(0.0, 0.0, 1.0).cross(up).normalize();
    scene.camera.look_at(scene.camera.position + fwd - up * 0.6, up);
    if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
        assert!(mean < 4.0 && big * 50 < n, "mean {mean}, {big} of {n} channels far off");
    }
}

/// The planet scene with a fractal relief (a Julia set, or the Mandelbrot set).
fn fractal_planet_scene(mandelbrot: bool) -> Scene {
    let mut scene = planet_scene(120.0, 30.0);
    if let rmb_core::compose::Shape::Primitive(rmb_core::compose::Primitive::Planet { fractal, .. }) = &mut scene.objects[0].shape {
        *fractal = rmb_core::planet_relief::FractalRelief { amount: 1.5, mandelbrot, center: if mandelbrot { [-0.5, 0.0] } else { [0.0, 0.0] }, width: 0.03, ..Default::default() };
    }
    scene
}

#[test]
fn gpu_matches_cpu_with_a_fractal_planet() {
    // From space (the Julia set's plateau and ridges, the Mandelbrot continent), then two
    // metres above the plateau (the relief's near form must keep the ground exact).
    use rmb_core::planet::{OCTAVES, PLANET_METRE, planet_height};
    for case in 0..3 {
        let mut scene = fractal_planet_scene(case == 1);
        if case < 2 {
            scene.camera.position = rmb_core::v3(11.0, 3.0, 2.0);
            scene.camera.look_at(rmb_core::V3::ZERO, rmb_core::v3(0.0, 0.0, 1.0));
        } else {
            let rmb_core::compose::Shape::Primitive(p) = &scene.objects[0].shape else { unreachable!() };
            let a = p.params();
            let up = rmb_core::v3(1.0, 0.02, 0.03).normalize();
            let ground = planet_height(&a, up, OCTAVES as f64);
            scene.camera.position = up * (3.0 * (1.0 + ground + 2.0 * PLANET_METRE));
            let fwd = rmb_core::v3(0.0, 0.0, 1.0).cross(up).normalize();
            scene.camera.look_at(scene.camera.position + fwd - up * 0.4, up);
        }
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            eprintln!("case {case}: mean {mean:.2}, {big} of {n} far off");
            assert!(mean < 4.0 && big * 50 < n, "case {case}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_matches_cpu_with_plants_on_a_planet() {
    // Trees and grass seen from two metres above the land, in the middle of a cube face and
    // across the edge between two faces (both faces' lattices), with the root caches ready.
    use rmb_core::planet::{OCTAVES, PLANET_METRE, PlanetPreset, planet_height};
    let a = PlanetPreset::Earthlike.primitive().params();
    for case in 0..2 {
        let start = if case == 0 { rmb_core::v3(0.95, 0.2, 0.25) } else { rmb_core::v3(0.8, 0.8, 0.3) };
        let up = (0..400)
            .map(|i| {
                let t = i as f64 * 0.002;
                if case == 0 { start + rmb_core::v3(0.0, t.sin(), (t * 1.7).cos() * t) } else { start + rmb_core::v3(0.0, 0.0, t) }
            })
            .map(|u| u.normalize())
            .find(|u| planet_height(&a, *u, OCTAVES as f64) > a[7] + 0.002)
            .expect("land");
        let mut scene = planet_scene(120.0, 35.0);
        let mut species: Vec<rmb_core::plants::PlantSpecies> = ["Pine", "Grass tuft"].iter().map(|n| rmb_core::plants::PlantSpecies::preset(n).unwrap()).collect();
        for (s, (h, sp)) in species.iter_mut().zip([(14.0, 7.0), (0.7, 0.6)]) {
            s.height = h;
            s.spacing = sp;
            s.zones = rmb_core::plants::ALL_ZONES;
            s.max_slope = 90.0;
        }
        scene.objects[0].plants = species;
        let prog = rmb_core::fractal::Program::for_scene(&scene);
        assert!(prog.objects[0].plants.is_some());
        validate(&rmb_gpu::codegen::march_shader(&prog), "planet plants");
        let ground = planet_height(&a, up, OCTAVES as f64);
        scene.camera.position = up * (3.0 * (1.0 + ground + 2.0 * PLANET_METRE));
        // Along the ground toward the other face in the edge case.
        let along = if case == 0 { rmb_core::v3(0.0, 0.0, 1.0) } else { rmb_core::v3(0.0, 1.0, 0.0) - rmb_core::v3(1.0, 0.0, 0.0) };
        let fwd = (along - up * along.dot(up)).normalize();
        scene.camera.look_at(scene.camera.position + fwd - up * 0.3, up);
        let _ = rmb_core::fractal::Program::for_scene(&scene);
        rmb_core::plants::wait_root_caches();
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            eprintln!("case {case}: mean {mean:.2}, {big} of {n} far off");
            assert!(mean < 4.0 && big * 50 < n, "case {case}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_matches_cpu_with_flocks_on_a_planet() {
    // Large birds a dozen metres ahead of a camera two metres above the land: the boids are
    // uploaded relative to the camera, so they keep their shape (f32 steps of the planet's
    // radius would be centimetres), upright about the planet's up.
    use rmb_core::planet::{OCTAVES, PLANET_METRE, PlanetPreset, planet_height};
    let a = PlanetPreset::Earthlike.primitive().params();
    let up = (0..200)
        .map(|i| rmb_core::v3((i as f64 * 0.37).sin(), (i as f64 * 0.53).cos(), (i as f64 * 0.11).sin()).normalize())
        .find(|u| planet_height(&a, *u, OCTAVES as f64) > a[7] + 0.002)
        .expect("land");
    let mut scene = planet_scene(120.0, 35.0);
    let metre = 3.0 * PLANET_METRE;
    let ground = planet_height(&a, up, OCTAVES as f64);
    scene.camera.position = up * (3.0 * (1.0 + ground) + 2.0 * metre);
    let fwd = rmb_core::v3(0.0, 0.0, 1.0).cross(up).normalize();
    let center = scene.camera.position + fwd * (12.0 * metre) + up * (3.0 * metre);
    scene.camera.look_at(center, up);
    let mut f = rmb_core::flock::Flock::preset(rmb_core::flock::FlockKind::Birds);
    f.count = 30;
    f.size = 1.5 * metre;
    f.center = center.to_array();
    f.extent = [4.0 * metre; 3];
    f.time = 0.5;
    scene.flocks.push(f);
    assert!(rmb_core::flock::load(&scene).is_empty());
    if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
        assert!(mean < 4.0 && big * 50 < n, "mean {mean}, {big} of {n} channels far off");
    }
}

#[test]
fn gpu_matches_cpu_around_a_planet_with_weather() {
    // Space around the planet: the cloud shell and the cirrus from orbit, city lights and the
    // aurora on the night side, rain and the environment light under the clouds near the
    // ground, a lightning bolt on the ground.
    for case in 0..4 {
        let mut scene = planet_scene(0.0, 0.0);
        rmb_core::planet::space_sky(&mut scene);
        scene.sky.placement = rmb_core::sky::SunPlacement::Manual;
        let sky = &mut scene.sky;
        let up = rmb_core::v3(-0.2, -0.55, 0.81).normalize();
        match case {
            0 => {
                (sky.azimuth, sky.elevation) = (140.0, 20.0);
                sky.clouds.enabled = true;
                sky.clouds.apply_preset("Fair weather");
                sky.clouds.cirrus = 0.8;
                scene.camera.position = rmb_core::v3(-11.0, -6.0, 3.0);
                scene.camera.look_at(rmb_core::V3::ZERO, rmb_core::v3(0.0, 0.0, 1.0));
            }
            1 => {
                (sky.azimuth, sky.elevation) = (160.0, 10.0);
                scene.windows.enabled = true;
                sky.aurora.amount = 2.0;
                scene.camera.position = rmb_core::v3(5.5, 4.0, 2.5);
                scene.camera.look_at(rmb_core::V3::ZERO, rmb_core::v3(0.0, 0.0, 1.0));
            }
            _ => {
                (sky.azimuth, sky.elevation) = (30.0, 40.0);
                sky.clouds.enabled = true;
                sky.clouds.apply_preset("Overcast");
                sky.clouds.base = 3.0;
                if case == 2 {
                    sky.weather.apply_preset("Downpour");
                    sky.weather.lens_drops = 0.0;
                    sky.environment = true;
                } else {
                    sky.storm.enabled = true;
                    sky.storm.mode = rmb_core::storm::StrikeMode::Fixed;
                    sky.storm.distance = 6.0;
                }
                let ground = rmb_core::planet::planet_height(&rmb_core::planet::PlanetPreset::Earthlike.primitive().params(), up, 16.0).max(0.002);
                scene.camera.position = up * (3.0 * (1.0 + ground) + 0.002);
                let fwd = rmb_core::v3(1.0, 0.0, 0.0);
                let fwd = (fwd - up * fwd.dot(up)).normalize();
                scene.camera.look_at(scene.camera.position + fwd - up * 0.05, up);
                if case == 3 {
                    // The bolt straight ahead (its direction in the storm's frame on the ground).
                    let a = rmb_core::planet::Anchor::for_scene(&scene).unwrap();
                    scene.sky.storm.direction = fwd.dot(a.basis[1]).atan2(fwd.dot(a.basis[0])).to_degrees();
                }
            }
        }
        rmb_core::sky::sync_sun(&mut scene);
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 50 < n, "case {case}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_matches_cpu_with_glossy_reflections_and_frosted_glass() {
    for glass in [false, true] {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.material.reflection = 0.8;
        scene.material.gloss = 0.4;
        scene.material.transmission = glass;
        if glass {
            for s in &mut scene.material.gradient {
                s.transparency = 0.7;
            }
        }
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 100 < n, "glass {glass}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

#[test]
fn gpu_matches_cpu_with_shimmer_and_color_map_emission() {
    let bmp = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rmb_layer_test.bmp");
    write_test_bmp(&bmp, 64, 64);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.gradient[0].emission = 1.5;
    scene.material.shimmer = 0.8;
    scene.material.shimmer_size = 0.08;
    scene.material.shimmer_phase = 2.4;
    scene.material.color_map.image = bmp.to_string_lossy().into_owned();
    scene.material.color_map.mode = rmb_core::scene::MapMode::Triplanar;
    scene.material.color_map.scale = 3.0;
    scene.material.color_map.emission = 1.2;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut steady = scene.clone();
    steady.material.shimmer = 0.0;
    let changed = cpu(&scene).iter().zip(cpu(&steady)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 200, "the shimmer changes only {changed} channels");
    parity(scene);
}

#[test]
fn motion_blur_smears_a_camera_pan() {
    use rmb_core::animation::{Animation, AnimationPlan, Keyframe};
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let a = Scene::default();
    let mut b = a.clone();
    b.camera.position += b.camera.right * 0.6;
    let anim = Animation { keyframes: vec![Keyframe { scene: a, frames: 1, ..Default::default() }, Keyframe { scene: b, ..Default::default() }], ..Default::default() };
    let plan = AnimationPlan::new(&anim).expect("plan");
    let (w, h) = (96u32, 64u32);
    // Sum of horizontal differences: lower where the image is smeared sideways.
    let sharpness = |shutter: f64| {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut out = Vec::new();
        rmb_gpu::render_animation(Some(ctx.clone()), 0..1, w, h, 16, shutter, |t| plan.scene_at_time(t), &cancel, |_| {}, false, |_, frame| {
            let rgba = frame.into_rgba();
            out = rgba;
            Ok(())
        })
        .expect("render");
        let mut sum = 0i64;
        for y in 0..h as usize {
            for x in 1..w as usize {
                let i = (y * w as usize + x) * 4;
                sum += (out[i + 1] as i64 - out[i - 3] as i64).abs();
            }
        }
        sum
    };
    let (sharp, blurred) = (sharpness(0.0), sharpness(1.0));
    eprintln!("horizontal detail: sharp {sharp}, blurred {blurred}");
    assert!((blurred as f64) < 0.8 * sharp as f64);
}

#[test]
fn gpu_matches_cpu_with_spot_area_and_line_lights() {
    use rmb_core::scene::{GlowShape, Light, LightKind};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.lighting.lights.truncate(1);
    scene.lighting.lights[0].intensity = 0.3;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    scene.lighting.lights.push(Light { kind: LightKind::Spot, position: p(1.5, -1.5, 1.5), target: rmb_core::V3::ZERO, cone_angle: 18.0, cone_softness: 0.5, intensity: 6.0, color: [1.0, 0.7, 0.4], ..Default::default() });
    scene.lighting.lights.push(Light {
        kind: LightKind::Area,
        position: p(-1.2, -1.6, 1.4),
        target: rmb_core::V3::ZERO,
        width: 1.0,
        height: 0.6,
        intensity: 5.0,
        color: [0.4, 0.7, 1.0],
        visible: true,
        glow_intensity: 2.0,
        ..Default::default()
    });
    scene.lighting.lights.push(Light {
        kind: LightKind::Line,
        position: p(-1.5, 1.2, 1.6),
        target: p(1.5, 1.2, 1.6),
        intensity: 3.0,
        color: [0.6, 1.0, 0.6],
        visible: true,
        glow_shape: GlowShape::Ball,
        glow_size: 0.05,
        ..Default::default()
    });
    // Seen from where the area light is in view.
    scene.camera.position = p(0.3, -3.6, 2.2);
    scene.camera.look_at(p(-0.3, 0.0, 0.6), p(0.0, 0.0, 1.0));
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_emissive_colors() {
    // Self-shining colors, the light they cast (one hemisphere ray) and their glow.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Raytraced;
    scene.lighting.lights[0].intensity = 0.3;
    for (i, s) in scene.material.gradient.iter_mut().enumerate() {
        s.emission = if i % 2 == 1 { 2.0 } else { 0.0 };
    }
    scene.material.emission_light = 1.5;
    scene.material.emission_glow = 0.8;
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    for s in plain.material.gradient.iter_mut() {
        s.emission = 0.0;
    }
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "emission changes only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_composed_objects() {
    use rmb_core::compose::{BoolOp, ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
    use rmb_core::scene::{ColorStop, Fractal, Slot};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut box_frac = Fractal { slots: vec![Slot::new("Amazing Box")], max_iterations: 10, bailout: 16.0, ..Default::default() };
    box_frac.de_mode = rmb_core::scene::DeMode::Linear;
    let two = |a: [f32; 3], b: [f32; 3]| vec![ColorStop::new(0.0, a), ColorStop::new(1.0, b)];
    let mut emissive = two([0.2, 0.6, 1.0], [1.0, 0.4, 0.1]);
    emissive[0].emission = 1.5;
    scene.objects = vec![
        // A second fractal, moved, turned and shrunk, in its own colors.
        SceneObject {
            name: "Box".into(),
            shape: Shape::Fractal(Box::new(box_frac)),
            transform: Transform { position: p(1.4, 0.4, 0.2), rotation: [10.0, 25.0, 40.0], scale: 0.25, ..Default::default() },
            material: ObjectMaterial { gradient: emissive, color_scale: 0.3, ..Default::default() },
            ..Default::default()
        },
        // Checkered ground below the bulb.
        SceneObject {
            name: "Ground".into(),
            shape: Shape::Primitive(Primitive::Plane),
            transform: Transform { position: p(0.0, 0.0, -1.1), ..Default::default() },
            material: ObjectMaterial { gradient: two([0.9, 0.9, 0.85], [0.15, 0.15, 0.2]), pattern: Pattern::Checker, pattern_size: 0.5, repeat: false, ..Default::default() },
            ..Default::default()
        },
        // A sphere carved out of the bulb, a torus melted onto it, water in the back.
        SceneObject { name: "Cut".into(), op: BoolOp::Subtract, shape: Shape::Primitive(Primitive::Sphere { radius: 0.5 }), transform: Transform { position: p(0.6, -0.6, 0.6), ..Default::default() }, ..Default::default() },
        SceneObject {
            name: "Ring".into(),
            op: BoolOp::SmoothUnion,
            smooth: 0.2,
            shape: Shape::Primitive(Primitive::Torus { major: 0.9, minor: 0.08 }),
            transform: Transform { rotation: [70.0, 0.0, 30.0], ..Default::default() },
            material: ObjectMaterial { own: false, ..Default::default() },
            ..Default::default()
        },
        SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::Water { amplitude: 0.03, wavelength: 0.4, phase: 1.0, angle: 30.0, choppy: 4.0, detail: 5.0, foam: 0.4, reflect: 1.0, speed: 0.0, shore: 1.5, spray: 2.0, drop_size: 1.5, drop_variation: 0.8, medium: Default::default() }), transform: Transform { position: p(0.0, 3.0, -0.9), ..Default::default() }, ..Default::default() },
    ];
    let prog = Program::for_scene(&scene);
    assert_eq!(prog.objects.len(), 5);
    assert!(prog.missing.is_empty(), "{:?}", prog.missing);
    validate(&rmb_gpu::codegen::march_shader(&prog), "composed objects");
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.objects.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 500, "the objects change only {changed} channels");
    parity(scene);
}

/// The water medium: seen from above (refraction into it), from below (Snell's window, total
/// internal reflection) and with a light under the water.
#[test]
fn gpu_matches_cpu_under_water() {
    use rmb_core::compose::{ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
    use rmb_core::scene::ColorStop;
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let two = |a: [f32; 3], b: [f32; 3]| vec![ColorStop::new(0.0, a), ColorStop::new(1.0, b)];
    scene.objects = vec![
        SceneObject { name: "Ground".into(), shape: Shape::Primitive(Primitive::seabed()), transform: Transform { position: p(0.0, 0.0, -1.3), ..Default::default() }, material: ObjectMaterial { gradient: two([0.85, 0.8, 0.65], [0.45, 0.4, 0.3]), pattern: Pattern::Height, pattern_size: 0.5, repeat: false, ..Default::default() }, ..Default::default() },
        SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, 0.2), rotation: [4.0, -3.0, 0.0], ..Default::default() }, ..Default::default() },
    ];
    // Larger bubbles and particles, so they show at the test's size.
    if let Shape::Primitive(Primitive::Water { medium, .. }) = &mut scene.objects[1].shape {
        (medium.bubbles, medium.bubble_size, medium.particles, medium.particle_size, medium.time) = (1.0, 0.05, 1.0, 0.01, 1.3);
    }
    let prog = Program::for_scene(&scene);
    assert_eq!(prog.medium.map(|m| m.0), Some(1));
    validate(&rmb_gpu::codegen::march_shader(&prog), "water medium");
    // From above, from below and at the waterline (half above, half below).
    for (pos, at) in [(p(3.0, -3.2, 1.6), p(0.0, 0.0, -0.3)), (p(2.4, -2.6, -0.6), p(0.0, 0.0, 0.1)), (p(2.6, -2.8, 0.2), p(0.0, 0.0, 0.2))] {
        scene.camera.position = pos;
        scene.camera.look_at(at, p(0.0, 0.0, 1.0));
        parity(scene.clone());
    }
    // Wet glass just above the water: drops and their trails.
    let mut wet = scene.clone();
    if let Shape::Primitive(Primitive::Water { medium, .. }) = &mut wet.objects[1].shape {
        (medium.lens_wet, medium.lens_drops, medium.time) = (1.0, 1.0, 4.0);
    }
    wet.camera.position = p(2.6, -2.8, 0.45);
    wet.camera.look_at(p(0.0, 0.0, 0.1), p(0.0, 0.0, 1.0));
    parity(wet);
    // A point light under the water.
    let mut light = scene.lighting.lights[0].clone();
    light.kind = rmb_core::scene::LightKind::Point;
    light.position = p(1.2, -1.0, -0.8);
    scene.lighting.lights.push(light);
    parity(scene.clone());
    // Bubbles in plumes from random vents and from the ground as a source object; the ground
    // colored by its parts (sand, stones, seaweed), looking along it.
    scene.objects[0].bubble_source = true;
    scene.objects[0].material.pattern = Pattern::Seabed;
    scene.objects[0].material.gradient = rmb_core::compose::seabed_gradient();
    parity(scene.clone());
    scene.camera.position = p(1.6, -2.2, -1.05);
    scene.camera.look_at(p(0.6, -0.6, -1.4), p(0.0, 0.0, 1.0));
    parity(scene.clone());
    // L-system plants on the ground (their own colors, swaying).
    scene.objects[0].plants = rmb_core::plants::PlantSpecies::preset_names().iter().take(4).filter_map(|n| rmb_core::plants::PlantSpecies::preset(n)).collect();
    validate(&rmb_gpu::codegen::march_shader(&Program::for_scene(&scene)), "plants");
    parity(scene.clone());
    if let Shape::Primitive(Primitive::Water { medium, .. }) = &mut scene.objects[1].shape {
        (medium.bubble_source, medium.vent_spacing, medium.plume_width) = (rmb_core::compose::BubbleSource::Vents, 0.8, 0.25);
    }
    scene.camera.position = p(2.4, -2.6, -0.6);
    scene.camera.look_at(p(0.0, 0.0, 0.1), p(0.0, 0.0, 1.0));
    parity(scene);
}

/// Plants baked onto the main fractal (placed, so its own coordinates differ from the world)
/// and onto a repeated, turned sphere object, with water in the scene (the plants join before
/// it).
#[test]
fn gpu_matches_cpu_with_plant_cover() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    use rmb_core::plants::PlantSpecies;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.fractal.transform = Transform { position: p(0.1, 0.0, 0.0), rotation: [0.0, 0.0, 20.0], ..Default::default() };
    let species = |name: &str, spacing: f64, height: f64| {
        let mut s = PlantSpecies::preset(name).unwrap();
        (s.spacing, s.height, s.density, s.clumping) = (spacing, height, 0.8, 0.3);
        s
    };
    let names = PlantSpecies::preset_names();
    scene.plant_cover.species = vec![species(names[0], 0.08, 0.12), species(names[1], 0.12, 0.1)];
    scene.plant_cover.phase = 0.7;
    let mut ball = SceneObject { name: "Ball".into(), shape: Shape::Primitive(Primitive::Sphere { radius: 0.35 }), transform: Transform { position: p(0.0, -1.6, 0.3), rotation: [30.0, 0.0, 10.0], ..Default::default() }, repeat: [0.0, 0.0, 1.2], repeat_limit: [0, 0, 1], ..Default::default() };
    ball.cover.species = vec![species(names[2], 0.06, 0.1)];
    scene.objects = vec![ball, SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.0), ..Default::default() }, ..Default::default() }];
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let prog = Program::for_scene(&scene);
    assert_eq!(prog.covers.iter().map(|c| c.host).collect::<Vec<_>>(), vec![0, 1]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "plant cover");
    scene.camera.position = p(1.6, -2.9, 1.0);
    scene.camera.look_at(p(0.0, -0.6, 0.1), p(0.0, 0.0, 1.0));
    parity(scene.clone());
    // Level of detail: thin branches left out the same way.
    let mut lod = scene.clone();
    lod.march.plant_detail = 0.5;
    parity(lod);
    // Close to the bulb's plants.
    scene.camera.position = p(0.9, -0.9, 0.9);
    scene.camera.look_at(p(0.2, -0.2, 0.3), p(0.0, 0.0, 1.0));
    parity(scene);
}

/// Plants drawn from library models (leaf cards with transparency, textured trunks, an
/// untextured rock) on a seabed in the air and baked onto the main fractal.
#[test]
fn gpu_matches_cpu_with_model_plants() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    use rmb_core::plants::PlantSpecies;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let model = |name: &str, spacing: f64, height: f64| {
        let mut s = PlantSpecies::model_preset(name).unwrap();
        (s.spacing, s.height, s.density) = (spacing, height, 0.6);
        s
    };
    let mut ground = SceneObject { name: "Ground".into(), shape: Shape::Primitive(Primitive::seabed()), transform: Transform { position: p(0.0, 0.0, -1.3), ..Default::default() }, ..Default::default() };
    ground.plants = vec![model("Grass 1", 0.12, 0.15), model("Bush 1", 0.6, 0.35), model("Palm straight", 1.5, 1.2), model("Rock 2", 0.9, 0.2)];
    scene.objects = vec![ground];
    scene.plant_cover.species = vec![model("Fern", 0.1, 0.12)];
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let prog = Program::for_scene(&scene);
    assert!(prog.mesh_plants);
    validate(&rmb_gpu::codegen::march_shader(&prog), "model plants");
    scene.camera.position = p(2.2, -2.4, -0.4);
    scene.camera.look_at(p(0.0, 0.0, -0.9), p(0.0, 0.0, 1.0));
    parity(scene.clone());
    // Close to the cards and the bulb's ferns.
    scene.camera.position = p(0.9, -1.0, -0.95);
    scene.camera.look_at(p(0.3, -0.3, -1.1), p(0.0, 0.0, 1.0));
    parity(scene.clone());
    // Far plants: the coarse volumes with the model's colors (without the grass, whose
    // single-sample noise dominates the difference).
    scene.objects[0].plants.remove(0);
    scene.march.plant_far = 40.0;
    scene.camera.position = p(5.0, -6.0, 1.0);
    scene.camera.look_at(p(0.0, 0.0, -1.0), p(0.0, 0.0, 1.0));
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_placed_fractal_repeated_objects_and_new_primitives() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    // The bulb moved, turned and stretched.
    scene.fractal.transform = Transform { position: p(0.2, -0.1, 0.15), rotation: [20.0, -15.0, 35.0], scale: 0.8, stretch: [1.0, 1.3, 1.0] };
    // A floor of capsules (endless along x, three on each side along y) and the other new
    // shapes in a row.
    scene.objects = vec![
        SceneObject {
            name: "Capsules".into(),
            shape: Shape::Primitive(Primitive::Capsule { radius: 0.1, height: 0.5 }),
            transform: Transform { position: p(0.0, 0.0, -1.2), rotation: [90.0, 0.0, 0.0], ..Default::default() },
            repeat: [0.35, 0.0, 0.35],
            repeat_limit: [0, 0, 3],
            ..Default::default()
        },
        SceneObject { name: "Cone".into(), shape: Shape::Primitive(Primitive::Cone { bottom: 0.25, top: 0.05, height: 0.5 }), transform: Transform { position: p(1.2, -0.6, 0.0), ..Default::default() }, ..Default::default() },
        SceneObject { name: "Hex".into(), shape: Shape::Primitive(Primitive::HexPrism { radius: 0.2, height: 0.4 }), transform: Transform { position: p(1.2, 0.2, 0.4), rotation: [0.0, 30.0, 0.0], ..Default::default() }, ..Default::default() },
        SceneObject { name: "Tri".into(), shape: Shape::Primitive(Primitive::TriPrism { side: 0.4, height: 0.3 }), transform: Transform { position: p(-1.1, -0.8, 0.5), ..Default::default() }, ..Default::default() },
    ];
    let prog = Program::for_scene(&scene);
    assert!(prog.main_transform.is_some());
    validate(&rmb_gpu::codegen::march_shader(&prog), "placed fractal and repeated objects");
    parity(scene.clone());
    // Deep zoom on the placed fractal.
    scene.objects.clear();
    let mut deep = deep_zoom(scene, 1e6);
    deep.march.precision = rmb_core::scene::Precision::Double;
    parity(deep);
}

#[test]
fn gpu_matches_cpu_with_texture_layers() {
    use rmb_core::compose::{ObjectMaterial, Primitive, SceneObject, Shape, Transform};
    use rmb_core::texture::{BlendMode, Mapping, Target, TextureLayer};
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rmb_layer_test.bmp");
    write_test_bmp(&path, 64, 64);
    let img = path.to_string_lossy().into_owned();
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.emission_glow = 0.5;
    scene.material.layers = vec![
        // The image multiplied over the gradient, projected three ways.
        TextureLayer { image: img.clone(), blend: BlendMode::Multiply, scale: 1.5, rotation: [0.0, 20.0, 10.0], ..Default::default() },
        // A solid color painted through the image as a mask.
        TextureLayer { color: [0.1, 0.8, 0.3], mask: img.clone(), mask_contrast: 3.0, opacity: 0.8, scale: 0.7, ..Default::default() },
        // Relief from the image.
        TextureLayer { image: img.clone(), target: Target::Bump, strength: 6.0, scale: 2.0, ..Default::default() },
        // Glow where the mask is bright.
        TextureLayer { target: Target::Emission, mask: img.clone(), mask_invert: true, mask_contrast: 4.0, strength: 1.5, mapping: Mapping::Spherical, scale: 3.0, ..Default::default() },
    ];
    scene.objects = vec![SceneObject {
        name: "Ground".into(),
        shape: Shape::Primitive(Primitive::Plane),
        transform: Transform { position: rmb_core::v3(0.0, 0.0, -1.1), rotation: [0.0, 0.0, 35.0], ..Default::default() },
        material: ObjectMaterial {
            layers: vec![TextureLayer { image: img.clone(), mapping: Mapping::PlanarXY, blend: BlendMode::Overlay, scale: 0.5, ..Default::default() }],
            ..Default::default()
        },
        ..Default::default()
    }];
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.layers.clear();
    plain.objects[0].material.layers.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 500, "the layers change only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_mixed_materials() {
    use rmb_core::compose::{ObjectMaterial, Primitive, SceneObject, Shape, Transform};
    use rmb_core::texture::{BlendMode, MaskKind, Target, TextureLayer};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.reflection = 0.6;
    scene.material.gloss = 0.05;
    let mat = |kind: MaskKind| TextureLayer { target: Target::Material, mask_kind: kind, ..Default::default() };
    scene.material.layers = vec![
        // Dull rust patches (warped noise) that blur the reflections.
        TextureLayer { color: [0.5, 0.2, 0.06], shine: 0.1, roughness: 0.9, mask_scale: 0.3, mask_level: 0.45, mask_warp: 0.6, ..mat(MaskKind::Noise) },
        // Darker color in the hollows.
        TextureLayer { color: [0.1, 0.05, 0.3], blend: BlendMode::Multiply, mask_kind: MaskKind::Crevices, mask_scale: 0.15, mask_level: 0.5, mask_softness: 0.5, ..Default::default() },
        // Hot ridges.
        TextureLayer { temperature: 1100.0, mask_scale: 0.1, mask_level: 0.4, mask_softness: 0.6, ..mat(MaskKind::Edges) },
        // Relief only in the upper half.
        TextureLayer { target: Target::Bump, strength: 3.0, scale: 3.0, mask_kind: MaskKind::Height, mask_scale: 1.0, mask_level: 0.5, mask_softness: 0.0, ..Default::default() },
    ];
    scene.objects = vec![SceneObject {
        name: "Ground".into(),
        shape: Shape::Primitive(Primitive::Plane),
        transform: Transform { position: rmb_core::v3(0.0, 0.0, -1.1), rotation: [0.0, 0.0, 30.0], ..Default::default() },
        material: ObjectMaterial {
            layers: vec![
                TextureLayer { color: [0.2, 0.6, 0.9], glow: 0.5, mask_scale: 0.4, mask_level: 0.3, mask_softness: 0.3, ..mat(MaskKind::Value) },
                TextureLayer { color: [0.9, 0.9, 0.2], mask_kind: MaskKind::Facing, mask_dir: [1.0, 0.0, 1.0], mask_level: 0.6, mask_invert: true, ..Default::default() },
            ],
            ..Default::default()
        },
        ..Default::default()
    }];
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.layers.clear();
    plain.objects[0].material.layers.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 500, "the layers change only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_aging_layers() {
    use rmb_core::texture::{Aging, MaskKind, TextureLayer};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.material.reflection = 0.5;
    // Moss (crevices, facing, noise), worn edges (edge probes), snow, and a mix that needs
    // both probes.
    scene.material.layers = vec![
        Aging::Moss.layer(),
        Aging::WornEdges.layer(),
        TextureLayer { mask_level: 0.6, ..Aging::Snow.layer() },
        TextureLayer { mix: [0.5, -0.3, 0.6, 0.4], mask_warp: 0.5, mask_dir: [1.0, 0.0, 0.5], color: [0.8, 0.1, 0.6], glow: 0.4, ..Aging::Frost.layer() },
    ];
    assert!(scene.material.layers.iter().all(|l| l.mask_kind == MaskKind::Mix));
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.material.layers.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 500, "the layers change only {changed} channels");
    parity(scene);
}

#[test]
fn gpu_matches_cpu_with_alpha_normal_specular_and_roughness_layers() {
    use rmb_core::compose::{ObjectMaterial, Primitive, SceneObject, Shape, Transform};
    use rmb_core::texture::{Mapping, Target, TextureLayer};
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    // Red dots on a transparent background, and a wavy normal map.
    let (w, h) = (64u32, 64u32);
    let dots: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = ((i % w) as f64 / 8.0, (i / w) as f64 / 8.0);
            let inside = (x - x.floor() - 0.5).powi(2) + (y - y.floor() - 0.5).powi(2) < 0.1;
            [230, 40, 30, if inside { 255 } else { 0 }]
        })
        .collect();
    let normals: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = ((i % w) as f64 / w as f64, (i / w) as f64 / h as f64);
            let (nx, ny) = (0.6 * (x * 12.0).sin(), 0.6 * (y * 9.0).cos());
            let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
            [((nx * 0.5 + 0.5) * 255.0) as u8, ((ny * 0.5 + 0.5) * 255.0) as u8, ((nz * 0.5 + 0.5) * 255.0) as u8, 255]
        })
        .collect();
    let (dots_path, normal_path) = (dir.join("rmb_alpha_dots.png"), dir.join("rmb_normals.png"));
    rmb_core::io::image::write_png(&dots_path, w, h, &dots, None).expect("write");
    rmb_core::io::image::write_png(&normal_path, w, h, &normals, None).expect("write");
    let (dots_img, normal_img) = (dots_path.to_string_lossy().into_owned(), normal_path.to_string_lossy().into_owned());
    let bmp = dir.join("rmb_layer_test.bmp");
    write_test_bmp(&bmp, 64, 64);
    let gray = bmp.to_string_lossy().into_owned();
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.lighting.roughness = 1.0;
    scene.material.layers = vec![
        TextureLayer { image: dots_img.clone(), scale: 2.0, ..Default::default() },
        TextureLayer { image: normal_img.clone(), target: Target::Normal, strength: 1.5, scale: 1.5, ..Default::default() },
        TextureLayer { image: gray.clone(), target: Target::Specular, scale: 0.8, ..Default::default() },
        TextureLayer { image: gray.clone(), target: Target::Roughness, opacity: 0.7, scale: 1.2, rotation: [0.0, 0.0, 30.0], ..Default::default() },
    ];
    // A ground with the normal map in planar and the dots in world space.
    scene.objects = vec![SceneObject {
        name: "Ground".into(),
        shape: Shape::Primitive(Primitive::Plane),
        transform: Transform { position: rmb_core::v3(0.0, 0.0, -1.1), rotation: [0.0, 0.0, 25.0], ..Default::default() },
        material: ObjectMaterial {
            layers: vec![
                TextureLayer { image: normal_img, target: Target::Normal, mapping: Mapping::PlanarXY, scale: 0.5, ..Default::default() },
                TextureLayer { image: dots_img, mapping: Mapping::PlanarXY, space: rmb_core::texture::Space::World, ..Default::default() },
            ],
            ..Default::default()
        },
        ..Default::default()
    }];
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut no_alpha = scene.clone();
    no_alpha.material.layers[0].use_alpha = false;
    let changed = cpu(&scene).iter().zip(cpu(&no_alpha)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 300, "the alpha channel changes only {changed} channels");
    parity(scene);
}

/// Writes a torus as OBJ + MTL with two colored halves (materials "warm" and "cool"), texture
/// coordinates and a striped image `stripes.png` next to it.
fn write_test_obj(dir: &std::path::Path) -> std::path::PathBuf {
    use std::fmt::Write;
    std::fs::create_dir_all(dir).expect("test dir");
    std::fs::write(dir.join("t.mtl"), "newmtl warm\nKd 0.9 0.4 0.1\nnewmtl cool\nKd 0.1 0.5 0.9\n").expect("mtl");
    let (n, m) = (48usize, 16usize);
    let mut s = String::from("mtllib t.mtl\n");
    for i in 0..n {
        for j in 0..m {
            let (a, b) = (i as f64 / n as f64 * std::f64::consts::TAU, j as f64 / m as f64 * std::f64::consts::TAU);
            let r = 1.0 + 0.35 * b.cos();
            let _ = writeln!(s, "v {} {} {}", r * a.cos(), 0.35 * b.sin(), r * a.sin());
            let _ = writeln!(s, "vt {} {}", i as f64 / n as f64 * 3.0, j as f64 / m as f64);
        }
    }
    for half in [0, 1] {
        let _ = writeln!(s, "usemtl {}", if half == 0 { "warm" } else { "cool" });
        for i in (half * n / 2)..((half + 1) * n / 2) {
            for j in 0..m {
                let v = |i: usize, j: usize| (i % n) * m + (j % m) + 1;
                let _ = writeln!(s, "f {0}/{0} {1}/{1} {2}/{2}", v(i, j), v(i + 1, j), v(i + 1, j + 1));
                let _ = writeln!(s, "f {0}/{0} {1}/{1} {2}/{2}", v(i, j), v(i + 1, j + 1), v(i, j + 1));
            }
        }
    }
    let img = image::RgbImage::from_fn(16, 8, |x, y| if (x / 2 + y / 2) % 2 == 0 { image::Rgb([250, 240, 40]) } else { image::Rgb([30, 90, 200]) });
    img.save(dir.join("stripes.png")).expect("png");
    let p = dir.join("torus.obj");
    std::fs::write(&p, s).expect("obj");
    p
}

#[test]
fn gpu_matches_cpu_with_a_3d_model() {
    use rmb_core::compose::{BoolOp, ModelRef, ObjectMaterial, Pattern, SceneObject, Shape, Transform};
    let path = write_test_obj(&std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rmb_model_test"));
    let model = ModelRef { path: path.to_string_lossy().into_owned(), options: rmb_core::mesh::ModelOptions { resolution: 64, ..Default::default() }, ..Default::default() };
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.objects = vec![
        // The colored ring around the bulb, tilted.
        SceneObject {
            name: "Ring".into(),
            shape: Shape::Model(model.clone()),
            transform: Transform { rotation: [60.0, 10.0, 30.0], scale: 1.8, stretch: [1.3, 0.8, 1.0], ..Default::default() },
            material: ObjectMaterial { pattern: Pattern::Model, ..Default::default() },
            ..Default::default()
        },
        // The same model cuts into the bulb from the side, smoothly.
        SceneObject { name: "Cut".into(), op: BoolOp::SmoothSubtract, smooth: 0.1, shape: Shape::Model(model), transform: Transform { position: rmb_core::v3(0.9, -0.5, 0.3), scale: 0.35, ..Default::default() }, ..Default::default() },
    ];
    // The cool half gets a striped texture, the warm one a new color.
    if let Shape::Model(m) = &mut scene.objects[0].shape {
        m.materials = vec![
            rmb_core::mesh::MaterialOverride { name: "cool".into(), texture: Some("stripes.png".into()), ..Default::default() },
            rmb_core::mesh::MaterialOverride { name: "warm".into(), color: Some([0.8, 0.05, 0.3]), bump: "stripes.png".into(), bump_strength: 3.0, specular: "stripes.png".into(), ..Default::default() },
        ];
    }
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let prog = Program::for_scene(&scene);
    assert!(matches!(&prog.objects[0].shape, rmb_core::fractal::ObjectShape::Model(Some(m)) if m.look.colored && m.look.maps && m.look.textures.len() == 1));
    validate(&rmb_gpu::codegen::march_shader(&prog), "3D model");
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.objects.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 500, "the model changes only {changed} channels");
    parity(scene.clone());
    let before = cpu(&scene);
    // A normal map on the cool half (the stripes as normals), the warm half glowing.
    if let Shape::Model(m) = &mut scene.objects[0].shape {
        m.materials[0].normal = "stripes.png".into();
        m.materials[0].normal_strength = 2.0;
        m.materials[1].emission = Some([1.5, 0.6, 0.1]);
    }
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let changed = cpu(&scene).iter().zip(&before).filter(|(a, b)| (**a as i32 - **b as i32).abs() > 8).count();
    assert!(changed > 200, "normal map and emission change only {changed} channels");
    parity(scene);
}

/// Renders with the formula parameters and the uniform settings baked into the shader (final
/// renders) look the same as the preview's, which reads them from buffers.
#[test]
fn baked_settings_render_like_the_preview() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mb3d/M3Parameter");
    let names = ["AboxShapes-Misty", "Dainbramage - Hydra", "6 AM - Torii temple", "MarkJayBee - Curvichrome", "toricaleggs"];
    let (w, h) = (96, 64);
    for name in names {
        let path = dir.join(format!("{name}.m3p"));
        let Ok(scene) = rmb_core::io::load(&path) else {
            eprintln!("{name}: not found, skipped");
            continue;
        };
        let mut r = rmb_gpu::GpuRenderer::new(ctx.clone());
        r.set_scene(&scene, w, h, false);
        r.wait_for_pipeline().expect("pipeline");
        while r.samples() < 1 {
            r.work(std::time::Duration::from_secs(10), 1);
        }
        let preview = r.read_rgba8().expect("read back");
        let baked = rmb_gpu::render_blocking(ctx.clone(), &scene, w, h, 1, |_| true).expect("gpu render");
        let diff: Vec<i32> = preview.iter().zip(&baked).map(|(a, b)| (*a as i32 - *b as i32).abs()).collect();
        let mean = diff.iter().sum::<i32>() as f64 / diff.len() as f64;
        let big = diff.iter().filter(|d| **d > 40).count();
        eprintln!("{name}: mean difference {mean:.3}, {big} channels off by more than 40");
        assert!(mean < 1.0 && big * 200 < diff.len(), "{name}: mean {mean}, {big} far off");
    }
}

/// A resting preview switches to the baked shader and keeps accumulating the same image.
#[test]
fn resting_preview_continues_with_the_baked_shader() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let scene = Scene::default();
    let (w, h) = (96, 64);
    // With the baked shader taking over (rest) or the buffer shader only, `min` samples at least.
    let render = |rest: bool, min: u32| {
        let mut r = rmb_gpu::GpuRenderer::new(ctx.clone());
        r.set_rest_baking(rest.then_some(std::time::Duration::ZERO));
        r.set_scene(&scene, w, h, false);
        r.wait_for_pipeline().expect("pipeline");
        let start = std::time::Instant::now();
        // Passes until the baked shader took over (or a timeout), then 4 more.
        while rest && !r.rest_baked() && start.elapsed().as_secs() < 60 {
            r.work(std::time::Duration::from_millis(5), u32::MAX);
        }
        assert_eq!(r.rest_baked(), rest, "baked shader in use");
        let target = (r.samples() + 4).max(min);
        while r.samples() < target {
            r.work(std::time::Duration::from_secs(10), target);
        }
        (r.read_rgba8().expect("read back"), r.samples())
    };
    let (baked, n) = render(true, 0);
    assert!(n >= 5, "accumulation went on ({n} samples)");
    let (plain, _) = render(false, n);
    let mean = baked.iter().zip(&plain).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64 / baked.len() as f64;
    eprintln!("mean difference {mean:.3} after {n} samples");
    assert!(mean < 1.0, "mean difference {mean}");
}

#[test]
fn gpu_matches_cpu_with_fractal_haze() {
    use rmb_core::scene::HazeShape;
    for (shape, gradient) in [(HazeShape::Distance, false), (HazeShape::Distance, true), (HazeShape::Iterations, true)] {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        // The bulb's iteration counts only climb right at the surface: a thicker haze.
        scene.fog.haze = if shape == HazeShape::Iterations { 40.0 } else { 4.0 };
        scene.fog.haze_shape = shape;
        scene.fog.haze_size = 0.06;
        scene.fog.haze_start = 0.0;
        scene.fog.haze_glow = 1.5;
        scene.fog.haze_gradient = gradient;
        // The haze must change the image.
        let mut plain = scene.clone();
        plain.fog.haze = 0.0;
        let w = (48, 32);
        if let Ok(ctx) = rmb_gpu::GpuContext::new_headless() {
            let a = rmb_gpu::render_blocking(ctx.clone(), &scene, w.0, w.1, 1, |_| true).expect("gpu render");
            let b = rmb_gpu::render_blocking(ctx, &plain, w.0, w.1, 1, |_| true).expect("gpu render");
            let diff = a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / a.len() as f64;
            eprintln!("{shape:?} gradient {gradient}: haze changes the image by {diff:.2}");
            assert!(diff > 2.0, "{shape:?}: the haze must change the image (mean difference {diff})");
        }
        if let Some((mean, big, n)) = gpu_cpu_difference(scene) {
            assert!(mean < 4.0 && big * 100 < n, "{shape:?} gradient {gradient}: mean {mean}, {big} of {n} channels far off");
        }
    }
}

/// Chromatic aberration, white balance and split toning look the same in the GPU display pass
/// and in the CPU post processing of exports.
#[test]
fn display_matches_cpu_with_chromatic_aberration_and_grading() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = &mut scene.post;
    p.chromatic = 1.5;
    p.temperature = 0.4;
    p.tint = -0.3;
    p.shadow_amount = 0.6;
    p.highlight_amount = 0.5;
    let (w, h) = (96, 64);
    let shown = rmb_gpu::render_blocking(ctx.clone(), &scene, w, h, 1, |_| true).expect("gpu render");
    let mut img = rmb_gpu::render_blocking_hdr(ctx.clone(), &scene, w, h, 1, |_| true).expect("gpu render");
    rmb_core::render::chromatic_aberration(&mut img.color, w, h, scene.post.chromatic);
    let mine = img.to_rgba8(&scene.post);
    let worst = shown.iter().zip(&mine).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
    assert!(worst <= 2, "display differs by {worst}");
    // The effects change the image.
    let mut plain = scene.clone();
    plain.post = rmb_core::scene::Post::default();
    let base = rmb_gpu::render_blocking(ctx, &plain, w, h, 1, |_| true).expect("gpu render");
    let diff = shown.iter().zip(&base).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() as f64 / shown.len() as f64;
    assert!(diff > 3.0, "mean change {diff}");
}

/// Mandelbulber's per-slot settings (iteration range, weight, add C, bailout check), the
/// minimum iterations and the constant factor: valid shaders (also in double-float) and the
/// GPU matches the CPU.
#[test]
fn gpu_matches_cpu_with_mandelbulber_slot_settings() {
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let f = &mut scene.fractal;
    f.slots = vec![Slot::new("Mandelbulb"), Slot::new("Mandelbulb"), Slot::new("Rotate")];
    f.slots[0].stop = Some(2);
    f.slots[1].start = 1;
    f.slots[1].weight = 0.7;
    f.slots[1].add_c = false;
    f.slots[2].check_bailout = false;
    f.min_iterations = 2;
    f.c_factor = [1.1, 1.0, 0.9];
    f.max_iterations = 10;
    let mut prog = Program::for_scene(&scene);
    assert!(prog.slot_extras());
    validate(&rmb_gpu::codegen::march_shader(&prog), "slot settings");
    prog.deep = Some([0.1, -0.2, 0.3]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "slot settings (deep)");
    // The settings change the fractal.
    let mut plain = scene.clone();
    for s in &mut plain.fractal.slots {
        let formula = s.formula.clone();
        *s = Slot::new(&formula);
    }
    plain.fractal.min_iterations = 0;
    plain.fractal.c_factor = [1.0; 3];
    if let Ok(ctx) = rmb_gpu::GpuContext::new_headless() {
        let a = rmb_gpu::render_blocking(ctx.clone(), &scene, 48, 32, 1, |_| true).expect("gpu render");
        let b = rmb_gpu::render_blocking(ctx, &plain, 48, 32, 1, |_| true).expect("gpu render");
        let diff = a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / a.len() as f64;
        assert!(diff > 2.0, "settings change the image ({diff})");
    }
    parity(scene);
}

/// Object fractals with their own 4D rotation and per-slot settings (also in the second chain
/// of a DE combination): valid shader, and the GPU matches the CPU.
#[test]
fn gpu_matches_cpu_with_object_4d_rotation_and_slot_settings() {
    use rmb_core::compose::{SceneObject, Shape, Transform};
    use rmb_core::scene::{CombineMode, DeCombine, Fractal};
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut quat = Fractal { slots: vec![Slot::new("Quaternion")], julia: true, julia_c: [-0.2, 0.6, 0.2, 0.1], rotation_4d: [25.0, 10.0, -15.0], ..Default::default() };
    quat.max_iterations = 10;
    let mut extras = Fractal { slots: vec![Slot::new("Mandelbulb"), Slot::new("Mandelbulb"), Slot::new("Amazing Box")], bailout: 16.0, ..Default::default() };
    extras.slots[0].stop = Some(2);
    extras.slots[1].start = 1;
    extras.slots[1].weight = 0.7;
    extras.slots[1].add_c = false;
    extras.slots[0].check_bailout = false;
    extras.min_iterations = 2;
    extras.c_factor = [1.1, 1.0, 0.9];
    extras.max_iterations = 10;
    extras.combine = Some(DeCombine { mode: CombineMode::Smooth, start: 2, smooth: 0.2, ..Default::default() });
    scene.objects = vec![
        SceneObject { name: "4D".into(), shape: Shape::Fractal(Box::new(quat)), transform: Transform { position: p(1.2, -0.5, 0.3), scale: 0.35, ..Default::default() }, ..Default::default() },
        SceneObject { name: "Slots".into(), shape: Shape::Fractal(Box::new(extras)), transform: Transform { position: p(-1.0, -0.8, 0.5), scale: 0.35, ..Default::default() }, ..Default::default() },
    ];
    let prog = Program::for_scene(&scene);
    let fr = |j: usize| match &prog.objects[j].shape {
        rmb_core::fractal::ObjectShape::Fractal(f) => f,
        _ => panic!("fractal objects"),
    };
    assert!(fr(0).rotation_4d.is_some() && fr(1).slot_extras() && fr(1).part2.is_some());
    validate(&rmb_gpu::codegen::march_shader(&prog), "object 4D rotation and slot settings");
    // The settings change the objects.
    let mut plain = scene.clone();
    for o in &mut plain.objects {
        let Shape::Fractal(f) = &mut o.shape else { continue };
        f.rotation_4d = [0.0; 3];
        f.min_iterations = 0;
        f.c_factor = [1.0; 3];
        for s in &mut f.slots {
            *s = Slot::new(&s.formula.clone());
        }
    }
    if let Ok(ctx) = rmb_gpu::GpuContext::new_headless() {
        let a = rmb_gpu::render_blocking(ctx.clone(), &scene, 48, 32, 1, |_| true).expect("gpu render");
        let b = rmb_gpu::render_blocking(ctx, &plain, 48, 32, 1, |_| true).expect("gpu render");
        let diff = a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / a.len() as f64;
        assert!(diff > 1.0, "settings change the image ({diff})");
    }
    parity(scene);
}

/// A renderer that switched scenes renders the second one like a fresh renderer (no colors,
/// parameters or buffers left over from the first).
#[test]
fn switching_scenes_leaves_nothing_behind() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let render = |r: &mut rmb_gpu::GpuRenderer, s: &Scene| {
        r.set_scene(s, 96, 54, false);
        r.wait_for_pipeline().expect("pipeline");
        while r.samples() < 2 {
            r.work(std::time::Duration::from_secs(5), 2);
        }
        r.read_rgba8().expect("read back")
    };
    for seed in 0..4u64 {
        let a = rmb_core::explore::random_framed(rmb_core::explore::RandomKind::Any, seed * 2, 4);
        let b = rmb_core::explore::random_framed(rmb_core::explore::RandomKind::Any, seed * 2 + 1, 4);
        let mut shared = rmb_gpu::GpuRenderer::new(ctx.clone());
        render(&mut shared, &a);
        let after = render(&mut shared, &b);
        let fresh = render(&mut rmb_gpu::GpuRenderer::new(ctx.clone()), &b);
        let baked = rmb_gpu::render_blocking(ctx.clone(), &b, 96, 54, 2, |_| true).expect("baked");
        let mb = baked.iter().zip(&fresh).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / baked.len() as f64;
        eprintln!("seed {seed}: baked vs preview {mb:.3}");
        let mean = after.iter().zip(&fresh).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / after.len() as f64;
        eprintln!("seed {seed}: mean difference {mean:.3}");
        assert!(mean < 0.5, "seed {seed}: {mean}");
    }
}

#[test]
fn gpu_matches_cpu_with_projections_and_stereo() {
    use rmb_core::scene::{Projection, StereoMode};
    let cases = [
        (Projection::Fisheye, StereoMode::Off),
        (Projection::FisheyeCircle, StereoMode::SideBySide),
        (Projection::Panorama, StereoMode::OverUnder),
        (Projection::HalfPanorama, StereoMode::Off),
        (Projection::Perspective, StereoMode::Anaglyph),
    ];
    for (projection, stereo) in cases {
        let mut scene = Scene::default();
        scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
        scene.view.projection = projection;
        scene.view.fisheye_fov = 220.0;
        scene.view.stereo = stereo;
        scene.view.convergence = 2.5;
        scene.view.eye_ratio = 0.05;
        eprintln!("{projection:?} {stereo:?}");
        parity(scene);
    }
}

#[test]
fn mesh_export_distances_match_on_gpu_and_cpu() {
    use rmb_core::mesh_export::{CpuField, Field, Grid, MeshSettings};
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let scene = Scene::default();
    let grid = Grid::new(&MeshSettings { resolution: 48, ..MeshSettings::default() });
    let mut gpu = rmb_gpu::GridField::new(ctx, &scene, grid).expect("grid shader");
    let prog = rmb_core::Program::for_scene(&scene);
    let mut cpu = CpuField { prog: &prog };
    let n = grid.n[0] * grid.n[1];
    let (mut a, mut b) = (vec![0f32; n], vec![0f32; n]);
    for z in [0, grid.n[2] / 3, grid.n[2] / 2] {
        gpu.slice(&grid, z, &mut a).unwrap();
        cpu.slice(&grid, z, &mut b).unwrap();
        // Within a few percent of a cell near the surface, a little relative error farther out.
        let off = a.iter().zip(&b).filter(|(g, c)| (*g - *c).abs() > 0.05 * grid.step as f32 + 1e-3 * c.abs()).count();
        assert!(off * 100 <= n, "slice {z}: {off} of {n} distances differ");
    }
}

#[test]
fn mesh_export_rects_and_sparse_sampling_match_on_the_gpu() {
    use rmb_core::math::v3;
    use rmb_core::mesh_export::{Field, Grid, MeshSettings, SparseField, sparse_trust, surface_nets};
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let scene = Scene::default();
    let s = MeshSettings { min: v3(-3.0, -3.0, -3.0), max: v3(3.0, 3.0, 3.0), resolution: 128, ..MeshSettings::default() };
    let grid = Grid::new(&s);
    let mut gpu = rmb_gpu::GridField::new(ctx, &scene, grid).expect("grid shader");
    let [nx, ny, nz] = grid.n;
    // Rectangles give exactly the values of whole slices and leave the rest alone.
    let rects = [[0, 0, 5, 3], [7, 2, 20, 9], [30, 30, nx - 30, ny - 30]];
    let (mut a, mut b) = (vec![0f32; nx * ny], vec![0f32; nx * ny]);
    for z in [0, nz / 2] {
        gpu.slice(&grid, z, &mut a).unwrap();
        b.fill(-1.0);
        gpu.rects(&grid, z, &rects, &mut b).unwrap();
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            let (px, py) = (i % nx, i / nx);
            let inside = rects.iter().any(|r| px >= r[0] && px < r[0] + r[2] && py >= r[1] && py < r[1] + r[3]);
            assert_eq!(if inside { *x } else { -1.0 }, *y, "slice {z} at {px}, {py}");
        }
    }
    // Sparse sampling on the GPU gives the dense mesh.
    let prog = rmb_core::Program::for_scene(&scene);
    let iso = (s.thickness * grid.step) as f32;
    let dense = surface_nets(&mut gpu, &grid, iso, &mut |_| true).unwrap();
    let mut sparse = SparseField::new(&mut gpu, &prog, iso as f64, sparse_trust(&scene));
    let mesh = surface_nets(&mut sparse, &grid, iso, &mut |_| true).expect("no fallback");
    eprintln!("sampled {:.2} of the grid", sparse.share());
    assert!(sparse.share() < 0.6);
    assert_eq!(mesh.positions, dense.positions);
    assert_eq!(mesh.triangles, dense.triangles);
}

#[test]
fn tiled_render_equals_the_whole_image() {
    let Ok(ctx) = rmb_gpu::GpuContext::new_headless() else {
        eprintln!("no GPU, skipped");
        return;
    };
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.post.denoise = false;
    // Side by side stereo: the eyes depend on the position in the full image.
    scene.view.stereo = rmb_core::scene::StereoMode::SideBySide;
    scene.view.convergence = 2.5;
    let (w, h) = (150, 70);
    let whole = rmb_gpu::render_blocking_hdr(ctx.clone(), &scene, w, h, 2, |_| true).expect("render");
    let (tiled, _) = rmb_gpu::render_tiled_hdr(ctx.clone(), &scene, w, h, 2, 64, true, |_| true).expect("tiled render");
    let diff = whole.color.iter().zip(&tiled.color).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-4, "largest difference {diff}");
    let dz = whole.depth.iter().zip(&tiled.depth).filter(|(a, b)| a.is_finite() && (*a - *b).abs() > 1e-4).count();
    assert_eq!(dz, 0);
    // Animation frames in tiles (one renderer, the animation's baked shader for all tiles).
    let fs = |t: f64| {
        let mut s = scene.clone();
        s.camera.position.x += 0.01 * t;
        s
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let frame = |tile: Option<u32>| -> Vec<f32> {
        let mut r = rmb_gpu::FrameRenderer::new(Some(ctx.clone()), 0..2, w, h, 2, 0.0, &fs);
        r.set_tiles(tile);
        match r.render_frame(1, &fs, &cancel, &mut |_| {}, true).expect("frame") {
            rmb_core::video::Frame::Hdr(img, _) => img.color,
            _ => panic!("no HDR frame"),
        }
    };
    let (whole, tiled) = (frame(None), frame(Some(64)));
    let diff = whole.iter().zip(&tiled).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-4, "frames: largest difference {diff}");
}

#[test]
fn gpu_matches_cpu_with_a_custom_estimate() {
    // Pseudo Kleinian: its own estimate in `dist`, no escape test.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.fractal.slots = vec![rmb_core::scene::Slot::new("Pseudo Kleinian")];
    scene.fractal.max_iterations = 8;
    scene.march.max_distance = 20.0;
    scene.camera.position = rmb_core::v3(-0.3, 0.2, 0.9);
    scene.camera.look_at(rmb_core::v3(0.4, 0.3, 0.0), rmb_core::v3(0.0, 0.0, 1.0));
    scene.camera.fov = 80.0;
    parity(scene);
}

#[test]
fn interpolation_hybrid_compiles_for_deep_zoom() {
    let mut s = Scene::default();
    s.fractal.slots = vec![Slot::new("Mandelbulb"), Slot::new("Mandelbulb (cosine)"), cond_slot("_CondItcountSwitch", 1, &[])];
    s.fractal.blend = Some([0.6, 0.4]);
    let mut prog = Program::for_scene(&s);
    assert!(prog.blend.is_some() && prog.sets_counts());
    prog.deep = Some([0.1, -0.2, 0.3]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "interpolation hybrid (deep)");
}

#[test]
fn gpu_matches_cpu_with_the_sky() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    use rmb_core::sky::SunPlacement;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.camera.position = p(3.0, -3.0, 0.4);
    scene.camera.look_at(p(0.0, 0.0, 0.5), p(0.0, 0.0, 1.0));
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    // Afternoon, and a low sun (large disk) behind the bulb.
    render(scene.clone());
    let mut low = scene.clone();
    (low.sky.placement, low.sky.azimuth, low.sky.elevation, low.sky.sun_size) = (SunPlacement::Manual, 140.0, 3.0, 6.0);
    render(low.clone());
    // Fog colored by the sky's air (not by the sun disk behind the bulb).
    let mut foggy = low.clone();
    (foggy.fog.density, foggy.fog.from_background) = (0.2, true);
    render(foggy);
    // Mars at sunset.
    low.sky.apply_preset("Mars");
    render(low);
    // Night: bright stars.
    let mut night = scene.clone();
    (night.sky.hour, night.sky.stars, night.sky.star_brightness) = (0.5, 1.0, 20.0);
    render(night);
    // The sea reflects the sky.
    let mut sea = scene;
    sea.sky.hour = 18.5;
    sea.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.0), ..Default::default() }, ..Default::default() }];
    render(sea);
}

#[test]
fn gpu_matches_cpu_at_night() {
    use rmb_core::sky::SunPlacement;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.camera.position = p(3.0, -3.0, 0.4);
    scene.camera.look_at(p(0.0, 0.0, 0.5), p(0.0, 0.0, 1.0));
    let sky = &mut scene.sky;
    (sky.placement, sky.azimuth, sky.elevation, sky.stars, sky.star_brightness) = (SunPlacement::Manual, -60.0, -25.0, 1.0, 5.0);
    sky.moon = rmb_core::night::Moon { enabled: true, follow_sun: false, azimuth: 160.0, elevation: 14.0, size: 8.0, phase: 0.35, ..Default::default() };
    (sky.milky_way.amount, sky.milky_way.pole_azimuth, sky.milky_way.pole_elevation) = (3.0, 45.0, 10.0);
    (sky.aurora.amount, sky.aurora.direction, sky.aurora.distance, sky.aurora.time) = (2.0, 45.0, 2.0, 3.0);
    scene.windows = rmb_core::night::WindowLights { enabled: true, size: 0.08, flicker: 0.3, time: 2.0, ..Default::default() };
    let mut s = scene.clone();
    rmb_core::sky::sync_sun(&mut s);
    // The moon lights the scene.
    assert!(s.lighting.lights[0].elevation > 10.0);
    parity(s);
}

#[test]
fn gpu_matches_cpu_with_clouds() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.sky.clouds.enabled = true;
    scene.sky.hour = 14.0;
    scene.march.max_distance = 100.0;
    scene.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.2), ..Default::default() }, ..Default::default() }];
    scene.camera.position = p(3.0, -3.0, 0.3);
    scene.camera.look_at(p(0.0, 0.0, 1.5), p(0.0, 0.0, 1.0));
    let prog = Program::for_scene(&scene);
    assert!(prog.clouds);
    validate(&rmb_gpu::codegen::march_shader(&prog), "clouds");
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    // Fair weather by day, looking up past the bulb (cloud shadows on the sea and the bulb).
    render(scene.clone());
    // A storm at sunset with cirrus.
    let mut storm = scene.clone();
    storm.sky.clouds.apply_preset("Storm");
    storm.sky.clouds.cirrus = 0.6;
    storm.sky.hour = 19.3;
    render(storm);
    // Inside the cloud layer, wind and evolution moved on.
    let mut inside = scene.clone();
    inside.sky.clouds.apply_preset("Cumulus");
    inside.sky.clouds.time = 7.0;
    inside.camera.position = p(2.0, -2.0, 7.5);
    inside.camera.look_at(p(0.0, 0.0, 7.0), p(0.0, 0.0, 1.0));
    render(inside);
}

#[test]
fn gpu_matches_cpu_with_lightning() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    use rmb_core::storm::{Storm, StrikeMode};
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.sky.hour = 23.0;
    scene.lighting.ambient = 1.0;
    scene.march.max_distance = 100.0;
    scene.sky.clouds.enabled = true;
    scene.sky.clouds.apply_preset("Storm");
    scene.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.2), ..Default::default() }, ..Default::default() }];
    scene.camera.position = p(3.0, -3.0, 0.3);
    scene.camera.look_at(p(-2.0, 2.0, 1.0), p(0.0, 0.0, 1.0));
    // A bolt beside the bulb, over the sea (its light on the bulb, its reflection).
    scene.sky.storm = Storm { enabled: true, mode: StrikeMode::Fixed, direction: 125.0, distance: 14.0, ground: -1.2, width: 0.08, ..Storm::default() };
    let prog = Program::for_scene(&scene);
    assert!(prog.lightning && prog.clouds);
    validate(&rmb_gpu::codegen::march_shader(&prog), "lightning");
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    render(scene.clone());
    // A later stroke with fewer branches, without clouds.
    let mut clear = scene.clone();
    clear.sky.clouds.enabled = false;
    clear.sky.storm.stage = 0.3;
    render(clear);
    // Random strikes at a time with a cloud flash or bolt active.
    let mut random = scene;
    random.sky.storm.mode = StrikeMode::Random;
    random.sky.storm.rate = 60.0;
    random.sky.storm.cloud_flashes = 1.0;
    let mut t = 0.0;
    while rmb_core::storm::strikes(&{ let mut s = random.sky.storm.clone(); s.time = t; s }).is_empty() {
        t += 0.05;
    }
    random.sky.storm.time = t;
    render(random);
}

#[test]
fn gpu_matches_cpu_with_the_sky_environment() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.sky.hour = 18.8;
    scene.lighting.ambient = 1.0;
    scene.sky.clouds.enabled = true;
    scene.sky.clouds.apply_preset("Cumulus");
    scene.march.max_distance = 30.0;
    scene.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.2), ..Default::default() }, ..Default::default() }];
    scene.camera.position = p(3.0, -3.0, 0.4);
    scene.camera.look_at(p(0.0, 0.0, 0.3), p(0.0, 0.0, 1.0));
    assert!(rmb_core::sky_env::active(&scene));
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    // Environment light at sunset, with clouds; the sea out to the horizon (short max distance).
    render(scene.clone());
    // Path traced: bounces see the environment.
    let mut path = scene.clone();
    path.lighting.render_mode = rmb_core::scene::RenderMode::PathTraced;
    render(path);
    // Only the sky: a second, strong light is left out.
    let mut only = scene;
    only.lighting.lights.push(rmb_core::scene::Light { intensity: 3.0, color: [1.0, 0.0, 0.0], ..Default::default() });
    only.sky.sky_only = true;
    let f = rmb_core::render::Frame::new(&{ let mut s = only.clone(); rmb_core::sky::sync_sun(&mut s); s }, 64, 64);
    assert_eq!(f.lights.len(), 1);
    render(only);
}

#[test]
fn gpu_matches_cpu_with_weather() {
    use rmb_core::compose::{Primitive, SceneObject, Shape, Transform};
    use rmb_core::weather::Weather;
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.sky.hour = 11.0;
    scene.lighting.ambient = 1.0;
    scene.march.max_distance = 40.0;
    scene.objects = vec![SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.2), ..Default::default() }, ..Default::default() }];
    scene.camera.position = p(2.6, -2.6, 0.2);
    scene.camera.look_at(p(0.0, 0.0, -0.2), p(0.0, 0.0, 1.0));
    let with = |name: &str| {
        let mut s = scene.clone();
        let mut w = Weather::default();
        w.apply_preset(name);
        // Larger particles, so they show at the test's size; a moment into the fall.
        w.size *= 4.0;
        w.time = 1.7;
        s.sky.weather = w;
        s
    };
    let rain = with("Downpour");
    let prog = Program::for_scene(&rain);
    assert!(prog.weather);
    validate(&rmb_gpu::codegen::march_shader(&prog), "weather");
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    // Rain over the sea: streaks, rings on the water, wet bulb, haze.
    render(rain);
    // Snow with snow cover on the bulb.
    render(with("Snowfall"));
    // Hail.
    render(with("Hailstorm"));
    // Morning mist at sunrise, no precipitation.
    let mut mist = with("Morning mist");
    mist.sky.hour = 6.5;
    render(mist);
}

/// The landscape: relief, island and colors by height and slope, with the sea level taken from
/// the water, under the sky.
#[test]
fn gpu_matches_cpu_with_landscape() {
    use rmb_core::compose::{LandscapePreset, ObjectMaterial, Pattern, Primitive, SceneObject, Shape, Transform};
    let p = |x: f64, y: f64, z: f64| rmb_core::v3(x, y, z);
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    scene.background.mode = rmb_core::scene::BackgroundMode::Sky;
    scene.sky.hour = 15.0;
    scene.lighting.ambient = 1.0;
    scene.march.max_distance = 60.0;
    let land = |preset: LandscapePreset, z: f64| SceneObject {
        name: "Land".into(),
        shape: Shape::Primitive(preset.primitive()),
        transform: Transform { position: p(0.0, 0.0, z), scale: 0.5, rotation: [0.0, 0.0, 25.0], ..Default::default() },
        material: ObjectMaterial { gradient: preset.gradient(), pattern: Pattern::Landscape, pattern_size: 1.0, repeat: false, own: true, ..Default::default() },
        ..Default::default()
    };
    scene.objects = vec![land(LandscapePreset::Mountains, -1.8), SceneObject { name: "Sea".into(), shape: Shape::Primitive(Primitive::water()), transform: Transform { position: p(0.0, 0.0, -1.5), ..Default::default() }, ..Default::default() }];
    let prog = Program::for_scene(&scene);
    // The sea level follows the water: 0.3 above the object, in its units (scale 0.5).
    let rmb_core::fractal::ObjectShape::Primitive(_, a) = &prog.objects[0].shape else { panic!() };
    assert!((a[7] - 0.6).abs() < 1e-9, "sea level {}", a[7]);
    validate(&rmb_gpu::codegen::march_shader(&prog), "landscape");
    let render = |mut s: Scene| {
        rmb_core::sky::sync_sun(&mut s);
        parity(s);
    };
    scene.camera.position = p(3.0, -3.0, 0.3);
    scene.camera.look_at(p(0.0, 0.0, -1.0), p(0.0, 0.0, 1.0));
    render(scene.clone());
    // An island in the sea, seen from high above; alien colors without water.
    scene.objects[0] = land(LandscapePreset::Island, -1.8);
    scene.camera.position = p(0.5, -4.5, 2.5);
    scene.camera.look_at(p(0.0, 0.0, -1.2), p(0.0, 0.0, 1.0));
    render(scene.clone());
    scene.objects = vec![land(LandscapePreset::Alien, -1.8)];
    render(scene.clone());
    // Terraced canyons.
    scene.objects = vec![land(LandscapePreset::Canyons, -1.8)];
    scene.camera.position = p(2.0, -2.0, -0.6);
    scene.camera.look_at(p(0.0, 0.0, -1.3), p(0.0, 0.0, 1.0));
    render(scene.clone());
    // Plants on the hills: pines above a height, bushes on grass up to a slope, flowers
    // anywhere (no zone test), swaying.
    let mut hills = land(LandscapePreset::Hills, -1.8);
    hills.plants = ["Pine", "Bush", "Flowers"].iter().filter_map(|n| rmb_core::plants::PlantSpecies::preset(n)).collect();
    for k in &mut hills.plants {
        k.height *= 4.0;
        k.spacing *= 4.0;
    }
    hills.plants[0].min_height = 0.1;
    hills.plants[2].zones = rmb_core::plants::ALL_ZONES;
    hills.plants[2].max_slope = 90.0;
    if let Shape::Primitive(Primitive::Landscape { phase, .. }) = &mut hills.shape {
        *phase = 0.8;
    }
    scene.objects = vec![hills];
    let prog = Program::for_scene(&scene);
    assert!(prog.objects[0].plants.is_some());
    validate(&rmb_gpu::codegen::march_shader(&prog), "landscape plants");
    scene.camera.position = p(1.2, -1.2, -1.0);
    scene.camera.look_at(p(0.0, 0.0, -1.5), p(0.0, 0.0, 1.0));
    render(scene.clone());
    // Occlusion and shadows through the plants' far volumes.
    scene.march.plant_simple_shading = true;
    assert!(Program::for_scene(&scene).plant_simple_shading);
    render(scene);
}

#[test]
fn gpu_matches_cpu_with_flocks() {
    // One flock of every kind around the bulb, large enough to cover many pixels.
    let mut scene = Scene::default();
    scene.lighting.ao_mode = rmb_core::scene::AoMode::Fast;
    for (k, kind) in rmb_core::flock::FlockKind::ALL.into_iter().enumerate() {
        let mut f = rmb_core::flock::Flock::preset(kind);
        f.count = 25;
        f.size = 0.25;
        f.seed = k as u32 + 1;
        f.center = [0.0, 0.0, 0.0];
        f.extent = [1.3, 1.3, 0.9];
        f.time = 0.5;
        scene.flocks.push(f);
    }
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let cpu = |s: &Scene| {
        let mut r = rmb_core::render::cpu::CpuRenderer::new(s.clone(), 48, 32);
        r.render_pass();
        r.rgba8()
    };
    let mut plain = scene.clone();
    plain.flocks.clear();
    let changed = cpu(&scene).iter().zip(cpu(&plain)).filter(|(a, b)| (**a as i32 - *b as i32).abs() > 8).count();
    assert!(changed > 100, "the flocks change only {changed} channels");
    parity(scene.clone());
    // Animals of the model library in the poses of their beats.
    for (f, name) in scene.flocks.iter_mut().zip(["Raven", "Vampire bat", "Butterfly", "Rudd"]) {
        f.model = name.to_string();
    }
    assert!(rmb_core::compose::load_models(&scene).is_empty());
    let prog = Program::for_scene(&scene);
    assert!(prog.flocks.as_ref().unwrap().looks.iter().all(|l| l.model.is_some()));
    assert!(prog.mesh_plants);
    parity(scene);
}

/// The CPU picture around a planet does not change when the scene is moved to the camera
/// (`render::shifted_scene`, as the GPU renders it): clouds, rain, a storm and the sky's
/// environment.
#[test]
fn cpu_planet_renders_do_not_change_with_the_shift() {
    for case in 0..3 {
        let mut scene = planet_scene(0.0, 0.0);
        rmb_core::planet::space_sky(&mut scene);
        scene.sky.placement = rmb_core::sky::SunPlacement::Manual;
        let sky = &mut scene.sky;
        let up = rmb_core::v3(-0.2, -0.55, 0.81).normalize();
        (sky.azimuth, sky.elevation) = (30.0, 40.0);
        sky.clouds.enabled = true;
        sky.clouds.apply_preset("Overcast");
        sky.clouds.base = 3.0;
        if case != 1 {
            sky.weather.apply_preset("Downpour");
            sky.weather.lens_drops = 0.0;
        }
        sky.environment = case == 2;
        if case == 1 {
            sky.storm.enabled = true;
            sky.storm.mode = rmb_core::storm::StrikeMode::Fixed;
            sky.storm.distance = 6.0;
        }
        let ground = rmb_core::planet::planet_height(&rmb_core::planet::PlanetPreset::Earthlike.primitive().params(), up, 16.0).max(0.002);
        scene.camera.position = up * (3.0 * (1.0 + ground) + 0.002);
        let fwd = rmb_core::v3(1.0, 0.0, 0.0);
        let fwd = (fwd - up * fwd.dot(up)).normalize();
        scene.camera.look_at(scene.camera.position + fwd - up * 0.05, up);
        if case == 1 {
            let a = rmb_core::planet::Anchor::for_scene(&scene).unwrap();
            scene.sky.storm.direction = fwd.dot(a.basis[1]).atan2(fwd.dot(a.basis[0])).to_degrees();
        }
        rmb_core::sky::sync_sun(&mut scene);
        let shifted = rmb_core::render::shifted_scene(&scene, scene.camera.position);
        let img = |s: Scene| {
            let mut c = rmb_core::render::cpu::CpuRenderer::new(s, 48, 32);
            c.render_pass();
            c.rgba8()
        };
        let (a, b) = (img(scene), img(shifted));
        let mean = a.iter().zip(&b).map(|(x, y)| (*x as i32 - *y as i32).abs()).sum::<i32>() as f64 / a.len() as f64;
        assert!(mean < 0.02, "case {case}: the shift changes the picture by {mean:.3}");
    }
}
