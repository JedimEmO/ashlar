# ashlar-people-scene

Staged scenes for ashlar's people: a script of who goes where, says what and is seen from where,
planned ahead and read back at any moment.
It is for a game with a cutscene, a conversation or a changing of the watch to stage.

A `Script` has roles, marks on the ground, a track of `Beat`s for each role and a track of `Shot`s for the camera.
A scene at the bridge at dusk, cut down:

```rust
use ashlar_people_scene::Script;

let script = Script::from_ron(r#"(
    roles: [(name: "day"), (name: "night")],
    marks: {
        "post": (at: (113.6, 65.7), facing: Some(90.0)),
        "beside": (at: (112.6, 65.0)),
    },
    tracks: {
        "day": [Look(Some(Role("night"))), Wait(Reached("night", "here")), Say(line: "All quiet.", for: 2.5)],
        "night": [Walk(to: "beside"), Point("here"), Face(Role("day")), Look(Some(Role("day")))],
    },
    camera: [
        (frame: TwoShot(a: "day", b: "night"), fov: 35.0, lasts: Reached("night", "here")),
        (frame: CloseUp(on: "day"), fov: 25.0, lasts: For(2.5)),
    ],
)"#).expect("a script");
assert!(script.check().is_ok());
```

Notice that nothing in it says when anything happens.
The night watchman walks at his own walk's speed, and the day watchman waits for him to arrive;
the first shot lasts until he does.

## Planned, then read

`Staged::plan` works the whole scene out at once.
It takes the script, the people cast in it as each stood when it began, and the game's `Stage`: its ground and its ways.
`Staged::moment` reads the plan back at any time.
A still at twelve seconds is the same each time,
and a skip to the end puts everybody where the script leaves them.

## Which half it belongs to

Both. A content step can check a script, and a game plans and reads it.
It links `ashlar-people-nav`, and no Bevy and no solid kernel.

## The types to know

- `Script` is the file. `Script::from_ron` reads it and `Script::check` returns a `ScriptError` for one that does not hold together.
- `Beat` is one thing a role does: walk to a mark, face, look, say a line, point, play a clip, wait.
  `Until` is what a beat or a shot waits for: a time, or another role reaching a point.
- `Shot` is one framing of the camera, with a `Frame` such as a two-shot or a close-up.
- `Stage` is the trait a game answers: the `Ground` at a point and the way between two.
  `OpenStage` is level ground and straight lines.
- `Moment` is the scene at one time: an `ActorState` for each role and a `View` for the camera.
  A `StageError` says why a scene did not plan: a role with nobody cast, or tracks that wait for each other.

## What it is not

It plays nothing.
`ashlar-people-scene-bevy` loads a script as an asset, claims the cast and writes their drives each frame.
A script has no choices, no interaction and no audio.
What a line sounds like is the game's.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0028](../../docs/adr/0028-staged-scenes.md) for the decision, and [ADR 0030](../../docs/adr/0030-gestures-and-the-ends-of-a-stay.md) for gestures.
- `examples/integration-content/scenes/` has the template's scripts.
