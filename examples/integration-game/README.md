# integration-game

The template game: a first-person walk through a streamed settlement, drawn from files the content step wrote.
It is the half of the template a game copies for its runtime, and it links `ashlar-bevy` and `bevy` and nothing else.

A game that ships baked buildings needs more than a plugin.
It needs a world that streams, ground under what stands on it, something to walk with,
doors that open, and a way to see that it still draws in a browser.
This crate does those things on top of `AshlarPlugin`, so you can read each one at the size a game would write it.

```sh
just slice
```

That runs `integration-content` to cook the settlement into `examples/integration-game/assets`, then opens the game.
The first cook bakes every material and took 76 s on three threads with `--features bc`; the content step replays its cache after that in about 3 s.
Plain `cargo run --release -p integration-content` and `cargo run --release -p integration-game` do the same in two steps.

Nothing it loads is committed. The Rust in `examples/integration-content` is the only source.

## What is in it

The settlement is fifteen 64 m chunks of river valley.
A cobbled road runs from the west edge through a hamlet, over a stone bridge and up to a keep on the east rise,
with trees, shrubs, reeds and rocks scattered, and two tree species that end in impostors.
Four generated houses stand off the road, each furnished by its rooms, and a hand-written adobe cottage stands on the green.
You start on the road facing east.

- A streamed `AshlarWorld`, held whole, with a far ring to 300 m, so the settlement is drawn from anywhere in it.
- A walker on the ground: terrain, bridge deck, floors and stairs, stopped by walls, trunks and shut doors.
  It runs by default, starts and stops over a few frames, jumps 0.95 m and may step up one riser before it lands.
- A camera that glides up a stair, dips on a landing and bobs a little at a stride.
- Doors and gates on hinges and sliders, which `E` opens and shuts.
- Four houses you can walk into, with leaves on their doors, windows you see through from both sides, and a lamp in every room near you.
  The lamp is `src/lights.rs`: up to 28 lights in the rooms nearest you, three of them casting shadows, in the browser as natively, and the exposure opens a little when you step inside.
- A play layer on top: a crosshair and a label that names what you look at, chests to search, three readable books,
  a locked keep and the key to it, crates and a wall that break, fatigue that jumps spend and rest restores, and a day count.
- Air: haze the sun's beams and the shadowed lamps' cones show in, flames and sparks in every hearth and range, candle flames by night,
  smoke from every chimney in the village, and dust in the rooms you are in, in `src/air.rs`.
  The haze and the dust are the look's, and `plain` has neither.
- Portal culling on every building, with the HUD saying how many rooms it hides.
- A day that runs in 24 minutes, and a storm that comes in over twenty seconds with its rain.
- A loading screen that holds until every file is in and every chunk in range is spawned.

## The station

```sh
just station
```

The second place is a space station: four pressure sections in a line, a docking collar and an airlock at one end and an observation bridge at the other, under a sky of stars and a planet, with no ground and no weather.
`integration-content -- --place station` cooks it under `assets/station/`, and `--place station` walks it.
You start in the collar, facing the airlock, and a walk begins by cycling it.

Nothing in it is lit by a sun: the rooms are lit by their strips, panels, glows, guides and lamps, which the game reads from instance ids.
The ship's clock is the day, and from 22:00 to 06:00 the strips fall and turn amber.
`R` does nothing here; there is no storm.

- `E` on the airlock's panel cycles it: both doors shut for four seconds and then the far one opens.
- Doors and hatches are sliders, and `E` opens and shuts them.
- A breaker on engineering's east wall cuts the power to the hab and the works, and the guides burn red.
- The bridge bulkhead is locked to `keycard-bridge`, which is in the engineer's locker in the first cabin.
- A console opens a text: the dock log, the shift log, the hydroponics schedule, the orbital note or the galley menu.
- Lockers open with the search panel, and a slate, cartridge, mug, tray, tool or fuse is taken as itself.

`--tour DIR --place station` takes the station's 26 stills, `just station-tour` takes them in `soft`, and `just station-look station-cabin` retakes a few beside their accepted ones.
The handheld tier runs the station and was not tuned for it.

## The metropolis

```sh
cargo run --release -p integration-content -- --place metropolis
cargo run --release -p integration-game -- --place metropolis
```

The third place is a district of a dark city: three by three blocks of towers, tenements, a night market and a landmark of 64 storeys, with a skyline round it.
It is the showcase's city kit, laid a building a block so it streams: the blocks within 64 m are drawn whole and the rest from their far levels.
You start on a pavement at 21:00 in the rain. `N` and `R` give you the day and a dry night.

A city has no ground under it but its streets, so the walker and the people stand on the kit's own proxies: the carriageway, a kerb above it, a lobby's floor a step above that.
Lamps, signs, stalls and shopfronts throw light, which the game hangs from the cooked files; the 72 nearest burn.

- `E` slides a lobby's doors, and people open them as they come.
- Nineteen people live here and keep their own hours: clerks, stallholders, couriers, the patrol, residents and the street works. Half of them keep the night.
- A crowd of 40 more walks the pavements and stands in the market; `--crowd N` sets another number, and `--crowd 0` leaves the streets to the residents.
- `integration-content diary --place metropolis --at 21` says where everybody is at an hour.

`--tour DIR --place metropolis` takes its 18 stills.
The place has no haze and no traffic, and the handheld tier was not tuned for it.

## Controls

| Key | Does |
| --- | --- |
| `W` `A` `S` `D`, arrows | Run; hold `Shift` to walk; `Caps Lock` toggles always-walk |
| `Space` | Jump |
| Mouse | Look; click captures it and `Esc` lets it go; `-` and `=` change its speed |
| `E` | Use what the crosshair is on: open, close, search, read, unlock |
| Left click | Strike what the crosshair is on, a crate or the loose wall |
| `Tab` | What you carry |
| `Z` (hold) | Rest; the day runs on an hour a second |
| `B` | Head bob off and on |
| `R` | Bring the storm in or out |
| `T` | Pause or resume the day |
| `[` `]` | Move the day an hour back or forward |
| `N` | Jump between noon and 23:00 |
| `P` | Turn portal culling off and on |
| `F` | Fly the camera free of the walker; `Space` and `C` go up and down |
| `F3` | Show the debug line |
| `F4` | Step the look: `plain`, `soft`, `heavy`, `paint` |
| `F1` | Hide the panel, or show it |
| `G` | Play the watch changing at the bridge; it also plays by itself as the clock passes 17:36 |
| `Enter` | Skip the scene that plays |

A window also has a small panel in the bottom right corner, for somebody who has not read this table.
It has a row of buttons each for the place, the look, the time of day and the weather, and two lines on how to move.
The mouse cannot press a button while it looks around; `Esc` frees it, and a click on the panel does not capture it again.
A place's button starts the game again in that place, with the look that is on,
and a place whose files are not cooked is greyed.
No still has the panel, and `--no-panel` leaves it out of a window.

Look at a door, a chest or a shelf and a label under the crosshair says what it is and which key uses it.
A jump spends fatigue and a walker with too little left is too winded to jump; stand, walk or hold `Z` to get it back.
The keep is locked, and the cottage's landing shelf says where the key is.
The debug line is one line: position, near and far chunks, pieces drawn, rooms culled, the hour, the weather and the frame time.
Switch `P` off at the cottage's front door to see what the culler hides.

## Options

| Option | Does |
| --- | --- |
| `--handheld` | `SurfaceQuality::HANDHELD`: no stochastic lattice, no parallax, and `AshlarParticleBudget::HANDHELD` with no haze |
| `--place NAME` | Walk `settlement`, the default, `station` or `metropolis`; every other option applies to each |
| `--look NAME` | Start in a look, `soft` by default |
| `--tier desktop\|browser` | Draw what a browser build draws, `browser`, or every look as written, `desktop`, the default natively |
| `--no-panel` | Open the window without the panel |
| `--inside` | Start the station past its airlock, in the dock, as a browser's page does |
| `--tour DIR` | Take the tour's 69 stills into `DIR` and exit; with `--place station`, the station's 26 |
| `--looks a,b,c` | With `--tour`, take each still in each look, and put them side by side in `<still>.compare.png` |
| `--shots a,b` | With `--tour`, take only the stills named |
| `--play-tour DIR` | Take eight stills of the play layer, HUD drawn, into `DIR` and exit |
| `--screenshot PATH` | Take one still and exit; `--shot NAME` picks one of the tour's |
| `--at X,Z`, `--yaw DEG`, `--pitch DEG`, `--lift M`, `--hour H`, `--storm 0\|1`, `--doors open\|shut` | Take any still |
| `--shot NAME`, or any of the row above, without `--screenshot` | Open the window standing there, the day held at its hour |
| `--air on\|off` | The haze and every emitter, on by default; `off` for an A/B |
| `--flicker DIR` | Count the shadow flicker of each shot named by `--shots`, one frame of the day apart, and fail past `--flicker-ceiling N` (by default each shot's own, 1,200 on `sun-patch` and 850 on `beam`) or when a pair steps the whole frame; it starts in `plain` unless `--look` is given |
| `--time DIR` | Time 300 frames of each shot into `DIR/time.jsonl` |
| `--size WxH` | Draw the stills and the timing at another size |
| `--cascades COUNT,FIRST[,MAP[,DEPTH,NORMAL]]` | Try other sun shadow cascades |
| `--scene NAME` | Play a staged scene as the game starts; a still of it is taken at its hour unless `--at` or `--hour` place it |
| `--scene-at SECONDS` | Hold the scene at that time, for `--screenshot` or `--time` |
| `--scene-after SECONDS` | Wait that long before playing it |
| `--no-close-ups` | Play it with everybody's own head |

`just slice --handheld` passes the options through.
The stills are 1280 by 800, taken headless on a manual clock of a sixtieth of a second.
Each waits for what the loading screen waits for and the pipelines it draws with, the particles' compute pipeline among them,
then settles the particles for six seconds of `AshlarClock` and holds the clock, then waits 30 frames; a still that is not ready after 6,000 frames fails the run.
The tour is the slice's nine, `spawn`, `green`, `cottage-door`, `cottage-inside`, `bridge`, `keep-gate`, `far-view`, `night` and `storm`,
and 35 of the houses (`capture::houses_tour`): `houses-street` and `baker-door`; for each house `<house>-window-out`, `-window-in-day` and `-window-in-night`;
a room of each kind (`stone-kitchen`, `stone-bedroom`, `stone-bath`, `stone-store`, `cottage-living`, `brick-stair`, `brick-study`, `baker-bath`) and the adobe cottage inside and by night;
`stone-bedroom-night` and `village-night`; `handover-58` and `handover-62`, a lit window just inside the 60 m handover to the far pane and just past it, and `handover-58-day` and `handover-62-day`;
and `stone-kitchen-night`, `cottage-living-night`, `sun-patch`, `hearth-night` and `brick-stair-night`.
The last six are the air's: `beam`, the sun patch's shaft, `motes` across it, `hearth-fire` and `candle` by night, and `chimney` and `chimney-storm` from south of the green.
They run without the play layer, so they draw what the slice drew before it had one.
Ten more, `capture::populate_tour`, are by day and show what lives in the settlement: `keep-yard-over`, `baker-back`, `between-houses`, `keep-inside`, `cottage-parlour`, `stone-yard`, `cottage-garden`, `green-common`, `stone-store-full` and `keep-armoury`.
The play tour's eight are `play-door`, `play-container`, `play-read`, `play-inventory`, `play-locked`, `play-broken`, `play-rest` and `play-night`.
`just slice-tour` writes them into `target/slice/tour`, and `just slice-tour looks` writes them in all three looks into `target/slice/looks`.
`just slice-tour air` takes the air's six in all three looks, `just slice-flicker` the flicker check on `sun-patch` and `beam`, and `just slice-cost air` the timing with the air off and on.
`just look stone-kitchen` takes a few stills beside the accepted ones after a change, and `just stills-diff` the whole tour ([testing](../../docs/guide/testing.md#iterating-on-looks)).

## In the browser

```sh
just slice-web
just serve slice
```

The first builds the body pack if it is not there, cooks the settlement and the station with their block-compressed copies,
and runs `trunk build --release` into `target/slice/dist`.
The second serves it on port 8081.
You need `trunk` and the `wasm32-unknown-unknown` target.
Open `http://localhost:8081/` in a desktop browser with WebGPU.
This build is the project site's `demo/`; `examples/web/site/game.sh` makes it for both.

A browser has no command line, so the page's query string carries the options (`src/page.rs`):

| Key | Does |
| --- | --- |
| `place` | `settlement`, `station` or `metropolis`; the panel's place buttons open the page with it |
| `look` | The look to start in |
| `tier` | `browser`, the default in a browser, or `desktop` |
| `panel` | `0` leaves the panel out |
| `inside` | `0` starts the station in its docking collar, as the game does natively; a page starts past the airlock |
| `shot` | Stand where a tour's still is taken, at its hour, with the day held |
| `at`, `yaw`, `pitch`, `hour`, `storm` | Or stand at `X,Z`, facing degrees, at an hour, in a storm (`1`) |

`?place=station&look=paint` is the station, painted.
`ASHLAR_PLACES=settlement,station,metropolis just slice-web` cooks other places,
and the game is compiled with the list, because a browser cannot look for a place's files before it asks for them.

The browser draws the frame the desktop draws: `Hdr`, SSAO, the sky's environment light, three shadow cascades, the 28 room lights with their shadows, the haze, the particles, bloom, the film pass and the paint.
Bevy's `webgpu` feature is the only browser backend the manifest names; its `default` features are written out without the GL backend that `default_platform` brings.

A page does two things otherwise than the desktop, and `src/tier.rs` is where they are written down.
The first is the wait. While the place is coming in, the game asks only for the people within 30 m,
so their files do not share the connection with the place itself, and for the rest once the loading screen has gone.
They walk in as they arrive.

The second is the `paint` look.
The `paint` look's filter reads 361 texels a pixel at its radius of 8, and tries each against eight sectors.
On an RTX 4090 that pass took 1.1 ms at 1280 by 800 and 4.1 ms at 2560 by 1600, and a visitor's GPU may be ten times slower.
In a browser the filter reads the same kernel along its sectors' own strips, `AshlarPaintTaps::Spokes`,
which took 0.8 ms at 2560 by 1600 and paints the same strokes, since the radius is the same.
`--tier browser` draws it natively, to set a still beside the desktop's.

In Chrome the kernel costs far more than it does natively.
With `?tier=desktop` the station's mess drew a frame in 84 ms at 1280 by 800 on that GPU, against 8.5 ms with the spokes,
so the browser tier is what makes the look usable there at all.

Measured 2026-11-29 in headless Chrome 158 on an RTX 4090 at 1280 by 800, served from the same machine.
The frame times are from `just slice-web`; the downloads are the site's build,
which cooks the people's maps at half the side (`integration-content --people-maps half`) and ships the block-compressed copies alone.

| | Hamlet | Station |
| --- | --- | --- |
| Module | 63.2 MB raw, 14.3 MB gzipped | the same module |
| Fetched before the first walk, at 50 Mbit/s | 90 MB: the module, 44 MB of maps, 31 MB of buildings and terrain | 69 MB: the module, 25 MB of maps, 9 MB of the station, 21 MB of crew |
| Fetched after it | 51 MB of people | 8 MB of crew |
| The wait at 50 Mbit/s | 24 s | 21 s |
| From the live site, where the host compresses the buildings' files | 80 MB and 16 s to the first walk | 63 MB and 9 s |
| First frame and the loading screen gone, from a local server | 3.4 s and 7.1 s | 3.6 s and 7.1 s |
| A frame in `plain`, `soft`, `heavy`, `paint` | 7.4, 7.3, 7.5 and 7.9 ms | 6.4, 7.6, 7.7 and 8.5 ms |

The frame is the main thread's on that machine and not the GPU's: the time between frames is the time spent in the frame's callback.
At 3840 by 2160 the hamlet took 9.7 ms in `soft` and 9.1 ms in `paint`.

The metropolis, measured the same way on 2026-11-30, fetches 75 MB before the first walk and 60 MB of people after it, a wait of 23 s at 50 Mbit/s.

With the people's maps at their full size the hamlet's people are 80 MB and the station's 44 MB.
At half the side a person at arm's length in `soft` looks the same; a body's file goes from 4.2 MB to 2.3 MB, since about half of it is its mesh and its clips.
The hamlet's wait is the place itself now, and the maps cannot be baked smaller without coarsening the material graphs, whose lattices are 512 cells.

Before the page fetches the module, `crates/ashlar-bevy/web/webgpu-check.mjs` asks the browser for a WebGPU adapter and holds its limits to the browser floor, 24 sampled and 8 storage textures per shader stage, and its features to `rg11b10ufloat-renderable` and `float32-filterable`.
When the browser has no WebGPU, no adapter or a smaller one, the page says which in place of the game, and the module never starts.
WebGPU runs only in a secure context, so serve the page over HTTPS or open it from `localhost` on the machine that serves it; a LAN address over plain HTTP gets the message and no game.
Chrome on Linux under X11 with an NVIDIA GPU offers no WebGPU adapter until `chrome://flags/#enable-unsafe-webgpu` is on; under Wayland it does.

Without opening a browser, `cargo check --target wasm32-unknown-unknown -p integration-game` checks that the module builds, and `just browser-check` loads it in headless Chrome on this machine's GPU.
`node tools/web-probe/probe.mjs --app slice --query "place=station&look=paint" --capture` times its frames there and reads the canvas back from the GPU as a PNG, which a headless screenshot does not show.
[The integration guide](../../docs/guide/integration.md#in-the-browser) has all the checks.

## Where things are

| File | What it holds |
| --- | --- |
| `src/lib.rs` | `SlicePlugin`, the view, and the choice of maps |
| `src/walk.rs` | The walker and its collision world, with no `App` in it |
| `src/colliders.rs` | Feeds the walker from the colliders the plugin spawns, moves the player, and fences the world |
| `src/view.rs` | Camera feel: step smoothing, the landing dip, the bob and the strike's kick |
| `src/doors.rs` | `E` on the nearest door, when the play layer is not there |
| `src/sky.rs` | The day and the storm |
| `src/look.rs` | The four looks, `F4`, and the systems that dress the camera, the sun, the sky's light and the indoor bounce |
| `src/lights.rs` | The room lights near the camera, kept in their rooms, and the exposure that opens indoors |
| `src/fixtures.rs` | Where each light goes, read from a building's cooked furniture ids and its rooms |
| `src/air.rs` | The haze by look, hour and weather, and the fires, smoke and dust, read from the same ids and rooms |
| `src/hud.rs` | The loading test, the loading screen and the debug line |
| `src/panel.rs` | The panel: the place, the look, the time of day and the weather as buttons |
| `src/tier.rs` | `Tier`: what a browser draws cheaper than the desktop |
| `src/page.rs` | The options in a browser page's query string, and a window that opens standing at a shot |
| `src/scenes.rs` | The staged scenes: who plays which role, when one plays, the ground under it, and its lines on screen |
| `src/play/` | The game on top: `target`, `things`, `devices`, `items`, `texts`, `fatigue`, `rest`, `breaking`, `ui` and `stills` |
| `src/capture.rs` | The stills |
| `src/landmarks.rs` | The settlement's numbers, and `landmarks::station`'s, as `f32` twins of `integration_content::settlement` and `integration_content::station`; tests in `tools/web-probe` hold them equal |
| `src/place.rs` | `Place`: which manifest and maps, where the player starts and which tour; a browser page picks it with `?place=` |
| `src/space.rs` | The station's sky, its fixed sun and environment light, and the night shift |
| `src/city.rs` | The metropolis's lights, read from the cooked files, the share of the night sky a street keeps, and its crowd |
| `play/station.rs` | The airlock, the breaker, the card lock, the lockers and the consoles |

`just slice-check` runs the walker over the cooked settlement and `tools/web-probe/tests/slice_jump.rs`, which checks that no roof is within a jump of anything a walker can stand on, and [Testing and CI](../../docs/guide/testing.md#the-template-settlement) says what else holds it.

## Copying it

Take both crates, `integration-content` and this one.
Swap the `ashlar-showcase` dependency in `integration-content` for your own kit, and write your own `settlement::spec()`.
Put its landmark numbers in `landmarks.rs`.
The play layer is one block in `main.rs` and the `src/play/` directory.
Keep it and write your own rows in `play/things.rs`, or delete it: remove `src/play/`, `pub mod play;` in `lib.rs`, the block between `// play: begin` and `// play: end`, and `tests/play.rs` and `tests/hud.rs`.
What is left is the walk, with `E` on the nearest door.
The room lights are two modules and a few lines in `lib.rs`, `pub mod lights;`, `pub mod fixtures;` and `lights::plugin`; copy them, replace them or delete both.
The look writes `lights::Lamps`, and the lights read it, so a game without the look keeps the lights' default, `soft`.
The air is `pub mod air;` and `air::plugin`, and reads the fixtures, the lights' `RoomSight` and the look's `AirLook`; delete it and nothing else changes.
Keep `walk.rs` if you have no physics engine, and drop it and build colliders from `AshlarColliders` and `AshlarJointColliders` if you have one.
Run `cargo tree -e normal -p integration-game` against your copy; it should list neither `ashlar-manifold` nor `ashlar-material`.

## What it is not

It is a slice of a game, not a game.
There is no sound, no saving, no health and no combat, and no swimming or crouching.
The settlement has no loose items to pick up; what you carry comes out of containers.
Shards from a broken crate fall and rest but do not collide with each other.
Rain falls near the camera and nowhere else, and through an awning you stand outside of.
Room lights without a shadow leak a little: two rooms seen at once, both lit and neither shadowed, light each other, and an unshadowed pendant upstairs lights the walls below it through the ceiling.
Only three shadow units go round, so from the street that is every room seen past the nearest few.
Trees sway by Bevy's own clock, so a still with a tree in it can differ between runs; the rest of a still is held by `AshlarClock`.
The sun's shadow still flickers a little at the edges of a sun patch as the day turns, and the haze bands a little without a temporal filter.
In `soft` and `heavy` the day's bloom steps the whole picture by about 3 % now and then, for a reason we have not found.
Only shadowed lights scatter in the haze, so a fire glows by its flames and not in the air.
The walker wades the river and treats a cliff as a solid hull.
