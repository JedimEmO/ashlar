# ashlar-people-skin

What a person is drawn with, made in code: skin, eyes, lashes, brows, hair and beard,
and the cloth, leather and metal of what they wear.
It is for the content step. A game does not link it.

Nothing here is painted or scanned.
Skin, eyes and hair are synthesised by this crate from a `CharacterSpec`.
Cloth, leather, metal, polymer and wood are `ashlar-material` graphs,
which `MaterialSynthCatalog` bakes for the material a garment names.

```rust
use ashlar_people::{MaterialBinding, PbrFallback};
use ashlar_people_skin::MaterialSynthCatalog;

let catalog = MaterialSynthCatalog::with_builtins();
let fallback = PbrFallback {
    base_color: [0.30, 0.06, 0.05, 1.0],
    ..PbrFallback::default()
};
let binding = MaterialBinding::new("cloth:wool", fallback);
let set = catalog.synthesize(&binding, 256)?;
assert_eq!(set.albedo.data.len(), 256 * 256 * 4);
# Ok::<(), ashlar_people_skin::FabricError>(())
```

Notice the key.
A garment's `MaterialBinding` names its material as a string such as `cloth:wool` or `leather:cured`,
and the catalog looks up the graph for it.
A game adds its own with `MaterialSynthCatalog::register_graph`.

## Which half it belongs to

The content step. It links `ashlar-people`, `ashlar-material` and `ashlar-surface`,
and no Bevy, no file IO and no solid kernel.
`ashlar-people-bevy` reaches it only under its `preview` feature, for the studio.

## The types to know

- `MaterialSynthCatalog` bakes a garment's material:
  `synthesize_planes` gives `ashlar_material::bake::Planes` on the threads it is given,
  and `synthesize` gives a `PbrTextureSet` of RGBA8 maps.
  `people_material_library` is the library of graphs behind it.
- `CanonicalSkinCache` is built once for a pack at one size, with `CanonicalSkinCache::build_for_pack`.
  `generate_skin_planes_cached` makes a person's skin from it,
  and a `SkinDetailLayer` adds makeup, a scar or a tattoo.
- `generate_eye_planes` makes the iris and sclera, and `build_eye_meshes_for_skeleton` the eyeballs.
  `build_fitted_eyelashes`, `build_eyebrow_meshes_with_morphs` and `build_tear_meniscus_meshes`
  make the small parts of a face.
- `HairStyle` names a cut. `build_hair_cards_mesh` and `generate_hair_card_planes` make its cards and their atlas,
  and `build_beard_cards_mesh_with_morphs` a beard that moves with the jaw.
- `RgbaImage` is a level-0 image, with `planes_to_rgba` to encode planes into three of them.

## What it is not

It writes no files and builds no mip chains.
`ashlar-people-bake` calls it, makes the chains and writes the cooked maps.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for why garments are baked from material graphs.
- [ADR 0026](../../docs/adr/0026-a-head-of-ones-own.md) for the head and its maps.
- [`ashlar-material`](../ashlar-material/README.md) for the graphs themselves.
