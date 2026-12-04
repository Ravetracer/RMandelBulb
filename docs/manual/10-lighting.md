# Lighting

The **Lighting** tab (the light bulb icon) holds the lights of the scene with their shadows,
glows and lens flares, the ambient light, global illumination and ambient occlusion.

![The Lighting tab](images/inspector-lighting.png)

## Lights

A scene has up to **eight lights**. The numbered buttons at the top select a light (the number
of a switched-off light is grayed). **+** adds a light, the trash icon removes the selected one.
A new scene starts with two directional lights: a warm main light with shadows and a weak blue
fill light without.

With the **Sky** background and **Sun lights the scene** (Effects › Background), light 1
follows the sky's sun: its direction, color and intensity come from the sky, and so do the
ambient sky and ground colors; the ambient **Amount** then scales the sky's light (notes above
the settings say so). With clouds in the sky, they shade light 1 (moving cloud shadows) and
the ambient colors are the sky's light seen through them. With **Environment light** the
ambient light comes from the whole sky panorama, direction by direction; with **Only the
sky** your other lights are left out of renders (a note in their settings says so).

With **Lights** switched on in the top bar, the lights are drawn in the view with handles:
click one to select it, drag it to move or aim it. Hold <kbd>Ctrl</kbd> or <kbd>Alt</kbd>
during the drag for ten times finer movement. Clicking a light in the view also opens this tab
with that light selected.

### Light types

| Type | What it is |
|------|------------|
| **Directional** | Parallel light from a direction, like the sun. |
| **Point** | Light from a position. It falls off with the squared distance. |
| **Spot** | A point light that shines into a cone. |
| **Area** | A glowing rectangle. Gives soft shadows. |
| **Line** | A glowing tube between two points. Gives soft shadows. |

### Settings of a light

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **On** | Switches the light on or off. | |
| **Type** | See the table above. | Directional |
| **Follows camera** | *Directional only.* The direction is relative to the view, so the light moves with the camera. Off: fixed in the world. | on |
| **Azimuth** | *Directional only.* Horizontal direction in degrees (0 = from the camera, or from +x when fixed in the world). | −180–180 |
| **Elevation** | *Directional only.* Height above the horizon in degrees. | −90–90 |
| **X**, **Y**, **Z** | *Positional lights.* The position in the world (for a line light: its start). | |
| **Aim X/Y/Z** | *Spot and area lights.* The point the light faces. | |
| **End X/Y/Z** | *Line lights.* The other end of the line. | |
| **Cone angle** | *Spot.* Half angle of the cone in degrees. | 0.5–90, default 25 |
| **Cone edge** | *Spot.* How soft the edge of the cone is (0 = sharp, 1 = fades from the center). | 0–1, default 0.3 |
| **Width**, **Height** | *Area.* Size of the rectangle in world units; larger gives softer shadows. | default 0.5 |
| **Color** | The light color. | |
| **Intensity** | Brightness (point lights: at distance 1). | 0–1000 |
| **Specular** | Strength of the highlights of this light. | 0–2, default 0.5 |
| **Diffuse** | How the light falls off with the angle to the surface: *cos*, *cos²* (harder), *Wrap* and *Wrap²* (also light the back sides). These are Mandelbulb3D's diffuse functions. | cos |
| **Occlusion** | How much the ambient occlusion darkens this light. | 0–1, default 0 |
| **Visible** | The light source itself shows in the image as a glow (below). | off |
| **Shadows** | Casts shadows. Costs one shadow ray per sample. | on |
| **Softness** | Width of the shadow edges (0 = hard). Not shown for area and line lights, which get their softness from their size. | 0–0.5, default 0.08 |
| **Volumetric** | Brightness of the air the light shines through, so its beams show between the shadows (below). | 0–100, default 0 (off) |

Two buttons help to place positional lights:

- **At camera** moves the light to the camera. Spot and area lights then shine along the view.
- **Aim at view center** aims the light at the surface point in the middle of the view. For a
  line light the button reads **Center on view** and moves the whole line (same length and
  direction) over that point.

!!! tip
    Area and line lights are sampled at a new point on every pass, so their soft shadows refine
    with the samples: give them enough samples in the final render.

### Visible lights

With **Visible** on, the light shows as a glow in the image, hidden by the fractal in front of
it and dimmed by the depth fog. Area lights show as their glowing rectangle; only **Glow
intensity** applies to them. The other types have:

| Setting | What it does |
|---------|--------------|
| **Glow shape** | *Soft*: bright core with a soft falloff. *Sharp*: a small spot. *Ball*: a glowing ball that covers what is behind it. *Halo*: a transparent halo. |
| **Glow size** | The glow radius: in degrees for directional lights (which show on the background only), in world units for point and spot lights, the tube radius for line lights. |
| **Glow intensity** | Brightness of the glow. Smaller glows are brighter, like in Mandelbulb3D. |

A visible light is only the source itself. To see the light on its way through the air, give
it **Volumetric** light.

!!! note
    A light with **Shadows** off shines through the fractal: it lights surfaces that face it
    even where something stands in between. Leave **Shadows** on for lights that should be
    blocked, at the cost of one shadow ray per sample.

## Volumetric light

**Volumetric** on a light makes the air glow where that light reaches it. Beams of sunlight
fall through gaps, a lamp in a cave fills its room with a lit haze, and the fractal's shadows
cut dark lanes through the glow. It works for every type of light: the sun and other
directional lights, point, spot, area and line lights.

![Volumetric light: sunbeams through the holes of a Menger sponge](images/volumetric-light.jpg)

![The same scene without volumetric light](images/volumetric-light-off.jpg){: .half}

Unlike **Fog › Light scattering**, it needs no fog and dims nothing: the air stays clear and
only the lit parts glow. The two can be combined; fog in front then dims the beams like
everything else. The glow always takes the shadows into account, also for lights whose
**Shadows** switch is off.

The **Volumetric light** section (below **Lights**) sets the quality and the look for all
lights:

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Steps** | Points along each ray checked for light. Each casts one shadow ray, so this is the main cost: more steps give smoother beams per sample. | 1–64, default 12 |
| **Reach** | How far along each ray the air glows, in world units. The brightness is per this length, so the same **Volumetric** amount looks alike at every scale; a shorter reach gives brighter air. 0 = automatic: twice the camera's distance from the main fractal. **From the view** sets it to twice the distance of the surface in the middle of the view. | default 0 |
| **Forward scattering** | Above 0 the beams shine most when you look toward the light, like real haze; 0 scatters evenly; below 0 back toward the light. | −0.9–0.9, default 0.4 |
| **Dust** | Varies the density of the air with a noise, which breaks the beams into streaks. | 0–1, default 0 |
| **Dust size** | Size of the dust patches as a share of the reach. | default 0.05 |

The glow is computed for the rays from the camera; reflections and refractions show the
scene without it. With several volumetric lights, each sample picks one of them, so they
need a few more samples to get smooth.

!!! tip
    Volumetric light makes every sample several times slower: with 12 steps a scene renders
    roughly five to ten times slower than without. Find the look with few steps (4–8) and
    raise them for the final render. Openings to a bright sky glow strongly, because the air
    outside is lit along the whole reach: lower **Reach** or **Volumetric** if they wash out.

## Lens flares

Every light can have a lens flare: the reflections and diffraction a camera lens adds around a
bright light. Switch it on with the check box next to **LENS FLARE**. The flare is shown when the
light is in or near the view; it fades when the fractal hides the light, in depth fog and when the
light leaves the image. Sizes are given as a share of the image height, so a flare looks the same
at any resolution.

**Preset…** replaces all flare settings with a ready-made look: *Classic*, *Anamorphic*, *Sun*,
*Star*, *Spike ball*, *Sci-fi*, *Subtle* and *Dirty lens*. Start from a preset and adjust it.

The general settings are **Intensity** (brightness of the whole flare), **Tint** (multiplies the
light's color) and **Variation**, the seed of the random parts (spikes, ghosts, sparkles, dirt).
**Shuffle** picks another random arrangement.

The parts of the flare sit in collapsible groups:

| Group | Settings |
|-------|----------|
| **Glow** | **Core** and **Core size**: the bright center. **Haze** and **Haze size**: a wide soft glow that lifts the dark parts. |
| **Star and spikes** | **Star rays** (0 = none; even counts look like real apertures), **Ray brightness**, **Ray length**, **Ray width**, **Rotation**, **Uneven** (varies length, brightness and angle), **Spikes** (fine random spikes), **Spike brightness**, **Spike length**. |
| **Anamorphic streak** | **Streak** (brightness, 0 = none), **Length**, **Width**, **Color** (blue is the classic look), **Angle** (0 = horizontal), **Sparkles** (dots along the streak), **Sparkle brightness**. |
| **Ghosts** | Reflections of the aperture on the line from the light through the image center: **Ghosts** (number), **Brightness**, **Size**, **Spread**, **Blades** (ghost shape; 0 = round), **Softness**, **Rings** (share of hollow ghosts), **Coating colors** (0: the light's color, 1: varied lens coating tints), **Color fringes**. |
| **Ring** | A halo ring around the light: **Ring** (brightness), **Radius**, **Width**, **Rainbow** (0: the light's color, 1: rainbow colors). |
| **Lens dirt** | Dust and smudges that light up near the light: **Dirt** (brightness, 0 = clean lens) and **Reach**. |

### Hand-placed ghosts and bokeh

Normally the ghosts come from the seed and the sliders. **Place ghosts by hand** copies them into
a list you can edit one by one. Each row has:

- a color swatch: the lens coating tint (mixed with the light's color by **Coating colors**);
- **at**: the position on the line from the light (0) through the image center (1) and beyond;
- **size**: the radius as a share of the image height;
- **×**: the brightness, times the ghost brightness above;
- a check box: a hollow ring instead of a disc;
- the trash icon removes the ghost.

**Add** appends a ghost; **Use generated** throws the list away and returns to the generated
ghosts.

**Bokeh…** picks an image whose brightness shapes every ghost, for example a bokeh texture with
dust or an odd aperture. Without an image, the aperture blades shape the ghosts.

!!! note
    Lens flares are drawn on top of the rendered image, after the denoiser and before bloom and
    the Image settings (chapter "Image"). They show in the preview, the render window and every
    export.

## Ambient

Ambient light is the light that comes from the surroundings rather than from a light source.

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Amount** | Strength of the light from the surroundings. | 0–2, default 0.35 |
| **Sky** | Ambient color from above (+z, or the top of the screen). | light blue |
| **Ground** | Ambient color from below. | dark brown |
| **Follow camera** | Sky and ground follow the camera's up axis instead of the world z axis (as in Mandelbulb3D). | off |
| **Shininess** | Size of the highlights: higher is smaller and sharper. | 2–1024, default 40 |
| **Roughness** | How much rough surface parts lose their highlights and get softer light. Needs **Smooth normals** in the Ray marching tab. | 0–1, default 0 |

With a background image and its **Ambient light** option on (Effects › Background), a blurred
copy of the image replaces the sky and ground colors; the tab then says "from the background
image".

## Light maps

A light map is a panorama image around the scene that lights it, like ambient light that
comes from a photo or a painted sky (image-based lighting). Every surface gets the light of
the part of the image it faces, darkened by the ambient occlusion. The image itself is not
shown; use the background image (Effects › Background) for that, with the same or another
image. **Add light map** adds one (up to four); each has these settings:

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Image…** | The panorama (latitude/longitude). The field also takes a file name in the maps folders or a Mandelbulb3D map number. | none |
| **Color** | Tint of the image's light. | white |
| **Intensity** | Brightness of the image's light. | 0.01–20, default 1 |
| **Occlusion** | How much the ambient occlusion darkens this light (1: like ambient light). | 0–1, default 1 |
| **Spread** | Each surface gets the light of the whole half of the image it faces, weighted by the angle (true image-based light; any photo works). Off: the image is read in the direction of the normal only, as in Mandelbulb3D, whose light maps are blurred images already. | on |
| **Follow camera** | The image turns with the camera (Mandelbulb3D's default) instead of staying fixed in the world. | off |
| **Rotate X / Y / Z** | Rotation of the image in degrees. | 0 |

With path tracing (Global illumination) the light maps are part of the surroundings: rays
that bounce off a surface into the open see the image itself, so reflections and color
bleeding come from it too.

!!! tip
    A light map with **Spread** on and the ambient **Amount** turned down gives soft, colored
    light from all sides without placing a single light.

## Ambient occlusion

Ambient occlusion darkens creases, holes and places where the fractal shades itself. Choose a mode:

- **Off**: no ambient occlusion.
- **Fast**: five distance samples along the surface normal. No noise, cheap, but less realistic.
- **Ray traced** (default): random rays into the hemisphere above each point. Realistic; it is
  noisy at first and refines with the samples.

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Strength** | How dark occluded areas get. Above 1 the darkening gets steeper (as in Mandelbulb3D). | 0–4, default 0.9 |
| **Radius** | Reach of the occlusion, relative to the view distance. | 0.002–2, default 0.08 |

Ray traced occlusion is one of the most expensive parts of a pass. If a preview is too slow,
*Fast* is a good temporary choice.

## Global illumination

This section chooses how the light is computed:

- **Classic** (default): lights with shadows, ambient light with occlusion and the light rays of
  emissive colors, in the style of Mandelbulb3D. Fast.
- **Path tracing**: Monte Carlo path tracing. Light bounces between the surfaces (diffuse and
  reflections), glowing colors light everything around them, and the ambient colors become the
  light of the sky. More realistic, but it needs more samples; use the denoiser.

Path tracing has two settings:

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Bounces** | How often light bounces at most. More bounces give brighter, softer indirect light and cost more per sample. | 1–16, default 4 |
| **Firefly clamp** | Limits the light a single bounce adds. Removes lone bright pixels at the cost of a little light (0 = off). | 0–100, default 10 |
| **Sky reach** | Diffuse bounces that travel farther than this, relative to the surface's distance from the camera, count as open sky. Like Mandelbulb3D's Monte Carlo renderer with its short ambient rays: brighter crevices and halls, less realistic. 0 lets light bounce as far as it goes (physically correct). | 0–0.5, default 0 |

In path tracing, ambient occlusion and the emission light rays are not used: the bounces bring
that light. While you move the view, the preview is shaded classically.

!!! tip
    Path traced images need many more samples than classic ones to get clean. Switch on
    the **Denoiser** (Effects › Image) for the final render.
