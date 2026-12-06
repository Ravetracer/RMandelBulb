# Changelog

All notable changes of RMandelbulb3D. Versions follow `MAJOR.FEATURE.FIX`:

- **MAJOR**: big changes, for example scene files or the network protocol that older versions
  cannot read any more.
- **FEATURE**: new features.
- **FIX**: bug fixes and small improvements of existing functions.

Every release has a section `## [x.y.z] - YYYY-MM-DD` here; `tools/release.py` checks for it
and the release workflow uses it as the release notes.

## [Unreleased]

## [1.18.1] - 2026-12-06

- Plants on a landscape or a planet no longer stand as a pale wall at the horizon. Far away,
  where a pixel is wider than about two plant cells, the whole layer up to the highest peak
  was taken for plants; the plants near the ground now limit it, so distant meadows and
  forests lie on the ground. Their occlusion and soft shadows also come out a little lighter
  close up, as the plants beyond the nearest cells no longer darken them.
- New bird and bat flocks start in a smaller box (about 20 body lengths across), so they fly
  as one flock instead of several separate groups. Around a planet the box now lies along
  the ground at its center instead of the world axes, so flocks there no longer bank in
  constant turns.

## [1.18.0] - 2026-12-05

- Fractal relief on a planet (object › Fractal relief): a Julia or Mandelbrot set laid on the
  sphere becomes a high plateau with mountain ridges along its filaments, the land far from
  it sinks toward the sea floor. It adds to the noise relief and stays exact close up.
- Plants on a planet (object › Plants): the landscape's plants and library models grow all
  around the planet on the zones, heights and slopes they like, sized in metres and swaying in
  the wind; exact close up on the GPU, with the ground under them cached near the camera.
- Flocks around a planet: birds, bats and insects fly level with the planet's ground and keep
  above its sea all around it, fish swim below it. Added flocks get their real size and start
  a few metres above the ground where the view looks; boids stay exact close up on the GPU.
- Fixed a rare hang when the clouds and the environment light were first prepared at the
  same moment.

- A planet's ground stays sharp close up on the GPU: the planet is computed relative to the
  camera, so stones and cracks a few centimetres across show from a metre away. Before, the
  ground turned into steps below about a millionth of the planet's size.
- Planet Detail now goes up to 24 (centimetres on the presets); saved scenes keep their value.
- Clouds, weather and lightning around a planet on the GPU now match the CPU reference more
  closely.
- In deep zooms the glitter, the thin-film colors, the volumetric dust and the window lights
  stay fixed in the world.

## [1.17.0] - 2026-12-04

- Lightning around a planet: the thunderstorm strikes around the ground near the camera (its
  lengths in kilometres of the planet), every bolt ending on the ground or the sea under it.
- The environment light around a planet: near the ground the planet's sky, its clouds and
  the sunlit ground light the scene from every direction, taken where the camera is.
- The aurora around a planet: rings of curtains around both poles, glowing over the night side
  from space and overhead near the poles (sky › Night: Ring size, Ring width).
- Cirrus around a planet: a thin shell of streaks above the clouds, in front of them from
  space and behind them from the ground.
- A surface in front of a lightning bolt now hides its glow; before, the halo shone through
  the ground in front of the bolt's foot.
- Clouds seen from space: swirling weather systems stretched along the latitudes with finer
  structure down to the pixel, white where they cover the sky and clear between, instead of a
  grey, even speckle.
- Stars no longer show in the day sky near a planet's ground; they appear only high up where
  little air is left.
- Around a planet, rain, snow, the snow patches and the rain rings stay in place while the camera
  flies; before, they jumped every 2 km in animations.
- Camera › Planet: **Land here** puts the camera at a chosen height over the ground in the
  middle of the view, **Fly-down animation** adds keyframes for a steady flight from orbit down
  to it, and **Back to orbit** shows the whole planet again. The view shows the altitude.
- Close to a planet the navigation keeps the horizon level: turns go about the planet's up,
  flying follows the curve of the ground, and orbiting a point on the ground stays level.

## [1.16.0] - 2026-12-04

- Precision *Auto* switches to deep zoom only when the main fractal is in front of the camera:
  close to a planet's ground or another composed object the shader no longer recompiles,
  since double precision only refines the main fractal.
- Planets: **Add › Planet** makes a whole world with continents, mountains, polar caps and a
  sea with waves, colored like the landscape. Its air glows as a blue rim from space, turns
  the sky blue and the sunsets red from the ground, and leaves the night side dark. The
  relief keeps only the detail a pixel can show, so a planet seen whole renders fast and
  grows finer as the camera comes closer. Presets: Earthlike, Ocean world, Desert, Ice world,
  Alien.
- Around a planet the sky is space: the sun, stars, the moon and the Milky Way; the stars fade
  under the day sky. The sky's sun lights the planet, and the ambient light comes from its
  day sky, dark on the night side.
- Clouds form a shell around a planet, gathered into weather systems over the equator and the
  middle latitudes, golden and red along the night side's edge; from space they blend into
  their mean where a cloud is smaller than a pixel. Their sizes are kilometres of the planet,
  so the presets keep their look.
- Rain, snow, hail, mist, wet ground and snow cover fall on the planet's curved ground below
  the clouds. City lights (Window lights) glow on the planet's night side, clustered on the
  low land near the coasts.

## [1.15.0] - 2026-12-04

- Volumetric light for every kind of light: **Volumetric** on a light makes the air glow
  where the light reaches it, so sunbeams fall through gaps and the fractal's shadows cut dark
  lanes through the glow, without fog and without dimming the scene. **Lighting › Volumetric
  light** sets the steps, reach, forward scattering and dust.
- The light placement buttons (**At camera**, **Aim at view center**) work again while the
  **Ambient occlusion** section is closed.

## [1.14.0] - 2026-12-04

- Breeding in the explore lane: pick two or more scenes as parents (right-click any thumbnail,
  **Use as parent**, or add the current scene). **Breed** makes a generation of children that
  take the shape of one parent and mix the formulas, parameters, colors, lighting, sky and
  post effects of both, with a little mutation on top. Children chosen with the heart become
  the parents of the next generation.
- The explore lane renders the thumbnails of the page in view first.

## [1.13.0] - 2026-12-04

- Flocks and swarms: birds, bats, insects and fish fly by the flocking rules, keep clear of
  all surfaces and stay above the water (fish below it). They roam a box, fly to a target or
  follow a path, bank in turns, flap and glide. The flight is the same on every computer, so
  network renders match. **Effects › Flocks and swarms**.
- Night scenes: a moon with phases, a halo and moonlight on the scene, the Milky Way with
  dust lanes and a denser star field, and an aurora with curtains and rays that move in
  animations (sky settings, **Night sky**). **Effects › Window lights** fills the steep faces
  with lit windows that switch on one by one at dusk and flicker in animations.
- Model library: about 100 low-poly plants, trees, grass tufts, rocks and animals are built
  in (a compressed pack of 7.5 MB). **Add model** in every Plants section grows them like the
  L-system plants, with their textures; leaves on transparent cards are seen through, and a
  model renders faster than an L-system tree of the same size. Flocks can fly (swim) as the
  library's birds, bats, butterflies and fish, moving through the models' own wing and tail
  animations (**Looks › Model**). Credits in **Help › About**.

## [1.12.0] - 2026-12-03

- Aging layers: moss, rust, dust, frost, snow and worn edges settle where they would in nature.
  **Aging** in the texture layers adds one; its new **Aging mix** mask weighs crevices,
  up-facing parts, edges and noise. Mask level is the amount and can be animated.

- Mixed materials: a new **Material** target for texture layers blends a whole other material
  over the one below (color, shine, roughness, glow), and **Temperature** turns it into
  glowing hot metal (black-body color, 600-1500 °C). Every texture layer can use a procedural
  **mask**: noise (with warp), color value, orbit trap, height, facing, crevices or edges,
  with mask level and softness; the level can be animated. Three new looks in the material
  editor: rusty iron, hot forge iron, tarnished copper.

- Glass with dispersion: a new **Dispersion** setting splits white light into rainbow colors.
  Each refracted path follows one wavelength and bends by that wavelength's refraction index.
- Section headers in the panels are easier to see: a full-width bar with a bold, larger title;
  a click anywhere on it opens or closes the section.
- Translucency (jade, wax, marble, skin): light from behind shines through thin parts, by the
  thickness of material toward each light.
- Thin film: highlights and reflections take the rainbow colors of a soap bubble, oil slick or
  beetle shell, by viewing angle and a film thickness that varies in flowing swirls.
- Material editor (Color tab or Edit menu): the look of the surface on a preview sphere that
  renders in the background; edits stay in the editor until **Apply**. 16 built-in looks
  (gold, chrome, jade, wax, marble, glass, diamond, soap bubble, rust, hot iron, …) and a
  library of saved looks. The Color tab has a new **Surface** section (highlights,
  reflections, glass, translucency, thin film); the Mapping section's reset now resets only
  the mapping.

## [1.11.0] - 2026-12-03

- Formula language: functions (`fn`), vectors (`vec2` to `vec4`, `xyz`, parts like `v.zyx`,
  `dot`, `length`, `normalize`, `cross`, element-wise arithmetic) and `enum("A", "B")`
  parameters, shown as a list in the scene panel. They expand to plain code, so formulas run
  as fast as hand-written ones.
- Fractal objects have the 4D rotation, the slot settings (iteration range, weight, add C,
  escape test), **Min iterations** and the **C factor** of the main fractal.
- Boolean groups can be placed as a whole: **Middle X, Y, Z** in the group's settings and
  move, rotate and scale handles in the view at the group's middle.
- Mesh export: **Colors › Texture** bakes the colors into a PNG image (1024 to 8192 pixels)
  next to the PLY or OBJ file instead of vertex colors, much finer after reducing the mesh;
  `rmb-cli mesh --texture size`.
- Network renders continue where they stopped: when a job is started again after a cancel, a
  crash or a restart, the finished frames, tiles or samples of the earlier run are taken over.
- Tiled renders also on the CPU (`rmb-cli render --cpu --tiles`, render queue without a GPU)
  and for animation frames above about 16 megapixels (8K video, big panoramas). Tiled PNGs
  without bloom, streaks, lens flares, chromatic aberration and supersampling are written one
  row of tiles at a time (a 32768 × 32768 PNG needs about 2 GB instead of 21 GB).
- EXR files get an emission pass (`emission.R/G/B`): the light glowing surfaces and their halos
  give off, for masks and extra bloom in compositing. Network render clients need this version
  (protocol 4).
- VR metadata in WebM movies too (Matroska projection and stereo mode), and Photo Sphere
  metadata (XMP GPano) in PNG stills of mono 360° and 180° panoramas.

- Ray marching › **Simple plants in shadows**: occlusion and shadow rays see the plants in
  their simple far form, about 10 % faster with forests (the tree crowns get a little
  lighter inside). Off by default.
- Animations have their own default sample count, **Preferences › Rendering › Animation
  samples** (64; with the denoiser, fewer samples make fine detail shimmer). The export and
  network windows keep one count for images and one for animations; scene files added to the
  render queue (also `rmb-cli batch`) get the count of their kind.

## [1.10.0] - 2026-12-02

- Scene composition: boolean groups (**+ › Group**), like Mandelbulber's object tree. A
  group combines its members first and the result like one object (add, cut away,
  intersect, smoothly or not); groups can be nested up to four levels.
- Light and object gizmos, the ground grid and axes, the mesh export box and the camera path
  now show in the fisheye and panorama projections and in stereo images (in each eye's half;
  once for anaglyphs), and handles can be dragged there.
- MP4 and MOV movies of 360° and 180° panoramas carry spherical video metadata (Spherical
  Video V1 and V2, with the stereo layout), so video sites and VR headsets play them as VR
  video. Export window: **VR metadata** (on by default for panoramas, can also mark flat
  side-by-side / over-under movies as 3D); `rmb-cli animate --vr-metadata / --no-vr-metadata`.
- Mesh and voxel exports skip empty space: only the blocks of 16³ grid points near the surface
  or inside are sampled, with the same result (it falls back to computing every sample when
  a formula's distance estimates are too large). Grids up to 2048 per side in the export
  window (4096 on the command line); **Skip empty space**, `--dense`. The window and the CLI
  show an estimate of the sampled share, size, memory and time before the export.
- MagicaVoxel exports larger than 256³ become several 256³ models in one `.vox` scene (up to
  2048 per side, shared palette).
- Scenes with imported 3D models render faster: up to about 3x with finely tessellated models
  (the exact distance to the triangles is only searched where the view needs it), with the
  same picture.
- Faster CPU rendering of hybrids and box-like formulas: the whole iteration loop with all
  formulas of the hybrid now runs as one piece of native code (about 1.1-1.6x, e.g. Amazing
  Box 1.5x, MB3D hybrids 1.4x), with the same picture.

## [1.9.0] - 2026-12-02

- Seven more Mandelbulb3D formulas are built in: `_SinApprox`, `_PlusSinApp`, `_MaxClipping`,
  `_hopalm1`, `Ikenagabulb`, `Mandalay-KIFS` and `Msltoe_Sym` (the formula translator now
  handles sign flags kept in integer registers, registers left unusable after a branch,
  different x87 stack depths after a branch, doubles set with two integer moves and loops
  entered at their condition).
- Gizmos: hold Ctrl or Alt while dragging a light or object handle for ten times finer
  movement; switching during the drag does not make the handle jump.
- The main fractal has move, rotate and scale handles in the view like composed objects:
  Ctrl+click it, or tick **Handles in the view** in its Placement section.
- Explore lane: six more presets (Alternating hybrid, Twisted bulb, Deep zoom, Jos Kleinian,
  Sunset sea, Island). Snapshots are saved in the settings folder and kept across sessions;
  right-click a snapshot to remove it.
- Light maps (Lighting › Light maps): up to four panorama images that light the scene by the
  surface normal (image-based lighting), with tint, intensity, occlusion, rotation and a
  cosine-weighted **Spread**; path-traced bounces see the images. Mandelbulb3D light maps
  are imported from `.m3p` files.
- Render queue: mesh and voxel exports as queue jobs (**Add to queue** in the mesh/voxel
  export window; also run by `rmb-cli batch`).
- Render queue: **On network clients** renders image and animation jobs on the network
  render clients, one job after the other; `rmb-cli batch --net` does the same.

## [1.8.0] - 2026-12-02

- **File › Import Mandelbulb3D formulas › Files… / Folder…** (also in Preferences › Formulas)
  imports single `.m3f` files or a whole folder. The formulas go into their own category
  **Imported** and are kept in the formula folder, so they load at every start; `.m3f` files
  copied into that folder load too. Formulas that are built in already are skipped.

## [1.7.4] - 2026-12-02

- With an interface scale other than 100 % the app ran out of GPU memory at start again
  (since the Wayland fix). The preview now waits until egui reports the real window size.

## [1.7.3] - 2026-12-01

- The preview stayed empty (0 × 0) on Wayland sessions; the app now takes the window size
  from egui's screen rectangle, which Wayland reports.

## [1.7.2] - 2026-12-01

- The animation export shows the frame in work with its own progress bar, the finished frames
  and the mean time per frame, like the clients in the network render window.
- **Network** button in the top bar (next to **Export**) opens the network render window.

## [1.7.1] - 2026-12-01

- Formulas can suggest the settings they need: bailout (like Mandelbulb3D's RStop, now also
  read from the translated MB3D formulas), iteration count, a Julia constant and a camera
  view. Choosing such a formula applies them (as the only formula; in a hybrid only a higher
  bailout) and the status bar says what changed. **Reset view** uses the formula's view.
- Box fractals (Amazing Box, ABox Mod Kali, Kali box, Mandelbox 4D, Folding bulb, Bulbox,
  Amazing Surf 2) no longer turn to dust with the default bailout of 4, and the camera no
  longer starts inside them.
- Kali box: Kali's original values (translation, minimum radius, Julia constant) instead of a
  featureless blob; the wrong ABoxModKali import alias is gone (the translated MB3D formula
  handles it). Kaliset: Julia mode with a low bailout instead of a solid ball.
- Jos Kleinian: the limit set now lies between the floor z = 0 and the ceiling z = Klein R,
  and choosing it puts the camera there (before, the camera was inside the solid part).
  Pseudo Kleinian starts inside its halls with 10 iterations. Kaleidoscopic IFS: defaults
  that show a fractal instead of a plain cube.
- The hand-written Amazing Surf was hidden by the MB3D formula of the same name; removed.

## [1.7.0] - 2026-11-30

- Water: shore spray reworked. Instead of white balls, the waves now throw up see-through
  plumes of white water that fan out in jets, lean with the wind and thin out, with fine
  glinting drops around them. Bursts change place from wave to wave; the spray glows when the
  sun shines through it and lies in the shadow of the objects.

## [1.6.1] - 2026-11-30

- Animation: while paused, the panels show and edit the current frame (the blended keyframe
  values at the playhead); changes show in the view at once. A changed frame offers **Key**,
  **Apply to all keys** (writes the changed settings, not the camera, into every keyframe,
  e.g. a new water height for the whole animation) and **Revert**. Replaces the separate
  frame preview and the **Edit** button.

## [1.6.0] - 2026-11-29

- Animation: keyframes at frames like in other 3D programs: scrub to a frame (or type one,
  also after the end), move the camera (the view takes that frame over) and press K or
  **Key**: the keyframe there is updated or a new one inserted.
- Denoiser settings like RWildFire's, shared by saved images, movies, the render window and the
  "Denoised" preview: device (OIDN, CPU, NVIDIA GPU), amount, keep detail, sharpen, OIDN
  quality and supersampling ×2 for saved images and movies. They also appear in the export
  window, and new scenes have the denoiser on.
- Clouds no longer repeat one pattern over the sky at small sizes: their places come from noise
  that does not tile.

## [1.5.2] - 2026-11-29

- Timeline: "Delete flight and keyframes" removes the recorded flight and all keyframes to
  record again from scratch; "Delete all" removes all keyframes (both undoable).
- Fixed: black patches on the water toward the horizon (grazing rays turned into the deep
  water or between the waves); far water now acts as a flat mirror.
- Fixed: a thin ring on the water around objects where the shore waves end.

## [1.5.1] - 2026-11-29

- Fixed: the manual in the help window crashed the app on chapters with characters such as
  `×` or `→` right after formatted text (first in "Scene composition").

## [1.5.0] - 2026-11-29

- Faster plants on the landscape and the seabed (forest demos 2–4x): plants shorter than
  "Full plants down to" pixels (Ray marching, default 30) take a simple, see-through form
  baked from the plant (four thicknesses averaged over the samples, calibrated to the
  plant's real coverage, colors kept); the roots near the camera are cached (ground height
  and where each kind grows), baked in the background.

## [1.4.0] - 2026-11-29

- Landscape object (+ › Landscape): endless mountains and valleys from eroded noise, with
  ridges, warp and terraces; colored by height and slope (sand at the sea, grass, rock with
  layers, snow above a snow line) through the new pattern "Sand, grass, rock, snow"; the
  sea level follows the scene's water; island mode sinks the land into the sea beyond a
  radius. Presets Mountains, Rolling hills, Desert canyons, Island, Alien.
- Plants on the landscape (its Plants section): endless L-system vegetation placed by the
  landscape's zones (grass, sand, rock, snow), a height range above the sea and the
  steepest slope, swaying in the wind; new presets Pine, Broadleaf tree, Bush, Grass tuft,
  Flowers.

## [1.3.0] - 2026-11-28

- Weather (Effects › Background › Sky › Weather): rain (streaks, rings on the water,
  splashes, drops on the lens), snow (flakes, snow cover), hail and ground mist, with wet
  and glossy surfaces; intensity, size, fall speed, wind, colors and reach configurable;
  presets Clear, Drizzle, Downpour, Snowfall, Blizzard, Hailstorm, Morning mist. Falls,
  spreads and runs in animations.
- The sky as environment light (Sky › Environment light, on with "Sun lights the scene"):
  the sky and its clouds light the scene from every direction like an HDRI image (baked
  into a small panorama and an irradiance map); path tracing's bounces see it. "Only the
  sky" leaves the other lights out of renders.
- The sea reaches the horizon: grazing rays that run out of march steps meet the sea's
  mean level.
- Clouds: the layer curves with the planet (Planet radius), so distant clouds sink to the
  horizon; default reach 1000 with steps spaced closer near the camera.
- Thunderstorms (Effects › Background › Sky › Thunderstorm): lightning bolts from the cloud
  base to the ground or the sea (jagged, branching, flickering with several strokes) and
  flashes inside the clouds. Strikes light the clouds from inside and the scene (a line
  light with shadows plus an ambient flash), the water reflects them. Random strikes by
  the clock for animations (rate, sequence, distance range, share of cloud flashes) or one
  fixed bolt for stills (direction, distance, variant, moment).
- Water › Bubble rim: width of the bubbles' mirror rim (0 none .. 1 physical); the default
  is thinner than before, so bubbles no longer look outlined.
- Volumetric clouds (Effects › Background › Sky › Clouds): a cloud layer lit by the sky's
  sun, with coverage, density, type (stratus to cumulonimbus), height, thickness, size,
  detail, darkness, tint, high cirrus, wind and evolution for animations, and a far deck
  that closes the horizon. Presets Fair weather, Cumulus, Overcast, Storm, High cirrus.
  The clouds cast shadows from the sun (light 1), are seen in reflections, the camera can
  fly into them, and the skylight is taken through them (overcast lights the scene grey).
- Fine adjustment: Shift while dragging a slider or number field gives 10 times finer
  steps, Ctrl 100 times finer (relative to the current value, no jump); values show up to
  four decimals. Ctrl in the view makes camera turns, pans and zoom ten times finer, Alt
  the movement keys and the mouse look.
- Sky background (Effects › Background › Sky): an atmosphere lit by the sun for every
  direction — blue by day, sunsets with a blue dusk above (ozone), twilight, stars at night,
  the ground below the horizon. The sun by time of day, latitude and day of the year, or by
  hand; colors of the air and its haze for alien skies; presets Earth clear, Earth hazy,
  Mars, Titan, Alien green, Alien violet. "Sun lights the scene" makes light 1 follow the
  sun (direction, color, intensity) and takes the ambient colors from the sky's and the
  ground's light (the ambient amount scales it); Time-lapse animates the time of day. Fog with
  "Background color" takes the sky's air (aerial perspective, water melting into the sky).
- Plants on any surface: the main fractal and every object but the seabed and the water
  have a Plants section with the seabed's L-system plants. Their places are baked onto the
  surface in the background (spacing, density, patches, growth direction "Upright", "Steepest
  slope", optional region box); moving or animating the object keeps them.
- Faster plants on surfaces: one grid per kind of plant, scanned only within reach (dense
  covers about 2x faster).
- Ray marching › Plant detail: level of detail of plants (branches thinner than a fraction
  of a pixel are left out; off by default).
- Parametric L-systems: symbols with arguments (`F(0.5)`, `+(30)`, `A(l*0.7, w)`), rules
  with parameter names and conditions, errors shown under the rules; presets "Monopodial
  tree" and "Ternary tree".
- Fixed: the tops of seabed plants could take the colors of the next kind of plant (an f32
  rounding of the color value on the GPU).

- Fixed: with see-through water in the scene the whole view was shifted and slightly
  magnified (rays started on the camera's front glass even far from the water); now they
  start there only near the surface, so the fractal looks the same with and without water.
- A scene has one water and one seabed: the add menu offers no second one and they cannot
  be duplicated.
- Faster seabed parts and plants (the search skips grid cells that cannot be nearer and
  looks at the nearest cells first): plants about 3x, the seabed parts about 2x less work
  per distance estimate.
- Water: lens drops leave wet trails on the glass as they run down (Underwater › Drop
  trails).
- Water: bubbles can rise in winding plumes from random vents on the ground and from objects
  marked as bubble sources (Underwater › Bubbles from, Vent spacing, Plume width; object
  setting Bubble source).
- Seabed: rocks, pebbles and swaying seaweed (ribbons in meadows), and a color pattern
  "Sand, stones, seaweed" that colors each part from its own range of the gradient.
- Seabed: plants grown by L-systems (Plants section): presets for kelp, sea fan, staghorn
  coral, algae tuft and fern weed, and an editor for the start string, stochastic rules
  and the turtle settings with a preview; plants sway and have their own colors.

## [1.2.1] - 2026-11-27

- Water: the camera flies into see-through water like into air. The surface no longer slows
  the flight down, and under the water navigation keeps working (no "camera inside the
  fractal" message, no switch to double precision).
- Water: lens drops appear when the camera comes out of the water and dry up within the new
  **Drying time** (shrinking and vanishing one by one); spray near a shore leaves a few.
  **Wet lens** sets them for still images.

## [1.2.0] - 2026-11-26

- Water: new Underwater settings. See-through water bends rays into it (refraction) and the
  camera can dive below the surface; light and sight fade into the water's color with
  distance and depth, red first (filter color, visibility, murkiness, depth darkening). From
  below, the sky shows through Snell's window and the surface mirrors the depths beyond it.
  Water in older scenes stays opaque.
- Water: caustics from the real waves on everything under the water, and light rays (god
  rays) in the water with shafts from the waves and the shadows of objects (settings
  Caustics, Caustic sharpness, Light rays).
- Water: rising air bubbles and floating particles in the water; with the camera at the
  surface the picture splits into the views above and below the water (Lens size).
- Water: flat camera lens (the view under the water magnifies, like underwater cameras) and
  water drops on the lens above the water that run down in animations, soft and out of focus
  or sharp like rain on a window (Drop focus).
- New object Seabed: an ocean floor with rolling hills and sand ripples (goes below the
  water when the scene has one).
- Ray marching: new option "Step minus detail" (Mandelbulb3D's "step sub DEstop"), imported.
- Glow: new setting Offset per distance (Mandelbulb3D's fog offset Z), imported; several
  Mandelbulb3D scenes get their depth glow back.
- Ray marching: new setting Step limit (Mandelbulb3D's ray step limiter), set by Mandelbulb3D
  imports. Fixes "genQuat helix mix" rendering tiny and removes dark speckles in many
  imported scenes; the imported samples also render faster.
- PNG files keep the scene when its texts have characters outside Latin-1 (several
  Mandelbulb3D imports could not be saved as PNG).
- Fixed the GPU shader of scenes with a very large bailout and color on iteration ("spineJulia").
- Mandelbulb3D's `_Cond…` formulas (`_CondItcountR`, `_CondItcountSwitch`, `_CondItcountSwX2`,
  `_CondLyapunov`, `_CondLyapunovEx`), which change the iteration counts of other hybrid slots,
  are available and imported. The formula language has a new statement `setcount(slot, count)`.
- Deep zoom (double precision) with an interpolation hybrid no longer fails to compile its
  shader.
- Background images: new option Smooth (softens the image on load); Mandelbulb3D parameters
  with "smooth background image" now import it.

## [1.1.1] - 2026-11-24

- Water spray: drops fly in arcs, sideways with a direction shared by nearby drops; new
  settings Drop size and Drop size variation.

## [1.1.0] - 2026-11-24

- Water: no more even, repeating pattern in wide views. Waves from long swells down to
  small ripples with random phases, wave speeds like deep water, slowly bending crests and
  wave groups; rarer, higher foam; deeper default color.
- Water breaks on the other objects of the scene: shore waves run in toward fractals,
  primitives and models, steepen and collapse into foam, a foam belt lines the coast and
  drops splash up with every wave (settings Shore waves and Spray; objects just below the
  surface act as shallows).

## [1.0.0] - 2026-11-24

First release.

- 3D fractal explorer and renderer after Mandelbulb3D: GPU ray marching (wgpu, Vulkan /
  DirectX 12 / Metal) with a CPU reference renderer (formulas compiled to native code).
- Hybrid formulas with up to nine slots, a formula language and editor, 478 translated
  Mandelbulb3D formulas, Kleinian and custom distance estimates; import of Mandelbulb3D
  parameters (`.m3p`, clipboard text) and formulas (`.m3f`).
- Scene composition with primitives, object fractals and 3D models (OBJ, STL, PLY, glTF,
  FBX), texture layers, glass, glossy reflections, path tracing, fog with light scattering,
  glow, lens flares, bloom, depth of field with aperture blades.
- Camera projections (fisheye, 360° and 180° panoramas) and stereo (anaglyph, side by side,
  over / under).
- Animation: keyframes, recorded flights, cameraman smoothing, motion blur, sound tracks,
  drivers (expressions, audio-reactive, also for stills).
- Output: PNG 8/16 bit, OpenEXR with passes, tiled renders up to 32768 px, movies through
  ffmpeg, mesh export (PLY, OBJ, STL, with decimation), voxel export (PNG slices,
  MagicaVoxel).
- Render queue, network rendering with automatic discovery and fair load balancing (frames,
  sample ranges or tiles of stills), Intel Open Image Denoise.
- Water as an ocean surface: waves around the wind direction with sharp crests, Fresnel
  reflection of the sky and the scene, sun glints, foam; the waves move in animations.
- Explore lane with presets, random scenes (quality filter), mutations and snapshots.
- User manual in the program and as PDF.
- Packages for Linux (tar.gz, AppImage), Windows (zip) and macOS (arm64, x86_64; unsigned).
