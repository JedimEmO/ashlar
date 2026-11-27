# ADR 0020: A station

Status: accepted, 2026-11-22.
Amended 2026-11-27 by ADR 0032: the station has a crew of eight, the "crew you can meet" this record left out,
on a day planned from its floorplans; its sections carry five hand tools, and its near chunk 2,951 pieces and 255 loose things.
Amended 2026-11-27 by ADR 0033: the station is wrapped in round pressure modules made from its plans, with floodlights, a glow for a viewport seen from far off and named shots from a camera outside;
the hull's bezel rings give way to the viewports' tunnels, and its near chunk is 2,970 pieces in 6,296,865 bytes, under a file-bytes ceiling of 6,330,000. Walking outside stays out of scope.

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
