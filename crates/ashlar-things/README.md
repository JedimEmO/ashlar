# ashlar-things

Things for ashlar buildings: the books, chests, beds and cups that make a furnished house
look lived in, each with a family, a stable id and a place.

A furnishing puts a bed and a bookcase in a room.
Nothing stands on them until something places a blanket on the one and books on the other,
and a game needs to say where, which and how each is drawn.
This crate is that machinery; the families themselves are content.

```rust
use ashlar_things::{Disposition, apply, check, dress};

let placements = dress(&rooms, &furnished, &rules, &kit, &dressing)?;
check(&placements, &kit, &furnished_building, &furnished.rooms)?;
let dressed = apply(furnished_building, &placements, &kit, &rooms, "world/things",
    &|placement, meta| match meta.kind.as_str() {
        "book" | "cup" => Disposition::Instanced,
        _ => Disposition::Merged,
    })?;
content.write_things(&dressed.files)?;
```

Notice the closure.
The library has no word for "takeable": the game looks at each placement and its metadata and
answers merged (into the room's storey group), instanced loose (a file shared by every copy of
that variant) or unique loose (a file of its own).

## The pieces

- A `Family` makes one kind of thing in one style from a `ThingRequest`; a `Kit` maps the roles
  rules name (`book`) to families (`village:book`).
- A `ThingClass` sets how far a kind of thing draws, how it coarsens and whether it casts.
- `dress`, `on_surface` and `by_hand` give `Placement`s; `Overrides` edits them by id.
- `check` refuses duplicates, unknown families, things on a door's approach and things off their
  socket's surface.
- `apply` makes each thing once and adds it to the building.
- `dress_floors`, `dress_walls` and `dress_contents` run after the furnisher: they stand things on
  free floor, hang them on free wall and fill what they placed, by rules a `Household` selects.
  `walkable`, `overlaps` and `outside_rooms` say the room still works.
- `Arrangement` has `Row`, `Stack`, `Settings`, `Single` and `Scatter` for surfaces, and `Pile`,
  `Lean`, `Hang` and `Fill` for sacks, tools, cloaks and baskets.
- `dress_lot` stands a yard's things on the ground of a `Lot`, and `lay_run` and `build_run` lay a
  fence, wall or railing in a `RunStyle`, raking up a slope or stepping down it.
- `apply_with` bakes each loose file under an `Exposure` and writes its `Twin`s, a lantern's lit file.

## Ids

A placed thing's id is a path: `s1-bed-1-chest-0/lid-top/chest-top#0` is the first thing the
rule `chest-top` put on the lid of the first chest in `s1-bed-1`.
Each rule's random numbers at a socket are seeded by the seed and that path,
so adding a thing anywhere else renumbers nothing and moves nothing.
A save stores the id, or its `ThingId::hash64`.

## What it is not

It links no Bevy, does no IO and links no geometry kernel.
It makes recipes and placements; `ashlar-content` cooks the thing files and `ashlar-bevy` spawns
them.
