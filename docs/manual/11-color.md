# Color

The **Color** tab (the palette icon) decides how the surface looks: the gradient of colors, glow
bands, how the gradient is laid onto the fractal, shine, reflections and glass, glowing colors,
texture layers and a color map. The **Material editor** shows the look on a preview sphere and
offers ready-made looks. Objects of the scene composition have the same settings in their
own material (chapter "Scene composition").

![The Color tab](images/inspector-color.png)

## Material editor

**Material editor…** at the top of the Color tab (also under **Edit**) opens a window for the
look of the surface: the gradient with its glow bands, the Surface settings, the emissive
colors and the texture layers, the same controls as on the tab. A preview on the left shows
the material on a sphere standing on a checker floor, lit from the front and from behind (so
translucency shows). The sphere takes the gradient from bottom to top; it renders in the
background and refines while the window stays open.

The window edits a copy of the material: looks and changes show only in the preview, so it
renders quickly without waiting for the main view. **Apply** gives the scene's material the
look (undo with Ctrl+Z); **Revert** drops the changes and starts again from the scene's
material. A line under the buttons tells whether the scene already has the look. Closing the
window without Apply keeps the scene's material.

The **mapping** (how the gradient lies on the fractal: Color by, Scale, Offset, …) and the
color map are not part of a look: they stay as set on the tab.

- **Built-in looks**: one click loads a look into the editor: *Gold*, *Chrome*, *Copper*,
  *Brushed steel*, *Obsidian*, *Jade*, *Wax*, *Marble*, *Clear glass*, *Diamond*, *Ruby glass*,
  *Soap bubble*, *Beetle shell*, *Oil slick*, *Rust*, *Hot iron*, *Rusty iron*, *Hot forge
  iron*, *Tarnished copper*. A look replaces the gradient,
  the glow bands, the texture layers and the Surface and Emissive settings.
- **My materials**: type a name and **Save** to keep the current look; a saved look of the
  same name is replaced. Click a saved look to load it, the trash icon deletes it. Saved looks
  live in `materials.json` in the settings folder.

![The material editor](images/material-editor.png)

![The built-in looks on the preview sphere](images/material-looks.jpg)

Translucency depth, film pattern size and similar settings are in world units: the preview
sphere has a radius of 1. On a much larger or smaller fractal, scale them along.

## Gradient

The surface takes its colors from a **gradient**: a strip of colors defined by *stops* (colors
at positions between 0 and 1). The fractal picks a position on it for every point, by the value
chosen under **Mapping › Color by**. A new scene uses the *Copper* gradient.

### Editing the strip

- **Drag** a marker below the strip to move its color.
- **Click** the strip to add a color there (it takes the color the gradient already has there).
- **Right-click** or **double-click** a marker to remove it. At least two colors stay.
- A thin white line above the strip marks emissive (glowing) parts.

Below the strip, every stop has a row, sorted by position:

| Control | What it does |
|---------|--------------|
| First swatch | The surface color. |
| Second swatch | The highlight color: multiplies the specular light at this color. |
| Transparency | *Only with Glass on.* 0 = opaque, 1 = clear. |
| ✦ field | **Emission**: this color shines by itself, lights its surroundings and glows (0 = off). |
| Slider | The position on the gradient. |
| × | Removes the color. |

**Add color** adds a color in the middle of the gradient.

### Presets, Random and Tools

- **Presets** lists the built-in gradients (Copper, Ice, Bone, Jade, Lava, Gold, Spectrum,
  Slate, White) and, under *SAVED*, your own palettes. Click one to replace the colors. To save
  the current colors, type a **Name** and click **Save**; a saved palette with the same name is
  replaced. The trash icon deletes a saved palette. Saved palettes are kept in `palettes.json`
  in the configuration folder (chapter "Reference").
- **Random** makes a new random palette with the settings of the **Generator**.
- **Tools** changes the whole palette at once:

| Tool | Effect |
|------|--------|
| Reverse | The gradient runs the other way. |
| Shift by a quarter | Moves all colors a quarter along the gradient, wrapping around. |
| Mirror | Squeezes the gradient into the first half and mirrors it into the second: repeats without a seam. |
| Repeat twice | The gradient twice over the same length. |
| Space evenly | Spreads the colors evenly in their order. |
| Sort by lightness | Orders the colors from dark to light and spaces them evenly. |
| Invert lightness | Dark colors become light and light ones dark; hue and saturation stay. |
| Hard steps | Each color becomes a solid band. |
| Smooth blends | One stop per color, blending smoothly, spaced evenly. |

### Generator

The **Generator** makes palettes from color harmony rules. Changing a setting makes the palette
again with the same random choices; **New** (or **Random** above) draws new ones. **Defaults**
resets the settings.

| Setting | What it does |
|---------|--------------|
| **Harmony** | How the hues relate: *Random*, *Analogous* (neighboring hues), *Complementary*, *Split complementary*, *Triadic*, *Tetradic*, *Monochrome*, *Dark + neon* (mostly very dark, dull colors with a few bright, saturated ones). |
| **Colors** | Number of colors (2–16, default 5). |
| **Random hue** / **Hue** | Pick the base hue at random, or set it in degrees (0 red, 120 green, 240 blue). |
| **Hue jitter** | Random deviation of every hue from the harmony, in degrees. |
| **Saturation min/max**, **Lightness min/max** | Ranges of the colors (not for Dark + neon). Lightness is perceptual. |
| **Order** | *As generated*, *Dark / light* (alternating), *Dark to light*, *By hue*. |
| **Hardness** | 0: smooth blends, 1: solid bands with hard edges. |
| **Seamless** | The gradient ends with its first color, so repeated gradients have no seam. |
| **Emissive share** | Share of the colors (the brightest first) that glow by themselves. |
| **Emission** | Emission strength of those glowing colors. |

!!! tip
    *Dark + neon* with an **Emissive share** of 0.2–0.4 gives dark structures crossed by glowing
    neon lines.

![The "Neon box city" preset: dark colors with emissive neon](images/preset-neon-box-city.jpg)

### Adjust

The **Adjust** sliders change the whole palette relative to the colors when you first touched
them: **Hue** (degrees), **Saturation**, **Lightness**, **Contrast** and **Hardness**. **Apply
and reset** keeps the adjusted colors and puts the sliders back to zero.

## Glow bands

Glow bands are stripes laid over the gradient, independent of its colors. Thin bands with
emission make single glowing lines through the fractal. **+** next to *GLOW BANDS* adds a band;
up to four are drawn.

The strip shows the gradient with its bands; drag a band's marker to move it. Each band has an
on/off check box, a **color**, an **emission** (✦; 0 = a plain color stripe), its **position**,
**Width** (in gradient lengths), **Soft** (0: hard edges, 1: soft from the center) and a
**speed** (gradient lengths per second; animations only, see chapter "Animation").

## Mapping

| Setting | What it does |
|---------|--------------|
| **Color by** | Which value picks the gradient color (see below). |
| **Color on iteration** | Mandelbulb3D's "color on iteration": the colors come from the orbit after this many iterations instead of from where it escaped (0: the start point, off: −1). Main fractal only. |
| **Scale** | How fast the colors change with the value; negative reverses the gradient (−10–10, default 0.15). |
| **Offset** | Shifts the gradient. |
| **Rotation** | *Animation:* the gradient (with its glow bands) turns by this many gradient lengths per second (palette rotation). |
| **Interior colors** | Colors where rays meet the inside of the fractal (cut planes, camera inside). Only shown for scenes imported from Mandelbulb3D; × removes them. |
| **Depth shift** / **Depth reference** | Moves the gradient with the distance from the camera, beyond the reference distance. |
| **Detail shift** | Adds this times the logarithm of the surface threshold to iteration values: keeps colors steady while zooming (Mandelbulb3D). |
| **Repeat** | Repeats the gradient; off: clamps at its ends. |

The section's reset icon resets only these settings; the gradient and the look stay.

### Color modes

| Color by | Value |
|----------|-------|
| **Iterations** | The smooth iteration count (default). |
| **Iterations (MB3D)** | The iteration count interpolated like Mandelbulb3D. |
| **Orbit trap** | How close the orbit comes to the origin. |
| **MB3D 2nd choice** | Mandelbulb3D's second color choice, picked under **2nd choice**: *Orbit trap (min. distance to 0)*, *Last length increase* (with an **LLI multiplier**), *Rout angle of X, Y* / *X, Z* / *Y, Z*, *Map on output vector*. |
| **Radius** | The distance of the surface point from the origin. |
| **Normal** | The surface direction. |
| **Position: plane** | The gradient runs through space along a direction, in parallel layers. |
| **Position: sphere** | The gradient runs outward from a center, in spherical shells. |

The position modes have a **Center X/Y/Z** (**Use view center** puts it on the surface point in
the middle of the view) and, for the plane, a **Direction X/Y/Z** (**From camera** uses the
viewing direction). **Scale** then means gradient lengths per world unit. With a glow band,
small scales give one front of light that sweeps through the fractal when animated.

## Surface

| Setting | What it does |
|---------|--------------|
| **Color amount** | 0: everything in the first gradient color. |
| **Specular** | Shininess of the material, for all lights (0–3, default 1). |
| **Reflection** | Mirror reflections and glass (0 = off). Reflections are weighted by the highlight colors of the gradient. Costs another ray per bounce. |

These settings, like the emissive ones, apply to every surface of the scene; objects of the
scene composition have their own colors but share them. The reset icon resets the Surface
settings only.

### Reflections and glass

With **Reflection** above 0 more settings appear:

| Setting | What it does |
|---------|--------------|
| **Bounces** | Reflections of reflections; with glass, how many surfaces a ray passes through or reflects from (1–8, default 2). |
| **Gloss** | Blurs reflections and refractions like brushed metal or frosted glass (0 = mirror sharp). Needs more samples. |
| **Glass** | Light passes through the surfaces by the transparency of each gradient color, refracted and absorbed inside. |
| **Refraction index** | *Glass.* 1 = no bending, water 1.33, glass 1.5, diamond 2.4. |
| **Dispersion** | *Glass.* Splits white light into rainbow colors: how much more blue light bends than red (n_F − n_C; 0 = off, crown glass 0.008, diamond 0.044; larger values exaggerate it). Each refracted path follows one wavelength, so the colors appear as noise that clears with more samples. Shows best on clear glass in front of a background with contrast. |
| **Absorption** | *Glass.* Light absorbed per world unit, tinted with the surface color where the ray entered. |
| **Scattering** | *Glass.* Light scattered inside the glass, in the surface color. |
| **Light through glass** | *Glass.* Shadows of glass let light through: by the transparency of the gradient color, tinted by the surface color and the absorption along the way. The light goes straight through (no caustics). Off by default; costs a little more per shadow ray. |

![Light through glass: off (left) and on (right)](images/glass-shadows.jpg)

![Clear glass without dispersion (left) and with dispersion 0.15 (right)](images/glass-dispersion.jpg)

### Translucency

Jade, wax, marble and skin let light into the surface, where it scatters and comes out
elsewhere: thin parts glow when lit from behind, and shadowed sides are never quite dark.
**Translucency** adds this light. For every light that shines on the back of a surface
point, a few distance estimates toward the light measure how much material the light
passes through; the thinner it is, the more gets through. It needs a light from behind or
from the side (a light behind the camera adds nothing). Translucency costs six distance
estimates per back-lit light and hit, and the shader takes longer to compile while it is on.

| Control | What it does |
|---------|--------------|
| **Translucency** | Strength of the light through the material (0 = off, up to 4). |
| **Translucency color** | Color the light takes inside, times the surface color: red for skin, green for jade, warm white for wax. |
| **Translucency depth** | How deep light gets through, in world units. Parts up to about three times as thick glow through. |

!!! note
    The light through the material casts no shadow rays: a light behind a wall still
    shines through a thin part on the other side of it.

![Without translucency (left) and with strength 2 and a light from behind (right)](images/translucency.jpg)

### Thin film

A thin layer on the surface, like a soap bubble, an oil slick or a beetle shell, reflects
light in rainbow colors that change with the viewing angle and with the thickness of the
layer. **Thin film** puts these colors on the highlights and reflections (not on the diffuse
color), so it needs some **Specular** or **Reflection** to show. Water surfaces are left out.

| Control | What it does |
|---------|--------------|
| **Thin film** | Strength of the interference colors (0 = off, 1 = full). |
| **Film thickness** | In nanometers. Below ~50 the film reflects almost nothing (the black spot of a bubble), 200–800 gives vivid colors, thicker films get paler. |
| **Thickness variation** | How much the thickness changes over the surface (nanometers), by noise: swirls of different colors. |
| **Film pattern size** | Size of the thickness swirls in world units. |
| **Film index** | Refraction index of the film: soap 1.33, oil 1.47. Higher values give stronger colors. |
| **Film flow** | Animation: how fast the swirls flow (pattern steps per second). |

![Thin film on clear glass (left) and on a dark mirror surface (right)](images/thin-film.jpg)

![The "Glass bulb" preset](images/preset-glass-bulb.jpg)

## Emissive colors

Gradient colors, glow bands, *Glow* texture layers and the color map can shine by themselves.
Give one of them an emission and this section offers:

| Setting | What it does |
|---------|--------------|
| **Light** | How much emissive colors light their surroundings in their color (0 = not; costs a ray per sample). |
| **Reach** | How far that light reaches, relative to the distance from the camera. |
| **Rays** | Rays per sample that gather this light (1–8): more give a cleaner image sooner. |
| **Glow** / **Glow size** | A glow around emissive parts, also in the air in front of them. |
| **Steam** | Glowing haze around emissive parts, broken up by 3D noise like steam or smoke (0 = off). |
| **Steam size**, **Steam grain**, **Steam cover** | How far the haze reaches, the size of its clouds (world units) and how much space they fill. |
| **Steam drift X/Y/Z** | *Animation:* the clouds move by this much per second (positive z rises). |
| **Steam offset X/Y/Z** | Moves the cloud pattern to pick another look. |
| **Shimmer** | The emitted light flickers in patches like embers (0 = steady). |
| **Shimmer size**, **Shimmer speed**, **Shimmer pattern** | Size of the patches, new patterns per second in animations, and another pattern. |

## Texture layers

Up to four texture layers per material put images, solid colors or whole other materials on
top of the gradient colors, or use them as relief, glow, shine or roughness. A mask decides
where each layer shows: an image or a procedural mask (noise, height, crevices, edges, …).
Material layers with masks make mixed materials such as polished iron with rust in the hollows
or glowing hot patches. **Add layer** adds one on
top, **Aging** adds a ready-made aging layer (see *Aging layers* below). The list shows the
top layer first; the eye icon hides a layer, and the arrows, copy and
trash icons move, duplicate and delete it.

The **Target** list at the top of a layer chooses what it changes:

| Target | Effect |
|--------|--------|
| **Color** | Paints the surface color, with a **Blend** mode. |
| **Material** | A whole other material: color, shine, roughness and glow blend in together (see below). |
| **Bump** | The image brightness is a height that bends the surface for the lighting. |
| **Normal** | A tangent-space normal map bends the surface (needs an image). |
| **Glow** | Bright parts shine by themselves (settings under Emissive colors). |
| **Shine** | Scales the highlights: white keeps them, black removes them. |
| **Rough** | The brightness is the roughness: dull highlights and softer light. |

Each layer has:

- **Image…**: the layer's image (empty: a solid color, for Color and Material layers). It takes
  a file, a name in the map folders or a Mandelbulb3D map number.
- **Mask**: where the layer shows (see *Masks* below). With *Image*, **Mask…** picks an image
  whose brightness is the opacity.
- **Image alpha**: transparent parts of a PNG let the layers below show through.
- **Invert mask** and **Mask contrast** (with a mask image).
- **Mapping**: *Triplanar* (three blended projections, no seams; best for fractals), *Planar
  XY/XZ/YZ*, *Spherical*, *Cylindrical* or *Orbit* (by the fractal's color value and orbit trap).
  Bumps and normal maps need a projection, not Orbit.
- **Space**: *Object* (the texture moves with the object) or *World*.
- **Scale**, **Offset X/Y/Z**, **Rotate X/Y/Z**.
- **Drift X/Y/Z**: *Animation:* tiles per second (flowing lava, moving clouds).
- **Blend** (Color layers): Normal, Multiply, Screen, Overlay, Soft light, Add, Subtract, Darken,
  Lighten, Difference, Color.
- **Opacity**, and **Strength** for Bump, Glow and Normal layers.

### Material layers

A Material layer lays another material over the one below, where its mask lets it through.
Everything blends at once, not only the color:

| Setting | Effect |
|---------|--------|
| **Solid color** / **Image** | The layer's color. |
| **Shine** | Factor of the highlights and reflections (0: dull like rust, 1: as below, up to 2). Reflections need the material's **Reflection** above 0. |
| **Roughness** | Roughness of the highlights and blur of the reflections (0: mirror, 1: matte). |
| **Glow** | The layer's color shines by itself with this strength. |
| **Temperature °C** | Heat glow (0: off): the color becomes the color of metal at this temperature, from dark red at about 600 °C over orange at 1000 °C to yellow-white at 1500 °C, and the layer glows brighter the hotter it is. |

The material editor has three looks built from material layers: *Rusty iron*, *Hot forge iron*
and *Tarnished copper*.

### Masks

| Mask | The layer shows … | Mask size |
|------|-------------------|-----------|
| **Image** | where the mask image is bright (everywhere without one). | – |
| **Noise** | in random 3D patches; **Noise warp** bends them into streaks and swirls. **Offset** picks another pattern, **Drift** moves it. | Size of the patches |
| **Color value** | in bands of the fractal's color value (as set under Mapping). | Color value per band |
| **Orbit trap** | away from the orbit trap. | Distance of full value |
| **Height** | high up along **Direction X/Y/Z** (Z is up). | Height range of the transition |
| **Facing** | on parts facing **Direction X/Y/Z**: up for snow, dust or moss. | – |
| **Crevices** | in hollows and gaps (how enclosed the surface is). | How far to look for walls |
| **Edges** | on ridges and convex parts. | Size of the ridges |
| **Aging mix** | where crevices, facing, edges and noise together say so (see below). | Reach of the crevice and edge parts |

- **Mask level**: how much of the surface the layer covers, from 0 (nothing) to 1 (everything).
- **Mask softness**: width of the edge, from hard (0) to very soft (1).
- **Invert mask** swaps the shown and hidden parts.

*Crevices* and *Edges* (also as parts of *Aging mix*) measure the distance to the surface at
four points near each hit, so they cost some speed (nothing when no layer uses them). They do
not work on Bump and Normal layers.

**Aging mix** weighs four parts, each from -1 to 1: **Crevices** (hollows and gaps),
**Facing** (parts facing **Direction X/Y/Z**, up by default), **Edges** (ridges; negative:
hollows) and **Noise** (random patches of **Noise size**, bent by **Noise warp**). A negative
weight avoids that part. Where the weighted parts balance, the mask sits in the middle, so
**Mask level** 0.5 covers about the parts the weights favor, and higher levels spread further.

### Aging layers

**Aging** next to **Add layer** adds a Material layer with an Aging mix mask that settles like
the real thing:

| Aging layer | Settles … |
|-------------|-----------|
| **Moss** | dull green in hollows and on up-facing parts, in patches. |
| **Rust** | brown-orange in crevices and patches, not on the edges. |
| **Dust** | as a gray-beige film on up-facing parts and in hollows. |
| **Frost** | as icy white on edges and ridges, in patches. |
| **Snow** | white on up-facing parts, a little broken up. |
| **Worn edges** | as bright bare metal where the edges are worn. |

They work in world space with Z up, so snow and dust stay on top when objects turn. **Mask
level** is the amount; keyframe it to let the fractal rust, gather moss or ice over. Color,
Shine, Roughness, the weights and the reach can all be changed afterwards.

*Animation:* **Mask level** can be keyframed, so rust grows or heat spreads over time; a
falling **Temperature** lets the metal cool down, and **Drift** moves noise masks.

## Color map

A **color map** gives the surface its color from an image instead of the gradient. **Image…**
picks a file; the text field also takes a name in the map folders or a Mandelbulb3D map number
(set the maps folder in the preferences). Its **Mapping** is *Orbit trap × iterations*, *Surface
normal*, *3D waves* or *3D projection*, with **Scale**, offsets or rotations. **Brightness only**
keeps the hue from the gradient. **Emission** lets the bright parts of the map shine; they light
only themselves.
