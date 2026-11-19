# ADR 0010: Parametric buildings are generators over the recipe

Status: accepted, 2026-11-18.

## Context

Every building the showcase had was written by hand for the lot it stands on.
The corporate tower's `ring` placed four-metre bays along four edges with the yaws written out,
and a tower on a lot with a chamfered corner needed a second ring.
`Floorplan` refused any room that was not an axis-aligned rectangle,
so an L-shaped lot meant several rectangles and no wall that turned the corner.
`Roof` took a `[w, d]` rectangle, its slopes wore `UvMode::Box`,
and it kept four gaps: tile courses stretched by the pitch, a pyramid under 0.2 m of difference,
decks thick vertically and not across the slope, and back slopes that lapped the wrong way.

The stage's question was whether a lot polygon, a storey count and a list of rooms could produce a building that holds up
as well as a hand-written one does.
Holding up has a measurable form here: no two faces fighting for depth anywhere in the meshed building,
and a walk from the street door to every room, across storeys, through the doors and stairs the mesher found.

## Decision

### A generator emits an ordinary building

Parametric architecture lives in `ashlar` as builders and a solver that emit validated `Building`s and `Part`s.
Nothing new reaches the recipe: no node, no `Shape`, no field on `Building`.
What `ashlar::layout::generate` returns is what an author could have written by hand,
so the mesher, the cook, the levels of detail and the game path need no change to draw it.
The modules are public by path, and only `Footprint`, `FootprintEdge` and `slope_uvs` are re-exported at the crate root.
`ashlar` still links no kernel, no Bevy and no new dependency.

### A footprint is a validated polygon

`ashlar::footprint::Footprint` is one simple outer ring and any holes, in `[x, z]` metres,
normalised so the outer ring runs counter-clockwise and every hole clockwise.
It refuses a ring of more than 256 vertices over all its rings, an edge under 5 cm, a corner sharper than 5 degrees
and a self-crossing, and it offers the ring operations the builders share:
`offset`, `offset_edges`, `chamfered`, `simplified`, `transformed`, `principal_yaw`, and the free functions `split_ring`, `rings_overlap` and `clean_ring`.

### The skeleton is a brute-force kinetic wavefront

`ashlar::skeleton::straight_skeleton` advances the wavefront from event to event
and finds the next event by trying every vertex against every edge.
Every event at one time and place is resolved by one rule:
the wavefront edges that leave the meeting point are sorted by angle and paired round it.
A plus, a regular star or a courtyard, where many events land together, takes the same path as a lone corner.
With no event queue there is nothing to go stale, which is where the usual algorithm goes wrong.
The cost is quadratic per step, and the 256-vertex cap keeps that to milliseconds: a 256-vertex star took 2 ms in a release build.

### A roof is a slab per skeleton face

`ashlar::roof::FootprintRoof` lifts each face to a plane at the roof's pitch and extrudes it along its own normal,
so a deck is thick across the slope.
It builds hips, gable ends on triangular hip ends, a mansard with a curb, and a courtyard roof whose eaves run round the court.
Slabs wear the new `UvMode::Slope`, which runs U along the level and V up the slope,
so tile courses are level on every face, the same way up on front, back and hip-end slopes, and meet at the hips.
In a merged group the mode is read in the building frame, so `ashlar-manifold`'s `group_uvs` has an arm for it.
Without that arm a merged building would silently box-map it.

Hips and ridges are capped, not mitred.
Two slabs square to their own planes leave a V groove above a convex fold, and a cap sweep covers it.
At a valley each slab's square end is buried in the other.
Capping keeps every slab a plain extrusion of one face, and it keeps the roof built from the same primitives as everything else.

### A room may be a prism

`Room` gains an `outline`: the plan in the room's own frame, counter-clockwise, inside its box.
`size` stays the bounding box, and `Room::contains` tests the prism when an outline is set.
The cooked file moves from version 3 to 4 for it, and 4 is the only version read.
The content cache's `FORMAT` moves from 11 to 12.
`ashlar-bevy`'s portal culler is unchanged and still builds a box per room from `size` and `pose`.
It errs toward drawing, so a box larger than its room draws more and never less.

### Floorplans take polygon rooms

`Floorplan` accepts simple-polygon rooms over 0.5 m² with sides of at least 0.2 m.
An exterior wall may meet its neighbour at any corner from 60 to 300 degrees: a right angle keeps the pinwheel extension a rectangular plan always had,
and any other corner is mitred.
Partitions meet each other at right angles only and meet an exterior wall at 20 to 160 degrees.
That is why the solver works in a principal frame, with the footprint turned so its longest edge lies along an axis:
partitions then run along `x` and `z` however the lot is turned.
Cutouts must lie in rectangular rooms, and so must the rooms below them.

### The facade grammar is a length solver

`ashlar::facade::FacadeGrammar` fits named modules to an edge length, as rows like `corner | bay* | entrance | bay* | corner`,
and stacks rows in tiers up the building.
It places nothing: `FacadeGrammar::place` returns `Placement`s, and `facade::instances` turns them into instances.
A module is either `Fixed` or `Stretch`, and only a stretch module takes up slack, because a `Pose` has no scale and a kit part is fixed geometry.
The corporate tower's hand-written `ring` is rewritten on it, and its recipe is unchanged bit for bit.

### The solver is deterministic and reports what it did

`ashlar::layout::generate` takes a `LotSpec`: a footprint, a storey height, the rooms each storey wants, adjacencies, a roof and a seed.
It puts one U-switchback stair core through every storey, cuts the rest of each storey into rooms by recursive bisection,
joins them with doors along a spanning tree from the street door, takes windows from the grammar's bays,
adds a plinth and string courses, and puts a `FootprintRoof` over it.
Room areas follow the weights roughly, and adjacencies are soft: kept where two rooms share a wall long enough for a door.
The same spec gives the same recipe on one machine.
`GeneratedBuilding::report` says what happened: each room's area against its target, each door and window, the stair links,
the windows the walls could not take, the adjacencies that were not met and why a roof fell back to a hip.
`ashlar::layout::seeded_spec` and `LotFamily` draw lots of six kinds, so the showcase and the acceptance test share them.

### The acceptance test is read from the mesh

`crates/ashlar-manifold/tests/generated_buildings.rs` meshes every generated building and requires an empty, unfiltered `coplanar_overlaps()`.
It builds the room graph from the meshed portals and the declared rooms, not from what the solver meant,
and requires every room to be reachable from the one street door.
From the middle of each stair's first flight it casts a ray straight up and requires the well to be open through the floor above and the ceiling below.
It runs 48 seeds by default, and 300 in an ignored sweep.
The solver may refuse up to a twentieth of the lots it is given, and the sweeps allow that; the 300 seeds built all of them.

## Alternatives we did not take

- **A recipe node for roofs or plans.** The mesher, the cook and every consumer would need to learn it, and the stage's point was that none of them has to.
- **Mitred roof faces.** A cap is one sweep along the fold, and a slab stays a plain extrusion of its face.
- **A priority queue for the skeleton.** It is the standard algorithm, and its stale events on simultaneous corners are the usual failure.
  Brute force at 256 vertices is milliseconds.
- **Arbitrary partition angles.** They need mitred partition ends and non-rectangular cutouts. Exterior walls take any angle; partitions do not.
- **Scaling a facade module.** A `Pose` has no scale, and scaling a kit part would distort its geometry.
- **Largest remainder for sharing requests among pieces.** It counts requests and ignores their weights.
  The solver scores every assignment of requests to at most four pieces by its worst area ratio instead,
  and falls back to a greedy assignment with swaps past nine rooms to a storey.

## What it costs

- The cooked file is version 4, and version 3 is refused, so every cooked file is cooked again and the cache is rebuilt.
  `BakedError::Version` still prints the full file's version for a refused cooked file, so a refused version 3 says the reader reads version 1.
- Rectangular plans no longer build exactly what they built.
  The villa plan fought itself for depth in 49 places the old test filtered out: ceilings that reached the room line and shared a plane with the partition tops,
  baseboards that ran into the next partition, and a back door casing sunk 2 mm into its wall.
  Fixing them in the shared path changed the ceilings, baseboards and back door casings of the villa, the timber cottage and the stone keep.
  `Stair` changed by millimetres too: risers stand 3 mm clear of the tread below, so every building that places one has new cooked bytes.
  The corporate tower is unchanged.
- Mitred and non-convex pieces are `Geometry::hull`s, not extrusions, because the kernel returns an extrusion's corners up to about 2e-9 m off,
  and a pier and the box collar beside it then do not fuse.
- A roof's collision is a hull per slab, so a face beside a reflex corner collides a little above the drawn roof over the valley.
- The portal culler sees a polygon room as its box.
- A hip over a corner sharper than about 47 degrees is refused by the fascia sweep, with the sweep's message and not a roof path.
  The seeded wedge chamfers its acute corner by 1.2 m, so a seeded lot never meets it.
- The solver is a first pass.
  It builds one kind of core, shares one footprint over every storey, refuses holes and leaves about a fifth of the facade's bays without a window.
  The roadmap lists what a second pass holds.

## What this does not do

- Furnishing. No room gets anything in it but what the solver placed.
- Courtyard footprints in the solver. `FootprintRoof` and `Floorplan` take holes, and the street scene's courtyard block is written by hand;
  `generate` refuses a hole at `lot.footprint`.
- Setbacks and terraces: every storey shares the footprint and one eave height.
- Shed and flat roofs on footprints. The old `Roof` keeps its shed and its four gaps.
- Straight, L and multiple stair cores, and a corridor spine.
- Rewriting the city and sci-fi kits on the grammar. Only the corporate tower's ring is.

## Consequences

- `Room` has a field `outline`, which a struct literal must give, and `Room::new` sets it empty.
- `UvMode` has a variant `Slope`, added last. The enum is `#[non_exhaustive]`, so a game's `match` already has a wildcard;
  `ashlar`'s `project_uvs` and `ashlar-manifold`'s `group_uvs` carry an arm for it.
- `Floorplan` takes polygon rooms and its walls meet at angles; its validation has new paths under `storeys[s].rooms[r]`.
- `ashlar::layout`, `facade`, `footprint`, `roof` and `skeleton` are new public modules with new validation paths: `footprint.*`, `facade.*`, `lot.*` and `parts[{id}]...`.
- The showcase's `parametric-street` scene is the worked example:
  eight generated buildings on six kinds of lot, and a hand-written courtyard block under a roof with a hole.

## Amendment, 2026-11-19: houses, dress and furnishing

[ADR 0013](0013-glazing-and-houses-you-can-enter.md) takes up what this record left out.

- Furnishing is in: `ashlar::furnish` is the vocabulary, and `layout::{rooms_of, furnish_rooms, with_furniture}` place a catalogue's items in a generated building's rooms.
- `LotSpec` has `openings` (`OpeningSizes`) and `dress` (`HouseDress`), and `RoomRequest` has a `kind`.
  A dressed lot hangs leaves on the street door and on the doors between rooms, dresses its windows, picks finishes per room by kind and seed, and adds a doorstep.
  `dress: None` builds what it built, apart from the solver changes below, which every lot sees.
- `LayoutReport` has `blind_bays` and `slid_windows`, `RoomOutcome` has `kind`, `ring`, `floor`, `height` and `slots`,
  and `DoorOutcome` has `width`, `height`, `sill`, `normal` and `leaf`.
- A window that missed its bay's run now slides up to 0.4 m within it, and a bay that still takes none gets two shut shutters and a sill.
  Over 192 seeded houses 86.1 per cent of the bays have a window, and none has neither a window nor a blind.
  The first pass left about a fifth of the bays bare, so "about a fifth" above is the first pass's figure.
- The solver ranks a core by how few pieces too small for a room it leaves, retries a cut that fails moved as little as gives both sides 1.8 m,
  and tries last the cuts that leave a side over three times as long as wide.
  Seeds 0 to 47 had 14.3 per cent of their bays without a window against 22.2 per cent before, and 14.9 per cent of their rooms slender against 15.2.
- `seeded_house` and `HouseSize` draw village houses with a cottage-scale facade (`cottage_facade`) and `HouseDress::village`.
- A dressed window may open into the stair core beside a flight, with no stool, where an undressed lot drops it.
- The trim of a dressed lot joins its storey's merge group.
  The change is in `layout`, so a hand-written `Floorplan` and its budgets do not move.
