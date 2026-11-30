# ashlar-web

The gallery: ashlar's baked scenes one at a time, and its material library,
in a browser tab or a native window.
It is one Bevy app, and the project site's `demo/gallery/`.

The site's `demo/` itself is the template game, `examples/integration-game`:
a hamlet, a station and a city by night to walk through, with their people.
This directory also holds the site's scripts, in `site/`, which build both.

- **Scenes.** A baked `.ashlar` building and the file-backed material library it wears,
  loaded through `AshlarPlugin` exactly as a game loads them,
  every level of detail in its distance band.
  Orbit or walk, light it by day or by night (bloom, and a lamp in every small strong emitter),
  hide the storeys above one, hide the exterior to see inside,
  and look at the level bands tinted or one level at a time.
- **Materials.** The default library on a sphere and a wall, loaded from files.
  Move a parameter and its graph re-bakes on the spot,
  on the main thread, because a browser gives a page no other.
  This is the one thing here a shipped game would not do:
  it needs `ashlar-bevy`'s `runtime-bake` tool feature and the graph engine.

Nothing it draws is committed.
`examples/content.rs` is its content step: it bakes the demo's scenes,
only the materials those scenes wear, and the gallery's maps, into an asset root under `target/`.

## Run it

```sh
just site          # the game, the gallery, manual, API docs -> target/site
just serve         # http://localhost:8080/demo/gallery/, and the game at /demo/
```

Natively, over the files `just site` staged in `target/web/assets`:

```sh
just web --help                                  # options and scene names
just web                                         # the hero asset gallery, by day
just web --scene metropolis                      # the metropolis, by night
just web --scene interior --day --storey 0       # the house, ground floor only
just web --material brick --param wear=0.8       # the brick stage, re-baked
just web --scene city-alley --screenshot out.png # one frame, then exit
```

The browser build reads the same options from the page's query string:
`demo/gallery/?scene=city-alley&night=1`, `demo/gallery/?material=rusted-steel`.

| Option | What it does |
| --- | --- |
| `scene` | `hero-gallery`, `metropolis`, `keep-yard`, `timber-cottage`, `stone-bridge`, `city-block`, `city-alley`, `city-landmark`, `corporate-block`, `interior`, `scifi-colony`, `scifi-outpost` |
| `night`, `day` | the lighting; each scene has its own default |
| `material` | open on the material stage with this library material |
| `param` | `name=value`, as if a slider had moved; colours are `r,g,b` linear |
| `storey` | hide every storey above this one |
| `interior` | hide the exterior |
| `lod` | `bands`, `tint`, or a level number to draw at every distance |
| `walk` | start at street level, walking |
| `quality` | `full` or `handheld`: how much to draw; a browser picks `handheld` where the pointer is a finger |
| `assets` | native only: the asset root, default `target/web/assets` |
| `screenshot` | native only: capture a frame once everything has loaded, and exit |

## What is where

| File | What it does |
| --- | --- |
| `src/catalog.rs` | the scenes, the material descriptions and the bake resolutions, shared with the content step |
| `src/scenes.rs` | loading a scene, framing it, the storey, exterior and level views, and the gzipped building loader |
| `src/streaming.rs` | taking pieces whose level cannot be drawn from the camera out of the world, cell by cell |
| `src/lighting.rs` | the preview's day and night rig, with a budget of lit lamps, since every lit fragment loops over its cluster's |
| `src/gallery.rs` | the material stage and the live re-bake |
| `src/camera.rs` | orbit and walk, mouse and touch |
| `src/ui.rs` | the side panel (`bevy_egui`), folded over the view on a narrow screen |
| `examples/content.rs` | the web content step |
| `index.html`, `Trunk.toml`, `.cargo/config.toml` | the web build, and the `web-release` profile it compiles with |
| `site/` | the landing page and `build.sh`, which `just site` and `.github/workflows/pages.yml` run |
| `site/app.sh` | the gallery's own build, which the `Web` workflow also runs |
| `site/game.sh`, `site/bodypack.sh` | the template game's places and its build, and the body pack its people are cooked from |

## The site

`site/build.sh` puts four things under `target/site`:
the template game at `demo/`, the gallery at `demo/gallery/`, the manual at `book/` and the API docs at `api/`.
Each page links to the other: the game has a row of links in its top left corner, and the gallery's panel has a `Game` link.

The game's people are cooked from a body pack, which is not in the repository.
`site/bodypack.sh` builds it when it is missing: it fetches one commit of `naver/anny`, which is Apache-2.0 with MakeHuman's CC0 body data,
into `target/people/upstream/anny`, and runs `ashlar-people-packer pack-anny` over it.
The commit is pinned in the script, so every build packs the same bytes.

`site/game.sh` then cooks the places and builds the game with trunk.
`site/places.sh` names them, the settlement, the station and the metropolis, and a place is added to the site by adding its name there;
`ASHLAR_PLACES` overrides the list for one run. `build.sh` copies only those places into the site.

The site's build cooks the people's maps at half the side, `ASHLAR_PEOPLE_MAPS=half`, and ships only the block-compressed copies of every map.
That cook writes into the game's own asset root, so after `just site` the people there are the half-size ones
until `integration-content` next runs without the option and cooks them again.

## Sizes

A visitor downloads the app once, and then only the scene or material they pick.
Baked buildings travel gzipped as `.ashlar.gz`:
a static host serves an unknown extension uncompressed,
and a baked building deflates to between an eighth and a quarter.
Height maps are left out of the web export: no material slot reads one,
and the browser's WebGPU has no sixteen-bit normalised format to hold them.
Materials bake at 256 texels per repeat, or at a graph's finest lattice where that is finer,
which for most of the library is 512.

The app itself is about 34 MB of WebAssembly, 11 MB gzipped, which a static host compresses on the way.
It is built with the `web-release` profile in `.cargo/config.toml`:
optimised for size, except two hot loops that are optimised for speed.
One is `ashlar-material` and `ashlar-strands`, whose bake loop is what a visitor waits on when a slider moves;
a re-bake at 512 takes one to three seconds in a browser.
The other is the frame's per-entity path (Bevy's ECS, visibility, extraction and batching, and wgpu's WebGPU backend),
which in a browser runs on one thread with no GPU culling.

## Frame time

In a browser Bevy decides what to draw on the CPU, one piece at a time, and the metropolis is over a hundred thousand pieces across its three levels.
Most of them are out of their level's range from any one place,
so `src/streaming.rs` groups them by band and by 40 m cell and takes a group whose band cannot reach the camera out of the world with Bevy's `Disabled`.
The per-piece range still decides what draws, so nothing on screen changes.
Rooms are streamed within 40 m while the buildings are closed, and at their full band once a storey cut or the exterior toggle opens them.

Measured 2026-09-26 in Chrome on a desktop, the metropolis at 1600 by 813,
on an earlier browser build that drew less than the full tier does now:

| View | Before | After |
| --- | --- | --- |
| From above, by night | 21.1 ms | 10.4 ms |
| From above, by day | 21.0 ms | 15.9 ms |
| Street level, by night | 30.8 ms | 11.4 ms |
| Street level, by day | 29.9 ms | 23.4 ms |

What is left by day is the shadow map, which draws every piece in its reach a second time.
Past that, the lever is fewer pieces: a far level is still one instance per storey and element,
about 170 pieces for a tower that would read as a dozen.

## Two tiers, and the page check

The browser draws what a native window draws.
There are two tiers, picked by `quality`, and each is the same frame on both targets.

| Tier | What the camera has | What it needs from WebGPU |
| --- | --- | --- |
| `full` | HDR, a depth prepass, SSAO, FXAA, the sky's environment cubemap filtered on the GPU, bloom by night, a key and a fill light, three shadow cascades by day and by night, 128 lit lamps | more than WebGPU guarantees: 24 sampled and 8 storage textures per shader stage, `ashlar_bevy::browser::BROWSER_LIMITS`, and the features `rg11b10ufloat-renderable` and `float32-filterable` (`FLOOR_FEATURES`) |
| `handheld` | HDR, a depth prepass, the sky's light filtered on the CPU at startup, bloom by night, no multisampling, no shadow map, no surface lattice or parallax, 16 lit lamps | WebGPU's guaranteed limits and the feature `rg11b10ufloat-renderable` (`HANDHELD_FEATURES`), so a WebGPU browser that has it draws it |

The depth prepass is there on both because water reads it.
On both, the level bands crossfade as they do natively.

Before the page fetches the module, `crates/ashlar-bevy/web/webgpu-check.mjs` asks the browser for an adapter
and compares its limits and features with the floor of the tier the page will draw.
When the browser has no WebGPU, or less than that tier needs, the page says so in place of the demo, and the module never starts.
Below the full tier's floor, the message links to the same address with `quality=handheld`, when the browser passes that tier's floor, which needs nothing past WebGPU's guaranteed limits and one feature.
WebGPU runs only in a secure context, so serve the page over HTTPS or open it from `http://localhost`.

## Limits

- The night rig lights the 128 lamps nearest the camera, 16 on a phone:
  every lit fragment loops over the lamps of its cluster, and the metropolis has hundreds.
- The frame times above are from an earlier browser build, which drew one shadow cascade, none by night and none from rooms.
  The full tier now draws three cascades and casts both, at a cost not yet measured in a browser.
- Strand layers (the grass blades) are not grown; their relief is in the maps.
- The four compiled `showcase:*` surfaces are shaders over the world,
  so the study scenes that wear them are not in the demo.
