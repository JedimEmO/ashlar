# ADR 0033: An outside

Status: accepted, 2026-11-27.
Amended the same day: the skin is round pressure modules, not trim on the rooms' boxes; see "The first skin".
Amended 2026-11-28: the tubes are smooth, under a file-bytes ceiling the owner raised for them; see "What it costs".
Amends ADR 0020: the station has a skin, floodlights and cameras outside it, and the hull no longer rings its viewports.

## Context

The owner asked whether the space station could get an exterior geometry.

We looked before building.
No camera of the template could stand outside the station:
every still stood on the deck, and ADR 0020 put walking outside out of scope.
So we flew a camera out and took five stills,
`target/people/station/exterior/before/`.

The station read as a row of containers.
`station-hull` was 42 plates, one roof and one belly a room, with ribs across them,
cooked to close the rooms and never shaped to be seen.
The walls were the plans' own outer walls in hull plating whose half-metre panels read as brickwork.
The truss was 1.2 m across with lattice members of a few centimetres,
and from 95 m it was two thin lines.
The north and east walls, where every viewport is, stand in the sun's shadow,
and the planet lights them at about a seventy-fifth of the sun:
from outside they were black.
The station's exposure is an indoor one everywhere,
and its haze filled the view round the sun.

## Decision

The station gets a skin made from its plans, equipment with some volume, floodlights on the walls the sun never reaches,
a glow for a viewport seen from far off, and named shots from a free camera.
The inside draws as it did, but for what a viewport shows.

### The skin is round modules made from the plans

`integration_content::station::skin` reads each built section's rooms and nothing typed in beside them.
`skin::shells` cuts a section along the spine at every room's end into spans whose rooms are one width across,
and wraps each span in an elliptic tube: through the corners of its rooms' box, out to the hull plates and from belly to roof,
with axes in the ratio of the square root of the box's, never taller than wide, and 0.3 m more.
So a narrow room gets a round tube, the dock's collar one 5.5 m across,
and a wide low one an oval, the works' 21 m by 11 m round rooms 18 m by 4.5 m.
The space between the rooms and the tube is service volume, and the room boxes of every section are cut out of it,
so nothing stands in a room or a wall.

Where two tubes meet the larger eases onto the smaller over a shoulder, and a collar rings the smaller there.
A shoulder is 3 m long, or four tenths of the smaller's span if that is less, and its radii follow a smoothstep,
so it leaves the one tube and meets the other with no crease.
The station's free ends close in faceted caps of twelve sides:
the dock's onto its docking port, which faces the shuttle, and the bridge's as a nose whose face is wide enough for the bridge's three viewports.
Every viewport the plans cut, `hull::openings`, runs out through the tube in a tunnel, `skin::tunnels`,
lined from the wall out to the tube and cut off flush with its curve, flaring 0.45 m a metre through a tube's side and 0.15 through a cap,
so the eye inside sees the lining and then space, and never the tube's inside.
The tunnel's cut is 1.7 m deep or more, so it stays open at every level.

On the tubes stand ring frames at every rib of the roof, drawn to 250 m,
handrails along the top, floodlights on booms over each tube's north flank and over the bridge's nose,
and on the airlock hazard bands and two beacons.
The plating's map is drawn round the tube at a 4.5 m repeat, and a tube has 48 sides.
Its seams are the map's: a groove cut round the tube between two frames read as little more than the map's own line, and cost an eighth of the exterior's file.
Each section's skin is one part placed on its first tube's axis, so its levels follow its own distance.

Three tests hold the skin to the plans.
Every corner of every room's box lies inside its tube, and every shoulder holds the smaller tube.
Every viewport has a tunnel lined on all four sides and nothing of the skin straight in front of it.
And moving the bridge's rooms 2.4 m north in its plan moves its skin and its floodlights by exactly that,
and leaves the dock's and the hab's where they were.

### Equipment

The kit's truss is 1.8 m across, with 15 cm longerons kept at every level and its battens and diagonals to 250 m,
so it reads as a lattice from 100 m; an arm is three segments where it was six.
It crosses the works' tube on two saddles whose feet follow the tube and whose tops are flat under its bottom chord, `exterior::Layout`;
the mast stands on them.
What stands on a tube stands at the height the tube is, so a section made larger carries its equipment with it.
The wings are 18 by 5 m with a lattice spar and stays under them.
A radiator is four 4 cm panels in frames of tube, a darker grey than before, hung on arms from the truss.
The shuttle's plating is mapped round its body at the hull's scale, where its own half-metre panels read as brickwork.
The kit has tanks, two on the hab's tube, whip antennas, two on the bridge's, a floodlight, and running lights:
white on the bridge's tube by its nose and at the wings' tips, red and green on the dock's collar.
Tanks, whips and running lights are one part a group, so a level draws each group as a piece a material.
The designs are ours; none copies a real or a filmed station.

### Lit viewports

Near the station the rooms are seen through their panes as they are.
The pane draws blended and the room's fixtures light the room, so a viewport by day shows the room, and at 23:00 its amber.
`station-outside-bridge` shows the watch at the helm through the east viewports.

Past 60 m from a section's middle its rooms are not drawn, and a viewport would be a hole onto nothing.
`skin::glow` adds to each section's own file a pane near the mouth of each tunnel, `station:window-lit`,
a stand-in from the first coarse level, so it is never drawn where the real pane is.
The game dims it on the night shift with the strips, `space::NIGHT_GLOWS`,
and it goes dark with its section's power, because it is in the section's file, `space::POWERED_LENSES`.
It is the cheapest honest stand-in we found: one piece a section a level, and one material.
It is a flat glow, not a room; nothing moves in it.

### Outside the hull

The game takes the station's camera to be indoors within `lights::STATION_INDOORS`, half a metre, of a room,
which takes in the collars between sections.
Outside that it is out in the sun:

- the exposure is `STATION_OUTDOOR_EV`, two stops under a street's, since the sun is 1,500 lux;
- there is no haze, which filled the view round the sun;
- the light clusters reach 300 m, where indoors they stop at 48;
- the floodlights burn: a spot light of 100,000 lumens casting shadows at each `flood-` instance of the exterior, `space::hang_floods`;
- a fill of 120 lux burns from the planet's side, without shadows, `space::planet_fill`.

The fill is a light, not the planet's own.
The planet's light is the environment map's, and lights a north flank at about a seventy-fifth of the sun;
between the floodlights' pools the flank's lower half drew black.
We tried the environment light's intensity first, and the filtered map does not follow it once it is made: at a hundred times nothing moved.
Without shadows the fill reaches into the rooms seen through a viewport too, as dimly as it lights the hull.

A floodlight has its light only while the camera is outside.
A hidden spot light still drew its shadow maps, three quarters of a millisecond in every room,
so `show_floods` inserts and removes the light, not its visibility.

### Cameras outside

`capture::Shot::eye` flies the camera free of the walker to a world point while the feet land on the deck as for any still,
so a shot outside waits for the station as every other does.
`--eye X,Y,Z` and `--look-at X,Y,Z` place one by hand; with `--shot` either changes a named shot.
`landmarks::station::OUTSIDE_SHOTS` names seven, which `--tour` takes after the crew's:
`station-outside-wide`, the station filling half the frame over the planet;
`station-outside-hull`, along the south side's tubes in the low sun;
`station-outside-cabins`, the floodlit cabin viewports;
`station-outside-dock`, the dock with the shuttle on its port;
`station-outside-bridge` and `-bridge-night`, the bridge's nose and viewports from the north-east;
and `station-outside-below`, three quarters from under the sunlit side.
`--film` takes any of them, and `--film-dolly` moves it:
`--shot station-outside-hull --film DIR --film-dolly 4,0,0` is a pass along the hull.

## Alternatives we did not take

- *A hull shape typed in beside the plans.* Quicker to start, and wrong the day a section moves.
- *Trim on the rooms' boxes.* The first skin; see below. Flat walls, a flat roof and square corners read as a house in space.
- *A circle round each span.* Round the hab's 13 m wide, 3.7 m high rooms a circle is 14 m across, five metres of nothing over and under them.
- *Narrow collars between sections.* The plans set the sections wall to wall across their whole width, so there is no room for a narrower neck without moving the rooms.
- *Seams cut round the tubes.* A groove between every two frames cost a sixth of the exterior's file, and the map draws seams already.
- *More planetshine, or an outdoor ambient, for the shaded walls.* The planet's light is right for its size and the sun; brightening it would be a fill the inside does not get.
- *Floodlights without shadows.* They lit the rooms through their walls, and a viewport with the power off would have looked lit.
- *A see-through room at every distance.* Every room of a section drawn at 200 m costs what the inside costs, for a few pixels.
- *A free camera that is not the player's.* The player's `flying` camera already exists, and the stills' waiting, the film's log and the dolly all read it.

## What it costs

The station's chunk, from `slice-stats --place station`, against the ceilings in `budgets.ron`.
The first skin's column is the box trim this record first chose; the round modules' had 28 sides to fit the ceiling then.
The owner raised the file-bytes ceiling for smooth tubes:

| Figure | Before | First skin | Round modules | Smooth | Ceiling |
| --- | --- | --- | --- | --- | --- |
| near pieces | 2,951 | 2,977 | 2,969 | 2,970 | 3,179 |
| far pieces | 126 | 138 | 123 | 130 | 136 |
| materials | 77 | 81 | 81 | 81 | 85 |
| hull (terrain) bytes | 100,295 | 30,080 | 30,080 | 30,080 | 33,088 |
| file bytes | 5,151,572 | 5,576,560 | 5,625,829 | 6,296,865 | 6,498,679 |

Four ceilings moved, and only these.
By hand, with the owner's approval: the file bytes from 5,651,025 to 6,498,679, 15 % up, the most agreed,
since the smooth hull's 6,296,865 and the usual margin of a tenth would be more;
and the exterior's own in the test that holds each station file, `each_structure_and_room_keeps_to_its_budget_and_cooks_the_same_twice`, from 1,500,000 bytes to 1,600,000.
By the repository's ratchet, `just budgets-propose` after the round modules: the terrain bytes down from 109,203 to 33,088 and the far pieces from 139 to 136.
The smooth hull measures 30,080 and 130 against them, within the margin, and a propose run over it leaves them where they are.

The exterior's file is 1,530,790 bytes where it was 391,278 before this record, with 153 near pieces where it had 108.
That is 671 kB more than the round modules' file: the smooth tubes, a frame at every rib, the longer shoulders and the linings cut to the curve,
and the detail the dish, the tanks, the radiators' heat pipes and the small trusses' lattice have back, which they gave up to fit the old ceiling.

Frame times are `--time`, 300 frames at 1280 by 800 on an RTX 4090, the median:

| Shot | Before | First skin | Round modules | Smooth |
| --- | --- | --- | --- | --- |
| station-corridor | 13.9 ms | 14.1 to 14.5 ms | 14.2 ms | 14.3 ms |
| station-cabin | 13.0 ms | 13.3 to 13.4 ms | 13.1 ms | 13.2 ms |
| station-engineering | 14.7 ms | 14.8 ms | 15.1 ms | 15.0 ms |
| station-outside-wide | 4.4 ms | 9.9 ms | 14.3 ms | 14.3 ms |
| station-outside-hull | 10.9 ms | 20.0 ms | 19.4 ms | 19.3 ms |
| station-outside-cabins | 12.4 ms | 20.8 ms | 19.0 ms | 19.2 ms |
| station-outside-dock | 10.5 ms | 19.0 ms | 18.5 ms | 18.8 ms |
| station-outside-bridge | 11.4 ms | 19.9 ms | 19.1 ms | 19.1 ms |
| station-outside-bridge-night | 11.4 ms | 19.8 ms | 19.3 ms | 19.5 ms |
| station-outside-below | | | 19.5 ms | 19.6 ms |

The shots outside were re-aimed for the round modules, so the last two columns are not the same views as the others; the wide one is closer now.
Two runs of one build differ by about 0.4 ms inside, so the rooms cost about what they did.
Outside, a frame costs nearly twice what it did.
The shadow passes are 2.9 to 4.4 ms of it on the GPU, about 1 ms of that the sun's as it is inside, the rest the floodlights'; we have not split the rest of the frame.
All of it is under the native 33.3 ms ceiling, and none of it is in the walk `just spikes` measures, which stays inside.

The flicker check holds: `station-corridor` 56 against 56 before, `station-viewport` 1 against 6, both under 150.
The truss stands higher over the works' tube now, out of the cabin viewport's view.

## The stills

The station before, with the first skin and with the round modules, from the first skin's six angles:
`target/people/station/exterior/round/before-after.png`.
The seven named shots with the round modules beside the smooth tubes: `target/people/station/exterior/smooth/round2-vs-now.png`.

Of the 33 stills inside, nine look out of a viewport, and they changed there:
`station-viewport`, `station-hydro-view`, `station-exterior`, `station-bridge-view`, `station-bridge`, `station-hydro`, `station-crew-hydro`, `station-crew-bridge` and `station-crew-night`.
In `station-hydro` a few highlights on the plants beside the viewport moved with it.
`target/people/station/exterior/smooth/inside-diff.png` shows the eight most changed, before beside after.
The truss no longer crosses the cabins' and the hydroponics' views, and a tunnel's lining shows at the edge of an oblique one.

The other 24 are not all pixel for pixel the same.
Four, `station-dock`, `station-engineering`, `station-crew-engineering` and `station-works-corridor`,
differ between two runs of the build before as much as they differ after.
Most of the rest differ on a few hundred pixels by a few levels of 255:
`station-corridor` on 177 pixels by at most 7, where two runs before differ on 25,
and `station-cabin` on 206 by at most 3.
`station-collar` moved most, on 1,941 pixels by up to 14 levels and 40 summed over a pixel's channels.

The collar has no viewport, and what moves it is outside it, seen through pinholes.
The changed pixels are specks along the seams of its wall panels.
The station's sun, the floodlights, the indoor rule and the far glow each left them as they were when we took them away.
The hull's maps did as well.
Taking the exterior away moved them to 782 pixels, and drawing the skin as a light moved 423 of them again,
so they show what stands behind the wall: the skin, and before it the hull's bezels and the old exterior.
The dock's merged room meshes have cracks a pixel wide at their seams, through which the outside shows.
The cracks are in the dock's file as it was before this record; they are not mended here.

Six hamlet stills, `spawn`, `green`, `stone-kitchen`, `stone-window-out`, `rooms-together-night` and `keep-yard-over`,
draw as before: four the same pixels, and the other two eight pixels and one apart.

## The first skin

The record first chose trim on the rooms' own boxes:
chamfered beams along every outer wall, ring frames and corner posts, seamed plating 3.5 cm off the walls, and a surround and hood round each viewport.
The trim read well close to, and the station still read as a house in space:
flat walls, a flat roof and square corners are a building's silhouette, whatever stands on them.
The round modules replace it; the beams, posts, wall plating and surrounds are gone, and the frames, handrails, floodlights, bands and beacons stand on the tubes.

## What is still short

- The fill lights the rooms seen through a viewport as it lights the hull, so on the night shift a viewport reads a little bluer and brighter from outside, and a section without power is not quite dark.
- A tunnel's mouth is an octagon cut through a curved tube; its lining now follows the curve, but the hole is still a box from close to.
- The bridge's viewports stay in its flat end wall, so its nose has three square windows in a faceted face, not glazing wrapped round it.
- The glow is a flat pane. From far off a viewport reads as lit, never as a room.
- The sun's glow fills a corner of the bridge shots; the sun is low in the west and they look south-west.
- The rooms without a viewport are not all pixel for pixel what they were, though by a few levels: the dock's room meshes have cracks a pixel wide that show the outside.
- Nothing outside can be walked, stood on or reached. ADR 0020 put that out of scope, and this record keeps it out.
- The web build draws the skin and the floodlights; nobody has timed a frame outside there.
