//! A building evaluated ahead of time, at every level of detail, as one file.
//!
//! A game should not link a geometry kernel. [`MeshedBuilding`] is what a
//! backend makes of a recipe, and everything in it is plain data — triangles,
//! convex proxies, portals — so it can be made once, in a content step, and
//! written to disk. [`BakedBuilding`] is that result with its coarser levels
//! beside it: level zero is the building as authored, and each level after it
//! is the same building simplified for a greater distance (see
//! `ashlar_manifold::bake` for how they are made). A renderer draws the level
//! [`BakedBuilding::level`] answers through the same [`MeshedBuilding::pieces`]
//! walk it would use on a freshly meshed building, so nothing downstream knows
//! the difference.
//!
//! [`BakedBuilding::write`] and [`BakedBuilding::read`] are the file. See
//! ADR 0006 for why it looks the way it does.
//!
//! ```
//! use ashlar::{BakedBuilding, BakedLevel, Building, Element, Geometry, Instance, Part};
//! # use std::collections::BTreeMap;
//! let building = Building::builder("example:box")
//!     .part(Part::builder("example:part").element(Element::new("body", Geometry::cuboid([1.0; 3]), "wall")).build()?)
//!     .instance(Instance::new("one", "example:part"))
//!     .material("wall", "example:plaster")
//!     .build()?;
//! let baked = BakedBuilding::new(building, vec![BakedLevel::default()], BTreeMap::new(), BTreeMap::new());
//! let bytes = baked.write()?;
//! let back = BakedBuilding::read(&bytes)?;
//! assert_eq!(back.levels.len(), 1);
//! assert_eq!(back.building().recipe().id, "example:box");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The container
//!
//! Twelve identifying bytes, a version, then two sections, each length
//! prefixed: a RON *manifest* holding the recipe and every level's structure
//! with each triangle mesh replaced by an index, and a binary *mesh table*
//! holding those meshes as little-endian arrays. Structure stays readable
//! and diffable; bulk stays compact. Positions, normals and UVs narrow to
//! `f32` on disk, exactly as they do on their way to a GPU, and widen again on
//! read; indices and face provenance are stored as written. A prop file
//! ([`crate::prop`]) is the same container with a manifest of its own.
use std::collections::BTreeMap;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::container::{self, ContainerError, MeshTable};
use crate::fracture::{ElementFracture, Shard};
use crate::{
    Binding, Building, BuildingRecipe, ConvexSolid, ElementCollider, ElementMesh, GroupBatch,
    MergedGroup, MeshedBuilding, Operand, PortalShape, Side, ThingMeta, TriangleMesh,
    ValidationError,
};

/// The twelve bytes every baked building starts with, shaped as KTX2's and the
/// strand set's identifiers are: a high byte, a readable name, and a line-ending
/// trap.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'B', b'L', b'D', b'G', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The version of the full file, which [`BakedBuilding::write`] writes and
/// [`BakedBuilding::read`] reads. The cooked file is
/// [`COOKED_VERSION`](crate::COOKED_VERSION).
pub const VERSION: u32 = 1;

/// One level of detail: the building's drawable geometry, simplified or not.
#[derive(Clone, Debug, Default)]
pub struct BakedLevel {
    /// Distance in metres from the camera at which this level stops drawing and
    /// the next one starts. `None` on the last level, which draws to any
    /// distance; a game that wants the building culled past it gives its last
    /// level a distance and bakes no level after it.
    pub until: Option<f32>,
    /// Element meshes per part id, in part space, as [`MeshedBuilding::parts`].
    pub parts: BTreeMap<String, Vec<ElementMesh>>,
    /// Merged groups in building space, as [`MeshedBuilding::groups`]. For a
    /// level baked concatenated ([`LodPolicy::cell`](crate::LodPolicy::cell)),
    /// its cells, and `parts` is empty.
    pub groups: Vec<MergedGroup>,
}

/// A building and every level of detail of it, ready to draw without a kernel.
#[derive(Clone, Debug)]
pub struct BakedBuilding {
    building: Building,
    /// Level zero first, then each coarser level.
    pub levels: Vec<BakedLevel>,
    /// Collision proxies per part id, from level zero: a proxy does not coarsen
    /// with distance, because physics runs at every distance.
    pub part_colliders: BTreeMap<String, Vec<ElementCollider>>,
    /// Portals per part id, from level zero.
    pub part_portals: BTreeMap<String, Vec<(String, PortalShape)>>,
    /// The shards of every [fracturable](crate::Element::fracture) element,
    /// per part id, cut from level zero's geometry. Empty for a building that
    /// breaks nowhere.
    pub fractures: BTreeMap<String, Vec<ElementFracture>>,
    /// What the building is when it is a thing; cooked into
    /// [`CookedBuilding::thing`](crate::CookedBuilding::thing). Not in the full file.
    thing: Option<ThingMeta>,
    /// Whether each level casts shadows when cooked; every level does when `None`. Not in
    /// the full file.
    level_shadows: Option<Vec<bool>>,
}

/// Why a baked building could not be written or read.
#[derive(Debug, thiserror::Error)]
pub enum BakedError {
    /// The bytes do not start with [`IDENTIFIER`].
    #[error("not a baked ashlar building")]
    Identifier,
    /// A version this reader does not read: [`BakedBuilding`] reads the full
    /// file, version 1, and a cooked file, version 5, is a
    /// [`CookedBuilding`](crate::CookedBuilding), which reads no other.
    #[error("baked building version {0}; this reader reads version {VERSION}")]
    Version(u32),
    /// A length or offset points past the end of the file.
    #[error("baked building is truncated at {0}")]
    Truncated(&'static str),
    /// The manifest is not valid RON for this version.
    #[error("baked building manifest: {0}")]
    Manifest(String),
    /// A mesh index in the manifest names no mesh in the table, or a mesh's
    /// arrays disagree with one another.
    #[error("baked building mesh table: {0}")]
    Mesh(String),
    /// The recipe inside no longer validates.
    #[error("baked building recipe: {0}")]
    Recipe(#[from] ValidationError),
}

impl BakedBuilding {
    /// Assemble a baked building from its parts. Level zero must come first.
    ///
    /// Nothing is checked here, because a mesher assembles it from what it
    /// just made; [`write`](Self::write) checks it against its recipe exactly
    /// as [`read`](Self::read) does, so a file that writes also reads.
    #[must_use]
    pub fn new(
        building: Building,
        levels: Vec<BakedLevel>,
        part_colliders: BTreeMap<String, Vec<ElementCollider>>,
        part_portals: BTreeMap<String, Vec<(String, PortalShape)>>,
    ) -> Self {
        Self {
            building,
            levels,
            part_colliders,
            part_portals,
            fractures: BTreeMap::new(),
            thing: None,
            level_shadows: None,
        }
    }

    /// Cook with this metadata as the file's
    /// [`thing`](crate::CookedBuilding::thing): the file is then a thing a building may
    /// place by reference. The full file does not carry it.
    #[must_use]
    pub fn with_thing(mut self, meta: ThingMeta) -> Self {
        self.thing = Some(meta);
        self
    }

    /// Cook each level with this shadow flag, level zero first; by default every level casts.
    /// A thing's class says which of its levels cast: a cup casts at none. The full file does
    /// not carry it.
    ///
    /// # Errors
    ///
    /// [`BakedError::Recipe`] at `shadows` when there is not one flag per level.
    pub fn with_level_shadows(mut self, shadows: Vec<bool>) -> Result<Self, BakedError> {
        if shadows.len() != self.levels.len() {
            return Err(BakedError::Recipe(ValidationError {
                path: "shadows".into(),
                reason: format!(
                    "one shadow flag a level: {} levels, {} flags",
                    self.levels.len(),
                    shadows.len()
                ),
            }));
        }
        self.level_shadows = Some(shadows);
        Ok(self)
    }

    /// The metadata [`with_thing`](Self::with_thing) set.
    #[must_use]
    pub fn thing(&self) -> Option<&ThingMeta> {
        self.thing.as_ref()
    }

    /// Whether level `index` casts shadows when cooked.
    #[must_use]
    pub fn level_casts(&self, index: usize) -> bool {
        self.level_shadows
            .as_ref()
            .and_then(|shadows| shadows.get(index).copied())
            .unwrap_or(true)
    }

    /// This building with the shards of its fracturable elements, per part
    /// id. [`new`](Self::new) leaves them empty, since a kernel cuts them.
    #[must_use]
    pub fn with_fractures(mut self, fractures: BTreeMap<String, Vec<ElementFracture>>) -> Self {
        self.fractures = fractures;
        self
    }

    /// Wrap an already-meshed building (such as a diorama composed via
    /// [`MeshedBuilding::with_props`]) as a single-level [`BakedBuilding`]
    /// ready for [`Self::write`] or [`Self::write_cooked`].
    #[must_use]
    pub fn from_meshed(meshed: MeshedBuilding) -> Self {
        Self::new(
            meshed.building,
            vec![BakedLevel {
                until: None,
                parts: meshed.parts,
                groups: meshed.groups,
            }],
            meshed.part_colliders,
            meshed.part_portals,
        )
    }

    /// Append placed `(Prop, Pose, scale)` assets to every level, each level
    /// taking the prop level drawn where that level starts to draw: level zero
    /// at 0 m, and every later level at the `until` of the one before it.
    ///
    /// A level of a building covers a band of distances and a prop level
    /// another, and the two ladders need not agree. The prop level at the near
    /// edge of the band is the finer of those the band covers, so a prop never
    /// shows coarser than its own ladder asks for. See
    /// [`Prop::level_at`](crate::prop::Prop::level_at) for impostor levels and
    /// levels that draw nothing.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if any prop identifier, material key,
    /// or placement pose fails validation.
    pub fn with_props(
        mut self,
        placed: &[(crate::prop::Prop, crate::Pose, f64)],
    ) -> Result<Self, ValidationError> {
        if placed.is_empty() {
            return Ok(self);
        }
        let starts: Vec<f32> = std::iter::once(0.0)
            .chain(
                self.levels
                    .iter()
                    .map(|level| level.until.unwrap_or(f32::INFINITY)),
            )
            .take(self.levels.len())
            .collect();
        let mut recipe = self.building.recipe().clone();
        let mut parts: Vec<&mut BTreeMap<String, Vec<ElementMesh>>> = self
            .levels
            .iter_mut()
            .map(|level| &mut level.parts)
            .collect();
        crate::meshed::append_props_into(&mut recipe, &mut parts, &|_| starts.clone(), placed)?;
        self.building = recipe.build()?;
        Ok(self)
    }

    /// The validated recipe this was baked from.
    #[must_use]
    pub fn building(&self) -> &Building {
        &self.building
    }

    /// One level as a [`MeshedBuilding`], so every consumer of a freshly meshed
    /// building — [`MeshedBuilding::pieces`], the colliders, the portals —
    /// draws a baked one unchanged. Colliders and portals are level zero's at
    /// every level. `None` past the last level.
    #[must_use]
    pub fn level(&self, index: usize) -> Option<MeshedBuilding> {
        let level = self.levels.get(index)?;
        Some(MeshedBuilding {
            building: self.building.clone(),
            parts: level.parts.clone(),
            part_colliders: self.part_colliders.clone(),
            part_portals: self.part_portals.clone(),
            groups: level.groups.clone(),
        })
    }

    /// Unique triangles per level: every part mesh once and every group batch.
    #[must_use]
    pub fn triangles(&self) -> Vec<usize> {
        self.levels
            .iter()
            .map(|level| {
                level
                    .parts
                    .values()
                    .flatten()
                    .map(|element| element.mesh.triangle_count())
                    .sum::<usize>()
                    + level
                        .groups
                        .iter()
                        .flat_map(|group| &group.batches)
                        .map(|batch| batch.mesh.triangle_count())
                        .sum::<usize>()
            })
            .collect()
    }

    /// Remove coplanar opposing abutment faces across groups in every level,
    /// returning the total number of hidden triangles removed.
    pub fn cull_abutments(&mut self) -> usize {
        self.levels
            .iter_mut()
            .map(|level| crate::retriangulate::cull_coplanar_abutments(&mut level.groups, 5e-4))
            .sum()
    }

    /// What `read` would refuse is refused before a byte is written: a mesh
    /// whose arrays disagree, and a face origin whose index would collide with
    /// the two bits that store its kind.
    fn check_writable(&self) -> Result<(), BakedError> {
        check_against_recipe(
            &self.building,
            &self.levels,
            &self.part_colliders,
            &self.part_portals,
        )?;
        check_fractures(&self.building, &self.fractures)?;
        let shards = self
            .fractures
            .values()
            .flatten()
            .flat_map(|fracture| &fracture.shards)
            .flat_map(|shard| shard.meshes.iter().map(|element| &element.mesh));
        for mesh in self
            .levels
            .iter()
            .flat_map(|level| {
                level
                    .parts
                    .values()
                    .flatten()
                    .map(|element| &element.mesh)
                    .chain(
                        level
                            .groups
                            .iter()
                            .flat_map(|group| group.batches.iter().map(|b| &b.mesh)),
                    )
            })
            .chain(shards)
        {
            if !mesh.is_consistent() {
                return Err(BakedError::Mesh("a mesh's arrays disagree".into()));
            }
            if container::origin_overflows(mesh) {
                return Err(BakedError::Mesh("a face origin index past 2^30".into()));
            }
        }
        Ok(())
    }

    /// The file: identifier, version, a RON manifest and a binary mesh table.
    ///
    /// # Errors
    ///
    /// [`BakedError::Mesh`] for a mesh whose arrays disagree or whose face
    /// provenance does not fit the file, and [`BakedError::Manifest`] if the
    /// manifest will not serialize, which a validated building does not do.
    pub fn write(&self) -> Result<Vec<u8>, BakedError> {
        self.check_writable()?;
        let mut table = MeshTable::default();
        let manifest = Manifest {
            recipe: self.building.recipe().clone(),
            levels: self
                .levels
                .iter()
                .map(|level| ManifestLevel {
                    until: level.until,
                    parts: level
                        .parts
                        .iter()
                        .map(|(id, elements)| {
                            let elements = elements
                                .iter()
                                .map(|element| manifest_element(element, &mut table))
                                .collect();
                            (id.clone(), elements)
                        })
                        .collect(),
                    groups: level
                        .groups
                        .iter()
                        .map(|group| ManifestGroup {
                            id: group.id.clone(),
                            storey: group.storey,
                            operands: group
                                .operands
                                .iter()
                                .map(|o| (o.instance.clone(), o.element.clone()))
                                .collect(),
                            batches: group
                                .batches
                                .iter()
                                .map(|batch| ManifestBatch {
                                    binding: batch.binding.clone(),
                                    side: batch.side,
                                    zone: batch.zone.clone(),
                                    mesh: table.push(&batch.mesh),
                                })
                                .collect(),
                            bounds: group.bounds.map(|[a, b]| [a.to_array(), b.to_array()]),
                        })
                        .collect(),
                })
                .collect(),
            colliders: self
                .part_colliders
                .iter()
                .map(|(id, colliders)| {
                    let colliders = colliders
                        .iter()
                        .map(|c| {
                            (
                                c.id.clone(),
                                c.solid.vertices.iter().map(DVec3::to_array).collect(),
                            )
                        })
                        .collect();
                    (id.clone(), colliders)
                })
                .collect(),
            portals: self
                .part_portals
                .iter()
                .map(|(id, portals)| {
                    let portals = portals
                        .iter()
                        .map(|(element, shape)| ManifestPortal {
                            element: element.clone(),
                            id: shape.id.clone(),
                            corners: shape.corners.map(|c| c.to_array()),
                            normal: shape.normal.to_array(),
                        })
                        .collect();
                    (id.clone(), portals)
                })
                .collect(),
            fractures: manifest_fractures(&self.fractures, &mut table),
        };
        let manifest = container::manifest_text(&manifest)?;
        Ok(container::write(&IDENTIFIER, VERSION, &manifest, &table))
    }

    /// Read a file [`write`](Self::write) produced, revalidating the recipe.
    ///
    /// # Errors
    ///
    /// Whatever the bytes cannot account for, by kind: the identifier, the
    /// version, a length past the end, a manifest that does not parse, a mesh
    /// index or array that does not fit, a recipe that does not validate.
    pub fn read(bytes: &[u8]) -> Result<Self, BakedError> {
        let sections = container::open(bytes, &IDENTIFIER, VERSION)?;
        let manifest: Manifest = ron::from_str(sections.manifest)
            .map_err(|error| BakedError::Manifest(error.to_string()))?;
        let meshes = container::read_table(sections.table, sections.count)?;
        let mesh = |index: u32| -> Result<TriangleMesh, BakedError> {
            meshes
                .get(index as usize)
                .cloned()
                .ok_or_else(|| BakedError::Mesh(format!("no mesh {index}")))
        };
        let building = manifest.recipe.build()?;
        let levels = manifest
            .levels
            .into_iter()
            .map(|level| decode_level(level, &mesh))
            .collect::<Result<Vec<_>, _>>()?;
        let part_colliders = decode_colliders(manifest.colliders);
        let part_portals = decode_portals(manifest.portals);
        check_against_recipe(&building, &levels, &part_colliders, &part_portals)?;
        let fractures = decode_fractures(manifest.fractures, &mesh)?;
        check_fractures(&building, &fractures)?;
        Ok(Self {
            building,
            levels,
            part_colliders,
            part_portals,
            fractures,
            thing: None,
            level_shadows: None,
        })
    }
}

impl From<ContainerError> for BakedError {
    fn from(error: ContainerError) -> Self {
        match error {
            ContainerError::Identifier => Self::Identifier,
            ContainerError::Version(version) => Self::Version(version),
            ContainerError::Truncated(what) => Self::Truncated(what),
            ContainerError::Manifest(message) => Self::Manifest(message),
            ContainerError::Mesh(message) => Self::Mesh(message),
        }
    }
}

/// Boolean results have no rule for interpolating arbitrary vertex attributes.
fn no_vertex_data(mesh: &TriangleMesh) -> Result<(), BakedError> {
    if mesh.has_vertex_data() {
        return Err(BakedError::Mesh(
            "a solid building mesh carries vertex colours or attributes".into(),
        ));
    }
    Ok(())
}

/// Everything a level names must be something the recipe declares: a part
/// the recipe holds, and on each of its element meshes a slot one of that
/// part's elements names. The recipe validated binds every such slot on every
/// instance, so a file that passes this cannot make a drawing walk meet a slot
/// it has no binding for. A level may leave a part out: a coarse level drops
/// what it simplified away.
fn check_against_recipe(
    building: &Building,
    levels: &[BakedLevel],
    colliders: &BTreeMap<String, Vec<ElementCollider>>,
    portals: &BTreeMap<String, Vec<(String, PortalShape)>>,
) -> Result<(), BakedError> {
    let part = |id: &str| {
        building
            .part(id)
            .ok_or_else(|| BakedError::Mesh(format!("part {id} is not in the recipe")))
    };
    if levels.is_empty() {
        return Err(BakedError::Mesh("a baked building has no levels".into()));
    }
    for (index, level) in levels.iter().enumerate() {
        if level
            .until
            .is_some_and(|until| !(until.is_finite() && until > 0.0))
        {
            return Err(BakedError::Mesh(format!(
                "level {index} ends at a distance that is not a positive number"
            )));
        }
        for (id, elements) in &level.parts {
            let declared = part(id)?;
            for element in elements {
                let authored = declared.elements.iter().find(|authored| {
                    authored.id == element.id
                        && authored.slots().any(|slot| slot == element.material_slot)
                });
                let Some(authored) = authored else {
                    return Err(BakedError::Mesh(format!(
                        "level {index}: part {id} has no element {} on slot {}",
                        element.id, element.material_slot
                    )));
                };
                if !matches!(authored.geometry.shape, crate::Shape::SurfaceMesh { .. }) {
                    no_vertex_data(&element.mesh)?;
                }
            }
        }
        for batch in level.groups.iter().flat_map(|group| &group.batches) {
            no_vertex_data(&batch.mesh)?;
        }
        if level.until.is_none() && index + 1 < levels.len() {
            return Err(BakedError::Mesh(format!(
                "level {index} draws to any distance but is not the last"
            )));
        }
        if index > 0 && level.until.is_some() && levels[index - 1].until >= level.until {
            return Err(BakedError::Mesh(format!(
                "level {index} does not reach further than level {}",
                index - 1
            )));
        }
    }
    for id in colliders.keys().chain(portals.keys()) {
        part(id)?;
    }
    Ok(())
}

type MeshOf<'a> = dyn Fn(u32) -> Result<TriangleMesh, BakedError> + 'a;

/// A drawn building mesh: see [`container::drawable`], and no vertex data.
fn drawable(mesh: TriangleMesh) -> Result<TriangleMesh, BakedError> {
    let mesh = container::drawable(mesh)?;
    no_vertex_data(&mesh)?;
    Ok(mesh)
}

fn manifest_element(element: &ElementMesh, table: &mut MeshTable) -> ManifestElement {
    ManifestElement {
        id: element.id.clone(),
        material_slot: element.material_slot.clone(),
        is_cut: element.is_cut,
        side: element.side,
        zone: element.zone.clone(),
        mesh: table.push(&element.mesh),
    }
}

fn manifest_fractures(
    fractures: &BTreeMap<String, Vec<ElementFracture>>,
    table: &mut MeshTable,
) -> BTreeMap<String, Vec<ManifestFracture>> {
    fractures
        .iter()
        .map(|(id, fractures)| {
            let fractures = fractures
                .iter()
                .map(|fracture| ManifestFracture {
                    element: fracture.element.clone(),
                    shards: fracture
                        .shards
                        .iter()
                        .map(|shard| ManifestShard {
                            meshes: shard
                                .meshes
                                .iter()
                                .map(|element| manifest_element(element, table))
                                .collect(),
                            hull: shard.hull.vertices.iter().map(DVec3::to_array).collect(),
                            centroid: shard.centroid.to_array(),
                            volume: shard.volume,
                        })
                        .collect(),
                })
                .collect();
            (id.clone(), fractures)
        })
        .collect()
}

fn decode_element(element: ManifestElement, mesh: &MeshOf<'_>) -> Result<ElementMesh, BakedError> {
    Ok(ElementMesh {
        id: element.id,
        material_slot: element.material_slot,
        is_cut: element.is_cut,
        side: element.side,
        zone: element.zone,
        mesh: container::drawable(mesh(element.mesh)?)?,
    })
}

fn decode_fractures(
    fractures: BTreeMap<String, Vec<ManifestFracture>>,
    mesh: &MeshOf<'_>,
) -> Result<BTreeMap<String, Vec<ElementFracture>>, BakedError> {
    let mut decoded = BTreeMap::new();
    for (id, fractures) in fractures {
        let fractures = fractures
            .into_iter()
            .map(|fracture| {
                let shards = fracture
                    .shards
                    .into_iter()
                    .map(|shard| {
                        Ok(Shard {
                            meshes: shard
                                .meshes
                                .into_iter()
                                .map(|element| decode_element(element, mesh))
                                .collect::<Result<Vec<_>, BakedError>>()?,
                            hull: ConvexSolid {
                                vertices: shard.hull.into_iter().map(DVec3::from_array).collect(),
                            },
                            centroid: DVec3::from_array(shard.centroid),
                            volume: shard.volume,
                        })
                    })
                    .collect::<Result<Vec<_>, BakedError>>()?;
                Ok(ElementFracture {
                    element: fracture.element,
                    shards,
                })
            })
            .collect::<Result<Vec<_>, BakedError>>()?;
        decoded.insert(id, fractures);
    }
    Ok(decoded)
}

/// Every set of shards belongs to a fracturable element of a part the recipe
/// holds, each shard batch wears one of that element's slots, and each shard
/// has a finite, positive volume and a finite centroid.
fn check_fractures(
    building: &Building,
    fractures: &BTreeMap<String, Vec<ElementFracture>>,
) -> Result<(), BakedError> {
    for (id, fractures) in fractures {
        let part = building.part(id).ok_or_else(|| {
            BakedError::Mesh(format!("shards of part {id}, which is not in the recipe"))
        })?;
        for fracture in fractures {
            let Some(element) = part
                .elements
                .iter()
                .find(|element| element.id == fracture.element && element.fracture.is_some())
            else {
                return Err(BakedError::Mesh(format!(
                    "shards of {id}/{}, which is no fracturable element",
                    fracture.element
                )));
            };
            for shard in &fracture.shards {
                if !(shard.volume.is_finite() && shard.volume > 0.0 && shard.centroid.is_finite()) {
                    return Err(BakedError::Mesh(format!(
                        "a shard of {id}/{} has a volume of {} at {}",
                        fracture.element, shard.volume, shard.centroid
                    )));
                }
                for batch in &shard.meshes {
                    no_vertex_data(&batch.mesh)?;
                    if !element.slots().any(|slot| slot == batch.material_slot) {
                        return Err(BakedError::Mesh(format!(
                            "a shard of {id}/{} wears slot {}, which the element does not name",
                            fracture.element, batch.material_slot
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

fn decode_level(level: ManifestLevel, mesh: &MeshOf<'_>) -> Result<BakedLevel, BakedError> {
    let mut parts = BTreeMap::new();
    for (id, elements) in level.parts {
        let elements = elements
            .into_iter()
            .map(|element| decode_element(element, mesh))
            .collect::<Result<Vec<_>, BakedError>>()?;
        parts.insert(id, elements);
    }
    let mut groups = Vec::with_capacity(level.groups.len());
    for group in level.groups {
        let batches = group
            .batches
            .into_iter()
            .map(|batch| {
                Ok(GroupBatch {
                    binding: batch.binding,
                    side: batch.side,
                    zone: batch.zone,
                    mesh: drawable(mesh(batch.mesh)?)?,
                })
            })
            .collect::<Result<Vec<_>, BakedError>>()?;
        groups.push(MergedGroup {
            id: group.id,
            storey: group.storey,
            operands: group
                .operands
                .into_iter()
                .map(|(instance, element)| Operand { instance, element })
                .collect(),
            batches,
            bounds: group
                .bounds
                .map(|[a, b]| [DVec3::from_array(a), DVec3::from_array(b)]),
        });
    }
    Ok(BakedLevel {
        until: level.until,
        parts,
        groups,
    })
}

fn decode_colliders(
    colliders: BTreeMap<String, Vec<(String, Vec<[f64; 3]>)>>,
) -> BTreeMap<String, Vec<ElementCollider>> {
    colliders
        .into_iter()
        .map(|(id, colliders)| {
            let colliders = colliders
                .into_iter()
                .map(|(element, vertices)| ElementCollider {
                    id: element,
                    solid: ConvexSolid {
                        vertices: vertices.into_iter().map(DVec3::from_array).collect(),
                    },
                })
                .collect();
            (id, colliders)
        })
        .collect()
}

fn decode_portals(
    portals: BTreeMap<String, Vec<ManifestPortal>>,
) -> BTreeMap<String, Vec<(String, PortalShape)>> {
    portals
        .into_iter()
        .map(|(id, portals)| {
            let portals = portals
                .into_iter()
                .map(|portal| {
                    (
                        portal.element,
                        PortalShape {
                            id: portal.id,
                            corners: portal.corners.map(DVec3::from_array),
                            normal: DVec3::from_array(portal.normal),
                        },
                    )
                })
                .collect();
            (id, portals)
        })
        .collect()
}

// ------------------------------------------------------------------ manifest

#[derive(Serialize, Deserialize)]
struct Manifest {
    recipe: BuildingRecipe,
    levels: Vec<ManifestLevel>,
    colliders: BTreeMap<String, Vec<(String, Vec<[f64; 3]>)>>,
    portals: BTreeMap<String, Vec<ManifestPortal>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fractures: BTreeMap<String, Vec<ManifestFracture>>,
}

#[derive(Serialize, Deserialize)]
struct ManifestFracture {
    element: String,
    shards: Vec<ManifestShard>,
}

#[derive(Serialize, Deserialize)]
struct ManifestShard {
    meshes: Vec<ManifestElement>,
    hull: Vec<[f64; 3]>,
    centroid: [f64; 3],
    volume: f64,
}

#[derive(Serialize, Deserialize)]
struct ManifestLevel {
    until: Option<f32>,
    parts: BTreeMap<String, Vec<ManifestElement>>,
    groups: Vec<ManifestGroup>,
}

#[derive(Serialize, Deserialize)]
struct ManifestElement {
    id: String,
    material_slot: String,
    is_cut: bool,
    side: Side,
    #[serde(default, skip_serializing_if = "crate::ZoneId::is_exterior")]
    zone: crate::ZoneId,
    mesh: u32,
}

#[derive(Serialize, Deserialize)]
struct ManifestGroup {
    id: String,
    storey: Option<i32>,
    operands: Vec<(String, String)>,
    batches: Vec<ManifestBatch>,
    bounds: Option<[[f64; 3]; 2]>,
}

#[derive(Serialize, Deserialize)]
struct ManifestBatch {
    binding: Binding,
    side: Side,
    #[serde(default, skip_serializing_if = "crate::ZoneId::is_exterior")]
    zone: crate::ZoneId,
    mesh: u32,
}

#[derive(Serialize, Deserialize)]
struct ManifestPortal {
    element: String,
    id: String,
    corners: [[f64; 3]; 4],
    normal: [f64; 3],
}
