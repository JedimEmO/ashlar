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

- `RockSpec`: `boulder`, `mossy_erratic`, `river_boulder`, `talus`, `cliff`, `sandstone_hoodoo` and `columnar_basalt`.
  Every rock but the basalt is a signed distance field meshed into a closed surface.
  A boulder is a joint block with corners broken off and the rest weathered round,
  the rounder the less angular it is; a river boulder is rolled round and flattened.
  Talus is a heap of platy stones broken along their cleavage.
  A crag is an envelope with buttresses and gullies, cut into blocks by bed planes and two joint sets.
  Each block is weathered back by its own amount and broken across its own face,
  so neighbours step against each other at the joint between them.
  Some joints stand open and the rest show as a shallow groove,
  and the blocks with air above them have sometimes fallen to the foot.
  A small crag is the preset in miniature: joint spacing and paddings scale with its height.
  A hoodoo is a pedestal, a neck pinched at its soft beds, and an overhanging caprock.
  The basalt stays a cluster of prisms.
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
A rock's levels are that surface simplified to a triangle budget and an error,
so nothing inside a rock is drawn and the far level keeps the near level's outline.
Below a tenth of its height the rock's skin fades to a plain root,
because the root is only seen through the edge of its seat and detail there costs triangles.
Normals are the field's gradient.
On the near level a corner on an arris takes its own face's side, so the arris stays tight;
the coarser levels shade smooth, as their triangles are much larger than any arris.
UVs are metres projected along one of eighteen directions, grown into regions over the surface,
so a texture is stretched by at most 1.31 and usually by under a tenth,
and only a region's edge splits the vertices along it.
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
| boulder | 3 186 | 628 | 64 |
| erratic | 3 176 | 634 | 64 |
| river boulder | 1 600 | 400 | 48 |
| talus | 3 584 | 714 | 120 |
| cliff | 11 980 | 2 400 | 416 |
| hoodoo | 6 998 | 1 400 | 240 |

A rock's vertices follow its triangles, and its UV seams and arrises split some of them,
so the download is stated beside the budget:

| Preset | LOD0 vertices | LOD1 vertices | LOD2 vertices |
| --- | --- | --- | --- |
| boulder | 3 042 | 695 | 73 |
| erratic | 2 694 | 676 | 83 |
| river boulder | 1 148 | 353 | 78 |
| talus | 3 824 | 921 | 218 |
| cliff | 13 572 | 3 124 | 586 |
| hoodoo | 6 605 | 1 727 | 342 |

The same seed and spec give the same bytes on one machine, which a test holds for every generator.
Geometry is simple where it can be: limbs are separate tubes pushed into their parents.
Every level of a rock but the basalt is closed and consistently wound,
and each of its pieces reaches the ground.
Where the simplifier pinches two close walls together, a level can keep a few edges that four triangles share;
over 196 preset rocks surveyed the most any level kept was five, and an 80 m crag keeps about a dozen.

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
