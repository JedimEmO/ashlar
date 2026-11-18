# ADR 0008: Joints, sway and offline fracture

Status: accepted, 2026-11-18.

## Context

Every building ashlar baked stood still.
The keep's gate leaves were authored open and stayed open, so a game could not shut its own gate,
and the cottage's doors were authored shut with no collider, so a player walked through them.
A banner was a rigid slab, a windmill could not turn its sails,
and a crate could not break without a game cutting geometry of its own at the moment it was hit.

ADR 0005 had once given damage a runtime kernel, and that half was removed on 2026-11-13,
because the game path must not carry a solid kernel.
What a game needs is narrower than a kernel:
a door it can open and close, with a collider that moves and a doorway the portal culler sees shut,
something that sways in the wind without costing the CPU,
and a breakable whose pieces were cut before the game ever ran.

## Decision

### Joints belong to parts, and position zero is shut

A `Part` declares `Joint`s: a hinge, a slider, a rotor or a swing, each with a frame in part space.
An `Element` names the joint it moves with, and every placement of the part gets its own joint at run time,
so a door part placed twice is two doors.
Joints on an instance, on a socket attachment, and joints on joints are not in it.
Everything that moves in the showcase is an element of a part,
and a joint on the part is reused by every placement where an instance-level one would not be.

Position zero is the geometry as authored, and for a door, a gate or a slider that is shut.
`Joint::initial` says where a spawned building stands it;
the keep's gate leaves start open, as they were authored before they had joints.
A hinge or slider may name the portals it shuts while it stands at zero (`Joint::closes`).
The cook resolves each id to the nearest placed portal of that id within 2 m of the pivot,
and refuses the bake when there is none, because validation cannot know which openings a coarse level keeps.

A jointed element is always standalone,
so no merge group, collated piece or concatenated cell ever takes it in.
A cell level keeps its jointed and fracturable elements as parts of their own,
which narrows ADR 0006's "a concatenated level is stored with no parts":
a cell would freeze a door where it stood or keep a crate drawn after it broke.

### Jointed meshes are cooked in their joint's frame

The cooked file moves from version 2 to 3, and 3 is the only version read.
A jointed element's meshes are cooked with the joint's pivot at the mesh origin and the joint's axes as the mesh's,
and the file lists one `CookedJoint` per placement and joint.
`ashlar-bevy` spawns one entity per joint under the building root, marked `AshlarNode`,
with the joint's pieces at every level as its children at identity transforms.
The joint entity's `Transform`, `instance ∘ frame ∘ motion(position)`, is all that moves them,
and a game gets one entity per door to move or put a body on.
A version 2 reader would draw a joint-space mesh at its part origin, which is why the version moved.

A jointed element's proxy leaves the static set.
`MeshedBuilding::colliders`, `CookedBuilding::colliders` and `AshlarColliders` leave it out,
and it is on the joint entity instead, in the joint's frame.
A walkability check over the static set therefore sees every door open.
The `.collision` file moves to version 2 and carries each joint with its proxies at position zero,
its building-space frame, its kind and its limits,
so a server reading it knows a shut door blocks its doorway.

`ashlar-bevy` drives the joints itself and links no physics engine:
`open`, `close` and `set_target` move a hinge or slider at a fixed speed, and a rotor spins.
A game that wants an engine to push a door sets `driven = false`,
builds the engine's joint from `AshlarJoint::physics()`, and the driver reads the position back.
A hinge or slider within 0.02 rad or 1 cm of zero is shut,
and the portal culler does not look through a portal every naming joint holds shut.
The culler never hides the pieces of a joint that closes a portal,
because a shut door in room A is what fills the doorway seen from room B, where room A is out of view.

### Sway is drawn by the vertex shader alone

A swing is never moved on the CPU.
Its pieces are flagged by a reserved `MeshTag` height code, `0xffe`,
and the surface shader's compact vertex stage turns each vertex about the mesh origin and the mesh's +X,
which are the joint's pivot and rod because the mesh is cooked in the joint's frame.
The angle comes from `AshlarWind`, time and the pivot's position,
and the vertex's existing 6-bit wind weight scales it:
`max_angle / SWAY_MAX_ANGLE` everywhere on a rigid swing,
growing from zero at the rod to that on a flexing one.
Heights clamp to codes 1 to 4,093, so the highest tagged base drops from 383.75 m to 383.625 m.

### Fracture is cut offline, per element

`Element::fracture(Fracture { seed, cells, slot })` marks an element breakable.
The content step draws seeded Voronoi sites over the element's bounds,
and meshes each shard as the element less one large box cutter per plane outside its cell,
each cutter wearing `slot`.
The shard goes through the same `mesh_element` path every element takes,
so the faces a break exposes are cutter faces, `FaceOrigin::Cutter(k)`,
and wear the fracture slot by the face provenance ADR 0005 built,
while a window already cut in the element keeps its own slot.
Each shard is cooked about its centroid with a convex hull and a volume.

At run time `AshlarBreak` despawns the intact element's pieces at every level
and spawns its shards from the template the building first spawned from,
so a break creates no mesh and no material, and no geometry is computed.
The intact element keeps its static proxy until the game removes it on `AshlarBroken`.

## Alternatives we did not take

- **`Shape::Intersection` as the fracture operation.** An intersection gives every operand's faces the body origin,
  so the cell faces could not wear a cut slot. Subtracting the outside of each half-space can.
- **A physics crate as a dependency.** It would put an engine on every game's path for one door.
  The mapping is plain data and a table in `docs/guide/integration.md`.
- **A sway flag in the tangent's lowest bit, or a 5-bit wind weight.**
  The first changes every mesh's tangent precision and the cooked encoder;
  the second changes every tree's cooked bytes and canopy motion. A tag code costs neither.
- **Refusing a closing door in a room's zone.** It would make the natural authoring of an interior door an error.
  Leaving its pieces out of the culler costs one door drawn while neither of its rooms is in view.

## What this does not do

- Chains, pendulums and cloth. A swing is one rigid body or one bending sheet, drawn and not simulated,
  with no collider; the CPU never knows where it is drawn.
- Occlusion is baked at position zero against the static building.
  An opened door keeps the contact shadow its jambs gave it shut, and shards carry no baked occlusion.
- Beyond level 0 a `Floorplan` door reads shut, because the plan's shut-leaf stand-in takes over from level 1;
  a jointed leaf in a plan door takes `lod_size(0.0)` so the two never draw together.
- Props and glTF mounts on a jointed part, and instances attached to a moving element, do not follow it.
- Fracture of a part or a merge group, and fracture at run time.
- The preview draws joints at zero and does not sway; swaying and moving pieces write no motion vectors.
- A reload of a changed file respawns a building whole: elements intact, joints at `initial`.

## Consequences

- Cooked files of version 2 are refused, and the content cache's format moved, so every file is cooked again.
  The full `.ashlar` file stays version 1 with a defaulted `fractures` field,
  and a recipe without joints or fractures reads and writes unchanged.
- A system that walks a building root's children must also walk its `AshlarNode` children,
  as the portal culler, the level holds, the tagger and the reloader do.
- `ashlar` gains `joint` and `fracture`, plain data with no kernel;
  shards are meshed in `ashlar-manifold`, and the game path gains no dependency.
- The showcase's `keep-yard` scene is the worked example: hinged gate leaves and postern, two banners,
  a turning windmill, a sliding gate, a lantern, three breakable crates and a breakable wall section.

## Amendment, 2026-11-18: version 4

The cooked file moved on to version 4 for room outlines (ADR 0010).
Everything above about the joint frame holds, and 4 is now the only version read.
