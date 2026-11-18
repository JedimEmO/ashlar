//! Offline fracture: every fracturable element cut into its shards, once, in
//! the content step.
//!
//! [`ashlar::fracture`] describes a shard as the element less the outside of
//! its Voronoi cell. This module meshes that description the way every element
//! is meshed, so the faces a break exposes are cutter faces and wear the
//! fracture's slot, and a window already cut in the element keeps its own.
//! A game swaps the intact pieces for the cooked shards and runs no boolean.
use std::collections::BTreeMap;

use ashlar::fracture::{ElementFracture, Shard, cells, shard_geometry, volume_and_centroid};
use ashlar::{Building, Collision, Element, GeometryMesher, MeshError};

use crate::{bake::unmark, batches, bounds_of, collider, error, mesh_element};

/// The smallest shard kept, in cubic metres: ten cubic centimetres. A cell that
/// only grazes the element leaves a sliver nobody would see fly.
const MIN_VOLUME: f64 = 1e-5;

/// Mesh every fracturable element of every placed part into shards.
///
/// For each element with a [`Fracture`](ashlar::Fracture), the intact element
/// is meshed for its bounds, [`cells`] places the Voronoi cells over them, and
/// each cell is meshed as a copy of the element whose geometry is
/// [`shard_geometry`], with no fracture and a [`Collision::Hull`]. A cell
/// whose shard meshes empty, or comes out under ten cubic centimetres, is no
/// shard. Each shard is batched by slot and side as an element is, and carries
/// its convex hull, volume and centroid, all in part space.
///
/// The answer is keyed by part id, and holds only parts with a fracturable
/// element; a part no instance places is left out. Portal marks are taken off
/// the shard's geometry: a shard is never a doorway, and the intact element
/// already published its portals.
///
/// # Errors
///
/// The intact element the mesher refuses, at its own path, or a shard it
/// refuses, at `parts[p].elements[e].fracture.cells[c]` with the inner path in
/// the reason.
pub fn fracture(
    building: &Building,
    mesher: &dyn GeometryMesher,
) -> Result<BTreeMap<String, Vec<ElementFracture>>, MeshError> {
    let weld = ashlar::WELD_TOLERANCE;
    let recipe = building.recipe();
    let mut fractures: BTreeMap<String, Vec<ElementFracture>> = BTreeMap::new();
    for part in &recipe.parts {
        if !recipe.instances.iter().any(|i| i.part == part.id) {
            continue;
        }
        for element in &part.elements {
            let Some(fracture) = &element.fracture else {
                continue;
            };
            let intact = mesh_element(&part.id, element, mesher, weld)?;
            let Some(bounds) = bounds_of(&intact.positions) else {
                // Nothing left to break: the element was subtracted away.
                fractures
                    .entry(part.id.clone())
                    .or_default()
                    .push(ElementFracture {
                        element: element.id.clone(),
                        shards: Vec::new(),
                    });
                continue;
            };
            let mut shards = Vec::new();
            for (index, cell) in cells(bounds, fracture).iter().enumerate() {
                let path = format!(
                    "parts[{}].elements[{}].fracture.cells[{index}]",
                    part.id, element.id
                );
                let mut geometry = shard_geometry(&element.geometry, bounds, cell, &fracture.slot);
                unmark(&mut geometry.shape);
                let piece = Element {
                    geometry,
                    fracture: None,
                    collision: Collision::Hull,
                    ..element.clone()
                };
                let mesh = mesh_element(&part.id, &piece, mesher, weld)
                    .map_err(|e| error(&path, format!("{} (at {})", e.reason, e.path)))?;
                if mesh.positions.is_empty() || mesh.indices.is_empty() {
                    continue;
                }
                let (volume, centroid) = volume_and_centroid(&mesh);
                if volume.is_nan() || volume < MIN_VOLUME {
                    continue;
                }
                let Some(hull) = collider(&mesh, Collision::Hull, &path)? else {
                    continue;
                };
                shards.push(Shard {
                    meshes: batches(&piece, mesh, weld),
                    hull,
                    centroid,
                    volume,
                });
            }
            fractures
                .entry(part.id.clone())
                .or_default()
                .push(ElementFracture {
                    element: element.id.clone(),
                    shards,
                });
        }
    }
    Ok(fractures)
}
