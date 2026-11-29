# ashlar-people-scene-bevy

The Bevy side of staged scenes: a scene's file as an asset, and a scene played on spawned people.
It is for a game that stages scenes with `ashlar-people-scene`.

`ashlar-people-scene` plans a scene from its script and reads it back at any time.
This crate plays one.
Spawn a `ScenePlay` with the script's handle and the people cast in it:

```rust,ignore
use ashlar_people_scene_bevy::ScenePlay;
use bevy::prelude::*;

fn change_the_watch(mut commands: Commands, server: Res<AssetServer>) {
    commands.spawn(
        ScenePlay::new(server.load("scenes/watch.scene.ron"))
            .cast("day", day)
            .cast("night", night),
    );
}
```

`day` and `night` are the entities of two spawned people.
Once the script has loaded and everybody cast has been spawned,
the scene claims each of them as `"scene"` and plans itself from where they stand.
From then on it writes their `PersonDrive` and `PersonFace` each frame.

At its end it lets them go where it leaves them, and whatever drove them before has them again.

## Who has a person

A scene and an everyday driver both want to move the same person.
The claim settles it.
The scene claims in `DrivePeople::Claim`, before any everyday driver writes that frame,
with `PRIORITY` 100 under the name `SCENE`.
It writes in the `PlayScenes` set, after `DrivePeople::Write` and before `DrivePeople::Apply`.

A person something stronger claims during a scene is lost to it.
A role the script says is optional is let go and the scene carries on without them.
Any other stops the scene, and everybody in it is let go where they stand.

## Which half it belongs to

The game. It links `ashlar-people-bevy` and `ashlar-people-scene`, which is re-exported as `scene`.
It does not link `ashlar-people-life`; a game can stage scenes with no planned days.

## The types to know

- `ScenePlugin` adds the loader and the systems. It is generic over a `SceneStage`,
  a trait the game implements on a resource of its own: the ground at a point and the path between two.
  `OpenGround` is the default, level ground and straight ways.
- `ScenePlay` is one scene playing. It has its own clock:
  `pause`, `skip`, `stop` and `hold_at` work it, and a still held at a time is the same each time.
- `SceneEvent` tells the game what happened, as a `Happening`:
  the scene started, a line was said, a cue, it ended, it was skipped.
- `SceneView` is the scene's camera each frame, the view of the strongest scene playing with shots.
  A camera with `SceneCamera` on it is put there while one plays and put back after.
- `SceneAsset` is a loaded script, and `SCENE_EXTENSION` is `scene.ron`.

## What it is not

It decides nothing about when a scene starts, and it shows no subtitles.
A line said arrives as a `SceneEvent`, and what the game does with it is the game's.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0028](../../docs/adr/0028-staged-scenes.md) for staged scenes, and
  [ADR 0024](../../docs/adr/0024-people-are-driven.md) for drivers and claims.
- `examples/integration-game/src/scenes.rs` is the template's use of it, and `examples/integration-game/tests/scene.rs` plays a scene headless.
