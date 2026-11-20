//! What a backend makes of a whole building, and the pieces it is drawn as.
//! The declared output of [`GeometryMesher`](crate::GeometryMesher), beside the
//! port itself: these types name nothing a kernel owns, so the crate that holds
//! the kernel is not the crate that has to define them, and a consumer reading
//! meshed results never compiles one.
use std::collections::BTreeMap;

use glam::DVec3;

use crate::{
    Binding, Building, ConvexSolid, FaceOrigin, PortalShape, Pose, Side, TriangleMesh, ZoneId,
};

/// An element mesh retains its slot so all instances can share its geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementMesh {
    /// Element identity within its part.
    pub id: String,
    /// Slot resolved by each instance's palette.
    pub material_slot: String,
    /// Whether this batch is cut through: non-empty and every face exposed by a
    /// subtraction. An element may now yield several cut batches, one per slot,
    /// and `material_slot` is what tells them apart.
    pub is_cut: bool,
    /// The declared side of the element this batch came from.
    pub side: Side,
    /// Spatial visibility zone this batch belongs to.
    pub zone: ZoneId,
    /// Part-local surface geometry.
    pub mesh: TriangleMesh,
}

/// One element's collision proxy, in the frame of the part that owns it.
#[derive(Clone, Debug)]
pub struct ElementCollider {
    /// Element identity within its part.
    pub id: String,
    /// Convex proxy derived from the same evaluated solid the mesh came from.
    pub solid: ConvexSolid,
}

/// One placed opening, in building space.
#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    /// The cutter's portal id.
    pub id: String,
    /// The placement it belongs to.
    pub instance: String,
    /// The element whose cutter made it.
    pub element: String,
    /// The rectangle's corners, in building space, in order around it.
    pub corners: [DVec3; 4],
    /// Unit normal of the rectangle, in building space.
    pub normal: DVec3,
    /// The storey of the instance's group, if that group declares one.
    pub storey: Option<i32>,
}

/// One placed collision proxy, in building space.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceCollider {
    /// Placement the proxy belongs to.
    pub instance: String,
    /// Element within that placement's part.
    pub element: String,
    /// Convex proxy, already posed.
    pub solid: ConvexSolid,
}

/// One placed element of a merge group: what a
/// [`FaceSource::operand`](crate::FaceSource::operand) of the group's meshes
/// indexes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Operand {
    /// The instance placing the element.
    pub instance: String,
    /// The element within that instance's part.
    pub element: String,
}

/// The faces of one merge group that share a binding, a side and a zone.
#[derive(Clone, Debug)]
pub struct GroupBatch {
    /// The binding in force on every face here, resolved per face from the
    /// face's own source exactly as [`Building::binding`] resolves it per
    /// element.
    pub binding: Binding,
    /// Every face here came from an element declared on this side; a group is
    /// split by binding AND side, so a wall and its liner wearing one plaster
    /// are still two batches a game can hide separately.
    pub side: Side,
    /// Spatial visibility zone every face in this batch belongs to.
    pub zone: ZoneId,
    /// Building-space triangles. Each face keeps its
    /// [`FaceSource`](crate::FaceSource), whose operand indexes
    /// [`MergedGroup::operands`].
    pub mesh: TriangleMesh,
}

/// One merge group, unioned and meshed once in building space.
///
/// Also what a concatenated level of detail is made of: one cell of it, whose
/// triangles were copied rather than unioned (see
/// [`MeshedBuilding::concatenated`]). Both are building-space triangles sharing
/// a binding and a side, drawn about the centre of their bounds.
#[derive(Clone, Debug)]
pub struct MergedGroup {
    /// The group's id; the building's own id for the default group.
    pub id: String,
    /// The group's declared storey.
    pub storey: Option<i32>,
    /// The placed elements that were unioned, in operand order.
    pub operands: Vec<Operand>,
    /// The surface, split by binding, ordered by binding.
    pub batches: Vec<GroupBatch>,
    /// Axis-aligned bounds of the surface in building space, or `None` for a
    /// group whose union is empty.
    pub bounds: Option<[DVec3; 2]>,
}

/// Shared part meshes alongside validated assembly placement and socket metadata.
#[derive(Clone, Debug)]
pub struct MeshedBuilding {
    /// Original immutable description; instance transforms are not baked into meshes.
    pub building: Building,
    /// Used parts only, evaluated once per part ID. In a merged building this
    /// holds the standalone elements only, because the rest are in `groups`.
    pub parts: BTreeMap<String, Vec<ElementMesh>>,
    /// Proxies for the elements that declared one, per part ID and in part space.
    pub part_colliders: BTreeMap<String, Vec<ElementCollider>>,
    /// Portals declared by element cutters, per part ID and in part space, each
    /// beside the id of the element that owns the cutter.
    pub part_portals: BTreeMap<String, Vec<(String, PortalShape)>>,
    /// Merged groups, in the order [`Building::merge_groups`] gives. Empty for
    /// an unmerged building, and for a merged one every group with at least one
    /// member is present.
    pub groups: Vec<MergedGroup>,
}

/// Exact recipe provenance of one meshed triangle, suitable for interactive
/// viewport selection, material inspection, and cutter/element gizmos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickedElement<'a> {
    /// Placed instance ID in [`Building`].
    pub instance: &'a str,
    /// Reusable [`Part`](crate::Part) ID referenced by `instance`.
    pub part: &'a str,
    /// [`Element`](crate::Element) ID within `part`.
    pub element: &'a str,
    /// Semantic material slot worn by the picked triangle.
    pub slot: &'a str,
    /// Whether the triangle belongs to the element's body or cutter `k`
    /// (`element.geometry.cutters()[k]`).
    pub face_origin: FaceOrigin,
}

/// Building-space ray-cast hit against a [`MeshedBuilding`], resolving both
/// instanced [`PieceOrigin::Element`] pieces and boolean-unioned
/// [`PieceOrigin::Group`] batches back to their authored recipe element and
/// cutter.
#[derive(Clone, Copy, Debug)]
pub struct PickHit<'a> {
    /// Authored recipe provenance of the hit triangle.
    pub picked: PickedElement<'a>,
    /// Drawable piece (`Element` or `Group`) containing the hit triangle.
    pub piece_origin: PieceOrigin<'a>,
    /// Triangle index (`0..mesh.triangle_count()`) within the hit piece.
    pub face: usize,
    /// Distance along `ray_dir.normalize()` from `ray_origin` in metres.
    pub distance: f64,
    /// Exact hit point in building space.
    pub point: DVec3,
    /// Outward geometric unit normal of the hit triangle in building space.
    pub normal: DVec3,
}

/// What a piece is a piece of.
///
/// The identity that cannot stay flat on [`Piece`] once a group is drawn: a
/// merged batch has no single instance, part or element to name, so what it has
/// instead is the group and the batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PieceOrigin<'a> {
    /// One batch of one element of one instance: the unmerged path, and a
    /// standalone element of a merged building.
    Element {
        /// Placement this piece belongs to.
        instance: &'a str,
        /// Part that placement names, and therefore which meshes it shares.
        part: &'a str,
        /// Element within that part.
        element: &'a str,
        /// The slot this batch was resolved to. Two cut batches of one element
        /// differ in this and in nothing else a key could be built from.
        slot: &'a str,
        /// Whether every face in this batch was exposed by a subtraction, so an
        /// element with several cut batches marks each one for itself.
        is_cut: bool,
        /// The elements of the part a [collated](crate::Part::collated) piece of a
        /// cooked file draws, by their ids, which `element` does not name.
        /// Empty when the piece draws `element` alone, as every meshed piece
        /// does.
        members: &'a [String],
    },
    /// One batch of a merge group: every face of the group wearing one
    /// binding, whichever instances and elements they came from. The faces
    /// still say which, through their `FaceSource` and `MergedGroup::operands`.
    Group {
        /// The group's id.
        group: &'a str,
        /// Position of the batch in `MergedGroup::batches`.
        batch: usize,
    },
}

/// What uploaded geometry may be shared by.
///
/// Two element pieces over the same part, element and slot are the same
/// triangles; a group batch is shared with nothing, because its geometry exists
/// only in building space and belongs to no reusable part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MeshKey<'a> {
    /// Geometry of one element batch, keyed by what a part could be placed
    /// again as.
    Element {
        /// Part that names the geometry.
        part: &'a str,
        /// Element within that part.
        element: &'a str,
        /// The slot this batch was resolved to, which is what tells two cut
        /// batches of one element apart.
        slot: &'a str,
        /// Side of the envelope (`Exterior` vs `Interior`) when `FaceSlots`
        /// splits one element across sides.
        side: Side,
        /// Optional room zone when `FaceSlots` splits a partition wall across
        /// two rooms wearing the same slot.
        room: Option<&'a str>,
    },
    /// Geometry of one merge batch, unique to the building it was unioned in.
    Group {
        /// The group's id.
        group: &'a str,
        /// Position of the batch in `MergedGroup::batches`.
        batch: usize,
    },
}

/// One drawable piece of a meshed building: a batch of triangles, where it
/// stands, and the material binding in force on it.
///
/// Not `Surface`, which in this crate is what a material is *made of*. A piece
/// is a batch of faces that share a binding and a placement — the unit a
/// renderer spawns — and [`PieceOrigin`] says what that batch is a piece of. An
/// element whose cutters name slots of their own is several pieces.
///
/// Borrowed rather than owned throughout, including the mesh: a part is
/// evaluated once however many times it is placed, so two instances of one part
/// yield two pieces over the same triangles, and copying them per placement is
/// the cost this whole shape exists to avoid.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    /// What this batch is a piece of.
    pub origin: PieceOrigin<'a>,
    /// Storey of the group the piece belongs to, if it has one and that group
    /// declares one.
    pub storey: Option<i32>,
    /// Which side of the envelope the piece's faces are seen from, from the
    /// batch or the element mesh it came from.
    pub side: Side,
    /// Spatial visibility zone this piece belongs to.
    pub zone: &'a ZoneId,
    /// Where the piece stands. An element piece takes its instance's pose over
    /// part-local triangles; a group is meshed in building space, so its
    /// placement is the identity.
    pub pose: Pose,
    /// Geometry, part-local for an element piece and building-space for a group
    /// batch. An element batch is shared with every other placement of its
    /// part; a group batch is shared with nothing.
    pub mesh: &'a TriangleMesh,
    /// The binding in force on every face here.
    pub binding: &'a Binding,
}

impl<'a> Piece<'a> {
    /// What uploaded geometry may be shared by; see [`MeshKey`].
    pub fn mesh_key(&self) -> MeshKey<'a> {
        match self.origin {
            PieceOrigin::Element {
                part,
                element,
                slot,
                ..
            } => MeshKey::Element {
                part,
                element,
                slot,
                side: self.side,
                room: self.zone.room(),
            },
            PieceOrigin::Group { group, batch } => MeshKey::Group { group, batch },
        }
    }

    /// What every piece drawn from the same geometry *and* the same binding
    /// shares.
    ///
    /// Anything derived from the geometry *and* the material — an uploaded
    /// mesh, a scattered strand layer — is one answer for all of them, because
    /// the placement is the only thing that differs and the placement is a
    /// transform applied afterwards. Growing a lawn once per instance rather
    /// than once per key is the performance cliff this exists to name.
    pub fn shared_key(&self) -> (MeshKey<'a>, &'a Binding) {
        (self.mesh_key(), self.binding)
    }

    /// A readable name for diagnostics and entity names.
    ///
    /// `"{instance}/{element}"` for an element piece, and
    /// `"{group}/{binding material}"` for a group batch.
    pub fn label(&self) -> String {
        match self.origin {
            PieceOrigin::Element {
                instance, element, ..
            } => format!("{instance}/{element}"),
            PieceOrigin::Group { group, .. } => format!("{group}/{}", self.binding.material),
        }
    }
}

impl MeshedBuilding {
    /// Every declared static proxy, placed once per instance of its part. A
    /// part is evaluated once however many times it is placed, so this is a
    /// transform per proxy and no further kernel work.
    ///
    /// The proxy of an element on a [joint](crate::Joint) is left out: it
    /// moves with the joint, and a renderer puts it on the joint instead. So a
    /// walk through these treats every door as open. A fracturable element
    /// keeps its proxy, since it stands still until it is broken.
    pub fn colliders(&self) -> Vec<InstanceCollider> {
        let mut result = Vec::new();
        for instance in &self.building.recipe().instances {
            let Some(colliders) = self.part_colliders.get(&instance.part) else {
                continue;
            };
            let part = self.building.part(&instance.part);
            let jointed = |id: &str| {
                part.is_some_and(|part| {
                    part.elements
                        .iter()
                        .any(|element| element.id == id && element.joint.is_some())
                })
            };
            result.extend(
                colliders
                    .iter()
                    .filter(|collider| !jointed(&collider.id))
                    .map(|collider| InstanceCollider {
                        instance: instance.id.clone(),
                        element: collider.id.clone(),
                        solid: collider.solid.placed(instance.pose),
                    }),
            );
        }
        result
    }

    /// Every declared portal, placed once per instance of its part. A part is
    /// evaluated once however many times it is placed, so this is a transform
    /// per portal and no further kernel work.
    ///
    /// The corners go through the instance pose; the normal goes through the
    /// pose's rotation alone, because it is a direction and not a point. The
    /// storey is the one the instance's group declares.
    pub fn portals(&self) -> Vec<Portal> {
        let mut result = Vec::new();
        for instance in &self.building.recipe().instances {
            let Some(portals) = self.part_portals.get(&instance.part) else {
                continue;
            };
            let storey = self.building.storey_of(&instance.id);
            result.extend(portals.iter().map(|(element, shape)| {
                Portal {
                    id: shape.id.clone(),
                    instance: instance.id.clone(),
                    element: element.clone(),
                    corners: shape
                        .corners
                        .map(|corner| instance.pose.transform_point(corner)),
                    normal: instance.pose.rotation * shape.normal,
                    storey,
                }
            }));
        }
        result
    }

    /// Every drawable piece: every group's batches first, in group order and
    /// batch order, then the standalone element pieces in instance order and
    /// then element order.
    ///
    /// A group is unioned and meshed in building space, so its batches carry
    /// the identity pose and a binding resolved per face; an element batch is
    /// part-local and carries the pose of the instance placing it.
    ///
    /// This is the join between a meshed building and its materials, and the
    /// walk every renderer would otherwise write by hand: the slot an element
    /// declared is resolved against the palette of the instance placing it, so
    /// what comes back is geometry with a [`Binding`] already on it rather than
    /// a slot name to look up.
    ///
    /// Empty batches are yielded like any other. A fully subtracted element
    /// still binds a material, and whether a renderer wants to skip it depends
    /// on what it is doing with it — uploading nothing, but still creating the
    /// material the palette names.
    pub fn pieces(&self) -> impl Iterator<Item = Piece<'_>> {
        let groups = self.groups.iter().flat_map(|group| {
            group
                .batches
                .iter()
                .enumerate()
                .map(move |(batch, batch_mesh)| Piece {
                    origin: PieceOrigin::Group {
                        group: &group.id,
                        batch,
                    },
                    storey: group.storey,
                    side: batch_mesh.side,
                    zone: &batch_mesh.zone,
                    pose: Pose::default(),
                    mesh: &batch_mesh.mesh,
                    binding: &batch_mesh.binding,
                })
        });
        let elements = self
            .building
            .recipe()
            .instances
            .iter()
            .flat_map(move |instance| {
                // A part with no meshed entry is one nothing placed, which this
                // walk cannot reach, or a hand-assembled value whose parts and
                // recipe disagree. Neither is worth a panic in a draw loop.
                self.parts
                    .get(&instance.part)
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .map(move |element| Piece {
                        origin: PieceOrigin::Element {
                            instance: &instance.id,
                            part: &instance.part,
                            element: &element.id,
                            slot: &element.material_slot,
                            is_cut: element.is_cut,
                            members: &[],
                        },
                        storey: self.building.storey_of(&instance.id),
                        side: element.side,
                        zone: &element.zone,
                        pose: instance.pose,
                        mesh: &element.mesh,
                        binding: self
                            .building
                            .binding(&instance.id, &element.material_slot)
                            .expect("validated binding"),
                    })
            });
        groups.chain(elements)
    }

    /// Remove coplanar opposing abutment faces across merged or concatenated
    /// groups, returning the number of hidden triangles removed.
    pub fn cull_abutments(&mut self) -> usize {
        crate::retriangulate::cull_coplanar_abutments(&mut self.groups, 5e-4)
    }

    /// Resolve the authored `(instance, part, element, slot, FaceOrigin)` for
    /// triangle `face` of `origin`, working identically across instanced parts
    /// and boolean-merged groups.
    #[must_use]
    pub fn resolve_face(&self, origin: PieceOrigin<'_>, face: usize) -> Option<PickedElement<'_>> {
        match origin {
            PieceOrigin::Element {
                instance,
                part,
                element,
                slot,
                is_cut,
                ..
            } => {
                let inst = self.building.instance(instance)?;
                let part_def = self.building.part(part)?;
                let elem_def = part_def.elements.iter().find(|e| e.id == element)?;
                let meshes = self.parts.get(part)?;
                let em = meshes
                    .iter()
                    .find(|m| {
                        m.id == element
                            && m.material_slot == slot
                            && m.is_cut == is_cut
                            && face < m.mesh.sources.len()
                    })
                    .or_else(|| {
                        meshes.iter().find(|m| {
                            m.id == element
                                && m.material_slot == slot
                                && face < m.mesh.sources.len()
                        })
                    })?;
                let src = *em.mesh.sources.get(face)?;
                let [i0, i1, i2] = em.mesh.corners().nth(face)?;
                let p0 = em.mesh.positions[i0];
                let p1 = em.mesh.positions[i1];
                let p2 = em.mesh.positions[i2];
                let local_n = (p1 - p0).cross(p2 - p0).try_normalize().unwrap_or(DVec3::Y);
                let (resolved_slot, _) = elem_def.resolve_face(src.origin, local_n);
                Some(PickedElement {
                    instance: &inst.id,
                    part: &inst.part,
                    element: &elem_def.id,
                    slot: resolved_slot,
                    face_origin: src.origin,
                })
            }
            PieceOrigin::Group { group, batch } => {
                let grp = self.groups.iter().find(|g| g.id == group)?;
                let grp_batch = grp.batches.get(batch)?;
                let src = *grp_batch.mesh.sources.get(face)?;
                let op = grp.operands.get(src.operand as usize)?;
                let inst = self.building.instance(&op.instance)?;
                let part_def = self.building.part(&inst.part)?;
                let elem_def = part_def.elements.iter().find(|e| e.id == op.element)?;
                let [i0, i1, i2] = grp_batch.mesh.corners().nth(face)?;
                let p0 = grp_batch.mesh.positions[i0];
                let p1 = grp_batch.mesh.positions[i1];
                let p2 = grp_batch.mesh.positions[i2];
                let world_n = (p1 - p0).cross(p2 - p0).try_normalize().unwrap_or(DVec3::Y);
                let local_n = inst.pose.rotation.inverse() * world_n;
                let (resolved_slot, _) = elem_def.resolve_face(src.origin, local_n);
                Some(PickedElement {
                    instance: &inst.id,
                    part: &inst.part,
                    element: &elem_def.id,
                    slot: resolved_slot,
                    face_origin: src.origin,
                })
            }
        }
    }

    /// Cast a building-space ray (`ray_origin`, `ray_dir`) against every piece
    /// of this [`MeshedBuilding`] using exact `f64` Möller–Trumbore intersection,
    /// returning the closest hit along with its authored recipe provenance.
    #[must_use]
    pub fn pick_ray(&self, ray_origin: DVec3, ray_dir: DVec3) -> Option<PickHit<'_>> {
        if !ray_origin.is_finite() || !ray_dir.is_finite() {
            return None;
        }
        let dir = ray_dir.try_normalize()?;
        let mut best: Option<(Piece<'_>, usize, f64, DVec3)> = None;

        for piece in self.pieces() {
            if piece.mesh.indices.is_empty() {
                continue;
            }
            let inv = piece.pose.inverse();
            let local_orig = inv.transform_point(ray_origin);
            let local_dir = inv.rotation * dir;

            for (face, [i0, i1, i2]) in piece.mesh.corners().enumerate() {
                let p0 = piece.mesh.positions[i0];
                let p1 = piece.mesh.positions[i1];
                let p2 = piece.mesh.positions[i2];
                let Some(t) = ray_triangle_hit(local_orig, local_dir, [p0, p1, p2]) else {
                    continue;
                };
                if best.as_ref().is_none_or(|(_, _, best_t, _)| t < *best_t) {
                    let Some(local_n) = (p1 - p0).cross(p2 - p0).try_normalize() else {
                        continue;
                    };
                    let world_n = (piece.pose.rotation * local_n).normalize_or_zero();
                    best = Some((piece, face, t, world_n));
                }
            }
        }

        let (piece, face, distance, normal) = best?;
        let picked = self.resolve_face_in_piece(&piece, face)?;
        Some(PickHit {
            picked,
            piece_origin: piece.origin,
            face,
            distance,
            point: ray_origin + dir * distance,
            normal,
        })
    }

    fn resolve_face_in_piece<'a>(
        &'a self,
        piece: &Piece<'a>,
        face: usize,
    ) -> Option<PickedElement<'a>> {
        match piece.origin {
            PieceOrigin::Element {
                instance,
                part,
                element,
                ..
            } => {
                let inst = self.building.instance(instance)?;
                let part_def = self.building.part(part)?;
                let elem_def = part_def.elements.iter().find(|e| e.id == element)?;
                let src = *piece.mesh.sources.get(face)?;
                let [i0, i1, i2] = piece.mesh.corners().nth(face)?;
                let p0 = piece.mesh.positions[i0];
                let p1 = piece.mesh.positions[i1];
                let p2 = piece.mesh.positions[i2];
                let local_n = (p1 - p0).cross(p2 - p0).try_normalize().unwrap_or(DVec3::Y);
                let (resolved_slot, _) = elem_def.resolve_face(src.origin, local_n);
                Some(PickedElement {
                    instance: &inst.id,
                    part: &inst.part,
                    element: &elem_def.id,
                    slot: resolved_slot,
                    face_origin: src.origin,
                })
            }
            group_origin @ PieceOrigin::Group { .. } => self.resolve_face(group_origin, face),
        }
    }

    /// Assemble a [`MeshedBuilding`] directly from placed `(Prop, Pose, scale)`
    /// tuples, each prop at its nearest level, without invoking a solid CSG
    /// kernel. The same as [`from_props_at`](Self::from_props_at) at 0 m.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if `id`, any prop's slots/materials,
    /// or any placement pose fails validation, or if `placed` is empty.
    pub fn from_props(
        id: impl Into<String>,
        placed: &[(crate::prop::Prop, Pose, f64)],
    ) -> Result<Self, crate::ValidationError> {
        Self::from_props_at(id, placed, 0.0)
    }

    /// Assemble a [`MeshedBuilding`] from placed `(Prop, Pose, scale)` tuples,
    /// each prop at the level it draws at `distance` metres from the camera
    /// (see [`Prop::level_at`](crate::prop::Prop::level_at)).
    ///
    /// A composed scene is drawn as one building, so every prop in it takes the
    /// level of one distance: the distance the scene is seen from. A prop that
    /// draws nothing there is left out.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if `id`, any prop's slots/materials,
    /// or any placement pose fails validation, or if `placed` is empty.
    pub fn from_props_at(
        id: impl Into<String>,
        placed: &[(crate::prop::Prop, Pose, f64)],
        distance: f32,
    ) -> Result<Self, crate::ValidationError> {
        crate::require(
            !placed.is_empty(),
            "placed",
            "at least one prop placement is required",
        )?;
        let mut recipe = crate::BuildingRecipe {
            version: crate::SCHEMA_VERSION,
            id: id.into(),
            grid: None,
            parts: Vec::new(),
            instances: Vec::new(),
            merged: false,
            groups: Vec::new(),
            rooms: Vec::new(),
            mounts: Vec::new(),
            materials: BTreeMap::new(),
            things: Vec::new(),
        };
        let mut parts = BTreeMap::new();
        append_props_into(&mut recipe, &mut [&mut parts], &|_| vec![distance], placed)?;
        Ok(Self {
            building: recipe.build()?,
            parts,
            part_colliders: BTreeMap::new(),
            part_portals: BTreeMap::new(),
            groups: Vec::new(),
        })
    }

    /// Append placed `(Prop, Pose, scale)` assets, each at its nearest level,
    /// into an existing [`MeshedBuilding`], allowing procedural terrain, rocks
    /// and trees to compose directly around architectural buildings. The same
    /// as [`with_props_at`](Self::with_props_at) at 0 m: right for a building
    /// meshed as authored and seen from close by.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if any prop identifier, material key,
    /// or placement pose fails validation.
    pub fn with_props(
        self,
        placed: &[(crate::prop::Prop, Pose, f64)],
    ) -> Result<Self, crate::ValidationError> {
        self.with_props_at(placed, 0.0)
    }

    /// Append placed `(Prop, Pose, scale)` assets, each at the level it draws
    /// at `distance` metres from the camera (see
    /// [`Prop::level_at`](crate::prop::Prop::level_at)).
    ///
    /// Pass the distance the building's own level was made for, so the two
    /// agree: a building's far level with props at their nearest shows leaf
    /// cards where mass cards belong. To give every level of a baked building
    /// its props, use [`BakedBuilding::with_props`](crate::BakedBuilding::with_props),
    /// and for a scene wider than one level's band of distances,
    /// [`with_props_seen_from`](Self::with_props_seen_from).
    ///
    /// Props appended by earlier calls keep the level they were appended at.
    /// An unscaled prop shares one part between its placements, and a
    /// placement at another level gets a part of its own, so the same prop
    /// can be near in one call and far in the next.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if any prop identifier, material key,
    /// or placement pose fails validation.
    pub fn with_props_at(
        self,
        placed: &[(crate::prop::Prop, Pose, f64)],
        distance: f32,
    ) -> Result<Self, crate::ValidationError> {
        self.with_props_by(placed, &|_| vec![distance])
    }

    /// Append placed `(Prop, Pose, scale)` assets, each at the level it draws
    /// at its own distance from `eye`, in the building's frame: the distance
    /// from the eye to the placement's origin.
    ///
    /// A scene a hundred metres across seen from one side has props in more
    /// than one level's band, so one distance for all of them is wrong for
    /// some. This picks each prop's level as the runtime would for a prop
    /// spawned on its own at that spot. The levels are fixed when the scene is
    /// built; a camera that moves needs the scene built again.
    ///
    /// # Errors
    ///
    /// Returns [`crate::ValidationError`] if any prop identifier, material key,
    /// or placement pose fails validation.
    pub fn with_props_seen_from(
        self,
        placed: &[(crate::prop::Prop, Pose, f64)],
        eye: glam::DVec3,
    ) -> Result<Self, crate::ValidationError> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a camera distance in metres, read as the runtime reads it"
        )]
        self.with_props_by(placed, &|pose| {
            vec![(pose.translation - eye).length() as f32]
        })
    }

    fn with_props_by(
        mut self,
        placed: &[(crate::prop::Prop, Pose, f64)],
        distance: &dyn Fn(&Pose) -> Vec<f32>,
    ) -> Result<Self, crate::ValidationError> {
        if placed.is_empty() {
            return Ok(self);
        }
        let mut recipe = self.building.recipe().clone();
        append_props_into(&mut recipe, &mut [&mut self.parts], distance, placed)?;
        self.building = recipe.build()?;
        Ok(self)
    }
}

/// Add each placed prop to `recipe` as a part and an instance, and its meshes
/// to every map in `levels`: map `k` takes the prop's level at the `k`th of
/// the distances `starts` gives for the placement's pose. The part declares
/// one element per piece of every prop level any map takes, so one recipe
/// serves all of them.
pub(crate) fn append_props_into(
    recipe: &mut crate::BuildingRecipe,
    levels: &mut [&mut BTreeMap<String, Vec<ElementMesh>>],
    starts: &dyn Fn(&Pose) -> Vec<f32>,
    placed: &[(crate::prop::Prop, Pose, f64)],
) -> Result<(), crate::ValidationError> {
    for (prop, pose, raw_scale) in placed {
        let chosen: Vec<Option<usize>> = starts(pose).iter().map(|&d| prop.level_at(d)).collect();
        let mut used: Vec<usize> = chosen.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        if used.is_empty() {
            continue;
        }
        let scale = if raw_scale.is_finite() && *raw_scale > 0.01 {
            *raw_scale
        } else {
            1.0
        };
        let unscaled = (scale - 1.0).abs() < 1e-3;
        // An unscaled prop's placements share a part only when they take the
        // same prop level in every map, so the levels are in the id. Level
        // zero everywhere keeps the id a single-level scene has always had.
        let levels_id = if chosen.iter().all(|level| *level == Some(0)) {
            String::new()
        } else {
            let named: Vec<String> = chosen
                .iter()
                .map(|level| level.map_or_else(|| "-".to_owned(), |level| level.to_string()))
                .collect();
            format!("@{}", named.join("."))
        };
        // The instance this placement is about to push numbers a scaled
        // part and the instance alike. A placement that draws nothing pushes
        // none, so its index in `placed` would repeat one a later call takes.
        let number = recipe.instances.len();
        let part_id = if unscaled {
            format!("prop:{}{levels_id}", prop.id)
        } else {
            format!("prop:{}-{number}", prop.id)
        };
        // Level zero keeps the names a single-level scene has always had.
        let names = |level: usize, piece: usize| {
            if level == 0 {
                (
                    format!("piece-{piece}"),
                    format!("prop_slot:{part_id}:{piece}"),
                )
            } else {
                (
                    format!("l{level}-piece-{piece}"),
                    format!("prop_slot:{part_id}:l{level}:{piece}"),
                )
            }
        };

        if !recipe.parts.iter().any(|part| part.id == part_id) {
            let mut part_builder = crate::Part::builder(&part_id);
            let mut meshes: BTreeMap<usize, Vec<ElementMesh>> = BTreeMap::new();
            for &level in &used {
                let pieces = &prop.levels[level].pieces;
                let mut elem_meshes = Vec::with_capacity(pieces.len());
                for (p_idx, piece) in pieces.iter().enumerate() {
                    let (elem_id, slot) = names(level, p_idx);
                    part_builder = part_builder.element(crate::Element::new(
                        &elem_id,
                        crate::Geometry::cuboid([0.1, 0.1, 0.1]),
                        &slot,
                    ));
                    recipe
                        .materials
                        .insert(slot.clone(), crate::Binding::new(&piece.material));

                    let mut mesh = piece.mesh.clone();
                    if !unscaled {
                        for p in &mut mesh.positions {
                            *p *= scale;
                        }
                        for uv in &mut mesh.uvs {
                            uv[0] *= scale;
                            uv[1] *= scale;
                        }
                    }
                    elem_meshes.push(ElementMesh {
                        id: elem_id,
                        material_slot: slot,
                        is_cut: false,
                        side: Side::Exterior,
                        zone: ZoneId::Exterior,
                        mesh,
                    });
                }
                meshes.insert(level, elem_meshes);
            }
            recipe.parts.push(part_builder.build()?);
            for (parts, level) in levels.iter_mut().zip(&chosen) {
                if let Some(meshes) = level.and_then(|level| meshes.get(&level)) {
                    parts.insert(part_id.clone(), meshes.clone());
                }
            }
        }

        let inst = crate::Instance::new(format!("prop-inst-{number}"), part_id).placed(*pose);
        recipe.instances.push(inst);
    }
    Ok(())
}

/// Exact `f64` Möller–Trumbore ray-triangle intersection returning distance
/// `t >= 0.0` along unit `dir`.
fn ray_triangle_hit(origin: DVec3, dir: DVec3, [p0, p1, p2]: [DVec3; 3]) -> Option<f64> {
    const EPS: f64 = 1e-12;
    let edge1 = p1 - p0;
    let edge2 = p2 - p0;
    let pvec = dir.cross(edge2);
    let det = edge1.dot(pvec);
    if det.abs() <= EPS {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = origin - p0;
    let bary_u = inv_det * tvec.dot(pvec);
    if !(-1e-9..=1.0 + 1e-9).contains(&bary_u) {
        return None;
    }
    let qvec = tvec.cross(edge1);
    let bary_v = inv_det * dir.dot(qvec);
    if bary_v < -1e-9 || bary_u + bary_v > 1.0 + 1e-9 {
        return None;
    }
    let dist = inv_det * edge2.dot(qvec);
    (dist >= 0.0 && dist.is_finite()).then_some(dist)
}
