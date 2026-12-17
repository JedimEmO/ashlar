# ashlar-people-cast

Casting: a person from a seed and a role, in a table the game writes.
It is for a content step that needs more people than anyone will describe by hand.

A place needs a blacksmith, six farmhands and a watch.
Writing each one's height, face, hair and coat is slow, and the result looks written.
A `RoleTable` says what a role's people are like, in ranges,
and a seed picks one person out of them.

```rust,ignore
use ashlar_people_cast::RoleTable;

let table: RoleTable = ron::from_str(&text)?;
let engineer = table.cast(42, "engineer").expect("engineer");
assert_eq!(table.cast(42, "engineer"), table.cast(42, "engineer"));
assert!(table.cast(42, "missing_role").is_none());
```

Notice that the role is a string.
The library has no list of roles; the table is data the game owns,
so a third game adds a blacksmith without touching a library crate.

A person is drawn from their seed and the FNV-1a hash of their role's key.
Adding a role to a table, or reordering it, changes nobody already cast.

## A character of your own

A `RoleProfile` describes the library's people: ages, ancestries, hair styles and wardrobe presets.
A character a game brings has none of those.
Its pack declares sliders, shapes, dyes and parts, and a `PackRole` draws each of them by name:

```rust,ignore
use ashlar_people_cast::PackRoleTable;

let table: PackRoleTable = ron::from_str(&text)?;
let guard = table.cast(42, "guard", &pack)?;
let worn: Vec<&str> = guard.wears.iter().map(String::as_str).collect();
let body = workshop.cook_body_wearing(&guard.spec, &worn, &[], &clips)?;
```

Every draw is fixed by the seed, the role's key and the name of what is drawn,
so a role gains a slider or a dye without changing anybody already cast.
A role that names something the pack lacks is an error that lists what the pack has.
[Casting people on it](../../docs/guide/people.md#casting-people-on-it) in the guide has a table written out.

## Which half it belongs to

The content step.
It links `ashlar-people`, `ashlar-people-anim`, `ashlar-people-skin` and `ashlar-people-wardrobe`,
because a cast person is described in their types.
A person cast on a pack needs only the first two.
It links no Bevy, and a game does not link it.

## The types to know

- `RoleTable` holds `RoleProfile`s keyed by `RoleId`, and reads and writes as RON or JSON.
  `RoleTable::cast` gives a `CastPerson`, or `None` for a role the table lacks.
- `RoleProfile` is one role: its range of ages, heights and builds, a `SexPolicy`, an `AncestryMix`,
  the hair its people wear, and an `OutfitRule` with its presets, dyes and `HatRule`.
  `RoleProfile::cast` casts from the profile alone.
- `CastPerson` is the result: a `CharacterSpec`, a `HairStyle`, a `WardrobeSpec` and a `Gait`.
  The cook takes it from there.
- `PackRoleTable` holds `PackRole`s for one pack, and `PackRoleTable::cast` gives a `PackPerson`:
  a `CharacterSpec`, the parts worn and a `Gait`.
  A `PackRole` is `SliderDraw`s, `ShapeDraw`s, `DyeDraw`s and `WearDraw`s by the pack's names.

## What it is not

It makes no meshes and no files.
A `CastPerson` is a description, and `ashlar-people-bake` cooks it.

A `RoleTable`'s people are human.
A `PackRoleTable` casts whatever its pack is, by the names the pack declares.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for roles as data.
- [ADR 0032](../../docs/adr/0032-a-crew.md) for a second place cast from a table of its own.
- `examples/integration-content/src/cast_tables.rs` has the template's two tables, a hamlet's and a station's.
