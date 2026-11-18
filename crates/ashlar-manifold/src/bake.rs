//! The content step for geometry: a building meshed at every level of detail.
//!
//! [`bake`] is what a game's content step runs once and writes with
//! [`BakedBuilding::write`]; the game then reads the file with no kernel
//! linked. Level zero is the building as a [`mesh_building`] call makes it,
//! with its collision proxies and portals; every later level is the building
//! simplified by that level's [`LodPolicy`] and meshed the same way. A level
//! whose policy has a [`cell`](LodPolicy::cell) is then concatenated: its
//! pieces are copied into building space and joined per cell and binding, and
//! it is stored as groups. A door or a crate is never joined into a cell: it
//! moves or breaks, so it stays its own piece in that level's parts. See
//! ADR 0006.
use std::collections::{BTreeMap, BTreeSet};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, ElementMesh, GeometryMesher, LodPolicy,
    MeshError, MeshedBuilding, Part, Shape, Side,
};

use crate::{batches, error, mesh_building, mesh_element, mesh_groups};

/// Mesh `building` once per level of `ladder`.
///
/// Level `n` is `building` simplified by `ladder[n]` and draws out to its
/// `until`. An empty ladder bakes the building as authored, to any distance.
/// A part whose simplification is the same as the level before's is not meshed
/// again: its meshes are that level's. Merge groups are meshed again only when
/// one of their members changed.
///
/// A level whose policy has a [`cell`](LodPolicy::cell) is meshed exactly as
/// it would be without one, and then joined by
/// [`MeshedBuilding::concatenated`]: its `groups` are the cells, merge groups'
/// batches and standalone elements alike, and its `parts` hold only the
/// [dynamic](ashlar::Element::is_dynamic) elements, which a cell would freeze
/// in place. The reuse above compares against the level before as it was
/// meshed, not as it was joined, so a concatenated level in the middle of a
/// ladder costs the levels after it nothing.
///
/// Every fracturable element is cut into its shards once, from the authored
/// building, by [`fracture`](crate::fracture()); the answer carries them in
/// [`BakedBuilding::fractures`].
///
/// # Errors
///
/// A policy [`LodPolicy::check`] refuses, at `levels[n].cell`; the first
/// element, group or shard the mesher refuses, by path; or a simplification
/// that no longer validates, which would be a bug.
#[allow(
    clippy::too_many_lines,
    reason = "evaluates each LOD level and strips dropped interiors"
)]
pub fn bake(
    building: &Building,
    ladder: &[LodPolicy],
    mesher: &dyn GeometryMesher,
) -> Result<BakedBuilding, MeshError> {
    let full = [LodPolicy::default()];
    let ladder = if ladder.is_empty() { &full[..] } else { ladder };
    let weld = ashlar::WELD_TOLERANCE;
    for (index, policy) in ladder.iter().enumerate() {
        policy
            .check(&format!("levels[{index}]"))
            .map_err(|e| error(&e.path, e.reason))?;
    }
    let authored = mesh_building(building, mesher)?;
    // Every level as placed pieces, concatenated or not: what the next level
    // compares against and reuses. Joining happens once all are meshed.
    let mut levels: Vec<BakedLevel> = Vec::with_capacity(ladder.len());
    // The previous level's simplified parts and interior policy, stripped of
    // what does not change a surface, which is how a later level knows a part
    // is unchanged.
    let mut previous: BTreeMap<String, (Part, bool)> = BTreeMap::new();
    for (index, policy) in ladder.iter().enumerate() {
        // A cell changes how the level is stored, not what is meshed, so level
        // zero takes the authored meshes whenever it simplifies nothing.
        if index == 0 && !policy.simplifies() {
            previous = used_parts(building)
                .into_iter()
                .map(|(id, part)| (id, (part, false)))
                .collect();
            levels.push(BakedLevel {
                until: policy.until,
                parts: authored.parts.clone(),
                groups: authored.groups.clone(),
            });
            continue;
        }
        let Some(simplified) = building
            .simplified(policy)
            .map_err(|e| error(&format!("levels[{index}].{}", e.path), e.reason))?
        else {
            // Nothing is left at this distance: an empty level draws nothing,
            // which is what a small prop should do past it.
            levels.push(BakedLevel {
                until: policy.until,
                parts: BTreeMap::new(),
                groups: Vec::new(),
            });
            previous = BTreeMap::new();
            continue;
        };
        let current = used_parts(&simplified);
        let merging = !simplified.merge_groups().is_empty();
        let mut parts = BTreeMap::new();
        let mut changed = current.len() != previous.len();
        for (id, part) in &current {
            let reused = levels
                .last()
                .filter(|_| {
                    previous.get(id).is_some_and(|(prev_part, prev_drop)| {
                        prev_part == part && *prev_drop == policy.drop_interior
                    })
                })
                .and_then(|level| level.parts.get(id));
            if let Some(meshes) = reused {
                parts.insert(id.clone(), meshes.clone());
                continue;
            }
            changed = true;
            let mut elements: Vec<ElementMesh> = Vec::new();
            for element in &part.elements {
                if merging && !element.standalone {
                    continue;
                }
                let mesh = mesh_element(id, element, mesher, weld)
                    .map_err(|e| error(&format!("levels[{index}].{}", e.path), e.reason))?;
                elements.extend(
                    batches(element, mesh, weld)
                        .into_iter()
                        .filter(|batch| !(policy.drop_interior && batch.side == Side::Interior)),
                );
            }
            parts.insert(id.clone(), elements);
        }
        let mut groups = match levels.last() {
            Some(level) if merging && !changed => level.groups.clone(),
            _ if merging => mesh_groups(&simplified, mesher, weld)
                .map_err(|e| error(&format!("levels[{index}].{}", e.path), e.reason))?,
            _ => Vec::new(),
        };
        if policy.drop_interior {
            for group in &mut groups {
                group.batches.retain(|batch| batch.side != Side::Interior);
            }
        }
        levels.push(BakedLevel {
            until: policy.until,
            parts,
            groups,
        });
        previous = current
            .into_iter()
            .map(|(id, part)| (id, (part, policy.drop_interior)))
            .collect();
    }
    let levels = levels
        .into_iter()
        .zip(ladder)
        .enumerate()
        .map(|(index, (level, policy))| concatenate(building, level, policy, index))
        .collect::<Result<Vec<_>, _>>()?;
    let fractures = crate::fracture(building, mesher)?;
    Ok(BakedBuilding::new(
        building.clone(),
        levels,
        authored.part_colliders,
        authored.part_portals,
    )
    .with_fractures(fractures))
}

/// `level` as its policy stores it: unchanged without a cell, joined into
/// cells with one.
///
/// The level is read through the authored building, as
/// [`BakedBuilding::level`] reads every level: a simplified building keeps its
/// instances' resolved poses and the slots its parts still use, so the walk
/// over the authored one yields the same pieces with the same bindings, and a
/// part the level dropped has no meshes to yield.
///
/// The meshes of dynamic elements are taken out before joining and kept as
/// the level's parts, so a door still turns and a crate still breaks at that
/// distance. Everything else goes into the cells.
fn concatenate(
    building: &Building,
    mut level: BakedLevel,
    policy: &LodPolicy,
    index: usize,
) -> Result<BakedLevel, MeshError> {
    let Some(cell) = policy.cell else {
        return Ok(level);
    };
    let dynamic: BTreeMap<&str, BTreeSet<&str>> = building
        .recipe()
        .parts
        .iter()
        .map(|part| {
            let ids: BTreeSet<&str> = part
                .elements
                .iter()
                .filter(|element| element.is_dynamic())
                .map(|element| element.id.as_str())
                .collect();
            (part.id.as_str(), ids)
        })
        .filter(|(_, ids)| !ids.is_empty())
        .collect();
    let mut kept: BTreeMap<String, Vec<ElementMesh>> = BTreeMap::new();
    for (part, meshes) in &mut level.parts {
        let Some(ids) = dynamic.get(part.as_str()) else {
            continue;
        };
        let (moving, still): (Vec<ElementMesh>, Vec<ElementMesh>) = std::mem::take(meshes)
            .into_iter()
            .partition(|mesh| ids.contains(mesh.id.as_str()));
        *meshes = still;
        if !moving.is_empty() {
            kept.insert(part.clone(), moving);
        }
    }
    let meshed = MeshedBuilding {
        building: building.clone(),
        parts: level.parts,
        part_colliders: BTreeMap::new(),
        part_portals: BTreeMap::new(),
        groups: level.groups,
    };
    let groups = meshed
        .concatenated(cell)
        .map_err(|e| error(&format!("levels[{index}].{}", e.path), e.reason))?;
    Ok(BakedLevel {
        until: level.until,
        parts: kept,
        groups,
    })
}

/// Every part an instance places, with collision proxies and portal markers
/// taken off: neither changes a surface, and a later level needs neither.
fn used_parts(building: &Building) -> BTreeMap<String, Part> {
    let recipe = building.recipe();
    recipe
        .parts
        .iter()
        .filter(|part| recipe.instances.iter().any(|i| i.part == part.id))
        .map(|part| {
            let mut part = part.clone();
            for element in &mut part.elements {
                element.collision = Collision::None;
                unmark(&mut element.geometry.shape);
            }
            (part.id.clone(), part)
        })
        .collect()
}

/// Take every portal mark off `shape`, at any depth.
pub(crate) fn unmark(shape: &mut Shape) {
    match shape {
        Shape::Difference { solid, cutters } => {
            unmark(&mut solid.shape);
            for cutter in cutters {
                cutter.portal = None;
                unmark(&mut cutter.shape);
            }
        }
        Shape::Union { solids } | Shape::Intersection { solids } => {
            for solid in solids {
                unmark(&mut solid.shape);
            }
        }
        Shape::Array { solid, .. } | Shape::Mirror { solid, .. } | Shape::Deform { solid, .. } => {
            unmark(&mut solid.shape);
        }
        _ => {}
    }
}
