# ashlar

Procedural architecture as ordinary Rust data. Describe a building as parts,
instances, material slots and attachment frames; validate it; hand it to a mesh
backend. No macro language, no architectural style baked in, and no renderer.

An *ashlar* is a squared, dressed block of stone, which is roughly what this
crate hands you.

## Adding it

The crate is not on crates.io yet, so we depend on it through git:

```toml
[dependencies]
ashlar = { git = "https://github.com/JedimEmO/ashlar" }
```

## Layering

```
ashlar                 <- you are here. glam, meshopt, serde, ron, thiserror. No Bevy, no IO, no kernel.
  <- ashlar-manifold   evaluates recipes into triangles, over the native Manifold kernel.
  <- ashlar-bevy       uploads those as Bevy meshes and PBR materials.
```

An arrow never points the other way. A dedicated server can depend on this
crate alone and carry neither a renderer nor the solid kernel. It does need a
C++ compiler: the cooked file's meshes are coded with `meshopt`, which compiles
a small C++ library.

## Example

```rust
use ashlar::{Building, Collision, Element, Geometry, Instance, Part, Pose, ValidationError};

fn wall() -> Result<Building, ValidationError> {
    let bay = Part::builder("example:bay")
        .element(
            Element::new(
                "shell",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.5, 2.2, 0.5]).placed(Pose::at([1.25, 0.0, -0.1])),
                ),
                "surface",
            )
            .collision(Collision::Bounds),
        )
        .build()?;

    Building::builder("example:wall")
        .part(bay)
        .material("surface", "example:painted_metal")
        .instance(Instance::new("first", "example:bay"))
        .instance(Instance::new("second", "example:bay").placed(Pose::at([4.0, 0.0, 0.0])))
        .build()
}
```

Coordinates are building-local `f64` metres, right-handed and Y-up. World
placement is the game's business. `BuildingRecipe` is editable interchange data
that Serde reads and writes; `Building` is the validated snapshot a backend
consumes, and the only way to one is `build()`.
`cargo run -p ashlar --example recipe` assembles a larger courtyard from one
bay and prints its recipe as RON.

The output boundary is here too, not in the backend: `GeometryMesher` is the
port a kernel implements, and `MeshedBuilding` is what one hands back — shared
part meshes, declared collision proxies, and the recipe they were evaluated
from. `MeshedBuilding::pieces()` walks it into the pieces a renderer draws,
one per instance, element and cut batch, each already carrying the `Binding`
that instance's palette resolves for the slot its element declared. None of it
names a kernel type, so reading meshed results never builds the kernel.

## Baked buildings and levels of detail

A game should not link a geometry kernel,
so a building is meshed once in a content step and shipped as a file.
`BakedBuilding` is that file's contents:
the validated recipe, one `BakedLevel` per level of detail,
and level zero's collision proxies and portals.
`BakedBuilding::write` and `BakedBuilding::read` are the container,
and `level(n)` answers a `MeshedBuilding`,
so everything that draws a freshly meshed building draws a baked one unchanged.

The levels come from the recipe itself rather than from decimating triangles.
`LodPolicy` says what to leave out at a distance:
elements and cutters under a size, segments round a cylinder, the interior side.
`LodPolicy::ladder()` is a three-level default we tune per game.
An element can overrule the size rule:
`Element::far()` keeps it at every level,
and `Element::lod_size(metres)` judges it as that size,
which names the coarsest level it exists at.
Both keep the element whole while it is kept, every member and every hole.
The one exception is an opening, a cutter that carries a portal:
it closes at a level whose feature size is larger than the opening,
which is where its pane or leaf goes.
`Floorplan` exterior walls and slab aprons are built that way,
so a facade stays closed at every level.

Those rules end an element; a `StandIn` starts one.
`Element::stand_in` and `Instance::stand_in` draw an element or a placement
only at levels whose feature size is past the stand-in's `from`,
in place of the elements or placements it replaces,
which in turn are drawn only up to that size.
Both ranges meet at one number, so no level draws the two together
and every level draws one of them.
A tower's forty storeys are three hundred pieces at a far level;
one shell placed once, standing in for all of them, is a handful.
A level that simplifies nothing never draws a stand-in,
and collision proxies and portals come from that full building,
so a stand-in carries neither.
Levels are stored per part, so every placement of a part a stand-in replaces is replaced at the same size,
and validation refuses a recipe where it is not.
`Geometry::facets` is the stand-in's companion:
flat one-sided quads, two triangles each, for the panes on a far shell's faces,
never cut, joined or used as a proxy.
A facet sits in the open where the pane it stands for sat in a reveal,
so the occlusion rays find it lit by the whole sky;
`Element::occlusion` scales what they find by fixed factors,
and the cooked file bakes the stand-in about as dark as the storeys.
`StandIn::casting_shadow` says a stand-in's shadow is the shadow of what it replaces,
which lets a renderer cast the shell alone at every distance;
`ashlar-bevy` does when its plugin is given a shadow layer.
A `Floorplan` door or unglazed window in an exterior wall gets a shut leaf
that stands in from level 1, where the interior goes, until the opening closes at its own size.
A glazed window with a far-glass slot swaps its clear pane for an opaque twin from level 1, until its opening closes.
The leaf starts by feature size, so a ladder of your own gives a feature size above zero
to exactly the levels that drop the interior.
A mesh a level of a baked file draws for the first time is shaded by that level's own occluders,
so what a nearer level drew casts no ambient occlusion on a far-only mesh.
A mesh a nearer level already drew, at the same pivot and placements,
keeps that level's record: it is baked and stored once,
and the contact shadow of a small neighbour the coarser level dropped stays on it.
`PartBuilder::collated` draws each placement of a part in a cooked file
as one piece per material instead of one per element,
which is how a cooked city keeps its piece count down and still instances its kit.
`BakedBuilding::with_props` adds props to every level,
each at the prop level drawn where that building level starts.
For a scene meshed once, `MeshedBuilding::with_props_at` takes one distance for every prop
and `with_props_seen_from` takes each prop's own distance from an eye.
A policy with a `cell` bakes its level concatenated instead of as placed pieces:
`MeshedBuilding::concatenated` joins the level into one batch per cell of the plan
and per material binding, with no kernel, so a far level costs a renderer a few
entities per cell and gives up instancing to do it.
`ashlar_manifold::bake` is what evaluates the ladder;
[ADR 0006](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0006-baked-buildings-and-lod.md) has the design and the numbers.

A part may declare joints (`Joint::hinge`, `slider`, `rotor`, `swing`) and an
element moves with one through `Element::on_joint`; position zero is the
geometry as authored, which for a door is shut. A cooked file (version 4)
stores a jointed element's mesh in its joint's frame and lists one
`CookedJoint` per placement, so a renderer moves a door by one transform and
knows which portal it shuts. `Element::fracture` marks an element breakable:
the content step cuts it into seeded Voronoi shards whose broken faces wear a
slot of their own, and `BakedBuilding::fractures` and `CookedFracture` carry
them with a convex hull, a volume and a centroid each, so nothing is cut at
run time.
[ADR 0008](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0008-joints-sway-and-fracture.md)
has the design.

## Sculpted solids

Masonry is boxes, extrusions and cuts; a gargoyle is not.
`Geometry::sdf(field, edge)` describes a solid as a signed distance field,
negative inside and positive outside, in metres and in the geometry's own frame.
`ashlar::sdf::Sdf` is the field: spheres, ellipsoids, capsules, round cones and rounded boxes,
joined by smooth union, subtraction and intersection,
placed by a rigid pose, mirrored by a fold and roughened by value noise.

```rust
use ashlar::{Axis, Geometry, Sdf};

let horned = Sdf::smooth_union(
    [
        Sdf::sphere([0.0, 0.0, 0.0], 0.1),
        Sdf::round_cone([0.05, 0.07, 0.0], [0.1, 0.18, -0.04], 0.025, 0.012).folded(Axis::X, 0.0),
    ],
    0.03,
)
.displaced(0.004, 0.04, 3, 7);
let head = Geometry::sdf(horned, 0.01);
```

The field is plain data with a pure-Rust `Sdf::eval`, so it validates by path with no kernel,
and `ashlar-manifold` meshes its zero set with the kernel's own level set.
`edge` is the lattice spacing, 4 mm to 0.5 m, which bounds the longest triangle edge;
the mean edge is well under it, and a surface of area `A` comes out at about `5.3 * A / edge²` triangles,
and validation refuses a field whose sampling lattice would pass eight million points.
A sculpt is a closed solid like any other primitive:
it can be cut, used as a cutter, joined, merged, arrayed, mirrored and deformed.
The ladder coarsens it by recipe, as it does everything else:
the edge grows as the segment counts shrink,
noise finer than a quarter of the feature size goes,
and union members and cutters under the feature size are dropped.

Most fields are bounds rather than exact distances:
an ellipsoid and a smooth blend answer under the true distance, and a displacement moves the value by up to its amplitude either way.
Only the bounds and the mesher's vertex tolerance lean on that number.
A sculpt has no UVs of its own, so it takes its element's `UvMode`;
`UvMode::Triplanar` is the one to reach for.

`OccluderBvh::closest_hit_normal` answers the nearest hit with the face it hit,
which is what a generator that grows over a building steers by.

## Houses

A lot becomes a building with `ashlar::layout::generate`, and a house is a lot with a dress.
`seeded_house(HouseSize, seed)` draws a cottage, a farmhouse, an L house or a corner house, and its `HouseDress` hangs leaves on every door,
dresses the windows with bars, stools, curtains and shutters, closes a bay that takes no window and picks a wall, floor, ceiling and trim per room by its kind.
The leaves are hinges that close their doorway's portal, so a game can open them; a `Floorplan` takes the same leaves and dress by hand
through `DoorSpec::with_leaf`, `WindowSpec::dressed` and `RoomSpec::with_trim`.

`ashlar::furnish` is the vocabulary of a furnishing: a `Catalogue` offers `FurnitureItem`s with a `Mount`, and `layout::furnish_rooms` places them in a generated building's rooms by seed,
keeping every door, swing, corridor and window clear, with a pendant in each room.
The catalogue is yours; the showcase's `Household` is the worked one.

A pane you can see through is a material with a `GlazingProfile`, which `ashlar-bevy` draws blended, and `library:window-glass` is the library's.
[ADR 0013](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0013-glazing-and-houses-you-can-enter.md) has the design and what it costs.

## Ground

The crate also owns `fit_ground`, a pure solver that levels a building on a
caller-supplied triangulated height patch and returns convex foundation and
ramp solids. It samples no world and creates no engine handles.

## Documentation

The authoring contract, including the validation rules, the UV projection and
the terrain solver, is in
[docs/guide/recipes.md](https://github.com/JedimEmO/ashlar/blob/main/docs/guide/recipes.md).
The founding decision is
[ADR 0001](https://github.com/JedimEmO/ashlar/blob/main/docs/adr/0001-recipe-domain-and-backends.md).

## Licence

MIT or Apache-2.0, at your option.
