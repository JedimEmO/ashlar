# ashlar builder API surface

Everything below is exported from the `ashlar` crate root unless a module is
named. Positions are `ashlar::glam::DVec3` and rotations `DQuat`; use the
re-exported `glam` so recipe vectors and consumer vectors are one type.

## Geometry expressions

`Geometry { shape: Shape, pose: Pose }` is a solid expression with a
placement applied after evaluation. `Shape` is `#[non_exhaustive]`.

| Constructor | Meaning |
| --- | --- |
| `Geometry::cuboid(size: [f64; 3]) -> Geometry` | Axis-aligned box from the origin to `size`. Every extent positive. |
| `Geometry::chamfered_cuboid(size: [f64; 3], bevel: f64) -> Geometry` | Box with planar edge and corner chamfers that keeps its outer bounds. `0 < bevel < min(size) / 2`. |
| `Geometry::cylinder(radius: f64, height: f64, segments: u32) -> Geometry` | Cylinder on the Y axis from Y=0 to Y=height; `segments >= 3`. |
| `Geometry::extrude(profile: impl IntoIterator<Item = [f64; 2]>, depth: f64) -> Geometry` | Simple polygon in X/Z, either winding, extruded from Y=0 to Y=depth. |
| `Geometry::revolve(profile: impl IntoIterator<Item = [f64; 2]>, segments: u32) -> Geometry` | Simple polygon of `[radius, height]` pairs, radius never negative, turned a full circle about Y: domes, pods, tanks, flared towers. Concave is fine; a vertex at radius zero closes the solid on the axis. `segments >= 3`, within the mesher's segment budget. |
| `.placed(self, pose: Pose) -> Geometry` | Set this node's placement in its parent frame. |
| `.subtract(self, cutter: Geometry) -> Geometry` | Wrap in `Shape::Difference { solid, cutters: vec![cutter] }` with identity pose. Faces the cutter created carry cut provenance. |
| `.union(self, other: Geometry) -> Geometry` | `Shape::Union` of two solids; no cut faces of its own. |
| `Geometry::union_all(solids: impl IntoIterator<Item = Geometry>) -> Geometry` | One kernel union over the whole group; at least two solids. |
| `.arrayed(self, count: u32, step: Pose) -> Geometry` | `count` fused copies, copy `n` with `step` composed `n` times; `1 ..= MAX_ARRAY_COUNT` (1024). |
| `.mirrored(self, plane: MirrorPlane) -> Geometry` | The reflection alone, winding corrected. Union with the original for symmetry. |
| `.check(&self) -> Result<(), ValidationError>` | Validate a bare expression with the path `geometry`. |
| `.cut_material(self, slot: impl Into<String>) -> Geometry` | On a cutter only: the slot its exposed faces wear, ahead of the element's cut slot. |
| `.portal(self, id: impl Into<String>) -> Geometry` | On a cutter only, and not under an array or mirror: publish the opening as a portal rectangle. |
| `.cutters(&self) -> Vec<&Geometry>` | Cutter roots in depth-first order; index `k` is `FaceOrigin::Cutter(k)`. |
| `Geometry::hull(points) -> Geometry` | Convex hull of 4 to `MAX_HULL_POINTS` points that are not coplanar. |
| `Geometry::sdf(field: Sdf, edge: f64) -> Geometry` | `Shape::Sdf`: a signed distance field meshed by the kernel's level set. `edge` in `0.004 ..= 0.5` m is the lattice spacing; about `5.3 * area / edge²` triangles; at most 8,000,000 lattice samples. |
| `Geometry::ball(radius: f64, rings: u32) -> Geometry` | A hull of generated points, centred on the origin; never a kernel sphere. |
| `Geometry::extrude_profile(profile: Profile2D, depth: f64)`, `revolve_profile(profile, segments)` | Extrusion and revolve over a `Profile2D`. |
| `Geometry::revolve_arc(profile, segments, sweep: f64)` | A revolve of plain points through `sweep` degrees, not a full turn. |
| `Geometry::sweep(profile, path)`, `sweep_closed(profile, path)`, `sweep_tapered(profile, path, scale_end, twist_degrees)` | Sweep plain `[x, y]` points along plain `[x, y, z]` points. Refused: turns over about 133 degrees, local folds and tangles, and a closed sweep that tapers or twists by less than whole turns. |
| `Geometry::sweep_curve(profile: Profile2D, spine: Spine3D)`, `sweep_curve_closed(..)` | The same over a `Profile2D` and a `Spine3D`. |
| `Geometry::sweep_section(section: impl IntoIterator<Item = [f64; 3]>, run: [f64; 3])` | A closed outline given in part space, on a plane square to `run`, swept from where it lies; its intrinsic U is metres along `run`. For timber members whose grain must run along them. |
| `Geometry::facets(quads: impl IntoIterator<Item = [[f64; 3]; 4]>)` | `Shape::Facets`: one-sided flat quads, two triangles each, corners anticlockwise seen from the front. Planar and convex; root-only, never cut, joined or a collider; `standalone` in a merged building. For a far stand-in's faces. |
| `Geometry::loft(stations)`, `loft_closed(stations)` | Skin `LoftStation { pose, profile }`s (`LoftStation::at_y`, `at_z`); stations of different counts keep every corner. Refused: folds, tangles, a merged ring over 1024 vertices. |
| `Geometry::chain_along(&spine, link_length, link_width, wire_radius, wire_segments) -> Result<Geometry, ValidationError>` | Links along a spine; `link_width > 4 * wire_radius`. |
| `.intersect(self, other: Geometry) -> Geometry` | `Shape::Intersection`: what both solids share, by the kernel's floating-point boolean. |
| `.tapered(axis, range, scale_start, scale_end, max_edge)`, `.twisted(axis, range, angle_degrees, max_edge)`, `.bent(axis, bend_dir, range, angle_degrees, max_edge)`, `.sculpt_wobble(amplitude, frequency, seed, max_edge)`, `.deform(deformer, max_edge)` | `Shape::Deform`: the kernel splits edges longer than `max_edge` (`0.0` for none), then warps. `sculpt_wobble` needs `amplitude * frequency <= 0.22`. |
| `.with_cap_bevel(self, bevel: CapBevel) -> Geometry` | Chamfer (`CapBevel::chamfer(size)`) or fillet the caps of a cylinder or extrusion; anything else is unchanged. |
| `.bounds(&self) -> Option<[DVec3; 2]>` | Conservative box without evaluating; tight for an unrotated primitive. |

`Shape` variants, for reading or constructing raw data: `Cuboid { size }`,
`ChamferedCuboid { size, bevel }`, `Cylinder { radius, height, segments, bevel }`,
`Extrusion { profile, holes, shape_2d, depth, bevel }`,
`Sweep { profile, shape_2d, path, spine_3d, closed, scale_end, twist_degrees }`,
`Loft { stations, closed }`,
`Revolve { profile, shape_2d, segments, sweep }`, `Hull { points }`, `Sdf { field: Sdf, edge }`,
`Difference { solid: Box<Geometry>, cutters: Vec<Geometry> }`,
`Union { solids: Vec<Geometry> }`, `Intersection { solids: Vec<Geometry> }`,
`Deform { solid: Box<Geometry>, deformer: Deformer, max_edge }`,
`Array { solid: Box<Geometry>, count: u32, step: Pose }`,
`Mirror { solid: Box<Geometry>, plane: MirrorPlane }`.

`Profile2D` constructors: `rect`, `centered_rect`, `rounded_rect`, `circle`,
`ellipse`, `regular_polygon`, `star`, `fluted_circle`,
`arch(width, wall_height, rise, ArchStyle::{Round, Pointed, Ogee}, segments)`
(a pointed arch needs `rise >= width / 2`), `polygon`, `corners` (`Corner2D`)
and `path` (`Segment2D`); then `offset_by`, `hollow`, `with_hole`,
`with_fillet_all`, `with_chamfer_all`, `translated`, `with_join`.
`Spine3D` variants: `Polyline { points }`, `Arc3Pt`, `Catenary`, `QuadBezier`,
`CubicBezier`, `Helix`.

`MirrorPlane::new(axis: Axis, offset: f64)` names a plane perpendicular to
`axis` crossing it at `offset` metres. `Axis` is `X`, `Y` (default) or `Z`,
with `unit()`, `index()` and `tangents()` helpers.

## Poses

`Pose { translation: DVec3, rotation: DQuat }`, `Copy`, default identity.

| Function | Meaning |
| --- | --- |
| `Pose::at(translation: [f64; 3]) -> Pose` | Translate without rotating. |
| `.rotated(self, rotation: DQuat) -> Pose` | Set an absolute unit-quaternion rotation. |
| `.transform_point(self, point: DVec3) -> DVec3` | `translation + rotation * point`. |
| `.compose(self, local: Pose) -> Pose` | Express `local` in this pose's parent: self then local. |
| `.inverse(self) -> Pose` | The placement that undoes this one. |

## Elements

`Element { id, geometry, material_slot, cut_material_slot: Option<String>, uv: UvMode, collision: Collision }`.

| Function | Meaning |
| --- | --- |
| `Element::new(id: impl Into<String>, geometry: Geometry, slot: impl Into<String>) -> Element` | A named solid on a material slot; `Planar` UVs, no collision. |
| `.cut_material(self, slot: impl Into<String>) -> Element` | Bind faces created by cutters to a second slot; the mesher splits the element into outer and cut batches. |
| `.uv(self, mode: UvMode) -> Element` | Choose the texture projection. |
| `.collision(self, collision: Collision) -> Element` | Declare a static proxy derived by the mesher. |
| `.standalone(self) -> Element` | Keep this element its own mesh in a merged building, and its own piece in a collated part. |
| `.far(self) -> Element` | Keep this element at every level of detail however thin it is: lights, neon, signs. An opening in it still closes where its fill goes. |
| `.lod_size(self, metres: f64) -> Element` | Judge this element as `metres` at every level: kept whole where `min_feature <= metres`, dropped beyond. Finite, at least zero, not with `far`. |
| `.stand_in(self, stand_in: StandIn) -> Element` | Draw this element only where `min_feature > stand_in.from`, in place of the elements of its part it replaces (`StandIn::from_size(metres).replacing(ids)`), which are drawn only up to that size. No collider, no portal. |
| `.occlusion(self, occlusion: Occlusion) -> Element` | Multiply the ambient occlusion and sky visibility the cooked writer bakes on this element (`Occlusion::new(ambient, sky)`, each `0..=1`). |
| `.interior(self) -> Element` | Declare `Side::Interior`; a group is split by binding and side. |
| `.on_joint(self, id: impl Into<String>) -> Element` | Move with the part's joint `id`; also makes the element standalone. Not with a fracture, and no collider on a swing. |
| `.fracture(self, fracture: Fracture) -> Element` | Break into shards cut at bake time (`Fracture::new(seed: u64, cells: u32, slot)`, 2 to 32 cells, the broken faces wearing `slot`); also makes the element standalone. |
| `.is_dynamic(&self) -> bool` | On a joint or fracturable: moved or swapped at run time. |
| `.slot_for(&self, origin: FaceOrigin) -> &str` | The slot a face wears: cutter slot, cut slot, main slot. |

`UvMode` is `#[non_exhaustive]`: `Planar` (default, per-face frame and origin),
`Box` (part axes, shared origin, foreshortens angled faces),
`Cylindrical { axis: Axis }` (arc length along U, height along V, one seam),
`Triplanar` (`Box` without the back-face mirroring),
`Slope` (courses level on a sloped face; roofing),
`Intrinsic` (a sweep's or loft's own UVs: arc length in metres along U, the
profile perimeter normalised to 0..1 along V) and
`TrimBand { v_min, v_max, u_scale }` (those mapped into one trim-sheet band,
a triangle at a time).

## Parts

`Part { id, elements: Vec<Element>, sockets: Vec<Socket>, joints: Vec<Joint> }`.

| Function | Meaning |
| --- | --- |
| `Part::builder(id: impl Into<String>) -> PartBuilder` | Start a reusable definition. |
| `PartBuilder::element(self, element: Element) -> PartBuilder` | Append a solid. |
| `PartBuilder::socket(self, socket: Socket) -> PartBuilder` | Append an attachment frame. |
| `PartBuilder::joint(self, joint: Joint) -> PartBuilder` | Append a joint its elements may move with. |
| `PartBuilder::build(self) -> Result<Part, ValidationError>` | Validate names, geometry, socket poses and joints under `parts[id]`. |
| `Part::joint(&self, id) -> Option<&Joint>` | Look up a joint. |

## Joints

`Joint { id, frame: Pose, kind: JointKind, initial: f64, closes: Vec<String> }`, in
`ashlar::joint` and at the root. The frame is the pivot and axes in part space.
Position zero is the authored geometry, and for a door, a gate or a slider that is shut.

| Function | Meaning |
| --- | --- |
| `Joint::hinge(id, frame: Pose, axis: Axis, limits: [f64; 2]) -> Joint` | Turns about `axis` between `limits` radians; the limits hold zero and span at most a whole turn. |
| `Joint::slider(id, frame, axis, range: [f64; 2]) -> Joint` | Slides along `axis` between `range` metres; holds zero, at most 50 m. |
| `Joint::rotor(id, frame, axis, speed: f64) -> Joint` | Turns without limit at `speed` rad/s once spawned, at most 20 either way. |
| `Joint::swing(id, frame, max_angle: f64) -> Joint` | Sways in the wind about the frame's +X (the rod), -Y down, drawn by the vertex shader; `max_angle` in `(0, SWAY_MAX_ANGLE]` (0.35). Rigid. |
| `.flexing(self) -> Joint` | A swing that bends, its angle growing from zero at the rod to `max_angle` at its lowest vertex. |
| `.starting_at(self, position: f64) -> Joint` | Where a spawned building stands it: within the limits, any angle for a rotor, zero for a swing. |
| `.closing(self, portal: impl Into<String>) -> Joint` | Shut that portal id while at zero (hinge and slider). The cook resolves it to the nearest placed portal within `CLOSES_REACH` (2 m) of the pivot, or refuses the bake. The portal culler never hides a closing joint's elements. |
| `.pose_at(&self, position: f64) -> Pose` | `frame ∘ kind.motion(position)`; a part-space point of a jointed element moves by this composed with `frame.inverse()`. |
| `JointKind::motion(&self, position) -> Pose`, `.limits() -> Option<[f64; 2]>`, `.shuts() -> bool` | The motion in the joint frame; a hinge's or slider's limits; whether it can shut a portal. |

## Fracture

`ashlar::fracture` describes the shards; `ashlar_manifold::fracture(building, mesher)`
meshes them, and `ashlar_manifold::bake` calls it once.

| Type or function | Meaning |
| --- | --- |
| `Fracture { seed: u64, cells: u32, slot: String }` | How an element breaks; `Fracture::new(seed, cells, slot)`. |
| `fracture::cells(bounds: [DVec3; 2], fracture: &Fracture) -> Vec<FractureCell>` | Seeded Voronoi cells over the element's bounds; same input, same bits. |
| `fracture::shard_geometry(geometry, bounds, cell, slot) -> Geometry` | The element less one box cutter per cell plane, each `.cut_material(slot)`, after the element's own cutters. |
| `fracture::volume_and_centroid(mesh: &TriangleMesh) -> (f64, DVec3)` | Of a closed mesh. |
| `Shard { meshes, hull: ConvexSolid, centroid, volume }`, `ElementFracture { element, shards }` | One element's shards in part space; `BakedBuilding::fractures` holds them per part id. |

## Sockets

`Socket { id, pose }`. `Socket::new(id: impl Into<String>, pose: Pose) -> Socket`
records a frame relative to the part origin. By convention the frame's +Z
points outward from the part. Sockets are metadata until an instance attaches
to one; the same type names a `GroundingSpec` entrance.

`Socket` also has `surface: Option<SocketSurface>`, skipped in RON when `None`.
`Socket::surface(id, pose, surface)` makes one things stand on.
`SocketSurface::new([across, deep])`, `.clear(headroom)`, `.holding(kinds)`:
a rectangle in the socket's XZ plane centred on its origin, +Y up, +Z front,
an optional headroom, and the kinds it takes (empty takes anything). Validated
at `parts[{p}].sockets[{s}].surface.size` and `.clear`. The cooked file lists
every surfaced socket of every placed instance in `CookedBuilding::sockets`.

An attachment is stored in the public field `instance.attach` as
`Option<Attachment { socket, target, target_socket, facing }>`, where `facing`
is `Opposed` (the attached part turns half a turn about the socket Y axis) or
`Aligned` (frames coincide). Neither `Attachment` nor `Facing` is re-exported
from the crate root, so they are read through `instance.attach` and set only
by `attach` and `attach_aligned`.

## Instances

`Instance { id, part, pose, attach: Option<Attachment>, materials: BTreeMap<String, Binding> }`.

| Function | Meaning |
| --- | --- |
| `Instance::new(id: impl Into<String>, part: impl Into<String>) -> Instance` | Reference a part by id at the identity pose. |
| `.placed(self, pose: Pose) -> Instance` | Set an absolute pose; clears any attachment. |
| `.attach(self, socket, target, target_socket) -> Instance` | Derive the pose so this part's socket faces the target instance's socket. All three arguments `impl Into<String>`. |
| `.attach_aligned(self, socket, target, target_socket) -> Instance` | Derive the pose with the two socket frames coincident. |
| `.material(self, slot, material) -> Instance` | Override one slot with a key and no parameters. |
| `.group(self, id: impl Into<String>) -> Instance` | Name a declared merge group; none means the building. |
| `.binding(self, slot, binding: Binding) -> Instance` | Override one slot with a key and graph parameter values. |
| `.stand_in(self, stand_in: StandIn) -> Instance` | Draw this placement only past `stand_in.from`, in place of the building's instances it replaces. `StandIn::casting_shadow()` lets a renderer cast it alone in their place at every distance. |

Resolution formula, from `BuildingRecipe::build`: with `own` the attaching
socket's pose and `other` the target socket's pose,
`pose = target.pose.compose(other.compose(facing)).compose(own.inverse())`,
where `facing` is the identity for `Aligned` and a half turn about Y for
`Opposed`.

## Building and recipe

`BuildingRecipe { version: u32, id, grid: Option<f64>, parts: Vec<Part>, instances: Vec<Instance>, materials: BTreeMap<String, Binding> }`
is the editable, Serde-facing form; `SCHEMA_VERSION` is 1.

| Function | Meaning |
| --- | --- |
| `Building::builder(id: impl Into<String>) -> BuildingBuilder` | Start an assembly. |
| `BuildingBuilder::grid(self, metres: f64)` | Record an editor hint; snaps nothing. |
| `BuildingBuilder::part(self, part: Part)` | Register a definition; unused parts are allowed and skipped by the mesher. |
| `BuildingBuilder::instance(self, instance: Instance)` | Place a part; forward references resolve at build. |
| `BuildingBuilder::material(self, slot, material)` | Default binding for a slot. |
| `BuildingBuilder::binding(self, slot, binding: Binding)` | Default binding with parameter values. |
| `BuildingBuilder::merged(self)` | Union elements by group instead of drawing parts; gives up instancing. |
| `PartBuilder::collated(self)` | Cook each placement as one piece per slot, cut, side and zone (`collated:<slot>...`); keeps instancing. Refuses element ids starting `collated:` and slots holding `:`. |
| `BuildingBuilder::group(self, group: MergeGroup)` | Declare a group; `MergeGroup::new(id).storey(n)`. |
| `BuildingBuilder::room(self, room: Room)` | Declare a box volume, or a prism with `with_outline`; `Room::new(id, size).placed(pose).group(id).portal(id)`. |
| `BuildingBuilder::build(self) -> Result<Building, ValidationError>` | Validate the whole assembly and resolve attachments. |
| `BuildingRecipe::build(self) -> Result<Building, ValidationError>` | The same validation over loaded data. |
| `Building::recipe(&self) -> &BuildingRecipe` | Read the validated data. |
| `Building::into_recipe(self) -> BuildingRecipe` | Edit, then `build()` again. |
| `Building::part(&self, id) -> Option<&Part>` | Look up a definition. |
| `Building::instance(&self, id) -> Option<&Instance>` | Look up a placement, with its resolved pose. |
| `Building::material(&self, instance_id, slot) -> Option<&str>` | Effective key: instance override, else palette. |
| `Building::binding(&self, instance_id, slot) -> Option<&Binding>` | Effective binding, never a merge of the two. |
| `Building::bindings(&self)` | Every `(instance, slot, &Binding)` the parts actually draw, cut slots included. |

`ValidationError { path: String, reason: String }` displays as `path: reason`.

## Material binding

| Type or function | Meaning |
| --- | --- |
| `Binding { material: String, params: BTreeMap<String, ParamValue> }` | One slot's key plus overridden graph parameters. Serializes as the bare key when `params` is empty. |
| `Binding::new(material: impl Into<String>) -> Binding` | Key alone. `From<&str>` and `From<String>` do the same. |
| `.param(self, name: impl Into<String>, value: ParamValue) -> Binding` | Override one parameter. |
| `.is_plain(&self) -> bool` | No overrides. |
| `ParamValue` | `Float(f32)`, `Color([f32; 3])` linear RGB, `Int(i32)`, `Bool(bool)`; `is_finite()`. |
| `MaterialLibrary { materials: BTreeMap<String, MaterialDefinition> }` | Key to definition; `check_for(&self, building: &Building)` validates every binding a building draws. |
| `MaterialDefinition` | `base_color`, `roughness`, `metallic`, `emissive`, `tile_metres: [f32; 2]`, `tile_scale: Option<f32>` (declares a deliberate scale of the graph's own repeat), `uv_offset`, `surface: Surface`, `strands: Option<StrandSettings>`, `alpha: Alpha` (`Opaque` or `Mask { cutoff }`), `double_sided: bool`, `diffuse_transmission: f32` (the last three skipped when default); `check(&self, path)`. |
| `Surface` | `Plain`, `Files { base_color, normal, orm, height, emissive, baked_from }`, `Graph(Bake)`, `Shader { graph, params }`. Only the last two accept parameter overrides. |
| `Bake { graph, params, resolution }` | Resolution a power of two in `256 ..= 4096`. |

## Signed distance fields

`ashlar::sdf::Sdf` (re-exported as `ashlar::Sdf`) is `#[non_exhaustive]`, negative inside, in metres.

| Call | What it makes |
| --- | --- |
| `Sdf::sphere(centre, radius)`, `Sdf::ellipsoid(centre, radii)`, `Sdf::capsule(a, b, radius)` | Primitives. A capsule with `a == b` is a sphere. |
| `Sdf::round_cone(a, b, radius_a, radius_b)` | A cone with spherical ends; the radii must differ by less than `|b - a|`. |
| `Sdf::round_box(centre, half_extents, rounding)` | Axis-aligned, every edge rounded; `rounding <= min(half_extents)`. |
| `Sdf::smooth_union(members, blend)`, `Sdf::smooth_intersect(members, blend)` | Two or more members over `blend` metres (`0.0` is hard), folded left to right. |
| `.minus(self, cutters, blend)` | The field less each cutter, at least one. |
| `.posed(self, pose)`, `.folded(self, axis, offset)` | A rigid pose; a mirror across `axis = offset` that draws the positive half and its reflection. |
| `.displaced(self, amplitude, wavelength, octaves, seed)` | Value noise: `amplitude <= 0.25 * wavelength`, `wavelength >= 0.01`, `octaves` 1 to 6. |
| `.eval(&self, p: DVec3) -> f64`, `.bounds()`, `.node_count()`, `.check(path)`, `.simplified(min_feature)` | Evaluate, a conservative box, size, validate by path, and the field a level of that feature size draws. |

`ashlar::sdf` also has `mesh_bounds(field, edge)`, `sample_count(bounds, edge)` and the limits
`MIN_SDF_EDGE`, `MAX_SDF_EDGE`, `MAX_SDF_NODES` (256), `MAX_SDF_DEPTH` (32), `MAX_SDF_SAMPLES` and `MIN_SDF_RADIUS`.

## Grid solids, cloth and cushions

| Call | What it makes |
| --- | --- |
| `Geometry::grid(points: Vec<[f64; 3]>, columns: u32, back: GridBack)` | `Shape::Grid`: a closed solid from a row-major grid. |
| `GridBack::Thickness(f64)`, `GridBack::Surface(Vec<[f64; 3]>)` | A sheet thickened behind its front, or a shell closed by a second grid on the same border. |
| `.with_grid_uvs(uvs: Vec<[f64; 2]>)` | Rest-space UVs, one a point; on any other shape validation refuses it at `{path}.uvs`. |
| `Geometry::rounded_box(size: [f64; 3], radius, segments)` | A box from the origin to `size`, every edge rounded; the caps' fillet is 0.9 of `radius`. |
| `ashlar::grid::{tessellate, subsampled, rest_uvs, front_normals, crossing_triangles, GridUvField}` | The tessellation the backend and the UV field share, the ladder's subsampling, and the crossing test. |
| `ashlar::grid::{MAX_GRID_POINTS, MIN_GRID_THICKNESS, MAX_GRID_THICKNESS, MIN_GRID_EDGE}` | 40,000 points; 0.5 mm; 0.1 m; 0.1 mm. Not re-exported at the root. |
| `ashlar_cloth::drape(&ClothSpec) -> Result<Draped, ValidationError>` | A sheet of `size` at `spacing` (0.01 to 0.2 m, at most 20,000 particles) from `start`, with `folds`, `pins`, `colliders`, `thickness`, `stretch`, `bend`, `friction`, `rumple`, `gravity`, `steps` (of 1/120 s) and `iterations`. |
| `Draped { columns, rows, points, uvs, thickness, report }`, `.geometry()` | The front surface as solved, and the thickened grid. `report` is `DrapeReport { penetration, stretch, closest, residual }`. |
| `Pin::Edge { edge, along, to }`, `Pin::Point { at, to }`, `Edge::{Left, Right, Near, Far}` | A run of an edge laid along a segment (shorter gathers it), or one point. |
| `Collider::{RoundBox, Capsule, Plane, Field}`, `Fold { through, direction, gap }`, `Rumple { amplitude, wavelength }` | What it falls on, a fold made before it falls, seeded bumps. |
| `ashlar_cloth::cushion(&CushionSpec) -> Result<(Geometry, Vec<[f64; 3]>), ValidationError>` | A shell of `size`, `corner`, `height`, `edge`, `fullness`, `pinch`, `dents`, `tufts`, `tuft_depth`, `slump`, `resolution`, `wrinkle` and `seed`, and its seam path. The default is a 60 x 40 x 14 cm pillow. |

## Things

`ashlar::{ThingMeta, ThingLook, ThingRef, SocketSurface, CookedSocket, ThingFile}` are the data;
`BuildingBuilder::thing(ThingRef)` lists a loose thing by reference and `Building::things()` reads them back.
`ashlar_things` is the machinery: `Family` (`id`, `kind`, `class`, `params`, `states`, `variants`, `footprint`, `make`), `Thing { part, meta }`,
`Kit::new().with(family).role("book", "village:book")`, `ThingClass::{furniture, small, tiny}`, `ThingRequest` (`seeded`, `with_param`, `with_state`, `key`, `stream`, `resolve`),
`Arrangement::{Row, Stack, Settings, Single, Scatter, Pile, Lean, Hang, Fill}`, `dress`, `on_surface`, `by_hand`, `Overrides`, `check(placements, kit, building, rooms)` and
`apply(building, placements, kit, rooms, dir, dispose) -> Dressed`, with `Disposition::{Merged, Instanced, Unique}`.
`Family::{hook, surfaces}`, `Kit::{role_params, params_of}` and the states `REST`, `UPRIGHT`, `FLAT`, `LEANING`, `HUNG` are how a family says what hangs from it and what stands on it.
`dress_floors`, `dress_walls`, `dress_contents`, `floor_plan`, `walkable`, `overlaps` and `outside_rooms` dress and hold a room after the furnisher, by `FloorRule`, `WallRule` and `ContentRule`, which a `Household`, `Occupation`, `When`, `Ruled` and `select` choose between.
`Lot`, `Ground`, `YardRule`, `dress_lot` and `along` dress a yard, and `RunSpec`, `lay_run`, `build_run`, `boundary_run` and the `RunStyle` trait lay a fence, wall or railing.
`apply_with(building, placements, kit, rooms, &ApplyOptions { dir, exposure, twins }, dispose)` bakes each loose file under an `Exposure` and writes its `Twin`s; `apply` is it under `Exposure::OPEN`.
`ashlar_cloth::{hang, hang_ladder, HangSpec, Weight, Hold}` hang a sheet, and `Spine3D::filleted(corners, radius, segments)` rounds a polyline's corners.

## Collision

`Collision` is `#[non_exhaustive]`: `None` (default), `Bounds` (axis-aligned
box of the evaluated solid in part space), `Hull` (convex hull).

`ConvexSolid { vertices: Vec<DVec3> }` is what a backend hands back:
`ConvexSolid::from_bounds(min, max)`, `.bounds() -> Option<[DVec3; 2]>`,
`.placed(&self, pose) -> ConvexSolid`.

## Footprints, roofs, facades and generated buildings

Reached by module path, not from the crate root: `ashlar::footprint`, `ashlar::skeleton`, `ashlar::roof`,
`ashlar::facade` and `ashlar::layout`. Only `Footprint`, `FootprintEdge` and `slope_uvs` are also at the root.
Plan points are `[x, z]` metres, and a counter-clockwise ring has the solid on its left.

| Type or function | Meaning |
| --- | --- |
| `Footprint::new(outer: impl IntoIterator<Item = [f64; 2]>) -> Result<Footprint, ValidationError>` | A simple polygon, normalised counter-clockwise. At most 256 vertices over all rings, edges of 5 cm or more, corners of 5 degrees or more. |
| `Footprint::with_holes(outer, holes: impl IntoIterator<Item = Vec<[f64; 2]>>)` | The same with holes, normalised clockwise, each strictly inside and clear of the others. |
| `Footprint::rect(min: [f64; 2], size: [f64; 2])` | A rectangle; edges number bottom, right, top, left. |
| `.outer()`, `.holes()`, `.ring(r)`, `.ring_count()`, `.edges()`, `.edge(ring, index)`, `.area()`, `.bounds()`, `.contains(p)`, `.interior_angle(ring, vertex)` | Reading it. `FootprintEdge` has `length()`, `direction()`, `inward()`, `yaw()` and `inward_distance(p)`. |
| `.simplified()`, `.offset(inward)`, `.offset_edges(&[Vec<f64>])`, `.chamfered(min_angle, cut)`, `.transformed(yaw, translation)`, `.principal_yaw()` | Ring operations. `offset` is negative to grow; refusals are at `footprint.offset` and `footprint.chamfer`. |
| `footprint::{split_ring, rings_overlap, clean_ring, ring_contains, ring_area, ring_is_simple, line_intersection}` | The same on plain unclosed `Vec<DVec2>` rings. |
| `skeleton::straight_skeleton(&Footprint) -> Result<StraightSkeleton, ValidationError>` | `StraightSkeleton { nodes, arcs, faces, max_time }`, one `SkeletonFace` per edge; `.face(EdgeRef)`, `.wavefront(time)`. |
| `FootprintRoof::hip(id, footprint, pitch)` / `mansard(id, footprint, lower, run, upper)` | A roof builder; pitches in radians. Hip 5 to 75 degrees; mansard lower 45 to 80, upper 5 to 45. |
| `.gable(edge)`, `.overhang(m)`, `.deck(m)`, `.gable_wall(m)`, `.slots(roof, wall, trim)`, `.ridge_height()`, `.build() -> Result<Part, ValidationError>` | Gable ends count `Footprint::simplified`'s edges and need a triangular hip end. Defaults: overhang 0.35 m (0 to 1.5), deck 0.16 m (0.02 to 0.5), gable wall 0.28 m (0.05 to 1), slots `roof`, `facade`, `trim`. Element ids: `slab_{ring}_{edge}_{tier}_{piece}`, `soffit_{ring}_{edge}`, `cap_{n}`, `curb_{n}`, `fascia_{n}`, `barge_{edge}`, `gable_{edge}`. |
| `RoofSpec::{Hip { pitch }, Gable { pitch, ends }, Mansard { lower, run, upper }}` and `.roof(id, footprint) -> FootprintRoof` | Serde-facing; `Gable`'s `ends` count the footprint as given. |
| `UvMode::Slope`, `slope_uvs(points: [DVec3; 3]) -> Option<[[f64; 2]; 3]>` | Courses level on a sloped face, U along the level and V up the slope; a flat face falls back to `triplanar_uvs`. |
| `Room::with_outline(self, outline: impl IntoIterator<Item = [f64; 2]>)`, `Room::outline` | A plan in the room's frame, counter-clockwise, inside `size`; `Room::contains` then tests the prism. |
| `RoomSpec::polygon(id, points, wall_slot, floor_slot, ceiling_slot)`, `floorplan::{WallRun, wall_runs(&[RoomSpec])}` | A polygon room, and the wall runs a plan decomposes into, which an opening must fit. |
| `FacadeGrammar { modules, rows, tiers }`, `Module { id, width: ModuleWidth }`, `ModuleWidth::{Fixed(f64), Stretch { min, max }}` | A length solver. Only a `Stretch` module takes slack. |
| `Row { id, terms: Vec<Term>, symmetric }`, `Term::{One(module), Repeat { module, min, max }}`, `Tier { id, height, count: TierCount, rows: EdgeRows }`, `EdgeRows { default, by_edge }` | Rows tried in order; the first that fits an edge wins. |
| `.validate()`, `.resolve_row(row, length) -> Result<Vec<Slot>, _>`, `.stack(fill) -> Result<Vec<TierSlot>, _>`, `.place(&BTreeMap<String, Vec<FacadeEdge>>, fill) -> Result<Vec<Placement>, _>` | `FacadeEdge::along(id, a, b, y)` builds an edge; `facade::instances(&placements, make)` turns placements into instances. |
| `layout::generate(&LotSpec) -> Result<GeneratedBuilding, ValidationError>` | `LotSpec { id, footprint, street_edge, storey_height, storeys: Vec<StoreyProgram>, adjacent, roof: RoofSpec, facade, materials, seed, openings: OpeningSizes, dress: Option<HouseDress> }`; a `StoreyProgram` holds `RoomRequest { id, weight, entrance, kind: Option<RoomKind> }`. Deterministic. |
| `OpeningSizes { entrance: [w, h], door: [w, h], window: [w, h, sill] }`, `HouseDress { leaves, street_leaf, inner_leaf, inner_open, window: WindowDress, far_glass, blind_bays, doorstep, finishes: Finishes }` | A dressed lot. `Finishes { walls, floors, ceilings, trims }` are `Vec<Finish>`, each `Finish::new(slot, &[RoomKind], weight)`. `HouseDress::village()` and `Finishes::village()` are the village's. |
| `layout::{HouseSize::{Cottage, Farmhouse, LHouse, Corner}, HouseSize::ALL, seeded_house(HouseSize, seed) -> LotSpec, cottage_facade(storey_height, &OpeningSizes)}` | A village house lot with `HouseDress::village()`; it binds no materials. Slots a dressed lot leaves out default to `library:window-glass` (`glass`), `library:glass` (`glass_far`), `library:painted-boards` (`door`, `shutter`) and `library:woven-banner` (`curtain`). |
| `GeneratedBuilding { building, frame, report: LayoutReport, plan: Floorplan }` | The building is in its principal frame; `frame` puts it on the lot, and `plan` is the plan it was compiled from with the dress that fitted. `LayoutReport` has `rooms`, `doors`, `windows`, `stair_links`, `dropped_windows`, `unmet_adjacency`, `roof_fallback`, `blind_bays` and `slid_windows`. A `RoomOutcome` adds `kind`, `ring`, `floor`, `height` and `slots`; a `DoorOutcome` adds `width`, `height`, `sill`, `normal` and `leaf: Option<LeafOutcome { hinge, into, open, initial }>`; a `StairLink` adds `landing`. |
| `furnish::{RoomKind, Mount, FurnitureItem, Catalogue, FurnishRoom, RoomOpening, Placed, FurnishedRoom, Furnished, LAMP_DROP, hub, lamp_point}` | The vocabulary. `RoomKind::from_id` ignores a storey prefix `s{n}-` and a number suffix. `Mount` is `Wall`, `Corner`, `Centre`, `OnTop(host)` or `Ceiling`. `FurnitureItem::new(id, size, mount)` gives defaults to override; `Catalogue::{items, part}`. |
| `Floorplan::furnishing_rooms() -> Result<Vec<FurnishRoom>, ValidationError>` | A hand-written plan's rooms as `rooms_of` gives a generated house's, each door's hinge read from the built leaf. Override `kind` when an id does not say what a room is for. |
| `layout::{rooms_of(&GeneratedBuilding) -> Vec<FurnishRoom>, furnish_rooms(&[FurnishRoom], &dyn Catalogue, prefix, seed) -> Result<Furnished, ValidationError>, with_furniture(Building, &Furnished) -> Result<Building, ValidationError>}` | The placer. Door swings, approaches, corridors between doors and windows' stools and curtains stay clear; required items first. `with_furniture` binds nothing. |
| `Floorplan` dress: `DoorSpec::with_leaf(DoorLeaf)`, `DoorLeaf::{boarded, panelled}.into_room(id).hinged(Hinge).opening(rad).standing_open(rad)`, `WindowSpec::dressed(WindowDress { bars: [u32; 2], shutters, stool, curtains })`, `RoomSpec::with_trim(slot)`, `Floorplan::{door_slot, shutter_slot, curtain_slot, metal_slot, far_glass_slot}` | At the crate root, except the slot methods. A leaf is `leaf_{idx}` in the door slot and `leaf_iron_{idx}` in the metal slot on the joint named by the door's id; a barred frame is `win_frame_{idx}` with `win_frame_far_{idx}` from level 1; the far pane is `win_far_{idx}`. |
| `layout::{seeded_spec(seed), seeded_lot(LotFamily, seed), LotFamily::ALL, room_graph(&Building, &[Portal], &[StairLink]), SLOTS, default_facade(storey_height)}` | The seeded lots the showcase and the acceptance test share, the connectivity check, the 13 slots a generated building names, and the default grammar. |

## Mesh output

Types a content test reads, from `ashlar` and `ashlar_manifold`.

| Type or function | Meaning |
| --- | --- |
| `trait GeometryMesher { fn mesh(&self, geometry: &Geometry) -> Result<TriangleMesh, MeshError>; }` | The evaluation port. |
| `ashlar_manifold::ManifoldMesher { sharp_angle: 45.0, max_segments: 4096, max_triangles: 1_000_000, weld_tolerance: WELD_TOLERANCE }` | Default tessellation policy. |
| `ashlar_manifold::mesh_building(building: &Building, mesher: &dyn GeometryMesher) -> Result<MeshedBuilding, MeshError>` | Evaluate every used part once. |
| `MeshedBuilding { building, parts: BTreeMap<String, Vec<ElementMesh>>, part_colliders: BTreeMap<String, Vec<ElementCollider>> }` | Shared part meshes; `colliders()` places the static proxies per instance, leaving out those of jointed elements. |
| `ElementMesh { id, material_slot, is_cut, mesh: TriangleMesh }` | One batch; two per element when a cut slot is set and both batches are non-empty. |
| `TriangleMesh { positions, normals, uvs, indices, sources, colors, attributes }` | Indexed, outward-wound, f64. `colors: Option<Vec<[f32; 4]>>` and `attributes: BTreeMap<String, VertexData>` are per-vertex data for props; a mesher never sets them and a building file refuses them. `triangle_count()`, `triangles()`, `corners()`, `is_consistent()`, `check(path)`, `has_vertex_data()`, `is_cut(face)`, `cut_faces()`, `weld(tolerance)`, `unweld()`, `append(&other)`, `project_uvs(mode) -> bool`. |
| `FaceSource { operand: u32, origin: FaceOrigin }` | Where a face came from; `FaceOrigin` is `Body` or `Cutter(k)`. `operand` indexes what was handed to the mesher. |
| `MeshedBuilding::groups: Vec<MergedGroup>` | Merged buildings only. `MergedGroup { id, storey, operands, batches: Vec<GroupBatch>, bounds, collider }`, `GroupBatch { binding, side, mesh }` in building space. `parts` then holds standalone elements only. |
| `MeshedBuilding::pieces()` | `Piece { origin: PieceOrigin, storey, side, pose, mesh, binding }`, group batches first. `mesh_key()`, `shared_key()`, `label()`. |
| `MeshedBuilding::portals() -> Vec<Portal>` | One per marked cutter per placement, building space, with storey. |
| `Building::room_at(point)`, `Room::contains(point)` | Kernel-free room lookup. |
| `MeshedBuilding::pick_ray(origin, direction) -> Option<PickHit>` | The triangle a building-space ray hits: `PickHit { picked: PickedElement { instance, part, element, slot, face_origin }, piece_origin, face, distance, point, normal }`. Tests every triangle. |
| `ashlar_manifold::CachedMesher::new(mesher)` | A `GeometryMesher` that caches by `Geometry::content_hash` and full equality; no size bound. |
| `WELD_TOLERANCE` | `1e-6` metres. |
| `MeshError { path, reason }` | Backend failure by authored location. |

## Grounding

| Type or function | Meaning |
| --- | --- |
| `GroundRect::new(min: [f64; 2], max: [f64; 2])` | Horizontal X/Z bounds; `corners()`. |
| `GroundingSpec { footprint: GroundRect, floor: f64, slab_bottom: f64, entrance: Socket }` | Content-owned fitting contract; `slab_bottom < floor`; entrance +Z outward, yaw only. |
| `GroundingPolicy { clearance, embed, max_depth, support_width, max_span, landing_length, ramp_width, max_grade, max_ramp_length, search_step, vegetation_margin, max_toe_step }` | All positive; `support_width * 2` under the footprint's smaller side; `max_span >= 0.1`. |
| `TerrainPatch::new(origin: [f64; 2], step: f64, size: [usize; 2], heights: Vec<f64>) -> Result<TerrainPatch, GroundError>` | Row-major heights, X fastest, `2 ..= 1025` per side, cells split along `Diagonal::Anti`. |
| `TerrainPatch::with_diagonal(origin, step, size, heights, diagonal: Diagonal) -> Result<TerrainPatch, GroundError>` | The same with an explicit cell split; `Diagonal` is `Anti` (default) or `Main`. |
| `TerrainPatch::range(&self, rect: GroundRect, pose: Pose) -> Result<[f64; 2], GroundError>` | Exact ground extrema under a yawed rectangle. |
| `fit_ground(spec: &GroundingSpec, policy: GroundingPolicy, terrain: &TerrainPatch, at: [f64; 2], yaw: f64) -> Result<Grounding, GroundError>` | The pure solver. |
| `Grounding { pose, solids: Vec<GroundSolid>, exclusions: Vec<GroundRect>, terrain_range, ramp_length, ramp_grade, toe }` | World pose, building-local prisms, world-space occupancy. |
| `GroundSolid { vertices: [DVec3; 8] }` | Eight-corner prism; `cuboid(size, pose)`, `triangles()`, `placed(pose)`; converts into `ConvexSolid`. |
| `GroundError` | `Invalid(String)`, `OutsidePatch`, `SupportDepth { required, limit }`, `NoApproach`; `#[non_exhaustive]`. |
