# The preview

`ashlar-preview` is the authoring tool.
It draws any showcase scene, a material sheet or a recipe of your own,
bakes materials from their graphs as it goes, and lets you move a graph's parameters and watch the surface change.
It is a tool and links everything: the kernel, the graph engine and Bevy with every feature.
A game never needs it.

```sh
just preview --scene corporate-block
```

`just preview` builds it and passes the arguments through.
The first build compiles the Manifold kernel, so it takes a while; after that it starts in seconds.
Run it with `--help` for the full list; this chapter covers what you reach for.

## Moving around

Drag with the left button to orbit, with the right to pan, and scroll to zoom.
`Home` frames the model again, and `Escape` quits.

A few keys change what is drawn.
`F` toggles the wireframe and `P` toggles clay, which drops every material for a neutral grey,
so silhouettes and gaps read before surfaces distract.
`PageDown` and `PageUp` move a storey cut, hiding every storey above it,
and `I` hides the exterior, which is how we look into a building's rooms.

The camera orbits the middle of the model by default.
That may seem a strange default for a city, where the middle is half a tower up,
but it frames anything without configuration.
`--focus X,Y,Z` orbits a point in building space instead, and with it `--zoom` can go right down to street level:

```sh
just preview --scene metropolis --night --focus 30,2,10 --zoom 0.03 --pitch 0.1 --yaw 0.15
```

## Lighting

The default rig is daylight: a key at fourteen thousand lux and enough fill to read inside reveals.
`--night` swaps it for a dim, cold moon, a blue-black sky and bloom,
and stands a small light at every strongly emitting piece, so street lamps pool on the road and signs wash their wall.
`--key` and `--ambient` set the two numbers by hand.

By day the preview turns emission down to a quarter, so a lit window reads as a lit room rather than as neon in full sun.
That is a choice of the preview's rig, not of the materials; a game lights its own scene.

## Materials

Press `M` for the material panel, then click a surface to select the graph behind it.
Every parameter of that graph gets a slider.
A parameter a compiled `Surface::Shader` reads live moves under the pointer,
and anything else re-bakes when you let go.

`S` writes the graph library back to RON, over the file it came from or to `--graphs-out`.
The preview also watches that file, so editing the RON in an editor reloads it within half a second.
Keep in mind that the Rust builder is the source: copy the numbers you settle on back into it,
because the next content step bakes from Rust, not from the RON.

`sheet-<name>` and `detail-<name>` scenes exist for every surface of the default library.
A sheet is twelve specimens, two shapes at three distances, baked and live side by side;
a detail is a two-metre patch, close enough to see a joint or a blade of grass.

## Your own recipes

`--recipe wall.ron` draws a recipe of your own instead of a catalog scene,
and `--write-example out.ron` writes the current scene as editable RON to start from.
Without `--materials` a recipe draws every slot in its own diagnostic colour,
which is what we want while the shape is still moving.

## Walking through a scene

`--walk` starts in a first-person walk mode, and `G` toggles it while the preview runs.
`WASD` moves, `Shift` sprints and `Space` jumps, at eye height over whatever is below.
The walker collides with the drawn triangles, not with the collision proxies a game would use,
so it shows whether a room or a stair reads right at eye height, not whether its colliders are.

## Looking into a generated building

`parametric-street` is eight generated buildings and a courtyard block.
Cut it open with `PageDown`, which hides every storey above the cut, to see the rooms, the doors on each of them and the stair core with its well:

```sh
just preview --scene parametric-street
just preview --scene parametric-street --screenshot target/street.png --yaw 0.6 --pitch 0.35
```

The second writes the street from the front and a little above, framed by the scene's own bounds.
Add `--max-storey 0` to start with the upper storeys hidden, and `--focus` and `--zoom` to get close to one roof.
The stage's captures were taken with `ashlar-preview` and these options; the `just preview` spelling passes them through and was not run for this page.

## The carved keep with its ivy

`ivy-keep` is the stone keep with two gargoyles on its parapet and ivy grown over its front and west faces.
It meshes the keep, grows the ivy over the meshed result and places the prop at the identity, so opening it grows the ivy every time:

```sh
just preview --scene ivy-keep
```

The close views of the gargoyle and the plinth course need `--focus`, which the viewer takes and the reference gallery does not.
The `just preview` spelling passes the options through and was not run for this page; the scene was run with `ashlar-preview --scene ivy-keep` itself.

## Doors, sails and banners stand still

The preview draws the meshed building, not the cooked file a game spawns,
so every joint stands at position zero, the geometry as authored.
A door or a gate is drawn shut, even one a game spawns open, such as the keep's gate leaves in `keep-yard`.
Sails do not turn, banners and lanterns do not sway, and nothing breaks.
To see them move, run the web demo with `--scene keep-yard`, which spawns the cooked file;
`examples/web/README.md` says how to run it natively.

## Screenshots and galleries

`--screenshot out.png` renders one frame and exits, with `--yaw`, `--pitch` and `--zoom` for a reproducible view.
It is how every capture in this repository's history was made.

`just references` renders a windowless gallery of every scene, three views each, into `target/references`.
`--reference-scenes` narrows it, and `--reference-distance` and `--reference-view` set up close captures of a surface.

Scenes of props, such as the grove and the river scenes, are built with each prop at its level of detail.
A gallery builds such a scene once, from the eyes of all three views, and each prop takes the level its nearest eye calls for,
so no view draws a prop coarser than its own distance asks.
`--screenshot` builds it from its one eye. A window opens on the nearest levels,
because the camera moves; the scene is not rebuilt when it crosses a level's band.
In your own catalog, `Scene::seen_from` takes a closure from the eyes to the meshed scene.

By day the gallery does not use the window's rig.
It lights each scene in a studio of its own, `tools/ashlar-preview/src/studio.rs`:
the same 14 000 lux sun, a sky of 3 200 lux that fills the shadows and is drawn as the backdrop,
a 0.15 grey ground that fades into the horizon haze, and an HDR camera at EV100 10.6 through Khronos PBR Neutral,
so a pale wall in the sun keeps its texture and a material shows its own colour.
`--reference-key` sets the sun and `--reference-ambient` scales the sky; `--night` keeps the night rig.
A gallery picture is therefore not pixel-comparable with a `--screenshot` of the same view.

Screenshots and galleries work headless on a software renderer such as llvmpipe, just slowly.
A driver that crashes compiling shaders can be worked around with `--serial-pipelines`.

## Things, close up

A book or a cup is a few centimetres of a scene, so a scene gallery cannot judge one.
`--things DIR` draws every family of things the binary registers, alone and close, in the same studio, then exits:

```sh
just things-gallery
```

That is `cargo run --release -p ashlar-preview -- --things target/things-gallery`.
For each family it writes `{family}-turn-0.png` to `-turn-270.png`, its default thing from four sides at 2.8 times its bounding radius and at least 0.4 m;
`{family}-turn-raking.png`, with the key ten degrees above the horizon across the faces in view, to show weave, grain and page lines;
`{family}-seeds.png`, twelve seeds on a grid; `{family}-states.png`, each state side by side, or three sizes for a family with no states;
and `{family}-lods.png` and `{family}-lods-wire.png`, levels 0, 1 and 2 side by side at one distance.
`index.html` groups them by family, and `manifest.tsv` holds each family's triangles at each level for its default thing and its worst seed, with its pieces and materials.
The stills of the 84 reference families took 252 s in release on one run.

The families come from `showcase::things::gallery`.
A game's own families get the same pictures by building an `ashlar_preview::ThingGallery` of `ThingSheet`s and calling `ashlar_preview::run_things` from its own binary.
The scenes `things-village` and `things-scifi` are the reference families in a room, every one merged, and `things-kitchen`, `things-yard`, `things-keep` and `things-hab` stand a kitchen, a yard on a 1:6 slope, a guard room and a sci-fi deck.
The reference gallery draws them as any scene:
`ashlar-preview --references DIR --reference-scenes things-village,things-scifi,things-kitchen,things-yard,things-keep,things-hab`.
