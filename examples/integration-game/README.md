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
You start on the road facing east.

- A streamed `AshlarWorld`, held whole, with a far ring to 300 m, so the settlement is drawn from anywhere in it.
- A walker on the ground: terrain, bridge deck, floors and stairs, stopped by walls, trunks and shut doors.
- Doors and gates on hinges and sliders, which `E` opens and shuts.
- Portal culling on every building, with the HUD saying how many rooms it hides.
- A day that runs in eight minutes, and a storm that comes in over twenty seconds.
- A loading screen that holds until every file is in and every chunk in range is spawned.

## Controls

| Key | Does |
| --- | --- |
| `W` `A` `S` `D`, arrows | Walk; `Shift` runs |
| Mouse | Look; click captures it and `Esc` lets it go |
| `E` | Open or shut the door or gate within 2.5 m |
| `R` | Bring the storm in or out |
| `T` | Pause or resume the day |
| `[` `]` | Move the day an hour back or forward |
| `N` | Jump between noon and 23:00 |
| `P` | Turn portal culling off and on |
| `F` | Fly the camera free of the walker; `Space` and `C` go up and down |
| `F3` | Hide the HUD |

The HUD is one line: position, near and far chunks, pieces drawn, rooms culled, the hour, the weather, the frame time and the door in reach.
Switch `P` off at the cottage's front door to see what the culler hides.

## Options

| Option | Does |
| --- | --- |
| `--webgl2-profile` | Draw with the browser's choices on a device held to WebGL2's limits |
| `--handheld` | `SurfaceQuality::HANDHELD`: no stochastic lattice, no parallax |
| `--tour DIR` | Take nine stills into `DIR` and exit |
| `--screenshot PATH` | Take one still and exit; `--shot NAME` picks one of the nine |
| `--at X,Z`, `--yaw DEG`, `--pitch DEG`, `--lift M`, `--hour H`, `--storm 0\|1`, `--doors open\|shut` | Take any still |

`just slice --webgl2-profile` passes the options through.
The stills are 1280 by 800, taken headless on a manual clock of a sixtieth of a second.
Each waits for what the loading screen waits for, and then for 30 frames, and a still that is not ready after 6,000 frames fails the run.
The nine are `spawn`, `green`, `cottage-door`, `cottage-inside`, `bridge`, `keep-gate`, `far-view`, `night` and `storm`.
`just slice-tour` writes them into `target/slice/tour`.

## In the browser

```sh
just slice-web
just slice-serve
```

The first cooks the settlement with its block-compressed copy and runs `trunk build --release` into `target/slice/dist`.
The second serves it on port 8081.
You need `trunk` and the `wasm32-unknown-unknown` target.
The slice has been built this way and has not been opened in a browser; open `http://localhost:8081/` in Chrome or Firefox, walk to the bridge, and read the console.
The module is 54,185,550 bytes raw and 14,128,732 gzipped, with Bevy's `default` features and the plain `release` profile.

Without a browser, `cargo check --target wasm32-unknown-unknown -p integration-game` and `--webgl2-profile` stand in for it.
[The integration guide](../../docs/guide/integration.md#in-the-browser) has all four checks.

## Where things are

| File | What it holds |
| --- | --- |
| `src/lib.rs` | `SlicePlugin`, the view for each `Profile`, and the choice of maps |
| `src/walk.rs` | The walker and its collision world, with no `App` in it |
| `src/colliders.rs` | Feeds the walker from the colliders the plugin spawns, and moves the player |
| `src/doors.rs` | `E` |
| `src/sky.rs` | The day and the storm |
| `src/hud.rs` | The loading test, the loading screen and the HUD |
| `src/capture.rs` | The stills |
| `src/landmarks.rs` | The settlement's numbers, as `f32` twins of `integration_content::settlement`; a test in `tools/web-probe` holds them equal |

`just slice-check` runs the walker over the cooked settlement, and [Testing and CI](../../docs/guide/testing.md#the-template-settlement) says what else holds it.

## Copying it

Take both crates, `integration-content` and this one.
Swap the `ashlar-showcase` dependency in `integration-content` for your own kit, and write your own `settlement::spec()`.
Put its landmark numbers in `landmarks.rs`.
Keep `walk.rs` if you have no physics engine, and drop it and build colliders from `AshlarColliders` and `AshlarJointColliders` if you have one.
Run `cargo tree -e normal -p integration-game` against your copy; it should list neither `ashlar-manifold` nor `ashlar-material`.

## What it is not

It is not a game. There is no jumping, no swimming and no inventory, and the breakable crates in the keep yard are not offered.
The storm has no falling rain, and the interiors have no lights of their own, so the cottage's hall is dim.
The walker wades the river and treats a cliff as a solid hull.
