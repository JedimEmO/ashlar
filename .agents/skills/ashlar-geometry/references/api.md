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
| `Geometry::ball(radius: f64, rings: u32) -> Geometry` | A hull of generated points, centred on the origin; never a kernel sphere. |
| `Geometry::extrude_profile(profile: Profile2D, depth: f64)`, `revolve_profile(profile, segments)` | Extrusion and revolve over a `Profile2D`. |
| `Geometry::revolve_arc(profile, segments, sweep: f64)` | A revolve of plain points through `sweep` degrees, not a full turn. |
| `Geometry::sweep(profile, path)`, `sweep_closed(profile, path)`, `sweep_tapered(profile, path, scale_end, twist_degrees)` | Sweep plain `[x, y]` points along plain `[x, y, z]` points. Refused: turns over about 133 degrees, local folds and tangles, and a closed sweep that tapers or twists by less than whole turns. |
| `Geometry::sweep_curve(profile: Profile2D, spine: Spine3D)`, `sweep_curve_closed(..)` | The same over a `Profile2D` and a `Spine3D`. |
| `Geometry::sweep_section(section: impl IntoIterator<Item = [f64; 3]>, run: [f64; 3])` | A closed outline given in part space, on a plane square to `run`, swept from where it lies; its intrinsic U is metres along `run`. For timber members whose grain must run along them. |
| `Geometry::facets(quads: impl IntoIterator<Item = [[f64; 3]; 4]>)` | `Shape::Facets`: one-sided flat quads, two triangles each, corners anticlockwise seen from the front. Planar and convex; root-only, never cut, joined or a collider; `standalone` in a merged building. For a far stand-in's panes. |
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
`Revolve { profile, shape_2d, segments, sweep }`, `Hull { points }`,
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
| `.slot_for(&self, origin: FaceOrigin) -> &str` | The slot a face wears: cutter slot, cut slot, main slot. |

`UvMode` is `#[non_exhaustive]`: `Planar` (default, per-face frame and origin),
`Box` (part axes, shared origin, foreshortens angled faces),
`Cylindrical { axis: Axis }` (arc length along U, height along V, one seam),
`Triplanar` (`Box` without the back-face mirroring),
`Intrinsic` (a sweep's or loft's own UVs: arc length in metres along U, the
profile perimeter normalised to 0..1 along V) and
`TrimBand { v_min, v_max, u_scale }` (those mapped into one trim-sheet band,
a triangle at a time).

## Parts

`Part { id, elements: Vec<Element>, sockets: Vec<Socket> }`.

| Function | Meaning |
| --- | --- |
| `Part::builder(id: impl Into<String>) -> PartBuilder` | Start a reusable definition. |
| `PartBuilder::element(self, element: Element) -> PartBuilder` | Append a solid. |
| `PartBuilder::socket(self, socket: Socket) -> PartBuilder` | Append an attachment frame. |
| `PartBuilder::build(self) -> Result<Part, ValidationError>` | Validate names, geometry and socket poses under `parts[id]`. |

## Sockets

`Socket { id, pose }`. `Socket::new(id: impl Into<String>, pose: Pose) -> Socket`
records a frame relative to the part origin. By convention the frame's +Z
points outward from the part. Sockets are metadata until an instance attaches
to one; the same type names a `GroundingSpec` entrance.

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
| `BuildingBuilder::room(self, room: Room)` | Declare a box volume; `Room::new(id, size).placed(pose).group(id).portal(id)`. |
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

## Collision

`Collision` is `#[non_exhaustive]`: `None` (default), `Bounds` (axis-aligned
box of the evaluated solid in part space), `Hull` (convex hull).

`ConvexSolid { vertices: Vec<DVec3> }` is what a backend hands back:
`ConvexSolid::from_bounds(min, max)`, `.bounds() -> Option<[DVec3; 2]>`,
`.placed(&self, pose) -> ConvexSolid`.

## Mesh output

Types a content test reads, from `ashlar` and `ashlar_manifold`.

| Type or function | Meaning |
| --- | --- |
| `trait GeometryMesher { fn mesh(&self, geometry: &Geometry) -> Result<TriangleMesh, MeshError>; }` | The evaluation port. |
| `ashlar_manifold::ManifoldMesher { sharp_angle: 45.0, max_segments: 4096, max_triangles: 1_000_000, weld_tolerance: WELD_TOLERANCE }` | Default tessellation policy. |
| `ashlar_manifold::mesh_building(building: &Building, mesher: &dyn GeometryMesher) -> Result<MeshedBuilding, MeshError>` | Evaluate every used part once. |
| `MeshedBuilding { building, parts: BTreeMap<String, Vec<ElementMesh>>, part_colliders: BTreeMap<String, Vec<ElementCollider>> }` | Shared part meshes; `colliders()` places proxies per instance. |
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
