//! Where a meshed building will z-fight: faces of two different elements that
//! lie on one plane, face the same way and overlap.
//!
//! A depth buffer cannot order two surfaces at the same depth, so wherever two
//! elements put same-facing faces on one plane the renderer draws whichever
//! wins the rounding that frame, and the result shimmers as the camera moves.
//! Merged, the kernel gives each coplanar triangle to one operand instead, and
//! slivers of one material show in the other. Either way it is an authoring
//! defect, and [`MeshedBuilding::coplanar_overlaps`] finds it after the fact,
//! in the building frame, with every instance pose applied, so a clash between
//! two parts placed next to each other is found as surely as one inside a part.
//!
//! Faces on one plane facing *opposite* ways are two solids touching, which is
//! how a kit stacks a storey on the one below or a bay beside its neighbour,
//! and neither face can be seen past the other; those are never reported.
//!
//! The fix is the one the authoring guide gives: offset the trim by about a
//! centimetre so its face stands proud of the wall, or give both elements the
//! same slot. A same-slot overlap is still reported, marked by
//! [`CoplanarOverlap::same_binding`], because two draws of one material on one
//! plane still fight where their UVs or normals differ, and because two
//! elements drawn twice over one area is fill a building does not need.
//!
//! No kernel and no renderer: this reads the triangles a mesher already made,
//! so a content step can run it over every level it bakes
//! ([`BakedBuilding::level`](crate::BakedBuilding::level) answers a
//! [`MeshedBuilding`]).
use std::collections::HashMap;

use glam::{DVec2, DVec3};

use crate::{Binding, FaceSource, MeshedBuilding, Operand, PieceOrigin};

/// How close two faces have to be to count as one plane, and how much they
/// have to share to be worth a report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoplanarTolerance {
    /// Largest angle between the two faces' normals, in degrees. Half a degree
    /// by default: a face tilted further than that pulls away from its
    /// neighbour within a few centimetres and stops fighting.
    pub angle_degrees: f64,
    /// Largest gap between the two planes, in metres, measured at the middle
    /// of the shared area. A millimetre by default, which a depth buffer
    /// cannot resolve at any distance a building is seen from; the centimetre
    /// the authoring guide asks for is ten times that.
    pub distance: f64,
    /// Least shared area, in square metres, summed over every pair of
    /// triangles of the two elements, for the pair to be reported. A square
    /// centimetre by default, so an overlap that is numerical noise along a
    /// shared edge is not.
    pub min_area: f64,
}

impl Default for CoplanarTolerance {
    fn default() -> Self {
        Self {
            angle_degrees: 0.5,
            distance: 1e-3,
            min_area: 1e-4,
        }
    }
}

/// Two elements with same-facing faces on one plane, and how much they share.
#[derive(Clone, Debug, PartialEq)]
pub struct CoplanarOverlap {
    /// The element on one side, as `instances[{id}].elements[{id}]`: the path
    /// shape a [`ValidationError`](crate::ValidationError) names an instance
    /// by. A face a hit exposed belongs to no element and is named by its
    /// group, `groups[{id}]`. The lesser of the two paths comes first.
    pub first: String,
    /// The element on the other side, in the same form.
    pub second: String,
    /// The binding `first` wears on the shared faces.
    pub first_binding: Binding,
    /// The binding `second` wears on the shared faces.
    pub second_binding: Binding,
    /// Area the two share, in square metres. Two faces of one element never
    /// overlap one another, so this is the area of the overlap however the
    /// two surfaces were triangulated.
    pub area: f64,
    /// A point in the middle of the largest single overlap, in the building
    /// frame: where to look.
    pub point: DVec3,
    /// The direction both faces face there, in the building frame.
    pub normal: DVec3,
    /// Whether `point` is pressed against a face of some element turned the
    /// other way: the underside of a plinth standing on a pavement, say. Neither
    /// fighting face can be seen there, so a report that is covered is most
    /// likely harmless; it is still reported, because the rest of the overlap
    /// may not be, and `point` is only its largest piece.
    pub covered: bool,
}

impl CoplanarOverlap {
    /// Whether the two wear the same binding. A different-binding overlap is a
    /// visible z-fight between two materials; a same-binding one fights only
    /// where the two surfaces' UVs or normals differ, and is otherwise one
    /// surface drawn twice.
    pub fn same_binding(&self) -> bool {
        self.first_binding == self.second_binding
    }
}

impl MeshedBuilding {
    /// Every pair of elements that puts same-facing faces on one plane with
    /// area in common, largest first, under the default
    /// [`CoplanarTolerance`]. Faces of one element are never compared with
    /// each other, and faces on one plane turned opposite ways, which is two
    /// solids touching as a kit stacks, are never reported; see
    /// [`CoplanarOverlap`] for what a finding says.
    ///
    /// Not quadratic: triangles are bucketed by facing and by position first,
    /// so a building of a million triangles is checked in seconds.
    pub fn coplanar_overlaps(&self) -> Vec<CoplanarOverlap> {
        self.coplanar_overlaps_within(&CoplanarTolerance::default())
    }

    /// [`coplanar_overlaps`](Self::coplanar_overlaps) under tolerances of the
    /// caller's own.
    pub fn coplanar_overlaps_within(&self, tolerance: &CoplanarTolerance) -> Vec<CoplanarOverlap> {
        Catalogue::collect(self).overlaps(tolerance)
    }
}

/// Normal-space cell size along each axis. Coarse beside the half-degree
/// tolerance so a face lands in one or two cells per axis, and a divisor of one
/// so an axis-aligned normal sits at a cell's centre and lands in exactly one.
const NORMAL_CELL: f64 = 0.05;

/// Space cells along the longest side of the building's bounds; a cell is never
/// smaller than [`MIN_SPACE_CELL`] metres.
const SPACE_CELLS: f64 = 256.0;

/// The least space cell, in metres: about the size of a building face, so a
/// large wall triangle lands in a handful of cells rather than thousands.
const MIN_SPACE_CELL: f64 = 2.0;

/// Area under which one pair of triangles is taken to touch rather than
/// overlap: two faces meeting along an edge clip to a sliver of this order.
const SLIVER: f64 = 1e-10;

/// One building-frame triangle and what it is a face of.
struct Face {
    points: [DVec3; 3],
    normal: DVec3,
    owner: u32,
    binding: u32,
    /// Least normal cell and least space cell the face was put in. Both ranges
    /// are boxes, so the least cell two faces share is the larger of their two
    /// least cells, and that is the one bucket a pair is compared in.
    normal_low: [i32; 3],
    space_low: [i32; 3],
}

/// Who the faces of one piece belong to: one element throughout, or, for a
/// merge group's batch, whichever operand each face names.
#[derive(Clone, Copy)]
enum Owners<'a> {
    One(u32),
    Group(&'a str, &'a [Operand]),
}

/// Every face of one building, with the owners and bindings they index.
struct Catalogue<'a> {
    faces: Vec<Face>,
    owners: Vec<String>,
    bindings: Vec<&'a Binding>,
}

impl<'a> Catalogue<'a> {
    fn collect(meshed: &'a MeshedBuilding) -> Self {
        let mut owners: Vec<String> = Vec::new();
        let mut owner_ids: HashMap<String, u32> = HashMap::new();
        let mut bindings: Vec<&'a Binding> = Vec::new();
        let mut binding_ids: HashMap<&'a Binding, u32> = HashMap::new();
        let mut intern_owner = |path: String| -> u32 {
            if let Some(id) = owner_ids.get(&path) {
                return *id;
            }
            let id = u32::try_from(owners.len()).expect("fewer than 2^32 elements");
            owners.push(path.clone());
            owner_ids.insert(path, id);
            id
        };
        let mut faces = Vec::new();
        for piece in meshed.pieces() {
            let binding = *binding_ids.entry(piece.binding).or_insert_with(|| {
                bindings.push(piece.binding);
                u32::try_from(bindings.len() - 1).expect("fewer than 2^32 bindings")
            });
            // An element piece is one owner throughout; a group batch mixes
            // operands, and each face says which of them it came from.
            let owners_of = match piece.origin {
                PieceOrigin::Element {
                    instance, element, ..
                } => Owners::One(intern_owner(element_path(instance, element))),
                PieceOrigin::Group { group, .. } => Owners::Group(
                    group,
                    meshed
                        .groups
                        .iter()
                        .find(|candidate| candidate.id == group)
                        .map_or(&[][..], |group| group.operands.as_slice()),
                ),
            };
            for (index, points) in piece.mesh.triangles().enumerate() {
                let owner = match owners_of {
                    Owners::One(owner) => owner,
                    Owners::Group(group, operands) => {
                        let source = piece
                            .mesh
                            .sources
                            .get(index)
                            .copied()
                            .unwrap_or(FaceSource::BODY);
                        intern_owner(match operands.get(source.operand as usize) {
                            Some(operand) => element_path(&operand.instance, &operand.element),
                            None => format!("groups[{group}]"),
                        })
                    }
                };
                let points = points.map(|point| piece.pose.transform_point(point));
                let Some(normal) = (points[1] - points[0])
                    .cross(points[2] - points[0])
                    .try_normalize()
                else {
                    continue;
                };
                faces.push(Face {
                    points,
                    normal,
                    owner,
                    binding,
                    normal_low: [0; 3],
                    space_low: [0; 3],
                });
            }
        }
        Self {
            faces,
            owners,
            bindings,
        }
    }

    fn overlaps(mut self, tolerance: &CoplanarTolerance) -> Vec<CoplanarOverlap> {
        let Some([low, high]) =
            crate::geometry::boxed(self.faces.iter().flat_map(|face| face.points))
        else {
            return Vec::new();
        };
        let grid = Grid {
            low,
            cell: ((high - low).max_element() / SPACE_CELLS).max(MIN_SPACE_CELL),
            // The chord between two unit normals at the tolerance angle bounds
            // how far apart they are along any one axis.
            chord: 2.0 * (tolerance.angle_degrees.to_radians() * 0.5).sin(),
            cos_angle: tolerance.angle_degrees.to_radians().cos(),
            reach: tolerance.distance.max(0.0),
        };
        let entries = self.buckets(grid);
        let mut found: HashMap<(u32, u32, u32, u32), Found> = HashMap::new();
        let mut run: Vec<u32> = Vec::new();
        let mut start = 0;
        while start < entries.len() {
            let key = entries[start].0;
            run.clear();
            run.extend(
                entries[start..]
                    .iter()
                    .take_while(|(entry, _)| *entry == key)
                    .map(|(_, face)| *face),
            );
            start += run.len();
            if run.len() > 1 {
                self.compare(key, &mut run, grid, &mut found);
            }
        }
        let mut result: Vec<CoplanarOverlap> = found
            .into_iter()
            .filter(|(_, found)| found.area >= tolerance.min_area)
            .map(
                |((first, second, first_binding, second_binding), found)| CoplanarOverlap {
                    first: self.owners[first as usize].clone(),
                    second: self.owners[second as usize].clone(),
                    first_binding: self.bindings[first_binding as usize].clone(),
                    second_binding: self.bindings[second_binding as usize].clone(),
                    area: found.area,
                    point: found.point,
                    normal: found.normal,
                    covered: self.covered(&entries, found.point, found.normal, grid),
                },
            )
            .collect();
        result.sort_by(|a, b| {
            b.area
                .total_cmp(&a.area)
                .then_with(|| a.first.cmp(&b.first))
                .then_with(|| a.second.cmp(&b.second))
                .then_with(|| a.first_binding.cmp(&b.first_binding))
                .then_with(|| a.second_binding.cmp(&b.second_binding))
        });
        result
    }

    /// One entry per (normal cell, space cell) a face is in, sorted so each
    /// bucket is a run, with each face's least cells noted on it.
    fn buckets(&mut self, grid: Grid) -> Vec<([i32; 6], u32)> {
        let mut entries: Vec<([i32; 6], u32)> = Vec::new();
        for (index, face) in self.faces.iter_mut().enumerate() {
            let index = u32::try_from(index).expect("fewer than 2^32 triangles");
            let normal_range = cells(
                face.normal - grid.chord,
                face.normal + grid.chord,
                NORMAL_CELL,
                true,
            );
            let (face_low, face_high) = face.points.iter().fold(
                (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
                |(a, b), p| (a.min(*p), b.max(*p)),
            );
            let space_range = cells(
                (face_low - grid.reach - grid.low) / grid.cell,
                (face_high + grid.reach - grid.low) / grid.cell,
                1.0,
                false,
            );
            face.normal_low = normal_range[0];
            face.space_low = space_range[0];
            for n in boxed_cells(normal_range) {
                for s in boxed_cells(space_range) {
                    entries.push(([n[0], n[1], n[2], s[0], s[1], s[2]], index));
                }
            }
        }
        entries.sort_unstable();
        entries
    }

    /// Compare every pair of faces of different owners in one bucket, adding
    /// what they share to `found`.
    fn compare(
        &self,
        key: [i32; 6],
        run: &mut [u32],
        grid: Grid,
        found: &mut HashMap<(u32, u32, u32, u32), Found>,
    ) {
        // Grouped by owner, so the faces of one element are never compared
        // with one another.
        run.sort_unstable_by_key(|&face| self.faces[face as usize].owner);
        for (i, &a) in run.iter().enumerate() {
            let face_a = &self.faces[a as usize];
            for &b in run[i + 1..].iter().rev() {
                let face_b = &self.faces[b as usize];
                if face_b.owner == face_a.owner {
                    break;
                }
                // Compared once, in the least bucket the two share.
                let shared = [
                    face_a.normal_low[0].max(face_b.normal_low[0]),
                    face_a.normal_low[1].max(face_b.normal_low[1]),
                    face_a.normal_low[2].max(face_b.normal_low[2]),
                    face_a.space_low[0].max(face_b.space_low[0]),
                    face_a.space_low[1].max(face_b.space_low[1]),
                    face_a.space_low[2].max(face_b.space_low[2]),
                ];
                if shared != key || face_a.normal.dot(face_b.normal) < grid.cos_angle {
                    continue;
                }
                let Some((area, point)) = overlap(face_a, face_b) else {
                    continue;
                };
                if face_b.normal.dot(point - face_b.points[0]).abs() > grid.reach {
                    continue;
                }
                let (first, second) =
                    if self.owners[face_a.owner as usize] <= self.owners[face_b.owner as usize] {
                        (face_a, face_b)
                    } else {
                        (face_b, face_a)
                    };
                found
                    .entry((first.owner, second.owner, first.binding, second.binding))
                    .or_default()
                    .add(area, point, first.normal);
            }
        }
    }
}

/// The bucketing one pass used, for a lookup after it.
#[derive(Clone, Copy)]
struct Grid {
    /// The least corner of the building's bounds, where space cells start.
    low: DVec3,
    /// A space cell's edge, in metres.
    cell: f64,
    /// How far apart two normals within the tolerance can be along one axis.
    chord: f64,
    cos_angle: f64,
    reach: f64,
}

impl Catalogue<'_> {
    /// Whether `point`, on a face turned towards `normal`, is pressed against
    /// a face turned the other way.
    ///
    /// A face turned the other way within the tolerances is inserted into the
    /// normal cell `-normal` lies in, and into every space cell its bounds
    /// reach, so the one bucket of that cell and the point's own space cell
    /// holds every candidate.
    fn covered(
        &self,
        entries: &[([i32; 6], u32)],
        point: DVec3,
        normal: DVec3,
        grid: Grid,
    ) -> bool {
        let [n, _] = cells(-normal, -normal, NORMAL_CELL, true);
        let [s, _] = cells(
            (point - grid.low) / grid.cell,
            (point - grid.low) / grid.cell,
            1.0,
            false,
        );
        let key = [n[0], n[1], n[2], s[0], s[1], s[2]];
        let start = entries.partition_point(|(entry, _)| *entry < key);
        entries[start..]
            .iter()
            .take_while(|(entry, _)| *entry == key)
            .any(|&(_, face)| {
                let face = &self.faces[face as usize];
                face.normal.dot(-normal) >= grid.cos_angle
                    && face.normal.dot(point - face.points[0]).abs() <= grid.reach
                    && inside(face, point)
            })
    }
}

/// Whether `point`, taken onto the face's plane, lies inside the triangle.
fn inside(face: &Face, point: DVec3) -> bool {
    let [a, b, c] = face.points;
    let edges = [(a, b), (b, c), (c, a)];
    edges
        .iter()
        .all(|&(start, end)| (end - start).cross(point - start).dot(face.normal) >= -SLIVER)
}

/// What one pair of elements has in common so far.
#[derive(Default)]
struct Found {
    area: f64,
    largest: f64,
    point: DVec3,
    normal: DVec3,
}

impl Found {
    fn add(&mut self, area: f64, point: DVec3, normal: DVec3) {
        self.area += area;
        if area > self.largest {
            self.largest = area;
            self.point = point;
            self.normal = normal;
        }
    }
}

fn element_path(instance: &str, element: &str) -> String {
    format!("instances[{instance}].elements[{element}]")
}

/// The inclusive box of cells `low..=high` covers, as its two corner cells.
///
/// `centred` puts whole multiples of `size` at cell centres, which is what a
/// normal wants: an axis-aligned one then lands in a single cell.
// A cell index of a building coordinate or a unit normal is far inside i32.
#[allow(clippy::cast_possible_truncation)]
fn cells(low: DVec3, high: DVec3, size: f64, centred: bool) -> [[i32; 3]; 2] {
    let index = |value: f64| {
        let scaled = value / size;
        (if centred {
            scaled.round()
        } else {
            scaled.floor()
        }) as i32
    };
    [
        [index(low.x), index(low.y), index(low.z)],
        [index(high.x), index(high.y), index(high.z)],
    ]
}

/// Every cell in an inclusive box of cells.
fn boxed_cells([low, high]: [[i32; 3]; 2]) -> impl Iterator<Item = [i32; 3]> {
    (low[0]..=high[0]).flat_map(move |x| {
        (low[1]..=high[1]).flat_map(move |y| (low[2]..=high[2]).map(move |z| [x, y, z]))
    })
}

/// The area two near-coplanar triangles share on the first one's plane, and
/// the middle of that area in the building frame; `None` where they only
/// touch.
fn overlap(a: &Face, b: &Face) -> Option<(f64, DVec3)> {
    let origin = a.points[0];
    let u = a.normal.any_orthonormal_vector();
    let v = a.normal.cross(u);
    let flat = |p: DVec3| DVec2::new((p - origin).dot(u), (p - origin).dot(v));
    let subject = Polygon::triangle(a.points.map(flat));
    let clip = Polygon::triangle(b.points.map(flat));
    let shared = subject.clipped(&clip);
    let (area, centroid) = shared.area_and_centroid();
    if area <= SLIVER {
        return None;
    }
    Some((area, origin + u * centroid.x + v * centroid.y))
}

/// A convex polygon of at most nine corners, which is what a triangle clipped
/// by three half-planes can grow to, kept on the stack because a large
/// building compares millions of pairs.
#[derive(Clone, Copy)]
struct Polygon {
    points: [DVec2; 9],
    len: usize,
}

impl Polygon {
    /// A triangle, wound counter-clockwise whatever order it came in.
    fn triangle(points: [DVec2; 3]) -> Self {
        let mut polygon = Self {
            points: [DVec2::ZERO; 9],
            len: 3,
        };
        polygon.points[..3].copy_from_slice(&points);
        if (points[1] - points[0]).perp_dot(points[2] - points[0]) < 0.0 {
            polygon.points.swap(1, 2);
        }
        polygon
    }

    fn corners(&self) -> &[DVec2] {
        &self.points[..self.len]
    }

    fn push(&mut self, point: DVec2) {
        if self.len < self.points.len() {
            self.points[self.len] = point;
            self.len += 1;
        }
    }

    /// Sutherland-Hodgman: this polygon clipped to the inside of each edge of
    /// the convex, counter-clockwise `clip`.
    fn clipped(&self, clip: &Self) -> Self {
        let mut output = *self;
        for (index, &start) in clip.corners().iter().enumerate() {
            if output.len == 0 {
                break;
            }
            let end = clip.corners()[(index + 1) % clip.len];
            let edge = end - start;
            let input = output;
            output.len = 0;
            let mut previous = input.corners()[input.len - 1];
            for &current in input.corners() {
                let current_side = edge.perp_dot(current - start);
                let previous_side = edge.perp_dot(previous - start);
                if (current_side >= 0.0) != (previous_side >= 0.0) {
                    let t = previous_side / (previous_side - current_side);
                    output.push(previous + (current - previous) * t);
                }
                if current_side >= 0.0 {
                    output.push(current);
                }
                previous = current;
            }
        }
        output
    }

    /// Area and centroid by the shoelace formula; a zero area for fewer than
    /// three corners.
    fn area_and_centroid(&self) -> (f64, DVec2) {
        if self.len < 3 {
            return (0.0, DVec2::ZERO);
        }
        // About the first corner, so the sums stay small for a triangle far
        // from the plane's origin.
        let base = self.points[0];
        let mut twice = 0.0;
        let mut weighted = DVec2::ZERO;
        for window in self.corners()[1..].windows(2) {
            let (p, q) = (window[0] - base, window[1] - base);
            let cross = p.perp_dot(q);
            twice += cross;
            weighted += (p + q) * cross;
        }
        if twice.abs() <= f64::EPSILON {
            return (0.0, base);
        }
        (twice.abs() * 0.5, base + weighted / (3.0 * twice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_triangles_clip_to_their_shared_area() {
        let square = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            Polygon::triangle([DVec2::from(a), DVec2::from(b), DVec2::from(c)])
        };
        // Meeting along the diagonal: no area.
        let lower = square([0.0, 0.0], [1.0, 0.0], [1.0, 1.0]);
        let upper = square([0.0, 0.0], [0.0, 1.0], [1.0, 1.0]);
        assert!(lower.clipped(&upper).area_and_centroid().0 < 1e-12);
        // Against itself: its own half square metre, centred on its centroid.
        let (area, centroid) = lower.clipped(&lower).area_and_centroid();
        assert!((area - 0.5).abs() < 1e-12);
        assert!(centroid.abs_diff_eq(DVec2::new(2.0 / 3.0, 1.0 / 3.0), 1e-12));
        // Wound clockwise, the same triangle still clips.
        let backwards = square([0.0, 0.0], [1.0, 1.0], [1.0, 0.0]);
        assert!((backwards.clipped(&lower).area_and_centroid().0 - 0.5).abs() < 1e-12);
        // Legs of two, shifted one along X: a quarter of it.
        let big = square([0.0, 0.0], [2.0, 0.0], [0.0, 2.0]);
        let shifted = square([1.0, 0.0], [3.0, 0.0], [1.0, 2.0]);
        assert!((big.clipped(&shifted).area_and_centroid().0 - 0.5).abs() < 1e-12);
    }

    #[test]
    fn an_axis_aligned_normal_lands_in_one_cell() {
        let chord = 2.0 * (0.5_f64.to_radians() * 0.5).sin();
        let [low, high] = cells(DVec3::Y - chord, DVec3::Y + chord, NORMAL_CELL, true);
        assert_eq!(low, high);
    }
}
