# ashlar-terrain

Terrain chunks for the [`ashlar`](https://github.com/JedimEmO/ashlar) content step:
a seeded height field graded around building pads, with carved rivers and roads,
handed back as an `ashlar::prop::Prop` the content step cooks like any other prop.
It links no Bevy, does no file IO and links no solid kernel.

```rust
use ashlar_terrain::{BuildingPad, TerrainSpec, generate_terrain};

let spec = TerrainSpec::alpine("terrain:chunk-0-0", 42)
    .with_pad(BuildingPad::new([0.0, 0.0], [7.0, 6.0], 2.5, 5.0));
let chunk = generate_terrain(&spec)?;
assert_eq!(chunk.levels.len(), 3);
# Ok::<(), ashlar::ValidationError>(())
```

A `TerrainSpec` starts from one of six presets
(`alpine`, `river_valley`, `autumn_woodland`, `canyon`, `snowy_timberline`, `mediterranean`)
and takes `BuildingPad`s, `PathSpline` roads, `RiverSpline` rivers and `ScatterRule`s.
The same seed and spec give the same chunk, byte for byte, on one machine.

What a chunk carries:

- Three levels of detail. Levels 1 and 2 keep every second and fourth grid line inside the chunk,
  but keep the border at full resolution, so two neighbouring chunks drawn at any two levels share every border vertex.
  That is why `grid_resolution` must be `4k + 1` on each axis; `generate_terrain` refuses anything else at `grid_resolution`.
- Skirts down the borders `skirt_edges` names, which `ashlar-world` turns off between neighbours.
- Per-vertex streams the cooked file packs into the 32-byte vertex:
  `ashlar:ao_sky` (an eight-direction horizon sweep, not a ray-traced bake),
  `ashlar:curvature`, and `ashlar:splat`, four weights for `[turf, rock, scree, road]`
  that `ashlar-bevy` draws with a `TerrainSplat` material.
- A water ribbon per river, and a `PropCollider::HeightField` for physics.
  The mesh alternates its quad diagonals, and no test compares the collider with the surface yet.

`TerrainSpec::sample_height`, `sample_normal`, `water_height` and `sample_splat_weights` answer the field at any point,
`terrain_patch` hands `ashlar::fit_ground` the ground under a building,
and `sample_scatter` places a `ScatterRule`'s props, thinning a capped rule evenly over the chunk.
`spline_centreline` and `closest_on_centreline` are the river and road curve the carve uses,
exported so `ashlar-world` measures against the same one.

## Layering

```text
ashlar                 the domain: recipes, meshes, props, grounding, cooked files.
  <- ashlar-terrain    <- you are here. Height-field chunks, rivers and roads.
  <- ashlar-world      stitches chunks into a world and scatters props over it.
  <- ashlar-content    cooks terrain, buildings and worlds to .ashlar files.
```

The [worlds guide](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/worlds.md) puts terrain, props and streaming together.

## Licence

MIT or Apache-2.0, at your option.
