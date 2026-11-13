//! A building cooked for a game to draw: version 2 of the building file.
//!
//! [`BakedBuilding`] is the whole of what a content step knows about a
//! building: the recipe it was made from, a mesh for every part at every level
//! with the provenance of every triangle, all in full precision. A game that
//! only draws it needs a small part of that, and pays for the rest: the recipe
//! is parsed and revalidated at every read, the provenance is bytes nobody
//! looks at, and the meshes are narrowed, tangent-generated and copied on the
//! thread that spawns the building.
//!
//! [`CookedBuilding`] is what is left when the questions are asked once, in the
//! content step ([`BakedBuilding::write_cooked`]): where each instance stands
//! and which material each of its slots wears, the structure of every level,
//! the rooms and portals, the collision proxies, and a table of
//! [`CookedMesh`]es that are quantised, carry their tangents and are coded with
//! `meshopt`. It cannot be edited back into a recipe. The full file stays what
//! the content step caches, and what [`BakedBuilding::read`] reads.
//!
//! # The container
//!
//! The same twelve identifying bytes as version 1, the version `2`, a RON
//! manifest and a binary table. A table record is a kind byte (0 a mesh, 1 a
//! hull), a `u32` length and the bytes.
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::baked::BakedError;
use crate::container;
use crate::cooked_mesh::{
    CookedMesh, CookedMeshError, TangentFn, decode_mesh, encode_mesh_with_surface,
};
use crate::prop::{ImpostorRef, Prop, PropCollider};
use crate::{
    Binding, BoundSlots, ConvexSolid, Operand, PieceOrigin, PlacedGltfMount, Pose, Room, Side,
    TriangleMesh, VertexData, baked::BakedBuilding,
};

/// The version of the cooked building file. Version 1 is the full file
/// ([`crate::baked_file::VERSION`]).
pub const COOKED_VERSION: u32 = 2;

/// One placement: where a part stands and which palette its slots wear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedInstance {
    /// The placement's id.
    pub id: String,
    /// The part it places.
    pub part: String,
    /// Where it stands in the building.
    pub pose: Pose,
    /// The storey of its group, if the group declares one.
    pub storey: Option<i32>,
    /// Index into [`CookedBuilding::palettes`].
    pub palette: u32,
}

/// One element's mesh at one level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedElement {
    /// Element identity within its part.
    pub id: String,
    /// The slot its faces wear, resolved by each instance's palette.
    pub material_slot: String,
    /// Whether every face here was exposed by a subtraction.
    pub is_cut: bool,
    /// The declared side of the element.
    pub side: Side,
    /// Spatial visibility zone this element batch belongs to.
    #[serde(default, skip_serializing_if = "crate::ZoneId::is_exterior")]
    pub zone: crate::ZoneId,
    /// Index into [`CookedBuilding::meshes`].
    pub mesh: u32,
}

/// The faces of one merge group that share a binding, a side and a zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBatch {
    /// Index into [`CookedBuilding::bindings`].
    pub binding: u32,
    /// The side its faces are seen from.
    pub side: Side,
    /// Spatial visibility zone this batch belongs to.
    #[serde(default, skip_serializing_if = "crate::ZoneId::is_exterior")]
    pub zone: crate::ZoneId,
    /// Index into [`CookedBuilding::meshes`]. The mesh is already moved to
    /// the group's pivot ([`CookedBuilding::group_pivots`]).
    pub mesh: u32,
}

/// One merge group at one level, or one cell of a concatenated level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedGroup {
    /// The group's id.
    pub id: String,
    /// The group's declared storey.
    pub storey: Option<i32>,
    /// The placed elements that were unioned, in operand order.
    pub operands: Vec<Operand>,
    /// The surface, split by binding.
    pub batches: Vec<CookedBatch>,
    /// Bounds of the surface in building space, or `None` for an empty group.
    pub bounds: Option<[DVec3; 2]>,
}

const fn default_true() -> bool {
    true
}

/// One level of detail.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedLevel {
    /// Distance at which this level hands over to the next; `None` on the last.
    pub until: Option<f32>,
    /// Whether this level casts shadows. Defaults to `true`.
    #[serde(default = "default_true")]
    pub cast_shadows: bool,
    /// Element meshes per part id, as [`crate::BakedLevel::parts`], with the
    /// empty ones left out.
    pub parts: BTreeMap<String, Vec<CookedElement>>,
    /// Merged groups, with the empty batches left out.
    pub groups: Vec<CookedGroup>,
    /// The impostor this level draws instead of meshes; only the last level
    /// may have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impostor: Option<ImpostorRef>,
    /// Unique triangles in this level, preserved in the manifest so
    /// [`CookedBuilding::triangles`] remains available after a loader moves
    /// [`CookedBuilding::meshes`] onto the GPU.
    #[serde(default)]
    pub triangles: usize,
}

/// One placed opening, in building space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedPortal {
    /// The cutter's portal id.
    pub id: String,
    /// The placement it belongs to.
    pub instance: String,
    /// The element whose cutter made it.
    pub element: String,
    /// The rectangle's corners in building space.
    pub corners: [[f64; 3]; 4],
    /// Unit normal of the rectangle.
    pub normal: [f64; 3],
    /// The storey of the instance's group.
    pub storey: Option<i32>,
}

/// One element's collision proxy, in part space: an index into the table's
/// hulls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedHull {
    /// The element that declared it.
    pub element: String,
    /// Index of the hull record.
    pub hull: u32,
}

/// A building or prop as a game draws it, made by
/// [`BakedBuilding::write_cooked`] or [`Prop::write_cooked`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBuilding {
    /// The asset's id.
    pub id: String,
    /// Axis-aligned bounds of the asset in its own frame, minimum then maximum.
    #[serde(default)]
    pub bounds: [DVec3; 2],
    /// Every placement, in the order the recipe placed them.
    pub instances: Vec<CookedInstance>,
    /// Every distinct binding a slot or batch wears.
    pub bindings: Vec<Binding>,
    /// Slot to index into [`bindings`](Self::bindings), for each distinct
    /// palette, over every slot the placed part declares.
    pub palettes: Vec<Vec<(String, u32)>>,
    /// Level zero first.
    pub levels: Vec<CookedLevel>,
    /// The rooms the recipe declared.
    pub rooms: Vec<Room>,
    /// Every portal, placed.
    pub portals: Vec<CookedPortal>,
    /// Collision proxies per part id, from level zero.
    pub part_hulls: BTreeMap<String, Vec<CookedHull>>,
    /// Root-frame collision shapes (used by cooked props, rocks, trees and
    /// terrain chunks).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root_colliders: Vec<PropCollider>,
    /// External glTF scene or mesh mounts placed in asset space.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mounts: Vec<PlacedGltfMount>,
    /// Named numeric tables a game's shaders read beside the meshes (such as
    /// wind pivots).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tables: BTreeMap<String, Vec<f32>>,
    /// The meshes, decoded. Not part of the manifest: [`read`](Self::read)
    /// fills it from the table and a renderer takes it.
    #[serde(skip)]
    pub meshes: Vec<CookedMesh>,
    /// The hulls, in part space, decoded.
    #[serde(skip)]
    pub hulls: Vec<Vec<DVec3>>,
}

/// One drawable piece of a cooked building, in the order
/// [`crate::MeshedBuilding::pieces`] walks them.
#[derive(Clone, Copy, Debug)]
pub struct CookedPiece<'a> {
    /// What this batch is a piece of.
    pub origin: PieceOrigin<'a>,
    /// Storey of the group, if it has one.
    pub storey: Option<i32>,
    /// Which side of the envelope its faces are seen from.
    pub side: Side,
    /// Spatial visibility zone this piece belongs to.
    pub zone: &'a crate::ZoneId,
    /// Where the piece stands.
    pub pose: Pose,
    /// Index into [`CookedBuilding::meshes`].
    pub mesh: u32,
    /// The binding in force on every face here.
    pub binding: &'a Binding,
}

/// One placed collision proxy, in building space.
#[derive(Clone, Debug, PartialEq)]
pub struct CookedCollider {
    /// Placement the proxy belongs to.
    pub instance: String,
    /// Element within that placement's part.
    pub element: String,
    /// The convex hull, placed.
    pub solid: ConvexSolid,
}

impl CookedBuilding {
    /// Where each group is drawn from: the centre of its bounds at the first
    /// level it appears in with any, as the renderer has always taken it.
    #[must_use]
    pub fn group_pivots(&self) -> HashMap<&str, [f32; 3]> {
        let mut pivots = HashMap::new();
        for group in self.levels.iter().flat_map(|level| &level.groups) {
            if let Some(bounds) = group.bounds {
                pivots
                    .entry(group.id.as_str())
                    .or_insert_with(|| pivot_of(bounds));
            }
        }
        pivots
    }

    /// The binding a slot of an instance wears.
    #[must_use]
    pub fn binding_of(&self, instance: &CookedInstance, slot: &str) -> Option<&Binding> {
        let palette = self.palettes.get(instance.palette as usize)?;
        let (_, at) = palette.iter().find(|(name, _)| name == slot)?;
        self.bindings.get(*at as usize)
    }

    /// Every drawable piece of one level: every group's batches first, then
    /// the elements of each instance in instance order. Empty for a level out
    /// of range.
    pub fn pieces(&self, level: usize) -> impl Iterator<Item = CookedPiece<'_>> {
        let level = self.levels.get(level);
        let groups = level.into_iter().flat_map(move |level| {
            level.groups.iter().flat_map(move |group| {
                group
                    .batches
                    .iter()
                    .enumerate()
                    .map(move |(batch, b)| CookedPiece {
                        origin: PieceOrigin::Group {
                            group: &group.id,
                            batch,
                        },
                        storey: group.storey,
                        side: b.side,
                        zone: &b.zone,
                        pose: Pose::default(),
                        mesh: b.mesh,
                        binding: &self.bindings[b.binding as usize],
                    })
            })
        });
        let elements = self.instances.iter().flat_map(move |instance| {
            level
                .and_then(|level| level.parts.get(&instance.part))
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(move |element| {
                    Some(CookedPiece {
                        origin: PieceOrigin::Element {
                            instance: &instance.id,
                            part: &instance.part,
                            element: &element.id,
                            slot: &element.material_slot,
                            is_cut: element.is_cut,
                        },
                        storey: instance.storey,
                        side: element.side,
                        zone: &element.zone,
                        pose: instance.pose,
                        mesh: element.mesh,
                        binding: self.binding_of(instance, &element.material_slot)?,
                    })
                })
        });
        groups.chain(elements)
    }

    /// Every declared proxy, placed once per instance of its part, as
    /// [`crate::MeshedBuilding::colliders`] answers.
    #[must_use]
    pub fn colliders(&self) -> Vec<CookedCollider> {
        let mut result = Vec::new();
        for instance in &self.instances {
            let Some(hulls) = self.part_hulls.get(&instance.part) else {
                continue;
            };
            for hull in hulls {
                let Some(points) = self.hulls.get(hull.hull as usize) else {
                    continue;
                };
                result.push(CookedCollider {
                    instance: instance.id.clone(),
                    element: hull.element.clone(),
                    solid: ConvexSolid {
                        vertices: points.clone(),
                    }
                    .placed(instance.pose),
                });
            }
        }
        result
    }

    /// Unique triangles per level, every mesh once.
    #[must_use]
    pub fn triangles(&self) -> Vec<usize> {
        if self.meshes.is_empty() {
            return self.levels.iter().map(|level| level.triangles).collect();
        }
        self.levels
            .iter()
            .map(|level| {
                level
                    .parts
                    .values()
                    .flatten()
                    .map(|e| e.mesh)
                    .chain(
                        level
                            .groups
                            .iter()
                            .flat_map(|g| g.batches.iter().map(|b| b.mesh)),
                    )
                    .filter_map(|mesh| self.meshes.get(mesh as usize))
                    .map(|mesh| mesh.indices.len() / 3)
                    .sum()
            })
            .collect()
    }

    /// Whether `bytes` is a cooked building file, from its first sixteen
    /// bytes: the identifier and version 2.
    #[must_use]
    pub fn is_cooked(bytes: &[u8]) -> bool {
        matches!(
            container::version_of(bytes, &crate::baked_file::IDENTIFIER),
            Ok(COOKED_VERSION)
        )
    }

    /// Read a file [`BakedBuilding::write_cooked`] or [`Prop::write_cooked`]
    /// produced, decoding every mesh.
    ///
    /// # Errors
    ///
    /// Whatever the bytes cannot account for: the identifier, a version that is
    /// not 2, a length past the end, a manifest that does not parse, a record
    /// that does not decode, or an index the manifest holds that names nothing.
    pub fn read(bytes: &[u8]) -> Result<Self, BakedError> {
        let sections = container::open(bytes, &crate::baked_file::IDENTIFIER, COOKED_VERSION)?;
        let mut building: Self = ron::from_str(sections.manifest)
            .map_err(|error| BakedError::Manifest(error.to_string()))?;
        let mut cursor = sections.table;
        for _ in 0..sections.count {
            let (kind, record, rest) = split_record(cursor)?;
            cursor = rest;
            match kind {
                RECORD_MESH => building
                    .meshes
                    .push(decode_mesh(record).map_err(mesh_error)?),
                RECORD_HULL => building.hulls.push(read_hull(record)?),
                other => {
                    return Err(BakedError::Mesh(format!("unknown record kind {other}")));
                }
            }
        }
        building.check()?;
        Ok(building)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "validates all cooked container tables"
    )]
    fn check(&self) -> Result<(), BakedError> {
        let bad = |what: String| Err(BakedError::Mesh(what));
        let [min, max] = self.bounds;
        if !(min.is_finite() && max.is_finite() && min.cmple(max).all()) {
            return bad("cooked bounds are non-finite or inverted".into());
        }
        for (name, values) in &self.tables {
            crate::name(name, "tables")?;
            if !values.iter().all(|v| v.is_finite()) {
                return bad(format!("table {name} holds a non-finite value"));
            }
        }
        for (index, collider) in self.root_colliders.iter().enumerate() {
            collider.check(&format!("root_colliders[{index}]"))?;
        }
        for (index, mount) in self.mounts.iter().enumerate() {
            let mpath = format!("mounts[{index}]");
            crate::require(
                !mount.id.trim().is_empty() && !mount.asset.trim().is_empty(),
                &mpath,
                "cooked glTF mount id and asset must not be empty",
            )?;
            mount.pose.validate(&format!("{mpath}.pose"))?;
            crate::require(
                mount.scale.is_finite() && mount.scale > 0.0,
                &format!("{mpath}.scale"),
                "cooked glTF mount scale must be finite and positive",
            )?;
        }
        if self.levels.is_empty() {
            return bad("a cooked building has no levels".into());
        }
        for instance in &self.instances {
            if self.palettes.get(instance.palette as usize).is_none() {
                return bad(format!(
                    "instance {} names palette {}",
                    instance.id, instance.palette
                ));
            }
        }
        for palette in &self.palettes {
            if palette
                .iter()
                .any(|(_, at)| *at as usize >= self.bindings.len())
            {
                return bad("a palette names a binding that is not there".into());
            }
        }
        for (index, level) in self.levels.iter().enumerate() {
            if level.until.is_some_and(|u| !(u.is_finite() && u > 0.0)) {
                return bad(format!(
                    "level {index} ends at a distance that is not positive"
                ));
            }
            if level.until.is_none() && index + 1 < self.levels.len() {
                return bad(format!(
                    "level {index} draws to any distance but is not the last"
                ));
            }
            if let Some(impostor) = &level.impostor {
                if index + 1 < self.levels.len() {
                    return bad("only the last level may be an impostor".into());
                }
                if !level.parts.is_empty() || !level.groups.is_empty() {
                    return bad("an impostor level draws the impostor instead of meshes".into());
                }
                impostor.check(&format!("levels[{index}].impostor"))?;
            }
            for element in level.parts.values().flatten() {
                if element.mesh as usize >= self.meshes.len() {
                    return bad(format!(
                        "element {} names mesh {}",
                        element.id, element.mesh
                    ));
                }
            }
            for batch in level.groups.iter().flat_map(|g| &g.batches) {
                if batch.mesh as usize >= self.meshes.len()
                    || batch.binding as usize >= self.bindings.len()
                {
                    return bad("a batch names a mesh or binding that is not there".into());
                }
            }
            // Every element of a placed part must find its slot in the
            // instance's palette, so a drawing walk never meets a slot it has
            // no binding for.
            for instance in &self.instances {
                for element in level.parts.get(&instance.part).into_iter().flatten() {
                    if self.binding_of(instance, &element.material_slot).is_none() {
                        return bad(format!(
                            "instance {} has no binding for slot {}",
                            instance.id, element.material_slot
                        ));
                    }
                }
            }
        }
        for hull in self.part_hulls.values().flatten() {
            if hull.hull as usize >= self.hulls.len() {
                return bad(format!(
                    "collider {} names hull {}",
                    hull.element, hull.hull
                ));
            }
        }
        Ok(())
    }
}

impl BoundSlots for CookedBuilding {
    fn bound_slots(&self) -> impl Iterator<Item = (String, &Binding)> {
        let instanced = self.instances.iter().flat_map(move |instance| {
            self.palettes
                .get(instance.palette as usize)
                .into_iter()
                .flatten()
                .filter_map(move |(slot, at)| {
                    Some((
                        format!("instances[{}].materials[{slot}]", instance.id),
                        self.bindings.get(*at as usize)?,
                    ))
                })
        });
        let uninstanced = self
            .instances
            .is_empty()
            .then_some(&self.levels)
            .into_iter()
            .flatten()
            .enumerate()
            .flat_map(move |(level_idx, level)| {
                level.groups.iter().flat_map(move |group| {
                    group
                        .batches
                        .iter()
                        .enumerate()
                        .filter_map(move |(batch_idx, batch)| {
                            Some((
                                format!(
                                    "levels[{level_idx}].groups[{}].batches[{batch_idx}]",
                                    group.id
                                ),
                                self.bindings.get(batch.binding as usize)?,
                            ))
                        })
                })
            });
        instanced.chain(uninstanced)
    }
}

fn pivot_of(bounds: [DVec3; 2]) -> [f32; 3] {
    ((bounds[0] + bounds[1]) * 0.5).as_vec3().to_array()
}

fn mesh_error(error: CookedMeshError) -> BakedError {
    BakedError::Mesh(error.to_string())
}

const RECORD_MESH: u8 = 0;
const RECORD_HULL: u8 = 1;

fn split_record(bytes: &[u8]) -> Result<(u8, &[u8], &[u8]), BakedError> {
    let truncated = || BakedError::Truncated("cooked table record");
    let (head, rest) = bytes.split_first_chunk::<5>().ok_or_else(truncated)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > rest.len() {
        return Err(truncated());
    }
    let (record, rest) = rest.split_at(len);
    Ok((head[0], record, rest))
}

fn read_hull(record: &[u8]) -> Result<Vec<DVec3>, BakedError> {
    if !record.len().is_multiple_of(24) {
        return Err(BakedError::Mesh("a hull is not whole points".into()));
    }
    let mut points = Vec::with_capacity(record.len() / 24);
    for chunk in record.as_chunks::<24>().0 {
        let f = |at: usize| {
            let mut word = [0; 8];
            word.copy_from_slice(&chunk[at..at + 8]);
            f64::from_le_bytes(word)
        };
        let point = DVec3::new(f(0), f(8), f(16));
        if !point.is_finite() {
            return Err(BakedError::Mesh("a non-finite hull point".into()));
        }
        points.push(point);
    }
    Ok(points)
}

// ------------------------------------------------------------------ cooking

/// The table being built: encoded records, each stored once.
#[derive(Default)]
struct Table {
    bytes: Vec<u8>,
    /// Records in the table, of any kind.
    count: u32,
    /// Records of each kind so far: an index in the manifest counts among its
    /// own kind, so the reader keeps two plain lists.
    per_kind: [u32; 2],
    /// Encoded record to its index among its kind, keyed by a hash and
    /// checked against the bytes themselves.
    seen: HashMap<u64, Vec<(u32, usize, usize)>>,
    /// Source mesh, pivot, placements and occluder set to the record index it
    /// cooked to, so a part that a coarser level did not change is encoded
    /// once and not once a level.
    encoded: HashMap<u64, u32>,
    /// Source mesh, pivot and placements to the surface data each occluder
    /// set baked for it and the record that holds it, so a level whose
    /// occluders shade a mesh about as an earlier level's did reuses that
    /// level's record.
    shaded: HashMap<u64, Vec<(Vec<[u8; 4]>, u32)>>,
}

/// The most two bakes of one mesh may differ by, in steps of 255 of local
/// occlusion or sky visibility at any vertex, for one record to serve both.
///
/// A level that drops a far wall or a small part changes a vertex's sky by a
/// ray or two of [`occlusion`](crate::occlusion)'s forty, three to six steps
/// for one placement and less once several are averaged. Three percent of the
/// ambient light at a vertex is not a shade anyone sees at the distance a
/// coarse level draws, and a second record for it costs the whole mesh again
/// in the file. A part that a dropped neighbour really shaded differs by tens
/// of steps and keeps its own record.
const SHARED_SURFACE_STEPS: u8 = 8;

/// Whether surface data `a` and `b` are close enough to share a record:
/// occlusion and sky within [`SHARED_SURFACE_STEPS`] at every vertex, and the
/// curvature and flags, which no occluder changes, equal.
fn surfaces_agree(a: &[[u8; 4]], b: &[[u8; 4]]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a[0].abs_diff(b[0]) <= SHARED_SURFACE_STEPS
                && a[1].abs_diff(b[1]) <= SHARED_SURFACE_STEPS
                && a[2..] == b[2..]
        })
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Table {
    fn push_record(&mut self, kind: u8, record: &[u8]) -> Result<u32, BakedError> {
        let len = u32::try_from(record.len())
            .map_err(|_| BakedError::Mesh("a record past 4 GiB".into()))?;
        let mut framed = Vec::with_capacity(record.len() + 5);
        framed.push(kind);
        framed.extend_from_slice(&len.to_le_bytes());
        framed.extend_from_slice(record);
        let hash = hash_bytes(&framed);
        if let Some(records) = self.seen.get(&hash)
            && let Some((index, _, _)) = records
                .iter()
                .find(|(_, from, to)| self.bytes[*from..*to] == framed[..])
        {
            return Ok(*index);
        }
        let start = self.bytes.len();
        self.bytes.extend_from_slice(&framed);
        let index = self.per_kind[usize::from(kind)];
        self.per_kind[usize::from(kind)] += 1;
        self.seen
            .entry(hash)
            .or_default()
            .push((index, start, self.bytes.len()));
        self.count += 1;
        Ok(index)
    }

    /// The mesh record of `mesh` drawn about `pivot` with Dual-AO baked
    /// against `bvh`, the occluder set numbered `at`. It is baked once per
    /// distinct mesh, pivot and occluder set, and shares the record of an
    /// earlier set whose bake agrees with it (see [`surfaces_agree`]). `None`
    /// for a mesh that draws nothing.
    fn mesh(
        &mut self,
        mesh: &TriangleMesh,
        pivot: [f32; 3],
        placements: &[Pose],
        (at, bvh): (usize, &crate::occlusion::OccluderBvh),
        tangents: TangentFn<'_>,
    ) -> Result<Option<u32>, BakedError> {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            return Ok(None);
        }
        let source = source_key(mesh, pivot, placements);
        let key = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (source, at).hash(&mut hasher);
            hasher.finish()
        };
        if let Some(index) = self.encoded.get(&key) {
            return Ok(Some(*index));
        }
        let surface = crate::occlusion::bake_mesh_surface_data(mesh, placements, bvh, &[], None);
        let index = self.shaded_record(source, surface, |surface| {
            encode_mesh_with_surface(mesh, pivot, tangents, Some(surface)).map_err(mesh_error)
        })?;
        self.encoded.insert(key, index);
        Ok(Some(index))
    }

    /// The record of the mesh `source` names with `surface` baked in: one an
    /// earlier occluder set made whose surface agrees with it, or a new one.
    fn shaded_record(
        &mut self,
        source: u64,
        surface: Vec<[u8; 4]>,
        encode: impl FnOnce(&[[u8; 4]]) -> Result<Vec<u8>, BakedError>,
    ) -> Result<u32, BakedError> {
        if let Some((_, index)) = self.shaded.get(&source).and_then(|earlier| {
            earlier
                .iter()
                .find(|(baked, _)| surfaces_agree(baked, &surface))
        }) {
            return Ok(*index);
        }
        let record = encode(&surface)?;
        let index = self.push_record(RECORD_MESH, &record)?;
        self.shaded
            .entry(source)
            .or_default()
            .push((surface, index));
        Ok(index)
    }
}

/// A hash of what [`encode_mesh_with_surface`] reads and of the placements the
/// mesh is shaded at, to tell two source meshes apart before paying for
/// tangents and Dual-AO raytracing.
fn source_key(mesh: &TriangleMesh, pivot: [f32; 3], placements: &[Pose]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for p in placements {
        p.translation.to_array().map(f64::to_bits).hash(&mut hasher);
        p.rotation.to_array().map(f64::to_bits).hash(&mut hasher);
    }
    for v in mesh.positions.iter().chain(&mesh.normals) {
        v.to_array().map(f64::to_bits).hash(&mut hasher);
    }
    for uv in &mesh.uvs {
        uv.map(f64::to_bits).hash(&mut hasher);
    }
    mesh.indices.hash(&mut hasher);
    for cut in mesh.cut_faces() {
        cut.hash(&mut hasher);
    }
    mesh.colors.is_some().hash(&mut hasher);
    if let Some(colors) = &mesh.colors {
        for color in colors {
            color.map(f32::to_bits).hash(&mut hasher);
        }
    }
    mesh.attributes.len().hash(&mut hasher);
    for (name, data) in &mesh.attributes {
        name.hash(&mut hasher);
        std::mem::discriminant(data).hash(&mut hasher);
        match data {
            VertexData::F32(values) => {
                for v in values {
                    v.to_bits().hash(&mut hasher);
                }
            }
            VertexData::F32x2(values) => {
                for v in values {
                    v.map(f32::to_bits).hash(&mut hasher);
                }
            }
            VertexData::F32x3(values) => {
                for v in values {
                    v.map(f32::to_bits).hash(&mut hasher);
                }
            }
            VertexData::F32x4(values) => {
                for v in values {
                    v.map(f32::to_bits).hash(&mut hasher);
                }
            }
            VertexData::U32(values) => values.hash(&mut hasher),
        }
    }
    pivot.map(f32::to_bits).hash(&mut hasher);
    hasher.finish()
}

#[derive(Default)]
struct BindingTable {
    bindings: Vec<Binding>,
    at: BTreeMap<Binding, u32>,
}

impl BindingTable {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a building has few bindings"
    )]
    fn index(&mut self, binding: &Binding) -> u32 {
        if let Some(at) = self.at.get(binding) {
            return *at;
        }
        let at = self.bindings.len() as u32;
        self.bindings.push(binding.clone());
        self.at.insert(binding.clone(), at);
        at
    }
}

/// The world-space triangles that shade `level`: every piece it draws, less
/// glass and glazing.
fn level_occluders(building: &crate::Building, level: &crate::BakedLevel) -> Vec<[glam::Vec3; 3]> {
    let mut occluders = Vec::new();
    for group in &level.groups {
        for batch in &group.batches {
            if !crate::occlusion::is_transparent_slot(&batch.binding.material) {
                crate::occlusion::append_world_triangles(
                    &batch.mesh,
                    Pose::default(),
                    &mut occluders,
                );
            }
        }
    }
    for inst in &building.recipe().instances {
        if let Some(elems) = level.parts.get(&inst.part) {
            for elem in elems {
                let mat = building
                    .material(&inst.id, &elem.material_slot)
                    .unwrap_or(&elem.material_slot);
                if !crate::occlusion::is_transparent_slot(&elem.material_slot)
                    && !crate::occlusion::is_transparent_slot(mat)
                {
                    crate::occlusion::append_world_triangles(&elem.mesh, inst.pose, &mut occluders);
                }
            }
        }
    }
    occluders
}

fn fitted_building_bounds(baked: &BakedBuilding) -> [DVec3; 2] {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for level in &baked.levels {
        for group in &level.groups {
            if let Some([g_min, g_max]) = group.bounds {
                min = min.min(g_min);
                max = max.max(g_max);
            }
            for batch in &group.batches {
                for &p in &batch.mesh.positions {
                    min = min.min(p);
                    max = max.max(p);
                }
            }
        }
        for instance in &baked.building().recipe().instances {
            if let Some(elements) = level.parts.get(&instance.part) {
                for element in elements {
                    for &p in &element.mesh.positions {
                        let placed = instance.pose.transform_point(p);
                        min = min.min(placed);
                        max = max.max(placed);
                    }
                }
            }
        }
    }
    if let Some(level_zero) = baked.level(0) {
        for collider in level_zero.colliders() {
            for p in collider.solid.vertices {
                min = min.min(p);
                max = max.max(p);
            }
        }
    }
    if min.cmple(max).all() {
        [min, max]
    } else {
        [DVec3::ZERO; 2]
    }
}

impl BakedBuilding {
    /// Write the building as a version 2 file: the cooked form a game draws.
    /// See [`CookedBuilding`] for what it holds and what it leaves out.
    ///
    /// # Errors
    ///
    /// A mesh that does not cook or a manifest that will not serialize.
    pub fn write_cooked(&self, tangents: TangentFn<'_>) -> Result<Vec<u8>, BakedError> {
        let (building, table) = self.cook(tangents)?;
        let manifest = container::manifest_text(&building)?;
        Ok(container::write_raw(
            &crate::baked_file::IDENTIFIER,
            COOKED_VERSION,
            &manifest,
            u64::from(table.count),
            &table.bytes,
        ))
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::too_many_lines,
        reason = "palettes are indexed by the table's own u32 counts, and cooking is one pass over the building in the order its file is laid out"
    )]
    fn cook(&self, tangents: TangentFn<'_>) -> Result<(CookedBuilding, Table), BakedError> {
        let building = self.building();
        let mut table = Table::default();
        let mut bindings = BindingTable::default();

        // Palettes: for each instance the binding of every slot its part's
        // elements declare, the set the recipe's own checks walk.
        let mut palettes: Vec<Vec<(String, u32)>> = Vec::new();
        let mut palette_at: HashMap<Vec<(String, u32)>, u32> = HashMap::new();
        let mut instances = Vec::with_capacity(building.recipe().instances.len());
        for instance in &building.recipe().instances {
            let part = building
                .part(&instance.part)
                .ok_or_else(|| BakedError::Mesh(format!("part {} is not there", instance.part)))?;
            let mut palette: Vec<(String, u32)> = Vec::new();
            for slot in part.elements.iter().flat_map(crate::Element::slots) {
                if palette.iter().any(|(name, _)| name == slot) {
                    continue;
                }
                let binding = building.binding(&instance.id, slot).ok_or_else(|| {
                    BakedError::Mesh(format!(
                        "instance {} has no binding for {slot}",
                        instance.id
                    ))
                })?;
                palette.push((slot.to_owned(), bindings.index(binding)));
            }
            palette.sort();
            let at = *palette_at.entry(palette.clone()).or_insert_with(|| {
                palettes.push(palette);
                (palettes.len() - 1) as u32
            });
            instances.push(CookedInstance {
                id: instance.id.clone(),
                part: instance.part.clone(),
                pose: instance.pose,
                storey: building.storey_of(&instance.id),
                palette: at,
            });
        }

        // A group is drawn about the centre of its bounds at the first level
        // it has any.
        let mut pivots: HashMap<&str, [f32; 3]> = HashMap::new();
        for group in self.levels.iter().flat_map(|level| &level.groups) {
            if let Some(bounds) = group.bounds {
                pivots
                    .entry(group.id.as_str())
                    .or_insert_with(|| pivot_of(bounds));
            }
        }

        // Record placements per part ID for multi-instance Dual-AO averaging,
        // and build one world-space occluder BVH per level (skipping
        // glass/glazing slots so daylight and sky visibility enter through
        // windows): a level is shaded only by what it draws. A level whose
        // occluders are exactly an earlier level's shares that level's BVH,
        // and so the meshes the two share are baked once.
        let mut part_placements: HashMap<&str, Vec<Pose>> = HashMap::new();
        for inst in &building.recipe().instances {
            part_placements
                .entry(inst.part.as_str())
                .or_default()
                .push(inst.pose);
        }
        let mut occluder_sets: Vec<Vec<[glam::Vec3; 3]>> = Vec::new();
        let mut bvhs: Vec<crate::occlusion::OccluderBvh> = Vec::new();
        let mut level_bvh: Vec<usize> = Vec::with_capacity(self.levels.len());
        for level in &self.levels {
            let occluders = level_occluders(building, level);
            let at = occluder_sets
                .iter()
                .position(|set| *set == occluders)
                .unwrap_or_else(|| {
                    bvhs.push(crate::occlusion::OccluderBvh::build(&occluders));
                    occluder_sets.push(occluders);
                    bvhs.len() - 1
                });
            level_bvh.push(at);
        }
        drop(occluder_sets);

        let mut levels = Vec::with_capacity(self.levels.len());
        for (level, &bvh_at) in self.levels.iter().zip(&level_bvh) {
            let occluder_bvh = (bvh_at, &bvhs[bvh_at]);
            let mut triangles = 0usize;
            let mut parts = BTreeMap::new();
            for (id, elements) in &level.parts {
                let placements = part_placements
                    .get(id.as_str())
                    .map_or(&[][..], Vec::as_slice);
                let mut cooked = Vec::with_capacity(elements.len());
                for element in elements {
                    if let Some(mesh) =
                        table.mesh(&element.mesh, [0.0; 3], placements, occluder_bvh, tangents)?
                    {
                        triangles += element.mesh.triangle_count();
                        cooked.push(CookedElement {
                            id: element.id.clone(),
                            material_slot: element.material_slot.clone(),
                            is_cut: element.is_cut,
                            side: element.side,
                            zone: element.zone.clone(),
                            mesh,
                        });
                    }
                }
                parts.insert(id.clone(), cooked);
            }
            let mut groups = Vec::with_capacity(level.groups.len());
            let world_pose = [Pose::default()];
            for group in &level.groups {
                let pivot = pivots.get(group.id.as_str()).copied().unwrap_or([0.0; 3]);
                let mut batches = Vec::with_capacity(group.batches.len());
                for batch in &group.batches {
                    if let Some(mesh) =
                        table.mesh(&batch.mesh, pivot, &world_pose, occluder_bvh, tangents)?
                    {
                        triangles += batch.mesh.triangle_count();
                        batches.push(CookedBatch {
                            binding: bindings.index(&batch.binding),
                            side: batch.side,
                            zone: batch.zone.clone(),
                            mesh,
                        });
                    }
                }
                groups.push(CookedGroup {
                    id: group.id.clone(),
                    storey: group.storey,
                    operands: group.operands.clone(),
                    batches,
                    bounds: group.bounds,
                });
            }
            levels.push(CookedLevel {
                until: level.until,
                cast_shadows: true,
                parts,
                groups,
                impostor: None,
                triangles,
            });
        }

        let mut part_hulls: BTreeMap<String, Vec<CookedHull>> = BTreeMap::new();
        for (id, colliders) in &self.part_colliders {
            for collider in colliders {
                let mut record = Vec::with_capacity(collider.solid.vertices.len() * 24);
                for v in &collider.solid.vertices {
                    for c in v.to_array() {
                        record.extend_from_slice(&c.to_le_bytes());
                    }
                }
                let hull = table.push_record(RECORD_HULL, &record)?;
                part_hulls.entry(id.clone()).or_default().push(CookedHull {
                    element: collider.id.clone(),
                    hull,
                });
            }
        }

        let level_zero = self
            .level(0)
            .ok_or_else(|| BakedError::Mesh("a baked building has no level zero".into()))?;
        let portals = level_zero
            .portals()
            .into_iter()
            .map(|portal| CookedPortal {
                id: portal.id,
                instance: portal.instance,
                element: portal.element,
                corners: portal.corners.map(|c| c.to_array()),
                normal: portal.normal.to_array(),
                storey: portal.storey,
            })
            .collect();

        let cooked = CookedBuilding {
            id: building.recipe().id.clone(),
            bounds: fitted_building_bounds(self),
            instances,
            bindings: bindings.bindings,
            palettes,
            levels,
            rooms: building.rooms().to_vec(),
            portals,
            part_hulls,
            root_colliders: Vec::new(),
            mounts: building.gltf_mounts(),
            tables: BTreeMap::new(),
            meshes: Vec::new(),
            hulls: Vec::new(),
        };
        Ok((cooked, table))
    }
}

impl Prop {
    /// Write the prop as a cooked version 2 `.ashlar` file: quantised,
    /// `meshopt`-encoded meshes with tangents, colours, named vertex attributes,
    /// shadow flags, optional impostor level and root colliders, drawn by the
    /// same runtime path as a cooked building.
    ///
    /// # Errors
    ///
    /// A prop that fails [`Prop::check`], a mesh that does not cook, or a
    /// manifest that will not serialize.
    pub fn write_cooked(&self, tangents: TangentFn<'_>) -> Result<Vec<u8>, BakedError> {
        self.check()?;
        let mut table = Table::default();
        let mut bindings = BindingTable::default();
        // One occluder BVH per level, as a building's: a coarse level is
        // shaded only by what it draws.
        let mut occluder_sets: Vec<Vec<[glam::Vec3; 3]>> = Vec::new();
        let mut bvhs: Vec<crate::occlusion::OccluderBvh> = Vec::new();
        let mut level_bvh: Vec<usize> = Vec::with_capacity(self.levels.len());
        for level in &self.levels {
            let mut occluders = Vec::new();
            for piece in &level.pieces {
                if !crate::occlusion::is_transparent_slot(&piece.material)
                    && !piece.mesh.attributes.contains_key("ashlar:ao_sky")
                {
                    crate::occlusion::append_world_triangles(
                        &piece.mesh,
                        Pose::default(),
                        &mut occluders,
                    );
                }
            }
            let at = occluder_sets
                .iter()
                .position(|set| *set == occluders)
                .unwrap_or_else(|| {
                    bvhs.push(crate::occlusion::OccluderBvh::build(&occluders));
                    occluder_sets.push(occluders);
                    bvhs.len() - 1
                });
            level_bvh.push(at);
        }
        drop(occluder_sets);
        let world_pose = [Pose::default()];
        let mut levels = Vec::with_capacity(self.levels.len());
        for (level, &bvh_at) in self.levels.iter().zip(&level_bvh) {
            let prop_bvh = (bvh_at, &bvhs[bvh_at]);
            let mut triangles = 0usize;
            let mut groups = Vec::with_capacity(level.pieces.len());
            for (piece_idx, piece) in level.pieces.iter().enumerate() {
                let mut batches = Vec::new();
                if let Some(mesh) =
                    table.mesh(&piece.mesh, [0.0; 3], &world_pose, prop_bvh, tangents)?
                {
                    triangles += piece.mesh.triangle_count();
                    batches.push(CookedBatch {
                        binding: bindings.index(&Binding::new(&piece.material)),
                        side: Side::Exterior,
                        zone: crate::ZoneId::Exterior,
                        mesh,
                    });
                }
                groups.push(CookedGroup {
                    id: format!("piece{piece_idx}"),
                    storey: None,
                    operands: Vec::new(),
                    batches,
                    bounds: None,
                });
            }
            levels.push(CookedLevel {
                until: level.until,
                cast_shadows: level.cast_shadows,
                parts: BTreeMap::new(),
                groups,
                impostor: level.impostor.clone(),
                triangles,
            });
        }
        let cooked = CookedBuilding {
            id: self.id.clone(),
            bounds: self.bounds,
            instances: Vec::new(),
            bindings: bindings.bindings,
            palettes: Vec::new(),
            levels,
            rooms: Vec::new(),
            portals: Vec::new(),
            part_hulls: BTreeMap::new(),
            root_colliders: self.colliders.clone(),
            mounts: self.mounts.clone(),
            tables: self.tables.clone(),
            meshes: Vec::new(),
            hulls: Vec::new(),
        };
        let manifest = container::manifest_text(&cooked)?;
        Ok(container::write_raw(
            &crate::baked_file::IDENTIFIER,
            COOKED_VERSION,
            &manifest,
            u64::from(table.count),
            &table.bytes,
        ))
    }
}

impl From<CookedMeshError> for BakedError {
    fn from(error: CookedMeshError) -> Self {
        mesh_error(error)
    }
}
