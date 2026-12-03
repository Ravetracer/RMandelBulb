# Animation

RMandelbulb3D animates with **keyframes**. A keyframe is a whole scene: the camera and every
setting. Between the keyframes the camera follows a smooth path, and every other number blends
from one keyframe to the next. You can place keyframes by hand or fly through the fractal and let
the program create them.

Open the timeline with **Animation** in the top bar. It appears below the view.

![The timeline](images/timeline.png)

## The timeline

The top row holds the transport controls:

- **First frame**, **Play / Pause** and **Last frame**. Playback shows the animation in the
  view at fast preview quality.
- The frame counter: current frame and time, and the total.
- **at** (frame field): the current frame; drag or type it. Frames after the end are allowed:
  a key there extends the animation.
- **Key** (shortcut **K**): stores the view and settings as a keyframe at the current frame
  (see "Keying frames" below).
- **changed**, **Apply to all keys** and **Revert**: shown when the current frame has changes
  that are not keyed yet (see "Editing a frame" below).
- **Record flight** / **Stop recording** (see below).
- **Export animation…** opens the export window on the animation part (chapter "Render and
  export").

Below is the **scrubber**. The diamonds are the keyframes, the ticks mark the seconds.

- Click or drag on the scrubber to go to a frame. While playback is paused, the side panels show
  that frame's values and edit them (see "Editing a frame").
- Click a diamond to select that keyframe and go to its frame.

While the timeline is open, the camera path of the animation is drawn over the view, with the
keyframe positions and the current frame.

## Keyframes

The **KEYFRAMES** column:

| Control | What it does |
|---------|--------------|
| **Add** | Adds the current view and settings as a keyframe after the selected one (or at the end). |
| **Update** | Stores the current view and settings into the selected keyframe. |
| ‹ and › | Move the selected keyframe earlier or later. |
| Trash icon | Deletes the selected keyframe. |
| **Delete all** | Deletes all keyframes; a recorded flight stays (Ctrl+Z brings them back). |
| **Frames to next** | *Per keyframe timing:* frames from this keyframe to the next (double-click: 60). |
| **Easing** | *Per keyframe timing:* how those frames are spread: *Even*, *Slow in and out*, *Slow start*, *Slow end*. |

The usual way to work:

1. Set up the first view and click **Add**.
2. Move the camera, change colors or any other setting, and click **Add** again.
3. To change a keyframe later, click its diamond, edit the scene, and click **Update** (or press
   **K**).

### Keying frames

Like in other 3D programs, keyframes can be set at frames:

1. Set up the first view and press **K** (or click **Key**): the first keyframe at frame 0.
2. Type a later frame into **at** (e.g. 120), move the camera, change settings, press **K**.
3. Scrub to any frame, move the camera or change settings, press **K**: a keyframe at an
   existing diamond is updated, otherwise a new one is inserted there.

With *Per keyframe* timing a new keyframe lands exactly on its frame (the frames to the next
keyframe are split). *As flown* and *Steady* timing place keyframes by the path, so it lands
near that frame.

### Editing a frame

While playback is paused, the scene you edit **is** the current frame: the camera and every
setting as they blend between the keyframes at that frame. The camera panel, the object editors
and all other panels show that frame's values, and every change shows up in the view at once.
The view adds what the animation adds on top in that frame (palette rotation, wave movement,
drivers, …), so it looks like the exported frame.

As soon as you change something, the timeline shows **changed** (the label over the view turns
orange). Then:

- **Key** (**K**) stores the frame as a keyframe (updates the one there or inserts one).
- **Apply to all keys** writes the settings you changed into every keyframe. The camera stays
  per keyframe. Use it to change something for the whole animation, for example the water
  height, a color or the fog: go to any frame, change the value, click **Apply to all keys**.
  Keyframes without that place (e.g. fewer objects) are skipped and reported.
- **Revert** drops the changes and loads the frame again.

Going to another frame drops changes that are not keyed (the status line says so; **Ctrl+Z**
brings them back). Changing timing settings keeps them.

### How the scene moves between keyframes

- The camera position follows a smooth spline through the keyframe positions that never
  overshoots or makes loops; the camera orientation turns smoothly as well.
- Every other number (colors, light positions, formula parameters, fog, …) blends smoothly
  between the keyframe values without overshooting. Whole numbers are rounded. Settings that are
  not numbers, such as a check box or a formula choice, keep the value of the keyframe before.

## Timing

The **TIMING** column decides how the frames are spread over the path.

| Timing | What it does |
|--------|--------------|
| **Per keyframe** | Frames and easing set per keyframe. |
| **As flown** | The pace of the recorded flight, with its speed changes smoothed out. **Smooth speed** sets over how many seconds (0: exactly as flown). |
| **Steady** | One steady pace over the whole length; frames are added or removed between keyframes. |

**Frame rate** sets the frames per second (default 30). Steady timing adds:

| Setting | What it does | Default |
|---------|--------------|---------|
| **Length** | Length of the animation in seconds. | 10 |
| **Ease in** | Seconds to speed up at the start. | 1 |
| **Ease out** | Seconds to slow down at the end. | 1 |
| **Relative to surface** | Speed relative to the distance to the surface: slower close to it, as it feels. This keeps zoom flights even. Off: even in world units. | on |

## Recording a flight

**Record flight** switches the view to Fly mode and records the camera while you fly (WASD, R/F,
Q/E, drag to look; chapter "Camera and navigation"). **Stop recording** ends it: keyframes are created along the
flight, the timing switches to *As flown* (if it was Per keyframe), and the view shows frame 0
of the new animation. The time before the first and after the last movement is left out.

The **RECORDED FLIGHT** column then shows the length and number of samples:

- **Key tolerance**: how closely the keyframes follow the flight. Smaller values give more
  keyframes and a more exact path (default 0.05).
- **Keyframes again**: creates the keyframes from the recorded flight again with the current
  tolerance. This replaces the keyframes.
- **Forget**: removes the recorded flight; the keyframes stay.
- **Delete flight and keyframes**: removes the recorded flight and all keyframes, so you can
  record again from scratch (Ctrl+Z brings them back).

!!! tip
    A recorded flight keeps the scene settings that were current when you stopped. Change colors
    or lights afterwards on single keyframes with **Update**.

## Cameraman

The **CAMERAMAN** column smooths the camera like a professional camera operator: no jerks from
keys or mouse, smooth turns and climbs. It works with every timing, as an automatic correction
over the finished path. Switch it on with the check box.

| Setting | What it does | Default |
|---------|--------------|---------|
| **Smooth moves** | Seconds over which the position is smoothed; larger is steadier and rounder. | 0.5 |
| **Smooth turns** | Seconds over which turning and tilting are smoothed. | 0.8 |
| **Look ahead** | Turns the view toward the direction of travel. | 0 |
| **Level horizon** | Removes rolling and keeps the horizon level. | 0 |
| **Bank in turns** | Rolls into turns like a plane or a drone. | 0 |

## Things that move by themselves

Some settings are speeds. They act only in animations, adding up over the frames:

- **Rotation** (Color › Mapping): the gradient turns by this many gradient lengths per second
  (palette rotation).
- The **speed** of each glow band: the band wanders through the gradient while the colors stay.
- **Drift X/Y/Z** of texture layers: tiles per second.
- **Steam drift X/Y/Z** (Emissive colors): the steam clouds move.
- **Shimmer speed**: new flicker patterns per second.
- **Time-lapse** (Effects › Background › Sky): hours per second; the sun, its light and the
  sky follow the time of day.
- The **clouds** run on their own clock: **Wind speed** moves them, **Evolution** changes
  their shapes, their shadows follow.
- The **weather** falls by its own clock: rain, snow and hail fall with **Fall speed** and
  the wind, rain rings spread on the water, drops run down the lens.
- **Lightning** in *Random* mode strikes by its own clock: **Strikes** per minute, each
  flickering for about half a second. The same scene and settings always give the same
  strikes, also when frames render on several computers.

These speeds can themselves differ between keyframes; the program blends them and sums them up
over time, so the movement stays smooth.

## Drivers

A driver computes one value of the scene in every frame from an expression: a power that
breathes, a field of view that wobbles, a fog that pulses with the beat. Drivers act after the
keyframes, in the preview, the export, the render queue and network renders.

![Two drivers in the timeline](images/drivers.png)

Click **+ Driver** in the **DRIVERS** column of the timeline (scroll the settings to the
right), choose the value with **…** (type to search: *power*, *fov*, *fog* …) and write the
expression. Below each driver its value at the current frame shows, or what is wrong with the
expression, and a curve of the value over the whole animation (the line marks the current
frame; hover over it for the range).

| In an expression | Meaning |
|------------------|---------|
| `t` | Time in seconds since the first frame. |
| `frame`, `frames` | The frame number (from 0) and the number of frames. |
| `u` | Progress through the animation: 0 at the first frame, 1 at the last. |
| `key` | Position between the keyframes (0 at the first, 1 at the second …). |
| `fps` | Frames per second. |
| `value` | The value the keyframes give at this moment (or the formula's default). |
| `audio`, `bass`, `mid`, `treble` | The sound track's levels at this moment, each 0..1 and smoothed (quick rise, slower fall): loudness, bass (below about 150 Hz), mids, treble (above about 2.5 kHz). 0 without a sound. |
| `@path` | Another value of the scene, for example `@camera.fov`. |
| `pi`, `e` | The constants. |
| `+ - * / % ^` | Arithmetic; `^` is the power, `%` the remainder. |
| `< <= > >= == !=` | Comparisons: 1 when true, else 0. |
| `sin cos tan asin acos atan atan2` | Angles in radians; `deg(x)` and `rad(x)` convert. |
| `sqrt abs exp ln log10 pow` | |
| `min max clamp(x, lo, hi) mix(a, b, t)` | |
| `step(edge, x) smoothstep(a, b, x)` | Hard and soft steps from 0 to 1. |
| `floor ceil round fract sign` | |
| `noise(x)` | A smooth random wobble between −1 and 1 (the same every time). |
| `if(c, a, b)` | `a` when `c` is above 0, else `b`. |

Examples:

| Value | Expression | Effect |
|-------|------------|--------|
| `fractal.slots.0.params.power` | `value + 0.6 * sin(t * 3)` | The bulb breathes around the keyframed power. |
| `camera.fov` | `value + 3 * noise(t * 2)` | A slightly unsteady zoom, like a hand-held camera. |
| `fog.density` | `value * (1 + 0.5 * step(0.5, fract(t * 2)))` | The fog jumps twice a second. |
| `material.color_offset` | `u` | The colors run through the gradient once over the animation. |
| `fractal.max_iterations` | `mix(10, 30, smoothstep(0, 1, u))` | More detail toward the end (whole numbers stay whole). |
| `fractal.slots.0.params.power` | `value + 1.5 * bass` | The bulb pulses with the bass of the sound track. |
| `material.emission_glow` | `value * (0.3 + treble)` | The glow follows the hi-hats. |

**Music.** For drivers that follow the music, choose the sound track in the **MOVIE** column
(**Sound…**). It is analysed right away (with ffmpeg, a few seconds) and the levels are stored
in the scene, so the export, the render queue and network renders follow the music without
the sound file; **Analyse** analyses it again. The **Sound offset** moves the music against
the frames for the drivers as for the movie. `rmb-cli animate` analyses the sound by itself
when a driver uses the levels.

Paths name the scene's settings as they are stored in the scene file (`.rmb`, JSON):
sections and names separated by dots, list entries by number from 0 (the first slot is
`fractal.slots.0`). The picker lists all of them with their current values. On/off settings
take values above 0.5 as on.

**Still images.** With **Also in stills** the drivers also act outside the animation: on the
view (unless the animation preview shows a frame), saved images, mesh and voxel exports, and
the render queue's and network's still images. They are computed at frame 0 (`t` = 0) and
`value` is the scene's own value. This ties values together, for example
`fractal.slots.1.params.scale` = `@fractal.slots.0.params.scale * 0.5`. Drivers work without
keyframes too.

## Movie settings

The **MOVIE** column holds settings that apply to the exported movie.

### Motion blur

**Motion blur** sets how long each frame is exposed, as a fraction of the frame time: 0 is sharp,
0.5 a film camera's 180° shutter, 1 fully smeared. Camera moves and animated settings blur, and
every sample is taken at its own time within the exposure, so fast moves give smooth streaks
instead of ghost copies. It needs enough samples for smooth streaks. Motion blur shows only in
exported animations.

### Sound

**Sound…** picks a sound file (WAV, MP3, FLAC, OGG, Opus, M4A, AAC) that is put under exported
movies (MP4, MOV, WebM; not GIF). The movie keeps its length: the sound is cut at its end or
filled with silence. The trash icon removes it.

**Sound offset** is where in the sound file frame 0 starts, in seconds. Negative values start the
sound later.

## Exporting a movie

**Export animation…** (in the timeline or **File › Export animation…**) renders the animation.
The formats:

| Format | Notes |
|--------|-------|
| **MP4 (H.264)** | Plays everywhere. Sound as AAC. |
| **MP4 (H.265)** | Smaller files. Sound as AAC. |
| **MOV (ProRes)** | ProRes 422 HQ, for editing. Sound as PCM. |
| **WebM (VP9)** | For the web. Sound as Opus. |
| **GIF** | One 256-color palette for the whole animation, no sound. |
| **PNG images** | Numbered PNG files in a folder (`frame_00000.png` …). |
| **PNG 16-bit images** | The same with 16 bits per channel: no banding when the frames are graded later. |
| **EXR images (passes)** | Numbered OpenEXR files: linear light before the Image settings, with the coverage, depth, albedo, normal and emission passes (see "Export window" in chapter 15), for compositing. |

Frames larger than about 16 megapixels (8K video, big 360° panoramas) render in tiles of 2048
pixels like big still images (chapter "Render and export", Tiles), so they fit into the graphics
card's memory; the frames look the same.

All movie formats are written by **ffmpeg**, which must be installed. If it is not on the search
path, choose the program in **Preferences › Movies**. Without ffmpeg only PNG images are
available. Chapter "Render and export" describes the export window, and the command line program
can render animations as well (`rmb-cli animate`).

### VR video

Movies of the 360° and 180° panoramas (chapter "Camera", Projection and stereo) get spherical
video metadata, so video sites such as YouTube and VR headsets play them as 360° or VR180
video: the projection (equirectangular, full sphere or the front half) and, for stereo, the
layout of the eyes (over / under or side by side). RMandelbulb3D writes both versions of
Google's spherical video metadata (V2 boxes in the video track and the older V1 XML) into the
finished MP4 or MOV file, and the Matroska projection and stereo mode into WebM files; GIF
cannot carry it. **VR metadata** in the export window
turns it on or off; it is on by default for panoramas and can also mark a flat side-by-side
or over / under movie as 3D (stereo layout only). With **Swap eyes** on, the metadata is left
out (it needs the left eye first). The export window says what it will write, and the
finished message what it wrote.

Still images (PNG) of mono 360° and 180° panoramas carry Photo Sphere metadata (XMP, Google's
GPano), so photo viewers and sites show them as panoramas; a 180° image is marked as the
middle half of a full sphere. Stereo stills and EXR files get none (GPano has no stereo
layouts).
