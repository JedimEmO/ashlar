//! The cushion shell is held to the shape a pillow or a mattress needs: closed,
//! as thick as asked at the middle, its seam where it says, its tufts as deep
//! as asked, within the triangle figures the bed family spends, the same
//! bytes twice, and every bad field refused by path.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::grid::{crossing_triangles, tessellate};
use ashlar::{Geometry, GridBack, Shape};
use ashlar_cloth::{CushionSpec, Dent, cushion};

/// The bed's pillow: 60 x 40 x 14 cm, pinch 0.5, fullness 0.45, 2 cm.
fn pillow() -> CushionSpec {
    CushionSpec {
        size: [0.6, 0.4],
        height: 0.14,
        pinch: 0.5,
        fullness: 0.45,
        resolution: 0.02,
        ..CushionSpec::default()
    }
}

/// The bed's mattress: 1.40 x 1.95 x 0.2 m, a boxed seam at 0.85 of the
/// height, fullness 0.9, tufts on a 30 cm grid, 4 cm.
fn mattress() -> CushionSpec {
    CushionSpec {
        size: [1.4, 1.95],
        corner: 0.06,
        height: 0.2,
        edge: 0.17,
        fullness: 0.9,
        pinch: 0.0,
        tufts: (0..4)
            .flat_map(|i| {
                (0..6).map(move |j| [-0.45 + 0.3 * f64::from(i), -0.75 + 0.3 * f64::from(j)])
            })
            .collect(),
        tuft_depth: 0.012,
        resolution: 0.04,
        ..CushionSpec::default()
    }
}

fn grid(geometry: &Geometry) -> (&[[f64; 3]], usize, &[[f64; 2]], &[[f64; 3]]) {
    let Shape::Grid {
        points,
        columns,
        uvs,
        back: GridBack::Surface(back),
    } = &geometry.shape
    else {
        panic!("a cushion is a grid with a back surface");
    };
    (points, *columns as usize, uvs, back)
}

fn mesh(geometry: &Geometry) -> ashlar::TriangleMesh {
    let Shape::Grid {
        points,
        columns,
        uvs,
        back,
    } = &geometry.shape
    else {
        panic!("a cushion is a grid");
    };
    tessellate(points, *columns as usize, uvs, back, 45.0).unwrap()
}

#[test]
fn two_cushions_of_one_spec_are_the_same_bytes() {
    let spec = CushionSpec {
        wrinkle: 0.003,
        seed: 11,
        ..pillow()
    };
    let (a, seam_a) = cushion(&spec).unwrap();
    let (b, seam_b) = cushion(&spec).unwrap();
    assert_eq!(
        ron::to_string(&a).unwrap(),
        ron::to_string(&b).unwrap(),
        "same spec, same grid"
    );
    assert_eq!(seam_a, seam_b);
    let (c, _) = cushion(&CushionSpec { seed: 12, ..spec }).unwrap();
    assert_ne!(ron::to_string(&a).unwrap(), ron::to_string(&c).unwrap());
}

#[test]
fn a_cushion_is_a_closed_outward_shell_that_does_not_cross_itself() {
    for spec in [pillow(), mattress()] {
        let (geometry, _) = cushion(&spec).unwrap();
        geometry.check().unwrap();
        let mut mesh = mesh(&geometry);
        assert_eq!(crossing_triangles(&mesh.positions, &mesh.indices), None);
        mesh.unweld();
        #[expect(clippy::cast_possible_truncation, reason = "nanometre keys")]
        let key = |p: DVec3| p.to_array().map(|v| (v * 1e9).round() as i64);
        let mut edges: BTreeMap<_, (i32, i32)> = BTreeMap::new();
        for tri in mesh.positions.as_chunks::<3>().0 {
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (ka, kb) = (key(tri[a]), key(tri[b]));
                let entry = edges.entry((ka.min(kb), ka.max(kb))).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += if ka < kb { 1 } else { -1 };
            }
        }
        assert!(
            edges.values().all(|&e| e == (2, 0)),
            "every edge twice, once each way"
        );
        // Outward: the signed volume is positive and about the box it fills.
        let volume: f64 = mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[a, b, c]| a.dot(b.cross(*c)) / 6.0)
            .sum();
        let full = spec.size[0] * spec.size[1] * spec.height;
        assert!(
            volume > 0.3 * full && volume < full,
            "volume {volume} against the box's {full}"
        );
    }
}

#[test]
fn the_seam_path_runs_along_the_seam() {
    let (geometry, seam) = cushion(&pillow()).unwrap();
    let (points, columns, _, back) = grid(&geometry);
    let rows = points.len() / columns;
    assert_eq!(seam.len(), 2 * (rows + columns) - 4);
    for p in &seam {
        let i = points.iter().position(|q| q == p).unwrap();
        let (r, c) = (i / columns, i % columns);
        assert!(r == 0 || c == 0 || r + 1 == rows || c + 1 == columns);
        assert_eq!(back[i], *p, "the bottom meets the top there");
    }
    // Consecutive seam points are neighbours, so a sweep along it is a ring.
    for k in 0..seam.len() {
        let (a, b) = (
            DVec3::from_array(seam[k]),
            DVec3::from_array(seam[(k + 1) % seam.len()]),
        );
        assert!(a.distance(b) < 0.09, "seam step {k} is {} m", a.distance(b));
    }
}

#[test]
fn the_middle_is_as_thick_as_asked() {
    for spec in [
        pillow(),
        CushionSpec {
            tufts: Vec::new(),
            ..mattress()
        },
    ] {
        let (geometry, _) = cushion(&spec).unwrap();
        let (points, _, _, back) = grid(&geometry);
        let middle = points
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (a[0].hypot(a[2])).total_cmp(&b[0].hypot(b[2])))
            .map(|(i, _)| i)
            .unwrap();
        let thickness = points[middle][1] - back[middle][1];
        assert!(
            (thickness - spec.height).abs() <= 1e-3,
            "{} m thick at the middle, asked {}",
            thickness,
            spec.height
        );
        let lowest = back.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        assert!(lowest.abs() < 1e-12, "the bottom is at {lowest}");
    }
}

#[test]
fn a_tuft_pulls_the_top_in_by_its_depth() {
    let tufted = mattress();
    let flat = CushionSpec {
        tuft_depth: 0.0,
        ..mattress()
    };
    let (a, _) = cushion(&tufted).unwrap();
    let (b, _) = cushion(&flat).unwrap();
    let (pa, columns, _, _) = grid(&a);
    let (pb, columns_b, _, _) = grid(&b);
    assert_eq!(columns, columns_b, "the tufts' lines are there either way");
    for tuft in &tufted.tufts {
        let i = pa
            .iter()
            .position(|p| (p[0] - tuft[0]).abs() < 1e-9 && (p[2] - tuft[1]).abs() < 1e-9)
            .expect("a grid line runs through every tuft");
        let dip = pb[i][1] - pa[i][1];
        assert!(
            (dip - tufted.tuft_depth).abs() < 1e-9,
            "the tuft at {tuft:?} dips {dip}"
        );
    }
}

#[test]
fn a_dent_lowers_the_top_and_leaves_the_bottom() {
    let dented = CushionSpec {
        dents: vec![Dent {
            at: [0.05, 0.0],
            radius: 0.12,
            depth: 0.04,
        }],
        pinch: 0.0,
        ..pillow()
    };
    let (a, _) = cushion(&dented).unwrap();
    let (pa, _, _, back) = grid(&a);
    let i = pa
        .iter()
        .position(|p| (p[0] - 0.05).abs() < 1e-9 && p[2].abs() < 1e-9)
        .expect("a grid line runs through the dent");
    let thickness = pa[i][1] - back[i][1];
    assert!(thickness < 0.14 - 0.035, "{thickness} m thick in the dent");
}

#[test]
fn the_pillow_and_the_mattress_stay_within_the_beds_triangle_figures() {
    // The design's figures: a 60 x 40 cm pillow at 2 cm is about 1,000
    // triangles and a 1.40 x 1.95 m mattress at 4 cm about 1,500.
    for (spec, ceiling, name) in [(pillow(), 1_100, "pillow"), (mattress(), 1_800, "mattress")] {
        let (geometry, _) = cushion(&spec).unwrap();
        let triangles = mesh(&geometry).triangle_count();
        println!("{name}: {triangles} triangles");
        assert!(triangles <= ceiling, "{name} is {triangles} triangles");
        assert!(
            triangles >= ceiling / 4,
            "{name} is only {triangles} triangles"
        );
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "one case a field, read as a table")]
fn every_refusal_names_its_field() {
    let base = pillow();
    let cases: Vec<(CushionSpec, &str)> = vec![
        (
            CushionSpec {
                size: [-1.0, 0.4],
                ..base.clone()
            },
            "cushion.size",
        ),
        (
            CushionSpec {
                resolution: 0.001,
                ..base.clone()
            },
            "cushion.resolution",
        ),
        (
            CushionSpec {
                corner: 0.3,
                ..base.clone()
            },
            "cushion.corner",
        ),
        (
            CushionSpec {
                height: 0.0,
                ..base.clone()
            },
            "cushion.height",
        ),
        (
            CushionSpec {
                edge: 0.2,
                ..base.clone()
            },
            "cushion.edge",
        ),
        (
            CushionSpec {
                fullness: 1.5,
                ..base.clone()
            },
            "cushion.fullness",
        ),
        (
            CushionSpec {
                pinch: -0.1,
                ..base.clone()
            },
            "cushion.pinch",
        ),
        (
            CushionSpec {
                dents: vec![
                    Dent {
                        at: [0.0, 0.0],
                        radius: 0.1,
                        depth: 0.02,
                    },
                    Dent {
                        at: [0.5, 0.0],
                        radius: 0.1,
                        depth: 0.02,
                    },
                ],
                ..base.clone()
            },
            "cushion.dents[1]",
        ),
        (
            CushionSpec {
                tufts: vec![[0.0, 0.3]],
                ..base.clone()
            },
            "cushion.tufts[0]",
        ),
        (
            CushionSpec {
                tuft_depth: 0.1,
                ..base.clone()
            },
            "cushion.tuft_depth",
        ),
        (
            CushionSpec {
                slump: 10.0,
                ..base.clone()
            },
            "cushion.slump",
        ),
        (
            CushionSpec {
                wrinkle: 0.1,
                ..base.clone()
            },
            "cushion.wrinkle",
        ),
    ];
    for (spec, path) in cases {
        let err = cushion(&spec).unwrap_err();
        assert_eq!(err.path, path, "{}", err.reason);
    }
}
