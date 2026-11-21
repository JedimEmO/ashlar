# ADR 0019: Populate

Status: accepted, 2026-11-21.

## Context

The owner asked for it in one sentence:
"I want you to basically expand on our collection of things and geometry so that we can make our game a believable experience.
i.e. feel naturally populated with things, clutter, devices, fences etc... you name it."
He had liked the first things pass ("looks nice") and the lens ("pretty darned good"), and asked us to skip phone devices.
[ADR 0017](0017-things.md) gave the houses books, cups and blankets on their furniture, and said the rest was the next pass's.

We looked before building.
Stills of the slice as it stood, taken from the release game on 2026-11-21, showed a settlement nobody lived in.
The street was a cobbled road between two houses on mown grass, with no fence, gate, bench, sign, barrel, cart or woodpile.
Behind the baker's house the lawn ran unbroken up to the back wall.
The green had one lamp post and a boulder, and the keep's guard room was a stair, a hearth and a table with bare walls.
The timber cottage's parlour was a stair, one box chest and a window, because `furnishings.rs` still drew boxes.
The generated rooms were dressed on their furniture and nowhere else: no hanging herb, no sack, no stool, no bucket, nothing on a peg.

The machinery explained the emptiness.
`dress` dressed sockets with surfaces on catalogue furniture, and a test held that nothing lands on a floor.
The arrangements were `Row`, `Stack`, `Settings`, `Single` and `Scatter`, so there was no pile, lean, hang or fill, and no thing had a hook.
`ThingId::prefix` split at the first `#`, so an id nested in another id would have drawn from its parent's stream.
`apply` baked every loose file under the open sky, and the slice then re-baked them as indoors by a constant, so a thing placed outdoors came out dim.
The `small` class casts nothing and ends at 20 m, which suits a room and not a yard in the sun.

The ground was the other half of the problem.
Walked from its own capture log, the lot behind the stone house spans 2.46 m of height, and the ground 11 m behind the baker's doorstep is 0.9 m lower.
A fence there has to rake up a slope or step down it, and a bucket has to stand on something.

Two measurements set the budget.
A merged house cost about 20 bytes a level-0 triangle, and a small loose thing file about 56 bytes a triangle, a jug being 850 triangles in 47,669 bytes.
The frame was bound by the CPU, at 8 to 9 ms with a GPU opaque pass of 0.3 ms, so entities were dearer than bytes.

## Decision

Populate is machinery in the crates we already have, 66 new families, eight material graphs and a rebuilt slice.
It changes no cooked format: the file stays version 5 and the content cache's `FORMAT` stays 13, because every new shape is ordinary `Geometry`.

### Floors and walls are dressed after the furnisher

`layout::furnish_rooms` keeps its draws, ids and footprints.
It seeds one random stream per room, so any new catalogue item would have re-rolled every room that the views, lights and walks read.
`the_furnisher_places_what_it_placed_before` holds this against a record of 191 pieces written before any change.

Three steps run after it.
`dress_floors` stands things on the floor that is left once the furniture, the door keep-outs and the walkable ways are taken away.
`dress_walls` hangs things on free wall in a band, and `dress_contents` fills what the first two placed: a shelf with crocks, a basket with loaves, a peg rail with a cloak.
`floor_plan` is the free floor they share, and `FloorRule`, `WallRule` and `ContentRule` are their rows.

A thing is held clear by 5 cm all round and by 0.45 m in front, its apron; a piece lower than 5 cm, a rug, is walked over.
Afterwards `walkable` floods the room with a walker of 0.30 m and refuses a floor that no longer joins its doors, `overlaps` compares things with things, and `outside_rooms` compares them with the walls.

### One machinery for each repeated shape

Four arrangements join the five:

- `Pile` stacks sacks, crates, bales and barrels without physics, keeping a thing only where `support` of its footprint rests on what is under it.
- `Lean` tips ladders, brooms and tools against the back edge, the top within 2 mm of the plane.
- `Hang` puts a thing on a hook socket, its `Family::hook` point on the socket's origin.
- `Fill` packs small things into a container's surface on a jittered grid, with an optional second layer in the hollows.

One cloth helper, `ashlar_cloth::hang`, makes every banner, wall hanging, cloak, washing line and awning.
It takes the retry ladder of calmer settings that lived in the bed's family, so the bed and the new cloth share it.
One spine constructor, `Spine3D::filleted`, rounds a polyline's corners into arcs for conduits, brackets and bails.

One run machinery serves every fence, drystone wall and railing.
`lay_run` lays a `RunSpec` over the ground into stations, bays and gates, and a `RunStyle` draws them.
The showcase has five styles: `village:wattle`, `village:post-and-rail`, `village:picket`, `village:drystone` and `scifi:railing`.
A bay rakes up a slope to the style's `max_grade` and steps past it; a gate is a hinge named `gate-{opening id}`, or `-a` and `-b` for a pair of leaves.

### A household decides the clutter

A seed gives a house a `Household`: an occupation, a wealth and a tidiness, and from those a density.
`Household::draw` picks from `Occupation`s by weight, and the showcase has seven: baker, weaver, smallholder, clerk, smith, woodcutter and miller.
A rule carries a `When` over occupations, wealth and tidiness, and `select` keeps the rows that hold.
`Kit::role_params` gives a role parameters, so a household under 0.3 in wealth eats from wooden plates and one under 0.5 lights its rooms with iron candlesticks.
So the baker's yard has flour sacks and a long woodpile, the weaver's living room a spinning wheel, and the smallholder's cottage is poor and untidy.

### Set dressing is merged, interactables are loose

Clutter nobody acts on is merged into its room's storey group, drawn from the family at a lighter `detail = merged`.
Things the play layer takes, opens, reads or lights stay loose: loaves, cheeses, bottles and crocks on a table, cups, bowls, plates, jugs, tankards, buckets, lanterns and candlesticks.
`apply` refuses a merged thing on a loose host before it adds anything.

### Yards are structures of their own

Each house's fence and yard is one structure, `{site}-yard`, placed by the house's plot with no pad.
The green gets `common` and each chunk the road crosses gets `street-{cx}-{cz}`.
They are built after `generate_world`, so `lay_run` and `dress_lot` read the graded ground through `GeneratedWorld::sample_height`.
A structure with no pad changes no terrain and no scatter, and a test holds that.
The house files do not grow with their yards.

A `Lot` is a parcel round a house with its doors, its ways and its keep-outs, and `dress_lot` stands each rule's things on it by `YardRule`.
A thing stands 2 cm under the lowest of its footprint's four corners, and a spot whose corners differ by more than the `Ground`'s slack is skipped.

### Exposure and twins

The library takes over what `houses::indoors` did.
`Exposure` says how much sky a loose file is baked under and, optionally, which class it is cooked over, and it is folded into the file's digest.
A bucket indoors and the same bucket outdoors are two files, and a placement under `Exposure::OPEN` keeps `apply`'s digest, so nothing already cooked changes.
`Twin` writes the same request again at `{digest}@{suffix}.ashlar` in another state or exposure.
`ThingClass::outdoor` is the class for the open: 6, 25 and 50 m, casting at level 0.

### Devices are joints the play layer already understands

Gates are hinges, so the slice's door rule opens them.
A cupboard's doors are hinges, a crate's lid is a hinge called `lid` and is searched like a chest, and the well's crank is a hinge called `crank`.
A lit lantern is a swap to its `@lit` twin, the same transform and thing with a point light at its flame.
Lamp posts, braziers and torches light by night through the fixtures, and a street light has no room.

### Places rebuilt on families

The household catalogue's barrels, crates, candles and rug are the families' things at the catalogue's sizes, with new sockets: a hearth crane and mantel, a worktable's top and under, bench pegs.
The timber cottage and the keep keep their instance ids and play rows and are dressed by hand from tables, `COTTAGE_THINGS` and `KEEP_THINGS`.
The hab pod's bunk, console, lockers and crates are families, and it has a service panel, a terminal and floor lights.
`parametric::populated_house` runs the steps and refuses a house that fails them.

## Alternatives we did not take

- *New catalogue items for floor things.* They re-roll the furnisher's stream for every room, and every view, light and walk that reads where the furniture stands would move.
- *Everything loose.* Every crock an entity costs about 2.5 entities a thing, and a near chunk would carry about 2,500 more on a frame already bound by the CPU.
- *Yards inside the house files.* The yard would grow the house past ceilings it already strains, and it could not read the graded ground, which does not exist until the world is generated.
- *A new crate.* Floors, walls, lots and runs are placement and make no geometry, so they belong beside `dress`; a crate would split one vocabulary in two.
- *A shader bit for the sky a thing was baked under.* `MeshTag` packs all 32 bits, so a bit would mean a runtime and shader change. A second file per exposure costs bytes and nothing else.

## What it costs

The houses at level 0, release, `LodPolicy::ladder`, after catalogue pieces that union into a storey were asked for `detail = merged`:

| House | Near / far / joints | Triangles | Bytes |
| --- | --- | --- | --- |
| baker | 294 / 71 / 5 | 100,227 | 2,124,033 |
| stone | 391 / 96 / 7 | 154,623 | 3,258,286 |
| cottage | 156 / 47 / 4 | 55,182 | 1,348,534 |
| brick | 344 / 103 / 4 | 120,081 | 2,515,013 |

The stone house was 125,804 triangles and 2,554,783 bytes before, and 199,451 and 3,932,448 before that lever.
The ceilings in `houses.rs` are 175,000 triangles and 3,300,000 bytes, up from 144,500 and 2,850,000.
A room is held to 48,000 triangles and 24 merged batches, where 40,000 and 18 held before; the largest, the brick living room, is 44,223.

The yards, measured in the release cook before the fences gained colliders:

| Structure | Bytes | Level 0 triangles | Level 0 pieces |
| --- | --- | --- | --- |
| house-baker-yard | 553,456 | 24,836 | 19 |
| house-stone-yard | 1,032,195 | 39,838 | 24 |
| house-cottage-yard | 906,795 | 38,304 | 17 |
| house-brick-yard | 545,903 | 22,551 | 17 |
| cottage-yard | 659,872 | 28,512 | 9 |
| common | 290,304 | 9,786 | 16 |

The stone house's yard is 1,049,584 bytes with the colliders, over the 1.0 MB the design allowed and under the 1.1 MB the test holds.
The cottage draws 104,728 unique level-0 triangles, up from 30,970, and the keep 95,910, up from about 39,300; their tests hold 110,000 and 100,000.
The sci-fi scenes stay under their 400,000.

The cook writes 42 loose thing files in 1.1 MB, up from 23 in 0.6 MB, and binds 107 materials, up from 77, whose maps and impostors are 102.2 MB, up from 71.9 MB.
The cook is 207 s cold and 7 s from the cache.

Over the design, and not settled:

- the near chunk's file bytes measured 9,577,101 against 9,500,000 before the merged-detail lever, and the ceiling in `budgets.ron` is 10,534,812, which `just budgets-propose` wrote and nobody has agreed to; the lever should lower it and nobody has measured by how much;
- `ROOM_BATCHES` is 24 where the design held 18, because batches are materials and the lever does not touch them;
- frame time, before the lever, rose by 0.99, 1.12, 1.59 and 1.46 ms in the stone kitchen, stone bedroom, cottage living room and brick study, against 1.0 allowed; the GPU's opaque pass did not move, so it is the CPU.

`just spikes` measured the walk's p95 at 7.0 ms against a ceiling of 9.7, and its worst hitch at 7.6 ms against 33.3.
The flicker check counts 75 on `sun-patch` and 60 on `beam` in `plain`, against ceilings of 110 and 123.
The family tests take longer: about 30 s more in a debug build, for the three drapes that solve on first use.

## The tuning

The owner judges the slice at arm's length, and the first stills after this pass showed rooms that had barely changed.
A generated stone kitchen gained a shelf of crocks and two strings of herbs, and its walls, sills and floor read as before.
The yards were lawns with a fence, the drystone wall read as a zig-zag, and the well, the stall and the cart were near white in the sun.

Three causes kept the rooms bare, and the rules were only one of them.
Every window kept 0.5 m of floor clear for anything, so a basket could not stand under a sill, and every room's windows took most of its free wall.
A corner rule wanted a free square of 0.8 m, which no generated room had.
And each rule dresses one strip a room, rolled at its chance times the household's density, so a room with three bare walls took three lucky rules.

We changed the machinery for the first two.
`dress_floors` lets a rule whose things all stand lower than the room's lowest sill, less 3 cm, use the floor under a window, and keeps every other rule off it as before.
A corner is now as big as its rule's depth, from 0.3 m to 0.8 m.
`Anchor::Under` lays a flat thing under a catalogue item, a rug under a table or at a bed's foot, clear of the door ways and the other furniture but not of its host.
`dress_sills` stands crocks, jars and bottles on a window's stool, 32 mm over its sill, clear of the curtains at the jambs.
The range has a `shelf` socket and the dresser a `top`, so the kitchen's mantel and the dresser's cornice hold things.

The rules do the rest.
A rule may be copied, `{id}-2` and on, each with its own stream, so a kitchen gets herbs on two walls; `parametric::populate` takes the last floor thing out again while a room fails `walkable`.
The slice dresses three of its houses 0.15 fuller than their households' density, and a shelf in a living room, a bedroom or a hall holds a row of books where a kitchen's holds a row of crocks.
A yard gained a water butt, crates and sacks along its back fence, and a bench, planters and a bucket under its windows; the smallholder's beds, hives and scarecrow are terraced into the slope at 25 cm of slack when no ground within 12 cm is left.
Each house's spur has a bench, the baker's crates, barrel and flour sack, or the smallholder's cart beside it on the verge, and the green's spur a trough.

The drystone graph's course waves were not periodic over its repeat, so each course climbed across a metre and dropped back at the next.
They are whole waves now, the courses sit half a course off the seam, and a course has two long stones over the metre.
In the slice, weathered oak is browner, the awning deeper, and things outdoors that wear dressed stone wear `integration:field-stone`, a darker tint of it.

One bug showed in the first stills.
The template lit every instance whose id contained `-range-` or `-hearth-` as that fire, so a kettle on the range and a jar on its shelf each grew a second fire in the air; a thing's id, which holds a `/`, is never a fixture now.

What it costs, measured in the release cook:

| House | Near / far / joints | Triangles | Bytes |
| --- | --- | --- | --- |
| baker | 321 / 71 / 7 | 111,500 | 2,658,610 |
| stone | 424 / 96 / 7 | 175,463 | 4,099,352 |
| cottage | 167 / 47 / 4 | 65,882 | 1,809,364 |
| brick | 379 / 103 / 4 | 136,387 | 3,329,573 |

The bytes bound before the triangles: a merged thing's triangle costs about 30 bytes, where a wall's costs 20.
We were allowed a quarter over 3.3 MB, so the house ceiling is 4,125,000 bytes and 180,000 triangles.
To fit, the stone house is dressed at its household's own density, a shelf's row book is 4 segments round its spine and not 5, a merged rug's weave is a 0.2 m grid, and the rules stand no chests.
A room is held to 48,000 triangles, the most is the baker's living room at 42,224, and to 31 merged batches, where the stone kitchen draws 30.
A yard is held to 1.3 MB and 50,000 triangles; the stone house's measured 1,245,102 and 48,030.
`just spikes` measured the walk's p95 at 7.0 ms and its worst hitch at 7.8 ms, against 6.9 and 8.0 before the tuning.

What the tuning did not reach:

- The stone house reads only a little fuller than before. Its eight rooms hold the byte ceiling at its household's density, so its kitchen's range shelf and sills fill or stay bare on the household's rolls, and its bedrooms have a peg rail and a picture and little on the floor.
- Instancing repeated merged clutter as parts of a file is still the lever; with it the stone house could be dressed as the others are.
- The keep's guard room gained a log basket, a bucket and a tankard, and the timber cottage nothing. Both are dressed by hand, and their rooms read sparse.
- A ceiling rack of drying herbs, pictures that vary by more than their frame, and a level 1 for the yard families that keeps their silhouette.

## What is approximated

- A hanging cloth is solved once at cook time and sways only on a `swing` joint, as a whole and not as cloth.
- A wattle hurdle is a waved sheet in a wicker material at wattle scale, not woven rods. It reads at a metre and not rod by rod.
- Merged set dressing draws at the house's level 0 to 60 m and goes with its level 1, and a yard's goes at the yard's level 1.
- Level 1 of most outdoor families is a few boxes, at 12 to 700 triangles. Only the handcart's wheels last through it.
- A thing on a slope stands on its lowest corner, so a barrel stays upright and its high corner is buried, by up to 14 cm at the slice's 12 cm slack.
- A gate's hinge axis on a slope is the ground's normal, so an open leaf leans with the ground, by 9.5 degrees at 1:6. That keeps its foot over the ground as it swings.
- The floor kept clear in front of a piece of furniture is a fixed apron, not the catalogue item's own clearance.
- A lit lantern is a swap of files, so its look changes in one frame.

## What this does not do

- Chairs, curtains, tablecloths and throws, the loom, the armour stand, the stook, kennels, grave markers and shrines, a sci-fi tool cart, antenna and dish, and the portcullis winch.
- Read a terminal's text in the slice. `scifi:terminal` is built and its screen has eight layouts, and the slice has no sci-fi place.
- Lettering, animals and bees, physics, a drop action and a save format.
- Instance repeated merged clutter as parts of a file, so a hundred onions are still a hundred pieces in a merged room. That is the lever that would bring the houses under their old ceilings.
- Walk a person from a back door to a gate. A yard has one way, the street spur, and each ground-floor door gets only its 1.2 m apron, so a woodpile and a handcart can close the ground between a back door and the gate and no test would see it.
- Join two fence styles at a corner. The second style starts 0.25 m along its side, which leaves about 0.15 m of air between the end post and the next run's first post, too narrow for the walker and visible.
- Light a lantern's flame in the air. Torches and braziers have flames; a lit lantern has its glowing panes and a point light.
- Put a cargo rack or a hydro tray in the hab pod. They do not fit its cabin beside the bunk, galley, console and lockers, and stand in `things-hab`.
- Carry a thing outdoors. The slice has no drop action, so it writes `@lit` twins and no `@open` ones, and `Twin` is how a game that has one would.
- Cover the release walk test with a leg aimed at a fence beside each gate. `every_style_stops_a_walker_between_its_posts` runs in the normal suite over every style; the walk leg waits for whoever next runs `just slice-check`.
- Look at the lit lanterns' pools of light, or test `light_streets`.

## Consequences

- `ashlar` gains `Spine3D::filleted`.
- `ashlar-cloth` gains `hang`, `hang_ladder`, `HangSpec`, `Weight` and `Hold`.
- `ashlar-things` gains `Arrangement::{Pile, Lean, Hang, Fill}`, `Around::hooks`, `Family::hook` and `Family::surfaces`, `Kit::role_params` and `Kit::params_of`, `LEANING` and `HUNG`.
  It gains the steps `floor_plan`, `dress_floors`, `dress_walls`, `dress_sills`, `dress_contents` and `walkable` with `FloorRule`, `WallRule`, `SillRule`, `ContentRule`, `Anchor` (with `Under`), `Over`, `STOOL_TOP` and `WAY_RADIUS`, and the checks `overlaps` and `outside_rooms`.
  It gains `Household`, `Occupation`, `When`, `Ruled` and `select`, the yard's `Lot`, `Ground`, `YardRule` and `dress_lot`, the runs' `RunSpec`, `RunStyle`, `lay_run`, `build_run` and `boundary_run`, and `Exposure`, `Twin`, `ApplyOptions`, `apply_with` and `ThingClass::outdoor`.
  `Around` has a new public field, `Gate` carries `cross`, and `ThingId::prefix` splits at the last `#`; an id with one `#` keeps its stream, and all 641 in the four cooked houses have one.
  `check` accepts a placement as a host, and `walkable` takes the furnishing's parts.
- `houses::indoors` is gone, and the template bakes its loose things through `Exposure`.
- `ashlar-material` ships eight graphs: `library:wicker`, `straw`, `weathered-wood`, `rope`, `drystone`, `produce`, `screen` and `painted-canvas`, all baked to maps, none blended or cut out, none adding a binding, so the browser floor does not move.
  The showcase defines 35 materials and three atlases over them, and `examples/web/src/catalog.rs` has a line for each graph.
- The showcase has 84 families, 66 of them new, and five run styles, `things::styles()`, with the household and outdoor rules in `things::rules`.
  `Scene::ThingsKitchen`, `ThingsYard`, `ThingsKeep` and `ThingsHab` bring `Scene::ALL` to 35, and the picker does not show them.
- The template has `yards`, `streets` and `Structures`, `Site::household`, `play/devices.rs`, a street light with no room, and 69 tour shots in place of 59.
  `budgets.ron` holds the new structures and scenes.
- `just things-gallery` draws 84 families.

## What was seen

The stills are under `target/roadmap-stages/populate/` and were looked at by the agents that built each part.
They changed what was built, and the list is the evidence the families reach arm's length.

A barrel read as a cooper's, with 18 staves and four hoops; the bucket's staves took their grain across until the family mapped them round.
The sack first read as a bottle, stiff with a vase neck, and now spreads at the foot and gathers to a tied tuft; at a metre it still reads a little like a fallen bottle, standing or lying.
The herb bundle was a green cone and is seven splayed sprigs.
The first woodpile was thin wedges that read as shingle, and is halves of logs 30 to 38 cm across.
The scarecrow's coat was one flat sheet that read as a banner, and is two sleeves and a body.
Post caps floated at twice their height until a still of the post-and-rail on a 1:3 slope showed it.
A lantern's horn bound to a lamp shade glowed unlit, and is bound to tallow, so the lit twin is the one that glows.
The range read as a box with a flat red door, and has a recessed firebox with coals.
The first woodpile in the slice stood in front of a back window, so yards now keep off the ground under every ground-floor window.

Of the materials, `library:drystone` is the best of the eight, with flat field stones in wavering courses and black voids with small stones wedged in them.
`showcase:crust` is the weakest, because its splits read a little like scratches at a metre.
The stills of the cloak, the hat's brim and the herb material are short of the bar: the cloak reads as a cloth hung by its shoulders, and the herb as cobbles at the material's scale.

The review of the finished code found five failing showcase tests and a clippy failure, and the fixes are in:

- Six families z-fought: bark, cups, hubs and a ridge lay on the plane of the face they met, and each is now a millimetre in.
- Only a fence's posts, gate leaves and drystone body had colliders, so a walker passed between any two posts. Every bay now carries a `Collision::Hull`, and a test throws rays at every style over level, raked and stepped ground.
- A gate leaf hung from the higher post's ground, so on a slope it floated by the opening's rise, up to 0.2 m on the `things-yard` scene's 1:6 slope. Each leaf now hangs from its own post and rakes with the ground.
- A yard thing stood on the mean of its corners and floated up to 7 cm at its low corner, and the test that should have caught it skipped anything above its highest corner. Things stand on the lowest corner, and both tests decide what is piled from the placement's rule.
- The hand-dressed cottage, keep and keep yard were checked against nothing but each other. `parametric::hand_furnished` reads back the furnished rooms, and checking against them moved a rug in the cottage and the guard room's trestle and forms, the lord's bed and four rugs and piles in the keep.
- A wall band reached through a low ceiling, because `dress_walls` never read the room's height. It stops 5 cm under it.
- The memo that keeps each drape for the life of the process hid any change in a drape from the test that makes a thing twice. `shapes::fresh` makes both afresh.

Four minor findings are open, and are in the roadmap's gaps: the back door's way to the gate, the gap at a style change, the catalogue's fit test, which allows the rebuilt pieces to fall short of their declared height by up to 0.11 m plus 2 cm, and the work the design lists as built and the reports list as open.
