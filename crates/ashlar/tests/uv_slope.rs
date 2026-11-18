//! `UvMode::Slope`: courses level along every slope, one metre of V per metre up the fall line,
//! right-handed, and the same as `Triplanar` on walls and flats.
#![allow(
    clippy::float_cmp,
    reason = "the fallbacks are exactly the same function"
)]

use ashlar::glam::DVec3;
use ashlar::{UvMode, project_uvs, slope_uvs, triplanar_uvs};

/// `SplitMix64`, so the planes are the same on every run.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        #[allow(clippy::cast_precision_loss, reason = "53 bits of a 64-bit draw")]
        let unit = (z >> 11) as f64 / (1_u64 << 53) as f64;
        unit
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// The outward normal of a plane pitched `pitch` from level and facing `yaw` round `+Y`, with
/// its level direction and its fall line up, worked out here rather than taken from the mapping.
fn plane(pitch: f64, yaw: f64) -> (DVec3, DVec3, DVec3) {
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let normal = DVec3::new(sp * cy, cp, sp * sy);
    let level = DVec3::new(sy, 0.0, -cy);
    let up = DVec3::new(-cp * cy, sp, -cp * sy);
    (normal, level, up)
}

fn uv_sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

#[test]
fn slope_uvs_follow_the_fall_line() {
    let mut seed = Seeded(0x5107E);
    for _ in 0..200 {
        let pitch = seed.range(3.0, 87.0).to_radians();
        let yaw = seed.range(-180.0, 180.0).to_radians();
        let (normal, level, up) = plane(pitch, yaw);
        assert!(level.dot(normal).abs() < 1e-12 && up.dot(normal).abs() < 1e-12);
        let origin = DVec3::new(
            seed.range(-50.0, 50.0),
            seed.range(-5.0, 30.0),
            seed.range(-50.0, 50.0),
        );
        let (a, b) = (seed.range(0.3, 4.0), seed.range(0.3, 4.0));
        // Wound so its normal is the plane's outward normal.
        let points = [origin, origin + level * a, origin + up * b];
        let face = (points[1] - points[0]).cross(points[2] - points[0]);
        assert!(face.dot(normal) > 0.0);

        let uvs = slope_uvs(points).expect("a sloped face maps");
        let along = uv_sub(uvs[1], uvs[0]);
        let climb = uv_sub(uvs[2], uvs[0]);
        let context = format!("pitch {pitch}, yaw {yaw}: {uvs:?}");
        assert!(
            (along[0] - a).abs() < 1e-9 && along[1].abs() < 1e-9,
            "{context}"
        );
        assert!(
            climb[0].abs() < 1e-9 && (climb[1] - b).abs() < 1e-9,
            "{context}"
        );
        // The chart turns the way the face does: U then V counter-clockwise seen from outside.
        assert!(along[0] * climb[1] - along[1] * climb[0] > 0.0, "{context}");
        // And V is the height over the sine of the pitch.
        assert!(
            (uvs[2][1] - points[2].y / pitch.sin()).abs() < 1e-9,
            "{context}"
        );
        assert_eq!(project_uvs(points, UvMode::Slope), Some(uvs));
    }
}

#[test]
fn slope_uvs_match_triplanar_on_walls_and_flats() {
    let walls = [
        [
            DVec3::new(0.0, 0.0, 2.0),
            DVec3::new(3.0, 0.0, 2.0),
            DVec3::new(0.0, 2.0, 2.0),
        ],
        [
            DVec3::new(3.0, 0.0, -1.0),
            DVec3::new(0.0, 0.0, -1.0),
            DVec3::new(3.0, 2.0, -1.0),
        ],
        [
            DVec3::new(4.0, 0.0, 3.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(4.0, 2.0, 3.0),
        ],
        [
            DVec3::new(-1.0, 0.0, 0.0),
            DVec3::new(-1.0, 0.0, 3.0),
            DVec3::new(-1.0, 2.0, 0.0),
        ],
    ];
    for (points, outward) in walls
        .into_iter()
        .zip([DVec3::Z, -DVec3::Z, DVec3::X, -DVec3::X])
    {
        let face = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        assert!(face.abs_diff_eq(outward, 1e-12), "{face}");
        assert_eq!(slope_uvs(points), triplanar_uvs(points), "{outward}");
    }
    // One degree off level, up and down: inside the two-degree fallback.
    let tilt = 1.0_f64.to_radians().tan();
    let up = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.0, 2.0 * tilt, 2.0),
        DVec3::new(2.0, 0.0, 0.0),
    ];
    let down = [up[0], up[2], up[1]];
    for points in [up, down] {
        assert_eq!(slope_uvs(points), triplanar_uvs(points));
    }
    // Three degrees is a slope, and not Triplanar's.
    let tilt = 3.0_f64.to_radians().tan();
    let shallow = [
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.0, 2.0 * tilt, 2.0),
        DVec3::new(2.0, 0.0, 0.0),
    ];
    assert_ne!(slope_uvs(shallow), triplanar_uvs(shallow));
    // Degenerate and non-finite triangles map to nothing.
    assert_eq!(slope_uvs([DVec3::ZERO; 3]), None);
    assert_eq!(slope_uvs([DVec3::NAN, DVec3::X, DVec3::Y]), None);
}

#[test]
fn equal_pitches_put_one_course_at_one_height() {
    let pitch = 35.0_f64.to_radians();
    let heights = [0.0, 1.25, 2.5];
    let mut courses = Vec::new();
    for yaw in [0.4_f64, 2.3] {
        let (_, level, up) = plane(pitch, yaw);
        let origin = DVec3::new(3.0 * yaw, 0.0, -2.0 * yaw);
        let at = |h: f64, across: f64| origin + up * (h / pitch.sin()) + level * across;
        let points = [
            at(heights[0], 0.0),
            at(heights[1], 1.0),
            at(heights[2], -0.5),
        ];
        let uvs = slope_uvs(points).expect("maps");
        for (point, height) in points.iter().zip(heights) {
            assert!((point.y - height).abs() < 1e-12);
        }
        courses.push(uvs.map(|uv| uv[1]));
    }
    for (a, b) in courses[0].iter().zip(&courses[1]) {
        assert!((a - b).abs() < 1e-12, "{courses:?}");
    }
    assert!((courses[0][2] - 2.5 / pitch.sin()).abs() < 1e-12);
}
