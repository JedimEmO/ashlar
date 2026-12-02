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
and takes `BuildingPad`s, `PathSpline` roads, `RiverSpline` rivers, `Lake`s and `ScatterRule`s.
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
- A water ribbon per river, whose vertex normals carry the flow (`flow_normal`), a level surface per `Lake`, and a `PropCollider::HeightField` for physics.
  The mesh alternates its quad diagonals, and no test compares the collider with the surface yet.

`TerrainSpec::sample_height`, `sample_normal`, `water_height` and `sample_splat_weights` answer the field at any point,
`terrain_patch` hands `ashlar::fit_ground` the ground under a building,
and `sample_scatter` places a `ScatterRule`'s props, thinning a capped rule evenly over the chunk.
`spline_centreline` and `closest_on_centreline` are the river and road curve the carve uses,
exported so `ashlar-world` measures against the same one.

## Scatter by density

`sample_scatter` suits a few dozen props on a chunk.
A forest floor needs more: plants up to the chunk's border, layers that keep out of each other,
and a density that follows the ground.
`TerrainSpec::place_scatter` gives that as a list of points, and builds no prop and no mesh.

```rust
use ashlar_terrain::{
    ScatterDensity, ScatterLayer, ScatterPatch, ScatterStratum, TerrainSpec,
};

let spec = TerrainSpec::autumn_woodland("terrain:chunk-0-0", 42);
let fern = ScatterDensity::new(0.5)
    .with_splat([1.0, 0.0, 0.2, 0.0])
    .with_slope([20.0, 35.0])
    .with_patch(ScatterPatch::new(6.0, 0.8));
let floor = ScatterStratum::new("floor", 0.5)
    .with_layer(ScatterLayer::new("fern", "plants/fern", fern))
    .with_layer(ScatterLayer::new("heath", "plants/heath", ScatterDensity::new(0.3)));
let placed = spec.place_scatter(&[floor], 7)?;
assert_eq!(placed.len(), 2);
# Ok::<(), ashlar::ValidationError>(())
```

Notice that the seed is an argument and not the chunk's own.
A `ScatterStratum` is a lattice in world coordinates, one jittered candidate per cell of side `footprint`,
hashed from that seed, the stratum's id and the cell.
A candidate belongs to the chunk whose square contains it,
so the chunks of a world placed with one seed tile without a seam: no point twice, none missing at a border.

A `ScatterDensity` is the fraction of candidates a layer claims at a place.
It is `base` times a term each for splat weights, slope, a height band,
distance from a river's water edge, distance from a road's paving and low-frequency patches.
Each candidate has a fixed threshold, and the layers of a stratum stack their densities in order;
the layer whose span holds the threshold claims the candidate.
So raising a density adds points and moves none, and two layers of one stratum never share a point.
Trees over grass are two strata.

Each `ScatterPoint` has a chunk-local position on the surface, a yaw, a scale, a seed and a rank,
and the terrain's normal at its place, which a renderer tilts a plant by where the plant follows the slope.
A `PlacedLayer` lists its points by ascending rank, so a prefix of the list is a thinner stand over the whole chunk.
The place of a point in that list is stable for as long as the inputs are.

Pads and road and river corridors are kept clear, as `sample_scatter` keeps them.
A layer with `ScatterDensity::with_wade(reach)` is let into the river's: it grows on the 0.75 m margin and out to `reach` metres into the water, on the bed.
How much of a pad's graded apron counts is the stratum's `pad_weight`: at the default, 0.12, plants keep off all but its outer edge, and grass takes a weight just under 1 and grows up to the flat.
`TerrainSpec::with_scatter_clearing` keeps the strata off ground that is neither: a `ScatterClearing` is a box or a disc, bare inside, with a margin the density rises across, and `with_ragged` lets that margin's edge wander.
A 64 m chunk at a 0.25 m footprint, 65,536 candidates with every term in use,
took about a third of a second in a release build on one desktop core.

`TerrainSpec::scatter_file` gathers a chunk's placed layers into an `ashlar::scatter::ScatterFile`,
the cooked `.scatter` file a game reads without this crate.
A point is 16 bytes there, two of them the normal, and its lattice cell is worked out from its position when it is read.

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
