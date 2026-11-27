# ADR 0024: People are driven, and a plan is one driver

Status: accepted, 2026-11-25. A far person's shadow, which the game kept, is the library's since ADR 0027.
Since ADR 0028 a staged scene claims people, and the planned day fades out of the clip it is handed a person in.
Amended 2026-11-27 by ADR 0029: the driver fades out of the clip the step before ended in, a step is gone over at 2 m/s,
and a walk joins its way where the way comes nearest its spot.

## Context

After ADR 0023 the library drew people and the template game made them live.
`ashlar-people-bevy` loaded a cooked `.person` file, drew it and played the clip `PersonAnimation` named.
Everything else was in the game's `people.rs`, about 1100 lines:
putting a person where their plan had them, picking the clip and the crossfade, stopping for the player,
opening doors, carrying tools, the storm, the lamps.
A second game would have had to copy that file.

The library also re-exported `ashlar-people-life` as `life` and loaded its village file.
That is one model of behaviour: a day planned ahead and read back.
Every game that drew a person linked it, whether it wanted planned days or not.

The owner wants an open-world game with its own ideas of what people do, and said so plainly:
behaviour and navigation are separate crates a game can leave out,
and the library must not tie a game to one model.
Later a cutscene sequencer will need to take a person over for a while and hand them back.

## Decision

### A person is driven through one component

`ashlar_people_bevy::PersonDrive` is what any driver writes each frame on a person's root:
where their feet are, which way they face, whether they are seen, what their body is doing,
a clip they are leaving, and a point to look at.
`DrivePlugin`, which `AshlarPeoplePlugin` adds, turns it into the root's `Transform`, its `Visibility` and its `PersonAnimation`,
in the `DrivePeople::Apply` set, after drivers have written in `DrivePeople::Write` and before the pose is made.

What a body is doing is a `Motion`:

- `Travel { clip, metres }`: a clip that travels, as far into it as the person has walked. The clip's own speed turns metres into time, so the feet hold the ground.
- `Play { clip, time }`: a clip on the clock, which the driver keeps.
- `Rest`: no clip, breathing and blinking.

A look is a `LookAt` with a point and two distances: the head turns all the way within the first and not at all past the second.
The geometry of a head turn is the library's; when to look is the driver's.

The module says nothing of a day, a village, an activity or a plan.
A test in `ashlar-people-bevy` drives a person with a driver written in the test, in a headless app,
and `cargo tree -p ashlar-people-bevy` lists neither `ashlar-people-life` nor `ashlar-people-nav`.

### Claims say who drives

Two drivers must not write one person in the same frame.
`Claims` on the root holds who has claimed the person and how strongly.
Something that takes a person over claims them with a name and a priority,
writes while it holds the top claim, and releases them when it is done.
Of two claims as strong, the later wins.
A person's everyday driver writes while nobody claims them at all.

That is the whole of it: a list, and three questions of it, `top`, `holds` and `drives`.
A cutscene, a storm or a fight claims; the plan of a day is the everyday driver.

### Finding the way is a crate of its own

`ashlar-people-nav` has no Bevy. Its `Navigator` trait answers one question:
the walk from one `End` to another, as a `Walk`: a line with a length, and a point and a heading at any distance along it.
An `End` is a point and, where the caller knows one, the node of a drawn graph it is reached by.

`Ways` is the first navigator: the hand-drawn graph of ADR 0023, nodes and ways,
the shortest way between every two worked out once by Floyd–Warshall,
walkers keeping right of a way and going straight over a narrow node.
It moved out of `ashlar-people-life` whole, with its tests.
An end with no node is reached by the nearest node.

`Life::new` plans with the village's own `Ways`, and `Life::with_navigator` takes any other,
so a game with a navigation mesh can plan days over it. We wrote no navigation mesh.

### A resident can be taken out of their plan and given back

The storm's `send_home` and `call_back` were the one way out of a plan.
`Life::take` and `Life::give_back` are the general form.
Taken at a time, a resident is held where they stand, as they were, until they are given back;
one who was walking stands, and their walk up to then is unchanged.
Given back at a time and a point, they turn, walk from there to the next thing their plan has them at,
timed to be there for it, and are exactly in their plan from then on.
Given back with no point, they go from where they were taken; one taken indoors comes out of their door, or stays in if their plan has them in.

`call_back` is built on the same way back into a plan, from home.
A held step is a third kind of step, `StepKind::Held`, which a plan never has.
Three tests hold what the storm's tests hold, no jump and an exact rejoin, and that nobody turns faster than a person turns.

### The planned day has a Bevy crate of its own

`ashlar-people-life-bevy` is the Bevy side of the planned day.
`VillageAsset` and its loader moved here from `ashlar-people-bevy`.
`LifePlugin` drives every `Villager` from their plan, and it is what the game's `live` system was:
the clip for what they are doing from a table the game can replace,
a walk or a run by how fast the plan has them go, crossfades between steps and between speakers,
a walker who stops for somebody in their way and catches up after, and a head that turns to the player's eyes.
It treats its residents as the everyday driver: when a claim comes it takes them out of their plan, and when it goes it gives them back.

The game says three things to it. `LifeClock` is the day and the hour. `Presence` is who to stop for and look at.
`Footing` is a trait the game implements on a resource of its own: how high the ground is under a person,
or that it is not known, and they are not shown. The template implements it on its walker's `Collisions`.

Two small plugins are opt-in. `OpenDoorsPlugin` opens a door or a gate for anybody driven who walks up to it.
`CarryToolsPlugin` puts the tool of a villager's work in their hands, with the grip of each tool from the game.
Both are here because both need `ashlar-bevy`, for joints and loose things, and `ashlar-people-bevy` should not.
Doors do not need the plan, and could live in a crate of their own; one plugin did not seem worth one.
Tools do need it: what somebody is doing, and which tool a place has for that, are the planned day's words.

### What the game keeps

The template's `people.rs` went from 1113 lines to 618, most of it the game's own rules:
which files it loads and the BC7 fallback, the storm and who stays out in it,
the street lamps the watchman sees to, the ground under a person, the player as somebody to stop for,
a person's capsule for the walker, a far person casting no shadow, and what a person says when asked.
Since ADR 0027 the shadow is the library's levels of detail, and the game's cut is gone.

## What was checked

Ten stills: the release game and content step built with `bc`, at 1280 by 800, each still taken twice before the change and twice after.
The numbers are the mean and the largest difference of a channel, of 255, between the first run before and the first after.

| Still | Before and after | Two runs before |
| --- | --- | --- |
| The green, 09:18 | 0.0000, 5 | 0.0000, 0 |
| The road, 16:30 | 0.0000, 0 | 0.0000, 0 |
| The field, 09:18 | 0.0000, 0 | 0.0000, 0 |
| A lamp, 17:30 | 0.0001, 7 | 0.0000, 0 |
| The night watch, 21:30 | 0.0000, 0 | 0.0000, 0 |
| Two walkers on the street, 16:30 | 0.0000, 0 | 0.0000, 0 |
| The traveller's way, 09:18 | 0.0000, 0 | 0.0000, 0 |
| The green in a storm, 09:18 | 0.0203, 5 | 0.0000, 9 |
| The road in a storm, 16:30 | 0.0185, 13 | 4.6188, 21 |
| The street in a storm, 16:30 | 0.0131, 5 | 6.2384, 22 |

The lamp still's difference is 277 pixels on the back of a walker:
the walk clip is now timed by metres walked over the clip's speed where it was the seconds into the walk, and the two differ in the last bits.
The storm on the green differs by one level over most of the sky and the rain, and in both runs after by the same amount.
We did not find what moves it; the people in it are the same.
The storms on the road differ between two runs of one build by more than they differ before and after.

The order changed in two places. The game's `live` and the animation were not ordered against each other,
and the drives are now applied before the pose is made.
Nor were `live` and the system that notes which clip is a person's walk, and now the walk is noted first.
No still shows either.

The stills do not show a storm sending people home, a door opening or a tool taken up and put down:
a still stops the day's clock, and nobody moves in it.
The storm's rule, the doors and the tools were moved as they were, and the tests of `send_home`, `call_back`, a grip and a head turn moved with them.

## What it costs

- **Two more crates.** A game with planned days links six `ashlar-people-*` crates where it linked four: `ashlar-people`, `ashlar-people-anim` and `ashlar-people-bevy` as before, `ashlar-people-life`, and now `ashlar-people-nav` and `ashlar-people-life-bevy`. A game without planned days links the first three.
- **Breaking moves.** `ashlar_people_bevy::life` is gone; a game names `ashlar_people_life_bevy::life` or the crate. `VillageAsset`, `VillageLoader`, `VillageLoadError` and `VILLAGE_EXTENSION` moved to `ashlar-people-life-bevy`. `Walk` and `KEEP_RIGHT` live in `ashlar-people-nav`, and `ashlar-people-life` re-exports them. `StepKind` has a third variant.
- **A walk's clip is timed by distance.** It used to be the seconds into the walk. The two agree when a person walks at the speed of their own walk clip, which the content step makes true for every villager. One who walked faster than their clip would now step faster, not slide.
- **The life driver is generic over the game's ground.** `LifePlugin<F: Footing>` is one type parameter the game has to name.
- **A claim is a name and a number.** Two things that claim with the same name are one claimant. Nothing checks that a driver keeps to its turn; a driver that writes without asking overwrites whoever holds the claim.
- **Given back from a point, a person walks by way of the nearest node of the drawn ways.** Where that node is behind a wall, they walk through the wall.

## What is still short

- Nothing claims anybody yet. The storm still goes through `send_home`, inside the plan, because the plan has to know where home is and when to come back out. (Since ADR 0028 a staged scene claims its people; the storm still does not.)
- A villager taken while sent home is no longer sent home when given back. They walk back into their plan, and the storm sends them home again only once they are in it.
- The ground and a person's capsule for the walker stay in the game. A second game writes its own.
- `Footing` belongs to the planned day, and is asked what a person is doing in its words, because a seat is not the floor. A driver of another model asks the game for the ground in its own way.
- There is no cutscene sequencer. The headless test is the only driver besides the plan. (ADR 0028 adds one, `ashlar-people-scene`.)

## Alternatives

- **Keep the driver in the game, and only drop the re-export.** The smallest change. A second game would still copy a thousand lines.
- **A driver trait the library calls.** One driver per person, chosen by the library. A cutscene would have to replace the plan's driver and put it back, and every driver would need a way to be told. A component any system writes, with claims to say who may, needs nothing from the library but the order of two sets.
- **The ground as a system the game puts between the driver and the library.** No type parameter, but the driver's look and the game's capsules would have read a height not yet set.
