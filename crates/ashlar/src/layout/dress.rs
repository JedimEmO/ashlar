//! A little dressing on the outer face: a plinth round the ground storey, broken at the street
//! door, and a string course at every upper floor line.
//!
//! Both are in their storey's merge group, so they union with the walls they are sunk 2 cm
//! into. Nothing else lands on their planes: sills stand 0.9 m above a floor and window heads
//! 0.7 m under the next floor line.

use glam::DVec2;

use crate::{Element, Geometry, Part, UvMode, ValidationError};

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
