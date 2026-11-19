# Validation and mesher failure modes

Every domain error is a `ValidationError { path, reason }`, printed as
`path: reason`. Sources: `crates/ashlar/src/{geometry,recipe,joint,material,ground}.rs`,
`crates/ashlar/src/cooked.rs` for the one cook-time rule, and
`crates/ashlar-manifold/src/{lib,fracture}.rs`; the cases are exercised in
`crates/ashlar/tests/*.rs` and `crates/ashlar-manifold/tests/geometry.rs`.

## Order of checks in `BuildingRecipe::build`

1. `version`, `id`, `grid`.
2. `instances` non-empty.
3. Palette bindings under `materials`.
4. Each part under `parts[<part>]`: unique id, then the part's own checks,
   its joints, and its elements' joint and fracture rules.
5. Each instance under `instances[<instance>]`: unique id, pose, its own
   bindings, part reference, override slots, missing slots.
6. Attachments, resolved targets first.
7. Every resolved pose, checked again.

`PartBuilder::build` runs step 4 alone for one part, so a geometry mistake
surfaces before the assembly exists. Checks stop at the first failure.

## Recipe-level paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `version` | `unknown recipe schema version, expected 1` | A document written by a newer crate. Do not edit the number; use the crate that wrote it. A missing field reads as 1. |
| `id` | `name must not be blank` | Blank or whitespace building id. |
| `grid` | `grid must be finite and positive` | `grid(0.0)`, negative or infinite. The grid is a hint only; drop it if unsure. |
| `instances` | `building requires at least one instance` | Parts registered but nothing placed. |
| `materials` | `name must not be blank` | Blank slot name in the palette. |
| `materials[<slot>]` | `name must not be blank` | Blank material key bound to a slot. |
| `materials[<slot>].params[<param>]` | `name must not be blank` / `parameter value must be finite` | A palette `Binding` with a blank parameter name or a NaN or infinite value. |

## Part paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `parts[<part>]` | `duplicate identity` | Two parts with one id, including a part registered twice. Register once and reference by id. |
| `parts[<part>].id` from `PartBuilder::build`, `parts[<part>]` from the assembly | `name must not be blank` | Blank part id. |
| `parts[<part>]` | `part requires at least one element` | A builder with sockets only. |
| `parts[<part>].elements[<element>]` | `duplicate identity` / `name must not be blank` | Two elements sharing an id, typically a loop that forgot to format the index into the name. |
| `parts[<part>].elements[<element>].material_slot` | `name must not be blank` | Empty slot string. |
| `parts[<part>].elements[<element>].cut_material_slot` | `name must not be blank` | `cut_material("")`. |
| `parts[<part>].sockets[<socket>]` | `duplicate identity` / `name must not be blank` | Two sockets with one name. |
| `parts[<part>].sockets[<socket>]` | `translation must be finite` / `rotation must be a finite unit quaternion` | A socket pose built from a non-normalized quaternion. Use `DQuat::from_rotation_y` and friends. |

## Footprint, roof, facade and layout paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `footprint.outer`, `footprint.holes[<h>]` | `the ring crosses or touches itself` / `the ring has no area` | A self-crossing or zero-area ring. |
| `footprint.outer[<i>]`, `footprint.holes[<h>][<i>]` | `a vertex must be finite`, or an edge under 5 cm or a corner under 5 degrees | `<i>` is the vertex the edge or corner starts at. Chamfer a sharp corner or drop the vertex. |
| `footprint.holes[<h>]` | `a hole must lie strictly inside the outer ring` / `the hole touches, crosses or holds hole <k>` | A hole on or outside the outer ring, or overlapping another. |
| `footprint.offset`, `footprint.chamfer` | the footprint rules' reason, with the inner path in the message | An offset or chamfer that collapses an edge or makes the ring invalid. |
| `parts[<id>].tiers[<k>].pitch`, `.run` | `a hipped roof's pitch must be 5 to 75 degrees`, a mansard's lower 45 to 80 and upper 5 to 45 | A pitch in degrees given in radians, or the reverse. |
| `parts[<id>].overhang`, `.deck`, `.gable_wall` | out of range, or `an overhang of <m> m swallows an edge` | The ranges are 0 to 1.5, 0.02 to 0.5 and 0.05 to 1 m. |
| `parts[<id>].gables[<i>]` | not a triangular hip end, on a court, on a mansard, or sharing a vertex with another gable | Gable only a short end of a rectangle or an L's arm end. `<i>` counts `Footprint::simplified`'s edges. |
| `parts[<id>].elements[fascia_<n>].geometry.path` | the sweep's own reason | A corner under about 47 degrees, or a notch too narrow for two boards. Not a roof path. |
| `facade.modules[<id>]`, `facade.rows[<id>].terms[<i>]`, `facade.tiers[<id>]` | duplicate ids, an unknown module or row, a non-positive width or height, `min > max`, more than one `Fill` tier, a row with no terms | A repeat of a module that may be 0 m wide needs a `max`. |
| `facade.tiers[<tier>].edges[<edge>]` | no row of the tier fits the edge, or two edges of the tier share an id | Add a row that fits, or give each edge of a tier its own id. |
| `storeys[<s>].rooms[<room>]` | a polygon that is not simple, under 0.5 m², a side under 0.2 m, an exterior corner outside 60 to 300 degrees, partitions not at right angles, a partition meeting an exterior wall outside 20 to 160 degrees, a room overlapping another | The angle and the point are in the reason. A rectangle as four corners keeps its order. |
| `rooms[<id>].outline` | `an outline needs at least 3 points`, not finite, an edge under 1 mm, `crosses or touches itself`, `must wind counter-clockwise`, `must lie inside the room's size` | A hand-written `Room::with_outline`; `Floorplan` writes its own. |
| `lot.footprint` | a hole, an exterior corner outside 60 to 300 degrees, `too small for its walls`, a storey with too little floor for its rooms | Chamfer a sharp corner; the solver does not take holes. |
| `lot.storeys`, `lot.storeys[<s>]`, `lot.storeys[<s>].rooms[<id>]` | not 1 to 4 storeys, not exactly one entrance on the ground storey, a storey with no rooms or more than 32, a bad room id or weight | Room ids are letters, digits, `-` and `_`. |
| `lot.storey_height`, `lot.street_edge`, `lot.core` | outside 2.9 to 4.0 m; an edge that does not exist or whose wall cannot take the street door; no place for the stair core | A longer street edge, or a bigger lot. |
| `lot.openings.entrance`, `lot.openings.door` | a door is 0.6 to 1.6 m wide and 1.8 m high up to 0.1 m under the clear height | An `OpeningSizes` entry out of range. |
| `lot.openings.window` | a window is 0.4 to 2.0 m wide, 0.4 m high or more, its sill 0.1 m up or more and its head 0.1 m under the clear height | `[width, height, sill]`. |
| `lot.dress.inner_open` | an inner leaf stands 0 to 1.6 radians open | `HouseDress::inner_open`. |
| `lot.dress.finishes.{walls,floors,ceilings,trims}[<k>].slot`, `.weight` | a blank slot name; a weight that is not finite and positive | A `Finish` with no slot or a zero weight. |
| `storeys[<s>].doors[<id>].leaf.into` | the leaf swings into a room the door does not open onto | Name one of the two rooms the door joins, or leave `into` unset. |
| `storeys[<s>].doors[<id>].leaf.open`, `.leaf.initial` | a leaf opens 0.3 to 1.75 radians; or the open leaf would meet the wall past its hinge jamb, with the limit in the reason; or the spawned position is past the open limit | Open less, hang it on the other `Hinge`, or move the door from the corner. A generated lot gives the piece up and retries before it refuses. |
| `storeys[<s>].windows[<id>].dress.bars`, `.dress.shutters`, `.dress.curtains` | bars of 1 to 6 panes across and up, each pane at least 0.15 m; shutters in a partition or without half the window and 0.06 m of facade beside each jamb; curtains within 5 cm of the ceiling or without 0.13 m of wall beside each jamb | Drop that piece of dress from the window. A generated lot does it for you. |

## Sculpted solid paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `<geometry>.field`, then the node's own path (`.members[<i>]`, `.cutters[<i>]`, `.solid`, `.field`) | `sdf field has <n> nodes, over the 256 one field may hold` / `nests deeper than 32 levels` | Split the sculpt into elements, or share a sub-field. |
| `<node>.radius`, `.radii`, `.radius_a`, `.radius_b`, `.half_extents`, `.rounding` | `sdf radius, half extent or rounding must be finite, at least 0.002 m and at most 100 m` / `rounding must be at most the smallest half extent` | A radius given in millimetres, or a rounding over the box's smallest half extent. |
| `<node>` (a round cone) | `round cone ends must differ in radius by less than their distance apart` | One end's sphere holds the other; move the ends apart or make it a capsule. |
| `<node>.blend` | `sdf blend must be finite and in 0 to 2 m` | |
| `<node>.members`, `<node>.cutters` | `sdf union requires two members` / `sdf intersection requires two members` / `sdf subtraction requires a cutter` | |
| `<node>.wavelength`, `.amplitude`, `.octaves` | at least 0.01 m; positive, at most 0.5 m and at most a quarter of the wavelength; 1 to 6 | The quarter rule bounds how far the surface moves, not the field's slope. |
| `<node>` | `sdf field has no inside: its bounds hold no point where it is negative` | A member or cutter that is empty is an error wherever it sits. |
| `<geometry>.edge` | `sdf edge must be finite and in 0.004 to 0.5 m` / `sdf lattice of <n> points at <edge> m is over the 8000000 the mesher samples` | Raise the edge or shrink the field. |
| `<geometry>` from the mesher | `sdf field has no inside within its bounds` | A field empty everywhere, such as a sphere less a larger sphere, passes validation and is refused here. |

## Joint and fracture paths

`<joint>` and `<element>` are ids, as everywhere. A joint's own checks run
before its id's uniqueness, so a duplicate with a bad kind reports the kind.
An element on a joint or with a fracture is *dynamic*; the element rules below
apply to dynamic elements only, apart from `.stand_in.replaces`.

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `parts[<part>].joints[<joint>].id` | `name must not be blank` / `duplicate identity` | A blank joint id, or two joints of one part sharing one. |
| `parts[<part>].joints[<joint>].frame` | `translation must be finite` / `rotation must be a finite unit quaternion` | A frame built from a scaled quaternion. |
| `parts[<part>].joints[<joint>].kind` | `limits are finite, hold zero, are not empty and span at most ...` | A hinge's limits or a slider's range that leave out zero, are empty, or span more than a whole turn or 50 m. Position zero is the authored geometry, so it must be inside them. |
| `parts[<part>].joints[<joint>].kind` | `a rotor spins at a finite speed of at most 20 ...` / `a swing's largest angle is more than zero and at most 0.35 ...` | A rotor faster than 20 rad/s, or a swing's `max_angle` outside `(0, SWAY_MAX_ANGLE]`. |
| `parts[<part>].joints[<joint>].initial` | `a joint starts at a finite position` / `a joint starts within its limits ...` / `a swing is drawn by the wind alone and starts at zero` | `starting_at` outside a hinge's or slider's limits, NaN, or any start on a swing. |
| `parts[<part>].joints[<joint>].closes` | `name must not be blank` / `only a hinge or a slider comes back to zero and shuts a portal` | A blank portal id in `closing`, or `closing` on a rotor or a swing. |
| `parts[<part>].joints[<joint>].closes[<k>]`, from `write_cooked` | `instance <id> places no portal "<portal>" within 2 m of the joint's pivot` | The portal id is misspelled, or the pivot is more than `CLOSES_REACH` from the doorway's centre. Validation cannot see it, because a coarse level closes openings and drops their portals; the cook refuses it. `<k>` is the index into `closes`. |
| `parts[<part>].elements[<element>].joint` | `part has no joint "<id>"` / `an element either moves with a joint or breaks, not both` | `on_joint` naming a joint the part does not declare, or an element with both `on_joint` and `fracture`. |
| `parts[<part>].elements[<element>].collision` | `a swing is moved by the vertex shader alone, so the CPU never knows where to put its proxy` | A collision proxy on an element of a swing. Leave it `Collision::None`. |
| `parts[<part>].elements[<element>].standalone` | `an element that moves or breaks at run time is its own piece: mark it standalone` | A deserialized recipe with `standalone: false` on a dynamic element. `on_joint` and `fracture` set it. |
| `parts[<part>].elements[<element>].stand_in` | `an element that moves or breaks at run time stands in for nothing` | A dynamic element that is also a stand-in. |
| `parts[<part>].elements[<element>].stand_in.replaces` | `replaces "<id>", which moves or breaks at run time; a stand-in stands for still geometry` | An element stand-in replacing a door or a breakable. `<element>` is the stand-in. |
| `parts[<part>].elements[<element>].fracture.cells` | `a fracture cuts 2 to 32 cells, not <n>` | `Fracture::new(seed, cells, slot)` with fewer than 2 or more than 32 cells. |
| `parts[<part>].elements[<element>].fracture.slot` | `name must not be blank` | A blank fracture slot. The slot needs a binding like any other: `instances[<instance>].materials[<slot>]`, `material slot has no binding`. |
| `parts[<part>].elements[<element>].geometry` | `facets are a surface with no inside, and have nothing to break` | A fracture on `Shape::Facets`. |
| `instances[<instance>].stand_in` | `a stand-in's part has an element that moves or breaks at run time ...` / `replaces "<id>", whose part has an element that moves or breaks at run time` | An instance stand-in placing a part with a dynamic element, or replacing an instance whose part has one. |

A joint no element names is allowed, because a level of detail may drop all
of its elements.

`ashlar_manifold::fracture` reports a shard that fails to mesh at
`parts[<part>].elements[<element>].fracture.cells[<c>]`, with the mesher's own
path in the reason as `(at <path>)`.

## Geometry paths

Geometry paths start at `parts[<part>].elements[<element>].geometry` and
descend through `.solid`, `.cutters[<i>]`, `.solids[<i>]`, `.step`,
`.plane` and `.pose`. `Geometry::check` uses the root `geometry` alone.

| Path suffix | Reason | Cause and fix |
| --- | --- | --- |
| any node | `geometry nesting exceeds 64 levels` | More than 64 nested nodes, usually a long chain of `subtract` calls. Build one `Shape::Difference` with a `cutters` vector, or split the solid into elements. |
| `.pose` | `translation must be finite` / `rotation must be a finite unit quaternion` | A node placed with NaN or a scaled quaternion. |
| cuboid | `box dimensions must be finite and positive` | A zero or negative extent; zero is an authoring mistake, not a thin solid. |
| chamfered cuboid | `chamfer must be finite, positive and smaller than half every box extent` | `bevel <= 0` or `bevel >= min(size) / 2`. |
| cylinder | `cylinder dimensions must be finite and positive` | Non-positive radius or height. |
| cylinder | `cylinder requires at least three segments` | `segments < 3`. |
| extrusion | `extrusion depth must be finite and positive` | Non-positive depth. |
| extrusion | `profile requires at least three vertices` | Two points or fewer. |
| extrusion | `profile coordinates must be finite` | NaN or infinity in the profile. |
| extrusion | `profile contains a zero-length edge` | Two consecutive identical points, including a closing point equal to the first; leave the profile unclosed. |
| extrusion | `profile has collinear neighbours or overflowing coordinates` | Three consecutive points on a line, or coordinates whose cross product overflows. Remove the middle point. |
| extrusion | `profile self-intersects` | Bow-tie or crossing edges. Holes are not supported; subtract a second extrusion instead. |
| extrusion | `profile must enclose finite nonzero area` | Degenerate ring. |
| difference | `difference requires a cutter` | A raw `Shape::Difference` with an empty `cutters` vector. |
| union | `union requires two solids` | `union_all` over fewer than two solids. |
| array | `array requires at least one copy` / `array exceeds the copy limit` | `count == 0` or above `MAX_ARRAY_COUNT` (1024). Use an instance loop for larger repetition. |
| `.step` | pose reasons above | Non-unit rotation in the array step. |
| `.plane` | `mirror plane offset must be finite` | NaN offset. |

## Instance paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `instances[<instance>]` | `duplicate identity` / `name must not be blank` | Two instances with one id; a loop that formats the same name twice. |
| `instances[<instance>].pose` | `translation must be finite` / `rotation must be a finite unit quaternion` | Authored or derived pose invalid. Checked before and after attachment resolution. |
| `instances[<instance>].materials` | `name must not be blank` | Blank slot key in an override map. |
| `instances[<instance>].materials[<slot>]` | `name must not be blank` | Blank material key in an override. |
| `instances[<instance>].materials[<slot>].params[<param>]` | `name must not be blank` / `parameter value must be finite` | Bad parameter override; the blank name is still placed in the path. |
| `instances[<instance>].part` | `unknown part "<id>"` | The instance names a part that was never registered, or a typo in the id. |
| `instances[<instance>].materials[<slot>]` | `override names a slot absent from this part` | An override for a slot no element of that part uses, including a misspelling such as `surafce`. Ask the built building with `material(id, slot).is_some()` before overriding, as `corporate::block` does. |
| `instances[<instance>].materials[<slot>]` | `material slot has no binding` | A slot an element uses, cut slots included, that neither the palette nor the instance binds. Add `.material(slot, key)` on the builder. |

## Attachment paths

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `instances[<instance>].attach.socket` | `part has no socket "<name>"` | The attaching part lacks the named socket. |
| `instances[<instance>].attach.target` | `unknown instance "<id>"` | Target id not in the recipe; after renaming ids for composition, targets must be renamed too. |
| `instances[<instance>].attach.target_socket` | `part has no socket "<name>"` | The target's part lacks the named socket. |
| `instances[<instance>].attach` | `instance attaches to itself` | `target` equals the instance's own id. |
| `instances[<instance>].attach` | `attachment cycle` | A ring of attachments with no placed root. Place one instance with `placed` to anchor the chain; declaration order is irrelevant. |

## Material library paths

`MaterialLibrary::check_for(&building)` runs when a library is loaded beside
a building, in the preview and in `ashlar_bevy::read_library`.

| Path | Reason | Cause and fix |
| --- | --- | --- |
| `materials` | `name must not be blank` | Blank key in the library. |
| `materials[<key>]` | `UV offset must be finite` / `color, roughness and metallic must be finite in 0..=1` / `emissive must be finite and nonnegative` / `texture repeat size must be finite and positive with a finite reciprocal` | Definition constants out of range. |
| `materials[<key>].surface.<map>` | `name must not be blank` | Blank texture key under `base_color`, `normal`, `orm`, `height` or `emissive`. |
| `materials[<key>].surface.graph` | `name must not be blank` | Blank graph key on a `Shader` or `Graph` surface. |
| `materials[<key>].surface.params[<param>]` | `name must not be blank` / `parameter value must be finite` | Bad graph parameter on the definition. |
| `materials[<key>].surface.resolution` / `.baked_from.resolution` | `bake resolution must be a power of two in 256..=4096` | 128, 1000 or 8192. |
| `instances[<instance>].materials[<slot>]` | `missing material definition "<key>"` | A bound key the library does not define, cut slots included. |
| `instances[<instance>].materials[<slot>]` | `material "<key>" has a Plain surface, which binds no graph parameters; ...` | A parameter override on a `Plain` or `Files` surface. Only `Graph` and `Shader` take overrides; a tint is a second key. |

Whether an override names a parameter the graph actually declares is checked
by `ashlar_bevy::read_library`, by the same path, because the graph library lives
outside the domain crate. A misspelled field inside a surface in RON is a
parse error naming the field, not a validation error.

## Grounding errors

`fit_ground` returns `GroundError`, not a path.

| Variant | Cause and fix |
| --- | --- |
| `Invalid("terrain patch dimensions or heights")` | `TerrainPatch::new` with a non-finite origin, a non-positive or non-finite step, a side outside `2 ..= 1025`, a height count not equal to `size[0] * size[1]`, or a non-finite height. |
| `Invalid("sample rectangle or pose")` | `range` called with an inverted rectangle or a pose that is not yaw-only. |
| `Invalid("footprint, entrance or fitting policy")` | Inverted footprint, `slab_bottom >= floor`, an entrance socket with pitch or roll, a non-finite `at` or `yaw`, a non-positive policy value, `support_width * 2` at or above the footprint's smaller side, `max_span < 0.1`, more than 1024 ramp search steps, or more than 1024 support segments per side. |
| `OutsidePatch` | The yawed footprint, a support segment, the landing, the ramp or a toe probe reaches past the patch, or clips to nothing. Gather a larger patch around `at`. |
| `SupportDepth { required, limit }` | Ground under a support segment, the landing or the ramp lies more than `max_depth` below the slab. Move the site or raise the limit. |
| `NoApproach` | No ramp length in `search_step ..= max_ramp_length` gives a toe step within `max_toe_step`, a grade within `max_grade` and clear ground along the landing and ramp. An obstacle between threshold and toe triggers this. |

## Mesher failure modes

`ManifoldMesher::mesh` and `mesh_building` return `MeshError { path, reason }`.
`mesh_building` prefixes the mesher's path with
`parts[<part>].elements[<element>].`, so a kernel failure inside a cutter
reads `parts[study:facade].elements[panel].geometry.cutters[0]: ...`.

| Path | Reason | Cause and fix |
| --- | --- | --- |
| a validation path | the validation reason | The mesher re-runs `Geometry::check` first; a raw-data edit that bypassed `build()` fails here. |
| `mesher.sharp_angle` | `must be between 0 and 180 degrees` | A custom `ManifoldMesher` with a bad crease angle. |
| expression path | `cylinder exceeds segment budget` | `segments` above `max_segments` (4096 by default). |
| expression path | `solid exceeds triangle budget` | Any intermediate result above `max_triangles` (one million). Checked after every subtraction, union, array and mirror, and after each node's pose. |
| expression path | kernel status text | Manifold reported a non-manifold or invalid result for that node. |
| expression path | `unsupported shape ...` | A `Shape` variant this backend does not implement; the enum is non-exhaustive. |
| `geometry` | `kernel omitted normals` / `invalid surface run` / `vertex index overflow` / `invalid kernel vertex index` | Malformed kernel output; report rather than work around. |
| `geometry` | `non-finite or degenerate output triangle` | A zero-area triangle in the kernel output, typically from coincident faces of a solid and a cutter. Offset the cutter so faces do not coincide. |
| `geometry` | `invalid surface UV frame` | `planar_uvs` could not frame a face; the same degenerate-face cause. |
| `parts[<part>].elements[<element>]` | `surface cannot be projected under this UV mode` | A non-`Planar` `UvMode` met a degenerate triangle. |
| `parts[<part>].elements[<element>]` | hull status text / `unsupported collision ...` | `Collision::Hull` failed in the kernel, or an unknown `Collision` variant. |
| `<element>` | `mesher returned inconsistent surface metadata` | A custom mesher whose buffers disagree with `TriangleMesh::is_consistent`. |

An empty result is not an error. Subtracting a solid from itself, or a
cutter that covers the whole solid, returns `TriangleMesh::default()`; the
element is still listed with zero triangles when it has no cut slot, dropped
from the batches when it has one, and derives no collision proxy. A visible
hole, a recess where an opening was meant, a proxy across a doorway or a
texture seam is authoring rather than a failure; the rules for each are in
the "Rules that bite" section of `SKILL.md`.
