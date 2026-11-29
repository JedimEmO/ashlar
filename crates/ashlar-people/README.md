# ashlar-people

The domain of ashlar's people: the body pack a character is packed into,
the evaluation that makes one person of it, and the cooked files a game loads.
It is for a content step that makes people, and for anything that reads what the step wrote.

A person starts as numbers: a height, an age, a build, a face.
A `.bodypack` holds one canonical body with the shapes those numbers move,
and a `CharacterSpec` holds the numbers.
`generate_character` puts the two together.

```rust
use ashlar_people::{
    BodyRegionMask, CharacterSpec, build_synthetic_pack, generate_character,
};

let pack = build_synthetic_pack();
let spec = CharacterSpec::random(7);
let person = generate_character(&pack, &spec, BodyRegionMask::NONE)?;
assert_eq!(person.spec, spec, "the spec comes back as it went in");
# Ok::<(), ashlar_people::EvalError>(())
```

Notice the mask.
A garment says which regions of the body it covers,
and the skin under them is cut away before anything is drawn.

`build_synthetic_pack` is a small stand-in for tests.
The real pack is made from upstream data by `ashlar-people-packer pack-anny`, and is not in the repository;
`decode_body_pack` reads it.

## Which half it belongs to

Both. The content step evaluates people with it, and the game reads the cooked types.
It links `ashlar-surface` for material definitions, and no Bevy and no solid kernel.
Tangents come from `bevy_mikktspace`, which is plain Rust.
Reading a pack uses `ruzstd`; the `encode` feature adds `zstd` for writing one.

## The types to know

- `BodyPack` is the archive: the mesh, its morphs, the sliders and regions it declares,
  a `BoneRole` for each bone, named sockets, and its own materials and maps.
  `BodyPack::is_human` says whether it is one of the library's people or a character cooked whole.
- `CharacterSpec` describes one person: a `Phenotype`, a `FaceSculptSpec`, a `BodySculptSpec`,
  an `AppearanceSpec`, a `RigProfile` and a `LodLevel`.
- `GeneratedCharacter` is the result: a `BakedMesh`, a `FittedSkeleton`, a `SocketTable`
  and `BodyCollider`s. `generate_character_with_head` puts one person's head on another's body.
- `Species` is data a game brings for a humanoid that is not human:
  the range each control may take, pigments, and parts such as `Tusks`.
  The library ships only `Species::human()`.
- The `cooked` module has the files: `CookedBody`, `CookedHead`, `CookedGarment` and `PersonRecipe`,
  each with `from_bytes`, `to_bytes` and `check`.
  Rotations are stored as `PackedQuat`, 48 bits.

## What it is not

It makes no textures, cuts no clothes and plays no animation.
Those are `ashlar-people-skin`, `ashlar-people-wardrobe` and `ashlar-people-anim`,
and `ashlar-people-bake` is the cook that calls all four.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for packs, species and characters that are not people.
- [ADR 0025](../../docs/adr/0025-bodies-and-what-they-wear.md) and
  [ADR 0026](../../docs/adr/0026-a-head-of-ones-own.md) for why a person is a body, a head and garments.
