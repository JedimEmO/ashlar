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
use crate::cooked_mesh::{CookedMesh, CookedMeshError, TangentFn, decode_mesh, encode_mesh};
use crate::{
    Binding, BoundSlots, ConvexSolid, Operand, PieceOrigin, Pose, Room, Side, TriangleMesh,
    baked::BakedBuilding,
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
    /// Index into [`CookedBuilding::meshes`].
    pub mesh: u32,
}

/// The faces of one merge group that share a binding and a side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBatch {
    /// Index into [`CookedBuilding::bindings`].
    pub binding: u32,
    /// The side its faces are seen from.
    pub side: Side,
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

/// One level of detail.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedLevel {
    /// Distance at which this level hands over to the next; `None` on the last.
    pub until: Option<f32>,
    /// Element meshes per part id, as [`crate::BakedLevel::parts`], with the
    /// empty ones left out.
    pub parts: BTreeMap<String, Vec<CookedElement>>,
    /// Merged groups, with the empty batches left out.
    pub groups: Vec<CookedGroup>,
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

/// A building as a game draws it, made by [`BakedBuilding::write_cooked`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedBuilding {
    /// The building's id.
    pub id: String,
    /// Every placement, in the order the recipe placed them.
    pub instances: Vec<CookedInstance>,
    /// Every distinct binding a slot wears.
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

    /// Read a file [`BakedBuilding::write_cooked`] produced, decoding every
    /// mesh.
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

    fn check(&self) -> Result<(), BakedError> {
        let bad = |what: String| Err(BakedError::Mesh(what));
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
        self.instances.iter().flat_map(move |instance| {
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
        })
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
    /// Source mesh and pivot to the record index it cooked to, so a part that
    /// a coarser level did not change is encoded once and not once a level.
    encoded: HashMap<u64, u32>,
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

    /// The mesh record of `mesh` drawn about `pivot`, cooked once per distinct
    /// mesh and pivot. `None` for a mesh that draws nothing.
    fn mesh(
        &mut self,
        mesh: &TriangleMesh,
        pivot: [f32; 3],
        tangents: TangentFn<'_>,
    ) -> Result<Option<u32>, BakedError> {
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            return Ok(None);
        }
        let key = source_key(mesh, pivot);
        if let Some(index) = self.encoded.get(&key) {
            return Ok(Some(*index));
        }
        let record = encode_mesh(mesh, pivot, tangents).map_err(mesh_error)?;
        let index = self.push_record(RECORD_MESH, &record)?;
        self.encoded.insert(key, index);
        Ok(Some(index))
    }
}

/// A hash of what [`encode_mesh`] reads, to tell two source meshes apart before
/// paying for the tangents.
fn source_key(mesh: &TriangleMesh, pivot: [f32; 3]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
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

impl BakedBuilding {
    /// Write the building as a version 2 file: the cooked form a game draws.
    /// See [`CookedBuilding`] for what it holds and what it leaves out.
    ///
    /// # Errors
    ///
    /// A mesh that does not cook, a building that has been damaged (a group
    /// with a triangle collider is a record of a hit and has no cooked form),
    /// or a manifest that will not serialize.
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

        let mut levels = Vec::with_capacity(self.levels.len());
        for level in &self.levels {
            let mut parts = BTreeMap::new();
            for (id, elements) in &level.parts {
                let mut cooked = Vec::with_capacity(elements.len());
                for element in elements {
                    if let Some(mesh) = table.mesh(&element.mesh, [0.0; 3], tangents)? {
                        cooked.push(CookedElement {
                            id: element.id.clone(),
                            material_slot: element.material_slot.clone(),
                            is_cut: element.is_cut,
                            side: element.side,
                            mesh,
                        });
                    }
                }
                parts.insert(id.clone(), cooked);
            }
            let mut groups = Vec::with_capacity(level.groups.len());
            for group in &level.groups {
                if group.collider.is_some() {
                    return Err(BakedError::Mesh(
                        "a damaged group has no cooked form".into(),
                    ));
                }
                let pivot = pivots.get(group.id.as_str()).copied().unwrap_or([0.0; 3]);
                let mut batches = Vec::with_capacity(group.batches.len());
                for batch in &group.batches {
                    if let Some(mesh) = table.mesh(&batch.mesh, pivot, tangents)? {
                        batches.push(CookedBatch {
                            binding: bindings.index(&batch.binding),
                            side: batch.side,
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
                parts,
                groups,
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
            instances,
            bindings: bindings.bindings,
            palettes,
            levels,
            rooms: building.rooms().to_vec(),
            portals,
            part_hulls,
            meshes: Vec::new(),
            hulls: Vec::new(),
        };
        Ok((cooked, table))
    }
}

impl From<CookedMeshError> for BakedError {
    fn from(error: CookedMeshError) -> Self {
        mesh_error(error)
    }
}
