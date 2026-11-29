# ashlar-people-nav

How ashlar's people find their way from one point to another:
a graph of ways searched by A\*, the ways of a cooked building derived from the building itself,
and steering that keeps walkers off each other and off the walls.
It is for a game or a content step that needs routes, with or without the rest of the people crates.

```rust
use ashlar_people_nav::{End, Navigator, Ways};
use glam::Vec2;

// Three sides of a square, ten metres a side.
let nodes = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
let ways = Ways::new(&nodes, &[[0, 1], [1, 2], [2, 3]], &[])?;

let walk = ways.walk(
    End::by(Vec2::new(0.0, 0.0), 0),
    End::by(Vec2::new(0.0, 10.0), 3),
    0.0,
);
assert!((walk.length() - 30.0).abs() < 1e-3);
# Ok::<(), ashlar_people_nav::WaysError>(())
```

Notice that the answer is a `Walk` and not a list of nodes.
It starts exactly at the first `End` and ends exactly at the second,
so whoever walks it does not jump at either end, and its corners are rounded.
The last argument is the lane: how far to the right of the way's middle the walker keeps.

## Ways from a building

Drawing a graph by hand for every interior is slow, and it goes stale when the building changes.
A cooked building already has rooms, portals, storeys and collision proxies,
and `BuildingNav` derives the ways from them.

`RoomNavBuilder` takes one or more cooked buildings, each at its pose, and `build` gives the `BuildingNav`.
Doorways are the portals the proxies leave passable at four heights of a body.
Ways inside a room clear what stands there.
Flights come from proxies whose tops rise.

The ways are derived for one `Walker`: half a width, the heights a body must clear, and the step it climbs.
`Walker::PERSON` is the default, and `Walker::sized` gives one for another height.

What the geometry cannot say is still the game's: which rooms nobody enters, and where people stand.
A ladder, a lift, or a stair whose proxy is a box gives no flight.

## Which half it belongs to

Both. A content step derives a place's ways and writes them, and a game routes on them.
It links `ashlar` for the cooked building's types, and no Bevy and no solid kernel.

## The types to know

- `Navigator` is the trait: `walk`, `joined` and `walls`. `Ways` implements it,
  and a game can implement it over a navigation mesh of its own.
- `End` is one end of a walk: a point, and optionally a height, a storey and a node.
- `Walk` is the line walked: `at`, `height_at` and `heading` read it at a distance in metres.
- `avoid_velocity` is ORCA. Given a `CrowdAgent`, the velocity it wants, its neighbours and the walls,
  it returns the velocity that passes them. `AvoidanceConfig` tunes it.
- `KEEP_RIGHT` is the lane people keep by default, 0.9 m.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for ways derived from buildings and what is still short.
- [ADR 0032](../../docs/adr/0032-a-crew.md) for a crew walking the corridors of a station.
- `examples/integration-content/src/station/village.rs` derives a station's ways from its four sections.
