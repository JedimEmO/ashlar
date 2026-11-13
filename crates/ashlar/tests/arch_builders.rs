//! Stairs, railings and roofs from `arch`: the shapes they build and the
//! input they refuse, checked on the recipe without a kernel.

use ashlar::glam::DVec3;
use ashlar::*;

fn element<'a>(part: &'a Part, id: &str) -> &'a Element {
    part.elements
        .iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("part {} has no element {id}", part.id))
}

fn hull_points(element: &Element) -> &[[f64; 3]] {
    match &element.geometry.shape {
        Shape::Hull { points } => points,
        other => panic!("{} is not a hull: {other:?}", element.id),
    }
}

/// Highest point of a hull on the plane `axis == value`.
fn top_at(points: &[[f64; 3]], axis: usize, value: f64) -> f64 {
    points
        .iter()
        .filter(|p| (p[axis] - value).abs() < 1e-9)
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max)
}

fn part_bounds(part: &Part) -> [DVec3; 2] {
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    // A sweep's bounds are padded by its widest miter, which says nothing
    // about where the handrails end.
    for element in part
        .elements
        .iter()
        .filter(|e| !matches!(e.geometry.shape, Shape::Sweep { .. }))
    {
        let [a, b] = element.geometry.bounds().expect("element has bounds");
        lo = lo.min(a);
        hi = hi.max(b);
    }
    [lo, hi]
}

#[test]
fn a_switchback_with_an_odd_step_count_stays_inside_its_footprint() {
    // 3.4 m at a 178 mm target riser is 19 risers: the flights cannot split
    // evenly, and the longer one must be the first so the returning flight
    // ends short of the origin rather than one tread past it.
    let stair = Stair::u_switchback("u", 3.4, 1.0, 0.16);
    let [size_x, size_z] = stair.footprint();
    let part = stair.build().expect("switchback builds");
    let [lo, hi] = part_bounds(&part);
    // Nosings and the bottom newel overhang the first riser by a few cm.
    assert!(lo.z > -0.05, "stair reaches z = {} behind its origin", lo.z);
    assert!(
        hi.z < size_z + 0.05,
        "stair reaches z = {} past {size_z}",
        hi.z
    );
    assert!(lo.x > -0.05 && hi.x < size_x + 0.05, "x {lo} .. {hi}");
}

#[test]
fn stair_treads_carry_the_walkable_collision() {
    // The capsule must stand on the treads: a ramp under the flight runs a
    // full riser below the nosings, so it is the drawn carriage only.
    let part = Stair::straight("s", 3.0, 1.0)
        .build()
        .expect("stair builds");
    assert_eq!(element(&part, "f0_treads").collision, Collision::Hull);
    assert_eq!(element(&part, "f0_ramp").collision, Collision::None);
    // The landing deck is what a foot touches, not the frame under it.
    let part = Stair::l_landing("l", 3.2, 1.0, 9)
        .build()
        .expect("stair builds");
    assert_eq!(element(&part, "landing_deck").collision, Collision::Bounds);
}

#[test]
fn stair_errors_name_the_part_and_the_field() {
    let narrow = Stair::straight("s", 3.0, 0.1)
        .build()
        .expect_err("too narrow");
    assert_eq!(narrow.path, "parts[s].width");
    // Infinite rise used to pass the positivity check and ask for u32::MAX steps.
    let endless = Stair::straight("s", f64::INFINITY, 1.0)
        .build()
        .expect_err("infinite rise");
    assert_eq!(endless.path, "parts[s].total_rise");
    let split = Stair::l_landing("l", 3.0, 1.0, 40)
        .build()
        .expect_err("first flight longer than the stair");
    assert_eq!(split.path, "parts[l].first_flight_steps");
    let rail = Railing::new("r", [[0.0, 0.0, 0.0]], 1.0)
        .build()
        .expect_err("one point");
    assert_eq!(rail.path, "parts[r].path");
}

#[test]
fn gable_walls_rise_to_the_underside_of_the_deck() {
    let (w, d, h, oh, t) = (8.0, 6.0, 2.0, 0.35, 0.16);
    for ridge_along_x in [true, false] {
        let part = Roof::new("g", RoofStyle::Gable { ridge_along_x }, [w, d], h)
            .build()
            .expect("gable builds");
        let walls = hull_points(element(&part, "gable_walls"));
        // The deck runs from the eave (`-oh`, height 0) to the ridge (`mid`,
        // height `h`); the walls stand on the footprint line, inside the eave.
        let (axis, mid) = if ridge_along_x {
            (2, d * 0.5)
        } else {
            (0, w * 0.5)
        };
        let underside = h * oh / (mid + oh);
        for wall_line in [0.0, 2.0 * mid] {
            let top = top_at(walls, axis, wall_line);
            assert!(
                top >= underside - 1e-9 && top <= underside + t,
                "ridge_along_x = {ridge_along_x}: wall top {top} at the eave line, \
                 deck underside {underside}"
            );
        }
        let ridge = top_at(walls, axis, mid);
        assert!(
            ridge >= h - 1e-9 && ridge <= h + t,
            "wall top {ridge} at the ridge"
        );
    }
}

#[test]
fn shed_walls_rise_to_the_underside_of_the_deck() {
    let (w, d, h, oh, t) = (7.0, 5.0, 1.6, 0.35, 0.16);
    let part = Roof::new("s", RoofStyle::Shed, [w, d], h)
        .build()
        .expect("shed builds");
    let walls = hull_points(element(&part, "shed_walls"));
    let underside = |z: f64| h * (z + oh) / (d + 2.0 * oh);
    for z in [0.0, d] {
        let top = top_at(walls, 2, z);
        assert!(
            top >= underside(z) - 1e-9 && top <= underside(z) + t,
            "wall top {top} at z = {z}, deck underside {}",
            underside(z)
        );
    }
}

/// Every hull a geometry is made of, looking through unions.
fn hulls(geometry: &Geometry) -> Vec<&[[f64; 3]]> {
    match &geometry.shape {
        Shape::Hull { points } => vec![points.as_slice()],
        Shape::Union { solids } => solids.iter().flat_map(hulls).collect(),
        other => panic!("not a hull or a union of hulls: {other:?}"),
    }
}

/// The face a convex hull puts on the plane `axis == value`, as a
/// counter-clockwise polygon in the other two coordinates, with the way it
/// faces. `None` when the hull only crosses or misses that plane.
fn face_on(points: &[[f64; 3]], axis: usize, value: f64) -> Option<(bool, Vec<[f64; 2]>)> {
    let lo = points.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
    let hi = points
        .iter()
        .map(|p| p[axis])
        .fold(f64::NEG_INFINITY, f64::max);
    let positive = if (hi - value).abs() < 1e-9 {
        true
    } else if (lo - value).abs() < 1e-9 {
        false
    } else {
        return None;
    };
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut flat: Vec<[f64; 2]> = points
        .iter()
        .filter(|p| (p[axis] - value).abs() < 1e-9)
        .map(|p| [p[u], p[v]])
        .collect();
    flat.sort_by(|a, b| a.partial_cmp(b).expect("finite points"));
    flat.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    if flat.len() < 3 {
        return None;
    }
    // Andrew's monotone chain.
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut ring: Vec<[f64; 2]> = Vec::new();
    for pass in [flat.clone(), flat.into_iter().rev().collect()] {
        let start = ring.len();
        for p in pass {
            while ring.len() >= start + 2
                && cross(ring[ring.len() - 2], ring[ring.len() - 1], p) <= 0.0
            {
                ring.pop();
            }
            ring.push(p);
        }
        ring.pop();
    }
    Some((positive, ring))
}

fn polygon_area(ring: &[[f64; 2]]) -> f64 {
    (0..ring.len())
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        * 0.5
}

/// Area two convex counter-clockwise polygons share (Sutherland-Hodgman).
fn overlap_area(subject: &[[f64; 2]], clip: &[[f64; 2]]) -> f64 {
    let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let mut out = subject.to_vec();
    for i in 0..clip.len() {
        let (edge_start, edge_end) = (clip[i], clip[(i + 1) % clip.len()]);
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (from, to) = (input[j], input[(j + 1) % input.len()]);
            let (from_side, to_side) = (
                side(edge_start, edge_end, from),
                side(edge_start, edge_end, to),
            );
            if from_side >= 0.0 {
                out.push(from);
            }
            if (from_side >= 0.0) != (to_side >= 0.0) {
                let along = from_side / (from_side - to_side);
                out.push([
                    from[0] + (to[0] - from[0]) * along,
                    from[1] + (to[1] - from[1]) * along,
                ]);
            }
        }
        if out.len() < 3 {
            return 0.0;
        }
    }
    polygon_area(&out)
}

/// Area over which `walls` and `deck` put faces on one wall plane facing the
/// same way: the clash `examples/showcase/tests/coincident.rs` looks for,
/// measured on the recipe's hull points instead of a meshed solid.
fn same_facing_overlap(walls: &Element, deck: &Element, [w, d]: [f64; 2]) -> f64 {
    let mut area = 0.0;
    for (axis, value) in [(0, 0.0), (0, w), (2, 0.0), (2, d)] {
        for wall in hulls(&walls.geometry) {
            let Some((wall_faces, wall_face)) = face_on(wall, axis, value) else {
                continue;
            };
            for slab in hulls(&deck.geometry) {
                if let Some((slab_faces, slab_face)) = face_on(slab, axis, value)
                    && slab_faces == wall_faces
                {
                    area += overlap_area(&wall_face, &slab_face);
                }
            }
        }
    }
    area
}

#[test]
fn walls_under_a_deck_with_no_overhang_do_not_share_its_faces() {
    // Without an overhang the deck's rake and eave faces lie on the wall
    // lines. A wall sunk into the deck would put a face over the same band,
    // facing the same way, in another material; it must stop at the
    // underside, where the two faces touch back to back.
    let (w, d, h) = (8.0, 6.0, 2.0);
    let roofs = [
        (
            RoofStyle::Gable {
                ridge_along_x: true,
            },
            "slopes",
            "gable_walls",
        ),
        (
            RoofStyle::Gable {
                ridge_along_x: false,
            },
            "slopes",
            "gable_walls",
        ),
        (RoofStyle::Shed, "shed_deck", "shed_walls"),
    ];
    for (style, deck, walls) in roofs {
        let part = Roof::new("r", style, [w, d], h)
            .overhang(0.0)
            .build()
            .expect("a roof with no overhang builds");
        let area = same_facing_overlap(element(&part, walls), element(&part, deck), [w, d]);
        assert!(
            area < 1e-9,
            "{style:?}: {walls} and {deck} share {area} m^2 of face"
        );
    }
}

#[test]
fn the_overlap_check_sees_a_shared_face() {
    // Two boxes on one plane, facing the same way, half over each other.
    let a = Element::new(
        "a",
        Geometry::hull(box_points([0.0, 0.0, 0.0], [2.0, 1.0, 1.0])),
        "x",
    );
    let b = Element::new(
        "b",
        Geometry::hull(box_points([0.0, 0.5, 0.0], [1.0, 2.0, 1.0])),
        "y",
    );
    let area = same_facing_overlap(&a, &b, [2.0, 2.0]);
    // x = 0: 0.5 by 1; z = 0: 1 by 0.5.
    assert!((area - 1.0).abs() < 1e-9, "overlap {area}");
}

fn box_points(lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
    (0..8)
        .map(|i| {
            [
                if i & 1 == 0 { lo[0] } else { hi[0] },
                if i & 2 == 0 { lo[1] } else { hi[1] },
                if i & 4 == 0 { lo[2] } else { hi[2] },
            ]
        })
        .collect()
}

fn mansard(inset: f64, ratio: f64, size: [f64; 2]) -> Result<Part, ValidationError> {
    Roof::new(
        "m",
        RoofStyle::Mansard {
            curb_inset: inset,
            curb_height_ratio: ratio,
        },
        size,
        2.4,
    )
    .build()
}

#[test]
fn mansard_refuses_a_break_it_cannot_build() {
    let deep = mansard(3.5, 0.7, [8.5, 6.5]).expect_err("inset past the middle");
    assert_eq!(deep.path, "parts[m].style.curb_inset");
    let flat = mansard(0.9, 1.0, [8.5, 6.5]).expect_err("break at the ridge");
    assert_eq!(flat.path, "parts[m].style.curb_height_ratio");
    let negative = mansard(-0.2, 0.7, [8.5, 6.5]).expect_err("negative inset");
    assert_eq!(negative.path, "parts[m].style.curb_inset");
    // Values the old clamps would have moved are kept as given.
    let shallow = mansard(0.1, 0.3, [8.5, 6.5]).expect("a low, wide curb is a sound solid");
    let curb = hull_points(element(&shallow, "mansard_curb"));
    let break_height = curb.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (break_height - 2.4 * 0.3).abs() < 1e-9,
        "break at {break_height}"
    );
}

#[test]
fn mansard_ridge_runs_along_the_longer_side() {
    for (size, ridge_axis) in [([8.5, 6.5], 0), ([6.5, 8.5], 2)] {
        let part = mansard(0.9, 0.72, size).expect("mansard builds");
        let cap = hull_points(element(&part, "mansard_cap"));
        let top = cap.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        let ridge: Vec<&[f64; 3]> = cap.iter().filter(|p| (p[1] - top).abs() < 1e-9).collect();
        assert_eq!(ridge.len(), 2, "{size:?}: a ridge has two ends");
        let across = 2 - ridge_axis;
        assert!(
            (ridge[0][ridge_axis] - ridge[1][ridge_axis]).abs() > 0.5,
            "{size:?}: ridge must run along axis {ridge_axis}"
        );
        assert!((ridge[0][across] - ridge[1][across]).abs() < 1e-9);
    }
}
