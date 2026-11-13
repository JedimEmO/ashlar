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

- `RockSpec`: `boulder`, `cliff`, `talus`, `columnar_basalt`, `sandstone_hoodoo` and `mossy_erratic`,
  built from displaced, fractured blocks with strata.
- `TreeSpec`: `broadleaf`, `pine`, `shrub`, `birch`, `birch_autumn`, `oak_autumn`, `snowy_pine`,
  `cypress`, `olive`, `fern` and `reeds`, as tapered limb tubes with foliage cards.
- `DeadwoodSpec`: `fallen_log` and `stump`.

Every prop has three levels of detail, the last casting no shadow, and no impostor level.
Its meshes carry `ashlar:ao_sky`, `ashlar:curvature` and, on foliage, `ashlar:wind_weight`,
which the cooked file packs into the 32-byte vertex.
The occlusion is a ray-traced bake for rocks and deadwood,
and for trees a formula of each vertex's distance from the crown's centre.
Colliders are a convex hull or a triangle mesh for a rock, a cylinder for a trunk, a sphere for a shrub or fern,
and a capsule or cylinder for deadwood.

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
