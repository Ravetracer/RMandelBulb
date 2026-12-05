# Scene composition

A scene can hold more than the main fractal: further fractals, basic shapes such as a ground
plane, boxes and spheres, a water surface, and 3D models from other programs. Each of these
**objects** has its own placement and colors, and is combined with the rest of the scene: added
to it, cut away from it or intersected with it, also with smooth blends. This works like
Mandelbulber's "boolean mode", the technique behind many architectural fractal scenes.

![A composed scene](images/composition.png)

## The scene list

The **SCENE** list at the top of the scene panel shows the **Main fractal** and, below it, up to
eight objects. Each object row shows:

- an icon for its kind (fractal, basic shape or 3D model) and its name;
- a sign for its operation: `+` add, `−` cut away, `∩` intersect, `~+`, `~−`, `~∩` for the
  smooth variants;
- an eye button to show or hide the object. Hidden objects are dimmed.

Click a row to edit the object; its settings replace the formulas in the panel below. Click
**Main fractal** to return to the fractal's formulas. In the view, <kbd>Ctrl</kbd>+click selects
the object under the pointer.

With an object selected, the buttons below the list move it up or down, duplicate it or remove
it.

### The order matters

The objects are combined in list order: each one is added to, cut away from or intersected
with **everything above it** in the list. A box that cuts a window into a wall must come after
the wall; a sphere added after that fills the window again.

## Adding objects

The **+** button next to the SCENE title opens a menu:

| Entry | What it adds |
|-------|--------------|
| Fractal | Another fractal with its own formulas, placement and colors. It starts as a small Amazing Box. |
| Plane | A ground: everything below it is solid. Turn it for walls. It starts below the scene with a checker pattern. |
| Box, Sphere, Cylinder, Capsule, Cone, Torus, Hexagonal prism, Triangular prism | Basic shapes. |
| Water | An ocean surface: waves with foam that reflect the sky and the scene, break on the other objects with foam and spray, and move in animations. You can see into it and dive below it. |
| Seabed | An ocean floor: rolling hills and sand ripples. Added with water in the scene, it goes 1.5 units below the water. |
| Landscape | Mountains and valleys with sand, grass, rock and snow. Added with water in the scene, it goes a quarter of its height below the water, so the sea fills the lower valleys. Adding it raises **Max steps** to at least 1000 and **Max distance** to at least 200 (ray marching), so distant mountains show. |
| 3D model… | A model file: OBJ (with its MTL materials), STL, PLY, glTF/GLB or FBX. |
| Group | A boolean group (see "Boolean groups" below). The selected object goes into it. |

New objects appear in front of the camera (the plane and the water below the scene). The
menu is disabled once the scene has eight objects.

## Object settings

| Setting | What it does |
|---------|--------------|
| Name | The name in the scene list. |
| Visible | Includes the object in the scene. |
| Operation | How the object is combined with everything above it (see below). |
| Blend | For the smooth operations: the distance over which the object melts into the others, in world units. Default 0.1. |
| Group | The boolean group the object belongs to (shown only when the scene has groups). |

### Operations

| Operation | Result |
|-----------|--------|
| Add | The object joins the scene. |
| Cut away | The object is cut out of everything before it. |
| Intersect | Only what is inside both the object and everything before it remains. |
| Add smoothly | Like Add, with a rounded, melted seam. |
| Cut away smoothly | Like Cut away, with rounded edges at the cut. |
| Intersect smoothly | Like Intersect, with rounded edges. |

!!! tip
    A large sphere set to **Intersect** keeps only a ball-shaped piece of the fractal. A box set
    to **Cut away** opens the fractal like a cross section.

## Boolean groups

A group combines its members first and then treats the result like one object, the way
Mandelbulber's object tree does. That makes shapes like "a box with a hole, added to the
fractal" possible: without a group, the cut would also go through the fractal.

- **+ › Group** adds a group (up to eight per scene); the selected object goes into it, and
  objects added while the group is selected go into it too. An object's **Group** setting
  moves it in or out.
- The scene list shows each group where its first member is, with its members indented below.
  The arrows move an object up or down among the members of its own group.
- Inside a group, the members are combined in list order; the first member starts the group,
  so its operation does not count.
- Click a group to edit it: **Name**, **Visible** (hides the group with all its members),
  **Operation** and **Blend** (how the group's result is combined with everything above it)
  and **In group**, which nests it in another group (up to four levels).
- **Remove group** deletes the group; its members and nested groups move to the group around
  it.
- **Middle X, Y, Z** show the middle of the group's members (the mean of their positions);
  dragging one moves the whole group, members of nested groups included.
- A selected group has handles in the view like an object (see "Placement and gizmos"
  below), at its middle: **Move** shifts all members, **Rotate** turns them around the middle
  (positions and the members' own turns), **Scale** (center handle only) scales their
  distances to the middle and their sizes. The members keep their arrangement.

!!! tip
    For a carved object: put the object and the cutting shape (set to **Cut away**) into one
    group, then set the group to **Add** or **Add smoothly**.

## Placement and gizmos

The **Placement** section of an object:

| Setting | What it does |
|---------|--------------|
| X, Y, Z | Position along the world axes. **In front of the camera** moves the object to the middle of the view. |
| Turn X, Y, Z | Rotation in degrees, about x, then y, then z. A double-click sets 0. |
| Scale | Size as a whole. |
| Stretch X, Y, Z | Extra size along the object's own axes (1: none). A double-click sets 1. |

The selected object also has **handles** in the view. **Move**, **Rotate** and **Scale** in the
top bar choose which:

![Object handles in the view](images/gizmos.png)

| Mode | Handles |
|------|---------|
| Move | Arrows along the world axes; drag one to move along it. Drag the center square to move in the plane facing the camera; with <kbd>Shift</kbd> toward or away from the camera. |
| Rotate | Rings about the object's own axes; drag around the center to turn. |
| Scale | Handles on the object's own axes stretch it along that axis. Drag the center to scale it as a whole: right or up makes it larger, left or down smaller. |

While you drag, a small label shows the values. Hold <kbd>Ctrl</kbd> or <kbd>Alt</kbd> during
the drag for ten times finer movement; pressing or releasing the key during the drag does not
make the object jump. On desktops that move windows with <kbd>Alt</kbd>+drag (KDE Plasma 5, for
example), press <kbd>Alt</kbd> after the drag has started. The main fractal has the same
handles: <kbd>Ctrl</kbd>+click it in the view, or tick **Handles in the view** in its
**Placement** section (chapter 5).

## Repetition

The **Repetition** section turns an object into a grid of copies:

| Setting | What it does |
|---------|--------------|
| Spacing X, Y, Z | Distance between the copies along the object's own axes, in its own units (before the scale). 0: no copies along that axis. |
| × (next to a spacing) | Copies on each side of the original. 0: endless. |

Keep the spacing larger than the object, or the copies cut into each other. Endless repetition
of a box or a column gives whole cities or forests at the cost of a single object.

## Shapes

Each basic shape has a section with its size, measured before the object's scale. Shapes
stand upright along their own z axis.

| Shape | Settings |
|-------|----------|
| Plane | None: everything below it is solid. |
| Box | Width, Depth, Height, Rounding (radius of the rounded edges) |
| Sphere | Radius |
| Cylinder | Radius, Height, Rounding |
| Capsule | Radius, Height (from end to end, the round ends included) |
| Cone | Bottom radius, Top radius (0: pointed), Height |
| Torus | Ring radius, Thickness (radius of the tube) |
| Hexagonal prism | Radius (from the axis to the middle of a side), Height |
| Triangular prism | Side, Height |
| Water | See below. |
| Seabed | Hills (height of the hills), Hill size (how far apart the largest are), Ripples (height of the sand ripples), Ripple length (their distance), Ripple direction (degrees; match the water's wave direction). Colored by height: lighter ripple crests. |

### Water

The water is an ocean surface made of many waves, from long swells down to small ripples.
They run around the wind direction (small ones spread wider), long waves faster than short
ones as on the sea, and their crests are pulled sharp. Over large distances the crests bend
and the sea gets calmer and rougher in turns, so a wide view does not repeat. The sea reaches the horizon: rays that skim it so flatly that the ray marcher would need
too many steps meet its mean level directly. It reflects the sky and the scene by itself, like real water: little when you look
straight down, almost a mirror at grazing angles. The material's **Reflection** (Color tab)
is not needed for it, and the rest of the scene keeps its own setting. With a planet in the
scene, the water becomes the planet's sea (see Planet below).

![The sea from above and close to the surface](images/water.jpg)

| Setting | What it does | Start value |
|---------|--------------|-------------|
| Wave height | Height of the largest waves. | 0.08 |
| Wave length | Length of the largest waves (across the wind a bit shorter). | 2 |
| Choppiness | Shape of the crests: 0 = round swell, 1 = like the sea, 2 = very choppy. | 1 |
| Detail | Number of waves (4–64), from long swells to small ripples: more give a richer sea and cost speed. | 32 |
| Direction | Wind direction in degrees; the waves run mostly along it. | 0 |
| Foam | White, broken foam on the highest crests, streaked along the wind. | 0.3 |
| Shore waves | Waves running in toward the other objects and breaking on them, with foam along the coast (0 = none, 2 = strong surf). | 1 |
| Spray | White water bursting up where the waves hit the objects: plumes that fan out in jets, drift with the wind and thin out while the wave runs back, with fine drops glinting around them (0 = none, 2 = high, wide bursts; needs shore waves). The spray is lit by the sky and by the first directional light (the sun), including that light's shadow, so it glows when the sun shines through it. | 1 |
| Drop size | Size of the spray drops (0.2–3); above 1 the plumes also stand farther apart. | 1 |
| Drop size variation | How much the drop sizes differ: 0 = all alike, 1 = mostly tiny with a few full-size ones. | 0.5 |
| Reflection | How strongly the water reflects (1 = like water, 2 = twice as much). | 1 |
| Speed | How fast the waves move in animations (per second; 0 = still). Long waves run faster than ripples. | 1 |
| Time | The moment of the waves: another value shows another wave pattern in a still image. Animations add the speed per second to it. | 0 |

Opaque water (**See-through** off, see below) takes the color of its body from its own colors
(its material): it gets brighter on the crests, where the light shines through the waves.
Dark blue-green colors look like deep sea; lighter, greener ones like shallow water.
See-through water gets its color from the **Underwater** settings instead and uses the
material only for the foam's highlights. The sun shows as sharp glints on the waves.
The water looks best under a bright sky: it reflects the background (chapter 12), so a blue
sky gradient and a low light give the contrast of open sea.

#### Waves on the shore

The water knows how far every point of it is from the rest of the scene: fractals, other
primitives and models. Near them, shore waves run in toward the coast, growing shorter,
steeper and higher, and collapse into foam right at it; a belt of foam lines the coast. Each
time a wave reaches the coast, drops splash up and fly in arcs: up, sideways and back down.
Their direction comes from slow noise around the wind direction, so nearby drops fly
together while their heights, sizes and moments stay random. Everything moves with the
waves in animations. Objects just below the surface count as shallows: the waves break over
them too.

![Waves breaking on a fractal: foam and a spray plume lit by the low sun](images/water-shore.jpg)

!!! note
    The water is the last object combined into the scene, whatever its place in the list,
    so it sees all others. The surf reaches out about half a wave length; a fractal's
    distance estimate is often smaller than the real distance, so around fractals it can
    reach a bit farther. Shore waves and spray cost some speed near the coast. The spray is a
    see-through volume, not a surface: it does not cast shadows and is not picked by clicks.

#### Under water

New water is **see-through**: rays bend into it at the surface (refraction) and the camera can
dive below it. Everything in the water fades into the water's color with distance, red
first, then green, as in real water; light from above gets weaker and bluer with depth, so
deep parts of a fractal turn dark blue-green. From below, the sky shows through a bright
circle above the camera (Snell's window); beyond it the surface is a mirror that reflects
the depths (total internal reflection). Shadows and occlusion pass through the water; the
light that reaches a point under it is weakened by the way it travels through the water.

![The same scene from above the water and from below it](images/water-underwater.jpg)

The waves focus the sunlight into **caustics**: bright, moving lines on everything under
the water (fractals, objects, the ground). They come from the real waves, so they move with
them in animations and grow coarser and softer with depth. The same light, scattered by the
water, shows as **light rays**: shafts that come down from the waves, cut by the shadows of
the objects in the water. They are brightest when you look toward the light.

![Light rays in the water, looking up toward the sun](images/water-rays.jpg)

Air **bubbles** rise through the water: clear spheres with a bright rim (where the water
reflects all light back) and the sun as a glint. They are spread evenly, or with **Bubbles
from › Vents and sources** they rise in dense, slowly winding plumes: from random vents on
the ground (**Vent spacing**) and from every object whose **Bubble source** box is ticked
(an object's settings, next to Visible). A plume rises from wherever its column meets the
ground or an object, so it never needs to know the height of the ground. Tiny **particles** float in it and catch the
light. Both move in animations.

With the camera right at the surface, the waterline crosses the camera's front glass (**Lens
size**): the picture splits into the view above and below the water, along the waves, with a
dark line where the water clings to the glass. The waves move the line up and down in
animations. A **flat lens** magnifies the part under the water, as with real underwater
cameras. When the camera comes out of the water, drops cling to the glass: each one a tiny
lens that shows the view upside down, sliding down the glass. Within the **Drying time** they
shrink and vanish one by one; flying close to a shore where spray flies leaves a few as well.
Running down, a drop leaves a thin wet trail above it (**Drop trails**) that smears the
view a little. Animations and the preview work this out from the camera's path; for a still
image set **Wet lens**. Drops on a camera lens are out of focus (soft, bright blobs); **Drop focus**
makes them sharp, like rain on a window.

The see-through water does not slow the camera down: fly into it from above and dive like
through air. Only the fractal and the other objects set the flying speed.

![Half above, half below the water](images/water-waterline.jpg)

The **Seabed** object is the ground under the water: rolling hills and sand ripples, with
partly buried rocks, flat pebbles and meadows of seaweed that sway in animations (**Sway**,
**Sway speed**; **Sway time** picks the moment in a still image). New seabeds use the color
pattern **Sand, stones, seaweed**, which takes the parts' colors from ranges of the
object's gradient: sand 0-0.45 (dark to light by height), stones 0.5-0.75, seaweed 0.8-1
(root to tip). Edit those stretches of the gradient to recolor a part.

The **Underwater** section of the water object holds the settings:

| Setting | What it does | Start value |
|---------|--------------|-------------|
| See-through | Rays pass through the surface, the camera can dive. Off: opaque, reflecting water (scenes from older versions). | on |
| Refraction index | How much rays bend at the surface (water 1.33; 1 = not at all). | 1.33 |
| Water color | Color of deep water near the surface: what distant things fade into. | dark blue-green |
| Filter color | Color white light keeps after the visibility distance: darker channels fade faster. | red low, blue high |
| Visibility | Distance (scene units) after which light is filtered down to the filter color. | 3 |
| Murkiness | Fading of all colors alike, like floating particles (0 = clear, 1 = murky). | 0.25 |
| Depth darkening | How much the light from above weakens with depth (0 = equally bright at every depth). | 1 |
| Caustics | Light focused by the waves into moving bright lines on everything under the water (0 = none, 1 = natural, 2 = strong). Also shapes the light rays. | 1 |
| Caustic sharpness | 0 = soft, wide patches; 1 = fine, sharp lines. | 0.5 |
| Light rays | Sunlight scattered in the water: shafts from the waves and the shadows of objects, brightest looking toward the light (0 = none). | 0.4 |
| Bubbles | Air bubbles rising in the water (0 = none, 1 = many). | 0.2 |
| Bubble size | Size of the largest bubbles (scene units). | 0.012 |
| Bubble rim | Width of the bubbles' silvery rim: 0 none, 1 physical (seen from the water an air bubble mirrors everything over its outer quarter, which can look like a drawn outline). | 0.35 |
| Bubble speed | How fast the bubbles rise in animations (units per second). | 0.25 |
| Bubbles from | Everywhere: spread evenly. Vents and sources: plumes from random vents and from objects marked as bubble sources. | Everywhere |
| Vent spacing | Mean distance between the random vents (0 = none, only the source objects). | 1 |
| Plume width | Width of a bubble plume (scene units). | 0.08 |
| Particles | Tiny floating particles that catch the light (0 = none, 1 = many). | 0.15 |
| Particle size | Size of the particles (scene units). | 0.0025 |
| Time | The moment of the bubbles and particles; animations add one per second. | 0 |
| Lens size | Size of the camera's front glass: with the camera at the surface the picture splits into the views above and below the water (0 = no split). | 0.2 |
| Flat lens | The front glass is flat, like most underwater cameras: everything under the water looks 1.33 times larger. Off: a dome glass. | on |
| Lens drops | Water drops on the glass after the camera comes out of the water (and a few from spray near a shore), each showing the view upside down; they run down the glass and dry up (0 = none, 1 = many). | 0.4 |
| Drop trails | Wet streaks the drops leave above them as they run down; they smear the view a little (0 = none). | 0.6 |
| Drying time | Seconds the drops take to dry up after the camera left the water. | 5 |
| Wet lens | How wet the glass is in still images (0 = dry, 1 = just out of the water); animations and the preview add the drops from the camera's path. | 0 |
| Drop focus | 0 = soft, bright blobs (drops on a camera lens are out of focus); 1 = sharp drops with dark rims and highlights, like rain on a window. | 0 |

!!! note
    A scene has one water, one seabed and one landscape: once there is one, the add menu
    offers no second one. (Older scenes with several water objects still load; only the first
    see-through one is a medium you can dive into, further ones are surfaces.) The depth is measured from the open sea's surface, without
    the shore waves. **Bounces** in the Color tab sets how many reflections and passes
    through the surface a ray follows (default 2).

!!! note
    Caustics and light rays come from directional lights and lights above the water; a
    light under the water lights its surroundings without them. Light rays cost a shadow
    ray per sample, and need more samples than the rest of the image to get smooth.

!!! tip
    For a scale to start from: the visibility is the distance at which the red of an
    object is almost gone. A visibility of a few times the fractal's size gives clear
    tropical water; less than its size gives a murky lake.

### Landscape

The **Landscape** object is land around the fractals: mountains and valleys from eroded
noise, everything below the surface solid, endless in all directions (or an island).
**Preset** sets the relief and the colors together (the seed stays): *Mountains*, *Rolling
hills*, *Desert canyons* (terraced cliffs with layered rock), *Island* and *Alien*.

| Setting | What it does |
|---------|--------------|
| Height | Height of the highest mountains above the lowest valleys. |
| Size | How wide the largest mountains and valleys are. |
| Detail | Layers of finer bumps (3 = smooth shapes, 10 = rough down to small stones). |
| Erosion | Smooth valley floors, sharp slopes and gullies where the land is steep. |
| Ridges | Sharp crests instead of round tops. |
| Warp | Bends the mountains sideways into winding shapes. |
| Terraces | Height of terrace steps (0 = none): flat shelves with steep risers, like mesas. **Terrace sharpness** makes the risers soft (0) or cliffs (1). |
| Seed | Another number gives another landscape with the same character. |
| Sea level | Height of the sea for the colors. With water in the scene, the water's level is used. |
| Sand | How high the sand reaches above the sea level (beaches; deserts with large values). |
| Snow line, Snow | Height above which snow lies, and how steep it holds (0 = no snow). |
| Rock slope | Slope above which bare rock shows instead of grass, sand or snow. |
| Island radius, Coast width | Island mode: beyond the radius the land sinks below the sea over a jagged coast. 0 = endless land. |

All heights are in the object's own units (the object's scale enlarges everything). New
landscapes use the color pattern **Sand, grass, rock, snow**, which takes the colors from
ranges of the object's gradient: sand 0-0.2 (wet to dry), grass 0.25-0.5 (lush low down,
dry higher up, in patches the size of **Pattern size**), rock 0.55-0.75 (with layers), snow
0.8-1. Edit those stretches of the gradient to recolor a part. Water breaks on the
landscape's shore like on any other object, and the weather's snow cover and wet surfaces
work on it too.

![Desert canyons with terraced cliffs](images/howto-canyons.jpg){: .half}

![An island in the sea](images/howto-island.jpg){: .half}

#### Plants on the land

The landscape's **Plants** section grows L-system plants on the land, endlessly in every
direction, like the seabed's (see Plants below for the L-system itself). **Add plant** lists
the land presets first: *Pine* (a conifer with whorls of drooping branches), *Broadleaf
tree* (a round crown), *Bush*, *Grass tuft*, *Flowers*, and the two parametric trees. Up to
four kinds grow at once. Besides density, clumping, spacing, height and sway, each kind
picks where it grows:

| Setting | What it does |
|---------|--------------|
| Grows on | The zones of the landscape's colors: Grass (default), Sand, Rock, Snow. The zones follow the same rules as the colors, so trees never stand on bare rock or snow unless allowed. |
| Lowest height, Highest height | Plants only above or below a height above the sea level (a tree line). |
| Steepest slope | Plants only where the land is at most this steep (degrees; 90 = anywhere). |

**Sway speed** and **Sway time** above the list time the swaying in the wind.

![Pines, bushes and flowers on the hills](images/howto-forest.jpg)

!!! note
    Plants on land are the most expensive part of a landscape. Distant plants (below **Full
    plants down to**, ray marching; 30 px by default) are drawn in a simple, see-through
    form, and the ground under the plants near the camera is kept in a cache, which makes
    forests 2–4 times faster than drawing every plant in full. Few kinds and wider spacings
    still help most.

!!! tip
    Large landscapes look best with the object scaled up (2-4) and the fractal floating over
    a valley. Rays that skim the land toward the horizon need many steps: if distant
    mountains show holes or the sky shines through cliffs, raise **Max steps**.

### Planet

The **Planet** object is a whole world: a sphere with continents, mountains and sea floors
from eroded noise in three dimensions (no seams, no poles), the landscape's colors, and air
around it. Seen from space it shows a glowing blue rim, a faint haze over the day side and a
dark night side; seen from inside the air the same air gives a blue sky by day and red
sunsets. **Add › Planet** puts one in front of the camera, three radii away, adds a sea when
the scene has no water yet, turns the background into space (the **Sky** background, see
below) with the sun lighting the scene, and raises **Max steps** to at least 1000 and **Max
distance** to at least 20.

**Preset** sets the relief, colors and air together (the seed and the radius stay):
*Earthlike*, *Ocean world* (island chains), *Desert* (no sea, thin dusty air), *Ice world* and
*Alien* (a violet sky).

| Setting | What it does |
|---------|--------------|
| Radius | Radius of the mean ground. All heights below are measured from it. |
| Height | Height of the highest mountains above the deepest sea floor. The Earth's is about 0.003 of its radius; the presets use about ten times more, so the relief shows from space. |
| Size | How wide the largest land masses are. |
| Detail | Most layers of finer relief (24 = down to about an eight-millionth of the size: centimetres on the presets). |
| Roughness | How strong the fine relief is against the large shapes. |
| Erosion, Ridges, Warp, Seed | As for the landscape. |
| Sea level | Height of the sea above the radius. The scene's water becomes the planet's sea at this height. |
| Sand, Snow line, Snow, Rock slope | As for the landscape, heights above the radius. |
| Polar caps | Snow and ice toward the poles (the object's z axis), down to 30° latitude at 1. |

The planet draws only the relief a pixel can show: layers whose features are shorter than
two pixels are left out where the camera is far away, so a planet seen whole renders about as
fast as a sphere, and the detail grows as the camera comes closer.

The graphics card computes the planet relative to the camera, so the ground stays sharp
however close you come: standing a metre above it, stones and cracks a few centimetres
across still show (with Detail 24). Scenes saved with an older version keep their Detail
of 16, whose finest relief is a few metres on the presets; raise it for close-ups.

#### Fractal relief

The **Fractal relief** section lays a Julia or Mandelbrot set on the planet. The complex plane
wraps around the sphere: the plane's center sits on the object's x axis, and the far outside
meets on the opposite side, so there is no seam. The set becomes a high plateau, its
filaments become mountain ridges, and the land far from it sinks toward the sea floor. This
shape adds to the noise relief, which still brings the detail.

| Setting | What it does |
|---------|--------------|
| Amount | Height of the fractal relief as a share of Height (0 = off). Around 0.5 the set blends with the noise relief; from 1 on its shape dominates, and its plateau may rise above the snow line. |
| Mandelbrot set | The Mandelbrot set instead of a Julia set. |
| Julia constant re, im | The Julia set's constant. Constants inside the Mandelbrot set give one connected land; constants outside it give scattered islands. |
| Center re, im | The point of the plane at the relief's center. |
| Zoom | 1: a set of radius 2 fills a hemisphere. Larger values enlarge a part of the plane. |
| Ridge width | How far the ridges and the coast reach from the set, as a share of the radius. |
| Iterations | More iterations give finer filaments near the set. |

The set is prepared once per setting as a map of the whole planet, with texels of about a
sixth of a degree (1.5 km on the presets). Changing a setting prepares it again,
which takes a moment. Finer shapes than that come from the noise relief.

#### Plants on the planet

The planet's **Plants** section grows the same plants as a landscape (see Plants on the land),
all around the planet. Its lengths are metres: height, spacing and the height range above
the sea level. **Add plant** and **Add model** give each kind a size in metres (a pine 20 m
tall, grass tufts of half a metre). The zones are the planet's colors (Grass, Sand, Rock,
Snow), so trees stay off bare rock, snow and polar caps unless allowed. **Sway speed** and
**Sway time** time the swaying in the wind.

The plants stand on a grid fixed to the ground: one per face of a cube around the planet,
bent to the sphere, so the grid's cells vary in size by up to about a third between a face's
middle and its corners. Close to the camera the ground under the plants is kept in a cache,
as on a landscape.

!!! note
    Plants are only worth their cost near the ground: from orbit they are far below a pixel.
    Few kinds, wide spacings and **Full plants down to** (ray marching) keep renders on the
    ground fast.

#### The sea

With a planet in the scene, the first water object becomes its sea: a sphere around the
planet's center at its **Sea level**, whatever the water's own position. The water keeps its
waves, foam, reflection and its own scale, so its wave length stays in the water's units. A
planet's sea is opaque: the **Underwater** settings, spray and the sea to the horizon apply
to flat water only. Waves far smaller than a pixel only roughen the sea's reflection; for a
planet of radius 1, waves of 0.0002 height and 0.004 length (the sea **Add › Planet** makes)
suit views from space down to a low orbit.

#### Atmosphere

The **Atmosphere** section sets the air. It is lit by the scene's first directional light
(the sun), which also loses light and turns red on its way through the air to the ground
near the night side.

| Setting | What it does |
|---------|--------------|
| Air | Turns the air on or off. |
| Thickness | Height of the air as a share of the radius. Thicker air gives a wider rim. |
| Density | Amount of gas (1 = like the Earth's air): deeper blue skies, redder sunsets. |
| Haze | Dust and droplets low down: a whiter sky, a halo around the sun, hazy distances. |
| Tint | Color of the scattering compared to the Earth's air. White gives a blue sky; other colors make alien skies. |
| Brightness | Brightness of the light the air scatters. |
| Night light | Ambient light left on the night side, as a share of the scene's ambient light. |
| Steps | Samples along each ray through the air: more give smoother skies near the horizon. |

![A planet from space](images/howto-planet.jpg)

![The air's rim from a low orbit](images/howto-planet-rim.jpg){: .half}

![The sky and the haze from a plane's height](images/howto-planet-sky.jpg){: .half}

#### Space, clouds and weather

With a planet in the scene, the **Sky** background (Effects) becomes space: the sun disk, the
stars, the moon and the Milky Way, without the flat sky's air and ground. The planet's own
air colors the sky instead, and the stars fade under the day sky when the camera is low in
the air. **Sun lights the scene** places light 1 on the sky's sun (its **Manual** direction is
the easiest to work with) and takes the ambient light from the planet's day sky, dimmed on
the night side. The flat sky's atmosphere settings do not apply around a planet. The
**Environment light** works near the ground (below 50 km): the sky, the clouds and the sunlit
ground around the camera light the scene like an HDRI image, taken where the camera is and
taken again every 2 km it moves; higher up the day sky lights the planet from above.

- **Clouds** form a shell around the planet. Their **Height**, **Thickness**, **Size** and
  **Wind speed** are kilometres of the planet (its radius counts as 500 km, which matches the
  relief's heights), so the presets keep their look on a planet of any size. From space the
  clouds gather into swirling weather systems, stretched along the latitudes: more over the
  equator and the middle latitudes, fewer in the dry belts between them. Where a cloud is
  smaller than a pixel, the clouds blend into white areas as dense as the share of the sky
  they cover, so a planet seen whole stays calm. The sun reaches them through the air: they
  turn golden and red along the night side's edge and dark beyond it, and they cast their
  shadows on the ground.
- **Cirrus** forms a thin shell of streaks above the clouds, in patches stretched along the
  latitudes: in front of the clouds seen from space, behind them seen from the ground. From
  far away the streaks blend into a faint veil.
- **Aurora** (sky › Night) rings both poles: curtains from 20 km up, glowing over the night
  side seen from space and overhead from the ground near the poles. **Ring size** sets how
  far the rings lie from the poles (1 = 7°), **Ring width** their width (1 = 2°) and
  **Curtain height** the curtains' height in 20 km.
- **Lightning** (sky › Thunderstorm) strikes around the ground near the camera: its
  distances, width and bolt top are kilometres of the planet, and every bolt ends on the
  ground or the sea under it. Random strikes stay in place while the camera flies; a
  **Fixed** bolt is placed from the ground under the camera (**Direction** in degrees from
  east).
- **Weather** falls around the camera on the ground under it, when the camera is below the
  clouds (without clouds: in the lower quarter of the air). Its lengths are metres of the
  planet; the mist's **Mist base** is measured from the sea level. Wet ground, snow cover and
  rain rings follow the curve of the planet.

#### City lights

With **Window lights** on (Effects), the planet gets city lights instead of windows: clusters
of lights on the low land, most of them near the coasts, none on the sea, the mountains or
the ice. With **At dusk** they come on where the sun sets on the planet, so the night side
glows and the day side stays dark. From space they blend into a glow of their mean light;
closer, single lights appear. **Lit** sets how many there are, **Brightness**, **Variation**,
**Warm** and the two colors their light, **Seed** another pattern.

![Clouds from space, golden at the night side's edge](images/howto-planet-clouds.jpg){: .half}

![City lights on the night side](images/howto-planet-night.jpg){: .half}

!!! tip
    The main fractal stays where it is: make the planet large enough to hide it inside, or
    place the planet beside it. With your own lights instead of the sky's sun, turn **Camera
    relative** off for the first one, or the day side follows the camera around the planet.

### Plants

The seabed grows plants: **Plants › Add plant** offers kelp, sea fans, staghorn coral,
algae tufts and fern weed. Each kind is grown by an **L-system**: a start string is
rewritten by rules a number of times, then a turtle draws the result as branches and
leaves. The seabed places copies of the plant on the ground, each turned, sized and
swaying on its own, and colors them with the kind's own branch and leaf colors (root to
top). Up to four kinds grow on one seabed.

![Kelp, algae tufts and seaweed on the seabed](images/seabed-plants.jpg)

| Setting | What it does |
|---------|--------------|
| Density | Share of the places on the ground with a plant. |
| Clumping | 0 = spread evenly; 1 = only in patches. |
| Spacing | Distance between neighbouring plants; raised automatically for wide plants. |
| Height | Height of the tallest plants; Size variation makes some smaller. |
| Sway | How far the plants sway; timed by the seabed's Sway speed and Sway time. |
| Branch colors, Leaf colors | Colors at the root and at the top. |
| Start, Rules, Generations | The L-system (see below). |
| Angle, Angle variation | Turning angle of the turtle and its random change per turn. |
| Branch length, Thinning | Length and radius of a side branch relative to its parent. |
| Thickness | Radius of the stem relative to a segment's length. |
| Leaf length, Leaf width | Size of the leaves relative to a segment. |
| Tropism | Bends every segment up (like kelp held up by floats) or down (drooping). |
| Variant | Another random variant of the same plant. |

The turtle reads these symbols; all others (A, B, …) draw nothing and serve as growing
tips in the rules:

| Symbol | Meaning |
|--------|---------|
| `F` | Draw a branch segment forward. |
| `f` | Move forward without drawing. |
| `+` `-` | Turn left / right. |
| `&` `^` | Pitch down / up. |
| `\` `/` | Roll left / right. |
| `[` `]` | Start / end a side branch (shorter and thinner). |
| `!` | Make the branch thinner. |
| `L` | Add a leaf. |

The bar `|` turns the turtle around.

![The sea fan's L-system: start string, rules with weights, turtle settings and the preview from the side and from above](images/plants-editor.png){: .half}

Several rules for the same symbol make a **stochastic** L-system: each time one of them is
picked at random by its weight, so every generation branches a little differently. The
preview under the settings shows the plant from the side and from above, with its number
of segments.

### Parametric L-systems

Symbols can carry **arguments**: `F(0.5)` draws a segment of length 0.5, `+(30)` turns by
30° (also `-`, `&`, `^`, `\`, `/`), `!(0.02)` sets the branch radius and `L(0.1)` adds a
leaf of that length. An argument replaces the setting the turtle would use otherwise
(Angle variation still applies to the angles).

A rule names the arguments of its symbol in the field between the brackets, for example
`l, w`, and computes the arguments of its replacement from them:

| Symbol | ( ) | if | → |
|--------|-----|----|---|
| `A` | `l, w` | | `!(w)F(l)[&(45)B(l*0.6, w*0.7)]/(137.5)A(l*0.9, w*0.7)` |
| `B` | `l, w` | `l >= 0.08` | `!(w)F(l)[-(45)B(l*0.6, w*0.7)]B(l*0.9, w*0.7)` |
| `B` | `l, w` | `l < 0.08` | `L(0.12)` |

Every generation the branches get shorter and thinner by the factors; once they are shorter
than 0.08 the second rule for `B` no longer applies and the third turns the tip into a leaf.
The **condition** (the *if* field) may use comparisons (`< <= > >= == !=`), arithmetic and
functions such as `min`, `max` and `sin`; only the rules whose condition holds are picked
among. A rule without names replaces its symbol whatever its arguments, so the classic and
the parametric style mix. The start string may carry arguments too (`A(1, 0.06)`).

The presets **Monopodial tree** and **Ternary tree** are parametric: the first grows a stem
with alternating side branches, the second three branches per node, its old branches
growing longer (`F(l) → F(l*1.109)`) and thicker (`!(w) → !(w*1.732)`) every generation.

![The parametric trees on a ground plane (Plants on the plane, in a region box)](images/plants-trees.jpg)

When something in the start string or a rule cannot be read (a bracket not closed, an
unknown name), a warning under the rules names the rule.

!!! tip
    Plants make renders near the ground slower: every segment counts. Keep the generations
    low enough that the preview stays under a few hundred segments, and use Density and
    Spacing for a full meadow rather than bigger plants.

### Plants on any surface

The same plants grow on every other surface too: the main fractal (its **Plants** section
below **Placement**) and every object except the seabed and the water (their **Plants**
section). Algae on a Mandelbulb, coral on a Menger sponge, kelp on a sphere or on a 3D
model: everything the seabed's plants can do, with the same presets, settings and editor.

![Algae tufts and sea fans grown on the Mandelbulb](images/plants-cover.jpg)

A fractal has no ground to stand on that can be looked up quickly, so the places of the
plants are **baked**: once, in the background, RMandelbulb3D searches the surface for
roots, one per **Spacing**, and remembers each root's position and direction. The section
shows how many plants were placed, or the progress while it searches. It searches again
when the surface or the placement settings (Density, Clumping, Spacing, Upright, Steepest
slope, Variant) change; Height, colors, the L-system and the sway do not need a new search.
Moving, turning or animating the object never does: the roots move with it.

![The Plants section of the main fractal](images/plants-cover-panel.png){: .half}

Two settings exist only here:

| Setting | What it does |
|---------|--------------|
| Upright | Direction of growth: 0 = straight out of the surface, 1 = straight up (the object's own up axis). Plants never grow into the surface: under overhangs they lean out. |
| Steepest slope | Plants grow only where the surface is at most this steep, in degrees from facing up: 30 for moss on the tops only, 90 up to vertical walls, 180 everywhere. |

And for the whole section:

| Setting | What it does |
|---------|--------------|
| Fit to the surface | Plants grow on the whole surface (within ±64 units). Off: only inside a box (**From**, **To**, in the object's own coordinates). Use the box for endless shapes such as the plane, or to keep plants to one part. |
| Sway speed | How fast the plants sway in animations. |

![Kelp and staghorn coral on a sphere next to the overgrown bulb](images/plants-cover-ball.jpg)

!!! note
    On large surfaces a small spacing makes very many plants. The search stops at 250 000
    plants and raises the spacing instead; the section then says so. Plants on the main
    fractal are not drawn in deep zooms (double precision). Plants grow on the object's own
    surface: when a later object cuts that part away, its plants stay.

!!! tip
    Many plants make renders slower, mostly where many small ones grow close together and
    in the shadows and ambient occlusion around them. **Ray marching › Plant detail**
    leaves out branches thinner than a fraction of a pixel: a faster preview, at the cost of
    the finest twigs.

!!! tip
    Mesh exports include the plants. For a lush look, combine a dense low kind (algae tuft,
    spacing about half its height) with a few tall ones (sea fan, kelp) at a larger spacing.

### Plants from the model library

Next to the L-system presets, **Add model** offers the built-in model library: about 90
low-poly plants, bushes, flowers, grass tufts, ferns, palms, pines and rocks with their
textures, shown as thumbnails by category (hover one for its name). A model works everywhere
an L-system plant does: on the seabed, on a landscape and on any surface, with the same
placement settings (Density, Clumping, Spacing, Height, Size variation, Sway, and on land
the zones, heights and slope). Its colors come from its texture, so the color and L-system
settings are hidden; **Model** shows the model and picks another one.

![The model picker: trees and plants as thumbnails; the hover text names the model and its license](images/model-picker.png)

![Grass, bushes, palms and a rock from the model library on a ground plane](images/model-plants.jpg)

Leaves of low-poly plants are drawn on flat cards with transparent parts. For every such
texture RMandelbulb3D keeps how far each point is from the nearest opaque part, so rays pass
through the empty parts of the cards in a few large steps instead of stopping at every card.
Far plants take the simple, see-through form like L-system plants (**Ray marching › Full
plants down to**), with the model's colors.

!!! tip
    A model with a few hundred triangles is usually faster than an L-system tree of similar
    size, which needs thousands of segments for a full crown. Use models for forests and
    meadows, and L-systems where you want to shape the plant yourself.

The models come from OpenGameArt.org and are public domain (CC0), except "Fern", "Fern 2"
and "Free Palm" by Yughues (CC-BY, <https://yughues.artstation.com>) and "Palm Tree V2" by
Nobiax / Yughues (<https://nobiax.deviantart.com>); **Help › About** lists them too.

## Fractal objects

A fractal object has the same hybrid chain, formula parameters, **Iteration** settings and
**Two chains** (DE combination and interpolation) as the main fractal (chapter 5), including
the slot settings, the 4D rotation, **Min iterations** and the **C factor**. Only **Inside**
and deep zooms (double precision) belong to the main fractal. The formula editor works on the selected slot of the fractal you are editing.

## Materials

The **Material** section of an object:

- **Own colors** off: the object uses the main fractal's colors (Color tab).
- **Own colors** on: the object gets its own gradient, glow bands, mapping and texture layers.
  The gradient and texture layers work like those of the main fractal (chapter 11).

| Setting | What it does |
|---------|--------------|
| Pattern | Shapes and models: how the colors are picked from the gradient. **Solid** (one color, picked by **Offset**), **Checker** (alternating squares in the gradient's end colors), **By height**, **From the center**. Models also have **Model colors**: the colors and textures of the model file. |
| Pattern size | Size of the checker cells, or the height or distance per gradient length. |
| Color by | Fractals: which value of the orbit picks the color, as in the Color tab. |
| Scale, Offset | How fast the colors change, and where the gradient starts. |
| Rotation | In animations: the gradient turns by this many gradient lengths per second. |
| Repeat | Repeats the gradient instead of holding its end colors. |

## 3D models

A 3D model is turned into a distance field, so the renderer can treat it like any other
object. This **baking** runs in the background when you add the model; a progress bar shows it,
and the model appears when it is done. The section **3D model** then shows the number of
triangles, materials and grid points.

| Setting | What it does | Default |
|---------|--------------|---------|
| Change… | Picks another model file. | |
| Resolution | Grid points along the longest side of the distance grid (64, 96, 128, 192, 256). Higher renders faster near complex models, but bakes longer and needs more memory (256: about 32 MB). | 128 |
| Up axis | Which axis of the file points up. Auto: Y for glTF and OBJ (Blender's export default), Z for STL and PLY. | Auto |
| Keep file units | Off: the model is centered and sized to 2 units, then scaled by the placement. On: the file's own coordinates. | off |

The grid is used away from the model; near its surface the triangles themselves are used, so
thin parts and fine detail stay sharp at any distance.

### Model materials

The **Materials** section lists the materials of the model file. For each one:

- the **color button** sets the base color (a right-click returns to the file's color);
- the **texture menu** picks the color texture: the one from the model file, none, an image
  found near the model, or any image (**Browse…**);
- clicking the **name** opens more maps: **Bump** (a height map, with **Strength**),
  **Specular** (bright parts shine, dark parts stay matte), **Normal map** (with **Normal
  strength**) and **Emission** (the material shines by itself, with **Emission color** and
  **Emission strength**).

Names in bold were changed here; a layers icon marks materials with maps or emission. The
changes are saved with the scene; the model file stays untouched.

Above the list:

| Control | What it does |
|---------|--------------|
| Filter | Shows only the materials whose name contains this text. |
| Auto-assign | Assigns the images near the model file to the materials by name (replaces the image choices, keeps the colors). |
| Rescan | Looks for images near the model again. |
| Reset | Uses the materials exactly as the model file has them. |
| Color all shown | Gives every material in the (filtered) list the color of the button next to it. |

"Near the model" means: in the model's folder, in the folders inside it (two levels deep) and in
a `textures` folder next to the model's folder. When a model is added, RMandelbulb3D runs
**Auto-assign** once by itself. glTF and FBX files bring their normal maps and emission along,
OBJ files their emission (`Ke`).

### The model cache

Baked distance grids are kept on disk, in `rmandelbulb/models/` of your cache folder
(`~/.cache` on Linux). The next time you open a scene with the same model and settings, it loads
without baking. The oldest files are removed when the cache grows beyond about 2 GB. The
environment variable `RMB_MODEL_CACHE` sets another folder; `off` switches the cache off.

!!! note
    A lower **Resolution** bakes faster and needs less memory, but renders slower near the
    model.
