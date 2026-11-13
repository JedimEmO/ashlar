//! Sweeps, lofts, revolves and deforms through the kernel: one UV mapping
//! whichever way a solid is meshed, and an error instead of a stand-in solid.
#![allow(clippy::unwrap_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use ashlar::glam::{DVec2, DVec3};
use ashlar::{
    Axis, Building, CapBevel, Element, Geometry, GeometryMesher, Instance, LoftStation, Part, Pose,
    Profile2D, Spine3D, TriangleMesh, UvMode,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};

/// The UV the welded `mesh` gives the surface point `point` on a face
/// turned towards `normal`, interpolated over the triangle that holds it.
fn uv_at(mesh: &TriangleMesh, point: DVec3, normal: DVec3) -> Option<[f64; 2]> {
    for corners in mesh.corners() {
        let [pa, pb, pc] = corners.map(|i| mesh.positions[i]);
        let Some(face) = (pb - pa).cross(pc - pa).try_normalize() else {
            continue;
        };
        if face.dot(normal) < 0.999 || (point - pa).dot(face).abs() > 1e-7 {
            continue;
        }
        // Barycentric weights in the triangle's plane.
        let (e1, e2, rel) = (pb - pa, pc - pa, point - pa);
        let (d11, d12, d22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
        let (r1, r2) = (rel.dot(e1), rel.dot(e2));
        let denom = d11 * d22 - d12 * d12;
        let wb = (d22 * r1 - d12 * r2) / denom;
        let wc = (d11 * r2 - d12 * r1) / denom;
        let wa = 1.0 - wb - wc;
        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
            continue;
        }
        let [ua, ub, uc] = corners.map(|i| mesh.uvs[i]);
        return Some([
            ua[0] * wa + ub[0] * wb + uc[0] * wc,
            ua[1] * wa + ub[1] * wb + uc[1] * wc,
        ]);
    }
    None
}

/// Every uncut triangle of `cut` has the UVs the same points have on
/// `alone`, the solid meshed by itself. V is compared modulo one turn,
/// because a corner on the profile's seam is at both 0 and 1.
///
/// Corners are compared everywhere. Interiors (each triangle's centroid) are
/// compared on every triangle that shares no corner with a cutter face: a
/// sweep's U is constant along each mitred ring, so it is not affine across a
/// flat face, and the triangles the kernel lays round a cut interpolate it
/// differently from the primitive's own. Answers how many triangles were
/// compared.
fn assert_same_uvs(alone: &TriangleMesh, cut: &TriangleMesh, what: &str) -> usize {
    let cutter_corners: Vec<DVec3> = cut
        .corners()
        .zip(cut.cut_faces())
        .filter(|(_, is_cut)| *is_cut)
        .flat_map(|(corners, _)| corners.map(|i| cut.positions[i]))
        .collect();
    let same = |got: [f64; 2], want: [f64; 2]| {
        let dv = got[1] - want[1];
        (got[0] - want[0]).abs() < 1e-6 && (dv - dv.round()).abs() < 1e-6
    };
    let mut compared = 0;
    for ([i0, i1, i2], is_cut) in cut.corners().zip(cut.cut_faces()) {
        if is_cut {
            continue;
        }
        let [a, b, c] = [i0, i1, i2].map(|i| cut.positions[i]);
        let normal = (b - a).cross(c - a).normalize();
        for i in [i0, i1, i2] {
            let p = cut.positions[i];
            let got = cut.uvs[i];
            let want = uv_at(alone, p, normal)
                .unwrap_or_else(|| panic!("{what}: {p} is not on the solid's own surface"));
            assert!(
                same(got, want),
                "{what}: at {p} the UV is {got:?}, the solid alone has {want:?}"
            );
        }
        let touched = [a, b, c]
            .iter()
            .any(|q| cutter_corners.iter().any(|p| p.distance(*q) < 1e-9));
        if !touched {
            let centre = (a + b + c) / 3.0;
            let [ua, ub, uc] = [i0, i1, i2].map(|i| cut.uvs[i]);
            let got = [0, 1].map(|k| (ua[k] + ub[k] + uc[k]) / 3.0);
            let want = uv_at(alone, centre, normal)
                .unwrap_or_else(|| panic!("{what}: {centre} is not on the solid's own surface"));
            assert!(
                same(got, want),
                "{what}: inside the triangle at {centre} the UV is {got:?}, the solid alone has {want:?}"
            );
        }
        compared += 1;
    }
    compared
}

/// A cornice whose profile sits beside its spine, not around it, swept round
/// a quarter circle: the case where an angle about the spine and the
/// perimeter of the profile disagree most.
fn cornice() -> Geometry {
    Geometry::sweep_curve(
        Profile2D::rect([0.22, 0.16]),
        Spine3D::arc_3pt([2.0, 0.0, 0.0], [1.414, 0.0, 1.414], [0.0, 0.0, 2.0], 12),
    )
}

#[test]
fn a_sweep_keeps_its_uvs_through_a_boolean_and_a_merged_building() {
    let mesher = ManifoldMesher::default();
    let alone = mesher.mesh(&cornice()).unwrap();
    let notch = Geometry::cuboid([0.3, 0.4, 0.3]).placed(Pose::at([1.25, -0.1, 1.25]));
    let cut = cornice().subtract(notch);

    let through_kernel = mesher.mesh(&cut).unwrap();
    assert!(through_kernel.cut_faces().any(|c| c));
    let compared = assert_same_uvs(&alone, &through_kernel, "boolean");
    assert!(compared > 40, "only {compared} triangles compared");

    let part = Part::builder("test:cornice")
        .element(Element::new("moulding", cut, "stone").uv(UvMode::Intrinsic))
        .build()
        .unwrap();
    for merged in [false, true] {
        let mut builder = Building::builder("test:cornice-building")
            .part(part.clone())
            .instance(Instance::new("only", "test:cornice"))
            .material("stone", "mat:stone");
        if merged {
            builder = builder.merged();
        }
        let building = mesh_building(&builder.build().unwrap(), &mesher).unwrap();
        let mut compared = 0;
        for piece in building.pieces() {
            compared += assert_same_uvs(&alone, piece.mesh, &format!("merged={merged}"));
        }
        assert!(
            compared > 40,
            "merged={merged}: only {compared} triangles compared"
        );
    }
}

#[test]
fn a_loft_keeps_its_uvs_through_a_boolean() {
    let loft = || {
        Geometry::loft([
            LoftStation::at_z(-1.0, Profile2D::rounded_rect([0.3, 0.4], 0.05, 3)),
            LoftStation::at_z(0.0, Profile2D::rounded_rect([1.2, 0.7], 0.18, 5)),
            LoftStation::at_z(1.0, Profile2D::circle(0.3, 24)),
        ])
    };
    let mesher = ManifoldMesher::default();
    let alone = mesher.mesh(&loft()).unwrap();
    let notch = Geometry::cuboid([0.4, 0.4, 0.4]).placed(Pose::at([0.4, 0.1, -0.2]));
    let cut = mesher.mesh(&loft().subtract(notch)).unwrap();
    let compared = assert_same_uvs(&alone, &cut, "loft");
    assert!(compared > 40, "only {compared} triangles compared");
}

#[test]
fn a_revolved_cone_gives_each_vertex_one_u() {
    // A frustum: the two triangles of each side quad have different mean
    // radii, which must not give their shared corners two different U.
    let frustum = Geometry::revolve([[0.0, 0.0], [1.0, 0.0], [0.3, 1.5], [0.0, 1.5]], 24);
    let mesh = ManifoldMesher::default().mesh(&frustum).unwrap();
    let mut by_corner: BTreeMap<[i64; 3], Vec<f64>> = BTreeMap::new();
    #[expect(clippy::cast_possible_truncation, reason = "quantised test keys")]
    let key = |p: DVec3| p.to_array().map(|v| (v * 1e6).round() as i64);
    for [i0, i1, i2] in mesh.corners() {
        let [a, b, c] = [i0, i1, i2].map(|i| mesh.positions[i]);
        let normal = (b - a).cross(c - a).normalize();
        if normal.y.abs() > 0.999 {
            continue; // a cap
        }
        for i in [i0, i1, i2] {
            let p = mesh.positions[i];
            let on_seam = p.z.abs() < 1e-9 && p.x < 0.0;
            let on_axis = p.x.hypot(p.z) < 1e-9;
            if !on_seam && !on_axis {
                by_corner.entry(key(p)).or_default().push(mesh.uvs[i][0]);
            }
        }
    }
    assert!(by_corner.len() > 24);
    for (corner, us) in &by_corner {
        let spread = us.iter().fold(f64::NEG_INFINITY, |m, u| m.max(*u))
            - us.iter().fold(f64::INFINITY, |m, u| m.min(*u));
        assert!(spread < 1e-9, "corner {corner:?} carries U values {us:?}");
    }
}

#[test]
fn a_deform_refinement_over_the_budget_is_refused_before_it_runs() {
    let mesher = ManifoldMesher {
        max_triangles: 20_000,
        ..ManifoldMesher::default()
    };
    // 21.6 square metres at 2 cm edges needs at least 125 000 triangles.
    let wall = Geometry::cuboid([3.0, 3.0, 0.3]).twisted(Axis::Y, [0.0, 3.0], 10.0, 0.02);
    let err = mesher.mesh(&wall).unwrap_err();
    assert_eq!(err.path, "geometry.max_edge");
    assert!(err.reason.contains("refinement"), "{}", err.reason);

    // Without refinement the cuboid's own vertices are warped.
    let unrefined = Geometry::cuboid([3.0, 3.0, 0.3]).twisted(Axis::Y, [0.0, 3.0], 10.0, 0.0);
    let mesh = mesher.mesh(&unrefined).unwrap();
    assert!(
        mesh.triangle_count() <= 12,
        "{} triangles",
        mesh.triangle_count()
    );
}

/// The volume of a closed mesh.
fn volume(mesh: &TriangleMesh) -> f64 {
    mesh.corners()
        .map(|corners| {
            let [a, b, c] = corners.map(|i| mesh.positions[i]);
            a.dot(b.cross(c)) / 6.0
        })
        .sum()
}

/// The signed area of a simple polygon, positive when counter-clockwise.
fn signed_area(ring: &[[f64; 2]]) -> f64 {
    let n = ring.len();
    let twice: f64 = (0..n)
        .map(|i| {
            let ([ax, ay], [bx, by]) = (ring[i], ring[(i + 1) % n]);
            ax * by - bx * ay
        })
        .sum();
    twice * 0.5
}

/// What a chamfer of `size` takes off both caps of a prism over the convex,
/// counter-clockwise `ring`, integrated on a 0.5 mm grid: a point `depth`
/// inside the outline is cut `size - depth` deep.
fn chamfer_volume(ring: &[[f64; 2]], size: f64) -> f64 {
    const STEP: f64 = 0.0005;
    let points: Vec<DVec2> = ring.iter().copied().map(DVec2::from_array).collect();
    let edges: Vec<(DVec2, DVec2)> = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&start, &end)| (start, (end - start).normalize()))
        .collect();
    let lo = points.iter().fold(DVec2::INFINITY, |acc, p| acc.min(*p));
    let hi = points
        .iter()
        .fold(DVec2::NEG_INFINITY, |acc, p| acc.max(*p));
    let cells = ((hi - lo) / STEP).ceil().as_uvec2();
    let mut removed = 0.0;
    for column in 0..cells.x {
        for row in 0..cells.y {
            let sample = lo + (DVec2::new(f64::from(column), f64::from(row)) + 0.5) * STEP;
            let border = (sample - lo).min(hi - sample).min_element();
            if border >= 2.0 * size {
                continue;
            }
            // Inside a counter-clockwise ring every edge has the point on its
            // left, at the distance the cross product gives.
            let depth = edges
                .iter()
                .map(|&(start, along)| along.perp_dot(sample - start))
                .fold(f64::INFINITY, f64::min);
            if depth > 0.0 && depth < size {
                removed += (size - depth) * STEP * STEP;
            }
        }
    }
    2.0 * removed
}

#[test]
fn a_cap_bevel_round_corners_tighter_than_its_inset_takes_off_the_whole_chamfer() {
    // Where a corner's radius is below the inset, the bevel's cutter folds
    // through itself on the inside of the corner. It must still remove the
    // chamfer the outline asks for, not refuse and not cut a different solid.
    let mesher = ManifoldMesher::default();
    for (radius, segments) in [(0.05, 4), (0.03, 4), (0.02, 4), (0.01, 4), (0.01, 8)] {
        let outline = Profile2D::rounded_rect([1.0, 0.6], radius, segments);
        let mut ring = outline.evaluate("outline").unwrap().outer;
        if signed_area(&ring) < 0.0 {
            ring.reverse();
        }
        let bevelled =
            Geometry::extrude_profile(outline, 0.2).with_cap_bevel(CapBevel::chamfer(0.03));
        let mesh = mesher.mesh(&bevelled).unwrap();
        let removed = signed_area(&ring) * 0.2 - volume(&mesh);
        let expected = chamfer_volume(&ring, 0.03);
        assert!(
            (removed - expected).abs() < 0.002 * expected,
            "corner radius {radius}: removed {removed}, the chamfer is {expected}"
        );
    }

    // A tip too sharp for the cutter to mitre is refused by validation, at
    // the bevel, before any solid is built.
    let star = Geometry::extrude_profile(Profile2D::star(1.0, 0.3, 5), 0.4)
        .with_cap_bevel(CapBevel::chamfer(0.03));
    let err = mesher.mesh(&star).unwrap_err();
    assert_eq!(err.path, "geometry.bevel");
}
