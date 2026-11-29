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
- A day that runs in 24 minutes, and a storm that comes in over twenty seconds.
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
| `G` | Play the watch changing at the bridge; it also plays by itself as the clock passes 17:36 |
| `Enter` | Skip the scene that plays |

Look at a door, a chest or a shelf and a label under the crosshair says what it is and which key uses it.
A jump spends fatigue and a walker with too little left is too winded to jump; stand, walk or hold `Z` to get it back.
The keep is locked, and the cottage's landing shelf says where the key is.
The debug line is one line: position, near and far chunks, pieces drawn, rooms culled, the hour, the weather and the frame time.
Switch `P` off at the cottage's front door to see what the culler hides.

## Options

| Option | Does |
| --- | --- |
| `--handheld` | `SurfaceQuality::HANDHELD`: no stochastic lattice, no parallax, and `AshlarParticleBudget::HANDHELD` with no haze |
| `--place NAME` | Walk `settlement`, the default, or `station`; every other option applies to either |
| `--look NAME` | Start in a look, `soft` by default |
| `--tour DIR` | Take the tour's 69 stills into `DIR` and exit; with `--place station`, the station's 26 |
| `--looks a,b,c` | With `--tour`, take each still in each look, and put them side by side in `<still>.compare.png` |
| `--shots a,b` | With `--tour`, take only the stills named |
| `--play-tour DIR` | Take eight stills of the play layer, HUD drawn, into `DIR` and exit |
| `--screenshot PATH` | Take one still and exit; `--shot NAME` picks one of the tour's |
| `--at X,Z`, `--yaw DEG`, `--pitch DEG`, `--lift M`, `--hour H`, `--storm 0\|1`, `--doors open\|shut` | Take any still |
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

The first cooks the settlement with its block-compressed copy and runs `trunk build --release` into `target/slice/dist`.
The second serves it on port 8081.
You need `trunk` and the `wasm32-unknown-unknown` target.
Open `http://localhost:8081/` in a browser with WebGPU, walk to the bridge, and read the console.

The browser draws the frame the desktop draws: `Hdr`, SSAO, the sky's environment light, three shadow cascades, the 28 room lights with their shadows, the haze, the particles, bloom and the film pass.
Bevy's `webgpu` feature is the only browser backend the manifest names; its `default` features are written out without the GL backend that `default_platform` brings.
`just slice-web` on 2026-11-19 wrote a module of 42,920,330 bytes raw and 13,125,565 gzipped, with wasm-opt at `-Oz`.

Before the page fetches the module, `crates/ashlar-bevy/web/webgpu-check.mjs` asks the browser for a WebGPU adapter and holds its limits to the browser floor, 24 sampled and 8 storage textures per shader stage, and its features to `rg11b10ufloat-renderable` and `float32-filterable`.
When the browser has no WebGPU, no adapter or a smaller one, the page says which in place of the game, and the module never starts.
WebGPU runs only in a secure context, so serve the page over HTTPS or open it from `localhost` on the machine that serves it; a LAN address over plain HTTP gets the message and no game.
Chrome on Linux under X11 with an NVIDIA GPU offers no WebGPU adapter until `chrome://flags/#enable-unsafe-webgpu` is on; under Wayland it does.

Without opening a browser, `cargo check --target wasm32-unknown-unknown -p integration-game` checks that the module builds, and `just browser-check` loads it in headless Chrome on this machine's GPU.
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
| `src/scenes.rs` | The staged scenes: who plays which role, when one plays, the ground under it, and its lines on screen |
| `src/play/` | The game on top: `target`, `things`, `devices`, `items`, `texts`, `fatigue`, `rest`, `breaking`, `ui` and `stills` |
| `src/capture.rs` | The stills |
| `src/landmarks.rs` | The settlement's numbers, and `landmarks::station`'s, as `f32` twins of `integration_content::settlement` and `integration_content::station`; tests in `tools/web-probe` hold them equal |
| `src/place.rs` | `Place`: which manifest and maps, where the player starts and which tour; a browser build picks it from `ASHLAR_PLACE` |
| `src/space.rs` | The station's sky, its fixed sun and environment light, and the night shift |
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
The storm has no falling rain.
Room lights without a shadow leak a little: two rooms seen at once, both lit and neither shadowed, light each other, and an unshadowed pendant upstairs lights the walls below it through the ceiling.
Only three shadow units go round, so from the street that is every room seen past the nearest few.
Trees sway by Bevy's own clock, so a still with a tree in it can differ between runs; the rest of a still is held by `AshlarClock`.
The sun's shadow still flickers a little at the edges of a sun patch as the day turns, and the haze bands a little without a temporal filter.
In `soft` and `heavy` the day's bloom steps the whole picture by about 3 % now and then, for a reason we have not found.
Only shadowed lights scatter in the haze, so a fire glows by its flames and not in the air.
The walker wades the river and treats a cliff as a solid hull.
