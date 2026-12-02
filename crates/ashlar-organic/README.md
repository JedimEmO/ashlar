# ashlar-organic

Seeded rocks, cliffs, trees, shrubs, deadwood, grass tufts and ivy for the [`ashlar`](https://github.com/JedimEmO/ashlar) content step.
Each generator is a pure function from a spec (and, for ivy, the building it grows on) to an `ashlar::prop::Prop`,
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

## Grass tufts

A field of grass is one tuft drawn many thousands of times, so the tuft is small and its levels fall fast.
`generate_grass` makes it: a clump of blades as real geometry, with no texture cut-out to fill.

```rust
use ashlar_organic::{GrassSpec, generate_grass};

let tuft = generate_grass(&GrassSpec::meadow("env:meadow-tuft", 7))?;
assert_eq!(tuft.levels.len(), 3);
# Ok::<(), ashlar::ValidationError>(())
```

`GrassSpec` has three presets: `meadow` (16 blades to 0.36 m), `lawn` (14 blades to 0.11 m)
and `dry_tall` (10 narrow blades to 0.55 m that arch over).
The blades root inside `clump_radius` and lean outward, the ones at the rim more than the ones in the middle.
Each is a tapered ribbon along a quadratic Bézier, as a strand layer's blade is,
and starts `root_depth` below `Y = 0`, so a tuft on a slope or a bump shows no base.
`camber` splays a blade's shading normals across its width. At the default, 0.3, a blade seen close shades as a flat ribbon;
from about 0.8 its two edges take the light differently and it reads as folded along its middle, for no more triangles.

A blade has two sheets, one facing each way, and its material is one-sided.
The normals are bent toward straight up, so a field shades as one soft surface;
a double-sided material would turn them over on a back face and darken half the blades.
`u` picks a narrow strip of the texture for each blade and `v` runs from the ground to the tip.
`ashlar:wind_weight` is zero at the ground and `sway` at the tallest tip.
The surface shader moves a weight of one about 0.17 m in the default wind whatever the plant's size,
so the meadow's 0.5 sways its tallest tips half as far.
`ashlar:ao_sky` darkens the base, and the middle of the clump more than its rim.
A tuft has no collider.

Level 0 draws every blade with three segments, level 1 half of them with two,
and level 2 three or four as single triangles.
Each coarser level's blades are wider by `1 / sqrt(share kept)`, so the tuft covers about the same ground.
A blade of `n` segments is `2 * (2 n - 1)` triangles for its two sheets.

| Preset | LOD0 | LOD1 | LOD2 | LOD0 vertices | LOD1 vertices | LOD2 vertices |
| --- | --- | --- | --- | --- | --- | --- |
| meadow | 160 | 48 | 8 | 224 | 80 | 24 |
| lawn | 140 | 42 | 6 | 196 | 70 | 18 |
| dry tall | 100 | 30 | 6 | 140 | 50 | 18 |

The presets name `foliage:grass-blade` and `foliage:dry-grass-blade`,
which `ashlar_material::foliage::grass_materials` defines over the graph `grass_blade`.
The default library does not hold them; a game inserts both beside its own.

## Ivy grown over a building

Ivy is the one generator that needs something to grow on.
`IvyHost::from_meshed` takes a meshed building's exterior pieces, glass left out,
and a keep-out box round every portal (grown 15 cm in its plane, 60 cm either way through the wall) and every room.
`grow_ivy` walks stems over that surface from the spec's roots and cooks them into a prop in the building's frame,
so the prop is placed at the identity in the building it was grown on.
`IvyHost::new` takes raw outward-wound triangles and keep-outs instead, for a host that is not a building.

```rust
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};

# fn ivy(meshed: &ashlar::MeshedBuilding) -> Result<ashlar::prop::Prop, ashlar::ValidationError> {
let host = IvyHost::from_meshed(meshed);
let spec = IvySpec::climbing("env:ivy", 7, vec![[0.3, 0.05, -0.1], [1.2, 0.05, -0.1]]);
grow_ivy(&spec, &host)
# }
```

Each root moves to the nearest face within 1 m and climbs from there;
a root inside a solid, a plinth the wall it stands by runs down into, is skipped.
A step goes 8 cm along the surface, pulled upward, carried on its last direction and turned a little at random,
and finds the surface again by ray: a face ahead is an inner corner, a face below is the same wall or a curve,
and a face back under the edge is an outer corner, which the stem wraps with an extra node off the arris.
A step into a keep-out turns 40° either way and then 90°, so a stem slides along under a window until it clears the corner;
a step above `max_height` turns 40° either way and then stops, which leaves the top edge ragged.
Where the step runs into an underside that hangs over the face it left, a sill or a string course,
the stem walks out along the underside and round its nose rather than back into the wedge.
A step into a slot or wedge too tight for the thickest tube, the gap over an infill panel or the groove under a chamfer, is refused.
Branches leave more often where a ray-traced probe sees more sky, and lean toward the brighter side.
This is a walker, not botany: ivy here climbs and wraps, and does not hang or trail.

Stems are tubes 6 mm off the surface, 2.5 mm thick at a tip and up to 1.4 cm at the root,
by the stem metres downstream of each node.
In an inner corner a tube stands that far off both faces, and near one it is pushed off the neighbouring face too.
Leaves are sprig cards 3 cm off the surface, tilted out 20°, and a card that would come within 2 cm of the host
or into a keep-out is dropped.
A leaf's wind weight is at most 0.12, which sways it under 1 cm at the default wind, half its clearance.
Occlusion is ray traced per vertex against the host and the near level's stems,
so leaves under a sill or a cornice are darker than leaves in the open; the leaves do not shade each other.
The prop has no collider.

Triangles and vertices per level for the default spec's 36 m of stem from three roots on a plain 6 m wall:

| Level | Stems | Leaves | Triangles | Vertices |
| --- | --- | --- | --- | --- |
| 0 | every stem, every node, 5, 4 or 3 sides | 3 x 3 cards, 8 triangles each | 6 763 | 5 565 |
| 1 | main stems and their branches, every second node, 4 sides | every second card x 1.3, flat | 2 212 | 1 890 |
| 2 | main stems, every fourth node, 3 sides | every fourth card x 1.6, flat | 501 | 567 |

A coarse level keeps every node where the surface turns, so its tubes do not cut a corner or a column,
and a host with many turns keeps more: on the stone keep's walls level 1 is 0.41 of level 0, and on a plain wall it is about a third.

## Layering

```text
ashlar                 the domain: recipes, meshes, props, cooked files.
  <- ashlar-organic    <- you are here. Rocks, cliffs, trees, deadwood, grass and ivy.
  <- ashlar-content    cooks props, buildings and worlds to .ashlar files.
  <- ashlar-bevy       loads and draws cooked files in Bevy.
```

The [worlds guide](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/worlds.md) scatters these over terrain.

## Licence

MIT or Apache-2.0, at your option.
