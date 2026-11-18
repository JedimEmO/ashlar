//! Ivy grown over hand-built hosts: a wall with a window, a wall under an
//! overhang, a wall with ledges and a plinth, a column and a box corner.
//! Every host is outward-wound triangles, as a meshed building's exterior is.

use std::f64::consts::TAU;
use std::time::Instant;

use ashlar::glam::DVec3;
use ashlar::prop::Prop;
use ashlar::{CookedBuilding, Pose, VertexData};
use ashlar_organic::ivy::{IvyStems, grow_stems};
use ashlar_organic::ivy::{LEAF_CLEARANCE, MAX_LEAF_WIND, STEM_GAP};
use ashlar_organic::{IvyHost, IvySpec, KeepOut, grow_ivy};

type Tri = [DVec3; 3];

/// The rectangle `corner`, `corner + a`, `corner + a + b`, `corner + b`, wound
/// to face `outward`.
fn rect(out: &mut Vec<Tri>, corner: [f64; 3], a: [f64; 3], b: [f64; 3], outward: DVec3) {
    let (c, mut a, mut b) = (
        DVec3::from_array(corner),
        DVec3::from_array(a),
        DVec3::from_array(b),
    );
    if a.cross(b).dot(outward) < 0.0 {
        std::mem::swap(&mut a, &mut b);
    }
    out.push([c, c + a, c + a + b]);
    out.push([c, c + a + b, c + b]);
}

/// An axis-aligned box's six faces, outward.
fn cuboid(out: &mut Vec<Tri>, lo: [f64; 3], hi: [f64; 3]) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let (w, h, d) = (x1 - x0, y1 - y0, z1 - z0);
    rect(
        out,
        [x0, y0, z0],
        [w, 0.0, 0.0],
        [0.0, h, 0.0],
        DVec3::NEG_Z,
    );
    rect(out, [x0, y0, z1], [w, 0.0, 0.0], [0.0, h, 0.0], DVec3::Z);
    rect(
        out,
        [x0, y0, z0],
        [0.0, h, 0.0],
        [0.0, 0.0, d],
        DVec3::NEG_X,
    );
    rect(out, [x1, y0, z0], [0.0, h, 0.0], [0.0, 0.0, d], DVec3::X);
    rect(
        out,
        [x0, y0, z0],
        [w, 0.0, 0.0],
        [0.0, 0.0, d],
        DVec3::NEG_Y,
    );
    rect(out, [x0, y1, z0], [w, 0.0, 0.0], [0.0, 0.0, d], DVec3::Y);
}

/// The window's keep-out: the hole grown 0.15 m, 0.6 m either side of the face.
fn window_keep_out() -> KeepOut {
    KeepOut {
        pose: Pose::at([3.0, 2.2, 0.0]),
        half_extents: DVec3::new(0.5 + 0.15, 0.7 + 0.15, 0.6),
    }
}

/// A wall 6 m wide, 6 m tall and 0.5 m thick, its front at z = 0 facing -Z,
/// with a 1.0 x 1.4 m window hole through it at x 2.5..3.5, y 1.5..2.9.
fn wall() -> IvyHost {
    let mut t = Vec::new();
    for z in [0.0, 0.5] {
        let face = if z == 0.0 { DVec3::NEG_Z } else { DVec3::Z };
        rect(
            &mut t,
            [0.0, 0.0, z],
            [6.0, 0.0, 0.0],
            [0.0, 1.5, 0.0],
            face,
        );
        rect(
            &mut t,
            [0.0, 2.9, z],
            [6.0, 0.0, 0.0],
            [0.0, 3.1, 0.0],
            face,
        );
        rect(
            &mut t,
            [0.0, 1.5, z],
            [2.5, 0.0, 0.0],
            [0.0, 1.4, 0.0],
            face,
        );
        rect(
            &mut t,
            [3.5, 1.5, z],
            [2.5, 0.0, 0.0],
            [0.0, 1.4, 0.0],
            face,
        );
    }
    rect(
        &mut t,
        [0.0, 0.0, 0.0],
        [0.0, 6.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_X,
    );
    rect(
        &mut t,
        [6.0, 0.0, 0.0],
        [0.0, 6.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::X,
    );
    rect(
        &mut t,
        [0.0, 0.0, 0.0],
        [6.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_Y,
    );
    rect(
        &mut t,
        [0.0, 6.0, 0.0],
        [6.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::Y,
    );
    // The hole's reveals face into it.
    rect(
        &mut t,
        [2.5, 1.5, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::Y,
    );
    rect(
        &mut t,
        [2.5, 2.9, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_Y,
    );
    rect(
        &mut t,
        [2.5, 1.5, 0.0],
        [0.0, 1.4, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::X,
    );
    rect(
        &mut t,
        [3.5, 1.5, 0.0],
        [0.0, 1.4, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_X,
    );
    IvyHost::new(t, vec![window_keep_out()])
}

/// The wall without its hole, and optionally a slab 6 x 0.2 x 0.8 m at
/// y 3.0..3.2 standing out of its front.
fn plain_wall(overhang: bool) -> IvyHost {
    let mut t = Vec::new();
    if overhang {
        rect(
            &mut t,
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [0.0, 3.0, 0.0],
            DVec3::NEG_Z,
        );
        rect(
            &mut t,
            [0.0, 3.2, 0.0],
            [6.0, 0.0, 0.0],
            [0.0, 2.8, 0.0],
            DVec3::NEG_Z,
        );
        rect(
            &mut t,
            [0.0, 3.0, -0.8],
            [6.0, 0.0, 0.0],
            [0.0, 0.0, 0.8],
            DVec3::NEG_Y,
        );
        rect(
            &mut t,
            [0.0, 3.2, -0.8],
            [6.0, 0.0, 0.0],
            [0.0, 0.0, 0.8],
            DVec3::Y,
        );
        rect(
            &mut t,
            [0.0, 3.0, -0.8],
            [6.0, 0.0, 0.0],
            [0.0, 0.2, 0.0],
            DVec3::NEG_Z,
        );
        rect(
            &mut t,
            [0.0, 3.0, -0.8],
            [0.0, 0.2, 0.0],
            [0.0, 0.0, 0.8],
            DVec3::NEG_X,
        );
        rect(
            &mut t,
            [6.0, 3.0, -0.8],
            [0.0, 0.2, 0.0],
            [0.0, 0.0, 0.8],
            DVec3::X,
        );
    } else {
        rect(
            &mut t,
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [0.0, 6.0, 0.0],
            DVec3::NEG_Z,
        );
    }
    rect(
        &mut t,
        [0.0, 0.0, 0.5],
        [6.0, 0.0, 0.0],
        [0.0, 6.0, 0.0],
        DVec3::Z,
    );
    rect(
        &mut t,
        [0.0, 0.0, 0.0],
        [0.0, 6.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_X,
    );
    rect(
        &mut t,
        [6.0, 0.0, 0.0],
        [0.0, 6.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::X,
    );
    rect(
        &mut t,
        [0.0, 0.0, 0.0],
        [6.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::NEG_Y,
    );
    rect(
        &mut t,
        [0.0, 6.0, 0.0],
        [6.0, 0.0, 0.0],
        [0.0, 0.0, 0.5],
        DVec3::Y,
    );
    IvyHost::new(t, Vec::new())
}

/// A prism along X from `x0` to `x1` over the convex section `section`, its
/// points `[z, y]`, every face outward.
fn prism(out: &mut Vec<Tri>, x0: f64, x1: f64, section: &[[f64; 2]]) {
    let point = |x: f64, [z, y]: [f64; 2]| DVec3::new(x, y, z);
    let count = section.len();
    for k in 0..count {
        let (a, b) = (point(0.0, section[k]), point(0.0, section[(k + 1) % count]));
        // Any other point of a convex section lies on the inner side.
        let other = point(0.0, section[(k + 2) % count]);
        let mut outward = DVec3::X.cross(b - a);
        if outward.dot(other - a) > 0.0 {
            outward = -outward;
        }
        rect(
            out,
            point(x0, section[k]).to_array(),
            (b - a).to_array(),
            [x1 - x0, 0.0, 0.0],
            outward,
        );
    }
    for (x, outward) in [(x0, DVec3::NEG_X), (x1, DVec3::X)] {
        for k in 1..count - 1 {
            let mut tri = [
                point(x, section[0]),
                point(x, section[k]),
                point(x, section[k + 1]),
            ];
            if (tri[1] - tri[0]).cross(tri[2] - tri[0]).dot(outward) < 0.0 {
                tri.swap(1, 2);
            }
            out.push(tri);
        }
    }
}

/// A prism along Y from `y0` to `y1` over the convex section `section`, its
/// points `[x, z]`, every face outward: [`prism`] turned upright.
fn prism_y(out: &mut Vec<Tri>, y0: f64, y1: f64, section: &[[f64; 2]]) {
    let mut along_x = Vec::new();
    prism(&mut along_x, y0, y1, section);
    // `prism` lays `(along, b, a)` as `(x, y, z)`; this one wants `(a, along, b)`,
    // a cyclic swap of the axes, which keeps every winding.
    out.extend(
        along_x
            .into_iter()
            .map(|tri| tri.map(|p| DVec3::new(p.z, p.x, p.y))),
    );
}

/// A wall 6 m wide and 6 m tall, its front at z = 0 facing -Z, standing on
/// a ramp that rises 0.25 m over the metre to it, with a battered plinth to
/// 1.2 m under a plinth course 0.35 m deep and a string course 0.2 m deep at
/// 2.6 m. A stem climbing it meets every kind of inner corner: a floor into
/// a wall, a slope into the underside that hangs over it, and a wall into
/// a ledge's underside and up from its top. Closed solids, so a ray from a
/// point outside them meets a front face first.
fn ledged_wall() -> IvyHost {
    let mut t = Vec::new();
    cuboid(&mut t, [0.0, 0.0, 0.0], [6.0, 6.0, 0.5]);
    prism(&mut t, 0.0, 6.0, &[[-1.0, 0.0], [0.0, 0.0], [0.0, 0.25]]);
    prism(&mut t, 0.0, 6.0, &[[-0.3, 0.0], [0.0, 0.0], [0.0, 1.2]]);
    cuboid(&mut t, [0.0, 1.2, -0.35], [6.0, 1.4, 0.0]);
    cuboid(&mut t, [0.0, 2.6, -0.2], [6.0, 2.8, 0.0]);
    IvyHost::new(t, Vec::new())
}

/// Hold every vertex of every level of `prop` clear of `host`: a stem
/// vertex 4 mm off it and a leaf `LEAF_CLEARANCE`, by the 26 lattice rays,
/// and none behind a face, where the first face several of those rays meet
/// is seen from inside.
fn assert_clear_of(name: &str, host: &IvyHost, prop: &Prop) {
    let mut lattice = Vec::new();
    for x in -1..=1_i32 {
        for y in -1..=1_i32 {
            for z in -1..=1_i32 {
                if (x, y, z) != (0, 0, 0) {
                    lattice.push(DVec3::new(f64::from(x), f64::from(y), f64::from(z)).normalize());
                }
            }
        }
    }
    let mut failures = Vec::new();
    let mut checked = 0_usize;
    for (level, piece, v) in vertices(prop) {
        let least = if piece == 0 {
            0.004
        } else {
            LEAF_CLEARANCE - 0.001
        };
        let clearance = host.clearance(v, 0.05);
        if clearance < least {
            failures.push(format!(
                "level {level} piece {piece} vertex {v:?} {clearance:.4} m off the host"
            ));
        }
        let behind = lattice
            .iter()
            .filter(|&&dir| {
                host.hit(v, dir, 10.0)
                    .is_some_and(|(_, n)| n.dot(dir) > 0.0)
            })
            .count();
        if behind >= 4 {
            failures.push(format!(
                "level {level} piece {piece} vertex {v:?} behind {behind} faces"
            ));
        }
        checked += 1;
    }
    let shown = &failures[..failures.len().min(8)];
    assert!(
        failures.is_empty(),
        "{name}: {} of {checked} vertices too near the host or in it, the first {shown:#?}",
        failures.len()
    );
}

/// A 32-sided prism of radius 0.4 m (to its corners), 5 m tall, on the origin.
fn column() -> IvyHost {
    let sides = 32;
    let ring = |k: usize, y: f64| {
        let a = TAU * f64::from(u32::try_from(k % sides).expect("few sides"))
            / f64::from(u32::try_from(sides).expect("few sides"));
        DVec3::new(0.4 * a.cos(), y, 0.4 * a.sin())
    };
    let mut t = Vec::new();
    for k in 0..sides {
        let (a0, a1) = (ring(k, 0.0), ring(k + 1, 0.0));
        let (b0, b1) = (ring(k, 5.0), ring(k + 1, 5.0));
        // Angle runs from +X toward +Z, so (a0, b0, b1) faces outward.
        t.push([a0, b0, b1]);
        t.push([a0, b1, a1]);
        t.push([DVec3::new(0.0, 5.0, 0.0), b1, b0]);
        t.push([DVec3::ZERO, a0, a1]);
    }
    IvyHost::new(t, Vec::new())
}

/// A box 2 x 4 x 2 m on the origin.
fn corner() -> IvyHost {
    let mut t = Vec::new();
    cuboid(&mut t, [0.0, 0.0, 0.0], [2.0, 4.0, 2.0]);
    IvyHost::new(t, Vec::new())
}

/// Grow and cook, printing what the report records.
fn grow(name: &str, spec: &IvySpec, host: &IvyHost) -> (IvyStems, Prop) {
    let start = Instant::now();
    let stems = grow_stems(spec, host).expect("ivy grows");
    let grown = start.elapsed();
    let prop = grow_ivy(spec, host).expect("ivy cooks");
    let total = start.elapsed();
    eprintln!(
        "{name}: {:.2} m of stem in {} stems, {:?}; grow_stems {:.0} ms, grow_ivy {:.0} ms, triangles {:?}, vertices {:?}",
        stems.stats.stem_metres,
        stems.stems.len(),
        stems.stats,
        grown.as_secs_f64() * 1e3,
        total.saturating_sub(grown).as_secs_f64() * 1e3,
        prop.triangles(),
        prop.levels
            .iter()
            .map(|l| l
                .pieces
                .iter()
                .map(|p| p.mesh.positions.len())
                .collect::<Vec<_>>())
            .collect::<Vec<_>>(),
    );
    (stems, prop)
}

fn nodes(stems: &IvyStems) -> impl Iterator<Item = &ashlar_organic::ivy::IvyNode> {
    stems.stems.iter().flat_map(|stem| &stem.nodes)
}

/// Every vertex of every level: `(level, piece, position)`.
fn vertices(prop: &Prop) -> impl Iterator<Item = (usize, usize, DVec3)> + '_ {
    prop.levels.iter().enumerate().flat_map(|(level, l)| {
        l.pieces
            .iter()
            .enumerate()
            .flat_map(move |(piece, p)| p.mesh.positions.iter().map(move |&v| (level, piece, v)))
    })
}

fn floats<'a>(prop: &'a Prop, level: usize, piece: usize, name: &str) -> &'a [f32] {
    match prop.levels[level].pieces[piece].mesh.attributes.get(name) {
        Some(VertexData::F32(values)) => values,
        other => panic!("level {level} piece {piece} {name}: {other:?}"),
    }
}

fn sky(prop: &Prop, level: usize, piece: usize) -> Vec<f32> {
    match prop.levels[level].pieces[piece]
        .mesh
        .attributes
        .get("ashlar:ao_sky")
    {
        Some(VertexData::F32x2(values)) => values.iter().map(|v| v[1]).collect(),
        other => panic!("level {level} piece {piece} ao_sky: {other:?}"),
    }
}

fn cook(prop: &Prop) -> Vec<u8> {
    prop.write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
        .expect("cook ivy")
}

/// A spec that climbs `host` to `max_height`, under the top of the hosts here.
fn climbing(seed: u64, roots: Vec<[f64; 3]>, max_height: f64) -> IvySpec {
    let mut spec = IvySpec::climbing("test:ivy", seed, roots);
    spec.max_height = max_height;
    spec
}

#[test]
fn ivy_climbs_a_wall_and_never_touches_it() {
    let host = wall();
    let spec = climbing(7, vec![[1.0, 0.05, -0.1], [5.0, 0.05, -0.1]], 5.0);
    let (stems, prop) = grow("wall", &spec, &host);
    let top = nodes(&stems).map(|n| n.surface.y).fold(f64::MIN, f64::max);
    assert!(top - 0.05 >= 3.5, "the highest node is {top:.2} m");
    let mut checked = [0_usize; 2];
    for (level, piece, v) in vertices(&prop) {
        // In front of the wall, nothing passes its plane; round its ends,
        // nothing enters it.
        let limit = if piece == 0 { -0.004 } else { -LEAF_CLEARANCE };
        if (0.0..=6.0).contains(&v.x) {
            assert!(v.z <= limit, "level {level} piece {piece} vertex {v:?}");
            checked[piece] += 1;
        } else {
            assert!(
                host.clearance(v, 0.05) >= -limit - 1e-3,
                "level {level} piece {piece} vertex {v:?} round the end"
            );
        }
    }
    assert!(checked[0] > 500 && checked[1] > 500, "{checked:?}");
}

#[test]
fn ivy_grows_round_an_opening_and_never_into_it() {
    let host = wall();
    let spec = climbing(7, vec![[3.0, 0.05, -0.1]], 5.0);
    let (stems, prop) = grow("window", &spec, &host);
    let keep = window_keep_out();
    for (level, piece, v) in vertices(&prop) {
        assert!(
            !keep.contains(v),
            "level {level} piece {piece} vertex {v:?} is in the window's keep-out"
        );
    }
    let top = nodes(&stems).map(|n| n.surface.y).fold(f64::MIN, f64::max);
    assert!(
        top > 3.05,
        "the ivy stops at {top:.2} m, under the window head"
    );
}

#[test]
fn ivy_wraps_a_column() {
    let host = column();
    let spec = climbing(7, vec![[0.5, 0.05, 0.0]], 8.0);
    let (stems, _) = grow("column", &spec, &host);
    let angles: Vec<f64> = nodes(&stems)
        .map(|n| n.surface.z.atan2(n.surface.x))
        .collect();
    let span = angles.iter().copied().fold(f64::MIN, f64::max)
        - angles.iter().copied().fold(f64::MAX, f64::min);
    assert!(
        span.to_degrees() >= 120.0,
        "the ivy spans {:.0} degrees",
        span.to_degrees()
    );
    let (lo, hi) = (0.397 + STEM_GAP + 0.0025, 0.401 + STEM_GAP + 0.014);
    for node in nodes(&stems).filter(|n| n.surface.y < 4.99) {
        let r = DVec3::new(node.centre.x, 0.0, node.centre.z).length();
        assert!(
            (lo..=hi).contains(&r),
            "a node centre {r:.4} m from the axis: {node:?}"
        );
    }
}

#[test]
fn ivy_turns_an_outer_corner() {
    let host = corner();
    // Seed 13's main stem drifts the 0.2 m to the arris and round it; about
    // half of the first 60 seeds reach the side face at all.
    let spec = climbing(13, vec![[1.8, 0.05, -0.1]], 3.5);
    let (stems, prop) = grow("corner", &spec, &host);
    let front = nodes(&stems)
        .filter(|n| n.normal.dot(DVec3::NEG_Z) > 0.99)
        .count();
    let side = nodes(&stems)
        .filter(|n| n.normal.dot(DVec3::X) > 0.99)
        .count();
    assert!(front > 0 && side > 0, "front {front}, side {side}");
    assert!(nodes(&stems).any(|n| n.on_edge), "no node wraps the arris");
    for node in nodes(&stems) {
        let c = node.centre;
        assert!(c.x > 2.0 || c.z < 0.0, "a node centre {c:?} in the box");
    }
    for (level, piece, v) in vertices(&prop) {
        assert!(
            v.x > 2.0 || v.z < 0.0,
            "level {level} piece {piece} vertex {v:?} in the box"
        );
        assert!(
            host.clearance(v, 0.02) >= 0.004,
            "level {level} piece {piece} vertex {v:?} within 4 mm of the box"
        );
    }
}

#[test]
fn ivy_keeps_clear_of_a_slab_it_climbs_under_and_round() {
    let host = plain_wall(true);
    let roots = vec![[1.5, 0.05, -0.1], [3.0, 0.05, -0.1], [4.5, 0.05, -0.1]];
    let spec = climbing(7, roots, 5.0);
    let (stems, prop) = grow("slab", &spec, &host);
    let under = nodes(&stems)
        .filter(|n| n.normal.dot(DVec3::NEG_Y) > 0.99)
        .count();
    assert!(under > 0, "no node on the slab's underside");
    assert_clear_of("slab", &host, &prop);
}

#[test]
fn ivy_keeps_clear_of_every_inner_corner_of_a_ledged_wall() {
    let host = ledged_wall();
    let roots = vec![[1.5, 0.15, -0.6], [3.0, 0.15, -0.6], [4.5, 0.15, -0.6]];
    let spec = climbing(7, roots, 5.0);
    let (stems, prop) = grow("ledged wall", &spec, &host);
    // Past both courses, so it turned each inner corner on the way.
    let top = nodes(&stems).map(|n| n.surface.y).fold(f64::MIN, f64::max);
    assert!(top >= 3.0, "the highest node is {top:.2} m");
    assert_clear_of("ledged wall", &host, &prop);
    // A stem that walked back into the wedge under a course would zig-zag
    // there, a node on each face in turn, and a coarse level keeps every
    // node where the surface turns: 0.52 and 0.22 of level 0 if it did.
    let tris = prop.triangles();
    assert!(tris[1] * 100 <= tris[0] * 48, "level 1 {tris:?}");
    assert!(tris[2] * 100 <= tris[0] * 16, "level 2 {tris:?}");
}

#[test]
fn ivy_keeps_out_of_a_slot_too_narrow_for_a_stem() {
    // Infill panels 15 mm proud of a wall, each stopping 2 mm under the beam
    // over it, between posts 3 cm proud with a 12 mm chamfer: the slot over
    // a panel and the groove beside a post are too tight for any tube.
    let mut t = Vec::new();
    cuboid(&mut t, [0.0, 0.0, 0.0], [6.0, 6.0, 0.5]);
    cuboid(&mut t, [0.0, 3.0, -0.04], [6.0, 3.3, 0.0]);
    for k in 0..4 {
        let x = 1.5 * f64::from(k);
        cuboid(&mut t, [x + 0.12, 0.0, -0.015], [x + 1.38, 2.998, 0.0]);
        prism_y(
            &mut t,
            0.0,
            3.0,
            &[
                [x - 0.12, 0.0],
                [x + 0.12, 0.0],
                [x + 0.12, -0.018],
                [x + 0.108, -0.03],
                [x - 0.108, -0.03],
                [x - 0.12, -0.018],
            ],
        );
    }
    let host = IvyHost::new(t, Vec::new());
    let roots = vec![
        [0.75, 0.05, -0.1],
        [2.4, 0.05, -0.1],
        [3.75, 0.05, -0.1],
        [5.1, 0.05, -0.1],
    ];
    let spec = climbing(11, roots, 5.0);
    let (_, prop) = grow("panelled wall", &spec, &host);
    assert_clear_of("panelled wall", &host, &prop);
}

#[test]
fn a_root_inside_a_plinth_does_not_climb_the_wall_buried_in_it() {
    // The wall runs down into a plinth 0.5 m tall and 0.3 m deep, so its
    // front face goes on inside the plinth. A root in the plinth is nearer
    // that buried face than any other face seen from outside.
    let mut t = Vec::new();
    cuboid(&mut t, [0.0, 0.0, 0.0], [6.0, 6.0, 0.5]);
    cuboid(&mut t, [0.0, 0.0, -0.3], [6.0, 0.5, 0.0]);
    let host = IvyHost::new(t, Vec::new());
    let buried = climbing(7, vec![[3.0, 0.1, -0.04]], 4.0);
    let error = grow_stems(&buried, &host).expect_err("a buried root is refused");
    assert_eq!(error.path, "roots", "{error:?}");
    // One root in front of the plinth grows, and the buried one beside it
    // adds nothing.
    let both = climbing(7, vec![[3.0, 0.05, -0.35], [1.0, 0.1, -0.04]], 4.0);
    let (stems, prop) = grow("plinth", &both, &host);
    assert_eq!(stems.stats.roots_grown, 1);
    assert_clear_of("plinth", &host, &prop);
}

#[test]
fn ivy_under_an_overhang_sees_less_sky() {
    let roots = vec![[1.5, 0.05, -0.1], [3.0, 0.05, -0.1], [4.5, 0.05, -0.1]];
    let spec = climbing(7, roots, 5.0);
    let band = |name: &str, host: &IvyHost| {
        let (_, prop) = grow(name, &spec, host);
        // Only leaves on the wall, facing -Z as the open wall's do, so a sky
        // read off the normal would give both hosts the same.
        let mesh = &prop.levels[0].pieces[1].mesh;
        let values: Vec<f32> = mesh
            .positions
            .iter()
            .zip(&mesh.normals)
            .zip(sky(&prop, 0, 1))
            .filter(|((p, n), _)| (2.3..=3.0).contains(&p.y) && n.z < -0.9)
            .map(|(_, s)| s)
            .collect();
        assert!(
            values.len() >= 50,
            "{name}: {} leaf vertices in the band",
            values.len()
        );
        #[expect(clippy::cast_precision_loss, reason = "a mean")]
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        eprintln!(
            "{name}: mean sky {mean:.3} over {} wall leaf vertices in y 2.3..3.0",
            values.len()
        );
        mean
    };
    let open = band("open wall", &plain_wall(false));
    let under = band("overhang", &plain_wall(true));
    assert!(
        under <= open - 0.15,
        "sky {under:.3} under the slab against {open:.3} in the open"
    );
}

#[test]
fn ivy_grown_twice_cooks_the_same_bytes() {
    let host = wall();
    let spec = climbing(7, vec![[1.0, 0.05, -0.1], [5.0, 0.05, -0.1]], 5.0);
    let first = cook(&grow_ivy(&spec, &host).expect("ivy"));
    let second = cook(&grow_ivy(&spec, &host).expect("ivy"));
    assert!(
        first == second,
        "the same spec cooked {} and {} bytes, unequal",
        first.len(),
        second.len()
    );
    let other = cook(&grow_ivy(&IvySpec { seed: 8, ..spec }, &host).expect("ivy"));
    assert!(first != other, "another seed cooked the same bytes");
}

#[test]
fn ivy_sways_less_than_it_stands_off() {
    let host = plain_wall(true);
    let spec = climbing(7, vec![[1.5, 0.05, -0.1], [4.5, 0.05, -0.1]], 5.0);
    let (_, prop) = grow("sway", &spec, &host);
    for level in 0..prop.levels.len() {
        assert!(
            floats(&prop, level, 0, "ashlar:wind_weight")
                .iter()
                .all(|&w| w == 0.0)
        );
        if prop.levels[level].pieces.len() > 1 {
            let leaves = floats(&prop, level, 1, "ashlar:wind_weight");
            assert!(leaves.iter().all(|&w| (0.0..=MAX_LEAF_WIND).contains(&w)));
            assert!(leaves.iter().any(|&w| w > 0.0));
        }
    }
    // The shader's lever at `AshlarWind::default()`: along and cross terms,
    // with flutter masked to zero under weight 0.32.
    let sway = f64::from(MAX_LEAF_WIND * (0.35 + 0.65 * MAX_LEAF_WIND)) * 0.168 * 1.13;
    assert!(sway < LEAF_CLEARANCE, "a leaf sways {sway:.4} m");
}

#[test]
fn ivy_levels_shrink_and_keep_their_attributes() {
    let host = plain_wall(false);
    let roots = vec![[1.0, 0.05, -0.1], [3.0, 0.05, -0.1], [5.0, 0.05, -0.1]];
    let spec = climbing(7, roots, 5.5);
    let (_, prop) = grow("levels", &spec, &host);
    let tris = prop.triangles();
    assert_eq!(tris.len(), 3);
    assert!(tris[0] > tris[1] && tris[1] > tris[2], "{tris:?}");
    assert!(tris[1] * 10 <= tris[0] * 4, "level 1 {tris:?}");
    assert!(tris[2] * 100 <= tris[0] * 12, "level 2 {tris:?}");
    for (index, level) in prop.levels.iter().enumerate() {
        assert_eq!(level.pieces.len(), 2, "level {index} has no leaves");
        assert_eq!(level.cast_shadows, index < 2, "level {index}");
        for piece in &level.pieces {
            for name in ["ashlar:ao_sky", "ashlar:curvature", "ashlar:wind_weight"] {
                assert!(
                    piece.mesh.attributes.contains_key(name),
                    "level {index} lacks {name}"
                );
            }
        }
    }
    assert_eq!(prop.levels[0].pieces[0].material, "library:tree-bark");
    assert_eq!(prop.levels[0].pieces[1].material, "foliage:broadleaf-sprig");
    assert_eq!(prop.colliders.len(), 0, "ivy has no collider");
    prop.check().expect("prop check");
    let cooked = CookedBuilding::read(&cook(&prop)).expect("read cooked ivy");
    assert_eq!(cooked.levels.len(), 3);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one refusal after another, each with the path it must name"
)]
fn ivy_specs_out_of_range_are_refused_by_path() {
    let host = plain_wall(false);
    let good = climbing(7, vec![[3.0, 0.05, -0.1]], 4.0);
    grow_ivy(&good, &host).expect("the good spec grows");
    let cases: Vec<(&str, IvySpec)> = vec![
        (
            "id",
            IvySpec {
                id: " ".into(),
                ..good.clone()
            },
        ),
        (
            "stem_material",
            IvySpec {
                stem_material: String::new(),
                ..good.clone()
            },
        ),
        (
            "leaf_material",
            IvySpec {
                leaf_material: String::new(),
                ..good.clone()
            },
        ),
        (
            "roots",
            IvySpec {
                roots: Vec::new(),
                ..good.clone()
            },
        ),
        (
            "roots",
            IvySpec {
                roots: vec![[3.0, 0.05, -0.1]; 33],
                ..good.clone()
            },
        ),
        (
            "roots[0]",
            IvySpec {
                roots: vec![[f64::NAN, 0.0, 0.0]],
                ..good.clone()
            },
        ),
        (
            "reach",
            IvySpec {
                reach: 0.1,
                ..good.clone()
            },
        ),
        (
            "reach",
            IvySpec {
                reach: 41.0,
                ..good.clone()
            },
        ),
        (
            "max_height",
            IvySpec {
                max_height: 0.1,
                ..good.clone()
            },
        ),
        (
            "max_height",
            IvySpec {
                max_height: 61.0,
                ..good.clone()
            },
        ),
        (
            "max_stem_metres",
            IvySpec {
                max_stem_metres: 0.0,
                ..good.clone()
            },
        ),
        (
            "max_stem_metres",
            IvySpec {
                max_stem_metres: 201.0,
                ..good.clone()
            },
        ),
        (
            "branching",
            IvySpec {
                branching: -0.1,
                ..good.clone()
            },
        ),
        (
            "branching",
            IvySpec {
                branching: 4.1,
                ..good.clone()
            },
        ),
        (
            "leaf_density",
            IvySpec {
                leaf_density: -1.0,
                ..good.clone()
            },
        ),
        (
            "leaf_density",
            IvySpec {
                leaf_density: 21.0,
                ..good.clone()
            },
        ),
        (
            "leaf_size",
            IvySpec {
                leaf_size: 0.04,
                ..good.clone()
            },
        ),
        (
            "leaf_size",
            IvySpec {
                leaf_size: 0.61,
                ..good.clone()
            },
        ),
        (
            "lod_distances",
            IvySpec {
                lod_distances: [0.0, 70.0],
                ..good.clone()
            },
        ),
        (
            "lod_distances",
            IvySpec {
                lod_distances: [70.0, 25.0],
                ..good.clone()
            },
        ),
        (
            "lod_distances",
            IvySpec {
                lod_distances: [25.0, f32::NAN],
                ..good.clone()
            },
        ),
        // Every root is more than 1 m from the wall.
        (
            "roots",
            IvySpec {
                roots: vec![[3.0, 1.0, -1.5], [1.0, 2.0, -3.0]],
                ..good.clone()
            },
        ),
    ];
    for (path, spec) in cases {
        let error = grow_ivy(&spec, &host).expect_err(path);
        assert_eq!(error.path, path, "{error:?}");
    }
    let far = IvySpec {
        roots: vec![[3.0, 1.0, -1.5]],
        ..good
    };
    let error = grow_ivy(&far, &host).expect_err("far root");
    assert!(error.reason.contains("within 1 m"), "{error:?}");
}

#[test]
fn an_ivy_spec_round_trips_through_ron() {
    let spec = IvySpec {
        branching: 1.25,
        leaf_size: 0.17,
        ..IvySpec::climbing("env:ivy", 11, vec![[0.3, 0.05, -0.4], [1.2, 0.05, -0.4]])
    };
    let text = ron::to_string(&spec).expect("write ron");
    let back: IvySpec = ron::from_str(&text).expect("read ron");
    assert_eq!(back, spec);
}
