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
The showcase has 86 reference families in `examples/showcase/src/things/`, in a village style, a keep style and a sci-fi one: books, chests, beds and tableware, then vessels, kitchen ware, homewares, fire and light, a keep's arms, devices, yard things and street furniture, and a seat and a tool for the sci-fi style.
They are there to show what a family looks like at a metre, not to be the only ones.
A game writes its own.
[ADR 0017](../adr/0017-things.md) and [ADR 0019](../adr/0019-populate.md) have the reasoning; this section and [Populating a place](#populating-a-place) are how you use it.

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
  Say so with an `Exposure` when you apply the placements; [Exposure and twins](#exposure-and-twins) has it, and you set no occlusion on the elements yourself.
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

## Populating a place

Dressing a furnishing puts things on furniture.
A room that looks lived in also has a sack in the corner, a cloak on a peg and a shelf of crocks on the wall,
and a yard has a woodpile and a fence.
`ashlar-things` has steps for each, and every one draws from a stream seeded by a path, so adding a rule moves nothing it does not touch.
[ADR 0019](../adr/0019-populate.md) has the reasoning.

### Floors, walls and contents

Three steps run after the furnisher, in this order, each taking the placements the one before it made.
`dress_floors(rooms, furnished, &floor_rules, &kit, &dressing, &already)` stands things on the floor that is left once furniture, door keep-outs and ways are taken away.
`dress_walls` hangs things on a band of free wall, and `dress_contents(&placements, &content_rules, &kit, &dressing)` fills what they placed.
`floor_plan` is the free floor they share, if you want to look at it.

A floor rule names the rooms it applies to, where it stands, how deep a strip it needs and what to do there:

```rust
use ashlar::furnish::RoomKind;
use ashlar_things::{Anchor, Arrangement, FloorRule};

let sacks = FloorRule {
    id: "kitchen-sacks".into(),
    rooms: vec![RoomKind::Kitchen],
    anchor: Anchor::Wall { min: 0.5 },
    depth: 0.5,
    arrangement: Arrangement::Pile {
        roles: vec![("sack".into(), 1.0)],
        count: [2, 4],
        layers: 2,
        support: 0.6,
        gap: [0.01, 0.04],
    },
    chance: 0.8,
};
```

Notice that the rule gives a role, `sack`, and not a family; the kit decides which family plays it, as it does for `dress`.
Anchors are `Anchor::Wall`, a free run of wall at least `min` long, `Anchor::Corner`, and `Anchor::Beside`, the floor beside a catalogue item such as the hearth.
A thing that does not fit the strip is left out and never shrunk.
A piece of furniture is kept clear by 5 cm all round and 0.45 m in front, so the door of a cupboard opens; a rug is not kept clear at all.
Ids are `{room}/floor/{rule}#{k}` and `{room}/wall/{rule}#{k}`, and a content thing's is `{host id}/{socket}/{rule}#{k}`.

A wall rule has a `base` range for the height of its band, a `band` of headroom, and `Over`, which says whether it may hang over low furniture, a picture over a bed.
The step lowers a band that would pass the ceiling so it stops 5 cm under it, and skips a room too low for the rule's lowest base.
A content rule names the host's kind (`shelf`, `basket`, `peg-rail`), a socket or a prefix ending in `-`, and an arrangement.

A room can still be wrecked by what the steps put in it, so check afterwards:

- `walkable(room, furnished_room, parts, &placements, &kit, radius, step)` floods the room with a walker and refuses a floor that no longer joins its doors, at `rooms[{id}].walk`.
  `radius` is 0.30 m for the slice's walker, and a piece lower than `step` is walked over.
- `overlaps(&placements, &kit, tolerance)` lists pairs that pass into each other, and `outside_rooms(&placements, &rooms, &kit, tolerance)` lists things that pass into a wall.

### Piles, leans, hangs and fills

Four more arrangements work on any surface, a floor strip, a wall band or a socket:

- `Arrangement::Pile` stacks without physics.
  The bottom layer is packed along the back edge, each layer above sits on two below, and a thing is kept only where `support` of its footprint rests on what is under it.
  Each thing is asked `rest = flat` where its family declares `rest`.
- `Arrangement::Lean` tips things back against the surface's back edge by an angle in `angle`, each asked `rest = lean`.
  The top touches the wall plane within 2 mm and the foot stays on the surface.
- `Arrangement::Hang` puts one thing on each hook socket named `{hooks}{n}`, with `chance` for each, asked `rest = hung`.
  A family says where it hangs by `Family::hook`; a family with no hook is left out.
  A hook socket is a socket without a surface, and `Around::hooks` carries the host's hook frames into `arrange_around`.
- `Arrangement::Fill` packs small things on a jittered grid inside a container's surface, with `heap` adding a second layer in the first's hollows.

A family offers a place to others by `Family::surfaces`, which lists named sockets with a pose and a `SocketSurface`: a crate's `top` and `inside`, a shelf's `top-0` and `top-1`.
Set `holds` on a surface to the kinds it takes, or leave it empty.
`check` accepts a placement as a host, so a thing on a thing is checked against its host's surface or hook.

### Cloth that hangs

A cloak, a banner, a wall hanging, a washing line and an awning are one call, `ashlar_cloth::hang(&HangSpec { .. })`.
The spec gives the sheet's `size`, its `spacing` between particles (0.03 to 0.06 m), a `Weight` (`Linen`, `Wool`, `Canvas`, `Heavy`) and a `Hold`:

- `Hold::Rod` holds the near edge along a rod, and a `gather` below 1 pleats it;
- `Hold::Line` pegs it at shares of its length along a line that sags;
- `Hold::Frame` holds the near edge and the far edge along two segments, as an awning's;
- `Hold::Hook` holds one point of the sheet at a hook, with optional shoulders level with it, which is a garment on a peg.

`behind` is a wall the cloth hangs in front of, and `colliders` is anything else it falls on.
`hang` tries calmer settings in order and returns the first drape that neither stretches past 1.15 nor crosses itself; `hang_ladder` gives the rungs, if you want to see which one passed.
Keep `gather` at 0.85 or more, since a rod gathered much harder is refused for stretch on every rung.
A refusal comes back at `hang`, with `hang.size`, `hang.spacing`, `hang.hold` and `hang.behind` for the field and `hang.cloth` for the solver's own.

A bent member, a bracket or a bail, wants its corners rounded: `Spine3D::filleted(corners, radius, segments)` returns a spine that is a polyline with arcs at the corners, and refuses an arc that needs more than half a leg at `spine.filleted[{k}]`.

### Households

A household decides how full and how tidy a house is.
`Household::draw(seed, &occupations)` picks an `Occupation` by weight and a wealth and a tidiness in its ranges, and `Household::new(occupation, wealth, tidiness, seed)` sets one by hand.
`household.dressing()` is the `Dressing` it implies, with a density from the other two.

A rule carries a `When` over occupations, wealth and tidiness, wrapped as `Ruled { rule, when }`, and `select(&rows, &household)` keeps the rows that hold.
Two rows with one id and exclusive conditions are how a baker's kitchen differs from a smallholder's.
A kit gives a role parameters with `Kit::role_params`, which is how a poor house's cups are wooden.

The showcase's seven occupations, its rules and its kit by wealth are in `things::rules`: `OCCUPATIONS`, `surface_rules`, `floor_rules`, `wall_rules`, `content_rules`, `household_kit` and `merged_detail`.
`parametric::populate(&rooms, &furnished, &household)` runs the steps in order and `parametric::populated_house` adds the checks above and refuses a house that fails them.
Read them as a worked example; a game's own rules will differ.

A hand-written plan is dressed by the same steps.
`Floorplan::furnishing_rooms()` gives its `FurnishRoom`s the way `rooms_of` gives a generated house's, with each door's hinge read from the built leaf, so the placers see the same rings and openings.
The template's station does this for each of its sections, with a crew of `Household`s whose wealth is rank; its cabins are a hand table plus `on_surface` requests, and the dock's cargo racks are filled by `dress_contents`.
Override a room's `kind` afterwards when its id does not say what it is for.

### Merged or loose

Set dressing nobody acts on, a shelf of crocks or a sack, should merge into its room.
`merged_detail(&mut placements, &kit, &merged)` asks every placement the closure calls merged for `detail = merged`, where its family takes that parameter.
A family at `merged` is lighter at the same footprint, and the showcase's tests hold it to 60 % of the full thing's triangles.
Leave the things a player acts on loose: a loaf, a bucket, a lantern.
`apply` refuses a merged thing standing on a loose host, since a thing cannot be merged into something that moves.

### Exposure and twins

A loose file is cooked alone, so its light depends on the sky it is baked under.
`apply_with(building, &placements, &kit, &rooms, &ApplyOptions { dir, exposure, twins }, &dispose)` takes a closure for each.
`exposure` answers an `Exposure` for a placement: `Exposure::indoors(0.04)` for a thing in a room, and `Exposure::OPEN`, or an exposure with `class: Some(ThingClass::outdoor())`, for one in the open.
The exposure is part of the file's digest, so a bucket indoors and the same bucket outdoors are two files.
`apply` is `apply_with` under `Exposure::OPEN` with no twins, and keeps its digests.

`twins` answers a list of `Twin`s for a placement: the same request in other states or another exposure, written at `{digest}@{suffix}.ashlar` beside the file.
The template writes a lantern's twin with `lit = 1` in `lit_twins`, a closure that answers one `Twin` for a lantern and none for anything else.
A game that lets a player carry a thing out of doors asks for an `open` twin the same way and swaps to it.

### Yards, lots and runs

A *run* is a fence, wall or railing laid along a path.
`lay_run(&spec, &height)` takes a `RunSpec`, its path, bay length, openings and seed, and the ground as a closure from plan `(x, z)` to height.
It returns a `Run` of stations, bays and gates, and `build_run(&spec, &run, &style)` draws it as one part, `run:{id}`, in a `RunStyle`.
A style draws a post, a bay and a gate, and says its `max_grade`: a bay rakes up a slope to it and the style steps past it.
Gate elements are named `gate-{opening id}`, and a gate up to 1.5 m wide is one leaf hinged at its start, a wider one two leaves named `-a` and `-b`.
A `Gate` carries the ground's rise across its opening in `cross`, so a leaf can hang from its own post's ground.
`boundary_run(&lot, id, bay, gate, seed)` makes a spec for a lot's boundary with a gate where a way crosses it.

A *lot* is a house's parcel.
A `Lot` has the parcel and the house outlines, the eaves, the doors with their facing, the ways that must stay open and the keep-outs.
`dress_lot(&lot, &yard_rules, &kit, &dressing, &Ground { height, slack })` stands each `YardRule`'s things on it by zone (`Front`, `Back`, `Side`, `Any`) and anchor (`HouseWall`, `Boundary`, `Corner`, `Open`).
Nothing stands on a way, in a door's 1.2 m apron, in a keep-out, in the house or past the parcel.
A thing stands 2 cm under the lowest of its footprint's four corners, and a spot whose corners differ by more than `slack` is skipped.
The ground under a window is the caller's, and goes in `keep_out`.
`along(path, every, offset, phase)` gives poses along a path for things set in a line, such as stepping stones.
[Worlds](worlds.md#yards-and-streets) has how the template builds a lot over the generated ground.

The checks for a yard are the family tests' and the walk's: a fence must stop a walker between its posts, and a gate leaf must keep its foot over the ground it swings across.
Both are in `examples/showcase/tests/things_outdoor.rs`, and a game that writes its own run style should copy them.
