---
name: ashlar-geometry
description: Teaches how to author building geometry with the ashlar recipe API in this repository. Use when asked to author a part, add a building part, make a facade, door, window or roof, assemble a building, attach to a socket, add a collision proxy, fix a mesh that has a hole or is not closed, dress cut faces, choose a UV mode, fit a building to terrain, drape cloth or make a cushion, write a family of things (books, chests, beds, tableware) or a socket surface things stand on, or add a showcase scene to the preview.
---

# Authoring building geometry with ashlar

`ashlar` describes a building as plain Rust data. A `Part` is a reusable solid
made of named `Element`s, each holding a `Geometry` expression, a material
slot, a UV mode and a collision declaration. A `Building` places parts as
`Instance`s and binds slot names to opaque material keys. The domain crate
never tessellates: `ashlar-manifold` evaluates each used part once over the
native Manifold kernel, and `ashlar-bevy` uploads the result. Read `references/api.md` for signatures, `references/walkthrough.md`
for the showcase kits taken apart, and `references/validation.md` for every
error path.

## Mental model

- A recipe is data. `Building::builder(id)...build()` returns an immutable
  `Building`; `into_recipe()` gives back the editable `BuildingRecipe`, and
  `build()` revalidates it. Serde reads and writes the recipe, never the
  building, so a loaded document always passes through validation.
- A part is elements, and elements stay separate solids. Composition inside a
  part is not a union: two elements that overlap are two meshes and two draw
  batches. Fuse inside one element with `union`, `union_all`, `arrayed` or
  `mirrored` when one closed surface is wanted.
- A `Geometry` is a tree. The primitives are `cuboid`, `chamfered_cuboid`,
  `cylinder`, `extrude`, `revolve` (a `[radius, height]` profile turned about
  Y, for domes, pods and tanks), `extrude_profile` and `revolve_profile` (the
  same over a `Profile2D`), `sweep_curve` (a `Profile2D` swept along a
  `Spine3D`; `sweep`, `sweep_closed` and `sweep_tapered` take plain points),
  `loft` (`LoftStation` cross-sections, each on its own pose), `hull`,
  `sdf` (a signed distance field, for organic carving), `grid` (a closed
  solid from a grid of points: cloth, a page, a cushion) and the builder
  `rounded_box` (every edge filleted);
  `subtract`, `union`, `intersect`, `arrayed`, `mirrored` and the deformers
  (`tapered`, `twisted`, `bent`, `sculpt_wobble`, or `deform` with any
  `Deformer`) wrap an existing tree in a new node. `CapBevel` chamfers or
  fillets the caps of a `cylinder` or an extrusion (`with_cap_bevel`), not of a
  sweep. Every node carries its own `Pose`, applied after the node evaluates,
  expressed in the parent node's frame.
- Sweeps and lofts are validated for local folds and tangles, turns over about
  133 degrees, and closed sweeps that taper or twist by less than whole turns;
  two distant parts of one sweep are not compared. A pointed arch needs a rise
  of at least half its width. A deformer's `max_edge` is a uniform edge split
  by the kernel before the warp (`0.0` for none), and the kernel's refine is
  the one call a badly built kernel crashes on.
- An instance is placed at a pose or attached by sockets. A `Socket` is a
  named frame on a part. `Instance::attach` derives the pose at build time and
  writes it into the instance, so nothing downstream knows an attachment
  happened.
- Material slots are semantic names on elements. The building binds each slot
  to a key; an instance may override the binding of a slot its part actually
  uses. `cut_material` gives the faces a cutter created a second slot, and the
  mesher then splits that element into an outer batch and a cut batch.
- Validation returns a path. Every `ValidationError` names a location such as
  `parts[study:facade].elements[panel].geometry.cutters[0]` or
  `instances[front-0-1].attach.target`, then the reason. Read the path before
  reading the geometry.
- The mesher evaluates each used part once. `mesh_building` skips parts that
  no instance references, meshes every element of the rest, derives declared
  collision proxies from the same evaluated solid, and
  `MeshedBuilding::colliders()` places one proxy per instance by transform
  alone.

## Coordinates and units

Everything is building-local `f64` metres, right-handed, Y up. World
placement belongs to the game that embeds the building.

- A cuboid runs from the origin to its positive size, so `Pose::at` positions
  its minimum corner, not its centre.
- A cylinder stands on Y=0 around the Y axis with an authored segment count.
  A revolve turns about the same axis; keep a round piece's axis at its part
  origin so `UvMode::Cylindrical` maps it metre-true. `examples/showcase/src/scifi.rs`
  is the worked kit: domes, capsule pods, a flared tower, tanks, a quonset.
  Rotate it with `DQuat::from_rotation_x(FRAC_PI_2)` to bore a horizontal
  hole, as the facade bay does for its fixing holes.
- An extrusion profile is `[x, z]` pairs, unclosed, in either winding, extruded
  from Y=0 to Y=depth along +Y. Concave profiles are fine; holes, repeated
  points, collinear neighbours and self-intersections are refused.
- A `Pose` is a translation plus a unit quaternion and has no scale, so
  dimensions live in the geometry. `placed` and `rotated` set absolute
  values, never increments; the transform and composition formulas are in
  `references/api.md`.
- The showcase convention puts a bay's exterior face at Z=0 with the wall body
  extending toward +Z: outward trim sits at negative Z, recessed glass at
  positive Z, and an unrotated wall side faces the negative Z half-space. The
  left socket sits at the origin facing -X and the right socket at X=4 facing
  +X.
- Sockets face outward along +Z of their own frame. `attach` turns the attached
  part half a turn about the target socket's Y axis so the two outward
  directions oppose, the way two modules meet at a shared edge.
  `attach_aligned` lays the two frames on top of each other, which is what
  stacking a floor on a `top` socket wants.

## Workflow

1. Write the part in Rust with the builder. Start from one body element,
   subtract openings with cutters that run past both faces, then add trim as
   further elements. Borrow the showcase's helpers: a `block(id, size, at,
   bevel, slot)` function that picks `chamfered_cuboid` when the bevel is
   positive and `cuboid` otherwise, and a `solid` wrapper over it that adds
   `Collision::Bounds`. Give elements stable ids, because error paths and mesh
   batches are keyed by them.
2. Declare sockets if the part will be chained or stacked: `left` at the
   origin facing -X, `right` at the bay width facing +X, an entrance socket on
   the threshold facing outward.
3. Bind materials. Every slot that any element of a used part names must be
   bound on the building or overridden on the instance, cut slots included, or
   `build()` stops at `instances[id].materials[slot]`. An instance override
   replaces the palette's binding for that one slot. A `Binding` carrying
   `param` values overrides graph parameters, which only a `Graph` or `Shader`
   surface has.
4. Assemble instances. Place the corner bay of each side by hand, then attach
   the rest with `attach("left", previous_id, "right")`. Repeat with loops;
   an `arrayed` node repeats a solid inside one element and is not a way to
   place instances.
5. Call `build()` and read the error path. `PartBuilder::build` checks names
   and geometry locally; `BuildingBuilder::build` rechecks every part, then
   references, bindings, poses and attachments.
6. Add a catalog scene. Add a variant to `Scene` in
   `examples/showcase/src/lib.rs`, route it in `building()`, and add a row to
   the `SCENES` table in `tools/ashlar-preview/src/catalog.rs`. The
   `materials` and `graphs` lookups default a new variant to the showcase's
   Rust library (`examples/showcase/src/library.rs` over
   `ashlar_material::stdlib`), so only a scene with its own palette needs a new
   arm. Bind slots to `library:*` keys; add a `showcase:*` definition in
   `library.rs` only for a scene-specific variant. Keep
   the command-line name lowercase and hyphenated; the catalog panics on a
   duplicate name.
7. Preview with `just preview --scene <name> --clay --wireframe`. Clay removes
   the materials so silhouettes and gaps read; wireframe shows the triangles a
   cutter or a chamfer added. The mouse and the keys are in
   [the preview guide](../../../docs/guide/preview.md#moving-around).
8. Check the mesh in a test. Mesh the building with
   `mesh_building(&building, &ManifoldMesher::default())`, sum
   `triangle_count()` over `meshed.parts`, and check closedness the way
   `crates/ashlar-manifold/tests/geometry.rs` does: after `unweld`, every
   undirected edge must appear exactly twice with opposite directions. That
   helper is private to the test file, so copy it rather than importing it.
   The showcase kits are already meshed end to end in
   `tools/ashlar-preview/tests/tangents.rs`, which is the place to add a
   content assertion.
9. Capture with `just preview --scene <name> --screenshot <path>` and its
   `--wireframe` twin. Compare the scale before and after the change:
   `just references --reference-scenes <name>` writes the `instances` and
   `unique_triangles` of every scene to `target/references/manifest.tsv`.

## Rules that bite

- Subtraction keeps operand poses. `a.placed(p).subtract(c.placed(q))` builds
  a new node with an identity pose that contains both, and neither pose is
  reset. Each `subtract` call nests one more level; the nesting limit and its
  workaround are in `references/validation.md`.
- A cutter that stops inside the solid makes a recess; one that runs past both
  faces makes an opening. Subtracting a solid from itself yields an empty mesh
  rather than an error, and a cutter that misses leaves the solid intact.
- A union creates no cut faces. Cut provenance follows the cutters: every copy
  of an array carries its source's provenance, a mirror keeps the provenance
  of the faces it reflects, and a union keeps each operand's.
- Chamfers are a primitive, not a modifier. `chamfered_cuboid(size, bevel)`
  is the hull of inset corners and keeps the authored outer bounds; the bevel
  bound is in `references/api.md`. Nothing bevels the result of a boolean, so
  a softened opening needs a chamfered cutter.
- Normals crease at 45 degrees and smooth below it, so cylinder sides are
  smooth and their caps are creased without any authoring. An edge at exactly
  45 is a crease, so a 45 degree chamfer keeps its faces flat.
- UVs are metres in part space and the material's `tile_metres` turns them
  into repeats. `Planar`, the default, frames every face on its own origin, so
  coplanar faces of two elements do not share a repeat phase. `Box` reads the
  part axes with one origin, so a wall of modules tiles continuously, but an
  angled face is foreshortened and a face seen from the far side is mirrored.
  `Cylindrical { axis }` puts arc length along U with one seam and falls back
  to the plane mapping for caps. `Triplanar` is `Box` without the mirroring.
  `Intrinsic` keeps a sweep's or loft's own UVs: arc length in metres along U
  and the profile perimeter normalised to 0..1 along V, the same alone, cut or
  merged. `TrimBand { v_min, v_max, u_scale }` maps those into one band of a
  trim sheet, a triangle at a time. `Element::uv_transform(UvTransform)`
  scales, rotates or offsets an element's UVs in metre space.
- Welding shares vertices where position, normal, UV and cut flag agree within
  `WELD_TOLERANCE`; creases, UV seams and the edge of a cut stay split. It is
  an optimization and never a repair, so a hole in a mesh is a geometry
  problem.
- A collision proxy is convex and conservative. `Bounds` is the axis-aligned
  box of the evaluated solid, `Hull` its convex hull, both in part space and
  placed with the instance. An opening subtracted inside an element is not
  subtracted from its proxy, so a doorway that must be walked through is the
  gap between two elements. A proxy has to stay convex and tight, which ADR
  0002 is the reason for, so author one element per straight run of wall and
  never a whole L in one. Trim, slats, lights and signage keep the default
  `None`.
- Merging is a per-building choice and it is off by default. `.merged()` on
  the builder unions each merge group into one solid in building space:
  internal faces go, joints stop fighting for depth, and box UVs run through
  every former joint. It gives up instancing, so a repeated kit may stay
  unmerged. Groups are declared with `.group(MergeGroup::new(id).storey(n))`
  and named with `Instance::group`; an instance naming none is in the default
  group, the building. A group is also the unit a hit re-meshes, so size it
  like a storey or a bay and put its boundary at a floor line. Mark glass,
  lights, doors and anything swapped or animated `Element::standalone()`.
  Author joints to touch exactly: face to face unions clean, a nanometre gap
  is two components.
- A coarser level of detail drops what is thin. `LodPolicy::min_feature` judges
  an element or union member by the middle of its three extents, so a long
  sill, mullion, rail or strip light goes at a distance however long it is.
  Union fine trim into one element per kind so it goes together, and mark
  anything that glows and must read from afar (a crown of lights, a neon
  line, a lamp) `Element::far()`. To keep thin dressing longer than its size
  but not forever, give it `Element::lod_size(metres)`: it is judged as that
  size, so `lod_size(1.0)` lasts through level 1 of the default ladder and
  goes at level 2. A size and `far` do not go together. An opening in a far
  or sized element closes at the level that drops its fill, which is how
  `Floorplan` keeps its exterior walls closed at every level. To *start*
  something at a coarse level, give it a `StandIn`:
  `Element::stand_in(StandIn::from_size(1.0).replacing(["wall", "sill"]))`
  draws the element only where `min_feature > 1.0` and the replaced ids only
  where it is at most 1.0, so every level draws exactly one of them. A
  stand-in that replaces anything must last (far and exterior), carries no
  collider or portal, and is never drawn at a level that simplifies nothing.
  `Instance::stand_in` does the same for placements: a city tower places one
  shell for its storeys, crown and topper at level 2. The shell is
  `Geometry::facets` (flat one-sided quads, root-only, no collider) wearing
  `library:far-facade`, which draws the window grid, and a
  `WindowLights` profile lights the windows the storeys light, from rows
  the city gives each tower alone (see the materials skill); a topper's
  steel reads the facade's steel swatch (`Look::steel_point`); `Element::occlusion(Occlusion::new(ambient, sky))` makes
  the flat faces bake as dark as the facade they stand for, and an instance
  stand-in whose shadow is its storeys' says `.casting_shadow()`. `Floorplan` shuts an exterior door or
  bare window with a stand-in leaf from level 1 until the opening closes. A glazed
  window with `Floorplan::far_glass_slot` takes `lod_size(0.0)` on its clear pane
  and an opaque twin stands in from level 1; a stand-in cannot both replace
  something and have an `lod_size`, so the twin replaces nothing. See
  ADR 0006 and its amendments, and ADR 0013.
- Two elements must not put same-facing faces on one plane in two materials.
  Drawn as parts they fight for depth there, and merged the kernel gives each
  coplanar triangle to one operand and the choice is not ours, so slivers of
  one material show in the other. Offset trim by a centimetre, or give both
  the same slot. Faces on one plane facing opposite ways are fine: that is two
  solids touching, which is how a kit stacks. The lint is
  `no_part_shares_a_plane_between_two_materials` in
  `examples/showcase/tests/coincident.rs`, per part; across a whole placed
  building it is `MeshedBuilding::coplanar_overlaps`, which also catches two
  instances placed into each other and marks one-material (`same_binding()`)
  and hidden (`covered`) overlaps.
- A cutter may name its own slot with `Geometry::cut_material`, valid only on
  a cutter. A face resolves cutter slot, then the element's cut slot, then its
  main slot, and every slot needs a binding. Cutters are numbered depth first
  by `Geometry::cutters()`.
- Interiors are added, never carved. Walls, floors and partitions are
  elements, because a room carved out of a mass would be filled by that mass's
  convex proxy. Declare `Element::interior()` on floors, partitions and
  liners; side is per element, so a slab whose top is inside a room wants a
  thin interior liner over it, as a wall does. A liner is its own element and
  needs its own cutter wherever the wall has an opening.
- `Geometry::portal(id)` marks a cutter as an opening and publishes a
  rectangle at the wall's mid-plane, per placement. The cutter must pass
  right through the wall it cuts: the portal is measured against the core the
  cutter removes, not the whole element's bounds, so a doorway through one leg
  of an L is a portal. It cannot sit under an array or a mirror, and ids are
  unique within one geometry. Mark the wall's cutter, not the liner's.
  `Room::new(id, size)` declares a box volume with a pose, a group and the
  portal ids opening onto it; it is data and is never meshed.
- Moving things are joints on the part, and the element names one.
  `Part::builder(..).joint(Joint::hinge(id, frame, Axis::Y, [low, high]))`
  declares a joint in part space, with `slider`, `rotor` and `swing` beside
  it; `Element::on_joint(id)` moves an element with it and makes it
  standalone. Every placement of the part gets its own joint. Author a door,
  gate or slider *shut*: position zero is the geometry as written, the limits
  must hold zero, and `.starting_at(p)` says where a spawned building stands
  it. `.closing(portal_id)` on a hinge or slider shuts that portal for the
  portal culler while it stands at zero; the cook resolves it to the nearest
  placed portal of that id within 2 m of the pivot and refuses the bake if
  there is none. A swing hangs from the frame's +X (the rod) with -Y down;
  `.flexing()` bends it from the rod. Its elements carry no collider. It
  turns about the rod, so a banner's rod runs straight out of the wall and
  the cloth swings along the wall; a rod along the wall swings the cloth into
  it. A door's proxy
  moves with its joint, so `MeshedBuilding::colliders()` leaves it out and a
  walk through it treats the door as open. A jointed leaf in a `Floorplan`
  door wants `lod_size(0.0)`, since the plan's shut stand-in takes over from
  level 1; `DoorSpec::with_leaf(DoorLeaf)` hangs one for you, boarded or
  panelled, on a hinge that closes the doorway's portal. A sliding door can
  also be a kit part with slider joints that `closes` the portal, stood in a
  plain doorway: the cook resolves it to the nearest placed portal of that id
  within 2 m. Nested joints, joints on instances and props on a jointed part do
  not exist.
- Breakables are fractured offline. `Element::fracture(Fracture::new(seed,
  cells, slot))` cuts the element into up to `cells` (2 to 32) Voronoi shards
  at bake time, each the element less the half-spaces outside its cell, so the
  faces the break exposes wear `slot`, which needs a binding. The intact
  element keeps its static proxy; each shard gets a convex hull, a volume and
  a centroid. A fracturable element is standalone and never on a joint.
- `Floorplan` (with `StoreyPlan`, `RoomSpec`, `DoorSpec`, `WindowSpec` and
  `Cutout`) compiles storeys of rooms into a whole `Building` with walls,
  openings, portals, slabs and millwork, through `build` or `into_builder`.
  Rooms are simple polygons that do not overlap (`RoomSpec::rect` for a box,
  `RoomSpec::polygon` for the rest): exterior walls meet at 60 to 300 degrees,
  mitred unless square, partitions meet at right angles, and a room that is
  not a rectangle publishes a `Room` with an `outline`. A `Cutout` needs a
  rectangular room above and below. A door takes a `DoorLeaf`, a window a
  `WindowDress` (bars, a stool, curtains, shutters) through
  `WindowSpec::dressed`, and a room its own trim slot through
  `RoomSpec::with_trim`; the plan's `door_slot`, `shutter_slot`,
  `curtain_slot`, `metal_slot` and `far_glass_slot` name the slots, and a
  plan that names a slot must bind it. Errors are at `storeys[s].rooms[r]` and
  its neighbours. `Stair`, `Railing` and `Roof` build one `Part` each, with
  errors at `parts[<id>].<field>`; `Roof` takes a `[w, d]` rectangle only.
- For a lot that is not a rectangle, reach for the generators, which emit
  ordinary parts and buildings. `Footprint::new(points)` is the plan;
  `FootprintRoof::hip`, `mansard` or `RoofSpec::roof` builds a roof over any
  footprint from its straight skeleton (slabs wear `UvMode::Slope`, hips and
  ridges are capped, each slab collides as a hull); `FacadeGrammar` fits
  modules to an edge length and `place` returns placements for
  `facade::instances`; `layout::generate(&LotSpec)` builds a whole building
  from a lot, a storey count and a room program. Read its `report`: room areas
  follow the weights roughly and adjacencies are wishes. It refuses holes, more
  than 32 rooms to a storey and more than four storeys. A lot with `dress:
  Some(HouseDress)` also hangs leaves, dresses its windows, closes a bay that
  takes no window with shutters and picks a finish per room by kind;
  `layout::seeded_house(HouseSize, seed)` draws a village house with
  `HouseDress::village()`. To furnish it, implement `furnish::Catalogue`
  (items with a `Mount`, one part per placement zoned to its room), then
  `layout::{rooms_of, furnish_rooms, with_furniture}`; bind the catalogue's
  slots on the lot first, and read each `FurnishedRoom::missing`. A
  hand-written `Floorplan` gives the same rooms from `Floorplan::furnishing_rooms()`,
  with each door's hinge read from the built leaf. Keep a
  catalogue's elements non-standalone so each piece joins its storey's merge
  group.
- Reach for `Geometry::sdf(field, edge)` when a solid is organic: a gargoyle, a
  boss, a root, a worn corbel. Hard-edged masonry stays boxes, extrusions and
  cuts, which are exact and far cheaper. `ashlar::sdf::Sdf` is `sphere`,
  `ellipsoid`, `capsule`, `round_cone` and `round_box`, joined by
  `smooth_union`, `smooth_intersect` and `minus`, then `posed`, `folded` (author
  the field on the positive side of the plane) and `displaced`. A field is
  negative inside, in metres, in the geometry's frame. `edge` is the kernel's
  lattice spacing, 4 mm to 0.5 m, and a surface of area `A` comes out at about
  `5.3 * A / edge²` triangles, so pick the edge from the budget:
  `sqrt(5.3 * A / triangles)`. Map it `UvMode::Triplanar`; a sculpt has no UVs
  of its own. Give an element of small members `lod_size`, or the thin rule
  strips it to a lump at level 1. The ladder doubles and quadruples the edge on
  its own. Errors are at `<path>.field...` and `<path>.edge`. The showcase's
  `carving::gargoyle` is the worked case.
- `MeshedBuilding::pick_ray(origin, direction)` answers a `PickHit` for the
  triangle a building-space ray hits: a `PickedElement` (instance, part,
  element, slot and `FaceOrigin`), the piece, the face, the point and the
  normal. It tests every triangle. `ashlar_manifold::CachedMesher` wraps a
  mesher in a cache keyed by `Geometry::content_hash`, with no size bound.
- Natural props, terrain chunks and multi-chunk worlds sit beside `ashlar`:
  `ashlar-organic` generates deterministic rocks, cliffs, trees and shrubs as
  `ashlar::prop::Prop`s, and ivy grown over a meshed building (`IvyHost::from_meshed`,
  `grow_ivy`; the prop is placed at the identity and has no collider); `ashlar-terrain` builds height-field chunks with
  building-pad grading, rivers, roads, skirts and four splat weights (its
  `grid_resolution` is `4k + 1` per axis); and `ashlar-world` turns a
  `WorldSpec` into stitched chunks and a `WorldManifest`, cooked by
  `ashlar_content::Content::write_world` and streamed by an
  `ashlar_bevy::world::AshlarWorld`, which `AshlarPlugin`'s
  `WorldStreamingPlugin` drives. `examples/showcase/src/hero_gallery.rs` and
  `examples/showcase/src/world.rs` are the worked examples, and
  `docs/guide/worlds.md` is the guide. `examples/integration-content/src/settlement.rs`
  is a `WorldSpec` a game streams and walks: `AshlarWorld::with_far_ring` draws
  chunks past the load distance (their roots carry `AshlarSpawnBeyond`), a chunk
  is hidden until its terrain has spawned, and `PropCollider::height_at` gives
  the drawn ground under a point.
- Attachment order in the file does not matter; cycles do. `build()` resolves
  attachments in dependency order, so a target may be declared later. `placed`
  after `attach` clears the attachment; `attach` after `placed` wins at build
  time. Composing one building out of another's instances must rewrite
  attachment targets along with the ids; `corporate::block` gets away without
  it only because that kit places every bay by hand.
- Grounding is a separate contract. `GroundingSpec` declares the load-bearing
  footprint, floor height, slab underside and an entrance socket with +Z
  outward; `GroundingPolicy` sets clearance, embedding, support and ramp
  limits. `fit_ground` reads a caller-supplied `TerrainPatch`, returns a world
  pose with foundation and ramp prisms, and refuses unsuitable sites with a
  typed `GroundError`. Keep the spec beside the geometry it describes, with the
  footprint matching the authored slab; `crates/ashlar/tests/grounding.rs` is
  the worked example.

## Grids, cloth, cushions and things

- `Geometry::grid(points, columns, back)` is a closed solid from `rows *
  columns` points, row-major. `GridBack::Thickness(m)` thickens a sheet back
  along its normals (0.5 mm to 0.1 m) and closes it with a rim;
  `GridBack::Surface(points)` closes it with a second grid whose border equals
  the front's within 1e-9 m. Columns along +X and rows along +Z face +Y. UVs
  are rest-space metres (`with_grid_uvs`, or the first row's and column's
  polyline lengths) and survive a cut or a union. The ladder keeps every
  `round(1 / segment_scale)`th row and column, borders always.
- A sheet folded tighter than its thickness crosses itself, and the kernel
  refuses it with "the grid's front and back cross; drape it with more bend
  stiffness or a larger fold gap". Test a drape before the kernel does: run
  `ashlar::grid::crossing_triangles(positions, indices)` over the mesh
  `ashlar::grid::tessellate` makes; `Some((a, b))` names two triangles that
  pass through each other.
- Do not write grid points by hand for cloth. `ashlar_cloth::drape(&ClothSpec)`
  drops a flat sheet onto `Collider`s (`RoundBox`, `Capsule`, `Plane`,
  `Field(Sdf)`), held by `Pin`s and turned by `Fold`s, and `Draped::geometry()`
  is the grid. Drape at 5 cm in release (about 0.4 s for a 1.6 by 2.2 m
  blanket); give a turned-down fold a gap of 2 to 3 cm and expect its edge to
  roll over about one cell. `drape` refuses a result deeper than a quarter
  thickness in a collider or stretched past 1.15, at `cloth`. A sheet that
  folds onto itself with no `Fold` is not kept apart.
- The solver hangs a stiff blanket off a bed as a flat plate. The reference
  bed lays its cloth instead (`Lay` in `examples/showcase/src/things/bed.rs`):
  points placed a `lift` off the mattress's rounded box, plus ridges, folds
  and a wandering hem that only ever add, then measured as a drape is. Copy
  that for cloth that lies on something; keep `drape` for cloth that hangs
  free, a curtain or a thrown blanket.
- A loose thing's file is cooked alone, so it bakes as seeing the whole sky.
  Say what it sees with `Exposure` through `apply_with`: `Exposure::indoors(0.04)`
  for a thing in a room, `Exposure::OPEN` (or `class: Some(ThingClass::outdoor())`)
  for one in the open. The exposure is in the file's digest, so one variant
  indoors and outdoors is two files, and you set no occlusion on the elements
  yourself; this replaces the `INDOOR_SKY` advice. `Twin` writes the same
  request again at `{digest}@{suffix}.ashlar` in another state or exposure:
  the template's lit lantern, and the file a carried thing would swap to.
- `ashlar_cloth::cushion(&CushionSpec)` is a pillow or a mattress in closed
  form; it returns the grid and the seam path, and piping is a closed sweep of
  a small circle along it. Its bottom is crowned like its top, so it rests on
  its lowest point: sink it a centimetre into what carries it.
- Cloth draped over a level-0 mattress can cross itself when the ladder keeps
  every second row. The reference bed draws its cloth at level 0 only
  (`lod_size`) and a slab from level 1.
- `Geometry::rounded_box(size, radius, segments)` is a box from the origin to
  `size` with every edge rounded: use it for anything a hand would touch, since
  a 45-degree `chamfered_cuboid` reads as a box at a metre.
- A socket can carry a `SocketSurface` (`Socket::surface(id, pose,
  SocketSurface::new([across, deep]).clear(headroom))`): where things stand, a
  rectangle in the socket's XZ plane, +Y up, +Z to the front. `holds` lists
  kinds, empty for anything. A table's place settings stand at sockets
  `seat-0`, `seat-1` ..., at the edge, +Z into the table, +X to the sitter's
  left.
- A family of things (`ashlar_things::Family`) makes one part in the
  catalogue's frame: origin at the middle of the footprint's back edge, at its
  base, front +Z, elements with no zone and not interior (`apply` sets both),
  bounds inside `footprint` within 1 mm and reaching it within 5 mm. Draw its
  parameters with `ThingRequest::resolve` and every other random number from
  `ThingRequest::stream`. Give a thing that both stands in rows and lies in
  stacks the state `rest` = `upright` | `flat`. Keep its levels yourself: a
  detailed set at level 0 with `lod_size` just under the class's level-1
  feature size, a lighter set through a `StandIn` that replaces nothing, boxes
  from level 2; an element on a joint is drawn at every level.
  `examples/showcase/src/things/` holds 84 worked families, and
  `docs/guide/props.md#things` is the guide.
- Hanging cloth is `ashlar_cloth::hang(&HangSpec)`, not `drape` with pins: a
  `Weight`, a `Hold` (`Rod`, `Line`, `Frame`, `Hook`), an optional `behind`
  wall, and the retry ladder of calmer settings (`hang_ladder` shows the
  rungs). Keep a rod's `gather` at 0.85 or more or every rung is refused for
  stretch. A refusal is at `hang`, with `hang.cloth` for the solver's own.
- A bent member (a bracket, a bail, a conduit) is `Spine3D::filleted(corners,
  radius, segments)`: a polyline with its corners rounded into arcs, refused at
  `spine.filleted[{k}]` when an arc needs more than half a leg.
- A family can say where something hangs from it (`Family::hook(&request)`,
  a point in its frame) and what stands in or on it (`Family::surfaces`, named
  sockets with a pose and a `SocketSurface`). A hook socket has no surface;
  `Arrangement::Hang` takes the prefix, `peg-` for `peg-0`.
- The arrangements beyond row, stack, settings, single and scatter are `Pile`
  (a stack without physics, kept only where `support` of a thing rests on what
  is under it), `Lean` (tipped against a back edge, asked `rest = lean`),
  `Hang` (asked `rest = hung`) and `Fill` (small things packed inside a
  surface, with an optional heaped second layer). A family that can lie, hang
  or lean declares `rest` with `FLAT`, `LEANING` or `HUNG` and answers it.
- Every family that is set dressing takes `detail = full | merged` as a param
  read apart from the drawn ones: unset is `full`, and `merged` is lighter at
  the same footprint (the showcase holds it to 60 % of the triangles).
  `rules::merged_detail` asks for it on the placements a game calls merged.
- Floors, walls and contents are dressed after the furnisher, by rules a
  `Household` selects: `dress_floors` (`FloorRule` with an `Anchor`),
  `dress_walls` (`WallRule`, a band with a base range and `Over`),
  `dress_contents` (`ContentRule` by host kind and socket), then `walkable`,
  `overlaps` and `outside_rooms` to hold the result. `Household::draw` picks an
  `Occupation` by weight; a `When` on a `Ruled` row keeps it to occupations and
  ranges of wealth and tidiness, and `Kit::role_params` gives a role
  parameters. `docs/guide/props.md#populating-a-place` has them.
- A fence, wall or railing is a run: `lay_run(&RunSpec, &ground)` makes
  stations, bays and gates over the ground, and `build_run(&spec, &run,
  &style)` draws them in a `RunStyle` (`post`, `bay`, `gate`, `max_grade`). A
  bay rakes up to the style's grade and steps past it. A gate is a hinge named
  `gate-{id}`, or `-a` and `-b`; hang each leaf from its own post's ground,
  with `Gate::cross` for the slope across the opening. Give every bay a
  collider, or a walker passes between the posts.
- A yard is a `Lot` and `dress_lot(&lot, &yard_rules, &kit, &dressing,
  &Ground { height, slack })`: a thing stands 2 cm under its lowest corner and
  a spot whose corners differ by more than `slack` is skipped. Build it as a
  structure with no pad, after the world, so it reads the graded ground.

## Shipping it

A game does not mesh at play. A content step (`ashlar-content`, a small binary
in the game's repository) meshes each building at every level of detail into a
`.ashlar` file, and `ashlar_bevy::prelude::AshlarPlugin` draws it with each level
in a `VisibilityRange` band. `docs/guide/integration.md` is the whole path, and
`examples/integration-content` is the template, and `examples/integration-game` streams,
walks and plays what it cooks (`cook` is its whole step as a function; its `play/` layer
names doors, chests and breakables from the instance, element and joint ids you give them,
so a name worth a label is an id worth choosing). What that asks of an author:

- Levels come from `LodPolicy`, not decimation. Past 60 m,
  `LodPolicy::ladder()` drops interior elements and every element, union
  member and cutter opening under 35 cm; past 250 m, everything under 1.5 m.
  Cylinders and revolves keep a half, then a quarter, of their segments.
- So mark what is inside with `Element::interior()`: liners, floors seen from
  inside, furniture. An interior left on the exterior side is drawn at every
  distance.
- Make small detail its own element or union member, not part of a large one,
  so it can drop. A vent fused into a wall panel stays as long as the panel.
- A dropped opening is carried by the texture from that distance, so a facade
  material should read as windows at a distance.
- A far level can instead be baked concatenated: `LodPolicy::cell =
  Some(LodCell::Side(metres))` (or `LodCell::Whole`) joins every placed piece
  of that level into one batch per cell and binding, so a building costs a few
  entities there however many elements it has. It gives up instancing: every
  copy of a part in that level is its own triangles in memory. The default
  ladder sets no cell; the game picks the level and the size. A cell has no
  storey. Keep the side small against the distance the level starts at (about
  35 m for 250 m): the pieces before it stay drawn until their cell is sure to
  be, so a large cell draws its near pieces twice for longer. A skyline clears
  `part_colliders` and `part_portals` before writing, or the plugin still
  spawns every collider. ADR 0006, amendment of 2026-09-28.
- Occlusion is baked per level. A mesh a nearer level already cooked keeps
  that record, shadows of what a coarser level dropped included; a mesh new
  at a level is baked against what that level draws.
- A kit placed hundreds of times should be `collated`
  (`PartBuilder::collated()`): each placement cooks as one piece per material
  slot, cut, side and zone instead of one per element, and still shares its
  meshes. Mark glazing, lamps and anything a game swaps `standalone` so it
  stays its own piece. A collated part refuses element ids starting
  `collated:` and slots containing `:`. It changes the cooked file only.
- Props follow the level: `BakedBuilding::with_props` gives each level the
  prop level drawn where it starts, `MeshedBuilding::with_props_at(placed,
  distance)` takes one distance and `with_props_seen_from(placed, eye)` each
  prop's own. `from_props` and `with_props` are the nearest level.
- A per-instance `Binding` with parameters becomes a material of its own at
  export (`flatten_overrides`). Distinct values are distinct bakes, so a few
  colours shared across many instances cost less than one per instance.

## Commands

```sh
cargo test -p ashlar                               # domain validation, no native build
cargo test -p ashlar-manifold                      # mesher; a first build compiles Manifold
just preview --scene facade --clay --wireframe     # isolate one part
just preview --scene outpost --screenshot /tmp/outpost.png
just preview --scene outpost --write-example /tmp/outpost.ron
just materials                                     # export the showcase library once
just preview --recipe /tmp/outpost.ron --materials assets/materials/library.materials.ron --graphs assets/materials/graphs.ron
just references --reference-scenes facade,entrance # headless gallery in target/references
just content 512 metropolis                        # bake a scene to assets/buildings/<scene>.ashlar
cargo run --example baked -p ashlar-bevy -- metropolis   # draw it as a game does, levels and all
```

`--frames` bounds a run. The other flags, what reloads and what needs a
restart, and the diagnostic colours of a recipe with no `--materials` are in
[Generate and preview](../../../docs/guide/recipes.md#generate-and-preview)
and [the preview guide](../../../docs/guide/preview.md#screenshots-and-galleries).
A first build needs a C++ compiler, Git and CMake; see
[Native build prerequisite](../../../docs/guide/recipes.md#native-build-prerequisite).

## References

- `references/api.md`: every public type and constructor a part author uses,
  grouped, with signatures and one-line meanings, the footprint, roof, facade
  and layout generators included.
- `references/walkthrough.md`: the facade bay element by element with the
  reason for each decision, then the corporate kit assembled into a tower, an
  annex and a courtyard block.
- `references/validation.md`: every validation error path with its cause and
  fix, then the mesher's failure modes.
