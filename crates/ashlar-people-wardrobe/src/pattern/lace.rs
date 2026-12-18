//! An opening backed by cloth, with four pairs of bound eyelets and round laces.
//! Measure the already fitted rows. Fitting the trim to the body separately
//! makes the cords vary in thickness or sink into the panel on a fuller chest.

use super::{BODY_ROWS, PI, Panels, Point, TAU, Vec2, transfer_triangle_weights};
use glam::FloatExt;

const STRIDE: usize = 33;
const START: usize = BODY_ROWS - 6;
const ROWS: usize = 5;
const DROP: f32 = 0.12;

fn between(a: Point, b: Point, t: f32) -> Point {
    let (joints, weights) = transfer_triangle_weights(
        [0, 1, 1],
        [1. - t, t, 0.],
        &[a.joints, b.joints],
        &[a.weights, b.weights],
    );
    Point {
        p: a.p.lerp(b.p, t),
        joints,
        weights,
    }
}

/// Sample at a lateral distance from centre front, following each row of the cut.
fn across(row: &[Point], x: f32) -> Point {
    let half = STRIDE / 2;
    let mut a = row[half];
    for step in 1..=half {
        let b = row[if x < 0. { half - step } else { half + step }];
        if b.p.x.abs() >= x.abs() {
            return between(
                a,
                b,
                ((x.abs() - a.p.x.abs()) / (b.p.x.abs() - a.p.x.abs()).max(1e-6)).clamp(0., 1.),
            );
        }
        a = b;
    }
    a
}

pub(super) fn sew(upper: &[Point], trim: &mut Panels, cord: &mut Panels, scale: f32) {
    let rows = upper[START * STRIDE..].as_chunks::<STRIDE>().0;
    let mut run = [0.; ROWS + 1];
    for i in 1..=ROWS {
        run[i] = run[i - 1] + rows[i][STRIDE / 2].p.distance(rows[i - 1][STRIDE / 2].p);
    }
    let sample = |x: f32, t: f32, lift: f32| {
        let distance = t.clamp(0., 1.) * run[ROWS];
        let i = run.partition_point(|&v| v < distance).clamp(1, ROWS);
        let a = across(&rows[i - 1], x * scale);
        let b = across(&rows[i], x * scale);
        let mut pt = between(
            a,
            b,
            (distance - run[i - 1]) / (run[i] - run[i - 1]).max(1e-6),
        );
        pt.p.z += lift * scale;
        pt
    };

    // A dark backing taken from the ground between two lozenges.
    let slit = |t: f32| 0.003 + 0.007 * t;
    trim.patch(4, 16, false, |u, v| {
        (
            sample((2. * u - 1.) * (slit(v) + 0.001), v, 0.004),
            Vec2::new(0.09 + 0.02 * u, 0.21 + 0.05 * v),
        )
    });
    let eye_x = |t: f32| slit(t) + 0.004;
    for side in [-1., 1.] {
        trim.patch(5, 24, side < 0., |u, v| {
            let pt = sample(
                side * (slit(v) + 0.016 * u),
                v,
                0.005 + 0.001 * (PI * u).sin(),
            );
            (pt, Vec2::new(0.8 * v, u))
        });
        for row in 0..4 {
            let level = 0.1 + row as f32 * 0.26;
            let eye = side * eye_x(level);
            cord.grid(12, 5, false, |u, v| {
                let (sin, cos) = (u * TAU).sin_cos();
                let (up, out) = (v * TAU).sin_cos();
                let radius = 0.0028 + 0.00092 * out;
                sample(
                    eye + radius * cos,
                    level + sin * radius / DROP,
                    0.007 + up * 0.00092,
                )
            });
            if row == 3 {
                continue;
            }
            // Alternate the over and under cord at successive crossings.
            let over = (row % 2 == 0) == (side > 0.);
            cord.grid(12, 6, side > 0., |u, v| {
                let height = level + 0.26 * u;
                let (sin, cos) = (v * TAU).sin_cos();
                let along = (PI * u).sin();
                let lift = if over { 0.0055 } else { 0.002 };
                let px = eye.lerp(-side * eye_x(level + 0.26), u);
                sample(
                    px + 0.0015 * cos,
                    height + 0.008 * side * cos,
                    0.0065 + lift * along + 0.0015 * sin,
                )
            });
        }
    }
}
