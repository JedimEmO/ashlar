# ADR 0013: Glazing, and houses you can walk into

Status: accepted, 2026-11-19.

Status note, 2026-11-19, [ADR 0015](0015-the-browser-is-webgpu.md): the slice's WebGL2 profile is gone, and the browser draws the desktop frame.
The cheap pane stays the way a building is glazed for its own reasons: it copies nothing of the frame per window, and it needs no `Hdr`.
The browser draws 28 room lights with three shadow units, as natively, so the counts under WebGL2 below describe a build that no longer exists.
The record below is kept as it was written.

## Context

The slice's windows were not windows.
Every pane was an opaque closed solid in a dark, half-metal material,
and two of them wore interior mapping, which paints a made-up room on the pane from whichever side you look at it.
From inside you saw a lit room behind the glass, not the outdoors, and from the street you saw a cell unrelated to the hall behind the wall.
The pane also cast a shadow, so no sunlight reached a floor,
and no light existed indoors at all, so a room was a few percent of a sunlit facade.

The library had one see-through path, `StainedGlassProfile`, and it did not fit a window.
It reads a copy of the frame, so it needs an `Hdr` camera and the slice's WebGL2 profile has none,
it costs a full-frame copy every frame a pane is in view, and a village is nearly always in view.

The houses were no better.
The green's cottages were one box less a hollow, with a collider that was the box round the whole element,
a solid block over the doorway.
The generator made real buildings, but their doors were dark openings with no leaf,
a fifth of the facade's bays got no window, and every room was an empty white box.

The question was whether the slice could have houses you walk into, furnished and lit,
with windows you see through from both sides, within the slice's gates:
the WebGL2 pipeline, the cooked file at version 4, no new vertex attribute and no dependency on the game path.

## Decision

### Glazing is a blended surface, and the one a building wears

`MaterialDefinition` has an optional `glazing: Option<GlazingProfile>`,
with a `tint`, an `opacity` above 0 and at most 0.6, a `reflectance`, a `glow` and the distance `glow_from` it starts at.
A glazed definition is drawn with `AlphaMode::Premultiplied`, one-sided, with the default back-face cull.
The pane's own lit colour covers a share of what is behind it, and the rest of the frame shows through.
Nothing is copied, so a pane needs no `Hdr` and costs no more than a blended draw.

The surface shader takes one runtime branch on the glazing uniform: no shader def and no new binding.
Its opacity grows with the pane's darkness, `clamp(opacity * (1 + 0.6 * (1 - luma)), 0, 0.85)`,
where the luma is the albedo map's alone, so a smudge on the glass reads as a smudge and the weather on the wall does not.
The shader adds the glow after lighting, not through Bevy's emissive, because Bevy multiplies emissive by the output alpha and a 12 per cent pane would glow at 12 per cent of what it was given.
Under distance fog the pane is fogged before Bevy's post-lighting step, with the material's fog bit cleared for that call,
so a camera that tonemaps in the shader does not subtract linear fog from a tonemapped colour.

A glazed piece casts no shadow, as water and stained glass do not, so the sun reaches a floor through a window.
`library:window-glass` is the library's pane: a near-white smudge graph under a base colour of 0.3 (`WINDOW_GLASS_COLOUR`),
a tint of `[0.88, 0.93, 0.91]`, an opacity of 0.12, a reflectance of 0.04 and a warm glow from 40 m.
The base colour matters; a near-white pane at 12 per cent opacity read as frosted glass in full sun.

`MaterialDefinition::check` refuses glazing together with `stained_glass`, `water`, `interior_mapping`, `window_lights`, `terrain_splat`, `strands`, `diffuse_transmission` or `Alpha::Mask`,
at `{path}.glazing`.

This is an exception to ADR 0007's "blending is out of scope" for a building, and we mean it to stay one; water, on terrain, already blends.
A cut-out keeps depth writes, shadows and the prepass; a pane gives up all three.
It is allowed because a window is the one surface where the cost of sorting is small:
a pane covers 12 to 18 per cent, so by the design's estimate two panes drawn in the wrong order change a pixel by under 2 per cent.
Panes sort by their origin, as Bevy sorts blended meshes.
We saw one pane through another once, in the timber cottage, with no fault; we did not move the camera to measure it.
Foliage, fences and anything else with holes stays a mask.

### Far panes keep a dropped interior from showing

Level 1 drops the interior from 60 m, and a clear pane there would look into an empty shell.
A window with `far_glass` gets a twin, `win_far_{idx}` in the plan's far slot, that stands in from level 1 and wears the opaque interior-mapped material.
The clear pane takes `lod_size(0.0)` and the twin `StandIn::from_size(0.0)` with `lod_size(opening)`, so level 0 draws the clear pane only and the levels up to the opening's size draw the twin only.
The twin cannot use `replacing`: validation refuses a stand-in that both replaces something and has an `lod_size`.
The glow starts at 40 m, the same distance the template's room lights reach, so a window lit by a real lamp hands over to a glowing one and to the far pane without a jump at night.

Amended 2026-11-19, [ADR 0014](0014-a-look-you-can-step-through.md): the far glow and the far pane's emission now follow the hour, through `AshlarInteriorLight::window_glow`, and the light a virtual room takes from the scene through `mapped_room_light`.
By day the far pane no longer glows, and a clear pane at 58 m and the far pane at 62 m meet in a room in shade.

### Leaves and dress belong to `Floorplan`

A plan door can hang a `DoorLeaf`: a boarded or panelled leaf on a hinge that closes the door's portal, with its iron on the same joint.
A window can carry a `WindowDress`: glazing bars, an interior stool, curtains and exterior shutters.
`Floorplan` has slots for them (`door_slot`, `shutter_slot`, `curtain_slot`, `metal_slot`, `far_glass_slot`) and a room can name its own trim slot with `RoomSpec::with_trim`.
A plan that asks for none of it builds the recipe it built before, byte for byte;
we held the fixture plan and the showcase's cottage, keep and villa to that by hash.

The plan refuses what would not fit, by path, rather than overlapping something:
a leaf that would meet the wall at the run's end at `.leaf.open`, curtains without 0.13 m of wall beside each jamb at `.dress.curtains`, shutters without half a window's width and 0.06 m of facade at `.dress.shutters`.

Bars are part of the frame's union, and a union keeps its members whole to the opening's size,
so a barred frame is level 0 only and a plain frame stands in from level 1.

### Furnishing is a vocabulary in `ashlar` and a placer in `ashlar::layout`

`ashlar::furnish` holds what a furnishing is: `RoomKind`, `FurnitureItem` and its `Mount`s, the `Catalogue` trait, `FurnishRoom`, `Placed`, `FurnishedRoom`, `Furnished`, and `hub` and `lamp_point`.
`ashlar::layout` holds the placer: `rooms_of` reads a generated building's report into rooms, `furnish_rooms` places a catalogue's items in them, and `with_furniture` adds the result to the building.
The split keeps the vocabulary free of the generator, so a hand-written plan can be furnished from its own rooms.

The placer keeps clear what a walker needs: the square in front of each door, the square a leaf swings through, and a band between every two doors of a room.
A tall piece keeps off the floor in front of a window, and any piece taller than the sill keeps off the 0.15 m a stool and curtains take.
Required items go in first, largest first, and the rest are drawn by weight, per room, from a `SplitMix64` seeded by the room's id, so one seed gives one furnishing.
Every room but the stair takes a pendant over its hub.

The catalogue is data the caller supplies.
`examples/showcase/src/household.rs` is the worked one: the five pieces the showcase had, re-posed to the catalogue's origin, and thirteen new ones.

### The generator makes houses

`LotSpec` gains `openings` (`OpeningSizes`) and `dress` (`HouseDress`), and `RoomRequest` gains a `kind`.
A `HouseDress` asks for leaves, window dress, far glass, blind bays, a doorstep and a `Finishes` palette that picks a wall, floor, ceiling and trim slot per room by kind and seed.
`LayoutReport` reports each room's kind, ring, floor, height and slots, each door's size and leaf, the `blind_bays` and the `slid_windows`.
`seeded_house` draws a village house of a `HouseSize`: a cottage, a farmhouse, an L house or a corner house.

Windows that missed their bay's run used to be dropped.
Now a window slides up to 0.4 m within its bay and keeps 0.5 m from every other window of the storey,
and a bay that still takes none gets a blind: two shut shutters and a sill on the facade.
Over 192 houses 86.1 per cent of the bays have a window, and every other one is blind.

A wall that refuses dress is answered by giving up that piece and trying the plan again:
a leaf moves to the other jamb or opens less, and a window loses its curtains, shutters or bars before it loses the window.

### The dress of a generated house joins its storey's merge group

A house's trim, its baseboards, cornices, casings, stools, curtains and shutters, would be a draw of its own each if left standalone.
`layout::generate` clears `standalone` on the trim of a dressed lot, so each piece joins the merge group of its storey and costs one batch per storey, room and slot.
Jointed elements, stand-ins and the glass stay standalone: the glass is drawn blended and sorted by its own origin.
A hand-written `Floorplan` is untouched, because the change is in `layout` and not in `floorplan.rs`, so the showcase buildings and their budgets did not move.

### The portal culler tests room outlines

A camera in the notch of an L-shaped room's box was taken to be inside the room, and a room seen through its window could be culled and show as a void behind a clear pane.
`LocalRoom` keeps the room's outline, and containment is the prism: within the box, which bounds the height, and inside the outline or within the margin of it.
An outlined room's portal side is found by probing along the portal's normal in 5 cm steps to 1.5 m, and not from the box's centre, which for an L room can lie across its own notch window.

### The slice has lights and an indoor exposure

The lights live in `examples/integration-game/src/lights.rs`, not in `ashlar-bevy`: what a lamp looks like and how many a frame can afford are a game's choices, as the walker is.
Every near structure root gets one `PointLight` per room of its `AshlarSpaces`, hung 0.55 m under the room's `lamp_point`, under the pendant's shade.
Each frame the lights are ranked by the camera's distance to their room's box, and the nearest `RoomLights::max` within 40 m are drawn: 16 on a desktop, 8 under WebGL2.
The room the camera stands in casts shadows on a desktop only.
While the camera is inside a house the lamps on its other storeys are off, but for the stair's, because a lamp with no shadow lights the room below through its ceiling.
Power follows the sun: 25,000 lm of warm white by day and 100,000 lm of amber by night.
The camera's `Exposure` eases over 0.5 s to 1.5 EV under the outdoor value by day and 0.5 by night while it stands in a room, with a hysteresis of 0.1 m.

Amended 2026-11-19, [ADR 0014](0014-a-look-you-can-step-through.md): what is written here is the lights as first built.
They are now one light per fixture of the cooked furniture (a pendant at its bulb, a fire, a candle, a cone of daylight at each window), shaped by the current look,
up to 28 on a desktop and 8 under WebGL2, with the camera's room and the rooms it sees casting shadows on a desktop.
Lamps are no longer on at every hour: candles burn only at night and windows give light only by day.
The exposure's figures belong to the look's `LampLook::open_ev`.

The four houses are the showcase's village, `parametric::VILLAGE` (a farmhouse, an L house, a cottage and a corner house, seeds 1, 5, 2 and 6),
generated and furnished with `parametric::furnished_house`, with ivy on two of them.
The green keeps one hand-authored adobe cottage, which is the worked example of a building written by hand to be entered: separate wall elements each with its own collider,
cutters as portals, a boarded leaf on a hinge, framed and glazed windows with far panes, and a furnished room.

## Alternatives we did not take

- **Stained glass transmission for windows.** It needs `Hdr`, copies the frame, and `library:glass`'s metallic would cut it to 17 per cent.
  It stays the answer for stained glass, where refraction is the point.
- **Interior mapping on every pane, fixed to trace the real room.** The virtual rooms are cells of one size anchored at the building's origin, not the room behind the wall.
  It stays as the far pane, where a picture is all a pane can afford.
- **Room lights in `ashlar-bevy`.** A game's lamps, budget and exposure are its own.
- **A ninth room light under WebGL2.** Measured, eight shadowless lights cost under 0.1 ms of a 2 ms frame, so the cap is not the limit.
  Rooms past the nearest eight are lit by their pendant's emissive and the pane's distance glow only.
- **A star of corridor bands through each room's hub.** It covers the hub, where every centre piece stands, so no table could be placed.
  Bands join the approach points of every two doors instead.
- **A proxy for the doorstep.** A box stopped at the facade needs a collision-only element, which the recipe API has not got,
  and a proxy 2 cm proud and sunk 2 cm into the wall held the walker on the threshold, unable to enter. The doorstep has no proxy.

## What it costs

- The worst near chunk spawns 688 pieces against 396 before the houses, and 227 far against 152.
  The ceilings in `tools/web-probe/budgets.ron` moved to match: near pieces 688, far 227, materials 50 and file bytes 3,767,802.
  The worst chunk is `[1, 2]` with 625 pieces; `[0, 1]`, which holds the farmhouse and the corner house, has 594.
- A house costs, over all its levels as cooked, 118 to 284 near pieces and 41 to 104 far, and 0.56 to 1.12 MB.
  The farmhouse is 219 near pieces, at the 220 we aimed for; the L house is 284 and the corner house 274.
  What keeps those two over it is the stair's 20 standalone pieces, the glass, the leaves on joints, and the corner house's mansard caps and slabs.
  Merging the trim took out more than every lever we had listed would have, so we did not apply them.
- A pane is a blended draw with no shadow, and the culler must keep the room behind it drawn.
- Eight shadowless lights under WebGL2 cost under 0.1 ms on one machine, measured natively under the WebGL2 profile; no browser has drawn them.
  On a desktop the one shadowed room light costs about 2.3 ms of a frame, because its cube shadow map draws the house six times.
- Shadowless lamps leak: a lamp lights the walls of the next room near the partition, and through the glass the ground outside.
- The furnisher is a first pass. 30 of 1,382 rooms over 192 houses lack a required piece, every one a bed, and the five slice seeds lack nothing.
- A window may slide and a bay may be blind, so a generated facade is no longer a pure grammar: its windows move, and the report says by how much.
- A curtainless window loses 0.14 m of wall each side to furniture, as the placer cannot tell which windows the dress curtained.

## What this does not do

- Refraction, blur and coloured shadows through a pane, and the correct order of panes seen through panes.
- Chimneys on generated roofs. A hearth or a range stands against a wall with its breast to the ceiling and no flue.
- Shadows from room lights other than the camera's room, on a desktop.
- Curtains that close or lamps that dim by the hour. Lamps are on at every hour.
- Courtyards, setbacks, other stair cores and polygon rooms clipped in the culler beyond containment.
- A glazed definition under a game that adds its material with no `AntiTilingPlugin`: it falls back to the standard material and draws opaque.
  `AshlarPlugin` always adds the plugin, so cooked buildings are fine.

## Consequences

- `MaterialDefinition` has a field `glazing`, skipped when `None`, so a library written before it reads and writes unchanged.
  `AntiTilingUniform` has two more rows.
- The cooked file stays at version 4 and the content cache's `FORMAT` at 12; no vertex attribute was added.
  `Content::write_world_with_props` cooks the props a structure carries, such as the ivy, into its own file, and `write_world` calls it with none.
- `library:window-glass` is the library's 81st graph.
- `LotSpec` has fields `openings` and `dress`, `RoomRequest` a field `kind`, and `LayoutReport` and its outcomes have the fields listed above; a struct literal of any must give them.
- A glazed pane asks for `BLEND_PREMULTIPLIED_ALPHA` in `crates/ashlar-bevy/tests/web_limits.rs`, so `just webgl2` writes the pipeline as GLSL ES 3.00.
- `examples/showcase/tests/coincident.rs` skips a pair of elements that are never drawn at one level, the clear pane and its far twin.
- The showcase's `village-houses` scene is the worked example of generated, furnished houses:
  `just preview --scene village-houses`.
