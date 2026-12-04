# How-tos

The how-tos in this chapter take you from an idea to a finished picture, step by step, with the
values used for the pictures. Every example scene is in the folder `docs/manual/examples` of the
source code: open one with **File › Open…** (or drag it onto the window) and compare it with
your own attempt. The pictures were rendered with 48 samples and the denoiser.

!!! tip
    Most settings show their meaning when you hold the mouse over them, and a double-click
    resets a value to its default. Ctrl+Z takes back any step.

## Your first image in five minutes

1. Open the explore lane (**Explore** in the top bar) and click the **Mandelbulb** preset.
2. In the scene panel, change **Power** of slot 1 from 8 to 5: the bulb gets fewer, larger
   lobes. Try 3 and 12 as well.
3. On the **Color** tab, click **Random** next to the gradient a few times until you like the
   colors. The **Generator** below it decides what kind of palettes Random makes: pick
   *Complementary* for strong contrast or *Monochrome* for a calm look.
4. Turn the view: drag with the left mouse button to orbit, use the wheel to move closer.
   A double-click on the surface turns the camera toward that point and sets the focus there.
5. Press <kbd>F12</kbd> to open the render window. It renders the image with everything an
   export does (denoiser, bloom, lens flares) and shows changes to the Image settings at once.
6. **Export** (<kbd>Ctrl</kbd>+<kbd>E</kbd>) saves the image. The PNG contains the whole scene:
   open it later with **File › Open…** to continue where you left off.

## Neon lines in a blue haze

Dark structures with thin glowing lines and a blue haze, in the style of Julius Horsthuis'
fractal films. The **Neon box city** preset is the result; here is how it is built.
Example scenes: `neon-step1.rmb` … `neon-step4.rmb`.

### Step 1: a dark structure

Start with an Amazing Box (**Main fractal**, slot 1: *Amazing Box*, **Scale** −1.5,
**Min radius** 0.5; **Max iterations** 24, **Bailout** 16). Make everything dark:

| Where | Setting | Value |
|-------|---------|-------|
| Color › Gradient | three colors | dark blue-gray (10, 12, 20), (28, 34, 52), (10, 12, 20) |
| Lighting | light intensity | 0.25 of the default |
| Lighting › Ambient | Amount, Sky | 0.25, blue (0.2, 0.35, 0.8) |
| Effects › Background | Top, Horizon, Bottom | almost black blues |
| Effects › Fog and glow | Fog density, Fog color | 0.1, dark blue |

![Step 1: only the dark structure and blue fog](images/howto-neon-1.jpg){: .half}

### Step 2: glowing lines

The lines come from **glow bands**: narrow stripes on the gradient that shine by themselves.
Where a band's position meets the surface coloring, a thin line of light runs over the fractal.

1. On the **Color** tab, set **Mapping › Color by** to *Orbit trap* and **Scale** to 0.45.
   With box fractals, *Iterations* gives almost the same value everywhere on the surface (most
   surface points reach the maximum iterations), so bands would not show; the orbit trap
   changes across the surface.
2. Add three glow bands (the **+** next to GLOW BANDS):

| Band | Position | Width | Soft | Color | Emission |
|------|----------|-------|------|-------|----------|
| 1 | 0.20 | 0.012 | 0.4 | cyan | 4 |
| 2 | 0.52 | 0.012 | 0.4 | magenta | 4 |
| 3 | 0.80 | 0.012 | 0.4 | orange | 4 |

![Step 2: three thin emissive glow bands](images/howto-neon-2.jpg){: .half}

The width decides how thin the lines are; a lower **Scale** under Mapping makes fewer, wider
apart lines, a higher one more and denser lines.

### Step 3: haze and finish

| Where | Setting | Value |
|-------|---------|-------|
| Effects › Fog and glow | Fractal haze | 0.8 |
| | Haze shape, Haze reach | Distance, 0.02 |
| | Haze glow, Haze color | 0.8, blue (0.05, 0.25, 1.0) |
| Effects › Image | Bloom, Bloom threshold | 0.6, 0.8 |
| | Chromatic aberration | 0.5 |

The fractal haze hugs the surfaces and fills the gaps with a blue glow; bloom lets the lines
shine into their surroundings, and the chromatic aberration adds the colored fringes of a lens.

![The finished scene](images/howto-neon-4.jpg){: .half}

!!! tip
    Glowing lines need samples: let the preview refine, and render with 64 or more samples and
    the denoiser. Animate the lines with **Mapping › Rotation** or each band's **Speed**: they
    then wander over the structures.

## A glass fractal

Fractals of colored glass refract and reflect what lies behind them. Example scenes:
`glass-before.rmb`, `glass-after.rmb`.

1. Pick a fractal with an open, airy shape, e.g. the Mandelbulb with **Power** 6.
2. On the **Color** tab, give every gradient color a transparency (the value next to each
   color when **Glass** is on; 0.92 in the picture).
3. Under **Surface**: **Reflection** 1.0, **Bounces** 4, **Glass** on, **Refraction index**
   1.5, **Absorption** 0.4. Absorption tints thick parts with the surface color.
4. A bright horizon behind the fractal (Effects › Background) makes the refraction visible.

![The fractal opaque](images/howto-glass-before.jpg){: .half}

![The same fractal as glass, with refraction and reflections](images/howto-glass-after.jpg){: .half}

Glass costs more rays per sample: the render window and the export need more samples for a
clean image than an opaque fractal.

## A hybrid that changes its formula

Mandelbulber's per-slot iteration ranges let one formula shape the coarse structure and another
the fine detail. Example scenes: `hybrid-alternating.rmb`, `hybrid-ranges.rmb`.

1. Slot 1: *Amazing Box*, **Scale** −1.8, **Min radius** 0.5. Slot 2: *Mandelbulb*, power 8.
   **Max iterations** 14, **Bailout** 16.
2. As they are, the two formulas take turns every iteration (left picture).
3. Select slot 1 and open **Slot 1 settings**: tick **To iteration** and set it to 2. Select
   slot 2 and set **From iteration** to 3. Now the box shapes the first three iterations, and
   the bulb adds its detail on top (right picture).

![The two formulas taking turns](images/howto-hybrid-alternating.jpg){: .half}

![The box for three iterations, then the bulb](images/howto-hybrid-ranges.jpg){: .half}

Other per-slot settings to try: **Weight** below 1 blends a formula's result with the point
before it (soft transitions between formulas), and turning off **Add C** lets a formula only
reshape the point without adding the constant.

## Writing your own formula

Example scene: `twisted-bulb.rmb` (it carries the formula's code, so it opens anywhere).

1. Select a slot with the Mandelbulb and click **Edit code**. The formula editor opens with a
   copy named *Mandelbulb custom*.
2. Replace the text with the following formula: a power bulb that twists around the z axis,
   more the higher the point lies.

```
formula "Twisted bulb" {
    category "My formulas"
    description "A power bulb that twists around the z axis, more with the height."
    de log
    param power "Power" = 8 [2, 16]
    param twist "Twist" = 1.5 [-4, 4]
    iter {
        let a = z * twist
        let tx = x * cos(a) - y * sin(a)
        y = x * sin(a) + y * cos(a)
        x = tx
        let r = max(sqrt(x * x + y * y + z * z), 1.0e-20)
        let theta = acos(clamp(z / r, -1.0, 1.0)) * power
        let phi = atan2(y, x) * power
        dr = power * pow(r, power - 1.0) * dr + 1.0
        let zr = pow(r, power)
        x = zr * sin(theta) * cos(phi) + cx
        y = zr * sin(theta) * sin(phi) + cy
        z = zr * cos(theta) + cz
    }
}
```

3. Click **Apply** (<kbd>Ctrl</kbd>+<kbd>Enter</kbd>). The slot switches to *Twisted bulb*, and
   its **Power** and **Twist** appear as sliders in the scene panel.
4. **Save as file** stores it in your formula folder, so it is in the formula list at every
   start. Scenes that use it carry its code anyway.

![The twisted bulb (Twist 1.5)](images/howto-twisted-bulb.jpg)

When the text has an error, the editor names the line and marks it in the line numbers. The
chapter "The formula editor" lists all statements and functions.

## Combining fractals and shapes

Example scene: `composition.rmb`. Objects in the scene list are combined with the main fractal
in order: added, cut away or intersected, also smoothly. The example has a Mandelbulb as the
main fractal and four objects: a small Amazing Box fractal (*Add*), a ground plane (*Add*), a
shape that carves into the bulb (*Cut away*) and a ring that melts into it (*Add smoothly*).

1. Click **+** next to SCENE and add a shape, e.g. a *Sphere*. It appears in front of the
   camera.
2. Move it with the gizmo in the view (**Move** in the top bar), or type its position under
   **Placement**.
3. Set its **Operation** to *Cut away*: the shape now carves a hole into the fractal. The
   smooth variants blend the edges; their smoothing sets how wide.
4. Give it **Own colors** under Material to set it apart, e.g. a pattern or an emissive color.
5. Add a *Plane* with *Add* as a floor, or a second fractal (*Fractal* in the + menu) with its
   own formulas.

![A Mandelbulb carved open, with a floor, a ring and a small Amazing Box](images/howto-composition.jpg)

## A deep zoom

Example scene: `deep-zoom.rmb` (100 000 times closer than the Mandelbulb preset).

1. Turn the camera toward a part with fine detail (between the bulbs is a good place).
2. Fly toward the surface: in **Fly** mode the speed follows the distance to the surface, so
   you can keep going without overshooting. Double-click to aim at a point.
3. Raise **Max iterations** as you go: close up, the surface needs more iterations to show its
   detail (40 in the picture instead of 12).
4. Beyond a zoom of a few thousand, **Ray marching › Precision** *Auto* switches to double
   precision. The first shader for it takes a while to compile, and renders are slower, but
   the surface stays sharp to a zoom of about 10¹¹.

![100 000 times closer to the Mandelbulb's surface](images/howto-deep-zoom.jpg)

## A smooth camera flight

1. Open the timeline (**Animation** in the top bar).
2. Switch the view to **Fly** mode and click **Record flight**. Fly through the scene with
   <kbd>W</kbd><kbd>A</kbd><kbd>S</kbd><kbd>D</kbd> and the mouse; keyframes are made
   automatically while you fly.
3. Choose **Steady** timing: the camera then moves at an even speed between all keyframes,
   without speeding up and slowing down at every keyframe.
4. Turn on the **cameraman** smoothing: it takes the jerks of keys and mouse out of the path,
   like a professional camera operator.
5. Play it back, then **Export animation…** as a movie (needs ffmpeg) or as PNG frames.

The chapter "Animation" explains timing, easing, motion blur and sound tracks.

## Change a setting for the whole animation

Keyframes store the whole scene, so a recorded flight holds, for example, the water height in
every keyframe. To change it everywhere:

1. Open the timeline and pause on any frame (click the scrubber).
2. Select the object in the scene list (e.g. the sea) and change the value, e.g. its **Z**
   position. The view shows the change at once; the timeline shows **changed**.
3. Click **Apply to all keys**. Every keyframe gets the new value; the camera of each keyframe
   stays as it was.

To change a value at one moment only, press **K** instead: the frame becomes a keyframe.

## A 360° stereo panorama for VR

Example scene: `vr-panorama.rmb` (inside the Amazing Box).

1. Fly into the structure: a panorama shows every direction, so the camera should be
   surrounded by detail rather than look at the fractal from outside.
2. In the **Camera** tab, set **Projection** to *Panorama 360°* and **Stereo** to
   *Over / under* (the layout VR players expect for 360° video).
3. Click **Fit image size**: over / under needs a square image (2:1 per eye), for example
   4096 × 4096 for a sharp headset image.
4. The convergence starts at the surface in the view center. Things at that distance appear
   at a comfortable depth; nearer parts come toward the viewer. Keep **Eye distance** near
   0.033; strong values look like a miniature and strain the eyes.
5. Export the image, or an animation as a movie. MP4, MOV and WebM movies of panoramas get
   the spherical video metadata that players and video sites need to play them as stereo
   360° video (**VR metadata** in the export window, on by default). Mono panorama stills
   carry Photo Sphere metadata; stereo stills carry none, so some viewers need a manual
   setting for them.

![A 360° over / under panorama: left eye on top, right eye below](images/howto-vr-panorama.jpg)

For planetarium domes, use *Fisheye circle* with a fisheye angle of 180° and a square image;
for VR180, *Panorama 180°* with *Side by side*.

## A sunset over the sea

Example scene: `sunset-sea.rmb`.

1. In **Effects › Background**, choose **Sky**. The preset *Earth clear* and the sun by
   **Time of day** are the defaults; **Sun lights the scene** makes light 1 the sun.
2. Drag **Time** toward the evening (about 19:30 at the default latitude and day): the
   sun sinks, the sky turns orange near it and blue-violet above, the light on the fractal
   turns warm and weak.
3. Add a sea: **+** next to the SCENE title › *Water*. Move it below the fractal, so it does not
   touch it (no shore waves).
4. Turn the camera so the sun stands beside the fractal, low over the water.
5. In **Fog**, set a little density (0.02) and **Background color**: the sea melts into the
   sky at the horizon.

![The Mandelbulb over the sea at sunset](images/howto-sunset-sea.jpg)

Try the *Mars* preset at the same time for a blue sunset, or **Height** below 0 (Manual
placement) for the stars.

## Evening clouds over the sea

Example scene: `evening-clouds.rmb`.

1. Start from the sunset over the sea above, with **Time** at about 18:30.
2. In the sky's settings, turn on **Clouds** and choose the preset *Cumulus*. The clouds
   catch the low sun: bright and golden toward it, grey-blue away from it.
3. Set the ambient **Amount** (Light tab) to 1, so the shadows take the sky's light.
4. For a darker mood, choose *Storm*; for a clear sky with a few streaks, *High cirrus*.
5. In an animation, the clouds drift with the **Wind speed** and change with the
   **Evolution**; their shadows wander over the sea.

![Evening cumulus clouds over the sea](images/howto-evening-clouds.jpg)

## A thunderstorm at night

Example scene: `night-storm.rmb`.

1. Start from the evening clouds above, choose the cloud preset *Storm* and set **Time** to
   about 22:30: a dark night under heavy clouds.
2. Turn on **Lightning** and choose **Fixed**. Turn **Direction** until the bolt stands
   beside the fractal in the view; **Distance** about 30.
3. Try a few **Variant** numbers for a bolt shape you like. **Moment** 0 is the brightest
   flash; a little later the light is dimmer and the branches are gone.
4. Keep the ambient **Amount** (Light tab) at 1: the flashing clouds then light the
   fractal from above, while the bolt lights its side and glitters on the sea.
5. For an animation, switch to **Random** and set **Strikes** per minute; the clouds drift
   and the strikes flicker as the frames run.

![A thunderstorm at night over the sea](images/howto-night-storm.jpg)

## Rain and snow

Example scenes: `rain-sea.rmb`, `snowfall.rmb`.

1. Choose the cloud preset *Overcast* for a grey sky.
2. In **Weather**, choose the preset *Downpour*: rain streaks, rings on the sea, a wet,
   glossy fractal and drops on the lens. *Drizzle* is lighter.
3. For snow, choose *Snowfall* and raise **Snow cover**: the tops and ledges turn white.
   **Snow slope** decides how steep the snow still holds.
4. A camera a little above the fractal shows the tops best (the snow, the wet shine).
5. In an animation, the rain and snow fall, the rings spread and the drops run down the
   glass by themselves.

![A downpour over the sea](images/howto-rain-sea.jpg){: .half}

![A snowfall: snow on the tops and ledges](images/howto-snowfall.jpg){: .half}

## A fractal over a mountain lake

Example scenes: `mountain-lake.rmb`, `island.rmb`, `canyons.rmb`.

1. In **Effects › Background**, choose **Sky**; turn on **Clouds** with the preset
   *Cumulus* and set the ambient **Amount** (Light tab) to 1.
2. Add a sea: **+** next to the SCENE title › *Water*, below the fractal.
3. Add the land: **+** › *Landscape*. It goes a quarter of its height below the water, so
   the sea fills the lower valleys as lakes; the sand follows the shore by itself.
4. Set the landscape's **Scale** (Placement) to 2 and move it sideways until the fractal
   floats over a valley; another **Seed** gives other mountains.
5. Raise the camera a little above the land and look down at the fractal; lower the
   **Snow line** for more snow, raise **Rock slope** for more grass.
6. For an island, choose the preset *Island*: the land sinks into the sea beyond the
   **Island radius**. For red cliffs, *Desert canyons* (remove the water first).

![The Mandelbulb over a mountain lake](images/howto-mountain-lake.jpg)

## A forest on the hills

Example scene: `forest.rmb`.

1. Start like the mountain lake above, but choose the landscape preset *Rolling hills*
   and leave out the water.
2. Open the landscape's **Plants** section and add *Pine*, *Broadleaf tree*, *Bush* and
   *Flowers*.
3. Let the pines grow only up high: open *Pine* and turn on **Lowest height** (0.25). Keep
   the broadleaf trees low: **Highest height** 0.3.
4. Bring the camera down close above the trees; the flowers and bushes fill the meadows
   between them, the steep and rocky spots stay bare.

## Grow your own plant with an L-system

1. Select the seabed (add one with **+ › Seabed** if the scene has none) and open its
   **Plants** section. Click **Add plant** and pick **Sea fan** as a start.
2. Set **Start** to `A` and edit the rules so there is one: `A → F[+A][-A]`. The preview
   shows a binary tree: every generation splits each tip into two.
3. Set **Generations** to 6 and **Angle** to 20: a fan. Raise **Angle variation** to 10 so
   it looks grown rather than drawn.
4. Add a second rule for `A`: `A → F[+A]FA` with weight 0.5. Now the tips pick one of the
   two rules at random; click **Variant** to see other plants of the same kind.
5. Add leaves: change the first rule to `A → F[+A][-A]L`, raise **Leaf length** to 2 and
   **Leaf width** to 0.3.
6. Turn the plant into a drooping one with **Tropism** -0.1, or let it reach up with 0.1.
7. Set **Height**, **Density** and **Clumping** for how it fills the ground, and its
   **Branch colors** and **Leaf colors**.

## Overgrow a fractal with plants

1. Select **Main fractal** and open its **Plants** section (below **Placement**).
2. Click **Add plant** and pick **Algae tuft**. Open it and set **Height** to about a
   twentieth of the fractal's size (0.06 for the default bulb) and **Spacing** to 0.035.
   After a moment the section shows how many plants were placed, and they appear.
3. Set **Steepest slope** to 40: the algae now grow only on the parts that face up, like
   moss after rain. **Upright** 0.3 lets them grow mostly out of the surface.
4. Add **Sea fan** with **Height** 0.12, **Spacing** 0.09 and **Density** 0.5 for a few
   larger plants among them.
5. Tune the colors (**Branch colors**, **Leaf colors**) to the fractal's palette, or the
   other way round.
6. For an animation, set **Sway** on the kinds and the section's **Sway speed**: the plants
   move in the current while the camera flies past.

## Lead a flock of birds around the fractal

1. Open the **Effects** tab, section **Flocks and swarms**, and **Add** **Birds**. A flock
   appears in front of the surface in the middle of the view.
2. Open **Where it goes** and choose **Path**. Turn the view to where the birds should fly,
   click **Add path point**, and repeat for three or four points around the fractal.
3. Set **Path speed** to about half of the birds' own speed (Speed × Size per second); the
   flock now streams along the path, banking in the turns.
4. Raise **Time** to see where the flock is later. In an animation the time runs by itself:
   the flock flies on while the camera moves, and the birds flap and glide.
5. For a murmuration, raise **Count** to 1000 and **Alignment** to 2, and lower **Spacing**
   to 1.5.

## A planet seen from space

1. **Add › Planet** (Scene list). A planet appears in front of the camera with a sea, in
   space with stars.
2. In **Effects › Background** (Sky), set the sun's **Direction** so the light comes from the
   side: the planet shows its day side, a red band at dusk and the dark night side.
3. Pick a **Preset** in the planet's settings, or change **Sea level** for more or less land
   and **Polar caps** for ice at the poles.
4. Turn on **Clouds** in the sky's settings: a shell of clouds in weather systems, golden at
   the night side's edge. **Coverage** sets how much of the planet they hide.
5. Turn on **Window lights** (Effects): city lights glow on the night side.
6. Fly closer: the rim of the air rises over the horizon, and inside the air the sky turns
   blue. More **Density** gives a deeper sky and redder sunsets, more **Haze** a whiter
   one. Below the clouds, a **Weather** preset brings rain or snow.

![A planet from space](images/howto-planet.jpg)

## Fly down to a planet's surface

1. Start with the whole planet in view (**Camera › Planet › Back to orbit**).
2. Turn the view so the place to land on is in the middle of the image.
3. Set **Landing height** (for example 300 m) and **Fly-down length** (for example 12 s) in
   **Camera › Planet**, then click **Fly-down animation**. The keyframes appear in the
   animation panel (**Animation** in the top bar); play them there.
4. To look around down there first, click **Land here** instead. In **Fly** mode (Tab) the
   horizon stays level while you turn and fly; the speed slows down near the ground by itself.
   **Back to orbit** brings the whole planet back into view.
5. Render the animation with **Export › Animation**. Clouds and a **Weather** preset make the
   way through the air more lively.

## Render an animation on several computers

1. Copy RMandelbulb3D (the same version) to the computers that should help and start
   `rmb-cli --network` on each of them. Each shows "Waiting for a server…".
2. On your computer, open the animated scene and choose **File › Network render…**. After a
   few seconds the helpers appear in the list.
3. Tick **This computer too** if your own graphics card should help as well.
4. Choose the format (for example MP4) and the file, then click **Render on N clients**.
5. Watch the progress per computer. Faster computers take more frames by themselves; the
   movie is encoded when the last frame arrived.

On a server without the app, the same works on the command line:

```
rmb-cli net-render flight.rmb -o flight.mp4 -s 64 --local
```

If a helper does not show up, check that it runs the same version and that the firewall lets
UDP port 47810 (server) and TCP port 47811 (helpers) through; `rmb-cli net-clients` lists what
the server hears. A helper in another subnet can be added by its address
(`--client host` or the **Add** field).

