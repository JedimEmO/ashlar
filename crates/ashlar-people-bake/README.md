# ashlar-people-bake

The cook for ashlar's people: a recipe in, the cooked files a game loads out.
It is for a content step, and it needs no GPU and no window.

A person in a game is three kinds of file and a recipe that names them.
Their body, bare, with its clips, is a `.body`.
Their head and neck, face, hair and colouring is a `.head`.
What they wear is a `.garment` a slot.
`PeopleWorkshop` makes each from a description.

```rust,ignore
use ashlar_people::decode_body_pack;
use ashlar_people_bake::{PeopleDetail, PeopleWorkshop};

let pack = decode_body_pack(&pack_bytes)?;
let workshop = PeopleWorkshop::new(pack, PeopleDetail::STREET);

let cooked = workshop.cook_body(&body.spec, &takes)?;
let head = workshop.cook_head(&body.spec, &person.spec, person.hair, &hair_clips)?;
let garments = workshop.cook_garments(&body.spec, &person.wardrobe)?;

std::fs::write("people/guard.body", cooked.to_bytes()?)?;
```

Notice that `cook_head` takes two specs: whose body, and whose head.
People on one body share its file, each with a head of their own,
so a watch of two is one `.body` and two `.head` files.

`body` and `person` here are each an `ashlar_people_cast::CastPerson`, the same one for somebody with a body of their own.
`takes` are `(Retarget, &Motion)` pairs from `ashlar-people-anim`, and `hair_clips` are the ways their hats cut their hair.
The crate does no file IO; the step reads and writes.

## Which half it belongs to

The content step.
It links `ashlar-people`, `ashlar-people-anim`, `ashlar-people-skin`, `ashlar-people-wardrobe` and `ashlar-material`,
and no Bevy and no solid kernel.
`ashlar-people-bevy` does not depend on it, except under its `preview` feature for the studio.

## The types to know

- `PeopleWorkshop` holds a pack, a skin cache and the registries.
  `cook_body`, `cook_head` and `cook_garments` are the three cooks,
  and `cook_body_with_clips` also takes `ImportedClip`s from BVH or glTF.
  `wardrobe_mut` and `fabrics_mut` are where a game registers its own garments and materials.
- `PeopleDetail` is how much a person is given: the size of each map, whether the face keeps its expressions,
  whether the files hold the distant levels. `PORTRAIT`, `CLOSE_UP` and `STREET` are the three it ships.
- `PeopleWorkshop::with_threads` sets how many threads one bake may take.
  The default is one, so a step that cooks several people side by side keeps to its own budget.
- `cook_head_wearing` cooks the head of a pack drawn in its own materials, and `cook_parts_under` its parts under another person's head.
- `CookError` says what was refused. `cook_head` refuses a pack that does not say where its neck leaves its body,
  and `cook_garments` one without a trunk and limbs, each with an error that names what the pack lacks.
- The `maps` module makes the mip chains. With the `bc` feature, `maps::block_compressed` makes a BC7 and BC5 copy.

One recipe says how each part is drawn, and the studio's live preview reads the same one,
so what the editor shows is what the cook writes.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for the cook without Bevy.
- [ADR 0025](../../docs/adr/0025-bodies-and-what-they-wear.md) and
  [ADR 0026](../../docs/adr/0026-a-head-of-ones-own.md) for the three files.
- `examples/integration-content/src/people.rs` is a whole step: casting, cooking, and what is kept from the last run.
