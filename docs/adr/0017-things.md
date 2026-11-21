# ADR 0017: Things

Status: accepted, 2026-11-20.

## Context

The furnished houses of [ADR 0013](0013-glazing-and-houses-you-can-enter.md) had furniture, and the furniture was boxes.
The owner said so plainly: "our props currently do not have the fidelity we need",
and asked for the rest in his own words:
"books, cutlery, chests, beds, cloths etc. - I want procedural libraries of these with high quality to make the world feel populated
(also need to consider performance here as well as how a game would author - you'll need placement control from the game side definitely)".

We looked before building.
Stills a metre from the timber cottage's pieces, by day, showed what a player would see at a table or a bedside.
The bed's mattress was one slab with a 45° chamfer, wearing the plaster graph, so hairline cracks ran across the bedding.
The pillow was a bevelled bar, and there was no sheet, no blanket, no seam and no sag.
The chest was a box with two flat bands and no lid, no parting line, no hinge and no handle.
A shelf held twenty books of one shape at three heights in two flat colours, at one even pitch.
Every wooden piece wore `library:wood-floor`, so a wardrobe and a headboard showed board joints and brick-like courses.

The recipe was not the limit.
Sweeps with intrinsic UVs, lofts, revolves, fillets, signed distance fields, joints and the weave and wood-grain nodes already existed, and nobody used them for props.
Three things were missing: anything that drapes, anything that inflates, and a way to say where a thing sits on a part.

Two more of the owner's words set the shape of the answer.
"In theory everything should be 'takeable', it depends on the game ... API wise we should leave it to the game, not the library",
and "this is more of a reference impl. than a provided library, so games will need to make their own also".

## Decision

A *thing* is a prop with a family, a stable id and a place.
The library holds the machinery: a grid solid, cloth and cushions, families, placement, ids and dispositions.
The families themselves (books, chests, beds and tableware, in a village style and a sci-fi one) are reference content in the showcase.
A game's content step decides, per placement, whether a thing is merged into its room or drawn loose as its own entity;
the library has no word for "takeable".

### Machinery in two new crates, families in the showcase

The grid solid and `Geometry::rounded_box` are in `ashlar`.
The cloth solver and the cushion shell are a new crate, `ashlar-cloth`,
so the root manifest can build it at `opt-level = 3` in the dev profile, as it does `ashlar-organic`:
a drape is an inner loop run millions of times, and every debug test that builds a house with a bed runs it.
The family trait, classes, placement, ids and dispositions are a second new crate, `ashlar-things`.
Both link no Bevy, do no IO and link no kernel, and the roadmap's first invariant names them with the other pure crates.
`ashlar-bevy` does not depend on either: the runtime reads `ThingRef`, `ThingMeta` and `CookedSocket`, which live in `ashlar`,
so `crates/ashlar-bevy/tests/boundary.rs` passes unchanged and a shipped game links no family, rule or solver.

The eighteen reference families are in `examples/showcase/src/things/`, as a game's would be.

### One new shape: a grid of points

`Shape::Grid` is a closed solid made from a grid of points.
`GridBack::Thickness` pushes the sheet back along its vertex normals and closes it with a rim: a cloth, a page, a cover.
`GridBack::Surface` closes it with a second grid that shares its border: a pillow, a mattress.
Cloth and cushions are generators that write a `Grid`.
The recipe stores points, not a simulation, so the kernel, the cache key and the level-of-detail ladder see plain data.
A grid's UVs are rest-space metres and survive a union or a cut, as a sweep's do, so a blanket's weave runs straight along the blanket however it falls.
A coarser level keeps every second or fourth row and column with the borders, so a level change does not move a fold.

### Cloth is solved once, at cook time

`ashlar_cloth::drape` is position-based dynamics with XPBD compliance, in `f64`, with a fixed step, a fixed order and no threads.
Its loop is `+ - * / sqrt` and comparisons, and a test reads the source to keep it so.
The same spec gives the same bytes on one machine; across machines it is very likely the same and not promised, as the roadmap's determinism rule already says.

The design asked for particle-to-particle contact between the layers of a fold, at 1.2 thicknesses.
A turned-down blanket crossed itself at every seed with that rule, at the crease and where both layers wrap the mattress's rounded edge,
because at 5 cm a cell is wider than the gap the particles keep.
What holds it is three rules beyond the design:
contact between a particle and the other layer's nearest triangle, at two thicknesses;
a crease floor, which keeps particles two apart at least `max(2 x thickness, 0.3 x rest)` apart, so a fold rounds over about one cell;
and tethers, which keep every free particle within its rest distance of the nearest pin, so a hung curtain does not sag past its length.
With them, no seed of the turned-down blanket crossed.

`ashlar_cloth::cushion` is closed form, not simulated: a rounded plan, a crown, a seam, ears pinched in, dents, button tufts and a slump,
on a grid graded fine at the seam and coarse over the crown.
It returns the seam path, so a piping cord is a closed sweep along it.
Its crown exponent is `1 + 3 x fullness`, not the design's `1 + 6 x fullness`: at 0.45 the design's curve was nearly square and the pillow rendered as a foam bar.

### Loose things are references to shared files

A building's cooked file lists its loose things as `ThingRef`s: an id, a file path, a pose, a room, a look, and the kind, class and tags copied from the file.
Every house that places the same variant of a book names the same file.
`ashlar-bevy` loads each distinct file once as a dependency of the building and spawns one child root per reference, an `AshlarBuilding` of its own on the thing's file.
So all of them draw from one mesh and one material, and Bevy batches them.
Merged things are ordinary instances in the room's storey merge group, as furniture always was.

We measured the batching before the slice relied on it, with 200 roots of one two-element thing file on this machine's GPU:
two bins of 200 instances each; the same two bins with every root's own `AshlarInstanceOverrides` (tint, wear, seed);
and four bins of 100 when every other root bound a second library.
`MeshTag` does not split a bin, and a material of its own does.

### Version 5 and `FORMAT` 13

The cooked file gains `things`, `sockets` (every socket with a surface on a placed instance) and `thing` (the metadata, set when the file is a thing).
Each is skipped when empty.
A version 4 reader ignores fields it does not know, so it would draw a house with none of its loose things and say nothing.
The bump turns that into a refusal, and the content cache's `FORMAT` goes to 13 so no cached version 4 file is replayed.
The full building file keeps its version: a recipe that sets neither `things` nor a socket surface writes byte for byte as before, and a test holds it.

### The game chooses how each thing is drawn

`ashlar_things::apply` takes a closure over each placement and its metadata, and the closure answers a `Disposition`:

- `Merged`, into the room's storey group: the cheapest, static for good.
- `Instanced`, its own entity on a file shared by every placement of the same variant.
- `Unique`, its own entity on a file of its own.

A placement's request is folded to one of the family's `variants()` (eight for a book) *before* it is arranged,
so the footprint a stack or a row is packed with is the footprint of the shape that is drawn.
The review found the first build folding after: a book was packed at one size and drawn at another, and floated 6.5 cm over the one below it, or sat 5 cm inside it.
The unfolded draw is kept on `Placement::look`, and the rest of an instanced thing's variation is a look packed into the existing `MeshTag`:
a tint of 0.95, 1.05 or 1.15 a channel, the request's wear, and three bits of that draw.
Merged things drawn by a rule are variants too, so a merged shelf is a few book shapes shared by the books on it.
No shader changed and no binding was added.

The slice's closure is the worked example.
The open journal on a study desk is unique, so it can be read.
Shelf books are merged, so a shelf is one batch a slot.
Other books, cups, bowls, plates, jugs and tankards are instanced and loose, so they can be taken.
Cutlery and everything else is merged.

### Ids are paths, not counters

A ruled placement's id is `{host}/{socket}/{rule}#{k}`, such as `s1-bed-1-chest-0/lid-top/chest-top#0`.
Its random numbers come from a stream seeded by the dressing's seed and everything before `#`.
So adding a thing at another socket, a rule for another host or a placement in another room renumbers nothing and moves nothing,
which `ids_stay_put_under_unrelated_changes` holds over 2,206 placements.
A save stores the id, or its `ThingId::hash64`.
Ids may hold `:`, because a surface placement's id starts with its host instance's id and those carry namespaces.

### The furnisher does not change

`layout::furnish_rooms` keeps its draws, ids and footprints, because every slice view, light, walk waypoint and furniture test reads them.
Things are placed *on* furniture, by a dress step after it, never on a floor a walker crosses.
The household catalogue's bed and chest are rebuilt on `village:bed` and `village:chest` at the catalogue's sizes and ids,
its bookcase is the carcass with four shelf surfaces, and the clutter the rules now place is gone from the parts.

### Classes set reach and shadows

A thing's class is cooked into its file's level ladder and shadows, so the runtime adds no logic per class:

| Class | Levels end | Casts | Most triangles a level |
| --- | --- | --- | --- |
| `furniture` | 15, 40, 60 m | every level | 14,000, 3,500, 400 |
| `small` | 3, 10, 20 m | none | 900, 150, 24 |
| `tiny` | 1.5, 6 m | none | 300, 40 |

The sun's cascades and the room lights' maps see the furniture and not the clutter.

### Material where it is texture, geometry where it is outline

Weave, grain, end grain, stitches, ticking stripes, title blocks, page edges and status lights are material.
Silhouette, bevels, folds, sag, seams and piping, hinges, straps, rivet heads, latches and handles are geometry, because they read in outline at a metre.
Eleven graphs were added to the library for the first list:
`library:linen-weave`, `wool-twill`, `ticking`, `leather`, `ripstop`, `paper-block`, `book-cloth` (an atlas of sixteen covers),
`joinery-oak` (with an `end_grain` parameter), `moulded-polymer`, `anodised-metal` and `status-strip`.
They are library graphs and not showcase ones, because a game wants leather and linen whether or not it wants our books.

### Breadth: tableware and cutlery

Beside the book, the chest and the bed in both styles, the pass built plates, bowls, cups, tankards, jugs, knives, spoons and forks for the village,
and a tray, a mug and a spork for the sci-fi kit.
They make the rule that lays a table real.
Rugs, curtains, tablecloths, wardrobes and the rest wait.

## Alternatives we did not take

- **Modules of `ashlar` instead of two crates.** The cloth solver needs its own optimisation level in debug builds, and a crate is the unit Cargo sets that on.
- **Cloth as a recipe node solved by the kernel.** The cache key would be a simulation and the ladder could not coarsen it; points are data.
- **An `Sdf` pillow.** It meshes at one edge length everywhere, about 2,600 triangles for a 60 by 40 cm pillow at 2.5 cm, and its triangles do not follow the seam.
  The cushion shell is 672 at 2 cm.
- **A unique mesh for every loose thing.** Two files with the same bytes are two assets to Bevy and two bins; folding to variants keeps a room's loose books to eight.
- **A "takeable" flag in the metadata.** It is a game's word. The closure sees the kind, the tags, the state and the socket, which is what a game decides on.
- **Counters for ids.** A counter renumbers every later thing when one is added; a path changes only at its own socket.
- **Changing the furnisher to place things.** One random stream per room means any new draw re-rolls the room, and the slice's views, lights and walks read where the furniture stands.

## What it costs

Measured on this workstation (an RTX 4090 over Vulkan) on 2026-11-20, one run each unless it says otherwise.

- **A drape.** The reference blanket, 1.6 by 2.2 m at 5 cm (1,485 particles), 240 steps of 12 passes, in release:
  0.345 s laid flat and 0.415 s turned down, the same bytes twice.
  The turned-down blanket ends still moving at 0.19 m/s after 2 s of simulated time; it does not show in the stills.
- **A thing's triangles at level 0**, its default request: a book 416 (568 at the worst of twelve seeds), a chest 6,624, a double bed 10,388 (13,688 at its worst),
  a slate 748, a cargo case 3,860, a bunk 5,288, a plate 612 to a jug 850, a knife 108 to a spoon 230.
  The chest is over the design's 3,000 and the cargo case over its 3,500 (grooves, wrapped straps and rivets); every level of every family is under its class's ceiling at every seed and state tested.
- **A room.** The design allowed 40,000 level-0 triangles a room, merged and loose.
  With shelf books at full detail the two-bookcase living rooms were 55,216 to 71,547, so shelf books are drawn at `detail = row` without raised bands.
  After the review's fold of merged requests to variants, the brick house's living room measures 39,675, and the ceiling is the design's 40,000.
  Every other room is under 28,000, as measured before the fold. The most loose things in a room is 17, over 7 files, and the most merged batches 17, in the bedrooms.
  A room's loose files are counted as distinct (file, mesh, material) triples at level 0, held to 16; at most 9 are in any room.
- **A house.** The stone house, the largest, is 127,354 level-0 triangles and 2,521,854 bytes; the brick house is 2,050,819 bytes, the baker's 1,670,028 and the cottage 861,676.
  Before the pass the houses were 19,480 to 40,617 triangles and 0.60 to 1.17 MB.
  The house ceilings are 144,500 triangles and 2,850,000 bytes, set when the stone house measured 131,360 and 2.59 MB, and not lowered after the fold.
  The stone house is still 15 % over the design's 2.2 MB cap, because at about 20 bytes a triangle the design's two caps could not both hold.
  Either the cap moves or that house loses triangles; that is a decision for the owner and nobody has made it.
  [ADR 0019](0019-populate.md) restates the question with its own numbers: the stone house is 154,623 triangles and 3,258,286 bytes, and the house ceilings are 175,000 and 3,300,000.
  The 2.2 MB cap is still not met, and the decision is still the owner's.
- **A chunk.** Measured before the review's fixes, so a little high: the worst near chunk of the settlement spawns 803 pieces (ceiling 884, from 688), 40 loose things (ceiling 44) and 267,152 bytes of thing files (ceiling 293,868).
  A far root still loads every file of its things, because they are dependencies of its building, which the shared files keep small.
  The settlement's files and materials grew with the beds, the merged shelves and the things' materials: 57 materials and 5,437,842 file bytes in the worst near chunk.
- **The content step.** The web content step ran cold in 292 s against its ceiling of 551 s. The template's settlement writes 15 loose thing files, 0.3 MB in all.
- **Frame time.** The game's `--time` mode over 300 frames at the median and the 95th percentile, in ms, before the pass (a build of 01:42 that night, before the air tuning) and after:

  | Shot | Median before | Median after | 95th before | 95th after | Opaque pass before / after |
  | --- | --- | --- | --- | --- | --- |
  | `stone-kitchen` | 10.9 | 8.33 | 14.3 | 10.54 | 0.34 / 0.38 |
  | `stone-bedroom` | 11.4 | 8.84 | 15.8 | 11.28 | 0.27 / 0.35 |
  | `cottage-living` | 11.7 | 9.02 | 15.2 | 11.17 | 0.28 / 0.32 |
  | `brick-study` | 12.5 | 9.50 | 17.0 | 11.68 | 0.23 / 0.26 |

  The after is faster because the build and the air commits between the two runs are, not because of the things.
  The honest reading is that the things cost less than the 1.0 ms the design allowed, and this way of measuring cannot say how much less.
  The GPU's opaque pass grew by 0.02 to 0.08 ms. `just spikes` measured a worst hitch of 7.7 ms and a 95th percentile of 6.1 ms, under 33.3 and 9.7.
- **The library.** Eleven graphs, 92 in all; the shipped library's compute stages went from 208 to 230.
  The book atlas at 512 and at 1024 is nearly the same at a metre, so the slice's 512 bake is enough for it.

## What is approximated

- A village bed's sheet and blanket are laid, not solved.
  The solver hangs a stiff blanket off a bed as a flat plate with ruler-straight hems, and one folded over its own head stood 4 to 6 cm past the bed's side under every setting tried.
  So the bed places its cloth on the mattress as the solver models it, a box with rounded edges: over the sides and the foot, and stood off it by wrinkles that only ever add.
  The wrinkles are ridges on the top, folds down the hang up to 34 mm deep, and a hem that wanders by a few centimetres. They are drawn from the seed, not from any physics.
  The made bed's turn-down is a strip of sheet that comes round the blanket's head edge in a roll 7 mm across and lies in the blanket's own wrinkles.
  A slept-in blanket starts 30 cm further down with its head edge askew and ridges twice as high, over a sheet rucked where the sleeper lay.
- A laid cloth is measured as made and refused, as a draped one was: every vertex of the thickened mesh must lie inside the footprint and off the mattress and the rails, and its longest edge within 1.15 of its rest length.
  The rails stand 60 mm in from the posts, so the mattress is 58 mm inside the footprint; the folds get the room that leaves.
  The first build clamped every front point inside the footprint after the solver had finished, which put the blanket up to 12.5 mm inside the mattress.
- The solver still drapes the bunk's slept-in blanket and its curtain. Each drape tries a list of calmer settings in order until one stays within the solver's limits and does not cross itself.
- Cloth is level 0's alone. Every second row of a wrinkled blanket can cross itself, which the kernel refuses, so level 1 draws a slab in the blanket's colour.
- A loose thing's file is cooked alone under an open sky, and the surface shader lights a vertex by the sky it was baked seeing.
  Indoors that washed every loose thing out: dark book cloth came out pastel and earthenware cream.
  The template bakes its houses' loose things as seeing 4 % of the sky (`houses::INDOOR_SKY`, through `Element::occlusion`). That is the game's rule, since the library cannot know a thing stands indoors.
- A merged thing draws at level 0 as far as the house's level 0 reaches, because it is part of the house's level-0 batches. Loose things change level by their class.
- The open book's pages are sweeps of a curved outline, not grid shells, so a merged open book unions; they read as an open book at a metre and not as paper.
- The table-settings rule's centrepiece, a jug and a bowl, slides along the middle line in 25 mm steps to the nearest free place, because at the middle the place settings' cups stand.
- Fidelity that is still short: the blanket's folds are shallow and regular beside a real one's, and nothing bunches at the foot or tucks under the mattress;
  a book cover at the slice's 512 bake has a texel of two millimetres, so its weave is the coarsest that reads as cloth and its gilt is two rules a texel wide;
  the furniture is chamfered boards, with one sawn trestle and two panelled doors, and no mouldings, dovetails or turned legs;
  the stripped mattress is a slab, and `scifi:slate`'s screen is static.
- Determinism across machines is not promised.

## What this does not do

The first pass's next pass is [ADR 0019](0019-populate.md), which built stools, benches, lamps, food, tools, sacks, barrels and crates on families, cloth that hangs through `ashlar_cloth::hang`, the cottage, the keep and the hab pod on families, and things on floors by rule; the list below is what stood open on the day this was accepted.
It still leaves chairs, curtains and tablecloths undone.

- Rugs, curtains, tablecloths and throws through the cloth solver; wardrobes, chairs, lamps, food, tools, sacks and barrels on families. Those are the next pass's.
- Put the cottage's and the keep's beds, chests and shelves on the families (`furnishings.rs`).
  Rebuilt that way they broke four triangle budgets (the cottage at 142,600 against 40,000), so `furnishings.rs` keeps its boxes until those budgets are raised on purpose.
- Rebuild the hab pod on `scifi:bunk`, or dress it. `things-scifi` shows the sci-fi families instead.
- Open a household chest. Every household chest in the four slice houses has a candle on its lid, so each gets the fixed lid; the slice places one hinged chest by hand at the foot of the stone house's first bed.
- Spawn at run time a thing the content step did not cook. A game that drops a book on a floor spawns its own `AshlarBuilding` on a thing file, which works and is not wrapped.
- Physics. Things do not fall, stack or collide with one another at run time.
- Lettering. A title is a block, a band or a label in the cover's atlas cell.
- Save anything. `Taken` is the seventh resource a save would keep, and nothing writes it.
- Hold a loose thing's levels with its building's `AshlarLevelHold`, or cull a thing inside a loose thing (a book in a loose chest) by room.
- Measure the frame time of the things against a tree without them, built the same way. The numbers above are two builds apart.

## Consequences

- `ashlar` gains `grid`, `Shape::Grid`, `GridBack`, `Geometry::grid`, `with_grid_uvs` and `rounded_box`; `thing` with `ThingMeta`, `ThingLook`, `ThingRef`, `SocketSurface`, `CookedSocket` and `ThingFile`;
  `Socket::surface`, `BuildingRecipe::things`, `BuildingBuilder::thing`, `Building::things` and `Part::slots`;
  `BakedBuilding::with_thing` and `with_level_shadows`. `COOKED_VERSION` is 5, and a version 4 file is refused.
- `ashlar-cloth` and `ashlar-things` are new crates. `ashlar-content` gains `Content::write_things` and `FORMAT` 13.
  `Placement` and `Arranged` gain a `look`, and `ashlar-world`'s composition carries each building's loose things under its prefix, as it does rooms.
- `ashlar-bevy` gains `AshlarThing`, `AshlarThings`, `AshlarThingSockets`, `AshlarThingSpawned`, `AshlarSystems::Spawn`, `AshlarThingReach` and `AshlarPlugin::thing_reach`.
  A building that places no things spawns as before.
- The slice's houses are dressed, its play layer takes loose things and opens a hinged chest's lid, and its tour has three more stills: `stone-bed`, `brick-desk` and `baker-table`.
- `budgets.ron` holds `things` and `thing_bytes` per chunk and the scenes `things-village` and `things-scifi`.
- The preview draws every family close with `--things DIR`, and `just things-gallery` runs it.

## What was seen

On 2026-11-20, natively, by the agents that built it; the owner has not looked yet.

- The gallery, 162 stills of the eighteen families: a hardback with a round spine, gilt rules or a label, and raised bands on leather;
  a boarded oak chest with grooves, a lid on a dark parting line, iron brackets, rivets, strap hinges, a lock plate and drop rings;
  a made bed with turned posts, a tufted mattress with piping, two pillows with ears, the sheet turned over a wool blanket with cream bands;
  a cargo case with bumpers, latches and a status strip; plates and bowls with foot rings and rolled rims.
  Cups and jugs showed the earthenware's crazing at the size of a cup, which read as crazy paving.
  The review's fix lays the glaze at a 0.12 m tile with finer crazing (cells about 7 mm, which a test holds), and it was not looked at in a render, nor was the flat shelf book's rounder spine.
- The slice: a laid table for six in the baker's kitchen, an open journal, a candle and a stack of books on the brick house's desk,
  bookcases of many heights and colours with a lying stack, and an iron-bound chest at a bed's foot with its lid up.
  The refectory table, its benches and the bookcase carcass wore the floor-board lattice; the household now remaps their `timber_frame` to `furniture`, the oak of the bed and chest, and a test holds it. That too was not looked at in a render.
