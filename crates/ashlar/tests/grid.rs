//! Grid solids: every refusal by its path, a sheet and a shell that close
//! outward, coarser grids that keep their borders and their UVs, a UV field
//! that answers rest metres, and a building whose ladder coarsens its grid.

#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::cast_precision_loss)]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::grid::{crossing_triangles, rest_uvs, subsampled, tessellate};
use ashlar::{
    Building, Element, Geometry, GridBack, Instance, IntrinsicUvField, LodPolicy, Part, Shape,
    TriangleMesh,
};

/// A `columns` by `rows` sheet in the XZ plane, `step` apart, front facing +Y,
/// with a gentle wave so it is not flat.
fn sheet(columns: usize, rows: usize, step: f64) -> Vec<[f64; 3]> {
    (0..rows)
        .flat_map(|r| {
            (0..columns).map(move |c| {
                let (x, z) = (c as f64 * step, r as f64 * step);
                [x, 0.02 * (x * 3.0).sin() * (z * 2.0).cos(), z]
            })
        })
        .collect()
}

/// A pillow-like shell: the sheet's border as the seam, its inside raised on
/// the front and lowered on the back.
fn shell(columns: usize, rows: usize, step: f64) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let mut front = Vec::new();
    let mut back = Vec::new();
    for r in 0..rows {
        for c in 0..columns {
            let border = r == 0 || c == 0 || r + 1 == rows || c + 1 == columns;
            let (x, z) = (c as f64 * step, r as f64 * step);
            let lift = if border { 0.0 } else { 0.03 };
            front.push([x, lift, z]);
            back.push([x, -lift, z]);
        }
    }
    (front, back)
}

/// Every undirected edge twice, once each way, after unwelding.
fn assert_closed(mesh: &TriangleMesh, what: &str) {
    let mut copy = mesh.clone();
    copy.unweld();
    #[expect(clippy::cast_possible_truncation, reason = "nanometre keys")]
    let key = |p: DVec3| p.to_array().map(|v| (v * 1e9).round() as i64);
    let mut edges: BTreeMap<_, (i32, i32)> = BTreeMap::new();
    for tri in copy.positions.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (ka, kb) = (key(tri[a]), key(tri[b]));
            let entry = edges.entry((ka.min(kb), ka.max(kb))).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += if ka < kb { 1 } else { -1 };
        }
    }
    let open = edges.values().filter(|e| **e != (2, 0)).count();
    assert_eq!(open, 0, "{what}: {open} edges are not shared once each way");
    let volume: f64 = copy
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|[a, b, c]| a.dot(b.cross(*c)) / 6.0)
        .sum();
    assert!(volume > 0.0, "{what}: wound inward, volume {volume}");
}

fn refused(geometry: Geometry, path: &str) {
    let err = geometry.check().unwrap_err();
    assert_eq!(err.path, path, "{}", err.reason);
}

#[test]
fn every_refusal_names_its_field() {
    let good = sheet(4, 4, 0.1);
    let thin = GridBack::Thickness(0.002);
    refused(
        Geometry::grid(sheet(1, 4, 0.1), 1, thin.clone()),
        "geometry.columns",
    );
    let (front, back) = shell(4, 4, 0.1);
    refused(
        Geometry::grid(sheet(2, 4, 0.1), 2, GridBack::Surface(sheet(2, 4, 0.1))),
        "geometry.columns",
    );
    refused(
        Geometry::grid(good[..15].to_vec(), 4, thin.clone()),
        "geometry.points",
    );
    refused(
        Geometry::grid(good[..4].to_vec(), 4, thin.clone()),
        "geometry.points",
    );
    refused(
        Geometry::grid(sheet(200, 201, 0.01), 200, thin.clone()),
        "geometry.points",
    );
    let mut nan = good.clone();
    nan[5][1] = f64::NAN;
    refused(Geometry::grid(nan, 4, thin.clone()), "geometry.points");
    let mut short = good.clone();
    short[6] = [short[5][0] + 5e-5, short[5][1], short[5][2]];
    refused(Geometry::grid(short, 4, thin.clone()), "geometry.points");
    refused(
        Geometry::grid(good.clone(), 4, thin.clone()).with_grid_uvs(vec![[0.0, 0.0]; 3]),
        "geometry.uvs",
    );
    refused(
        Geometry::grid(good.clone(), 4, thin.clone()).with_grid_uvs(vec![[f64::INFINITY, 0.0]; 16]),
        "geometry.uvs",
    );
    refused(
        Geometry::cuboid([1.0; 3]).with_grid_uvs(vec![[0.0, 0.0]; 8]),
        "geometry.uvs",
    );
    refused(
        Geometry::grid(good.clone(), 4, GridBack::Thickness(0.0001)),
        "geometry.back",
    );
    refused(
        Geometry::grid(good.clone(), 4, GridBack::Thickness(0.2)),
        "geometry.back",
    );
    refused(
        Geometry::grid(front.clone(), 4, GridBack::Surface(back[..12].to_vec())),
        "geometry.back",
    );
    let mut open_seam = back.clone();
    open_seam[1][1] -= 1e-6;
    refused(
        Geometry::grid(front.clone(), 4, GridBack::Surface(open_seam)),
        "geometry.back",
    );
    let mut touching = back.clone();
    touching[5] = front[5];
    refused(
        Geometry::grid(front.clone(), 4, GridBack::Surface(touching)),
        "geometry.back",
    );
    // A grid inside a boolean is refused at its own path.
    refused(
        Geometry::cuboid([1.0; 3]).union(Geometry::grid(sheet(1, 4, 0.1), 1, thin)),
        "geometry.solids[1].columns",
    );
}

#[test]
fn a_four_by_four_sheet_closes_outward() {
    let points = sheet(4, 4, 0.1);
    let mesh = tessellate(&points, 4, &[], &GridBack::Thickness(0.003), 45.0).unwrap();
    assert_closed(&mesh, "sheet");
    // Nine cells, front and back, and a rim of twelve border edges.
    assert_eq!(mesh.triangle_count(), 9 * 2 * 2 + 12 * 2);
    // The front faces +Y: the normal at an inside point of the front leans up.
    let inside = DVec3::from_array(points[5]);
    let normal = mesh
        .positions
        .iter()
        .zip(&mesh.normals)
        .find(|(p, _)| p.distance(inside) < 1e-12)
        .unwrap()
        .1;
    assert!(normal.y > 0.9, "front normal {normal:?}");
    assert_eq!(crossing_triangles(&mesh.positions, &mesh.indices), None);
    Geometry::grid(points, 4, GridBack::Thickness(0.003))
        .check()
        .unwrap();
}

#[test]
fn a_shell_whose_borders_meet_closes_outward() {
    let (front, back) = shell(5, 4, 0.1);
    let mesh = tessellate(&front, 5, &[], &GridBack::Surface(back.clone()), 45.0).unwrap();
    assert_closed(&mesh, "shell");
    assert_eq!(mesh.triangle_count(), 4 * 3 * 2 * 2);
    Geometry::grid(front, 5, GridBack::Surface(back))
        .check()
        .unwrap();
}

#[test]
fn rest_uvs_are_the_polyline_lengths_of_the_first_row_and_column() {
    let points = sheet(3, 2, 0.1);
    let uvs = rest_uvs(&points, 3);
    let p = |i: usize| DVec3::from_array(points[i]);
    assert_eq!(uvs[0], [0.0, 0.0]);
    assert!((uvs[2][0] - (p(0).distance(p(1)) + p(1).distance(p(2)))).abs() < 1e-15);
    assert!((uvs[5][1] - p(0).distance(p(3))).abs() < 1e-15);
}

#[test]
fn subsampling_keeps_the_borders_and_changes_nothing_at_step_one() {
    let points = sheet(9, 7, 0.1);
    let uvs = rest_uvs(&points, 9);
    let back = GridBack::Thickness(0.004);
    let same = subsampled(&points, 9, &[], &back, 1);
    assert_eq!(same, (points.clone(), 9, Vec::new(), back.clone()));
    let (coarse, columns, coarse_uvs, coarse_back) = subsampled(&points, 9, &[], &back, 2);
    assert_eq!(columns, 5);
    assert_eq!(coarse.len(), 5 * 4);
    assert_eq!(coarse_back, back);
    // Corners and borders are the fine grid's own points.
    for (r, fr) in [(0, 0), (3, 6)] {
        for (c, fc) in [(0, 0), (4, 8)] {
            assert_eq!(coarse[r * 5 + c], points[fr * 9 + fc]);
            assert_eq!(coarse_uvs[r * 5 + c], uvs[fr * 9 + fc]);
        }
    }
    // A kept point keeps the UV it had on the fine grid, not one measured on
    // the coarser polyline.
    assert_eq!(coarse_uvs[5 + 1], uvs[2 * 9 + 2]);
    // A coarse grid of a shell thins its back alike, so the seam still meets.
    let (front, shell_back) = shell(9, 7, 0.1);
    let (f, c, _, b) = subsampled(&front, 9, &[], &GridBack::Surface(shell_back), 4);
    let mesh = tessellate(&f, c, &[], &b, 45.0).unwrap();
    assert_closed(&mesh, "coarse shell");
    // Never fewer than three a side.
    let (_, c, _, _) = subsampled(&front, 9, &[], &GridBack::Thickness(0.004), 8);
    assert_eq!(c, 3);
}

#[test]
fn the_uv_field_answers_rest_metres_on_the_surface() {
    // Give the sheet UVs that are not its own lengths, so the field has to
    // carry them rather than measure them.
    let points = sheet(6, 5, 0.1);
    let uvs: Vec<[f64; 2]> = (0..30)
        .map(|i: i32| [f64::from(i % 6) * 0.25 + 1.0, f64::from(i / 6) * 0.5])
        .collect();
    let field = IntrinsicUvField::from_grid(&points, 6, &uvs, &GridBack::Thickness(0.003)).unwrap();
    // A small triangle inside cell (2, 3) on the front, as a union with
    // something else might leave it, read back at its corners.
    let p = |r: usize, c: usize| DVec3::from_array(points[r * 6 + c]);
    let u = |r: usize, c: usize| uvs[r * 6 + c];
    for (a, b, c) in [((2, 3), (3, 3), (3, 4)), ((1, 1), (2, 1), (2, 2))] {
        let tri = [p(a.0, a.1), p(b.0, b.1), p(c.0, c.1)];
        // Order the corners as the front faces.
        let got = field.project_local_triangle(tri).unwrap();
        for (k, (r, cc)) in [a, b, c].into_iter().enumerate() {
            let want = u(r, cc);
            assert!(
                (got[k][0] - want[0]).abs() < 1e-6 && (got[k][1] - want[1]).abs() < 1e-6,
                "corner {k}: {:?} against {want:?}",
                got[k]
            );
        }
    }
    // Inside a triangle the field interpolates the rest metres.
    let mid = (p(2, 3) + p(3, 3) + p(3, 4)) / 3.0;
    let tiny = [
        mid,
        mid + (p(3, 3) - p(2, 3)) * 0.01,
        mid + (p(3, 4) - p(2, 3)) * 0.01,
    ];
    let got = field.project_local_triangle(tiny).unwrap();
    let want = [
        (u(2, 3)[0] + u(3, 3)[0] + u(3, 4)[0]) / 3.0,
        (u(2, 3)[1] + u(3, 3)[1] + u(3, 4)[1]) / 3.0,
    ];
    assert!((got[0][0] - want[0]).abs() < 1e-6 && (got[0][1] - want[1]).abs() < 1e-6);
}

#[test]
fn the_ladder_coarsens_a_grid_in_a_building() {
    let points = sheet(21, 21, 0.05);
    let part = Part::builder("cloth")
        .element(Element::new(
            "sheet",
            Geometry::grid(points, 21, GridBack::Thickness(0.004)),
            "linen",
        ))
        .build()
        .unwrap();
    let building = Building::builder("test:cloth")
        .part(part)
        .material("linen", "test:linen")
        .instance(Instance::new("cloth", "cloth"))
        .build()
        .unwrap();
    let columns_at = |policy: &LodPolicy| -> Option<(u32, usize)> {
        let level = building.simplified(policy).unwrap()?;
        let element = &level.part("cloth")?.elements[0];
        let Shape::Grid {
            points, columns, ..
        } = &element.geometry.shape
        else {
            panic!("still a grid");
        };
        Some((*columns, points.len()))
    };
    let ladder = LodPolicy::ladder();
    assert_eq!(columns_at(&ladder[0]), Some((21, 21 * 21)));
    assert_eq!(columns_at(&ladder[1]), Some((11, 11 * 11)));
    // A one-metre sheet is under level 2's 1.5 m feature size and goes.
    assert_eq!(columns_at(&ladder[2]), None);
    let quarter = LodPolicy {
        segment_scale: 0.25,
        ..LodPolicy::full(None)
    };
    assert_eq!(columns_at(&quarter), Some((6, 6 * 6)));
}
