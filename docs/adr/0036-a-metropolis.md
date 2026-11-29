# ADR 0036: A metropolis

Status: accepted, 2026-11-29.

## Context

The owner said: "we should modernize the metropolis and make it walkable too".

The metropolis was a showcase scene, `city::metropolis(seed, blocks)`: one recipe of four by four blocks,
cooked whole and looked at from above in the preview and in the gallery.
It was built before the template game had a streamed world, a walker, people with planned days,
a crowd, weather, looks or doors.
Nobody had stood on one of its pavements.

We looked at what stood in the way.
The kit's storeys, alleys and street furniture carry collision proxies, and its pavements have ramps down to lowered corners.
But the city was one building, so nothing of it could stream;
a lobby's glass leaves were fixed, and a walker went through them;
and a city has no height field, which is what the walker and the people stand on outside the station.

## Decision

The template gains a third place, the metropolis, behind `--place metropolis` on the content step and on the game.
It is a district of three by three blocks of the showcase's city kit, met at 21:00 in the rain.
The kit's generators are reused and nothing of them is written again.

### A district is a building a block

`ashlar_showcase::city::district(seed, lots)` lays what `metropolis` lays, one `Building` for each block,
and says for each what its lot holds and where its buildings stand.
`street_cell(east, north)` is one node of the grid with the carriageways that leave it,
and `skyline(seed, blocks, depth)` is a ring of towers round a district with no furniture and no collision.
`metropolis` itself lays the same city as before.

The template's plan is `integration_content::metropolis::lots`:
five blocks of towers, a landmark of 64 storeys in the middle, a night market west of it and two blocks of tenements.
The tenements stand on the two corners whose south pavement has no tram shelter.
A shelter's back stands 40 cm before the wall behind it, and a tenement's door is in the middle of that wall.

### A chunk is a node, its streets and its block

The world has 16 chunks of 60 m, one for each node of the grid.
A chunk's square starts half a carriageway west and south of its node,
so it holds both carriageways whole and the block north-east of them.
Its ground is its streets, as the station's is its hull, and its one structure is its block.
Four street files serve all sixteen, placed by translation.

A chunk within 40 m is drawn whole, and the rest from their far levels through the far ring the template already has;
the kit's stand-ins are what a block 100 m off is.
The skyline is one structure cooked at the ladder's last level only and placed by the middle chunk.

### Standing on a street

The place has a deck at the carriageways' height, as the station has, and `CollisionWorld::set_deck_rise`,
which says how far over the deck a floor may be: a kerb, a tram stop's plinth, a lobby's floor.
People's footing takes the floor it finds in that band.
The walker lands on the pavement at the spawn and walks on the proxies.

Walking the first corner found a fault in the walker.
A pavement comes down a ramp to its lowered corner.
When the walker's snap to the ground lowered its probe, the round of its foot stood under the top edge of the corner's slab,
which then read as a wall, and the snap took the push back from it and the walker's speed with it.
The walker stood still a step short of five of a block's eight ramps.
The snap now takes the feet down and nothing else.

### Doors

A lobby's two leaves are a part of their own, `city:lobby-doors`, each on a slider that closes the entrance's portal.
They are placed with every lobby and are not among what a tower's far stand-in replaces,
since a stand-in may not replace a part that moves; the coarse levels drop them as thin.
`E` opens them, people open them as they come, and a walker is stopped by them shut.
A lobby already had its floor, its lift core and its desk, so it is the inside the place has.

### Night, rain and light

The place starts at 21:00 in the full storm, on the template's own day and weather.
An emissive surface lights nothing, so `integration_game::city` hangs a light on each kit part that glows near the ground:
a spot under a street lamp, a point light at a caged lamp, a blade sign, a stall, a holo screen and before a lobby's glass.
The colour is read from the cooked file, from the material the placement's slot is bound to.
The 72 nearest within 85 m burn, and none casts a shadow.

`city::SkyShare` is the share of the moon's and the night sky's light a street between towers keeps, 0.12.
The storm's mist keeps a tenth of its density at night, and the night is exposed a stop under the settlement's.
The settlement's moonlit night on a carriageway read as a flat grey day, lifted and milky beside the old scene's alley.
The place has no haze: a block's room box is its towers and the streets between them,
and a room's haze in it, lit by a street lamp, painted whole frames one colour.

### People

Sixteen people live in the district, on nine bodies with a head each, eight men and eight women.
Their roles, clothes, activities and days are the template's data, in `integration_content::metropolis::cast`.
Six roles: a clerk, a stallholder, a courier, the patrol, a resident and the street works.

The clothes are cut with patterns the wardrobe has.
A zipped top with its yoke and pockets off, over tailored trousers in another cloth, is a resident's.
The knee-length coat is an overcoat in charcoal or camel, the short jacket a courier's in a colour seen across a street,
the harness over a dark suit the patrol's, and the coverall with an orange yoke the street works'.

The village is derived from the blocks as built, `metropolis::village`.
Every block has a ring round its pavement, 1.95 m in from the kerb, joined to its neighbours' on the crossings' stripes.
A block of towers is crossed by its alleys, the market by two lanes and a way behind each row of stalls.
A place is made for each door, stall, noodle bar, newsstand, vending machine, tram stop, bench, drain and holo pillar,
where the block's recipe put it. That is 300 nodes and about 180 places.

Half the city keeps the night: a noodle seller, a late clerk, the night patrol, a courier and the street works.
Beside the sixteen the game stands a crowd of 40, `city::CROWD`, the residents' recipes again:
half walk the pavements and half stand two by two in the market, on the forecourt and at corners.

## Alternatives we did not take

- *One chunk, as the station.* Nine blocks are some sixty thousand pieces at once, and a browser cannot hold that.
- *The seeded city of four by four.* The seed puts a tram shelter before a tenement's door and a plaza where it likes; a walk wants a plan.
- *A height field for the streets.* The kit's pavements, ramps and plinths are already the ground, as proxies.
- *New garments for the city.* The patterns the crew's uniforms were cut with make street clothes in other colours and lengths.
- *Leaves on joints inside the lobby's part.* A stand-in refuses to replace a part that moves.

## What it costs

The cook is 145 s cold on ten threads and under two seconds from the cache.
It writes 14 structures in 19.2 MB, 54 materials in 30.2 MB as baked, and the people in 123.7 MB.
The people are most of it, as they are in the hamlet.

Over 300 frames at 1280 by 800 on an RTX 4090, with other work on the machine,
the median frame was 12 to 19 ms at night and 18 to 24 ms in the market by day with 37 people in view.
The `paint` look was within a millisecond or two of `soft`.

Three faults of the kit were found by walking it and are fixed in the kit:
a billboard's two posts were one proxy and walled off the corner under it,
a vending machine could stand before a tower's door,
and the lobby's leaves did not move.

## What this does not do

- Rain that falls. The storm is cloud, fog, wind and wet surfaces, as it is in the settlement.
- Reflections of the signs in the wet road. The template has no screen-space reflections.
- Rooms above the lobby, lifts that go anywhere, or furniture laid by rule.
- Traffic. Parked cars stand at the kerbs.
- A cure for a still that comes out black or one colour when `soft` follows `paint` in one run. The station does it too, so it is the looks' and not the place's.
- A budget in `budgets.ron`, a flicker ceiling or a ghost shot for the place.
- The handheld tier. It runs with 24 lights and was not tuned.

## Consequences

- `ashlar-showcase`: `city::{district, DistrictBlock, LotKind, street_cell, skyline, footprints}`, the part `city:lobby-doors`, a billboard with a proxy a post.
- `integration-content`: `metropolis::{cook, lots, blocks, structures, manifest, cast, village}`, `Role::CITY`, `people::{CITIZENS, METROPOLIS, cook_metropolis}`, and `--place metropolis` on the step and on `diary`.
- `integration-game`: `Place::Metropolis`, `city`, `landmarks::metropolis`, `capture::metropolis_tour` and its 18 stills, `CollisionWorld::set_deck_rise`.
- `tools/web-probe`: `tests/metropolis_walk.rs`, which `just slice-check` runs.
- No library crate changed, and no cooked format.

## What was seen

The stills are `target/review/metropolis/tour/`, in `soft` and `paint`, with a contact sheet of each beside them.
The agent that built the place looked at them; the owner has not.

At night in the rain it reads as a city: lit shopfronts, lamp pools on the paving, neon on the alley walls,
the landmark over every street and a skyline behind it.
The market has its keepers and customers.
The roads are plain, and the day is flatter than the night.
