//! The occluder hierarchy's nearest hit with the face it hit.
#![allow(clippy::unwrap_used, reason = "test fixture")]

use ashlar::glam::Vec3;
use ashlar::occlusion::OccluderBvh;

/// The unit cube from the origin as twelve outward-wound triangles, and each
/// face's outward normal beside the face's two triangles.
fn unit_cube() -> (Vec<[Vec3; 3]>, Vec<Vec3>) {
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut triangles = Vec::new();
    let mut normals = Vec::new();
    for i in 0..3 {
        for sign in [-1.0_f32, 1.0] {
            let normal = axes[i] * sign;
            // `u × v` is the outward normal, so `(u, u + v)` winds outward.
            let (mut u, mut v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            if sign < 0.0 {
                std::mem::swap(&mut u, &mut v);
            }
            let centre = Vec3::splat(0.5) + normal * 0.5;
            let corner = |a: f32, b: f32| centre + u * (a - 0.5) + v * (b - 0.5);
            triangles.push([corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0)]);
            triangles.push([corner(0.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]);
            normals.push(normal);
        }
    }
    (triangles, normals)
}

#[test]
fn closest_hit_normal_answers_the_nearest_face_and_its_winding() {
    let (triangles, normals) = unit_cube();
    for (triangle, normal) in triangles.chunks(2).zip(&normals) {
        for t in triangle {
            let wound = (t[1] - t[0]).cross(t[2] - t[0]).normalize();
            assert!(
                wound.abs_diff_eq(*normal, 1e-6),
                "the fixture winds outward"
            );
        }
    }
    let bvh = OccluderBvh::build(&triangles);

    // From outside toward each face, off its diagonal so one triangle is hit.
    for normal in &normals {
        let (u, v) = (
            normal.any_orthonormal_pair().0,
            normal.any_orthonormal_pair().1,
        );
        let target = Vec3::splat(0.5) + *normal * 0.5 + u * 0.21 - v * 0.13;
        let origin = target + *normal * 2.0;
        let dir = -*normal;
        let (distance, hit) = bvh.closest_hit_normal(origin, dir, 10.0).unwrap();
        assert!(hit.abs_diff_eq(*normal, 1e-6), "toward {normal}: hit {hit}");
        assert!((hit.length() - 1.0).abs() < 1e-6, "a unit normal");
        assert_eq!(Some(distance), bvh.closest_hit(origin, dir, 10.0));
        assert!((distance - 2.0).abs() < 1e-5, "distance {distance}");
        // The far face is behind the near one, so the nearest is the answer
        // even with room to reach both.
        assert!(hit.dot(dir) < 0.0);
    }

    // From inside, the face met is wound away from the ray's origin: its
    // normal points along the ray.
    let inside = Vec3::new(0.4, 0.55, 0.45);
    for dir in [Vec3::X, -Vec3::Y, Vec3::new(0.3, 0.4, -0.5).normalize()] {
        let (distance, hit) = bvh.closest_hit_normal(inside, dir, 10.0).unwrap();
        assert!(hit.dot(dir) > 0.0, "from inside along {dir}: {hit}");
        assert_eq!(Some(distance), bvh.closest_hit(inside, dir, 10.0));
    }
    let (_, hit) = bvh.closest_hit_normal(inside, Vec3::X, 10.0).unwrap();
    assert!(hit.abs_diff_eq(Vec3::X, 1e-6));

    // A miss, a ray stopped short of the face, and an empty hierarchy.
    assert_eq!(
        bvh.closest_hit_normal(Vec3::new(3.0, 3.0, 3.0), Vec3::X, 10.0),
        None
    );
    assert_eq!(
        bvh.closest_hit_normal(Vec3::new(0.5, 0.5, -2.0), Vec3::Z, 1.5),
        None
    );
    assert_eq!(
        OccluderBvh::build(&[]).closest_hit_normal(inside, Vec3::X, 10.0),
        None
    );
}
