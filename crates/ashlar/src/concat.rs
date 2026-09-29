//! A level of detail joined into a few batches: see [`LodPolicy::cell`].
//!
//! Not a merge group (ADR 0005), though it answers the same types. A merge
//! group is a boolean union through the kernel, declared in the recipe, and
//! exists so damage has a unit to re-mesh. Concatenation copies vertices and
//! needs no kernel; it is a property of a level of detail, and exists so a far
//! level costs a renderer by the area it covers. What it produces is exactly
//! what a [`MergedGroup`] already describes: building-space triangles that
//! share a binding and a side, drawn about the centre of their bounds.
//!
//! [`LodPolicy::cell`]: crate::LodPolicy::cell
use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;

use crate::geometry::boxed;
use crate::{
    Binding, FaceSource, GroupBatch, LodCell, MergedGroup, MeshedBuilding, Operand, PieceOrigin,
    Pose, Side, TriangleMesh, ValidationError,
};

/// One occupied cell while it is being filled.
#[derive(Default)]
struct Filling {
    /// Every placed element that went in, in the order the piece walk first
    /// met it.
    operands: Vec<Operand>,
    /// Position of each `(instance, element)` in `operands`.
    index: BTreeMap<(String, String), u32>,
    batches: BTreeMap<(Binding, Side), TriangleMesh>,
}

impl Filling {
    /// The operand index of one placed element in this cell, added on first
    /// sight.
    fn operand(&mut self, instance: &str, element: &str) -> u32 {
        let key = (instance.to_owned(), element.to_owned());
        if let Some(&at) = self.index.get(&key) {
            return at;
        }
        let at = u32::try_from(self.operands.len()).expect("fewer than 2^32 operands in one cell");
        self.operands.push(Operand {
            instance: key.0.clone(),
            element: key.1.clone(),
        });
        self.index.insert(key, at);
        at
    }
}

impl MeshedBuilding {
    /// This building joined into one [`MergedGroup`] per occupied cell of
    /// `cell`, each split into one [`GroupBatch`] per binding and side: what a
    /// concatenated level of detail draws. No kernel is involved; every triangle
    /// is a copy.
    ///
    /// Every piece [`pieces`](Self::pieces) yields goes in, element pieces and
    /// merge-group batches alike, except empty ones. A piece is placed in
    /// building space by its pose: positions moved, normals turned, UVs and
    /// winding as they were. It is never split: it belongs to the cell its
    /// placed bounds' centre falls in, so a wall that straddles a cell line
    /// stays whole in one of them. Pieces are appended in the order the walk
    /// yields them, and no weld runs, so every output triangle is one input
    /// triangle, placed.
    ///
    /// Each group's id is derived from the cell, and from the side length, so
    /// two levels concatenated at one cell size share ids and a renderer can
    /// hold them in one place. An id that would equal a declared merge group's
    /// or the building's own is lengthened until it does not. Groups are
    /// ordered by cell, batches by binding and side, so one input always gives
    /// the same bytes.
    ///
    /// Every face's [`FaceSource::operand`] indexes the new group's
    /// `operands`, which name the instance and element the face came from,
    /// and its origin is carried, so a cut face still reads as cut. A face that
    /// belonged to no operand, one a hit exposed, still does. The group has no
    /// storey, because a cell spans storeys, and no collider, because
    /// collision is level zero's at every level.
    ///
    /// # Errors
    ///
    /// A cell side that is not a positive, finite number of metres; a face of a
    /// merge group naming an operand its group does not have; a batch that
    /// would pass the 2^32 vertices a `u32` index reaches; or pieces whose
    /// vertex data does not line up, which no mesher's output has.
    pub fn concatenated(&self, cell: LodCell) -> Result<Vec<MergedGroup>, ValidationError> {
        cell.check("cell")?;
        let operands_of: BTreeMap<&str, &[Operand]> = self
            .groups
            .iter()
            .map(|group| (group.id.as_str(), group.operands.as_slice()))
            .collect();
        let mut cells: BTreeMap<(i64, i64), Filling> = BTreeMap::new();
        for piece in self.pieces() {
            if piece.mesh.indices.is_empty() || piece.mesh.positions.is_empty() {
                continue;
            }
            let mut placed = placed(piece.mesh, piece.pose);
            let Some([low, high]) = boxed(placed.positions.iter().copied()) else {
                continue;
            };
            let centre = (low + high) * 0.5;
            let filling = cells.entry(cell.of(centre.x, centre.z)).or_default();
            match piece.origin {
                PieceOrigin::Element {
                    instance, element, ..
                } => {
                    let operand = filling.operand(instance, element);
                    for source in &mut placed.sources {
                        if source.operand != FaceSource::NO_OPERAND {
                            source.operand = operand;
                        }
                    }
                }
                PieceOrigin::Group { group, .. } => {
                    let members = operands_of.get(group).copied().unwrap_or_default();
                    // Each member's index in the cell, looked up the first time
                    // a face names it: a batch has thousands of faces and a
                    // handful of members, and a member no face names stays out.
                    let mut renumbered: Vec<Option<u32>> = vec![None; members.len()];
                    for source in &mut placed.sources {
                        if source.operand == FaceSource::NO_OPERAND {
                            continue;
                        }
                        let old = source.operand as usize;
                        let Some(member) = members.get(old) else {
                            return Err(ValidationError {
                                path: format!("groups[{group}]"),
                                reason: format!(
                                    "a face names operand {} of a group with {}",
                                    source.operand,
                                    members.len()
                                ),
                            });
                        };
                        source.operand = *renumbered[old].get_or_insert_with(|| {
                            filling.operand(&member.instance, &member.element)
                        });
                    }
                }
            }
            let batch = filling
                .batches
                .entry((piece.binding.clone(), piece.side))
                .or_default();
            // A mesh's indices are `u32`; `append` would panic past them.
            if batch.positions.len() + placed.positions.len() > u32::MAX as usize {
                return Err(ValidationError {
                    path: piece.label(),
                    reason: "one cell's batch would pass 2^32 vertices; use a smaller cell side"
                        .to_owned(),
                });
            }
            batch.append(&placed)?;
        }
        let recipe = self.building.recipe();
        let reserved: BTreeSet<&str> = std::iter::once(recipe.id.as_str())
            .chain(recipe.groups.iter().map(|group| group.id.as_str()))
            .collect();
        Ok(cells
            .into_iter()
            .map(|(key, filling)| {
                let batches: Vec<GroupBatch> = filling
                    .batches
                    .into_iter()
                    .map(|((binding, side), mesh)| GroupBatch {
                        binding,
                        side,
                        mesh,
                    })
                    .collect();
                let bounds = boxed(
                    batches
                        .iter()
                        .flat_map(|batch| batch.mesh.positions.iter().copied()),
                );
                MergedGroup {
                    id: cell_id(cell, key, &reserved),
                    storey: None,
                    operands: filling.operands,
                    batches,
                    bounds,
                    collider: None,
                }
            })
            .collect())
    }
}

/// `mesh` moved into its parent's frame by `pose`. A pose is rigid and a unit
/// rotation keeps handedness, so winding is unchanged; a normal is turned and
/// renormalised against rounding, and one with no direction stays as it was.
fn placed(mesh: &TriangleMesh, pose: Pose) -> TriangleMesh {
    let mut placed = mesh.clone();
    if pose == Pose::default() {
        return placed;
    }
    for point in &mut placed.positions {
        *point = pose.transform_point(*point);
    }
    for normal in &mut placed.normals {
        let turned: DVec3 = pose.rotation * *normal;
        *normal = turned.try_normalize().unwrap_or(turned);
    }
    placed
}

/// The id of cell `key`: stable across levels at one side length, distinct
/// between side lengths so two levels at different sizes do not claim one
/// place, and never one of `reserved`.
fn cell_id(cell: LodCell, (i, j): (i64, i64), reserved: &BTreeSet<&str>) -> String {
    let mut id = match cell {
        LodCell::Side(side) => format!("cell:{side}m:{i},{j}"),
        LodCell::Whole => "cell:whole".to_owned(),
    };
    while reserved.contains(id.as_str()) {
        id.push('~');
    }
    id
}
