# AGENT.md – working on RMandelbulb3D

Notes for coding agents (and humans). RMandelbulb3D re-implements Mandelbulb3D (originally Delphi)
in Rust. `../mb3d` keeps only the data the tools and tests use: `M3Formulas`, `EM_JIT_M3Formulas`,
`M3Parameter` and `M3Maps`. The Delphi source is no longer kept locally.

## Owner and working style

- Keep answers short. Report outcomes honestly.
- **Use half of the CPU cores**: `cargo build -j 8`, `cargo test -j 8 -- --test-threads=8`,
  `RAYON_NUM_THREADS=8`.
- At most two sub-agents at a time, and tell them not to spawn their own.
- After finished work: commit and push to `origin main` (github.com/Ravetracer/RMandelbulb).
  Commit messages, code, comments and docs use plain, neutral English.
- Every control gets a hover text. Actions report what they did, or why they were skipped.
- **Keep the user manual current**: every new feature or changed control updates
  `docs/manual` in the same change (the chapter that covers it; new screenshots where the UI
  changed visibly; a how-to in `17-how-tos.md` where a feature needs several steps). See
  "User manual" below.

Open work and wished features: `TODO.md`.

## Versions and releases

- One version for all crates: `[workspace.package] version` in Cargo.toml, `MAJOR.FEATURE.FIX`
  (major: incompatible files / network protocol; feature: new features; fix: bug fixes and
  small improvements). Note user-visible changes under `## [Unreleased]` in CHANGELOG.md as
  part of each change.
- `tools/release.py fix|feature|major [--push]` bumps, moves the changelog entries, commits
  and tags `vX.Y.Z`; the tag runs `.github/workflows/release.yml` (packages via
  `tools/package.py` + `packaging/`, release notes from the changelog section). CI
  (`ci.yml`) runs clippy and the tests without GPU on every push.
- Linux builds run on Ubuntu 22.04 (glibc 2.35); binaries built on this machine need glibc
  2.39. AppImage locally: build it in a throwaway `ubuntu:22.04` Docker container (download
  and run appimagetool only inside it).
- Platform folders: `rmb_core::paths` (settings, caches). OIDN is looked up next to the
  program, in `lib/`, `../lib` (AppImage) and `../Frameworks` (macOS bundle).

## Layout

| Path | Content |
|------|---------|
| `crates/rmb-core` | `mesh_export.rs` (mesh export: grid, surface nets, PLY/OBJ/STL), `compose.rs` (scene composition: objects, primitives, boolean ops, transforms; mirrored in march.wgsl), `mesh.rs` (3D model import and distance grid bake), `texture.rs` (texture layers), `palette.rs` (`rtc_common::palette` + `PaletteStop` for `ColorStop`: emission, transparency, highlights), `flare.rs` (lens flares: model, presets, screen-space layer added before post processing), `flock.rs` (flocks and swarms: boid simulation, poses, shapes), `night.rs` (moon, Milky Way, aurora, window lights), `planet.rs` (planet primitive, level of detail, its air), `assets.rs` (built-in model library), `animation.rs` (keyframes, camera path, timing, cameraman smoothing, flight → keyframes), `video.rs` (PNG sequences, movies through ffmpeg; `video/spherical.rs` VR metadata), `scene.rs` (model), `formula/` (language `lang.rs`, `cpu.rs` closure compiler, `jit.rs` Cranelift JIT of it, `wgsl.rs` emitter, `lib/*.mbf` built-ins, `m3f/` MB3D machine-code translator, `lib/mb3d.mbf` its generated output), `fractal.rs` (hybrid `Program`, CPU evaluator), `render/` (`cpu.rs` reference renderer, `mod.rs` frame setup and post processing), `io/` (`.rmb` JSON, `m3p.rs` MB3D import, PNG with scene) |
| `crates/rmb-gpu` | `march.wgsl` (kernel, mirrors `render/cpu.rs`), `codegen.rs` (hybrid `iterate` function), `display.wgsl` (post), `renderer.rs` (progressive bands, async shader compile) |
| `crates/rmb-app` | egui app: `flocks_editor.rs` (Effects › Flocks and swarms), `night_editor.rs` (sky › Night sky, Effects › Window lights), `model_library.rs` (model thumbnails, picker, credits), `app.rs`, `viewport.rs` (preview and navigation), `formulas_panel.rs` (scene list, object editors), `inspector.rs`, `layers.rs` (texture layer editor), `palette_editor.rs` (gradient editor: stops on the strip, generator, tools, saved palettes in `palettes.json`), `export.rs` (image and animation export), `render_view.rs` (test render window: `render_progressive`, keeps the raw image and develops it again when the post processing changes), `timeline.rs` (animation panel: keyframes, recording, playback), `gizmos.rs` (light gizmos; object gizmos: move, rotate rings, scale/stretch handles), `doc.rs` (undo), `prefs.rs`, `theme.rs` (`rtc_common::theme`, blue accent) |
| `crates/rmb-cli` | Command line (`net.rs`: network render commands) |
| `crates/rmb-net` | Network rendering: `proto.rs` (messages, specs, hashes), `discovery.rs` (UDP announcements), `assets.rs` (files of a job, client cache), `client.rs`, `server.rs`; test `tests/loopback.rs` |

## Build and test

```sh
cargo build -j 8 -p rmb-app -p rmb-cli
RAYON_NUM_THREADS=8 cargo test -j 8 --workspace -- --test-threads=8
cargo clippy -j 8 --workspace --all-targets
```

- Shared code (OIDN loader, palette tools, theme) lives in `rtc-common` (`../../rtc-common`,
  github.com/Ravetracer/rtc-common), pinned by git tag in the crates' Cargo.toml. Changing it:
  see its `AGENT.md` (tag a new version, raise the tag here; a temporary `[patch]` with the
  local path for work across both repos, never committed). rtc-common itself is
  rustfmt-formatted; RMandelbulb3D stays unformatted.

- `rmb-gpu/tests/shaders.rs` checks every library formula's WGSL with naga and renders a
  sample on the GPU (`formula_sample_renders_on_the_gpu`: one formula per kind plus every
  25th; each shader is a full driver compile, seconds each after a `march.wgsl` change empties
  the driver's disk cache). The whole library on the GPU: `cargo test --release -p rmb-gpu
  --test shaders -- --ignored` (after regenerating or translating formulas). It also compares
  a GPU render with the CPU one (mean difference must stay below 4 out of 255; it is
  currently 0.02).
- `rmb-core` tests import all `../mb3d/M3Parameter/*.m3p` files.
- Performance: `cargo run -j 8 --release -p rmb-gpu --example bench -- <scene…> -W 640 -H 360`
  times GPU passes with features switched off one at a time (AO, shadows, lights, refine,
  normal smoothing). Build the CLI separately (`-p rmb-cli` without `--example`) before
  comparing images: `--example` builds only the example. A CLI built elsewhere (e.g. a
  worktree for a baseline) finds the denoiser only with `RMB_OIDN_DIR=<repo>/oidn`; check its
  "denoised on …" line before comparing timings.

## Design notes

- **One formula source**: never write a formula twice. Add it to `formula/lib/*.mbf`.
  Parameters that map to MB3D need `alias "Name" (ident, …)` in MB3D option order.
- **CPU and GPU parity**: `render/cpu.rs` and `march.wgsl` are the same algorithm step by step,
  including the random number order. Change both together. The first `LD_DRAWS` (6) random
  numbers of a sample come from the R2 sequence over the sample index with a per-pixel offset
  (low discrepancy; u32 fixed point, identical on both); later draws are PCG.
- The shader only changes with the formulas of the slots and the DE variant
  (`Program::signature`). Parameters, iteration counts and all render settings are buffers, so
  changing them never recompiles (renders without a window bake the parameters, see below).
- **Cost model**: points far from the fractal bail out after a few iterations, points at the
  surface run the full iteration count. The pass time is mostly the evaluations at the
  surface: the hit refinement, the normal, the first steps of AO and shadow rays. The binary
  refinement stops at steps below threshold/128 (`REFINE_TOLERANCE`; `refine_steps` is the
  maximum). AO, emission and scatter rays skip the refinement (`march_rough`).
- Renders without a window bake the formula parameters and the uniform settings into the
  shader as constants (`GpuRenderer::set_baking`, `set_uniform_baking`,
  `codegen::march_shader_baked`, `codegen::bake_uniforms`: reads like `u.fog.x` with constant
  indexes; the sample index, band rows and `deep_hi.w` (`dd_one`) stay run-time values). The
  preview keeps reading them from the buffers, so editing never recompiles; once the view rests
  it compiles a fully baked shader in the background and continues with it
  (`set_rest_baking`).
- Data read on every distance estimate (formula parameters `prm`, composed objects `objs`)
  lives in uniform buffers: all threads read the same values, which the constant cache serves
  far faster than a storage buffer (1.4-1.8x on whole passes). Large or per-pixel data (LUT,
  maps, model volumes, accumulation) stays in storage buffers.
- The renderer splits every pass into row bands, one submission each, with adaptive band
  height (about 12 ms). This avoids driver timeouts and keeps the UI responsive.
- MB3D's spec notes (parameter format, render math, .m3f analysis) came from studying the source.
  MB3D's camera starts rays on a plane; the import converts it to a pinhole camera at the
  point where those rays converge.

## CPU JIT

- `formula/jit.rs` compiles a formula's `iter` block with Cranelift into
  `extern "C" fn(*mut f64) -> u8` over the same register file as the closures of
  `formula/cpu.rs`. `CpuFormula::iter` compiles on first use (`OnceLock`) and falls back to the
  closures when the host is not supported or compilation fails; `RMB_NO_JIT=1` forces the
  closures (`iter_closure` always uses them). Compiled code is cached per AST + layout for the
  process (never freed); all ~480 library formulas compile in well under a second together.
- Registers live in SSA variables (loaded at entry, written ones stored at exit; faster than
  load/store per access). Arithmetic, comparisons, sqrt/abs/floor/ceil/round, min/max (with
  `f64::min`/`max` NaN rules), `single`, `sel` are native; transcendentals, `pow` (`gpu_pow`),
  `%` (Rust remainder), smoothstep and map lookups call Rust helpers, so results are
  bit-identical. `jit::tests` compares every library formula with the closures on random
  points. A change to the language (`lang.rs` functions or statements) needs both compilers.
- `formula/jit/chain.rs` compiles the whole hybrid loop of `fractal::iterate_from` (slot
  dispatch, iteration ranges, run lengths, add C, weights, transforms, escape test, overflow
  undo, dIFS distance tracking) around the inlined `iter` blocks into one function
  (`Program::chain_native`, compiled on the first orbit, cached per chain). Chains with
  `setcount`, interpolation or more than 16 slots keep the Rust loop. The state stays in
  memory; each slot loads what its formula uses and stores what it wrote (whole-orbit SSA
  variables measured at most a few percent faster, as floats live across libm calls are
  spilled anyway). `fractal::tests::chain_jit_matches_the_slot_loop` compares it bit for bit
  with the Rust loop (every library formula and 300 random hybrids). A change to the loop in
  `iterate_from` needs the same change in `chain.rs`.

## Denoiser

- `render/oidn.rs` (runtime-loaded OIDN: wrapper of `rtc_common::oidn` with `RMB_OIDN_DIR`) and `render/denoise.rs` (`HdrImage`:
  averaged color + albedo + normal, `finish` = denoise then `post_process`). Final images (CLI,
  export, "Denoised" preview) go through `HdrImage::finish`; the GPU reads its accumulation and
  the `aux` buffer (binding 4: albedo, normal, emission; three vec4 per pixel) back with `read_hdr`.
- `python3 tools/fetch_oidn.py` fills `oidn/` (gitignored) for development.

## Mandelbulb3D formulas

- `docs/mb3d-notes.md`: parameter format, record layout, calling convention.
- Regenerate the built-in MB3D formulas after translator changes:
  `cargo run --release -p rmb-cli -- m3f ../mb3d/M3Formulas -o crates/rmb-core/src/formula/lib/mb3d.mbf`
  (prints the count and the failure reasons). Then run the GPU tests including the ignored
  `every_formula_renders_on_the_gpu` (`-- --ignored`): every formula must give valid WGSL
  and render.
- `cargo run --release -p m3f-check -- ../mb3d/M3Formulas` runs the original machine code in the
  Unicorn emulator and compares it with every translation (4 iterations, 10 random points).
  All but `_DonutTransform` match (that one drifts by about 1e-5, probably x87 trig precision
  of the emulator). The tool is not a default member: it builds Unicorn (C, needs cmake).
- The translator keeps the machine state in variables (x87 slots `f0`..`f7`, xmm lanes, `r_eax`…)
  and structures branches by post-dominators. FPU compare conditions come from evaluating the
  flag instructions per compare outcome; integer reads of a double's bytes become sign tests
  (`svN`), sign-bit writes become abs/negate/copysign, small-range table reads become `sel`
  chains. dIFS formulas (DEoption 20-22: `esi` = record + 88, `edi` = parameters) translate to
  `de difs`; the hybrid then takes the smallest `rout / a0` (VaryScale) over the iterations.
  Loops become `loop`/`break`/`continue` (natural loops by back edges; registers that change in
  the loop become variables, found by retrying). Value sets of integer indexes turn table
  accesses into `sel` / `if` chains. JIT formulas (`[SOURCE]`, Pascal) go through `pascal.rs`.
  Not supported: map functions, random numbers; formulas that switch the hybrid's formulas
  (`_Cond*`) are hand-written (below).
- Formulas that set slot iteration counts (MB3D's `_Cond*`, hand-written in
  `lib/mb3d_builtin.mbf`): statement `setcount(slot, count)` (`Stmt::SetCount`, slot numbers
  1-based in `Fractal::slots`; `FormulaDef::sets_counts`). CPU: the counts live in
  `COUNT_SLOTS` registers after the locals (`CpuFormula::count_regs`, filled and read back by
  `iterate_from`; JIT: branch-free selects). The hybrid loop keeps a count per slot for each
  point (reset to the scene's counts at the start of every orbit; MB3D keeps them from pixel to
  pixel), fixes a slot's run length when it is entered and skips slots with count 0.
  `Program::build` keeps zero-count slots in chains with such a formula (`Program::first_slot`
  maps slot numbers). GPU: only for those chains `cnt`/`run` in `codegen.rs` (`counts_init`,
  `counts_skip`, `emit_iter_counts`); other shaders are unchanged. The m3p import keeps the
  zero-count slots and maps the formula numbers (params `slot*`) to scene slots.
- Language helpers (`lang.rs`): `fn`, vectors and `enum` parameters are expanded by the
  parser into scalar statements (`Val`, `Bound`, `Scope::pre`/`share`, `Parser::call`); the
  compilers never see them. Function bodies are checked once at the definition and parsed
  again at every call (`FnDef::body` token position). Vector locals are named `v_x`…, vector
  `init` constants `v.x`… in `FormulaDef::derived`.
- Formula library (`formula/mod.rs`): a copy-on-write snapshot (`library()` returns an `Arc`;
  writers go through `change`), so nested lookups never wait for a writer. Every formula keeps
  its source text (`Formula::text`, from `lang::parse_library_texts`); `Program::signature`
  hashes it, so an edited formula of the same name compiles a new shader. `add_source` adds
  formulas at run time (the app's formula editor, `rmb-app/src/formula_editor.rs`).
  `Scene::to_json` embeds the texts of the non-built-in formulas a scene uses
  (`Scene::formulas`), `Scene::from_json` registers them and empties the field.
- Mandelbulber per-slot settings (`Slot::start/stop/weight/add_c/check_bailout`,
  `Fractal::min_iterations`, `c_factor`): `fractal.rs` `iterate_from`; on the GPU only when
  `Program::slot_extras()` (part of the signature), emitted by `codegen.rs` `extras_*` into the
  f32 and df64 loops (`u.slots` y/z/w, `u.slotw`, `u.cfac`; the sources are `Uni` fields).
  Object fractals keep them too
  (per object: `Obj` fields `xstart`/`xstop`/`xflags`/`xweight`/`cfac`, `Uni::object`). Up to 9 slots (`MAX_SLOTS`; uniform tables hold 16).
- DE kinds `maxaxis` and `custom` (`DeKind`): custom formulas write `dist` (alias of `a7`,
  `lang::STATE_DIST`); `Iterated::custom` / WGSL `Iterated.cd` carry its final value, the
  chain uses it whether escaped or not, and `Program::new` sets the bailout to 1e18 (no escape;
  finite, as the baked shader squares it). Kleinian formulas in `lib/kleinian.mbf`.
- Formulas the translator cannot handle are written by hand in `lib/mb3d_builtin.mbf` (also
  MB3D's built-in Bulbox and Aexion C). `m3f-check` falls back to the library formula with the
  .m3f's name, so hand-written versions are checked too; `M3F_VALUES="v1,v2,…"` sets the option
  values (default: the file's defaults). `cargo run -p rmb-core --example m3f_disasm -- f.m3f`
  prints the machine code.
- Map formulas: `call [record+352]` (spherical) / `[record+356]` (direct x/y) become
  `mapsph(n, x, y, z, ch)` / `mapxy(n, u, v, ch)` (`rmb-core/src/maps.rs`; GPU: `maps` buffer,
  binding 5, filled from `Program::map_numbers`). `m3f-check` answers these calls with the same
  sampling (emulator hook), so it checks the translation, not the sampling itself.
- Regenerate from both folders: `rmb-cli m3f ../mb3d/M3Formulas ../mb3d/EM_JIT_M3Formulas -o …`.
- Regenerate without piping the output into `head`: a closed pipe kills `rmb-cli` before it
  writes the file.

## Scene composition

- `Scene::objects` (compose.rs) after the main fractal. `Program::for_scene` builds them;
  object fractals append their constants to the main program's. `Evaluator::orbit` folds the
  objects in order and sets `Orbit::object` (which object forms the surface, for its material).
- GPU: `codegen.rs` emits a chain per fractal object (settings from the `objs` buffer, binding
  6, filled by `renderer.rs::objects_gpu`) and `compose_objects`; object materials are LUT
  blocks of 512 entries from index 1152. Adding objects or changing their formulas / primitive
  type changes the shader signature (recompile); everything else is buffer data.
- Repetition: `ObjectProgram::local` (= `compose::to_local` + `repeat_fold`) gives every
  local object point, on the GPU `obj_local` (fields `rep`, `rep_lim`); distances, materials
  and layers all go through it.
- Boolean groups (`Scene::groups`, `SceneObject::group`, `compose::ObjectGroup`): `group_chain`
  (≤ `MAX_GROUPS`, depth ≤ `MAX_GROUP_DEPTH`, cycles cut) and `compose_plan` (each group at
  its first member) give `Program::compose` (only with groups; else the objects fold in
  order). `Evaluator::orbit` keeps a stack per open group (empty start
  `EMPTY_DISTANCE`; the first member of a group combines as a union); codegen emits
  `outer{depth}` copies, group operation and blend in uniform `grp` (two per entry), the
  plan is part of the signature. Members of hidden groups are left out. Group placement
  (`compose::group_center` / `place_group`: members' positions, turns and scales about a
  pivot) is an edit of the members, not a render feature; the app's gizmo for a group is
  `gizmos::GROUP + g` with a synthetic transform at the middle. Water stays outside
  groups (last). Tests `a_cut_inside_a_group_cuts_only_its_group`,
  `gpu_matches_cpu_with_nested_boolean_groups`.
- Object fractals are built with `Program::new_at` (DE combination, interpolation, 4D rotation
  in `Obj.rot4`, per-slot settings; no cuts) and evaluated by `fractal_orbit` like the main fractal. GPU: per object
  `fractal_de_o{j}` with a second chain `o{j}b` (`Uni::object2`; `comb`, `comb2` in `Obj`; both
  chains share the object's eight slot entries).
- The main fractal's placement (`Fractal::transform`, `Program::main_transform`) applies in
  `Evaluator::orbit` / `color_orbit` and the GPU `orbit` / `color_orbit` (`MAIN_T`, uniforms
  `mt0..2`, `mt_pos`); objects and cut planes stay in world coordinates. Deep zoom: the
  reference point is the camera in the fractal's coordinates, `mt_pos` is zero.
- `cargo run --release -p rmb-core --example compose_demo -- out.rmb` writes a demo scene.

## Deep zoom (double precision)

- `march.precision` (Auto / Single / Double). `GpuRenderer::deep_mode` decides (Auto:
  `render::zoom_ratio` below `DEEP_ZOOM_RATIO`, back to single only at twice the threshold).
  `zoom_ratio` is 1 where the nearest surface is a composed object (`Orbit::object != 0`, e.g.
  a planet): df64 only refines the main fractal.
- Deep mode renders `render::shifted_scene(scene, camera)`: all world positions minus the camera
  position, so marching, normals, AO and shadows are exact in f32 near the camera.
  `Program::deep` holds the reference point; only the main fractal's iteration adds it back, in
  double-float (`codegen::chain_dd`, `df64.wgsl`, `formula::wgsl::emit_iter_dd`). Composed
  objects stay f32 (local coordinates). A planet scene is shifted the same way even without deep mode
  (see Planet › Precision).
- df64 needs `dd_one` (1.0 read from the uniforms): without it the NVIDIA compiler simplifies
  `(a + b) - a` to `b` and every result drops to f32 precision. `tests/df64.rs` checks every
  function on the GPU against f64.
- The iteration switches to f32 once `|dr| * h > 1e-5 |z|` (f32 rounding then moves the point
  by a few percent of the surface threshold), not for numeric estimates (their differences need
  df64) or interpolation hybrids. Parameter low parts live in `prm` from entry 1024 on.
- `examples/deep_scene.rs` writes a zoomed scene (ten times closer per step: a hit is only
  accurate to its threshold); `examples/dump_shader.rs <scene> deep` prints the deep shader.

## Motion blur

- `Animation::shutter`; `render_frames` (renderer.rs) renders pass k of a frame with
  `pass_scene`: the settings at the middle of the pass's slice of the exposure
  (`AnimationPlan::scene_at_time`, fractional frames), `Scene::motion_end` = the camera at the
  slice's end. Every sample draws one extra random number for its time (`Camera::lerp`, same in
  `sample_pixel`) only when `motion_end` is set. `GpuRenderer::set_scene_keep` /
  `CpuRenderer::set_scene_keep` change the scene between passes without restarting.

## Projections and stereo

- `Scene::view` (`View`: `Projection`, `StereoMode`). `render::ViewFrame` (in `Frame::view`)
  does the work for CPU and GPU: `eye_screen` maps an image position to the eye's
  sub-image (side by side / over-under split the image; `Frame::aspect` is one eye's aspect),
  `ray` gives origin and direction (perspective, equidistant fisheye, equirectangular; eyes
  offset along the camera's right or, in panoramas, the ray's horizontal right, both aimed at
  the point at the convergence distance). Anaglyphs render both eyes per sample
  (`Shader::sample_aux` → `sample_eye`; GPU `sample_image` loops over `sample_pixel` with one
  call site) and mix them (`ViewFrame::anaglyph`). GPU: uniforms `view`, `view2`,
  `eye_screen`, `view_dir` in march.wgsl. Pixel angle per projection in `Frame::new`.
- Screen-space overlays (gizmos, guides, export box, path overlay) go through
  `ViewFrame::project` (world point → eye screen, the exact inverse of `ray`; test
  `project_inverts_the_view_rays`; panorama eyes by fixed-point iteration, as the eye turns
  with the screen point) and `ViewFrame::eye_parts` (eye sub-images; anaglyphs: one, eye 0).
  App: `gizmos::Proj::views` (one `Proj` per eye, clipped to its rect), `Proj::runs` / `line`
  (perspective: straight, clipped at the eye's near plane; else sampled by angle, broken at
  `None` and at jumps > `JUMP` of the eye image = panorama seam), handles filtered to their
  eye's rect, drags in the eye where they started (`Viewport::gizmo_origin`; non-perspective
  drags solve a numeric screen Jacobian). Lens flares (`flare::layer`) work in perspective stereo:
  one `mono_layer` per eye (camera moved by half the eye distance), placed into the eye's
  half or mixed like the anaglyph. `cpu::pick` / `pick_object` take
  the projection into account; `cpu::pick_center` marches along the camera's forward axis.
- VR video metadata: `video::spherical` (`Spherical::for_view` / `for_movie`, `inject`,
  `read`). `VideoSink::set_spherical` → `finish` rewrites the MP4/MOV: parses `moov` (containers
  moov/trak/mdia/minf/stbl, `stsd` entries raw, the video entry split after its 78 bytes),
  replaces `st3d` + `sv3d` (svhd, proj > prhd + equi; 180°: left/right bounds 0x40000000) in the
  video sample entry and the V1 `uuid` XML in the video `trak`, then shifts every `stco`/`co64`
  offset after the old `moov` by its size change (stco → co64 on overflow) and copies the rest
  through a temp file. Default on for panoramas (export toggle `Export::vr_metadata`, CLI
  `--vr-metadata` / `--no-vr-metadata`; queue and network jobs use the default). Tests build
  tiny MP4s and, with ffmpeg, check ffprobe's side data for H.264 (moov first), H.265, ProRes.
  WebM: `video::matroska::inject` parses the segment's level 1 elements (SeekHead, Tracks,
  Cues as trees; clusters copied raw), replaces `StereoMode` / `Projection` (type 1,
  `ProjectionPrivate` = version/flags + the `equi` bounds) in the video track's `Video`,
  moves `SeekPosition` / `CueClusterPosition` / `CueCodecState` with the element starts
  (until the lengths settle) and recomputes `CRC-32` first children. Stills: PNGs of mono
  panoramas get an iTXt `XML:com.adobe.xmp` GPano packet (`io::image::gpano_xmp`).

## Mesh export

- `rmb-core/src/mesh_export.rs`: `Grid` (samples of the box), `Field` (one slice of distance
  estimates; `CpuField`, or `rmb_gpu::GridField` with march.wgsl's `grid_main` entry, a
  pipeline of its own that only mesh exports compile; four values per accum entry),
  `surface_nets` (streams two planes at a time; the grid is padded with empty samples so the
  mesh is closed and caps the box faces; quads oriented outward), `refine` (Newton steps
  along the vertex normal, at most half a cell), `vertex_colors` (`Shader::surface_base`: the
  shading's base color without lighting), writers for PLY/OBJ/STL, `fit_bounds` (coarse search
  over growing boxes). App: `mesh_dialog.rs` (also the voxel mode); CLI: `rmb-cli mesh`.
- Texture colors (`MeshSettings::texture`, `mesh_texture.rs`): per-triangle atlas, two
  triangles per square cell (margin 1 texel, diagonal gap 2.5, so bilinear samples stay in their
  triangle; cells at least 6 texels, `max_triangles`); every texel: clamped barycentric point
  on its triangle, Newton steps onto the surface, `surface_base`. OBJ: `vt` per corner, `.mtl`
  with `map_Kd`; PLY: three vertices per triangle with `s`/`t` and `comment TextureFile`.
- Sparse sampling (`MeshSettings::sparse`, default on): `SparseField` wraps any `Field`; per
  layer of `BLOCK` (16³) blocks the CPU estimate at each block center (`empty_block`: estimate
  × `sparse_trust` > half diagonal grown by one sample + iso + a step) marks empty blocks;
  their samples get that lower bound, the rest goes to `Field::rects` (runs of blocks along x,
  merged down the block rows). Inside the fractal the estimate is 0, so inner blocks are always
  sampled. Check: computed samples touching a skipped block (in-plane ring, first/last slice
  against the layer below/above) must be outside, else `SPARSE_FAILED` and the exports run
  again densely (`fallback` in the results). `GridField::rects`: one submit per band of a
  rectangle (`grid2.y` = first column in `grid_main`), waits once per full-width band's worth
  of samples, one readback per slice. Identity with dense sampling: tests
  `sparse_sampling_matches_dense`, `sparse_voxels_match_dense`. `estimate`: 40-sample probe of
  the box (sampled share, surface cells, inside voxels, CPU seconds), shown in the dialog
  (background thread, keyed by shapes + march + grid) and printed by the CLI.
- `voxel_export.rs`: the same `Grid`/`Field`, three rolling layers (shell = filled with an
  empty 6-neighbor), colors only on shell voxels (the inside gets the layer's mean), PNG slices
  or MagicaVoxel (`VoxSpool`: models of 256³ (`vox_models`); the current band of 256 z layers
  spools 6 bytes per voxel into one file per model in `.<name>.parts-<pid>` next to the output,
  as the median-cut `palette` needs every color first; `finish` writes MAIN > SIZE/XYZI pairs
  (empty models left out), then for several models nTRN 0 → nGRP 1 → nTRN/nSHP per model
  (`_t` = corner + size/2 − grid/2, MagicaVoxel centers models on it) and LAYR 0, then RGBA.
  One model keeps the old layout. `limited`: at most `VOX_SCENE_MAX` (2048) per side, a
  resolution that is a multiple of 256 one less, so the voxels fill whole models).
- `mesh_simplify.rs`: `decimate` (Garland-Heckbert quadrics, heap with lazy deletion by
  vertex versions; link condition, no flips; vertices not on a single closed fan are frozen),
  after `refine`, before `vertex_colors`.

## Animation drivers

- `rmb_core::expr` (parser and evaluator, `noise`), `animation::Driver` (path, expression) in
  `Animation::drivers`; `AnimationPlan::scene_of` applies them last (`apply_drivers`: scene →
  JSON, `value_at` / `set_value_at`, back; formula parameters at their default come from the
  formula library, `param_default`). `drivable_values` lists the paths for the timeline's
  picker (`timeline.rs` › `drivers_ui`).
- Audio-reactive drivers: `rmb_core::audio` (ffmpeg decode, one-pole band split, RMS at 50 Hz,
  95th-percentile normalization, attack/release envelope) → `Animation::audio_levels` (stored
  in the scene); `AnimationPlan` feeds `audio/bass/mid/treble` (with the sound offset).
  `Animation::ensure_audio_levels` runs before CLI animate, queue jobs, network jobs and the
  export window; the timeline analyses a newly chosen sound in the background.
- Stills: `Animation::still_drivers` → `animation::still_scene` (frame 0, `value` = the scene's
  own value; the result has the flag off, so it is never applied twice). Called in
  `GpuRenderer::set_scene`, `CpuRenderer::new` / `set_scene_keep`, `save_render_ex`, the
  mesh/voxel exports and `GridField::new`.

## Timeline frame editing

- While paused, the document holds the current frame: `AnimationPlan::base_at` (blended
  keyframe values, a keyframe's own scene at its frame; no phases or drivers), loaded by
  `timeline.rs` `sync_frame` (`FrameBase`: frame, animation, scene as loaded; changes are kept
  when only the animation changes, dropped with a message when the frame changes). The view
  renders `AnimationPlan::finish_at` of the document (`Viewport::frame_view`, cached per scene
  and plan generation). "Apply to all keys": `animation::scene_changes` (JSON diff without
  the camera) → `apply_scene_changes` on every keyframe.

## Render queue

- `rmb_core::queue` (Queue, QueueJob with a scene snapshot or file, JobWhat
  image/animation/mesh/voxels, JobState; JSON; `Queue::network`), `rmb_gpu::batch::run_job`
  (one job: tiles, CPU fallback, animation through `render_animation`, mesh/voxels through
  `batch::export_mesh`, which the mesh dialog uses too). App: `queue_window.rs` (file
  `prefs::config_dir()/queue.json`, one job at a time on a thread, polled in `App::update`;
  export window "Add to queue" fills `Export::queued`, the mesh dialog `MeshDialog::queued`).
  CLI: `rmb-cli batch`.
- Network queue jobs: `rmb_net::queue::request` / `run_job` turn an image/animation job into a
  `JobRequest` for `server::run_job` (no protocol change). App: the clients picker
  `net_window::Clients` (shared with the network window; `queue_listens` keeps discovery on;
  the queue passes `busy = true`, as the previous job's busy flag lingers in the announcements
  and the server retries busy clients). CLI: `batch --net` (`net::batch_options`).

## Network rendering

- Clients (`rmb-cli --network`) broadcast an `Announce` (UDP 47810, also to 127.0.0.1) every
  2 s and listen on TCP 47811; the server (`server::run_job`) connects to the chosen ones.
  Messages: length-prefixed JSON, file/result messages followed by raw bytes (`proto.rs`).
  Version strings must match (`rmb_net::version`, bump `PROTOCOL` when messages change).
- Files: `rmb_core::files::visit` lists every file name of a scene (and its keyframes);
  `assets::prepare` makes them absolute and adds model sidecars (`files::model_files`) and the
  formulas' maps; clients store blobs by SHA-256 and recreate the server paths below
  `jobs/<id>/root` (`assets::mirror`, no `..`), maps in `jobs/<id>/maps` (`maps::set_dirs`).
- Work: pull-based (`Work::next`), tail duplication when an idle client is much faster
  (measured seconds per sample, hardware guess before), `Progress` replies may `Cancel`.
  Frames: `rmb_gpu::FrameRenderer` (one shader per job). Stills: `Samples { start, count }`
  with `start_at_sample` on the GPU/CPU renderer, summed on the server (`StillSum`), so the
  split render equals a single one. Results stay in the client's spool folder until `Ack`.
- Tiled stills (`JobRequest::tiles`, auto above `io::image::auto_tile`): `Unit::Tile { i }`
  over `render::denoise::TileLayout` (tile size and margin in `JobSpec::tiles`); clients
  render the region with all samples (`rmb_gpu::TileRenderer`, `CpuRenderer::set_tile`) and
  send it undenoised; the server's `TiledStill` denoises and pastes (`HdrImage::paste_tile`).
- Resuming (`resume.rs`): a marker `.rmb-net-job` with `resume::fingerprint` (spec without
  `job_id`, plus the output path) in the frames folder or `<output>.parts`. Same fingerprint:
  existing frames, `tile_NNNNN.bin` (own part, `encode_tile`) and `samples.bin`
  (`StillSum::save`: ranges + mean image; first range at once, then every 15 s) become done
  units; the missing sample ranges come from `sample_ranges`. Other fingerprint: the old
  pieces are removed. `finish` drops the marker / parts folder.
- `client::start_local` runs a client in-process ("this computer too", `--local`).

## Tiled renders

- `rmb_gpu::render_tiled_hdr` (layout `render::denoise::TileLayout`, regions by
  `TileRenderer`): equal-size tiles (edge tiles moved inward; one shader), uniform
  `tile` = left, top, full width, full height (`GpuRenderer::set_tile`). The kernel passes
  full-image pixel coordinates to `sample_image` and `eye_screen` uses the full size, so the
  rays and random numbers equal a whole-image render. Tile offsets are never baked
  (`uniform_words_never_baked`). With the denoiser, tiles get a `TILE_MARGIN` overlap and are
  denoised one by one; `io::image::save_render_ex(…, denoised = true)` finishes without
  denoising again. `io::image::auto_tile` decides Auto.
- The tile loop is `rmb_core::render::tiled` (`render` stitches, `save` writes a file) over a
  `TileSource`: `CpuTiles` (`CpuRenderer::set_tile`), `rmb_gpu::GpuTiles` (`TileRenderer`),
  and `FrameTiles` for animation frames above `auto_tile` (`FrameRenderer::render_region`
  with the animation's baked shader; `set_tiles` overrides). `tiled::save` streams PNGs band by
  band (`io::image::PngRows`, `HdrImage::rows_rgba8/16` with the band's `top` for the
  vignette) when `tiled::streams` holds: no bloom, streaks, chromatic aberration, flares
  (`flare::any`) or supersampling; failures and cancels remove the partial file.

## Image formats

- `io::image::save_render` with `ImageKind` (PNG 8 / 16 bit, EXR). EXR (`write_exr`, `exr`
  crate) takes `HdrImage::finish_linear` (denoised, display space decoded, no post). The GPU
  `aux` buffer's w components carry the summed hit distance (`aux_depth * aux_hit`) and hit
  count (`aux_hit`); `read_hdr` / `CpuRenderer::hdr_image` turn them into `HdrImage::depth`
  and `alpha`. The emission pass (`Traced::emission`, `aux_emission`, third vec4) is the first
  hit's `(base * emis + model_emis) * (1 - fog)` plus the halo, multiplied by the same keep
  factors as the color (water medium, clouds, weather, haze, spray); glows and visible lights
  stay out. It is not denoised; network tiles carry it (`encode_hdr`, 14 floats per pixel).

## Glossy reflections

- `Material::gloss`: `bounce()` (cpu.rs, march.wgsl) draws two random numbers for a GGX micro
  facet (`ggx_normal`) only when gloss > 0, reflects and refracts on it; reflections below
  the surface are mirrored back above it. The weight stays the reflectance.

## Water

- `Primitive::Water` (`compose.rs` `water_wave01` / `water_height` / `water_distance` /
  `water_look`, mirrored in march.wgsl): `detail` waves exp(sin - 1) from 2.5 × the wave
  length down to 1/80 (height ∝ wave length, `WATER_FALLOFF`), random phases and directions
  around the wind from `hash3`, deep-water speeds (√frequency), drag along the slope
  (`choppy` × 0.38); the sum is standardized (mean 0.4658, spread 0.3025 of exp(sin - 1)),
  so the height range does not depend on the number of waves. Slow domain warping (scale
  5 wave lengths) and wave groups (scale 7) keep wide views from repeating. The distance
  divides by `water_steepness` (measured; test `water_slopes_stay_below_the_distance_bound`).
  Parameters on the GPU in `Obj.prim` / `prim2`. Water reflects by itself:
  `Surface::mirror` / `Traced.mirror` = Fresnel (`water_fresnel`), used instead of the
  material's reflection amount in the bounce loop; `Program::has_water` turns on the bounce
  loop (GPU `WATER`, `is_water(j)` from codegen, `REFLECT`). Glints: shininess at least
  `WATER_SHININESS`. Animations add `speed` per second to `phase` (`color_speeds` key
  `o{k}.water`).
- Shore interaction: `Evaluator::orbit` (and codegen `compose_objects`) combines water
  objects after all others and passes the distance so far (`dry`, divided by the object's
  scale) as the shore distance `s`; the winning water orbit keeps it in `Orbit::shore` (GPU
  `Orbit.shore`) for `water_look`. `water_shore`: waves exp(sin - 1) running in along `s`
  (length `SHORE_LEN`, reach `SHORE_RANGE` wave lengths, crests bent by noise), steeper and
  higher toward the coast, collapsing at it; foam belt and breaking foam in `water_look`.
  The distance bound adds `water_shore_steepness` within reach and blends out beyond it
  (`dz / steep + x (1 - open / steep)`, no min/max switch: a kink there tilts normals).
  Parameters `a[8]` shore, `a[9]` spray (`Obj.prim3`); test
  `water_with_a_shore_stays_a_distance_bound` checks balls of the bound for sign changes.
- Spray (`Program::spray` = first water with shore and spray, GPU switch `SPRAY` /
  `SPRAY_OBJ`): a volume, not part of the distance. `Evaluator::orbit` stores the distance to
  everything but the water in `Orbit::dry` (GPU `Orbit.dry`, set at the end of
  `compose_objects`). The primary march of `trace` (`SteamPick::spray*`, GPU `spray_*`
  privates, one random number for the jitter) calls `spray_part` after every estimate: the
  ray part since the last point is skipped when the ends' `water_spray_gap` add up to more
  than its length, else sampled every `water_spray_spacing` (≤ `SPRAY_SAMPLES`), the shore
  distance interpolated between the ends (no extra fractal evaluations, hits unchanged).
  `water_spray_density`: plumes per grid cell (`water_plume_cell`), shot up after each wave
  where `water_spray_burst` is strong, widening and thinning out, leaning with
  `water_spray_drift`, jets from value noise over the direction from the plume's foot.
  Drops: per sample a DDA over the finer drop grid (`water_drop_grid`, rising with the time;
  `water_spray_drop`, ≤ `SPRAY_DROP_CELLS` cells), counted in the slice holding the closest
  approach, ≥ 0.7 px wide, `SPRAY_DROP_OPACITY`, glint `render::spray_glint`. Light
  (`render::SprayLight`, uniform `spray`): ambient from above + the first directional light
  (`spray_color`, forward lobe `SPRAY_FORWARD`), its shadow from one ray at the volume's
  weighted mean distance (`Shader::spray_shadow`; GPU: second part of the fog-scatter loop,
  which has the only `soft_shadow` call there; drops do not move that point, a drop in
  shadow would darken the whole plume). Composited after the fractal haze. Test
  `gpu_matches_cpu_*` with the shore scene.

- Water medium (`compose::WaterMedium` in `Primitive::Water::medium`, `Program::medium` =
  the first see-through water, part of the signature; GPU `MEDIUM`, `MEDIUM_OBJ`, uniform
  `wmed` from `renderer::medium_gpu`): `Evaluator::water_mode` / private `water_mode`
  (`WATER_SOLID`, `WATER_INSIDE`: the negated `water_body_distance` without spray, the air is
  the solid; `WATER_IGNORED`: 3e38, used by `soft_shadow` / `ambient_occlusion`, and by
  `distance_at_camera` / `zoom_ratio`, so navigation speed and Auto precision ignore the
  medium; picks start in `WATER_INSIDE` when the camera is under the water). The bounce
  loop keeps `in_water` (camera: `MediumFrame::depth` > 0, open sea without shore waves) and
  passes it to `trace` (`Seg::water`); at the medium's surface `water_at` gives reflection
  (`water_fresnel` above, `fresnel_exact` with TIR below) and `see` (passing share; foam is
  the only diffuse part), `water_bounce` picks one by share and refracts; the start point
  after a crossing steps on until `MediumFrame::clearance` ≥ 1.05 eps (no extra fractal call
  site: compile time). In water: no fog, background or visible lights; `medium_path` fades by
  `exp(-ext t)` and adds the water color lit from above (`water_top`) darkened by
  `exp(-fade depth)`, depth linear along the ray (closed-form integral, exponents kept ≥ 0
  for f32). Lit points under water: ambient × `exp(-fade depth)`, each light × `water_light`
  (Fresnel at a flat surface, `fade depth / cos`; lights under the water: `exp(-ext dist)`,
  bits in `wmed[1].w`). Tests: `render::cpu::tests`, `gpu_matches_cpu_under_water`; demo
  scenes: `cargo run --release -p rmb-core --example underwater_demo -- dir`.
- Caustics (`compose::water_caustic`, GPU same name, ten heights from one loop = one call
  site): the surface point a flat surface would refract toward the point, three points
  `caustic_step` apart refracted through the real wave normals (differences) down to the
  point's depth, brightness = 1 / |area ratio| (≤ `CAUSTIC_MAX`), contrast × strength ×
  exp(-depth / 4 wave lengths); jitter (two random numbers per wet light in the light loop)
  against aliasing. Light rays: `water_ray_distance` (by the mean extinction) +
  `water_ray_tint`, sharing the fog-scatter block's single `soft_shadow` call (a second call
  site doubled the compile time); their caustic lands at `RAYS_SHAFT` wave lengths below
  the entry point (`shaft` argument: the pattern stays constant along the light → shafts)
  with `RAYS_CONTRAST`. Scattering `WaterMedium::scattering` (murk + a little), phase HG
  `RAYS_FORWARD`. Medium scenes compile in ~14 s (11 s without caustics and rays).
- Bubbles and particles (`DropKind` in `MediumFrame::drops`, GPU `wmed[5..7]`):
  `water_drop` walks a 3D grid (Amanatides-Woo, `DROP_CELLS`) in the water's rigid frame
  (rotation + position, no scale: the GPU's deep zoom shifts world positions relative to
  the camera, so a world-anchored grid did not match the CPU); `drop_sphere` = one sphere
  per cell by `hash3` (well inside, so the first hit is the nearest; test against brute
  force). The grid rises along the water's z by `time × speed`. Plumes
  (`BubbleSource::Vents`, `MediumFrame::plumes`, GPU `wmed[8..14]`, `plume_density`):
  random vents per `vent_spacing` cell (3 × 3 checked) plus `Program::bubble_sources`
  (objects with `SceneObject::bubble_source`, in the water's frame), axes winding with the
  water-frame height; `plume_cell_hit` splits a plume cell into 2 × 2 × 2 sub-cells with a
  bubble each (inside its sub-cell, so the walk stays nearest-first). Ray-sphere by the closest
  approach (f32). `water_drops` composites after `medium_path` (farther first): bubbles by
  `fresnel_exact` (TIR rim), light from above + glint; particles 0.7 opaque. No random
  numbers. `WaterMedium::time` advances 1 per second in animations (phase `o{k}.medium`).
- Waterline: the ray starts on the camera's front glass (`waterline_point`, `lens` wide;
  only within two glass sizes of the surface, blended in over one, as its width shifts the
  view; test `water_far_below_leaves_the_fractal_alone`), in the water when that point is
  below the open sea; near the surface the first march
  leaves it; `waterline_shade` darkens the meniscus. `flat_lens`: rays starting in the water
  refract at the glass (normal = -forward, 1/ior) before the first trace. Lens drops
  (`lens_drop`, `lens_drop_shade`): screen-space grid (`LENS_DROP_CELL`, 3 × 3 cells, each
  column sliding down by its own speed × `time`) on glass points above the water, share =
  `lens_drops` × `lens_wet` (drops shrink near their own threshold, `LENS_DROP_SHRINK`, so
  they vanish one by one while drying). `cpu::lens_wetness` (1 when the camera left the
  water, linear to 0 over `dry_time`; spray ticks by `compose::water_spray_zone`) raises
  `lens_wet` in `AnimationPlan::scene_of` (from the frames' path) and in the preview
  (`viewport.rs` `LensWet`, camera history; quantized, as each change restarts the samples); the drop bends the ray (inverted view), darkens
  the rim and adds a sky-colored highlight after the bounce loop. `lens_drop_look` with
  `drop_focus`: out of focus a soft edge (three random numbers per sample inside a drop:
  look through it by the edge share, blur jitter) and a bokeh-like brighter center.
  Trails (`lens_trail`, GPU same, `wmed[9].y`): above each drop (in its column's sliding
  frame) up to the way it came (`time × speed`, at most most of a cell), narrower and
  fading upward; outside drops only, the same three random numbers for a small smear.
- `Primitive::Seabed` (`SEABED_KIND` 10, `seabed_height` / `seabed_distance`, GPU same):
  4 octaves of value noise + warped sine ripples; bound by the measured slope
  (`seabed_steepness`, test `seabed_stays_a_distance_bound`). Parts (`seabed_parts`, params
  a[5..12], GPU `prim2`/`prim3`, so `prim_de` takes `prim3`): in the ground-following frame
  (x, y, height above the ground; the shear stretches distances by ≤ 1 + steepness):
  `seabed_stones` (rocks and pebbles: one turned, partly buried ellipsoid per 2D cell, 3 × 3
  cells, bumps by a sine product) and `seabed_weed` (two ribbon blades per cell in noise
  meadows; exact strip distance divided by the axis/taper/twist rate). Far cells are covered
  by a fallback bound from the cell size. `Pattern::Seabed` (index 5, `seabed_color`) maps
  the nearest part to gradient ranges (`seabed_gradient`); `phase` += `sway_speed` per second
  (`color_speeds` key `o{k}.seabed`). Test `seabed_parts_stay_a_distance_bound`.
  Bounds must stay tight away from the parts: soft shadows read the estimate as the
  distance to the nearest surface (`d / (softness t)`) and have 160 steps, so a small
  fallback darkens and bands shadows. Each part's bound is at least its height gap
  (`max`), seaweed searches 5 × 5 cells with a cylinder cull and an edge-based fallback.
- Plants (`plants.rs`, `SceneObject::plants` on a seabed, `ObjectProgram::plants` =
  `PlantField`): stochastic L-system `expand` → turtle `draw` (round-cone branches, flat
  leaves) → `PlantTemplate` (height 1, BVH; cached by the growth settings, `template`) →
  `PlantField::nearest` (per species 5 × 5 cells of the seabed's local x/y, root on the
  ground under it, turn/size/sway per plant, cylinder cull, block-edge fallback; never the
  bare height gap, which is a flat plane to the soft shadows). Box distances in the BVH are
  divided by `PlantTemplate::norm` (the segments' bounds are divided by their slope).
  Colors: `color_value` returns `PLANT_COLOR + …` (`decode_color`: object, species, leaf,
  height), `Shader::gradient` / march.wgsl `gradient` decode it. GPU: `plant_de` /
  `plant_tpl` / `plant_seg`, data in `vols` (`renderer::plants_gpu`: object header word 0
  species count, 1 block offset; blocks of `PLANT_BLOCK` words), switch `PLANTS`, codegen
  `plant_de` after `prim_de` for seabeds with plants. Editor `rmb-app/src/plants_editor.rs`.
  Tests: `plants::tests`, `gpu_matches_cpu_under_water` (plants view). WGSL reserved words
  bit again: `patch`.
- Parametric L-systems: `expand` returns `Vec<Module>` (symbol + f64 arguments) or an error;
  `parse_modules` reads `F(l*0.8)`, arguments are `expr::Expr`; `PlantRule::params` /
  `condition`; a rule applies when its parameter count fits (or it has none) and its
  condition holds; the random pick draws only when some rule applies (classic systems keep
  their random sequence: test `classic_presets_grow_as_before` checks segment fingerprints,
  example `plant_fingerprint`). `draw`: an argument replaces the default length, angle
  (degrees, variation still added), radius (`!`) or leaf length. Templates only (CPU), so
  the GPU is unchanged. `PlantSpecies::check` (cached) for editor errors.
- Plants on any surface (`plant_cover.rs`; `Scene::plant_cover`, `SceneObject::cover`):
  roots baked per host (0 main fractal in its own coordinates, i + 1 object i in local
  coordinates) by an octree over the region (cells kept while `host_distance` < half
  diagonal), one candidate per spacing cell (share, 3D-noise patches), moved onto the
  surface along the gradient, kept when it stays in its cell (even density) and passes
  `max_slope`; axis = normal blended to up by `upright`, never closer than `MIN_OUT` to the
  surface. Background bakes like `mesh::request` (`request`/`get`/`generation`, key =
  host shape JSON + placement fields; a newer request for the same host cancels the older
  bake); `compose::load_models` also bakes plants. `CoverField` sorts roots into a CSR grid
  (cell ≥ 2 × largest reach, 3 × 3 × 3 search `CELL27`, block-edge fallback);
  `Program::covers` (`HostCover`); `Evaluator::orbit` joins them after the objects, before
  the water; a winning plant sets `Orbit::plant` (its color value, object
  `MAX_OBJECTS + cover`) and the host as `object`. GPU: `covers_gpu` (directory at
  `vols[31]`), `cover_union` / `cover_de` (one call site in `compose_objects`), switch
  `COVER`, uniform `cover` (sway phases). Deep mode drops main-fractal covers. Tests:
  `plant_cover::tests`, `gpu_matches_cpu_with_plant_cover`; demo scenes: example
  `plants_demo`. Plant color values keep the height below `PLANT_HEIGHT_MAX` (0.98): f32
  near 1e5 has steps of 1/128, 0.999 rounded up to the next species.
  Speed: one `SpeciesGrid` per species (cell 2 × its reach), the scan covers only the cells
  within best + reach (at most `COVER_SPAN` 1 beyond the point's cell); a shared grid sized
  by the largest species scanned hundreds of small roots per estimate (bulb close-up 1247 →
  562 ms). Level of detail `March::plant_detail` (pixels; `Program::plant_lod` = camera and
  detail × pixel angle, set by `CpuRenderer` incl. tiles; GPU uniform `cover[2].w`, 0 in mesh
  exports): `PlantNode::size` (thickest segment, `seg_size`), walks skip thinner nodes and
  segments; node stride 9 on the GPU (`PLANT_NODE`, `pnode_d2`; models keep `node_d2`).
  Measured 2026-11-27: 0.25 px 1.3x on the trees demo but twigs vanish (mean diff 2.7), so
  off by default.
- Speed (bench example: `--only plants,seabed` toggles; 2026-11-27, 640 x 360, baked): the
  searches skip cells by `cell_gap` before any hashing, scan `CELL_ORDER` nearest first,
  test the share before the patch noise, stop at the ground's distance (`limit`); the sway
  bound uses the rate at the highest reachable height. Underwater floor view 2040 → 1295 ms
  per pass, plant garden 1113 → 660 ms; plants are still ~70 % of it (GPU threads wait for
  the slowest lane in the BVH walks). `PLANT_STACK` 16 covers 4000 segments.

## Flocks and swarms

- `rmb-core/src/flock.rs` (`Scene::flocks`, ≤ `MAX_FLOCKS` drawn): boids simulated on the CPU
  in steps of `STEP` (1/60 s) from time 0 (`Sim::start` / `step`: the 7 nearest neighbors
  (`Neighbors`, cells of the view distance, index order) for separation, alignment,
  cohesion; value-noise wander; box / target / path goal (pull only beyond the packed
  radius, path tangent matched); one estimate ahead per boid and its gradient when nearer
  than the clearance; the sea (`Sea`: the plane, or around a planet the sphere of
  `Program::planet_sea`; fish below)). Around a planet up = away from its center (`up_at`:
  start headings, wander's halved vertical part, poses' up and banking, the birds' glide by
  climb); `Pose::pos` is f64 so the GPU upload relative to the camera stays exact; the editor
  adds flocks at `FlockKind::metres` just above the ground. Obstacles: `obstacle_scene` = the scene
  without flocks, plants (baked in the background: timing would change the motion) and water.
  Deterministic per thread count (rayon map over boids from the previous state).
- Cache per `sim_key` (motion settings + shapes; looks, time and colors left out):
  checkpoints every `CHECKPOINT` steps plus the latest state. `state_at`: within one
  checkpoint of a cached state it steps in the caller (renders: frames and motion-blur passes
  continue from `load`'s state), else a background job (`generation` bumps when it ends;
  `flock_poses` without `wait` returns the last poses of that flock meanwhile, preview only).
  `load` (from `compose::load_models`) waits.
- `poses`: position at the fraction between steps, heading = velocity, banking from the
  smoothed lateral acceleration, wing angle (birds glide by climb and a noise mood; fish: tail
  phase). `FlockField` (`Program::flocks`, signature `|flocks`, GPU switch `FLOCKS`): a CSR
  grid per flock like `plant_cover::SpeciesGrid`; `nearest` mirrors march.wgsl `flock_de`;
  joined in `Evaluator::orbit` after the covers, before the water (codegen: with
  `cover_union`), `object` 0 (main material), `Orbit::plant` / WGSL `pc` = `FLOCK_COLOR` +
  2 × flock + part + shade (below `PLANT_COLOR`), decoded in `gradient`. Shapes
  (`boid_shape` / WGSL same name): round cones and thin convex plates (wings with an elbow:
  `wing2`), exact except the fish bend and flattening (divided by their Lipschitz factors).
- GPU data: `renderer::flocks_gpu` in `vols` (word 30 of the first header → directory); the
  upload key is `FlockField::key` (content hash, not the Arc address). Deep zoom drops
  flocks. Tests: `flock::tests` (`flocks_fly_around_a_planet`), `gpu_matches_cpu_with_flocks`,
  `gpu_matches_cpu_with_flocks_on_a_planet`; example `flock_demo`.

## Sky

- `rmb-core/src/sky.rs` (`Scene::sky`, `BackgroundMode::Sky`): analytic single scattering
  per channel (Rayleigh/Mie optical depths as RGB, Kasten-Young air mass, HG Mie phase per
  channel, isotropic `MULTI` fill). `SkyFrame::new` precomputes per frame: the sun's light at
  the ground (`sun_light`, full air mass) and at the scattering air (`sun_air`: half the air
  mass, at most `SUN_PATH_MAX`, so low suns do not black out hazy skies); ozone (`OZONE` ×
  `Sky::ozone`) absorbs along the full sun path in both (blue dusk); twilight fades over 18°
  below the horizon. `radiance` = air + sun disk + stars (`star`: hash grid, `STAR_CELLS`);
  `air` leaves out disk and stars and is the fog color with `Fog::from_background` (else the
  sun shines through the fog on surfaces in front of it). Ground below the horizon: haze
  toward the horizon + ground color × `sun_light` × `GROUND_LIGHT`.
- GPU: uniform `atmo` (8 vec4, `renderer::sky_gpu`), march.wgsl `sky_radiance(d, sources)`
  mirrors `radiance_ex`; background mode 3 in `bg_top.w`. No compile switch (small code).
- `sync_sun` writes the sun into light 1 (directional, world-relative, color normalized,
  intensity from the ground light × `sun_light_strength`; adds light 1 when there is none)
  and the ambient light (`hemispheres`: cosine-weighted averages of `air` above and below,
  48 fixed directions) as the ambient sky / ground colors; `Lighting::ambient` stays the
  user's and scales them (the inspector sets it to 1 when the sky starts driving). A stand-in
  for the World item "the sky lights the scene like an HDRI". Called by the app every frame,
  by `AnimationPlan::scene_of`, and through `animation::still_scene` (returns a synced copy
  when it changes light 1), so every renderer and export sees the same light.
- `Sky::day_speed` → phase `sky.time` (hours per second). Editor `rmb-app/src/sky_editor.rs`
  (CPU strip preview, cached in egui temp data). `cargo run --release -p rmb-gpu --example
  sky_sheet -- out.png [--panorama]` renders all presets at six hours (judge model changes);
  `rmb-core` example `sky_demo` writes the manual's sunset scene. Test
  `gpu_matches_cpu_with_the_sky`.

## Clouds

- `rmb-core/src/clouds.rs` (`Sky::clouds`; `Program::clouds` → GPU switch `CLOUDS`, part of
  the signature): a slab between `base` and `base + thickness`. Density (Nubis scheme) =
  coverage (regional variation from a large-scale 2D slice, fading out toward coverage 1) ×
  height `profile` (type 0 stratus .. 1 cumulus .. 2 cumulonimbus, anvil spread) remapped
  against the Perlin-Worley shape, eroded by three Worley octaves (`fine`; light and shadow
  rays skip it). All noise from one baked 64³ volume (`volume`, 4 × u8 per texel, built once
  from `hash3`, deterministic); the GPU reads the same bytes from the `maps` buffer under
  `NOISE_KEY` (64 × 4096 texels; `renderer::upload_maps`), `cloud_noise` = `noise`
  (trilinear, wrap).
- `march`: 48 steps between the ray's start and its hit or the slab's end (≤ `reach`), one
  jitter number per traced ray (drawn in `trace` only with clouds, after the fog scatter),
  light march toward the sun (6 doubling steps from `light_step` = 0.025 × min(size,
  thickness), so low suns still light the clouds), dual-lobe HG `phase`, 3 multiple-
  scattering octaves, powder, ambient `amb_down`→`amb_up` (clear-sky `sky::hemispheres`) by
  height, aerial fade toward the sky's `air` by the mean depth. Open-sky rays add cirrus
  (2D, behind) and a far deck beyond `reach` (opacity from the coverage); rays below the
  horizon get the deck's shade; under a closed deck the air color is dimmed.
- `shadow` (8 steps, shape only): `trace` multiplies light 1's shadow (lights loop and fog
  scatter) when `cloud_sun` (clouds' shadows + sky drives light 1). `clouds::hemispheres`
  averages the sky through the clouds from the origin (48 directions, cached on the frame
  values) → `sync_sun`'s ambient colors.
- Deep zoom: `shifted_scene` stores the shift in `Clouds::origin` (not saved); every cloud
  function adds it back (`CloudFrame::origin`, uniform `cloud[9]`).
- Curvature: `Clouds::planet_radius` → `CloudFrame::curve` = 1 / 2R; `height` = z + (x² +
  y²) × curve (paraboloid, f32-safe) for density, the noise's z and the profile; `slab` =
  first stretch between the two curved heights from the roots of a t² + b t + c (`roots`,
  stable form); cirrus the same. View steps t = t0 + len × x^pw with pw up to 2 for long
  paths (`size` in `cloud[5].w`, curve in `cloud[9].w`). Storm bolts start at the curved
  base (`Chunk::split` per chunk).
- Animation: phase `sky.clouds` (1 per second) → `Clouds::time`; wind offset = direction ×
  speed × time, `evolve` = evolution × time (detail z offset).
- GPU uniform `cloud` (10 vec4, `renderer::clouds_gpu`). Cost (2026-11-28, laptop):
  compile +0.6 s (5.5 vs 4.9 s with water), a sky-heavy 960 × 540 frame +20 %. Test
  `gpu_matches_cpu_with_clouds`; `sky_sheet --rows clouds [--panorama]` renders the presets.

## Thunderstorms

- `rmb-core/src/storm.rs` (`Sky::storm`; `Program::lightning` → GPU switch `LIGHTNING`):
  `strikes` (Random: slots of 60 / rate s, one strike per slot from `hash3` — offset,
  place, kind, shape seed — at most `MAX_STRIKES` active; Fixed: one bolt at direction /
  distance / variant, `stage` × `DURATION`), `envelope` (2–4 return strokes, decay 0.03 s,
  continuing current, tail fade; branches follow only the first stroke), `bolt` (main
  channel by midpoint displacement, 6 levels; up to 10 branches of 4 levels; ≤
  `MAX_SEGMENTS`), `StormFrame::for_scene` (segments in scene coordinates = world −
  `Storm::origin`, chunks of `CHUNK` with bounding spheres incl. the halo, envelope folded
  into the segment weights, cloud lights, the brightest strike's scene light).
- Scene light: `render::Frame::new` appends a line light (bolt) or point light (cloud flash)
  after the user's lights when there is room (all renderers, shadows, water get it). The
  ambient flash: `sky::sync_sun` adds `StormFrame::fill` to the ambient sky / ground colors.
- `glow` in `trace` (CPU and GPU, no random numbers): per segment the closest distance to
  the ray part (`ray_segment`; faded by a Gaussian of how far the unclamped closest point lies
  behind the hit, in halo widths, so surfaces in front hide it), core at least 0.75 px wide (`pixel_angle`, energy kept) +
  halo; maximum per side of the cloud base (above: added before the cloud composite, below:
  after). `cloud_light` adds the strikes' light per cloud sample in `clouds::march`.
- GPU: segments in `lut` from `LUT_BOLTS` (`renderer::bolts_gpu`, `BOLT_CHUNK` = 34 entries
  per chunk), uniform `storm` (`storm_gpu`). Phase `sky.storm` (1 per second) →
  `Storm::time`. Compile time: no measurable change. Test `gpu_matches_cpu_with_lightning`;
  example `sky_demo --storm`.

## Sky environment light

- `rmb-core/src/sky_env.rs`: `bake` = radiance map 64 × 32 (equirectangular: x around from
  +x, y from zenith to nadir; `sky::air` through `clouds::march` from the world origin, no
  sun disk) + irradiance map 16 × 8 (cosine-weighted mean radiance around each normal, solid
  angle per row; same units as the hemisphere colors). `for_scene` caches on the sky and
  cloud frame values. `active` = Sky background + `sun_light` + `Sky::environment` (around a planet: near the ground, see Planet).
- Use: classic ambient `mix(ground, sky, hemi) + irradiance(n)`; in environment mode
  `sync_sun` writes only the lightning fill into the ambient colors (so the mix carries the
  flash). Path tracing `environment(d)` adds `radiance(d)`; `water_top` adds
  `irradiance(up)`. Background-image ambient still overrides. GPU: maps in `lut` from
  `LUT_ENV` / `LUT_IRR` (bolts after them, `LUT_BOLTS`), uniform `env[0]`, `env_lookup`.
- `Sky::sky_only`: `render::Frame::new` keeps only light 1 (+ lightning).

## Weather

- `rmb-core/src/weather.rs` (`Sky::weather`; `Program::weather` → GPU switch `WEATHER`;
  `Weather::active`). `WeatherFrame::for_scene(scene, light)` with `light_level` (ambient
  from above: `sky_env` irradiance or ambient colors, + 0.25 × light 1; shared by CPU and
  `renderer::weather_gpu`, uniform `weather`).
- Particles: grid of `cell` (radius × `kind_cell`) moved by fall × speed × time; one
  particle per cell (`hash3` < share = intensity × `kind_share`), inside its cell with its
  streak (rain: speed × 1/50 s, ≤ 0.6 cell); `particles` walks cells (Amanatides-Woo, ≤
  `MAX_CELLS`) up to the hit or `reach`, coverage at least ~0.7 px (energy kept), near fade
  from 20 to 60 radii, front-to-back. `haze` beyond the reach up to the cloud base; `mist`
  = exponential height fog, `mist_depth` in closed form (exponents ≤ 60, open rays: up
  finite, level/down opaque). Composite in `trace` after the clouds and the low bolt glow:
  haze, mist, particles (no random numbers).
- Surfaces (`Shader::weather_surface`, GPU in `trace` after the water block): water hits get
  the `ripples` slope × `RIPPLE_TILT` on the shading normal (reflections use it); others
  `wet` (darker, more specular, sharper highlight), splash glints from `ripples` on wet
  ground, `snow` (tilt by `snow_slope`, value-noise patches) → snow color, dull highlight.
- Lens drops: one block after the medium setup in `sample_aux` / `sample_pixel` takes the
  larger share of the medium (above the water) and the rain (`WeatherFrame::lens_drops`,
  uniform `weather[9].w`), with their time, trails and focus; same random numbers.
- Test `gpu_matches_cpu_with_weather`; `sky_sheet --rows weather`; `sky_demo --rain|--snow`.

## Night

- `rmb-core/src/night.rs`: `Sky::moon` / `milky_way` / `aurora` → `NightFrame` (part of
  `SkyFrame`, built in `SkyFrame::new`); GPU uniform `night` (19 vec4, `renderer::night_gpu`,
  layout in march.wgsl `U`). Sky values are linear light: night levels (`MOON_AIR`,
  `MOON_LIGHT`, `MILKY`, `AURORA`) were tuned on rendered (sRGB-encoded) images, not raw.
- Moon: `moon_dir` follows the sun by its phase (`solar_enu` at day + phase × 365.25, hour −
  phase × 24) or is placed by hand; disk = sphere normal lit from `moon_lit` (between the
  viewer's side and behind, turned toward the sun), Lommel-Seeliger-like, maria from `fbm`
  in the moon's frame; it covers the stars. `sky::atmosphere_moon` adds the moonlit air
  (same phase functions, `moon_air`); stars dim by the sun's air (×20) and less by the
  moon's (×4). `sync_sun` gives light 1 to the moon when its light is the stronger.
- Milky Way: Gaussian band around `milky_pole`, core along `milky_a`, `fbm` mottle and dust
  lanes stretched along the band; boosts the 140-cell star share and adds a faint
  `FAINT_STAR_CELLS` layer (`sky::star` / `sky_star` with salt and brightness).
- Aurora (`Program::aurora`, switch `AURORA`): `AURORA_STEPS` samples through a slab at
  heights 1..1 + height above a flat plane; ridged value noise stretched along the curtains,
  rays independent of height, sharp lower edge; dither per direction (`hash3` of d × 20000).
  Phase `sky.aurora` → `Aurora::time`. Not in `sky_env` (sources only, like stars).
- Window lights (`Scene::windows`, `Program::windows`, switch `WINDOWS`; none in deep
  zooms): `window_light` in the surface shading after the weather, added to the colored
  emission (`model_emis`); not on water (mirror), plants or flocks (`Orbit::plant` / `pc`),
  other objects only with `objects`. Cells on the face's dominant x or y axis and z; lit by
  `hash3` < share (dusk lowers the share, so windows switch on in a fixed order); far cells
  (pixel ≥ cell) fade to the mean light. Phase `windows` → `WindowLights::time`.
- Uniforms are baked into the shader as constants: divide by `max(…)` of a setting, or the
  shader fails to compile when it is 0. Test `gpu_matches_cpu_at_night`; example
  `night_demo` writes the manual's scenes.

## Model library

- `rmb-core/src/assets.rs`: the embedded pack `assets/library.rmbp` (`RMBP`, deflated body:
  credits, entries; each asset its own deflated record, decoded on first use; positions and
  texture coordinates u16-quantized, textures JPEG, alpha distance maps u8). Build:
  `python3 tools/assets/convert.py [--force] [names]` (Blender 5 headless from
  `../Blender`, `tools/assets/blender_export.py` → `target/assets/*.json`, then the
  `make_assets` example; manifest `tools/assets/library.json`, sources `../3D_Objects_CC0`,
  not in the repo). `make_assets … sheet.png` writes a contact sheet (check after changes).
  CC0 sets carry no author names; only CC-BY / link-request sets are credited (About,
  README, manual).
- Model plants (`PlantSpecies::model`, `PlantSpecies::model_preset`): `PlantTemplate::
  from_model` turns pose 0 into triangle segments (`PlantSeg::tri` → `PlantTri`: texture
  coordinates, `alpha_scale`, texture or color code), sharing the BVH, LOD, far volumes and
  placement with L-system plants. Distance: nearest point c of the triangle (`tri_closest`),
  `sqrt(|p − c|² + (alpha distance at c × alpha_scale)²)` (valid since c is the projection
  onto a convex set; `alpha_scale` = 1 / largest singular value of the plane → texture map,
  0 when the texture coordinates cross a texture edge). The winning triangle's texture color
  (bilinear in sRGB) becomes a 7-bit-per-channel code: color value `MESH_COLOR` + code
  (plant_de / cover_root return 2 + code in `z`; far-volume codes likewise), highlight ×
  `MESH_SHINE`. GPU: switch `MESH_PLANTS`, triangle records kind 2 with an extras offset in
  word 11, textures and alpha maps after the species' nodes (`species_block`). Tests
  `model_plants_stay_a_distance_bound`, `gpu_matches_cpu_with_model_plants`; example
  `model_plants_demo`. App: `model_library.rs` (thumbnails, a few per frame; picker; credits).
- Model flocks (`Flock::model`, `flock::flock_model`, cached `FlockModel`): one template per
  pose (`PlantTemplate::from_mesh` without far volume) in the boid frame (x ahead, y left, z
  up, body length 1 along x, centered on the bounds; `model_heading` per animal, as the
  files differ). `poses` stores the beat's pose index in `Pose::angle` (exact on both
  sides); `FlockField::nearest` / WGSL `flock_de` search that pose's template; hits are
  `MESH_COLOR` + code. GPU: flock block words 20 (pose table: nodes, node count, segments)
  and 21 (pose count), textures shared by the poses. `Program::mesh_plants` also covers
  model flocks. The Vampire bat is the Frost bat's mesh with the vampire textures (its own
  rig ignores the action in Blender 5).

## Landscape

- `rmb-core/src/landscape.rs` (`Primitive::Landscape`, `LANDSCAPE_KIND` 11, 16 params: GPU
  `prim`, `prim2`, `prim3` and `julia` — primitives also carry their kind in `frac.x`):
  quintic value noise with gradient (`noise_d`), up to 10 octaves turned 37° and doubled,
  ridges `1 - 2|n|`, erosion = 1 / (1 + k |sum of the smooth noise gradients|²) (the ridged
  gradient jumps at crests, which made the height jump), warp, terraces on the first
  `BASE_OCTAVES` octaves only (finer detail on top: halves the slope bound), island = smooth
  blend to a floor below the sea over a noise-jagged coast. `bounds` (steepest slope,
  highest point) is computed per call (cheap); `SLOPE_SHARE` scales the worst-case octave
  sum to the measured maximum (test `landscape_stays_a_distance_bound`, ratio 0.58).
- `Program::for_scene` replaces the sea level (`a[7]`) by the first water's mean plane in
  the landscape's frame. `Pattern::Landscape` (index 6, `landscape_color`): slope from
  forward differences over 1 % of the size; ranges sand/grass/rock/snow of the gradient.
- Plants (`PlantField::on` with the kind, the zone pattern size = own material's pattern
  size or 1, the phase from `Landscape::phase`; GPU phase in `comb.x`, zone size `mat2.z`,
  `plant_de` takes the kind and all four parameter blocks): the root's ground is
  `landscape_height`; a root grows when its height above the sea is in the species'
  range and `landscape_zone` (the color rules: zone, slope) allows it (skipped when all
  zones and any slope; species block words 26..29). Culling on hills: `top_at(r)` = height
  under the point + steepest slope × r instead of the highest peak (233 → 110 s on the
  forest demo; each kind still costs about as much as the bare scene). Land presets are
  listed first (`PlantSpecies::land_preset_names`); plant cover excludes landscapes.
- Far plants (`plants::FarVolume`, baked with the template): the plant's exact distance
  sampled at `FAR_N`³ voxel centers (two empty layers around; exact everywhere — a capped
  value made whole boxes surface once the pixel-sized hit threshold exceeded the cap), four
  thickenings `radius` calibrated by bisection so the thickened form covers `FAR_LEVELS` ×
  the full plant's coverage in views along x, y, z (sphere-traced rays), color codes per
  voxel propagated outward from the loosest form (far hits land up to a pixel off it).
  `PlantField::nearest`: plants shorter than `far_size` (`Program::plant_far_size`, uniform
  `cover[2].z` = `March::plant_far` × pixel angle) use `distance(p, level)`; between 1 and
  `FAR_BLEND` × the full and far distances blend. The level comes from one random number
  per sample drawn before the first trace when `Program::far_plants` (CPU thread-local
  `plants::set_sample_u`, GPU `plant_u`, switch `FAR_PLANTS`). Coverage-iso and gradient
  bounds were tried first: the bound was below a pixel inside every box (cubes), coverage
  levels hugged the trunk (pillars).
- Simple plants in shadows (`March::plant_simple_shading` → `Program::plant_simple_shading`,
  which also turns on `far_plants`): `Shader::soft_shadow` / `ambient_occlusion` set
  `Evaluator::simple_plants` (GPU private `simple_plants` from uniform `cover[3].x`), and the
  plant search then gets an infinite far size, so every plant takes its far volume.
- Root cache (`plants::RootCache`, `PlantField::attach_root_caches` in `Program::for_scene`
  after the sea level): per landscape species `ROOT_CACHE_CELLS`² cells around the camera
  (moves after a quarter), ground height or `NO_ROOT`, baked on a thread (`root_bakes`,
  `root_generation` in the renderer's rebuild check; `load_models` waits). GPU: species block
  word 31. The plant color test lets a plant win within the hit's threshold (small far
  plants next to the ground).
- Grazing rays toward the horizon need many steps; the app raises `max_steps` to 1000 and
  `max_distance` to 200 when a landscape is added. Test `gpu_matches_cpu_with_landscape`;
  example `landscape_demo` (manual pictures through `make_manual_examples.py landscapes`).

## Planet

- `rmb-core/src/planet.rs` (`Primitive::Planet`, `PLANET_KIND` 12, once per scene; params:
  height, size, detail, erosion | ridges, warp, seed, sea level | sand, snow line, rock
  slope, snow | radius, polar caps, roughness, fractal relief id = GPU `prim`, `prim2`,
  `prim3`, `julia`):
  3D quintic value noise with gradient (`noise3_d`, seed salt added to z), up to 24 octaves
  turned by `TURN` and doubled, erosion by the tangential part of the summed gradients,
  ridges, 3D warp. Heights from the radius (mean ground). `bounds` like the landscape's
  (`SLOPE_SHARE` from test `planet_stays_a_distance_bound`, ratio ~0.59); the distance is
  `(r - R - h) / sqrt(1 + (steep R / r)²)`, the sphere bound far away.
- LOD: `planet_detail(a, footprint)` keeps octaves whose features are ≥ `LOD_PIXELS` (2)
  pixels; footprint = pixel angle × distance to the camera / scale (`Program::planet_lod`,
  set by `CpuRenderer` like `plant_lod`; GPU `u.planet[1]`, zeroed in mesh exports; picks
  and `primitive_distance` use full detail). Colors (`planet_zone`, shared rules
  `landscape::zone_rules` / WGSL `land_rules`) use the ground height under the hit, not the
  hit's radius: from far away the hit stops up to a pixel above the ground.
- Sea: `Program::for_scene` makes the first water curved when a planet exists: its
  transform becomes the planet's (own scale kept), `a[12]` = (R + sea level) × planet scale /
  water scale. `compose::water_point` / `water_level01` / `water_faces`: the waves on the
  cube face of the direction (orthographic face coordinates, distances shrink), faces
  blended within ~3° of an edge keeping the waves' spread (`WATER_FACE_SLOPE` in the bound,
  test `curved_water_stays_a_distance_bound`). No medium, spray or `sea_plane` with a planet.
- Air (`planet::Atmosphere` on the primitive → `PlanetFrame` in `Frame::planet`, uniform
  `planet[6]`, switch `PLANET`, signature `|planet`): Rayleigh (Earth's vertical optical
  depth per channel × density × tint over scale height thickness / 8) + Mie haze (scale
  height thickness / 40, HG 0.76), `steps` midpoint samples dithered by `air_jitter` (hash of
  the direction, no random numbers), sun optical depth by 6 quadratic steps (0 behind the
  planet), at the end of `trace` on every ray part outside glass and water. The sun (first
  directional light) is multiplied by `sun_transmittance` in the lights loop; ambient ×
  `daylight` (night light on the night side). Test `gpu_matches_cpu_with_a_planet`; example
  `planet_demo` (manual pictures: `make_manual_examples.py planets`).
- Space (phase 2): `planet::scene_planet` finds the planet; `SkyFrame::for_scene` →
  `new_ex(sky, star_visibility)` sets `space` (no flat air, no ground, sun never sets, stars
  × visibility, no moon halo / moonlit air / aurora; GPU unchanged, the uniform values do it).
  `sync_sun` in space: light 1 unreddened, ambient sky = `PlanetFrame::noon_sky` (day sky over
  the subsolar ground), shaded × `daylight`; the ambient's up axis is radial (CPU and GPU).
  `sky_env` around a planet only below `LEVEL_ALTITUDE` (`active`): `planet_env` bakes at
  the camera snapped to `PLANET_REBAKE` (2 km; height snapped too) with `bake_planet` (air
  by `PlanetFrame::air`, ground sphere lit × `GROUND_SUN`, cloud shell), divided by the
  daylight there, as the shading multiplies the ambient by `daylight(p)`; `sync_sun` then
  writes only the lightning fill. Aurora around a planet: `PlanetFrame::aurora`
  (`AuroraShell`: rings `AURORA_RING`° × distance from both poles of the planet's axis,
  `AURORA_WIDTH`° × spread wide, shell from `AURORA_LOW` km to × (1 + height); uniform
  `planet[6..8]`), `aurora_light` in `trace` before the air (two stretches cut by the lower
  sphere, `AURORA_STEPS` each, noise over the plane across the axis: no seam; WGSL
  `planet_aurora`); `NightFrame::aurora_planet` (night[13].w) turns the sky's aurora off. `space_sky` sets a scene up (app Add › Planet, demo, tests).
- One planet metre = `PLANET_METRE` (2e-6) of the radius (a 500 km world): clouds' base,
  thickness, size and wind are kilometres (`CloudFrame::for_scene` scales a copy), the
  weather's lengths metres, its mist base over the sea level (`WeatherFrame::for_scene`).
- Clouds shell (`CloudFrame::center/radius/axis`, `shell()`; uniform `cloud[10..11]`, WGSL
  `cloud_shell()` = PLANET && radius > 0): height = |p − c| − R, `slab` on squared radii,
  coverage `cover_shell` (weather systems: `SHELL_OCTAVES` 5 octaves of noise on the
  direction, warped by the turned gradient of a slow field (swirls) and stretched along the
  latitude circles, each faded and skipped once smaller than a pixel (`rs` = radius in cloud
  sizes); latitude bands along the planet's axis; place terms and the shape tile's shift
  skipped when faded), wind = 3D offset. LOD: `footprint` (camera, pixel angle from the
  frame, GPU `u.planet[1]`) in cloud sizes; over fp 0.25..0.75 the shape turns into the far
  model: a column as opaque as the covered share (optical depth -ln(1 - `FAR_COVER` cov),
  spread by the profile; `CloudFrame::far_col`, uniform `cloud[11].w`); flat skies keep the
  mean × `FAR_THIN`. Detail out over 0.05..0.15. Per sample `sun_transmittance` and `daylight` of the planet's
  air (CPU: `cf.planet` from `Frame::planet`). No deck or reach on a shell. Cirrus shell
  (`cirrus_shell`, radius R + `cirrus_height`): in front of the cumulus when the camera is
  outside it, streaks squeezed along the axis, patches `noise3_d(dir × 4, 530)`, blended to
  `CIRRUS_MEAN` over fp 0.08..0.3; its `daylight` is taken on the ground under it (the shell
  may lie above the air's top, where `daylight` is 1).
- `planet::Anchor` (`for_scene`: center, ground, ground frame at the camera snapped to
  `ANCHOR_GRID` 50 km, km): a flat frame in planet km bent onto the sphere (`world`), with
  `surface(x, y)`, `flat(p)` (inverse on the ground). Lightning around a planet:
  `StormFrame::for_scene` lays the strikes out in it (lengths in km, bolts end at `surface`;
  Fixed bolts offset by the camera's `flat` position, Random ones stay on the anchor; scene
  light × km², as lights fall off by world distance²), `StormFrame::planet` (center, ground) makes
  `height` radial for the splits (GPU `storm[6]`). Test
  `lightning_strikes_the_planet_ground_and_stays_in_place`, GPU case 3 of
  `gpu_matches_cpu_around_a_planet_with_weather`.
- Weather: `WeatherFrame::local` = frame of the ground at the camera (east, north, up; exact,
  not snapped) for the haze, the mist and the faces' tilt (`to_local` / `dir_local`; WGSL
  `weather_local` / `weather_dir`, uniform `weather[10..13]`). Particles, snow patches and
  rain rings use `WeatherFrame::lat` (`Lattice`, also without a planet): fixed in the world,
  axes = ground frame at an anchor snapped to `planet::ANCHOR_GRID` (50 km; world axes without a
  planet), positions `basis · (p − cam)` plus the camera's integer cell + fraction per use
  (`part` after the fallen way, `patch`, `ring`; i32 bits in `weather[14..20]`), so nothing
  jumps as the camera flies and f32 stays exact. `render::value_noise_at` / WGSL
  `value_noise_at` take the integer cell. Test `the_weather_works_over_the_ground_under_the_camera`.
  None above the cloud base (no clouds: a quarter of the air).
- City lights: `planet::city_light` (WGSL `planet_city_light`) instead of `window_light` on
  planet hits (`Program::planet` / WGSL `frac.x == 12`): low land (sea .. 60 % to the snow
  line), clusters of 3D noise at 40 / 200 / 1000 per radius (faded terms widen the threshold),
  coast weighting, dots in cells of `CITY_CELL` radii, mean from afar; dusk by the local sun
  (`WindowFrame::planet_dusk`, `night[18].z`; the global dusk is off with a planet). Tests
  `around_a_planet_*`, `city_lights_*`, `the_clouds_wrap_*`, `the_weather_works_*`, GPU
  `gpu_matches_cpu_around_a_planet_with_weather`.
- Precision (GPU): around a planet `GpuRenderer::render_program` renders
  `render::shifted_scene(scene, camera)` without df64 (`Program::origin` = world position of
  the GPU origin; deep zoom sets it too). `planet::NearFrame` keeps the camera's values in f64
  and the shader (`planet_distance_near`, uniforms `pnear[235]` / `pcell[58]`, layout in the
  `U` struct) adds small deltas: exact altitude `(A + s2) / (r + rg)`, each octave's lattice
  as integer cell + fraction at the camera, the warp and the first `NEAR_TAYLOR` (12)
  octaves' smooth noise and erosion gradient as 2nd-order Taylor series around the camera's
  base point (while `|db| · zone · 2^k < 1`, `NEAR_ZONE`; ridges and erosion applied exactly
  in difference form), the finer octaves directly. `OCTAVES` = 24 (Detail up to 24, ~cm on the
  presets; old scenes keep 16). Flocks simulate unshifted and are shifted at upload; shimmer,
  film, volumetric dust and window lights add `u.origin`; cloud shell `center` is world,
  `planet::Anchor` stays in scene coordinates; `WeatherFrame::origin` is zero around a planet;
  the `sky_env` planet cache key is shift-invariant. Mesh export (`grid_only`) stays unshifted.
  Tests `near_frame_matches_the_distance` (f64 mirror of the WGSL, < 1e-3 px),
  `gpu_keeps_a_planet_ground_exact_close_up`, `cpu_planet_renders_do_not_change_with_the_shift`.
- Fractal relief (phase 4, `planet_relief.rs`, `Primitive::Planet::fractal`): Julia /
  Mandelbrot set through the stereographic projection from local −x (plane center at +x),
  field `2 exp(−d / width) − 1` (d = distance estimate in radians, 1 inside). Baked per shape
  into a cube map (`FACE` 512 + `BORDER` 16 per side, faces blended within `BLEND` of an
  edge), read with the uniform cubic B-spline on CPU and GPU from the same f32 texels (GPU:
  `maps` under `RELIEF_KEY`, `relief_field`). Param 15 = registry id (`planet_relief::id`,
  registered and baked in `params()`; `get` / `of` look it up, thread-local last hit). Height
  = amount × height / 2 × field; `bounds` adds its range and `ReliefMap::slope` (steepest texel
  step per radian × 1.25). Near the camera `NearRelief`: per face the camera's texel cell +
  fraction, offsets in difference form `(d_s c_n − c_s d_n) / (q_n c_n)`, texels minus the
  camera's f32 value (`pnear[199..205]`, `pcell[27..32]`; `pnear[205].w` = the height over the
  ground before any octave, also folded into every `NearTaylor::above`). Bakes never block on
  another thread (rayon workers bake serially): a worker waiting on a lock or `OnceLock` whose
  holder needs the pool deadlocks it (it hung `clouds::volume` before; now set-once without
  waiting). Tests `planet_relief::tests`, fractal planets in the `planet::tests` bound and
  near-frame tests, GPU `gpu_matches_cpu_with_a_fractal_planet`.
- Plants (phase 4, `plants/planet.rs`, `PlantField::nearest_planet`, WGSL `plant_de_planet`):
  species lengths in metres (`PlacedSpecies::scaled`, `PlantField::unit` = radius ×
  `PLANET_METRE`; editor `Place::Planet`, `PlantSpecies::in_metres`). Roots on one lattice per
  cube face (`planet_relief::face_axes`): U = R atan(s/n), V = R atan(t/n); a face owns roots
  with |U|, |V| < R π/4 (`owned`, whole cells + fraction so CPU and GPU agree); per species
  every face with n > 0 whose plane gap `(max − n) / √2 · min(R − top, r)` minus the reach can
  beat the best is searched (5 × 5 cells), salt + `FACE_SALT` × (face + 1). Offsets to roots
  come from the lattice offset times `lattice_axes` at the point (no f64 positions needed);
  culls scale lattice lengths by `LATTICE_SHRINK` / `LATTICE_STRETCH` (test bounds the
  stretch). Root z = alt(q) − h(root); GPU: `planet_distance_near` leaves `pn_*` (offset,
  alt, dalt, detail, ground under q) for the call right after it, roots without cache use
  `planet_above_near(d + T)` + dalt(q) − dalt(d + T). Camera lattice per face and species:
  cells `pcell[33..56]`, fractions `pnear[206..229]`, edge `pcell[57]` / `pnear[230..233].x`,
  `pnear[230..233].y` = camera alt − cache base, `pnear[234]` = face mask, metre. Root caches
  (`attach_planet_root_caches`): the camera's face only, values relative to `RootCache::base`
  (header `i0, j0, n, face` for land too). Per-plant work shared as `plant_hit` / WGSL
  `plant_one`. Tests `plants::planet::tests`, GPU `gpu_matches_cpu_with_plants_on_a_planet`
  (mid-face and across an edge).
- Navigation (phase 3): `planet::planet_spot(scene, p)` (center, radial up, surface radius
  with all octaves or the sea, altitude); `level()` below `LEVEL_ALTITUDE` (0.1 R). The
  viewport's `turn` yaws about the radial up and `shift` calls `carry_horizon` after a move;
  orbit drags about the up at the pivot. Speed stays the DE at the camera (~0.4 × altitude,
  test `navigation_speed_follows_the_altitude`). Camera › Planet (`inspector::planet_camera`):
  `landing` (heading = view projected on the ground, `LANDING_PITCH` down), `fly_down` (altitude
  × 1/`FLY_DOWN_STEP` per key, the way along the great circle by the altitude lost, look at the
  target then blend to the landing view; first key EaseIn, last segment EaseOut),
  `orbit_view`. `planet_demo` writes `flydown.rmb`.

## Sea to the horizon

- `Program::sea_plane` (first water object: position, up axis, number). `Shader::sea_hit` /
  march.wgsl after `march_ray`: a ray outside the water that found nothing, above the plane
  and going down, hits the mean plane; the orbit is made by hand (object number, shore 1e6)
  so no extra fractal call site is compiled. Uniform `env[1..2]`.

## Light maps

- `Lighting::light_maps` (`scene::LightMap`, ≤ `MAX_LIGHT_MAPS`) → `render::LightMapFrame`
  (`Frame::light_maps`; image via `maps::light_map`: with `spread` the cosine-weighted
  32 × 16 copy `Map::irradiance_map`, averaged in linear light). Classic shading adds
  `light(n, ao)` to the diffuse light (not in path tracing); `environment` adds
  `radiance(d)` (the image itself) for bounces. GPU switch `LIGHT_MAPS`, uniform `lmap`
  (`light_maps_gpu`: rows of rotᵀ · camera axes), images in the maps buffer under
  `LIGHT_MAP_KEY - k` / `- 4 - k` (one copy when shading and bounce image are the same).
  m3p: lights with Loption & 3 = 2 (docs/mb3d-notes.md). Test
  `gpu_matches_cpu_with_light_maps`.

## Glass with dispersion

- `Material::dispersion` (n_F − n_C; `spectrum::cauchy_b` → Cauchy index per wavelength,
  `ior_at`; GPU uniform `glass2.x`, `dispersion_ior`). `bounce` (cpu.rs, march.wgsl) draws a
  wavelength (380-720 nm, one random number before the Fresnel pick) when the path has none
  and the glass disperses; on refraction the path keeps it (`lambda` in the bounce loop,
  `Bounce.lambda` on the GPU) and its weight takes `spectrum::spectral_rgb` (CIE fit in linear
  sRGB, clipped, mean white over the range: `SPECTRAL_NORM`); a reflection drops it. No draw
  when the dispersion is 0. Test `gpu_matches_cpu_with_dispersion`.

## Thin film

- `Material::film*` (scene material, all surfaces but water): `render::film_tint` (thickness =
  `film_thickness` + `film_variation` × two octaves of `value_noise` over `film_size`, moved by
  `film_phase`, phase key "film") → `spectrum::thin_film` (air/film/air Airy reflectance at
  `FILM_BINS` wavelengths, weighted by the bin means `FILM_RGB`, divided by the mean
  reflectance: white on average) multiplies the specular color after the weather. GPU
  `film_tint`, uniforms `film`, `film2`. No random numbers. Test `gpu_matches_cpu_with_thin_film`.

## Translucency

- `Material::translucency*` → `Program::translucent` (GPU switch `TRANSLUCENT`, signature
  `|tl`; one extra distance call site in the lights loop). Per light with the geometric normal
  turned away (`TRANSLUCENT_FADE`): `Shader::light_through` / WGSL `light_through` =
  `THIN_PROBES` (6) estimates from the hit toward the light over 3 × depth, the length inside
  (1 - estimate / half a step, clamped) fades by exp(-length / depth); light × (back cosine +
  2 × forward lobe^4, `TRANSLUCENT_DISTORT`) × color × strength (≤ `TRANSLUCENCY_MAX`) goes
  into the diffuse light (times the base color). No shadow rays, no random numbers. Fractal
  interiors have no distance (inside rendering's flip is a fixed step), so the probes test
  inside / outside with the normal estimate. Test `gpu_matches_cpu_with_translucency`.
  Measured 2026-12-03: +~10 % per pass with one back light (640 × 360).

## Material editor

- `rmb-core/src/material_look.rs`: `MaterialLook` (name + JSON values of `look_keys()` =
  `COLOR_KEYS` + `SURFACE_KEYS` + `EMISSIVE_KEYS`; `apply` sets missing keys to the defaults
  and leaves the mapping, color map and pattern positions alone), `PRESET_NAMES` / `preset`,
  `reset_keys`, `preview_scene` (sphere object with the gradient by height, checker plane,
  main fractal shrunk under the floor, key + back light). A new look setting on `Material`
  needs its key in one of the lists. `cargo run --release -p rmb-gpu --example material_sheet
  -- out.png [samples]` renders all presets (manual image `material-looks.jpg`).
- App `material_editor.rs`: window opened by `request_open` (egui temp flag) or the Edit menu;
  it edits a draft `Material` (copied from the scene when the window opens), Apply writes the
  draft's look into the scene, so the main view does not re-render on every edit;
  one worker thread with an unbaked `GpuRenderer` renders the newest preview job
  progressively (CPU fallback); saved looks in `config_dir()/materials.json`. The controls are
  the inspector's (`surface_section`, `emissive`, gradient and bands editors, layers).

## Light through glass

- `Material::glass_shadows` (`Program::glass_shadows`, GPU switch `GLASS_SHADOW`):
  `soft_shadow` returns a color; at a hit it takes the surface's gradient transparency × the
  glass amount, marches through the solid with `flip` toggled and multiplies the absorption by
  the surface color over that length (up to four crossings; no refraction).

## Light scattering in fog

- `Fog::scatter` / `scatter_forward`: at the end of `trace` (not inside glass) four random
  numbers (distance, light, area/line point), one light, one point along the segment:
  equiangular around positional lights (`Fog::density_at` / pdf), else by the fog amount
  (`Fog::distance_for`), a `soft_shadow` toward the light, Henyey-Greenstein phase
  (`Fog::scatter_phase`). GPU in `trace` with `fog_density_at`, `fog_distance_for`,
  `scatter_phase` (uniform `fog4`).

## Volumetric light

- `Light::volumetric` (per light) and `Lighting::volumetric` (`scene::Volumetric`: steps,
  reach, forward, dust, dust size). `render::VolumetricFrame` (in `Frame::volumetric`, None
  when no frame light has any) resolves reach 0 to `auto_reach` (2 × camera distance from the
  main fractal's position; no pick, so `Frame::new` stays cheap and free of recursion).
- `Shader::trace`, camera segments only (`t_base <= 0`, not inside glass, not in the water),
  after the fog scattering: four random numbers (light, stratum offset, area/line point), one
  volumetric light per sample, `steps` stratified points up to min(hit, reach)
  (`render::volumetric_point`: even for directional, equiangular around positional lights),
  each with a `soft_shadow` whatever `Light::shadows` says, `hg_phase`, dust density
  (`VolumetricFrame::density`, two octaves of `value_noise`), dimmed by the fog in front;
  sum × volumetric × light count / (reach × steps). No extinction: the air only adds light.
- GPU: switch `VOLUMETRIC` (`Program::volumetric` via `render::volumetric_on`, signature
  `|vol`); uniform `vol[2]`, per-light amount in `GLight::glow.w`. The points are extra passes
  of the fog scattering loop in `trace` (one `soft_shadow` call site for compile time); the
  random numbers are drawn in the first volumetric pass, after the scattering's, like on the
  CPU. Parity test `gpu_matches_cpu_with_volumetric_light`.
- Manual picture: `docs/manual/examples/volumetric-light.rmb`, rendered with the
  `cpu_render` example (960 px, 64 samples) to `images/volumetric-light.jpg` (and with the
  amount 0 to `volumetric-light-off.jpg`).

## Fractal haze

- `Fog::haze*` (`HazeShape::Distance` / `Iterations`): accumulated in `march_ex` (CPU, through
  `SteamPick::haze*`) and `march_ray` (GPU, private `haze_*`) on the primary march of every
  `trace` segment (not inside glass). Optical depth per step is density × step / distance of
  the step's middle (scale-free: the same at every zoom); the haze's light is added and the
  rest dimmed at the end of `trace`. `Fog::haze_iterations` is the smooth iteration count from
  the growth of the last radius (any power); it also picks the gradient color.

## Path tracing

- `Lighting::render_mode` (`RenderMode::Classic` default, `PathTraced`). `sample_aux` /
  `sample_pixel` share one bounce loop with one `trace()` call: classic follows reflections /
  glass as before; path tracing picks per surface the reflection/glass lobe (probability
  `path_specular_share`) or a cosine-weighted diffuse bounce, Russian roulette from the third
  bounce, `path_clamp` limits each bounce's light. `trace()` in path mode skips ambient, AO and
  the emission rays; bounce misses see `environment()` (ambient colors × ambient). GPU: uniform
  `path`, `REFLECT` is on for path tracing, fast navigation shades classically (`path_on`).

## Colors, glow bands, bloom

- `palette.rs` (from `rtc-common`): random palettes and whole-palette edits in OKLCh (perceptual; out-of-gamut
  colors lose chroma). `gradient.rs`: stops are sampled into 256-entry tables; `GlowBand`s are
  evaluated exactly at the gradient position (`apply_bands`, GPU: `gradient()` in march.wgsl, LUT from `LUT_BANDS`).
  `Material::rotation` and `GlowBand::speed` are integrated over the frames in
  `animation.rs` (`color_phases`), so they only act in animations.
- Post effects: `render::post_process` (white balance before the tone mapping, split toning
  after the saturation) and `render::chromatic_aberration` (on the linear image after bloom);
  display.wgsl mirrors both (`lin_at`, `lin_bilinear`, `split_tone`).
- `render/bloom.rs`: bloom pyramid and streaks (Kawase streak filter) applied in
  `HdrImage::finish*` and `CpuRenderer::rgba8`; the GPU preview runs the same passes
  (`bloom.wgsl`, composite in display.wgsl; streak regions after the pyramid in one buffer).
- Glow and steam (`Material::emission_glow*`, `steam*`): `march_ex` offers points near the
  surface to one `SteamPick` per primary ray (reservoir sampling with `hash3`; glow weight =
  falloff from the surface, steam also × noise density); `trace` casts one ray from the picked
  point toward the falling distance and adds the emission of the surface it hits (so glow and
  steam take the color of the glowing surface, not of the empty space).
- Shimmer (`Material::shimmer*`, `render::shimmer`, GPU `shimmer`, uniform `shim`): the
  emission factor from value noise at the world position, cross-faded between the patterns
  of `floor(phase)` and the next; `shimmer_phase` advances by `shimmer_speed` in animations
  (phase "shimmer"). Applied in `trace` and `emission_at`. Color maps can emit
  (`ColorMap::emission` × the map's brightness, `map_color` returns it; GPU `map_lum`), only
  in `trace` (they do not light their surroundings).
- Mandelbulb3D's second color choice (`ColorMode::SecondChoice`, `Material::second_choice`,
  `lli_multiplier`): every chain computes `Orbit::color2` at its end (`fractal::color2_value`,
  GPU `color2_value` at the end of `iterate_K`), the 15-bit value / 32767; the m3p import maps
  TBoptions bit 17 to it with MB3D's color start/end. The orbit mode of color maps reads it
  too (MB3D's OTrap field). Color on iteration (`color_on_iteration`, MB3D `bColorOnIt`):
  `Evaluator::color_orbit` iterates again at the hit with a fixed count and the bailout raised
  to bailout² · 64; GPU behind the `COLOR_ON_IT` switch (`color_orbit`, private `color_bail`).
- Position color modes (`ColorMode::Plane` / `Sphere`, `Material::color_center` /
  `color_direction`, shared by all materials): the gradient runs through world space, so a glow
  band becomes one front of light. GPU: the
  same in `march_ray`/`trace` (private `steam_*` variables). The drift moves `steam_offset` in
  animations (`color_phases`).

## 3D models and texture layers

- `mesh.rs` loads OBJ/STL/PLY/glTF/FBX (FBX through the `ufbx` crate, converted to Y-up;
  materials by name, colors, color textures, glTF/FBX normal maps and emission, OBJ `Ke`; images that
  are not where the file says are looked up near the model, `nearby_images`) and bakes a signed
  distance grid (exact triangle distances through a BVH; sign by ray parity along three axes,
  majority vote) plus the triangles with a BVH. `Volume::distance(q, h)` uses the grid away from the
  surface (moved toward zero by `GRID_ERROR` = √3/2 voxels, the largest weighted distance to
  the cell corners, so it stays a lower bound) and the exact nearest-triangle distance where
  that lower bound is below 4 h (h: the caller's precision, half the hit threshold in the
  march), clamped to `NEAR_MIN`..`NEAR` voxels: hits, refinement and normals always see exact
  distances, thin parts and open surfaces become shells and stay visible at any distance. The
  search costs about the number of triangles within the distance (dense meshes: dozens per
  call), so the zone is kept small; measured 2026-12-02 on a 200k-triangle knot (640 × 360):
  621 → 216 ms per pass (grid alone: 35 ms). Colors come from the nearest triangle (material color × vertex
  color × texture), resolved through a `Look` (cached per volume and settings, `Model::new`):
  the file's materials with the scene's `ModelRef::materials` overrides (color, color texture,
  bump, specular and normal maps, emission; image paths relative to the model). Normal maps
  (`Volume::normal_map`) use the triangle's texture derivatives; green points up the image
  (`-dpdv` unless the texture counts v from the bottom). Emission is added to the shaded color
  (`model_emis` in `trace`). Override images load in the
  background (`texture_file`, bumps `generation()`). `auto_assign` matches images near the
  model to materials by name (kind from words like diffuse/bump/spec); the app runs it once per
  imported model and from the Materials section.
  `mesh::request` bakes in the background (cache keyed by file, modification time and options;
  `generation()` changes when a bake finishes); the distance grid is also cached on disk
  (`bake_cached`, `grid_cache_dir`: one `.grid` file per file/time/options, checked against the
  grid size and a triangle checksum, oldest files removed above 2 GB), `compose::load_models` waits for all models of a
  scene (CLI, exports). GPU: `vols` buffer (binding 7, `volumes_gpu`, 32-word header per object, 16 words per look material),
  read by `model_de` / `model_nearest` / `model_rgb` in march.wgsl exactly like
  `Volume::distance` / `nearest` / `color`. `cargo run --release -p rmb-core --example model_info
  -- model.glb` prints materials and bake statistics.
- `texture.rs` holds the layers (mapping, blend modes; targets color, material, bump, normal
  map, emission, specular, roughness). `texture::apply` returns `Applied` (color, emission,
  highlight factor, roughness and reflection gloss as keep/add; the trace passes the gloss to
  `bounce` through `Surface::gloss` / `Traced::gloss`). Material layers blend color, shine,
  roughness and glow at once; `temperature` > 0 replaces color and glow by `blackbody` in
  `prepare`. Procedural masks (`MaskKind`, `procedural_mask`, mirrored in march.wgsl) multiply
  the opacity; Crevices and Edges need four distance estimates per hit (`probe_points` /
  `probe_value`, CPU `Shader::layer_probes`, WGSL `layer_probes` with one `de_at` call site in
  a loop), switched on by `Program::mask_probes` (WGSL `MASK_PROBES`). Level 0 and 1 are exact
  (nothing / everything) on both sides. The Aging mix mask (`MaskKind::Mix`) weighs crevices,
  facing, edges and noise (`mix`); a layer can need both probes (`TextureLayer::probe_needs`,
  `Probe` = [crevices, edges]; WGSL `Probes`, `layer_probes` loops 4 layers × 2 kinds × 4
  points). `texture::Aging` holds the aging presets (Material layers in world space). `texture::bump` bends the normal for bump and normal map
  layers (normal maps: tangent frame from one-texel differences of the layer's u/v, per
  triplanar projection). `Map::alpha` keeps an image's alpha channel; `TextureLayer::drift`
  scrolls the offset in animations (phase `m.l{i}.{k}`). GPU: layer parameters in `lut` from
  `LUT_LAYERS` (4 layers × 11 entries per material, [6].w: use alpha; [7]..[10] mask and material settings, see march.wgsl), layer images in the
  `maps` buffer under 0xffffffef − index (`renderer.rs::layer_images`); texels are packed with
  alpha in the top byte (255 without).
- Compile-time switches keep shaders small: `LAYERS`, `BUMP` and `MODELS` (codegen.rs, from
  `Program::layers` / `bump` and the model objects) include that code only when the scene uses
  it. Lookups sit in loops with one call site each (the compiler inlines every call; unrolled
  lookups tripled the compile time).

## Lens flares

- `crates/rmb-core/src/flare.rs` draws the flares in screen space on the CPU (one implementation
  for preview and export): `HdrImage::finish_scene` adds them after denoising, the preview gets
  the layer through `GpuRenderer::set_flare` (display.wgsl binding 3, computed on a worker
  thread in `viewport.rs`).
- Ghosts come from `LensFlare::generated_ghosts` (seeded) unless `ghost_list` holds a
  hand-made layout (`GhostDef`); `ghost_image` (bokeh) replaces the aperture shape by an
  image's brightness.
- `cargo run --release -p rmb-core --example flare_presets -- out.png` renders all presets on
  black, to judge changes to the look (the sheet's display curve lifts dark values strongly).

## Explore lane

- `rmb-core/src/explore.rs`: random scenes (`random_framed`: formulas with good parameter
  ranges, palette from `palette.rs`, camera framed with `frame`/`coverage` via CPU picks) and
  mutations (`mutate`). `rmb-app/src/explorer.rs`: the bottom lane (Presets, Random,
  Mutations); thumbnails render one after another on a worker thread with one unbaked
  `GpuRenderer` (shaders reused), with `march.detail` scaled to the scene's image height so
  the colors match the full image. Quality filter: `explore::thumb_quality` compares the
  thumbnail at half and all samples (dust and grain change, detail stays; `MAX_NOISE` in
  explorer.rs, tuned with `cargo run --release -p rmb-gpu --example explore_quality -- dir`).
  Snapshots: a fourth strip, saved as `config_dir()/snapshots/snapshot-<ms>-<n>.rmb` (loaded
  oldest first when the lane is first shown; Remove / Clear delete the files).
  Breeding: a fifth strip with parents (`Thumb::parent`, in front) and children (`chosen` by
  the heart). `rmb-core/src/breed.rs`: `cross(p, q, …)` takes shape, camera, march and
  composition from the shape parent `p`; same formulas blend their float parameters, other
  formulas sometimes become a hybrid with `q`'s main formula (dropped when `coverage` fails);
  material, lighting+windows, background+sky+fog and post each come from a parent or a
  serde-JSON blend (`blend_value`); never a copy of `p`; then `mutate`.
  `generation_pairs` gives every ordered pair in turn, and the quality filter varies only the
  seed, not the pair (else the smoothest parent wins). Parent thumbnails use their own batch
  counter (`PARENT_JOBS`), so a new generation does not drop them. The worker's `Queue`
  serves the page in view first. Presets are
  `crates/rmb-app/presets/*.rmb`, written by
  `cargo run --release -p rmb-core --example make_presets -- crates/rmb-app/presets`; the
  hybrid-alternating, twisted-bulb, deep-zoom, sunset-sea and island presets are copies of
  `docs/manual/examples/*.rmb`. Landscape scenes take 1-2 min per thumbnail (shader compile),
  so keep few of them: snapshot thumbnails queue behind the presets.

## User manual

- `docs/manual/NN-*.md` (one chapter per file, sorted by name; `# ` chapter, `##`/`###`
  sections; `![Caption](images/x.png)` alone in a paragraph is a figure, `{: .half}` makes it
  half wide; `!!! tip` / `!!! note` / `!!! warning` boxes; `{{version}}`). Conventions as in
  the RWildFire manual.
- The app embeds every chapter and image (`rmb-app/build.rs` → `manual.rs`, Help › Manual);
  its renderer covers the subset above plus pipe tables and fenced code. A test checks that
  every referenced image exists.
- PDF: `python3 tools/build_manual.py` (Python `markdown`, Chrome, pdftotext) →
  `docs/manual/build/RMandelbulb3D-Manual-<version>.pdf` (gitignored); Help › Manual › PDF
  manual opens it.
- Screenshots: Xvfb (see below), the right panel's left edge moves with its content (find it
  per shot); keep private paths out of them. Rendered pictures: JPEG, 960 × 540 or smaller.
- How-to example scenes and their pictures: `python3 tools/make_manual_examples.py`
  (`docs/manual/examples/*.rmb`, `images/howto-*.jpg`); presets: `make_presets` example.

## Testing the app visually

- Xvfb on `:99` (1600×1000), separate `XDG_CONFIG_HOME`; `xdotool` + `import -window root`.
  The NVIDIA GPU works through Xvfb (compute plus egui). Stop with `pkill -x rmb-app`.
