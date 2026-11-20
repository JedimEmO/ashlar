# Props

A game draws more than buildings.
Trees, rocks, crates and debris are not recipes of solids,
and we would not want them to be: a tree is grown by code that knows about branches, not about booleans.
So ashlar does not generate props.
Your generator makes the meshes, and ashlar gives them the pipeline a building already has:
a cooked `.ashlar` file with levels of detail and colliders, the same loader, and the same spawner with distance bands.
`ashlar-organic` and `ashlar-terrain` are generators of this kind; [Worlds](worlds.md) covers them.
ADR 0007 has the reasoning; this page is how you use it.

## A prop, in code

A `Prop` lives in `ashlar::prop`, in the plain `ashlar` crate.
It has an id, its levels of detail, its colliders and a bounding box, all in its own frame: metres, Y up.

```rust
use ashlar::prop::{Prop, PropCollider, PropLevel, PropPiece};
use ashlar::{FaceSource, TriangleMesh, VertexData, glam::DVec3};

let mut trunk = TriangleMesh::default();
// ... push_triangle for every face your generator makes ...
trunk.attributes.insert("pivot".into(), VertexData::F32x3(pivots));

let tree = Prop::new(
    "forest:oak",
    vec![
        PropLevel {
            until: Some(40.0),
            pieces: vec![
                PropPiece { mesh: trunk, material: "forest:bark".into() },
                PropPiece { mesh: crown, material: "forest:leaves".into() },
            ],
            ..PropLevel::default()
        },
        PropLevel {
            until: Some(150.0),
            cast_shadows: false,
            pieces: vec![PropPiece { mesh: coarse, material: "forest:oak-far".into() }],
            impostor: None,
        },
    ],
    vec![PropCollider::Capsule { a: DVec3::ZERO, b: DVec3::Y * 4.0, radius: 0.4 }],
);
```

A `PropLevel` is what a `BakedLevel` is for a building: an `until` distance, then the next level.
It also says whether it casts shadows, because a far level's shadow is smaller than a shadow-map texel and still costs a pass.
A `PropPiece` names its material by key in a material library, the same library your buildings wear.
It is a key and not a slot, since a prop has no instances whose palettes could rebind it.

The last level may carry an `ImpostorRef` instead of pieces: a baked atlas of views of the prop, drawn as one quad.
It names two KTX2 files, `albedo` and `normal_depth`, and carries the `ImpostorLayout` they were baked with.
The next section's content step bakes one from the prop itself,
and [Impostors](impostors.md) says what the pictures are and how they are drawn.

Colliders are a `Box`, a `Sphere`, a `Capsule`, an upright `Cylinder` or a `ConvexHull`,
the shapes every physics engine has natively, and a trunk, a post and a rock are made of them.
Two more are for ground that no hull fits: a `TriMesh` for a cliff, and a `HeightField` for a terrain chunk.

`Prop::new` fits `bounds` around every level and every collider.
`Prop::check` says what is wrong by path, `levels[1].pieces[0].mesh.colors` for example,
and both `write` and `read` run it.

## Vertex data

A tree's wind needs a pivot per vertex, and a stylised shader wants ambient occlusion or a height gradient.
So a `TriangleMesh` carries `colors`, linear RGBA per vertex, and `attributes`,
named streams of `VertexData`: `F32`, `F32x2`, `F32x3`, `F32x4` or `U32`, one value per position.

Every mesh operation keeps them with their vertex.
`weld` compares them exactly, so two corners with different pivots stay two vertices however close they stand.
`unweld` and `project_uvs` copy them to every corner, and `append` joins two meshes whose layouts agree.
`push_triangle` does not know about them, so a generator that pushes triangles extends its streams itself;
`is_consistent` and `check` catch it when it did not.

Buildings never have vertex data.
The kernel makes new vertices at every boolean, and there is no honest rule for what those would carry.
A building file refuses a mesh with colours or attributes,
which also keeps every building file readable by an `ashlar` from before vertex data existed.

A cooked file packs three named streams into its 32-byte vertex, where the surface shader reads them:
`ashlar:ao_sky` (two floats, short-range occlusion and sky visibility),
`ashlar:curvature` and `ashlar:wind_weight`.
A fourth, `ashlar:splat`, is a terrain's four layer weights and adds four bytes to the vertex.
The file stores the rest of a mesh's colours and attributes, and a game can read them from `BakedBuildingAsset::cooked()`,
but the loader does not upload them.

Uploading a `TriangleMesh` yourself with `ashlar_bevy::mesh`, as a tool does, is the other way round.
It puts colours up as `Mesh::ATTRIBUTE_COLOR`, which the standard material multiplies into its base colour,
and each named stream as `ashlar_bevy::attribute(name, format)`, whose id is a hash of the name.
Your shader specialisation calls the same function with the same word,
so neither side keeps a table of attribute numbers.

## The file

The content step writes a prop the way it writes a building:

```rust
let written = content.write_prop("props/oak.ashlar", &tree)?;
println!("{:?} triangles by level", written.triangles);
```

That is `Prop::write_cooked`: the cooked building file, version 5, with the prop's levels as its levels,
its colliders as the file's root colliders, and its meshes quantised and coded with `meshopt` as a building's are.
A game loads it exactly as it loads a building.
A server reads its colliders with `CookedBuilding::read` and nothing but `ashlar`: no Bevy and no kernel.

`Prop::write` and `Prop::read` are a second, uncooked file, with the meshes at full precision and a readable RON manifest.
It is for tools and tests that want a prop back as it was; the game path does not read it.

The nearest level can be baked into the impostor the last level draws:

```rust
use ashlar_content::ImpostorSettings;

let written = content.write_impostor(
    "props/oak",               // albedo.ktx2 and normal-depth.ktx2 go here
    &tree,
    &graphs,
    &definitions,              // the library as authored, graphs and all
    ImpostorSettings::default(), // 12 x 12 frames of 128 texels, upper hemisphere
)?;
tree.levels.last_mut().expect("a level").until = Some(150.0);
tree.levels.push(PropLevel {
    cast_shadows: false,
    impostor: Some(written.impostor),
    ..PropLevel::default()
});
content.write_prop("props/oak.ashlar", &tree)?;
```

Each piece's material is looked up in `definitions`.
A `Surface::Graph` is baked in memory and its maps are what the rasteriser samples;
a `Surface::Plain` is its colour.
The colour multiplier, repeat, offset, cut-out and sides come from the definition,
so the pictures are of what the game draws.
Hand it the library as authored, not the one `write_materials` returned:
a `Surface::Files` definition is refused, because the step writes those files and does not read them back,
and a `Surface::Shader` is refused because a live shader has no one picture to take.
The impostor is cached like a building, by the nearest level, the definitions and graphs it wears and the grid.

Props themselves are not cached by `Content::cache`.
That may seem like an oversight, but there is nothing to cache:
writing a prop is serialising it, and the cache key would be those same bytes.
`write_file` already leaves an unchanged file alone.

## In the game

A cooked prop is spawned like a building, with `AshlarBuilding`:

```rust
commands.spawn((
    AshlarBuilding {
        building: server.load("props/oak.ashlar"),
        materials: server.load("materials/library.materials.ron"),
    },
    Transform::from_xyz(12.0, 0.0, -3.0),
));
```

Once both files have loaded, the plugin spawns one child per piece per level,
with an `AshlarPiece`, its level's `VisibilityRange` band, and `NotShadowCaster` on a level that casts none.
The bands and the crossfade are exactly a building's: a crossfade by default, in a browser as natively, and `Bands::Abrupt` when a game asks for it.
A piece a coarser level did not change is one entity whose band runs on through that level.
The root gets `AshlarSpawned` and an `AshlarBuildingSpawned` message, or `AshlarFailed` with the reason,
and its colliders arrive on it as `AshlarColliders::root`.
A changed file respawns it.

An impostor level is one more child: `impostor_quad` wearing an `ImpostorMaterial` over the level's two atlas files,
marked `AshlarImpostor`, in the level's band and with `NotShadowCaster`.
The quad and the material are made once per file and shared by every copy.
`AshlarPlugin` adds the `ImpostorPlugin` that draws them; adding it yourself as well is harmless.

A forest is a different matter.
Tens of thousands of roots with a child per piece per level is the wrong shape,
so a game drawing that many reads the meshes and materials from the loaded `BakedBuildingAsset` and manages its own instances.
`level_range(&levels, level, crossfade)` is the band the plugin would have given each level,
so a forest's own entities switch at the same distances.
`AshlarBuilding` is for the rest.

`cargo run --example prop -p ashlar-bevy` builds a small prop in code, cooks it and loads it back.

## Grown over a building

Most props stand on open ground, and one generator makes a prop that depends on a building.
`ashlar_organic::ivy` grows ivy over the exterior of a meshed building, keeps it out of the doors and windows,
and cooks it into a prop in the building's own frame.
[ADR 0011](../adr/0011-sculpted-solids-and-surface-grown-ivy.md) says why it is a generator over a mesh and not a recipe node.

Mesh the building first, then read it into a host and grow:

```rust
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};

# fn ivy(meshed: &ashlar::MeshedBuilding) -> Result<ashlar::prop::Prop, ashlar::ValidationError> {
let host = IvyHost::from_meshed(meshed);
let spec = IvySpec::climbing("env:ivy", 7, vec![[0.3, 0.05, -0.1], [1.2, 0.05, -0.1]]);
grow_ivy(&spec, &host)
# }
```

`IvyHost::from_meshed` takes every exterior piece whose material is not glass, posed into building space,
and a keep-out box round every portal and every room.
A portal's box reaches 15 cm past the opening in its plane and 60 cm either way through the wall,
and a room's is its own box, its bounding box when it has an outline.
Ivy never enters a keep-out, so it grows round a window and not across it.
`host.keep_out().len()` is exactly the portals plus the rooms.
The roots are points in building space.
Each moves onto the nearest face within 1 m, and a root that has none, or that stands inside a solid, is skipped;
a spec none of whose roots reaches the host is refused at `roots`, with "no root lies within 1 m of the host and outside it".
`IvyHost::new(triangles, keep_out)` builds a host from outward-wound triangles that are not a building.

`IvySpec::climbing(id, seed, roots)` gives the defaults, and every field is checked by path:
`reach` and `max_height` in metres, `max_stem_metres` over every root and branch together,
`branching` per metre of stem, `leaf_density` and `leaf_size`, the two material keys and `lod_distances`.
The stem material defaults to `library:tree-bark` and the leaf material to `foliage:broadleaf-sprig`,
and a game binds both as it binds any prop's materials.
The same spec and host give the same prop on one machine.

The prop has three levels and no collider.
Level 0 has every stem and every node, with 3 to 5 sides.
Level 1 keeps every second node, level 2 the main stems at every fourth node and 3 sides,
with the leaf cards coarser at each, and the last level casts no shadow.
A coarse level keeps every node where the surface turns, so a host with many turns keeps more of them.
Stems stand 6 mm off the surface, in an inner corner off both faces, and a leaf card that would come within 2 cm of the host is dropped.
Occlusion is ray traced against the host and the stems, so leaves under a sill are darker than leaves in the open.

Place the ivy at the identity in the building it was grown on, since its frame is the building's:

```rust
let placed = [(ivy, ashlar::Pose::default(), 1.0)];
```

and hand it to `MeshedBuilding::with_props`, `BakedBuilding::with_props` or `Content::write_building_with_props`, as any prop.
Grow the ivy before appending props to the meshed building, because props already appended are host,
and an ivy grown over a building that already wears one climbs over it.
A building that changes needs its ivy grown again.
When the cooked building is baked with the ivy appended, the building's occlusion sees the leaf cards as opaque,
so the wall behind a patch of leaves is darker than the wall alone.
We have not measured how much.

The walker steps, finds the surface again by ray and turns corners by ray; it is not a model of a plant.
It climbs and wraps, and it does not hang or trail.
`showcase::ivy::keep_ivy` is the worked case, and `just preview --scene ivy-keep` draws it on the keep with its two gargoyles.

## Tables

A prop can carry named tables of numbers in `Prop::tables`, for data a game's
shader reads once per prop rather than once per vertex: a tree's wind pivots,
say, indexed by a small per-vertex attribute. ashlar checks that the values are
finite and stores them in the file's manifest; what they mean is the game's.

## Things

A furnished room is empty until something stands on the furniture:
books on the shelf, a blanket on the bed, plates on the table.
A *thing* is a prop with a family, a stable id and a place.
Unlike the props above, a thing is built as a building of one part,
so it gets joints, sockets, collision proxies and the level-of-detail rule from the building path.
A chest's lid is a hinge, and a shelf's surface is a socket other things stand on.

The machinery is `ashlar-things`: families, classes, placement, ids and how each thing is drawn.
The families themselves are content.
The showcase has eighteen reference families in `examples/showcase/src/things/`, books, chests, beds and tableware in a village style and a sci-fi one,
and they are there to show what a family looks like at a metre, not to be the only ones.
A game writes its own.
[ADR 0017](../adr/0017-things.md) has the reasoning; this section is how you use it.

### Writing a family

A family implements `ashlar_things::Family`: an id, the kind of thing it makes, its class, its parameters and states,
how many mesh variants it has, its footprint, and `make`.
The smallest one is a box the size of a cup:

```rust
use ashlar::{Element, Geometry, Part, Pose, ThingMeta, ValidationError};
use ashlar_things::{Family, ParamSpec, StateSpec, Thing, ThingClass, ThingRequest};

struct Cup(ThingClass);

impl Family for Cup {
    fn id(&self) -> &str { "example:cup" }
    fn kind(&self) -> &str { "cup" }
    fn class(&self) -> &ThingClass { &self.0 }
    fn params(&self) -> &[ParamSpec] { &[] }
    fn states(&self) -> &[StateSpec] { &[] }
    fn variants(&self) -> u32 { 1 }
    fn footprint(&self, _: &ThingRequest) -> [f64; 3] { [0.08, 0.1, 0.08] }
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let [a, u, d] = self.footprint(request);
        let body = Geometry::cuboid([a, u, d]).placed(Pose::at([-a / 2.0, 0.0, 0.0]));
        Ok(Thing {
            part: Part::builder("example:cup").element(Element::new("body", body, "clay")).build()?,
            meta: ThingMeta { bounds: [[-a / 2.0, 0.0, 0.0], [a / 2.0, u, d]], ..ThingMeta::default() },
        })
    }
}
```

Notice where the box is placed.
A thing is made in the catalogue's frame: the origin at the middle of the back edge of its footprint, at its base, with its front toward `+Z`.
Arrangements pack footprints, so `footprint` must be what `make` draws:
the showcase's test holds every family's drawn bounds inside the footprint within a millimetre, and reaching it within 5 mm on both plan axes.

A real family has more to keep, and the reference families show each rule:

- **Parameters are drawn, not fixed.** `ThingRequest::resolve(specs, path)` returns every parameter as set or drawn from the request's seed within its `ParamRange`, each from its own stream,
  so two seeds make two different things and setting one parameter changes no other.
  Draw anything else from `ThingRequest::stream("what")`, never from a shared generator.
- **States name what changes.** `state = open` for a book, `lid = hinged | fixed` for a chest, `bedding = made | slept-in | stripped` for a bed.
  A thing that stands in a row and lies in a stack, as a book does, declares the state `REST` with `UPRIGHT` and `FLAT`.
  A row asks for `upright` and a stack for `flat`, and arrangements never tip a thing; they only turn it about `+Y`.
- **Sockets with surfaces hold other things.** `Socket::surface(id, pose, SocketSurface::new([across, deep]).clear(headroom))` is where a book can go on a chest's lid or a shelf.
  A surface's `holds` lists *kinds* (`book`), because tags exist only once a thing is made; empty takes anything.
  A table's place settings stand at sockets named `seat-0`, `seat-1` and so on, at the table's edge, `+Z` into the table and `+X` to the sitter's left.
- **Elements carry no zone and are not interior.** `apply` sets both for the room the thing lands in.
  It also keeps jointed elements and grid cloth standalone; a family need not.
- **Levels belong to the family.** The reference families draw a detailed set of elements at level 0 only, with `Element::lod_size` just under the class's level-1 feature size,
  a lighter set at level 1 through a `StandIn` that replaces nothing, and a box or two from level 2.
  A replacing stand-in must be far and exterior, and a merged thing is interior, so it cannot take that route.
  An element on a joint is drawn at every level and coarsens with the ladder, because what moves cannot be a stand-in.
- **Cloth is level 0's.** A wrinkled blanket coarsened to every second row can cross itself, which the kernel refuses, so the bed draws a slab in its place from level 1.
- **A loose thing indoors is baked as indoors.** Its file is cooked alone under an open sky, and a vertex is lit by the sky it was baked seeing, so a book on a desk would take the whole sky's light under a roof.
  Give every element of the file `Element::occlusion(Occlusion::new(1.0, 0.04))` before cooking it, as the template's `houses::indoors` does.
  [Grids, cloth and cushions](recipes.md#grids-cloth-and-cushions) has the generators.

`variants()` is how many meshes an instanced placement's seed folds into.
A book has eight: every loose book in the world is one of eight files, and the rest of its variation is a tint, a wear and a seed per entity.
A bed has one, because beds are merged or unique.

### Classes

A `ThingClass` is how a kind of thing is drawn: its levels, how far each reaches, whether it casts, and the most triangles one thing of the class may have at each level.
It is cooked into the thing's file, so the runtime has no per-class logic.

| Class | Levels end | Casts | Most triangles a level |
| --- | --- | --- | --- |
| `ThingClass::furniture()` | 15, 40, 60 m | every level | 14,000, 3,500, 400 |
| `ThingClass::small()` | 3, 10, 20 m | none | 900, 150, 24 |
| `ThingClass::tiny()` | 1.5, 6 m | none | 300, 40 |

`ladder()` is the `LodPolicy` list and the shadow flag of each level, and `reach()` is where the last level ends.
A book that casts nothing and is gone at 20 m keeps clutter out of the sun's cascades and the room lights' maps; the furniture under it still casts.

### Placing things

There are three ways to place a thing, and all three give `Placement`s:

- `dress(rooms, furnished, rules, kit, dressing)` dresses a furnishing by rule.
  A `DressRule` names a catalogue item (`bookshelf`), a socket or a socket prefix (`shelf-`), room kinds, an `Arrangement` and a chance.
  `Dressing` holds the density, which scales every chance and every count's most, the tidiness, which scales every jitter, skew and lean, and the seed.
  Nothing is put on a floor, and a thing that does not fit its surface or its headroom is left out, not shrunk.
- `on_surface(building, &SurfaceRequest { .. }, kit)` puts an arrangement on one socket of one instance of any building, generated or written by hand.
- `by_hand(id, family, request, pose, room)` puts one thing exactly where the game says.

A rule names a *role*, and a `Kit` maps roles to families: `book` is `village:book` in a village kit and `scifi:slate` in a sci-fi one, so one rule dresses both.
The arrangements are `Row` (books along a shelf, ending in a lean, with a lying stack in a gap), `Stack`, `Settings` (a place at each seat and a centrepiece),
`Single` and `Scatter`. A later rule at the same socket keeps off what an earlier one put there, and every rule keeps off a candle the furnishing stood on the surface.

The game edits the list before anything is made.
`Overrides` removes, replaces and moves a placement by id; `Vec` has an inherent `remove`, so call it as `Overrides::remove(&mut placements, &id)`.
Then `check(placements, kit, building, rooms)` refuses two ids alike, a family the kit lacks, a thing outside its host socket's surface or over its headroom,
and a thing on a room's floor inside a door's approach, a swing or the band between two doors, each at `things[{id}]` and the field.

A ruled placement's id is a path, `{host}/{socket}/{rule}#{k}`: `s1-bed-1-chest-0/lid-top/chest-top#0` is the first thing `chest-top` put on the lid of the first chest in `s1-bed-1`.
The rule's random numbers at that socket are seeded by the dressing's seed and the path before `#`,
so adding a thing at another socket, a rule for another host or a placement in another room renumbers nothing and moves nothing.
A save can store the id, or `ThingId::hash64`, which is the same on every build.

### Merged, instanced or unique

`apply(building, placements, kit, rooms, dir, dispose)` makes each placement's thing once and adds it to the building the way `dispose` says.
The library has no word for "takeable"; the closure sees each placement and its `ThingMeta` and answers a `Disposition`:

- `Merged` adds the thing to its room's storey merge group as an instance whose id is the placement's id. It is the cheapest and it is static for good.
- `Instanced` makes it a loose thing on a file shared by every placement of the same variant, at `{dir}/{family}/{digest}.ashlar` with the family's `:` written `-`.
  Its look (tint, wear and a seed) comes from `Placement::look`, the unfolded draw, so a shelf of one variant is not one colour.
  The request is folded to the variant before it is arranged, so a stack is packed at the size it is drawn; `by_hand` sets `look` to the request's own seed.
- `Unique` makes it a loose thing on a file of its own.

`Dressed::building` lists the loose things as `ThingRef`s, and `Dressed::files` holds each `ThingFile` once.
A thing file binds each slot its part wears as the building binds it, so a slot the building does not bind is refused at `things[{id}].materials[{slot}]`.
`Content::write_things` cooks them; [Dressing a house](integration.md#dressing-a-house-with-things) walks the template's content step,
and [the adapter guide](bevy-adapter.md#loose-things) says what the game gets.
