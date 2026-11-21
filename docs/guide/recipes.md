# Building recipes

`ashlar` is the authoring layer for script-defined architecture. It supplies
regular Rust types and consuming builders, with no macro language, Bevy, IO or
mesh generation dependency. Recipes generate meshes in a separate adapter and
can be inspected in the standalone preview or fitted to terrain by the game that
embeds them. This is the building authoring workflow.

## Author a part, then assemble it

```rust
use ashlar::{Building, Element, Geometry, Instance, Part, Pose};

let panel = Part::builder("example:panel")
    .element(Element::new(
        "body",
        Geometry::cuboid([4.0, 3.0, 0.25]),
        "surface",
    ))
    .build()?;

let building = Building::builder("example:screen")
    .part(panel)
    .material("surface", "example:painted_metal")
    .instance(Instance::new("left", "example:panel"))
    .instance(
        Instance::new("right", "example:panel")
            .placed(Pose::at([4.0, 0.0, 0.0]))
            .material("surface", "example:timber"),
    )
    .build()?;
```

Run the complete example, which includes an opening, sockets, repetition and an
arbitrary rotation, to print a RON recipe:

```sh
cargo run -p ashlar --example recipe
cargo test -p ashlar
```

Ordinary Rust functions parameterize parts; loops repeat instances. A part is
registered once and referenced by ID. There is no enum of architectural styles,
mandatory storey height, facade pattern, default material, or required grid.

## Data and validation boundary

- `Geometry` holds a `Shape` and `Pose`. Shapes include plain/chamfered cuboids,
  cylinders, polygon extrusions, and subtraction, union, array and mirror
  expressions. Separate elements remain separate solids, so composition does not
  imply a boolean union.
- `Element` gives geometry a local identity, a semantic material slot, a UV mode
  and an optional collision proxy.
- `Part` contains named elements and optional named attachment frames (`Socket`).
  `PartBuilder::build` checks local validity. Parts remain editable data.
- `Instance` references a part and supplies a placement or an attachment, plus
  optional material overrides. Recipe bindings provide defaults. Material keys
  are opaque strings; material definitions and texture loading are resolved
  separately by the render adapter. An override is a `Binding`: a key, and
  optionally values of its own for the parameters of the graph behind that key —
  see [one material key, a value per instance](#one-material-key-a-value-per-instance).
- `BuildingRecipe` carries a `version`. A document written by a newer schema is
  refused rather than reinterpreted; one written before the field existed reads
  as version 1, which is what it is.
- `BuildingBuilder::build` and `BuildingRecipe::build` validate the whole assembly
  and return an immutable `Building`. They recheck edited parts, duplicate names,
  part references, transforms and every used material slot. Errors identify the
  offending path. Instance overrides must refer to slots actually used by that
  instance's part; recipe palettes may contain additional unused slots.

`BuildingRecipe` supports Serde for editable interchange. A `Building` serializes
as that recipe but cannot be directly deserialized. Load a `BuildingRecipe`, then
call `build()`. `building.recipe()` provides read-only access;
`building.into_recipe()` permits edits followed by revalidation. The RON schema
is experimental; runtime recipe loading and a persistent format migration contract
are not implemented yet.

## Coordinates and geometry semantics

All coordinates are building-local `f64` metres, right-handed and Y-up. World
placement remains the embedding game's concern. `Pose` is translation plus a unit
quaternion, applied as `translation + rotation * point`; there is no scale.
Dimension changes happen in the geometry recipe. `placed` and `rotated` set
absolute local values, not incremental transforms.

Cuboids run from `[0, 0, 0]` to their positive X/Y/Z dimensions. Cylinders run from
Y=0 to Y=height around the Y axis and carry an explicit subdivision count.
Extrusions use an unclosed simple polygon in X/Z, extruded from Y=0 to Y=depth.
Either winding and concave profiles are accepted. Holes, duplicate consecutive
vertices, collinear neighbours and self-intersections are rejected. Polygon
checks use floating-point predicates, not a CAD tolerance or repair kernel;
a future mesher must handle its own numerical tolerances and topology checks.

Subtraction operands have their own poses in their parent's frame. The result's
pose is applied after the operation. Cut faces inherit the containing element's
material slot unless `Element::cut_material` binds a separate reveal slot.

Three more nodes compose solids rather than cut them. `union` and `union_all`
fuse solids in one operation. `arrayed(count, step)` repeats a solid, copy `n`
carrying `step` applied `n` times, so a translation gives a row and a rotation
gives a ring around the local origin; `MAX_ARRAY_COUNT` bounds it.
`mirrored(MirrorPlane::new(axis, offset))` reflects a solid across an
axis-aligned plane and gives back the reflection alone, so a symmetric part is
a union of a solid and its mirror. Cut provenance follows the operands: a union
creates no cut faces of its own, every copy of an array carries the provenance
of its source, and a reflection keeps the provenance of the faces it mirrors.
Validation limits expression depth to 64, but does not evaluate
booleans, prove overlap, determine manifoldness or promise tessellation success.
A future backend must report unsupported operations explicitly.

An optional grid is an editor hint only. It neither snaps positions nor restricts
rotations.

## Sockets that attach

`Instance::attach(own_socket, target_instance, target_socket)` derives a
placement instead of stating one. **Sockets face outward along +Z**, so
attaching turns the attached part half a turn about the socket's Y axis and the
two outward directions oppose, the way two modules meet at a shared edge.
`attach_aligned` lays the frames on top of each other instead, for a socket that
marks a direction to continue in.

A bay with a `left` socket at its origin facing -X and a `right` socket at its
far edge facing +X, attached left to right, lands the next bay exactly one bay
along with the same rotation. That is what `walls` in the study kit does; only
the corner bay of each side is placed by hand. `build()` resolves attachments in
dependency order, so a target may appear later in the file, and reports unknown
sockets, unknown targets, self-attachment and cycles by path. The derived pose
is written into the instance. `placed` clears an attachment, because two sources
for one pose is an authoring mistake, not a merge.

An attachment names an instance by ID. A building assembled out of another
building's instances, as `corporate::block` is, has to rewrite attachment
targets along with the IDs it renames.

A socket can also be a place where things stand. `Socket::surface(id, pose,
surface)` gives it a `SocketSurface`: a rectangle `size = [across, deep]` in the
socket's XZ plane, centred on its origin, with `+Y` up out of it and `+Z` toward
the front; an optional `clear`, the headroom to the shelf above; and `holds`, the
kinds of thing it takes (`book`), empty for anything. Validation refuses a size
or headroom that is not finite and positive, at
`parts[{p}].sockets[{s}].surface.size` and `.clear`. The cooked file lists every
socket with a surface of every placed instance in `CookedBuilding::sockets`, in
building space, and a socket without one is cooked as before.
[Things](props.md#things) is what places on them.

`BuildingBuilder::thing(ThingRef)` lists a loose thing the building places by
reference: an id, the thing's cooked file, a pose and the room it is in.
`ashlar_things::apply` writes these for you; validation holds the id unique, the
path relative with no `..`, the pose finite and the room declared, at
`things[{id}]`. A recipe with no things and no surfaces writes byte for byte as
it did before either existed.

## Collision proxies

`Element::collision` declares what an element contributes to static collision:
`None` by default, `Bounds` for the axis-aligned box of the evaluated solid in
part space, or `Hull` for its convex hull. The mesher derives the proxy from the
same surface it meshed, once per part definition, and
`MeshedBuilding::colliders()` places one per instance. Trim, slats, lights and
signage stay `None` and cost nothing. The proxy of an element on a joint moves
with the joint and is not among them (see
[Doors, gates, sails and banners](#doors-gates-sails-and-banners)).

A proxy is convex and conservative: **an opening subtracted inside an element is
not subtracted from its proxy**. An opening that has to be walked through is the
gap between elements, not a hole inside one. `ashlar` itself derives nothing; it
owns the declaration and the `ConvexSolid` the backend hands back.

## Generate and preview

```sh
just preview
# Export the built-in Rust example for editing:
just preview --write-example /tmp/building.ron
just preview --recipe /tmp/building.ron --materials /tmp/city.ron --graphs /tmp/city.graphs.ron
# Bounded visual verification:
just preview --screenshot /tmp/building.png
just preview --wireframe --screenshot /tmp/building-wire.png
```

Drag left to orbit, drag right to pan, scroll to zoom. **F** toggles wireframe,
**P** toggles textured materials and neutral clay, **M** opens the material
parameter panel, **S** saves the graph library it is editing, **Home** resets the
initial framing, **Escape** exits. `--clay`, `--yaw`, `--pitch` and `--zoom` make
comparisons reproducible. Captures wait for texture dependencies to load before
counting warmup frames; texture failures return an error. Screenshot mode ignores
live view, palette and panel input. Restart after editing a recipe or a material
library. A graph library read from a file with `--graphs` is watched and
reloaded while the preview runs; the showcase's own scenes hand their graphs over
as Rust values, so there is nothing to watch until `--graphs-out` saves what the
panel tuned. `--bake` makes a library that names exported files render the
graphs they were baked from instead.

The default `--scene outpost` and the larger `--scene office` share the same
facade and entrance definitions in `examples/showcase/src/lib.rs`.
`--scene facade` and `--scene entrance` isolate the finished parts. The earlier
primitive fixture remains available as `--scene basic` in
`examples/showcase/src/example.rs`. All architectural dimensions, layouts and
style choices belong to this example content, and
[the tour of the kits](kits.md) describes them.

For custom `--recipe` files, pass `--materials` to load a material library, and
`--graphs` for the graphs its surfaces name.
Without them, the preview uses stable diagnostic colors. The built-in scenes
bring the showcase's library with them, which is Rust in
`examples/showcase/src/library.rs` over the default library in
`ashlar_material::stdlib`. Texture keys are relative to `--asset-root`, which
defaults to the repository's assets folder.
An explicitly selected library must resolve all used keys, including cut slots;
missing or corrupt PNGs fail before the window opens.

### Previewing your own content

`ashlar-preview` is a library with a thin binary over it. The scene list is a
`Catalog` the binary supplies, not a fixed enum, so a game gets the same viewer
and the same gallery over its own buildings in a few dozen lines and without
depending on `ashlar-showcase`:

```rust
use ashlar_preview::{Catalog, Options, Scene, run};

fn main() -> anyhow::Result<()> {
    let catalog = Catalog::new()
        .scene(
            Scene::new("tower", || my_game::tower())
                .materials(my_game::materials)
                .graphs(my_game::graphs),
        )
        .scene(Scene::new("plaza", || my_game::plaza()).material_library("buildings/plaza.ron"))
        .scene(Scene::new("depot", || my_game::depot()).display_name("Supply depot"))
        .default_scene("tower")
        .asset_root(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"));
    run(&catalog, Options::parse_for(&catalog))
}
```

`Scene::new` takes a closure, so nothing is meshed until it is asked for.
`--scene` and `--reference-scenes` accept the registered names and are validated
against the catalog, so `--help` lists exactly what was registered and an unknown
name reports the alternatives. A scene takes its libraries as Rust values with
`materials` and `graphs`, or as RON files with `material_library` and
`graph_library`, whose keys are relative to `--asset-root`. That root is this
workspace's assets folder unless the catalog names its own with `asset_root`.
Either way the library is preflighted before the window opens.
The preview writes no files a game ships; that is the content step's job,
`ashlar-content`.

## The mesh backend

The `GeometryMesher` port, the `TriangleMesh` result and the `MeshedBuilding`
that holds a whole assembly's worth of them live in `ashlar`: none of that
vocabulary names a kernel type, so a consumer reading meshed results never
compiles one.
The `ashlar-manifold` adapter implements the port using
[manifold-csg](https://docs.rs/manifold-csg/0.4.1), safe Rust bindings around the
native Manifold solid kernel. Plain/chamfered cuboids, Y-up cylinders, concave extrusions in
either winding and nested, arbitrarily rotated subtraction are supported.
Full subtraction returns an empty mesh; disjoint cutters leave the solid intact.
Kernel failures include the part/element/expression path.

```rust
use ashlar_manifold::{mesh_building, ManifoldMesher};
let output = mesh_building(&building, &ManifoldMesher::default())?;
```

Each used part is evaluated once. `MeshedBuilding` preserves instance poses,
material slots, overrides and socket metadata alongside shared part meshes.

`MeshedBuilding::pieces()` is the join between the two halves, and what a
renderer draws from: one `Piece` per instance, per element and per resolved
slot, carrying the instance's pose, the part's triangles and the `Binding` that
instance's palette resolves for that slot. A cutter's own slot comes first, then
the element's cut slot, then its main slot, and the instance's own override
where it has one. A merged building yields its group batches first; see "Merged
buildings and interiors" below. Key uploaded geometry by
`Piece::mesh_key()`, and key what is derived from the geometry *and* the
material by `Piece::shared_key()`, which is that key and the binding: two
placements of one part share an uploaded mesh and a scattered strand layer, and
two values of one graph parameter are two texture sets and must not.
`ashlar_bevy::dressed_pieces` walks the same pieces with
each definition resolved on top.

Meshes use f64 positions and normals with outward winding, indexed: vertices are
shared where position, normal and UV agree within `WELD_TOLERANCE`, so creases
and UV seams still split and flat continuous surfaces do not. On the corporate
scene that is 5071 vertices rather than 7056 for the same 2352 triangles.
Welding is an optimization, not a repair: two vertices either side of a
quantization bucket edge stay separate, which costs a vertex and no geometry.
`unweld` gives every triangle its own corners back, which is what a per-face
projection needs. The preview uploads each element/surface batch once and narrows
to f32 at its renderer boundary. Default normals crease at 45 degrees and smooth
below it, and an edge at exactly 45 degrees is a crease, so a 45 degree chamfer
keeps its faces flat instead of being decided by rounding. Cylinder sides are
smooth and their caps are creased without any authoring. The explicit
`chamfered_cuboid(size, bevel)` primitive adds real edge/corner geometry while
retaining the requested bounds.
It uses planar bevels, and is not a general modifier for arbitrary boolean edges.
Bevels must be positive and smaller than half every box dimension.

UVs are metres in part space, in one of three projections per element. `Planar`, the
default, uses an orthonormal face frame: the dominant axis chooses its
orientation, angled faces are not foreshortened, and every face starts its
repeat at its own origin. `Box` reads the world axes with one origin per axis, so
coplanar faces of separate elements share a grid and their repeats line up
across a wall of modules; a face at an angle to its dominant axis is
foreshortened, as in any triplanar mapping. `Cylindrical { axis }` puts arc
length along U and height along V, so a cylinder tiles at metre scale with a
single seam, and faces perpendicular to the axis fall back to the plane mapping.
`Triplanar` is `Box` without the mirroring on back faces, and `Intrinsic` and
`TrimBand` keep or remap a sweep's or loft's own UVs, as described under
"Sweeps, lofts, intersections and deformers" below.
`Slope` lays courses level on a sloped face, with U along the level and V up the slope, which is what roofing wants;
"Footprints, roofs and generated buildings" below says how.
The mode is applied after evaluation. Foundation and ramp meshes use the planar
projection. Physical
texture scale comes from the material's `tile_metres`, so repeated and rotated
modules preserve density without scaling geometry. These coordinates have seams;
they are not an atlas, lightmap unwrap or seamless cylindrical mapping. Bevy
receives generated tangents for normal maps. Levels of detail are the recipe
simplified and baked into a `.ashlar` file ([ADR 0006](../adr/0006-baked-buildings-and-lod.md));
GLB export and runtime streaming remain future work.

The default adapter rejects cylinders above 4096 segments and results above one
million triangles after each solid operation. These checks are output budgets,
not hard memory/time limits on native boolean evaluation. Recipe validation
limits expression nesting to 64. Evaluation is synchronous and runs before the
preview window opens; an in-game consumer must schedule it off the main thread.
The preview caps its Bevy worker pool at four and uses vertical sync. It rejects
empty assemblies and coordinates outside +/- one million local metres.

### Whole repeats across a stacked or arrayed module

A part is meshed once, in its own frame, and every instance of it starts its
UV repeat at zero — the mesh is shared and cannot know where it will stand. So
when several instances of one part stack into a storey or array into a bay run
to read as one continuous surface, that surface only stays continuous if the
module is a whole number of the material's `tile_metres`: a storey of two
repeats reads as one wall, and a storey of 1.6 repeats shows a cut at every
floor line, however good the material. `UvMode::Box` does not reach this — it
lines up coplanar faces *within* one part around one shared origin, not across
separate instances, each of which carries its own copy of the mesh and starts
its own origin at zero. Until a structural answer lands, size the module to
the material instead: pick `tile_metres` so a whole number of repeats divides
the module (the storey height, most often), rather than the graph's own
authored repeat. Read alone, that disagreement is what `ashlar_bevy::tiling`
cannot tell apart from a `tile_metres` typo, so declare it: `tile_scale` is
the factor by which the definition scales the graph's own repeat on purpose.
The corporate kit's stone wall tiles `library:stone-cladding` at 1.9 m — two
whole repeats over its 3.8 m storey — against the 2 m the graph was authored
for, and writes `tile_scale: Some(1.9 / 2.0)` beside `tile_metres` to say so;
see `corporate_materials` in `examples/showcase/src/library.rs`. The structural fix — a
building-space or merged mapping that does not care where an instance's local
UV started — is
[ADR 0005](../adr/0005-merged-geometry-and-damage.md), described under
"Merged buildings and interiors" below.

### Native build prerequisite

The recipe domain is Rust apart from `meshopt`, which compiles a small C++
library and so needs a C++ compiler. The mesher also requires Git and CMake,
except when building documentation: `manifold-csg-sys` returns from
its build script under `DOCS_RS`, and rustdoc links nothing, so docs.rs needs
neither. The pinned adapter version currently builds Manifold v3.5.3 and fetches
its source and Clipper2 on the first build; `cargo fetch` alone does not cache
these native sources. Subsequent builds reuse the target directory. See the
upstream `MANIFOLD_CSG_LIB_DIR` override for a prebuilt/offline installation.
The adapter's parallel feature is disabled. For constrained machines, limit
Cargo jobs and CPU affinity for a clean native build; upstream CMake invokes
`--parallel` without an explicit job count.

One toolchain is known to build a kernel that crashes.
An activated Anaconda environment exports `CC` and `CXX`, its GCC emits the kernel's static initialisers into a legacy `.ctors` section,
and `rust-lld` never runs them, so `Manifold::sphere`, `refine` and the smoothing calls die on SIGFPE (exit code 136).
Most of what `ashlar` evaluates avoids those calls; `Geometry::ball`, for instance, is a hull of our own points and not a kernel sphere.
`Shape::Deform` does not avoid them: a deformer with a `max_edge` above zero refines the solid with the kernel's `refine_to_length` before it warps it,
so a recipe with a deformed solid crashes the content step on such a kernel.
Build the kernel with the system compiler in that environment:
`export CC=/usr/bin/gcc CXX=/usr/bin/g++` on Linux, using the appropriate paths on other platforms.
The workspace leaves compiler selection to the caller, including on Windows, NixOS and when cross-compiling.
Alternatively, link with `-C link-arg=-fuse-ld=bfd`.
`crates/ashlar-manifold/tests/kernel_init.rs` is the canary: it calls `Manifold::sphere`, and on a bad build the test process dies rather than failing.
To confirm it on a binary that crashes, `readelf -p .comment` names the C++ compiler that built the kernel,
and the kernel's four `_GLOBAL__sub_I_*` initialisers sit in a `.ctors` section while `.init_array` holds only Rust's;
GNU ld folds `.ctors` in and `rust-lld` does not. CMake caches its compiler, so rebuilding with another needs `cargo clean -p manifold-csg-sys`.

A compiler cache can undo that clean.
A cache that stores build-script output, as `kache` did on the machine this guide was written on,
restores the bad kernel on the next build after `cargo clean`, and the crash comes back with no compiler involved.
Clear the cache's entries for `manifold-csg-sys`, or build once with the cache off, after changing compilers.
Inside this workspace `RUSTFLAGS` replaces the target features `.cargo/config.toml` sets,
so there the `bfd` workaround is `RUSTFLAGS="-C link-arg=-fuse-ld=bfd -C target-feature=+sse4.1,+fma"`.

## Merged buildings and interiors

By default a building is drawn as the parts it was authored from.
Every element is meshed alone, a part's meshes are shared between its instances, and nothing is unioned.
That is cheap and it instances well.
It is also why a wall of bays has internal faces nobody sees, coincident faces that fight for depth,
normals that break at every joint, and a texture that starts again at every storey.

[ADR 0005](../adr/0005-merged-geometry-and-damage.md) adds the other way to draw one,
and everything in this section follows from a single fact it made the mesher keep:
every face knows which solid it came from.

### Every face names its source

`TriangleMesh::sources` holds one `FaceSource` per triangle, an `operand` and a `FaceOrigin`.
The origin is `Body` or `Cutter(k)`, and `TriangleMesh::is_cut(face)` is the old cut flag asked as a question.

The operand is an index, not an instance name, and this may look like the wrong way round.
The reason is that a mesher is handed geometry and nothing else, so it cannot know what an instance is.
The caller holds the table from operand to `(instance, element)`, and for a merged group that table is `MergedGroup::operands`.

Cutters are numbered depth first, and `Geometry::cutters()` *is* that numbering.
A backend handing out `Cutter(k)` and a resolver looking cutter `k` up read the same function, so they cannot disagree.

### A cutter may wear its own reveal

Two openings in one wall used to share one cut slot.
A cutter can now name its own with `Geometry::cut_material`:

```rust
let wall = Geometry::cuboid([6.0, 3.0, 0.3])
    .subtract(door)                                 // falls back to the element's cut slot
    .subtract(window.cut_material("sill"));         // wears its own
```

`Element::slot_for(origin)` resolves a face: the cutter's slot, then the element's `cut_material_slot`, then its `material_slot`.
A cutter slot needs a binding like any other slot, and `build()` refuses a recipe that leaves one out.
`mesh_building` yields one `ElementMesh` per resolved slot, so an element may now come back as several cut batches.
That is why uploaded geometry is keyed by `Piece::mesh_key()` and no longer by a cut flag.

### Merge groups

```rust
let tower = Building::builder("metro:tower")
    .merged()
    .group(MergeGroup::new("storey-1").storey(1))
    .instance(Instance::new("bay-a", "metro:bay").group("storey-1"))
    // ...
    .build()?;
```

A merged building unions each group into one solid and meshes it once, in building space.
An instance that names no group is in the default group, which is the building itself.
`Element::standalone()` keeps an element its own mesh whatever group its instance is in;
use it for glass, lights, doors and anything else that moves or is swapped.
`Element::far()` is the level-of-detail twin of that:
a coarser level drops what is thinner than its feature size, and a far element stays anyway,
which is what a neon line or a crown of lights wants.
"Levels of detail" below has the rest of that rule.

What comes back is `MeshedBuilding::groups`: a `MergedGroup` per group, split into a `GroupBatch` per binding and side.
The material follows the face and not the mesh it happens to be in.
Each face resolves its binding through its own instance's palette, exactly as `Building::binding` resolves it per element,
so an instance override survives the union.

Parts stacked exactly face to face union with no internal wall and no seam triangles.
A gap of a nanometre is still a valid result, but it is two components, so author joints to touch.

Same-facing coplanar faces are the other case: when two elements of one part put faces on one plane in two materials,
drawn as parts they fight for depth, and merged the kernel gives each coplanar triangle to one operand,
so slivers of one material show in the other.
We offset the trim by a centimetre, or give both the same slot.
Faces on one plane facing opposite ways are two solids touching, and those are fine.

`MeshedBuilding::coplanar_overlaps` finds the defect in a whole building, after every instance pose,
so two parts placed into each other are caught as surely as two elements of one part.
It reports each pair of elements that puts same-facing faces on one plane with area in common,
largest first, with the element paths, the bindings, the area and a point to look at.
`same_binding()` marks an overlap in one material, which fights only where UVs or normals differ,
and `covered` marks one pressed against a face turned the other way, such as the underside of a plinth on a pavement,
which nobody sees.
It needs no kernel, so a content step can run it over every level of a `BakedBuilding`.

UVs are projected in the building frame.
`Planar` and `Box` elements are box-mapped there, which is continuous across every former joint
and does not move when a later cut re-triangulates a wall.
A `Cylindrical` element is still wrapped around its own axis, in its own part frame, so a column stays a column.

Normals are computed by `ashlar::shade_normals` and not by the kernel.
The kernel's own pass was nearly the whole cost of extracting a mesh, and ours is the same crease rule.
An edge at the sharp angle is a crease, so a 45 degree chamfer keeps its faces flat however the union cut them.

**Merging gives up instancing, and that is a real cost.**
A merged group is a unique mesh, and its triangle count goes *up* by a few per cent because the union re-triangulates.
Measured in a release build, the corporate tower merges by storey in about 140 ms where the unmerged path takes 3.
So `merged` is off unless a recipe says otherwise, a repeated kit may well stay unmerged,
and a far level of detail can be the old shared parts.

**A group boundary is a seam again.**
A storey or a bay is the natural size for a group,
so put the boundary where a seam is honest: at a floor line, not across a wall.
`corporate::merged_by_storey` in the showcase is the worked example, and `just preview --scene corporate-merged` shows it.

A `GeometryMesher` that cannot union keeps the default `mesh_group`, which answers an error by path.
It still meshes every unmerged building.

### Pieces

`MeshedBuilding::pieces()` yields group batches first and element pieces after them.
A `Piece` carries a `PieceOrigin`, which is `Element { instance, part, element, slot, is_cut, members }` or `Group { group, batch }`,
beside its `storey`, `side`, `pose`, `mesh` and `binding`.
A group piece's pose is the identity, because a group is already in building space.

`Piece::mesh_key()` says what uploaded geometry may be shared by.
Element pieces over one part, element and slot share their triangles, and a group batch is shared with nothing.
`Piece::label()` is a readable name for an entity or a diagnostic.
`ashlar_bevy::drawables` handles both kinds, so a game that spawns through it needs no change to draw a merged building.

### Interiors

Walls and floors stay elements, and only openings are carved.
Carving a room out of a mass would be shorter to write, and it would make the mass's convex proxy fill the room.
The colliders of the previous section stay correct only while solids are *added*.

The library does not cull. It classifies, and the policy is the game's:

- `Element::interior()` declares a side, and a group is split by binding *and* `Side`.
  A liner solid over the inner face of a wall unions in with no seam, and its faces are their own `Interior` batch
  even when the wall and the liner wear the same plaster.
- A group's `storey` reaches every `Piece`, group and standalone alike.
- `Geometry::portal(id)` on a cutter publishes the opening.
  `MeshedBuilding::portals()` answers one `Portal` per placement, in building space:
  a rectangle at the middle of the wall's thickness, clipped to the wall, with its normal and its storey.
- `Room` is a declared box, or a prism when it has a plan `outline`, with a pose, a group and the portal ids that open onto it.
  `Building::room_at(point)` and `Room::contains` need no kernel, so a server can ask which room a player is in with `ashlar` alone.

Side is declared and not detected, and this is deliberate.
A detected answer would change whenever a later cut opened a room to the sky; a declared one does not.
The price is that it is per element, so a floor slab declared exterior is exterior on its top face as well.
Give it a thin liner over the face that is inside, which is what the walls already do.

A portal is a rectangle in this version, so an arched opening publishes its bounding rectangle.
It is measured against the core where the cutter removes material, not against the bounds of the whole solid.
A doorway through one leg of an L-shaped element is therefore a portal, at the middle of that leg.
A portal cutter cannot sit under an `Array` or a `Mirror`, because its frame would not be one rigid pose.

`just preview --scene interior` is a small house built this way.
`PageUp` and `PageDown` move the highest storey shown and `I` hides the exterior,
which is a top-down game's whole culling policy in a dozen lines.

### Footprints, roofs and generated buildings

A hand-written building fits one lot.
When the lot is an L, a wedge or a chamfered street corner, the plan, the roof and the facade each want to follow it,
and `ashlar` has builders for all three that emit ordinary parts and buildings.
Nothing here is a new recipe node; what comes out validates, meshes and cooks like anything you wrote by hand.
The modules are reached by path: `ashlar::footprint`, `ashlar::skeleton`, `ashlar::roof`, `ashlar::facade` and `ashlar::layout`.

#### A footprint

A `Footprint` is a simple polygon in `[x, z]` metres, with holes if you want a court.
It is the outer face of the exterior walls, so a roof's eaves, a facade's edges and a plan's room line are all read off it.
Construction normalises the winding, so the outer ring runs counter-clockwise and the solid is on the left of every edge.

```rust
use ashlar::{Footprint, glam::DVec2};

// Given clockwise; stored counter-clockwise, starting at the same vertex.
let plan = Footprint::new([[0.0, 0.0], [0.0, 6.0], [10.0, 6.0], [10.0, 0.0]])?;
assert_eq!(plan.outer()[1], DVec2::new(10.0, 0.0));
assert!((plan.area() - 60.0).abs() < 1e-12);

// The room line of a 0.28 m wall.
let rooms = plan.offset(0.28)?;
assert!((rooms.area() - 9.44 * 5.44).abs() < 1e-9);
# Ok::<(), ashlar::ValidationError>(())
```

A footprint refuses more than 256 vertices over all its rings, an edge under 5 cm, a corner sharper than 5 degrees or more reflex than 355,
a self-crossing, and a hole that is not strictly inside the outer ring; every refusal is at a path under `footprint.`.
`offset_edges` moves each edge by its own distance, `chamfered` cuts every corner under an angle, and `split_ring` cuts a ring by a line.

#### A roof over any footprint

`FootprintRoof` builds one `Part` from a footprint's straight skeleton: hips over convex corners, valleys over reflex ones, ridges where two eaves meet.
Each roof face is its own slab, thick across the slope, and wears `UvMode::Slope`.

```rust
use ashlar::{Footprint, roof::FootprintRoof};

let plan = Footprint::rect([0.0, 0.0], [10.0, 6.0])?;
let roof = FootprintRoof::hip("example:roof", plan, 40_f64.to_radians());
assert!((roof.ridge_height()? - 3.0 * 40_f64.to_radians().tan()).abs() < 1e-9);
let part = roof.gable(1).gable(3).build()?;
assert!(part.elements.iter().any(|e| e.id == "gable_1"));
# Ok::<(), ashlar::ValidationError>(())
```

Notice that the gable ends are edge indices.
A rectangle from `Footprint::rect` numbers its edges bottom, right, top, left, so a 10 by 6 rectangle's short ends are 1 and 3.
`FootprintRoof::gable` counts the edges of `Footprint::simplified`, which is the footprint's own numbering unless it has a collinear vertex;
`RoofSpec::Gable` counts the footprint as you gave it and renumbers for you.

`FootprintRoof::mansard(id, footprint, lower, run, upper)` puts a steep lower tier `run` metres deep under a shallow hipped cap, with a curb round the break.
A hip pitch is 5 to 75 degrees, a mansard's lower tier 45 to 80 and its upper 5 to 45.
`overhang`, `deck` and `gable_wall` set the eave overhang, the slab thickness square to the slope and the gable wall's thickness, and `slots` renames the three material slots.
A gable can only stand on a triangular hip end, and a mansard takes none.

Two things are approximations, and you should know them before you rely on a roof.
Hips and ridges are capped, not mitred: two slabs square to their own planes leave a V groove above a convex fold, and a cap sweep covers it.
And every slab collides as its convex hull, so a face beside a reflex corner collides a little above the drawn roof over the valley.
The old `Roof` is a separate builder for a `[w, d]` rectangle, and it keeps its own gaps.

`UvMode::Slope` is the reason a pantile roof reads right.
It runs U along the level and V up the slope, so courses are level on every face, the same way up on front, back and hip-end slopes, and they meet at the hips.
In a merged group it is read in the building frame, so V is height above the building's origin there and above the part's origin standalone.

#### Polygon rooms

`RoomSpec::polygon(id, points, wall_slot, floor_slot, ceiling_slot)` takes any simple polygon over 0.5 m² with sides of at least 0.2 m, where `RoomSpec::rect` takes a box.
Exterior walls meet at any corner from 60 to 300 degrees: a right angle keeps the extension a rectangular plan always had, and any other corner is mitred.
Partitions meet each other at right angles only and meet an exterior wall at 20 to 160 degrees.
A room that is not a rectangle publishes a `Room` with an `outline`, so `Room::contains` and `Building::room_at` test the prism and not its box,
and a non-convex room collides as convex floor pieces.
A room with a corner under 50 degrees gets no cornice, because a closed sweep cannot turn that sharply.
A `Cutout` must lie in a rectangular room, and so must the room under it.
The refusals are at `storeys[s].rooms[r]`, with the angle and the point in the reason.

`ashlar-bevy`'s portal culler still builds a box per room.
That errs toward drawing, so a polygon room is drawn at least as often as it should be.

#### A facade by length

A `FacadeGrammar` fits named modules to an edge length.
A row such as `corner | bay* | entrance | bay* | corner` says what stands along the edge, and tiers stack rows up the building.
It places nothing: `place` returns a `Placement` per module, and `facade::instances` turns them into instances.

```rust
use ashlar::facade::{FacadeGrammar, Module, ModuleWidth, Row, Term};

let grammar = FacadeGrammar {
    modules: vec![
        Module { id: "corner".into(), width: ModuleWidth::Stretch { min: 0.6, max: None } },
        Module { id: "bay".into(), width: ModuleWidth::Fixed(2.7) },
    ],
    rows: vec![Row {
        id: "plain".into(),
        terms: vec![
            Term::One("corner".into()),
            Term::Repeat { module: "bay".into(), min: 0, max: None },
            Term::One("corner".into()),
        ],
        symmetric: false,
    }],
    tiers: Vec::new(),
};
let slots = grammar.resolve_row("plain", 10.0)?;
// Three bays fit; the two corners share the 0.7 m left over.
assert_eq!(slots.len(), 5);
assert!((slots[0].width - 0.95).abs() < 1e-9);
# Ok::<(), ashlar::ValidationError>(())
```

Only a `Stretch` module takes up slack.
A `Fixed` module is never scaled, because a `Pose` has no scale and a kit part is fixed geometry.
A `symmetric` row grows all its repeats together, so `bay* | entrance | bay*` keeps the entrance in the middle.
The corporate kit's tower is placed this way: `corporate::facade()` is its grammar.

#### A building from a lot

`layout::generate` takes a `LotSpec`: a footprint, a storey height, the rooms each storey wants, a roof and a seed.

```rust
use ashlar::layout::{generate, seeded_spec};

let generated = generate(&seeded_spec(7))?;
assert!(!generated.building.rooms().is_empty());
# Ok::<(), ashlar::ValidationError>(())
```

It stacks one U-switchback stair core through every storey, cuts the rest of each storey into rooms,
joins them with doors along a spanning tree from the street door, takes windows from the grammar's bays,
and puts a plinth, string courses and a `FootprintRoof` over it all.
The building comes back in its principal frame, with the footprint turned so its longest edge lies along an axis,
and `GeneratedBuilding::frame` puts it back on its lot.
The same spec gives the same recipe on one machine.

Read `GeneratedBuilding::report` before you trust a layout.
It lists each room's area against what its requests asked for, every door and window, the stair links,
the windows no wall could take, the adjacencies that were not met and why a roof fell back to a hip.
Room areas follow the weights roughly, adjacencies are wishes, and about 14 per cent of a plain lot's bays get no window;
the solver promises a connected building with no faces fighting for depth, not a beautiful plan.

`generate` refuses a lot with a hole, a storey of more than 32 rooms, a storey height outside 2.9 to 4.0 m and an exterior corner outside 60 to 300 degrees,
at `lot.footprint`, `lot.storeys[{s}]`, `lot.storey_height` and `lot.street_edge`.
`seeded_spec(seed)` draws lots of six kinds (`LotFamily::ALL`), which is how the showcase and the tests share them.

#### A house you can walk into

A plain lot builds bare rooms with open doorways, which is right for a city block and wrong for a house.
Two more fields on the `LotSpec` ask for the rest.
`openings` is an `OpeningSizes`: the street door's `[width, height]`, a door between rooms and a window's `[width, height, sill]`.
`dress` is an `Option<HouseDress>`, and `None` is the plain lot.

`HouseDress` hangs a leaf on the street door and on every door between two rooms (`leaves`, with `street_leaf` and `inner_leaf` a `LeafStyle`),
and the inner leaves stand open at `inner_open` radians, except a bath's, which stays shut.
Its `window` is a `WindowDress`: glazing bars, a stool inside, curtains in living rooms, bedrooms and studies, and shutters outside.
`far_glass` gives every pane a far twin, `blind_bays` closes a bay that takes no window with shutters, `doorstep` lays a threshold stone,
and `finishes` is a `Finishes` palette: for each of walls, floors, ceilings and trims, a list of `Finish`es that name a slot, the kinds of room it goes in and a weight.
Each room draws its finishes from the lot's seed, and passes over a wall slot an earlier neighbour wears while its kind allows another.
`HouseDress::village()` and `Finishes::village()` are the village's.

`seeded_house(HouseSize, seed)` draws a lot of a village house: a `Cottage`, a `Farmhouse`, an `LHouse` or a `Corner`, with a street door on edge 0 and `HouseDress::village()`.
It binds no materials. Slots a lot leaves out take the library's, and with a dress that is `library:window-glass` for `glass` and `library:glass` for `glass_far`;
the rest of a palette's slots, the paints and plasters and floors its `Finishes` name, are yours to bind in `LotSpec::materials`.

A window that misses its bay's run slides along it, up to 0.4 m, and keeps 0.5 m from every other window of the storey.
A bay that still takes none is blind: `blind_bays` dresses it, and `LayoutReport::blind_bays` and `slid_windows` say which and by how much.
The report also gives each room's `kind`, `ring`, `floor`, `height` and `slots`, and each door's size, normal and `LeafOutcome`, which is the hinge, the room it swings into and its limits.
That is what a furnisher reads.

A wall that cannot take a piece of dress gives that piece up and the plan is tried again: a leaf moves to the other jamb, or opens 0.15 rad less at a time, and is left out below 0.3 rad;
a window loses its curtains, shutters or bars before it loses itself.
An invalid dress is refused by path, at `lot.openings.*`, `lot.dress.inner_open` and `lot.dress.finishes.{walls,floors,ceilings,trims}[k].slot` and `.weight`.

#### Furnishing the rooms

`ashlar::furnish` is what a furnishing is made of, and `ashlar::layout` is the placer.
A `Catalogue` offers `FurnitureItem`s, each a footprint box with a `Mount`: `Wall`, `Corner`, `Centre`, `OnTop(host)` or `Ceiling`, with a clearance, the room kinds it goes in, a weight and a count.
It builds a part per placement, with every element zoned to its room, so the portal culler hides furniture with its room.
Its origin is the middle of the back edge of the footprint at floor level and its front faces `+Z`.

```rust
use ashlar::layout::{furnish_rooms, generate, rooms_of, with_furniture};

let generated = generate(&spec)?;
let furnished = furnish_rooms(&rooms_of(&generated), &catalogue, "house:furniture:", spec.seed)?;
let building = with_furniture(generated.building.clone(), &furnished)?;
# Ok::<(), ashlar::ValidationError>(())
```

`rooms_of` reads the report into `FurnishRoom`s on wall faces, `furnish_rooms` places the catalogue's items room by room, and `with_furniture` adds the parts and instances and builds again.
Bind the catalogue's slots on the lot first: `with_furniture` binds nothing, and a slot nobody names is a validation error.
`parametric::furnished_house` in the showcase is these three lines with the showcase's `Household`, and `Household` is the worked catalogue: the five pieces the showcase already had and thirteen new ones, from a bed and a hearth to a candle on a chest.

The placer keeps clear the square in front of each door, the square each leaf swings through, and a 0.9 m band between every two of a room's doors.
A tall piece keeps off the floor in front of a window, and any piece taller than the sill keeps off the 0.15 m a stool and curtains take.
Required items go in first, largest first, and the rest are drawn by weight until three draws fail; a rug is laid last, under the table.
The pendant hangs over the room's `hub`, the point of its outline farthest from the walls, and every room but the stair has one.
Each room draws from its own `SplitMix64` seeded by the seed and the room's id, so a seed gives one furnishing.
A room that cannot take a required item lists it in `FurnishedRoom::missing` and the furnishing still succeeds, so check it.
In the village, 30 of 1,382 rooms lack a piece, every one a bed.

A catalogue's elements should not be standalone, so each placement joins its storey's union and its batches split by slot, side and zone; `Household` clears the flag for that reason.
Standalone, each piece would be a draw of its own.
`lamp_point(room)` is where the pendant's origin hangs, `LAMP_DROP` under the ceiling, for a game that wants a light there.

### Levels of detail

A coarser level is the recipe simplified by a `LodPolicy`, which drops what is thinner than the level's `min_feature`.
Thin is the middle of a solid's three extents, so a long sill twenty centimetres deep is thin from across a street.
Three element settings change what a level keeps:

```rust
Element::new("neon", neon_line(), "neon").far()                 // every level
Element::new("quoins", quoin_line(), "stone").lod_size(1.0)     // through level 1 of the ladder
Element::new("canopy", canopy(), "canvas").lod_size(0.0)        // level 0 only
```

Observe that `lod_size` names a size, not a level.
A level whose feature size is at most that size keeps the element whole, every member and every hole, as it keeps a far one;
a coarser level leaves it out.
With `LodPolicy::ladder()`, whose levels drop under 35 cm and under 1.5 m, `lod_size(1.0)` lasts through level 1.
The size is finite and zero or more, and an element takes either `far` or a size, never both.

A wall kept for the distance must not stand open where its window has gone,
so an opening in a far or sized element, a cutter that carries a portal, closes at the level that drops its fill.
`Floorplan` relies on this: its exterior wall pieces and slab aprons are far,
and a window's frame and pane are judged at the opening's own size, so pane, frame and hole go at one level.
Partitions are not far, so a coarse level judges them by their own size.
A door, and a window with no pane, close by their own size,
so from level 1 they would stand open onto the interior that level dropped.
`Floorplan` fills each one in an exterior wall with a shut leaf, `shut_<n>`, from level 1 until the opening closes;
the next section shows how.

Occlusion is baked per level.
Levels cook nearest first, and a mesh a nearer level already cooked keeps that level's record;
a mesh new at a level is baked against what that level draws, so a far level carries no shadow of a tower it dropped.
The cost is that a mesh two levels share keeps the nearer level's shading, the near level's contact shadow included.

Props follow the level too.
`MeshedBuilding::with_props_at(placed, distance)` appends each prop at the level `Prop::level_at` gives for that distance,
`with_props_seen_from(placed, eye)` at the level of each prop's own distance from `eye`,
and `BakedBuilding::with_props` gives every building level the prop level drawn where that level starts.
`from_props` and `with_props` are the same calls at 0 m.

### Stand-ins

The rules above end an element.
A far tower needs the opposite: its forty storeys are some three hundred pieces at level 2,
and one shell placed once would draw the same silhouette in a handful.
A `StandIn` starts an element or a placement at a feature size,
in place of what it replaces:

```rust
Element::new("block", block(), "wall")
    .stand_in(StandIn::from_size(1.0).replacing(["wall", "sill"]))
    .far()
```

Notice how the two ranges meet at one number.
A level whose `min_feature` is larger than `from` draws the block and not the wall or the sill;
a level whose feature size is at most `from` draws those and not the block.
No level draws both, and every level draws one.
With the default ladder, `from_size(1.0)` lies between level 1's 0.35 m and level 2's 1.5 m, so the block is level 2's alone.

`Element::stand_in` replaces elements of its own part,
and `Instance::stand_in` replaces instances of its own building.
A level that simplifies nothing never draws a stand-in,
and collision proxies and portals come from that full level, so a stand-in carries neither.
Validation refuses a stand-in that would leave a level empty:
one that replaces anything must last, being far and exterior,
or, on an instance, placing a part with a far exterior element that starts no later than it does.
Levels are stored per part, so every placement of a part a stand-in replaces must be replaced at the same size.

`Geometry::facets(quads)` is the stand-in's companion: flat one-sided quads, two triangles each,
for the faces of a far shell.
Each quad is planar and convex, and a facet is never cut, joined or used as a collision proxy.
A facet is flat in the open where the facade it stands for was reveals and fins,
so the occlusion rays would find it lit by the whole sky.
`Element::occlusion(Occlusion::new(ambient, sky))` multiplies what the cooked writer's rays find by fixed factors,
so the stand-in bakes about as dark as the storeys while a neighbouring tower still shades it.
In a merged building, facets and occlusion factors are only accepted on a `standalone` element,
since a group's union keeps no element's surface apart.

A far tower has hundreds of windows, and a facet for each was most of the bytes of a city.
So the showcase's towers draw their windows with a material instead.
Each straight run of a tier is one facet wearing `library:far-facade` for its family of storeys,
four bays by four storeys a repeat, with the run's UVs stretched so a repeat's bay lands on each of the run's own bays.
The material's `WindowLights` picks each window's glazing by a hash of its row and column,
and the tower's lit storeys ask `WindowLights::glazing` for the same row and column,
so a tower lights the same offices at every level; where its UVs start is which rows it draws.
The city hands each tower rows no other tower has, so no two light the same offices.

A flat face shows every window whole, where the storeys hide a strip of glass behind each jamb, fin and blade.
`WindowLights::depth`, `fins` and `blade` say how deep the glass stands and what stands beside it,
and the shader hides the same strip at the angle it is seen from.
Each family's `emissive` is set so a lit far window gives the light of the pane it stands for, measured on the bakes.

Corners, parapets, roofs and the crown wear the same material read at one point of plain wall,
and a topper's steel reads it at a steel swatch the facade keeps in one window of its repeat,
so a tower at level 2 is one piece for each family of its tiers, one for its neon and one for its shop,
and one more for a topper that lights up.
`examples/showcase/src/city/far.rs` and `standin.rs` are the worked example,
and `tests/city.rs` cooks the kit and holds every lit pane to the far window behind it.

`StandIn::casting_shadow()` says that an instance stand-in's shadow is the shadow of what it replaces.
A renderer may then cast the shell alone at every distance and let the storeys cast nothing;
`ashlar-bevy` does so when `AshlarPlugin::stand_in_shadows` names a render layer (see the integration guide).
Leave it off where the shadow differs, as under a fire escape whose landings a player stands beneath.

A stand-in that replaces nothing only starts late.
`Floorplan` uses that for its shut leaves: `StandIn::from_size(0.0)` with `lod_size` at the opening's size,
so the leaf is drawn from level 1, where the interior goes, until the opening closes.
The leaf starts by feature size, which matches the default ladder.
With a ladder of your own, give a feature size above zero to exactly the levels that drop the interior.

### Collated parts

A city storey placed a thousand times is a dozen elements each time, and each is a piece the renderer pays for.
`PartBuilder::collated()` cooks each placement of the part as one piece per material slot, cut, side and zone:

```rust
let storey = Part::builder("kit:storey")
    .element(Element::new("slab", slab(), "concrete"))
    .element(Element::new("wall", wall(), "concrete"))
    .element(Element::new("pane", pane(), "glass").standalone())
    .collated()
    .build()?;
```

The slab and the wall become one piece, `collated:concrete`, while the pane stays its own piece under its own id,
because glazing and lamps are what a game swaps.
A collated piece's id is `collated:<slot>[:cut][:interior][:<n>][:room=<id>]`,
and `CookedElement::members` names the elements it draws.
Each member's occlusion is baked as it would be alone, and every placement still shares its part's meshes,
so the file grows only where two elements used to share one mesh record
or a coarser level drops one member of a slot.
Validation refuses an element id starting `collated:` and a slot holding `:` in a collated part, since either would make two ids equal.

Collating applies to the cooked file alone; the meshed building, colliders, portals and shadows are unchanged.
It is not `LodPolicy::cell`, which copies a level into building space and gives up instancing.
The showcase's metropolis, collated, cooks to 31,816 pieces at level 0 against 70,593 uncollated.

### Doors, gates, sails and banners

A door that only ever stands one way is a door a player cannot open.
A part declares *joints*, frames its elements move with, and an element names the one it is on:

```rust
let door = Part::builder("kit:door")
    .element(Element::new("frame", wall_with_doorway(), "plaster"))
    .element(
        Element::new("leaf", leaf(), "oak")
            .collision(Collision::Bounds)
            .on_joint("leaf"),
    )
    .joint(
        Joint::hinge("leaf", Pose::at([1.0, 0.0, 0.1]), Axis::Y, [0.0, 1.6])
            .starting_at(1.2)
            .closing("door"),
    )
    .build()?;
```

Notice that the leaf is authored shut.
Position zero is the geometry as written, the limits must hold zero,
and `starting_at` says where a spawned building stands the joint, here open by 1.2 rad.
`closing("door")` names the portal the leaf shuts while it stands at zero;
the cook resolves the id to the nearest placed portal within 2 m of the pivot
and refuses the bake when there is none, which is how a misspelled id surfaces.
The portal culler never hides a closing joint's elements, whatever room they are in,
since a shut door is what fills its doorway.

The four kinds are `Joint::hinge`, `slider` (along an axis, between two offsets in metres),
`rotor` (turning without limit at a speed, as a windmill's sails do) and `swing`.
A swing hangs from its frame's +X, the rod, with -Y down,
and the vertex shader turns it about the rod in the wind; nothing on the CPU moves it.
So a banner's rod runs straight out of the wall and the cloth swings along it,
while a rod laid along the wall would swing the cloth into it.
`.flexing()` bends the swing from the rod instead of turning it whole,
and a swing's elements carry no collider, because nothing knows where it is drawn.

`on_joint` makes the element standalone, so no merge group, collated piece or cell level takes it in.
Every placement of the part is its own door at run time, `"<instance>/<joint>"`.
A jointed element's proxy moves with its joint,
so `MeshedBuilding::colliders()` leaves it out and a walkability check through it sees the door open.
A `Floorplan` door draws its own shut stand-in leaf from level 1,
so a jointed leaf in a plan door wants `.lod_size(0.0)` to keep the two from drawing together.
A joint on an instance, a joint on a joint, and props or sockets that follow one do not exist.

#### Leaves and dress on a plan

A `Floorplan` hangs that door for you.
`DoorSpec::with_leaf(DoorLeaf)` puts a leaf in a doorway: boarded or panelled, hinged on the `Hinge::Auto` jamb, which is the one nearer the corner of the room it swings into, or on the left or right,
shut at position zero and opening to a limit of up to 1.75 rad.

```rust
use ashlar::{DoorLeaf, DoorSpec, Hinge};
let door = DoorSpec::new("front", [1.5, 0.0])
    .size(0.9, 2.1)
    .with_leaf(DoorLeaf::panelled().hinged(Hinge::Left).standing_open(1.2));
```

The leaf is the element `leaf_{idx}` of the wall part in the plan's door slot, with its ironmongery `leaf_iron_{idx}` in the metal slot, both on the hinge named by the door's id.
That hinge closes the doorway's portal, and the leaf is level 0 only.
Every slot a plan names must be bound, so a plan with leaves binds `metal`, and the door slot defaults to the trim slot.
The open limit is refused at `storeys[{s}].doors[{id}].leaf.open` when the leaf would meet a wall that stands across the face beside its hinge,
so a door near a corner takes a smaller limit or the other jamb; `.leaf.into` and `.leaf.initial` are checked the same way.

`WindowSpec::dressed(WindowDress)` dresses a window.
`bars` is `[across, up]` panes, `stool` a board inside under the opening, `curtains` two panels and a rod over the jambs, and `shutters` two board leaves standing open against the facade on an exterior wall.
Bars are part of the frame's union and a union keeps its members whole to the opening's size, so a barred frame is level 0 only and a plain frame stands in from level 1.
With `Floorplan::far_glass_slot` a glazed window's clear pane is level 0 only and a far twin in that slot stands in from level 1 until the opening closes.
Curtains need 0.13 m of wall beside each jamb and a top at least 0.05 m under the clear height, shutters need half the window's width and 0.06 m of facade, and neighbours need room for both;
each is refused at `storeys[{s}].windows[{id}].dress.curtains` or `.shutters`, or `.bars`.
A room's own trim comes from `RoomSpec::with_trim`, which dresses its baseboard, cornice, door casings and stools in one slot.
`Floorplan::{door_slot, shutter_slot, curtain_slot, metal_slot, far_glass_slot}` name the rest.
A plan that asks for none of this builds the recipe it built before.

### Breakable elements

A crate or a wall section that breaks is fractured when the building bakes, not when it is hit:

```rust
let crate_part = Part::builder("yard:crate")
    .element(
        Element::new("body", crate_shell(), "crate")
            .collision(Collision::Bounds)
            .fracture(Fracture::new(11, 8, "splinters")),
    )
    .build()?;
```

The content step draws up to eight seeded Voronoi cells over the element's bounds
and meshes each shard as the element less the half-spaces outside its cell.
The faces the break exposes are those half-spaces' cutter faces, so they wear `splinters`,
which needs a binding like any other slot,
and a window already cut in the element keeps its own slot.
Each shard is cooked with its convex hull, its volume and its centroid.
The intact element keeps its static proxy until it breaks.
A fracturable element is standalone and is never also on a joint;
`Shape::Facets`, which has no inside, cannot break.
`ashlar-bevy` swaps the intact pieces for the shards at run time without computing any geometry,
as [the Bevy adapter guide](bevy-adapter.md) describes.

### Sweeps, lofts, intersections and deformers

Mouldings, handrails, vault ribs, hulls and chains are not boxes,
and building them from boxes shows at every joint.
So a `Geometry` can also be a cross-section swept along a path,
a series of cross-sections skinned into one solid, or a solid bent into shape:

```rust
use ashlar::{Geometry, Profile2D, Spine3D};

let rail = Geometry::sweep_curve(
    Profile2D::rounded_rect([0.06, 0.04], 0.01, 3),
    Spine3D::Arc3Pt {
        start: [0.0, 0.9, 0.0],
        mid: [1.0, 1.1, 0.6],
        end: [2.0, 0.9, 0.0],
        segments: 16,
    },
);
```

The cross-section is a `Profile2D`.
Its constructors are `rect`, `centered_rect`, `rounded_rect`, `circle`, `ellipse`, `regular_polygon`,
`star`, `fluted_circle` and `arch` (in the `ArchStyle`s `Round`, `Pointed` and `Ogee`),
and `polygon`, `corners` and `path` for an outline of our own,
with per-corner chamfers and fillets (`Corner2D`) and line, arc and Bézier segments (`Segment2D`).
`offset_by` grows or shrinks an outline, `hollow` makes it a wall, and `with_hole` cuts one in.
An offset that would turn the outline inside out is refused rather than flipped back.

The path is a `Spine3D`: `Polyline`, `Arc3Pt`, `Catenary`, `QuadBezier`, `CubicBezier` or `Helix`.
`Geometry::sweep` and `sweep_closed` take plain points for both,
`sweep_tapered` adds an end scale and a twist,
and `sweep_curve` and `sweep_curve_closed` take a `Profile2D` and a `Spine3D`.
The section is carried along the path by discrete parallel transport, so it does not roll on a bend,
and a closed loop that does not lie in a plane is corrected so its two ends meet.
`Geometry::sweep_section(section, run)` takes the outline in part space instead,
on a plane square to `run`, and sweeps it from where it lies.
A timber member is drawn that way, as a section at its foot and a run to its head,
and with `UvMode::Intrinsic` its U is metres along the member, which is where wood grain runs.

`Geometry::loft` and `loft_closed` skin a list of `LoftStation`s,
each a profile on a pose (`LoftStation::at_y` and `at_z` for the common cases).
Stations with different vertex counts keep every station's corners, so a square plinth stays square under a round shaft.

Validation refuses what would mesh into a wrong solid, by path:
a pointed arch lower than half its width, a sweep turning more than about 133 degrees at one point,
a sweep or loft that folds through a neighbouring station's plane or tangles halfway between two,
a closed sweep that tapers or twists by less than whole turns,
and a loft whose merged ring passes 1024 vertices.
These checks are local.
Two distant parts of one sweep, such as overlapping turns of a tight helix, are not compared, so they can still pass through each other.

`Geometry::chain_along` threads links along a spine and needs `link_width` over four wire radii,
or the wire would bend tighter than itself.
`CapBevel` chamfers or fillets the cap edges of a cylinder or an extrusion (`Geometry::with_cap_bevel`),
and refuses an outline corner that turns more than about 133 degrees.
It is not available on sweeps.

`Geometry::intersect` (`Shape::Intersection`) keeps what two solids share, which is how a groin vault is two barrels.
It is the kernel's boolean, in floating point: the result is always a closed manifold, but it is not exact arithmetic.

`tapered`, `twisted`, `bent` and `sculpt_wobble` wrap a solid in a `Shape::Deform`, as `deform` does with any `Deformer`.
The kernel first splits every edge longer than `max_edge` (uniformly, with no regard for curvature), then warps each vertex,
so the result stays closed.
A `max_edge` of `0.0` warps the solid's own vertices.
A refinement that would certainly pass the mesher's triangle budget is refused at `<path>.max_edge` before it runs.
`Bend` folds a solid that reaches past its radius, and `SculptWobble` keeps `amplitude * frequency` at or under 0.22,
which keeps it from folding in practice but is not a proof.

A sweep or loft keeps its own UVs with `UvMode::Intrinsic`:
arc length in metres along U, and the profile's perimeter normalised to 0 to 1 along V,
so a trim band can take V whole and texel density across the profile depends on its perimeter.
Open end caps get metres across the section in U and its normalised height in V.
The UVs are the same whether the sweep is meshed alone, cut or merged,
except on the triangles the kernel lays round a cutter's face.
A revolve's U is each vertex's angle times its own radius.
`UvMode::TrimBand` maps those UVs into one horizontal band of a trim sheet,
a triangle at a time, so a triangle across the perimeter seam keeps its strip;
`TriangleMesh::project_uvs` with it unwelds the mesh.
A deformer keeps the UVs of the solid before it was warped.

`MeshedBuilding::pick_ray` traces a building-space ray to the triangle it hits and answers a `PickHit`:
the recipe instance, part, element and slot behind it, or the merged group and batch, and its `FaceOrigin`.
It tests every triangle, so it is for picking, not for per-frame queries on a large building.
`ashlar_manifold::CachedMesher` keeps every geometry it has meshed, keyed by `Geometry::content_hash`,
so meshing an unchanged geometry again is a lookup.

### Sculpted solids

Masonry is boxes, extrusions and cuts; a gargoyle is not.
`Geometry::sdf(field, edge)` describes a solid as a signed distance field, and the kernel meshes its zero set into a closed solid.
After that it is a primitive like the others: it can be cut, used as a cutter, unioned into a merge group, arrayed and mirrored.
[ADR 0011](../adr/0011-sculpted-solids-and-surface-grown-ivy.md) has the reasoning.

`ashlar::sdf::Sdf` is the field, and a field is a tree.
The primitives are `sphere`, `ellipsoid`, `capsule`, `round_cone` and `round_box`.
`smooth_union`, `smooth_intersect` and `minus` join them over a `blend` width in metres, where `0.0` is the hard join.
`posed` places a field by a rigid `Pose`, `folded(axis, offset)` mirrors it across a plane, and `displaced(amplitude, wavelength, octaves, seed)` roughens it with value noise.
The value is negative inside, positive outside, in metres and in the geometry's own frame.

```rust
use ashlar::{Axis, Geometry, Sdf};
// A horned head: a ball, and one horn folded across X into a pair.
let head = Sdf::smooth_union(
    [
        Sdf::sphere([0.0, 0.0, 0.0], 0.1),
        Sdf::round_cone([0.05, 0.07, 0.0], [0.1, 0.18, -0.04], 0.025, 0.012)
            .folded(Axis::X, 0.0),
    ],
    0.03,
);
assert!(head.eval([0.0, 0.0, 0.0].into()) < 0.0);
Geometry::sdf(head, 0.01).check()?;
# Ok::<(), ashlar::ValidationError>(())
```

Notice that the horn is authored on the positive side of X only.
A fold evaluates the field at the point reflected onto the positive side, so what it draws is that half and its mirror image.
`showcase::carving::gargoyle_field` is the worked field, and `showcase::carving::gargoyle` wraps it in an element,
bored by a cylinder and mapped with `UvMode::Triplanar`.

#### Choosing an edge

`edge` is the spacing of the kernel's sampling lattice, from 4 mm to 0.5 m.
It bounds the longest triangle edge, and the mean edge is well under it,
so the triangle count of a sculpt with a surface of area `A` is about `5.3 * A / edge²`.
That factor was measured on a 1.15 m² gargoyle: 18,740 triangles at 0.018 m, 10,714 at 0.024 m and 6,514 at 0.030 m.
Start from the budget and solve for the edge: `edge = sqrt(5.3 * A / triangles)`.
Validation refuses an `edge` whose lattice over the field's box would pass eight million samples, at `<path>.edge`.

The kernel samples a box a little larger than the field's own, its bounds grown by two edges.
`Geometry::bounds` of a sculpt answers that box, so the thin rule judges a sculpt four edges larger than the field.

#### What validation refuses

A field is checked by path before any kernel runs, under `<path>.field` and then at the node.
A radius, half extent or rounding outside 2 mm to 100 m, a blend over 2 m, a union or intersection of fewer than two members,
a subtraction with no cutter, a round cone whose ends differ in radius by more than their distance apart,
a displacement whose `amplitude` is over a quarter of its `wavelength` or whose `octaves` are outside 1 to 6,
more than 256 nodes, more than 32 levels, and any node whose bounds hold no point where it is negative.
A field that is empty everywhere but whose bounds look fine, a sphere less a larger sphere, passes validation,
and the mesher refuses it at the geometry's path with "no inside".

A sculpt is a primitive, so a `minus` inside the field is part of the field and is not a cutter.
Cutters are the ones in a `Shape::Difference` around the sculpt, and they are numbered as before.

#### What the ladder does

A sculpt coarsens by recipe, like every other shape.
At each level the edge grows by the level's segment scale, so the default ladder meshes level 1 at twice the edge and level 2 at four times,
a quarter and a sixteenth of the triangles.
A displacement whose `4 * amplitude` is under the level's feature size is dropped,
and so is any union member or cutter whose middle extent is under it.
A sculpt made of small members, such as a head, a horn and a paw, loses them all at the first level with a feature size over its parts.
Give the element `Element::lod_size(metres)`: it then keeps every member and coarsens only the edge, until the level's feature size passes that size.
The gargoyle takes `lod_size(0.6)`, so it is whole at level 1 and gone at level 2.

#### What a sculpt approximates

- A field is a bound on the distance and not the distance.
  Ellipsoids, blends and displacements answer under the true distance, and a displaced field is not a distance bound at all.
  The mesher needs only the zero set, so only the field's bounds and the lattice's vertex tolerance depend on the number.
- A sculpt has no UVs of its own.
  It takes its element's `UvMode`, and `Triplanar` is the one to use.
  A texture with a direction shows a seam where the dominant axis changes, which `library:dressed-stone` hides because it has no joints.
- Shading normals are the extracted mesh's and not the field's gradient.
- The same field gives the same triangles on one machine, and across machines it is not promised.
- At some edges the level set keeps two vertices at one position where two thin sheets of a field touch.
  Every edge of the mesh is still used once each way, but a shading normal at that point averages two fans.
  It was seen on the gargoyle at 0.024, 0.030 and 0.072 m, where its wings meet its body, and not at 0.018 m.

### Grids, cloth and cushions

A blanket over a bed, a pillow and a page are soft, and none of the solids above makes them.
A sweep has no sag, and a signed distance field meshes a pillow at one edge length everywhere, with triangles that do not follow its seam.
`Shape::Grid` is a closed solid made from a grid of points, and two generators in `ashlar-cloth` write one.

A grid is `rows * columns` points, row-major, and a `GridBack` that closes it:

```rust
use ashlar::{Geometry, GridBack};

// A 3 by 3 sheet, 2 mm thick, its front facing +Y.
let points = (0..3)
    .flat_map(|row| (0..3).map(move |column| [0.1 * column as f64, 0.0, 0.1 * row as f64]))
    .collect();
let sheet = Geometry::grid(points, 3, GridBack::Thickness(0.002));
```

`GridBack::Thickness(metres)` pushes the sheet back along its vertex normals and closes it with a rim: a cloth, a page, a cover.
`GridBack::Surface(points)` closes it with a second grid of the same shape whose border points equal the front's: a pillow, a mattress.
The front faces the way `(p[r+1][c] - p[r][c]) x (p[r][c+1] - p[r][c])` points, so columns along `+X` and rows along `+Z` face `+Y`.
Each cell is split along its shorter diagonal, so a fold's ridge follows the cloth, and a cell at a grid corner is split through the corner.

A grid's UVs are rest-space metres: given with `with_grid_uvs`, or the polyline lengths of its first row and column.
The back takes the front's, and the rim the border's arc length and the thickness.
They survive a union or a cut, as a sweep's do, so a blanket's weave runs straight along the blanket however it falls.
A coarser level keeps every `round(1 / segment_scale)`th row and column, the borders always and at least three a side, so a level change does not move a fold.

Validation refuses, by path, fewer than two columns (three with a `Surface` back), a point count that is not whole rows,
more than `ashlar::grid::MAX_GRID_POINTS` (40,000), a cell edge under 0.1 mm, a thickness outside 0.5 mm to 0.1 m,
UVs of the wrong length, and a `Surface` back whose border does not meet the front's within 1e-9 m.
A sheet thickened through itself, where a fold is tighter than its thickness, is refused by `ashlar-manifold`
with "the grid's front and back cross; drape it with more bend stiffness or a larger fold gap".
`ashlar::grid::crossing_triangles` finds it before the kernel does, on `ashlar::grid::tessellate`'s mesh.

`Geometry::rounded_box(size, radius, segments)` is the other new builder: a box from the origin to `size` with every edge rounded,
an extrusion of a rounded rectangle with filleted caps, for anything a hand would touch.
Its caps' fillet is 0.9 of the radius, because at the full radius the fillet pinched each plan corner to a point.

#### Draping cloth

`ashlar_cloth::drape(&ClothSpec)` lays a flat sheet in the air and lets it fall, once, when the content step cooks:

```rust
use ashlar::Pose;
use ashlar_cloth::{ClothSpec, Collider, drape};

// A 60 cm cloth dropped on a 40 cm box with rounded edges.
let cloth = drape(&ClothSpec {
    size: [0.6, 0.6],
    start: Pose::at([-0.3, 0.45, -0.3]),
    colliders: vec![Collider::RoundBox {
        pose: Pose::at([0.0, 0.2, 0.0]),
        half: [0.2, 0.2, 0.2],
        rounding: 0.02,
    }],
    steps: 60,
    ..ClothSpec::default()
})?;
let geometry = cloth.geometry();
```

The sheet starts flat in its own XZ plane at `start`, falls under gravity in steps of 1/120 s, and comes back as a `Draped`:
the front surface as a grid, its rest UVs, and a `DrapeReport` of how deep it went into a collider, how far it stretched, how close two layers came and how fast it was still moving.
`geometry()` is the thickened `Shape::Grid`.

It falls on a `RoundBox`, a `Capsule`, a `Plane` or any `Sdf` as a `Field`, which is the slowest.
`Pin::Edge` holds a run of an edge along a segment, and a segment shorter than the run gathers it into pleats, as a curtain on a rail;
`Pin::Point` holds one point.
A `Fold` turns part of the flat sheet over before it falls, for a turned-down blanket.
`bend` is how easily it folds (1e-3 linen, 4e-3 wool), `friction` how much a contact slows it, and a `Rumple` gives the flat sheet seeded bumps before it falls.

The solver is position-based dynamics with XPBD compliance: a distance constraint along each grid edge, across both diagonals of each cell, and between particles two apart, which is what bends.
Three rules keep a folded sheet from crossing itself when it is thickened.
The two layers of a fold keep two thicknesses apart, particle to the other layer's nearest triangle;
particles two apart never come closer than `max(2 x thickness, 0.3 x spacing)`, so a crease rounds over about one cell;
and every free particle stays within its rest distance of the nearest pin, so a hung sheet does not sag past its length.
A drape that ends deeper than a quarter of its thickness in a collider, or with an edge stretched past 1.15, is refused at `cloth`.

The loop is `+ - * / sqrt` in `f64`, in one fixed order, with no threads, and a test reads its source to keep it so.
The same spec gives the same bytes on one machine, and across machines it is not promised.
A 1.6 by 2.2 m blanket at 5 cm, 1,485 particles over 240 steps of 12 passes, takes 0.35 to 0.42 s in release.
`ashlar-cloth` is built at `opt-level = 3` in the dev profile too, so a debug test that drapes is not thirty times slower.

What a drape does not do: a sheet that folds onto itself with no `Fold` keeps apart only by its crease rule, so a heaped blanket is out of reach;
and a sheet that has not settled when its steps run out stays where it stopped. The reference bed does not clamp the result: it measures the cloth as made against the mattress and rails, allows a hem pressed back by at most 1 cm, and refuses a drape that fails so that the next, calmer setting is tried.

#### Cushions

`ashlar_cloth::cushion(&CushionSpec)` is closed form, with nothing simulated:
a rounded plan, a crown from the seam to the middle, the bottom its mirror, `pinch` bowing the edges in so the corners stand out as ears,
`dents` and button `tufts` pulled into the top, seeded wrinkles along the seam, and a `slump` that bends the whole shell, for a pillow against a headboard.
`edge` is the height at the seam: 0 is a knife-edge pillow, near `height` a boxed mattress, and `fullness` runs from a lens at 0 to a slab with rounded sides at 1.
It returns the shell as a grid with a `Surface` back, its plan centred on the origin and its bottom at `y = 0`, and the closed seam path, so piping is a closed sweep along it.
The grid is fine at the seam and up to four times coarser over the crown, with a line through every tuft and dent.
`CushionSpec::default()` is a 60 by 40 by 14 cm pillow at 2 cm, 672 triangles; a tufted 1.4 by 1.95 m mattress at 4 cm is 1,760.

## PBR materials and exposed cuts

`MaterialLibrary` is a serializable map from opaque material keys to
`MaterialDefinition`. It is separate from the recipe and contains no building
style enum. Every definition carries the constants:

- sRGB base color multiplier.
- Roughness and metallic multipliers in 0..=1.
- Linear HDR emissive color; emission is visible but does not illuminate neighbours.
- Physical texture repeat size in metres and UV offset in repeats.
- An optional `tile_scale`, saying that the repeat above is deliberately a
  multiple of the graph's own authored size rather than a `tile_metres` typo —
  see "Whole repeats across a stacked or arrayed module" below.
- For a surface with holes in it, such as a leaf card: `alpha: Mask(cutoff:
  0.5)` cuts it out where the base colour's alpha is under the cutoff,
  `double_sided: true` draws and lights both faces, and `diffuse_transmission`
  in `0..=1` lets light through from behind. All three default to a solid,
  one-sided wall and are left out of the file when they do; the material guide
  has the details under "Cut-outs".

Where the varying detail comes from is one `surface` field, a `Surface` enum:

```ron
"game:signal": (base_color: (0.55, 0.24, 0.045), roughness: 0.55, surface: Plain),
"library:formed-concrete": (
    tile_metres: (2.0, 2.0),
    surface: Graph((graph: "library:formed-concrete", params: {"seams": Float(1.0)}, resolution: 512)),
),
"game:concrete-files": (
    tile_metres: (2.0, 2.0),
    surface: Files(
        base_color: Some("materials/library/formed-concrete/base.ktx2"),
        normal: Some("materials/library/formed-concrete/normal.ktx2"),
        orm: Some("materials/library/formed-concrete/orm.ktx2"),
        height: Some("materials/library/formed-concrete/height.ktx2"),
        baked_from: Some((graph: "library:formed-concrete", params: {}, resolution: 512)),
    ),
),
```

- `Plain` is constants only: glass, lights and trim.
- `Files` names files on disk. `base_color` is sRGB and multiplies the
  `base_color` constant; `normal` is a linear tangent-space map, read in the
  bake's convention when `baked_from` is present and as OpenGL +Y when it is
  not, so a painted map leaves `baked_from` out and an exported one keeps it; `orm` is
  linear packed R=occlusion, G=roughness, B=metallic; `height` is a linear
  relief field; and `emissive` is linear HDR that multiplies the `emissive`
  constant, which defaults to zero, so a material naming an emissive map raises
  that constant too or it glows not at all. Any of the five may be omitted.
  `baked_from` records the bake a content step ran to write them, so the step
  can be re-run. A map is a PNG or a KTX2, and a baked one should be a KTX2:
  the container carries the whole mip chain, where a PNG carries level 0 and
  Bevy builds no chain for an image it loaded, so a PNG set is one the hardware
  point samples as soon as the wall is far away. KTX2 is also the only one of
  the two that can hold the sixteen-bit height plane at all. The export writes
  zstd-supercompressed KTX2, and `ashlar-bevy` enables Bevy's pure-Rust decoder
  for it, so a game needs no C library to read one.
- `Graph((graph: "library:formed-concrete", params: {...}, resolution: 512))`
  names a material graph to bake into images when the material is registered.
  It is what every definition of the default library is, and it is for
  authoring: the preview and the tool features bake it, and a game with
  `ashlar-bevy`'s default features refuses it. A content step exports these
  definitions as `Files` files; see [the integration guide](integration.md).
- `Shader(graph: "showcase:concrete-wet", params: {...})` names a graph to
  compile, for parameters that move per frame and for the things no image can
  hold at all — the clock, the fragment's world position, its normal. The
  showcase's two worked examples are `showcase:light`, over a graph whose emissive is a sine of
  `Time`, and `showcase:concrete-wet`, which *instances* the graph the walls are
  baked from and gates a live `wetness` by the fragment's own world normal and height,
  so the same material is wet on a coping and dry on the wall under it. A bake
  refuses a world-space input rather than folding it to zero, which is why that
  is a second graph over the first rather than one more parameter on it.

A surface refuses a field it does not know, so a misspelled map key is a parse
error naming the field rather than a surface that silently loses every map it
meant to name. `Graph` doubles its parentheses because it wraps the same `Bake`
a `Files` surface records under `baked_from`.

The last two are the [procedural material](materials.md)
path. `ashlar_bevy::read_library_with_graphs` takes a `MaterialGraphLibrary` beside the
material library — `ashlar_bevy::read_graphs` reads one from RON — and
`check_library_with_graphs` does the same for a library already in memory, such as
`ashlar_material::stdlib::materials()` merged with a game's own. Both preflight every
`Graph` and `Shader` surface by validating and lowering its graph, so an unknown
graph key, a parameter the graph does not declare, a cycle or a node the backend
cannot lower is a startup error naming the material and the path inside the
graph; a `Shader` surface is partitioned and printed as WGSL on top of that, so
a live set the backend cannot honour or a graph that binds more than eight
textures is refused there too. A `Shader` surface is then compiled by
`ashlar_bevy::shader::create_shader_material` into a `ProceduralMaterial`, which is a
`StandardMaterial` with a generated fragment over it; add
`ashlar_bevy::shader::ProceduralMaterialPlugin` to an app that may draw one. A
`Graph` one is baked into images when the material is created, by
`ashlar_bevy::runtime_bake::create_graph_material`, which takes the graph library, a
`BakeCache` and `Assets<Image>` beside what `create_material` takes; the images are the
bytes, formats and mip chain the KTX2 of that same `Bake` would carry, and two
definitions naming one `Bake` share one texture set, so a per-building seed
costs a set in memory and no file on disk. Plain `create_material` has nothing to bake
with and hands a graph surface back as its constants. A bake resolution must be
a power of two in 256..=4096, and parameter values must be finite; both are
rejected by path.
`baked_from` on a `Files` surface is provenance rather than a dependency, so
it is not lowered: the files it names are already on disk and are what load.

The renderer applies repeat sampling and validates color-space use. A single
image key cannot be reused as both sRGB color and linear data, and a `height`
map is preflighted but not uploaded — a runtime bake keeps its height plane on
the cache entry and binds it to no slot either, for the same reason. Bevy 0.19 does have a relief slot,
`StandardMaterial::depth_map`, but it reads black as the top surface where these
height fields read white as the top, and filling it also means choosing a
parallax depth in the mesh's own units that a 0..=1 field does not carry; both
wait for the bake.

Texture generation is not part of the core, and nothing baked is committed.
The source of every material is its Rust graph: the default library in
`crates/ashlar-material/src/stdlib/`, and the showcase's four compiled surfaces
in `examples/showcase/src/materials.rs`. A game that wants files rather than a
bake at registration runs the content step, `ashlar_material::export`, over its
definitions; it answers the texture sets, the strand sets and a library whose
surfaces name those files with `baked_from` beside them. The showcase's writer
is `examples/showcase/examples/export-materials.rs`:

```sh
just materials                  # every material, into the ignored assets/materials/
just materials 2048 brick png   # one, at 2048, with level-0 PNGs to look at
```

Glass is opaque reflective glazing; transparency, transmission and decal
blending are not implemented in this first contract.

```rust
let panel = Element::new(
    "body",
    Geometry::chamfered_cuboid([4.0, 4.8, 0.8], 0.03)
        .subtract(Geometry::cuboid([2.0, 2.0, 1.0])
            .placed(Pose::at([1.0, 1.5, -0.1]))),
    "painted",
).cut_material("exposed");
```

Bind both slots through recipe defaults or instance overrides. Manifold surface
provenance identifies faces introduced by cutters, including nested expressions;
this is not a position-based guess. The output retains one cut flag per triangle.
`mesh_building` yields one batch per resolved slot, keyed by
`MeshKey::Element { part, element, slot }`, as "A cutter may wear its own reveal" above
describes. Without a cut slot, all faces share the original element slot.

A second slot is not the only way. A material graph can read the flag itself
through its `CutFlag` node — `ashlar-bevy` uploads it as a per-vertex attribute,
and `TriangleMesh::weld` splits the vertices either side of a cut so the value a
fragment reads is exactly one or exactly zero — and darken or roughen the faces
a cutter made without a second element, a second mesh or a second key. That
wants a `Surface::Shader`, since a bake is one texture set for both kinds of
face; `showcase:concrete-cut-aware` in the showcase is the worked example, and the
study kit keeps `cut_material` on its entrance bay because a reveal that really is a
different material still wants one.
Changing a library or instance material override does not change its mesh.

## One material key, a value per instance

A slot binds a material key, and an instance may override that binding. An
override may also carry **parameter values of its own**, for the
graph the material's surface names:

```ron
instances: [
    (id: "tower/bay-0", part: "metro:bay", pose: (...), materials: {}),
    (id: "annex/bay-0", part: "metro:bay", pose: (...), materials: {
        "stone": (material: "metro:stone", params: {"variation": Float(0.37)}),
    }),
],
```

A binding is therefore one of two forms, and both are the same field: the bare
key `"metro:stone"` where nothing is overridden, which is what every recipe
written before this existed holds and what a binding with no overrides still
writes itself back as, and `(material: "metro:stone", params: {...})` where
something is. In Rust it is `ashlar::Binding`:

```rust
instance.binding(
    "stone",
    Binding::new("metro:stone").param("variation", ParamValue::Float(0.37)),
)
```

What it is for is variety without a library entry per building. The corporate
block is the worked example: three buildings over one
`showcase:corporate-stone`, which is `library:stone-cladding` at a `variation`
that moves the whole surface to another piece of the same endless wall, and each
building names its own value on its own instances. One definition in
`examples/showcase/src/library.rs` is bound by every bay of all three.

The rules, and where each is enforced:

- **Only a surface that binds graph parameters takes them**, which means
  `Graph` and `Shader`. A `Plain` or `Files` surface has nothing to override
  — a `Files` surface's `baked_from` is provenance rather than a request, and
  the files it names are what load — and `MaterialLibrary::check_for` refuses
  one by the path of the binding, `instances[<id>].materials[<slot>]`.
- **The names must be parameters the graph declares**, at the type it declares
  them. Only a crate holding the graph library can know that, so
  `ashlar_bevy::read_library` checks it, by the same path, by lowering the overridden
  surface exactly as it lowers a definition's own.
- **An override replaces values and nothing else.** The graph, the bake
  resolution and the definition's own constants — base colour, roughness,
  `tile_metres` — stay the library's. A per-instance *tint* is therefore not
  this: a tint multiplier lives on the definition, so two tints are still two
  keys.
- **An instance that overrides a slot replaces the palette's binding for it**,
  rather than adding to it, exactly as an override of the key alone does.

What it costs is what the value reaches. `ashlar_bevy::definition(&library,
binding)` answers the definition with the overrides written into it, and
everything below that deals in definitions:

- A **`Graph`** override is a different `Bake`, so it is a different
  `BakeKey` and its own texture set in memory — and every instance that asked
  for the same one shares it, which is what makes a hundred bays over three
  seeds three sets.
- A **`Shader`** override of a *live* parameter is the same pipeline, the same
  shader and the same bound textures with a different uniform block, which is
  the cheapest thing in this system: nothing is rasterised and nothing is
  rebuilt, because none of them ever saw the value.
- A **`Shader`** override of a *folded* parameter is a second compiled graph,
  because folding a parameter puts it into the bound textures and into the
  generated text. Allowed, counted, and the reason the cost report exists.

## Fit buildings to terrain

`GroundingSpec` declares a support footprint, floor, slab underside and entrance
`Socket` (+Z outward). `GroundingPolicy` supplies limits. These plain types and
`fit_ground` live in `ashlar`; they contain no architectural palette, world
source, physics engine or renderer. Content-specific dimensions, limits and
static collision proxies live with the content, as they do in
`ashlar-showcase`.

The caller gathers a `TerrainPatch` of world-aligned triangles, typically a
one-metre grid matching its own LOD0 collision, and hands it to the pure solver.
`TerrainPatch::with_diagonal` says which corner pair each cell splits along; a
patch read along the other diagonal is a different surface from the one the
game's own players walk on. `new` keeps the anti-diagonal.
That solver clips the triangles to the yawed footprint, every support segment
and both approach sections, so heights between corners participate in extrema
and ramp clearance. It raises the floor, embeds segmented perimeter supports,
and searches for a level landing plus a straight grade-limited ramp. Invalid
inputs, missing patch coverage, excessive support depth and unreachable
approaches return typed errors. Larger footprints need a larger caller-supplied
patch.

`Grounding` supplies a world pose, convex solids, conservative vegetation bounds
and diagnostics. `ashlar_bevy::ground_mesh` draws those exact solid corners, and
a physics adapter converts them to convex static collision. The shared render
adapter also owns metre UV upload, tangents, material preflight and PBR texture
loading. The native Manifold kernel stays in authoring, so a headless runtime
that consumes fitted results sees only pure data and collision.

Levels of detail are baked ahead of time (ADR 0006), and there is no live site
refitting or building streaming yet. Moving doors and terrain modification are
separate future work.

## The showcase kits

The `outpost`, `office`, `facade` and `entrance` scenes are one kit. The
`corporate`, `corporate-annex` and `corporate-block` scenes are a second kit and
palette in `ashlar_showcase::corporate`. Thirteen part definitions produce
different heights and rotated courtyard wings. The shared geometry builders, the
mesher and the render adapter have no corporate-specific behaviour.

```sh
just preview --serial-pipelines --scene corporate-block
```

[The tour of the kits](kits.md) shows each of them.

The `sheet-<name>` scenes are not buildings. There is one for every baked
material of the default library, `sheet-brick` to `sheet-wood-floor`, and each
is that material on a ball and a cube at three texel densities, for looking at a
surface rather than at a shape. Every column is a pair — the graph baked at 2048
when it is registered, and the same graph compiled — so that "a graph with no
live parameter is the same picture either way" is something somebody can check
by looking. `detail-<name>` is the same material on one two-metre patch, close
enough to judge a joint or a blade.

## Reference gallery

`just references` renders every scene at three fixed angles, headlessly
in one process. Open `target/references/index.html`. Use
`--reference-scenes corporate` for a subset. The gallery is for visual
inspection: there is no pixel baseline comparison, because coincident-edge draw
ordering and driver revisions move pixels for reasons that have nothing to do
with the geometry. The studio is fixed: 800×600 with MSAA off, front, rear and
elevated views framed at 1.4 times the model's bounds diagonal, twelve warm-up
frames after textures load and after each camera move, serial shader
compilation and direct drawing. Each scene has 120 seconds, counted from the
end of its setup, to load its textures, compile, warm up and take its three
pictures, and a scene over that fails the run with its name. Setup, which
bakes the scene's materials, is not counted, and each scene prints how long it
took. Every scene is meshed before the first picture, so one scene that does
not validate fails the run before anything renders.
Direct drawing is there because indirect draws were seen to reorder coincident
edges between runs.

## Stability

`Shape`, `GroundError`, `UvMode`, `Collision`, `Facing` and `Diagonal` are
`#[non_exhaustive]`: a consumer matches on them, and a new node, failure mode or
projection must not break that match. A backend rejects by path what it does not
implement. The crate re-exports the `glam` it was built against as
`ashlar::glam`; a consumer that resolves a second glam gets a `DVec3` that is a
different type from the one in a recipe, and converts at every boundary.

## Next boundary

General edge bevels, authored UV atlases, layered wear/decal materials, convex
decomposition and GLB export can build on this evaluator. A later macro can construct the same
types without becoming their only authoring interface.
