# ashlar-terrain

Deterministic heightfield and cliff-skirt terrain chunk generator for the
[`ashlar`](https://github.com/JedimEmO/ashlar) ecosystem, with no Bevy, IO or
native solid-kernel dependency.

- **Multi-octave ridged and terraced heightfields** with smooth cut-and-fill
  grading around `BuildingPad` foundations, carved `RiverChannel` beds with
  continuous water-ribbon meshes, and `RoadSpline` lanes.
- **Crack-free perimeter cliff skirts** on every LOD level (`LOD0`, `LOD1`,
  `LOD2`), configurable per chunk edge (`skirt_edges`) for seamless multi-chunk
  world stitching.
- **Horizon-swept Dual-AO & Laplacian curvature** baked into `"ashlar:ao_sky"`
  and `"ashlar:curvature"` alongside `"ashlar:splat"` weights for 4-layer
  height-modulated terrain splatting (`TerrainSplat`) in `ashlar-bevy`.
- **Exact `PropCollider::HeightField` physics data**, direct
  `ashlar::TerrainPatch` extraction for `ashlar::fit_ground`, and deterministic
  biome scatter points avoiding pads, roads, rivers and steep cliffs.

## Layering

```text
ashlar                 the domain: recipes, meshes, props, grounding, cooked files.
  <- ashlar-terrain    <- you are here. Pure-Rust heightfield chunks, rivers and roads.
  <- ashlar-world      stitches multi-chunk worlds and scatters biome props.
  <- ashlar-content    cooks terrain, buildings and worlds to .ashlar files.
```

## Licence

MIT or Apache-2.0, at your option.
