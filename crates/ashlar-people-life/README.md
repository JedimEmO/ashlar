# ashlar-people-life

What ashlar's people do all day: places, routines, and a day planned ahead and read back at any moment.
It is for a game whose people should live somewhere, and for the content step that writes where.

A person simulated step by step is only somewhere while the simulation runs.
Skip to dusk, load a save or take a still, and nobody knows where the baker is.
Here a resident's whole day is planned at once,
and `Life::moment` reads it back at any time, so the answer at noon is the same whenever it is asked.

```rust,ignore
use ashlar_people_life::{Life, Village};

let mut life = Life::new(village)?;
let noon = life.time_of(1, 12.0);

let now = life.moment(0, noon);
println!("{} at {:?}", now.doing.as_str(), now.at);

// The first resident's day, a line a step: "05:15 about the house at the first house".
let diary = life.diary(0, noon);
```

Notice that the time is a number the caller keeps.
The crate has no clock of its own and nothing runs between two calls.

## A village is data

A `Village` is its nodes and ways, its `Place`s with the `Spot`s people stand at, its `Tool`s,
its `Resident`s with a `Routine` each, and an `ActivityTable`.
The table is the game's.
An activity is an `ActivityId`, a string, and an `ActivityDef` gives its phrase and the clips it plays,
so a game adds hoeing or welding without touching the library.
A village that names an activity its table lacks is refused, with a `VillageError` that says which.

The content step writes a village as RON, and the game reads it.

## Which half it belongs to

Both. It links `ashlar-people-nav`, which is re-exported as `nav`, and no Bevy and no solid kernel.
`ashlar-people-bevy` does not link it; daily life is a crate a game may leave out.

## The types to know

- `Life` is a village and the days of its people. `Life::new` routes on the village's own ways,
  and `Life::with_navigator` takes any `Navigator`, for example a `BuildingNav`.
- `Moment` is what one person is doing at one time: where they are, which way they face,
  the activity, how far into it, whose turn it is to speak, and how far they have walked.
- `Plan` is a day as `Step`s, from waking to waking with no gap. `Life::plan_at` gives the one a time falls in.
- `Life::send_home` and `Life::call_back` send somebody home and let them go again, for a storm.
  `Life::take` and `Life::give_back` hand them to another driver and back, for a staged scene.
  A `DetourStack` keeps the two apart, so a scene that takes somebody during a storm does not lose the storm.
- `Life::takes_tool` says whether a resident holds the tool of their work, when two want the same one.
- `clock` writes an hour as `"06:30"`.

## What it is not

It moves nobody on screen.
A `Moment` is a description, and `ashlar-people-life-bevy` turns it into a `PersonDrive` each frame.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0023](../../docs/adr/0023-what-people-do-all-day.md) for the planned day, and
  [ADR 0030](../../docs/adr/0030-gestures-and-the-ends-of-a-stay.md) for how a stay begins and ends.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for activities and routines as data.
- `examples/integration-content/src/village.rs` writes the template's hamlet.
