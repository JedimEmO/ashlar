# ADR 0032: A crew

Status: accepted, 2026-11-27.
Amended 2026-11-27: people indoors on the station get the light their rooms' walls get; see "Since".

## Context

The template game has two places.
The settlement has eleven villagers with planned days, tools, a staged scene and weather (ADRs 0022 to 0031).
The station (ADR 0020) has rooms, fixtures and light, and nobody in it.
The owner wants the sci-fi slice in a demo video, and asked for sci-fi people and equipment.

Everything the people library had was medieval.
The wardrobe cut tunics, gambesons, doublets, robes and dresses from wool, linen and leather.
The cast had six roles, from farmer to elder, dyed from ten colours a village could own.
The tools were a rake, a broom, an axe and a hammer, and the takes were of hoeing, sweeping and drawing water.
And the station's deck is not a height field, so the game's ground for people, `Footing`, had nothing to say there.

## Decision

A crew of eight keeps the station.
They are cast for it, dressed in a uniform cut by the wardrobe's own patterns,
planned a day from a village the content step derives from the station as built,
and they work with takes and hand tools made for the work.
The hamlet is cooked and drawn as it was.

### Clothes

The wardrobe gains garments, not meshes, and they are fitted by the machinery the medieval ones use.

- **A work suit.** `TorsoStyle::Jumpsuit` is `JacketPattern::jumpsuit()`: close, full sleeves, no skirt,
  `ClosureCut::Zip` under a low standing collar. `LegStyle::Coverall` is the trouser cut in the suit's cloth and colour.
  A belt hides where the two meet, as it does on a tunic.
- **A department's colour.** `JacketPattern::yoke` lays the facing across the top of the chest and back and over the top of each sleeve;
  with the collar, the zip's fly and the cuffs, that is the colour that says what somebody does.
  `pockets` lays a flapped patch on each side of the chest, and the suit's legs have one on each thigh.
- **An outer slot.** `EquipmentSlot::Outer` sits between the torso and the armour, so a coat can be cut over a suit
  with room for it, and the suit's folds lie flat under it. Only a recipe in `custom_slots` fills it.
  `outer:lab_coat` is a knee-length coat, `JacketPattern::lab_coat()`; `outer:duty_jacket` is waist-length,
  with a tall stiff collar and `boards`, a stiff board on the top of each shoulder;
  `outer:harness` is webbing straps, up the chest, over the shoulders and down the back, with a strap across each.
  `JacketPattern::over_m` widens a coat's neckline for what is under it.
- **The rest.** `BeltStyle::Webbing`, and `BeltStyle::ToolBelt` with three pouches; `FootwearStyle::DeckBoots`,
  `BootPattern::deck()`; `ArmorStyle::WorkGloves`, the training gloves' fit in a polymer.
- **Presets.** `OutfitPreset::CrewJumpsuit`, `CrewHarness`, `CrewLabCoat` and `CrewDutyJacket`.

The skin library has three cloths, as the others are written: `cloth:ripstop`, a tight weave with a heavier thread every 2 cm,
and `cloth:webbing` from the same yarn; `cloth:coated`, a weave under a smooth coat that takes a soft highlight;
and `polymer:rubber`, a moulded rubber with a tread round a boot's sole.

A harness strap is laid by rays out from inside the body, put where each meets the skin and as far off it as the suit stands.
We laid it on the suit's own surface first. A ray between a raglan sleeve and the bodice then laid the strap in the air,
and the strap's width, taken from the body's middle, turned on edge over the shoulder and stood up off it.

We did not make a pressure suit or a helmet, and did not try.
A helmet could ride the head bone as a hat does, and `HairClipMode::Hidden` would clear the hair under it;
but the people's materials have no glass, and a helmet without a visor hides the face ADR 0026 gave everybody.

### A crew

`ashlar-people-cast` has seven crew roles in four departments, `Role::CREW` and `Department`, beside the village's six.
The departments are command, cobalt; engineering, orange; the sciences, green; and services, yellow.
Four colours on a slate suit, picked to be told apart across a room; under the station's own light they mostly are not (see below).
A crew member's ancestry is drawn evenly, where a villager's was one valley's, their years are a working life's,
and their hair is kept short or kept up.
The officer wears the duty jacket, the engineers and the dock hand the harness, the botanist and the medic the coat, the cook the suit.

The template casts eight, `integration_content::people::CREW`, on five bodies with a head each (ADR 0026):
the officer of the day watch and of the night watch, the engineer and the reactor technician,
the botanist and the medic, the cook, and the dock hand. Five are women and three men.
The cook of people takes a `Cast`, its people and its directory, and writes the crew under `station/people`;
the hamlet's 107 files cook to the same bytes as before.

The studio stills of all eight are `target/people/station/crew/studio/crew-sheet.png`.

### The station's day

`ashlar_people_life::Activity` has `Operate`, `Adjust`, `Mend`, `Inspect`, `Read`, `Tend`, `Cook` and `Dine`, each with its clips in `clips_for`.
`Dine` is a meal where others can see, where `Eat` is one indoors: the mess has to fill.
It is a company, so the crew talk at it, standing; the takes of sitting put the feet under the mess tables.

`integration_content::station::village` writes `station/people/station.village.ron` from the sections as built.
Every doorway the plans cut between two rooms the crew go into is a node, and a step into each room is another;
in a corridor that step is on the spine the walk runs down. A bulkhead's two doorways, 0.6 m apart, are one.
A spot stands before a fitting, read from where the section placed it and how deep the kit made it:
the consoles, the galley's counters and oven, the stores' and the dock's racks, the generators, the manifold,
the workbench, the seed benches, the pallet bay, the reactor's rail and the corridor's service panel.
The bridge's chart table is walked round by its corners, hydroponics down the middle of its aisles,
and engineering round the reactor. A sleeper turns in beside their bunk and is behind its curtain.
That is 11 places, 42 spots, 49 nodes and 49 ways.

`Village::keep_right` is new. The hamlet's walkers keep 0.9 m right of a way; in a 2.25 m corridor that is in the wall.
The crew keep 0.35 m right, and walk straight down the middle where a case stands against a corridor's wall.

Two cabins sleep eight, by watches. The officer of the day watch is on the bridge from six to the evening handover;
the officer of the night watch sleeps by day and stands the night. The engineer has the bridge while the day officer lunches,
and the reactor technician, who keeps the night, while the night officer has the midnight meal.
The rest work the day and eat together. A day of the officer of the day watch reads:

```text
05:30 to the mess, 13 m
05:43 at a meal at the mess
06:09 to the bridge, 35 m
06:45 on watch at the bridge
08:48 at the controls at the bridge
12:00 to the mess, 32 m
12:34 at a meal at the mess
13:16 to the bridge, 35 m
13:52 on watch at the bridge
```

A test holds that somebody is in the bridge's room at every quarter hour of three days and that nobody has fewer than two meals.
Another, in `tools/web-probe`, walks every crew member's planned week at half a second against the cooked station,
every door open but the airlock's, with rays at the shin, the hip and the chest, down the middle and a body's half width either side.
It found the bridge's chart table, a crate before a dock rack, the planter at a mess table, the cases in the hab's corridor and the bunks,
and passes with the ways above.

### Standing on the deck

The station has no height field. `CollisionWorld::set_deck` gives it a deck, and the game's `Footing` answers the deck's height,
or the top of a grating on it, wherever the hull has come in under the feet, and nothing before that.
People are loaded on either place from that place's files, `people::Files`.
The storm, the lamps and the staged scene stay the settlement's.

`OpenDoorsPlugin::passes` says which doors people open in passing. On the station it is every door but the airlock's,
which only its panel cycles; the crew never cross it.

### Takes

Six takes came from ARDY, as ADR 0030's did: `console`, `panel`, `read-pad`, `inspect-up`, `crouch-panel` and `tend-rack`.
Each is a loop that starts and ends standing, judged by its ends' distance to `idle`'s pose and by a strip on a body.

| Clip | Prompt | Seed, sample | Ends to idle |
| --- | --- | --- | --- |
| `console` | A person stands and types on a control panel in front of them. | 0, 1 | 0.035, 0.034 m |
| `panel` | A person reaches up to a wall panel in front of them and turns a dial. | 1, 15 | 0.042, 0.041 |
| `read-pad` | … raises a tablet in both hands, reads it, and lowers it again. | 2, 0 | 0.047, 0.049 |
| `inspect-up` | … looks up and works with one hand on a panel in the ceiling, then lowers their arm. | 4, 3 | 0.035, 0.033 |
| `crouch-panel` | A person squats down to open a panel in the floor, works at it, and stands up. | 1, 0 | 0.039, 0.038 |
| `tend-rack` | … reaches to a shelf at waist height and checks the plants on it with both hands, then steps back to stand. | 4, 0 | 0.033, 0.032 |

About 70 distinct samples over 2 to 4 phrasings a take. A reading take began holding the tablet until the prompt
started "A person stands with their arms at their sides, then". `weed` kneels and `draw-water` cranks at chest height;
neither reads as tending a rack. The strips are in `target/people/station/takes/body/`.

### Hand tools

The showcase has `scifi:hand-tool`: a datapad, a scanner, a torque driver and a sample tray, laid as the village's hand tools are,
with the head at the tool's own `-x`. The kit says which end is which, and a test turns each held point into the laid frame.

| Tool | Head, at `-x` | Grip | Hands |
| --- | --- | --- | --- |
| datapad | the end with the camera and the green lamp | the rubber bumper | two |
| scanner | the housing with the sensor window | the round rubber handle | one |
| torque driver | the ratchet and its red lever | the rubber handle and its cap | one |
| sample tray | the end wall with the lit label | the end wall with the hand slot | two |

Five lie on the deck, where the hands of whoever works at their spot come down: a torque driver at a generator,
a scanner at the reactor and one at the pallet bay, the tray at a seed bench and a pad at the dock's rack.
The hands come down 0.48 m before the feet, under the fitting, so a spot with a tool stands 0.7 m off it, not 0.36.
Two of one kind are one file. The stores have none: a pad there would be the hab's twenty-sixth loose file,
one more than its test allows.

Filmed close on the first day, the tray, both scanners, the torque driver and the pad each go from the deck into the hand
as the hamlet's do, and are held by the grip with the head past the hand. Held overhead, a scanner's head is above its grip,
its handle 40 to 53 degrees off upright. The dock hand looks the pallet bay over by holding the scanner up, which is what
`inspect-up` does; it reads as scanning a stack, not the pallets at her feet.
The strips are in `target/people/station/tools/`.

### The tour

`landmarks::station::CREW_SHOTS` are seven stills beside the station's twenty-six, which keep their framing:
the mess at lunch, the watch handing over on the bridge, the botanist at the seed benches, the engineer at a generator,
the cook at the galley, the dock hand at the pallet bay and the night watch at a console.

## What it costs

**Bytes.** The repository gains 2.8 MB of takes. The cooked crew is 67.6 MB plain and 58.1 MB with BC7 maps under `station/people`:
five bodies of 6.1 to 6.5 MB, eight heads and 39 garments. The station's near chunk is 2,951 pieces where it was 2,909,
255 loose things where it was 250, and 2,639,092 bytes of them where it was 2,585,318, all under the ceilings in `budgets.ron`.

**Frames.** `--time`, 300 frames, three runs each, median and 95th percentile, the build before on its content and the build after on its,
on this machine's RTX 4090:

| Shot | Before | After |
| --- | --- | --- |
| `station-corridor` | 11.09 to 11.29 ms, 12.96 to 13.55 | 13.68 to 13.93 ms, 15.97 to 16.08 |
| `station-mess` | 10.52 to 10.74, 12.24 to 12.45 | 11.41 to 11.55, 13.11 to 13.34 |
| `station-hydro` | 11.09 to 11.13, 12.99 to 13.12 | 12.80 to 13.43, 15.08 to 15.58 |
| `station-engineering` | 10.29 to 10.58, 12.44 to 12.56 | 13.73 to 13.89, 15.74 to 16.03 |
| `station-bridge` | 10.85 to 11.45, 13.08 to 13.51 | 14.56 to 14.80, 16.72 to 16.97 |
| `station-dock` | 10.97 to 11.45, 12.66 to 13.21 | 13.05 to 13.39, 14.65 to 15.10 |
| `spawn` | 14.01 to 14.23, 16.30 to 16.62 | 13.86 to 14.14, 15.97 to 16.32 |
| `green` | 14.70 to 14.96, 16.86 to 17.01 | 14.81 to 14.93, 16.60 to 17.06 |
| `cottage-inside` | 15.92 to 16.07, 18.51 to 18.66 | 16.04 to 16.19, 18.48 to 18.99 |
| `far-view` | 8.10 to 8.21, 8.97 to 9.43 | 8.00 to 8.15, 8.95 to 9.10 |

The crew cost the station 0.9 to 3.7 ms. The hamlet did not move.
`world-frames`, which `just spikes` runs, walks the station with no people, as it walks the settlement:
its walk's 95th percentile is 8.0 to 8.1 ms after against 8.4 to 8.8 before, under the ceiling of 9.7.
So the native budget does not hold the crew's cost; the shots above do, by hand.

**The hamlet.** Its people cook to the same bytes. `road`, `watch-day`, `walk-storm`, `watch-night-storm` and `green`
draw the same pixels before and after, and in ten runs each of the build after none fails the repeat check.

**Breaking.** `Village` has `keep_right`, `OpenDoorsPlugin` has `passes`, `JacketPattern` has `collar_m`, `yoke`, `pockets`,
`boards` and `over_m`: a struct literal must give them. `Activity`, `EquipmentSlot`, `TorsoStyle`, `LegStyle`, `BeltStyle`,
`FootwearStyle`, `ArmorStyle`, `ClosureCut`, `OutfitPreset` and `Role` have new variants.

## What is still short

- **The suits are dark.** A slate suit is a dark dye, and at the station's fixtures it reads near black beside a pale wall,
  in the dock most of all. The yokes read across a room since "Since" below; the suits do not, and we did not relight the station.
- **A lab coat breaks up far off.** Past 24 m, at far detail, the coat's shoulders draw as pale spikes:
  `target/people/station/lod/lod-sheet.png`. Mid detail holds it.
- **The harness stands off the shoulder** a few centimetres at its top, and a corner of strap shows behind it from the side.
- **Nobody sits.** The takes of sitting put the feet 0.4 m before the seat, under a mess table, and the helm's seats are not used.
  The crew eat standing at the tables' ends.
- **A tool lies on the deck,** a datapad among them, because it is taken up with `put-down` played backwards.
  The hands come down for it from 0.7 m away, a long reach at a console.
- **People vanish in a cabin** beside the bunk, as villagers do indoors.
- **The bridge door opens for the crew,** though the play layer locks it to the player until the keycard is found.
  The player can follow somebody in.
- **The crew pass through each other** in the corridors: their lanes are 0.35 m from the way.
- **The work takes are small.** `console` and `read-pad` barely move the hands, and nothing looks up now and then;
  `inspect-up` tips the head back 9 to 17 degrees; on a short body `crouch-panel`'s hands stop at the shin.
  Every take stands still for its last 1 to 5 s before it loops.
- **No staged scene on the station.** The watch's handover is a planned overlap, not a scene with close-ups.
- **Most strips of the work are dark.** The films are lit by the station's fixtures, and the camera often stood on their dark side.

## Alternatives

- **Draw a uniform's colour in its texture.** One mesh, but a garment's chart runs round the body, and a yoke would wander with each body's chart.
- **A coat as the torso garment.** No new slot, but no suit under it: the coat's collar and cuffs would show skin.
- **Type the station's ways in by hand,** as the hamlet's are. Quicker to start; wrong the day a section is moved, and with nothing to hold it to the build.
- **Keep the hamlet's lanes and widen nothing.** The crew walked into the corridors' walls.
- **Seated meals.** Wanted, and the takes put the feet under the table; standing at its end reads as a meal break and walks clear.
- **Relight the station for the crew.** Out of this record's scope; ADR 0020 set the lumens, and changing them moves every station still.

## Consequences

- `ashlar-people-wardrobe`: `EquipmentSlot::Outer`, the new styles and presets, `JacketPattern::{jumpsuit, lab_coat, duty_jacket}`,
  `BootPattern::deck`, and the module `harness`.
- `ashlar-people-skin`: `cloth:ripstop`, `cloth:webbing`, `cloth:coated` and `polymer:*`.
- `ashlar-people-cast`: `Role::CREW`, `Role::is_crew`, `Role::department`, `Department`.
- `ashlar-people-life`: the eight activities and `Village::keep_right`. `ashlar-people-life-bevy`: their clips and `OpenDoorsPlugin::passes`.
- `examples/showcase`: `scifi:hand-tool`.
- The template's content step: `people::{CREW, Cast, HAMLET, STATION, cook_station}`, `station::{village, tools}`,
  `diary --place station`; the station's sections carry the crew's tools.
- The template game: `people::Files`, `CollisionWorld::set_deck`, people on the station, and `landmarks::station::CREW_SHOTS`.

## Since

On 2026-11-27 the crew were seen to draw far darker than the rooms they stand in.
A lab coat was dark grey against a lighter wall, and a crew member in the dock was a near-black figure on a mid-grey floor.
The studio, under its own light, showed the same clothes pale.

**The people had no share of the rooms' fill.** The station has no ambient light: `space.rs` sets `GlobalAmbientLight` to nought,
and a room's walls and floor get their fill from `AshlarInteriorLight`'s bounce, which the building material adds where the sky is shut out.
The people's materials never read it, so indoors they had their fixtures and nothing else.

`ashlar_people_bevy::PeopleIndoorLight` is that light for people.
While it is there, every person's skin, hair, eyes and cloth add it on their diffuse albedo under their occlusion, as the walls do,
and their plain parts, a buckle, a boot, and their merged meshes further off, are drawn in an `IndoorMaterial` twin of their standard one that adds it too.
Without it nothing is touched. The game puts it in on the station and keeps it at the rooms' bounce,
the shift's by day and by night and the emergency red where a section's power is off.
The settlement's people are out of doors, under the sky's ambient, and out of sight indoors, so it is not there.

The lab coats read pale in the mess and in hydroponics, and the yokes read in the galley and in engineering:
`target/people/station/light/crew-stills-before-after.png` and `crew-sheet-before-after.png`.
Of the station's other 26 stills, the 20 with nobody in frame draw as they did, within the tens of pixels two runs of either build already differ by.
The six with somebody in frame changed only on that person: `light/empty-stills-changed.png`.
The hamlet's `road`, `watch-day`, `walk-storm`, `watch-night-storm` and `green` draw the same pixels as before, but for two pixels of `green`
that two runs of the build before differ by as well.
`station-mess`, `station-bridge` and `station-hydro` timed the same before and after, within 0.4 ms at the median.

Still short: the fill is one value for the whole station, not the room a person is in; and on the settlement a person under a roof,
in a doorway or a porch, still has no share of the bounce the walls round them have.

