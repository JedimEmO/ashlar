# ashlar-organic

Seeded rocks, cliffs, trees, shrubs and deadwood for the [`ashlar`](https://github.com/JedimEmO/ashlar) content step.
Each generator is a pure function from a spec to an `ashlar::prop::Prop`,
which the content step cooks and `ashlar-bevy` draws like any other prop.
It links no Bevy, does no file IO and links no solid kernel.

```rust
use ashlar_organic::{RockSpec, TreeSpec, generate_rock, generate_tree};

let boulder = generate_rock(&RockSpec::boulder("env:granite-boulder", 42))?;
let oak = generate_tree(&TreeSpec::broadleaf("env:oak", 7))?;
assert_eq!(boulder.levels.len(), 3);
assert_eq!(oak.levels.len(), 3);
# Ok::<(), ashlar::ValidationError>(())
```

The specs start from presets and take their fields from there:

- `RockSpec`: `boulder`, `cliff`, `talus`, `columnar_basalt`, `sandstone_hoodoo` and `mossy_erratic`.
  Each block is a convex polyhedron cut by joint planes,
  sliced into beds that run on from one block to the next,
  each bed weathered back by its own amount and spalled at a corner or two.
  The beds at the ground stand a little proud, so the rock sits on its base.
  Faces carry up to 14 cm of relief (4-5 cm on a boulder) that fades to nothing at every arris.
- `TreeSpec`: `broadleaf`, `pine`, `shrub`, `birch`, `birch_autumn`, `oak_autumn`, `snowy_pine`,
  `cypress`, `olive`, `fern` and `reeds`.
  The broadleaf, birch, olive and shrub grow a skeleton:
  a trunk whose collar flares over buttressed surface roots,
  scaffold limbs that reach for a crown envelope, branches on those and twigs on the branches,
  each tapering to about 4 mm.
  Leaves are clusters of sprig cards along the twigs and branch ends,
  sized so the sprig's leaves are about real leaves (11 cm on an oak, 7 cm on a birch, an olive or a shrub).
  Every few clusters also carry one large mass card, about 1 m (1.2 m on the oak, 0.6 m on the shrub),
  sunk 0.4-0.6 m into the crown (0.15 m on the shrub) and shaded as its inside.
  Leaf cards that small drop out under the alpha cut-off from about 60 m;
  the mass cards keep the crown's body there.
  The pine grows whorls about every 0.55 m with shorter branches between,
  carrying needle sprays along each branch, some hanging below it,
  and a 1 m mass card about every 0.6 m along the inner part of each branch.
- `DeadwoodSpec`: `fallen_log` and `stump`, with snapped, splintered heartwood ends.

Every prop has three levels of detail, the last casting no shadow, and no impostor level.
A tree's level 1 drops its twigs and its branches under 3 cm across;
its level 2 keeps the trunk and the scaffolds over 6 cm across, without roots.
Their foliage is mass cards only: on every second cluster at about 1.2 m,
then on every fourth or fifth at 1.6-1.75 m (the pine keeps one spray in eight at level 1).
A rock's further levels are rebuilt from the same polyhedra: plain faces, then each block whole.
Each block of a rock takes the formation's bed planes 2 mm along from the last block's,
so overlapping blocks do not put faces in one plane.
Its meshes carry `ashlar:ao_sky`, `ashlar:curvature` and, on foliage, `ashlar:wind_weight`,
which the cooked file packs into the 32-byte vertex.
The occlusion is a ray-traced bake for rocks and deadwood,
and for trees a formula of where each vertex sits in the crown.
Colliders are a convex hull or a triangle mesh for a rock, a cylinder for a trunk, a sphere for a shrub or fern,
and a capsule or cylinder for deadwood.

Triangles per level (`cargo run -p ashlar-organic --example organic_stats`):

| Preset | LOD0 | LOD1 | LOD2 |
| --- | --- | --- | --- |
| broadleaf | 11 117 | 1 736 | 464 |
| birch | 10 396 | 1 543 | 487 |
| olive | 8 643 | 1 346 | 328 |
| pine | 11 018 | 1 650 | 340 |
| shrub | 3 091 | 580 | 199 |
| boulder | 2 422 | 504 | 116 |
| cliff | 11 944 | 2 296 | 288 |
| hoodoo | 4 672 | 1 172 | 192 |

The same seed and spec give the same bytes on one machine, which a test holds for every generator.
Geometry is simple where it can be: limbs are separate tubes pushed into their parents,
and a rock is overlapping closed shells, so interior triangles are drawn.

## Layering

```text
ashlar                 the domain: recipes, meshes, props, cooked files.
  <- ashlar-organic    <- you are here. Rocks, cliffs, trees and deadwood.
  <- ashlar-content    cooks props, buildings and worlds to .ashlar files.
  <- ashlar-bevy       loads and draws cooked files in Bevy.
```

The [worlds guide](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/worlds.md) scatters these over terrain.

## Licence

MIT or Apache-2.0, at your option.
