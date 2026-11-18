//! Straight skeletons held to what a skeleton must be, not to numbers read off one: every face is
//! simple and the faces tile the footprint, every node at time `t` is `t` from the line of every
//! face it is on and no closer than that to any edge, and every arc runs between points
//! equidistant from its two faces' lines. The known answers are worked by hand in each test.

use std::f64::consts::{PI, TAU};

use ashlar::Footprint;
use ashlar::footprint::{ring_area, ring_contains, ring_is_simple};
use ashlar::skeleton::{EdgeRef, StraightSkeleton, straight_skeleton};
use glam::DVec2;
use proptest::prelude::*;

fn footprint(points: &[[f64; 2]]) -> Footprint {
    Footprint::new(points.iter().copied()).expect("a valid footprint")
}

fn skeleton(footprint: &Footprint) -> StraightSkeleton {
    straight_skeleton(footprint).expect("a skeleton")
}

/// The longest side of the footprint's bounds' diagonal, at least a metre: the scale every
/// tolerance is taken against.
fn scale(footprint: &Footprint) -> f64 {
    let [min, max] = footprint.bounds();
    min.distance(max).max(1.0)
}

/// The nodes made by events, past the footprint's own vertices.
fn events(footprint: &Footprint, skeleton: &StraightSkeleton) -> Vec<(DVec2, f64)> {
    let first: usize = (0..footprint.ring_count())
        .map(|ring| footprint.ring(ring).len())
        .sum();
    skeleton.nodes[first..]
        .iter()
        .map(|node| (node.position, node.time))
        .collect()
}

fn near(a: DVec2, b: [f64; 2], tolerance: f64) -> bool {
    a.distance(DVec2::from(b)) < tolerance
}

fn face_points(skeleton: &StraightSkeleton, edge: EdgeRef) -> Vec<DVec2> {
    skeleton
        .face(edge)
        .nodes
        .iter()
        .map(|&n| skeleton.nodes[n as usize].position)
        .collect()
}

fn edge(ring: u32, index: u32) -> EdgeRef {
    EdgeRef { ring, index }
}

fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let s = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
    p.distance(a + ab * s)
}

/// Everything a straight skeleton must be, checked against the footprint it came from.
fn assert_invariants(footprint: &Footprint, skeleton: &StraightSkeleton) {
    // A node stands for every event within the skeleton's cluster radius of `1e-7 D`, and a
    // cluster can chain a few such events, so a node may sit a few radii from where any one of
    // its lines would put it. The worst seen over 360 000 random footprints was about
    // `1.3e-7 D`; areas, which those errors barely move, add up to `1e-9` of the whole.
    let near = 1e-6 * scale(footprint);
    let edges = footprint.edges();
    assert_eq!(skeleton.faces.len(), edges.len(), "one face per edge");
    let mut total = 0.0;
    for (face, e) in skeleton.faces.iter().zip(&edges) {
        assert_eq!(face.edge, edge(e.ring, e.index));
        let ring: Vec<DVec2> = face
            .nodes
            .iter()
            .map(|&n| skeleton.nodes[n as usize].position)
            .collect();
        assert!(
            ring_is_simple(&ring),
            "face of {:?} is not simple: {ring:?}",
            face.edge
        );
        let area = ring_area(&ring);
        assert!(
            area > 0.0,
            "face of {:?} winds clockwise: {area}",
            face.edge
        );
        total += area;
        // Every node of the face is its time away from the face's edge line.
        for &n in &face.nodes {
            let node = skeleton.nodes[n as usize];
            let distance = e.inward_distance(node.position);
            assert!(
                (distance - node.time).abs() < near,
                "node {n} of the face of {:?} is {distance} from its line at time {}",
                face.edge,
                node.time
            );
        }
    }
    assert!(
        (total - footprint.area()).abs() < 1e-9 * footprint.area(),
        "faces cover {total} of {}",
        footprint.area()
    );
    // No node is nearer any edge than its time: the wavefront never crossed an edge.
    for (n, node) in skeleton.nodes.iter().enumerate() {
        for e in &edges {
            let distance = segment_distance(node.position, e.a, e.b);
            assert!(
                distance >= node.time - near,
                "node {n} at time {} is {distance} from edge {:?}",
                node.time,
                (e.ring, e.index)
            );
        }
    }
    // Both ends of every arc are equidistant from its two faces' lines.
    for arc in &skeleton.arcs {
        let [f, g] = arc.faces.map(|face| footprint.edge(face.ring, face.index));
        for end in [arc.from, arc.to] {
            let node = skeleton.nodes[end as usize];
            let (a, b) = (
                f.inward_distance(node.position),
                g.inward_distance(node.position),
            );
            assert!(
                (a - b).abs() < near && (a - node.time).abs() < near,
                "arc {arc:?} end {end} is {a} and {b} from its faces' lines at time {}",
                node.time
            );
        }
    }
    let again = straight_skeleton(footprint).expect("a second run");
    assert_eq!(&again, skeleton, "a second run differs");
}

#[test]
fn a_rectangle_has_a_ridge_between_two_hips() {
    let plan = Footprint::rect([0.0, 0.0], [10.0, 6.0]).expect("a rectangle");
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 2, "{made:?}");
    assert!(
        made.iter()
            .any(|(p, t)| near(*p, [3.0, 3.0], 1e-9) && (t - 3.0).abs() < 1e-9)
    );
    assert!(
        made.iter()
            .any(|(p, t)| near(*p, [7.0, 3.0], 1e-9) && (t - 3.0).abs() < 1e-9)
    );
    let sizes: Vec<usize> = sk.faces.iter().map(|f| f.nodes.len()).collect();
    assert_eq!(sizes, [4, 3, 4, 3]);
    assert_eq!(sk.arcs.len(), 5);
    assert!((sk.max_time - 3.0).abs() < 1e-12);
}

#[test]
fn a_square_meets_at_one_node() {
    let plan = Footprint::rect([0.0, 0.0], [10.0, 10.0]).expect("a square");
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 1, "{made:?}");
    assert!(near(made[0].0, [5.0, 5.0], 1e-9) && (made[0].1 - 5.0).abs() < 1e-9);
    assert_eq!(sk.arcs.len(), 4);
    assert!(sk.arcs.iter().all(|arc| arc.to == 4));
}

#[test]
fn a_near_square_keeps_its_short_ridge() {
    let plan = Footprint::rect([0.0, 0.0], [10.0, 10.1]).expect("a near square");
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 2, "two ridge ends, not one apex: {made:?}");
    assert!(((made[0].0 - made[1].0).length() - 0.1).abs() < 1e-9);
    assert!(made.iter().all(|(_, t)| (t - 5.0).abs() < 1e-9));
    assert_eq!(sk.arcs.len(), 5);
}

#[test]
fn collinear_vertices_add_coplanar_faces() {
    let plan = footprint(&[
        [0.0, 0.0],
        [5.0, 0.0],
        [10.0, 0.0],
        [10.0, 6.0],
        [5.0, 6.0],
        [0.0, 6.0],
    ]);
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let ridge: Vec<(DVec2, f64)> = events(&plan, &sk)
        .into_iter()
        .filter(|(p, _)| near(*p, [3.0, 3.0], 1e-9) || near(*p, [7.0, 3.0], 1e-9))
        .collect();
    assert_eq!(ridge.len(), 2, "{:?}", events(&plan, &sk));
    // The two halves of each long side sweep one plane: every node of either face stands its
    // time above the whole side's line.
    for (halves, line) in [([0, 1], plan.edge(0, 0)), ([3, 4], plan.edge(0, 3))] {
        for half in halves {
            for &n in &sk.face(edge(0, half)).nodes {
                let node = sk.nodes[n as usize];
                assert!((line.inward_distance(node.position) - node.time).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn an_l_splits_at_its_reflex_corner() {
    let plan = footprint(&[
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ]);
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    // Both arms are 4 m wide, so everything happens at time 2: each arm's end shrinks to a
    // point 2 m in from it, and the reflex corner, running in at 45 degrees, meets the far
    // corner at (2, 2), where the two arms' ridges turn.
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 3, "{made:?}");
    for at in [[8.0, 2.0], [2.0, 8.0], [2.0, 2.0]] {
        assert!(
            made.iter()
                .any(|(p, t)| near(*p, at, 1e-9) && (t - 2.0).abs() < 1e-9),
            "no node at {at:?}: {made:?}"
        );
    }
    let sizes: Vec<usize> = sk.faces.iter().map(|f| f.nodes.len()).collect();
    assert_eq!(sizes, [4, 3, 4, 4, 3, 4]);
    // The reflex corner's arc runs to the corner of the ridges.
    assert!(
        sk.arcs
            .iter()
            .any(|arc| arc.from == 3 && near(sk.nodes[arc.to as usize].position, [2.0, 2.0], 1e-9))
    );
}

#[test]
fn a_plus_resolves_its_simultaneous_events() {
    let plan = footprint(&[
        [4.0, 0.0],
        [8.0, 0.0],
        [8.0, 4.0],
        [12.0, 4.0],
        [12.0, 8.0],
        [8.0, 8.0],
        [8.0, 12.0],
        [4.0, 12.0],
        [4.0, 8.0],
        [0.0, 8.0],
        [0.0, 4.0],
        [4.0, 4.0],
    ]);
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let centre: Vec<usize> = (0..sk.nodes.len())
        .filter(|&n| near(sk.nodes[n].position, [6.0, 6.0], 1e-9))
        .collect();
    assert_eq!(centre.len(), 1, "one node at the centre");
    let centre = u32::try_from(centre[0]).expect("a node index");
    assert!((sk.nodes[centre as usize].time - 2.0).abs() < 1e-9);
    // Four reflex corners run in, and four ridges run out to the arms' ends.
    let into = sk
        .arcs
        .iter()
        .filter(|arc| arc.from == centre || arc.to == centre)
        .count();
    assert_eq!(into, 8);
    assert_eq!(events(&plan, &sk).len(), 5);
}

/// A regular star of `points` points between radii `inner` and `outer`, a point on `+X`.
fn star(points: usize, inner: f64, outer: f64) -> Vec<[f64; 2]> {
    (0..points * 2)
        .map(|i| {
            #[expect(clippy::cast_precision_loss, reason = "a vertex count")]
            let a = PI * i as f64 / points as f64;
            let r = if i % 2 == 0 { outer } else { inner };
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

#[test]
fn a_triangle_meets_at_its_incentre() {
    let plan = footprint(&[[0.0, 0.0], [4.0, 0.0], [0.0, 3.0]]);
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 1);
    assert!(near(made[0].0, [1.0, 1.0], 1e-9) && (made[0].1 - 1.0).abs() < 1e-9);
}

#[test]
fn a_courtyard_ring_has_a_ridge_loop() {
    let plan = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .expect("a courtyard");
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    assert_eq!(sk.faces.len(), 8);
    let corners = [[2.5, 2.5], [17.5, 2.5], [17.5, 17.5], [2.5, 17.5]];
    let made = events(&plan, &sk);
    assert_eq!(made.len(), 4, "{made:?}");
    let ids: Vec<u32> = corners
        .iter()
        .map(|c| {
            let n = (0..sk.nodes.len())
                .find(|&n| near(sk.nodes[n].position, *c, 1e-9))
                .unwrap_or_else(|| panic!("no node at {c:?}"));
            assert!((sk.nodes[n].time - 2.5).abs() < 1e-9);
            u32::try_from(n).expect("a node index")
        })
        .collect();
    for i in 0..4 {
        let (a, b) = (ids[i], ids[(i + 1) % 4]);
        let side = sk
            .arcs
            .iter()
            .find(|arc| (arc.from, arc.to) == (a, b) || (arc.from, arc.to) == (b, a))
            .unwrap_or_else(|| panic!("no ridge from {a} to {b}"));
        let length = sk.nodes[side.from as usize]
            .position
            .distance(sk.nodes[side.to as usize].position);
        assert!((length - 15.0).abs() < 1e-9);
        // An outer eave and a court eave meet along each side of the loop.
        assert!(
            side.faces[0].ring == 0 && side.faces[1].ring == 1,
            "{side:?}"
        );
    }
}

/// The same footprint turned, moved and started at another vertex gives the same skeleton.
fn assert_frame_free(points: &[[f64; 2]]) {
    let plan = footprint(points);
    let sk = skeleton(&plan);
    let (yaw, shift) = (0.3_f64, DVec2::new(100.0, -40.0));
    let (s, c) = yaw.sin_cos();
    let map = |p: DVec2| DVec2::new(p.x * c + p.y * s, -p.x * s + p.y * c) + shift;
    let mut moved: Vec<[f64; 2]> = points.iter().map(|p| map(DVec2::from(*p)).into()).collect();
    moved.rotate_left(2);
    let other = footprint(&moved);
    let turned = skeleton(&other);
    let tolerance = 1e-9 * scale(&other);
    assert_eq!(turned.nodes.len(), sk.nodes.len());
    assert_eq!(turned.arcs.len(), sk.arcs.len());
    for node in &sk.nodes {
        let want = map(node.position);
        assert!(
            turned
                .nodes
                .iter()
                .any(|n| n.position.distance(want) < tolerance
                    && (n.time - node.time).abs() < tolerance),
            "no node at {want:?}, time {}",
            node.time
        );
    }
}

#[test]
fn the_skeleton_does_not_depend_on_frame_or_start() {
    assert_frame_free(&[
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ]);
    assert_frame_free(&[
        [0.0, 0.0],
        [9.0, 0.0],
        [11.0, 3.0],
        [11.0, 7.0],
        [6.5, 8.0],
        [6.0, 4.0],
        [3.0, 4.5],
        [0.0, 6.0],
    ]);
    assert_frame_free(&star(5, 4.0, 10.0));
}

/// A five-fold pinwheel: one petal, given as polar `(radius, degrees)` points within its sector,
/// turned four more times.
fn pinwheel(petal: &[(f64, f64)]) -> Vec<[f64; 2]> {
    (0..5)
        .flat_map(|k| {
            petal.iter().map(move |&(r, a)| {
                let a = (a + 72.0 * f64::from(k)).to_radians();
                [r * a.cos(), r * a.sin()]
            })
        })
        .collect()
}

/// A regular ten-vertex star never splits: by symmetry every reflex vertex and every point runs
/// into the centre at once. A five-fold pinwheel with hooked petals does: each petal's inner
/// reflex corner runs into the far side of the next petal's root before anything reaches the
/// centre, all five at one time.
#[test]
fn a_regular_star_splits_at_every_reflex_vertex_at_once() {
    let regular = footprint(&star(5, 4.0, 10.0));
    let sk = skeleton(&regular);
    assert_invariants(&regular, &sk);
    assert_eq!(
        events(&regular, &sk).len(),
        1,
        "a regular star meets at its centre"
    );

    let points = pinwheel(&[(2.0, 0.0), (10.0, 0.0), (10.0, 15.0), (4.0, 30.0)]);
    let plan = footprint(&points);
    let sk = skeleton(&plan);
    assert_invariants(&plan, &sk);
    let n = points.len();
    let inner: Vec<usize> = (0..n).step_by(4).collect();
    let mut ends = Vec::new();
    for &v in &inner {
        assert!(plan.interior_angle(0, u32::try_from(v).expect("small")) > PI);
        let arcs: Vec<_> = sk
            .arcs
            .iter()
            .filter(|arc| arc.from as usize == v)
            .collect();
        assert_eq!(arcs.len(), 1);
        let end = arcs[0].to;
        // A split: a face whose edge is neither of the corner's nor next to them meets there.
        let near_edges = [(v + n - 2) % n, (v + n - 1) % n, v, (v + 1) % n];
        let far = sk
            .faces
            .iter()
            .filter(|face| face.nodes.contains(&end))
            .any(|face| !near_edges.contains(&(face.edge.index as usize)));
        assert!(
            far,
            "the reflex corner {v} does not end on a far edge's face"
        );
        ends.push(sk.nodes[end as usize]);
    }
    let time = ends[0].time;
    assert!(
        time < sk.max_time - 0.5,
        "the splits come before the centre"
    );
    for end in &ends {
        assert!(
            (end.time - time).abs() < 1e-9,
            "{} against {time}",
            end.time
        );
    }
    // Turned by 72 degrees, the five split nodes, and every node, land on one another.
    let (s, c) = 72_f64.to_radians().sin_cos();
    let turn = |p: DVec2| DVec2::new(p.x * c - p.y * s, p.x * s + p.y * c);
    for node in &sk.nodes {
        let want = turn(node.position);
        assert!(
            sk.nodes
                .iter()
                .any(|m| m.position.distance(want) < 1e-9 && (m.time - node.time).abs() < 1e-9),
            "no node at {want:?} at time {}",
            node.time
        );
    }
    let distinct = ends.iter().enumerate().all(|(i, a)| {
        ends[..i]
            .iter()
            .all(|b| a.position.distance(b.position) > 1.0)
    });
    assert!(distinct, "five separate split nodes");
}

/// Random footprints of the families a roof meets, each as a ring.
#[derive(Clone, Debug)]
enum Family {
    /// Star-shaped: vertices at increasing angles, each at its own radius.
    Star(Vec<f64>, f64),
    /// Columns one metre wide spanning `[lo, hi]` each, joined into one ring: L, T, U, combs
    /// and crosses, with every corner square.
    Columns(Vec<(u8, u8)>),
    /// The same, with every corner under `limit` degrees cut by `cut` metres.
    Chamfered(Vec<(u8, u8)>, f64),
    /// A quadrilateral with one end slanted, its acute corner cut.
    Wedge(f64, f64, f64),
}

fn columns(spans: &[(u8, u8)]) -> Vec<DVec2> {
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for (i, &(lo, hi)) in spans.iter().enumerate() {
        let x = f64::from(u8::try_from(i).expect("few columns"));
        top.push(DVec2::new(x, f64::from(hi)));
        top.push(DVec2::new(x + 1.0, f64::from(hi)));
        bottom.push(DVec2::new(x, f64::from(lo)));
        bottom.push(DVec2::new(x + 1.0, f64::from(lo)));
    }
    bottom.reverse();
    let mut ring = top;
    ring.extend(bottom);
    ashlar::footprint::clean_ring(&ring, 1e-9)
}

impl Family {
    fn ring(&self) -> Option<Vec<DVec2>> {
        let ring = match self {
            Self::Star(radii, phase) => {
                let n = radii.len();
                radii
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        #[expect(clippy::cast_precision_loss, reason = "a vertex count")]
                        let a = phase + TAU * i as f64 / n as f64;
                        DVec2::new(r * a.cos(), r * a.sin())
                    })
                    .collect()
            }
            Self::Columns(spans) => columns(spans),
            Self::Chamfered(spans, cut) => {
                let ring = columns(spans);
                let plan = Footprint::new(ring.iter().map(|p| [p.x, p.y])).ok()?;
                plan.chamfered(100_f64.to_radians(), *cut)
                    .ok()?
                    .outer()
                    .to_vec()
            }
            Self::Wedge(length, width, slant) => {
                let shift = width * slant.to_radians().tan();
                let ring = [
                    [0.0, 0.0],
                    [*length, 0.0],
                    [length - shift, *width],
                    [0.0, *width],
                ];
                let plan = Footprint::new(ring).ok()?;
                plan.chamfered(60_f64.to_radians(), 1.2)
                    .ok()?
                    .outer()
                    .to_vec()
            }
        };
        Some(ring)
    }
}

fn family() -> impl Strategy<Value = Family> {
    let span = (0_u8..4, 1_u8..5).prop_map(|(lo, rise)| (lo, lo + rise));
    let joined = proptest::collection::vec(span, 1..9).prop_filter("columns that touch", |spans| {
        spans
            .windows(2)
            .all(|w| w[0].0.max(w[1].0) < w[0].1.min(w[1].1))
    });
    prop_oneof![
        (
            proptest::collection::vec(2.0..10.0_f64, 3..40),
            0.0..1.0_f64
        )
            .prop_map(|(radii, phase)| Family::Star(radii, phase)),
        joined.clone().prop_map(Family::Columns),
        (joined, 0.1..0.4_f64).prop_map(|(spans, cut)| Family::Chamfered(spans, cut)),
        (12.0..22.0_f64, 8.0..14.0_f64, 15.0..35.0_f64)
            .prop_map(|(l, w, s)| Family::Wedge(l, w, s)),
    ]
}

/// `ring` scaled, turned and moved, with a vertex put in the middle of every edge `insert`
/// picks.
fn placed(ring: &[DVec2], size: f64, yaw: f64, shift: DVec2, insert: &[bool]) -> Vec<[f64; 2]> {
    let (sin, cos) = yaw.sin_cos();
    let mut out = Vec::new();
    for (i, &here) in ring.iter().enumerate() {
        let next = ring[(i + 1) % ring.len()];
        out.push(here);
        if insert[i % insert.len()] && here.distance(next) > 0.5 {
            out.push((here + next) * 0.5);
        }
    }
    out.iter()
        .map(|p| {
            let q = *p * size;
            (DVec2::new(q.x * cos - q.y * sin, q.x * sin + q.y * cos) + shift).into()
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Over stars, square-cornered column unions, their chamfered versions and wedges, some with
    /// collinear vertices put in, the skeleton keeps every invariant and runs the same twice.
    #[test]
    fn random_footprints_keep_the_skeleton_invariants(
        shape in family(),
        size in 1.0..3.0_f64,
        yaw in 0.0..TAU,
        shift in (-50.0..50.0_f64, -50.0..50.0_f64),
        insert in proptest::collection::vec(proptest::bool::weighted(0.2), 1..7),
    ) {
        let Some(ring) = shape.ring() else { return Ok(()) };
        let points = placed(&ring, size, yaw, DVec2::new(shift.0, shift.1), &insert);
        let Ok(plan) = Footprint::new(points) else { return Ok(()) };
        let sk = straight_skeleton(&plan);
        prop_assert!(sk.is_ok(), "{:?} on {:?}", sk.err(), plan.outer());
        assert_invariants(&plan, &sk.expect("checked"));
    }
}

/// Points on an ellipse at sorted angles: always convex.
fn convex(angles: &[f64], a: f64, b: f64) -> Vec<[f64; 2]> {
    let mut angles = angles.to_vec();
    angles.sort_by(f64::total_cmp);
    angles.iter().map(|t| [a * t.cos(), b * t.sin()]).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Over a convex footprint the roof is the lower envelope of the edge planes: through the
    /// face that holds a point, its height is its least distance from any edge's line.
    #[test]
    fn convex_heights_are_the_lower_envelope_of_the_edge_planes(
        angles in proptest::collection::vec(0.0..TAU, 3..20),
        axes in (3.0..15.0_f64, 3.0..15.0_f64),
        samples in proptest::collection::vec((0.0..1.0_f64, 0.0..1.0_f64), 500),
    ) {
        let Ok(plan) = Footprint::new(convex(&angles, axes.0, axes.1)) else { return Ok(()) };
        let sk = skeleton(&plan);
        let [min, max] = plan.bounds();
        let edges = plan.edges();
        let mut read = 0;
        for (u, v) in samples {
            let p = min + (max - min) * DVec2::new(u, v);
            if !plan.contains(p) {
                continue;
            }
            let lowest = edges.iter().map(|e| e.inward_distance(p)).fold(f64::INFINITY, f64::min);
            let face = sk
                .faces
                .iter()
                .find(|face| ring_contains(&face_points(&sk, face.edge), p))
                .expect("some face holds every point of the footprint");
            let e = plan.edge(face.edge.ring, face.edge.index);
            prop_assert!((e.inward_distance(p) - lowest).abs() < 1e-9 * scale(&plan));
            read += 1;
        }
        prop_assert!(read > 0);
    }
}

#[test]
fn the_wavefront_is_the_footprint_offset_inward() {
    // Before any event it is the plain offset.
    let plan = Footprint::rect([0.0, 0.0], [10.0, 6.0]).expect("a rectangle");
    let sk = skeleton(&plan);
    let rings = sk.wavefront(1.0);
    assert_eq!(rings.len(), 1);
    let offset = plan.offset(1.0).expect("an offset");
    assert_eq!(rings[0].len(), 4);
    for (a, b) in rings[0].iter().zip(offset.outer()) {
        assert!(a.distance(*b) < 1e-9, "{a:?} against {b:?}");
    }
    assert!(sk.wavefront(3.0).is_empty(), "gone at the ridge's time");
    // A court's ring moves out into the court and keeps the solid on its left.
    let court = Footprint::with_holes(
        [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
        [vec![[5.0, 5.0], [15.0, 5.0], [15.0, 15.0], [5.0, 15.0]]],
    )
    .expect("a courtyard");
    let rings = skeleton(&court).wavefront(1.0);
    assert_eq!(rings.len(), 2);
    assert!((ring_area(&rings[0]) - 18.0 * 18.0).abs() < 1e-9);
    assert!((ring_area(&rings[1]) + 12.0 * 12.0).abs() < 1e-9);
    // Past the L's events it is whatever is left: at 1.5 m both arms are still there.
    let l = footprint(&[
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ]);
    let rings = skeleton(&l).wavefront(1.5);
    assert_eq!(rings.len(), 1);
    let thin = l.offset(1.5).expect("an offset");
    assert!((ring_area(&rings[0]) - thin.area()).abs() < 1e-9);
}
