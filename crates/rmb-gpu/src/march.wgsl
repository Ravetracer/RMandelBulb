// SPDX-License-Identifier: LGPL-2.1-or-later
//
// Ray marching kernel. Mirrors rmb-core/src/render/cpu.rs step by step; keep them in sync.
// The ITERATE marker below is replaced by the generated hybrid iteration (codegen.rs).

alias fl = f32;

struct GLight {
    dir: vec4<f32>,   // xyz: direction, or the position of a point light; w: specular
    color: vec4<f32>, // w: kind (0 directional, 1 point, 2 spot, 3 area, 4 line)
    opts: vec4<f32>,  // x: shadows, y: softness, z: diffuse curve, w: occlusion
    glow: vec4<f32>,  // visible light: x: shape + 1 (0 = not visible), y: squared radius, z: additive; w: volumetric amount
    glow_col: vec4<f32>,
    shape0: vec4<f32>, // spot: axis, cos outer; area: normal; line: other end
    shape1: vec4<f32>, // spot: x cos inner; area: half width axis
    shape2: vec4<f32>, // area: half height axis
}

struct U {
    cam_pos: vec4<f32>,    // w: tan(fov / 2)
    cam_right: vec4<f32>,  // w: aspect
    cam_up: vec4<f32>,     // w: pixel angle
    cam_fwd: vec4<f32>,    // w: max distance
    size: vec4<u32>,       // width, height, sample, light count
    band: vec4<u32>,       // first row, rows, max steps, refine steps
    march: vec4<f32>,      // detail, step, bailout^2, DE scale
    frac: vec4<f32>,       // w slice, julia, max iterations, repeat from
    julia: vec4<f32>,
    ao: vec4<f32>,         // mode, strength, radius, ambient
    sky: vec4<f32>,        // w: shininess
    ground: vec4<f32>,     // w: material specular
    bg_top: vec4<f32>,     // w: background mode
    bg_horizon: vec4<f32>,
    bg_bottom: vec4<f32>,
    fog: vec4<f32>,        // w: density
    glow: vec4<f32>,       // w: amount
    dof: vec4<f32>,        // enabled, aperture, focus distance, fast preview
    color: vec4<f32>,      // mode, scale, offset, repeat
    color2: vec4<f32>,     // saturation, cut count, depth shift, depth reference
    cuts: array<vec4<f32>, 3>,   // axis, position, keep above
    slots: array<vec4<u32>, 16>, // x: iterations, y: first iteration, z: last, w: flags (1 no constant, 2 no escape test)
    lights: array<GLight, 8>,
    comb: vec4<f32>,       // DE combination: mode, max iterations 2, repeat from 2, smoothing
    scales: vec4<f32>,     // DE scale of chain 1, chain 2, inside rendering, ray start distance
    rot4: array<vec4<f32>, 4>, // 4D start rotation (rows)
    amb_up: vec4<f32>,     // xyz: ambient sky axis, w: vertical background curve
    fog2: vec4<f32>,       // fog mode, strength, start, curve
    fog3: vec4<f32>,       // squared, from background, color detail shift, reflection bounces
    glow2: vec4<f32>,      // second glow color, w: steps to the second color
    glow3: vec4<f32>,      // glow offset (steps), blend, glow iteration, reflection amount
    bg_rot: array<vec4<f32>, 3>, // background image rotation rows; [0].w: has image, [1].w: display space
    blend: vec4<f32>,      // interpolation hybrid weights of slots 1 and 2, smooth normals, roughness
    interior: vec4<f32>,   // interior colors: on, scale, offset; w: mix power of the DE combination
    cmap0: vec4<f32>,      // color map: mode + 1 (0 = off), scale, offset x, offset y
    cmap1: vec4<f32>,      // cos, sin of the 2D rotation, iteration scale, iteration offset
    cmap2: vec4<f32>,      // luminance only, average color
    cmap_rot: array<vec4<f32>, 3>, // rotation of the normal mode (rows)
    glass: vec4<f32>,      // transmission on, refraction index, absorption, scattering
    glass2: vec4<f32>,     // Cauchy coefficient of the dispersion (0 = none)
    bg2: vec4<f32>,        // background image brightness, screen coordinates, ambient from it, fog added
    emis: vec4<f32>,       // emissive colors: light, reach, glow, glow size (0 when nothing emits)
    emis2: vec4<f32>,      // emissive colors: rays for their light; steam strength (0 when nothing emits), size, grain
    emis3: vec4<f32>,      // steam offset, cover
    path: vec4<f32>,       // path tracing: on, bounces, firefly clamp, sky reach (0 = none)
    ccenter: vec4<f32>,    // position color modes: center
    cdir: vec4<f32>,       // plane color mode: direction (normalized)
    c2opt: vec4<f32>,      // MB3D second color choice: option, multiplier, color on iteration
    // Deep zoom (Program::deep): the reference point as hi + lo (w of hi: 1.0 for dd_one; w of
    // lo: low part of the w slice), low parts of the julia constant and blend weights.
    deep_hi: vec4<f32>,
    deep_lo: vec4<f32>,
    julia_lo: vec4<f32>,
    blend_lo: vec4<f32>,
    // Motion blur: the camera at the end of the exposure (position, w: on; forward, w: tan of
    // half the field of view; right; up).
    mot_pos: vec4<f32>,
    mot_fwd: vec4<f32>,
    mot_right: vec4<f32>,
    mot_up: vec4<f32>,
    fog4: vec4<f32>,       // light scattering: strength (0 = off), forward anisotropy; z: glow offset per unit of distance
    gloss: vec4<f32>,      // x: roughness of reflections and refractions (0 = mirror); y: ray step cap per unit distance (0 = none); z: threshold share taken off each step; w: primary march step factor
    shim: vec4<f32>,       // shimmer amount, size, phase; emission of the color map
    film: vec4<f32>,       // thin film: amount (0 = off), thickness (nm), its variation, pattern size
    film2: vec4<f32>,      // thin film: refraction index, pattern phase
    transl: vec4<f32>,     // translucency: strength (0 = off, at most 4), depth (world units)
    transl_col: vec4<f32>, // translucency: color inside
    // Placement of the main fractal (MAIN_T): inverse rotation rows over the scale per axis
    // (w of mt0: the smallest scale), position.
    mt0: vec4<f32>,
    mt1: vec4<f32>,
    mt2: vec4<f32>,
    mt_pos: vec4<f32>,
    // Fractal haze (Fog::haze*): strength (0 = off), start share, glow, colors from the
    // gradient; its color, w: end share.
    haze: vec4<f32>,
    haze_col: vec4<f32>,
    haze2: vec4<f32>,      // haze shape (0 distance, 1 iterations), size
    slotw: array<vec4<f32>, 4>, // weight per slot (Mandelbulber per-slot settings)
    cfac: vec4<f32>,       // constant factor xyz, w: minimum iterations
    view: vec4<f32>,       // projection (Projection::index), fisheye half angle, stereo mode, swap eyes
    view2: vec4<f32>,      // half eye distance, convergence distance, anaglyph in color, images per sample
    grid: vec4<f32>,       // mesh export (grid_main): grid origin, step
    grid2: vec4<f32>,      // mesh export: slice index
    tile: vec4<u32>,       // rendered tile of a larger image: left, top, full width, full height
    dof2: vec4<f32>,       // aperture blades (0 = round), their rotation (radians)
    // Water medium (cpu::MediumFrame): [0] extinction, w: refraction index; [1] depth fade,
    // w: lights under the water (bits); [2] water color, w: clock; [3] the water's up axis,
    // w: lens drops; [4] caustics
    // (0 = off), their step (local units), light rays (0 = off), scattering per unit;
    // [5] bubbles, [6] particles: cell, share, smallest and largest radius; [7] their rise,
    // z: the camera's front glass size, w: flat glass; [8] x: focus of the lens drops, y:
    // bubbles in plumes (1), z: vent spacing, w: plume width; [9] x: number of bubble
    // sources, y: drop trails, z: refraction index of the bubbles' rim; [10..14] their x, y in
    // the water's frame (two per entry).
    wmed: array<vec4<f32>, 14>,
    // Sway phases of the baked plants (Program::covers), four per entry; [2].w: level of
    // detail of plants (March::plant_detail × pixel angle; 0 in mesh exports).
    // [3].x: occlusion and shadow rays see the plants' far volumes (Program::plant_simple_shading).
    cover: array<vec4<f32>, 4>,
    // The sky (sky::SkyFrame, background mode 3): [0] sun direction, w: cosine of its
    // radius; [1] Rayleigh optical depth, w: star share; [2] Mie optical depth, w: star
    // brightness; [3] Mie direction per channel; [4] the sun's light at the air; [5] its
    // disk brightness; [6] ground color; [7] the sun's light at the scattering air.
    atmo: array<vec4<f32>, 8>,
    // The clouds (clouds::CloudFrame, switch CLOUDS): [0] base, top, reach, extinction;
    // [1] texels per unit of shape, coverage, detail, first light step; [2] wind offset x, y,
    // evolution offset, coverage; [3] type, detail, cirrus, cirrus height; [4] sun, w: the
    // clouds shade light 1; [5] sun light, w: cloud size; [6] ambient above; [7] below;
    // [8] tint × albedo; [9] world position of the origin (deep zoom), w: curvature
    // 1 / (2 × planet radius); around a planet [10] its center, w: radius; [11] its axis, w:
    // the far clouds' density per unit of column depth (CloudFrame::far_col).
    cloud: array<vec4<f32>, 12>,
    // Lightning (storm::StormFrame, switch LIGHTNING): [0] LUT index of the bolt chunks,
    // chunk count, cloud base (bolt parts above glow behind the clouds), halo width; [1] color
    // × brightness, w: lights inside the clouds; [2], [4] their positions; [3], [5] colors;
    // [6] around a planet its center, w: mean ground radius (0: heights are z).
    storm: array<vec4<f32>, 7>,
    // [0] the sky's environment light: on, LUT index of the radiance map (64 × 32), of the
    // irradiance map (16 × 8); [1] a point of the open sea's mean plane, w: there is one;
    // [2] its up axis, w: the water object's number (Orbit.obj).
    env: array<vec4<f32>, 4>,
    // Weather (weather::WeatherFrame, switch WEATHER): [0] kind (0 none, 1 rain, 2 snow,
    // 3 hail), share, radius, cell; [1] fall direction, w: streak length; [2] fallen way,
    // w: reach; [3] particle light, w: opacity; [4] haze, haze top, wetness, snow cover;
    // [5] haze light, w: splashes; [6] mist, base, falloff height, snow slope; [7] mist
    // light, w: ripple cell; [8] snow color, w: time; [9] origin (deep zoom); around a
    // planet the frame of the ground under the camera: [10] east, w: the camera's height over
    // the mean ground, [11] north, w: on, [12] up, [13] the camera (the frame's anchor). The
    // lattice (weather::Lattice): [14..16] its axes, w: the snow patch fraction; [17] the
    // camera, w: the ring fraction y; [18] particle cell (i32 bits), w: ring cell x; [19]
    // particle fraction, w: ring cell y; [20] snow patch cell, w: ring fraction x.
    weather: array<vec4<f32>, 21>,
    // Water spray light (render::SprayLight): [0] ambient, [1] direction toward the light, w
    // its index (-1 none), [2] light color.
    spray: array<vec4<f32>, 3>,
    // Light maps (render::LightMapFrame, switch LIGHT_MAPS), four entries each: [0..2] rows
    // of the matrix from a world direction to the image's frame, [0].w: on; [3] color ×
    // intensity, w: occlusion.
    lmap: array<vec4<f32>, 16>,
    // Boolean groups (Program::groups): operation and blend distance, two groups per entry.
    grp: array<vec4<f32>, 4>,
    // Night (night::NightFrame, renderer.rs night_gpu): [0] moon direction, w: cosine of its
    // radius; [1] disk color, w: sine of its radius; [2] direction toward its lit part, w:
    // halo; [3] its light on the air, w: dark patches; [4] its right axis, w: on; [5] its up
    // axis, w: Milky Way amount; [6] its pole, w: half width; [7] axis toward its core, w:
    // dust; [8] the other axis, w: faint stars; [9] its color, w: aurora amount; [10] aurora
    // axis toward its middle (xy) and across (zw); [11] distance, spread, height, fold size;
    // [12] lower color, w: time; [13] upper color, w: 1 around a planet (its poles carry the
    // aurora, planet_aurora). Window lights (switch WINDOWS): [14] size,
    // aspect, glass share, lit share; [15] warm color, w: warm share; [16] cold color, w:
    // brightness; [17] variation, flicker, switches per second, time; [18] seed, objects.
    night: array<vec4<f32>, 19>,
    // Volumetric light (render::VolumetricFrame, switch VOLUMETRIC): [0] steps, reach,
    // forward anisotropy, dust; [1] dust size, number of lights with volumetric light.
    vol: array<vec4<f32>, 2>,
    // The planet (planet::PlanetFrame, switch PLANET): [0] center, ground radius; [1] camera,
    // pixel angle (level of detail; 0: full detail); [2] top of the air, gas and haze scale
    // heights, steps; [3] gas scattering per channel, haze scattering; [4] direction toward
    // the sun, w: its light index (-1: none); [5] the sun's light (× π × brightness), w: night
    // light. The aurora (planet::AuroraShell): [6] axis, ring (radians from the pole); [7]
    // a unit vector across the axis, width (radians); [8] lower and upper radius, the
    // pattern's unit, w: 1 with an aurora.
    planet: array<vec4<f32>, 9>,
    // The planet seen from a reference point (planet::NearFrame, planet_distance_near; around
    // a planet the GPU renders relative to the camera, which is then the reference point):
    // [0] the point in the planet's frame; [1..3] rows of the map from world offsets to local
    // ones, w: mean ground radius, |c|² − radius², |c|; [4] base units per local unit, the
    // point's height over the mean ground, 1 / the octaves' Taylor zone, 1 / the warp's;
    // [5] the warp's shift there; [6..8] its Jacobian rows; [9..14] its Hessians (two entries
    // each); [15..17] the warp noises' lattice fractions; [18..41] the octaves'; [42..197]
    // 13 entries per expanded octave (planet::NearTaylor): the noise's gradient, w: its value;
    // its Hessian (two entries; [2].z: the point's height over the ground of the octaves up to
    // this one); the erosion's gradient; its Jacobian rows; its components' Hessians (two
    // entries each); [198] the reference point (world); [199..204] per face of the fractal
    // relief's cube map the reference point's texel fraction, z: 1 if the face is in use
    // there; [205] the relief's height, its slope bound, its field at the reference point
    // (f32), the point's height over the ground before any octave (planet_relief::NearRelief);
    // the planet's plants (plant_de_planet): [206..229] per face and species the reference
    // point's lattice fractions, [230..233] per species the face's edge fraction and the
    // reference point's height over the root cache's ground, [234] the faces in use (bits), one
    // metre.
    pnear: array<vec4<f32>, 235>,
    // Lattice cells (i32 bits) at the reference point: the warp's noises [0..2], the octaves
    // [3..26], the relief's texel cell per face [27..32]; the plants' cells per face and species
    // [33..56], the faces' edge cell per species [57].
    pcell: array<vec4<u32>, 58>,
    // World position of the GPU's origin (Program::origin: the camera in deep zooms and around
    // a planet; zero otherwise). World-anchored patterns add it back.
    origin: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: U;
// Formula parameters (Program::constants, 4 per entry; from entry 1024 on the low parts for
// the double-float deep zoom). A uniform buffer: every thread reads the same values, which
// the constant cache serves far faster than a storage buffer.
@group(0) @binding(1) var<uniform> prm: array<vec4<f32>, 2048>;
// Surface colors (w: emission) at 0..255, highlight colors (w: transparency) at 256..511, rough diffuse tables at 512..639
// (one table per component), interior colors at 640..895 and their highlights at 896..1151.
@group(0) @binding(2) var<storage, read> lut: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> accum: array<vec4<f32>>;
// Helper images per pixel, summed like accum: [3 i] albedo, w: depth × hit; [3 i + 1] world
// normal, w: hit; [3 i + 2] emission.
@group(0) @binding(4) var<storage, read_write> aux: array<vec4<f32>>;

// Mandelbulb3D maps (rmb-core maps.rs): [0] count; per map i at 1 + 4 i: number, width,
// height, offset of its pixels (u32: blue | green << 8 | red << 16, top row first).
@group(0) @binding(5) var<storage, read> maps: array<u32>;

var<private> aux_albedo: vec3<f32>;
// Swaps inside and outside rendering (rays travelling inside glass; Evaluator::flip).
var<private> flip: bool;
// How the water medium takes part (Evaluator::water_mode): 0 solid, 1 inside, 2 ignored.
var<private> water_mode: u32;
// Mirrors Evaluator::normal_pass.
var<private> normal_pass: bool;

fn inside_now() -> bool {
    return (u.scales.z > 0.5) != flip;
}
var<private> aux_normal: vec3<f32>;
// Distance of the first hit and whether there is one (EXR depth and alpha; aux w components).
var<private> aux_depth: f32;
var<private> aux_hit: f32;
// Light the first hit and the emissive halos give off (EXR emission pass).
var<private> aux_emission: vec3<f32>;

struct Orbit {
    de: f32,
    n: u32,
    r2: f32,
    r2_old: f32,
    trap: f32,
    // Mandelbulb3D's second color choice (fractal.rs color2_value).
    c2: f32,
    escaped: bool,
    // The object that forms the surface: 0 the main fractal, k the k-th composed object.
    obj: u32,
    // Water: its distance to the rest of the scene (local units).
    shore: f32,
    // A baked plant forms the surface: its color value (Orbit::plant; 0 none).
    pc: f32,
    // The distance to everything but the water (world units; Orbit::dry).
    dry: f32,
}

// A composed object (rmb-core compose.rs, filled by renderer.rs).
struct Obj {
    inv0: vec4<f32>,  // inverse rotation rows; w: distance scale, operation, smoothing
    inv1: vec4<f32>,
    inv2: vec4<f32>,
    pos: vec4<f32>,   // w: material (0 main, k the k-th object's own)
    prim: vec4<f32>,  // primitive parameters
    prim2: vec4<f32>, // more primitive parameters (water: choppy, octaves, foam, reflection)
    prim3: vec4<f32>, // water: shore waves, spray
    frac: vec4<f32>,  // fractal: w slice, julia, max iterations, repeat from
    julia: vec4<f32>,
    misc: vec4<f32>,  // bailout², formula DE scale, DE scale, kind (0 fractal, 1 primitive, 2 model)
    mat: vec4<f32>,   // material: color mode, scale, offset, repeat
    mat2: vec4<f32>,  // saturation, pattern, pattern size, LUT base
    slots: array<vec4<u32>, 4>,
    size: vec4<f32>,  // scale per own axis
    rep: vec4<f32>,   // repetition: spacing per own axis (0 = none)
    rep_lim: vec4<f32>, // copies on each side (0 = endless)
    comb: vec4<f32>,  // fractal DE combination: mode, max iterations 2, repeat from 2, smoothing
    comb2: vec4<f32>, // DE scale of chain 2, mix power, interpolation weights
    rot4: array<vec4<f32>, 4>,   // fractal: 4D start rotation (rows)
    xstart: array<vec4<u32>, 4>, // per slot of both chains: first iteration
    xstop: array<vec4<u32>, 4>,  // last iteration
    xflags: array<vec4<u32>, 4>, // 1: no constant, 2: no escape test
    xweight: array<vec4<f32>, 4>,
    cfac: vec4<f32>,             // constant factor per axis, minimum iterations
}

// A uniform buffer like prm (read on every distance estimate); compose::MAX_OBJECTS entries.
@group(0) @binding(6) var<uniform> objs: array<Obj, 8>;

// Baked 3D models (rmb-core mesh.rs, filled by renderer.rs::volumes_gpu): per object j a header
// of 32 words at 32 j: grid points (3), first word of the distances, grid origin (3 f32), spacing
// (f32), mesh box min (3 f32) and max (3 f32), first word of the triangles (9 f32 each: corner,
// two edges), of the hierarchy nodes (8 words: box min, max, start, count), node count, first
// word of the shading (0: no colors; 7 words per triangle: material, 3 uv pairs), of the vertex
// colors (0: none; 3 RGBA8 words per triangle), of the materials (8 words: linear rgb, texture,
// bump map, bump height, specular map, unused; maps 0xffffffff: none), material count, first
// word of the texture table (4 words: first texel, width, height, flags: wrap u, wrap v, v up),
// texture count, colors on (1/0). Distances are 16-bit, two per word; texels sRGB RGBA8.
@group(0) @binding(7) var<storage, read> vols: array<u32>;

const MODEL_HEADER: u32 = 32u;
// mesh.rs GRID_ERROR, NEAR_MIN, NEAR, SEARCH_RANGE, STACK.
const MODEL_GRID_ERROR: f32 = 0.868;
const MODEL_NEAR_MIN: f32 = 0.25;
const MODEL_NEAR: f32 = 1.02;
const MODEL_RANGE: f32 = 2.8;
const MODEL_STACK: u32 = 32u;

fn vol_f(i: u32) -> f32 {
    return bitcast<f32>(vols[i]);
}

fn vol_v3(i: u32) -> vec3<f32> {
    return vec3<f32>(vol_f(i), vol_f(i + 1u), vol_f(i + 2u));
}

fn vol_dist(off: u32, i: u32) -> f32 {
    let w = vols[off + i / 2u];
    let v = bitcast<i32>(w << (16u - (i & 1u) * 16u)) >> 16u;
    return f32(v) / 32767.0;
}

fn box_d2(q: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> f32 {
    let d = max(max(lo - q, q - hi), vec3<f32>(0.0));
    return dot(d, d);
}

// Mirrors mesh::Tri::closest: squared distance and the barycentric weights (v, w).
fn tri_closest(p: vec3<f32>, a: vec3<f32>, ab: vec3<f32>, ac: vec3<f32>) -> vec3<f32> {
    let ap = p - a;
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    var vw = vec2<f32>(0.0);
    loop {
        if (d1 <= 0.0 && d2 <= 0.0) {
            break;
        }
        let bp = ap - ab;
        let d3 = dot(ab, bp);
        let d4 = dot(ac, bp);
        if (d3 >= 0.0 && d4 <= d3) {
            vw = vec2<f32>(1.0, 0.0);
            break;
        }
        let vc = d1 * d4 - d3 * d2;
        if (vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0) {
            vw = vec2<f32>(d1 / (d1 - d3), 0.0);
            break;
        }
        let cp = ap - ac;
        let d5 = dot(ab, cp);
        let d6 = dot(ac, cp);
        if (d6 >= 0.0 && d5 <= d6) {
            vw = vec2<f32>(0.0, 1.0);
            break;
        }
        let vb = d5 * d2 - d1 * d6;
        if (vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0) {
            vw = vec2<f32>(0.0, d2 / (d2 - d6));
            break;
        }
        let va = d3 * d6 - d5 * d4;
        if (va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0) {
            let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
            vw = vec2<f32>(1.0 - w, w);
            break;
        }
        let s = va + vb + vc;
        if (s > 0.0) {
            vw = vec2<f32>(vb / s, vc / s);
        }
        break;
    }
    let d = ap - vw.x * ab - vw.y * ac;
    return vec3<f32>(dot(d, d), vw);
}

struct TriHit {
    d2: f32,
    tri: u32,
    v: f32,
    w: f32,
    found: bool,
}

fn node_d2(nodes: u32, i: u32, q: vec3<f32>) -> f32 {
    let b = nodes + i * 8u;
    return box_d2(q, vol_v3(b), vol_v3(b + 3u));
}

// Mirrors mesh::Volume::nearest (header at h).
fn model_nearest(h: u32, q: vec3<f32>, limit: f32) -> TriHit {
    var r: TriHit;
    r.d2 = limit * limit;
    r.found = false;
    let tris = vols[h + 14u];
    let nodes = vols[h + 15u];
    if (vols[h + 16u] == 0u) {
        return r;
    }
    var st_n: array<u32, MODEL_STACK>;
    var st_d: array<f32, MODEL_STACK>;
    st_n[0] = 0u;
    st_d[0] = node_d2(nodes, 0u, q);
    var sp = 1u;
    loop {
        if (sp == 0u) {
            break;
        }
        sp -= 1u;
        let ni = st_n[sp];
        if (st_d[sp] >= r.d2) {
            continue;
        }
        let b = nodes + ni * 8u;
        let start = vols[b + 6u];
        let count = vols[b + 7u];
        if (count > 0u) {
            for (var t = start; t < start + count; t++) {
                let o = tris + t * 9u;
                let c = tri_closest(q, vol_v3(o), vol_v3(o + 3u), vol_v3(o + 6u));
                if (c.x < r.d2) {
                    r.d2 = c.x;
                    r.tri = t;
                    r.v = c.y;
                    r.w = c.z;
                    r.found = true;
                }
            }
            continue;
        }
        let dl = node_d2(nodes, start, q);
        let dr = node_d2(nodes, start + 1u, q);
        var near = start;
        var far = start + 1u;
        var dn = dl;
        var df = dr;
        if (dl > dr) {
            near = start + 1u;
            far = start;
            dn = dr;
            df = dl;
        }
        if (df < r.d2 && sp < MODEL_STACK) {
            st_n[sp] = far;
            st_d[sp] = df;
            sp += 1u;
        }
        if (dn < r.d2 && sp < MODEL_STACK) {
            st_n[sp] = near;
            st_d[sp] = dn;
            sp += 1u;
        }
    }
    return r;
}

// Mirrors mesh::Volume::behind.
fn model_behind(h: u32, q: vec3<f32>, n: TriHit) -> bool {
    let o = vols[h + 14u] + n.tri * 9u;
    let a = vol_v3(o);
    let ab = vol_v3(o + 3u);
    let ac = vol_v3(o + 6u);
    let p = a + n.v * ab + n.w * ac;
    return dot(q - p, cross(ab, ac)) < 0.0;
}

// Mirrors mesh::Volume::distance (prec: its h, the precision in model units).
fn model_de(j: u32, q: vec3<f32>, prec: f32) -> f32 {
    let h = j * MODEL_HEADER;
    let res = vec3<u32>(vols[h], vols[h + 1u], vols[h + 2u]);
    if (res.x == 0u) {
        return 1.0e10;
    }
    let mn = vec3<f32>(vol_f(h + 4u), vol_f(h + 5u), vol_f(h + 6u));
    let voxel = vol_f(h + 7u);
    let nf = vec3<f32>(res);
    let hi = mn + (nf - 1.0) * voxel;
    let g3 = clamp((q - mn) / voxel, vec3<f32>(0.0), nf - 1.0);
    let i0 = min(floor(g3), nf - 2.0);
    let f = g3 - i0;
    let i = vec3<u32>(i0);
    let off = vols[h + 3u];
    let nx = res.x;
    let nxy = res.x * res.y;
    let b = i.x + i.y * nx + i.z * nxy;
    let x00 = mix(vol_dist(off, b), vol_dist(off, b + 1u), f.x);
    let x10 = mix(vol_dist(off, b + nx), vol_dist(off, b + nx + 1u), f.x);
    let x01 = mix(vol_dist(off, b + nxy), vol_dist(off, b + nxy + 1u), f.x);
    let x11 = mix(vol_dist(off, b + nxy + nx), vol_dist(off, b + nxy + nx + 1u), f.x);
    let g = mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z) * 64.0 * voxel;
    let e = MODEL_GRID_ERROR * voxel;
    let far = select(min(g + e, 0.0), max(g - e, 0.0), g > 0.0);
    if (any(q < mn) || any(q > hi)) {
        let lo = vol_v3(h + 8u);
        let up = vol_v3(h + 11u);
        let away = length(q - clamp(q, mn, hi));
        return max(length(max(max(lo - q, q - up), vec3<f32>(0.0))), far - away);
    }
    if (abs(g) - e >= clamp(4.0 * prec, MODEL_NEAR_MIN * voxel, MODEL_NEAR * voxel)) {
        return far;
    }
    let range = MODEL_RANGE * voxel;
    let n = model_nearest(h, q, range);
    if (!n.found) {
        return select(range, -range, g < -voxel);
    }
    let d = sqrt(n.d2);
    var inside = g < -voxel;
    if (!inside && g < 0.0) {
        inside = model_behind(h, q, n);
    }
    return select(d, -d, inside);
}

fn srgb8_linear(p: u32) -> vec3<f32> {
    return srgb_decode3(vec3<f32>(f32(p & 255u), f32((p >> 8u) & 255u), f32((p >> 16u) & 255u)) / 255.0);
}

fn texel_value(p: u32, raw: bool) -> vec3<f32> {
    let c = vec3<f32>(f32(p & 255u), f32((p >> 8u) & 255u), f32((p >> 16u) & 255u)) / 255.0;
    if (raw) {
        return c;
    }
    return srgb_decode3(c);
}

// Mirrors mesh::Texture::value.
fn model_value(e: u32, u: f32, v: f32) -> f32 {
    let c = model_texture(e, u, v, true);
    return (c.x + c.y + c.z) / 3.0;
}

// Mirrors mesh::wrap_index (mode 0 repeat, 1 clamp, 2 mirror).
fn wrap_index(i: i32, n: i32, mode: u32) -> i32 {
    if (mode == 1u) {
        return clamp(i, 0, n - 1);
    }
    if (mode == 2u) {
        let m = ((i % (2 * n)) + 2 * n) % (2 * n);
        return select(m, 2 * n - 1 - m, m >= n);
    }
    return ((i % n) + n) % n;
}

// Mirrors mesh::reduce_coord.
fn reduce_coord(t: f32, mode: u32) -> f32 {
    if (mode == 1u) {
        return clamp(t, -1.0, 2.0);
    }
    if (mode == 2u) {
        return t - 2.0 * floor(t * 0.5);
    }
    return t - floor(t);
}

// Mirrors mesh::Texture::sample (texture table entry at e; raw: Texture::value's stored values
// without sRGB decoding).
fn model_texture(e: u32, u_: f32, v_: f32, raw: bool) -> vec3<f32> {
    let base = vols[e];
    let w = i32(vols[e + 1u]);
    let h = i32(vols[e + 2u]);
    let flags = vols[e + 3u];
    let wu = flags & 3u;
    let wv = (flags >> 2u) & 3u;
    let v = select(v_, 1.0 - v_, (flags & 16u) != 0u);
    let x = reduce_coord(u_, wu) * f32(w) - 0.5;
    let y = reduce_coord(v, wv) * f32(h) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xa = wrap_index(i32(x0), w, wu);
    let xb = wrap_index(i32(x0) + 1, w, wu);
    let ya = wrap_index(i32(y0), h, wv);
    let yb = wrap_index(i32(y0) + 1, h, wv);
    let a = texel_value(vols[base + u32(ya * w + xa)], raw);
    let b = texel_value(vols[base + u32(ya * w + xb)], raw);
    let c = texel_value(vols[base + u32(yb * w + xa)], raw);
    let d = texel_value(vols[base + u32(yb * w + xb)], raw);
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    return top + (bottom - top) * fy;
}

struct ModelSurface {
    base: vec3<f32>,
    spec: f32,
    n: vec3<f32>,
    found: bool,
    // Emitted light (linear RGB; display values after model_surface in display space).
    emis: vec3<f32>,
}

// Mirrors mesh::Volume::normal_map (texture table entry e, model-space normal n).
fn model_normal_map(h: u32, tri: u32, e: u32, strength: f32, u_: f32, v_: f32, n: vec3<f32>) -> vec3<f32> {
    let o = vols[h + 14u] + tri * 9u;
    let ab = vol_v3(o + 3u);
    let ac = vol_v3(o + 6u);
    let s = vols[h + 17u] + tri * 7u;
    let du1 = vol_f(s + 3u) - vol_f(s + 1u);
    let dv1 = vol_f(s + 4u) - vol_f(s + 2u);
    let du2 = vol_f(s + 5u) - vol_f(s + 1u);
    let dv2 = vol_f(s + 6u) - vol_f(s + 2u);
    let det = du1 * dv2 - du2 * dv1;
    if (abs(det) < 1.0e-20) {
        return n;
    }
    let dpdu = (ab * dv2 - ac * dv1) / det;
    let dpdv = (ac * du1 - ab * du2) / det;
    let ou = dpdu - n * dot(dpdu, n);
    let ov = dpdv - n * dot(dpdv, n);
    if (length(ou) <= 1.0e-30 || length(ov) <= 1.0e-30) {
        return n;
    }
    let up = select(-1.0, 1.0, (vols[e + 3u] & 16u) != 0u);
    let c = model_texture(e, u_, v_, true) * 2.0 - 1.0;
    let b = normalize(ou) * (c.x * strength) + normalize(ov) * (c.y * strength * up) + n * max(c.z, 0.0);
    let len = length(b);
    if (len > 0.0) {
        return b / len;
    }
    return n;
}

// Mirrors mesh::Volume::bump (texture table entry e, model-space normal n).
fn model_bump(h: u32, tri: u32, e: u32, height: f32, u_: f32, v_: f32, n: vec3<f32>) -> vec3<f32> {
    let o = vols[h + 14u] + tri * 9u;
    let ab = vol_v3(o + 3u);
    let ac = vol_v3(o + 6u);
    let s = vols[h + 17u] + tri * 7u;
    let du1 = vol_f(s + 3u) - vol_f(s + 1u);
    let dv1 = vol_f(s + 4u) - vol_f(s + 2u);
    let du2 = vol_f(s + 5u) - vol_f(s + 1u);
    let dv2 = vol_f(s + 6u) - vol_f(s + 2u);
    let det = du1 * dv2 - du2 * dv1;
    if (abs(det) < 1.0e-20) {
        return n;
    }
    let dpdu = (ab * dv2 - ac * dv1) / det;
    let dpdv = (ac * du1 - ab * du2) / det;
    let nn = dot(n, cross(dpdu, dpdv));
    if (abs(nn) < 1.0e-20) {
        return n;
    }
    let eu = 1.0 / f32(vols[e + 1u]);
    let ev = 1.0 / f32(vols[e + 2u]);
    let hu = (model_value(e, u_ + eu, v_) - model_value(e, u_ - eu, v_)) / (2.0 * eu) * height;
    let hv = (model_value(e, u_, v_ + ev) - model_value(e, u_, v_ - ev)) / (2.0 * ev) * height;
    let b = n - (hu * cross(dpdv, n) + hv * cross(n, dpdu)) / nn;
    let len = length(b);
    if (len > 0.0) {
        return b / len;
    }
    return n;
}

// Mirrors mesh::Volume::surface (model j, model-space point q and normal n; base: -1 without
// colors). bump: bend the normal.
fn model_surf(j: u32, q: vec3<f32>, n: vec3<f32>, bump: bool) -> ModelSurface {
    var r: ModelSurface;
    r.base = vec3<f32>(-1.0);
    r.spec = 1.0;
    r.n = n;
    r.found = false;
    r.emis = vec3<f32>(0.0);
    let h = j * MODEL_HEADER;
    let sh = vols[h + 17u];
    if (vols[h] == 0u || sh == 0u) {
        return r;
    }
    let near = model_nearest(h, q, MODEL_RANGE * vol_f(h + 7u));
    if (!near.found) {
        return r;
    }
    r.found = true;
    let t = near.tri;
    let u_ = 1.0 - near.v - near.w;
    let s = sh + t * 7u;
    let mat = vols[s];
    let has_mat = mat < vols[h + 20u];
    let m = vols[h + 19u] + mat * 16u;
    let tu = vol_f(s + 1u) * u_ + vol_f(s + 3u) * near.v + vol_f(s + 5u) * near.w;
    let tv = vol_f(s + 2u) * u_ + vol_f(s + 4u) * near.v + vol_f(s + 6u) * near.w;
    let ntex = vols[h + 22u];
    let table = vols[h + 21u];
    if (vols[h + 23u] != 0u) {
        var c = vec3<f32>(1.0);
        var tex = 0xffffffffu;
        if (has_mat) {
            c = vol_v3(m);
            tex = vols[m + 3u];
        }
        let vc = vols[h + 18u];
        if (vc != 0u) {
            let o = vc + t * 3u;
            c *= srgb8_linear(vols[o]) * u_ + srgb8_linear(vols[o + 1u]) * near.v + srgb8_linear(vols[o + 2u]) * near.w;
        }
        if (tex < ntex) {
            c *= model_texture(table + tex * 4u, tu, tv, false);
        }
        r.base = c;
    }
    if (!has_mat) {
        return r;
    }
    let spec = vols[m + 6u];
    if (spec < ntex) {
        r.spec = model_value(table + spec * 4u, tu, tv);
    }
    let bmap = vols[m + 4u];
    if (bump && bmap < ntex) {
        r.n = model_bump(h, t, table + bmap * 4u, vol_f(m + 5u), tu, tv, n);
    }
    let nmap = vols[m + 7u];
    if (bump && nmap < ntex) {
        r.n = model_normal_map(h, t, table + nmap * 4u, vol_f(m + 8u), tu, tv, r.n);
    }
    let em = vol_v3(m + 9u);
    if (any(em > vec3<f32>(0.0))) {
        var et = vec3<f32>(1.0);
        let emap = vols[m + 12u];
        if (emap < ntex) {
            et = model_texture(table + emap * 4u, tu, tv, false);
        }
        r.emis = em * et;
    }
    return r;
}

// Mirrors Shader::model_color.
fn model_color(obj: u32, pos: vec3<f32>, base: vec3<f32>) -> vec3<f32> {
    if (obj == 0u) {
        return base;
    }
    let ob = objs[obj - 1u];
    if (ob.misc.w < 1.5 || u32(ob.mat2.y) != 4u) {
        return base;
    }
    let c = model_surf(obj - 1u, obj_local(obj - 1u, pos), vec3<f32>(0.0), false).base;
    if (c.x < 0.0) {
        return base;
    }
    if (u.bg_rot[1].w > 0.5) {
        return srgb_encode3(c);
    }
    return c;
}

// Mirrors Shader::model_surface: color, specular factor and world normal of a 3D model.
fn model_surface(obj: u32, pos: vec3<f32>, base: vec3<f32>, n: vec3<f32>) -> ModelSurface {
    var r: ModelSurface;
    r.base = base;
    r.spec = 1.0;
    r.n = n;
    r.emis = vec3<f32>(0.0);
    if (obj == 0u) {
        return r;
    }
    let ob = objs[obj - 1u];
    if (ob.misc.w < 1.5 || u32(ob.mat2.y) != 4u) {
        return r;
    }
    // Mirrors compose::normal_to_local / normal_to_world.
    let nl = normalize(vec3<f32>(dot(ob.inv0.xyz, n), dot(ob.inv1.xyz, n), dot(ob.inv2.xyz, n)) * ob.size.xyz);
    let s = model_surf(obj - 1u, obj_local(obj - 1u, pos), nl, true);
    if (!s.found) {
        return r;
    }
    if (s.base.x >= 0.0) {
        r.base = s.base;
        if (u.bg_rot[1].w > 0.5) {
            r.base = srgb_encode3(s.base);
        }
    }
    r.spec = s.spec;
    r.emis = s.emis;
    if (u.bg_rot[1].w > 0.5) {
        r.emis = srgb_encode3(s.emis);
    }
    // The transpose undoes the inverse rotation.
    let m = s.n / ob.size.xyz;
    r.n = normalize(ob.inv0.xyz * m.x + ob.inv1.xyz * m.y + ob.inv2.xyz * m.z);
    return r;
}

// Mirrors ObjectProgram::local (compose::to_local, then compose::repeat_fold).
fn obj_local(j: u32, p: vec3<f32>) -> vec3<f32> {
    let ob = objs[j];
    let d = p - ob.pos.xyz;
    var q = vec3<f32>(dot(ob.inv0.xyz, d), dot(ob.inv1.xyz, d), dot(ob.inv2.xyz, d)) / ob.size.xyz;
    for (var k = 0; k < 3; k++) {
        let c = ob.rep[k];
        if (c > 0.0) {
            var n = floor(q[k] / c + 0.5);
            if (ob.rep_lim[k] > 0.0) {
                n = clamp(n, -ob.rep_lim[k], ob.rep_lim[k]);
            }
            q[k] -= c * n;
        }
    }
    return q;
}

// Mirrors compose::primitive_distance.
fn prim_de(kind: u32, a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>) -> f32 {
    if (kind == 0u) {
        return q.z;
    }
    if (kind == 1u) {
        let r = max(a.w, 0.0);
        let hs = max(a.xyz * 0.5 - vec3<f32>(r), vec3<f32>(0.0));
        let d = abs(q) - hs;
        return length(max(d, vec3<f32>(0.0))) + min(max(d.x, max(d.y, d.z)), 0.0) - r;
    }
    if (kind == 2u) {
        return length(q) - a.x;
    }
    if (kind == 3u) {
        let r = max(a.z, 0.0);
        let dx = length(q.xy) - max(a.x - r, 0.0);
        let dz = abs(q.z) - max(a.y * 0.5 - r, 0.0);
        return min(max(dx, dz), 0.0) + length(max(vec2<f32>(dx, dz), vec2<f32>(0.0))) - r;
    }
    if (kind == 4u) {
        let xy = length(q.xy) - a.x;
        return length(vec2<f32>(xy, q.z)) - a.y;
    }
    if (kind == 6u) {
        let r = max(a.x, 0.0);
        let hh = max(a.y * 0.5 - r, 0.0);
        return length(vec3<f32>(q.xy, q.z - clamp(q.z, -hh, hh))) - r;
    }
    if (kind == 7u) {
        // Capped cone (exact; after Inigo Quilez).
        let r1 = max(a.x, 0.0);
        let r2 = max(a.y, 0.0);
        let h = max(a.z * 0.5, 1.0e-9);
        let qq = vec2<f32>(length(q.xy), q.z);
        let k1 = vec2<f32>(r2, h);
        let k2 = vec2<f32>(r2 - r1, 2.0 * h);
        let ca = vec2<f32>(qq.x - min(qq.x, select(r2, r1, qq.y < 0.0)), abs(qq.y) - h);
        let cb = qq - k1 + k2 * clamp(dot(k1 - qq, k2) / dot(k2, k2), 0.0, 1.0);
        let sg = select(1.0, -1.0, cb.x < 0.0 && ca.y < 0.0);
        return sg * sqrt(min(dot(ca, ca), dot(cb, cb)));
    }
    if (kind == 8u) {
        // Hexagonal prism (exact; after Inigo Quilez).
        let k = vec3<f32>(-0.8660254037844386, 0.5, 0.5773502691896258);
        let r = max(a.x, 0.0);
        var p = abs(q.xy);
        p -= 2.0 * min(dot(k.xy, p), 0.0) * k.xy;
        let ex = p.x - clamp(p.x, -k.z * r, k.z * r);
        let dx = length(vec2<f32>(ex, p.y - r)) * sign(p.y - r);
        let dz = abs(q.z) - a.y * 0.5;
        return min(max(dx, dz), 0.0) + length(max(vec2<f32>(dx, dz), vec2<f32>(0.0)));
    }
    if (kind == 9u) {
        // Equilateral triangle (exact; after Inigo Quilez), extruded along z.
        let k = 1.7320508075688772;
        let r = max(a.x, 0.0) * 0.5;
        var p = vec2<f32>(abs(q.x) - r, q.y + r / k);
        if (p.x + k * p.y > 0.0) {
            p = vec2<f32>(p.x - k * p.y, -k * p.x - p.y) * 0.5;
        }
        p.x -= clamp(p.x, -2.0 * r, 0.0);
        let dx = -length(p) * sign(p.y);
        let dz = abs(q.z) - a.y * 0.5;
        return min(max(dx, dz), 0.0) + length(max(vec2<f32>(dx, dz), vec2<f32>(0.0)));
    }
    if (kind == 10u) {
        return seabed_distance(a, a2, a3, q);
    }
    if (kind == 11u) {
        return landscape_distance(a, a2, a3, a4, q);
    }
    if (PLANET && kind == 12u) {
        return planet_distance(a, a2, a3, a4, q, 0.0);
    }
    return water_distance(a, a2, vec4<f32>(0.0), a4, q, 1.0e30);
}

// Mirrors compose::seabed_height: hills from four octaves of value noise, sand ripples.
fn seabed_height(a: vec4<f32>, a2: vec4<f32>, x: f32, y: f32) -> f32 {
    let size = max(abs(a.y), 1.0e-6);
    var sum = 0.0;
    var amp = 1.0;
    var f = 1.0 / size;
    for (var o = 0; o < 4; o++) {
        let off = f32(o) * 17.31;
        sum += amp * (water_noise(x * f + off, y * f - off) * 2.0 - 1.0);
        amp *= 0.5;
        f *= 2.0;
    }
    let len = max(abs(a.w), 1.0e-6);
    let ang = radians(a2.x);
    let u = x * cos(ang) + y * sin(ang);
    let warp = (water_noise(x / (len * 6.0) + 3.1, y / (len * 6.0) + 8.7) * 2.0 - 1.0) * len * 1.5;
    let ripple = 0.5 + 0.5 * sin((u + warp) * 6.283185307179586 / len);
    return a.x * sum / 1.875 + a.z * ripple;
}

// Mirrors landscape::noise_d: value noise -1..1 (x) with its gradient (y, z).
fn land_noise(x: f32, y: f32, salt: i32) -> vec3<f32> {
    let i = floor(vec2<f32>(x, y));
    let f = vec2<f32>(x, y) - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let ix = i32(i.x);
    let iy = i32(i.y);
    let a = hash3(ix, iy, salt);
    let b = hash3(ix + 1, iy, salt);
    let c = hash3(ix, iy + 1, salt);
    let d = hash3(ix + 1, iy + 1, salt);
    let k1 = b - a;
    let k2 = c - a;
    let k4 = a - b - c + d;
    let n = a + k1 * u.x + k2 * u.y + k4 * u.x * u.y;
    return vec3<f32>(2.0 * n - 1.0, 2.0 * du.x * (k1 + k4 * u.y), 2.0 * du.y * (k2 + k4 * u.x));
}

// Mirrors landscape::salt.
fn land_salt(a2: vec4<f32>) -> i32 {
    return 31 + i32(round(clamp(a2.z, -1.0e6, 1.0e6))) * 16;
}

// Mirrors landscape::relief (a: height, size, detail, erosion; a2: ridges, warp, seed, sea).
// x the sum, y its part from the first three octaves.
fn land_relief(a: vec4<f32>, a2: vec4<f32>, px: f32, py: f32) -> vec2<f32> {
    let detail = clamp(a.z, 1.0, 10.0);
    let erosion = clamp(a.w, 0.0, 1.0) * 0.35;
    let ridges = clamp(a2.x, 0.0, 1.0);
    let salt = land_salt(a2);
    var sum = 0.0;
    var amp = 1.0;
    var base = 0.0;
    var g = vec2<f32>(0.0);
    var o = vec2<f32>(px, py);
    var cs = vec2<f32>(1.0, 0.0);
    for (var k = 0; k < 10; k++) {
        let w = clamp(detail - f32(k), 0.0, 1.0);
        if (w <= 0.0) {
            break;
        }
        let off = f32(k) * 17.31;
        let nd = land_noise(o.x + off, o.y - off, salt);
        let v = nd.x + ridges * (1.0 - 2.0 * abs(nd.x) - nd.x);
        g += vec2<f32>(cs.x * nd.y + cs.y * nd.z, -cs.y * nd.y + cs.x * nd.z);
        sum += w * amp * v / (1.0 + erosion * dot(g, g));
        if (k < 3) {
            base = sum;
        }
        amp *= 0.5;
        o = vec2<f32>(2.0 * (0.8 * o.x - 0.6 * o.y), 2.0 * (0.6 * o.x + 0.8 * o.y));
        cs = vec2<f32>(0.8 * cs.x - 0.6 * cs.y, 0.6 * cs.x + 0.8 * cs.y);
    }
    return vec2<f32>(sum, base);
}

// Mirrors landscape::terrace_rise.
fn land_rise(a4: vec4<f32>) -> f32 {
    return 0.6 - 0.52 * clamp(a4.w, 0.0, 1.0);
}

// Mirrors landscape::landscape_height (a4: island radius, coast, terrace step, sharpness).
fn landscape_height(a: vec4<f32>, a2: vec4<f32>, a4: vec4<f32>, x: f32, y: f32) -> f32 {
    let size = max(abs(a.y), 1.0e-6);
    let height = abs(a.x);
    var px = x / size;
    var py = y / size;
    let warp = clamp(a2.y, 0.0, 1.0);
    if (warp > 0.0) {
        let salt = land_salt(a2);
        let wx = land_noise(px * 0.5 + 5.2, py * 0.5 + 1.3, salt + 5).x;
        let wy = land_noise(px * 0.5 + 1.7, py * 0.5 + 9.2, salt + 6).x;
        px += warp * 0.5 * wx;
        py += warp * 0.5 * wy;
    }
    let rb = land_relief(a, a2, px, py);
    var h = height * (0.5 + 0.5 * rb.x);
    if (a4.z > 0.0) {
        let hb = height * (0.5 + 0.5 * rb.y);
        let step = max(a4.z, 1.0e-6);
        let rise = land_rise(a4);
        let x = hb / step;
        let k = floor(x);
        let t = clamp((x - k - (1.0 - rise)) / rise, 0.0, 1.0);
        let stepped = step * (k + t * t * (3.0 - 2.0 * t));
        h += (stepped - hb) * 0.85;
    }
    if (a4.x > 0.0) {
        let coast = max(abs(a4.y), 1.0e-6);
        let jag = land_noise(x / (coast * 1.5) + 3.3, y / (coast * 1.5) + 7.1, land_salt(a2) + 9).x;
        let r = length(vec2<f32>(x, y)) + coast * 0.4 * jag;
        let t = clamp((r - (a4.x - coast)) / (2.0 * coast), 0.0, 1.0);
        let m = 1.0 - t * t * (3.0 - 2.0 * t);
        let fl = a2.w - 0.6 * height;
        h = fl + (h - fl) * m;
    }
    return h;
}

// Mirrors landscape::bounds: x the steepest slope, y the highest point.
fn landscape_bounds(a: vec4<f32>, a2: vec4<f32>, a4: vec4<f32>) -> vec2<f32> {
    let size = max(abs(a.y), 1.0e-6);
    let height = abs(a.x);
    let detail = clamp(a.z, 1.0, 10.0);
    let ridges = clamp(a2.x, 0.0, 1.0);
    var top = 0.0;
    var slope = 0.0;
    var amp = 1.0;
    var f = 1.0;
    var base = 0.0;
    for (var o = 0; o < 10; o++) {
        let w = clamp(detail - f32(o), 0.0, 1.0);
        top += w * amp;
        slope += w * amp * f;
        if (o < 3) {
            base = slope;
        }
        amp *= 0.5;
        f *= 2.0;
    }
    if (a4.z > 0.0) {
        slope += base * 0.85 * (1.5 / land_rise(a4) - 1.0);
    }
    let ns = 3.75 * 1.4142135623730951;
    let warp = 1.0 + clamp(a2.y, 0.0, 1.0) * 0.25 * ns * 1.4142135623730951;
    var steep = height * 0.5 / size * slope * ns * (1.0 + ridges) * warp * 0.35;
    var high = height * (0.5 + 0.5 * top);
    if (a4.z > 0.0) {
        high += a4.z;
    }
    if (a4.x > 0.0) {
        let coast = max(abs(a4.y), 1.0e-6);
        let fl = a2.w - 0.6 * height;
        let low = height * (0.5 - 0.5 * top) - max(a4.z, 0.0);
        let range = max(abs(high - fl), abs(low - fl));
        let rate = 1.5 / (2.0 * coast) * (1.0 + 0.4 * ns / 1.5);
        steep += range * rate;
        high = max(high, fl);
    }
    return vec2<f32>(steep, high);
}

// Mirrors landscape::landscape_distance.
fn landscape_distance(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>) -> f32 {
    let b = landscape_bounds(a, a2, a4);
    let above = q.z - b.y;
    if (above > max(abs(b.y), 1.0e-6)) {
        return above;
    }
    let d = (q.z - landscape_height(a, a2, a4, q.x, q.y)) / sqrt(1.0 + b.x * b.x);
    return select(d, max(d, above), above > 0.0);
}

// Mirrors landscape::landscape_color (a3: sand, snow line, rock slope, snow).
fn landscape_color(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, size: f32) -> f32 {
    return landscape_zone(a, a2, a3, a4, q, landscape_height(a, a2, a4, q.x, q.y), size).y;
}

// Mirrors landscape::landscape_zone: x the zone (0 sand, 1 grass, 2 rock, 3 snow), y the color
// value, z the large-scale slope; h0 the ground height at q.
fn landscape_zone(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, h0: f32, size: f32) -> vec3<f32> {
    let e = max(abs(a.y), 1.0e-6) * 0.01;
    let hx = landscape_height(a, a2, a4, q.x + e, q.y) - h0;
    let hy = landscape_height(a, a2, a4, q.x, q.y + e) - h0;
    let slope = length(vec2<f32>(hx, hy)) / e;
    let ps = max(abs(size), 1.0e-6);
    let n1 = 0.5 + 0.5 * land_noise(q.x / ps, q.y / ps, 77).x;
    let n2 = 0.5 + 0.5 * land_noise(q.x / ps * 4.0 + 11.0, q.y / ps * 4.0, 78).x;
    let r = land_rules(a, a2, a3, q.z, a3.y, slope, n1, n2);
    return vec3<f32>(r.x, r.y, slope);
}

// Mirrors landscape::zone_rules: x the zone (0 sand, 1 grass, 2 rock, 3 snow), y the color
// value of ground z high with the snow line `line`.
fn land_rules(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, z: f32, line: f32, slope: f32, n1: f32, n2: f32) -> vec2<f32> {
    let height = max(abs(a.x), 1.0e-6);
    let sea = a2.w;
    let sand = max(a3.x, 0.0);
    let rock = max(abs(a3.z), 1.0e-6);
    let snow = clamp(a3.w, 0.0, 1.0);
    if (snow > 0.0 && z > line - (n1 - 0.5) * 0.2 * height && slope < rock * (0.4 + 1.2 * snow) * (0.8 + 0.4 * n2)) {
        return vec2<f32>(3.0, 0.82 + 0.16 * n2);
    }
    if (slope > rock * (0.8 + 0.4 * n1)) {
        let strata = 0.5 + 0.5 * sin((z / (height * 0.035) + 3.0 * n1) * 6.283185307179586);
        return vec2<f32>(2.0, 0.55 + 0.2 * (0.35 * strata + 0.65 * n2));
    }
    if (z < sea + sand * (0.6 + 0.8 * n1)) {
        let t = clamp((z - sea + sand) / (2.0 * sand + 1.0e-9), 0.0, 1.0);
        return vec2<f32>(0.0, 0.02 + 0.16 * (0.7 * t + 0.3 * n2));
    }
    let t = clamp((z - sea) / max(line - sea, 1.0e-6), 0.0, 1.0);
    return vec2<f32>(1.0, 0.25 + 0.25 * (0.55 * t + 0.45 * n1));
}

// Mirrors planet::noise3_d: x the value -1..1, yzw its gradient.
fn planet_noise(p: vec3<f32>, salt: i32) -> vec4<f32> {
    let i = floor(p);
    return planet_noise_at(vec3<i32>(i), p - i, salt);
}

// Mirrors planet::noise3_at: the noise in the lattice cell c at the fraction f.
fn planet_noise_at(c: vec3<i32>, f: vec3<f32>, salt: i32) -> vec4<f32> {
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let ix = c.x;
    let iy = c.y;
    let iz = c.z + salt;
    let c000 = hash3(ix, iy, iz);
    let c100 = hash3(ix + 1, iy, iz);
    let c010 = hash3(ix, iy + 1, iz);
    let c110 = hash3(ix + 1, iy + 1, iz);
    let c001 = hash3(ix, iy, iz + 1);
    let c101 = hash3(ix + 1, iy, iz + 1);
    let c011 = hash3(ix, iy + 1, iz + 1);
    let c111 = hash3(ix + 1, iy + 1, iz + 1);
    let k1 = c100 - c000;
    let k2 = c010 - c000;
    let k3 = c001 - c000;
    let k4 = c000 - c100 - c010 + c110;
    let k5 = c000 - c010 - c001 + c011;
    let k6 = c000 - c100 - c001 + c101;
    let k7 = -c000 + c100 + c010 - c110 + c001 - c101 - c011 + c111;
    let n = c000 + k1 * u.x + k2 * u.y + k3 * u.z + k4 * u.x * u.y + k5 * u.y * u.z + k6 * u.z * u.x + k7 * u.x * u.y * u.z;
    let g = du * vec3<f32>(k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z, k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x, k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y);
    return vec4<f32>(2.0 * n - 1.0, 2.0 * g);
}

// Mirrors planet::salt.
fn planet_salt(a2: vec4<f32>) -> i32 {
    return 31 + i32(round(clamp(a2.z, -1.0e5, 1.0e5))) * 1009;
}

// Mirrors planet::TURN (rows) applied to p.
fn planet_turn(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.8 * p.y + 0.6 * p.z, -0.8 * p.x + 0.36 * p.y - 0.48 * p.z, -0.6 * p.x - 0.48 * p.y + 0.64 * p.z);
}

// Mirrors planet::planet_detail: octaves where a pixel covers `footprint`.
fn planet_detail(a: vec4<f32>, footprint: f32) -> f32 {
    let d = clamp(a.z, 1.0, 24.0);
    if (footprint <= 0.0) {
        return d;
    }
    let size = max(abs(a.y), 1.0e-6);
    return max(min(d, log2(size / (2.0 * footprint)) + 1.0), 1.0);
}

// Mirrors planet::relief (a4: radius, polar caps, roughness).
fn planet_relief(a: vec4<f32>, a2: vec4<f32>, a4: vec4<f32>, p: vec3<f32>, up: vec3<f32>, detail: f32) -> f32 {
    let erosion = clamp(a.w, 0.0, 1.0) * 0.35;
    let ridges = clamp(a2.x, 0.0, 1.0);
    let salt = planet_salt(a2);
    let gain = clamp(a4.z, 0.35, 0.65);
    var sum = 0.0;
    var amp = 1.0;
    var g = vec3<f32>(0.0);
    var o = p;
    var b0 = vec3<f32>(1.0, 0.0, 0.0);
    var b1 = vec3<f32>(0.0, 1.0, 0.0);
    var b2 = vec3<f32>(0.0, 0.0, 1.0);
    for (var k = 0; k < 24; k++) {
        let w = clamp(detail - f32(k), 0.0, 1.0);
        if (w <= 0.0) {
            break;
        }
        let off = f32(k) * 17.31;
        let nd = planet_noise(o + vec3<f32>(off, -off, 0.5 * off), salt);
        let v = nd.x + ridges * (1.0 - 2.0 * abs(nd.x) - nd.x);
        g += b0 * nd.y + b1 * nd.z + b2 * nd.w;
        let gt = g - up * dot(g, up);
        sum += w * amp * v / (1.0 + erosion * dot(gt, gt));
        amp *= gain;
        o = planet_turn(o) * 2.0;
        let n0 = 0.8 * b1 + 0.6 * b2;
        let n1 = -0.8 * b0 + 0.36 * b1 - 0.48 * b2;
        let n2 = -0.6 * b0 - 0.48 * b1 + 0.64 * b2;
        b0 = n0;
        b1 = n1;
        b2 = n2;
    }
    return sum;
}

// Mirrors planet::planet_height: the ground above the radius in the direction u.
fn planet_height(a: vec4<f32>, a2: vec4<f32>, a4: vec4<f32>, dir: vec3<f32>, detail: f32) -> f32 {
    let size = max(abs(a.y), 1.0e-6);
    var p = dir * (max(abs(a4.x), 1.0e-6) / size);
    let warp = clamp(a2.y, 0.0, 1.0);
    if (warp > 0.0) {
        let s = planet_salt(a2);
        let hh = p * 0.5;
        let w = vec3<f32>(planet_noise(hh + vec3<f32>(5.2, 1.3, 7.7), s + 5).x, planet_noise(hh + vec3<f32>(1.7, 9.2, 3.4), s + 6).x, planet_noise(hh + vec3<f32>(8.3, 2.8, 6.1), s + 7).x);
        p += w * (warp * 0.5);
    }
    var fractal = 0.0;
    if (u.pnear[205].x > 0.0) {
        fractal = u.pnear[205].x * relief_field(dir, vec3<f32>(0.0), false);
    }
    return abs(a.x) * 0.5 * planet_relief(a, a2, a4, p, dir, detail) + fractal;
}

// The planet's fractal relief (mirrors planet_relief): a cube map of SIDE² texels per face
// (f32 bits) in `maps` under 0xffffffd0, read with a cubic B-spline; faces blend near edges.
const RELIEF_FACE: f32 = 512.0;
const RELIEF_BORDER: f32 = 16.0;
const RELIEF_SIDE: i32 = 544;
const RELIEF_BLEND: f32 = 0.04;

// Start of the relief's texels in `maps`, 0 when missing.
fn relief_base() -> u32 {
    let i = map_find_u(0xffffffd0u);
    if (i < 0) {
        return 0u;
    }
    return maps[1u + 4u * u32(i) + 3u];
}

fn relief_axis(i: i32) -> vec3<f32> {
    return vec3<f32>(f32(i == 0), f32(i == 1), f32(i == 2));
}

fn relief_texel(a: f32) -> f32 {
    return (a + 1.0) * 0.5 * RELIEF_FACE - 0.5 + RELIEF_BORDER;
}

fn relief_face_weight(r: f32) -> f32 {
    let t = clamp((r - (1.0 - RELIEF_BLEND)) / RELIEF_BLEND, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// Mirrors ReliefMap::spline: face f at the cell (cx, cy) and fraction t, texels minus `minus`.
fn relief_spline(base: u32, f: i32, cx: i32, cy: i32, t: vec2<f32>, minus: f32) -> f32 {
    let wx = spline_weights(t.x);
    let wy = spline_weights(t.y);
    var s = 0.0;
    for (var b = 0; b < 4; b++) {
        let j = clamp(cy + b - 1, 0, RELIEF_SIDE - 1);
        var row = 0.0;
        for (var a = 0; a < 4; a++) {
            let i = clamp(cx + a - 1, 0, RELIEF_SIDE - 1);
            row += wx[a] * (bitcast<f32>(maps[base + u32((f * RELIEF_SIDE + j) * RELIEF_SIDE + i)]) - minus);
        }
        s += wy[b] * row;
    }
    return s;
}

// The relief's field at the local point c + d minus the field at the reference point; `near`:
// faces in use at the reference point take its texel cell and fraction plus the offset in
// difference form (exact for small d; planet_relief::NearRelief::delta), otherwise (and for
// `near` false, with c + d any local point and nothing subtracted) the direct lookup.
fn relief_field(c: vec3<f32>, d: vec3<f32>, near: bool) -> f32 {
    let base = relief_base();
    if (base == 0u) {
        return 0.0;
    }
    let q = c + d;
    let ax = abs(q);
    let m = max(max(ax.x, ax.y), max(ax.z, 1.0e-30));
    let minus = select(0.0, u.pnear[205].z, near);
    var v = 0.0;
    var ws = 0.0;
    for (var i = 0; i < 3; i++) {
        let w = relief_face_weight(ax[i] / m);
        if (w <= 0.0) {
            continue;
        }
        let neg = q[i] < 0.0;
        let f = 2 * i + select(0, 1, neg);
        let n = relief_axis(i) * select(1.0, -1.0, neg);
        let s = relief_axis((i + 1) % 3);
        let t = relief_axis((i + 2) % 3);
        let qn = dot(q, n);
        var x = relief_texel(dot(q, s) / qn);
        var y = relief_texel(dot(q, t) / qn);
        var cell = vec2<i32>(0);
        let fr = u.pnear[199 + f];
        if (near && fr.z > 0.5) {
            let cn = dot(c, n);
            let k = 0.5 * RELIEF_FACE / (qn * cn);
            x = fr.x + (dot(d, s) * cn - dot(c, s) * dot(d, n)) * k;
            y = fr.y + (dot(d, t) * cn - dot(c, t) * dot(d, n)) * k;
            cell = vec2<i32>(bitcast<i32>(u.pcell[27 + f].x), bitcast<i32>(u.pcell[27 + f].y));
        }
        let fl = floor(vec2<f32>(x, y));
        v += w * relief_spline(base, f, cell.x + i32(fl.x), cell.y + i32(fl.y), vec2<f32>(x, y) - fl, minus);
        ws += w;
    }
    return v / max(ws, 1.0e-30);
}

// Mirrors planet::bounds: x the steepest slope, y the highest point above the radius.
fn planet_bounds(a: vec4<f32>, a2: vec4<f32>, a4: vec4<f32>, detail: f32) -> vec2<f32> {
    let size = max(abs(a.y), 1.0e-6);
    let height = abs(a.x);
    let ridges = clamp(a2.x, 0.0, 1.0);
    let gain = clamp(a4.z, 0.35, 0.65);
    var top = 0.0;
    var slope = 0.0;
    var amp = 1.0;
    var f = 1.0;
    for (var o = 0; o < 24; o++) {
        let w = clamp(detail - f32(o), 0.0, 1.0);
        top += w * amp;
        slope += w * amp * f;
        amp *= gain;
        f *= 2.0;
    }
    let ns = 3.75 * 1.7320508075688772;
    let warp = 1.0 + clamp(a2.y, 0.0, 1.0) * 0.25 * ns * 1.7320508075688772;
    return vec2<f32>(height * 0.5 / size * slope * ns * (1.0 + ridges) * warp * 0.2 + u.pnear[205].y, height * 0.5 * top + u.pnear[205].x);
}

// Mirrors Program::planet_footprint: the ground one pixel covers (planet units).
fn planet_footprint(p: vec3<f32>, sc: f32) -> f32 {
    return u.planet[1].w * length(p - u.planet[1].xyz) / sc;
}

// Mirrors planet::planet_distance.
fn planet_distance(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, footprint: f32) -> f32 {
    let rg = max(abs(a4.x), 1.0e-6);
    let r = length(q);
    let detail = planet_detail(a, footprint);
    let b = planet_bounds(a, a2, a4, detail);
    let above = r - (rg + b.y);
    if (above > max(b.y, rg * 1.0e-4)) {
        return above;
    }
    let below = r - (rg - b.y);
    if (r < rg * 1.0e-6) {
        return below;
    }
    let h = planet_height(a, a2, a4, q / r, detail);
    let k = b.x * rg / max(max(r, rg - b.y), rg * 1.0e-3);
    let d = (r - rg - h) / sqrt(1.0 + k * k);
    if (above > 0.0) {
        return max(d, above);
    }
    if (below < 0.0) {
        return min(d, below);
    }
    return d;
}

// The noise at a lattice point given as the reference point's cell c and fraction f
// (u.pcell, u.pnear) plus the offset d in cells.
fn planet_noise_near(c: vec4<u32>, f: vec3<f32>, d: vec3<f32>, salt: i32) -> vec4<f32> {
    let x = f + d;
    let fl = floor(x);
    return planet_noise_at(bitcast<vec3<i32>>(c.xyz) + vec3<i32>(fl), x - fl, salt);
}

// Quadratic form of a symmetric matrix (xx, yy, zz, xy in h, yz, zx in h2.xy).
fn planet_quad(h: vec4<f32>, h2: vec4<f32>, v: vec3<f32>) -> f32 {
    return h.x * v.x * v.x + h.y * v.y * v.y + h.z * v.z * v.z + 2.0 * (h.w * v.x * v.y + h2.x * v.y * v.z + h2.y * v.z * v.x);
}

// planet_distance at the world point p relative to the GPU's origin (planet::NearFrame in
// u.pnear / u.pcell; around a planet the origin is the camera). Positions, the octaves'
// lattice points and the height are the origin's values (f64 on the CPU) plus differences
// that stay small near it, so f32 keeps the ground exact close to the camera: the first
// octaves come from a Taylor expansion at the origin while the point is within their zone, the
// rest from the noise at the origin's lattice point plus the offset.
// The local offset of the world point p from the reference point (planet::NearFrame).
fn planet_offset(p: vec3<f32>) -> vec3<f32> {
    let pr = p - u.pnear[198].xyz;
    return vec3<f32>(dot(u.pnear[1].xyz, pr), dot(u.pnear[2].xyz, pr), dot(u.pnear[3].xyz, pr));
}

// The height over the mean ground of the point at the local offset d from the reference
// point (x) and its change from the reference point's (y), both exact for small d.
fn planet_alt_near(d: vec3<f32>) -> vec2<f32> {
    let c = u.pnear[0].xyz;
    let rg = u.pnear[1].w;
    let rc = max(u.pnear[3].w, rg * 1.0e-6);
    let r = length(c + d);
    // |q|² − |c|².
    let s2 = 2.0 * dot(c, d) + dot(d, d);
    let dr = s2 / (r + rc);
    return vec2<f32>((u.pnear[2].w + s2) / (r + rg), (s2 - u.pnear[4].y * dr) / (r + rg));
}

// The last point of planet_distance_near: its local offset, height over the mean ground and
// that height's change from the reference point's, the detail, and the ground's height under
// it (the relief's top when it is far above).
var<private> pn_d: vec3<f32> = vec3<f32>(0.0);
var<private> pn_alt: f32 = 0.0;
var<private> pn_dalt: f32 = 0.0;
var<private> pn_detail: f32 = 1.0;
var<private> pn_ground: f32 = 0.0;

fn planet_distance_near(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, p: vec3<f32>, footprint: f32) -> f32 {
    let d = planet_offset(p);
    let rg = u.pnear[1].w;
    let r = length(u.pnear[0].xyz + d);
    let ad = planet_alt_near(d);
    let alt = ad.x;
    let detail = planet_detail(a, footprint);
    let b = planet_bounds(a, a2, a4, detail);
    pn_d = d;
    pn_alt = alt;
    pn_dalt = ad.y;
    pn_detail = detail;
    pn_ground = b.y;
    let above = alt - b.y;
    if (above > max(b.y, rg * 1.0e-4)) {
        return above;
    }
    let below = alt + b.y;
    if (r < rg * 1.0e-6) {
        return below;
    }
    let h = planet_above_near(a, a2, a3, a4, d, detail);
    pn_ground = alt - h;
    let k = b.x * rg / max(max(r, rg - b.y), rg * 1.0e-3);
    let dd = h / sqrt(1.0 + k * k);
    if (above > 0.0) {
        return max(dd, above);
    }
    if (below < 0.0) {
        return min(dd, below);
    }
    return dd;
}

// The height over the ground (detail octaves) of the point at the local offset d from the
// reference point: the numerator of planet_distance_near.
fn planet_above_near(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, d: vec3<f32>, detail: f32) -> f32 {
    let c = u.pnear[0].xyz;
    let rg = u.pnear[1].w;
    let rc = max(u.pnear[3].w, rg * 1.0e-6);
    let n4 = u.pnear[4];
    let q = c + d;
    let r = max(length(q), rg * 1.0e-6);
    let s2 = 2.0 * dot(c, d) + dot(d, d);
    let dr = s2 / (r + rc);
    let dalt = (s2 - n4.y * dr) / (r + rg);
    let up = q / r;
    // The base point's offset (point on the sphere / size).
    let db = (d / r - c * (dr / (r * rc))) * n4.x;
    let lb = length(db);
    var dp = db;
    let warp = clamp(a2.y, 0.0, 1.0);
    if (warp > 0.0) {
        if (lb * n4.w < 1.0) {
            let lin = vec3<f32>(dot(u.pnear[6].xyz, db), dot(u.pnear[7].xyz, db), dot(u.pnear[8].xyz, db));
            let quad = vec3<f32>(planet_quad(u.pnear[9], u.pnear[10], db), planet_quad(u.pnear[11], u.pnear[12], db), planet_quad(u.pnear[13], u.pnear[14], db));
            dp += lin + 0.5 * quad;
        } else {
            let s = planet_salt(a2);
            let hd = db * 0.5;
            let w = vec3<f32>(planet_noise_near(u.pcell[0], u.pnear[15].xyz, hd, s + 5).x, planet_noise_near(u.pcell[1], u.pnear[16].xyz, hd, s + 6).x, planet_noise_near(u.pcell[2], u.pnear[17].xyz, hd, s + 7).x);
            dp += w * (warp * 0.5) - u.pnear[5].xyz;
        }
    }
    // Octaves from the expansion: those whose zone holds the point.
    let kcap = min(12, i32(floor(detail)));
    var kt = kcap;
    let x = lb * n4.z;
    if (x >= 1.0) {
        kt = 0;
    } else if (x > 0.0) {
        kt = min(kcap, i32(ceil(-log2(x))));
    }
    let erosion = clamp(a.w, 0.0, 1.0) * 0.35;
    let ridges = clamp(a2.x, 0.0, 1.0);
    let salt = planet_salt(a2);
    let gain = clamp(a4.z, 0.35, 0.65);
    var amp = 1.0;
    // The expanded octaves (planet::NearTaylor): each term's change from the camera's, exact
    // in its parts (the ridges' crease, the erosion).
    var base = u.pnear[205].w;
    var g = vec3<f32>(0.0);
    var fine = 0.0;
    let du = db / n4.x;
    let uc = c / rc;
    for (var k = 0; k < kt; k++) {
        let t = 42 + 13 * k;
        let t0 = u.pnear[t];
        let dn = dot(t0.xyz, db) + 0.5 * planet_quad(u.pnear[t + 1], u.pnear[t + 2], db);
        let n = t0.w + dn;
        let gc = u.pnear[t + 3].xyz;
        let dg = vec3<f32>(dot(u.pnear[t + 4].xyz, db), dot(u.pnear[t + 5].xyz, db), dot(u.pnear[t + 6].xyz, db)) + 0.5 * vec3<f32>(planet_quad(u.pnear[t + 7], u.pnear[t + 8], db), planet_quad(u.pnear[t + 9], u.pnear[t + 10], db), planet_quad(u.pnear[t + 11], u.pnear[t + 12], db));
        g = gc + dg;
        let gtc = gc - uc * dot(gc, uc);
        let dgt = dg - (du * dot(g, up) + uc * (dot(dg, up) + dot(gc, du)));
        let gt = gtc + dgt;
        let e = 1.0 / (1.0 + erosion * dot(gt, gt));
        let ec = 1.0 / (1.0 + erosion * dot(gtc, gtc));
        let de = -erosion * dot(dgt, gt + gtc) * e * ec;
        let s = abs(n) + abs(t0.w);
        let dabs = select(0.0, dn * (n + t0.w) / s, s > 0.0);
        let vc = t0.w + ridges * (1.0 - 2.0 * abs(t0.w) - t0.w);
        let dv = dn + ridges * (-2.0 * dabs - dn);
        fine += amp * (dv * e + vc * de);
        base = u.pnear[t + 2].z;
        amp *= gain;
    }
    // The other octaves from the noise (mirrors planet_relief from octave kt on).
    var o = dp;
    var b0 = vec3<f32>(1.0, 0.0, 0.0);
    var b1 = vec3<f32>(0.0, 1.0, 0.0);
    var b2 = vec3<f32>(0.0, 0.0, 1.0);
    for (var k = 0; k < 24; k++) {
        let w = clamp(detail - f32(k), 0.0, 1.0);
        if (w <= 0.0) {
            break;
        }
        if (k >= kt) {
            let nd = planet_noise_near(u.pcell[3 + k], u.pnear[18 + k].xyz, o, salt);
            let v = nd.x + ridges * (1.0 - 2.0 * abs(nd.x) - nd.x);
            g += b0 * nd.y + b1 * nd.z + b2 * nd.w;
            let gt = g - up * dot(g, up);
            fine += w * amp * v / (1.0 + erosion * dot(gt, gt));
            amp *= gain;
        }
        o = planet_turn(o) * 2.0;
        let n0 = 0.8 * b1 + 0.6 * b2;
        let n1 = -0.8 * b0 + 0.36 * b1 - 0.48 * b2;
        let n2 = -0.6 * b0 - 0.48 * b1 + 0.64 * b2;
        b0 = n0;
        b1 = n1;
        b2 = n2;
    }
    var lift = 0.0;
    if (u.pnear[205].x > 0.0) {
        lift = u.pnear[205].x * relief_field(c, d, true);
    }
    return base + dalt - abs(a.x) * 0.5 * fine - lift;
}

// Mirrors planet::polar_line.
fn planet_line(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, uz: f32, n: f32) -> f32 {
    let caps = clamp(a4.y, 0.0, 1.0);
    if (caps <= 0.0) {
        return a3.y;
    }
    let edge = cos(radians(caps * 60.0));
    var t = clamp((abs(uz) - edge) / 0.08 + (n - 0.5) * 1.6, 0.0, 1.0);
    t = t * t * (3.0 - 2.0 * t);
    return a3.y + (a2.w - abs(a.x) - a3.y) * t;
}

// Mirrors planet::planet_zone: x the zone, y the color value, z the large-scale slope.
fn planet_zone(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, h0: f32, size: f32, detail: f32) -> vec3<f32> {
    let rg = max(abs(a4.x), 1.0e-6);
    let r = max(length(q), rg * 1.0e-6);
    let uu = q / r;
    let e = max(abs(a.y), 1.0e-6) * 0.01;
    var axis = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(uu.z) < 0.9) {
        axis = vec3<f32>(0.0, 0.0, 1.0);
    }
    let t1 = normalize(cross(uu, axis));
    let t2 = cross(uu, t1);
    let hx = planet_height(a, a2, a4, normalize(uu + t1 * (e / rg)), detail) - h0;
    let hy = planet_height(a, a2, a4, normalize(uu + t2 * (e / rg)), detail) - h0;
    let slope = length(vec2<f32>(hx, hy)) / e;
    let ps = max(abs(size), 1.0e-6);
    let n1 = 0.5 + 0.5 * planet_noise(q / ps, 77).x;
    let n2 = 0.5 + 0.5 * planet_noise(q * (4.0 / ps) + vec3<f32>(11.0, 0.0, 0.0), 78).x;
    let line = planet_line(a, a2, a3, a4, uu.z, n1);
    let z = land_rules(a, a2, a3, h0, line, slope, n1, n2);
    return vec3<f32>(z.x, z.y, slope);
}

// Mirrors planet::city_light: city lights on a planet (window light settings in u.night[14..18]).
fn planet_city_light(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, fp: f32, sun_up: f32) -> vec3<f32> {
    var on = 1.0;
    if (u.night[18].z > 0.5) {
        on = smoothstep(0.07, -0.14, sun_up);
    }
    if (on <= 0.0) {
        return vec3<f32>(0.0);
    }
    let rg = max(abs(a4.x), 1.0e-6);
    let uu = normalize(q);
    let h0 = planet_height(a, a2, a4, uu, planet_detail(a, fp));
    let sea = a2.w;
    let span = max(planet_line(a, a2, a3, a4, uu.z, 0.5) - sea, 1.0e-6);
    let low = smoothstep(sea, sea + 0.05 * span, h0) * smoothstep(sea + 0.6 * span, sea + 0.25 * span, h0);
    if (low <= 0.0) {
        return vec3<f32>(0.0);
    }
    let fr = fp / rg;
    let seed = i32(u.night[18].x);
    let salt = 601 + seed * 7;
    let fq = vec3<f32>(40.0, 200.0, 1000.0);
    let amp = vec3<f32>(0.5, 0.3, 0.2);
    var c = 0.0;
    var spread = 0.0;
    for (var k = 0; k < 3; k++) {
        let vis = 1.0 - smoothstep(0.25 / fq[k], 0.5 / fq[k], fr);
        if (vis > 0.0) {
            c += amp[k] * vis * planet_noise(uu * fq[k], salt + k).x;
        }
        spread += amp[k] * (1.0 - vis) * 0.6;
    }
    let coast = exp(-(h0 - sea) / (0.15 * span));
    let mask = smoothstep(0.2 - spread, 0.55 + spread, c) * low * (0.35 + 0.65 * coast);
    if (mask <= 0.0) {
        return vec3<f32>(0.0);
    }
    let share = u.night[14].w * mask;
    let warm = u.night[15].w;
    let mean_col = warm * u.night[15].xyz + (1.0 - warm) * u.night[16].xyz;
    let b0 = u.night[16].w * 8.0;
    let mean = share * b0 * SKY_PI * 0.18 * 0.18 / 6.0;
    let cell = rg * 2.0e-5;
    let fw = fp / cell;
    let far = smoothstep(0.15, 0.5, fw);
    var near = vec3<f32>(0.0);
    if (far < 1.0) {
        let p = q / cell;
        let ix = i32(floor(p.x));
        let iy = i32(floor(p.y)) + seed * 31;
        let iz = i32(floor(p.z));
        if (hash3(ix, iy, iz) < share) {
            let cc = vec3<f32>(f32(ix), f32(iy - seed * 31), f32(iz)) + vec3<f32>(0.2) + 0.6 * vec3<f32>(hash3(ix + 7919, iy, iz), hash3(ix + 2 * 7919, iy, iz), hash3(ix + 3 * 7919, iy, iz));
            let e = p - cc;
            let dist = length(e - uu * dot(e, uu));
            let r = max(0.18, fw);
            if (dist < r) {
                let k = (1.0 - dist / r) * (0.18 / r);
                let b = b0 * k * k * (1.0 - u.night[17].x * hash3(ix + 4 * 7919, iy, iz));
                var col = u.night[16].xyz;
                if (hash3(ix + 5 * 7919, iy, iz) < warm) {
                    col = u.night[15].xyz;
                }
                near = col * b;
            }
        }
    }
    return (near * (1.0 - far) + mean_col * mean * far) * on;
}

// Mirrors planet::planet_color.
fn planet_color(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, size: f32, detail: f32) -> f32 {
    return planet_zone(a, a2, a3, a4, q, planet_height(a, a2, a4, normalize(q), detail), size, detail).y;
}

// Mirrors PlanetFrame::density: gas and haze density at p (relative to the center).
fn planet_density(p: vec3<f32>) -> vec2<f32> {
    let hh = max(length(p) - u.planet[0].w, 0.0);
    return exp(-hh / max(u.planet[2].yz, vec2<f32>(1.0e-20)));
}

// Mirrors PlanetFrame::sun_depth: x gas, y haze along the way to the top, z 0 where the
// planet is in the way.
fn planet_sun_depth(p: vec3<f32>) -> vec3<f32> {
    let s = u.planet[4].xyz;
    let b = dot(p, s);
    let len = length(p);
    let cg = (len - u.planet[0].w) * (len + u.planet[0].w);
    if (b < 0.0 && b * b > cg) {
        return vec3<f32>(0.0);
    }
    let ct = (len - u.planet[2].x) * (len + u.planet[2].x);
    let exit = max(-b + sqrt(max(b * b - ct, 0.0)), 0.0);
    var gh = vec2<f32>(0.0);
    for (var k = 0; k < 6; k++) {
        let x0 = f32(k) / 6.0;
        let x1 = f32(k + 1) / 6.0;
        let x = 0.5 * (x0 + x1);
        gh += planet_density(p + s * (exit * x * x)) * (exit * (x1 * x1 - x0 * x0));
    }
    return vec3<f32>(gh, 1.0);
}

// Mirrors PlanetFrame::extinction.
fn planet_extinction(gh: vec2<f32>) -> vec3<f32> {
    return exp(-(u.planet[3].xyz * gh.x + u.planet[3].w * 1.1 * gh.y));
}

// Mirrors PlanetFrame::sun_transmittance at the world point p.
fn planet_sun_transmittance(p: vec3<f32>) -> vec3<f32> {
    let q = p - u.planet[0].xyz;
    if (u.planet[2].x <= u.planet[0].w || length(q) >= u.planet[2].x) {
        return vec3<f32>(1.0);
    }
    let sd = planet_sun_depth(q);
    if (sd.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    return planet_extinction(sd.xy);
}

// Mirrors PlanetFrame::daylight.
fn planet_daylight(p: vec3<f32>) -> f32 {
    let q = p - u.planet[0].xyz;
    if (u.planet[2].x <= u.planet[0].w || u.planet[4].w < 0.0 || length(q) >= u.planet[2].x) {
        return 1.0;
    }
    let up = dot(normalize(q), u.planet[4].xyz);
    let t = clamp((up + 0.15) / 0.35, 0.0, 1.0);
    return u.planet[5].w + (1.0 - u.planet[5].w) * t * t * (3.0 - 2.0 * t);
}

// Mirrors planet::air_jitter.
fn planet_jitter(d: vec3<f32>) -> f32 {
    let k = vec3<i32>(floor(d * 20000.0));
    return hash3(k.x, k.y, k.z ^ 0x5bd1);
}

struct PlanetAir {
    add: vec3<f32>,
    keep: vec3<f32>,
}

// Mirrors PlanetFrame::air: the light the air scatters toward o along d up to `end`, and the
// share of the light behind that passes.
fn planet_air(o: vec3<f32>, d: vec3<f32>, end: f32, jitter: f32) -> PlanetAir {
    var r = PlanetAir(vec3<f32>(0.0), vec3<f32>(1.0));
    let top = u.planet[2].x;
    if (top <= u.planet[0].w) {
        return r;
    }
    let oc = o - u.planet[0].xyz;
    let b = dot(oc, d);
    let len = length(oc);
    let c = (len - top) * (len + top);
    let disc = b * b - c;
    if (disc <= 0.0) {
        return r;
    }
    let sq = sqrt(disc);
    let t0 = max(-b - sq, 0.0);
    let t1 = min(-b + sq, end);
    if (t1 <= t0) {
        return r;
    }
    let n = clamp(u32(u.planet[2].w + 0.5), 1u, 64u);
    let dt = (t1 - t0) / f32(n);
    let mu = dot(d, u.planet[4].xyz);
    let gas_phase = 3.0 / (16.0 * 3.141592653589793) * (1.0 + mu * mu);
    let haze_phase = hg_phase(0.76, mu) / (4.0 * 3.141592653589793);
    var gh = vec2<f32>(0.0);
    var light = vec3<f32>(0.0);
    for (var i = 0u; i < n; i++) {
        let p = oc + d * (t0 + (f32(i) + jitter) * dt);
        let dens = planet_density(p);
        let v = gh + 0.5 * dens * dt;
        gh += dens * dt;
        let sd = planet_sun_depth(p);
        if (sd.z > 0.0) {
            let t = planet_extinction(v + sd.xy);
            light += t * (u.planet[3].xyz * dens.x * gas_phase + u.planet[3].w * dens.y * haze_phase) * dt;
        }
    }
    r.add = light * u.planet[5].xyz;
    r.keep = planet_extinction(gh);
    return r;
}

// Mirrors compose::ROCK_CELL and the other seabed part constants.
const ROCK_CELL: f32 = 3.0;
const PEBBLE_SIZE: f32 = 0.12;
const PEBBLE_CELL: f32 = 4.0;
const WEED_CELL: f32 = 0.45;
const WEED_WIDTH: f32 = 0.035;
const WEED_THICK: f32 = 0.004;
const ROCK_LUMPS: f32 = 0.1;

// Mirrors compose::seabed_stones: x distance bound, y the stone's hash.
// Mirrors plants::CELL_ORDER: the 5 x 5 cells around a point, nearest first.
const CELL_ORDER = array<vec2<i32>, 25>(
    vec2<i32>(0, 0), vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1),
    vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(-1, 1), vec2<i32>(1, 1),
    vec2<i32>(-2, 0), vec2<i32>(2, 0), vec2<i32>(0, -2), vec2<i32>(0, 2),
    vec2<i32>(-2, -1), vec2<i32>(2, -1), vec2<i32>(-2, 1), vec2<i32>(2, 1),
    vec2<i32>(-1, -2), vec2<i32>(1, -2), vec2<i32>(-1, 2), vec2<i32>(1, 2),
    vec2<i32>(-2, -2), vec2<i32>(2, -2), vec2<i32>(-2, 2), vec2<i32>(2, 2),
);

// Lower bound of the distance from (x, y) to anything rooted in the middle of cell (i, j)
// (`margin` cells inside its edges) reaching `reach` sideways.
fn cell_gap(x: f32, y: f32, i: i32, j: i32, c: f32, margin: f32, reach: f32) -> f32 {
    let gx = max(abs(x - (f32(i) + 0.5) * c) - (0.5 - margin) * c, 0.0);
    let gy = max(abs(y - (f32(j) + 0.5) * c) - (0.5 - margin) * c, 0.0);
    return sqrt(gx * gx + gy * gy) - reach;
}

fn seabed_stones(x: f32, y: f32, z: f32, size: f32, share: f32, cell: f32, flat: f32, lumps: f32, salt: i32, limit: f32) -> vec2<f32> {
    if (share <= 0.0 || size <= 0.0) {
        return vec2<f32>(1.0e30, 0.0);
    }
    let c = size * cell;
    let rmax = size * 1.2 * (1.0 + lumps);
    let above = z - size * (0.7 + lumps);
    var best = vec2<f32>(min(max(max(1.25 * c - rmax, c * 0.05), above), limit), 0.0);
    let ci = i32(floor(x / c));
    let cj = i32(floor(y / c));
    for (var k = 0; k < 9; k++) {
        let i = ci + CELL_ORDER[k].x;
        let j = cj + CELL_ORDER[k].y;
        if (max(cell_gap(x, y, i, j, c, 0.25, rmax), above) >= best.x) {
            continue;
        }
        if (hash3(i, j, salt) >= share) {
            continue;
        }
        let r = size * (0.5 + 0.5 * hash3(i + 613, j, salt));
        let cx = (f32(i) + 0.25 + 0.5 * hash3(i + 613 * 2, j, salt)) * c;
        let cy = (f32(j) + 0.25 + 0.5 * hash3(i + 613 * 3, j, salt)) * c;
        let ang = hash3(i + 613 * 4, j, salt) * 6.283185307179586;
        let sn = sin(ang);
        let cs = cos(ang);
        let dx = x - cx;
        let dy = y - cy;
        let uu = dx * cs + dy * sn;
        let vv = dy * cs - dx * sn;
        let rr = vec3<f32>(r * (0.8 + 0.4 * hash3(i + 613 * 5, j, salt)), r * (0.7 + 0.3 * hash3(i + 613 * 6, j, salt)), r * flat * (0.7 + 0.3 * hash3(i + 613 * 7, j, salt)));
        let w = z + rr.z * 0.3;
        let e = length(vec3<f32>(uu, vv, w) / rr);
        var d = (e - 1.0) * min(rr.x, min(rr.y, rr.z));
        if (lumps > 0.0) {
            let f = 3.0 / r;
            let bump = sin(uu * f + hash3(i + 613 * 8, j, salt) * 6.0) * sin(vv * f + hash3(i + 613 * 9, j, salt) * 6.0) * sin(w * f + hash3(i + 613 * 10, j, salt) * 6.0);
            d = (d + lumps * r * bump) / (1.0 + lumps * 3.0 * 1.7320508075688772);
        }
        if (d < best.x) {
            best = vec2<f32>(max(d, above), hash3(i + 613 * 11, j, salt));
        }
    }
    return best;
}

// Mirrors compose::seabed_weed: x distance bound, y how far up the blade (0..1).
fn seabed_weed(x: f32, y: f32, z: f32, height: f32, share: f32, sway_in: f32, phase: f32, limit: f32) -> vec2<f32> {
    if (share <= 0.0 || height <= 0.0) {
        return vec2<f32>(1.0e30, 0.0);
    }
    let c = height * WEED_CELL;
    let w0 = height * WEED_WIDTH;
    let th = height * WEED_THICK;
    let sway = clamp(sway_in, 0.0, 1.0);
    let reach = height * (0.25 + 0.2 * sway) + w0 + th;
    let kk = 0.5 + 0.9 * sway + 2.0 * (0.8 + 1.5) * WEED_WIDTH;
    let norm = sqrt(1.0 + kk * kk);
    let ci = i32(floor(x / c));
    let cj = i32(floor(y / c));
    let edge = min(min(x - f32(ci - 2) * c, f32(ci + 3) * c - x), min(y - f32(cj - 2) * c, f32(cj + 3) * c - y));
    let above = z - height - th;
    var best = vec2<f32>(min(max((edge - (reach - 0.2 * c)) / norm, above), limit), 0.0);
    for (var n = 0; n < 25; n++) {
        let i = ci + CELL_ORDER[n].x;
        let j = cj + CELL_ORDER[n].y;
        if (max(cell_gap(x, y, i, j, c, 0.2, reach), above) >= best.x) {
            continue;
        }
        let meadow = clamp(2.5 * water_noise(f32(i) * WEED_CELL / 5.0 + 5.3, f32(j) * WEED_CELL / 5.0 + 1.7) - 1.0, 0.0, 1.0);
        if (meadow <= 0.0) {
            continue;
        }
        for (var bl = 0; bl < 2; bl++) {
            let salt = 120 + bl;
            if (hash3(i, j, salt) >= share * meadow) {
                continue;
            }
            let hh = height * (0.5 + 0.5 * hash3(i + 613, j, salt));
            let rx = (f32(i) + 0.2 + 0.6 * hash3(i + 613 * 2, j, salt)) * c;
            let ry = (f32(j) + 0.2 + 0.6 * hash3(i + 613 * 3, j, salt)) * c;
            let h5 = hash3(i + 613 * 5, j, salt);
            if ((length(vec2<f32>(x - rx, y - ry)) - hh * (0.25 * h5 + 0.2 * sway) - w0 - th) / norm >= best.x) {
                continue;
            }
            let ang = hash3(i + 613 * 4, j, salt) * 6.283185307179586;
            let t = clamp(z / hh, 0.0, 1.0);
            let off = hh * t * t * (0.25 * h5 + 0.2 * sway * sin(phase + hash3(i + 613 * 6, j, salt) * 6.283185307179586 - 2.5 * t));
            let dx = x - rx - cos(ang) * off;
            let dy = y - ry - sin(ang) * off;
            let tw = ang + 1.5 * t * (hash3(i + 613 * 7, j, salt) - 0.5) * 2.0;
            let ts = sin(tw);
            let tc = cos(tw);
            let along = dx * tc + dy * ts;
            let across = dy * tc - dx * ts;
            let half = w0 * (1.0 - 0.8 * t);
            let wide = max(abs(across) - half, 0.0);
            var d = length(vec2<f32>(along, wide)) - th;
            if (z > hh) {
                d = length(vec3<f32>(along, wide, z - hh)) - th;
            }
            d /= norm;
            if (d < best.x) {
                best = vec2<f32>(d, t);
            }
        }
    }
    return best;
}

// Mirrors compose::seabed_feature_top.
fn seabed_feature_top(a2: vec4<f32>, a3: vec4<f32>) -> f32 {
    var top = 0.0;
    if (a2.y > 0.0) {
        top = max(top, abs(a2.z) * (0.7 + ROCK_LUMPS));
    }
    if (a2.w > 0.0) {
        top = max(top, abs(a2.z) * PEBBLE_SIZE * 0.42);
    }
    if (a3.x > 0.0) {
        top = max(top, abs(a3.y) * (1.0 + WEED_THICK));
    }
    return top;
}

// Mirrors compose::seabed_parts: per part (rocks, pebbles, seaweed) x distance bound, y color
// value.
fn seabed_parts(a2: vec4<f32>, a3: vec4<f32>, x: f32, y: f32, z: f32, limit: f32) -> array<vec2<f32>, 3> {
    let size = abs(a2.z);
    let r = seabed_stones(x, y, z, size, clamp(a2.y, 0.0, 1.0), ROCK_CELL, 1.0, ROCK_LUMPS, 101, limit);
    let p = seabed_stones(x, y, z, size * PEBBLE_SIZE, clamp(a2.w, 0.0, 1.0), PEBBLE_CELL, 0.6, 0.0, 102, min(limit, r.x));
    let w = seabed_weed(x, y, z, abs(a3.y), clamp(a3.x, 0.0, 1.0), a3.z, a3.w, min(limit, min(r.x, p.x)));
    return array<vec2<f32>, 3>(vec2<f32>(r.x, 0.5 + 0.25 * r.y), vec2<f32>(p.x, 0.58 + 0.12 * p.y), vec2<f32>(w.x, 0.8 + 0.2 * w.y));
}

// Mirrors compose::seabed_color.
fn seabed_color(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, q: vec3<f32>, size: f32) -> f32 {
    let sand = 0.45 * clamp(0.5 + q.z / max(abs(size), 1.0e-9), 0.0, 1.0);
    let top = seabed_feature_top(a2, a3);
    if (top <= 0.0) {
        return sand;
    }
    let z = q.z - seabed_height(a, a2, q.x, q.y);
    if (z > top * 1.5) {
        return sand;
    }
    var best = vec2<f32>(max(z, 0.0), sand);
    let parts = seabed_parts(a2, a3, q.x, q.y, z, max(z, 0.0));
    for (var k = 0; k < 3; k++) {
        if (parts[k].x < best.x) {
            best = parts[k];
        }
    }
    return best.y;
}

// Plants (plants.rs): a seabed object j with plants has its number of species at
// vols[j * MODEL_HEADER] and the offset of their blocks at + 1. A block (PLANT_BLOCK words):
// cell, share, clumping, height, variation, sway, salt (i32), radius, top, nodes, node count,
// segments, branch colors (root, top), leaf colors (root, top), the largest divisor of the
// segments' bounds (PlantTemplate::norm), reach (plant cover), and for landscapes zone bits
// (u32), lowest and highest height above the sea, steepest slope (26..29). A segment: a, leaf (1),
// b, ra, side, rb (12 words); nodes as the models' (8 words).
const PLANT_COLOR: f32 = 100000.0;
// Mirrors plants::MESH_COLOR: model plants' colors (code: 7 bits sRGB per channel).
const MESH_COLOR: f32 = 4000000.0;
const MESH_SHINE: f32 = 0.2;
// Mirrors plants::PLANT_HEIGHT_MAX (f32 steps are 1/128 near PLANT_COLOR).
const PLANT_HEIGHT_MAX: f32 = 0.98;
const PLANT_SPECIES: u32 = 4u;
const PLANT_BLOCK: u32 = 32u;
const PLANT_SWAY: f32 = 0.15;
const PLANT_STACK: u32 = 16u;

// Mirrors plants::tri_closest: barycentric weights of the closest point of triangle a b c to p.
fn plant_tri_closest(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if (d1 <= 0.0 && d2 <= 0.0) {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    let bp = p - b;
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if (d3 >= 0.0 && d4 <= d3) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if (vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0) {
        let v = d1 / (d1 - d3);
        return vec3<f32>(1.0 - v, v, 0.0);
    }
    let cp = p - c;
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if (d6 >= 0.0 && d5 <= d6) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if (vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0) {
        let w = d2 / (d2 - d6);
        return vec3<f32>(1.0 - w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if (va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0) {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return vec3<f32>(0.0, 1.0 - w, w);
    }
    let denom = 1.0 / max(va + vb + vc, 1.0e-30);
    let v = vb * denom;
    let w = vc * denom;
    return vec3<f32>(1.0 - v - w, v, w);
}

// Texture coordinates of a model triangle's extras e at barycentric weights w.
fn tri_uv(e: u32, w: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(vol_f(e), vol_f(e + 1u)) * w.x + vec2<f32>(vol_f(e + 2u), vol_f(e + 3u)) * w.y + vec2<f32>(vol_f(e + 4u), vol_f(e + 5u)) * w.z;
}

// Texel (i, j) of a w × h map at base, repeating.
fn tex_index(base: u32, w: u32, h: u32, i: f32, j: f32) -> u32 {
    let x = u32(((i32(i) % i32(w)) + i32(w)) % i32(w));
    let y = u32(((i32(j) % i32(h)) + i32(h)) % i32(h));
    return base + y * w + x;
}

// Mirrors assets::AlphaMap::distance for texture header t.
fn plant_alpha(t: u32, uv: vec2<f32>) -> f32 {
    let w = vols[t + 2u];
    let h = vols[t + 3u];
    let base = vols[t + 4u];
    let x = (uv.x - floor(uv.x)) * f32(w) - 0.5;
    let y = (1.0 - (uv.y - floor(uv.y))) * f32(h) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let a = f32(vols[tex_index(base, w, h, x0, y0)]);
    let b = f32(vols[tex_index(base, w, h, x0 + 1.0, y0)]);
    let c = f32(vols[tex_index(base, w, h, x0, y0 + 1.0)]);
    let d = f32(vols[tex_index(base, w, h, x0 + 1.0, y0 + 1.0)]);
    let top = mix(a, b, x - x0);
    let bottom = mix(c, d, x - x0);
    return mix(top, bottom, y - y0) / 255.0 * 0.25 - 0.5 * sqrt(1.0 / f32(w * w) + 1.0 / f32(h * h));
}

// Mirrors plants::texture_srgb for texture header t.
fn plant_texture(t: u32, uv: vec2<f32>) -> vec3<f32> {
    let w = vols[t];
    let h = vols[t + 1u];
    let base = t + 5u;
    let x = (uv.x - floor(uv.x)) * f32(w) - 0.5;
    let y = (1.0 - (uv.y - floor(uv.y))) * f32(h) - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let a = unpack4x8unorm(vols[tex_index(base, w, h, x0, y0)]).xyz;
    let b = unpack4x8unorm(vols[tex_index(base, w, h, x0 + 1.0, y0)]).xyz;
    let c = unpack4x8unorm(vols[tex_index(base, w, h, x0, y0 + 1.0)]).xyz;
    let d = unpack4x8unorm(vols[tex_index(base, w, h, x0 + 1.0, y0 + 1.0)]).xyz;
    return mix(mix(a, b, x - x0), mix(c, d, x - x0), y - y0);
}

// Mirrors PlantTemplate::seg_distance for a model's triangle (segment record o).
fn plant_tri(o: u32, p: vec3<f32>) -> f32 {
    let a = vol_v3(o);
    let b = vol_v3(o + 4u);
    let c = vol_v3(o + 8u);
    let w = plant_tri_closest(a, b, c, p);
    let x = a * w.x + b * w.y + c * w.z;
    var d2 = dot(p - x, p - x);
    let e = vols[o + 11u];
    let asc = vol_f(e + 6u);
    if (asc > 0.0) {
        let ad = max(plant_alpha(vols[e + 7u], tri_uv(e, w)), 0.0) * asc;
        d2 += ad * ad;
    }
    return sqrt(d2);
}

// Mirrors PlantTemplate::seg_look for a model's triangle: 2 + the color code at p.
fn plant_tri_look(o: u32, p: vec3<f32>) -> f32 {
    let e = vols[o + 11u];
    let t = vols[e + 7u];
    if (t >= 0x80000000u) {
        return 2.0 + f32(t & 0x7fffffffu);
    }
    let w = plant_tri_closest(vol_v3(o), vol_v3(o + 4u), vol_v3(o + 8u), p);
    let q = vec3<u32>(round(clamp(plant_texture(t, tri_uv(e, w)), vec3<f32>(0.0), vec3<f32>(1.0)) * 127.0));
    return 2.0 + f32((q.x << 14u) | (q.y << 7u) | q.z);
}

// Leaf (1), branch (0) or a model's color (2 + code) of segment record o at p.
fn plant_look(o: u32, p: vec3<f32>) -> f32 {
    let k = vol_f(o + 3u);
    if (MESH_PLANTS && k > 1.5) {
        return plant_tri_look(o, p);
    }
    return k;
}

// Mirrors plants::seg_distance (and PlantTemplate::seg_distance for triangles).
fn plant_seg(o: u32, p: vec3<f32>) -> f32 {
    if (MESH_PLANTS && vol_f(o + 3u) > 1.5) {
        return plant_tri(o, p);
    }
    let a = vol_v3(o);
    let b = vol_v3(o + 4u);
    let ra = vol_f(o + 7u);
    let rb = vol_f(o + 11u);
    let ba = b - a;
    let pa = p - a;
    let len2 = max(dot(ba, ba), 1.0e-20);
    let len = sqrt(len2);
    if (vol_f(o + 3u) < 0.5) {
        let h = clamp(dot(pa, ba) / len2, 0.0, 1.0);
        let r = ra + (rb - ra) * h;
        let k = (ra - rb) / len;
        return (length(pa - ba * h) - r) / sqrt(1.0 + k * k);
    }
    let u = ba / len;
    let side = vol_v3(o + 8u);
    let n = cross(u, side);
    let along = dot(pa, u);
    let t = clamp(along / len, 0.0, 1.0);
    let w = ra * 4.0 * t * (1.0 - t);
    let outside = along - clamp(along, 0.0, len);
    let wide = max(abs(dot(pa, side)) - w, 0.0);
    let k = 4.0 * ra / len;
    return (length(vec3<f32>(outside, wide, dot(pa, n))) - rb) / sqrt(1.0 + k * k);
}

// Mirrors PlantTemplate::distance: x the distance (limit when nothing is nearer), y the
// segment (-1: none).
// Plant BVH nodes (renderer.rs species_block): lo, hi, start, count, thickest segment.
const PLANT_NODE: u32 = 9u;

// Squared distance to plant node i's box, or a huge value when the node is thinner than the
// level of detail (mirrors PlantTemplate::distance).
fn pnode_d2(nodes: u32, i: u32, q: vec3<f32>, min_size: f32) -> f32 {
    let b = nodes + i * PLANT_NODE;
    if (vol_f(b + 8u) < min_size) {
        return 3.0e38;
    }
    return box_d2(q, vol_v3(b), vol_v3(b + 3u));
}

// Mirrors PlantTemplate::distance: x the distance, y the segment (-1: none below limit).
fn plant_tpl(nodes: u32, count: u32, segs: u32, norm: f32, p: vec3<f32>, limit: f32, min_size: f32) -> vec2<f32> {
    var best = vec2<f32>(limit, -1.0);
    if (count == 0u || vol_f(nodes + 8u) < min_size) {
        return best;
    }
    var st_n: array<u32, PLANT_STACK>;
    var st_d: array<f32, PLANT_STACK>;
    st_n[0] = 0u;
    st_d[0] = sqrt(pnode_d2(nodes, 0u, p, min_size)) / norm;
    var sp = 1u;
    loop {
        if (sp == 0u) {
            break;
        }
        sp -= 1u;
        let ni = st_n[sp];
        if (st_d[sp] >= best.x) {
            continue;
        }
        let b = nodes + ni * PLANT_NODE;
        let start = vols[b + 6u];
        let cnt = vols[b + 7u];
        if (cnt > 0u) {
            for (var i = start; i < start + cnt; i++) {
                let g = segs + i * 12u;
                // Mirrors plants::seg_size.
                var size = vol_f(g + 7u);
                if (vol_f(g + 3u) < 0.5) {
                    size = max(size, vol_f(g + 11u));
                }
                if (size < min_size) {
                    continue;
                }
                let d = plant_seg(g, p);
                if (d < best.x) {
                    best = vec2<f32>(d, f32(i));
                }
            }
            continue;
        }
        let dl = sqrt(pnode_d2(nodes, start, p, min_size)) / norm;
        let dr = sqrt(pnode_d2(nodes, start + 1u, p, min_size)) / norm;
        var near = start;
        var far = start + 1u;
        var dn = dl;
        var df = dr;
        if (dl > dr) {
            near = start + 1u;
            far = start;
            dn = dr;
            df = dl;
        }
        if (df < best.x && sp < PLANT_STACK) {
            st_n[sp] = far;
            st_d[sp] = df;
            sp += 1u;
        }
        if (dn < best.x && sp < PLANT_STACK) {
            st_n[sp] = near;
            st_d[sp] = dn;
            sp += 1u;
        }
    }
    return best;
}

// Level of detail of plants (mirrors Program::plant_min_size): the thinnest branch drawn at
// world point p in units of a host with scale sc (u.cover[2].w: detail × pixel angle).
fn plant_lod(p: vec3<f32>, sc: f32) -> f32 {
    return u.cover[2].w * length(p - u.cam_pos.xyz) / sc;
}

// Mirrors Program::plant_far_size: plants shorter than this take their far volume.
// Mirrors Evaluator::simple_plants: set by soft_shadow and ambient_occlusion.
var<private> simple_plants: bool = false;
fn plant_far(p: vec3<f32>, sc: f32) -> f32 {
    if (simple_plants) {
        return 3.0e38;
    }
    return u.cover[2].z * length(p - u.cam_pos.xyz) / sc;
}

// The random number of the sample for the far plants' see-through (plants::set_sample_u).
var<private> plant_u: f32 = 0.5;
// Mirrors plants::FAR_N, FAR_LEVELS (count), FAR_BLEND.
const FAR_N: u32 = 32u;
const FAR_LEVELS: u32 = 4u;
const FAR_BLEND: f32 = 1.5;

// Mirrors FarVolume::distance; v the volume's words (lo 3, cell 3, thickening per level 4,
// sampled distances N³, codes N³).
fn far_distance(v: u32, p: vec3<f32>, level: u32) -> f32 {
    let lo = vec3<f32>(vol_f(v), vol_f(v + 1u), vol_f(v + 2u));
    let cell = vec3<f32>(vol_f(v + 3u), vol_f(v + 4u), vol_f(v + 5u));
    let hi = lo + f32(FAR_N - 1u) * cell;
    let c = clamp(p, lo, hi);
    let f = (c - lo) / cell;
    let i = min(vec3<u32>(max(floor(f), vec3<f32>(0.0))), vec3<u32>(FAR_N - 2u));
    let t = clamp(f - vec3<f32>(i), vec3<f32>(0.0), vec3<f32>(1.0));
    let b = v + 10u + (i.z * FAR_N + i.y) * FAR_N + i.x;
    let sy = FAR_N;
    let sz = FAR_N * FAR_N;
    let x00 = mix(vol_f(b), vol_f(b + 1u), t.x);
    let x10 = mix(vol_f(b + sy), vol_f(b + sy + 1u), t.x);
    let x01 = mix(vol_f(b + sz), vol_f(b + sz + 1u), t.x);
    let x11 = mix(vol_f(b + sz + sy), vol_f(b + sz + sy + 1u), t.x);
    let d = mix(mix(x00, x10, t.y), mix(x01, x11, t.y), t.z) - vol_f(v + 6u + level);
    let out = length(p - c);
    if (out > 0.0) {
        return sqrt(out * out + max(d, 0.0) * max(d, 0.0));
    }
    return d;
}

// Mirrors FarVolume::code: leaf (1) + height of the voxel nearest to p.
fn far_code(v: u32, p: vec3<f32>) -> f32 {
    let lo = vec3<f32>(vol_f(v), vol_f(v + 1u), vol_f(v + 2u));
    let cell = vec3<f32>(vol_f(v + 3u), vol_f(v + 4u), vol_f(v + 5u));
    let i = min(vec3<u32>(max(round((p - lo) / cell), vec3<f32>(0.0))), vec3<u32>(FAR_N - 1u));
    return vol_f(v + 10u + FAR_N * FAR_N * FAR_N + (i.z * FAR_N + i.y) * FAR_N + i.x);
}

// Mirrors PlantField::plant_hit: species block s's plant of height size seen from the offset o
// of the point from its root (x, y along the ground, z up), turned by the hash turn and
// swaying at phase with the hash sw: x its distance (3e38: none nearer than best), y 1 for a
// leaf (or the mesh color code + 2), z the height up the plant.
fn plant_one(s: u32, size: f32, o: vec3<f32>, turn: f32, sw: f32, phase: f32, best: f32, level: u32, min_size: f32, far_size: f32) -> vec3<f32> {
    let sway = vol_f(s + 5u);
    let top = vol_f(s + 8u);
    let ang = turn * 6.283185307179586;
    let sn = sin(ang);
    let cs = cos(ang);
    var p = vec3<f32>((o.x * cs + o.y * sn) / size, (o.y * cs - o.x * sn) / size, o.z / size);
    let z = clamp(p.z, 0.0, top);
    p.x -= PLANT_SWAY * sway * z * z * sin(phase + sw * 6.283185307179586 - 2.0 * z);
    // Mirrors PlantField::plant_hit: the sway's rate at the highest reachable point.
    let zt = clamp(p.z + best / size, 0.0, top);
    let warp = 1.0 + PLANT_SWAY * sway * (2.0 * zt + 2.0 * zt * zt);
    // Far away the coarse volume, blended with the full plant above the far size.
    var rr = FAR_BLEND;
    if (FAR_PLANTS && far_size > 0.0) {
        rr = size * top / far_size;
    }
    var has_full = false;
    var full_hit = false;
    var d = 3.0e38;
    var leaf = 0.0;
    var hgt = clamp(p.z / top, 0.0, 1.0);
    if (rr > 1.0) {
        has_full = true;
        let lim = best / size * warp;
        let segs = vols[s + 11u];
        let r = plant_tpl(vols[s + 9u], vols[s + 10u], segs, vol_f(s + 24u), p, lim, min_size / size);
        d = lim;
        if (r.y >= 0.0) {
            d = r.x;
            full_hit = true;
            leaf = plant_look(segs + u32(r.y) * 12u, p);
        }
    }
    if (FAR_PLANTS && rr < FAR_BLEND) {
        let fv = vols[s + 30u];
        let df = far_distance(fv, p, level);
        let w = clamp((rr - 1.0) / (FAR_BLEND - 1.0), 0.0, 1.0);
        var dm = df;
        if (has_full) {
            dm = df + (d - df) * w;
        }
        if (!has_full || df < d) {
            let code = far_code(fv, p);
            if (code >= 2.0) {
                leaf = code;
                hgt = 0.0;
            } else {
                leaf = select(0.0, 1.0, code >= 1.0);
                hgt = fract(code);
            }
        }
        d = dm;
    }
    if (has_full && !full_hit && rr >= FAR_BLEND) {
        return vec3<f32>(3.0e38, 0.0, 0.0);
    }
    d = d * size / warp;
    if (d >= best) {
        return vec3<f32>(3.0e38, 0.0, 0.0);
    }
    return vec3<f32>(d, leaf, hgt);
}

// Mirrors PlantField::nearest: x the distance bound (limit when nothing is nearer), y the
// species, z 1 for a leaf, w the height up the plant (0..1).
// Mirrors PlantField::nearest on a seabed (kind 10) or a landscape (kind 11; a3, a4 its
// further parameters, zsize the pattern size of its zones).
// Mirrors plants::local_gap: lower bound of the way to the plants outside the searched cells
// from the height over the tallest plant on the ground below the point.
fn local_gap(gap: f32, steep: f32, reach: f32) -> f32 {
    return (gap - steep * reach) / (1.0 + steep);
}

fn plant_de(j: u32, kind: u32, a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, zsize: f32, q: vec3<f32>, phase: f32, limit: f32, min_size: f32, far_size: f32) -> vec4<f32> {
    var best = vec4<f32>(limit, 0.0, 0.0, 0.0);
    let level = min(u32(plant_u * f32(FAR_LEVELS)), FAR_LEVELS - 1u);
    let n = vols[j * MODEL_HEADER];
    let blocks = vols[j * MODEL_HEADER + 1u];
    let land = kind == 11u;
    var ground_top = abs(a.x) + abs(a.z);
    // Mirrors PlantField::nearest's top_at: on land the highest ground within r sideways is
    // at most the height below the point plus the steepest slope times r.
    var steep = 1.0e30;
    var hq = 0.0;
    if (land) {
        let b = landscape_bounds(a, a2, a4);
        ground_top = b.y;
        steep = b.x;
        hq = landscape_height(a, a2, a4, q.x, q.y);
    } else {
        hq = ground_top;
        steep = 0.0;
    }
    for (var k = 0u; k < n; k++) {
        let s = blocks + k * PLANT_BLOCK;
        let c = vol_f(s);
        let share = vol_f(s + 1u);
        let clumping = vol_f(s + 2u);
        let height = vol_f(s + 3u);
        let variation = vol_f(s + 4u);
        let sway = vol_f(s + 5u);
        let salt = bitcast<i32>(vols[s + 6u]);
        let radius = vol_f(s + 7u);
        let top = vol_f(s + 8u);
        if (vols[s + 10u] == 0u) {
            continue;
        }
        let above = q.z - ground_top - height * top;
        if (above >= best.x) {
            continue;
        }
        let reach_max = height * (radius + PLANT_SWAY * sway * top * top);
        let ci = i32(floor(q.x / c));
        let cj = i32(floor(q.y / c));
        let edge = min(min(q.x - f32(ci - 2) * c, f32(ci + 3) * c - q.x), min(q.y - f32(cj - 2) * c, f32(cj + 3) * c - q.y));
        var far = max(edge - 0.2 * c, above);
        if (land) {
            far = max(far, local_gap(q.z - hq - height * top, steep, reach_max));
        }
        if (far < best.x) {
            best = vec4<f32>(far, f32(k), 0.0, 0.0);
        }
        if (q.z - min(ground_top, hq + steep * 3.6 * c) - height * top >= best.x) {
            continue;
        }
        for (var m = 0; m < 25; m++) {
            let i = ci + CELL_ORDER[m].x;
            let jj = cj + CELL_ORDER[m].y;
            // Mirrors PlantField::nearest: cells too far first, then the share, then the patches.
            let ox = abs(q.x - (f32(i) + 0.5) * c) + 0.25 * c;
            let oy = abs(q.y - (f32(jj) + 0.5) * c) + 0.25 * c;
            let up = q.z - min(ground_top, hq + steep * sqrt(ox * ox + oy * oy)) - height * top;
            if (max(cell_gap(q.x, q.y, i, jj, c, 0.25, reach_max), up) >= best.x) {
                continue;
            }
            let h0 = hash3(i, jj, salt);
            if (h0 >= share) {
                continue;
            }
            if (clumping > 0.0) {
                let clump = clamp(2.5 * water_noise(f32(i) * c / 1.5 + 3.7, f32(jj) * c / 1.5 + 9.1) - 1.0, 0.0, 1.0);
                if (h0 >= share * (1.0 + (clump - 1.0) * clumping)) {
                    continue;
                }
            }
            let size = height * (1.0 - variation * hash3(i + 613, jj, salt));
            let rx = (f32(i) + 0.25 + 0.5 * hash3(i + 613 * 2, jj, salt)) * c;
            let ry = (f32(jj) + 0.25 + 0.5 * hash3(i + 613 * 3, jj, salt)) * c;
            let dx = q.x - rx;
            let dy = q.y - ry;
            let reach = size * (radius + PLANT_SWAY * sway * top * top);
            let side = length(vec2<f32>(dx, dy));
            if (max(side - reach, q.z - min(ground_top, hq + steep * side) - size * top) >= best.x) {
                continue;
            }
            var gz = 0.0;
            // Mirrors PlantField::nearest: the root cache near the camera (NO_ROOT: no plant).
            var cached = false;
            let rc = vols[s + 31u];
            if (land && rc != 0u) {
                let ci0 = bitcast<i32>(vols[rc]);
                let cj0 = bitcast<i32>(vols[rc + 1u]);
                let cn = i32(vols[rc + 2u]);
                let x = i - ci0;
                let y = jj - cj0;
                if (x >= 0 && y >= 0 && x < cn && y < cn) {
                    gz = vol_f(rc + 4u + u32(y * cn + x));
                    if (gz < -1.0e38) {
                        continue;
                    }
                    cached = true;
                }
            }
            if (land && !cached) {
                // On land: within the height range, on its zones, not too steep.
                gz = landscape_height(a, a2, a4, rx, ry);
                if (gz - a2.w < vol_f(s + 27u) || gz - a2.w > vol_f(s + 28u)) {
                    continue;
                }
                let zones = vols[s + 26u];
                if ((zones & 15u) != 15u || vol_f(s + 29u) < 1.0e8) {
                    let zn = landscape_zone(a, a2, a3, a4, vec3<f32>(rx, ry, gz), gz, zsize);
                    if ((zones & (1u << u32(zn.x))) == 0u || zn.z > vol_f(s + 29u)) {
                        continue;
                    }
                }
            } else if (!land) {
                gz = seabed_height(a, a2, rx, ry);
            }
            let hit = plant_one(s, size, vec3<f32>(dx, dy, q.z - gz), hash3(i + 613 * 4, jj, salt), hash3(i + 613 * 5, jj, salt), phase, best.x, level, min_size, far_size);
            if (hit.x < best.x) {
                best = vec4<f32>(hit.x, f32(k), hit.y, hit.z);
            }
        }
    }
    return best;
}

// Mirrors plants::planet: LATTICE_SHRINK, LATTICE_STRETCH, FACE_SALT, CLUMP_METRES.
const LATTICE_SHRINK: f32 = 0.65;
const LATTICE_STRETCH: f32 = 1.2;
const PLANET_FACE_SALT: i32 = 1009;
const PLANET_CLUMP: f32 = 40.0;

// Mirrors plants::planet::owned: whether a face owns the root at i + w cells along an axis, its
// edge at ie + fe cells.
fn planet_owned(i: i32, w: f32, ie: i32, fe: f32) -> bool {
    var k = i;
    var x = w;
    if (i < 0) {
        k = -i - 1;
        x = 1.0 - w;
    }
    return k < ie || (k == ie && x < fe);
}

// Mirrors PlantField::nearest_planet at the last point of planet_distance_near (pn_*; a3, a4
// the planet's further parameters, zsize the pattern size of its zones): per species and face
// near the point the 5 x 5 cells of the face's lattice. The point's lattice position is the
// reference point's (cells u.pcell[33 + 4 f + k].xy, fractions u.pnear[206 + 4 f + k].xy) plus
// the change, exact for small offsets. The face's edge in cells: u.pcell[57][k] and
// u.pnear[230 + k].x; u.pnear[230 + k].y the reference point's height over the ground the root
// cache's values are relative to; u.pnear[234]: the faces with a lattice position (bits), one
// metre.
fn plant_de_planet(j: u32, a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, zsize: f32, phase: f32, limit: f32, min_size: f32, far_size: f32) -> vec4<f32> {
    var best = vec4<f32>(limit, 0.0, 0.0, 0.0);
    let level = min(u32(plant_u * f32(FAR_LEVELS)), FAR_LEVELS - 1u);
    let n = vols[j * MODEL_HEADER];
    let blocks = vols[j * MODEL_HEADER + 1u];
    let detail = pn_detail;
    let bounds = planet_bounds(a, a2, a4, detail);
    let steep = bounds.x;
    let ground_top = bounds.y;
    let alt = pn_alt;
    let hq = pn_ground;
    let c0 = u.pnear[0].xyz;
    let d = pn_d;
    let rg = u.pnear[1].w;
    let q = c0 + d;
    let r = max(length(q), rg * 1.0e-6);
    let uq = q / r;
    let near = min(rg - ground_top, r);
    let umax = max(abs(uq.x), max(abs(uq.y), abs(uq.z)));
    let mask = u32(u.pnear[234].x);
    let unit = u.pnear[234].y;
    for (var k = 0u; k < n; k++) {
        let s = blocks + k * PLANT_BLOCK;
        if (vols[s + 10u] == 0u) {
            continue;
        }
        let c = vol_f(s);
        let share = vol_f(s + 1u);
        let clumping = vol_f(s + 2u);
        let height = vol_f(s + 3u);
        let variation = vol_f(s + 4u);
        let sway = vol_f(s + 5u);
        let salt0 = bitcast<i32>(vols[s + 6u]);
        let radius = vol_f(s + 7u);
        let top = vol_f(s + 8u);
        let above = alt - ground_top - height * top;
        if (above >= best.x) {
            continue;
        }
        let pk = u.pnear[230u + k];
        let ie = bitcast<i32>(u.pcell[57][k]);
        let fe = pk.x;
        let reach_max = height * (radius + PLANT_SWAY * sway * top * top);
        let rc = vols[s + 31u];
        for (var f = 0u; f < 6u; f++) {
            if ((mask & (1u << f)) == 0u) {
                continue;
            }
            let axis = i32(f / 2u);
            let en = relief_axis(axis) * select(1.0, -1.0, (f & 1u) == 1u);
            let es = relief_axis((axis + 1) % 3);
            let et = relief_axis((axis + 2) % 3);
            let un = dot(uq, en);
            if (un <= 0.0) {
                continue;
            }
            // Mirrors nearest_planet's gap (less a margin for f32 rounding).
            let gap = max(near * (umax - un) * 0.7071067811865476 - rg * 1.0e-6, 0.0);
            if (max(gap - reach_max, above) >= best.x) {
                continue;
            }
            // The point's lattice position in cells relative to the reference point's cell.
            let cn = dot(c0, en);
            let cs = dot(c0, es);
            let ct = dot(c0, et);
            let dn = dot(d, en);
            let qn = cn + dn;
            let ac = cs / cn;
            let bc = ct / cn;
            let da = (dot(d, es) * cn - cs * dn) / (qn * cn);
            let db = (dot(d, et) * cn - ct * dn) / (qn * cn);
            let sp = u.pnear[206u + 4u * f + k];
            let x = sp.x + rg * atan2(da, 1.0 + (ac + da) * ac) / c;
            let y = sp.y + rg * atan2(db, 1.0 + (bc + db) * bc) / c;
            let fx = floor(x);
            let fy = floor(y);
            let edge = min(min(x - (fx - 2.0), fx + 3.0 - x), min(y - (fy - 2.0), fy + 3.0 - y)) * c;
            let local = local_gap(alt - hq - height * top, steep * LATTICE_STRETCH, reach_max);
            let far = max(max(max(LATTICE_SHRINK * (edge + 0.25 * c) - reach_max, above), gap - reach_max), local);
            if (far < best.x) {
                best = vec4<f32>(far, f32(k), 0.0, 0.0);
            }
            if (alt - min(ground_top, hq + steep * LATTICE_STRETCH * 3.6 * c) - height * top >= best.x) {
                continue;
            }
            // Mirrors plants::planet::lattice_axes, and the plant's frame.
            let us = dot(uq, es);
            let ut = dot(uq, et);
            let la = us / un;
            let lb = ut / un;
            let ll = sqrt(1.0 + la * la + lb * lb);
            let ax = (es - uq * us) * ((1.0 + la * la) / ll);
            let ay = (et - uq * ut) * ((1.0 + lb * lb) / ll);
            let e1 = normalize(es - uq * us);
            let e2 = cross(uq, e1);
            let salt = salt0 + PLANET_FACE_SALT * (i32(f) + 1);
            let cell = bitcast<vec4<i32>>(u.pcell[33u + 4u * f + k]);
            let ic = cell.x + i32(fx);
            let jc = cell.y + i32(fy);
            for (var m = 0; m < 25; m++) {
                let di = CELL_ORDER[m].x;
                let dj = CELL_ORDER[m].y;
                let ox = abs(x - (fx + f32(di) + 0.5)) * c;
                let oy = abs(y - (fy + f32(dj) + 0.5)) * c;
                let gx = max(ox - 0.25 * c, 0.0);
                let gy = max(oy - 0.25 * c, 0.0);
                let up = alt - min(ground_top, hq + steep * LATTICE_STRETCH * length(vec2<f32>(ox + 0.25 * c, oy + 0.25 * c))) - height * top;
                if (max(LATTICE_SHRINK * length(vec2<f32>(gx, gy)) - reach_max, up) >= best.x) {
                    continue;
                }
                let i = ic + di;
                let jj = jc + dj;
                let h0 = hash3(i, jj, salt);
                if (h0 >= share) {
                    continue;
                }
                if (clumping > 0.0) {
                    let pc = c / (PLANET_CLUMP * unit);
                    let clump = clamp(2.5 * water_noise(f32(i) * pc + 3.7, f32(jj) * pc + 9.1) - 1.0, 0.0, 1.0);
                    if (h0 >= share * (1.0 + (clump - 1.0) * clumping)) {
                        continue;
                    }
                }
                let wx = 0.25 + 0.5 * hash3(i + 613 * 2, jj, salt);
                let wy = 0.25 + 0.5 * hash3(i + 613 * 3, jj, salt);
                if (!planet_owned(i, wx, ie, fe) || !planet_owned(jj, wy, ie, fe)) {
                    continue;
                }
                let size = height * (1.0 - variation * hash3(i + 613, jj, salt));
                // From the point to the root along the ground.
                let tv = ax * ((fx + f32(di) + wx - x) * c) + ay * ((fy + f32(dj) + wy - y) * c);
                let reach = size * (radius + PLANT_SWAY * sway * top * top);
                let side = length(tv);
                if (max(side - reach, alt - min(ground_top, hq + steep * side) - size * top) >= best.x) {
                    continue;
                }
                // The root cache near the camera (values relative to its middle's ground), else
                // the ground and the filters here.
                var z = 0.0;
                var cached = false;
                if (rc != 0u && vols[rc + 3u] == f) {
                    let cx = i - bitcast<i32>(vols[rc]);
                    let cy = jj - bitcast<i32>(vols[rc + 1u]);
                    let cnn = i32(vols[rc + 2u]);
                    if (cx >= 0 && cy >= 0 && cx < cnn && cy < cnn) {
                        let g = vol_f(rc + 4u + u32(cy * cnn + cx));
                        if (g < -1.0e38) {
                            continue;
                        }
                        z = pn_dalt + pk.y - g;
                        cached = true;
                    }
                }
                if (!cached) {
                    let dr = d + tv;
                    let ad = planet_alt_near(dr);
                    let over = planet_above_near(a, a2, a3, a4, dr, detail);
                    let g = ad.x - over;
                    if (g - a2.w < vol_f(s + 27u) || g - a2.w > vol_f(s + 28u)) {
                        continue;
                    }
                    let zones = vols[s + 26u];
                    if ((zones & 15u) != 15u || vol_f(s + 29u) < 1.0e8) {
                        let zn = planet_zone(a, a2, a3, a4, normalize(q + tv) * (rg + g), g, zsize, detail);
                        if ((zones & (1u << u32(zn.x))) == 0u || zn.z > vol_f(s + 29u)) {
                            continue;
                        }
                    }
                    z = over + pn_dalt - ad.y;
                }
                let hit = plant_one(s, size, vec3<f32>(-dot(tv, e1), -dot(tv, e2), z), hash3(i + 613 * 4, jj, salt), hash3(i + 613 * 5, jj, salt), phase, best.x, level, min_size, far_size);
                if (hit.x < best.x) {
                    best = vec4<f32>(hit.x, f32(k), hit.y, hit.z);
                }
            }
        }
    }
    return best;
}

// Baked plants (mirrors plant_cover.rs; renderer.rs covers_gpu): vols[31] points to a
// directory (count, host block offsets). Colors of cover c use object COVER_BASE + c.
const COVER_BASE: u32 = 8u;
// Mirrors plant_cover::COVER_SPAN: cells scanned beyond the point's cell at most.
const COVER_SPAN: i32 = 1;

// Mirrors CoverField::root_distance: the plant of the root at rb if nearer than best.
fn cover_root(sb: u32, rb: u32, q: vec3<f32>, phase: f32, min_size: f32, best_in: vec4<f32>) -> vec4<f32> {
    var best = best_in;
    let bits = vols[rb + 7u];
    let k = bits & 3u;
    let s = sb + k * PLANT_BLOCK;
    let top = vol_f(s + 8u);
    let sway = vol_f(s + 5u);
    let size = vol_f(s + 3u) * (1.0 - vol_f(s + 4u) * vol_f(rb + 3u));
    let d = q - vol_v3(rb);
    if (length(d) - size * vol_f(s + 25u) >= best.x) {
        return best;
    }
    // Mirrors plant_cover::cover_frame.
    let ax = vol_v3(rb + 4u);
    let sign = select(-1.0, 1.0, ax.z >= 0.0);
    let kk = -1.0 / (sign + ax.z);
    let b = ax.x * ax.y * kk;
    let t1 = vec3<f32>(1.0 + sign * ax.x * ax.x * kk, sign * b, -sign * ax.x);
    let t2 = vec3<f32>(b, sign + ax.y * ax.y * kk, -ax.y);
    let turn = f32((bits >> 2u) & 0x7fffu) / 32768.0 * 6.283185307179586;
    let ph = f32((bits >> 17u) & 0x7fffu) / 32768.0 * 6.283185307179586;
    let sn = sin(turn);
    let cs = cos(turn);
    let x = t1 * cs + t2 * sn;
    let y = t2 * cs - t1 * sn;
    var p = vec3<f32>(dot(d, x), dot(d, y), dot(d, ax)) / size;
    let z = clamp(p.z, 0.0, top);
    p.x -= PLANT_SWAY * sway * z * z * sin(phase + ph - 2.0 * z);
    let zt = clamp(p.z + best.x / size, 0.0, top);
    let warp = 1.0 + PLANT_SWAY * sway * (2.0 * zt + 2.0 * zt * zt);
    let segs = vols[s + 11u];
    let r = plant_tpl(vols[s + 9u], vols[s + 10u], segs, vol_f(s + 24u), p, best.x / size * warp, min_size / size);
    if (r.y >= 0.0) {
        let dd = r.x * size / warp;
        if (dd < best.x) {
            best = vec4<f32>(dd, f32(k), plant_look(segs + u32(r.y) * 12u, p), clamp(p.z / top, 0.0, 1.0));
        }
    }
    return best;
}

// Mirrors CoverField::nearest: x the distance bound (limit when nothing is nearer), y the
// species, z 1 for a leaf, w the height up the plant (0..1).
fn cover_de(hb: u32, q: vec3<f32>, phase: f32, limit: f32, min_size: f32) -> vec4<f32> {
    var best = vec4<f32>(limit, 0.0, 0.0, 0.0);
    let sb = vols[hb + 2u];
    let ng = vols[hb + 3u];
    for (var gi = 0u; gi < ng; gi++) {
        let gb = hb + 4u + 12u * gi;
        let o = vol_v3(gb);
        let c = vol_f(gb + 3u);
        let n = vec3<i32>(i32(vols[gb + 4u]), i32(vols[gb + 5u]), i32(vols[gb + 6u]));
        let starts = vols[gb + 7u];
        let roots = vols[gb + 8u];
        let r_max = vol_f(gb + 9u);
        let hi_box = o + vec3<f32>(n) * c;
        let out = length(max(max(o - q, q - hi_box), vec3<f32>(0.0)));
        if (out >= best.x) {
            continue;
        }
        if (out > 2.0 * c) {
            best.x = out;
            continue;
        }
        let ci = clamp(vec3<i32>(floor((q - o) / c)), vec3<i32>(0), n - vec3<i32>(1));
        // The cells within reach of the bound, at most COVER_SPAN beyond the point's cell.
        let r = best.x + r_max;
        let lo = max(max(vec3<i32>(floor((q - r - o) / c)), ci - vec3<i32>(COVER_SPAN)), vec3<i32>(0));
        let hi = min(min(vec3<i32>(floor((q + r - o) / c)), ci + vec3<i32>(COVER_SPAN)), n - vec3<i32>(1));
        // Roots beyond the scanned block are at least its edge away (sides with cells beyond).
        var edge = 3.0e38;
        for (var k = 0; k < 3; k++) {
            if (lo[k] > 0) {
                edge = min(edge, q[k] - (o[k] + f32(lo[k]) * c));
            }
            if (hi[k] < n[k] - 1) {
                edge = min(edge, o[k] + f32(hi[k] + 1) * c - q[k]);
            }
        }
        let far = max(edge - r_max, out);
        if (far < best.x) {
            best = vec4<f32>(far, 0.0, 0.0, 0.0);
        }
        for (var z = lo.z; z <= hi.z; z++) {
            for (var y = lo.y; y <= hi.y; y++) {
                for (var x = lo.x; x <= hi.x; x++) {
                    let a = o + vec3<f32>(f32(x), f32(y), f32(z)) * c;
                    if (length(max(max(a - q, q - a - vec3<f32>(c)), vec3<f32>(0.0))) - r_max >= best.x) {
                        continue;
                    }
                    let idx = u32(x + n.x * (y + n.y * z));
                    let r1 = vols[starts + idx + 1u];
                    for (var ri = vols[starts + idx]; ri < r1; ri++) {
                        best = cover_root(sb, roots + ri * 8u, q, phase, min_size, best);
                    }
                }
            }
        }
    }
    return best;
}

// The baked plants of every host joined to the scene (mirrors Evaluator::orbit; one call
// site of cover_de).
fn cover_union(p: vec3<f32>, o_in: Orbit) -> Orbit {
    var o = o_in;
    let dir = vols[31u];
    let nc = vols[dir];
    for (var c = 0u; c < nc; c++) {
        let hb = vols[dir + 1u + c];
        let host = vols[hb];
        var q = p;
        var sc = 1.0;
        if (host == 0u) {
            if (MAIN_T) {
                q = main_local(p);
                sc = u.mt0.w;
            }
        } else {
            q = obj_local(host - 1u, p);
            sc = objs[host - 1u].inv0.w;
        }
        let r = cover_de(hb, q, u.cover[c / 4u][c % 4u], o.de / sc, plant_lod(p, sc));
        let d = r.x * sc;
        if (d < o.de) {
            var b: Orbit;
            b.de = d;
            b.escaped = true;
            b.obj = host;
            b.pc = PLANT_COLOR + 2.0 * f32((COVER_BASE + c) * PLANT_SPECIES + u32(r.y)) + r.z + min(r.w, PLANT_HEIGHT_MAX);
            if (MESH_PLANTS && r.z >= 2.0) {
                b.pc = MESH_COLOR + r.z - 2.0;
            }
            o = b;
        }
    }
    return o;
}

// Flocks (mirrors flock.rs; renderer.rs flocks_gpu): vols[30] points to a directory (count,
// then one block of FLOCK_BLOCK words per drawn flock: kind, grid corner (3), cell, cells per
// axis (3), cell starts offset, boids offset, largest reach, shape reach, body color (3), wing
// color (3), shade, has boids, models: pose table (nodes, node count, segments per pose; 0:
// the simple shape), pose count); boids of 12 words (position, size, heading, wing angle or
// models' pose, up, shade). Color values from FLOCK_COLOR (flock::FLOCK_COLOR): 2 × flock + part + shade.
const FLOCK_COLOR: f32 = 60000.0;

// Mirrors flock::round_cone.
fn boid_cone(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, ra: f32, rb: f32) -> f32 {
    let ba = b - a;
    let l2 = dot(ba, ba);
    let rr = ra - rb;
    let a2 = l2 - rr * rr;
    let il2 = 1.0 / l2;
    let pa = p - a;
    let y = dot(pa, ba);
    let z = y - l2;
    let xv = pa * l2 - ba * y;
    let x2 = dot(xv, xv);
    let y2 = y * y * l2;
    let z2 = z * z * l2;
    let k = sign(rr) * rr * rr * x2;
    if (sign(z) * a2 * z2 > k) {
        return sqrt(x2 + z2) * il2 - rb;
    }
    if (sign(y) * a2 * y2 < k) {
        return sqrt(x2 + y2) * il2 - ra;
    }
    return (sqrt(x2 * a2 * il2) + y * rr) * il2 - ra;
}

// Mirrors flock::plate: the convex quad q0..q3 in the xy plane, t thick.
fn boid_plate(p: vec3<f32>, q0: vec2<f32>, q1: vec2<f32>, q2: vec2<f32>, q3: vec2<f32>, t: f32) -> f32 {
    var q = array<vec2<f32>, 4>(q0, q1, q2, q3);
    var d2 = 3.0e38;
    var pos = false;
    var neg = false;
    for (var k = 0u; k < 4u; k++) {
        let a = q[k];
        let e = q[(k + 1u) % 4u] - a;
        let w = p.xy - a;
        let h = clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
        let d = w - e * h;
        d2 = min(d2, dot(d, d));
        let c = e.x * w.y - e.y * w.x;
        pos = pos || c > 0.0;
        neg = neg || c < 0.0;
    }
    var d = 0.0;
    if (pos && neg) {
        d = sqrt(d2);
    }
    return sqrt(d * d + p.z * p.z) - t;
}

// Mirrors flock::wing.
fn boid_wing(q: vec3<f32>, s: vec3<f32>, a: f32, w0: vec2<f32>, w1: vec2<f32>, w2: vec2<f32>, w3: vec2<f32>, t: f32) -> f32 {
    let m = vec3<f32>(q.x, abs(q.y), q.z) - s;
    let sn = sin(a);
    let cs = cos(a);
    return boid_plate(vec3<f32>(m.x, m.y * cs + m.z * sn, m.z * cs - m.y * sn), w0, w1, w2, w3, t);
}

// Mirrors flock::wing2 (HAND_GAIN 1.4, HAND_DROP 0.15).
fn boid_wing2(q: vec3<f32>, s: vec3<f32>, a: f32, w0: vec2<f32>, w1: vec2<f32>, w2: vec2<f32>, w3: vec2<f32>, elbow: f32, h0: vec2<f32>, h1: vec2<f32>, h2: vec2<f32>, h3: vec2<f32>, t: f32) -> f32 {
    let a2 = clamp(1.4 * a - 0.15, -1.45, 1.45);
    let e = s + vec3<f32>(0.0, elbow * cos(a), elbow * sin(a));
    return min(boid_wing(q, s, a, w0, w1, w2, w3, t), boid_wing(q, e, a2, h0, h1, h2, h3, t));
}

// Mirrors flock::boid_shape: x the distance (body lengths), y the part (0 body, 1 wings/fins).
fn boid_shape(kind: u32, q: vec3<f32>, a: f32) -> vec2<f32> {
    var body = 0.0;
    var w = 0.0;
    var scale = 1.0;
    if (kind == 0u) {
        body = boid_cone(q, vec3<f32>(-0.28, 0.0, 0.0), vec3<f32>(0.16, 0.0, 0.01), 0.05, 0.095);
        body = min(body, length(q - vec3<f32>(0.3, 0.0, 0.05)) - 0.065);
        body = min(body, boid_cone(q, vec3<f32>(0.34, 0.0, 0.045), vec3<f32>(0.45, 0.0, 0.03), 0.022, 0.004));
        body = min(body, boid_plate(q, vec2<f32>(-0.22, -0.035), vec2<f32>(-0.5, -0.12), vec2<f32>(-0.5, 0.12), vec2<f32>(-0.22, 0.035), 0.008));
        w = boid_wing2(q, vec3<f32>(0.04, 0.05, 0.03), a, vec2<f32>(0.12, 0.0), vec2<f32>(0.08, 0.42), vec2<f32>(-0.14, 0.42), vec2<f32>(-0.15, 0.0), 0.4, vec2<f32>(0.08, -0.02), vec2<f32>(0.0, 0.42), vec2<f32>(-0.08, 0.38), vec2<f32>(-0.14, -0.02), 0.01);
    } else if (kind == 1u) {
        body = boid_cone(q, vec3<f32>(-0.22, 0.0, 0.0), vec3<f32>(0.1, 0.0, 0.0), 0.05, 0.075);
        body = min(body, length(q - vec3<f32>(0.2, 0.0, 0.02)) - 0.07);
        body = min(body, boid_cone(vec3<f32>(q.x, abs(q.y), q.z), vec3<f32>(0.22, 0.035, 0.07), vec3<f32>(0.2, 0.05, 0.14), 0.025, 0.008));
        w = boid_wing2(q, vec3<f32>(0.04, 0.05, 0.02), a, vec2<f32>(0.1, 0.0), vec2<f32>(0.07, 0.42), vec2<f32>(-0.2, 0.4), vec2<f32>(-0.28, 0.0), 0.4, vec2<f32>(0.07, -0.02), vec2<f32>(0.02, 0.46), vec2<f32>(-0.1, 0.36), vec2<f32>(-0.2, -0.02), 0.008);
    } else if (kind == 2u) {
        body = length(q - vec3<f32>(0.05, 0.0, 0.0)) - 0.1;
        body = min(body, boid_cone(q, vec3<f32>(-0.02, 0.0, 0.0), vec3<f32>(-0.42, 0.0, -0.03), 0.09, 0.035));
        body = min(body, length(q - vec3<f32>(0.21, 0.0, 0.0)) - 0.07);
        w = boid_wing(q, vec3<f32>(0.06, 0.04, 0.08), a, vec2<f32>(0.04, 0.0), vec2<f32>(-0.02, 0.55), vec2<f32>(-0.16, 0.58), vec2<f32>(-0.12, 0.0), 0.006);
    } else {
        // Fish: the body swings sideways, more toward the tail; flattened sideways.
        let u = clamp(0.45 - q.x, 0.0, 1.0);
        let qb = vec3<f32>(q.x, q.y - 0.08 * u * u * sin(a - 7.0 * q.x), q.z);
        let flat = vec3<f32>(qb.x, qb.y * 1.4, qb.z);
        body = min(boid_cone(flat, vec3<f32>(0.42, 0.0, 0.0), vec3<f32>(0.05, 0.0, 0.0), 0.04, 0.12), boid_cone(flat, vec3<f32>(0.05, 0.0, 0.0), vec3<f32>(-0.4, 0.0, 0.0), 0.12, 0.022)) / 1.4;
        let side = vec3<f32>(qb.x, qb.z, qb.y);
        w = boid_plate(side, vec2<f32>(-0.36, -0.03), vec2<f32>(-0.57, -0.18), vec2<f32>(-0.57, 0.18), vec2<f32>(-0.36, 0.03), 0.008);
        w = min(w, boid_plate(side, vec2<f32>(0.14, 0.08), vec2<f32>(0.02, 0.2), vec2<f32>(-0.06, 0.19), vec2<f32>(-0.12, 0.08), 0.006));
        scale = 1.0 / 1.233;
    }
    if (w < body) {
        return vec2<f32>(w * scale, 1.0);
    }
    return vec2<f32>(body * scale, 0.0);
}

// Mirrors FlockField::nearest: x the distance bound (limit when nothing is nearer), y the
// flock, z the part, w the boid's shade.
fn flock_de(p: vec3<f32>, limit: f32) -> vec4<f32> {
    var best = vec4<f32>(limit, 0.0, 0.0, 0.0);
    let dir = vols[30u];
    let nf = vols[dir];
    for (var fi = 0u; fi < nf; fi++) {
        let fb = vols[dir + 1u + fi];
        if (vols[fb + 19u] == 0u) {
            continue;
        }
        let kind = vols[fb];
        let o = vol_v3(fb + 1u);
        let c = vol_f(fb + 4u);
        let n = vec3<i32>(i32(vols[fb + 5u]), i32(vols[fb + 6u]), i32(vols[fb + 7u]));
        let starts = vols[fb + 8u];
        let boids = vols[fb + 9u];
        let r_max = vol_f(fb + 10u);
        let reach = vol_f(fb + 11u);
        let hi_box = o + vec3<f32>(n) * c;
        let out = length(max(max(o - p, p - hi_box), vec3<f32>(0.0)));
        if (out >= best.x) {
            continue;
        }
        if (out > 2.0 * c) {
            best = vec4<f32>(out, 0.0, 0.0, 0.0);
            continue;
        }
        let ci = clamp(vec3<i32>(floor((p - o) / c)), vec3<i32>(0), n - vec3<i32>(1));
        let r = best.x + r_max;
        let lo = max(max(vec3<i32>(floor((p - r - o) / c)), ci - vec3<i32>(COVER_SPAN)), vec3<i32>(0));
        let hi = min(min(vec3<i32>(floor((p + r - o) / c)), ci + vec3<i32>(COVER_SPAN)), n - vec3<i32>(1));
        var edge = 3.0e38;
        for (var k = 0; k < 3; k++) {
            if (lo[k] > 0) {
                edge = min(edge, p[k] - (o[k] + f32(lo[k]) * c));
            }
            if (hi[k] < n[k] - 1) {
                edge = min(edge, o[k] + f32(hi[k] + 1) * c - p[k]);
            }
        }
        let far = max(edge - r_max, out);
        if (far < best.x) {
            best = vec4<f32>(far, 0.0, 0.0, 0.0);
        }
        for (var z = lo.z; z <= hi.z; z++) {
            for (var y = lo.y; y <= hi.y; y++) {
                for (var x = lo.x; x <= hi.x; x++) {
                    let a = o + vec3<f32>(f32(x), f32(y), f32(z)) * c;
                    if (length(max(max(a - p, p - a - vec3<f32>(c)), vec3<f32>(0.0))) - r_max >= best.x) {
                        continue;
                    }
                    let idx = u32(x + n.x * (y + n.y * z));
                    let r1 = vols[starts + idx + 1u];
                    for (var ri = vols[starts + idx]; ri < r1; ri++) {
                        let b = boids + ri * 12u;
                        let size = vol_f(b + 3u);
                        let d = p - vol_v3(b);
                        if (length(d) - size * reach >= best.x) {
                            continue;
                        }
                        let bx = vol_v3(b + 4u);
                        let bz = vol_v3(b + 8u);
                        let by = cross(bz, bx);
                        let q = vec3<f32>(dot(d, bx), dot(d, by), dot(d, bz)) / size;
                        // Models (mirrors FlockField::nearest): the template of the beat's pose.
                        let table = vols[fb + 20u];
                        if (MESH_PLANTS && table != 0u) {
                            let e = table + min(u32(vol_f(b + 7u)), vols[fb + 21u] - 1u) * 3u;
                            let r = plant_tpl(vols[e], vols[e + 1u], vols[e + 2u], 1.0, q, best.x / size, 0.0);
                            if (r.y >= 0.0 && r.x * size < best.x) {
                                best = vec4<f32>(r.x * size, f32(fi), plant_look(vols[e + 2u] + u32(r.y) * 12u, q), vol_f(b + 11u));
                            }
                            continue;
                        }
                        let sh = boid_shape(kind, q, vol_f(b + 7u));
                        let dd = sh.x * size;
                        if (dd < best.x) {
                            best = vec4<f32>(dd, f32(fi), sh.y, vol_f(b + 11u));
                        }
                    }
                }
            }
        }
    }
    return best;
}

// The flocks joined to the scene (mirrors Evaluator::orbit; one call site of flock_de).
fn flock_union(p: vec3<f32>, o_in: Orbit) -> Orbit {
    var o = o_in;
    let r = flock_de(p, o.de);
    if (r.x < o.de) {
        var b: Orbit;
        b.de = r.x;
        b.escaped = true;
        b.obj = 0u;
        b.pc = FLOCK_COLOR + 2.0 * r.y + r.z + min(r.w, 0.98);
        if (MESH_PLANTS && r.z >= 2.0) {
            b.pc = MESH_COLOR + r.z - 2.0;
        }
        o = b;
    }
    return o;
}

// Mirrors compose::seabed_distance.
fn seabed_distance(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, q: vec3<f32>) -> f32 {
    let parts = seabed_feature_top(a2, a3);
    let top = abs(a.x) + abs(a.z) + parts;
    let above = q.z - top;
    if (above > max(top, 1.0e-6)) {
        return above;
    }
    let hills = abs(a.x) * 3.0 * 1.4142135623730951 / 1.875 * 4.0 / max(abs(a.y), 1.0e-6);
    let ripples = abs(a.z) * 3.141592653589793 / max(abs(a.w), 1.0e-6) * (1.0 + 0.75 * 1.4142135623730951);
    let steep = (hills + ripples) * 1.25;
    let z = q.z - seabed_height(a, a2, q.x, q.y);
    var d = z / sqrt(1.0 + steep * steep);
    if (parts > 0.0) {
        var near = z - parts;
        if (z <= parts * 1.5) {
            let p = seabed_parts(a2, a3, q.x, q.y, z, d * (1.0 + steep));
            near = min(p[0].x, min(p[1].x, p[2].x));
        }
        d = min(d, near / (1.0 + steep));
    }
    if (above > 0.0) {
        d = max(d, above);
    }
    return d;
}

// Mirrors compose::water_sea01: waves exp(sin - 1) from swells to ripples, dragging the
// point; slow bends and wave groups over large distances (not clamped).
fn water_sea01(a: vec4<f32>, a2: vec4<f32>, x: f32, y: f32) -> f32 {
    let len = max(a.y, 1.0e-6);
    let wind = radians(a.w);
    let drag = max(a2.x, 0.0) * 0.38;
    let g = vec2<f32>(x, y) / (len * 5.0);
    let warp = vec2<f32>(water_noise(g.x, g.y), water_noise(g.x + 31.7, g.y + 17.3)) * 2.0 - 1.0;
    let freq0 = 6.283185307179586 / len;
    var p = (vec2<f32>(x, y) + warp * len * 0.8) * freq0;
    let n = clamp(i32(round(a2.y)), 4, 64);
    let ratio = pow(200.0, 1.0 / f32(max(n - 1, 1)));
    let decay = 1.0 / ratio;
    var f = 0.4;
    var w = 1.0;
    var sum = 0.0;
    var weights = 0.0;
    var squares = 0.0;
    for (var i = 0; i < n; i++) {
        let spread = 0.5 + 1.5 * f32(i) / f32(n);
        let ang = wind + spread * (hash3(i, 0, 11) * 2.0 - 1.0);
        let dir = vec2<f32>(cos(ang), sin(ang));
        let ph = dot(p, dir) * f + a.z * sqrt(f) + hash3(i, 1, 11) * 6.283185307179586;
        let wave = exp(sin(ph) - 1.0);
        let slope = -wave * cos(ph);
        p += dir * slope * w * drag;
        sum += wave * w;
        weights += w;
        squares += w * w;
        w *= decay;
        f *= ratio;
    }
    let z = (sum - 0.4658 * weights) / (0.3025 * sqrt(squares));
    let group = 0.45 + 0.55 * water_noise(x / (len * 7.0) + 5.1, y / (len * 7.0) + 9.3);
    return 0.46 + 0.14 * z * group;
}

// Mirrors compose::water_shore_phase.
fn water_shore_phase(a: vec4<f32>, x: f32, y: f32) -> f32 {
    let len = max(a.y, 1.0e-6);
    let bend = water_noise(x / len * 1.3 + 3.7, y / len * 1.3 + 1.9);
    return a.z * sqrt(1.0 / 0.2) + bend * 6.283185307179586;
}

// Mirrors compose::water_shore: x the addition to the height, y how much the waves break.
fn water_shore(a: vec4<f32>, a3: vec4<f32>, x: f32, y: f32, s_in: f32) -> vec2<f32> {
    let len = max(a.y, 1.0e-6);
    let strength = clamp(a3.x, 0.0, 2.0);
    let range = len * 0.6;
    if (strength <= 0.0 || s_in >= range) {
        return vec2<f32>(0.0);
    }
    let s = max(s_in, 0.0);
    let near = 1.0 - s / range;
    let ph = s * 6.283185307179586 / (len * 0.2) + water_shore_phase(a, x, y);
    let wave = exp((sin(ph) - 1.0) * (1.0 + 2.0 * near));
    let collapse = min(s / (len * 0.15), 1.0);
    let env = near * near * (3.0 - 2.0 * near) * collapse * (2.0 - collapse);
    let height = 0.6 + 0.4 * water_noise(x / len * 1.3 + 8.1, y / len * 1.3 + 2.3);
    return vec2<f32>(strength * 0.22 * env * height * (wave - 0.2), near * near * wave);
}

// Mirrors compose::water_wave01.
fn water_wave01(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, x: f32, y: f32, s: f32) -> f32 {
    return clamp(water_sea01(a, a2, x, y) + water_shore(a, a3, x, y, s).x, 0.0, 1.0);
}

// Mirrors compose::water_height.
fn water_height(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, x: f32, y: f32, s: f32) -> f32 {
    return (water_wave01(a, a2, a3, x, y, s) * 2.0 - 1.0) * a.x;
}

// Mirrors compose::water_faces: the flat-water coordinates of the direction u on the cube
// faces around x, y and z (times the radius r) and their blend weights.
struct WaterFaces {
    c0: vec2<f32>,
    c1: vec2<f32>,
    c2: vec2<f32>,
    w: vec3<f32>,
}

fn water_faces(r: f32, uu: vec3<f32>) -> WaterFaces {
    let m = max(abs(uu.x), max(abs(uu.y), abs(uu.z)));
    let w = max(abs(uu) - vec3<f32>(0.9 * m), vec3<f32>(0.0));
    return WaterFaces(vec2<f32>(uu.y, uu.z) * r, vec2<f32>(uu.z, uu.x) * r, vec2<f32>(uu.x, uu.y) * r, w);
}

// Mirrors compose::water_point (a4.x: the radius of curved water, 0 flat).
fn water_point(a4: vec4<f32>, q: vec3<f32>) -> vec3<f32> {
    let r = max(a4.x, 0.0);
    if (r <= 0.0) {
        return q;
    }
    let len = max(length(q), 1.0e-30);
    let f = water_faces(r, q / len);
    var c = f.c2;
    if (f.w.x >= f.w.y && f.w.x >= f.w.z) {
        c = f.c0;
    } else if (f.w.y >= f.w.z) {
        c = f.c1;
    }
    return vec3<f32>(c, len - r);
}

// Mirrors compose::water_level01 (one call site of the waves: a loop over the faces).
fn water_level01(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, s: f32) -> f32 {
    let r = max(a4.x, 0.0);
    var f = WaterFaces(q.xy, q.xy, q.xy, vec3<f32>(1.0, 0.0, 0.0));
    if (r > 0.0) {
        f = water_faces(r, normalize(q));
    }
    let sum = f.w.x + f.w.y + f.w.z;
    var dev = 0.0;
    var sq = 0.0;
    for (var i = 0u; i < 3u; i++) {
        let wi = f.w[i] / sum;
        if (wi > 0.0) {
            let c = select(select(f.c2, f.c1, i == 1u), f.c0, i == 0u);
            dev += wi * (water_wave01(a, a2, a3, c.x, c.y, s) - 0.46);
            sq += wi * wi;
        }
    }
    return clamp(0.46 + dev / sqrt(sq), 0.0, 1.0);
}

// Mirrors compose::water_distance.
fn water_distance(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, s: f32) -> f32 {
    return water_body_distance(a, a2, a3, a4, q, s);
}

// Mirrors compose::water_body_distance.
fn water_body_distance(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q: vec3<f32>, s: f32) -> f32 {
    let amp = abs(a.x);
    let r = max(a4.x, 0.0);
    var z = q.z;
    if (r > 0.0) {
        z = length(q) - r;
    }
    let above = z - amp;
    if (above > amp) {
        return above;
    }
    let len = max(a.y, 1.0e-6);
    let range = len * 0.6;
    let c = max(a2.x, 0.0);
    var steep = amp * 6.283185307179586 / len * (1.6 + c * c * f32(clamp(i32(round(a2.y)), 4, 64)) / 40.0);
    if (r > 0.0) {
        steep = (steep + amp * 400.0 / r) * r / max(r - 2.0 * amp, r * 0.5);
    }
    let open = sqrt(1.0 + steep * steep);
    let dz = z - (water_level01(a, a2, a3, a4, q, s) * 2.0 - 1.0) * a.x;
    let hd = abs(dz);
    var d = hd / open;
    let x = s - range;
    if (a3.x > 0.0 && hd > x * open) {
        let steep_s = open + amp * clamp(a3.x, 0.0, 2.0) / len * 16.0;
        d = hd / steep_s + max(x, 0.0) * (1.0 - open / steep_s);
    }
    d = select(d, -d, dz < 0.0);
    if (above > 0.0) {
        d = max(d, above);
    }
    return d;
}

// Mirrors compose::water_spray_drift.
fn water_spray_drift(a: vec4<f32>, x: f32, y: f32, drift: f32) -> vec2<f32> {
    let len = max(a.y, 1.0e-6);
    let g = vec2<f32>(x, y) / (len * 1.5);
    let ang = radians(a.w) + (water_noise(g.x + 13.1, g.y + 7.7) * 2.0 - 1.0) * 2.5;
    let far = drift * (0.4 + 0.6 * water_noise(g.x + 2.9, g.y + 21.4));
    let cycle = (water_shore_phase(a, x, y) - 1.5707963267948966) / 6.283185307179586;
    let c = cycle - floor(cycle);
    let t = select((1.0 - c) / 0.25, c / 0.75, c < 0.75);
    return vec2<f32>(cos(ang), sin(ang)) * far * t;
}

// Mirrors compose::water_spray_lean.
fn water_spray_lean(z: f32, top: f32) -> f32 {
    return 0.3 + 0.7 * clamp(z / top, 0.0, 1.0);
}

// Mirrors compose::water_spray_burst.
fn water_spray_burst(len: f32, amount: f32, x: f32, y: f32, wave: f32) -> f32 {
    let n = water_noise(x / (len * 0.2) + 37.3 * wave, y / (len * 0.2) + 11.9 * wave);
    let th = 0.7 - 0.12 * amount;
    return clamp((n - th) / (1.0 - th), 0.0, 1.0);
}

// Mirrors compose::water_plume_cell.
fn water_plume_cell(a: vec4<f32>, a3: vec4<f32>) -> f32 {
    return max(a.y, 1.0e-6) * 0.12 * max(clamp(a3.z, 0.2, 3.0), 1.0);
}

// Mirrors compose::water_spray_gap.
fn water_spray_gap(a: vec4<f32>, a3: vec4<f32>, q: vec3<f32>, s: f32) -> f32 {
    let amp = max(abs(a.x), 1.0e-9);
    let len = max(a.y, 1.0e-6);
    if (a3.y <= 0.0 || a3.x <= 0.0) {
        return 1.0e30;
    }
    let top = amp * 5.0 * clamp(a3.y, 0.0, 2.0);
    return max(max(max(s - len * 0.25, q.z - top), -1.5 * amp - q.z), 0.0);
}

// Mirrors compose::water_spray_density.
fn water_spray_density(a: vec4<f32>, a3: vec4<f32>, q: vec3<f32>, s: f32) -> f32 {
    let amp = max(abs(a.x), 1.0e-9);
    let len = max(a.y, 1.0e-6);
    let amount = clamp(a3.y, 0.0, 2.0);
    let range = len * 0.25;
    let top = amp * 5.0 * amount;
    if (amount <= 0.0 || a3.x <= 0.0 || s >= range || q.z > top || q.z < -1.5 * amp) {
        return 0.0;
    }
    let cell = water_plume_cell(a, a3);
    let w = water_spray_drift(a, q.x, q.y, top * 0.6);
    let pp = q.xy - w * water_spray_lean(q.z, top);
    let fc = floor(pp / cell);
    let z = max(q.z, 0.0);
    var dens = 0.0;
    for (var k = 0; k < 9; k++) {
        let i = i32(fc.x) + k % 3 - 1;
        let j = i32(fc.y) + k / 3 - 1;
        let cx = (f32(i) + 0.25 + 0.5 * hash3(i, j, 90)) * cell;
        let cy = (f32(j) + 0.25 + 0.5 * hash3(i, j, 91)) * cell;
        let cycle = (water_shore_phase(a, cx, cy) - 1.5707963267948966) / 6.283185307179586;
        let wave = floor(cycle);
        let u = (cycle - wave - 0.1 * hash3(i, j, 92)) / 0.45;
        if (u < 0.0 || u >= 1.0) {
            continue;
        }
        let burst = max((water_spray_burst(len, amount, cx, cy, wave) - 0.1) / 0.9, 0.0);
        if (burst <= 0.0) {
            continue;
        }
        let rise0 = 1.0 - min(u / 0.3, 1.0);
        let height = top * (0.5 + 0.5 * burst) * (0.75 + 0.25 * hash3(i, j, 93)) * (1.0 - rise0 * rise0);
        if (z >= height) {
            continue;
        }
        let zr = z / max(height, 1.0e-9);
        let r = cell * (0.2 + 0.45 * u) * (0.5 + 0.8 * zr) * (0.6 + 0.4 * burst);
        let dx = pp.x - cx;
        let dy = pp.y - cy;
        let e = (dx * dx + dy * dy) / (r * r);
        if (e >= 4.0) {
            continue;
        }
        let cr = 0.25 * cell / r;
        let core = cr * cr * 40.0 / cell;
        let fade = (1.0 - u) * sqrt(1.0 - u) * min(u / 0.05, 1.0);
        let d0 = burst * fade * core * exp(-e) * (1.0 - zr * zr) * sqrt(1.0 - zr);
        let dz = q.z + amp;
        let dist = max(sqrt(dx * dx + dy * dy + dz * dz), 1.0e-9);
        let g = vec3<f32>(dx / dist * 14.0 + 17.0 * hash3(i, j, 94), dy / dist * 14.0 + 17.0 * hash3(i, j, 95), dist / (cell * 0.6) - 3.0 * u);
        let n = 0.65 * value_noise(g) + 0.35 * value_noise(g * 2.3 + vec3<f32>(5.1));
        let t = clamp((n - 0.3) / 0.4, 0.0, 1.0);
        dens += d0 * 2.0 * t * t * (3.0 - 2.0 * t);
    }
    let near = 1.0 - s / range;
    return dens * near * near * min(amount, 1.5);
}

// Mirrors compose::water_fresnel.
fn water_fresnel(cos_i: f32, strength: f32) -> f32 {
    let x = pow(1.0 - clamp(cos_i, 0.0, 1.0), 5.0);
    return min((0.02 + 0.98 * x) * max(strength, 0.0), 1.0);
}

// Mirrors compose::fresnel_exact.
fn fresnel_exact(cos_i: f32, eta: f32) -> f32 {
    let ci = clamp(cos_i, 0.0, 1.0);
    let k = 1.0 - eta * eta * (1.0 - ci * ci);
    if (k <= 0.0) {
        return 1.0;
    }
    let ct = sqrt(k);
    let rs = (ci - eta * ct) / (ci + eta * ct);
    let rp = (ct - eta * ci) / (ct + eta * ci);
    return min((rs * rs + rp * rp) * 0.5, 1.0);
}

// Mirrors compose::water_noise.
fn water_noise(x: f32, y: f32) -> f32 {
    let i = floor(vec2<f32>(x, y));
    let f = vec2<f32>(x, y) - i;
    let u = f * f * (3.0 - 2.0 * f);
    let ix = i32(i.x);
    let iy = i32(i.y);
    let a = hash3(ix, iy, 7) + (hash3(ix + 1, iy, 7) - hash3(ix, iy, 7)) * u.x;
    let b = hash3(ix, iy + 1, 7) + (hash3(ix + 1, iy + 1, 7) - hash3(ix, iy + 1, 7)) * u.x;
    return a + (b - a) * u.y;
}

// Mirrors compose::water_look: x the height 0..1, y the foam share.
fn water_look(a: vec4<f32>, a2: vec4<f32>, a3: vec4<f32>, a4: vec4<f32>, q_in: vec3<f32>, s: f32) -> vec2<f32> {
    // Curved water: foam from the main cube face.
    let q = water_point(a4, q_in);
    let sh = water_shore(a, a3, q.x, q.y, s);
    let h = water_level01(a, a2, a3, a4, q_in, s);
    let len = max(a.y, 1.0e-6);
    let crest = clamp((h - 0.62) / 0.16, 0.0, 1.0);
    let crest_foam = crest * crest * max(a2.z, 0.0);
    let strength = clamp(a3.x, 0.0, 1.0);
    var shore_foam = 0.0;
    if (strength > 0.0 && s < len * 0.6) {
        let near = 1.0 - max(s, 0.0) / (len * 0.6);
        let band = len * 0.08 * (0.4 + 1.2 * water_noise(q.x / len * 4.0, q.y / len * 4.0));
        let line = 1.0 - max(s, 0.0) / band;
        shore_foam = strength * clamp(max(max(line, (sh.y - 0.25) / 0.35), near * near * near * 0.7), 0.0, 1.0);
    }
    if (max(crest_foam, shore_foam) <= 0.0) {
        return vec2<f32>(h, 0.0);
    }
    let f = 6.283185307179586 / len;
    let wind = radians(a.w);
    let u = (q.x * cos(wind) + q.y * sin(wind)) * f - a.z * 0.5;
    let v = (q.y * cos(wind) - q.x * sin(wind)) * f;
    let n = 0.6 * water_noise(u * 1.5, v * 4.0) + 0.4 * water_noise(u * 4.0, v * 11.0);
    let broken = clamp((n - 0.3) / 0.35, 0.0, 1.0);
    return vec2<f32>(h, min(max(crest_foam, shore_foam) * broken, 1.0));
}

// Mirrors compose::combine: x the combined distance, y 1 when the object forms the surface.
fn combine_op(op: u32, a: f32, b: f32, k_in: f32) -> vec2<f32> {
    let k = max(k_in, 1.0e-12);
    if (op == 0u) {
        return vec2<f32>(min(a, b), select(0.0, 1.0, b < a));
    }
    if (op == 1u) {
        return vec2<f32>(max(a, -b), select(0.0, 1.0, -b > a));
    }
    if (op == 2u) {
        return vec2<f32>(max(a, b), select(0.0, 1.0, b > a));
    }
    var x = a;
    var y = b;
    var sign = 1.0;
    if (op == 4u) {
        x = -a;
        sign = -1.0;
    } else if (op == 5u) {
        x = -a;
        y = -b;
        sign = -1.0;
    }
    let h = clamp(0.5 + 0.5 * (y - x) / k, 0.0, 1.0);
    let d = y + (x - y) * h - k * h * (1.0 - h);
    return vec2<f32>(sign * d, select(0.0, 1.0, h < 0.5));
}

// Mirrors compose::pattern_value.
fn pattern_value(pattern: u32, size: f32, q: vec3<f32>) -> f32 {
    let s = max(abs(size), 1.0e-9);
    if (pattern == 0u) {
        return 0.0;
    }
    if (pattern == 1u) {
        let c = floor(q.x / s) + floor(q.y / s) + floor(q.z / s + 0.5);
        return c - 2.0 * floor(c / 2.0);
    }
    if (pattern == 2u) {
        return q.z / s;
    }
    if (pattern == 3u) {
        return length(q) / s;
    }
    return 0.0;
}

// How a material picks its colors (mirrors render::cpu::Mat).
struct MatS {
    mode: u32,
    scale: f32,
    offset: f32,
    rep: bool,
    sat: f32,
    pattern: u32,
    psize: f32,
    base: u32,
    // Material index (0 main, k the k-th object's own): glow bands.
    index: u32,
}

fn mat_of(obj: u32) -> MatS {
    var m: MatS;
    if (obj == 0u) {
        m.mode = u32(u.color.x);
        m.scale = u.color.y;
        m.offset = u.color.z;
        m.rep = u.color.w > 0.5;
        m.sat = u.color2.x;
        m.pattern = 0u;
        m.psize = 1.0;
        m.base = 0u;
        m.index = 0u;
        return m;
    }
    let ob = objs[obj - 1u];
    m.mode = u32(ob.mat.x);
    m.scale = ob.mat.y;
    m.offset = ob.mat.z;
    m.rep = ob.mat.w > 0.5;
    m.sat = ob.mat2.x;
    m.pattern = u32(ob.mat2.y);
    m.psize = ob.mat2.z;
    m.base = u32(ob.mat2.w);
    m.index = u32(ob.pos.w);
    return m;
}

struct Iterated {
    s: vec4<f32>,
    rold: f32,
    dr: f32,
    n: u32,
    trap: f32,
    escaped: bool,
    // dIFS: smallest distance over the iterations.
    de: f32,
    // Mandelbulb3D's second color choice.
    c2: f32,
    // Custom estimates (de custom): `dist` after the last iteration.
    cd: f32,
    // The constant (Julia seed or start point).
    c: vec3<f32>,
    // Deep zoom: the final point and its length in double-float (numeric estimate, mix).
    sd: array<vec2<f32>, 4>,
    rd: vec2<f32>,
}

// Deep zoom mix: the point where the first chain ended, for the second.
var<private> mix_start: array<vec2<f32>, 4>;

// Fixed iteration counts keep a bailout, raised to bailout² · 64 (fractal.rs iterate_from).
var<private> color_bail: bool;

// Mirrors fractal.rs Evaluator::color_orbit (only compiled in with COLOR_ON_IT).
fn color_orbit(p: vec3<f32>, o: Orbit) -> Orbit {
    let n = u32(max(u.c2opt.z, 0.0));
    color_bail = true;
    var q = p;
    if (MAIN_T) {
        q = main_local(p);
    }
    var it = iterate_1(q, n, true, vec4<f32>(0.0), false);
    color_bail = false;
    if (n == 0u) {
        it.s = vec4<f32>(it.c, 0.0);
    }
    let r2 = dot(it.s, it.s);
    var trap = it.trap;
    if (trap >= 3.0e38) {
        trap = r2;
    }
    var r = o;
    r.n = it.n;
    r.r2 = r2;
    r.r2_old = it.rold;
    r.trap = trap;
    r.c2 = color2_value(it.s, it.c, r2, it.rold, trap);
    r.escaped = false;
    return r;
}

// Mirrors fractal.rs color2_value (u.c2opt: option, last length increase multiplier).
fn color2_value(s: vec4<f32>, c: vec3<f32>, r2: f32, rold: f32, trap: f32) -> f32 {
    let opt = u32(u.c2opt.x);
    let pi = 3.14159265358979;
    var v = trap * 4096.0;
    if (opt == 1u) {
        v = log(r2 / (rold + 1.0)) * u.c2opt.y * 512.0;
    } else if (opt == 2u) {
        v = (atan2(s.y - c.y, s.x - c.x) + pi) * 5200.0;
    } else if (opt == 3u) {
        v = (atan2(s.z - c.z, s.x - c.x) + pi) * 5200.0;
    } else if (opt == 4u) {
        v = (atan2(s.z - c.z, s.y - c.y) + pi) * 5200.0;
    } else if (opt == 5u) {
        v = (atan2(s.x, s.y) + pi) * 5215.0;
    }
    if (!is_finite(v)) {
        return 0.0;
    }
    return clamp(v / 32767.0, 0.0, 1.0);
}

struct Hit {
    hit: bool,
    t: f32,
    eps: f32,
    steps: u32,
    glow_steps: f32,
    orbit: Orbit,
    // Glow of emissive colors collected along the ray.
    halo: vec3<f32>,
}

fn is_finite(v: f32) -> bool {
    return (bitcast<u32>(v) & 0x7fffffffu) < 0x7f800000u;
}

// Map lookups (mirror maps.rs): uniform cubic B-spline over the pixels with wrap-around.
fn map_find(n: f32) -> i32 {
    return map_find_u(u32(max(round(n), 0.0)));
}

// The background image is stored under the number 0xffffffff.
fn map_find_u(k: u32) -> i32 {
    let count = maps[0];
    for (var i = 0u; i < count; i++) {
        if (maps[1u + 4u * i] == k) {
            return i32(i);
        }
    }
    return -1;
}

fn spline_weights(t: f32) -> vec4<f32> {
    let w3 = t * t * t / 6.0;
    let w0 = 1.0 / 6.0 + 0.5 * t * (t - 1.0) - w3;
    let w2 = t + w0 - 2.0 * w3;
    return vec4<f32>(w0, 1.0 - w0 - w2 - w3, w2, w3);
}

fn map_sample(i: i32, x: f32, y: f32, ch: f32) -> f32 {
    let h0 = 1u + 4u * u32(i);
    let w = i32(maps[h0 + 1u]);
    let h = i32(maps[h0 + 2u]);
    let base = maps[h0 + 3u];
    let xf = floor(x);
    let yf = floor(y);
    let wx = spline_weights(x - xf);
    let wy = spline_weights(y - yf);
    let shift = u32(clamp(round(ch), 0.0, 2.0)) * 8u;
    var sum = 0.0;
    for (var j = 0; j < 4; j++) {
        let yy = (((i32(yf) - 1 + j) % h) + h) % h;
        var row = 0.0;
        for (var k = 0; k < 4; k++) {
            let xx = (((i32(xf) - 1 + k) % w) + w) % w;
            let p = maps[base + u32(yy * w + xx)];
            row += f32((p >> shift) & 255u) * wx[k];
        }
        sum += row * wy[j];
    }
    return sum / 255.0;
}

// RGB of map `i` at u, v (0..1): wrapped horizontally, clamped vertically (maps.rs
// sample_panorama; pixels are blue | green << 8 | red << 16).
fn map_panorama(i: i32, pu: f32, pv: f32) -> vec3<f32> {
    return map_clamped(i, pu, pv, true);
}

// Mirrors Map::sample_panorama (`wrap`) and Map::sample_clamped.
fn map_clamped(i: i32, pu: f32, pv: f32, wrap: bool) -> vec3<f32> {
    let h0 = 1u + 4u * u32(i);
    let w = i32(maps[h0 + 1u]);
    let h = i32(maps[h0 + 2u]);
    let base = maps[h0 + 3u];
    let x = clamp(pu, 0.0, 1.0) * f32(w);
    let y = clamp(pv, 0.0, 1.0) * f32(h);
    let xf = min(floor(x), f32(w - 1));
    let yf = min(floor(y), f32(h - 1));
    let wx = spline_weights(x - xf);
    let wy = spline_weights(y - yf);
    var sum = vec3<f32>(0.0);
    for (var j = 0; j < 4; j++) {
        let yy = clamp(i32(yf) - 1 + j, 0, h - 1);
        for (var k = 0; k < 4; k++) {
            var xx = clamp(i32(xf) - 1 + k, 0, w - 1);
            if (wrap) {
                xx = (((i32(xf) - 1 + k) % w) + w) % w;
            }
            let p = maps[base + u32(yy * w + xx)];
            sum += vec3<f32>(f32((p >> 16u) & 255u), f32((p >> 8u) & 255u), f32(p & 255u)) * (wx[k] * wy[j]);
        }
    }
    return sum / 255.0;
}

// RGB of map `i` at u, v, tiled in both directions (maps.rs rgb_tiled).
fn map_tiled(i: i32, pu: f32, pv: f32) -> vec3<f32> {
    let h0 = 1u + 4u * u32(i);
    let w = i32(maps[h0 + 1u]);
    let h = i32(maps[h0 + 2u]);
    let base = maps[h0 + 3u];
    let x = (pu - floor(pu)) * f32(w);
    let y = (pv - floor(pv)) * f32(h);
    let xf = floor(x);
    let yf = floor(y);
    let wx = spline_weights(x - xf);
    let wy = spline_weights(y - yf);
    var sum = vec3<f32>(0.0);
    for (var j = 0; j < 4; j++) {
        let yy = (((i32(yf) - 1 + j) % h) + h) % h;
        for (var k = 0; k < 4; k++) {
            let xx = (((i32(xf) - 1 + k) % w) + w) % w;
            let p = maps[base + u32(yy * w + xx)];
            sum += vec3<f32>(f32((p >> 16u) & 255u), f32((p >> 8u) & 255u), f32(p & 255u)) * (wx[k] * wy[j]);
        }
    }
    return sum / 255.0;
}

fn srgb_decode3(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

// Mirrors render::srgb_encode.
fn srgb_encode3(c_: vec3<f32>) -> vec3<f32> {
    let c = clamp(c_, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

// Mirrors Shader::background_image (maps.rs: panorama_uv, sample_panorama).
fn background_image(d: vec3<f32>, sx: f32, sy: f32) -> vec3<f32> {
    let i = map_find_u(0xffffffffu);
    if (i < 0) {
        return vec3<f32>(0.0);
    }
    if (u.bg2.y > 0.5) {
        return image_rgb(map_clamped(i, (sx + 1.0) * 0.5, (1.0 - sy) * 0.5, false));
    }
    let v = panorama_dir(d);
    return image_rgb(map_panorama(i, atan2(v.x, v.z) * (-0.5 / 3.141592653589793) + 0.5, 0.5 - asin(clamp(v.y, -1.0, 1.0)) / 3.141592653589793));
}

// Mirrors Shader::background_ambient (the ambient copy is stored under 0xfffffffd).
fn background_ambient(n: vec3<f32>) -> vec3<f32> {
    let i = map_find_u(0xfffffffdu);
    if (i < 0) {
        return vec3<f32>(0.0);
    }
    let v = panorama_dir(n);
    return image_rgb(map_panorama(i, atan2(v.x, v.z) * (-0.5 / 3.141592653589793) + 0.5, 0.5 - asin(clamp(v.y, -1.0, 1.0)) / 3.141592653589793));
}

// Light map images: shading image of map k under LIGHT_MAP_KEY - k, the image for bounces
// under LIGHT_MAP_KEY - 4 - k (renderer.rs light_maps_gpu).
const LIGHT_MAP_KEY: u32 = 0xfffffffcu;

// Mirrors LightMapFrame::read: map k's image (`sharp`: the one for bounces) in direction d,
// times its color.
fn light_map_read(k: u32, d: vec3<f32>, sharp: bool) -> vec3<f32> {
    var key = LIGHT_MAP_KEY - k;
    if (sharp) {
        key -= 4u;
    }
    let i = map_find_u(key);
    if (i < 0) {
        return vec3<f32>(0.0);
    }
    let l = max(length(d), 1.0e-30);
    let v = vec3<f32>(dot(u.lmap[4u * k].xyz, d), dot(u.lmap[4u * k + 1u].xyz, d), dot(u.lmap[4u * k + 2u].xyz, d)) / l;
    var rgb = map_panorama(i, atan2(v.x, v.z) * (-0.5 / 3.141592653589793) + 0.5, 0.5 - asin(clamp(v.y, -1.0, 1.0)) / 3.141592653589793);
    if (u.bg_rot[1].w < 0.5) {
        rgb = srgb_decode3(rgb);
    }
    return max(rgb, vec3<f32>(0.0)) * u.lmap[4u * k + 3u].xyz;
}

// Sum of the light maps around the normal n (LightMapFrame::light; one call site).
fn light_maps_light(n: vec3<f32>, ao: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < 4u; k++) {
        if (u.lmap[4u * k].w > 0.5) {
            sum += light_map_read(k, n, false) * (1.0 - u.lmap[4u * k + 3u].w * (1.0 - ao));
        }
    }
    return sum;
}

// Sum of the light map images seen in direction d (LightMapFrame::radiance).
fn light_maps_radiance(d: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < 4u; k++) {
        if (u.lmap[4u * k].w > 0.5) {
            sum += light_map_read(k, d, true);
        }
    }
    return sum;
}

fn image_rgb(c: vec3<f32>) -> vec3<f32> {
    var rgb = c;
    if (u.bg_rot[1].w < 0.5) {
        rgb = srgb_decode3(rgb);
    }
    return rgb * u.bg2.x;
}

// Direction in the image's frame (mirrors maps::panorama_uv).
fn panorama_dir(d: vec3<f32>) -> vec3<f32> {
    let l = max(length(d), 1.0e-30);
    return (u.bg_rot[0].xyz * d.x + u.bg_rot[1].xyz * d.y + u.bg_rot[2].xyz * d.z) / l;
}

// Mirrors Shader::map_color (the color map is stored under the number 0xfffffffe).
// Brightness of the color map at the last map_color (its emission).
var<private> map_lum: f32;

fn map_color(h: Hit, pos: vec3<f32>, n: vec3<f32>, v: f32, base: vec3<f32>, rough: f32) -> vec3<f32> {
    map_lum = 0.0;
    let i = map_find_u(0xfffffffeu);
    if (i < 0) {
        return base;
    }
    let mode = u32(u.cmap0.x) - 1u;
    let scale = u.cmap0.y;
    let ox = u.cmap0.z;
    let oy = u.cmap0.w;
    var c = vec3<f32>(0.0);
    if (mode == 1u) {
        let r = u.cmap_rot[0].xyz * n.x + u.cmap_rot[1].xyz * n.y + u.cmap_rot[2].xyz * n.z;
        let l = max(length(r), 1.0e-30);
        let rv = r / l;
        c = map_panorama(i, atan2(rv.x, rv.z) * (-0.5 / 3.141592653589793) + 0.5, 0.5 - asin(clamp(rv.y, -1.0, 1.0)) / 3.141592653589793);
    } else {
        // Up to three tiled lookups (3D projection), from one call site: compile time.
        let p = pos * scale;
        let an = abs(n);
        let wv = an / max(an.x + an.y + an.z, 1.0e-30);
        var count = 1;
        if (mode == 3u) {
            count = 3;
        }
        for (var k = 0; k < count; k++) {
            var pu = 0.0;
            var pv = 0.0;
            var wk = 1.0;
            if (mode == 0u) {
                // MB3D's OTrap field holds the second color choice (the orbit trap by default).
                let a = h.orbit.c2 * 32767.0 / 32768.0 - 0.5;
                let b = clamp(v * u.cmap1.z + u.cmap1.w, 0.0, 1.0) - 0.5;
                let qu = (u.cmap1.x * a + u.cmap1.y * b + ox) * scale;
                let qv = (u.cmap1.x * b - u.cmap1.y * a + oy) * scale;
                pu = qu - floor(qu);
                pv = qv - floor(qv);
            } else if (mode == 2u) {
                let sx = sin(p.x);
                let sy = sin(p.y);
                let sz = sin(p.z);
                pu = sy * wv.x + sx * (wv.y + wv.z) + ox;
                pv = sz * (wv.x + wv.y) + sy * wv.z + oy;
            } else if (k == 0) {
                pu = p.y + ox;
                pv = p.z + oy;
                wk = wv.x;
            } else if (k == 1) {
                pu = p.x + ox;
                pv = p.z + oy;
                wk = wv.y;
            } else {
                pu = p.x + ox;
                pv = p.y + oy;
                wk = wv.z;
            }
            c += map_tiled(i, pu, pv) * wk;
        }
    }
    if (mode != 0u && rough > 0.0) {
        c = mix(c, u.cmap2.yzw, rough);
    }
    if (u.bg_rot[1].w < 0.5) {
        c = srgb_decode3(c);
    }
    let yc = dot(c, vec3<f32>(0.3, 0.59, 0.11));
    map_lum = yc;
    if (u.cmap2.x > 0.5) {
        let yb = dot(base, vec3<f32>(0.3, 0.59, 0.11));
        return base * (yc / (0.01 + yb));
    }
    return c;
}

// Mirrors render::shimmer: factor of the emitted light at `p` (u.shim: amount, size, phase).
fn shimmer(pr: vec3<f32>) -> f32 {
    if (u.shim.x <= 0.0) {
        return 1.0;
    }
    let p = pr + u.origin.xyz;
    let g = max(u.shim.y, 1.0e-9);
    let step = floor(u.shim.z);
    let f = u.shim.z - step;
    var pat = vec2<f32>(0.0);
    for (var j = 0; j < 2; j++) {
        let k = step + f32(j);
        let q = vec3<f32>(p.x / g + k * 7.31, p.y / g - k * 3.17, p.z / g + k * 5.53);
        pat[j] = (value_noise(q) * 2.0 + value_noise(q * 2.07)) / 3.0;
    }
    let t = f * f * (3.0 - 2.0 * f);
    let n = pat.x + (pat.y - pat.x) * t;
    return max(1.0 + min(u.shim.x, 1.0) * (2.0 * n - 1.0) * 1.5, 0.0);
}

// Mirrors spectrum::FILM_RGB: mean RGB response of 16 wavelength bins (380-720 nm).
const FILM_RGB = array<vec3<f32>, 16>(
    vec3<f32>(0.00132, 0.00072, 0.08931), vec3<f32>(0.13194, 0.0, 1.07415),
    vec3<f32>(0.39985, 0.0, 4.84476), vec3<f32>(0.20198, 0.0, 5.68134),
    vec3<f32>(0.0, 0.38406, 3.32583), vec3<f32>(0.0, 1.63509, 0.93094),
    vec3<f32>(0.0, 3.49515, 0.05368), vec3<f32>(0.0, 4.40828, 0.0),
    vec3<f32>(0.93483, 3.67978, 0.0), vec3<f32>(3.32405, 2.023, 0.0),
    vec3<f32>(4.69061, 0.36325, 0.0), vec3<f32>(3.81788, 0.0, 0.0),
    vec3<f32>(1.84869, 0.0, 0.0), vec3<f32>(0.5441, 0.0, 0.0),
    vec3<f32>(0.09561, 0.00547, 0.0), vec3<f32>(0.00913, 0.0052, 0.0),
);

// Mirrors render::film_tint / spectrum::thin_film: factor of the specular color by the thin
// film's interference at `p`, seen at `cos_i`.
fn film_tint(pr: vec3<f32>, cos_i: f32) -> vec3<f32> {
    let p = pr + u.origin.xyz;
    let g = max(u.film.w, 1.0e-9);
    let k = u.film2.y;
    let q = vec3<f32>(p.x / g + k * 0.37, p.y / g - k * 0.23, p.z / g + k * 0.61);
    let nz = (value_noise(q) * 2.0 + value_noise(q * 2.07)) / 3.0;
    let thick = max(u.film.y + u.film.z * (2.0 * nz - 1.0), 0.0);
    let n = max(u.film2.x, 1.0001);
    let r = (n - 1.0) / (n + 1.0);
    let r2 = r * r;
    let ci = min(abs(cos_i), 1.0);
    let cos_t = sqrt(max(1.0 - max(1.0 - ci * ci, 0.0) / (n * n), 0.0));
    let kk = 12.566370614359172 * n * thick * cos_t;
    let scale = (1.0 + r2) / (2.0 * r2);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 16; i++) {
        let lambda = 380.0 + 340.0 * (f32(i) + 0.5) / 16.0;
        let cp = cos(kk / lambda);
        let refl = 2.0 * r2 * (1.0 - cp) / (1.0 + r2 * r2 - 2.0 * r2 * cp) * scale;
        c += FILM_RGB[i] * (refl / 16.0);
    }
    return vec3<f32>(1.0) + min(u.film.x, 1.0) * (c - vec3<f32>(1.0));
}

fn map_xy(n: f32, u_: f32, v_: f32, ch: f32) -> f32 {
    let i = map_find(n);
    if (i < 0) {
        return 0.0;
    }
    let h0 = 1u + 4u * u32(i);
    return map_sample(i, (u_ - floor(u_)) * f32(maps[h0 + 1u]), (v_ - floor(v_)) * f32(maps[h0 + 2u]), ch);
}

fn map_sph(n: f32, x: f32, y: f32, z: f32, ch: f32) -> f32 {
    let i = map_find(n);
    if (i < 0) {
        return 0.0;
    }
    let h0 = 1u + 4u * u32(i);
    let l = sqrt(x * x + y * y + z * z);
    var d = vec3<f32>(0.0);
    if (l > 0.0) {
        d = vec3<f32>(x, y, z) / l;
    }
    let u_ = atan2(d.x, d.y) * (-0.5 / 3.141592653589793) + 0.5;
    let v_ = 0.5 - asin(clamp(d.z, -1.0, 1.0)) / 3.141592653589793;
    let mw = f32(maps[h0 + 1u]);
    let mh = f32(maps[h0 + 2u]);
    return map_sample(i, clamp(u_ * mw, 0.0, mw), clamp(v_ * mh, 0.0, mh), ch);
}

//@ITERATE@

// DE combination of two chains (mirrors fractal::combine).
fn combine_de(a: Orbit, b: Orbit, mode: u32, smoothing: f32) -> Orbit {
    let s = max(smoothing, 1.0e-12);
    var o = a;
    if (b.de < a.de) {
        o = b;
    }
    if (mode == 0u) {
        return o;
    }
    if (mode == 1u) {
        if (b.de > a.de) {
            return b;
        }
        return a;
    }
    if (mode == 2u) {
        var inv = -b.de;
        if (b.de <= 0.0) {
            inv = s;
        }
        var r = a;
        if (inv > a.de) {
            r.de = inv;
        }
        return r;
    }
    if (mode == 3u) {
        o.de = min(b.de - max(s - a.de, 0.0), a.de - max(s - b.de, 0.0));
        return o;
    }
    let x = max(s - a.de, 0.0);
    let y = max(s - b.de, 0.0);
    o.de = min(b.de - x * (s - y) / s, a.de - y * (s - x) / s);
    return o;
}

// The main fractal's own coordinates (mirrors MainTransform::local).
fn main_local(p: vec3<f32>) -> vec3<f32> {
    let d = p - u.mt_pos.xyz;
    return vec3<f32>(dot(u.mt0.xyz, d), dot(u.mt1.xyz, d), dot(u.mt2.xyz, d));
}

fn orbit(p: vec3<f32>, h: f32) -> Orbit {
    var o: Orbit;
    if (MAIN_T) {
        o = fractal_de(main_local(p), h / u.mt0.w);
        o.de = max(o.de * u.march.w * u.mt0.w, 0.0);
    } else {
        o = fractal_de(p, h);
        o.de = max(o.de * u.march.w, 0.0);
    }
    // Scene composition: the objects in order.
    o = compose_objects(p, h, o);
    var de = o.de;
    if (inside_now()) {
        // Inside rendering (mirrors fractal.rs).
        let s = 2.0 * h;
        if (DIFS_1) {
            de = max(2.0 * s - de, 0.0);
        } else {
            de = max(4.0 * s - 3.0 * de, 0.0);
        }
    }
    let ncuts = u32(u.color2.y);
    for (var c = 0u; c < ncuts; c++) {
        let cp = u.cuts[c];
        let v = p[u32(cp.x)];
        de = max(de, select(v - cp.y, cp.y - v, cp.z > 0.5));
    }
    o.de = de;
    return o;
}

fn de_at(p: vec3<f32>, h: f32) -> f32 {
    return orbit(p, h).de;
}

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

var<private> rng_state: u32;
// Low-discrepancy part (Rng::next_f64): per-pixel seed, sample index, draws so far.
var<private> rng_pixel: u32;
var<private> rng_sample: u32;
var<private> rng_n: u32;

fn rnd() -> f32 {
    if (rng_n < 6u) {
        let j = rng_n;
        rng_n += 1u;
        let offset = pcg(rng_pixel ^ ((j / 2u + 1u) * 0x9e3779b9u));
        let step = select(2447445414u, 3242174889u, (j % 2u) == 0u);
        return f32((offset + rng_sample * step) >> 8u) / 16777216.0;
    }
    rng_state = pcg(rng_state);
    return f32(rng_state >> 8u) / 16777216.0;
}

fn eps_at(t: f32) -> f32 {
    return max(u.march.x * u.cam_up.w * t, 1.0e-7);
}

// Mirrors render::hash3.
fn hash3(x: i32, y: i32, z: i32) -> f32 {
    var h = (bitcast<u32>(x) * 0x8da6b343u) ^ (bitcast<u32>(y) * 0xd8163841u) ^ (bitcast<u32>(z) * 0xcb1ab31fu);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    return f32(h >> 8u) / 16777216.0;
}

// Mirrors render::value_noise.
fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u_ = f * f * (3.0 - 2.0 * f);
    let x = i32(i.x);
    let y = i32(i.y);
    let z = i32(i.z);
    let x00 = mix(hash3(x, y, z), hash3(x + 1, y, z), u_.x);
    let x10 = mix(hash3(x, y + 1, z), hash3(x + 1, y + 1, z), u_.x);
    let x01 = mix(hash3(x, y, z + 1), hash3(x + 1, y, z + 1), u_.x);
    let x11 = mix(hash3(x, y + 1, z + 1), hash3(x + 1, y + 1, z + 1), u_.x);
    return mix(mix(x00, x10, u_.y), mix(x01, x11, u_.y), u_.z);
}

const STEAM_TETRA = array<vec3<f32>, 4>(vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(-1.0, -1.0, 1.0), vec3<f32>(-1.0, 1.0, -1.0), vec3<f32>(1.0, 1.0, 1.0));

// The glow and steam sample of the primary march (Shader::trace, SteamPick): on, seed, total
// weight, picked point, its falloff size, ray distance, falloff toward the surface.
var<private> pick_on: bool;
var<private> pick_seed: u32;
var<private> pick_w: f32;
var<private> pick_pos: vec3<f32>;
var<private> pick_rs: f32;
var<private> pick_t: f32;
var<private> pick_fall: bool;

// The fractal haze of the primary march (SteamPick::haze*): on, light added, share of the light
// behind it that gets through.
var<private> haze_on: bool;
var<private> haze_light: vec3<f32>;
var<private> haze_keep: f32;

// The water spray of the primary march (SteamPick::spray*): on, jitter, ambient light added,
// the light's part before its shadow, the volume's weighted ray distances and weights (the
// shadow's point), share of the light
// behind it that gets through, previous point (ray distance, shore distance in world units,
// gap in local units; x < 0: none).
var<private> spray_on: bool;
var<private> spray_jitter: f32;
var<private> spray_light: vec3<f32>;
var<private> spray_sun: vec3<f32>;
var<private> spray_tw: f32;
var<private> spray_w: f32;
var<private> spray_keep: f32;
var<private> spray_last: vec3<f32>;

// Mirrors render::spray_color: the ambient part.
fn spray_white() -> vec3<f32> {
    return 0.9 * u.spray[0].xyz;
}

// Mirrors render::spray_color: the light's part (u.spray[1]: direction toward the light,
// w its index or -1; [2] its color).
fn spray_lit(d: vec3<f32>) -> vec3<f32> {
    let g = 0.5;
    let den = 1.0 + g * g - 2.0 * g * dot(d, u.spray[1].xyz);
    let hg = (1.0 - g * g) / max(den * sqrt(den), 1.0e-9);
    return 0.9 * u.spray[2].xyz * (0.7 + 0.3 * hg);
}

// Mirrors render::spray_glint.
fn spray_glint(d: vec3<f32>) -> vec3<f32> {
    let g = 0.7;
    let den = 1.0 + g * g - 2.0 * g * dot(d, u.spray[1].xyz);
    let hg = (1.0 - g * g) / max(den * sqrt(den), 1.0e-9);
    return u.spray[2].xyz * (0.2 + 0.8 * hg);
}

// Mirrors compose::water_drop_grid: cell size, rise.
fn water_drop_grid(a: vec4<f32>, a3: vec4<f32>) -> vec2<f32> {
    let amp = max(abs(a.x), 1.0e-9);
    let rise = a.z * sqrt(1.0 / 0.2) / 6.283185307179586 * 2.0 * (amp * 5.0 * clamp(a3.y, 0.0, 2.0));
    return vec2<f32>(water_plume_cell(a, a3) * 0.25 * 0.2, rise);
}

// Mirrors compose::water_spray_drop: xyz center, w radius (0: none).
fn water_spray_drop(a: vec4<f32>, a3: vec4<f32>, cell: vec3<i32>, dc: f32, rise: f32, rho: f32) -> vec4<f32> {
    let z8 = cell.z * 8;
    if (hash3(cell.x, cell.y, z8) >= min(rho * dc * 4.0, 1.0)) {
        return vec4<f32>(0.0);
    }
    let size = clamp(a3.z, 0.2, 3.0);
    let vary = clamp(a3.w, 0.0, 1.0);
    let r = max(abs(a.x), 1.0e-9) * 0.008 * size * (0.25 + 0.75 * pow(hash3(cell.x, cell.y, z8 + 4), 1.0 + 6.0 * vary));
    let hv = vec3<f32>(hash3(cell.x, cell.y, z8 + 1), hash3(cell.x, cell.y, z8 + 2), hash3(cell.x, cell.y, z8 + 3));
    return vec4<f32>((vec3<f32>(cell) + vec3<f32>(0.2) + 0.6 * hv) * dc + vec3<f32>(0.0, 0.0, rise), r);
}

// Mirrors Shader::spray_part (cpu::SPRAY_SAMPLES = 24, SPRAY_DROP_OPACITY = 0.2).
fn spray_part(o: vec3<f32>, d: vec3<f32>, t: f32, dry: f32) {
    let ob = objs[SPRAY_OBJ];
    let sc = ob.inv0.w;
    let s1 = dry / sc;
    let g1 = water_spray_gap(ob.prim, ob.prim3, obj_local(SPRAY_OBJ, o + d * t), s1);
    if (spray_last.x >= 0.0 && spray_keep > 0.01) {
        let t0 = spray_last.x;
        let s0 = spray_last.y;
        let len = (t - t0) / sc;
        if (spray_last.z + g1 <= len && len > 0.0) {
            let n = clamp(ceil(len / (water_plume_cell(ob.prim, ob.prim3) * 0.25)), 1.0, 24.0);
            let dl = len / n;
            let white = spray_white();
            let lit = spray_lit(d);
            let glint = spray_glint(d);
            for (var i = 0u; i < u32(n); i++) {
                let f = (f32(i) + spray_jitter) / n;
                let ts = t0 + (t - t0) * f;
                let q = obj_local(SPRAY_OBJ, o + d * ts);
                let rho = water_spray_density(ob.prim, ob.prim3, q, s0 + (s1 - s0) * f);
                if (rho <= 0.0) {
                    continue;
                }
                let al = 1.0 - exp(-rho * dl);
                let w = spray_keep * al;
                spray_light += w * white;
                spray_sun += w * lit;
                spray_tw += w * ts;
                spray_w += w;
                spray_keep *= 1.0 - al;
                // The drops in this sample's slice (mirrors Shader::spray_part,
                // cpu::SPRAY_DROP_CELLS = 24).
                let ta = t0 + (t - t0) * f32(i) / n;
                let tb = t0 + (t - t0) * f32(i + 1u) / n;
                let qa = obj_local(SPRAY_OBJ, o + d * ta);
                let span = obj_local(SPRAY_OBJ, o + d * tb) - qa;
                let sl = length(span);
                if (sl <= 0.0) {
                    continue;
                }
                let dir = span / sl;
                let grid = water_drop_grid(ob.prim, ob.prim3);
                let dc = grid.x;
                let g = vec3<f32>(qa.x, qa.y, qa.z - grid.y) / dc;
                var cell = vec3<i32>(floor(g));
                let stp = vec3<i32>(select(vec3<i32>(-1), vec3<i32>(1), dir > vec3<f32>(0.0)));
                var tn = vec3<f32>(3.0e38);
                for (var k = 0; k < 3; k++) {
                    if (abs(dir[k]) >= 1.0e-12) {
                        tn[k] = ((f32(cell[k]) + select(0.0, 1.0, dir[k] > 0.0)) - g[k]) * dc / dir[k];
                    }
                }
                let dt = dc / max(abs(dir), vec3<f32>(1.0e-12));
                var tc = 0.0;
                for (var m = 0u; m < 24u; m++) {
                    if (tc > sl) {
                        break;
                    }
                    let dp = water_spray_drop(ob.prim, ob.prim3, cell, dc, grid.y, rho);
                    if (dp.w > 0.0) {
                        let v = dp.xyz - qa;
                        let along = dot(v, dir);
                        if (along >= 0.0 && along < sl) {
                            let dist = length(v - dir * along) * sc;
                            let r = dp.w * sc;
                            let wd = max(r, u.cam_up.w * (ta + (tb - ta) * along / sl) * 0.7);
                            let cover = (r / wd) * (r / wd) * exp(-(dist / wd) * (dist / wd));
                            if (cover > 1.0e-4) {
                                let wc = spray_keep * cover;
                                spray_light += wc * 0.2 * 0.6 * white;
                                spray_sun += wc * (0.2 * 0.6 * lit + glint);
                                spray_keep *= 1.0 - cover * 0.2;
                            }
                        }
                    }
                    var k = 2;
                    if (tn.x < tn.y) {
                        if (tn.x < tn.z) {
                            k = 0;
                        }
                    } else if (tn.y < tn.z) {
                        k = 1;
                    }
                    tc = tn[k];
                    cell[k] += stp[k];
                    tn[k] += dt[k];
                }
            }
        }
    }
    spray_last = vec3<f32>(t, s1, g1);
}

// Mirrors Fog::haze_iterations.
fn haze_iterations(ob: Orbit) -> f32 {
    var n = f32(ob.n);
    if (ob.escaped && ob.r2 > 1.0) {
        let lb = log(log(sqrt(max(u.march.z, 4.0))));
        let d = log(0.5 * log(ob.r2));
        var dd = 0.6931472;
        if (ob.r2_old > 1.0) {
            dd = d - log(0.5 * log(ob.r2_old));
        }
        n += clamp((lb - d) / max(dd, 1.0e-6), -1.0, 0.0);
    }
    return n;
}

// Mirrors Fog::haze_density (u.haze2.x: shape, 0 distance; y: size).
fn haze_density(de: f32, n: f32, dist: f32) -> f32 {
    if (u.haze2.x < 0.5) {
        return exp(-max(de, 0.0) / max(u.haze2.y * dist, 1.0e-30));
    }
    let share = n / max(u.frac.z, 1.0);
    if (share > u.haze_col.w) {
        return 0.0;
    }
    let x = clamp((share - u.haze.y) / max(u.haze_col.w - u.haze.y, 1.0e-6), 0.0, 1.0);
    return x * x;
}

// Mirrors SteamPick::offer.
fn pick_offer(step: u32, salt: i32, w: f32, p: vec3<f32>, rs: f32, t: f32, fall: bool) {
    if (w <= 0.0) {
        return;
    }
    pick_w += w;
    if (hash3(i32(step), bitcast<i32>(pick_seed), salt) * pick_w < w) {
        pick_pos = p;
        pick_rs = rs;
        pick_t = t;
        pick_fall = fall;
    }
}

// Mirrors render::steam_density.
fn steam_density(p: vec3<f32>) -> f32 {
    var q = (p + u.emis3.xyz) / max(u.emis2.w, 1.0e-9);
    var n = 0.0;
    var amp = 0.5;
    for (var o = 0; o < 4; o++) {
        n += value_noise(q) * amp;
        q *= 2.03;
        amp *= 0.5;
    }
    n /= 0.9375;
    let lo = 1.0 - clamp(u.emis3.w, 0.0, 1.0) - 0.15;
    let x = clamp((n - lo) / 0.3, 0.0, 1.0);
    return x * x * (3.0 - 2.0 * x);
}

// Mirrors Shader::march_ex (`halo`: collect the glow of emissive colors).
// `primary`: the camera, reflection or bounce ray (refined hit, glow and steam points); else
// an ambient occlusion, emission or scatter ray (mirrors Shader::march_rough).
// `camera`: a camera ray (Mandelbulb3D marching takes thresholds off its steps, at least 0.11
// pixels per step).
// Most threshold steps a ray takes to leave the water surface it passed through (mirrors
// cpu::LEAVE_STEPS); `leave_steps` is set for one primary march.
const LEAVE_STEPS: u32 = 8u;
var<private> leave_steps: u32;

fn march_ray(o: vec3<f32>, d: vec3<f32>, t0: f32, max_t: f32, max_steps: u32, primary: bool, camera: bool) -> Hit {
    var h: Hit;
    h.hit = false;
    h.halo = vec3<f32>(0.0);
    let halo = primary && pick_on;
    var t = t0;
    var last_step = 0.0;
    var step = 0u;
    var glow = 0.0;
    let glow_it = u32(u.glow3.z);
    // Ray step limiter (mirrors Shader::march_ex).
    let cap = u.gloss.y;
    let mb = cap > 0.0 || u.gloss.z > 0.0;
    let sub = select(0.0, u.gloss.z, camera);
    let floor_px = select(0.0, 0.11 * u.cam_up.w, camera);
    // The cap grows with the distance from the camera (rays that start at a surface too).
    let base = select(0.0, length(o - u.cam_pos.xyz), cap > 0.0);
    var last_de = 0.0;
    // Leaving the surface the ray just passed through (mirrors Shader::march_ex).
    var leave = 0u;
    if (primary) {
        leave = leave_steps;
    }
    var leaving = leave > 0u;
    loop {
        if (step >= max_steps) {
            break;
        }
        let eps = eps_at(t);
        let ob = orbit(o + d * t, eps * 0.5);
        if (SPRAY && primary && spray_on) {
            spray_part(o, d, t, ob.dry);
        }
        let glowing = glow_it == 0u || ob.n == glow_it;
        if (leaving && ob.de < eps && step < leave) {
            t += eps;
            step++;
            continue;
        }
        leaving = false;
        if (ob.de < eps) {
            var t_hit = t;
            var ob_hit = ob;
            var dt = last_step * 0.5;
            if (step > 0u && primary) {
                // Past the refine steps while the point is still where the estimate is zero
                // (mirrors cpu::REFINE_INSIDE_MAX).
                for (var k = 0u; k < u.band.w || (ob_hit.de <= 0.0 && k < 32u); k++) {
                    // Mirrors cpu::REFINE_TOLERANCE.
                    if (dt < eps * (1.0 / 128.0)) {
                        break;
                    }
                    let tt = t_hit - dt;
                    let o2 = orbit(o + d * tt, eps_at(tt) * 0.5);
                    if (o2.de < eps_at(tt)) {
                        t_hit = tt;
                        ob_hit = o2;
                    }
                    dt *= 0.5;
                }
            }
            h.hit = true;
            h.t = t_hit;
            h.eps = eps_at(t_hit);
            h.orbit = ob_hit;
            h.steps = step;
            h.glow_steps = glow;
            return h;
        }
        if (mb) {
            var de = ob.de;
            var shrink = 1.0;
            if (step > 0u) {
                de = min(de, last_de + last_step);
                if (last_de > de + 1.0e-30) {
                    shrink = clamp(last_step / (last_de - de), 0.5, 1.0);
                }
            }
            last_de = de;
            let want = max((de - sub * eps) * u.gloss.w * shrink, min(floor_px * t, eps));
            let lim = select(3.0e38, cap * (base + t), cap > 0.0);
            if (glowing) {
                glow += select(1.0, lim / want, want > lim);
            }
            last_step = max(min(want, lim), eps * 0.1);
        } else {
            if (glowing) {
                glow += 1.0;
            }
            last_step = max(ob.de * u.march.y, eps * 0.1);
        }
        if (primary && haze_on && ob.obj == 0u) {
            // Mirrors Shader::march_ex: the fractal haze over this step.
            let tm = max(t + 0.5 * last_step, eps);
            let n = haze_iterations(ob);
            let dens = haze_density(ob.de, n, tm);
            if (dens > 1.0e-4) {
                let a = 1.0 - exp(-u.haze.x * dens * last_step / tm);
                var col = u.haze_col.xyz;
                if (u.haze.w > 0.5) {
                    col = gradient(0u, n, t).base;
                }
                haze_light += haze_keep * a * col * u.haze.z;
                haze_keep *= 1.0 - a;
            }
        }
        if (halo) {
            // Mirrors Shader::march_ex: offer the point for the glow and the steam.
            let p = o + d * t;
            let r = max(u.emis.w * t, eps);
            if (u.emis.z > 0.0 && ob.de < 8.0 * r) {
                pick_offer(step, 0x61c0, exp(-ob.de / r) * min(last_step, r) / r * u.emis.z, p, r, t, false);
            }
            let rs = max(u.emis2.z * t, eps);
            if (u.emis2.y > 0.0 && ob.de < 8.0 * rs) {
                pick_offer(step, 0x51ea, exp(-ob.de / rs) * min(last_step, rs) / rs * steam_density(p) * u.emis2.y, p, rs, t, true);
            }
        }
        t += last_step;
        if (t > max_t) {
            h.steps = step;
            h.glow_steps = min(glow, f32(step));
            return h;
        }
        step++;
    }
    h.steps = max_steps;
    h.glow_steps = glow;
    return h;
}

// Mirrors Shader::normal_rough: xyz normal, w roughness. All estimates come from one call
// site in one loop (each call site inlines the whole fractal: compile time).
fn surface_normal_rough(p: vec3<f32>, eps: f32, t: f32) -> vec4<f32> {
    let h = eps * 0.5;
    let s = i32(min(u.blend.z, 8.0));
    let right = u.cam_right.xyz;
    let up = u.cam_up.xyz;
    let no = 0.15 * min(u.march.x, 1.0) * u.cam_up.w * t;
    let no2 = no * 2.0;
    let step = no2 * 3.0 / (f32(max(s, 0)) + 0.5);
    // Samples: 4 tetrahedron points, then (with smoothing) 5 for the center value and 2 s along
    // each of the two tangents.
    var count = 4;
    if (s > 0) {
        count = 9 + 4 * s;
    }
    var g = vec3<f32>(0.0);
    var nrm = vec3<f32>(0.0, 0.0, 1.0);
    var tx = right;
    var ty = up;
    var dnn = 0.0;
    var n1 = 0.0;
    var s1 = 0.0;
    var n2 = 0.0;
    var s2 = 0.0;
    for (var j = 0; j < count; j++) {
        var q = p;
        var k = vec3<f32>(0.0);
        var i = 0;
        if (j < 4) {
            k = vec3<f32>(select(-1.0, 1.0, j == 0 || j == 3), select(-1.0, 1.0, j >= 2), select(-1.0, 1.0, j == 1 || j == 3));
            q = p + k * h;
        } else if (j < 9) {
            var offs = array<vec3<f32>, 5>(vec3<f32>(0.0), -right, right, -up, up);
            q = p + offs[j - 4] * no2;
        } else {
            let m = (j - 9) % (2 * s);
            i = select(m - s, m - s + 1, m >= s);
            q = p + select(ty, tx, j - 9 < 2 * s) * (f32(i) * step);
        }
        normal_pass = true;
        let v = de_at(q, h);
        normal_pass = false;
        if (j < 4) {
            g += k * v;
            if (j == 3) {
                if (length(g) > 0.0) {
                    nrm = g / length(g);
                }
                tx = right - nrm * dot(right, nrm);
                if (length(tx) > 1.0e-9) {
                    tx = normalize(tx);
                } else {
                    tx = up;
                }
                ty = cross(nrm, tx);
            }
        } else if (j < 9) {
            dnn += v * 0.2;
        } else {
            let a = (v - dnn) / f32(i);
            if (j - 9 < 2 * s) {
                n1 += a;
                s1 += a * a;
            } else {
                n2 += a;
                s2 += a * a;
            }
        }
    }
    if (s <= 0) {
        return vec4<f32>(nrm, 0.0);
    }
    let n0 = g * (no / (4.0 * h));
    let dm = 2.0 * f32(s);
    let spread = s1 * dm - n1 * n1 + s2 * dm - n2 * n2;
    let dt2 = no2 * 0.5 / (dm * step);
    let rough = clamp(sqrt(max(spread * 7.0 * dt2 * dt2 / (dot(n0, n0) + 1.0e-30), 0.0)) - 0.05, 0.0, 1.0);
    var n = n0;
    if (s < 8) {
        n = n0 + tx * (n1 * dt2) + ty * (n2 * dt2);
    }
    if (length(n) > 0.0) {
        n = n / length(n);
    } else {
        n = nrm;
    }
    return vec4<f32>(n, rough);
}

// Mirrors render::rough_diffuse.
fn rough_diffuse(k: u32, ndl: f32) -> f32 {
    let t = 62.0 - 60.0 * ndl;
    var ip = i32(trunc(t)) - 1;
    var f = t - trunc(t);
    if (ip < 0) {
        ip = 0;
        f = 0.0;
    } else if (ip > 124) {
        ip = 124;
        f = 1.0;
    }
    let w = spline_weights(f);
    var r = 0.0;
    for (var i = 0; i < 4; i++) {
        r += lut[512u + u32(ip + i)][min(k, 3u)] * w[i];
    }
    return r;
}

// Mirrors Shader::soft_shadow: light reaching `p` from `l` per color channel; glass lets light
// through with GLASS_SHADOW (tinted by its color and the absorption on the way).
// Mirrors Shader::soft_shadow: light passes through the water medium (its loss is
// water_light).
fn soft_shadow(p: vec3<f32>, l: vec3<f32>, eps: f32, softness: f32, max_t: f32, dist: f32) -> vec3<f32> {
    let mode = water_mode;
    if (MEDIUM) {
        water_mode = 2u;
    }
    let simple = simple_plants;
    simple_plants = u.cover[3].x > 0.5;
    let r = soft_shadow_in(p, l, eps, softness, max_t, dist);
    simple_plants = simple;
    water_mode = mode;
    return r;
}

fn soft_shadow_in(p: vec3<f32>, l: vec3<f32>, eps: f32, softness: f32, max_t: f32, dist: f32) -> vec3<f32> {
    var glass = 0.0;
    if (GLASS_SHADOW && u.glass.x > 0.5) {
        glass = u.glow3.w;
    }
    var res = 1.0;
    var tint = vec3<f32>(1.0);
    var crossings = 0u;
    var t = eps * 4.0;
    for (var i = 0u; i < 160u; i++) {
        let q = p + l * t;
        let e = eps_at(t) * 0.5 + eps * 0.5;
        let d = de_at(q, e);
        if (d < e) {
            if (!GLASS_SHADOW || glass <= 0.0 || crossings >= 4u) {
                return vec3<f32>(0.0);
            }
            var hit: Hit;
            hit.hit = true;
            hit.t = t;
            hit.eps = e;
            hit.orbit = orbit(q, e);
            let cols = gradient(hit.orbit.obj, color_value(hit, -l, q), dist + t);
            let through = min(cols.trans * glass, 1.0);
            if (through <= 0.0) {
                return vec3<f32>(0.0);
            }
            // Through the glass to the far side.
            flip = !flip;
            let enter = t;
            t += e * 2.0;
            for (var j = 0u; j < 160u; j++) {
                let e2 = eps_at(t) * 0.5 + eps * 0.5;
                let d2 = de_at(p + l * t, e2);
                if (d2 < e2 || t > max_t) {
                    break;
                }
                t += max(d2 * u.march.y, e2);
            }
            flip = !flip;
            let len = t - enter;
            tint *= through * exp2(len * u.glass.z * log2(max(cols.base, vec3<f32>(1.0e-30))));
            if (max(tint.x, max(tint.y, tint.z)) < 1.0e-3) {
                return vec3<f32>(0.0);
            }
            crossings += 1u;
            t += e * 2.0;
            if (t > max_t) {
                break;
            }
            continue;
        }
        // Inside rendering: the estimate is a fixed step in the set, not a distance; only hits count.
        if (softness > 0.0 && !inside_now()) {
            res = min(res, d / (softness * t));
        }
        t += max(d * u.march.y, e);
        if (t > max_t) {
            break;
        }
    }
    let r = clamp(res, 0.0, 1.0);
    return tint * (r * r * (3.0 - 2.0 * r));
}

fn cosine_dir(n: vec3<f32>, u1: f32, u2: f32) -> vec3<f32> {
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(n.z) < 0.999) {
        a = vec3<f32>(0.0, 0.0, 1.0);
    }
    let t = normalize(cross(a, n));
    let b = cross(n, t);
    let r = sqrt(u1);
    let phi = u2 * 6.283185307179586;
    return normalize(t * (r * cos(phi)) + b * (r * sin(phi)) + n * sqrt(max(1.0 - u1, 0.0)));
}

// Mirrors cpu::ao_curve.
fn ao_curve(occ: f32) -> f32 {
    let s = u.ao.y;
    if (s <= 1.0) {
        return 1.0 - s * occ;
    }
    let d = 1.0 - occ;
    return max(d + (s - 1.0) * (d * d - d), 0.0);
}

// Mirrors Shader::ambient_occlusion: x the occlusion factor, yzw the light of emissive colors
// (one hemisphere ray serves both).
// Mirrors Shader::ambient_occlusion: the water medium occludes nothing.
// Mirrors Shader::light_through: share of a light's light that gets through the solid from
// the hit point `hp` toward `l` (TRANSLUCENT).
fn light_through(hp: vec3<f32>, l: vec3<f32>) -> f32 {
    let mode = water_mode;
    if (MEDIUM) {
        water_mode = 2u;
    }
    let simple = simple_plants;
    simple_plants = u.cover[3].x > 0.5;
    let step = 3.0 * u.transl.y / 6.0;
    var inside = 0.0;
    for (var k = 1u; k <= 6u; k++) {
        let s = step * f32(k);
        let d = de_at(hp + l * s, s * 0.1);
        inside += 1.0 - clamp(d / (0.5 * step), 0.0, 1.0);
    }
    simple_plants = simple;
    water_mode = mode;
    return exp(-inside * step / u.transl.y);
}

// Mirrors Shader::layer_probes: the raw probe values (crevices, edges) of the layers of object
// `obj` at `pos` with world normal `n`, four distance estimates per needed probe (one call
// site).
fn layer_probes(obj: u32, pos: vec3<f32>, n: vec3<f32>) -> Probes {
    var out = Probes(vec4<f32>(0.0), vec4<f32>(0.0));
    let mode = water_mode;
    if (MEDIUM) {
        water_mode = 2u;
    }
    let simple = simple_plants;
    simple_plants = u.cover[3].x > 0.5;
    let m = layer_space(obj, pos, n).m;
    var sum = 0.0;
    // Per layer: 4 crevice probes, then 4 edge probes.
    for (var i = 0u; i < 32u; i++) {
        let li = i / 8u;
        let edges = ((i / 4u) % 2u) == 1u;
        let k = i % 4u;
        let b = layer_base(m, li);
        if (lut[b].x < 0.0) {
            break;
        }
        let needs = probe_needs(b);
        if ((edges && !needs.y) || (!edges && !needs.x)) {
            continue;
        }
        let h = max(abs(lut[b + 7u].y), 1.0e-9);
        var q = pos + n * (h * f32(k + 1u) * 0.25);
        if (edges) {
            // A tetrahedron of radius h around the point h above the surface.
            let kk = h / sqrt(3.0);
            var o = vec3<f32>(kk, kk, kk);
            if (k == 1u) {
                o = vec3<f32>(kk, -kk, -kk);
            } else if (k == 2u) {
                o = vec3<f32>(-kk, kk, -kk);
            } else if (k == 3u) {
                o = vec3<f32>(-kk, -kk, kk);
            }
            q = pos + n * h + o;
        }
        let d = de_at(q, h * 0.025);
        if (edges) {
            if (k == 0u) {
                sum = 0.0;
            }
            sum += d;
            if (k == 3u) {
                out.e[li] = clamp(0.5 + (sum - 4.0 * h) * 0.75 / h, 0.0, 1.0);
            }
        } else {
            let t = h * f32(k + 1u) * 0.25;
            out.c[li] += clamp((t - d) / t, 0.0, 1.0) * 0.25;
        }
    }
    simple_plants = simple;
    water_mode = mode;
    return out;
}

fn ambient_occlusion(p: vec3<f32>, n: vec3<f32>, t: f32) -> vec4<f32> {
    let mode = water_mode;
    if (MEDIUM) {
        water_mode = 2u;
    }
    let simple = simple_plants;
    simple_plants = u.cover[3].x > 0.5;
    let r = ambient_occlusion_in(p, n, t);
    simple_plants = simple;
    water_mode = mode;
    return r;
}

fn ambient_occlusion_in(p: vec3<f32>, n: vec3<f32>, t: f32) -> vec4<f32> {
    let radius = u.ao.z * t;
    var mode = u32(u.ao.x);
    // Fast preview: no traced rays.
    let fast = u.dof.w > 0.5;
    if (fast && mode == 2u) {
        mode = 1u;
    }
    var ao = 1.0;
    if (mode == 1u && !inside_now()) {
        // The fast samples need distances, which inside rendering does not have.
        var occ = 0.0;
        var w = 1.0;
        for (var k = 1u; k <= 5u; k++) {
            let h = radius * f32(k) / 5.0;
            let d = de_at(p + n * h, h * 0.1);
            occ += max(h - d, 0.0) / radius * w;
            w *= 0.6;
        }
        ao = ao_curve(clamp(occ / 0.959, 0.0, 1.0));
    }
    let traced = mode == 2u;
    let light = u.emis.x > 0.0 && !fast;
    var emitted = vec3<f32>(0.0);
    if (traced || light) {
        let u1 = rnd();
        let u2 = rnd();
        let d = cosine_dir(n, u1, u2);
        let eps = eps_at(t);
        var reach = 0.0;
        if (traced) {
            reach = radius;
        }
        if (light) {
            reach = max(reach, u.emis.y * t);
        }
        var steps = 48u;
        if (light) {
            steps = 96u;
        }
        let o = p + n * (eps * 2.0);
        let h = march_ray(o, d, 0.0, reach, steps, false, false);
        if (h.hit) {
            if (traced && h.t < radius) {
                ao = ao_curve(clamp(1.0 - h.t / radius, 0.0, 1.0));
            }
            if (light) {
                emitted = emission_at(h.orbit, o + d * h.t, h.eps, t + h.t) * u.emis.x;
            }
        }
        // More rays for the emitted light only; the average of all.
        var rays = 1u;
        if (light) {
            rays = clamp(u32(u.emis2.x), 1u, 8u);
        }
        for (var r = 1u; r < rays; r++) {
            let v1 = rnd();
            let v2 = rnd();
            let dr = cosine_dir(n, v1, v2);
            let hr = march_ray(o, dr, 0.0, u.emis.y * t, 96u, false, false);
            if (hr.hit) {
                emitted += emission_at(hr.orbit, o + dr * hr.t, hr.eps, t + hr.t) * u.emis.x;
            }
        }
        emitted /= f32(rays);
    }
    return vec4<f32>(ao, emitted);
}

const SKY_PI: f32 = 3.141592653589793;

// Mirrors sky::air_mass (Kasten and Young).
fn sky_air_mass(sin_el: f32) -> f32 {
    let s = max(sin_el, 0.0);
    let deg = degrees(asin(min(s, 1.0)));
    return 1.0 / (s + 0.50572 * pow(deg + 6.07995, -1.6364));
}

// Mirrors sky::atmosphere_moon: light scattered toward the eye along `d` (d.z >= 0), the
// transmittance of that path and the moon's part of the light.
fn sky_atmosphere(d: vec3<f32>, trans: ptr<function, vec3<f32>>, moonlit: ptr<function, vec3<f32>>) -> vec3<f32> {
    let m = sky_air_mass(d.z);
    let br = u.atmo[1].xyz;
    let bm = u.atmo[2].xyz;
    let g = u.atmo[3].xyz;
    let ext = br + 1.1 * bm;
    let t = exp(-ext * m);
    let has = ext > vec3<f32>(1e-12);
    let safe = select(vec3<f32>(1.0), ext, has);
    let fill = select(vec3<f32>(0.0), br / safe * 0.15 / (4.0 * SKY_PI), has);
    let mu = clamp(dot(d, u.atmo[0].xyz), -1.0, 1.0);
    let sun = sky_scattered(mu, br, bm, g, safe, has);
    *trans = t;
    var moon = vec3<f32>(0.0);
    if (u.night[4].w > 0.5) {
        let mu_m = clamp(dot(d, u.night[0].xyz), -1.0, 1.0);
        moon = u.night[3].xyz * (sky_scattered(mu_m, br, bm, g, safe, has) + fill) * (1.0 - t);
    }
    *moonlit = moon;
    return u.atmo[7].xyz * (sun + fill) * (1.0 - t) + moon;
}

fn sky_scattered(mu: f32, br: vec3<f32>, bm: vec3<f32>, g: vec3<f32>, safe: vec3<f32>, has: vec3<bool>) -> vec3<f32> {
    let rayleigh = 3.0 / (16.0 * SKY_PI) * (1.0 + mu * mu);
    let mie = (1.0 - g * g) / (4.0 * SKY_PI * pow(max(1.0 + g * g - 2.0 * g * mu, vec3<f32>(1e-9)), vec3<f32>(1.5)));
    return select(vec3<f32>(0.0), (br * rayleigh + bm * mie) / safe, has);
}

// Mirrors sky::star: a star in the grid cell of `d` (`cells` per unit of direction, `share` of
// the cells have one, `salt` picks another field).
fn sky_star(d: vec3<f32>, cells: f32, share: f32, salt: i32, bright: f32) -> vec3<f32> {
    let p = d * cells;
    let c = floor(p);
    let ix = i32(c.x);
    let iy = i32(c.y);
    let iz = i32(c.z) + salt * 104729;
    if (hash3(ix, iy, iz) >= share) {
        return vec3<f32>(0.0);
    }
    let s = c + vec3<f32>(0.2) + 0.6 * vec3<f32>(hash3(ix + 7919, iy, iz), hash3(ix + 2 * 7919, iy, iz), hash3(ix + 3 * 7919, iy, iz));
    let dist = length(p - normalize(s) * length(p));
    let r = 0.06 + 0.05 * hash3(ix + 4 * 7919, iy, iz);
    if (dist >= r) {
        return vec3<f32>(0.0);
    }
    let h5 = hash3(ix + 5 * 7919, iy, iz);
    let b = (1.0 - dist / r) * (1.0 - dist / r) * 8.0 * h5 * h5 * h5 * bright;
    let tint = hash3(ix + 6 * 7919, iy, iz);
    return vec3<f32>(b * (0.8 + 0.3 * tint), b * 0.9, b * (1.15 - 0.4 * tint));
}

// Mirrors sky::radiance (sources) and sky::air (no sun disk, no stars): atmosphere, sun disk,
// ground below the horizon, moon, stars, Milky Way, aurora.
fn sky_radiance(d: vec3<f32>, sources: bool) -> vec3<f32> {
    let sun = u.atmo[0].xyz;
    var t = vec3<f32>(0.0);
    var moonlit = vec3<f32>(0.0);
    // In space (u.atmo[3].w) there is no ground below the horizon.
    if (d.z < 0.0 && u.atmo[3].w < 0.5) {
        var h = vec3<f32>(d.x, d.y, 0.0);
        h = select(vec3<f32>(1.0, 0.0, 0.0), normalize(h), length(h) > 1e-9);
        let haze = sky_atmosphere(h, &t, &moonlit);
        let lit = (max(sun.z, 0.0) / SKY_PI + 0.05) * 0.3;
        let w = exp(d.z * 8.0);
        return haze * w + u.atmo[6].xyz * u.atmo[4].xyz * lit * (1.0 - w);
    }
    var c = sky_atmosphere(d, &t, &moonlit);
    if (!sources) {
        return c;
    }
    let mu = dot(d, sun);
    let sun_cos = u.atmo[0].w;
    if (mu > sun_cos) {
        let r = clamp((1.0 - mu) / (1.0 - sun_cos), 0.0, 1.0);
        let edge = smoothstep(1.0, 0.8, r);
        let limb = 1.0 - 0.6 * (1.0 - sqrt(1.0 - r));
        c += u.atmo[5].xyz * t * limb * edge;
    }
    let lw = vec3<f32>(0.2126, 0.7152, 0.0722);
    let lm = dot(moonlit, lw);
    let night = clamp((1.0 - (dot(c, lw) - lm) * 20.0) * (1.0 - lm * 4.0), 0.0, 1.0);
    if (u.night[4].w > 0.5 && dot(d, u.night[0].xyz) > u.night[0].w) {
        return c + night_moon(d) * t;
    }
    let halo = night_glow(d);
    var milky = vec4<f32>(0.0);
    if (night > 0.0) {
        milky = night_milky(d);
    }
    if (u.atmo[1].w > 0.0 && u.atmo[2].w > 0.0 && night > 0.0) {
        let boost = 1.0 + 3.0 * milky.w * u.night[8].w;
        var st = sky_star(d, 140.0, u.atmo[1].w * 0.25 * boost, 0, 1.0);
        if (milky.w > 0.05) {
            st += sky_star(d, NIGHT_FAINT_CELLS, u.atmo[1].w * 0.35 * milky.w * u.night[8].w, 11, 0.4);
        }
        c += st * night * u.atmo[2].w * t;
    }
    var aurora = vec3<f32>(0.0);
    if (AURORA) {
        aurora = night_aurora(d);
    }
    return c + (milky.xyz * night + aurora) * t + halo;
}

// ---- Night (mirror night.rs) ----

const NIGHT_FAINT_CELLS: f32 = 330.0;
const NIGHT_EARTHSHINE: f32 = 0.025;
const NIGHT_MILKY: f32 = 0.04;
const NIGHT_AURORA: f32 = 0.8;
const NIGHT_AURORA_STEPS: u32 = 32u;

// Mirrors night::fbm.
fn night_fbm(p: vec3<f32>, octaves: u32) -> f32 {
    var s = 0.0;
    var w = 1.0;
    var sum = 0.0;
    var q = p;
    for (var i = 0u; i < octaves; i++) {
        s += value_noise(q) * w;
        sum += w;
        w *= 0.5;
        q *= 2.03;
    }
    return s / sum;
}

// Mirrors night::moon_disk (inside the disk).
fn night_moon(d: vec3<f32>) -> vec3<f32> {
    let md = u.night[0].xyz;
    let mu = dot(d, md);
    let o = (d - md * mu) / max(u.night[1].w, 1e-6);
    let r2 = min(dot(o, o), 1.0);
    let n = o - md * sqrt(1.0 - r2);
    let ndl = dot(n, u.night[2].xyz);
    let light = smoothstep(-0.04, 0.06, ndl) * (0.6 + 0.4 * sqrt(max(ndl, 0.0))) + NIGHT_EARTHSHINE;
    let q = vec3<f32>(dot(n, u.night[4].xyz), dot(n, u.night[5].xyz), -dot(n, md));
    let maria = smoothstep(0.45, 0.62, night_fbm(q * 2.2 + vec3<f32>(3.1, 1.7, 5.3), 3u));
    let craters = night_fbm(q * 9.0, 2u);
    let albedo = 1.0 - u.night[3].w * (0.42 * maria + 0.25 * (craters - 0.5));
    let edge = smoothstep(1.0, 0.94, sqrt(r2));
    return u.night[1].xyz * light * albedo * edge;
}

// Mirrors night::moon_glow.
fn night_glow(d: vec3<f32>) -> vec3<f32> {
    let halo = u.night[2].w;
    if (halo <= 0.0) {
        return vec3<f32>(0.0);
    }
    let x = sqrt(max(1.0 - dot(d, u.night[0].xyz), 0.0)) / sqrt(max(1.0 - u.night[0].w, 1e-12));
    let h = halo * (0.06 * exp(-max(x - 1.0, 0.0) / 2.0) + 0.02 / (1.0 + 0.01 * x * x));
    return u.night[1].xyz * h;
}

// Mirrors night::milky: the glow (xyz) and the band (w).
fn night_milky(d: vec3<f32>) -> vec4<f32> {
    let amount = u.night[5].w;
    if (amount <= 0.0) {
        return vec4<f32>(0.0);
    }
    let width = max(u.night[6].w, 0.01);
    let lat = asin(clamp(dot(d, u.night[6].xyz), -1.0, 1.0));
    let band = exp(-(lat / width) * (lat / width));
    if (band < 1e-3) {
        return vec4<f32>(0.0);
    }
    let a = u.night[7].xyz;
    let b = u.night[8].xyz;
    let dust = u.night[7].w;
    let lon = atan2(dot(d, b), dot(d, a));
    let core = exp(-(lon / 0.7) * (lon / 0.7)) * exp(-(lat / (width * 1.4)) * (lat / (width * 1.4)));
    let mottle = night_fbm(d * 7.0, 4u);
    let q = vec3<f32>(dot(d, a) * 8.0, dot(d, b) * 8.0, lat / width * 2.5);
    let lw = lat / (width * 0.45);
    let lanes = smoothstep(0.42, 0.7, night_fbm(q + vec3<f32>(5.2, 1.3, 7.7), 3u)) * exp(-lw * lw);
    let glow = (band * (0.3 + 1.2 * mottle) + 1.5 * core) * (1.0 - dust * lanes);
    let tint = vec3<f32>(0.82 + 0.18 * core, 0.86 + 0.02 * core, 1.0 - 0.3 * core);
    return vec4<f32>(glow * tint * u.night[9].xyz * amount * NIGHT_MILKY, band * (1.0 - dust * 0.6 * lanes));
}

// Mirrors night::aurora.
// Mirrors PlanetFrame::aurora_light: the aurora rings around a planet's poles along the ray
// part from `o` (unit direction `d`) up to `end`.
fn planet_aurora(o: vec3<f32>, d: vec3<f32>, end: f32) -> vec3<f32> {
    var c = vec3<f32>(0.0);
    let amount = u.night[9].w;
    if (amount <= 0.0 || u.planet[8].w <= 0.0) {
        return c;
    }
    let lo = u.planet[8].x;
    let hi = u.planet[8].y;
    let unit = u.planet[8].z;
    let axis = u.planet[6].xyz;
    let e1 = u.planet[7].xyz;
    let ring = u.planet[6].w;
    let ground = u.planet[0].w;
    let oc = o - u.planet[0].xyz;
    let b = dot(oc, d);
    let cc = dot(oc, oc);
    let disc = b * b - (cc - hi * hi);
    if (disc <= 0.0) {
        return c;
    }
    let t_in = -b - sqrt(disc);
    let t_out = -b + sqrt(disc);
    let inner = b * b - (cc - lo * lo);
    var l_in = t_out;
    var l_out = t_out;
    if (inner > 0.0) {
        l_in = -b - sqrt(inner);
        l_out = -b + sqrt(inner);
    }
    let e2 = cross(axis, e1);
    let s = 1.0 / max(u.night[11].w, 0.05);
    let tm = u.night[12].w;
    let spread = u.planet[7].w * ground / unit;
    let j = hash3(i32(floor(d.x * 20000.0)), i32(floor(d.y * 20000.0)), i32(floor(d.z * 20000.0)) ^ 0x2c41);
    for (var part = 0u; part < 2u; part++) {
        var t0 = t_in;
        var t1 = l_in;
        if (part == 1u) {
            t0 = l_out;
            t1 = t_out;
        }
        t0 = max(t0, 0.0);
        t1 = min(t1, end);
        if (t1 <= t0) {
            continue;
        }
        let dt = (t1 - t0) / f32(NIGHT_AURORA_STEPS);
        for (var i = 0u; i < NIGHT_AURORA_STEPS; i++) {
            let p = oc + d * (t0 + dt * (f32(i) + j));
            let r = length(p);
            let up = dot(p, axis) / max(r, 1.0e-30);
            let across = (acos(clamp(abs(up), 0.0, 1.0)) - ring) * ground / unit;
            let mask = exp(-(across / spread) * (across / spread));
            if (mask < 1e-3) {
                continue;
            }
            let z = clamp((r - lo) / (hi - lo), 0.0, 1.0);
            var south = 0.0;
            if (up < 0.0) {
                south = 61.0;
            }
            let px = dot(p, e1) / unit + south;
            let py = dot(p, e2) / unit;
            let bend = value_noise(vec3<f32>(px * 0.35 * s, py * 0.35 * s, tm * 0.03 + 7.1)) * 3.0;
            let v = value_noise(vec3<f32>(px * 0.25 * s + tm * 0.05, py * 0.25 * s, (across + bend) * 1.6 * s));
            let rv = 1.0 - abs(2.0 * v - 1.0);
            let ridge = rv * rv * rv * rv * rv;
            let rr = value_noise(vec3<f32>(px * 9.0 * s, py * 9.0 * s, across * 4.0 * s + tm * 0.3));
            let rays = 0.2 + 0.8 * rr * rr;
            let profile = smoothstep(0.0, 0.08, z) * exp(-2.5 * z);
            let w = ridge * rays * mask * profile * dt / unit;
            let high = smoothstep(0.15, 0.85, z);
            c += w * mix(u.night[12].xyz, u.night[13].xyz, high);
        }
    }
    return c * amount * NIGHT_AURORA;
}

fn night_aurora(d: vec3<f32>) -> vec3<f32> {
    let amount = u.night[9].w;
    if (amount <= 0.0 || u.night[13].w > 0.0 || d.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let an = u.night[10].xy;
    let ae = u.night[10].zw;
    let dist = u.night[11].x;
    let spread = max(u.night[11].y, 0.05);
    let height = max(u.night[11].z, 0.05);
    let s = 1.0 / max(u.night[11].w, 0.05);
    let tm = u.night[12].w;
    let horizon = smoothstep(0.0, 0.06, d.z);
    let t0 = 1.0 / d.z;
    let t1 = (1.0 + height) / d.z;
    let reach = dist + 3.0 * spread;
    if (t0 * length(d.xy) > reach * 1.5) {
        return vec3<f32>(0.0);
    }
    let dt = (t1 - t0) / f32(NIGHT_AURORA_STEPS);
    let j = hash3(i32(floor(d.x * 20000.0)), i32(floor(d.y * 20000.0)), i32(floor(d.z * 20000.0)));
    var c = vec3<f32>(0.0);
    for (var i = 0u; i < NIGHT_AURORA_STEPS; i++) {
        let t = t0 + dt * (f32(i) + j);
        let xy = d.xy * t;
        let along = dot(xy, ae);
        let across = dot(xy, an) - dist;
        let mask = exp(-(across / spread) * (across / spread) - (along / (3.0 * spread)) * (along / (3.0 * spread)));
        if (mask < 1e-3) {
            continue;
        }
        let z = (d.z * t - 1.0) / height;
        let bend = value_noise(vec3<f32>(along * 0.35 * s, tm * 0.03, 7.1)) * 3.0;
        let v = value_noise(vec3<f32>(along * 0.25 * s, (across + bend) * 1.6 * s, tm * 0.05));
        let rv = 1.0 - abs(2.0 * v - 1.0);
        let ridge = rv * rv * rv * rv * rv;
        let r = value_noise(vec3<f32>(along * 18.0 * s, across * 4.0 * s, tm * 0.3));
        let rays = 0.2 + 0.8 * r * r;
        let profile = smoothstep(0.0, 0.08, z) * exp(-2.5 * z);
        let w = ridge * rays * mask * profile * dt;
        let high = smoothstep(0.15, 0.85, z);
        c += w * mix(u.night[12].xyz, u.night[13].xyz, high);
    }
    return c * amount * NIGHT_AURORA * horizon;
}

// Mirrors night::window_light: lit windows at `p` with the geometric normal `n`; `eps` is
// the size of a pixel there.
fn window_light(pr: vec3<f32>, n: vec3<f32>, eps: f32) -> vec3<f32> {
    let p = pr + u.origin.xyz;
    let steep = smoothstep(0.8, 0.5, abs(n.z));
    if (steep <= 0.0) {
        return vec3<f32>(0.0);
    }
    let size = max(u.night[14].x, 1e-9);
    let aspect = max(u.night[14].y, 0.1);
    let window = u.night[14].z;
    let share = u.night[14].w;
    let warm = u.night[15].w;
    let bright = u.night[16].w;
    let variation = u.night[17].x;
    let seed = i32(u.night[18].x);
    var uu: f32;
    var face: i32;
    if (abs(n.x) >= abs(n.y)) {
        uu = p.y * select(-1.0, 1.0, n.x >= 0.0);
        face = select(1, 0, n.x >= 0.0);
    } else {
        uu = -p.x * select(-1.0, 1.0, n.y >= 0.0);
        face = select(3, 2, n.y >= 0.0);
    }
    let cu = uu / size;
    let cv = p.z / (size * aspect);
    let fl = vec2<f32>(floor(cu), floor(cv));
    let fu = cu - fl.x;
    let fv = cv - fl.y;
    let iu = i32(fl.x);
    let iv = i32(fl.y) + seed * 31;
    var epoch = 0;
    if (u.night[17].z > 0.0) {
        epoch = i32(floor(u.night[17].w * u.night[17].z + hash3(iu + 7919, iv, face)));
    }
    let on = hash3(iu + epoch * 104729, iv, face + 8);
    let fw = min(eps * 1.5 / size, 1.0);
    let far = smoothstep(0.12, 0.45, fw);
    let mean_col = warm * u.night[15].xyz + (1.0 - warm) * u.night[16].xyz;
    let far_light = mean_col * share * window * window * bright * (1.0 - 0.5 * variation);
    var near = vec3<f32>(0.0);
    if (far < 1.0 && on < share) {
        let half = window * 0.5;
        let a = smoothstep(half + fw, half - fw, abs(fu - 0.5)) * smoothstep(half + fw / aspect, half - fw / aspect, abs(fv - 0.5));
        let bar = smoothstep(0.02, 0.02 + 2.0 * fw, abs(fu - 0.5));
        var b = bright * (1.0 - variation * hash3(iu + 2 * 7919, iv, face)) * a * (0.35 + 0.65 * bar);
        var col = select(u.night[16].xyz, u.night[15].xyz, hash3(iu + 3 * 7919, iv, face) < warm);
        if (hash3(iu + 4 * 7919, iv, face) < u.night[17].y) {
            let tv = value_noise(vec3<f32>(u.night[17].w * 6.0 + hash3(iu + 5 * 7919, iv, face) * 100.0, f32(iu) * 0.1, f32(i32(fl.y)) * 0.1));
            b *= 0.5 + 0.8 * tv;
            col = vec3<f32>(0.55, 0.7, 1.0);
        }
        b *= 0.8 + 0.4 * fv;
        near = col * b;
    }
    return (near * (1.0 - far) + far_light * far) * steep;
}

// ---- Clouds (mirror clouds.rs; only used with CLOUDS) ----

const CLOUD_STEPS: u32 = 48u;
const CLOUD_LIGHT_STEPS: u32 = 6u;
const CLOUD_SHADOW_STEPS: u32 = 8u;
const CLOUD_OPEN: f32 = 1.0e30;

// Start of the noise volume's texels in `maps` (clouds::NOISE_KEY), 0 when missing.
fn cloud_volume() -> u32 {
    let i = map_find_u(0xffffffe0u);
    if (i < 0) {
        return 0u;
    }
    return maps[1u + 4u * u32(i) + 3u];
}

// Mirrors clouds::noise: trilinear with wrap-around over the 64³ texels.
fn cloud_noise(vb: u32, v: vec3<f32>) -> vec4<f32> {
    let f = v - vec3<f32>(0.5);
    let f0 = floor(f);
    let t = f - f0;
    let i0 = vec3<i32>(f0);
    var out = vec4<f32>(0.0);
    for (var dz = 0; dz < 2; dz++) {
        let wz = select(t.z, 1.0 - t.z, dz == 0);
        for (var dy = 0; dy < 2; dy++) {
            let wy = select(t.y, 1.0 - t.y, dy == 0);
            for (var dx = 0; dx < 2; dx++) {
                let wx = select(t.x, 1.0 - t.x, dx == 0);
                let x = (((i0.x + dx) % 64) + 64) % 64;
                let y = (((i0.y + dy) % 64) + 64) % 64;
                let z = (((i0.z + dz) % 64) + 64) % 64;
                let tx = maps[vb + u32((z * 64 + y) * 64 + x)];
                let c = vec4<f32>(f32(tx & 255u), f32((tx >> 8u) & 255u), f32((tx >> 16u) & 255u), f32(tx >> 24u));
                out += c * (wx * wy * wz);
            }
        }
    }
    return out / 255.0;
}

fn cloud_hg(mu: f32, g: f32) -> f32 {
    return (1.0 - g * g) / (4.0 * SKY_PI * pow(max(1.0 + g * g - 2.0 * g * mu, 1.0e-6), 1.5));
}

fn cloud_phase(mu: f32, c: f32) -> f32 {
    return 0.7 * cloud_hg(mu, 0.8 * c) + 0.3 * cloud_hg(mu, -0.25 * c);
}

fn cloud_profile(h: f32, kind: f32) -> f32 {
    let stratus = smoothstep(0.0, 0.08, h) * smoothstep(0.4, 0.15, h);
    let cumulus = smoothstep(0.0, 0.15, h) * smoothstep(1.0, 0.45, h);
    let nimbus = smoothstep(0.0, 0.06, h) * smoothstep(1.0, 0.8, h);
    if (kind < 1.0) {
        return stratus + (cumulus - stratus) * kind;
    }
    return cumulus + (nimbus - cumulus) * (kind - 1.0);
}

// Around a planet the clouds are a shell (u.cloud[10]: center, radius > 0).
fn cloud_shell() -> bool {
    return PLANET && u.cloud[10].w > 0.0;
}

// Mirrors clouds::height: height above the curved ground of a world point.
fn cloud_height(p: vec3<f32>) -> f32 {
    if (cloud_shell()) {
        return length(p - u.cloud[10].xyz) - u.cloud[10].w;
    }
    return p.z + (p.x * p.x + p.y * p.y) * u.cloud[9].w;
}

// Mirrors CloudFrame::footprint: ground one pixel covers in cloud sizes (0: full detail).
fn cloud_footprint(p: vec3<f32>) -> f32 {
    if (!cloud_shell()) {
        return 0.0;
    }
    return u.planet[1].w * length(p - u.planet[1].xyz) / u.cloud[5].w;
}

// Mirrors clouds::cover_shell: x the coverage map around a planet, yz the shape tile's shift.
const CLOUD_SHELL_F = array<f32, 5>(3.0, 6.3, 13.2, 27.8, 58.3);
const CLOUD_SHELL_A = array<f32, 5>(0.45, 0.25, 0.15, 0.1, 0.07);

// Mirrors clouds::cover_shell (`rs`: the planet's radius in cloud sizes).
fn cloud_cover_shell(uu: vec3<f32>, dir: vec3<f32>, fp: f32, rs: f32) -> vec3<f32> {
    let axis = u.cloud[11].xyz;
    let g = planet_noise(dir * 1.5, 501).yzw;
    let w0 = dir * 3.0 + cross(dir, g) * 0.5 + g * 0.1;
    let along = axis * dot(w0, axis);
    let w = along + (w0 - along) * 0.55;
    var sum = 0.0;
    for (var k = 0; k < 5; k++) {
        let f = CLOUD_SHELL_F[k];
        let period = rs / f;
        let wk = 1.0 - smoothstep(0.4 * period, 0.8 * period, fp);
        if (wk <= 0.0) {
            break;
        }
        let o = f32(k) * 7.13;
        sum += CLOUD_SHELL_A[k] * wk * planet_noise(w * (f / 3.0) + vec3<f32>(o, -o, 0.5 * o), 520 + k).x;
    }
    let systems = 0.5 + 2.2 * sum;
    let lat = abs(dot(dir, axis));
    let b0 = lat / 0.1;
    let b1 = (lat - 0.8) / 0.15;
    let b2 = (lat - 0.45) / 0.12;
    let bands = 0.25 * exp(-b0 * b0) + 0.2 * exp(-b1 * b1) - 0.2 * exp(-b2 * b2);
    let regional = clamp(systems + bands, 0.0, 1.0);
    var p1 = 0.5;
    let k1 = 1.0 - smoothstep(1.2, 2.4, fp);
    if (k1 > 0.0) {
        p1 = 0.5 + 0.5 * planet_noise(uu * 4.0 + vec3<f32>(11.3, 2.9, 0.0), 504).x * k1;
    }
    var p2 = 0.5;
    let k2 = 1.0 - smoothstep(0.48, 0.96, fp);
    if (k2 > 0.0) {
        p2 = 0.5 + 0.5 * planet_noise(uu * 10.0 + vec3<f32>(5.5, 19.1, 0.0), 505).x * k2;
    }
    let place = p1 * 0.65 + p2 * 0.35;
    let cn = clamp(0.5 + (regional * 0.45 + place * 0.55 - 0.5) * 2.2, 0.0, 1.0);
    var s1 = 0.0;
    var s2 = 0.0;
    if (fp < 0.75) {
        s1 = (0.5 + 0.5 * planet_noise(uu * 1.7 + vec3<f32>(31.0, 3.0, 0.0), 506).x) * 10.0;
        s2 = (0.5 + 0.5 * planet_noise(uu * 1.7 + vec3<f32>(8.0, 41.0, 0.0), 507).x) * 10.0;
    }
    return vec3<f32>(cn, s1, s2);
}

// Mirrors clouds::density (`p` relative to the origin, u.cloud[9]).
// Mirrors clouds::cover_map: x the coverage map, yz the shift of the shape tile.
fn cloud_cover_map(ux: f32, uy: f32) -> vec3<f32> {
    let regional = water_noise(ux + 3.1, uy + 7.7);
    let place = water_noise(ux * 4.0 + 11.3, uy * 4.0 + 2.9) * 0.65 + water_noise(ux * 10.0 + 5.5, uy * 10.0 + 19.1) * 0.35;
    let cn = clamp(0.5 + (regional * 0.45 + place * 0.55 - 0.5) * 2.2, 0.0, 1.0);
    return vec3<f32>(cn, water_noise(ux * 1.7 + 31.0, uy * 1.7 + 3.0) * 10.0, water_noise(ux * 1.7 + 8.0, uy * 1.7 + 41.0) * 10.0);
}

fn cloud_density(vb: u32, pl: vec3<f32>, fine: bool, fp: f32) -> f32 {
    let p = pl + u.cloud[9].xyz;
    let base = u.cloud[0].x;
    let top = u.cloud[0].y;
    let hz = cloud_height(p);
    let h = (hz - base) / (top - base);
    let coverage = u.cloud[2].w;
    if (h <= 0.0 || h >= 1.0 || coverage <= 0.0) {
        return 0.0;
    }
    var q = vec3<f32>(p.x - u.cloud[2].x, p.y - u.cloud[2].y, hz);
    let cs = u.cloud[1].y;
    var cm: vec3<f32>;
    if (cloud_shell()) {
        let q0 = p - u.cloud[10].xyz;
        q = q0 - vec3<f32>(u.cloud[2].xy, 0.0);
        cm = cloud_cover_shell(q * (cs / 64.0), normalize(q0), fp, u.cloud[10].w * cs * 12.0 / 64.0);
    } else {
        cm = cloud_cover_map(q.x * cs / 64.0, q.y * cs / 64.0);
    }
    let cn = cm.x;
    let kind = u.cloud[3].x;
    let anvil = max(kind - 1.0, 0.0) * smoothstep(0.65, 0.95, h) * 0.3;
    var vary = 0.6 * min(2.0 * (1.0 - coverage), 1.0);
    if (cloud_shell()) {
        vary = min(2.0 * (1.0 - coverage), 1.0);
    }
    let cov = clamp(coverage + (cn - 0.5) * vary + anvil, 0.0, 1.0) * smoothstep(0.0, 0.1, coverage);
    if (cov <= 0.0) {
        return 0.0;
    }
    let lo = 1.0 - cov;
    let prof = cloud_profile(h, kind);
    let far = smoothstep(0.25, 0.75, fp);
    var mean = 0.0;
    if (cloud_shell()) {
        // As opaque as the share of the sky the clouds cover (mirrors clouds::density).
        mean = -log(1.0 - 0.97 * cov) * prof * u.cloud[11].w / cov;
    } else if (prof > lo) {
        mean = 0.4 * (prof - lo) * (prof - lo) / (2.0 * prof * max(1.0 - lo, 1.0e-6));
    }
    var near = 0.0;
    if (far < 1.0) {
        let shape = cloud_noise(vb, q * u.cloud[1].x + vec3<f32>(cm.yz, 0.0)).x;
        near = max((shape * prof - lo) / max(1.0 - lo, 1.0e-6), 0.0);
    }
    var d = (near + (mean - near) * far) * cov;
    if (d <= 0.0) {
        return 0.0;
    }
    let detail = u.cloud[3].y * (1.0 - smoothstep(0.05, 0.15, fp));
    if (fine && detail > 0.0) {
        let ds = u.cloud[1].z;
        let dn = cloud_noise(vb, vec3<f32>(q.x * ds, q.y * ds, q.z * ds + u.cloud[2].z));
        let df = dn.y * 0.625 + dn.z * 0.25 + dn.w * 0.125;
        let m = df + (1.0 - 2.0 * df) * clamp(h * 8.0, 0.0, 1.0);
        let e = m * 0.4 * detail;
        d = max((d - e) / (1.0 - e), 0.0);
    }
    return d;
}

// Mirrors clouds::roots: roots of a t² + b t + c (-CLOUD_OPEN for none).
fn cloud_roots(a: f32, b: f32, c: f32) -> vec2<f32> {
    if (abs(a) < 1.0e-12) {
        if (abs(b) > 1.0e-12) {
            return vec2<f32>(-c / b, -CLOUD_OPEN);
        }
        return vec2<f32>(-CLOUD_OPEN);
    }
    let disc = b * b - 4.0 * a * c;
    if (disc < 0.0) {
        return vec2<f32>(-CLOUD_OPEN);
    }
    let q = -0.5 * (b + select(-1.0, 1.0, b >= 0.0) * sqrt(disc));
    if (q == 0.0) {
        return vec2<f32>(0.0, -CLOUD_OPEN);
    }
    return vec2<f32>(q / a, c / q);
}

// Mirrors clouds::slab: the first stretch of the ray inside the curved layer (x > y: none).
fn cloud_slab(ol: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
    let o = ol + u.cloud[9].xyz;
    var lo = u.cloud[0].x;
    var hi = u.cloud[0].y;
    let cv = u.cloud[9].w;
    var a = cv * (d.x * d.x + d.y * d.y);
    var b = d.z + 2.0 * cv * (o.x * d.x + o.y * d.y);
    var g0 = cloud_height(o);
    // Around a planet the squared distance from its center is the parabola.
    if (cloud_shell()) {
        let oc = o - u.cloud[10].xyz;
        let r0 = u.cloud[10].w + lo;
        let r1 = u.cloud[10].w + hi;
        a = dot(d, d);
        b = 2.0 * dot(oc, d);
        g0 = dot(oc, oc);
        lo = r0 * r0;
        hi = r1 * r1;
    }
    var ts = array<f32, 5>(0.0, CLOUD_OPEN, CLOUD_OPEN, CLOUD_OPEN, CLOUD_OPEN);
    var n = 1u;
    let r_lo = cloud_roots(a, b, g0 - lo);
    let r_hi = cloud_roots(a, b, g0 - hi);
    let all = array<f32, 4>(r_lo.x, r_lo.y, r_hi.x, r_hi.y);
    for (var i = 0u; i < 4u; i++) {
        if (all[i] > 0.0) {
            // Insertion into the sorted list.
            var j = n;
            while (j > 0u && ts[j - 1u] > all[i]) {
                ts[j] = ts[j - 1u];
                j -= 1u;
            }
            ts[j] = all[i];
            n += 1u;
        }
    }
    for (var i = 0u; i < n; i++) {
        let t0 = ts[i];
        var t1 = CLOUD_OPEN;
        if (i + 1u < n) {
            t1 = ts[i + 1u];
        }
        var mid = 0.5 * (t0 + t1);
        if (t1 >= CLOUD_OPEN) {
            mid = t0 + 1.0;
        }
        let hm = (a * mid + b) * mid + g0;
        if (hm > lo && hm < hi) {
            return vec2<f32>(t0, t1);
        }
    }
    return vec2<f32>(1.0, 0.0);
}

fn cloud_light_depth(vb: u32, p: vec3<f32>, fp: f32) -> f32 {
    var ds = u.cloud[1].w;
    var t = 0.0;
    var depth = 0.0;
    for (var j = 0u; j < CLOUD_LIGHT_STEPS; j++) {
        depth += cloud_density(vb, p + u.cloud[4].xyz * (t + ds * 0.5), false, fp) * ds;
        t += ds;
        ds *= 2.0;
    }
    return depth * u.cloud[0].w;
}

// Mirrors clouds::march: the clouds from `o` along `d` up to `t_end` (CLOUD_OPEN: the open
// sky). rgb = added light, w = what passes.
fn cloud_march(o: vec3<f32>, d: vec3<f32>, t_end: f32, jitter: f32, air_in: vec3<f32>) -> vec4<f32> {
    let vb = cloud_volume();
    let sun_dir = u.cloud[4].xyz;
    let sun_light = u.cloud[5].xyz;
    let tint = u.cloud[8].xyz;
    let mu = dot(d, sun_dir);
    var keep = 1.0;
    var add = vec3<f32>(0.0);
    let cirrus = u.cloud[3].z;
    if (cirrus > 0.0 && t_end >= CLOUD_OPEN && d.z > 1.0e-4 && !cloud_shell()) {
        let ow = o + u.cloud[9].xyz;
        let cv = u.cloud[9].w;
        let rr = cloud_roots(cv * (d.x * d.x + d.y * d.y), d.z + 2.0 * cv * (ow.x * d.x + ow.y * d.y), cloud_height(ow) - u.cloud[3].w);
        var t = CLOUD_OPEN;
        if (rr.x > 0.0) {
            t = rr.x;
        }
        if (rr.y > 0.0) {
            t = min(t, rr.y);
        }
        if (t < CLOUD_OPEN) {
            let q = ow + d * t;
            let s = u.cloud[1].x * 0.35;
            let n = cloud_noise(vb, vec3<f32>((q.x - u.cloud[2].x * 2.0) * s * 0.4, (q.y - u.cloud[2].y * 2.0) * s * 1.6, 3.5 + u.cloud[2].z * 0.3));
            let streak = smoothstep(0.45, 0.8, n.y * 0.7 + n.z * 0.3);
            let a = clamp(streak * cirrus * 0.6 * exp(-t / (u.cloud[0].z * 3.0)), 0.0, 1.0);
            keep = 1.0 - a;
            add = (sun_light * cloud_phase(mu, 0.6) * 0.5 + u.cloud[6].xyz) * tint * a;
        }
    }
    // Around a planet the cirrus is a shell over the clouds (mirrors clouds::march).
    var front = false;
    if (cirrus > 0.0 && cloud_shell()) {
        let oc = o + u.cloud[9].xyz - u.cloud[10].xyz;
        let rc = u.cloud[10].w + u.cloud[3].w;
        let rr = cloud_roots(dot(d, d), 2.0 * dot(oc, d), dot(oc, oc) - rc * rc);
        var t = CLOUD_OPEN;
        if (rr.x > 0.0) {
            t = rr.x;
        }
        if (rr.y > 0.0) {
            t = min(t, rr.y);
        }
        if (t < t_end) {
            front = length(oc) > rc;
            let ci = cirrus_shell(vb, oc + d * t, mu, cloud_footprint(o + d * t));
            keep = 1.0 - ci.w;
            add = ci.xyz * ci.w;
        }
    }
    let open = t_end >= CLOUD_OPEN;
    let deck = clamp((u.cloud[2].w - 0.15) / 0.85, 0.0, 1.0);
    let air = air_in * (1.0 - 0.7 * deck);
    if (open && d.z < 0.0 && !cloud_shell() && cloud_height(o + u.cloud[9].xyz) < u.cloud[0].x) {
        let shade = 1.0 - 0.7 * deck;
        return vec4<f32>(add * shade, keep * shade);
    }
    let sl = cloud_slab(o, d);
    if (sl.y <= sl.x) {
        return vec4<f32>(add, keep);
    }
    let t0 = sl.x;
    if (open && deck > 0.0 && sl.y > u.cloud[0].z) {
        let far = sl.y - max(t0, u.cloud[0].z);
        let a = deck * (1.0 - exp(-far * 0.15 * u.cloud[0].w));
        if (a > 0.0) {
            let cloud = (sun_light * cloud_phase(mu, 0.5) * 0.6 * exp(-2.0 * u.cloud[2].w) + u.cloud[6].xyz) * tint;
            let color = 0.5 * (cloud + air);
            add = add * (1.0 - a) + color * a;
            keep *= 1.0 - a;
        }
    }
    let t1 = min(min(sl.y, t_end), u.cloud[0].z);
    if (t1 <= t0) {
        return vec4<f32>(add, keep);
    }
    // Long paths put their steps closer near the start (mirrors clouds::march).
    let len = t1 - t0;
    let pw = 1.0 + clamp(len / (20.0 * u.cloud[5].w), 0.0, 1.0);
    let ns = f32(CLOUD_STEPS);
    let base = u.cloud[0].x;
    let top = u.cloud[0].y;
    let sigma = u.cloud[0].w;
    var trans = 1.0;
    var light = vec3<f32>(0.0);
    var wsum = 0.0;
    var tsum = 0.0;
    for (var i = 0u; i < CLOUD_STEPS; i++) {
        let x = (f32(i) + jitter) / ns;
        let t = t0 + len * pow(x, pw);
        let dt = len * (pow((f32(i) + 1.0) / ns, pw) - pow(f32(i) / ns, pw));
        let p = o + d * t;
        let fp = cloud_footprint(p);
        let dn = cloud_density(vb, p, true, fp);
        if (dn <= 1.0e-4) {
            continue;
        }
        let ld = cloud_light_depth(vb, p, fp);
        var sun = 0.0;
        var oa = 1.0;
        for (var k = 0; k < 3; k++) {
            sun += oa * cloud_phase(mu, oa) * exp(-ld * oa);
            oa *= 0.5;
        }
        let powder = 1.0 - exp(-2.0 * ld);
        sun *= powder + (1.0 - powder) * (0.5 + 0.5 * mu);
        let h = (cloud_height(p + u.cloud[9].xyz) - base) / (top - base);
        let a = exp(-sigma * dn * dt);
        let w = trans * (1.0 - a);
        var amb = mix(u.cloud[7].xyz, u.cloud[6].xyz, h);
        var fl = vec3<f32>(0.0);
        if (LIGHTNING) {
            fl = storm_cloud_light(p, top - base, sigma);
        }
        // Around a planet: the sun through its air, the sky's light by day only.
        var sun_pass = vec3<f32>(1.0);
        if (cloud_shell()) {
            sun_pass = planet_sun_transmittance(p);
            amb *= planet_daylight(p);
        }
        light += w * (sun_light * sun_pass * sun + amb + fl) * tint;
        wsum += w;
        tsum += w * t;
        trans *= a;
        if (trans < 0.01) {
            break;
        }
    }
    if (wsum <= 0.0) {
        return vec4<f32>(add, keep);
    }
    let fade = exp(-(tsum / wsum) / (u.cloud[0].z * 0.35));
    light = light * fade + air * (1.0 - trans) * (1.0 - fade);
    if (front) {
        return vec4<f32>(add + light * keep, keep * trans);
    }
    return vec4<f32>(light + add * trans, keep * trans);
}

const CIRRUS_MEAN: f32 = 0.25;

// Mirrors clouds::cirrus_shell: light (rgb) and opacity (w) of the cirrus shell at `q0`
// (relative to the planet's center).
fn cirrus_shell(vb: u32, q0: vec3<f32>, mu: f32, fp: f32) -> vec4<f32> {
    let q = q0 - vec3<f32>(u.cloud[2].xy, 0.0) * 2.0;
    let dir = normalize(q);
    let axis = u.cloud[11].xyz;
    let along = axis * dot(q, axis);
    let s = u.cloud[1].x * 0.35;
    let p = along * (s * 1.6) + (q - along) * (s * 0.4);
    let n = cloud_noise(vb, p + vec3<f32>(0.0, 0.0, 3.5 + u.cloud[2].z * 0.3));
    var streak = smoothstep(0.45, 0.8, n.y * 0.7 + n.z * 0.3);
    streak = streak + (CIRRUS_MEAN - streak) * smoothstep(0.08, 0.3, fp);
    let patch_c = smoothstep(0.35, 0.65, 0.5 + 0.5 * planet_noise(dir * 4.0, 530).x);
    let a = clamp(streak * patch_c * u.cloud[3].z * 0.6, 0.0, 1.0);
    let pw = u.cloud[10].xyz + q0 - u.cloud[9].xyz;
    let light = (u.cloud[5].xyz * planet_sun_transmittance(pw) * cloud_phase(mu, 0.6) * 0.5 + u.cloud[6].xyz * planet_daylight(u.cloud[10].xyz + dir * u.cloud[10].w - u.cloud[9].xyz)) * u.cloud[8].xyz;
    return vec4<f32>(light, a);
}

// ---- Lightning (mirror storm.rs; only used with LIGHTNING) ----

const BOLT_CORE: f32 = 60.0;
const BOLT_HALO: f32 = 0.06;
const BOLT_CHUNK: u32 = 34u;

// Mirrors storm::cloud_light.
fn storm_cloud_light(p: vec3<f32>, r0: f32, sigma: f32) -> vec3<f32> {
    var out = vec3<f32>(0.0);
    let n = u32(u.storm[1].w);
    for (var i = 0u; i < n; i++) {
        let dist = length(p - u.storm[2u + 2u * i].xyz);
        let k = 1.0 / (1.0 + (dist / r0) * (dist / r0)) * exp(-dist * sigma * 0.02);
        out += u.storm[3u + 2u * i].xyz * k;
    }
    return out;
}

// Mirrors storm::ray_segment: (distance, ray parameter).
fn bolt_ray_segment(o: vec3<f32>, d: vec3<f32>, t_end: f32, a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let e = b - a;
    let w = o - a;
    let dd = dot(d, d);
    let de = dot(d, e);
    let ee = dot(e, e);
    let dw = dot(d, w);
    let ew = dot(e, w);
    let den = dd * ee - de * de;
    var s = 0.0;
    if (den > 1.0e-12) {
        s = clamp((de * ew - ee * dw) / den, 0.0, t_end);
    }
    var uu = clamp((de * s + ew) / max(ee, 1.0e-12), 0.0, 1.0);
    let free = (de * uu - dw) / max(dd, 1.0e-12);
    s = clamp(free, 0.0, t_end);
    uu = clamp((de * s + ew) / max(ee, 1.0e-12), 0.0, 1.0);
    return vec3<f32>(length(o + d * s - (a + e * uu)), s, free);
}

struct BoltGlow {
    below: vec3<f32>,
    above: vec3<f32>,
}

// Mirrors storm::glow: the bolts' light along the ray (below / above the cloud base).
fn bolt_glow(o: vec3<f32>, d: vec3<f32>, t_end: f32) -> BoltGlow {
    var below = 0.0;
    var above = 0.0;
    let base = u32(u.storm[0].x);
    let chunks = u32(u.storm[0].y);
    let hw = u.storm[0].w;
    let pixel = u.cam_up.w;
    for (var c = 0u; c < chunks; c++) {
        let h = base + c * BOLT_CHUNK;
        let sph = lut[h];
        let sc = clamp(dot(sph.xyz - o, d), 0.0, t_end);
        if (length(o + d * sc - sph.xyz) > sph.w) {
            continue;
        }
        let n = u32(lut[h + 1u].x);
        let split_c = lut[h + 1u].y;
        for (var k = 0u; k < n; k++) {
            let ga = lut[h + 2u + 2u * k];
            let gb = lut[h + 3u + 2u * k];
            let rs = bolt_ray_segment(o, d, t_end, ga.xyz, gb.xyz);
            let wc = max(ga.w, pixel * rs.y * 0.75);
            let core = ga.w / wc * exp(-(rs.x / wc) * (rs.x / wc)) * BOLT_CORE;
            let halo = BOLT_HALO / (1.0 + (rs.x / hw) * (rs.x / hw));
            let hidden = max((rs.z - t_end) / hw, 0.0);
            let v = (core + halo) * gb.w * exp(-hidden * hidden);
            let ps = o + d * rs.y;
            var hs = ps.z;
            if (u.storm[6].w > 0.0) {
                hs = length(ps - u.storm[6].xyz) - u.storm[6].w;
            }
            if (hs > split_c) {
                above = max(above, v);
            } else {
                below = max(below, v);
            }
        }
    }
    return BoltGlow(u.storm[1].xyz * below, u.storm[1].xyz * above);
}

// ---- Weather (mirror weather.rs; only used with WEATHER) ----

const WEATHER_CELLS: u32 = 256u;

// Around a planet the weather works in the frame of the ground under the camera (mirrors
// WeatherFrame::to_local, dir_local, dir_world).
fn weather_local_on() -> bool {
    return PLANET && u.weather[11].w > 0.5;
}

fn weather_local(p: vec3<f32>) -> vec3<f32> {
    if (!weather_local_on()) {
        return p;
    }
    let q = p - u.weather[13].xyz;
    return vec3<f32>(dot(q, u.weather[10].xyz), dot(q, u.weather[11].xyz), dot(q, u.weather[12].xyz) + u.weather[10].w);
}

fn weather_dir(d: vec3<f32>) -> vec3<f32> {
    if (!weather_local_on()) {
        return d;
    }
    return vec3<f32>(dot(d, u.weather[10].xyz), dot(d, u.weather[11].xyz), dot(d, u.weather[12].xyz));
}

// The lattice of the particles, snow patches and rain rings (mirrors weather::Lattice).
fn weather_lat_dir(d: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(d, u.weather[14].xyz), dot(d, u.weather[15].xyz), dot(d, u.weather[16].xyz));
}

fn weather_lat_rel(p: vec3<f32>) -> vec3<f32> {
    return weather_lat_dir(p - u.weather[17].xyz);
}

fn weather_lat_world(v: vec3<f32>) -> vec3<f32> {
    return u.weather[14].xyz * v.x + u.weather[15].xyz * v.y + u.weather[16].xyz * v.z;
}

fn weather_cell(v: vec4<f32>) -> vec3<i32> {
    return vec3<i32>(bitcast<i32>(v.x), bitcast<i32>(v.y), bitcast<i32>(v.z));
}

// Mirrors render::value_noise_at: value noise at the cell `base` plus `q`.
fn value_noise_at(base: vec3<i32>, q: vec3<f32>) -> f32 {
    let i = floor(q);
    let f = q - i;
    let u_ = f * f * (3.0 - 2.0 * f);
    let x = base.x + i32(i.x);
    let y = base.y + i32(i.y);
    let z = base.z + i32(i.z);
    let x00 = mix(hash3(x, y, z), hash3(x + 1, y, z), u_.x);
    let x10 = mix(hash3(x, y + 1, z), hash3(x + 1, y + 1, z), u_.x);
    let x01 = mix(hash3(x, y, z + 1), hash3(x + 1, y, z + 1), u_.x);
    let x11 = mix(hash3(x, y + 1, z + 1), hash3(x + 1, y + 1, z + 1), u_.x);
    return mix(mix(x00, x10, u_.y), mix(x01, x11, u_.y), u_.z);
}
const WEATHER_RIPPLE_TILT: f32 = 0.5;

// Mirrors weather::particle: the particle of a grid cell counted from the camera's (w = 1) or
// none (w = 0).
fn weather_particle(c: vec3<i32>) -> vec4<f32> {
    let a = weather_cell(u.weather[18]) + c;
    if (hash3(a.x, a.y, a.z) >= u.weather[0].y) {
        return vec4<f32>(0.0);
    }
    let h1 = hash3(a.x + 7919, a.y, a.z);
    let h2 = hash3(a.x + 2 * 7919, a.y, a.z);
    let h3 = hash3(a.x + 3 * 7919, a.y, a.z);
    return vec4<f32>((vec3<f32>(c) + vec3<f32>(0.2) + 0.6 * vec3<f32>(h1, h2, h3)) * u.weather[0].w, 1.0);
}

// Mirrors weather::ray_segment: (distance, ray parameter).
fn weather_ray_segment(o: vec3<f32>, d: vec3<f32>, t_end: f32, a: vec3<f32>, b: vec3<f32>) -> vec2<f32> {
    let e = b - a;
    let w = o - a;
    let dd = dot(d, d);
    let de = dot(d, e);
    let ee = dot(e, e);
    let dw = dot(d, w);
    let ew = dot(e, w);
    let den = dd * ee - de * de;
    var s = clamp(-dw / max(dd, 1.0e-12), 0.0, t_end);
    if (den > 1.0e-12) {
        s = clamp((de * ew - ee * dw) / den, 0.0, t_end);
    }
    var uu = 0.0;
    if (ee > 1.0e-12) {
        uu = clamp((de * s + ew) / ee, 0.0, 1.0);
    }
    s = clamp((de * uu - dw) / max(dd, 1.0e-12), 0.0, t_end);
    uu = 0.0;
    if (ee > 1.0e-12) {
        uu = clamp((de * s + ew) / ee, 0.0, 1.0);
    }
    return vec2<f32>(length(o + d * s - (a + e * uu)), s);
}

// Mirrors weather::particles: rgb = light added, w = what passes (`o`, `dw` in scene
// coordinates).
fn weather_particles(o: vec3<f32>, dw: vec3<f32>, t_end: f32) -> vec4<f32> {
    var keep = 1.0;
    var add = vec3<f32>(0.0);
    let t_max = min(t_end, u.weather[2].w);
    if (u.weather[0].y <= 0.0 || t_max <= 0.0) {
        return vec4<f32>(add, keep);
    }
    let cell = u.weather[0].w;
    let radius = u.weather[0].z;
    let rain = u.weather[0].x < 1.5;
    let g = u.weather[19].xyz * cell + weather_lat_rel(o);
    let d = weather_lat_dir(dw);
    var c = vec3<i32>(floor(g / cell));
    let stp = vec3<i32>(sign(d));
    var tn = vec3<f32>(1.0e30);
    var dt = vec3<f32>(1.0e30);
    for (var k = 0; k < 3; k++) {
        if (abs(d[k]) >= 1.0e-12) {
            let edge = (f32(c[k]) + select(0.0, 1.0, d[k] > 0.0)) * cell;
            tn[k] = (edge - g[k]) / d[k];
            dt[k] = cell / abs(d[k]);
        }
    }
    var t = 0.0;
    let half = u.weather[1].xyz * (u.weather[1].w * 0.5);
    let pixel = u.cam_up.w;
    for (var i = 0u; i < WEATHER_CELLS; i++) {
        if (t > t_max || keep < 0.01) {
            break;
        }
        let pt = weather_particle(c);
        if (pt.w > 0.5) {
            let rs = weather_ray_segment(g, d, t_max, pt.xyz - half, pt.xyz + half);
            let w = max(radius, pixel * rs.y * 0.7);
            var cover = (radius / w) * (radius / w);
            if (rain) {
                cover = radius / w;
            }
            let near = smoothstep(radius * 20.0, radius * 60.0, rs.y);
            let a = min(cover * exp(-(rs.x / w) * (rs.x / w)) * u.weather[3].w * near, 1.0);
            if (a > 1.0e-4) {
                add += keep * a * u.weather[3].xyz;
                keep *= 1.0 - a;
            }
        }
        var k = 2;
        if (tn.x < tn.y) {
            if (tn.x < tn.z) {
                k = 0;
            }
        } else if (tn.y < tn.z) {
            k = 1;
        }
        t = tn[k];
        c[k] += stp[k];
        tn[k] += dt[k];
    }
    return vec4<f32>(add, keep);
}

// Mirrors weather::haze.
fn weather_haze(o: vec3<f32>, d: vec3<f32>, t_end: f32) -> vec4<f32> {
    let reach = u.weather[2].w;
    if (u.weather[4].x <= 0.0 || t_end <= reach) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let oz = o.z + u.weather[9].z;
    let top = u.weather[4].y;
    var t1 = t_end;
    if (d.z > 1.0e-9) {
        t1 = min(t1, max((top - oz) / d.z, 0.0));
    } else if (oz > top) {
        if (d.z >= -1.0e-9) {
            t1 = 0.0;
        }
    }
    var t0 = reach;
    if (d.z < -1.0e-9 && oz > top) {
        t0 = max(reach, (top - oz) / d.z);
    }
    let len = max(t1 - t0, 0.0);
    var keep = exp(-u.weather[4].x * len);
    if (len >= 1.0e29) {
        keep = 0.0;
    }
    return vec4<f32>(u.weather[5].xyz * (1.0 - keep), keep);
}

// Mirrors weather::mist_depth (CLOUD_OPEN-like 1e30: to infinity).
fn weather_mist_depth(o: vec3<f32>, d: vec3<f32>, t_end: f32) -> f32 {
    let rho = u.weather[6].x;
    if (rho <= 0.0) {
        return 0.0;
    }
    let h = u.weather[6].z;
    let e0 = min(-(o.z + u.weather[9].z - u.weather[6].y) / h, 60.0);
    let k = d.z / h;
    if (abs(k) < 1.0e-9) {
        if (t_end >= 1.0e29) {
            return 1.0e30;
        }
        return rho * exp(e0) * t_end;
    }
    if (t_end >= 1.0e29) {
        if (k > 0.0) {
            return rho * exp(e0) / k;
        }
        return 1.0e30;
    }
    let tail = min(-k * t_end, 60.0);
    return rho * exp(e0) * (1.0 - exp(tail)) / k;
}

// Mirrors weather::mist.
fn weather_mist(o: vec3<f32>, d: vec3<f32>, t_end: f32) -> vec4<f32> {
    let tau = weather_mist_depth(o, d, t_end);
    if (tau <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    var keep = exp(-tau);
    if (tau >= 1.0e29) {
        keep = 0.0;
    }
    return vec4<f32>(u.weather[7].xyz * (1.0 - keep), keep);
}

// Mirrors weather::snow.
fn weather_snow(p: vec3<f32>, n: vec3<f32>) -> f32 {
    let cover = u.weather[4].w;
    if (cover <= 0.0) {
        return 0.0;
    }
    let lo = 0.75 - 0.75 * u.weather[6].w;
    let tilt = smoothstep(lo, lo + 0.3, n.z);
    if (tilt <= 0.0) {
        return 0.0;
    }
    let s = 1.0 / max(u.weather[0].z * 400.0, 1.0e-6);
    let q = weather_lat_rel(p) * s + vec3<f32>(u.weather[14].w, u.weather[15].w, u.weather[16].w);
    let patch_n = value_noise_at(weather_cell(u.weather[20]), q);
    let c = smoothstep(0.0, 0.25, cover - 0.6 * (1.0 - patch_n));
    return clamp(tilt * c, 0.0, 1.0);
}

// Mirrors weather::ripples: (slope x, slope y, splash glint).
fn weather_ripples(p: vec3<f32>) -> vec3<f32> {
    let amount = u.weather[5].w;
    if (amount <= 0.0) {
        return vec3<f32>(0.0);
    }
    // In ring cells from the corner of the camera's cell (mirrors weather::ripples).
    let rc = u.weather[7].w;
    let q = weather_lat_rel(p) + vec3<f32>(u.weather[20].w, u.weather[17].w, 0.0) * rc;
    let bx = bitcast<i32>(u.weather[18].w);
    let by = bitcast<i32>(u.weather[19].w);
    let cx = i32(floor(q.x / rc));
    let cy = i32(floor(q.y / rc));
    var gx = 0.0;
    var gy = 0.0;
    var glint = 0.0;
    let life = 0.8;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let jx = cx + dx;
            let jy = cy + dy;
            let ix = bx + jx;
            let iy = by + jy;
            if (hash3(ix, iy, 0x0a1b) >= amount) {
                continue;
            }
            let cycle = u.weather[8].w / life + hash3(ix + 7919, iy, 0x0a1b);
            let kk = i32(floor(cycle));
            let age = (cycle - floor(cycle)) * life;
            let center = vec2<f32>((f32(jx) + 0.2 + 0.6 * hash3(ix + 104729, iy, kk)) * rc, (f32(jy) + 0.2 + 0.6 * hash3(ix + 2 * 104729, iy, kk)) * rc);
            let e = q.xy - center;
            let r = length(e);
            let ring = age / life * rc * 0.9;
            let width = rc * 0.06;
            let fade = (1.0 - age / life) * (1.0 - age / life);
            let x = (r - ring) / width;
            let slope = -2.0 * x * exp(-x * x) * fade * 0.6;
            if (r > 1.0e-9) {
                gx += slope * e.x / r;
                gy += slope * e.y / r;
            }
            if (age < 0.06 && r < rc * 0.08) {
                glint += (1.0 - age / 0.06) * (1.0 - r / (rc * 0.08));
            }
        }
    }
    return vec3<f32>(gx, gy, min(glint, 1.0));
}

// Mirrors clouds::shadow, for light 1 when the clouds shade it (u.cloud[4].w).
fn cloud_sun_shadow(p: vec3<f32>, l: vec3<f32>) -> f32 {
    if (u.cloud[4].w < 0.5) {
        return 1.0;
    }
    let sl = cloud_slab(p, l);
    if (sl.y <= sl.x) {
        return 1.0;
    }
    let vb = cloud_volume();
    let t1 = min(sl.y, sl.x + u.cloud[0].z);
    let dt = (t1 - sl.x) / f32(CLOUD_SHADOW_STEPS);
    let fp = cloud_footprint(p);
    var depth = 0.0;
    for (var i = 0u; i < CLOUD_SHADOW_STEPS; i++) {
        depth += cloud_density(vb, p + l * (sl.x + (f32(i) + 0.5) * dt), false, fp) * dt;
    }
    return exp(-depth * u.cloud[0].w);
}

fn background(d: vec3<f32>, sy: f32) -> vec3<f32> {
    if (u.bg_top.w < 0.5) {
        return u.bg_top.xyz;
    }
    if (u.bg_top.w > 2.5) {
        return sky_radiance(d, true);
    }
    if (u.bg_top.w > 1.5) {
        let s = pow(clamp((1.0 - sy) * 0.5, 0.0, 1.0), max(u.amb_up.w, 0.01));
        return mix(u.bg_top.xyz, u.bg_bottom.xyz, s);
    }
    var to = u.bg_top.xyz;
    var e = d.z;
    if (d.z < 0.0) {
        to = u.bg_bottom.xyz;
        e = -d.z;
    }
    let s = pow(clamp(e, 0.0, 1.0), 0.6);
    return mix(u.bg_horizon.xyz, to, s);
}

fn color_value(h: Hit, n: vec3<f32>, pos: vec3<f32>) -> f32 {
    let o = h.orbit;
    // A baked plant: its own color value.
    if ((COVER || FLOCKS) && o.pc > 0.0) {
        return o.pc;
    }
    let ms = mat_of(o.obj);
    let mode = ms.mode;
    // Objects: primitives by their pattern, fractals with their own bailout.
    var bail2 = u.march.z;
    if (o.obj > 0u) {
        let ob = objs[o.obj - 1u];
        if (ob.misc.w > 0.5) {
            // The nearest plant of a seabed, if it is nearer than the ground (mirrors
            // Shader::color_value).
            if (PLANTS && ob.misc.w < 1.5 && vols[(o.obj - 1u) * MODEL_HEADER] > 0u) {
                let q = obj_local(o.obj - 1u, pos);
                let kind = u32(ob.frac.x);
                var ground = 0.0;
                var ph = vec4<f32>(0.0);
                if (PLANET && kind == 12u) {
                    ground = max(planet_distance_near(ob.prim, ob.prim2, ob.prim3, ob.julia, pos, planet_footprint(pos, ob.inv0.w)), h.eps / ob.inv0.w);
                    ph = plant_de_planet(o.obj - 1u, ob.prim, ob.prim2, ob.prim3, ob.julia, ob.mat2.z, ob.comb.x, ground, plant_lod(pos, ob.inv0.w), plant_far(pos, ob.inv0.w));
                } else {
                    ground = max(prim_de(kind, ob.prim, ob.prim2, ob.prim3, ob.julia, q), h.eps / ob.inv0.w);
                    ph = plant_de(o.obj - 1u, kind, ob.prim, ob.prim2, ob.prim3, ob.julia, ob.mat2.z, q, ob.comb.x, ground, plant_lod(pos, ob.inv0.w), plant_far(pos, ob.inv0.w));
                }
                if (ph.x < ground) {
                    if (MESH_PLANTS && ph.z >= 2.0) {
                        return MESH_COLOR + ph.z - 2.0;
                    }
                    return PLANT_COLOR + 2.0 * f32((o.obj - 1u) * PLANT_SPECIES + u32(ph.y)) + ph.z + min(ph.w, PLANT_HEIGHT_MAX);
                }
            }
            if (ms.pattern == 5u && ob.misc.w < 1.5) {
                return seabed_color(ob.prim, ob.prim2, ob.prim3, obj_local(o.obj - 1u, pos), ms.psize);
            }
            if (ms.pattern == 6u && ob.misc.w < 1.5 && ob.frac.x == 11.0) {
                return landscape_color(ob.prim, ob.prim2, ob.prim3, ob.julia, obj_local(o.obj - 1u, pos), ms.psize);
            }
            if (PLANET && ms.pattern == 6u && ob.misc.w < 1.5 && ob.frac.x == 12.0) {
                let detail = planet_detail(ob.prim, planet_footprint(pos, ob.inv0.w));
                return planet_color(ob.prim, ob.prim2, ob.prim3, ob.julia, obj_local(o.obj - 1u, pos), ms.psize, detail);
            }
            return pattern_value(ms.pattern, ms.psize, obj_local(o.obj - 1u, pos));
        }
        bail2 = ob.misc.x;
    }
    if (mode == 0u) {
        let n_it = f32(o.n) + u.fog3.z * log(h.eps);
        if (o.escaped && o.r2 > 1.0) {
            let lb = log(sqrt(max(bail2, 4.0)));
            return n_it - log2(max((0.5 * log(o.r2)) / lb, 1.0e-10));
        }
        return n_it;
    }
    if (mode == 4u) {
        let n_it = f32(o.n) + u.fog3.z * log(h.eps);
        if (o.escaped && o.r2 > 1.0) {
            let lb = log(log(sqrt(max(bail2, 4.0))));
            let d = log(0.5 * log(o.r2));
            var dd = 0.6931471805599453;
            if (o.r2_old > 1.0) {
                dd = d - log(0.5 * log(o.r2_old));
            }
            return n_it + (lb - d) / max(dd, 1.0e-6);
        }
        return n_it;
    }
    if (mode == 1u) {
        return sqrt(max(o.trap, 0.0)) * 4.0;
    }
    if (mode == 2u) {
        return length(pos) * 4.0;
    }
    // Mirrors render::cpu::position_value.
    if (mode == 6u) {
        return length(pos - u.ccenter.xyz);
    }
    if (mode == 5u) {
        return dot(pos - u.ccenter.xyz, u.cdir.xyz);
    }
    if (mode == 7u) {
        return o.c2;
    }
    return n.z * 2.0 + 2.0;
}

struct Colors {
    base: vec3<f32>,
    spec: vec3<f32>,
    trans: f32,
    emis: f32,
}

// Colors of the material of object `obj` (mirrors Shader::gradient).
fn gradient(obj: u32, v_in: f32, dist: f32) -> Colors {
    // Plants (mirrors plants::decode_color): their own colors, the highlight of the
    // material's first color.
    var v = v_in;
    let mesh = MESH_PLANTS && v_in >= MESH_COLOR;
    let plant = (PLANTS || COVER) && v_in >= PLANT_COLOR && !mesh;
    // Flocks (mirrors FlockField::color): their own colors, the highlight of the material's
    // first color.
    let flock = FLOCKS && v_in >= FLOCK_COLOR && v_in < PLANT_COLOR;
    if (plant || flock || mesh) {
        v = 0.0;
    }
    let ms = mat_of(obj);
    var t = v * ms.scale + ms.offset + u.color2.z * (dist - u.color2.w);
    if (ms.rep) {
        t = t - floor(t);
    } else {
        t = clamp(t, 0.0, 1.0);
    }
    let x = t * 255.0;
    let i = min(u32(floor(x)), 254u) + ms.base;
    let f = x - f32(i - ms.base);
    let base = mix(lut[i].xyz, lut[i + 1u].xyz, f);
    var c: Colors;
    c.base = mix(lut[ms.base].xyz, base, ms.sat);
    c.spec = mix(lut[i + 256u].xyz, lut[i + 257u].xyz, f);
    c.trans = mix(lut[i + 256u].w, lut[i + 257u].w, f);
    c.emis = mix(lut[i].w, lut[i + 1u].w, f);
    // Glow bands at the exact gradient position (mirrors gradient::apply_bands).
    for (var k = 0u; k < MAX_BANDS; k++) {
        let e = LUT_BANDS + (ms.index * MAX_BANDS + k) * 2u;
        let b1 = lut[e + 1u];
        if (b1.w < 0.5) {
            break;
        }
        let b0 = lut[e];
        var d = abs(t - b0.x);
        if (ms.rep) {
            d = d - floor(d);
            d = min(d, 1.0 - d);
        }
        var w = 0.0;
        if (d < b0.y) {
            if (d <= b0.z) {
                w = 1.0;
            } else {
                let x = (b0.y - d) / (b0.y - b0.z);
                w = x * x * (3.0 - 2.0 * x);
            }
        }
        if (w > 0.0) {
            c.base = c.base + (b1.xyz - c.base) * w;
            c.emis = c.emis + (b0.w - c.emis) * w;
        }
    }
    if (plant) {
        let x = v_in - PLANT_COLOR;
        let k = u32(floor(x));
        let f = x - f32(k);
        let obj = k / 2u / PLANT_SPECIES;
        var blocks = 0u;
        if (obj >= COVER_BASE) {
            blocks = vols[vols[vols[31u] + 1u + obj - COVER_BASE] + 2u];
        } else {
            blocks = vols[obj * MODEL_HEADER + 1u];
        }
        let s = blocks + ((k / 2u) % PLANT_SPECIES) * PLANT_BLOCK + 12u + (k % 2u) * 6u;
        c.base = mix(vol_v3(s), vol_v3(s + 3u), f);
        c.trans = 0.0;
        c.emis = 0.0;
    }
    if (mesh) {
        // Mirrors plants::mesh_color.
        let code = u32(v_in - MESH_COLOR);
        c.base = srgb_decode3(vec3<f32>(f32((code >> 14u) & 127u), f32((code >> 7u) & 127u), f32(code & 127u)) / 127.0);
        c.spec = c.spec * MESH_SHINE;
        c.trans = 0.0;
        c.emis = 0.0;
    }
    if (flock) {
        let x = v_in - FLOCK_COLOR;
        let k = u32(floor(x));
        let fb = vols[vols[30u] + 1u + k / 2u];
        var col = vol_v3(fb + 12u);
        if (k % 2u == 1u) {
            col = vol_v3(fb + 15u);
        }
        c.base = col * (1.0 - vol_f(fb + 18u) * (x - f32(k)));
        c.trans = 0.0;
        c.emis = 0.0;
    }
    return c;
}

// Glow bands (renderer.rs bands_gpu): per material MAX_BANDS bands of 2 entries from LUT_BANDS.
const LUT_BANDS: u32 = 5644u;
const MAX_BANDS: u32 = 4u;

// Texture layers (mirrors rmb-core texture.rs). Per material m (0 main, k the k-th object's
// own) 4 layers of 11 entries in `lut` from LUT_LAYERS: [0] mapping (< 0: no more layers),
// space, blend, target; [1] scale, opacity, strength, mask contrast; [2] offset, image (-1:
// solid color); [3] color, mask (-1: none); [4..6] rotation rows, [4].w mask invert, [5].w
// texels per tile, [6].w the image's alpha multiplies the opacity; [7] mask kind, mask size,
// mask level, mask softness; [8] noise warp, mask direction (unit); [9] shine, roughness,
// glow, mix noise size; [10] mix weights (crevices, facing, edges, noise). Targets: 0 color,
// 1 bump, 2 emission, 3 specular, 4 roughness, 5 normal map, 6 material. Mask kinds: 0 image,
// 1 noise, 2 color value, 3 orbit trap, 4 height, 5 facing, 6 crevices, 7 edges, 8 aging mix.
const LUT_LAYERS: u32 = 5248u;

fn layer_base(m: u32, i: u32) -> u32 {
    return LUT_LAYERS + (m * 4u + i) * 11u;
}

// Raw probe values per layer (crevices, edges), from layer_probes.
struct Probes {
    c: vec4<f32>,
    e: vec4<f32>,
}

// Mirrors TextureLayer::probe_needs: (crevices, edges).
fn probe_needs(b: u32) -> vec2<bool> {
    let tgt = u32(lut[b].w);
    if (tgt == 1u || tgt == 5u) {
        return vec2<bool>(false, false);
    }
    let kind = u32(lut[b + 7u].x);
    if (kind == 8u) {
        return vec2<bool>(lut[b + 10u].x != 0.0, lut[b + 10u].z != 0.0);
    }
    return vec2<bool>(kind == 6u, kind == 7u);
}

// Mirrors texture::mask_noise.
fn mask_noise(q: vec3<f32>, warp: f32) -> f32 {
    var p = q;
    if (warp > 0.0) {
        let w = vec3<f32>(value_noise(p + vec3<f32>(5.2, 1.3, 2.8)), value_noise(p + vec3<f32>(1.7, 9.2, 4.1)), value_noise(p + vec3<f32>(8.3, 2.8, 6.5)));
        p = p + (w * 2.0 - 1.0) * warp;
    }
    let n = (value_noise(p) * 4.0 + value_noise(p * 2.03) * 2.0 + value_noise(p * 4.01)) / 7.0;
    return clamp((n - 0.5) * 2.2 + 0.5, 0.0, 1.0);
}

// Mirrors texture::procedural_mask: the procedural mask of layer `b` (1 for image masks) at
// `q` with normal `n` (layer space; zero: unknown), with the raw probe value.
fn procedural_mask(b: u32, q: vec3<f32>, n: vec3<f32>, value: f32, trap: f32, probe: vec2<f32>) -> f32 {
    let kind = u32(lut[b + 7u].x);
    if (kind == 0u) {
        return 1.0;
    }
    let s = max(abs(lut[b + 7u].y), 1.0e-9);
    let dir = lut[b + 8u].yzw;
    var r = probe.x;
    if (kind == 7u) {
        r = probe.y;
    } else if (kind == 8u) {
        // Each part from -1 to 1, weighed; 0.5 where the weighted parts balance.
        var facing = 0.0;
        if (length(n) > 1.0e-12) {
            facing = dot(n, dir) / length(n);
        }
        let ns = max(abs(lut[b + 9u].w), 1.0e-9);
        let noise = mask_noise(layer_rot(b, q) / ns + lut[b + 2u].xyz, lut[b + 8u].x);
        let parts = vec4<f32>(probe.x * 2.0 - 1.0, facing, probe.y * 2.0 - 1.0, noise * 2.0 - 1.0);
        let w = lut[b + 10u];
        let total = abs(w.x) + abs(w.y) + abs(w.z) + abs(w.w);
        r = 0.5;
        if (total >= 1.0e-9) {
            r = 0.5 + 0.5 * dot(w, parts) / total;
        }
    } else if (kind == 1u) {
        r = mask_noise(layer_rot(b, q) / s + lut[b + 2u].xyz, lut[b + 8u].x);
    } else if (kind == 2u) {
        let v = value / s;
        r = v - floor(v);
    } else if (kind == 3u) {
        r = clamp(sqrt(max(trap, 0.0)) / s, 0.0, 1.0);
    } else if (kind == 4u) {
        r = clamp(0.5 + dot(q, dir) / s, 0.0, 1.0);
    } else if (kind == 5u) {
        let len = length(n);
        r = 0.5;
        if (len > 1.0e-12) {
            r = 0.5 + 0.5 * dot(n, dir) / len;
        }
    }
    let w = lut[b + 7u].w * 0.5;
    let t = (1.0 + w) - lut[b + 7u].z * (1.0 + 2.0 * w);
    let level = lut[b + 7u].z;
    var m = 0.0;
    if (level <= 0.0 || level >= 1.0) {
        m = level;
    } else if (w < 1.0e-6) {
        m = select(0.0, 1.0, r > t);
    } else {
        let x = clamp((r - (t - w)) / (2.0 * w), 0.0, 1.0);
        m = x * x * (3.0 - 2.0 * x);
    }
    if (lut[b + 4u].w > 0.5) {
        m = 1.0 - m;
    }
    return m;
}

// Layer images are stored under the numbers 0xffffffef - index.
fn layer_map(idx: f32) -> i32 {
    if (idx < 0.0) {
        return -1;
    }
    return map_find_u(0xffffffefu - u32(round(idx)));
}

// Mirrors texture::bilinear.
fn map_bilinear(i: i32, pu: f32, pv: f32) -> vec3<f32> {
    return map_bilinear4(i, pu, pv).xyz;
}

// Mirrors texture::bilinear and texture::bilinear_alpha (alpha in w).
fn map_bilinear4(i: i32, pu: f32, pv: f32) -> vec4<f32> {
    let h0 = 1u + 4u * u32(i);
    let w = i32(maps[h0 + 1u]);
    let h = i32(maps[h0 + 2u]);
    let base = maps[h0 + 3u];
    let x = (pu - floor(pu)) * f32(w) - 0.5;
    let y = (pv - floor(pv)) * f32(h) - 0.5;
    let xf = floor(x);
    let yf = floor(y);
    let fx = x - xf;
    let fy = y - yf;
    var c: array<vec4<f32>, 4>;
    for (var k = 0; k < 4; k++) {
        let xx = (((i32(xf) + (k & 1)) % w) + w) % w;
        let yy = (((i32(yf) + (k >> 1u)) % h) + h) % h;
        let p = maps[base + u32(yy * w + xx)];
        c[k] = vec4<f32>(f32((p >> 16u) & 255u), f32((p >> 8u) & 255u), f32(p & 255u), f32(p >> 24u));
    }
    return mix(mix(c[0], c[1], fx), mix(c[2], c[3], fx), fy) / 255.0;
}

fn luminance(c: vec3<f32>) -> f32 {
    return 0.3 * c.x + 0.59 * c.y + 0.11 * c.z;
}

struct UvSets {
    a: vec3<f32>,
    b: vec3<f32>,
    c: vec3<f32>,
}

fn layer_rot(b: u32, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(lut[b + 4u].xyz, v), dot(lut[b + 5u].xyz, v), dot(lut[b + 6u].xyz, v));
}

// Mirrors texture::uv_sets: (u, v, weight) of up to three projections.
fn uv_sets(b: u32, q: vec3<f32>, n: vec3<f32>, value: f32, trap: f32) -> UvSets {
    let mapping = u32(lut[b].x);
    let s = lut[b + 1u].x;
    let o = lut[b + 2u].xyz;
    let d = layer_rot(b, q);
    let a = d * s + o;
    var r: UvSets;
    r.b = vec3<f32>(0.0);
    r.c = vec3<f32>(0.0);
    let tau = 6.283185307179586;
    if (mapping == 0u) {
        let rn = layer_rot(b, n);
        var w = rn * rn * rn * rn;
        let sum = w.x + w.y + w.z;
        if (sum > 1.0e-12) {
            w = w / sum;
        } else {
            w = vec3<f32>(1.0 / 3.0);
        }
        r.a = vec3<f32>(a.y, a.z, w.x);
        r.b = vec3<f32>(a.x, a.z, w.y);
        r.c = vec3<f32>(a.x, a.y, w.z);
    } else if (mapping == 1u) {
        r.a = vec3<f32>(a.x, a.y, 1.0);
    } else if (mapping == 2u) {
        r.a = vec3<f32>(a.x, a.z, 1.0);
    } else if (mapping == 3u) {
        r.a = vec3<f32>(a.y, a.z, 1.0);
    } else if (mapping == 4u) {
        let len = max(length(d), 1.0e-30);
        r.a = vec3<f32>(atan2(d.y, d.x) / tau * s + o.x, acos(clamp(d.z / len, -1.0, 1.0)) / 3.141592653589793 * s + o.y, 1.0);
    } else if (mapping == 5u) {
        r.a = vec3<f32>(atan2(d.y, d.x) / tau * s + o.x, d.z * s + o.y, 1.0);
    } else {
        r.a = vec3<f32>(value * s + o.x, sqrt(max(trap, 0.0)) * 4.0 * s + o.y, 1.0);
    }
    return r;
}

// Loops keep one call site of the lookups (smaller shaders compile faster).
fn sample_sets(i: i32, s: UvSets) -> vec4<f32> {
    var out = vec4<f32>(0.0);
    for (var k = 0u; k < 3u; k++) {
        var t = s.a;
        if (k == 1u) {
            t = s.b;
        } else if (k == 2u) {
            t = s.c;
        }
        if (t.z > 0.0) {
            out += map_bilinear4(i, t.x, t.y) * t.z;
        }
    }
    return out;
}

// Mirrors texture::layer_at: color (display values) and opacity.
fn layer_at(b: u32, s: UvSets) -> vec4<f32> {
    var c = lut[b + 3u].xyz;
    var a = lut[b + 1u].y;
    // Pass 0: the image, pass 1: the mask.
    for (var k = 0u; k < 2u; k++) {
        let img = layer_map(select(lut[b + 2u].w, lut[b + 3u].w, k == 1u));
        if (img < 0) {
            continue;
        }
        let v4 = sample_sets(img, s);
        let v = v4.xyz;
        if (k == 0u) {
            c = v;
            if (lut[b + 6u].w > 0.5) {
                a *= v4.w;
            }
        } else {
            var m = luminance(v);
            if (lut[b + 4u].w > 0.5) {
                m = 1.0 - m;
            }
            a *= clamp((m - 0.5) * lut[b + 1u].w + 0.5, 0.0, 1.0);
        }
    }
    return vec4<f32>(c, a);
}

// Mirrors texture::blend.
fn blend_mode(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch (mode) {
        case 1u: { return b * s; }
        case 2u: { return 1.0 - (1.0 - b) * (1.0 - s); }
        case 3u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b < vec3<f32>(0.5)); }
        case 4u: { return (1.0 - 2.0 * s) * b * b + 2.0 * s * b; }
        case 5u: { return b + s; }
        case 6u: { return max(b - s, vec3<f32>(0.0)); }
        case 7u: { return min(b, s); }
        case 8u: { return max(b, s); }
        case 9u: { return abs(b - s); }
        case 10u: { return max(s + (luminance(b) - luminance(s)), vec3<f32>(0.0)); }
        default: { return s; }
    }
}

// Duff et al. 2017 (mirrors texture::tangents).
fn tangent_a(n: vec3<f32>) -> vec3<f32> {
    let sg = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (sg + n.z);
    return vec3<f32>(1.0 + sg * n.x * n.x * a, sg * n.x * n.y * a, -sg * n.x);
}

fn tangent_b(n: vec3<f32>) -> vec3<f32> {
    let sg = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (sg + n.z);
    return vec3<f32>(n.x * n.y * a, sg + n.y * n.y * a, -n.y);
}

struct Layered {
    base: vec3<f32>,
    emis: f32,
    // Factor of the highlights; the roughness becomes rough * rough_keep + rough_add.
    spec: f32,
    rough_keep: f32,
    rough_add: f32,
    // The blur of reflections becomes gloss * gloss_keep + gloss_add (material layers).
    gloss_keep: f32,
    gloss_add: f32,
}

// Material index and object coordinates of a point on object `obj`, with normal `n`.
struct LayerSpace {
    m: u32,
    q: vec3<f32>,
    nq: vec3<f32>,
}

fn layer_space(obj: u32, pos: vec3<f32>, n: vec3<f32>) -> LayerSpace {
    var r: LayerSpace;
    r.m = 0u;
    r.q = pos;
    r.nq = n;
    if (obj > 0u) {
        let ob = objs[obj - 1u];
        r.m = u32(ob.pos.w);
        r.q = obj_local(obj - 1u, pos);
        r.nq = vec3<f32>(dot(ob.inv0.xyz, n), dot(ob.inv1.xyz, n), dot(ob.inv2.xyz, n));
    }
    return r;
}

// Mirrors Shader::apply_layers (color and emission; the bump is bump_layers): the texture
// layers of the material of object `obj` at `pos` with world normal `n` (zero: unknown).
fn apply_layers(obj: u32, pos: vec3<f32>, n: vec3<f32>, cv: f32, trap: f32, base: vec3<f32>, emis: f32, probe: Probes) -> Layered {
    var r: Layered;
    r.base = base;
    r.emis = emis;
    r.spec = 1.0;
    r.rough_keep = 1.0;
    r.rough_add = 0.0;
    r.gloss_keep = 1.0;
    r.gloss_add = 0.0;
    let ls = layer_space(obj, pos, n);
    let decode = u.bg_rot[1].w < 0.5;
    for (var i = 0u; i < 4u; i++) {
        let b = layer_base(ls.m, i);
        if (lut[b].x < 0.0) {
            break;
        }
        let tgt = u32(lut[b].w);
        if (tgt == 1u || tgt == 5u) {
            continue;
        }
        let world = lut[b].y > 0.5;
        let lq = select(ls.q, pos, world);
        let ln = select(ls.nq, n, world);
        var l = layer_at(b, uv_sets(b, lq, ln, cv, trap));
        l.w *= procedural_mask(b, lq, ln, cv, trap, vec2<f32>(probe.c[i], probe.e[i]));
        if (l.w <= 0.0) {
            continue;
        }
        if (tgt == 6u) {
            var mc = l.xyz;
            if (decode && lut[b + 2u].w >= 0.0) {
                mc = srgb_decode3(mc);
            }
            r.base = mix(r.base, blend_mode(u32(lut[b].z), r.base, mc), l.w);
            r.spec *= 1.0 + (lut[b + 9u].x - 1.0) * l.w;
            let rough = lut[b + 9u].y;
            r.rough_keep *= 1.0 - l.w;
            r.rough_add = r.rough_add * (1.0 - l.w) + rough * l.w;
            r.gloss_keep *= 1.0 - l.w;
            r.gloss_add = r.gloss_add * (1.0 - l.w) + rough * l.w;
            r.emis = r.emis * (1.0 - l.w) + lut[b + 9u].z * l.w;
            continue;
        }
        if (tgt == 2u) {
            r.emis += lut[b + 1u].z * luminance(l.xyz) * l.w;
            continue;
        }
        if (tgt == 3u) {
            r.spec *= 1.0 + (luminance(l.xyz) - 1.0) * l.w;
            continue;
        }
        if (tgt == 4u) {
            r.rough_keep *= 1.0 - l.w;
            r.rough_add = r.rough_add * (1.0 - l.w) + luminance(l.xyz) * l.w;
            continue;
        }
        var c = l.xyz;
        if (decode && lut[b + 2u].w >= 0.0) {
            c = srgb_decode3(c);
        }
        r.base = mix(r.base, blend_mode(u32(lut[b].z), r.base, c), l.w);
    }
    return r;
}

// Brightness of layer `b` at `q` (bump height).
fn layer_height(b: u32, q: vec3<f32>, n: vec3<f32>, cv: f32, trap: f32) -> f32 {
    return luminance(layer_at(b, uv_sets(b, q, n, cv, trap)).xyz);
}

// Mirrors texture::bump: the world normal `n` bent by the bump layers.
fn bump_layers(obj: u32, pos: vec3<f32>, n: vec3<f32>, cv: f32, trap: f32) -> vec3<f32> {
    let ls = layer_space(obj, pos, n);
    var nn = n;
    var bent = false;
    for (var i = 0u; i < 4u; i++) {
        let b = layer_base(ls.m, i);
        if (lut[b].x < 0.0) {
            break;
        }
        let tgt = u32(lut[b].w);
        if ((tgt != 1u && tgt != 5u) || u32(lut[b].x) == 6u) {
            continue;
        }
        let world = lut[b].y > 0.5;
        let lq = select(ls.q, pos, world);
        let ln = select(ls.nq, n, world);
        if (length(ln) < 0.5) {
            continue;
        }
        let a = layer_at(b, uv_sets(b, lq, ln, cv, trap)).w * procedural_mask(b, lq, ln, cv, trap, vec2<f32>(0.0));
        if (a <= 0.0) {
            continue;
        }
        let e = 1.0 / (max(abs(lut[b + 1u].x), 1.0e-9) * lut[b + 5u].w);
        let t1 = tangent_a(ln);
        let t2 = tangent_b(ln);
        if (tgt == 5u) {
            // Normal map (mirrors texture::bump): per projection the directions in which u and
            // v grow, the image's normal in that frame.
            let img = layer_map(lut[b + 2u].w);
            if (img < 0) {
                continue;
            }
            let s0 = uv_sets(b, lq, ln, cv, trap);
            let s1 = uv_sets(b, lq + t1 * e, ln, cv, trap);
            let s2 = uv_sets(b, lq + t2 * e, ln, cv, trap);
            var acc = vec3<f32>(0.0);
            for (var k = 0u; k < 3u; k++) {
                var t0 = s0.a;
                var ta = s1.a;
                var tb = s2.a;
                if (k == 1u) {
                    t0 = s0.b;
                    ta = s1.b;
                    tb = s2.b;
                } else if (k == 2u) {
                    t0 = s0.c;
                    ta = s1.c;
                    tb = s2.c;
                }
                if (t0.z <= 0.0) {
                    continue;
                }
                let tu = t1 * (ta.x - t0.x) + t2 * (tb.x - t0.x);
                let tv = t1 * (ta.y - t0.y) + t2 * (tb.y - t0.y);
                if (length(tu) < 1.0e-30 || length(tv) < 1.0e-30) {
                    continue;
                }
                let c = map_bilinear(img, t0.x, t0.y) * 2.0 - 1.0;
                acc += normalize((normalize(tu) * c.x - normalize(tv) * c.y) * lut[b + 1u].z + ln * max(c.z, 0.0)) * t0.z;
            }
            if (length(acc) < 1.0e-30) {
                continue;
            }
            var dn = (normalize(acc) - ln) * a;
            if (!world && obj > 0u) {
                let ob = objs[obj - 1u];
                dn = ob.inv0.xyz * dn.x + ob.inv1.xyz * dn.y + ob.inv2.xyz * dn.z;
            }
            nn = nn + dn;
            bent = true;
            continue;
        }
        // The four neighbours in one loop (one call site keeps the shader small).
        var g = vec2<f32>(0.0);
        for (var k = 0u; k < 4u; k++) {
            let dir = select(t1, t2, k >= 2u);
            let sg = select(1.0, -1.0, (k & 1u) == 1u);
            let hv = layer_height(b, lq + dir * (e * sg), ln, cv, trap) * sg * 0.5;
            if (k < 2u) {
                g.x += hv;
            } else {
                g.y += hv;
            }
        }
        var gw = (t1 * g.x + t2 * g.y) * (lut[b + 1u].z * a);
        if (!world && obj > 0u) {
            let ob = objs[obj - 1u];
            gw = ob.inv0.xyz * gw.x + ob.inv1.xyz * gw.y + ob.inv2.xyz * gw.z;
        }
        nn = nn - gw;
        bent = true;
    }
    if (!bent) {
        return n;
    }
    return normalize(nn);
}

// Mirrors Shader::emission_at: emitted radiance for an orbit at `pos`.
fn emission_at(ob: Orbit, pos: vec3<f32>, eps: f32, t: f32) -> vec3<f32> {
    if (u.interior.x > 0.5 && !ob.escaped && ob.obj == 0u) {
        return vec3<f32>(0.0);
    }
    var h: Hit;
    h.orbit = ob;
    h.eps = eps;
    h.t = t;
    let cv = color_value(h, vec3<f32>(0.0), pos);
    var c = gradient(ob.obj, cv, t);
    if (MODELS) {
        c.base = model_color(ob.obj, pos, c.base);
    }
    if (LAYERS) {
        let l = apply_layers(ob.obj, pos, vec3<f32>(0.0), cv, ob.trap, c.base, c.emis, Probes(vec4<f32>(0.0), vec4<f32>(0.0)));
        c.base = l.base;
        c.emis = l.emis;
    }
    if (c.emis > 0.0) {
        c.emis *= shimmer(pos);
    }
    return c.base * c.emis;
}

// Mirrors scene::GlowShape::shape: (share of the pixel that stays, light added).
fn glow_shape(shape: u32, u_: f32, r2_: f32, point: bool) -> vec2<f32> {
    let r2 = max(r2_, 1.0e-30);
    if (shape == 0u) {
        let q = (u_ + 0.0004) * 25.0;
        return vec2<f32>(1.0, (1.0 - u_) * 0.1 / (q * q) / r2);
    }
    if (shape == 1u) {
        return vec2<f32>(1.0, 0.05 * pow(max(1.0 - sqrt(u_), 0.0), 50.0) / r2 * select(1.0, 1.5, point));
    }
    if (shape == 2u) {
        let f = u_ * 1.05;
        if (f < 1.0) {
            let t = select(0.7, max(f - 0.95, 0.0) * 10.0, point);
            return vec2<f32>(t, 4e-3 * sqrt(1.05 - f * f) / r2 * select(0.7, 1.0, point));
        }
        if (point) {
            return vec2<f32>((f - 0.95) * 10.0, 17.8e-3 * (1.05 - f) / r2);
        }
        return vec2<f32>((f - 1.0) * 6.0 + 0.7, 12.5e-3 * (1.05 - f) / r2);
    }
    let u2 = u_ * u_;
    return vec2<f32>(u2 * u2, 7e-3 * (1.0 - u_) / r2);
}

struct LightSample {
    dir: vec3<f32>,
    atten: f32,
    dist: f32,
}

// Mirrors FrameLight::sample.
fn light_sample(i: u32, p: vec3<f32>, r: vec2<f32>) -> LightSample {
    let li = u.lights[i];
    var s: LightSample;
    let kind = u32(li.color.w + 0.5);
    if (kind == 0u) {
        s.dir = li.dir.xyz;
        s.atten = 1.0;
        s.dist = u.cam_fwd.w;
        return s;
    }
    var q = li.dir.xyz;
    if (kind == 3u) {
        q = q + li.shape1.xyz * (2.0 * r.x - 1.0) + li.shape2.xyz * (2.0 * r.y - 1.0);
    } else if (kind == 4u) {
        q = q + (li.shape0.xyz - q) * r.x;
    }
    let v = q - p;
    let d2 = max(dot(v, v), 1.0e-30);
    s.dist = sqrt(d2);
    s.dir = v / s.dist;
    s.atten = 1.0 / d2;
    if (kind == 2u) {
        let x = clamp((-dot(s.dir, li.shape0.xyz) - li.shape0.w) / max(li.shape1.x - li.shape0.w, 1.0e-9), 0.0, 1.0);
        s.atten *= x * x * (3.0 - 2.0 * x);
    } else if (kind == 3u) {
        s.atten *= max(-dot(s.dir, li.shape0.xyz), 0.0);
    }
    return s;
}

// Mirrors render::nearest_on_segment.
fn nearest_on_segment(a: vec3<f32>, b: vec3<f32>, o: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let e = b - a;
    let w = a - o;
    let ee = dot(e, e);
    let ed = dot(e, d);
    let den = ee - ed * ed;
    var s = 0.5;
    if (abs(den) >= 1.0e-12 * max(ee, 1.0e-30)) {
        s = clamp((ed * dot(w, d) - dot(w, e)) / den, 0.0, 1.0);
    }
    return a + e * s;
}

// Mirrors render::light_glow; applies the glow of light `i` to `c`.
fn light_glow(i: u32, o: vec3<f32>, d: vec3<f32>, hit: bool, hit_t: f32, fog_col: vec3<f32>, c: vec3<f32>) -> vec3<f32> {
    let li = u.lights[i];
    let r2 = li.glow.y;
    let point = li.color.w > 0.5;
    let kind = u32(li.color.w + 0.5);
    // Area lights: the glowing rectangle (front side) covers what is behind.
    if (kind == 3u) {
        let n = li.shape0.xyz;
        let den = dot(d, n);
        if (den >= 0.0) {
            return c;
        }
        let t = dot(li.dir.xyz - o, n) / den;
        if (t <= 0.0 || (hit && hit_t < t)) {
            return c;
        }
        let q = o + d * t - li.dir.xyz;
        let su = li.shape1.xyz;
        let sv = li.shape2.xyz;
        if (abs(dot(q, su) / max(dot(su, su), 1.0e-30)) > 1.0 || abs(dot(q, sv) / max(dot(sv, sv), 1.0e-30)) > 1.0) {
            return c;
        }
        let fl = max(fog_amount(t), 0.0);
        return fog_col * fl + li.glow_col.xyz * (1.0 - fl);
    }
    var lp = li.dir.xyz;
    if (kind == 4u) {
        lp = nearest_on_segment(li.dir.xyz, li.shape0.xyz, o, d);
    }
    var u_ = 0.0;
    var t_light = u.cam_fwd.w;
    if (point) {
        let v = lp - o;
        let along = dot(v, d);
        if (along < 0.0) {
            return c;
        }
        let w = v - d * along;
        let d2 = dot(w, w);
        if (d2 >= r2) {
            return c;
        }
        if (hit && hit_t < along - sqrt(r2 - d2)) {
            return c;
        }
        u_ = d2 / r2;
        t_light = along;
    } else {
        if (hit) {
            return c;
        }
        let a = max(1.0 - dot(li.dir.xyz, d), 0.0);
        if (a >= r2) {
            return c;
        }
        u_ = a / r2;
    }
    let s = glow_shape(u32(li.glow.x) - 1u, u_, r2, point);
    let fl = fog_amount(t_light);
    let flux = s.y * (1.0 - fl * 0.9);
    var keep = 1.0;
    if (li.glow.z < 0.5) {
        keep = clamp(s.x, 0.0, 1.0);
    }
    return c * keep + fog_col * max(fl, 0.0) * (1.0 - keep) + li.glow_col.xyz * flux;
}

// Mirrors scene::Fog::amount.
// The fog distance in 0..end where the clamped fog amount reaches `goal` (Fog::distance_for).
fn fog_distance_for(goal: f32, end: f32) -> f32 {
    if (u.fog2.x < 0.5) {
        return clamp(-log(max(1.0 - goal, 1.0e-30)) / max(u.fog.w, 1.0e-30), 0.0, end);
    }
    var lo = 0.0;
    var hi = end;
    for (var i = 0; i < 24; i++) {
        let mid = 0.5 * (lo + hi);
        if (clamp(fog_amount(mid), 0.0, 1.0) < goal) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (lo + hi);
}

// How fast the clamped fog amount grows at distance `t` (Fog::density_at).
fn fog_density_at(t: f32) -> f32 {
    if (u.fog2.x < 0.5) {
        return u.fog.w * exp(-u.fog.w * t);
    }
    let h = 1.0e-3 * max(u.cam_fwd.w - u.scales.w, 1.0e-9);
    let lo = max(t - h, 0.0);
    return (clamp(fog_amount(t + h), 0.0, 1.0) - clamp(fog_amount(lo), 0.0, 1.0)) / (t + h - lo);
}

// Henyey-Greenstein phase of the light scattering (Fog::scatter_phase).
fn scatter_phase(cos_t: f32) -> f32 {
    return hg_phase(u.fog4.y, cos_t);
}

// Mirrors scene::hg_phase.
fn hg_phase(g_: f32, cos_t: f32) -> f32 {
    let g = clamp(g_, -0.95, 0.95);
    return (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * cos_t, 1.0e-12), 1.5);
}

// Density of the air of the volumetric light at `x` (mirrors VolumetricFrame::density).
fn vol_density(x: vec3<f32>) -> f32 {
    let dust = u.vol[0].w;
    if (dust <= 0.0) {
        return 1.0;
    }
    let q = (x + u.origin.xyz) / u.vol[1].x;
    let n = (value_noise(q) * 2.0 + value_noise(q * 2.13)) / 3.0;
    return max(1.0 + dust * (4.0 * n - 2.0), 0.0);
}

// One point of the volumetric light along the ray part (mirrors render::volumetric_point):
// distance, weight. `kind` 0: evenly spaced, else equiangular around `c`.
fn vol_point(kind: u32, c: vec3<f32>, start: vec3<f32>, d: vec3<f32>, end: f32, uu: f32) -> vec2<f32> {
    if (kind == 0u) {
        return vec2<f32>(uu * end, end);
    }
    let delta = dot(c - start, d);
    let dist = max(length(c - start - d * delta), 1.0e-6 * end);
    let ta = atan(-delta / dist);
    let tb = atan((end - delta) / dist);
    let s = delta + dist * tan(ta + uu * (tb - ta));
    let pdf = dist / (max(tb - ta, 1.0e-12) * (dist * dist + (s - delta) * (s - delta)));
    return vec2<f32>(clamp(s, 0.0, end), 1.0 / pdf);
}

fn fog_amount(t: f32) -> f32 {
    if (u.fog2.x < 0.5) {
        return 1.0 - exp(-u.fog.w * t);
    }
    if (u.fog2.y == 0.0) {
        return 0.0;
    }
    let near = u.scales.w;
    let x = clamp((t - near) / max(u.cam_fwd.w - near, 1.0e-30), 0.0, 1.0);
    let c = max(u.fog2.w, 0.0);
    var v = x;
    if (c >= 1.0e-6) {
        v = (sqrt(1.0 + c * x) - 1.0) / (sqrt(1.0 + c) - 1.0);
    }
    var f = min(u.fog2.y * (v - u.fog2.z), 1.0);
    if (u.fog3.x > 0.5 && f > 0.0) {
        f = f * f;
    }
    return f;
}

// Mirrors MediumFrame::depth: depth below the water medium's surface (world units, negative
// above), the open sea's height without the shore waves.
fn water_depth(p: vec3<f32>) -> f32 {
    let j = MEDIUM_OBJ;
    let q = obj_local(j, p);
    return (water_height(objs[j].prim, objs[j].prim2, objs[j].prim3, q.x, q.y, 1.0e30) - q.z) * objs[j].size.z;
}

// Mirrors Shader::water_light: share of light i (toward ldir, dist away) reaching a point
// `depth` below the surface.
fn water_light(i: u32, depth: f32, ldir: vec3<f32>, dist: f32) -> vec3<f32> {
    if ((u32(u.wmed[1].w) & (1u << i)) != 0u) {
        return exp(-u.wmed[0].xyz * dist);
    }
    let c = dot(ldir, u.wmed[3].xyz);
    if (c <= 0.0) {
        return vec3<f32>(0.0);
    }
    let through = 1.0 - fresnel_exact(c, 1.0 / max(u.wmed[0].w, 1.0));
    return through * exp(-u.wmed[1].xyz * depth / c);
}

// Mirrors Shader::water_far: far away the waves are smaller than a pixel, the surface turns
// into the mean plane. Sets the normal; returns the offsets of the shading point (xyz of the
// first) beyond the crests and of the refraction start beyond the troughs.
var<private> far_down: vec3<f32>;
fn water_far(pos: vec3<f32>, n: ptr<function, vec3<f32>>, d: vec3<f32>, eps: f32, below: bool) -> vec3<f32> {
    far_down = vec3<f32>(0.0);
    let j = MEDIUM_OBJ;
    let up_w = u.wmed[3].xyz;
    let len = max(objs[j].prim.y, 1.0e-6) * objs[j].size.x;
    let foot = eps / max(abs(dot(d, up_w)), 1.0e-3);
    let x = clamp((foot / len - 0.1) / 0.9, 0.0, 1.0);
    let w = x * x * (3.0 - 2.0 * x);
    if (w <= 0.0) {
        return vec3<f32>(0.0);
    }
    let sign = select(1.0, -1.0, below);
    let side = up_w * sign;
    let amp = abs(objs[j].prim.x) * objs[j].size.z;
    let z = obj_local(j, pos).z * objs[j].size.z * sign;
    *n = normalize(*n + (side - *n) * w);
    far_down = side * (-max(amp + z, 0.0) * w);
    return side * (max(amp - z, 0.0) * w);
}

// Mirrors compose::refract_dir (zero vector at total internal reflection).
fn refract_dir(i: vec3<f32>, n: vec3<f32>, eta: f32) -> vec3<f32> {
    let ci = -dot(i, n);
    let k = 1.0 - eta * eta * (1.0 - ci * ci);
    if (k <= 0.0) {
        return vec3<f32>(0.0);
    }
    return normalize(i * eta + n * (eta * ci - sqrt(k)));
}

// Mirrors compose::CAUSTIC_MAX.
const CAUSTIC_MAX: f32 = 6.0;

// Mirrors compose::water_caustic: brightness of the light the waves focus at the local point
// q (light toward the local direction l), ten heights from one loop.
fn water_caustic(j: u32, q: vec3<f32>, l: vec3<f32>, jx: f32, jy: f32, shaft: f32) -> f32 {
    let strength = u.wmed[4].x * select(1.0, RAYS_CONTRAST, shaft > 0.0);
    if (l.z <= 0.0 || strength <= 0.0) {
        return 1.0;
    }
    let e = u.wmed[4].y;
    let i = -l;
    let eta = 1.0 / max(u.wmed[0].w, 1.0);
    let t0 = refract_dir(i, vec3<f32>(0.0, 0.0, 1.0), eta);
    if (t0.z == 0.0) {
        return 1.0;
    }
    var hs: array<f32, 10>;
    var sx = 0.0;
    var sy = 0.0;
    var depth = 0.0;
    for (var k = 0u; k < 10u; k++) {
        var x = q.x;
        var y = q.y;
        if (k > 0u) {
            let c = (k - 1u) / 3u;
            let n = (k - 1u) % 3u;
            x = sx + select(0.0, e, c == 1u) + select(0.0, e, n == 1u);
            y = sy + select(0.0, e, c == 2u) + select(0.0, e, n == 2u);
        }
        hs[k] = water_height(objs[j].prim, objs[j].prim2, objs[j].prim3, x, y, 1.0e30);
        if (k == 0u) {
            depth = hs[0] - q.z;
            if (depth <= 0.0) {
                return 1.0;
            }
            sx = q.x - t0.x * depth / -t0.z + jx * e;
            sy = q.y - t0.y * depth / -t0.z + jy * e;
        }
    }
    var floor_z = q.z;
    if (shaft > 0.0) {
        floor_z = hs[1] - shaft;
    }
    var land: array<vec2<f32>, 3>;
    for (var c = 0u; c < 3u; c++) {
        let x = sx + select(0.0, e, c == 1u);
        let y = sy + select(0.0, e, c == 2u);
        let h0 = hs[1u + 3u * c];
        let n = normalize(vec3<f32>(-(hs[2u + 3u * c] - h0) / e, -(hs[3u + 3u * c] - h0) / e, 1.0));
        let t = refract_dir(i, n, eta);
        if (t.z == 0.0) {
            return 1.0;
        }
        let kk = max(h0 - floor_z, 0.0) / max(-t.z, 1.0e-6);
        land[c] = vec2<f32>(x + t.x * kk, y + t.y * kk);
    }
    let det = ((land[1].x - land[0].x) * (land[2].y - land[0].y) - (land[1].y - land[0].y) * (land[2].x - land[0].x)) / (e * e);
    let bright = min(1.0 / max(abs(det), 1.0e-6), CAUSTIC_MAX);
    let fade = exp(-depth / (4.0 * max(objs[j].prim.y, 1.0e-6)));
    return max(1.0 + (bright - 1.0) * strength * fade, 0.0);
}

// Mirrors MediumFrame::caustic: the caustic at world point p for light toward ldir.
fn caustic_at(p: vec3<f32>, ldir: vec3<f32>, jx: f32, jy: f32, shaft: f32) -> f32 {
    let j = MEDIUM_OBJ;
    let l = vec3<f32>(dot(objs[j].inv0.xyz, ldir), dot(objs[j].inv1.xyz, ldir), dot(objs[j].inv2.xyz, ldir));
    return water_caustic(j, obj_local(j, p), l, jx, jy, shaft * objs[j].prim.y);
}

// Mirrors cpu::RAYS_SHAFT, cpu::RAYS_CONTRAST.
const RAYS_SHAFT: f32 = 0.5;
const RAYS_CONTRAST: f32 = 2.5;

// Mirrors cpu::RAYS_FORWARD.
const RAYS_FORWARD: f32 = 0.6;

// Mirrors cpu::water_ray_distance: x the distance, y the weight (0: none).
fn water_ray_distance(end: f32, ut: f32) -> vec2<f32> {
    let k = (u.wmed[0].x + u.wmed[0].y + u.wmed[0].z) / 3.0;
    let norm = 1.0 - exp(-k * end);
    if (k <= 0.0 || norm <= 1.0e-9) {
        return vec2<f32>(0.0);
    }
    let s = -log(1.0 - ut * norm) / k;
    return vec2<f32>(s, norm / (k * exp(-k * s)));
}

// Mirrors Shader::water_ray_tint: the light rays at x, s along the ray part in the water.
fn water_ray_tint(i: u32, x: vec3<f32>, s: f32, ldir: vec3<f32>, max_l: f32, d: vec3<f32>) -> vec3<f32> {
    let depth = water_depth(x);
    if (depth <= 0.0) {
        return vec3<f32>(0.0);
    }
    let through = water_light(i, depth, ldir, max_l);
    if (max(through.x, max(through.y, through.z)) <= 0.0) {
        return vec3<f32>(0.0);
    }
    var caustic = 1.0;
    if ((u32(u.wmed[1].w) & (1u << i)) == 0u) {
        caustic = caustic_at(x, ldir, 0.0, 0.0, RAYS_SHAFT);
    }
    let g = RAYS_FORWARD;
    let phase = (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * dot(ldir, d), 1.0e-12), 1.5);
    return phase * u.wmed[4].z * u.wmed[4].w * caustic * through * exp(-u.wmed[0].xyz * s);
}

// Mirrors cpu::DROP_CELLS.
const DROP_CELLS: u32 = 64u;

// Mirrors cpu::water_drop: x distance (negative: none), yzw the sphere's center (moving
// frame); the radius comes back through drop_radius.
var<private> drop_radius: f32;

// Mirrors Plumes::density: how much of the bubbles a plume holds at p (water frame).
fn plume_density(p: vec3<f32>) -> f32 {
    let w = u.wmed[8].w;
    var best = 3.0e38;
    let n = i32(u.wmed[9].x);
    let sp = u.wmed[8].z;
    let ci = i32(floor(p.x / sp));
    let cj = i32(floor(p.y / sp));
    // The source objects first, then the random vents of the 3 x 3 cells around.
    for (var k = 0; k < n + 9; k++) {
        var v = vec2<f32>(0.0);
        var seed = 0.0;
        if (k < n) {
            let e = u.wmed[10 + k / 2];
            v = select(e.zw, e.xy, k % 2 == 0);
            seed = f32(k) * 0.37;
        } else {
            if (sp <= 0.0) {
                break;
            }
            let i = ci + (k - n) % 3 - 1;
            let j = cj + (k - n) / 3 - 1;
            if (hash3(i, j, 81) >= 0.6) {
                continue;
            }
            v = vec2<f32>((f32(i) + 0.15 + 0.7 * hash3(i, j, 82)) * sp, (f32(j) + 0.15 + 0.7 * hash3(i, j, 83)) * sp);
            seed = hash3(i, j, 84);
        }
        let ph = seed * 6.283185307179586;
        let ax = v.x + w * 0.6 * sin(p.z / (w * 9.0) + ph);
        let ay = v.y + w * 0.6 * cos(p.z / (w * 7.0) + ph * 1.7);
        best = min(best, (p.x - ax) * (p.x - ax) + (p.y - ay) * (p.y - ay));
    }
    return exp(-best / (w * w));
}

// Mirrors cpu::plume_cell_hit: the nearest bubble of the 2 x 2 x 2 sub-cells of a plume
// cell (t < 0: none; radius in drop_radius).
fn plume_cell_hit(g: vec4<f32>, cell: vec3<i32>, p0: vec3<f32>, d: vec3<f32>, len: f32) -> vec4<f32> {
    let c = g.x;
    let s = c * 0.5;
    let rise = u.wmed[7].x;
    let mid = (vec3<f32>(cell) + 0.5) * c;
    if (plume_density(mid + vec3<f32>(0.0, 0.0, rise)) * g.y < 0.02) {
        return vec4<f32>(-1.0);
    }
    var best = vec4<f32>(-1.0);
    var best_r = 0.0;
    for (var k = 0; k < 8; k++) {
        let sub = cell * 2 + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        let x = (vec3<f32>(sub) + 0.5) * s;
        if (hash3(sub.x + 89, sub.y, sub.z) >= g.y * plume_density(x + vec3<f32>(0.0, 0.0, rise))) {
            continue;
        }
        let r = min(g.z + (g.w - g.z) * hash3(sub.x + 977 + 89, sub.y, sub.z), s * 0.25);
        let ph = rise / s * 6.283185307179586 + hash3(sub.x + 977 * 5 + 89, sub.y, sub.z) * 6.283185307179586;
        let room = s * 0.44 - r;
        let ctr = vec3<f32>(
            x.x + (hash3(sub.x + 977 * 2 + 89, sub.y, sub.z) * 2.0 - 1.0) * room + 0.06 * s * sin(ph),
            x.y + (hash3(sub.x + 977 * 3 + 89, sub.y, sub.z) * 2.0 - 1.0) * room + 0.06 * s * cos(ph),
            x.z + (hash3(sub.x + 977 * 4 + 89, sub.y, sub.z) * 2.0 - 1.0) * (room + 0.06 * s),
        );
        let oc = p0 - ctr;
        let b = dot(oc, d);
        let q = oc - d * b;
        let disc = r * r - dot(q, q);
        if (disc > 0.0) {
            let t = -b - sqrt(disc);
            if (t > 0.0 && t < len && (best.x < 0.0 || t < best.x)) {
                best = vec4<f32>(t, ctr);
                best_r = r;
            }
        }
    }
    drop_radius = best_r;
    return best;
}

fn water_drop(g: vec4<f32>, kind: i32, p0: vec3<f32>, d: vec3<f32>, len: f32) -> vec4<f32> {
    if (g.y <= 0.0 || g.x <= 0.0) {
        return vec4<f32>(-1.0);
    }
    let c = g.x;
    var cell = vec3<i32>(floor(p0 / c));
    var tmax = vec3<f32>(3.0e38);
    var tdelta = vec3<f32>(3.0e38);
    var step = vec3<i32>(0);
    for (var k = 0; k < 3; k++) {
        if (d[k] > 0.0) {
            step[k] = 1;
            tmax[k] = (f32(cell[k] + 1) * c - p0[k]) / d[k];
            tdelta[k] = c / d[k];
        } else if (d[k] < 0.0) {
            step[k] = -1;
            tmax[k] = (f32(cell[k]) * c - p0[k]) / d[k];
            tdelta[k] = -c / d[k];
        }
    }
    let salt = 41 + 12 * kind;
    for (var n = 0u; n < DROP_CELLS; n++) {
        if (kind == 0 && u.wmed[8].y > 0.5) {
            let hit = plume_cell_hit(g, cell, p0, d, len);
            if (hit.x >= 0.0) {
                return hit;
            }
        } else if (hash3(cell.x + salt, cell.y, cell.z) < g.y) {
            let r = g.z + (g.w - g.z) * hash3(cell.x + 977 + salt, cell.y, cell.z);
            let ph = select(u.wmed[7].x, u.wmed[7].y, kind == 1) / c * 6.283185307179586 + hash3(cell.x + 977 * 5 + salt, cell.y, cell.z) * 6.283185307179586;
            let ctr = vec3<f32>(
                (f32(cell.x) + 0.5 + (hash3(cell.x + 977 * 2 + salt, cell.y, cell.z) - 0.5) * 0.4 + 0.06 * sin(ph)) * c,
                (f32(cell.y) + 0.5 + (hash3(cell.x + 977 * 3 + salt, cell.y, cell.z) - 0.5) * 0.4 + 0.06 * cos(ph)) * c,
                (f32(cell.z) + 0.5 + (hash3(cell.x + 977 * 4 + salt, cell.y, cell.z) - 0.5) * 0.4) * c,
            );
            let oc = p0 - ctr;
            let b = dot(oc, d);
            let q = oc - d * b;
            let disc = r * r - dot(q, q);
            if (disc > 0.0) {
                let t = -b - sqrt(disc);
                if (t > 0.0 && t < len) {
                    drop_radius = r;
                    return vec4<f32>(t, ctr);
                }
            }
        }
        var ax = 2;
        if (tmax.x < tmax.y) {
            if (tmax.x < tmax.z) {
                ax = 0;
            }
        } else if (tmax.y < tmax.z) {
            ax = 1;
        }
        if (tmax[ax] > len) {
            break;
        }
        cell[ax] += step[ax];
        tmax[ax] += tdelta[ax];
    }
    return vec4<f32>(-1.0);
}

// Mirrors Shader::water_drops: bubbles and particles in front of what a ray part in the
// water sees, the farther one first.
fn water_drops(a: vec3<f32>, d: vec3<f32>, len: f32, c_in: vec3<f32>) -> vec3<f32> {
    var c = c_in;
    var t_hit = vec2<f32>(-1.0);
    var n_hit: array<vec3<f32>, 2>;
    // The grids sit in the water's own frame (turned and moved, not scaled).
    let ob = objs[MEDIUM_OBJ];
    let ra = a - ob.pos.xyz;
    let la = vec3<f32>(dot(ob.inv0.xyz, ra), dot(ob.inv1.xyz, ra), dot(ob.inv2.xyz, ra));
    let ld = vec3<f32>(dot(ob.inv0.xyz, d), dot(ob.inv1.xyz, d), dot(ob.inv2.xyz, d));
    for (var k = 0; k < 2; k++) {
        let rise = select(u.wmed[7].x, u.wmed[7].y, k == 1);
        let p0 = la - vec3<f32>(0.0, 0.0, rise);
        let hit = water_drop(u.wmed[5 + k], k, p0, ld, len);
        if (hit.x >= 0.0 && water_depth(a + d * hit.x) > 0.0) {
            t_hit[k] = hit.x;
            let nl = (p0 + ld * hit.x - hit.yzw) / drop_radius;
            n_hit[k] = ob.inv0.xyz * nl.x + ob.inv1.xyz * nl.y + ob.inv2.xyz * nl.z;
        }
    }
    var first = 0;
    if (t_hit.x >= 0.0 && t_hit.y >= 0.0 && t_hit.y > t_hit.x) {
        first = 1;
    }
    for (var o = 0; o < 2; o++) {
        let k = select(1 - first, first, o == 0);
        let t = t_hit[k];
        if (t < 0.0) {
            continue;
        }
        let n = n_hit[k];
        let x = a + d * t;
        let depth = max(water_depth(x), 0.0);
        let amb = water_top(x) * exp(-u.wmed[1].xyz * depth);
        var col = vec3<f32>(0.0);
        var alpha = 0.7;
        if (k == 0) {
            let r = d - n * (2.0 * dot(d, n));
            alpha = fresnel_exact(-dot(d, n), u.wmed[9].z);
            col = amb * (0.3 + 0.7 * max(dot(r, u.wmed[3].xyz), 0.0));
            for (var i = 0u; i < u.size.w; i++) {
                let ls = light_sample(i, x, vec2<f32>(0.5));
                let glint = pow(max(dot(r, ls.dir), 0.0), 64.0) * 4.0 * ls.atten;
                if (glint > 0.0) {
                    col += u.lights[i].color.xyz * glint * water_light(i, depth, ls.dir, ls.dist);
                }
            }
        } else {
            col = amb * (0.6 * (0.6 + 0.4 * max(dot(n, u.wmed[3].xyz), 0.0)));
        }
        let keep = alpha * exp(-u.wmed[0].xyz * t);
        c = c * (1.0 - keep) + keep * col;
    }
    return c;
}

// Mirrors Shader::water_top: light from above that lights the water at its surface.
fn water_top(a: vec3<f32>) -> vec3<f32> {
    var top = (u.sky.xyz + env_irradiance(u.wmed[3].xyz)) * u.ao.w;
    for (var i = 0u; i < u.size.w; i++) {
        let ls = light_sample(i, a, vec2<f32>(0.5));
        top += u.lights[i].color.xyz * (max(dot(ls.dir, u.wmed[3].xyz), 0.0) * ls.atten);
    }
    return top;
}

// Mirrors Shader::medium_path: the share of light that gets through a ray part in the water
// from `a` along `d`, `len` long (xyz of the first), and the light the water adds.
struct MediumPath {
    keep: vec3<f32>,
    add: vec3<f32>,
}

fn medium_path(a: vec3<f32>, d: vec3<f32>, len: f32) -> MediumPath {
    let d0 = max(water_depth(a), 0.0);
    let g = -dot(d, u.wmed[3].xyz);
    let top = water_top(a);
    var reach = len;
    if (g < 0.0) {
        reach = min(len, d0 / -g);
    }
    var r: MediumPath;
    for (var k = 0; k < 3; k++) {
        let e = u.wmed[0][k];
        let f = u.wmed[1][k];
        r.keep[k] = exp(-e * len);
        let rate = e + f * g;
        let x = rate * reach;
        var integ = reach * exp(-f * d0);
        if (abs(x) >= 1.0e-6) {
            integ = (exp(-f * d0) - exp(-(f * d0 + x))) / rate;
        }
        r.add[k] = e * u.wmed[2][k] * top[k] * integ;
    }
    return r;
}

// Mirrors cpu.rs Traced / Surface.
struct Traced {
    c: vec3<f32>,
    albedo: vec3<f32>,
    // Light the surface and the emissive halos give off (EXR emission pass).
    emission: vec3<f32>,
    normal: vec3<f32>,
    hit: bool,
    pos: vec3<f32>,
    hit_pos: vec3<f32>,
    eps: f32,
    n: vec3<f32>,
    dir: vec3<f32>,
    t: f32,
    spec: vec3<f32>,
    base: vec3<f32>,
    trans: f32,
    fog: f32,
    // The surface's own reflection (water); negative: the material's reflection amount.
    mirror: f32,
    // Share passing through the surface of the water medium, and whether this is that surface.
    see: f32,
    medium: bool,
    // Blur of reflections and refractions at this point (gloss, changed by material layers).
    gloss: f32,
}

// Foam on water crests and the sharpness of water highlights (mirror render::cpu).
const WATER_FOAM: vec3<f32> = vec3<f32>(0.85, 0.88, 0.9);
const WATER_SHININESS: f32 = 400.0;

// Mirrors Shader::trace: one ray from `o` along `d` (distances `t0`..`max_t`; fog, glow and
// visible lights measured from `t_base`; `inside`: inside glass; `glass`: light amount that
// scales the diffuse light down by the transparency).
// Mirrors scene::RenderMode::PathTraced (fast navigation previews are shaded classically).
fn path_on() -> bool {
    return u.path.x > 0.5 && u.dof.w < 0.5;
}

// Mirrors Shader::environment: the light of the surroundings for path tracing.
// Mirrors sky_env::lookup: bilinear in a w × h equirectangular map from LUT index `off`.
fn env_lookup(off: u32, w: u32, h: u32, d: vec3<f32>) -> vec3<f32> {
    var uu = atan2(d.y, d.x) / (2.0 * SKY_PI);
    uu = uu - floor(uu);
    let vv = (0.5 * SKY_PI - asin(clamp(d.z, -1.0, 1.0))) / SKY_PI;
    let x = uu * f32(w) - 0.5;
    let y = clamp(vv * f32(h) - 0.5, 0.0, f32(h) - 1.0);
    let x0 = floor(x);
    let y0 = floor(y);
    let tx = x - x0;
    let ty = y - y0;
    let wi = i32(w);
    let xa = u32(((i32(x0) % wi) + wi) % wi);
    let xb = u32(((i32(x0) + 1) % wi + wi) % wi);
    let ya = u32(clamp(i32(y0), 0, i32(h) - 1));
    let yb = u32(clamp(i32(y0) + 1, 0, i32(h) - 1));
    let a = mix(lut[off + ya * w + xa].xyz, lut[off + ya * w + xb].xyz, tx);
    let b = mix(lut[off + yb * w + xa].xyz, lut[off + yb * w + xb].xyz, tx);
    return mix(a, b, ty);
}

// The sky's environment: ambient light for a normal (mirrors sky_env::irradiance), 0 off.
fn env_irradiance(n: vec3<f32>) -> vec3<f32> {
    if (u.env[0].x < 0.5) {
        return vec3<f32>(0.0);
    }
    return env_lookup(u32(u.env[0].z), 16u, 8u, n);
}

fn environment(d: vec3<f32>) -> vec3<f32> {
    var a = mix(u.ground.xyz, u.sky.xyz, dot(d, u.amb_up.xyz) * 0.5 + 0.5);
    // Bounces see the sky's radiance (mirrors Shader::environment).
    if (u.env[0].x > 0.5) {
        a += env_lookup(u32(u.env[0].y), 64u, 32u, d);
    }
    if (u.bg2.z > 0.5 && u.bg_rot[0].w > 0.5) {
        a = background_ambient(d);
    }
    var e = a * u.ao.w;
    if (LIGHT_MAPS) {
        e += light_maps_radiance(d);
    }
    return e;
}

// Mirrors render::cpu::path_specular_share.
fn path_specular_share(amount: f32, spec: vec3<f32>, trans: f32, glass: f32) -> f32 {
    if (amount <= 0.0) {
        return 0.0;
    }
    let s = amount * (spec.x + spec.y + spec.z) / 3.0;
    var g = 0.0;
    if (glass > 0.0) {
        g = trans * glass;
    }
    return clamp(max(s, g), 0.0, 0.9);
}

fn trace(o: vec3<f32>, d: vec3<f32>, t0: f32, max_t: f32, t_base: f32, sx: f32, sy: f32, inside: bool, glass: f32, env: bool, water: bool, leave: bool) -> Traced {
    var tr: Traced;
    tr.hit = false;
    tr.mirror = -1.0;
    tr.see = 0.0;
    tr.medium = false;
    tr.gloss = 0.0;
    // Glow and steam (mirrors Shader::trace): pick a point near the glowing surfaces, a random
    // ray from it finds the emitted light of the surface it came from.
    let steam_on = u.emis.z > 0.0 || u.emis2.y > 0.0;
    pick_w = 0.0;
    pick_seed = 0u;
    if (steam_on) {
        pick_seed = u32(rnd() * 16777216.0);
    }
    pick_on = steam_on;
    // Fractal haze along the ray (not inside glass).
    let hz = u.haze.x > 0.0 && !inside;
    haze_on = hz;
    haze_light = vec3<f32>(0.0);
    haze_keep = 1.0;
    // Water spray along rays in the air (mirrors Shader::trace).
    let sp = SPRAY && !inside && !water;
    spray_on = sp;
    spray_light = vec3<f32>(0.0);
    spray_sun = vec3<f32>(0.0);
    spray_tw = 0.0;
    spray_w = 0.0;
    spray_keep = 1.0;
    spray_last = vec3<f32>(-1.0, 0.0, 0.0);
    if (sp) {
        spray_jitter = rnd();
    }
    leave_steps = select(0u, LEAVE_STEPS, leave);
    var h = march_ray(o, d, t0, max_t, u.band.z, true, t_base <= 0.0 && !inside);
    // Grazing rays over the open sea meet its mean plane (mirrors Shader::sea_hit).
    if (WATER && !h.hit && !inside && !water && u.env[1].w > 0.5) {
        let n = u.env[2].xyz;
        let hh = dot(o - u.env[1].xyz, n);
        let den = dot(d, n);
        if (hh > 0.0 && den < -1.0e-9) {
            let t = hh / -den;
            if (t > t0) {
                h.hit = true;
                h.t = t;
                h.eps = eps_at(t);
                var ob: Orbit;
                ob.de = 0.0;
                ob.n = 0u;
                ob.r2 = 0.0;
                ob.r2_old = 0.0;
                ob.trap = 0.0;
                ob.c2 = 0.0;
                ob.escaped = false;
                ob.obj = u32(u.env[2].w + 0.5);
                ob.shore = 1.0e6;
                ob.pc = 0.0;
                h.orbit = ob;
                h.steps = 0u;
            }
        }
    }
    leave_steps = 0u;
    pick_on = false;
    haze_on = false;
    spray_on = false;
    if (steam_on) {
        let u1 = rnd();
        let u2 = rnd();
        if (pick_w > 0.0) {
            let hh = pick_rs * 0.05;
            var g = vec3<f32>(0.0);
            for (var k = 0u; k < 4u; k++) {
                g += STEAM_TETRA[k] * de_at(pick_pos + STEAM_TETRA[k] * hh, eps_at(pick_t) * 0.5);
            }
            var n = -d;
            if (length(g) > 0.0) {
                n = -normalize(g);
            }
            let dir = cosine_dir(n, u1, u2);
            let sh = march_ray(pick_pos, dir, 0.0, 8.0 * pick_rs, 64u, false, false);
            if (sh.hit) {
                var f = pick_w;
                if (pick_fall) {
                    f *= exp(-sh.t / pick_rs);
                }
                h.halo += emission_at(sh.orbit, pick_pos + dir * sh.t, sh.eps, pick_t + sh.t) * f;
            }
        }
    }
    let glow_dist = t_base + select(max_t, h.t, h.hit);
    let glow = u.glow.w * max(h.glow_steps - u.glow3.x - u.fog4.z * glow_dist, 0.0) / f32(max(u.band.z, 1u));
    var glow_mix = 0.0;
    if (u.glow2.w > 0.0) {
        glow_mix = min(h.glow_steps / u.glow2.w, 1.0);
    }
    let grad = background(d, sy);
    var bg = grad;
    if (env) {
        bg = environment(d);
    } else if (u.bg_rot[0].w > 0.5) {
        bg = background_image(d, sx, sy);
    }
    var fog_col = u.fog.xyz;
    if (u.fog3.y > 0.5) {
        // The sky's fog is its air without the sun disk and stars (mirrors cpu.rs).
        fog_col = select(grad, sky_radiance(d, false), u.bg_top.w > 2.5);
    }
    var c: vec3<f32>;
    tr.normal = vec3<f32>(0.0);
    if (!h.hit) {
        var f = 0.0;
        if (!inside && !water) {
            f = fog_amount(u.cam_fwd.w);
        }
        // In the water no background.
        if (water) {
            bg = vec3<f32>(0.0);
        }
        var cover = 1.0;
        if (u.bg2.w > 0.5 && u.bg_rot[0].w > 0.5) {
            cover = 0.0;
        }
        c = bg * (1.0 - max(f, 0.0) * cover) + fog_col * max(f, 0.0);
        tr.albedo = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        let pos = o + d * h.t;
        let nr = surface_normal_rough(pos, h.eps, h.t);
        // Mandelbulb3D's color on iteration: the colors from another point of the orbit.
        if (COLOR_ON_IT && h.orbit.obj == 0u) {
            h.orbit = color_orbit(pos, h.orbit);
        }
        var n = nr.xyz;
        if (dot(n, d) > 0.0) {
            n = -n;
        }
        var far_up = vec3<f32>(0.0);
        far_down = vec3<f32>(0.0);
        if (MEDIUM && h.orbit.obj == MEDIUM_OBJ + 1u) {
            far_up = water_far(pos, &n, d, h.eps, water);
        }
        // Roughness dulls the highlights and softens the diffuse curves.
        var rr = nr.w * u.blend.w;
        let cv = color_value(h, n, pos);
        var cols = gradient(h.orbit.obj, cv, h.t);
        // 3D models: their colors, specular and bump maps, normal maps, emission.
        var n_model = n;
        var model_emis = vec3<f32>(0.0);
        if (MODELS) {
            let ms = model_surface(h.orbit.obj, pos, cols.base, n);
            cols.base = ms.base;
            cols.spec *= ms.spec;
            n_model = ms.n;
            model_emis = ms.emis;
        }
        // Interior colors where the orbit did not escape (mirrors Shader::interior_colors).
        if (u.interior.x > 0.5 && !h.orbit.escaped && h.orbit.obj == 0u) {
            var v = clamp(h.orbit.r2 / max(u.march.z, 1.0e-30), 0.0, 1.0);
            if (u.scales.z > 0.5) {
                v = color_value(h, n, pos) / (u.frac.z + 1.0);
            }
            var t = v * u.interior.y + u.interior.z + u.color2.z * (h.t - u.color2.w);
            if (u.color.w > 0.5) {
                t = t - floor(t);
            } else {
                t = clamp(t, 0.0, 1.0);
            }
            let x = t * 255.0;
            let i = min(u32(floor(x)), 254u);
            let f = x - f32(i);
            cols.base = mix(lut[640u + i].xyz, lut[641u + i].xyz, f);
            cols.spec = mix(lut[896u + i].xyz, lut[897u + i].xyz, f);
            cols.trans = 0.0;
            cols.emis = 0.0;
        }
        var gloss = clamp(u.gloss.x, 0.0, 1.0);
        if (LAYERS) {
            var probe = Probes(vec4<f32>(0.0), vec4<f32>(0.0));
            if (MASK_PROBES) {
                probe = layer_probes(h.orbit.obj, pos, n);
            }
            let lay = apply_layers(h.orbit.obj, pos, n_model, cv, h.orbit.trap, cols.base, cols.emis, probe);
            cols.base = lay.base;
            cols.emis = lay.emis;
            cols.spec *= lay.spec;
            rr = rr * lay.rough_keep + lay.rough_add;
            // Material layers change the blur of reflections.
            gloss = clamp(u.gloss.x * lay.gloss_keep + lay.gloss_add, 0.0, 1.0);
        }
        var spec_rough = 1.0 + min(2.0 * rr, 1.0) * (4.0 / max(u.sky.w, 1.0) - 1.0);
        var n_bump = n_model;
        if (BUMP) {
            n_bump = bump_layers(h.orbit.obj, pos, n_model, cv, h.orbit.trap);
        }
        if (u.cmap0.x > 0.5 && h.orbit.obj == 0u) {
            cols.base = map_color(h, pos, n, cv, cols.base, rr);
            cols.emis += map_lum * u.shim.w;
        }
        // Shimmer: the emitted light flickers over the surface (mirrors Shader::trace).
        if (cols.emis > 0.0) {
            cols.emis *= shimmer(pos);
        }
        // Water: foam on the crests, and its own (Fresnel) reflection.
        var mirror = -1.0;
        var see = 0.0;
        var medium = false;
        if (WATER && h.orbit.obj > 0u && is_water(h.orbit.obj - 1u)) {
            let j = h.orbit.obj - 1u;
            let look = water_look(objs[j].prim, objs[j].prim2, objs[j].prim3, objs[j].julia, obj_local(j, pos), h.orbit.shore);
            if (MEDIUM && j == MEDIUM_OBJ) {
                // See-through: only the foam has a color of its own; the body is the medium.
                var r = water_fresnel(-dot(d, n), objs[j].prim2.w);
                if (water) {
                    r = fresnel_exact(-dot(d, n), u.wmed[0].w);
                }
                cols.base = WATER_FOAM;
                mirror = r * (1.0 - look.y);
                see = (1.0 - r) * (1.0 - look.y);
                medium = true;
                // The medium's surface is no glass.
                cols.trans = 0.0;
            } else {
                let lifted = cols.base * (0.55 + 0.9 * look.x);
                cols.base = lifted + (WATER_FOAM - lifted) * look.y;
                mirror = water_fresnel(-dot(d, n), objs[j].prim2.w) * (1.0 - look.y);
            }
        }
        // Weather: wet and snow-covered surfaces, rain rings on the water (mirrors
        // Shader::weather_surface).
        if (WEATHER) {
            let wn = weather_dir(n);
            if (mirror >= 0.0) {
                let rp = weather_ripples(pos);
                n_bump = normalize(n_bump - weather_lat_world(vec3<f32>(rp.x, rp.y, 0.0)) * WEATHER_RIPPLE_TILT);
            } else {
                let wet = u.weather[4].z * smoothstep(-0.3, 0.5, wn.z);
                var glint = 0.0;
                if (wet > 0.3) {
                    glint = weather_ripples(pos).z * wet;
                }
                let snow = weather_snow(pos, wn);
                cols.base = cols.base * (1.0 - 0.45 * wet) * (1.0 - snow) + u.weather[8].xyz * snow;
                cols.spec *= (1.0 + 1.5 * wet) * (1.0 - 0.8 * snow);
                let dull = 4.0 / max(u.sky.w, 1.0);
                spec_rough = spec_rough + (1.0 - spec_rough) * wet * 0.7;
                spec_rough = spec_rough + (dull - spec_rough) * snow;
                cols.emis = cols.emis * (1.0 - snow) + glint * 3.0;
            }
        }
        // Lit windows (night scenes; mirrors Shader::trace): not on water, plants or flocks.
        var on_planet = false;
        if (PLANET && h.orbit.obj > 0u) {
            let ob = objs[h.orbit.obj - 1u];
            on_planet = ob.frac.x == 12.0 && ob.misc.w < 1.5;
            // On a planet: city lights on its night side (mirrors Shader::trace).
            if (WINDOWS && on_planet && mirror < 0.0) {
                let sun_up = dot(normalize(pos - u.planet[0].xyz), u.planet[4].xyz);
                model_emis += planet_city_light(ob.prim, ob.prim2, ob.prim3, ob.julia, obj_local(h.orbit.obj - 1u, pos), planet_footprint(pos, ob.inv0.w), sun_up);
            }
        }
        if (WINDOWS && !on_planet && mirror < 0.0 && h.orbit.pc == 0.0 && (h.orbit.obj == 0u || u.night[18].y > 0.5)) {
            model_emis += window_light(pos, n, h.eps);
        }
        // Thin film: interference colors on highlights and reflections (not on water).
        if (u.film.x > 0.0 && mirror < 0.0) {
            cols.spec *= film_tint(pos, dot(d, n_bump));
        }
        let base = cols.base;
        let p = pos + n * (h.eps * select(1.5, 4.0, inside_now())) + far_up;
        // Path tracing: the bounces bring the ambient and emitted light.
        var aol = vec4<f32>(1.0, 0.0, 0.0, 0.0);
        if (!path_on()) {
            aol = ambient_occlusion(p, n, h.t);
        }
        let ao = aol.x;
        let n_geo = n;
        // Lighting uses the bumped normal.
        n = n_bump;
        // Around a planet the sky is above the local ground.
        var amb_axis = u.amb_up.xyz;
        if (PLANET && u.planet[0].w > 0.0) {
            amb_axis = normalize(p - u.planet[0].xyz);
        }
        let hemi = dot(n, amb_axis) * 0.5 + 0.5;
        // The sky's environment from the direction of the normal (mirrors Shader::trace).
        var amb = mix(u.ground.xyz, u.sky.xyz, hemi) + env_irradiance(n);
        if (u.bg2.z > 0.5 && u.bg_rot[0].w > 0.5) {
            let fi = clamp(fog_amount(u.cam_fwd.w), 0.0, 1.0);
            var keep = 1.0 - fi;
            if (u.bg2.w > 0.5) {
                keep = 1.0;
            }
            amb = background_ambient(n) * keep + fog_col * fi;
        }
        var ambient = u.ao.w;
        if (path_on()) {
            ambient = 0.0;
        }
        // A planet's night side gets only its night light.
        if (PLANET) {
            ambient *= planet_daylight(p);
        }
        // Under the water: less light from above with depth, red first.
        var wet_depth = 0.0;
        if (MEDIUM) {
            wet_depth = water_depth(p);
        }
        var amb_keep = vec3<f32>(1.0);
        if (wet_depth > 0.0) {
            amb_keep = exp(-u.wmed[1].xyz * wet_depth);
        }
        var diffuse = amb * ambient * ao * amb_keep + aol.yzw;
        // Light maps (path tracing: the bounces see the images instead).
        if (LIGHT_MAPS && !path_on()) {
            diffuse += light_maps_light(n, ao) * amb_keep;
        }
        // Translucency: light through the solid to back-lit points (mirrors Shader::trace).
        let translucent = TRANSLUCENT && !inside_now();
        let tint = u.transl_col.xyz * u.transl.x;
        var spec = vec3<f32>(0.0);
        var shin = u.sky.w;
        // Water glints: a far sharper sun highlight than the scene's shininess.
        if (mirror >= 0.0) {
            shin = max(shin, WATER_SHININESS);
        }
        for (var i = 0u; i < u.size.w; i++) {
            let li = u.lights[i];
            // Direction, falloff and shadow length (mirrors FrameLight::sample); area and line
            // lights at a random point of the light.
            var r = vec2<f32>(0.5);
            if (li.color.w > 2.5) {
                let r1 = rnd();
                let r2 = rnd();
                r = vec2<f32>(r1, r2);
            }
            let ls = light_sample(i, p, r);
            if (ls.atten <= 0.0) {
                continue;
            }
            let ldir = ls.dir;
            let atten = ls.atten;
            let max_l = ls.dist;
            let ndl = dot(n, ldir);
            let back = clamp(-dot(n_geo, ldir) / 0.2, 0.0, 1.0);
            if (translucent && back > 0.0) {
                // Diffuse light from the back side plus a lobe toward the viewer.
                let fwd = max(dot(-d, -(ldir + n * 0.3)), 0.0);
                let fwd2 = fwd * fwd;
                diffuse += li.color.xyz * (atten * back * (max(-ndl, 0.0) + 2.0 * fwd2 * fwd2) * light_through(pos, ldir)) * tint;
            }
            let curve = u32(li.opts.z);
            var df = max(ndl, 0.0);
            if (curve == 1u) {
                df = df * df;
            } else if (curve == 2u) {
                df = ndl * 0.5 + 0.5;
            } else if (curve == 3u) {
                df = (ndl * 0.5 + 0.5) * (ndl * 0.5 + 0.5);
            }
            if (rr > 0.0) {
                df += (rough_diffuse(curve, ndl) - df) * rr;
            }
            // Back faces: only wrapping curves reach them, and not through shadows.
            if (df <= 0.0 || (ndl <= 0.0 && li.opts.x > 0.5)) {
                continue;
            }
            var sh = vec3<f32>(1.0);
            if (li.opts.x > 0.5 && u.dof.w < 0.5) {
                sh = soft_shadow(p, ldir, h.eps, li.opts.y, max_l, h.t);
            }
            if (CLOUDS && i == 0u) {
                sh *= cloud_sun_shadow(p, ldir);
            }
            // A planet's sun shines through its air.
            if (PLANET && f32(i) == u.planet[4].w) {
                sh *= planet_sun_transmittance(p);
            }
            if (wet_depth > 0.0) {
                var caustic = 1.0;
                if (u.wmed[4].x > 0.0) {
                    let jx = rnd() - 0.5;
                    let jy = rnd() - 0.5;
                    if ((u32(u.wmed[1].w) & (1u << i)) == 0u) {
                        caustic = caustic_at(p, ldir, jx, jy, 0.0);
                    }
                }
                sh *= water_light(i, wet_depth, ldir, max_l) * caustic;
            }
            if (max(sh.x, max(sh.y, sh.z)) <= 0.0) {
                continue;
            }
            let w = atten * (1.0 - li.opts.w * (1.0 - ao));
            let hv = normalize(ldir - d);
            var s = 0.0;
            if (ndl > 0.0) {
                s = pow(max(dot(n, hv), 0.0), shin) * li.dir.w * u.ground.w * (shin + 8.0) / 25.0 * spec_rough;
            }
            diffuse += li.color.xyz * df * w * sh;
            spec += li.color.xyz * s * w * sh;
        }
        // What the reflection takes (water) and what passes into or out of the water medium
        // does not reach the surface color.
        let keep = max(1.0 - cols.trans * glass, 0.0) * max(1.0 - max(mirror, 0.0) - see, 0.0);
        // Emissive colors shine by themselves.
        let lit = base * (diffuse * keep + cols.emis) + spec * cols.spec + model_emis;
        var f = 0.0;
        if (!inside && !water) {
            f = fog_amount(h.t - t_base);
        }
        c = lit * (1.0 - f) + fog_col * max(f, 0.0);
        tr.albedo = clamp(base * (1.0 - f) + fog_col * max(f, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
        tr.emission = (base * cols.emis + model_emis) * (1.0 - f);
        tr.normal = n;
        tr.hit = true;
        tr.pos = p;
        tr.hit_pos = pos + far_down;
        tr.eps = h.eps;
        tr.base = base;
        tr.trans = cols.trans;
        tr.n = n;
        tr.dir = d;
        tr.t = h.t;
        tr.spec = cols.spec;
        tr.gloss = gloss;
        tr.fog = f;
        tr.mirror = mirror;
        tr.see = see;
        tr.medium = medium;
    }
    // Glow and steam of the emissive colors the ray passed (strengths included).
    c += h.halo;
    tr.emission += h.halo;
    // In the water: faded by the way through it, plus the water's own light (mirrors
    // Shader::trace).
    let in_medium = MEDIUM && water;
    if (in_medium) {
        var len = u.cam_fwd.w;
        if (h.hit) {
            len = h.t - t_base;
        }
        let mp = medium_path(o + d * t_base, d, len);
        c = c * mp.keep + mp.add;
        tr.emission *= mp.keep;
        tr.albedo = tr.albedo * mp.keep + (1.0 - mp.keep) * clamp(u.wmed[2].xyz, vec3<f32>(0.0), vec3<f32>(1.0));
        c = water_drops(o + d * t_base, d, len, c);
    }
    // Light scattered by the fog, or in the water the light rays, through one shadow call
    // (mirrors Shader::trace).
    var scatter_on = !inside && u.fog4.x > 0.0;
    if (water) {
        scatter_on = in_medium && u.wmed[4].z > 0.0;
    }
    // Two passes around the one shadow call: the fog's scattered light, then the shadow of
    // the spray's light from its mean distance (Shader::spray_shadow; no random numbers).
    var spray_sh = vec3<f32>(1.0);
    let spray_pass = sp && spray_w > 0.0 && u.spray[1].w >= 0.0;
    // Then the volumetric light: one pass per point along camera rays in the open air
    // (mirrors Shader::trace; its random numbers are drawn in the first of these passes).
    let vol_on = VOLUMETRIC && t_base <= 0.0 && !inside && !water && u.vol[1].y > 0.5;
    var vol_n = 0u;
    if (vol_on) {
        vol_n = u32(u.vol[0].x + 0.5);
    }
    var vol_i = 0u;
    var vol_jit = 0.0;
    var vol_r = vec2<f32>(0.5);
    var vol_end = 0.0;
    var vol_kind = 0u;
    var vol_center = vec3<f32>(0.0);
    var vol_scale = 0.0;
    for (var part = 0u; part < 2u + vol_n; part++) {
        var go = false;
        var i = 0u;
        var x = vec3<f32>(0.0);
        var tt = 0.0;
        var r = vec2<f32>(0.5);
        var w = 0.0;
        var tint = vec3<f32>(0.0);
        if (part == 0u) {
            if (scatter_on && u.size.w > 0u) {
                let ut = rnd();
                let ul = rnd();
                r = vec2<f32>(rnd(), rnd());
                let far = u.cam_fwd.w;
                var end = far;
                if (h.hit) {
                    end = h.t - t_base;
                }
                i = min(u32(ul * f32(u.size.w)), u.size.w - 1u);
                let li = u.lights[i];
                let kind = u32(li.color.w + 0.5);
                let start = o + d * t_base;
                var ok = false;
                var s = 0.0;
                var amount = 0.0;
                if (in_medium) {
                    let wr = water_ray_distance(end, ut);
                    ok = wr.y > 0.0;
                    s = wr.x;
                    amount = wr.y;
                } else {
                    let fa = clamp(fog_amount(0.0), 0.0, 1.0);
                    let fb = clamp(fog_amount(end), 0.0, 1.0);
                    ok = fb - fa > 1.0e-6;
                    if (ok && kind != 0u) {
                        // Equiangular sampling around the light.
                        var center = li.dir.xyz;
                        if (kind == 4u) {
                            center = center + (li.shape0.xyz - center) * 0.5;
                        }
                        let delta = dot(center - start, d);
                        let dist = max(length(center - start - d * delta), 1.0e-6 * end);
                        let ta = atan(-delta / dist);
                        let tb = atan((end - delta) / dist);
                        s = delta + dist * tan(ta + ut * (tb - ta));
                        let pdf = dist / (max(tb - ta, 1.0e-12) * (dist * dist + (s - delta) * (s - delta)));
                        amount = fog_density_at(s) / pdf;
                        s = clamp(s, 0.0, end);
                    } else if (ok) {
                        s = fog_distance_for(fa + ut * (fb - fa), end);
                        amount = fb - fa;
                    }
                }
                if (ok) {
                    x = start + d * s;
                    tt = t_base + s;
                    if (kind < 3u) {
                        r = vec2<f32>(0.5);
                    }
                    let ls = light_sample(i, x, r);
                    tint = vec3<f32>(scatter_phase(dot(ls.dir, d)) * u.fog4.x);
                    if (in_medium) {
                        tint = water_ray_tint(i, x, s, ls.dir, ls.dist, d);
                    }
                    w = ls.atten * amount * f32(u.size.w);
                    go = ls.atten > 0.0 && max(tint.x, max(tint.y, tint.z)) > 0.0;
                }
            }
        } else if (part == 1u) {
            if (spray_pass) {
                i = u32(u.spray[1].w);
                tt = spray_tw / spray_w;
                x = o + d * tt;
                go = true;
            }
        } else {
            let start = o + d * t_base;
            if (part == 2u) {
                let ul = rnd();
                vol_jit = rnd();
                vol_r = vec2<f32>(rnd(), rnd());
                // The light: the k-th one with volumetric light.
                let cnt = u32(u.vol[1].y + 0.5);
                let k = min(u32(ul * f32(cnt)), cnt - 1u);
                var seen = 0u;
                for (var j = 0u; j < u.size.w; j++) {
                    if (u.lights[j].glow.w > 0.0) {
                        if (seen == k) {
                            vol_i = j;
                            break;
                        }
                        seen++;
                    }
                }
                let vl = u.lights[vol_i];
                vol_kind = u32(vl.color.w + 0.5);
                if (vol_kind < 3u) {
                    vol_r = vec2<f32>(0.5);
                }
                vol_center = vl.dir.xyz;
                if (vol_kind == 4u) {
                    vol_center = vol_center + (vl.shape0.xyz - vol_center) * 0.5;
                }
                vol_end = u.vol[0].y;
                if (h.hit) {
                    vol_end = min(h.t - t_base, u.vol[0].y);
                }
                vol_scale = vl.glow.w * f32(cnt) / (u.vol[0].y * f32(vol_n));
            }
            let pw = vol_point(vol_kind, vol_center, start, d, vol_end, (f32(part - 2u) + vol_jit) / f32(vol_n));
            i = vol_i;
            r = vol_r;
            x = start + d * pw.x;
            tt = t_base + pw.x;
            let ls = light_sample(i, x, r);
            let dim = 1.0 - clamp(fog_amount(pw.x), 0.0, 1.0);
            w = ls.atten * pw.y * dim * vol_density(x) * hg_phase(u.vol[0].z, dot(ls.dir, d)) * vol_scale;
            tint = vec3<f32>(1.0);
            go = w > 0.0;
        }
        if (!go) {
            continue;
        }
        let li = u.lights[i];
        let ls = light_sample(i, x, r);
        var sh = vec3<f32>(1.0);
        // The volumetric light always casts shadows (its beams are the gaps between them).
        if ((li.opts.x > 0.5 || part >= 2u) && u.dof.w < 0.5) {
            sh = soft_shadow(x, ls.dir, eps_at(tt), li.opts.y, ls.dist, tt);
        }
        if (CLOUDS && i == 0u) {
            sh *= cloud_sun_shadow(x, ls.dir);
        }
        if (part == 1u) {
            spray_sh = sh;
        } else {
            c += li.color.xyz * w * tint * sh;
        }
    }
    // Clouds between the ray's start and what it hit, or the sky (mirrors Shader::trace:
    // one random number, only with clouds).
    // Lightning bolts: the parts above the cloud base glow behind the clouds, the rest in
    // front of them (mirrors Shader::trace).
    var bolt = BoltGlow(vec3<f32>(0.0), vec3<f32>(0.0));
    if (LIGHTNING && !inside && !water && u.storm[0].y > 0.5) {
        var bend = CLOUD_OPEN;
        if (h.hit) {
            bend = h.t - t_base;
        }
        bolt = bolt_glow(o + d * t_base, d, bend);
    }
    c += bolt.above;
    if (CLOUDS && !inside && !water) {
        let jitter = rnd();
        var end = CLOUD_OPEN;
        if (h.hit) {
            end = h.t - t_base;
        }
        let cm = cloud_march(o + d * t_base, d, end, jitter, sky_radiance(d, false));
        c = c * cm.w + cm.xyz;
        tr.emission *= cm.w;
        tr.albedo = tr.albedo * cm.w + (1.0 - cm.w) * clamp(cm.xyz / max(1.0 - cm.w, 1.0e-9), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    c += bolt.below;
    // Weather in front of what the ray saw (mirrors Shader::trace).
    if (WEATHER && !inside && !water) {
        var wend = CLOUD_OPEN;
        if (h.hit) {
            wend = h.t - t_base;
        }
        let ws = weather_local(o + d * t_base);
        let wd = weather_dir(d);
        for (var part = 0; part < 3; part++) {
            var wm: vec4<f32>;
            if (part == 0) {
                wm = weather_haze(ws, wd, wend);
            } else if (part == 1) {
                wm = weather_mist(ws, wd, wend);
            } else {
                wm = weather_particles(o + d * t_base, d, wend);
            }
            c = c * wm.w + wm.xyz;
            tr.emission *= wm.w;
            tr.albedo = tr.albedo * wm.w + (1.0 - wm.w) * clamp(wm.xyz / max(1.0 - wm.w, 1.0e-9), vec3<f32>(0.0), vec3<f32>(1.0));
        }
    }
    // The fractal haze in front of everything the ray saw (mirrors Shader::trace).
    if (hz) {
        c = c * haze_keep + haze_light;
        tr.emission *= haze_keep;
        tr.albedo = tr.albedo * haze_keep + (1.0 - haze_keep) * clamp(haze_light / max(1.0 - haze_keep, 1.0e-9), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    // The water spray in front of what the ray saw (mirrors Shader::trace; albedo 0.9).
    if (sp && spray_keep < 1.0) {
        c = c * spray_keep + spray_light + spray_sun * spray_sh;
        tr.emission *= spray_keep;
        tr.albedo = tr.albedo * spray_keep + vec3<f32>((1.0 - spray_keep) * 0.9);
    }
    // The aurora around a planet's poles, behind the air in front of it (mirrors
    // Shader::trace).
    if (PLANET && AURORA && !inside && !water) {
        var aend = 3.0e38;
        if (h.hit) {
            aend = h.t - t_base;
        }
        c += planet_aurora(o + d * t_base, d, aend);
    }
    // A planet's air in front of everything the ray saw (mirrors Shader::trace).
    if (PLANET && !inside && !water) {
        var aend = 3.0e38;
        if (h.hit) {
            aend = h.t - t_base;
        }
        let air = planet_air(o + d * t_base, d, aend, planet_jitter(d));
        c = c * air.keep + air.add;
        tr.emission *= air.keep;
        tr.albedo = tr.albedo * air.keep + (1.0 - air.keep) * clamp(air.add / max(1.0 - air.keep, vec3<f32>(1.0e-9)), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (inside) {
        // Inside glass: no glow and no visible lights.
        tr.c = c;
        return tr;
    }
    let glow_col = mix(u.glow.xyz, u.glow2.xyz, glow_mix);
    if (u.glow3.y > 0.5) {
        c = mix(c, glow_col, clamp(glow, 0.0, 1.0));
    } else {
        c += glow_col * glow;
    }
    // Visible light sources (seen from where this ray part starts; not through the water).
    let ray_from = o + d * t_base;
    for (var i = 0u; i < u.size.w; i++) {
        if (u.lights[i].glow.x > 0.5 && !water) {
            c = light_glow(i, ray_from, d, h.hit, h.t - t_base, fog_col, c);
        }
    }
    tr.c = c;
    return tr;
}

// Mirrors Dof::lens_point: a point on the unit lens (disc, or the polygon of the blades).
fn lens_point(u1: f32, u2: f32) -> vec2<f32> {
    let blades = u.dof2.x;
    if (blades < 3.0) {
        let r = sqrt(u1);
        let a = u2 * 6.283185307179586;
        return vec2<f32>(r * cos(a), r * sin(a));
    }
    let k = min(floor(u1 * blades), blades - 1.0);
    let v = u1 * blades - k;
    let a0 = u.dof2.y + 6.283185307179586 * k / blades;
    let a1 = u.dof2.y + 6.283185307179586 * (k + 1.0) / blades;
    let s = sqrt(v);
    let p = s * (1.0 - u2);
    let q = s * u2;
    return vec2<f32>(p * cos(a0) + q * cos(a1), p * sin(a0) + q * sin(a1));
}

// Mirrors ViewFrame::eye_screen: screen coordinates within one eye's image and the eye
// (-1 left, 1 right, 0 without stereo) for the image position (fx, fy) and image k.
fn eye_screen(fx: f32, fy: f32, k: u32) -> vec3<f32> {
    let mode = u32(u.view.z);
    var ew = f32(u.tile.z);
    var eh = f32(u.tile.w);
    var x = fx;
    var y = fy;
    var eye = 0.0;
    if (mode == 1u) {
        eye = select(1.0, -1.0, k == 0u);
    } else if (mode == 2u) {
        ew = f32(max(u.tile.z / 2u, 1u));
        eye = select(1.0, -1.0, fx < ew);
        x = select(fx - ew, fx, fx < ew);
    } else if (mode == 3u) {
        eh = f32(max(u.tile.w / 2u, 1u));
        eye = select(1.0, -1.0, fy < eh);
        y = select(fy - eh, fy, fy < eh);
    }
    if (u.view.w > 0.5) {
        eye = -eye;
    }
    return vec3<f32>(x / ew * 2.0 - 1.0, 1.0 - y / eh * 2.0, eye);
}

// Mirrors ViewFrame::ray: the projection's direction in camera coordinates (xyz) and the
// eyes' axis (w: 0 outside a fisheye circle, else 1); `side` gets the axis.
var<private> view_side: vec3<f32>;
fn view_dir(sx: f32, sy: f32, th: f32) -> vec4<f32> {
    let proj = u32(u.view.x);
    let aspect = u.cam_right.w;
    view_side = vec3<f32>(1.0, 0.0, 0.0);
    if (proj == 0u) {
        return vec4<f32>(normalize(vec3<f32>(sx * th * aspect, sy * th, 1.0)), 1.0);
    }
    if (proj <= 2u) {
        let x = sx * aspect;
        let y = sy;
        let r = sqrt(x * x + y * y);
        let theta = r * u.view.y;
        if ((proj == 2u && r > 1.0) || theta > 3.141592653589793) {
            return vec4<f32>(0.0, 0.0, 1.0, 0.0);
        }
        var s = u.view.y;
        if (r > 1.0e-12) {
            s = sin(theta) / r;
        }
        return vec4<f32>(x * s, y * s, cos(theta), 1.0);
    }
    var lon = sx * 1.5707963267948966;
    if (proj == 3u) {
        lon = sx * 3.141592653589793;
    }
    let lat = sy * 1.5707963267948966;
    let c80 = 0.17364817766693041;
    let fade = clamp((cos(lat) - c80) / (0.5 - c80), 0.0, 1.0);
    view_side = vec3<f32>(cos(lon), 0.0, -sin(lon)) * fade;
    return vec4<f32>(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon), 1.0);
}

// Mirrors Shader::sample_aux: anaglyphs render both eyes per sample and mix them.
fn sample_image(px: u32, py: u32, sample: u32) -> vec3<f32> {
    let n = u32(u.view2.w);
    var cs: array<vec3<f32>, 2>;
    var albs: array<vec3<f32>, 2>;
    var ems: array<vec3<f32>, 2>;
    var nrm = vec3<f32>(0.0);
    var dep = 0.0;
    var hit = 0.0;
    for (var k = 0u; k < n; k++) {
        cs[k] = sample_pixel(px, py, sample, k);
        albs[k] = aux_albedo;
        ems[k] = aux_emission;
        nrm += aux_normal;
        dep += aux_depth;
        hit += aux_hit;
    }
    if (n < 2u) {
        return cs[0];
    }
    aux_normal = nrm * 0.5;
    aux_depth = dep * 0.5;
    aux_hit = hit * 0.5;
    aux_albedo = anaglyph(albs[0], albs[1]);
    aux_emission = anaglyph(ems[0], ems[1]);
    return anaglyph(cs[0], cs[1]);
}

fn anaglyph(l: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
    var red = l.x;
    if (u.view2.z < 0.5) {
        red = 0.299 * l.x + 0.587 * l.y + 0.114 * l.z;
    }
    return vec3<f32>(red, r.y, r.z);
}

fn sample_pixel(px: u32, py: u32, sample: u32, k: u32) -> vec3<f32> {
    rng_state = pcg(px ^ pcg(py ^ pcg(sample)));
    rng_pixel = pcg(px ^ pcg(py ^ 0x5bd1e995u));
    rng_sample = sample;
    rng_n = 0u;
    var jx = 0.5;
    var jy = 0.5;
    if (sample > 0u) {
        jx = rnd();
        jy = rnd();
    }
    let es = eye_screen(f32(px) + jx, f32(py) + jy, k);
    let sx = es.x;
    let sy = es.y;
    var th = u.cam_pos.w;
    var o = u.cam_pos.xyz;
    var cf = u.cam_fwd.xyz;
    var cr = u.cam_right.xyz;
    var cu = u.cam_up.xyz;
    // Motion blur: a random time within the exposure (Camera::lerp).
    if (u.mot_pos.w > 0.5) {
        let tm = rnd();
        o = mix(o, u.mot_pos.xyz, tm);
        cf = normalize(mix(cf, u.mot_fwd.xyz, tm));
        cr = normalize(mix(cr, u.mot_right.xyz, tm));
        cu = normalize(mix(cu, u.mot_up.xyz, tm));
        th = tan(mix(atan(th), atan(u.mot_fwd.w), tm));
    }
    let vd = view_dir(sx, sy, th);
    if (vd.w < 0.5) {
        aux_albedo = vec3<f32>(0.0);
        aux_emission = vec3<f32>(0.0);
        aux_normal = vec3<f32>(0.0);
        aux_depth = 0.0;
        aux_hit = 0.0;
        return vec3<f32>(0.0);
    }
    var d = normalize(cr * vd.x + cu * vd.y + cf * vd.z);
    if (es.z != 0.0 && u.view2.x > 0.0) {
        // Both eyes look at the point the center ray meets at the convergence distance.
        var reach = u.view2.y;
        if (u32(u.view.x) == 0u) {
            reach = u.view2.y / vd.z;
        }
        let target_p = o + d * reach;
        o = o + (cr * view_side.x + cu * view_side.y + cf * view_side.z) * (es.z * u.view2.x);
        d = normalize(target_p - o);
    }
    if (u.dof.x > 0.5 && sample > 0u) {
        let plane = u32(u.view.x) == 0u;
        var lr = cr;
        var lu = cu;
        var focus = o + d * u.dof.z;
        if (plane) {
            focus = o + d * (u.dof.z / dot(d, cf));
        } else {
            // Mirrors lens_axes.
            let r0 = cross(d, cu);
            if (length(r0) > 1.0e-6) {
                lr = normalize(r0);
            }
            lu = normalize(cross(lr, d));
        }
        let u1 = rnd();
        let u2 = rnd();
        let lp = lens_point(u1, u2);
        let r = u.dof.y * u.dof.z * 0.1;
        o = o + lr * (r * lp.x) + lu * (r * lp.y);
        d = normalize(focus - o);
    }
    // Without reflections (most scenes) a single trace: compiles much faster.
    if (!REFLECT) {
        let tr = trace(o, d, u.scales.w, u.cam_fwd.w, 0.0, sx, sy, false, 0.0, false, false, false);
        aux_albedo = tr.albedo;
        aux_emission = tr.emission;
        aux_normal = tr.normal;
        aux_depth = select(0.0, tr.t, tr.hit);
        aux_hit = select(0.0, 1.0, tr.hit);
        return tr.c;
    }
    // Primary ray, reflections and transmission (mirrors Shader::sample_aux) in one loop with
    // a single trace call.
    var c = vec3<f32>(0.0);
    var weight = vec3<f32>(1.0);
    var ro = o;
    var rd = d;
    var t0 = u.scales.w;
    var max_t = u.cam_fwd.w;
    var t_base = 0.0;
    var sxr = sx;
    var syr = sy;
    let amount = u.glow3.w;
    // Mirrors Shader::sample_aux: path tracing continues every path (diffuse or reflection /
    // glass bounces, Russian roulette, firefly clamp).
    let path = path_on();
    var bounces = 0u;
    if (path) {
        bounces = clamp(u32(u.path.y), 1u, 16u);
    } else if (amount > 0.0 || WATER) {
        bounces = clamp(u32(u.fog3.w), 1u, 8u);
    }
    var glass = 0.0;
    if (u.glass.x > 0.5 && amount > 0.0) {
        glass = amount;
    }
    let fov = 2.0 * atan(u.cam_pos.w);
    var inside = false;
    var lambda = 0.0;     // wavelength after glass with dispersion (Shader::sample_eye)
    // The camera under the water: the ray starts in the medium; the point of the camera's
    // front glass this pixel looks through decides (mirrors Shader::sample_eye).
    var in_water = false;
    var line = 1.0;
    var crossed = false;
    var glint = 0.0;
    if (MEDIUM) {
        let lens = u.wmed[7].z;
        // Rays start on the glass only near the surface (mirrors Shader::sample_eye).
        let near = clamp(2.0 - abs(water_depth(o)) / max(lens, 1.0e-12), 0.0, 1.0);
        ro = o + (cr * (sx * u.cam_right.w) + cu * sy) * (lens * 0.5 * near);
        let depth = water_depth(ro);
        in_water = depth > 0.0;
        crossed = abs(depth) < lens;
        line = waterline_shade(depth, lens);
        if (in_water && u.wmed[7].w > 0.5) {
            // A flat glass: the ray bends into the water.
            let t = refract_dir(rd, -cf, 1.0 / max(u.wmed[0].w, 1.0));
            if (t.z != 0.0 || t.x != 0.0 || t.y != 0.0) {
                rd = t;
            }
        }
    }
    // Drops on the wet glass: above the water medium after a dive, or in the rain; the
    // wetter one decides (mirrors Shader::sample_eye).
    var lshare = 0.0;
    var ltime = 0.0;
    var ltrails = 0.0;
    var lfocus = 0.0;
    if (MEDIUM && !in_water && u.wmed[7].z > 0.0) {
        lshare = u.wmed[3].w;
        ltime = u.wmed[2].w;
        ltrails = u.wmed[9].y;
        lfocus = u.wmed[8].x;
    }
    if (WEATHER && !in_water && u.weather[9].w > lshare) {
        lshare = u.weather[9].w;
        ltime = u.weather[8].w;
        ltrails = 0.6;
        lfocus = 0.0;
    }
    if (lshare > 0.0) {
        let ld = lens_drop(sx * u.cam_right.w, sy, ltime, lshare);
        if (ld.z > 0.5) {
            // Out of focus: a soft edge and a blurred view (mirrors Shader::sample_eye).
            let u1 = rnd();
            let u2 = rnd();
            let u3 = rnd();
            let focus = lfocus;
            let r = sqrt(ld.x * ld.x + ld.y * ld.y);
            let soft = 0.08 + 0.52 * (1.0 - focus);
            let a = clamp((1.0 - r) / soft, 0.0, 1.0);
            if (u1 < a * a * (3.0 - 2.0 * a)) {
                let blur = 0.05 * (1.0 - focus) * sqrt(u2);
                let ang = u3 * 6.283185307179586;
                rd = normalize(rd - cr * (ld.x * 0.12 + blur * cos(ang)) - cu * (ld.y * 0.12 + blur * sin(ang)));
                let x = clamp((r * r - 0.5) / 0.5, 0.0, 1.0);
                let rim = x * x * (3.0 - 2.0 * x) * (0.6 + 0.4 * clamp(-ld.y, 0.0, 1.0));
                let ring = clamp((r - 0.6) / 0.4, 0.0, 1.0);
                let blurred = 0.5 * (1.0 - r * r) - 0.2 * ring * ring * (3.0 - 2.0 * ring);
                line *= 1.0 + (1.0 - focus) * blurred - 0.6 * focus * rim;
                let hx = ld.x + 0.35;
                let hy = ld.y - 0.35;
                glint = 0.5 * focus * exp(-(hx * hx + hy * hy) / 0.03);
            }
        } else if (ltrails > 0.0) {
            // A wet trail (mirrors Shader::sample_eye).
            let tr = lens_trail(sx * u.cam_right.w, sy, ltime, lshare);
            if (tr.y > 0.0) {
                let u1 = rnd();
                let u2 = rnd();
                let u3 = rnd();
                let wet = tr.y * ltrails;
                let blur = 0.04 * wet * sqrt(u2);
                let ang = u3 * 6.283185307179586;
                rd = normalize(rd - cr * (tr.x * 0.03 * wet + 0.3 * blur * cos(ang)) - cu * (blur * sin(ang)));
                line *= 1.0 + 0.15 * wet;
            }
        }
    }
    water_mode = select(0u, 1u, in_water);
    // How far plants are seen through in this sample.
    if (FAR_PLANTS) {
        plant_u = rnd();
    }
    var prev: Traced;
    for (var b = 0u; b <= bounces; b++) {
        var g = glass;
        if (b == bounces) {
            g = 0.0;
        }
        let tr = trace(ro, rd, t0, max_t, t_base, sxr, syr, inside, g, path && b > 0u, in_water, crossed);
        if (b == 0u) {
            aux_albedo = tr.albedo;
            aux_emission = tr.emission;
            aux_normal = tr.normal;
            aux_depth = select(0.0, tr.t, tr.hit);
            aux_hit = select(0.0, 1.0, tr.hit);
            c = tr.c;
        } else {
            if (inside) {
                // Absorbed by the color where the ray entered; light scattered on the way.
                var len = u.cam_fwd.w;
                var end = ro + rd * (t0 + len);
                if (tr.hit) {
                    len = tr.t - prev.t;
                    end = tr.hit_pos;
                }
                let ab = exp2(len * u.glass.z * log2(max(prev.base, vec3<f32>(1.0e-30))));
                let sc_amt = (1.0 - dot(ab, vec3<f32>(0.3, 0.59, 0.11))) * u.glass.w / 330.0;
                if (sc_amt > 0.0) {
                    c += light_sum(ro + rd * t0, end) * prev.base * weight * (ab + 1.0) * 0.5 * sc_amt;
                }
                weight *= ab;
            }
            var add = weight * tr.c;
            let y = dot(add, vec3<f32>(0.2126, 0.7152, 0.0722));
            if (path && u.path.z > 0.0 && y > u.path.z) {
                add *= u.path.z / y;
            }
            c += add;
        }
        if (b == bounces || !tr.hit) {
            break;
        }
        let vis = clamp(1.0 - tr.fog, 0.0, 1.0);
        var bn: Bounce;
        var diffuse = false;
        // Water reflects by its own amount (the medium's surface: reflection plus the share
        // passing through).
        var amt = amount;
        if (tr.mirror >= 0.0) {
            amt = tr.mirror + tr.see;
        }
        if (path) {
            var ps = path_specular_share(amount, tr.spec, tr.trans, glass);
            if (tr.mirror >= 0.0) {
                ps = tr.mirror + tr.see;
            }
            var spec_lobe = false;
            if (ps > 0.0) {
                spec_lobe = rnd() < ps;
            }
            if (spec_lobe) {
                if (MEDIUM && tr.medium) {
                    bn = water_bounce(tr, in_water);
                } else {
                    bn = bounce(tr, inside, lambda);
                    lambda = bn.lambda;
                }
                weight *= bn.f * amt / ps * vis;
            } else {
                let u1 = rnd();
                let u2 = rnd();
                bn.dir = cosine_dir(tr.n, u1, u2);
                bn.refract = false;
                diffuse = true;
                let keep = max(1.0 - tr.trans * glass, 0.0) * max(1.0 - max(tr.mirror + tr.see, 0.0), 0.0);
                weight *= tr.base * keep / (1.0 - ps) * vis;
            }
            if (b >= 2u) {
                let q = clamp(max(max(weight.x, weight.y), weight.z), 0.05, 1.0);
                if (rnd() > q) {
                    break;
                }
                weight /= q;
            }
        } else {
            if (MEDIUM && tr.medium) {
                bn = water_bounce(tr, in_water);
            } else {
                bn = bounce(tr, inside, lambda);
                lambda = bn.lambda;
            }
            weight *= bn.f * amt * vis;
        }
        if (all(weight < vec3<f32>(1.0e-4))) {
            break;
        }
        var start = tr.pos;
        if (bn.refract) {
            start = tr.hit_pos - tr.n * tr.eps;
        }
        crossed = MEDIUM && bn.refract && tr.medium;
        if (crossed) {
            // Into or out of the water: the other side's surface is the solid now (the march
            // first leaves the surface it starts on; mirrors Shader::sample_eye).
            in_water = !in_water;
            water_mode = select(0u, 1u, in_water);
        } else if (bn.refract) {
            inside = !inside;
            flip = inside;
        }
        prev = tr;
        rd = bn.dir;
        ro = start - rd * tr.t;
        t0 = tr.t;
        max_t = tr.t + u.cam_fwd.w;
        // Sky reach: diffuse rays beyond it see the open sky (Lighting::path_reach).
        if (diffuse && u.path.w > 0.0) {
            max_t = tr.t + min(u.path.w * tr.t, u.cam_fwd.w);
        }
        t_base = tr.t;
        syr = clamp(2.0 * asin(clamp(dot(rd, u.cam_up.xyz), -1.0, 1.0)) / fov, -1.0, 1.0);
        sxr = clamp(atan2(dot(rd, u.cam_right.xyz), dot(rd, u.cam_fwd.xyz)) / atan(u.cam_pos.w * u.cam_right.w), -1.0, 1.0);
    }
    flip = false;
    water_mode = 0u;
    return c * line + glint * u.sky.xyz * u.ao.w;
}

// Mirrors cpu::LENS_DROP_CELL.
const LENS_DROP_CELL: f32 = 0.22;
// Mirrors cpu::LENS_DROP_SHRINK.
const LENS_DROP_SHRINK: f32 = 8.0;

// Mirrors cpu::lens_drop: xy the position in the drop, z 1 when the point is in one.
fn lens_drop(u_: f32, v: f32, time: f32, share: f32) -> vec3<f32> {
    if (share <= 0.0) {
        return vec3<f32>(0.0);
    }
    let s = LENS_DROP_CELL;
    let ci = i32(floor(u_ / s));
    for (var di = -1; di <= 1; di++) {
        let i = ci + di;
        let vv = v + time * (0.02 + 0.08 * hash3(i, 0, 71));
        let cj = i32(floor(vv / s));
        for (var dj = -1; dj <= 1; dj++) {
            let j = cj + dj;
            let life = (share - hash3(i, j, 72)) * LENS_DROP_SHRINK;
            if (life <= 0.0) {
                continue;
            }
            let r = s * (0.1 + 0.35 * hash3(i, j, 73) * hash3(i, j, 73)) * sqrt(min(life, 1.0));
            let cx = (f32(i) + 0.5 + (hash3(i, j, 74) - 0.5) * 0.5) * s;
            let cy = (f32(j) + 0.5 + (hash3(i, j, 75) - 0.5) * 0.5) * s;
            let wide = 0.75 + 0.6 * hash3(i, j, 76);
            let dx = (u_ - cx) / (r * wide);
            let dy = (vv - cy) / (r / wide);
            if (dx * dx + dy * dy < 1.0) {
                return vec3<f32>(dx, dy, 1.0);
            }
        }
    }
    return vec3<f32>(0.0);
}

// Mirrors cpu::lens_trail: x the position across the wettest trail, y its wetness (0: none).
fn lens_trail(u_: f32, v: f32, time: f32, share: f32) -> vec2<f32> {
    var best = vec2<f32>(0.0);
    if (share <= 0.0) {
        return best;
    }
    let s = LENS_DROP_CELL;
    let ci = i32(floor(u_ / s));
    for (var di = -1; di <= 1; di++) {
        let i = ci + di;
        let speed = 0.02 + 0.08 * hash3(i, 0, 71);
        let vv = v + time * speed;
        let cj = i32(floor(vv / s));
        for (var dj = -1; dj <= 1; dj++) {
            let j = cj + dj;
            let life = (share - hash3(i, j, 72)) * LENS_DROP_SHRINK;
            if (life <= 0.0) {
                continue;
            }
            let r = s * (0.1 + 0.35 * hash3(i, j, 73) * hash3(i, j, 73)) * sqrt(min(life, 1.0));
            let cx = (f32(i) + 0.5 + (hash3(i, j, 74) - 0.5) * 0.5) * s;
            let cy = (f32(j) + 0.5 + (hash3(i, j, 75) - 0.5) * 0.5) * s;
            let wide = 0.75 + 0.6 * hash3(i, j, 76);
            let up = vv - cy;
            let len = min(time * speed, s * (0.4 + 0.6 * hash3(i, j, 77)));
            if (up <= 0.0 || up >= len) {
                continue;
            }
            let f = up / len;
            let w = r * wide * 0.6 * (1.0 - 0.5 * f);
            let x = cx + r * 0.2 * sin(up / r * 1.7 + hash3(i, j, 78) * 6.283185307179586);
            let across = (u_ - x) / w;
            if (abs(across) >= 1.0) {
                continue;
            }
            let wet = (1.0 - f) * (1.0 - across * across) * min(life, 1.0);
            if (wet > best.y) {
                best = vec2<f32>(across, wet);
            }
        }
    }
    return best;
}

// Mirrors cpu::waterline_shade: the line where the water clings to the camera's glass.
fn waterline_shade(depth: f32, lens: f32) -> f32 {
    if (lens <= 0.0) {
        return 1.0;
    }
    let band = lens * 0.03;
    let x = depth / band;
    let e = (depth + 1.6 * band) / (0.5 * band);
    return 1.0 - 0.7 * exp(-x * x) + 0.35 * exp(-e * e);
}

struct Bounce {
    dir: vec3<f32>,
    f: vec3<f32>,
    refract: bool,
    lambda: f32,           // wavelength the path follows from here on (0: all)
}

// Mirrors spectrum::spectral_rgb: linear sRGB response of a wavelength (nm), mean white.
fn spectral_lobe(x: f32, m: f32, s1: f32, s2: f32) -> f32 {
    var s = s2;
    if (x < m) {
        s = s1;
    }
    let t = (x - m) / s;
    return exp(-0.5 * t * t);
}

fn spectral_rgb(l: f32) -> vec3<f32> {
    let x = 1.056 * spectral_lobe(l, 599.8, 37.9, 31.0) + 0.362 * spectral_lobe(l, 442.0, 16.0, 26.7) - 0.065 * spectral_lobe(l, 501.1, 20.4, 26.2);
    let y = 0.821 * spectral_lobe(l, 568.8, 46.9, 40.5) + 0.286 * spectral_lobe(l, 530.9, 16.3, 31.1);
    let z = 1.217 * spectral_lobe(l, 437.0, 11.8, 36.0) + 0.681 * spectral_lobe(l, 459.0, 26.0, 13.8);
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    return max(vec3<f32>(r, g, b), vec3<f32>(0.0)) * vec3<f32>(1.929846, 2.946889, 3.110814);
}

// Mirrors spectrum::ior_at: refraction index at a wavelength (nm).
fn dispersion_ior(l: f32) -> f32 {
    let m = l * 1.0e-3;
    return max(u.glass.y + u.glass2.x * (1.0 / (m * m) - 2.896253), 1.0);
}

// Mirrors Shader::bounce: direction after surface `s`, path weight factor, refracted or not.
// A random micro facet normal around `n` for the GGX roughness `alpha` (cpu::ggx_normal).
fn ggx_normal(n: vec3<f32>, alpha: f32, u1: f32, u2: f32) -> vec3<f32> {
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(n.z) < 0.999) {
        a = vec3<f32>(0.0, 0.0, 1.0);
    }
    let t = normalize(cross(a, n));
    let b = cross(n, t);
    let c2 = clamp((1.0 - u1) / (1.0 + (alpha * alpha - 1.0) * u1), 0.0, 1.0);
    let ct = sqrt(c2);
    let st = sqrt(1.0 - c2);
    let phi = u2 * 6.283185307179586;
    return normalize(t * (st * cos(phi)) + b * (st * sin(phi)) + n * ct);
}

fn bounce(s_in: Traced, inside: bool, lambda: f32) -> Bounce {
    var r: Bounce;
    r.lambda = lambda;
    var s = s_in;
    // Rough surfaces: a random micro facet (mirrors Shader::bounce).
    if (s.gloss > 0.0) {
        let u1 = rnd();
        let u2 = rnd();
        let f = ggx_normal(s.n, s.gloss * s.gloss, u1, u2);
        if (dot(f, s.dir) < 0.0) {
            s.n = f;
        }
    }
    r.dir = s.dir - s.n * (2.0 * dot(s.dir, s.n));
    if (dot(r.dir, s_in.n) < 0.0) {
        r.dir = r.dir - s_in.n * (2.0 * dot(r.dir, s_in.n));
    }
    r.f = s.spec;
    r.refract = false;
    let a = s.trans;
    if (u.glass.x < 0.5 || a <= 0.0) {
        return r;
    }
    // Dispersion: a path without a wavelength draws one and keeps it only when it refracts.
    var ior = u.glass.y;
    var picked = 0.0;
    if (u.glass2.x > 0.0) {
        if (lambda <= 0.0) {
            picked = 380.0 + rnd() * 340.0;
        }
        ior = dispersion_ior(max(lambda, picked));
    }
    var eta = 1.0 / ior;
    if (inside) {
        eta = ior;
    }
    var ci = -dot(s.dir, s.n);
    let k = 1.0 - eta * eta * (1.0 - ci * ci);
    let smax = max(max(s.spec.x, s.spec.y), s.spec.z);
    if (k <= 0.0) {
        // Total internal reflection.
        r.f = s.spec * (1.0 - a + a * a / (smax + 0.01));
        return r;
    }
    let ct = sqrt(k);
    let t = normalize(s.dir * eta + s.n * (eta * ci - ct));
    ci = abs(ci);
    var fr = ci;
    if (ct > 1.0e-16) {
        let rs = (ci - eta * ct) / (ci + eta * ct);
        let rp = (ct - eta * ci) / (ct + eta * ci);
        fr = (rs * rs + rp * rp) * 0.5;
    }
    let wt = max((1.0 - fr * smax) * a, 0.0);
    let wr = s.spec * (fr + (1.0 - fr) * (1.0 - a));
    let lr = (wr.x + wr.y + wr.z) / 3.0;
    if (wt + lr <= 0.0) {
        r.f = vec3<f32>(0.0);
        return r;
    }
    let p = wt / (wt + lr);
    if (rnd() < p) {
        r.dir = t;
        r.f = vec3<f32>(wt / p);
        r.refract = true;
        if (picked > 0.0) {
            r.lambda = picked;
            r.f *= spectral_rgb(picked);
        }
    } else {
        r.f = wr / (1.0 - p);
    }
    return r;
}

// Mirrors Shader::water_bounce: reflection or passing through the water medium's surface,
// picked by their shares; the weight is relative to their sum.
fn water_bounce(s: Traced, in_water: bool) -> Bounce {
    var r: Bounce;
    r.dir = s.dir - s.n * (2.0 * dot(s.dir, s.n));
    r.refract = false;
    let total = max(s.mirror, 0.0) + s.see;
    if (total <= 0.0) {
        r.f = vec3<f32>(0.0);
        return r;
    }
    r.f = s.spec;
    if (s.see > 0.0 && rnd() * total < s.see) {
        var eta = 1.0 / max(u.wmed[0].w, 1.0);
        if (in_water) {
            eta = u.wmed[0].w;
        }
        let ci = -dot(s.dir, s.n);
        let k = 1.0 - eta * eta * (1.0 - ci * ci);
        if (k > 0.0) {
            r.dir = normalize(s.dir * eta + s.n * (eta * ci - sqrt(k)));
            r.f = vec3<f32>(1.0);
            r.refract = true;
        }
    }
    return r;
}

// Mirrors Shader::light_sum.
fn light_sum(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let ab = b - a;
    let l2 = max(dot(ab, ab), 1.0e-30);
    for (var i = 0u; i < u.size.w; i++) {
        let li = u.lights[i];
        var w = 1.0;
        if (li.color.w > 0.5) {
            let s = clamp(dot(li.dir.xyz - a, ab) / l2, 0.0, 1.0);
            let v = li.dir.xyz - (a + ab * s);
            w = 1.0 / max(dot(v, v), 1.0e-12);
        }
        sum += li.color.xyz * w;
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn march_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    // 1.0 the compiler cannot see (df64.wgsl).
    dd_one = u.deep_hi.w;
    let px = gid.x;
    let py = gid.y + u.band.x;
    if (px >= u.size.x || gid.y >= u.band.y || py >= u.size.y) {
        return;
    }
    // Pixels of the full image (tiles): same rays and random numbers as without tiles.
    var c = sample_image(px + u.tile.x, py + u.tile.y, u.size.z);
    if (!(is_finite(c.x) && is_finite(c.y) && is_finite(c.z))) {
        c = vec3<f32>(0.0);
    }
    let idx = py * u.size.x + px;
    let dh = aux_depth * aux_hit;
    if (u.size.z == 0u) {
        accum[idx] = vec4<f32>(c, 1.0);
        aux[3u * idx] = vec4<f32>(aux_albedo, dh);
        aux[3u * idx + 1u] = vec4<f32>(aux_normal, aux_hit);
        aux[3u * idx + 2u] = vec4<f32>(aux_emission, 0.0);
    } else {
        accum[idx] += vec4<f32>(c, 1.0);
        aux[3u * idx] += vec4<f32>(aux_albedo, dh);
        aux[3u * idx + 1u] += vec4<f32>(aux_normal, aux_hit);
        aux[3u * idx + 2u] += vec4<f32>(aux_emission, 0.0);
    }
}

// Mesh export (rmb-core mesh_export): the distance estimates of one grid slice, packed four per
// accum entry. Size and band rows as for march_main, grid2.x the slice, grid2.y the first
// column (sparse sampling dispatches rectangles); its own pipeline, compiled only for exports.
@compute @workgroup_size(8, 8)
fn grid_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    dd_one = u.deep_hi.w;
    let x = gid.x + u32(u.grid2.y);
    let y = gid.y + u.band.x;
    if (x >= u.size.x || gid.y >= u.band.y || y >= u.size.y) {
        return;
    }
    let p = u.grid.xyz + vec3<f32>(f32(x), f32(y), u.grid2.x) * u.grid.w;
    let i = y * u.size.x + x;
    accum[i >> 2u][i & 3u] = de_at(p, u.grid.w * 0.5);
}
