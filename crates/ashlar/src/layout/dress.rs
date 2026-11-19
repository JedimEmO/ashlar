//! A little dressing on the outer face: a plinth round the ground storey, broken at the street
//! door, a string course at every upper floor line, closed shutters on a bay that takes no
//! window, and a doorstep.
//!
//! Both are in their storey's merge group, so they union with the walls they are sunk 2 cm
//! into. Nothing else lands on their planes: sills stand 0.9 m above a floor and window heads
//! 0.7 m under the next floor line.

use glam::DVec2;

use crate::{Element, Geometry, Part, Pose, UvMode, ValidationError};

/// The plinth's height above the ground floor.
const PLINTH_HEIGHT: f64 = 0.45;
/// How far the plinth stands proud of the outer face.
const PLINTH_PROUD: f64 = 0.04;
/// How far the string course stands proud.
const COURSE_PROUD: f64 = 0.07;
/// How far each is sunk into the wall.
const SUNK: f64 = 0.02;
/// The string course's span under a floor line: from this far under it ...
const COURSE_BOTTOM: f64 = 0.19;
/// ... to this far under it.
const COURSE_TOP: f64 = 0.01;
/// Gap left either side of the street door's span.
const DOOR_GAP: f64 = 0.1;

/// The plinth: one open sweep round the outer ring from one side of the street door to the
/// other. `ring` is the outer face, counter-clockwise; `door` its centre on edge `edge`, and
/// `half` half the door's width.
///
/// A counter-clockwise path puts the profile's `+X` into the building, so the section runs from
/// `-PROUD` (outside) to `SUNK` (inside the wall).
pub(super) fn plinth(
    id: &str,
    ring: &[DVec2],
    edge: usize,
    door: DVec2,
    half: f64,
) -> Result<Part, ValidationError> {
    let n = ring.len();
    let d = (ring[(edge + 1) % n] - ring[edge]).normalize();
    let start = door + d * (half + DOOR_GAP);
    let end = door - d * (half + DOOR_GAP);
    let mut path = vec![[start.x, 0.0, start.y]];
    for k in 1..=n {
        let v = ring[(edge + k) % n];
        path.push([v.x, 0.0, v.y]);
    }
    path.push([end.x, 0.0, end.y]);
    let section = [
        [-PLINTH_PROUD, 0.0],
        [SUNK, 0.0],
        [SUNK, PLINTH_HEIGHT],
        [-PLINTH_PROUD, PLINTH_HEIGHT],
    ];
    Part::builder(id)
        .element(
            Element::new("plinth", Geometry::sweep(section, path), "dressing")
                .uv(UvMode::Triplanar),
        )
        .build()
}

/// The string course under the floor line at `y`: one closed sweep round the outer ring.
pub(super) fn string_course(id: &str, ring: &[DVec2], y: f64) -> Result<Part, ValidationError> {
    let path: Vec<[f64; 3]> = ring.iter().map(|v| [v.x, y - COURSE_BOTTOM, v.y]).collect();
    let section = [
        [-COURSE_PROUD, 0.0],
        [SUNK, 0.0],
        [SUNK, COURSE_BOTTOM - COURSE_TOP],
        [-COURSE_PROUD, COURSE_BOTTOM - COURSE_TOP],
    ];
    Part::builder(id)
        .element(
            Element::new(
                "string_course",
                Geometry::sweep_closed(section, path),
                "dressing",
            )
            .uv(UvMode::Triplanar),
        )
        .build()
}

/// How far a blind bay's shutters stand off the facade.
const BLIND_GAP: f64 = 0.005;
/// A shutter's thickness.
const SHUTTER: f64 = 0.03;

/// A box from `min` to `max`.
fn boxed(min: [f64; 3], max: [f64; 3]) -> Geometry {
    Geometry::cuboid([max[0] - min[0], max[1] - min[1], max[2] - min[2]]).placed(Pose::at(min))
}

/// Closed shutters and a sill for a bay that takes no window, in a facade frame: `x` along the
/// wall, the outer face at `z = 0` with `+Z` into the building, and the sill's top at `y = 0`.
///
/// Two leaves, each half of `width` and `height` high, stand 5 mm off the face with a batten
/// near each end; the sill is sunk 2 cm into the wall, so its storey's union takes it in.
pub(super) fn blind(id: &str, width: f64, height: f64) -> Result<Part, ValidationError> {
    let half = width * 0.5;
    let (front, back) = (-BLIND_GAP - SHUTTER, -BLIND_GAP);
    let mut leaves = Vec::new();
    for (x0, x1) in [(-half, -0.004), (0.004, half)] {
        let mut leaf = boxed([x0, 0.015, front], [x1, height, back]);
        for y in [0.18 * height, 0.78 * height] {
            leaf = leaf.union(boxed(
                [x0 + 0.03, y, front - 0.02],
                [x1 - 0.03, y + 0.09, front + 0.005],
            ));
        }
        leaves.push(leaf);
    }
    let leaves = leaves
        .into_iter()
        .reduce(Geometry::union)
        .expect("two leaves");
    Part::builder(id)
        .element(
            Element::new(
                "blind_sill",
                boxed([-half - 0.06, -0.07, -0.06], [half + 0.06, 0.0, SUNK]),
                "sill",
            )
            .uv(UvMode::Box)
            .lod_size(width),
        )
        .element(
            Element::new("blind_shutters", leaves, "shutter")
                .uv(UvMode::Box)
                .lod_size(width),
        )
        .build()
}

/// A threshold stone 1.6 m across and 0.6 m out from the street door, its top 2 cm over the
/// floor and its back sunk 2 cm into the wall, in the same facade frame as [`blind`] with the
/// floor at `y = 0`.
///
/// The stone has no collision proxy. A box round it is sunk into the wall with the stone, so its
/// back edge lies over the front edge of the floor slab's proxy, and a walker stepping off the
/// one onto the other is held on the threshold. Without it the walker crosses on the ground and
/// the floor slab, a little under the stone's top.
pub(super) fn doorstep(id: &str) -> Result<Part, ValidationError> {
    Part::builder(id)
        .element(
            Element::new(
                "doorstep",
                boxed([-0.8, -0.10, -0.6], [0.8, 0.02, SUNK]),
                "sill",
            )
            .uv(UvMode::Box),
        )
        .build()
}
