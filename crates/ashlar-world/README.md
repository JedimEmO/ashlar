# ashlar-world

Declarative multi-chunk world authoring, cross-chunk terrain and foundation
stitching, biome prop scatter, and serializable streaming manifests
(`ashlar::WorldManifest`) for [`ashlar`](https://github.com/JedimEmO/ashlar).

No Bevy, no IO, and no native solid kernel (`ashlar-manifold`).

## Responsibilities

- **`WorldSpec`**: Defines chunk grid coordinates (`ChunkCoord`), chunk
  dimensions, biome terrain templates, continuous cross-chunk `RiverSpline`s and
  `PathSpline`s, placed architectural `WorldStructure`s with automatic
  cross-border `BuildingPad` grading and bridge deck-to-road approach ramps, and
  seeded `BiomeScatterRule`s.
- **Zero-seam multi-chunk stitching**: Generates per-chunk
  `ashlar_terrain::TerrainSpec`s sharing world-space pads, roads and rivers so
  shared boundary vertices agree in height, surface normal and 4-layer splat
  weights, while suppressing interior skirts (`skirt_edges` enabled only on
  outer world perimeter edges).
- **Deduplicated asset catalog & `WorldManifest`**: Emits a RON-serializable
  `WorldManifest` partitioning terrain chunks, structures and scattered props by
  chunk coordinate for offline cooking (`ashlar-content::Content::write_world`)
  and hysteresis camera-distance streaming (`ashlar-bevy::world::AshlarWorldPlugin`).

## Layering

```text
ashlar                 the domain and WorldManifest wire types.
  <- ashlar-organic    pure-Rust rocks, cliffs and trees.
  <- ashlar-terrain    pure-Rust terrain chunks, rivers and roads.
  <- ashlar-world      <- you are here. Multi-chunk world assembly.
  <- ashlar-content    cooks every referenced chunk, building and prop to disk.
  <- ashlar-bevy       streams chunks from WorldManifest with zero content dependencies.
```

## Licence

MIT or Apache-2.0, at your option.
