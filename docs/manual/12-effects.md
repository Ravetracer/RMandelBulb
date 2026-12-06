# Effects

The **Effects** tab (the fog icon) holds what lies around and between the surfaces: the
background, flocks and swarms, fog and glow, the fractal haze, depth of field and cutting
planes. Its last section,
**Image**, has its own chapter ("Image").

![The Effects tab](images/inspector-effects.png)

Each section has a ↻ button that resets it to the defaults.

## Background

The background shows where rays hit nothing. Choose its kind:

- **Solid**: one **Color**.
- **Gradient** (default): a sky gradient with **Top**, **Horizon** and **Bottom** colors.
- **Vertical**: from **Top** to **Bottom** over the screen height, like Mandelbulb3D. **Curve**
  bends it: 1 is even, above 1 more of the top color, below 1 more of the bottom color.
- **Sky**: an atmosphere lit by the sun (below).

### Sky

The sky mode computes the light of an atmosphere for every direction: a blue sky with a paler
horizon by day, red and orange sunsets with a blue dusk above them, twilight after sunset and
stars at night. The colors of the air and its haze are settings, so Mars (butterscotch by day,
blue at sunset), Titan or invented planets are as easy as Earth. Below the horizon lies the
ground, hazed toward the horizon. A strip at the top of the section shows the sky all around
(north, east, south, west, from just below the horizon to the zenith). With a planet in the
scene, the sky becomes space around it (see *Planet* in the composition chapter).

![The presets (rows: Earth clear, Earth hazy, Mars, Titan, Alien green, Alien violet) at 7, 10, 13, 18:30, 19:48 and 21:30](images/sky-presets.jpg)

![The sky settings](images/inspector-sky.png){: .half}

**Preset** sets the atmosphere: colors, haze, density, ozone, ground and sun color. The sun's
place, the stars and the brightness stay.

The sun is placed by **Time of day** (real solar geometry) or **Manual**:

| Setting | What it does |
|---------|--------------|
| **Time** | Local solar time in hours; at 12 the sun is highest (in the south for northern latitudes). |
| **Latitude** | Degrees north (negative: south). Near the poles the sun stays low or never sets. |
| **Day of year** | 1 = January 1st, 172 = the longest day in the north. |
| **North** | Direction of north in the world, in degrees from the x axis (like a light's direction). |
| **Direction**, **Height** | Manual: the sun's direction from the x axis and its height above the horizon (negative: below it; the twilight lasts to -18°). |
| **Time-lapse** | Hours per second in animations (0: the time stands still). |

| Atmosphere | What it does |
|------------|--------------|
| **Sky color**, **Scattering** | The colors the air scatters most (Rayleigh scattering) and how much: a deeper sky, a whiter horizon, redder sunsets. |
| **Haze color**, **Haze** | Haze or dust (Mie scattering): a paler sky and a glow around the sun. |
| **Sun glow** | How tightly the haze gathers around the sun (0: evenly, 0.95: a small bright halo). The Mars preset sets it per color (blue scatters more forward: blue sunsets); the slider moves all three. |
| **Density** | Thickness of the atmosphere (multiplies scattering and haze). |
| **Ozone** | Ozone high above absorbs orange and green along the low sun's long path: it keeps the sky blue at dusk (Earth: 1). |
| **Ground** | Color of the ground below the horizon. |
| **Brightness** | Overall brightness of the sky and the stars. |

| Sun and stars | What it does |
|---------------|--------------|
| **Sun color** | Color of the sunlight before the atmosphere. |
| **Sun size**, **Disk brightness** | Angular diameter of the sun disk in degrees (ours: 0.53) and its brightness (0: no disk, only its light). |
| **Stars**, **Star brightness** | How many stars show where the sky is dark, and how bright. |
| **Sun lights the scene** | Light 1 follows the sun: its direction, its color (redder when low) and its intensity, which fades out at sunset. The ambient light takes the average light of the sky and the ground as its colors: shadows are filled bluish by day, warm at sunset, and the night is dark. Its **Amount** (Light tab) stays yours and scales this skylight; it is set to 1 (the sky's own brightness) when the sky starts lighting the scene. If the scene has no light, the sky adds light 1. The Light tab shows notes; these settings are then set by the sky. |
| **Sunlight** | Intensity of light 1 relative to the sun. |
| **Environment light** | The sky lights the scene like an HDRI image (on by default): see below. Off, the ambient light is two colors, the sky's average above and the ground's below. |
| **Only the sky** | Only the sky lights the scene: the sun, the environment light and lightning. Your other lights are left out of renders but kept (the Light tab marks them). |

With **Fog › Background color**, the fog takes the sky's air in each direction (without the
sun disk and the stars): distant things fade into the horizon's color, and water melts into
the sky at the horizon.

!!! tip
    For a quick time-lapse, set **Time-lapse** to 1–2 hours per second and export an
    animation: the sky, the sun light and its shadows follow the time.

### Clouds

**Clouds** (in the sky's settings) adds volumetric clouds: a layer of real three-dimensional
clouds above the scene, lit by the sky's sun (white by day, golden and pink at sunset, dark at
night), casting moving shadows, reflected by the water. The camera can fly into them, and the
fractal can tower into them.

![The cloud presets (rows: Fair weather, Cumulus, Overcast, Storm, High cirrus) at 7, 10, 13, 18:30, 19:48 and 21:30](images/cloud-presets.jpg)

![The cloud settings](images/inspector-clouds.png){: .half}

**Preset** sets the look: coverage, density, type, thickness, darkness and cirrus. The height,
size, wind and reach stay.

| Setting | What it does |
|---------|--------------|
| **Coverage** | Share of the sky the clouds cover: 0 clear, 1 overcast. A large-scale pattern varies it from place to place. |
| **Density** | How dense and opaque the clouds are. |
| **Type** | 0 stratus (a thin flat layer), 1 cumulus (puffy heaps), 2 cumulonimbus (towering storm clouds that spread at the top). |
| **Height**, **Thickness** | Height of the cloud base above the world's zero level and the thickness of the layer, in world units. Towering types need a thick layer. |
| **Size** | Typical size of a single cloud (world units). Small sizes give many small clouds placed at random over the sky. |
| **Detail** | How much the edges are torn into wisps (at the bottom) and billows (at the top). |
| **Darkness** | Darker clouds that scatter less light: rain and storm clouds. |
| **Tint** | Color of the clouds' own reflection; white for Earth, any color for other planets. |
| **Cirrus** | Thin high streaks above the clouds. |
| **Wind direction**, **Wind speed** | Where the clouds drift in animations, and how fast (world units per second). |
| **Evolution** | How fast the clouds change their shape in animations. |
| **Reach** | How far the layer is drawn in detail (default 1000). Beyond it a distant deck closes the horizon as far as the coverage says, and far clouds fade into the haze of the horizon. The steps are spaced closer near the camera, so near clouds keep their detail. |
| **Planet radius** | The layer curves down with the planet's ground, like real clouds: toward the horizon they sink and pile up. 0 makes the layer flat. |
| **Shadows** | The clouds shade the scene from the sun (light 1, when **Sun lights the scene** is on): moving shadows on the sea and the fractal, light shafts in the fog. |

#### Environment light

With **Environment light** on, the sky and its clouds light the scene from every direction,
like an HDRI image: a sunset glow lights the faces toward it warm and bright, the zenith
lights the tops blue, a bank of clouds dims the side where it stands. RMandelbulb3D renders
the sky (without the sun disk: the sun stays light 1) into a small panorama around the
scene's center and from it the light each surface direction receives. The ambient
**Amount** (Light tab) scales it and ambient occlusion shades it; path tracing's bounces see
the panorama itself. Reflections always show the real sky and clouds.

With clouds, the skylight (ambient light) is the sky's light seen through them: an overcast
sky lights the scene grey and dim, and the ground below the horizon lies in their shade.

!!! tip
    Clouds are sized in world units, like everything else. For the default scene (the bulb
    about 2 units across) the defaults put the cloud base 6 units up. For a large scene, raise
    **Height**, **Thickness**, **Size** and **Reach** together.

!!! note
    Clouds take time to render: they double the work of the pixels that see the sky in the
    worst case. Scenes without clouds are not slowed down.

### Thunderstorm

**Lightning** (in the sky's settings) adds lightning: jagged bolts from the cloud base down
to the ground or the sea, and flashes inside the clouds. A strike lights the clouds from
inside and throws its light on the scene, with shadows; the water reflects the bolt. Each
strike flickers with two to four strokes over about half a second, the branches fade first.

![The thunderstorm settings](images/inspector-storm.png){: .half}

Choose how strikes come:

- **Random**: as the animation runs, strikes come at random times, places and shapes. A
  still shows a strike only when its time hits one, so use *Fixed* for stills.
- **Fixed**: one bolt where you place it, at the moment of the flash you choose.

| Setting | What it does |
|---------|--------------|
| **Strikes** | Random: strikes per minute. |
| **Sequence** | Random: number of the random sequence (another number, other strikes). |
| **Nearest**, **Farthest** | Random: the distance range of strikes around the scene's center (world units). |
| **Cloud flashes** | Random: share of strikes that only light the clouds from inside, without a bolt. |
| **Direction**, **Distance** | Fixed: where the bolt strikes, in degrees from the x axis and world units from the scene's center. |
| **Variant** | Fixed: the bolt's shape; every number gives another path and other branches. |
| **Moment** | Fixed: the moment of the flash, from the first and brightest stroke (0) to the end of the strike (1). |
| **Brightness**, **Color** | Brightness and color of bolts and flashes (bluish white on Earth). |
| **Branches** | How much the bolts branch. |
| **Width** | Width of a bolt's channel (world units). Far bolts are drawn at least a pixel wide, so they stay visible. |
| **Bolt top** | Without clouds: the height where bolts start (with clouds they start at the cloud base). |
| **Strike height** | Where bolts end: the ground or the sea level. |
| **Scene light** | How strongly a strike lights the scene: a direct light along the bolt with shadows and, when the sky lights the scene, a flash of the ambient light from the clouds. |

!!! tip
    A strike's light is added after your own lights. With all eight lights in use, the
    strike still glows and lights the clouds, but not the scene.

### Weather

**Weather** (in the sky's settings) brings rain, snow, hail and mist into the scene, and
leaves its marks on the surfaces: wet, glossy faces, snow on the tops, rain rings on the
water, drops on the camera's glass. Everything is lit by the sky's sun and light and falls
with the wind in animations.

![The weather presets (rows: Clear, Drizzle, Downpour, Snowfall, Blizzard, Hailstorm, Morning mist) at 7, 10, 13, 18:30, 19:48 and 21:30](images/weather-presets.jpg)

![The weather settings](images/inspector-weather.png){: .half}

**Preset** sets what falls (with its size, speed and color), the amounts, the surfaces and
the mist. The buttons below choose what falls: **None**, **Rain** (thin fast streaks),
**Snow** (slow drifting flakes) or **Hail** (small fast pellets); switching sets that
kind's size, speed and color.

| Setting | What it does |
|---------|--------------|
| **Intensity** | How much falls. |
| **Particle size** | Radius of a drop, flake or hailstone (world units). Particles right in front of the camera fade out, as a lens would blur them. |
| **Fall speed** | How fast it falls in animations (world units per second); rain streaks grow with it. |
| **Wind direction**, **Wind** | Where the wind blows the precipitation and how much it slants the fall. |
| **Color** | Color of the drops, flakes or hailstones. |
| **Reach** | How far particles are drawn one by one; beyond, the precipitation is a haze up to the cloud base (grey for rain, white for snow), so distant views fade in heavy rain. |
| **Splashes** | Rain rings spreading on the water, and short splashes on wet ground. |
| **Lens drops** | Rain drops on the camera's glass: they run down and leave wet trails (the same drops as after a dive, see "Water"). |
| **Wetness** | Wet surfaces: darker and glossier where they face the sky. Works without rain too: after the rain. |
| **Snow cover**, **Snow color**, **Snow slope** | Snow lying on faces that point up (in patches when thin), its color, and how steep it still holds (0 only flat tops, 1 also steep sides). |
| **Mist**, **Mist base**, **Mist height**, **Mist color** | Ground mist: its density at the base height, how quickly it thins upward and its color. It lies thick over the water and hides the horizon; lit by the sky and the sun. |

!!! tip
    Weather is sized in world units like the clouds. For a larger scene, raise **Particle
    size**, **Fall speed** and **Reach** together, and the mist's heights.

### Night sky

The sky's settings end with the night: the **Moon**, the **Milky Way** and the **Aurora**.
They show where the sky is dark, after sunset or with the sun placed below the horizon.

![The bulb at night: lit windows, the aurora, the Milky Way and the stars](images/night-sky.jpg)

**Moon**

| Setting | What it does |
|---------|--------------|
| **Phase** | 0 new moon, 0.25 first quarter, 0.5 full moon, 0.75 last quarter. The lit side faces the sun. |
| **Follows the sun** | With the sun placed by the time of day the moon crosses the sky behind it by its phase: a full moon rises at sunset, a crescent stays near the sun. Off (or with a manual sun): **Moon direction** and **Moon height** place it. |
| **Moon size** | Angular diameter in degrees (the real moon: 0.52; larger looks better in wide views). |
| **Moon brightness**, **Moon color** | Brightness and color of the disk, the moonlit air and the moonlight. Low over the horizon the air turns it orange. |
| **Moon detail** | How strongly the dark patches show. |
| **Halo** | Glow of moonlight in the air around the disk. |
| **Moonlight**, **Moonlight strength** | At night light 1 follows the moon once its light is stronger than the sun's (with **Sun lights the scene**). The moonlit air also lights the scene through the ambient light. |

**Milky Way**: its brightness (0 = none) shows a glowing band with dark dust lanes and more,
fainter stars along it. **Band direction** and **Band tilt** place the band (tilt 0 sends it
through the zenith, 90 along the horizon), **Core** moves its bright warm core along it;
**Band width**, **Dust lanes**, **Band stars** and **Band color** set its look.

**Aurora**: its brightness (0 = none) shows curtains of light high above the ground, folded
and streaked with rays along the magnetic field lines, green at the lower edge and red to
purple above. **Aurora direction** is measured from north (the sun settings' **North**).
**Aurora distance** says how far away its middle is in heights of the lower edge: far
curtains hang low over the horizon, 0 puts them overhead. **Aurora spread**, **Curtain
height** and **Fold size** set its extent and shape, **Lower color** and **Upper color** its
colors. Animations move the curtains (**Aurora speed**); **Aurora seed** gives others and
**Aurora time** picks the moment for a still. Around a planet the aurora rings its poles
instead (see Composition › Planet: **Ring size** and **Ring width** replace the direction,
distance and spread).

!!! tip
    For a night scene pick a time after dusk (or a manual sun below -18°), switch on the moon
    for some light and keep **Environment light** on: the moonlit air then lights the scene
    softly from all sides.

### Background image

**Image…** puts a panorama image (latitude/longitude) behind the scene. The × removes it. A file
name that is not found is shown as a warning: give the full path or put the file in the maps folder
(Preferences › Maps).

| Setting | What it does |
|---------|--------------|
| **Brightness** | Brightness of the image, and of the ambient light taken from it (0–4, default 1). |
| **Smooth** | Softens the image when it loads, against noise and hard pixel edges (Mandelbulb3D's "smooth" option). |
| **Fill the screen** | The image fills the screen instead of surrounding the scene. Reflections still see it by angle. |
| **Rotate X/Y/Z** | Turns the panorama (degrees). Not with Fill the screen. |
| **Make spherical** | Squeezes a flat photo toward the poles so it wraps around the scene with less distortion (Mandelbulb3D's "convert to spherical"). |
| **Blend borders** | Blends the left and right edges into each other, so the panorama has no seam. |
| **Fog on top** | The fog is added on top of the image instead of covering it. |
| **Ambient light** | The image lights the scene: a blurred copy replaces the sky and ground colors of the ambient light (Lighting › Ambient). |

!!! note
    The fog keeps using the background *colors* above (or the sky), also when an image is
    shown.

## Flocks and swarms

Flocks bring life into the scene: birds and bats in the air, a swarm of insects around a
spot, a school of fish under the water. Every boid flies by three simple rules (keep the
spacing to the nearest neighbors, fly the way they fly, keep together) and a little wandering
of its own; together they turn, split and join like a real flock. They keep clear of all
surfaces and of the water: birds, bats and insects stay above it, fish below it.

![Birds, bats, insects and fish up close](images/flock-kinds.jpg)

![Birds following a path around the bulb at dusk](images/flock-birds.jpg)

![The flock settings](images/inspector-flocks.png){: .half}

**Add** puts a flock of the chosen kind in front of the surface in the middle of the view,
sized to the view. Up to four flocks are drawn.

Around a planet, **Add** gives the boids their real size (a bird about 35 cm long) and puts
the flock a few metres above the ground where the view looks (fish a few metres under the
sea). There "up" points away from the planet's center: the boids fly level with the ground,
bank and glide about it, and keep above the planet's sea (fish below it) all around the
planet. Each flock has a switch, a name, a 🗑 to
remove it and its kind:

- **Birds** flap their wings when they climb and glide when they dive.
- **Bats** beat their wings fast and deep and fly a jittery course.
- **Insects** buzz around in a loose swarm.
- **Fish** swim in a school and swing their tails.

| Setting | What it does |
|---------|--------------|
| **Count** | Number of boids (up to 2000 per flock). |
| **Seed** | Another seed starts the boids at other places. |
| **Size**, **Size variation** | Body length of a boid (world units), and how much smaller single boids may be. |
| **Time** | Seconds since the flock started flying: where it is in a still image. Animations advance it by one per second. |

**Flight**

| Setting | What it does |
|---------|--------------|
| **Speed** | Cruising speed in body lengths per second. |
| **Agility** | How quickly a boid turns. Birds bank into their turns. |
| **Separation**, **Alignment**, **Cohesion** | How strongly a boid keeps its spacing, flies the way its neighbors fly and keeps with them. High alignment gives an orderly flock, low alignment a swarm. |
| **Wander** | Random changes of direction of each boid. |
| **Spacing** | Distance a boid keeps from its neighbors (body lengths). |
| **View** | How far a boid sees its neighbors (body lengths); it follows the seven nearest, like a starling. |
| **Clearance** | Distance kept from all surfaces and from the water (body lengths; 0 = none). |

**Where it goes**: **Roam** keeps the flock in its box (**Box center**, **Box size**: half
sizes along x, y and z; around a planet along the ground at the box center, z up). A box
much wider than the flock's **View** splits it into separate groups. **Target** sends it to a point it then circles around; keyframe the
target to lead the flock through an animation. **Path** lets it follow a point that moves
along a closed path through the path points at **Path speed** (keep it below the flock's own
speed, or the flock lags behind in a clump). **Pull** is how strongly it heads for the target
or the path. **Box to view** moves the box and the target in front of the surface in the
middle of the view; **Add path point** adds a path point there.

**Looks**: **Beat** (wing or tail beats per second), **Flap** (how far the wings move),
the **Body** and **Wings** (**Fins**) colors and **Shade** (how much darker single boids may
be). Highlights, gloss and texture layers come from the main fractal's material.

**Model** draws an animal of the built-in model library instead of the simple shape: ravens,
pigeons and other birds, bats, a butterfly, and pike, rudd and other fish, with their
textures. Their wings or tails move through the model's own animation, one pose per part of
a beat (**Beat** sets the pace; **Flap** 0 holds the first pose). The colors and Shade then
come from the model's texture. A model costs a little more per boid than the simple shape,
so keep large flocks of models for the distance and small ones close to the camera.

!!! note
    The flight is simulated from time 0 up to the flock's time, the same on every computer,
    so network renders and renders of single frames match. Changing a flight setting, the
    fractal or the objects simulates it again: a short time is ready at once, a long one runs
    in the background (a progress bar shows it) and the flock appears when it is done.

!!! tip
    Fish need a water object in the scene to stay below; without one they swim through the
    air like the others fly.

## Window lights

**Window lights** turn the surfaces into a city at night: a grid of floors and rooms covers
the steep faces, and some of its windows are lit, warm or cold, brighter or dimmer. Flat tops
get none, nor do water, plants and flocks. Far away, where the windows are smaller than a
pixel, they blend into an even glow. On a planet they become city lights (see *Planet* in the
composition chapter).

![The windows light up one by one at dusk](images/window-lights.jpg)

| Setting | What it does |
|---------|--------------|
| **Window size**, **Floor height** | Width of a window's cell (world units) and the height of a floor over that width. **Size to view** sets the size from the distance to the surface in the middle of the view. |
| **Glass** | Share of the cell taken by the glass. |
| **Lit** | Share of the windows that are lit. |
| **Brightness**, **Variation** | Brightness of the lit windows and how much darker single ones may be. |
| **Warm**, **Warm color**, **Cold color** | Share of the windows with warm lamp light; the others have cold light. |
| **Flicker** | Share of the lit windows that flicker bluish like a television (in animations). |
| **Switching** | How often a window switches on or off, per minute (in animations; 0 = never). |
| **Seed**, **Time** | Another seed lights other windows; the time picks the moment of the flickering and switching for a still. |
| **At dusk** | With the sky: the windows light up one by one as the sun goes down, from 4° above to 8° below the horizon. Off: always lit. |
| **On objects** | Also on the other objects (landscapes, shapes, models), not only the main fractal. |

!!! note
    The windows follow the world's axes: their rows stay level, their columns run along x
    or y. They are left out of deep zooms.

## Fog and glow

### Depth fog

Depth fog lets the scene fade into a color with the distance. Two kinds:

- **Exponential** (default): the fog grows exponentially with the distance. **Fog density** is
  the fog per unit of distance (0 = off).
- **Range**: the fog grows over the view range, from the **Near** to the **Max distance** of the
  Ray marching tab (Mandelbulb3D's depth fog).

| Setting (Range) | What it does |
|-----------------|--------------|
| **Fog strength** | Fog amount at the far end (0 = off). |
| **Fog start** | Where in the range the fog begins; before it the image gets brighter. |
| **Fog curve** | 0: even over the range; higher values put more fog close to the camera. |
| **Far fog** | Squares the fog amount: less fog close by (Mandelbulb3D's far fog). |

**Background color** makes the fog take the background color behind each pixel; otherwise it
uses **Fog color**.

### Light scattering

**Light scattering** makes the fog scatter light toward the camera: beams of light through gaps
in the fractal ("god rays") and lit haze around lights (0 = off). It needs fog. For beams in
clear air, use **Volumetric** light on the lights instead (chapter 10). **Forward
scattering** above 0 makes the fog shine most when you look toward a light, like real haze; 0
scatters evenly; below 0 shines back toward the light.

It casts one more shadow ray per sample, so it needs more samples to get smooth.

### Glow

**Glow** adds light along rays that pass close to the surface: Mandelbulb3D's *dynamic fog*.
Negative values darken instead.

| Setting | What it does |
|---------|--------------|
| **Glow** | Strength (−4–4, default 0). |
| **Glow color** | The first glow color. |
| **Glow offset** | Ray steps that give no glow yet. |
| **Offset per distance** | Ray steps added to the glow offset per unit of distance from the camera; negative values give more glow farther away (Mandelbulb3D's fog offset Z). |
| **Second color after** | Ray steps until the glow has the **Second glow color** (0 = only the first color). |
| **Cover** | The glow covers the image instead of adding light. |
| **Glow iteration** | Only ray steps where the fractal escaped after this many iterations glow (0 = all steps). |

The glow grows with the number of ray steps, so it also depends on **Step** and **Max steps**.

## Fractal haze

**Fractal haze** is a glowing volume shaped by the main fractal. It shines by itself and hides
what lies behind it (0 = off). Its **Haze shape** decides where it is:

- **Distance** (default): thickest at the surfaces, fading with the distance from them. It hugs
  every structure and fills narrow gaps. **Haze reach** sets how far it reaches, relative to the
  distance from the camera.
- **Iterations**: where the fractal's orbits take long to escape, which gives shells around the
  fractal (Mandelbulber's iteration fog). **Haze from** is the share of the maximum iterations
  from which on there is haze (higher: closer to the fractal); **Haze to** is the share above
  which there is none again (lower values keep it out of regions that never escape).

| Setting | What it does |
|---------|--------------|
| **Haze glow** | Brightness of the haze's own light (0: a dark smoke that only hides). |
| **Haze from gradient** | The haze takes the gradient's colors by the iteration count instead of one **Haze color**. |

!!! tip
    *Iterations* depends a lot on the formula. On a Mandelbulb the high counts occur only in a
    thin shell at the surface; on scenes with large regions that never escape it covers
    everything. Start with *Distance* and a small reach.

## Depth of field

Depth of field blurs everything outside the focus distance, like a camera lens.

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **On** | Switches the blur on. | off |
| **Aperture** | Lens size: more blur. | 0.0005–1, default 0.02 |
| **Focus distance** | Distance from the camera that is sharp. | default 2.5 |
| **Blades** | The shape of the lens opening, which out-of-focus highlights take on (bokeh): 0 is round, 3 to 9 give a polygon with that many corners (5 or 6 look like a real camera lens). | 0 |
| **Blade rotation** | Turns the polygon (degrees; with 3 or more blades). | 0° |

**Double-click** into the view to look at a point and set the focus distance there. The blur is
sampled, so it refines with the samples.

## Cutting planes

Each of the three cutting planes, **Cut X**, **Cut Y** and **Cut Z**, removes everything on one
side of a plane across that world axis:

- the check box switches the plane on;
- the number is the position along the axis;
- **keep +** keeps the part above the position (else the part below).

Cuts open the fractal to show its inside. Scenes imported from Mandelbulb3D may bring
**Interior colors** for the cut faces (Color › Mapping).
