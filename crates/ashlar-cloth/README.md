# ashlar-cloth

Cloth and cushions for the [`ashlar`](https://github.com/JedimEmO/ashlar) content step:
a sheet draped over what it falls on, and an inflated shell for a pillow or a mattress.
Both write an `ashlar::Shape::Grid`, a closed solid made from a grid of points,
so the kernel, the cache key and the level-of-detail ladder see plain data and no simulation.
It links no Bevy, does no file IO and links no solid kernel.

```rust
use ashlar::Pose;
use ashlar_cloth::{ClothSpec, Collider, CushionSpec, cushion, drape};

// A 60 cm cloth dropped on a 40 cm box with rounded edges.
let cloth = drape(&ClothSpec {
    size: [0.6, 0.6],
    start: Pose::at([-0.3, 0.45, -0.3]),
    colliders: vec![Collider::RoundBox {
        pose: Pose::at([0.0, 0.2, 0.0]),
        half: [0.2, 0.2, 0.2],
        rounding: 0.02,
    }],
    steps: 60,
    ..ClothSpec::default()
})?;
let sheet = cloth.geometry();

// A pillow, and the seam a piping cord would follow.
let (pillow, seam) = cushion(&CushionSpec::default())?;
# Ok::<(), ashlar::ValidationError>(())
```

## Drape

`drape` relaxes a grid of particles under gravity by position-based dynamics with XPBD compliance:
a distance constraint along every grid edge, across both diagonals of every cell
and between particles two apart, which is what bends.
It falls on rounded boxes, capsules, planes and any signed distance field,
held by pinned points or runs of an edge, which a shorter rail gathers into pleats.
A `Fold` turns part of the flat sheet over before it falls, for a turned-down blanket;
the two layers then keep two thicknesses apart, and no crease closes tighter than that.
Every free particle is also tethered to its nearest pin, so a hanging curtain does not sag longer than it is.

It runs once, when the content step cooks.
A 1.6 by 2.2 m blanket at 5 cm, 240 steps of 12 passes, takes about half a second on one thread.
The loop is `+ - * / sqrt` in `f64` in one fixed order with no threads,
so the same spec gives the same bytes on one machine; across machines it is likely and not promised.
A drape that ends inside a collider by more than a quarter of its thickness,
or stretches an edge past 1.15 of its length, is refused at `cloth`.

## Hang

`hang` is `drape` for cloth that hangs: a cloak on a peg, a banner, a wall hanging, washing and an awning.
A `HangSpec` gives the sheet's `size` and `spacing`, a `Weight` (`Linen`, `Wool`, `Canvas` or `Heavy`) and a `Hold`:
`Rod`, a rod the near edge is gathered along; `Line`, pegs on a sagging line; `Frame`, two edges held along two segments; or `Hook`, one point held at a hook, with shoulders if it is a garment.
It can hang in front of a wall, `behind`, and fall on `colliders`.
It tries calmer settings in turn, `hang_ladder` being the list, and returns the first drape that does not stretch or cross itself.
A rod gathered hard is refused for stretch on every rung: a `gather` of 0.6 on a 30 cm sheet was, and 0.85 or more is the safe side.
Errors carry paths under `hang`: `hang.size`, `hang.spacing`, `hang.hold`, `hang.behind`, and the solver's own as `hang.cloth`.

## Cushion

`cushion` is closed form.
The plan is a rounded rectangle, and the height at a point follows its distance in from the seam:
up a boxed side as a quarter ellipse when `edge` is above zero, then over a crown
that is a lens at `fullness` 0 and a slab at 1.
The bottom mirrors the top and meets it at the seam.
`pinch` bows the edges in so the corners stand out as ears,
and dents, button tufts, wrinkles along the seam and a slump go on top.
The grid is graded, fine at the seam where the side turns and coarse over the crown,
with a line through every tuft and dent so a tuft is exactly as deep as asked.
A 60 by 40 cm pillow at 2 cm is about 670 triangles; a tufted 1.4 by 1.95 m mattress at 4 cm, about 1,760.

Everything is validated by path before it runs: `cloth.size`, `cloth.pins[2]`, `cushion.tufts[0]` and so on.
