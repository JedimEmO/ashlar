//! Grid solids: a cloth, a page, a cover or a cushion given as a grid of
//! points, and the closed mesh, the coarser grids and the UV field a backend
//! builds from one.
//!
//! A [`Shape::Grid`](crate::Shape::Grid) stores points, not a simulation. A
//! generator such as a cloth solver writes them once, and from then on the
//! kernel, the cache key and the level-of-detail ladder see plain data.
//!
//! The front is the points as given, row-major, `columns` to a row. The front
//! normal of the cell at row `r` and column `c` is
//! `(p[r+1][c] - p[r][c]) x (p[r][c+1] - p[r][c])`, so a sheet whose columns
//! run along +X and whose rows run along +Z faces +Y. The back is either the
//! front pushed back along its vertex normals by a thickness, closed by a rim
//! round the border, or a second grid whose border is the front's border.
//!
//! Every cell is split along its shorter diagonal, so a fold's ridge follows
//! the cloth, except a cell at a corner of the grid, which is split through
//! that corner so that no triangle of a shell has three border points. UVs are
//! rest-space metres: the ones given, or the polyline lengths of the first row
//! and the first column. The back takes the front's UVs; a rim takes the
//! border's arc length along U and the thickness across it along V.
#![allow(
    clippy::many_single_char_names,
    reason = "triangle corners and barycentric weights, named as the geometry texts name them"
)]

use std::collections::BTreeMap;
use std::ops::Range;

use glam::DVec3;

use crate::geometry::GridBack;
use crate::{FaceSource, TriangleMesh, ValidationError, require};

/// Most points one grid may hold, front and back together.
pub const MAX_GRID_POINTS: usize = 40_000;
/// Thinnest sheet, metres. The kernel's tolerance is in that range.
pub const MIN_GRID_THICKNESS: f64 = 0.0005;
/// Thickest sheet, metres.
pub const MAX_GRID_THICKNESS: f64 = 0.1;
/// Shortest edge between two neighbouring points of a grid, metres.
pub const MIN_GRID_EDGE: f64 = 1e-4;
/// How far a shell's back border may stand from the front's, metres.
const SEAM_TOLERANCE: f64 = 1e-9;

/// Check a grid's fields, each refusal at its own field under `path`.
#[allow(
    clippy::too_many_lines,
    reason = "every field of a grid, each refused at its own path"
)]
pub(crate) fn validate(
    points: &[[f64; 3]],
    columns: u32,
    uvs: &[[f64; 2]],
    back: &GridBack,
    path: &str,
) -> Result<(), ValidationError> {
    if points.is_empty() && columns == 0 && !uvs.is_empty() {
        return require(
            false,
            &format!("{path}.uvs"),
            "grid UVs were given to a geometry that is not a grid",
        );
    }
    let shell = matches!(back, GridBack::Surface(_));
    let least = if shell { 3 } else { 2 };
    require(
        columns as usize >= least,
        &format!("{path}.columns"),
        if shell {
            "a grid closed by a second surface needs at least 3 columns"
        } else {
            "a grid needs at least 2 columns"
        },
    )?;
    let columns = columns as usize;
    let at = format!("{path}.points");
    require(
        points.len().is_multiple_of(columns),
        &at,
        "grid points must be a whole number of rows of `columns` points",
    )?;
    let rows = points.len() / columns;
    require(
        rows >= least,
        &at,
        if shell {
            "a grid closed by a second surface needs at least 3 rows"
        } else {
            "a grid needs at least 2 rows"
        },
    )?;
    let back_points = match back {
        GridBack::Surface(back) => back.len(),
        GridBack::Thickness(_) => 0,
    };
    require(
        points.len() + back_points <= MAX_GRID_POINTS,
        &at,
        "grid holds more than the 40000 points one grid may have, front and back together",
    )?;
    require(
        points.iter().flatten().all(|v| v.is_finite()),
        &at,
        "grid points must be finite",
    )?;
    short_edge(points, columns).map_or(Ok(()), |(r, c)| {
        require(
            false,
            &at,
            &format!("the grid has an edge under 0.1 mm at row {r}, column {c}"),
        )
    })?;
    let uv_at = format!("{path}.uvs");
    require(
        uvs.is_empty() || uvs.len() == points.len(),
        &uv_at,
        "grid UVs must be empty or one for every point",
    )?;
    require(
        uvs.iter().flatten().all(|v| v.is_finite()),
        &uv_at,
        "grid UVs must be finite",
    )?;
    let back_at = format!("{path}.back");
    match back {
        GridBack::Thickness(thickness) => require(
            thickness.is_finite() && (MIN_GRID_THICKNESS..=MAX_GRID_THICKNESS).contains(thickness),
            &back_at,
            "grid thickness must be finite and in 0.0005 to 0.1 m",
        ),
        GridBack::Surface(back) => {
            require(
                back.len() == points.len(),
                &back_at,
                "the back surface must have as many points as the front",
            )?;
            require(
                back.iter().flatten().all(|v| v.is_finite()),
                &back_at,
                "the back surface's points must be finite",
            )?;
            for (i, (front, back)) in points.iter().zip(back).enumerate() {
                let gap = DVec3::from_array(*front).distance(DVec3::from_array(*back));
                let (r, c) = (i / columns, i % columns);
                if on_border(r, c, rows, columns) {
                    require(
                        gap <= SEAM_TOLERANCE,
                        &back_at,
                        &format!(
                            "the back surface's border must equal the front's; row {r}, column {c} is {gap} m off"
                        ),
                    )?;
                } else {
                    require(
                        gap >= MIN_GRID_THICKNESS,
                        &back_at,
                        &format!(
                            "the back surface must stand at least 0.5 mm off the front inside the border; row {r}, column {c} is {gap} m off"
                        ),
                    )?;
                }
            }
            short_edge(back, columns).map_or(Ok(()), |(r, c)| {
                require(
                    false,
                    &back_at,
                    &format!("the back surface has an edge under 0.1 mm at row {r}, column {c}"),
                )
            })
        }
    }
}

/// The first point, as `(row, column)`, whose edge to its next neighbour along
/// the row or down the column is under [`MIN_GRID_EDGE`].
fn short_edge(points: &[[f64; 3]], columns: usize) -> Option<(usize, usize)> {
    let at = |i: usize| DVec3::from_array(points[i]);
    for i in 0..points.len() {
        let (r, c) = (i / columns, i % columns);
        let along_row = c + 1 < columns && at(i).distance(at(i + 1)) < MIN_GRID_EDGE;
        let down_column =
            i + columns < points.len() && at(i).distance(at(i + columns)) < MIN_GRID_EDGE;
        if along_row || down_column {
            return Some((r, c));
        }
    }
    None
}

fn on_border(r: usize, c: usize, rows: usize, columns: usize) -> bool {
    r == 0 || c == 0 || r + 1 == rows || c + 1 == columns
}

/// Rest-space UVs derived from the grid itself: column `c` takes the length
/// of the first row's polyline up to it along U, and row `r` the length of
/// the first column's up to it along V, both in metres.
#[must_use]
pub fn rest_uvs(points: &[[f64; 3]], columns: usize) -> Vec<[f64; 2]> {
    if columns == 0 || points.is_empty() {
        return Vec::new();
    }
    let rows = points.len() / columns;
    let at = |i: usize| DVec3::from_array(points[i]);
    let mut u = vec![0.0; columns];
    for c in 1..columns {
        u[c] = u[c - 1] + at(c).distance(at(c - 1));
    }
    let mut v = vec![0.0; rows];
    for r in 1..rows {
        v[r] = v[r - 1] + at(r * columns).distance(at((r - 1) * columns));
    }
    (0..rows * columns)
        .map(|i| [u[i % columns], v[i / columns]])
        .collect()
}

/// The closed mesh of a grid solid: front, back and rim (or seam),
/// outward-wound, every vertex carrying its rest-space UV, the rim's U the
/// border's arc length and V the thickness across it. Creased at
/// `sharp_angle` degrees as a loft is.
///
/// # Errors
///
/// A description when the grid is malformed or a triangle is degenerate.
/// [`Geometry::check`](crate::Geometry::check) refuses the first by path.
pub fn tessellate(
    points: &[[f64; 3]],
    columns: usize,
    uvs: &[[f64; 2]],
    back: &GridBack,
    sharp_angle: f64,
) -> Result<TriangleMesh, String> {
    GridSurface::new(points, columns, uvs, back)?.tessellate(sharp_angle)
}

/// Every `step`th row and column, the borders always kept, at least three a
/// side: the grid a coarser level draws. Used by the level-of-detail rule with
/// `step = round(1 / segment_scale)`.
///
/// Derived UVs are written out before the grid is thinned, so a kept point
/// keeps the UV it had on the fine grid. A `step` of 1 or less returns the
/// grid as it is.
#[must_use]
pub fn subsampled(
    points: &[[f64; 3]],
    columns: usize,
    uvs: &[[f64; 2]],
    back: &GridBack,
    step: usize,
) -> (Vec<[f64; 3]>, usize, Vec<[f64; 2]>, GridBack) {
    if step <= 1 || columns == 0 || points.is_empty() || !points.len().is_multiple_of(columns) {
        return (points.to_vec(), columns, uvs.to_vec(), back.clone());
    }
    let rows = points.len() / columns;
    let keep_rows = kept(rows, step);
    let keep_columns = kept(columns, step);
    let full_uvs = if uvs.is_empty() {
        rest_uvs(points, columns)
    } else {
        uvs.to_vec()
    };
    let pick = |source: &[[f64; 3]]| -> Vec<[f64; 3]> {
        keep_rows
            .iter()
            .flat_map(|&r| keep_columns.iter().map(move |&c| source[r * columns + c]))
            .collect()
    };
    let new_uvs = keep_rows
        .iter()
        .flat_map(|&r| keep_columns.iter().map(move |&c| (r, c)))
        .map(|(r, c)| full_uvs[r * columns + c])
        .collect();
    let new_back = match back {
        GridBack::Thickness(t) => GridBack::Thickness(*t),
        GridBack::Surface(back) if back.len() == points.len() => GridBack::Surface(pick(back)),
        GridBack::Surface(back) => GridBack::Surface(back.clone()),
    };
    (pick(points), keep_columns.len(), new_uvs, new_back)
}

/// The indices kept of `count` when every `step`th is: the first, every
/// `step`th after it and the last, and never fewer than three when there were
/// three.
fn kept(count: usize, step: usize) -> Vec<usize> {
    let mut out: Vec<usize> = (0..count).step_by(step).collect();
    if out.last() != Some(&(count - 1)) {
        // The last kept index before the border would leave a sliver of a
        // cell; drop it when it sits closer to the border than half a step.
        if let Some(&last) = out.last()
            && out.len() > 1
            && count - 1 - last < step.div_ceil(2)
        {
            out.pop();
        }
        out.push(count - 1);
    }
    if out.len() < 3 && count >= 3 {
        out = vec![0, (count - 1) / 2, count - 1];
    }
    out
}

/// Which face of a grid solid a triangle belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Facet {
    Front,
    Back,
    Rim,
}

#[derive(Clone, Copy, Debug)]
struct GridTriangle {
    corners: [u32; 3],
    uvs: [[f64; 2]; 3],
    normal: DVec3,
    facet: Facet,
}

/// A grid solid's surface before meshing: the indexed triangles both the
/// direct tessellation and the UV field are built from, so the two cannot
/// disagree.
#[derive(Clone, Debug)]
struct GridSurface {
    positions: Vec<DVec3>,
    triangles: Vec<GridTriangle>,
    /// Runs of triangles that lie together, each with its bounding box, so a
    /// lookup visits the nearest few first.
    bands: Vec<(Range<usize>, DVec3, DVec3)>,
    /// The border's length in metres: the U the rim's seam jumps by. Zero for
    /// a shell, which has no rim.
    rim_length: f64,
}

impl GridSurface {
    #[allow(
        clippy::too_many_lines,
        reason = "builds the front, the back and the rim of both kinds of grid in one pass"
    )]
    fn new(
        points: &[[f64; 3]],
        columns: usize,
        uvs: &[[f64; 2]],
        back: &GridBack,
    ) -> Result<Self, String> {
        if columns < 2 || points.len() < 2 * columns || !points.len().is_multiple_of(columns) {
            return Err("grid needs at least two rows of at least two points".into());
        }
        let rows = points.len() / columns;
        let count = points.len();
        let uv: Vec<[f64; 2]> = if uvs.is_empty() {
            rest_uvs(points, columns)
        } else if uvs.len() == count {
            uvs.to_vec()
        } else {
            return Err("grid UVs must be empty or one for every point".into());
        };
        let front: Vec<DVec3> = points.iter().copied().map(DVec3::from_array).collect();
        let mut positions = front.clone();
        // The index of each point's twin on the back.
        let mut twin: Vec<u32> = Vec::with_capacity(count);
        let index = |i: usize| u32::try_from(i).map_err(|e| e.to_string());
        let thickness = match back {
            GridBack::Thickness(thickness) => {
                let normals = vertex_normals(&front, rows, columns)?;
                for (i, (p, n)) in front.iter().zip(&normals).enumerate() {
                    positions.push(*p - *n * *thickness);
                    twin.push(index(count + i)?);
                }
                Some(*thickness)
            }
            GridBack::Surface(back) => {
                if back.len() != count || rows < 3 || columns < 3 {
                    return Err("a grid's back surface must match its front".into());
                }
                for (i, b) in back.iter().enumerate() {
                    if on_border(i / columns, i % columns, rows, columns) {
                        twin.push(index(i)?);
                    } else {
                        twin.push(index(positions.len())?);
                        positions.push(DVec3::from_array(*b));
                    }
                }
                None
            }
        };
        let mut triangles = Vec::with_capacity(4 * count);
        let mut bands = Vec::with_capacity(rows + count / 16);
        let push = |triangles: &mut Vec<GridTriangle>,
                    positions: &[DVec3],
                    corners: [u32; 3],
                    uvs: [[f64; 2]; 3],
                    facet: Facet| {
            let [a, b, c] = corners.map(|i| positions[i as usize]);
            triangles.push(GridTriangle {
                corners,
                uvs,
                normal: (b - a).cross(c - a).normalize_or_zero(),
                facet,
            });
        };
        for r in 0..rows - 1 {
            let start = triangles.len();
            for c in 0..columns - 1 {
                let quad = [
                    r * columns + c,
                    r * columns + c + 1,
                    (r + 1) * columns + c + 1,
                    (r + 1) * columns + c,
                ];
                let corner = [
                    r == 0 && c == 0,
                    r == 0 && c + 2 == columns,
                    r + 2 == rows && c + 2 == columns,
                    r + 2 == rows && c == 0,
                ];
                let mut front_choice = true;
                for (facet, ids) in [
                    (
                        Facet::Front,
                        quad.map(|i| u32::try_from(i).unwrap_or(u32::MAX)),
                    ),
                    (Facet::Back, quad.map(|i| twin[i])),
                ] {
                    let [a, b, cc, d] = ids;
                    let [ua, ub, uc, ud] = quad.map(|i| uv[i]);
                    let at = |i: u32| positions[i as usize];
                    // Through a grid corner when the cell has one; otherwise
                    // along the shorter diagonal. A sheet's back follows its
                    // front's diagonal: split the other way, a cell far from
                    // flat would cross its own front within the thickness.
                    let through_a = if corner[0] || corner[2] {
                        true
                    } else if corner[1] || corner[3] {
                        false
                    } else if facet == Facet::Back && thickness.is_some() {
                        front_choice
                    } else {
                        at(a).distance_squared(at(cc)) <= at(b).distance_squared(at(d))
                    };
                    if facet == Facet::Front {
                        front_choice = through_a;
                    }
                    let tris = if through_a {
                        [([a, d, cc], [ua, ud, uc]), ([a, cc, b], [ua, uc, ub])]
                    } else {
                        [([a, d, b], [ua, ud, ub]), ([b, d, cc], [ub, ud, uc])]
                    };
                    for (corners, uvs) in tris {
                        let (corners, uvs) = if facet == Facet::Back {
                            (
                                [corners[0], corners[2], corners[1]],
                                [uvs[0], uvs[2], uvs[1]],
                            )
                        } else {
                            (corners, uvs)
                        };
                        push(&mut triangles, &positions, corners, uvs, facet);
                    }
                }
            }
            bands.push(start..triangles.len());
        }
        let mut rim_length = 0.0;
        if let Some(thickness) = thickness {
            let ring = border_loop(rows, columns);
            let mut arc = 0.0;
            let mut start = triangles.len();
            for k in 0..ring.len() {
                let i = ring[k];
                let j = ring[(k + 1) % ring.len()];
                let length = front[i].distance(front[j]);
                let (u0, u1) = (arc, arc + length);
                let (fi, fj) = (index(i)?, index(j)?);
                let (bi, bj) = (twin[i], twin[j]);
                push(
                    &mut triangles,
                    &positions,
                    [fj, fi, bi],
                    [[u1, 0.0], [u0, 0.0], [u0, thickness]],
                    Facet::Rim,
                );
                push(
                    &mut triangles,
                    &positions,
                    [fj, bi, bj],
                    [[u1, 0.0], [u0, thickness], [u1, thickness]],
                    Facet::Rim,
                );
                arc = u1;
                if (k + 1) % 16 == 0 {
                    bands.push(start..triangles.len());
                    start = triangles.len();
                }
            }
            if start < triangles.len() {
                bands.push(start..triangles.len());
            }
            rim_length = arc;
        }
        let bands = bands
            .into_iter()
            .map(|range| {
                let (lo, hi) = triangles[range.clone()]
                    .iter()
                    .flat_map(|t| t.corners)
                    .map(|i| positions[i as usize])
                    .fold(
                        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
                        |(lo, hi), p| (lo.min(p), hi.max(p)),
                    );
                (range, lo, hi)
            })
            .collect();
        Ok(Self {
            positions,
            triangles,
            bands,
            rim_length,
        })
    }

    fn indices(&self) -> Vec<u32> {
        self.triangles.iter().flat_map(|t| t.corners).collect()
    }

    fn tessellate(&self, sharp_angle: f64) -> Result<TriangleMesh, String> {
        let indices = self.indices();
        let normals = crate::shade_normals(&self.positions, &indices, sharp_angle)
            .ok_or_else(|| "grid has a degenerate triangle".to_string())?;
        let mut mesh = TriangleMesh::default();
        for (tri, normals) in self.triangles.iter().zip(normals) {
            let pts = tri.corners.map(|i| self.positions[i as usize]);
            mesh.push_triangle(pts, normals, tri.uvs, FaceSource::BODY);
        }
        mesh.weld(crate::WELD_TOLERANCE);
        Ok(mesh)
    }

    /// The UV of the point of this surface nearest `point`, preferring, among
    /// triangles about as near, the one facing the way `face_normal` does, so
    /// a corner on the rim's edge takes the rim's UV for a rim face and the
    /// front's for a front face. Bands are searched nearest box first and the
    /// search stops once no box can hold a nearer triangle.
    fn lookup(&self, point: DVec3, face_normal: DVec3) -> ([f64; 2], Facet, f64) {
        const NEAR: f64 = 2e-6;
        let lower: Vec<f64> = self
            .bands
            .iter()
            .map(|(_, lo, hi)| point.distance(point.clamp(*lo, *hi)))
            .collect();
        let mut order: Vec<usize> = (0..self.bands.len()).collect();
        order.sort_by(|&a, &b| lower[a].total_cmp(&lower[b]).then(a.cmp(&b)));
        let mut best = (f64::INFINITY, -2.0, [0.0, 0.0], Facet::Front);
        for band in order {
            if lower[band] > best.0 + NEAR {
                break;
            }
            for tri in &self.triangles[self.bands[band].0.clone()] {
                let [a, b, c] = tri.corners.map(|i| self.positions[i as usize]);
                let (closest, bary) = closest_on_triangle(point, a, b, c);
                let dist = closest.distance(point);
                let align = tri.normal.dot(face_normal);
                if dist < best.0 - NEAR || (dist <= best.0 + NEAR && align > best.1) {
                    let uv = [0, 1].map(|k| {
                        tri.uvs[0][k] * bary[0] + tri.uvs[1][k] * bary[1] + tri.uvs[2][k] * bary[2]
                    });
                    best = (dist.min(best.0), align, uv, tri.facet);
                }
            }
        }
        (best.2, best.3, best.0)
    }

    fn project(&self, local_pts: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
        let face_normal = (local_pts[1] - local_pts[0])
            .cross(local_pts[2] - local_pts[0])
            .try_normalize()?;
        let looked = local_pts.map(|p| self.lookup(p, face_normal));
        let mut uvs = looked.map(|(uv, _, _)| uv);
        // A rim triangle across the place the border loop closes reads one
        // corner at the loop's end and another at its start.
        if self.rim_length > 0.0 && looked.iter().all(|(_, facet, _)| *facet == Facet::Rim) {
            let max_u = uvs.iter().map(|uv| uv[0]).fold(f64::NEG_INFINITY, f64::max);
            for uv in &mut uvs {
                if max_u - uv[0] > 0.5 * self.rim_length {
                    uv[0] += self.rim_length;
                }
            }
        }
        uvs.iter().flatten().all(|v| v.is_finite()).then_some(uvs)
    }
}

/// The front's border as one loop, in the direction the front's own border
/// edges run: down the first column, along the last row, back up the last
/// column and back along the first row.
fn border_loop(rows: usize, columns: usize) -> Vec<usize> {
    let mut ring = Vec::with_capacity(2 * (rows + columns));
    ring.extend((0..rows).map(|r| r * columns));
    ring.extend((1..columns).map(|c| (rows - 1) * columns + c));
    ring.extend((0..rows - 1).rev().map(|r| r * columns + columns - 1));
    ring.extend((1..columns - 1).rev());
    ring
}

/// Area-weighted vertex normals of the front: each cell adds the cross product
/// of its diagonals to its four corners.
fn vertex_normals(front: &[DVec3], rows: usize, columns: usize) -> Result<Vec<DVec3>, String> {
    let mut normals = vec![DVec3::ZERO; front.len()];
    for r in 0..rows - 1 {
        for c in 0..columns - 1 {
            let a = r * columns + c;
            let b = a + 1;
            let d = a + columns;
            let cc = d + 1;
            let n = (front[d] - front[b]).cross(front[cc] - front[a]);
            for i in [a, b, cc, d] {
                normals[i] += n;
            }
        }
    }
    normals
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            n.try_normalize()
                .ok_or_else(|| format!("grid point {i} has no normal: its cells have no area"))
        })
        .collect()
}

/// The vertex normals of a grid's front, as [`GridBack::Thickness`] pushes the
/// back along them: each the normalised sum of the cross products of the
/// diagonals of the cells round it.
///
/// # Errors
///
/// A description when the grid is not whole rows of at least two, or a point
/// has no normal because its cells have no area.
pub fn front_normals(points: &[[f64; 3]], columns: usize) -> Result<Vec<DVec3>, String> {
    if columns < 2 || points.len() < 2 * columns || !points.len().is_multiple_of(columns) {
        return Err("grid needs at least two rows of at least two points".into());
    }
    let front: Vec<DVec3> = points.iter().copied().map(DVec3::from_array).collect();
    vertex_normals(&front, points.len() / columns, columns)
}

/// The intrinsic UVs of a grid solid, kept so a backend can give them back to
/// the faces that survive a boolean.
///
/// It holds the very triangles the solid was built from, and answers for any
/// point the UV of the nearest point on them.
#[derive(Clone, Debug)]
pub struct GridUvField {
    surface: GridSurface,
}

impl GridUvField {
    /// The field of a grid solid.
    ///
    /// # Errors
    ///
    /// A description when the grid is malformed.
    pub fn new(
        points: &[[f64; 3]],
        columns: usize,
        uvs: &[[f64; 2]],
        back: &GridBack,
    ) -> Result<Self, String> {
        GridSurface::new(points, columns, uvs, back).map(|surface| Self { surface })
    }

    /// Mesh the surface this field was built from, creased at `sharp_angle`
    /// degrees: what [`tessellate`] answers for the same grid.
    ///
    /// # Errors
    ///
    /// A description when a triangle is degenerate.
    pub fn tessellate(&self, sharp_angle: f64) -> Result<TriangleMesh, String> {
        self.surface.tessellate(sharp_angle)
    }

    /// Two triangles of the surface that pass through each other and share no
    /// corner, if any: a sheet folded tighter than its thickness, or a
    /// cushion whose top went through its bottom.
    #[must_use]
    pub fn crossing(&self) -> Option<(usize, usize)> {
        crossing_triangles(&self.surface.positions, &self.surface.indices())
    }

    pub(crate) fn project(&self, local_pts: [DVec3; 3]) -> Option<[[f64; 2]; 3]> {
        self.surface.project(local_pts)
    }
}

/// Two triangles of an indexed mesh that pass through each other and share no
/// corner, by index or by position, if any.
///
/// Triangles touching along an edge or at a point do not count, and two in
/// one plane are not tested. Candidates are found through a uniform grid of
/// the triangles' boxes walked in sorted order, so the answer is the same
/// every run.
#[must_use]
pub fn crossing_triangles(positions: &[DVec3], indices: &[u32]) -> Option<(usize, usize)> {
    let triangles = indices.as_chunks::<3>().0;
    if triangles.len() < 2 {
        return None;
    }
    // One id per distinct position, so a vertex split at a UV seam is still
    // one corner.
    let mut ids: BTreeMap<[i64; 3], usize> = BTreeMap::new();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a nanometre bucket of a finite coordinate in metres"
    )]
    let key = |p: DVec3| p.to_array().map(|v| (v * 1e9).round() as i64);
    let canonical: Vec<usize> = positions
        .iter()
        .map(|p| {
            let next = ids.len();
            *ids.entry(key(*p)).or_insert(next)
        })
        .collect();
    let mut edge_sum = 0.0;
    let boxes: Vec<(DVec3, DVec3)> = triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            edge_sum += a.distance(b) + b.distance(c) + c.distance(a);
            (a.min(b).min(c), a.max(b).max(c))
        })
        .collect();
    #[expect(
        clippy::cast_precision_loss,
        reason = "a triangle count is far below 2^52"
    )]
    let cell = (2.0 * edge_sum / (3.0 * triangles.len() as f64)).max(1e-6);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a bucket index of a finite coordinate"
    )]
    let bucket = |v: DVec3| (v / cell).floor().to_array().map(|x| x as i64);
    let mut cells: BTreeMap<[i64; 3], Vec<usize>> = BTreeMap::new();
    for (t, (lo, hi)) in boxes.iter().enumerate() {
        let (l, h) = (bucket(*lo), bucket(*hi));
        for x in l[0]..=h[0] {
            for y in l[1]..=h[1] {
                for z in l[2]..=h[2] {
                    cells.entry([x, y, z]).or_default().push(t);
                }
            }
        }
    }
    for (key, members) in &cells {
        for (k, &i) in members.iter().enumerate() {
            for &j in &members[k + 1..] {
                let (a, b) = (boxes[i], boxes[j]);
                if a.0.cmple(b.1).all() && b.0.cmple(a.1).all() {
                    // Test a pair only in the first cell both boxes share.
                    let first = bucket(a.0.max(b.0));
                    if first != *key {
                        continue;
                    }
                    let ci = triangles[i].map(|v| canonical[v as usize]);
                    let cj = triangles[j].map(|v| canonical[v as usize]);
                    if ci.iter().any(|v| cj.contains(v)) {
                        continue;
                    }
                    let ti = triangles[i].map(|v| positions[v as usize]);
                    let tj = triangles[j].map(|v| positions[v as usize]);
                    if triangles_cross(ti, tj) {
                        return Some((i, j));
                    }
                }
            }
        }
    }
    None
}

/// Whether an edge of either triangle passes through the inside of the other.
fn triangles_cross(a: [DVec3; 3], b: [DVec3; 3]) -> bool {
    (0..3).any(|k| segment_through(a[k], a[(k + 1) % 3], b))
        || (0..3).any(|k| segment_through(b[k], b[(k + 1) % 3], a))
}

/// Whether the open segment `p..q` passes through the inside of triangle `t`,
/// by more than a hair: a segment that only grazes an edge or a corner, or
/// lies in the triangle's plane, does not.
fn segment_through(p: DVec3, q: DVec3, t: [DVec3; 3]) -> bool {
    const EPS: f64 = 1e-9;
    let dir = q - p;
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let h = dir.cross(e2);
    let det = e1.dot(h);
    let scale = e1.length() * e2.length() * dir.length();
    if det.abs() <= EPS * scale {
        return false;
    }
    let inv = 1.0 / det;
    let s = p - t[0];
    let u = s.dot(h) * inv;
    if u <= EPS || u >= 1.0 - EPS {
        return false;
    }
    let qv = s.cross(e1);
    let v = dir.dot(qv) * inv;
    if v <= EPS || u + v >= 1.0 - EPS {
        return false;
    }
    let along = e2.dot(qv) * inv;
    along > EPS && along < 1.0 - EPS
}

/// Closest point on triangle `abc` to `p` and its barycentric weights
/// (Ericson, Real-Time Collision Detection, 5.1.5).
fn closest_on_triangle(p: DVec3, a: DVec3, b: DVec3, c: DVec3) -> (DVec3, [f64; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}
