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

## On a pack

`cast` gives a person on no pack in particular. `cast_on` gives the same person on the pack you name:

```rust,ignore
let guard = table.cast_on(42, "guard", &pack)?;
let worn: Vec<&str> = guard.wears.iter().map(String::as_str).collect();
let body = workshop.cook_body_wearing(&guard.spec, &worn, &[], &clips)?;
```

The pack may be the library's or a character a game brings.
A brought character shows a person through the traits its pack declares, and a role says nothing about them.
A role may also draw what one pack declares by name: its sliders, shapes, dyes and the parts worn in its slots.

Every draw by name is fixed by the seed, the role's key and that name,
so a role gains a slider or a dye without changing anybody already cast.
A role that names something the pack lacks is an error that lists what the pack has.
[Casting people on it](../../docs/guide/people.md#casting-people-on-it) in the guide has a table written out.

## Which half it belongs to

The content step.
It links `ashlar-people`, `ashlar-people-anim`, `ashlar-people-skin` and `ashlar-people-wardrobe`,
because a cast person is described in their types.
It links no Bevy, and a game does not link it.

## The types to know

- `RoleTable` holds `RoleProfile`s keyed by `RoleId`, and reads and writes as RON or JSON.
  `RoleTable::cast` gives a `CastPerson`, or `None` for a role the table lacks.
- `RoleProfile` is one role: its range of ages, heights and builds, a `SexPolicy`, an `AncestryMix`,
  the hair its people wear, and an `OutfitRule` with its presets, dyes and `HatRule`.
  It may also hold `SliderDraw`s, `ShapeDraw`s, `DyeDraw`s and `WearDraw`s by a pack's names.
  A field left out of a file is as `RoleProfile::default()` has it.
  `RoleProfile::cast` casts from the profile alone, and `cast_on` on a pack.
- `CastPerson` is the result: a `CharacterSpec`, a `HairStyle`, a `WardrobeSpec`, the parts worn and a `Gait`.
  The cook takes it from there.
- `CastError` says what a role names that its pack lacks.

## What it is not

It makes no meshes and no files.
A `CastPerson` is a description, and `ashlar-people-bake` cooks it.

It does not know what a pack's slider does.
The pack declares what follows a person, and a role draws a name only where a game asks for it.

## Where to read more

- [People](../../docs/guide/people.md), the guide.
- [ADR 0034](../../docs/adr/0034-unified-metahuman-foundation.md) for roles as data.
- [ADR 0032](../../docs/adr/0032-a-crew.md) for a second place cast from a table of its own.
- `examples/integration-content/src/cast_tables.rs` has the template's two tables, a hamlet's and a station's.
