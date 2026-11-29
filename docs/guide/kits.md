# A tour of the kits

The showcase in `examples/showcase` is a set of kits built with nothing but the public API.
They are there to be read and copied, not to be a style you inherit.
A game brings its own look; what it takes from here is how a kit is put together.

Every scene below opens in the preview with `just preview --scene <name>`,
and most of them are in the [gallery](https://jedimemo.github.io/ashlar/demo/gallery/) as well.

## The study pieces

`facade`, `entrance`, `outpost` and `office` are where the recipe API was first worked out.
A facade bay is one chamfered panel with its openings subtracted and trim added as further elements,
and the outpost and the office are those bays chained by sockets into a one- and a three-storey building.
They are small enough to read in one sitting,
and [`references/walkthrough.md`](https://github.com/JedimEmO/ashlar/blob/main/.agents/skills/ashlar-geometry/references/walkthrough.md)
in the geometry skill takes the facade apart element by element.

`basic` is the primitive fixture: one of every shape, drawn in diagnostic colours.
It exists for tests and for checking a mesher change at a glance.

## The corporate kit

![The corporate kit's courtyard block](../images/corporate-block.jpg)

`corporate`, `corporate-annex` and `corporate-block` are the kit in `corporate.rs`:
a double-height public podium, a lobby, and curtain bays on a four-metre grid, one ring per storey,
with a dark service riser up one side and plant and rails on the roof.
Glazing channels, pressure caps and transoms frame the panes; the projecting sills and cap courses
have drip edges. The lobby canopy has fascia, soffit ribs and supports, and the roof plant has
fan cowls, grilles and a coupled duct.
Every bay is one part placed many times, so a forty-storey tower is a few dozen unique meshes.

The ring of bays is placed by a facade grammar, `corporate::facade()`, fitted to the podium's and the body's four edges.
The recipe is the one the kit always had, bit for bit, and `examples/showcase/tests/corporate_grammar.rs` holds that.

`corporate-merged` and `corporate-block-merged` are the same buildings merged by storey.
A merged building unions each storey into one solid, which removes the seams between parts
and gives each storey one mesh in place of its parts.

## The house

![The house with its roof and upper storey cut away](../images/house-interior.jpg)

`interior` is a two-storey house built the way [ADR 0005](../adr/0005-merged-geometry-and-damage.md) says to build an interior.
Walls, floors, liners and partitions are *added* elements, and only the openings are subtracted.
This may look like the long way round, when carving rooms out of a solid mass would be shorter to write,
but a collision proxy is convex, so the proxy of a carved mass would fill the room it was carved from.
Window surrounds, projecting sills, door casings and dark metal roof edging finish the exterior.
Inside, skirting stops at the doorways and the partition has a casing on each side.
Open it with `--hide-exterior --max-storey 1` to walk its rooms from above.

## The sci-fi kit

![The frontier colony](../images/scifi-colony.jpg)

`scifi-kit`, `scifi-outpost` and `scifi-colony` are a frontier kit in the idiom of Anarchy Online and Star Wars Galaxies,
in `scifi.rs` and `scifi/`.
Adobe domes, capsule habitats on stilts, a flared hab tower, moisture vaporators, tube walkways and prefab modules,
most of them lathe-turned with `Geometry::revolve`.
The enterable ones carry furnished interiors with rooms and portals,
and a building varies a piece by overriding a slot's graph parameters on an instance,
a faction's hull colour or a weathered hut, never by copying geometry.
Dark metal and stained concrete, corporate blade signs, cyan readouts and amber warning lights
connect the colony to the city. Braced supports, docking collars, framed openings and service covers
belong to the shared parts; consoles, bunks, lockers and galleys carry their own fittings.
`scifi::outpost_seeded` and `scifi::colony_seeded` select from a finite palette and shared utility
packages. Fine collar sectors disappear at distance while the luminous accents remain.

### The station kit

The kit above is seen from outside, as a colony.
The template's [station](integration.md#a-second-place-the-station) is the same side of the repository seen from inside, lit by its own fixtures, and its kit is `examples/showcase/src/scifi/station/`.
It does not draw rooms.
A section is a plain hand-written `Floorplan` of rooms, walls and open doorways, and the kit stands in it as parts the content step places.

`structure.rs` holds what a corridor is made of: a rib every bay, with knees, a chamfered light bay where the wall meets the ceiling, a cable tray with a catenary loop, a pipe run with flanges and a valve, a handrail, a grating, a grille, a vent, a coloured band and a kick plate.
`doors.rs` holds the bulkhead, a door or a fixed seal, its `bulkhead_back` for the room on the other side, the hatch and the arch frame.
`viewport.rs` is a bezel lining every window the plan cuts, with a pane in `station:viewport-glass`, and `hull.rs` is the roof and belly plates that close a section.
Then there is a module for each section's own pieces: `cabin`, `galley`, `hydro`, `engineering`, `dock`, `bridge` and `exterior`.
Every piece wears a slot of `PALETTE`, 30 of them, so a section rebinds `band` or `glass` in its own building and the kit stays one.
A piece that needs a slot outside it, as the hydroponic racks do, is in `pieces()` and not in `parts()`, which the kit's test binds from `PALETTE` alone.

A sliding door is a part and not a plan feature.
A bulkhead has two slider joints whose `closes` names a doorway's portal, and the cook resolves each to the nearest placed portal of that id within 2 m, so a part stood in a plain doorway shuts it.
A bulkhead part carries its door's id, so a section that has two gets a part of each.
The frame is 3.6 m wide, wider than a corridor is, and its housings stand in the corners of the rooms beside it; the plans leave room for them.
The north side's pieces are authored with their wall at `+Z`, and a south side's is the same part turned half a turn about `Y`.

The same side also has three families.
`scifi:seat` is a console chair or a bench, `scifi:tool` a spanner, driver, meter or cutter that rests flat or hangs, and `scifi:bunk` is an open tube frame with two drawers, a head shelf and a privacy curtain through `ashlar_cloth::hang`.

## The dark city

![The metropolis by night](../images/metropolis-night.jpg)

`city-kit`, `city-block`, `city-alley`, `city-tower`, `city-landmark` and `metropolis` are the kit in `city/`,
and the largest example in the repository.
It takes the corporate kit's facade language tall and dark:
a deep wall of stained concrete, recessed windows in steel frames, a strip light in each window's head
and a lit line down each chamfered corner.

A tower is dressed in one of three styles, each with its own plans for its three tiers.
*Frame* towers have punched windows between tapered fins, *band* towers are brutalist ribbons between precast spandrels,
and *cage* towers are floor-to-ceiling glass behind a deep concrete frame.
The styles differ in massing too, so they read apart at a kilometre and not only up close:
a frame tower keeps a heavy lower tier, a band tower is a long slab on a short podium, and a cage steps in early to a slim shaft.
The generator picks a style per tower from its seed, and avoids matching neighbours across an alley.

Every setback is a built terrace, with a cornice, a coped and lit parapet and planters,
and every tower ends in a designed crown its topper stands on:
a louvred penthouse, lit steps, a tapered lantern, or an open ring of blades.
At street level a tower stands on a podium of piered shopfronts under a lit fascia,
with glazed sliding doors in a deep portal under a canopy.

The landmark in the middle of a city is the one building every skyline shot is composed around,
so it is designed as one.
It stands on a double-height colonnade over a composed forecourt,
glazed sky floors mark both of its setbacks,
and it ends in a tall lit lantern the spire grows out of.

Every storey is still one part per footprint, and every one is an office a player can walk into:
a lift lobby at the core, a glazed meeting room, desk benches with chairs, a server room,
and ceiling panels that light it.
A tower's ground floor is a lobby, with reception, seating and security gates on the way to the lifts.
All of it is interior, so it drops at the first coarser level of detail.

Between a lot's four towers run back alleys:
gutters, service shutters and loading bays, fire escapes with open grated landings,
air-conditioners, pipes, caged lamps, neon blade signs and lanterns strung overhead.
The sidewalks have lowered crossings, benches, tram shelters, news terminals and cycle stands,
and some lots are night markets of stalls and noodle counters.
Which pieces dress which alley and block varies by seed, and none of it is per-instance geometry.

What varies from storey to storey is material, not geometry.
Which offices are lit, which storeys are dark, and which neon a building wears on its crowns and corners,
are all instance overrides of a handful of definitions,
so a city of thousands of storeys costs a few dozen meshes and a few dozen materials.
That may sound too good to be true for a city this size, and it does have a price:
the 4 x 4 `metropolis` draws about 4.3 million triangles at full detail,
which is why that level only ever draws within sixty metres of the camera,
and why a test in `examples/showcase/tests/city.rs` holds the city to its budget at every level.

![A wet street and a back alley by night](../images/street-night.jpg)

Look at it by night:

```sh
just preview --scene metropolis --night
just preview --scene city-alley --night --zoom 0.35 --pitch 0.12
```

`metropolis` is `city::metropolis(seed, blocks)`, and the same seed lays the same city.
It is also the scene the content step bakes to measure levels of detail:
[ADR 0006](../adr/0006-baked-buildings-and-lod.md) has the numbers.

## The parametric street

`parametric-street` is `parametric.rs`: eight buildings generated from lots, 30 m apart, and a courtyard block at the end of the street.
The lots are a rectangle with gable ends, a three-storey L, a T, a U, a chamfered street corner, a one-storey wedge,
a chamfered corner under a mansard in `library:roof-scales`, and a two-storey L gabled on both arm ends.
Each comes out of `ashlar::layout::generate`, with its street door facing the street, a stair core stacked through its storeys and doors on every room.
The courtyard block is written by hand: four trapezoid rooms round a 10 by 8 m court under a hipped `FootprintRoof` with a hole in it,
because the solver does not cut holed lots yet.

`PageDown` in the preview cuts the street storey by storey, and the rooms, the doors and each stair's well show.
`examples/showcase/tests/parametric.rs` holds that the street fights nothing, that every room can be walked to, that every level is closed and that it stays inside a triangle budget.
[ADR 0010](../adr/0010-parametric-buildings-are-generators-over-the-recipe.md) says how the generator works, and what it leaves rough.

## The village houses

`village-houses` is four houses in a row, 16 m apart along `+X` with their street doors facing `-Z`, each generated, dressed and furnished: `parametric::village_houses`.
They are `parametric::VILLAGE`, a farmhouse in lime-wash with green paint and shutters (seed 1), an L-shaped house in ashlar with an oxblood door (seed 5),
an ochre cottage with blue paint and shutters (seed 2) and a corner house in brick with a black door (seed 6).
Each is `seeded_house` with the dress `HouseDress::village()` and a palette bound by `village_spec`, then furnished by `furnished_house`.
They have boarded street doors and panelled doors between rooms, barred windows with stools and curtains, far panes, blind bays, a doorstep and a finish per room, so the rooms differ in colour.

The furniture is `examples/showcase/src/household.rs`, and it is the worked example of a `Catalogue`.
`Household` offers the pieces the showcase already had, such as the bed, chest, table set and bookshelf, re-posed to the catalogue's origin (the middle of the back edge, front on `+Z`), and thirteen new ones:
a pendant, a bench with pegs, a rug, a hearth and a range that stand to the ceiling, a dresser, a worktable, a wardrobe, a washstand, a tub, barrels, crates, a desk with a stool and a candle.
Each item says its footprint, its mount, how much floor it keeps clear, the rooms it goes in and whether a room must have it, and `part` builds it per room with every element zoned to that room.
`SLOTS` lists the eleven material slots the pieces wear, so a game binds them once.
The pendant's shade has a slot of its own, `shade`, so a game can make it glow without lighting the metal; the table set, desk, chest, bed, dresser, hearth, range and bench carry clutter (a jug and bowls, books, a blanket, cups, a pot, a pan, a hat) in slots the part already wears.
Copy it and swap the pieces for your own; `furnish_rooms` neither knows nor cares what a bed looks like.

`PageDown` in the preview cuts the row storey by storey, and `--hide-exterior` shows every room furnished by its use: a hall with a bench and a chest, a living room with a hearth and a table over a rug,
a kitchen with a range and a worktable on flags, bedrooms with a bed off the door wall and a wardrobe, a bath with a tub, a store of crates and a study with a desk.
The preview draws joints shut, so the inner leaves show shut and their standing open is not seen there.
`examples/showcase/tests/household.rs` holds that every part fits its declared size, is interior and zoned, wears only the catalogue's slots, and that the four houses mesh with no coplanar overlap and lack no required piece.

The timber cottage and the keep take the same glazing as the houses.
Their panes are `showcase:leaded-glass` and `showcase:keep-window-glass`, clones of `library:window-glass`, with the far twins `showcase:cottage-glass` and `showcase:keep-glass` from level 1.
`examples/showcase/tests/windows.rs` holds that a near pane is clear and a far one mapped, and that every pane is in a portal.
[ADR 0013](../adr/0013-glazing-and-houses-you-can-enter.md) says how it is built, and what it leaves rough.

## The carved keep and its ivy

`keep::carved()` is the stone keep with a gargoyle on the left corner leg of its front and back parapets.
The recipe is the plain keep's with one part and two instances added, in the roof's merge group, so each beast is fused into the breastwork.
`carving.rs` holds the gargoyle: a field of blended ellipsoids, cones and capsules with a displacement for the mason's tooling,
smooth-unioned with a rounded block that runs into the wall and bored by a 22 mm spout.
It is meshed at 0.028 m, 7,366 triangles alone, and the carved keep draws 50,991 at level 0 against the plain keep's 39,300 or so.
It is whole at level 1 and gone at level 2.

`ivy.rs` grows ivy over the meshed keep from three roots, two on the front face left of the gate and one on the west face,
under a 6.6 m ceiling that stops it below the corbels.
`examples/showcase/tests/ivy.rs` grows ivy over the keep, the timber cottage, the villa and the stone bridge,
and holds every stem and leaf clear of the stone and out of every opening.
The gargoyle's wings read as large fins and its head as a dog's more than a demon's, and its look has not been judged since the ivy was repaired.
[ADR 0011](../adr/0011-sculpted-solids-and-surface-grown-ivy.md) says how both are built.

## The materials

Every surface in the showcase comes from `ashlar-material`'s default library of fifty-three surfaces,
bound through `examples/showcase/src/library.rs`,
which adds the kits' own definitions on top: the corporate stone, the dark city's windows, neon and wet roads.
A definition there is almost always a library graph with different parameters, not a new graph.
`sheet-<name>` shows any library surface on its own.
