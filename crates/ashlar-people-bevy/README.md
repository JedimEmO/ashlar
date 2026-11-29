# ashlar-people-bevy

The Bevy adapter for ashlar's people: what a game links to load, draw, dress and animate them.
It is for the game. It makes nobody; it loads what the content step cooked.

A person reaches a game as files: a `.person` recipe naming a `.body`, a `.head`
and the `.garment` files they wear.
Put a `PersonFile` on an entity, and `AshlarPeoplePlugin` spawns the person under it when the files have loaded.

```rust,ignore
use ashlar_people_bevy::{AshlarPeoplePlugin, PersonFile};

app.add_plugins(AshlarPeoplePlugin);

// In a system, with `Commands` and the `AssetServer`:
commands.spawn(PersonFile(server.load("people/day-watch.person")));
```

What a spawned person does is somebody else's to decide.
A driver writes a `PersonDrive` on the person's root each frame:
where their feet are, which way they face, and a `Motion` that names a clip.

## Which half it belongs to

The game. It links `ashlar-bevy`, `ashlar-people` and `ashlar-people-anim`.
With default features it links none of the bake, skin, wardrobe, cast, nav and life crates, and no `ashlar-material`,
so a game ships no generator.
The `preview` feature adds the cook and the wardrobe for the studio's live preview.

## The types to know

- `PersonFile` spawns one person. `PersonNear` holds a person who is spawned only while near the camera,
  with `PresencePlugin` and `PresenceSettings`, so a world can hold many more people than are spawned.
- `Outfit` is what a person wears, and a game can change it at any time. `PersonReady` on the root
  says that everything they draw has loaded.
- `PersonDrive` is what a driver says, in the `DrivePeople::Write` set. `Claims` says which driver has a person,
  `PersonReach` puts a hand somewhere, and `PersonFace` sets the weights of the face's shapes.
- `PeopleGround` is a trait the game implements for its ground, named in `PeopleGroundPlugin`.
  Feet a clip has down are held on it.
- `PersonBuild` is a person's measures, read from their own skeleton at spawn. No human size is compiled in.
- `PersonLevel` is the level of detail a person is drawn at. Past street detail they are one merged mesh, posed less often.
- `SkinMaterial`, `HairMaterial`, `EyeMaterial` and `ClothMaterial` extend Bevy's `StandardMaterial`,
  so a person answers to any light, shadow and exposure the scene uses.
  `PeopleInteriorLightShare` sets how much of `ashlar-bevy`'s room bounce they take.

## A look of your own

A game that draws people in its own material inserts an `AshlarPersonMaterials` before adding the plugin.
The provider is asked once for each material, and returns `None` to keep the people's own shader.

```rust,ignore
let materials = AshlarPersonMaterials::from_fn(|request| {
    if matches!(request.cooked.kind, MaterialKind::Eye { .. }) {
        return None;
    }
    let mut standard = request.standard_material();
    standard.perceptual_roughness = 1.0;
    Some(request.add(standard))
});
```

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0024](../../docs/adr/0024-people-are-driven.md) for drivers and claims,
  [ADR 0027](../../docs/adr/0027-a-crowd.md) for levels and presence, and [ADR 0029](../../docs/adr/0029-feet-on-the-ground.md) for the ground.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for the shaders and `PersonBuild`,
  and [ADR 0035](../../docs/adr/0035-a-games-own-material.md) for a game's own material.
- The module docs of `dress`, `drive`, `levels`, `presence` and `materials` have the detail.
