# ashlar-people-gltf

Writes a dressed person as one glTF 2.0 binary file.
It is for getting a person out of ashlar and into Blender or another engine.

The cooked files a game loads are ashlar's own format.
A `.glb` is what everything else reads,
so this crate takes the same dressed person the cook starts from and writes one.

```rust,ignore
use ashlar_people::{CharacterSpec, build_synthetic_pack};
use ashlar_people_gltf::export_glb;
use ashlar_people_wardrobe::{EquipmentLoadout, OutfitPreset, assemble_wardrobe};

let equipped = assemble_wardrobe(
    &build_synthetic_pack(),
    &CharacterSpec::default(),
    &OutfitPreset::Paladin.build(),
    &EquipmentLoadout::default(),
)?;
let bytes = export_glb(&equipped)?;
std::fs::write("paladin.glb", bytes)?;
```

The file holds the skinned body with its morph targets, the garments and plate armour,
the skeleton with its inverse bind matrices,
socket attachments parented to their bones, and a PBR material for each part.
The garments' maps are baked through `MaterialSynthCatalog` and embedded as PNG.

## Which half it belongs to

The content step, or a tool.
It links `ashlar-people`, `ashlar-people-skin` and `ashlar-people-wardrobe`, and no Bevy.
It returns bytes and does no file IO of its own.

## The functions to know

- `export_glb` writes an `EquippedCharacter` with the built-in materials.
- `export_glb_with_extras` adds what `ExportExtras` holds:
  the skin, eye and hair maps, and extra skinned meshes such as eyes and hair cards.
- `export_glb_with_catalog` bakes the garments from a `MaterialSynthCatalog` the caller gives,
  so a game's own registered materials come out as they look in the game.
- `GltfExportError` says what failed: the JSON, or a material that did not bake.

## What it is not

It is not how people reach a game.
`ashlar-people-bake` cooks the files `ashlar-people-bevy` loads,
with levels of detail, clips and maps with mip chains.
A `.glb` from here has none of those, and it holds no animation.

It does not read glTF either.
A rigged character from Blender is packed by `ashlar-people-packer pack-gltf`,
and clips are read by `ashlar_people_anim::from_gltf`.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for where this crate stands among the thirteen.
- [ADR 0022](../../docs/adr/0022-people.md) for the first decision on people.
