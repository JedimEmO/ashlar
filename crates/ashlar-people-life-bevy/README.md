# ashlar-people-life-bevy

The Bevy side of a planned day: people who live in a settlement and go about it on screen.
It is for a game that uses `ashlar-people-life` and wants its residents driven for it.

`ashlar-people-life` says where each resident is at any time.
Something still has to turn that into a clip, a pace and a place to put the feet,
steer two people round each other, open the door in the way and pick the hoe up.
This crate is that driver.

```rust,ignore
use ashlar_people_bevy::{AshlarPeoplePlugin, PeopleGroundPlugin};
use ashlar_people_life_bevy::{CarryToolsPlugin, LifePlugin, OpenDoorsPlugin};

app.add_plugins((
    AshlarPeoplePlugin,
    PeopleGroundPlugin::<Collisions>::default(),
    LifePlugin::<Collisions>::new(settings()),
    OpenDoorsPlugin::default(),
    CarryToolsPlugin::default(),
));
```

`Collisions` is the game's own resource, which implements `Footing`:
how high the ground is where a plan puts somebody.
A game with nothing better uses the default, `FlatGround`.

The game then does three things.
It loads a `VillageAsset`, a `.village.ron` file, makes a `Life` of it and puts it in `VillageLife`.
It spawns each resident with a `Villager` beside their person.
And it keeps `LifeClock`, the day and the hour, each frame.

```rust,ignore
village.0 = Some(Life::new(cooked.0.clone())?);

commands.spawn((
    PersonNear::new(path),
    Villager::new(index, calling),
));
```

## Which half it belongs to

The game. It links `ashlar-bevy`, `ashlar-people-bevy` and `ashlar-people-life`,
which is re-exported as `life`.

## The types to know

- `LifePlugin` drives every `Villager` from their plan, in the `DriveLife` set inside `DrivePeople::Write`.
  That is after `DrivePeople::Claim`, so a staged scene that claims somebody has them the same frame.
- `LifeSettings` is how they are driven: the fade between clips, the radius of crowd steering,
  how much a walker who is behind hurries, and how near the player has to be to be looked at.
  Its `clips` and `brackets` override which clips an activity plays.
- `Presence` is who people react to, which the game says each frame: feet to walk round, and eyes to look at.
- `OpenDoorsPlugin` opens a door for whoever comes near it and shuts it after.
  Its `passes` says which doors people open in passing; an airlock is not one.
- `CarryToolsPlugin` puts the tool of somebody's work in their hands, or on the socket the village hangs it from,
  and sets the `PersonReach` that takes a hand to its grip.

## What it is not

It plans nothing; `ashlar-people-life` does, and has no Bevy.
A game's own crowd or a staged scene writes the same `PersonDrive`, and claims decide who has a person.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0023](../../docs/adr/0023-what-people-do-all-day.md) for the planned day, and [ADR 0024](../../docs/adr/0024-people-are-driven.md) for drivers and claims.
- [ADR 0031](../../docs/adr/0031-the-ends-of-a-walk.md) for setting out, stopping and picking a tool up.
- `examples/integration-game/src/people.rs` is the template's use of it, in a hamlet and on a station.
