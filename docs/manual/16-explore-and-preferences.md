# Explore and preferences

This chapter covers the **explore lane**, a strip of thumbnails for finding new scenes, and the
**Preferences** window.

## The explore lane

Click **Explore** in the top bar to open the lane at the bottom of the window. It has five
pages, chosen with the buttons next to *EXPLORE*:

- **Presets**: scenes to start from.
- **Random**: batches of random fractals with random colors.
- **Mutations**: variants of the current scene.
- **Snapshots**: scenes you kept with **Snapshot**.
- **Breeding**: children of parent scenes you pick, generation by generation.

![The explore lane with a batch of random fractals](images/explore-lane.png)

The thumbnails render one after another in the background (on the graphics card, or on the CPU
without one), with a few samples each and without the denoiser and lens flares. Thumbnails of
the page you look at come first. A spinner shows
while a batch is still being made; scroll the strip sideways to see all thumbnails. Hold the
mouse over a thumbnail to see its formulas.

**Click a thumbnail to take its scene.** It replaces the current scene as one undo step, so
<kbd>Ctrl</kbd>+<kbd>Z</kbd> brings the previous scene back.

### Presets

The presets show the range of the program: *Mandelbulb*, *Amazing Box*, *Menger sponge*,
*Kaleidoscopic IFS*, *Quaternion Julia*, *Neon box city*, *Glass bulb*, *Hybrid*,
*Alternating hybrid*, *Twisted bulb*, *Deep zoom*, *Jos Kleinian* and two landscapes with sky
and sea, *Sunset sea* and *Island*. They load when the lane opens; the landscapes take a
little longer, as their shaders are bigger.

![The "Amazing Box" preset](images/preset-amazing-box.jpg)

### Random

Choose the kind of fractal in the menu, set **Count** (random scenes per batch, 1–48, default 12)
and click **New batch**.

| Kind | What it makes |
|------|---------------|
| **Any** | Each scene picks one of the kinds below at random. |
| **Bulbs** | Mandelbulb-like formulas (Mandelbulb, Xenodreambuie, Folding bulb, …). |
| **Boxes** | Box formulas such as Amazing Box, Amazing Surf and ABox Mod Kali. |
| **IFS** | Menger sponge, Sierpinski tetrahedron, Kaleidoscopic IFS and similar. |
| **Hybrids** | A formula combined with a second one of the same family and/or a transform (rotate, box fold, abs) in front. |

Every random scene uses formulas with parameter ranges that give good results, gets a random
palette, and the camera is placed so that the fractal fills the view.

**Filter** (on by default) sorts out dusty, grainy and washed-out scenes: a thumbnail whose
image still changes a lot between half and all of its samples is made again with another
random seed, up to four times, and the cleanest try stays. Batches take a little longer with
it. The same switch is on the Mutations page.

![A kaleidoscopic IFS](images/preset-kifs.jpg)

### Mutations

Mutations are variants of the scene you are working on. Choose what to change, set **Count**
(variants per click, 1–48) and **Strength** (how far the variants go from the current scene, 0–1,
default 0.5), then click **Mutate**.

| Mutation | What changes |
|----------|--------------|
| **Everything** | Each variant picks one of the kinds below at random. |
| **Formula parameters** | Some formula parameters move a little; sometimes the iteration count changes. |
| **Colors** | Either new random colors, or the gradient shifts and its hues turn. |
| **Camera** | The camera orbits around the point it looks at and moves a little closer or farther. |
| **Formulas** | A transform is put in front of the formulas, or a formula is swapped for another of the same family. |

While a batch runs, the button turns into **Cancel**: it stops making thumbnails, and the finished
ones stay.

!!! tip
    Mutations build on each other: take a variant you like, then mutate again from there. Lower
    the **Strength** as you get closer to what you want.

### Snapshots

The camera button next to the page buttons (**Snapshot**) keeps the current scene as a thumbnail on the
**Snapshots** page, for example before trying mutations or bigger edits. Click a snapshot to
go back to it (one undo step, like the other thumbnails). Snapshots are saved in the
`snapshots` folder inside the settings folder and come back at the next start. Right-click a
snapshot and choose **Remove** to delete it; **Clear** removes them all (and their files).

### Breeding

Breeding mixes scenes you like into new ones. Pick two or more **parents**: right-click a
thumbnail on any other page (a preset, a random scene, a mutation or a snapshot) and choose
**Use as parent**, or click **Current** to add the scene you are working on. The parents
stand at the start of the Breeding page; right-click one and choose **Remove parent** to take
it off again.

Set **Count** (children per generation, 1–48) and **Mutation**, then click **Breed**. Each child
has two of the parents. One of them, the *shape parent*, gives the shape: the formulas, the
camera, the ray marching settings and the scene's objects, plants and flocks. Every parent is
the shape parent of some children in a generation. From there the child mixes:

| Settings | What the child gets |
|----------|---------------------|
| **Formulas** | When both parents use the same formulas, their parameters are blended. Otherwise the shape parent's formulas, now and then with the other parent's main formula added as a hybrid (kept only when the result still fills the view). |
| **Colors** | The material and palette of either parent, or a blend of both. |
| **Lighting** | The lights and window lights of either parent, or a blend. |
| **Sky** | Background, sky and fog of either parent, or a blend. |
| **Post effects** | Of either parent, or a blend. |

A child is never a copy of its shape parent: at least one group of settings comes from the
other parent. **Mutation** (0–1, default 0.2) is the chance and strength of a mutation on top
of each child (as on the Mutations page); at 0 the children only mix their parents. **Filter**
works as on the other pages; a child made again keeps its two parents.

![The Breeding page: parents on the left, two children chosen with the heart](images/explore-breeding.png)

Click a child to take its scene. To go on, click the **heart** in the corner of the children
you like (or right-click one and choose **Choose as parent**), then click **Breed** again: the
chosen children become the parents of the next generation, and the old parents go. With no
child chosen, **Breed** makes another generation of the same parents. The header shows the
generation, the number of parents and how many children are chosen; **Clear** empties the
page.

!!! tip
    Parents that differ a lot (a bulb and an IFS, warm and cold colors) give the most varied
    children. Once you get close to what you want, choose children that are alike and lower
    **Mutation**.

## Preferences

**Edit › Preferences…** opens the preferences. Changes apply and are saved at once. Like the
inspector, the window is divided into sections that open and close with a click on their title.

![The Preferences window](images/preferences.png)

### Appearance

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **UI scale** | Size of the whole interface in percent: texts, controls and spacing together. Lower it on small or high-resolution screens where everything looks too big. Applies when you let go of the slider. | 50–200, default 100 |
| **Font size** | Size of the texts only. Other values than 100 % can make texts overlap their controls; UI scale keeps the proportions. | 50–200, default 100 |

### Preview

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Resolution** | Preview resolution in percent of the view size. Lower is faster. | 25–100, default 100 |
| **While moving** | Resolution while you navigate, in percent of the preview resolution. | 10–100, default 50 |
| **Samples** | The preview stops refining after this many samples per pixel. | 1–4096, default 256 |
| **Time limit** | The preview stops refining after this many seconds (0: no limit). | 0–600 s, default 0 |
| **Image aspect** | Shows the preview in the aspect ratio of the image size; off: fills the view. | on |
| **Optimize at rest** | When the view and the settings rest for a moment, compiles a shader with all settings built in, in the background, and continues with it (below). | on |

**Optimize at rest.** While you edit, the preview reads every setting from memory, so a change
shows at once. When nothing changes for a moment (about 0.7 seconds), the program compiles a
specialized shader with all current settings written into it and switches to it without
starting over. The image stays the same, but passes are often 5–30 % faster, because features
that are off drop out of the shader. The cost is a compile of about a second after each change.

### Navigation

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Mouse speed** | Sensitivity of orbiting and looking with the mouse. | 0.1–4, default 1 |
| **Invert Y** | Inverts the vertical mouse direction. | off |

### Rendering

| Setting | What it does | Range / default |
|---------|--------------|-----------------|
| **Export samples** | Default samples per pixel of exported images and the render window. | 1–1024, default 128 |
| **Animation samples** | Default samples per pixel of exported animations (export window, network render, scene files added to the render queue). With the denoiser, fewer than 64 make fine detail shimmer from frame to frame (see Samples in the Render and export chapter). | 1–1024, default 64 |
| **Always denoise** | Scenes that come in without the denoiser (new, opened, pasted, from the explore lane) get it, with **Denoise amount**. Scenes that use it already keep their setting. | off |
| **Free CPU cores** | CPU cores the CPU work (CPU renderer, 3D model baking, framing random scenes) leaves free for other programs. Takes effect at the next start. | default 0 |

### New scenes

**Width** and **Height**: the image size of scenes made with **File › New** (default 1280 × 720).

### Folders

Start folders of the file dialogs per kind of file: scenes, saved images, movies, 3D models,
textures and backgrounds, sound tracks. Without a folder, a dialog starts where you were last.
**Quick save** sets where **File › Quick save** (<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd>)
puts scenes: it saves without asking, named `qsave_<date>_<time>.rmb` (else in the Scenes
folder, else in the configuration folder).

### Explore

**Batch size**: scenes per new batch of random fractals or mutations in the explore lane.

### Formulas

This section shows the folder your own formulas (`*.mbf`) are loaded from at start: the
`formulas` folder in the configuration folder (chapter "Reference").

- **Open folder** opens it in the file manager and creates it if needed.
- **Reload formulas** loads the formula files again, after you edited them outside the program.
- **Import Mandelbulb3D formulas: Files… / Folder…** imports Mandelbulb3D formula files
  (`*.m3f`, also JIT formulas): single files or all of a folder. Those that translate go into
  the formula category **Imported** and are copied into the formula folder, so they load at
  every start. Formulas that are built in already are skipped. A message tells how many were
  imported, skipped and not translated (same as **File › Import Mandelbulb3D formulas**).

!!! note
    Imported formulas stay until you delete their `.m3f` files from the formula folder (**Open
    folder**). A scene saved with them carries their code, so it opens anywhere. Most Mandelbulb3D formulas are already built
    in (chapter "Mandelbulb3D import"); the formula editor is described in chapter "The formula
    editor".

### Maps

Some Mandelbulb3D formulas read images (height maps and others) by number from Mandelbulb3D's
`M3Maps` folder. Color maps, texture layers and background images can use those numbers or file
names in the map folders too.

- **Choose folder…** sets the `M3Maps` folder (files named by their number, for example
  `10.jpg`).
- **Clear** returns to the default folders only.

After this folder, the program also looks in the folder given by the environment variable
`RMB_MAPS_DIR` and in a `maps` or `M3Maps` folder next to the program.

### Movies

Movie files (MP4, MOV, WebM, GIF) are written by the free program **ffmpeg**. The section says
whether ffmpeg was found on the search path.

- **Choose ffmpeg…** picks the ffmpeg program by hand.
- **Clear** uses ffmpeg from the search path again.

Without ffmpeg, animations can still be saved as PNG images.

### What else is remembered

Besides the settings above, the preferences keep the list of recent files (**File › Open
recent**, up to 12), the last folder used in file dialogs, and which inspector sections you
closed.
