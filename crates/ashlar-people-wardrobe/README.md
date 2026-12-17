# ashlar-people-wardrobe

Garments cut by pattern and fitted to a body: clothes, shoes, hats, gloves, cloaks, armour,
and what hangs from a socket.
It is for the content step. A game does not link it.

A coat modelled for one body does not fit the next.
Here a garment is a pattern, and the pattern is cut against the silhouette of the person who wears it,
so a tall thin guard and a short broad one both get a coat that fits.

```rust
use ashlar_people::{CharacterSpec, build_synthetic_pack};
use ashlar_people_wardrobe::{EquipmentLoadout, OutfitPreset, assemble_wardrobe};

let equipped = assemble_wardrobe(
    &build_synthetic_pack(),
    &CharacterSpec::default(),
    &OutfitPreset::Paladin.build(),
    &EquipmentLoadout::default(),
)?;
for worn in &equipped.worn {
    // One entry for each slot that put something on, inner slots first.
}
# Ok::<(), ashlar_people_wardrobe::WardrobeError>(())
```

Notice that the body comes back with the clothes.
`EquippedCharacter::character` is the person with the skin under their garments cut away,
because each garment says which regions it covers.

## Which half it belongs to

The content step. It links `ashlar-people`, and no Bevy, no file IO and no solid kernel.
`ashlar-people-bevy` reaches it only under its `preview` feature, for the studio.

## The types to know

- `WardrobeSpec` is an outfit as data: a style for each `EquipmentSlot`
  (`TorsoStyle`, `LegStyle`, `BeltStyle`, `FootwearStyle`, `CloakStyle`, `ArmorStyle`, `HandStyle`),
  with its dyes and its `MetalKind`. `OutfitPreset::build` gives a ready one.
- `EquipmentRegistry` maps the recipe each slot names to an `EquipmentPartBuilder`.
  `EquipmentRegistry::with_builtins` has the library's, and `register` adds a game's own.
- `assemble_wardrobe` dresses a person with the built-in registry and returns an `EquippedCharacter`:
  the body, the skinned garments, what each slot put on as `WornSlot`s,
  and the `HairClipMode` a hat asks of the hair.
- `BodyProfile` is the silhouette the tailor cuts against.
  `JacketPattern`, `DressPattern`, `TrouserPattern`, `BootPattern`, `CapePattern`, `BrimHatPattern`,
  `PauldronPattern` and `FauldPattern` are the patterns.
- `EquipmentLoadout` is the lower level, for pieces a game fits by hand:
  a `ConformingGarment` wrapped to the skin, a `RigidPlateArmor` fitted to landmarks,
  and a `SocketAttachment` such as a sword or a shield.
  `assemble_equipped_character` fits one.
- `ClothSimData` and `ClothSimState` are a position-based cloth solver for cloaks and skirts,
  with `ClothBoneCollider`s. A live preview runs it; the cook refuses simulated cloth.

## What it is not

The patterns are cut to the measures of a body with a trunk and limbs, whose bones they find by their roles.
The library's people have them, and so does a rigged character packed from a file.
A quadruped or a creature does not, and wears nothing from here.

It also makes no textures. A garment names its material, and `ashlar-people-skin` bakes it.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0025](../../docs/adr/0025-bodies-and-what-they-wear.md) for bodies and garments as separate files.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for the library's body the patterns were first cut to.
