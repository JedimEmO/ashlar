# ADR 0009: A streamed slice, its far ring and its walker

Status: accepted, 2026-11-18.

Status note, 2026-11-19, [ADR 0015](0015-the-browser-is-webgpu.md): the browser build is WebGPU.
The WebGL2 shader tests and `--webgl2-profile` named under "What this does not do" are gone;
`just webgpu`, which holds every pipeline to the browser floor on wgpu's noop device,
and the headless `just browser-check` stand in for a browser run.
The record below is kept as it was written.

## Context

Every piece of the game path had been built and tested alone, and nothing had been run together.
The integration template drew a village that floated in fog with no ground under it,
and it had never been built for `wasm32`.
No example streamed an `AshlarWorld`; only `world-frames`, a measuring tool, did.
Three gaps showed up the moment a world was streamed by a game:

- Nothing was drawn past a world's unload distance, so the horizon ended in a hard edge.
- A chunk's terrain loaded a frame or two after the trees and buildings standing on it,
  so a streamed-in chunk showed its props hanging in the air.
- A game with no physics engine had nothing to stand on.
  The colliders were there, but no height under a point that matched the ground the chunk drew.

Beside those sat a measurement gap.
`just budgets` held what a building cost to ship, and nothing held what one chunk costs to spawn.
A hitch while walking is made of that spawn, and a hosted runner has no GPU to time it on.

## Decision

The template becomes the flagship slice: a streamed settlement of fifteen 64 m chunks that a first-person walker crosses,
with a far ring in the library, a reveal on terrain, a height query in `ashlar`,
a walker in the template, and a gate on what a chunk spawn costs.

### A far chunk is the same files, spawned with less

`AshlarWorld::far` takes an optional `WorldFarRing`.
A chunk that is not near, and whose square comes within the ring's `distance`, is spawned *far*:
its terrain, structures and props as usual, but each root carries `AshlarSpawnBeyond(load − overhang)`.
`spawn_buildings` then leaves out every piece whose band ends before that distance,
so a far chunk draws coarse terrain, a structure's far levels and a tree's coarse levels and impostor,
and leaves out every piece that is gone by the distance where a near chunk would take over.
The ring has its own spawn budget, one chunk a frame by default, nearest first.

A chunk moving between near and far keeps the self it is leaving until the self it is going to has `AshlarChunkReady`.
Both are drawn for that frame, so a chunk is never missing.
A far chunk is let go past `FAR_UNLOAD_FACTOR` (1.12) times its distance, as near chunks are let go past their unload distance.

The settlement shows what the filter buys.
With a load distance of 100 m and the default 20 m overhang, the filter sits at 80 m.
The keep yard's far spawn is 80 pieces against 192 near, the timber cottage's is 61 against 203,
and a shrub, a fern and the reeds are not spawned far at all.

### A chunk is hidden until its ground has spawned

`spawn_chunk_hierarchy` spawns the chunk `Visibility::Hidden` and marks its terrain root `AshlarChunkTerrain`.
`reveal_chunks` turns the chunk `Visibility::Inherited` and puts `AshlarChunkReady` on it
on the frame its terrain root has `AshlarSpawned` or `AshlarFailed`.
A failed terrain reveals the chunk with a warning, so one broken file does not hide a chunk's buildings for good.

This does not make the terrain load sooner.
It makes nothing on the chunk show before the terrain does, which is the half of the problem a player sees.

### A height under a point belongs to `ashlar`

`PropCollider::height_at(x, z)` and `normal_at(x, z)` answer for a `HeightField`.
They read the triangle that the terrain's checkerboard split puts under the point,
so they are exact on the surface level 0 draws and not a bilinear blend of four corners.
Every game that stands anything on a terrain chunk needs this, with or without a physics engine,
and it is plain arithmetic over data `ashlar` already owns.
`crates/ashlar-terrain/tests/height_at.rs` holds it against level 0's own mesh: the worst difference over 400 seeded points was 1.8e-7 m.

### The walker is in the template, not the library

`integration-game` carries a kinematic capsule in `walk.rs`, with no `App` in it,
and feeds it from the colliders `ashlar-bevy` already spawns.
It walks and runs over terrain, floors, stairs and bridge decks, steps onto a riser up to 40 cm,
is stopped by walls, trunks and shut doors, and takes its door and gate proxies from `AshlarJointColliders`, placed where each joint stands.

A game with a physics engine builds its colliders from the same components and needs none of this.
A game without one needs something, and a copy in the template is something it can own and change.
The game links `bevy` and `ashlar-bevy` and nothing else.
`the_template_game_links_no_kernel_no_graph_engine_and_no_physics_engine` in `crates/ashlar-bevy/tests/boundary.rs` holds that.

### CI counts work, and a workstation measures milliseconds

A hosted runner has no GPU, and CPU time on shared cores varies by more than the regressions worth catching.
What one chunk spawn creates does not vary:
roots, pieces, joints, distinct materials and the bytes of its files.
`slice-stats` cooks the settlement, spawns every file near and far headless, and writes the worst of each figure.
`budgets check --chunks` holds them to `chunk_spawns` in `tools/web-probe/budgets.ron`, 10 % above the measurement.
The Web workflow runs it, and the walker over the cooked settlement too.

The milliseconds are `just spikes`: the camera walks the settlement three times with `world-frames`,
and `budgets check --only native` holds the median worst hitch and 95th-percentile frame to the `native` section.
It is local, and the file says so.
On the workstation that wrote the ceilings (an RTX 4090 over Vulkan) the worst hitch was 5.2 ms and the 95th percentile 4.8 ms.

### The slice preloads

The library is not changed for the first-spawn cost of an asset.
The slice holds every file (`WorldAssetRetention::Everything`) and draws a loading screen
until every chunk within the far ring has been spawned and revealed and every map a material wears has loaded.
Because the far ring covers the whole settlement from anywhere in it,
every template is resolved before the player can move.

## Alternatives we did not take

- **Merged far chunks (HLOD).** One merged mesh a chunk would cost fewer entities than a far spawn,
  but it is a second content step, with its own cooked files and its own seams.
  The far ring reuses the files that exist, and HLOD stays the next lever.
- **A far manifest of its own.** It doubles what the content step writes and what a developer has to keep in step.
- **Spawning everything and leaving it to `VisibilityRange`.** The ranges would cull the pieces,
  but a far chunk would still create every entity to hold them.
- **Avian or Rapier for the walker.**
  `avian3d` 0.7.0 depends on Bevy 0.19, so it would build.
  It ships no character controller, so a capsule would still be written on top of it,
  and it would put a second physics tree into `cargo test --workspace`.
- **Milliseconds in CI.** A ceiling that a shared runner can break by itself is a ceiling people learn to raise.

## What it costs

- A chunk starts hidden. Code that reads a chunk's `Visibility` before its terrain has spawned sees `Hidden`.
- A chunk is spawned twice in its life, far and then near, and for a frame or a few it is in both.
- The far filter is by distance band, not by visibility.
  A structure standing more than the overhang outside its chunk's square could lose a near piece for a frame or two at the handover;
  nothing in the settlement does.
- A far root still carries its colliders and joints.
  A game that builds physics from them must skip roots carrying `AshlarSpawnBeyond`, as the template's `colliders.rs` does.
- Every game that copies the walker copies about 1,700 lines with its tests, and owns them.
- The walker's rules are approximations, said plainly in its module:
  ground is the terrain under the capsule's centre, so on a 30° bank the downhill rim dips about 0.17 m into the slope;
  a cliff collides as the convex hull of its mesh, so its overhangs are filled;
  a sphere under 0.75 m (a shrub, a fern) does not block;
  a face steeper than 50° is a wall; and the river is wadable terrain.
- The native ceilings are one machine's.

## What this does not do

- Merged far chunks, and impostors for buildings. An impostor is a level of a prop and a building cannot carry one.
- Crouching, swimming and ladders. Jumping was taken up by [ADR 0012](0012-a-play-layer-that-names-things-by-cooked-ids.md).
- Breaking things in the slice, as first built. The keep yard's crates and wall stayed breakable through `AshlarBreak`,
  but with no physics a shard hung where it was cut. [ADR 0012](0012-a-play-layer-that-names-things-by-cooked-ids.md) settles the shards and offers it.
- Falling rain. The storm is the sky clouding over, the fog thickening, the wind rising and every surface wetting.
- A physics engine mapping that has been run; the table in `docs/guide/integration.md` is still unrun.
- A browser run in the gate. `cargo check --target wasm32-unknown-unknown -p integration-game`, the WebGL2 shader tests
  and the `--webgl2-profile` flag stand in for it; the slice has been built with trunk and not opened in a browser.

## Consequences

- `AshlarWorld` has a field `far` and `AshlarLoadedChunks` has a field `far`; a struct literal of either needs them.
- `ashlar-bevy`'s prelude gains `WorldFarRing`, `AshlarFarChunk`, `AshlarChunkTerrain`, `AshlarChunkReady`,
  `FAR_UNLOAD_FACTOR` and `AshlarSpawnBeyond`.
- `integration-content` is a library and a binary: `cook` is the content step as a function,
  so `world-frames`, `slice-stats` and the tests cook the same settlement the game reads.
- `just budgets` needs `slice-stats`, and `tools/web-probe/budgets.ron` holds `chunk_spawns` and `native` sections.
- The template's buildings are the showcase's keep yard, timber cottage and stone bridge and the game's own adobe green,
  so a developer copying the template swaps `ashlar-showcase` for their own kit crate.

## Amendment, 2026-11-19: houses, lamps and a bigger chunk

[ADR 0013](0013-glazing-and-houses-you-can-enter.md) changes what the settlement holds.

- The green keeps one hand-authored adobe cottage, enterable, and the old second cottage is gone.
  Four generated, furnished houses stand around it: `house-baker`, `house-stone`, `house-cottage` and `house-brick`.
  `house-stone` stands at `[55, 100]`, in chunk `[1, 2]`, because the ground north of the green is 1.4 m higher.
- The template spawns a `PointLight` per room near the camera and eases the exposure while the camera is in a room (`examples/integration-game/src/lights.rs`),
  so "lamps are emissive only" no longer holds for the rooms near the camera.
- The worst chunk spawns 688 near pieces and 227 far, from 396 and 152, with 50 materials and 3,767,802 file bytes.
  `tools/web-probe/budgets.ron` holds those ceilings.
- The tour is 37 stills and the walk tests enter every room of every house.
