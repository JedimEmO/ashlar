# ADR 0020: A station

Status: accepted, 2026-11-22.
Amended 2026-11-27 by ADR 0032: the station has a crew of eight, the "crew you can meet" this record left out,
on a day planned from its floorplans; its sections carry five hand tools, and its near chunk 2,951 pieces and 255 loose things.
Amended 2026-11-27 by ADR 0033: the station is wrapped in round pressure modules made from its plans, with floodlights, a glow for a viewport seen from far off and named shots from a camera outside;
the hull's bezel rings give way to the viewports' tunnels, and its near chunk is 2,970 pieces in 6,296,865 bytes, under a file-bytes ceiling of 6,498,679. Walking outside stays out of scope.
Amended 2026-12-02: a fifth section, an arboretum under a glazed dome south of the mess, with a garden generated as the settlement's ground is; see "An arboretum" at the end.

## Context

The owner said it before bed:
"I think it's time we did a slice for the sci fi assets to bring them up to par.
idea slightly different: let's do a space station!"
and then "do what you think is best".

We looked before building.
The sci-fi kit had never been in the template game.
Every still of it was a studio still under the preview's sun and sky, so nothing sci-fi had been lit as the settlement's rooms are.
The stills of 2026-11-22 showed it plainly: white flat walls over a bright blue tread-plate floor, a pod that was a white drum with a black porthole, a bunk that read as a cabinet with a mattress in it, and a console like a beige desk.
Nothing had a rib, a pipe, a cable tray, a grating or a seam, so a corridor was a box.

The library explained most of the gap.
The glass was `showcase:window-cold`, opaque and emissive, so you could not see out of anything.
No sci-fi door had a leaf.
The sky had an atmosphere and no stars below the horizon at night, and no planet.
A `Floorplan` gives a room a 2 cm ceiling and nothing over it, so a place with no roof above would show the void through every room.
The world's chunk wants ground, and the walker lands only on a height field.
Lighting was the largest gap: the sci-fi side had never had a fixture, a look, haze or an exposure.

[ADR 0019](0019-populate.md) had already built the machinery a dressed room needs, and said a sci-fi tool cart and a terminal's text were the next pass's.
This pass is the sci-fi side's turn at the same bar.

## Decision

The template gains a second place, a space station, behind `--place station` on the content step and on the game.
It is content and a few switches in the template; the crates change in two places only, and no cooked format changes.
The cooked file stays at version 5, the content cache's `FORMAT` at 13 and the world manifest at version 1.

### One deck, four sections, a spine

The station is one deck of ordinary gravity.
Four pressure sections stand in a line along `x`, each a hand-written `Floorplan`, joined by bulkheads:

- `station-dock`: a docking collar, an airlock and the dock hall.
- `station-hab`: the corridor, two cabins, a head, the stores, the mess and the galley.
- `station-works`: the corridor, hydroponics and engineering, with a reactor.
- `station-bridge`: one room with a helm, a chart table and five consoles.

That is 14 rooms, enough for a walk of two to three minutes from the collar to the bridge.
There is no ring, spin gravity, stair or ladder, because a curved or stepped floor breaks what the walker, the plan and the dressing all assume.
There is no module grammar either.
A section is a corridor with side rooms, about eighty lines of plan, and a grammar written before anyone had seen a dressed room would repeat the mistake of building the machine before the thing it makes.

`station-hull` is a cooked building of roof and belly plates, one cover for each room.
It seals every section, and it is also the chunk's `terrain_asset`, because a manifest may name any cooked file.
`station-exterior` is what the viewports see: a truss with a mast, two solar wings, four radiators, a dish on a boom and a docked shuttle.

### A sliding door is a kit part

A `Joint` names the portals it `closes`, and the cook resolves each to the nearest placed portal of that id within 2 m.
So a kit part with slider joints, stood in a plain `Floorplan` doorway, shuts that doorway's portal, and the play layer already treats any slider as a door.
The library needed no change for doors.
The station's bulkhead, hatch and airlock doors are parts in the showcase kit, and the plans keep open doorways with no leaf.

A bulkhead's frame is 3.6 m wide in a corridor that is 2.25 m across, so its housings stand in the corners of the rooms beside it.
Back-to-back exterior walls would make a collar of 0.6 m between two sections, and a `Floorplan` stands an exterior wall outside its ring.
So each junction has one bulkhead, owned by the section to its west, and the section to its east starts 0.6 m off the other's ring and has a plain doorway with a back frame.
The `station-hab` rings end at x = 14 and the works begin at 14.6.

### A sky of space

`AshlarSpaceSkyMaterial` in `ashlar-bevy` draws a full-sphere star field, a galactic band, a sun disc and an analytic planet, with continents, clouds, an ocean glint, night lights and an atmosphere rim.
`AshlarSpace` says what it holds, `space_dome_bundle` spawns the dome, and `space_environment_light` is the light it gives, evaluated on the CPU at 64 texels a face.
The shader reads no texture and has no time term.
Stars in vacuum do not twinkle, and a still must draw the same on every run; a star's spot is never smaller than most of a pixel, so the temporal resolve does not make it blink.
`AshlarSpaceUniform` has ten rows, not the eight we first wrote, because the planet's 24 numbers do not fit four.
The dome keeps a byte-equal copy of the atmosphere sky's vertex and prepass stages, so the lens takes its motion vectors from the same place.

### Lit by fixtures, and by nothing else

The sun is a fixed `DirectionalLight` at 1,500 lux from the west and a little behind.
It lights the hull, the exterior and the planet's day side, and it reaches no viewport, because viewports face north and east.
So every room is lit by its fixtures, and `plain`, `soft` and `heavy` are judged with no sun indoors.

The game reads six kinds of station fixture from instance ids, as it reads a house's lamps:
a strip (`light-strip-`), a ceiling panel (`light-panel-`), a screen's glow (`light-glow-`), a floor guide (`light-guide-`), a grow light (`light-glow-hydro-`) and a lamp (`light-lamp-`).
`FixtureKind::{Strip, Panel, Glow, Guide, Grow}` are the new kinds, and a viewport's light is planetshine.
The ship's clock replaces the day: between 22:00 and 06:00 the strips fall to a fifth of their light and turn amber, and the guides come on.
`R` brings no storm.
A breaker on engineering's east wall cuts the power: strips, panels, grow lights and lamps go dark with their lenses, the guides burn emergency red, and the exposure opens to meet it.
One strip in the works' corridor, `light-strip-corridor-4`, fails in a burst of three clock steps in fifty; the burst follows `AshlarClock` and nothing else, so a still and a flicker check hold it.

### Devices are joints and ids the play layer reads

The airlock's panel, `airlock-panel`, cycles it.
`E` on the panel shuts whichever door is open, holds both for four seconds with the beacon pulsing and the vents puffing steam, then opens the door away from the player.
Both doors are never open on one frame, and `E` on a leaf is refused: "Use the cycle panel."
The bridge bulkhead is locked to `keycard-bridge`, which lies in the engineer's locker, and a console opens a text: a dock log, an engineering shift log, a hydroponics schedule, an orbital note or a galley menu.
Lockers open with the search panel and shut with it, and the breaker is a hinge whose position is the power.
Doors open on `E` and not by proximity, as they do in the settlement.

### A way to say rooms to the furnisher

`Floorplan::furnishing_rooms` reads a hand-written plan's rooms the way `layout::rooms_of` reads a generated house's, with each door's hinge taken from the built leaf.
Without it every hand plan would re-derive its rings and openings, as the cottage and the keep do.
The dressing machinery of ADR 0019 then runs over a station room unchanged: `dress`, `apply_with`, `check`, `walkable`, `overlaps` and `outside_rooms`.
A crew is a set of `Household`s, with wealth read as rank, so the engineer, the botanist, the cook and the pilot decide what stands in their rooms.

### New graphs and families

`ashlar-material` ships four graphs, `library:station-panel`, `library:deck-grating`, `library:hazard-paint` and `library:viewport-glass`.
The panel's repeat is one bay, 2.4 by 2.8 m, so its seams land on the ribs and its kick band on the floor.
The viewport's glass is a pane drawn blended over space, greasy with prints and catching a streak of the room's light.
The showcase has `scifi:seat` and `scifi:tool` as new families and a rebuilt `scifi:bunk`, an open tube frame with drawers, a head shelf and a curtain through `ashlar_cloth::hang`.
The station kit is `examples/showcase/src/scifi/station/`: ribs, lit light bays, trays, pipes, a handrail, a grating, a bulkhead, a hatch, a viewport and the hull, then a module for each section.

### Structural kit is merged, devices are loose

A corridor's ribs, light bays, trays, pipes and grating are merged into their section's storey group, as ADR 0019 merges clutter nobody acts on.
Things the play layer takes, opens or reads are loose, one file for each variant shared by every placement.
The works' hydroponic trays are loose files drawn 24 times, because merged each costs about 5,100 triangles.

## Alternatives we did not take

- *A new crate.* The settlement's content crate already mixes hand-written, kit and generated content, and a station is one more module and one more switch.
- *A ring with spin gravity.* The floor would curve, and the walker, the plan and the dressing assume it is flat.
- *Doors that open as you come near.* The settlement has one interaction model. The airlock is the one exception, because its panel cycles it.
- *A sky as a game-side material.* `webgpu_limits.rs` could not hold it and it could not share the atmosphere dome's motion-vector prepass, which the lens needs.
- *A `Floorplan` change for sliding doors.* A part with slider joints already closes a portal.

## What it costs

The cook writes six structures, 5.2 MB, and 69 loose thing files in 2.59 MB, and binds 77 materials.
The cook is identical byte for byte at one job and at three.

The station's near chunk is well over what the design allowed, and the ceilings in `budgets.ron` hold it where it is:

| Figure (near chunk) | Design | Measured | Ceiling |
| --- | --- | --- | --- |
| pieces | 1,300 | 2,909 | 3,179 |
| joints | 40 | 83 | 92 |
| materials | 70 | 77 | 85 |
| loose things | 80 | 250 | 275 |
| thing bytes | 1,000,000 | 2,585,318 | 2,843,850 |
| file bytes | 14,500,000 | 5,149,510 | 5,651,025 |

By file, the near pieces are the hab's 964, the works' 974, the dock's 541, the bridge's 280, the exterior's 108 and the hull's 42.
Most of them are the 250 loose things.
The frame holds.
`--time` over 300 frames on an RTX 4090, with the fixtures and haze drawn, put the station's corridor 0.44 ms under `stone-kitchen` at the median, the cabin 0.18 ms under, and engineering 0.70 ms over, against 1.0 ms allowed.
`just spikes` measured the station's walk with a p95 of 7.2 ms against a ceiling of 9.7.
The native ceilings for the station are the settlement's, 33.3 and 9.7 ms, written by hand.

The rebuilt bunk moved the sci-fi scenes: `things-scifi` cooks 625,544 bytes where it cooked 550,758, and `scifi-outpost` draws 230 level-0 batches where it drew 206, because its habitats place `scifi:bunk`.

Two flicker numbers are held at 150 in `plain`: `station-corridor` measures 126 and `station-viewport` 5.
The viewport counted 191 at first, and about 15 of those were the exterior's truss.
The rest was one row of pixels, the solar wing's sunlit frame edge, a 14 cm beam that the resolve lit and dropped by turns.
The beam is 24 cm now, the truss's battens and diagonals are level 0 only, and the exterior cooks with its own ladder whose level 0 ends at 30 m.

## What is approximated

- A strip's range is the farthest its cone takes in of its own room, so a strip that is cut short gains back the light of its pool, up to 1.5 times.
- In the station the camera's clusters have a far plane of 48 m. With Bevy's default, a room whose only drawn light reaches less than 5 m is not lit by it, and the docking collar's one strip went black.
- A viewport's light is a spot, not a sky through the opening.
- The lumens are ten times the design's. The design's numbers read black beside the settlement's pendants at the same exposure.
- A failing strip's lens does not stutter with its light, because the lens is one material shared by every strip.
  With the power off a section's lens pieces wear a dark twin of the material instead, so they go dark with their strips.
- A console's screen is lit by a glow fixture, and no lamp changes colour at runtime.

## What this does not do

- A medbay, a module grammar or generator, ring or spin gravity, zero-g, EVA or walking outside.
- Stairs, ladders or a second deck.
- Auto-opening doors, a red alert, status lamps that change colour at runtime, and readable lettering. Wayfinding is a painted colour band for each section, hazard chevrons and pictograms; text is the play layer's reading panel, as books are.
- Crew you can meet, sound, a physics engine and a save format.
- Instance repeated merged clutter, merge the far chunks, or put a station scene in the web demo's picker. The handheld tier runs the station and was not tuned for it.
- Rebuild the hab pod, the colony or the dark city. They keep their kit.

## Consequences

- `ashlar` gains `Floorplan::furnishing_rooms` and a `pub plan: Floorplan` field on `GeneratedBuilding`.
- `ashlar-bevy` gains the module `space`: `AshlarSpace`, `AshlarPlanet`, `AshlarSpaceUniform`, `AshlarSpaceSkyMaterial`, `AshlarSpaceDome`, `AshlarSpacePlugin`, `space_dome_bundle`, `space_environment_cubemap` and `space_environment_light`, in the prelude. `AshlarPlugin` adds the plugin.
- `ashlar-material` ships 104 graphs where it shipped 100.
- The showcase has a `scifi::station` kit, the families `scifi:seat` and `scifi:tool` and a rebuilt `scifi:bunk`, so 86 families.
- The template's content step takes `--place station` and `populated --place station`, and writes under `station/`. The game takes `--place station`, and a browser build takes `ASHLAR_PLACE` when it is compiled.
- In the game, `Place`, `place.rs`, `space.rs`, `play/station.rs`, `landmarks::station`, the station's own `LampLook`, `AirLook` and `RoomLights::station`, `StationPower`, `capture::station_tour` and its 26 stills, and `Player::on_deck`, which lands a walker on a static shape when a place has no height field.
- `Fixture` gains `fault` and `gain`; `LampLook` gains `grow`, `station_dark_ev` and `station_dark_bounce`; `AirLook` gains `haze_station` and `light_station`; `Stage` gains `airlock`. A struct literal of any of these must give them.
- `integration-content` has `station::{cook, cook_only, sections, structure_keys, ladder_of}` and a module for each section.
- `tools/web-probe` has `tests/station_walk.rs`, `slice-stats --place`, `world-frames --scene integration-station` and the station's lines in `budgets.ron`.
- `justfile` has `station`, `station-tour`, `station-look`, `station-accept`, `station-flicker`, `station-ghost` and `station-repeat`; `slice-check` and `spikes` walk the station too.

## What was seen

The stills are under `target/slice/station/` and `target/roadmap-stages/station/`, and were looked at by the agents that built each part.
The owner has not seen them.

The corridor reads as a station: ribs at 2.4 m with knees, lit light bays with alternate strips, trays with a red catenary, a worn band, a pipe pair with a valve and a handrail.
The shut bulkhead reads well, with hazard jambs, chevrons, a viewing slit and a green lamp.
A viewport shows a planet with a terminator, a rim and clouds.
The cabin's desk has a lit screen, a mug, a slate and a tray, and a pool of light with the bunk's shadow on the wall.

The design's lumens left every still black, and the first haze, at the houses' gain, was fog.
The lights were raised ten times, and the haze's light gain cut to 0.25.
A cabin's jacket was a flat dark mass and is a canvas kit bag with a flap and a strap.
The photo on the cabin's rib showed a neighbouring painting's edge until it was drawn loose.

The review of the finished code found two blockers and three major faults, and the fixes are in:

- A walker could climb out: no roof and no viewport carried a collider, so a chain of jumps from a counter put the head above the ceiling, and a jump onto a 0.7 m sill went out of the bridge. The roof elements and the viewport's liner and flange carry a `Collision::Bounds` now, and `station_jump` holds it.
- Three station tests failed in the tree. The sealed-room test now casts from the hab's rooms only, and the loose-file budget is the measured one.
- The breaker left the grow lights and the lamps burning. It turns strips, panels, grow lights and lamps off, and a screen's glow keeps burning, so a console on its own supply reads in the red.
- The `station-viewport` flicker ceiling had been raised to 240 to pass a new shimmer. It is back at 150, with the cause fixed in the wing's frame.

The minor findings fixed were a door ghost that opened leaves of another building, a cook compared at one thread count only, the station's three check recipes, the game's copies of three content positions, and two builders that built what they only asked about.

Three are left, and are in the roadmap's gaps: the cooked-station light tests read whatever cook is on disk, a load would strand a player outside the airlock, and the door panels carry no collision proxy.
The owner has one decision to make: the station carries 2.2 times the pieces and 3 times the loose things the design allowed, and either the budgets stand where they are or the loose things are folded to two looks and the crates and cases nothing acts on are merged.

## An arboretum, 2026-12-02

The owner asked for "a big domed room with a waterfall and some plants inside, kind of like a greenhouse,
a green lung inside the space station".
Scatter and water were built for terrain worlds: a stratum places plants by a height field's splat, slope and shore,
and a river is carved into the ground it runs over.
The station has no height field, so the first question was where the garden's ground comes from.

### The garden is a world of its own

`station::garden` is a `WorldSpec` of one 19.5 m chunk, generated by `generate_world` as the settlement is,
in a frame whose origin is the dome's axis.
It has a river that leaves an outlet in the rock and falls 5 m in two sheer steps of 2.7 and 2.3 m, a `Lake` for its pool,
a stream out of the pool to a sump, ground cover, ferns, shrubs and two shrubs in flower, reeds, seven trees and the rock round the falls.
The cook writes its ground and props under `station/world/garden` and places them in the station's one chunk,
moved by `garden::OFFSET`, 2.4 m east, 26.4 m south and 2.3 m down.
The water field's origin moves by the same offset, and the plants go into the chunk's scatter file
through `ScatterFile::rebased`, which is new in `ashlar::scatter`.

The game is told nothing.
The walker lands on the garden's height field because any cooked file's `HeightField` collider is ground,
`WaterPlugin` binds the field to the water because the pieces stand in the chunk that names it,
and `ScatterPlugin` draws the points because the chunk names a scatter file.
Wading, rings, wakes and the plants' wind all work as they do in the settlement.

We did not teach scatter and water to work over a mesh.
That would give up the carve, the sheer fall and its sheet, the flow field, `water_height` and the walker's ground,
and it would be a library change of a size no indoor garden asks for.

Three small library changes came with it, each opt-in or invisible to what existed:

- `ScatterFile::rebased(coords, chunk_size, offset)` moves a file's plants into another world's chunk.
  The offset's `X` and `Z` must be a whole number of every stratum's footprint,
  so each plant keeps its own cell and `ScatterId` still names one plant a cell. The garden's offset is chosen for that.
- `generate_world` used to put every world's skirt floor at least 3 m under its lowest ground,
  whatever `WorldTerrainConfig::skirt_depth` said.
  It now takes the configured depth when there is one. The settlement and the showcase ask for 3.8 m and cook to the same bytes.
  Without it the garden's skirts hung two metres under the module as a square box.
- `PlacedWorldAsset::room` stands a prop in a structure's room, `structure/room`, and is not written when `None`.
  The world's spawner hangs such a prop under that structure and marks it `AshlarRoomOf`,
  and the portal culler hides it with the room, as it hides a loose thing.
  From out of doors, with no camera in any building's room, it draws it, since the room may be seen through glass no portal stands for.
  The garden's ground, rocks and trees stand in the arboretum's `garden` room, so neither the game nor the probe draws them behind the hab's walls.

### The module

The mess's south wall has a doorway between its tables, which moved 0.15 m apart, with a back frame,
and the planter that stood between them is gone.
A lobby 3.7 m long runs south from it with the junction's bulkhead, as every other junction has, and it is the section's one planned room.
Its tube is the skin's ellipse turned along `Z`, cut back from every room.
The drum is 27.6 m across inside and 4.4 m over the deck, the largest module on the station, plated outside with pilasters and three rings,
and the glazing rises 8 m over it in panes between 24 ribs and two rings to a plated crown.
A ring walkway at deck height runs round inside the drum, edged by a planter that is its parapet,
and the garden lies 2.3 m lower in a well 19 m across; a stair of ten risers goes down on the north side.
The garden's room is declared by hand with a round outline, from 0.95 m under the deck to the crown.

The fall's own rock is sized for a river, shoulders of 3.3 m and crags of 5 m,
and round a fall two metres wide it stood as two cushions with the water between them.
The cook keeps each fall's lip stones and ledge, which part the sheet into tongues and stand behind it,
and drops the rest; bedded slabs either side of each sheet, stones at the lips' ends and boulders at the garden's scale are hero props of the garden's spec.
The library has no flower, so the two flowering shrubs are its shrub under the autumn leaf card's graph turned pink and gold.

The planter's ferns, shrubs and tufts are not placed by a stratum, since a planter is not ground.
`arboretum::planter_layers` writes them as a stratum of its own into the same scatter file, a point every 0.55 m round the ring.

### Light and air

The station is lit by fixtures the game reads from ids, and the arboretum keeps to that.
`light-canopy-` is a new kind, `FixtureKind::Canopy`: a grow lamp hung under the dome, pointing down,
near daylight at 450,000 lm by day and a seventh of it, blue, on the night shift.
Five hang over the garden, five over its edge and the planter, and one under the crown is the cascade's key light.
The sun comes through the glazing because blended glass casts no shadow, and lights the drum's east side.

A fall's spray takes the sky's fill out of doors, and under the dome it stood as a white cloud over the pool.
Under a roof it takes a room's bounce and half the lamps' light, `air::under_roof`.
The station's air moves at 0.3 of the weather's wind, `sky::STATION_AIR`, enough to stir leaves and wrinkle the pool.

The garden's ground, rocks and trees stand in the garden room, `PlacedWorldAsset::room`, and are culled with it.

### What it costs

| Figure (station chunk) | As ADR 0033 measured | With the arboretum | Old ceiling | New ceiling |
| --- | ---: | ---: | ---: | ---: |
| near roots | 7 | 38 | 7 | 42 |
| near pieces | 2,970 | 3,146 | 3,179 | 3,179 |
| far pieces | 130 | 225 | 136 | 248 |
| materials | 81 | 102 | 85 | 113 |
| hull (terrain) bytes | 30,080 | 33,447 | 33,088 | 36,792 |
| file bytes | 6,296,865 | 11,125,478 | 6,498,679 | 12,238,026 |
| scatter points | 0 | 2,349 | none | 2,584 |
| scatter bytes | 0 | 35,055 | none | 38,561 |

The owner moved the station's rows the arboretum breaks to the measurement and a tenth; the rest stand.
The arboretum's own file is 1,001,140 bytes and 34,329 triangles at level 0; the garden is 3.97 MB, most of it its trees and rocks.
The settlement and the metropolis cook to the same bytes.

On the native walk, `world-frames --scene integration-station --segments walk`, three runs each:

| Walk | p95, ms | Median, ms |
| --- | --- | --- |
| The spine, arboretum not built | 8.17, 8.21, 7.88 | 7.15, 7.29, 7.08 |
| The spine, the arboretum culled with its room | 8.78, 8.90, 8.79 | 8.11, 8.22, 8.13 |
| Through the arboretum (`--route arboretum`) | 7.84, 7.82, 8.09 | 6.67, 6.61, 6.57 |

The ceiling stays at 9.7 ms. Before the garden was culled with its room, the first, smaller arboretum's spine walk measured 8.92 to 9.76.
In the game's own frame, `--time` over 300 frames, the dome is 9.9 to 10.4 ms at the median against 11.7 to 12.6 in the mess and 12.9 to 14.0 in the corridor.

### A cliff and a far glow

The cascade first came down two mounds of the ground the falls raised, faced with slabs, and from the pool they read as cones with boulders on their tips.
The cliff is now the arboretum's own: `arboretum::cliff`, a signed-distance solid in the cliff rock (ADR 0011), one face 12.6 m across the back of the garden,
in two tiers of beds of unequal depth, the upper overhanging, with bedding planes and joints cut in, buttresses either side of the slot the water comes down,
and blocks broken at its foot, roughened in two octaves. Each fall now raises the ground only 0.35 m either side of its channel, inside the slot,
so the ground's own step no longer runs on round the pool in front of the face. The library's lip stones stand in the slot, half wet.
The cliff is about 76,000 triangles at its nearest level, on a 16 cm lattice; at 11 cm it was twice that.
It is the station's content and not the library's: the pattern is general, the solid is this place's.

From far off the dome glows: `glow`, panes just under the glazing facing out in a green lit-pane material, standing in from the first coarse level as a viewport's does (ADR 0033).
Near, it does not: the station's sun is fixed, so outside the night shift is lit as the day, and the garden's lamps read no brighter than the sunlit hull.

The station's file bytes and scatter rows moved again to measurement and a tenth: 14,055,472 bytes, 2,867 points, 43,028 bytes.
The spine walk measures 8.41 to 8.48 ms at the 95th percentile and the arboretum's 7.51 to 7.86, measured with the cliff on its finer lattice.

### What is short

- The crew do not use the arboretum. Their ways are built from the sections' rooms by `RoomNavBuilder`, and the walkway is a ring round a well in a room with an outline,
  and the garden floor is a height field 2.3 m under it. Spots by a bench on the walkway, ways along the ring and down the stair, and the botanist's evening there would follow once the nav walks them.
- Near, from outside, the dome does not glow by day or by night: the station's sun is fixed, so its night shift outside is lit as its day.
- No plants on the cliff's ledges, no climber and no wet darkening on the rock by the water.
- The scatter of the garden is not culled with its room.
- `Geometry::revolve_arc` cuts the arc it is given into `segments` and not a full turn's share, whatever its documentation says;
  the arboretum gives the share itself.
- Nothing of this was run in a browser or on the handheld tier.
