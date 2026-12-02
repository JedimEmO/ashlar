# ashlar-world

Worlds of several terrain chunks for the [`ashlar`](https://github.com/JedimEmO/ashlar) content step:
a `WorldSpec` names the chunks, the rivers and roads that cross them, the buildings that stand on them
and the props scattered over them, and `generate_world` turns it into stitched terrain chunks,
a catalogue of props and a `WorldManifest` a game streams.
It links no Bevy, does no file IO and links no solid kernel.

```rust
use ashlar_world::{WorldBiome, WorldSpec, generate_world};

let spec = WorldSpec::new("demo:valley", 7, 52.0, WorldBiome::RiverValley)
    .with_rect_chunks(0..=1, 0..=1);
let world = generate_world(&spec)?;
assert_eq!(world.terrain_chunks.len(), 4);
# Ok::<(), ashlar_world::WorldError>(())
```

What a spec holds:

- Chunks as `[x, z]` coordinates on a square grid of `chunk_size` metres,
  and a `WorldBiome` that picks the terrain preset.
- `RiverSpline`s and `PathSpline`s in world coordinates, carved into every chunk they cross.
- `WorldStructure`s: a building key, a position and a `StructurePad` graded into the terrain.
- `WorldPropArchetype`s (trees, rocks, deadwood, reeds and grass tufts from `ashlar-organic`),
  placed by hand as `WorldHeroProp`s or scattered by `BiomeScatterRule`s.
- `ScatterStratum`s for plants too many to be a placement each, added with `WorldSpec::with_stratum`.
  A layer's `species` is an archetype's key.
- The distances a game streams chunks at, measured to the nearest point of a chunk's square.

Neighbouring chunks are generated from the same world-space height, pads, roads and rivers,
so at their shared border they agree in height, normal and splat weights,
and only the outer border of the world gets skirts.
Terrain levels of detail keep the border at full resolution, so the border still agrees between two chunks at different levels.
After cooking, positions are quantised per mesh, so two neighbours can differ by under one quantisation step.
The same seed and spec give the same manifest and bytes on one machine.

A stratum's points are not in the manifest's `props`.
`generate_world` places them on each chunk with the world's seed, so they tile across borders,
and `GeneratedWorld::scatter_file` gathers a chunk's points into an `ashlar::scatter::ScatterFile`.
The manifest names each chunk's file in `scatter_asset` and each species' prop in `scatter_species`.
A world without strata has neither field in its manifest.

A stratum keeps off pads, roads and rivers, and off three more things a world declares:
a structure's `with_scatter_exclusion`, a `ScatterClearing` given to `WorldSpec::with_scatter_clearing`,
and the foot of every placement of an archetype built `with_ground_clearing`.
A seeded rule draws from a stream numbered by its place among the world's rules;
`BiomeScatterRule::with_stream` pins it, so a rule keeps its placements when one before it is removed.
`BiomeScatterRule::as_stratum` plants a rule's placements in the scatter files in place of props, each within a tenth of a lattice cell of where the prop stood, and `GeneratedWorld::plantings` counts the ones moved.

`ashlar_content::Content::write_world` cooks the result for a game,
and `ashlar-bevy`'s `AshlarWorld` streams it.
It writes a `.scatter` file a chunk for a world with strata.
`ashlar_bevy::scatter::ScatterPlugin`, behind the `scatter` feature, draws them as instances,
and a game that draws its own plants reads one with `ScatterFile::decode`.
`GeneratedWorld::compose_scene` joins everything into one building and a prop list instead,
which is how the preview shows a world; it merges parts of different structures that share an id.

## Layering

```text
ashlar                 the domain and the WorldManifest wire types.
  <- ashlar-organic    rocks, cliffs, trees and deadwood.
  <- ashlar-terrain    terrain chunks, rivers and roads.
  <- ashlar-world      <- you are here. Multi-chunk world assembly.
  <- ashlar-content    cooks every chunk, building and prop, and the manifest.
  <- ashlar-bevy       streams chunks from the manifest, with no content crate linked.
```

The [worlds guide](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/worlds.md) walks through the whole path.

## Licence

MIT or Apache-2.0, at your option.
