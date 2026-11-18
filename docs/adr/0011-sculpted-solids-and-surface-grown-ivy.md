# ADR 0011: Sculpted solids and ivy grown over a building

Status: accepted, 2026-11-18.

## Context

Everything ashlar could mesh as a solid was a box, a cylinder, an extrusion, a sweep, a loft, a revolve or a hull,
and every boolean over them ran in the kernel.
A gargoyle is none of those.
It has no faces to extrude and no edge to chamfer, and the keep had a parapet with nothing on it.

The one organic solid the workspace did mesh was a rock, and its mesher could not join the booleans.
A rock is a signed distance field meshed on a lattice in `ashlar-organic`, which links no kernel,
and simplified with `meshopt` afterwards.
That simplification can pinch two close walls into an edge four triangles share,
and the kernel refuses a mesh like that as not manifold.
So a rock level cannot be cut by a window or fused into a merge group, and nothing promised it could.

The other half was growth.
A tree is generated alone, on open ground, and a game places it.
Nothing in the workspace could follow a meshed building: climb its walls, wrap a column,
stay out of a doorway and keep its stems clear of the masonry.
`docs/adr/0007-props-cutouts-and-impostors.md` says ashlar does not grow trees,
and that was no longer true of `ashlar-organic` and was not the question here either.
The question was whether a generator could take a meshed building as input and hand back a prop that fits it.

## Decision

### A sculpt is a field in the recipe

A signed distance field is recipe data, `Shape::Sdf { field, edge }`, built with `Geometry::sdf(field, edge)`.
`ashlar::sdf::Sdf` is the field: `sphere`, `ellipsoid`, `capsule`, `round_cone` and `round_box`,
joined by `smooth_union`, `smooth_intersect` and `minus`, placed by `posed`, mirrored by `folded` and roughened by `displaced`.
The value is negative inside and in metres, in the geometry's own frame.
`Sdf::eval` is pure Rust, and `Sdf::check` validates by path with no kernel,
so a server that links `ashlar` alone can read and check a sculpted building.

A field is plain data, so it serialises, validates, hashes through `Geometry::content_hash` and simplifies.
A closure that returned a distance would do none of those.
Validation refuses a field of over 256 nodes or 32 levels,
an `edge` outside 4 mm to 0.5 m,
and a lattice of more than 8,000,000 samples over the field's mesh box at that edge.

### The kernel's level set meshes it

`ashlar-manifold` meshes a `Shape::Sdf` with `Manifold::from_sdf_seq` over `ashlar::sdf::mesh_bounds`,
the field's bounds grown by two edges, negated because the kernel counts positive as inside,
at a vertex tolerance of `edge / 50`.
Validation counts its lattice over the same box.
The sequential mesher is the one used, so the same field gives the same triangles every time.
The solid is then simplified at zero tolerance, which drops the zero-area triangles the level set sometimes leaves
and moves nothing else, and it is made an original so a sculpt used as a cutter marks the faces it cuts.
After that it is an ordinary solid: it can be cut, used as a cutter, unioned into a merge group, arrayed and mirrored.

The kernel's level set came ahead of the rock mesher for one reason.
Manifold builds it to be manifold, and `ashlar-manifold` already links it.
The rock path would have meant moving rock meshing into the content step, which is a stage of its own.

### The ladder coarsens a sculpt by recipe

`Geometry::simplified` takes the field's fine tooling off and widens the edge.
A displacement whose amplitude is under a quarter of the level's feature size is dropped.
Union members and cutters whose middle extent is under the feature size are dropped, as `Shape::Union` already drops thin members.
The edge grows by the level's segment scale, so half the segments is twice the edge and about a quarter of the triangles,
up to 0.5 m.
`Geometry::bounds` of a sculpt is the mesh box and not the field's own, since an extracted vertex can stand an edge past the field.

An element that sets `lod_size` is not run through the thin rule.
It keeps every member and still coarsens the edge, and drops whole once the level's feature size passes its size.
A sculpt made of small members, such as the gargoyle, needs it:
the thin rule at level 1 would strip it to a torso with no head.

### Ivy is grown over a meshed building and ships as a prop

`ashlar_organic::ivy` is the one generator that takes a building.
`IvyHost::from_meshed` reads the exterior pieces of a `MeshedBuilding`, glass left out, as outward-wound triangles,
with a keep-out box round every portal (15 cm past it in its plane, 60 cm either way through the wall) and every room.
`grow_ivy(&spec, &host)` walks seeded stems over that surface and cooks them into a `Prop` in the building's own frame,
to be placed at the identity in the building it was grown on.
Stems are tubes made by the tree generator's own builder, leaves are sprig cards,
`ashlar:ao_sky` is ray traced per vertex against the host and the near level's stems,
and there are three levels.
`IvyHost::new` takes raw triangles and keep-outs for a host that is not a building.

Growth is ray reprojection and not a model of a plant.
A step goes 8 cm along the surface and finds the surface again by ray,
and the three rays tell an inner corner from a plain face and from an outer corner.
Stems stand 6 mm off every face they pass, both faces of an inner corner included,
which is what lets a card of leaves sit on them without fighting the wall for depth.
`OccluderBvh::closest_hit_normal` is the one addition to `ashlar` the walker needs:
the nearest hit with the face's wound normal, over the traversal `closest_hit` already runs.

`ashlar-organic` still links no kernel, no Bevy and does no file IO.
It does not need the kernel, since a host is triangles by the time it gets one.

### No file version moves

A sculpt is a recipe node, and a recipe names its variants in RON, so no existing file reads differently.
The cooked file stays version 4 and the content cache's `FORMAT` stays 12.
Ivy is a prop, and a prop is already a cooked `.ashlar`.

## Alternatives we did not take

- **The rock mesher.** It is closed as cut, and what breaks it is `meshopt` afterwards.
  Unsimplified, it makes about seven triangles per surface cube, several times the level set's count for the same edge.
- **A closure for the field.** It cannot be serialised, validated by path, hashed or simplified.
- **An ivy recipe node.** Ivy needs the meshed building, which a recipe does not have.
  It is a generator over a mesh, as `ashlar::layout` is a generator over a lot.
- **A botanical climbing model.** More than the stage asked, and it would hide what is checkable: whether the ivy conforms.
- **Roots, moss cushions and barnacles.** Ivy alone meets the criteria.
  Moss already ships as strands, and the other two are a generator each with a look of their own to find.

## What it costs

- A sculpt costs about `5.3 * A / edge²` triangles for a surface of area `A`, measured, and not the `1.15` the design assumed.
  The edge is a lattice spacing that bounds the longest triangle edge, and the mean edge is well under it.
  The showcase gargoyle at 0.018 m would have been 18,740 triangles, so it is meshed at 0.028 m, where it is 7,366.
  Two of them add about 11,700 triangles to a keep of about 39,300.
- The field is a bound and not a distance.
  An ellipsoid, a blend and a displacement answer under the true distance, and a displaced field is not 1-Lipschitz.
  The bounds the mesher relies on are grown to cover that, and a test samples thin ellipsoids under a wide blend and a displacement metres past the box.
  The first build of the ellipsoid failed that test: far off a thin ellipsoid's plane its value fell to a tenth of the distance,
  so a blend went negative a metre outside its box and the mesher closed it on the lattice.
  Outside, it now answers at least the distance to its bounding ball.
- The level set is not always clean.
  It left a zero-area triangle at some edges and not at the next, which a solid meshed alone refuses and a merge group drops,
  so whether a sculpt baked depended on its edge and on whether it was grouped.
  The zero-tolerance simplify fixes that, and a test meshes the beast alone at every 2 mm from 0.024 to 0.072 m.
  What it does not fix is a pinch: at some edges the kernel keeps two vertices at one position where two thin sheets touch,
  and extraction welds them into one point shared by two fans.
  The mesh is still closed, but its Euler characteristic is odd and a shading normal at the pinch averages two fans.
- Determinism is held on one machine, as for every generator.
- Ivy needed a repair after review found it failing its own acceptance test.
  At an inner corner the first walker put a tube centre 2 mm off the face it had left, so the ring sank into the stone,
  and a stem walked back into the wedge under a course instead of out along the underside.
  The walker now reflects its direction away from the face it left, puts a centre the same distance off both faces,
  pushes every centre clear of every face within reach, refuses a step into a slot too narrow for the thickest tube
  and skips a root that stands inside a solid.
  The crate's own tests hold each of those, and the four showcase conformance tests pass.
- `IvyNode` has a public field `corner`, the normal of the face a step left, because the centre in an inner corner needs it.

## What this does not do

- The rocks are as they were, and so are their known gaps: the crag's soft faces, scree that reads as prisms, and four-triangle edges at some levels.
  A rock still cannot be cut by the kernel.
- Roots, moss cushions, barnacles, and named presets for sea caves, statues or gnarled roots.
  The vocabulary can author them; only the gargoyle is authored.
- Ivy that hangs, trails or shades its own leaves.
  Its occlusion is against the host and the near level's stems, and the prop has no collider.
- A sculpt's own UVs.
  It takes its element's `UvMode`, `Triplanar` by preference, so a texture with a direction shows a seam where the dominant axis changes.
  Its shading normals are the extracted mesh's, not the field's gradient.
- A lobed ivy leaf.
  The ivy wears the broadleaf sprig, darker and with no autumn in it, which reads as dense creeper and not as *Hedera*.
- A web demo scene or a content-step file for the carved keep.
  The preview's `ivy-keep` scene shows it, and adding a web scene would move `tools/web-probe/budgets.ron` for no gain against the criteria.
- Ivy that follows a changed building.
  A host is read once, so a building that changes is grown over again.

## Consequences

- `Shape` has a variant `Sdf`, and `ashlar::sdf` is a new public module.
  `Shape` is `#[non_exhaustive]`, so a game's `match` already has a wildcard, and a backend that does not implement the variant refuses it by path.
- `ashlar-manifold` has one new arm and one new private module, `sdf`.
- `ashlar-organic` has a public module `ivy`: `IvySpec`, `IvyHost`, `KeepOut`, `grow_ivy`, and `grow_stems` with the node types for tests that read where stems went.
- The showcase has `carving` (the gargoyle), `ivy` (the keep's spec and `front_roots`), `keep::carved` (the keep with two gargoyles fused into its parapet through the roof's merge group)
  and the material `showcase:ivy-leaves`.
- The preview's `ivy-keep` scene is the worked example: `just preview --scene ivy-keep`.
- The tests are `crates/ashlar/tests/{sdf,occluder_hits}.rs`, `crates/ashlar-manifold/tests/sdf.rs`, `crates/ashlar-organic/tests/ivy.rs`,
  and `examples/showcase/tests/{carving,ivy}.rs`, which grows ivy over the stone keep, the timber cottage, the villa and the stone bridge.
