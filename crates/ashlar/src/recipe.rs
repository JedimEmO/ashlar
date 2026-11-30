use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::PI,
};

use glam::{DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::geometry::Scope;
use crate::{
    Binding, BoundSlots, Collision, FaceOrigin, Fracture, Geometry, Joint, JointKind, Pose,
    SocketSurface, StandIn, ThingRef, UvMode, UvTransform, ValidationError, name, require,
};

/// Which side of the building's envelope an element's faces are seen from.
/// Declared, not detected: a liner over the inside of a wall is an element, so
/// its faces already know what they are, and the answer does not change when a
/// blast opens a room to the sky.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum Side {
    /// Seen from outside. The default.
    #[default]
    Exterior,
    /// Seen from inside: floors, partitions, liners, ceilings.
    Interior,
}

/// Spatial visibility zone an architectural piece or face belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ZoneId {
    /// Exterior shell or outdoor piece visible from outside.
    #[default]
    Exterior,
    /// Interior piece inside a named room volume, culled by portal visibility
    /// unless the room is reached through open portals.
    Room(String),
}

impl ZoneId {
    /// Whether this zone is [`Self::Exterior`].
    #[must_use]
    pub const fn is_exterior(&self) -> bool {
        matches!(self, Self::Exterior)
    }

    /// Room identifier if [`Self::Room`], or `None` for [`Self::Exterior`].
    #[must_use]
    pub fn room(&self) -> Option<&str> {
        match self {
            Self::Exterior => None,
            Self::Room(id) => Some(id.as_str()),
        }
    }
}

/// Cardinal orientation of a body face in part-local space, used by
/// [`FaceSlots`] to assign per-direction material slots and interior flags
/// without authoring 2 cm liner geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum CardinalFace {
    /// Upward-facing (`+Y`).
    Top,
    /// Downward-facing (`-Y`).
    Bottom,
    /// Forward-facing (`+Z`).
    Front,
    /// Backward-facing (`-Z`).
    Back,
    /// Right-facing (`+X`).
    Right,
    /// Left-facing (`-X`).
    Left,
}

impl CardinalFace {
    /// Classify a unit face normal into its dominant local cardinal face.
    #[must_use]
    pub fn of(normal: DVec3) -> Self {
        match normal.abs().max_position() {
            0 if normal.x >= 0.0 => Self::Right,
            0 => Self::Left,
            1 if normal.y >= 0.0 => Self::Top,
            1 => Self::Bottom,
            _ if normal.z >= 0.0 => Self::Front,
            _ => Self::Back,
        }
    }
}

/// Optional material-slot overrides and interior side flags per local face
/// direction on one [`Element`].
///
/// Allows a single structural wall or floor slab to wear exterior brick on
/// `front`, interior plaster on `back` (marked [`Side::Interior`] via
/// `interior_faces`), parquet on `top`, and ceiling paint on `bottom`, with
/// zero coplanar liner meshes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceSlots {
    /// Slot for `+Y` faces (such as floor surfaces, roof decks, window sills).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    /// Slot for `-Y` faces (such as ceiling soffits and undersides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<String>,
    /// Slot for `+Z` faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
    /// Slot for `-Z` faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// Slot for `+X` faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<String>,
    /// Slot for `-X` faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// Cardinal directions whose faces belong to [`Side::Interior`] so coarse
    /// exterior LODs (`drop_interior: true`) can strip them cleanly.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub interior_faces: BTreeSet<CardinalFace>,
    /// Optional per-face [`ZoneId`] assignment (for shared partition or shell
    /// walls whose opposite faces bound different rooms).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub face_zones: BTreeMap<CardinalFace, ZoneId>,
}

impl FaceSlots {
    /// Start an empty per-face slot map.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Override `+Y` faces.
    #[must_use]
    pub fn top(mut self, slot: impl Into<String>) -> Self {
        self.top = Some(slot.into());
        self
    }

    /// Override `-Y` faces.
    #[must_use]
    pub fn bottom(mut self, slot: impl Into<String>) -> Self {
        self.bottom = Some(slot.into());
        self
    }

    /// Override `+Z` faces.
    #[must_use]
    pub fn front(mut self, slot: impl Into<String>) -> Self {
        self.front = Some(slot.into());
        self
    }

    /// Override `-Z` faces.
    #[must_use]
    pub fn back(mut self, slot: impl Into<String>) -> Self {
        self.back = Some(slot.into());
        self
    }

    /// Override `+X` faces.
    #[must_use]
    pub fn right(mut self, slot: impl Into<String>) -> Self {
        self.right = Some(slot.into());
        self
    }

    /// Override `-X` faces.
    #[must_use]
    pub fn left(mut self, slot: impl Into<String>) -> Self {
        self.left = Some(slot.into());
        self
    }

    /// Mark `face` as [`Side::Interior`].
    #[must_use]
    pub fn mark_interior(mut self, face: CardinalFace) -> Self {
        self.interior_faces.insert(face);
        self
    }

    /// Assign `face` to a specific [`ZoneId`] (automatically marking [`Side::Interior`]
    /// when `zone` is [`ZoneId::Room`]).
    #[must_use]
    pub fn face_zone(mut self, face: CardinalFace, zone: ZoneId) -> Self {
        if matches!(zone, ZoneId::Room(_)) {
            self.interior_faces.insert(face);
        }
        self.face_zones.insert(face, zone);
        self
    }

    /// Look up the optional slot override for `face`.
    #[must_use]
    pub fn slot(&self, face: CardinalFace) -> Option<&str> {
        match face {
            CardinalFace::Top => self.top.as_deref(),
            CardinalFace::Bottom => self.bottom.as_deref(),
            CardinalFace::Front => self.front.as_deref(),
            CardinalFace::Back => self.back.as_deref(),
            CardinalFace::Right => self.right.as_deref(),
            CardinalFace::Left => self.left.as_deref(),
        }
    }

    /// Iterate over every declared slot name in deterministic order.
    pub fn declared_slots(&self) -> impl Iterator<Item = &str> {
        [
            self.top.as_deref(),
            self.bottom.as_deref(),
            self.front.as_deref(),
            self.back.as_deref(),
            self.right.as_deref(),
            self.left.as_deref(),
        ]
        .into_iter()
        .flatten()
    }
}

/// External glTF scene or mesh asset mounted onto a [`Part`] or [`Building`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GltfMount {
    /// Unique identifier within the enclosing part or building.
    pub id: String,
    /// Asset path (for example `"models/lamp.glb#Scene0"`).
    pub asset: String,
    /// Local placement (or local offset relative to `socket` when set).
    #[serde(default)]
    pub pose: Pose,
    /// Optional socket name on the enclosing part (or `"instance:socket"` on a
    /// building).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
    /// Uniform positive scale factor (`1.0` by default).
    #[serde(
        default = "unit_mount_scale",
        skip_serializing_if = "is_unit_mount_scale"
    )]
    pub scale: f64,
}

impl GltfMount {
    /// Mount `asset` at the local origin with unit scale.
    pub fn new(id: impl Into<String>, asset: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            asset: asset.into(),
            pose: Pose::default(),
            socket: None,
            scale: 1.0,
        }
    }

    /// Set local placement (or offset relative to [`on_socket`](Self::on_socket)).
    #[must_use]
    pub fn placed(mut self, pose: Pose) -> Self {
        self.pose = pose;
        self
    }

    /// Anchor this mount to a named socket.
    #[must_use]
    pub fn on_socket(mut self, socket: impl Into<String>) -> Self {
        self.socket = Some(socket.into());
        self
    }

    /// Apply uniform positive scale.
    #[must_use]
    pub fn scaled(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }
}

/// Resolved building-space glTF scene mount ready to spawn in an engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedGltfMount {
    /// Qualified mount identifier (`"instance/mount"` for part mounts, or
    /// `"mount"` for building-level mounts).
    pub id: String,
    /// External glTF asset path.
    pub asset: String,
    /// Resolved placement in building space.
    pub pose: Pose,
    /// Uniform positive scale factor.
    pub scale: f64,
}

/// A separately addressable solid within a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    /// Stable name within the part, for diagnostics and future overrides.
    pub id: String,
    /// Solid description in the part's frame.
    pub geometry: Geometry,
    /// Semantic slot resolved by the recipe or an instance override.
    pub material_slot: String,
    /// Optional slot for faces created by subtraction, otherwise the main slot.
    #[serde(default)]
    pub cut_material_slot: Option<String>,
    /// Optional directional material slots and interior flags on body faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_slots: Option<FaceSlots>,
    /// Texture projection for this element's surface.
    #[serde(default)]
    pub uv: UvMode,
    /// Optional 2D UV scale, rotation, and phase offset applied after `uv`
    /// projection so wood grain, brushed metal, or masonry courses can be
    /// oriented per element without duplicating material definitions.
    #[serde(default, skip_serializing_if = "UvTransform::is_identity")]
    pub uv_transform: UvTransform,
    /// What this element contributes to static collision.
    #[serde(default)]
    pub collision: Collision,
    /// Which side of the envelope this element's faces are seen from.
    #[serde(default, skip_serializing_if = "is_exterior")]
    pub side: Side,
    /// Spatial visibility zone this element belongs to.
    #[serde(default, skip_serializing_if = "ZoneId::is_exterior")]
    pub zone: ZoneId,
    /// Keeps this element its own mesh whatever group its instance is in, and
    /// its own piece in a [collated](PartBuilder::collated) part; for glass,
    /// lights, doors and anything else that moves or is swapped.
    #[serde(default, skip_serializing_if = "is_false")]
    pub standalone: bool,
    /// Kept at every level of detail whatever its size: a light, a sign, a
    /// neon line, anything thin that still reads from afar because it glows.
    /// Its segments are still scaled.
    #[serde(default, skip_serializing_if = "is_false")]
    pub far: bool,
    /// The size, in metres, the level-of-detail rule judges this element by
    /// instead of its own: see [`Element::lod_size`]. `None` judges it by
    /// its bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod_size: Option<f64>,
    /// The level this element starts at and the elements of its part it
    /// replaces from there: see [`Element::stand_in`]. `None` for an element
    /// drawn from level zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<StandIn>,
    /// What the ambient occlusion and sky visibility the rays bake on its
    /// surface are multiplied by: see [`Element::occlusion`]. `None` keeps
    /// what the rays find.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
    /// The id of the part [joint](Joint) this element moves with: see
    /// [`Element::on_joint`]. `None` for an element that stands still.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<String>,
    /// How the element breaks, if it can: see [`Element::fracture`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fracture: Option<Fracture>,
}

/// Factors on the ambient light the rays bake on an element's surface: see
/// [`Element::occlusion`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occlusion {
    /// Multiplies the short-range ambient occlusion, where 1 is open.
    pub ambient: f32,
    /// Multiplies the sky visibility, where 1 is the whole sky.
    pub sky: f32,
}

impl Occlusion {
    /// Multiply ambient occlusion by `ambient` and sky visibility by `sky`,
    /// each in `0..=1`.
    #[must_use]
    pub fn new(ambient: f32, sky: f32) -> Self {
        Self { ambient, sky }
    }
}

impl Element {
    /// Assign a solid to a named surface slot without choosing its material.
    pub fn new(id: impl Into<String>, geometry: Geometry, slot: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            geometry,
            material_slot: slot.into(),
            cut_material_slot: None,
            face_slots: None,
            uv: UvMode::default(),
            uv_transform: UvTransform::default(),
            collision: Collision::default(),
            side: Side::default(),
            zone: ZoneId::default(),
            standalone: false,
            far: false,
            lod_size: None,
            stand_in: None,
            occlusion: None,
            joint: None,
            fracture: None,
        }
    }

    /// Move with the part's joint `id`, and be [standalone](Self::standalone).
    ///
    /// The element is authored where it stands at position zero, which for a
    /// door or a gate is shut. A cooked file stores its mesh in the joint's
    /// frame and its proxy beside the joint, not among the static ones.
    /// Validation holds a jointed element to what moving needs: the joint is
    /// one of its part's, the element is no [stand-in](StandIn) and is
    /// replaced by none, it is not also [fracturable](Self::fracture), and on
    /// a swing, which only the vertex shader moves, it has no collision proxy.
    ///
    /// ```
    /// use ashlar::{Axis, Collision, Element, Geometry, Joint, Part, Pose};
    /// let door = Part::builder("example:door")
    ///     .element(
    ///         Element::new("leaf", Geometry::cuboid([1.0, 2.1, 0.05]), "door")
    ///             .collision(Collision::Bounds)
    ///             .on_joint("leaf"),
    ///     )
    ///     .joint(Joint::hinge("leaf", Pose::default(), Axis::Y, [0.0, 1.6]).closing("doorway"))
    ///     .build()?;
    /// assert!(door.elements[0].standalone);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    #[must_use]
    pub fn on_joint(mut self, id: impl Into<String>) -> Self {
        self.joint = Some(id.into());
        self.standalone = true;
        self
    }

    /// Break as `fracture` says, and be [standalone](Self::standalone).
    ///
    /// The content step cuts the element into shards once; a game swaps the
    /// intact pieces for them when it breaks it. Until then the element and
    /// its proxy are static. The fracture's slot is bound like any other. An
    /// element made of [facets](Geometry::facets) has no inside to break, and a
    /// fracturable element is no stand-in, is replaced by none, and is on no
    /// joint.
    #[must_use]
    pub fn fracture(mut self, fracture: Fracture) -> Self {
        self.fracture = Some(fracture);
        self.standalone = true;
        self
    }

    /// Whether the element moves or is swapped at run time: on a joint, or
    /// fracturable.
    #[must_use]
    pub fn is_dynamic(&self) -> bool {
        self.joint.is_some() || self.fracture.is_some()
    }

    /// Create a thin standalone surface panel / decal `[width, height]` offset
    /// `1.5 mm` along `+Z` to sit cleanly on a host wall without boolean cuts
    /// or coplanar z-fighting.
    pub fn decal(id: impl Into<String>, size: [f64; 2], slot: impl Into<String>) -> Self {
        Self::new(id, Geometry::panel(size, 0.002), slot).standalone()
    }

    /// Assign directional material slots and/or interior face flags by normal.
    #[must_use]
    pub fn face_slots(mut self, slots: FaceSlots) -> Self {
        self.face_slots = Some(slots);
        self
    }

    /// Declare this element's faces seen from inside the envelope.
    #[must_use]
    pub fn interior(mut self) -> Self {
        self.side = Side::Interior;
        self
    }

    /// Assign this element to a spatial [`ZoneId`] (automatically marking
    /// [`Side::Interior`] when `zone` is [`ZoneId::Room`]).
    #[must_use]
    pub fn zone(mut self, zone: ZoneId) -> Self {
        if matches!(zone, ZoneId::Room(_)) {
            self.side = Side::Interior;
        }
        self.zone = zone;
        self
    }

    /// Shorthand for `.zone(ZoneId::Room(room.into()))`.
    #[must_use]
    pub fn in_room(self, room: impl Into<String>) -> Self {
        self.zone(ZoneId::Room(room.into()))
    }

    /// Keep this element its own mesh whatever group its instance is in, and
    /// its own piece under its own id when its part is
    /// [collated](PartBuilder::collated).
    #[must_use]
    pub fn standalone(mut self) -> Self {
        self.standalone = true;
        self
    }

    /// Keep this element at every level of detail, however thin it is: see
    /// [`LodPolicy::min_feature`](crate::LodPolicy::min_feature).
    ///
    /// Every union member and every hole is kept, with one exception: an
    /// opening, a cutter that carries a portal, closes at a level whose
    /// feature size is larger than the opening. Its pane or leaf goes at that
    /// level, and a wall kept for the distance must not stand open there.
    #[must_use]
    pub fn far(mut self) -> Self {
        self.far = true;
        self
    }

    /// Judge this element as `metres` across at every level of detail,
    /// whatever its own size.
    ///
    /// A level whose [`min_feature`](crate::LodPolicy::min_feature) is at most
    /// `metres` keeps the element whole, as it keeps a [`far`](Self::far) one:
    /// every union member and every hole stays, and only its segments coarsen.
    /// A level whose feature size is larger leaves it out. So a size names the
    /// coarsest level an element exists at, in the ladder's own unit. With
    /// [`LodPolicy::ladder`](crate::LodPolicy::ladder), `lod_size(1.0)` keeps
    /// a line of ten-centimetre quoins through level 1 (35 cm) and drops it at
    /// level 2 (1.5 m), and `lod_size(0.0)` keeps a three-metre canopy at
    /// level 0 only.
    ///
    /// The size is a finite number of metres, zero or more, and an element
    /// does not take both a size and [`far`](Self::far): a far element is the
    /// one with no coarsest level.
    ///
    /// ```
    /// use ashlar::{Element, Geometry, LodPolicy, Part};
    /// let part = Part::builder("example:bay")
    ///     .element(Element::new("wall", Geometry::cuboid([4.0, 3.0, 0.4]), "wall"))
    ///     .element(Element::new("quoin", Geometry::cuboid([0.1, 3.0, 0.1]), "stone").lod_size(1.0))
    ///     .build()?;
    /// let ladder = LodPolicy::ladder();
    /// assert_eq!(part.simplified(&ladder[1]).unwrap().elements.len(), 2);
    /// assert_eq!(part.simplified(&ladder[2]).unwrap().elements.len(), 1);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    #[must_use]
    pub fn lod_size(mut self, metres: f64) -> Self {
        self.lod_size = Some(metres);
        self
    }

    /// Draw this element only at levels coarser than its stand-in's
    /// [`from`](StandIn::from), in place of the elements of this part it
    /// [replaces](StandIn::replacing): see [`StandIn`].
    ///
    /// The other half of an element's range. [`lod_size`](Self::lod_size),
    /// [`far`](Self::far) or its own size say the last level it is drawn at;
    /// a stand-in says the first. It is kept whole while it is drawn, as a
    /// far element is, and what it replaces is drawn up to the level it
    /// starts at and no further, so at no level are both drawn.
    ///
    /// Validation holds a stand-in to what that promise needs. Its first
    /// level is a finite number of metres, zero or more. It replaces elements
    /// of its own part, other than itself, and no element is replaced twice; a
    /// stand-in it replaces starts at a finer level than it does. One that
    /// replaces anything is [`far`](Self::far) and not
    /// [interior](Self::interior), so that past its first level no size rule
    /// and no level that drops the interior leaves the place empty; a replaced
    /// stand-in ends where its replacement starts. One with a [`lod_size`](Self::lod_size) replaces nothing and
    /// ends past where it starts. It carries no collision proxy and no portal,
    /// because both are level zero's, which never draws a stand-in.
    ///
    /// ```
    /// use ashlar::{Element, Geometry, LodPolicy, Part, StandIn};
    /// // A panel that shuts a doorway at the levels that no longer draw the
    /// // room behind it, until the doorway itself closes at its own size.
    /// let door = Part::builder("example:door")
    ///     .element(Element::new("wall", Geometry::cuboid([4.0, 3.0, 0.3]), "wall").far())
    ///     .element(
    ///         Element::new("shut", Geometry::cuboid([1.0, 2.1, 0.05]), "door")
    ///             .stand_in(StandIn::from_size(0.0))
    ///             .lod_size(1.0),
    ///     )
    ///     .build()?;
    /// let drawn = |level: usize| door.simplified(&LodPolicy::ladder()[level]).unwrap().elements.len();
    /// assert_eq!([0, 1, 2].map(drawn), [1, 2, 1]);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    #[must_use]
    pub fn stand_in(mut self, stand_in: StandIn) -> Self {
        self.stand_in = Some(stand_in);
        self
    }

    /// Darken the ambient occlusion and sky visibility a cooked file bakes on
    /// this element's surface by fixed factors.
    ///
    /// The rays shade a surface by what stands round it, which is right for
    /// everything a building is. A far [stand-in](StandIn) is the exception:
    /// its panes are flat [facets](crate::Geometry::facets) on a plain shell
    /// that stand for windows set deep in reveals, so the rays find them open
    /// to the sky. The panes nearer levels draw are dark in their reveals,
    /// and the stand-in's would be lighter where it takes over. Scaling what
    /// the rays find by what the reveal took away keeps the two alike, and
    /// still lets a neighbouring tower shade the stand-in as it shades the
    /// storeys. Both factors are in `0..=1`. In a
    /// [merged](crate::BuildingBuilder::merged) building the element is
    /// [standalone](Self::standalone), since a group's union keeps no
    /// element's surface apart. The cooked writer applies it; a renderer
    /// that bakes occlusion on its own, such as a live preview, does not.
    ///
    /// ```
    /// use ashlar::{Element, Geometry, Occlusion};
    /// let pane = [[1.0, 0.7, -0.01], [0.0, 0.7, -0.01], [0.0, 2.4, -0.01], [1.0, 2.4, -0.01]];
    /// let panes = Element::new("panes", Geometry::facets([pane]), "glass")
    ///     .occlusion(Occlusion::new(0.5, 0.12));
    /// assert_eq!(panes.occlusion, Some(Occlusion::new(0.5, 0.12)));
    /// ```
    #[must_use]
    pub fn occlusion(mut self, occlusion: Occlusion) -> Self {
        self.occlusion = Some(occlusion);
        self
    }

    /// Declare a static collision proxy for this element.
    ///
    /// The default is [`Collision::None`], so trim, slats, lights and signage
    /// cost nothing and say so. A proxy is convex and conservative: an opening
    /// subtracted inside this element is not subtracted from its proxy.
    ///
    /// ```
    /// use ashlar::{Collision, Element, Geometry};
    /// let wall = Element::new("shell", Geometry::cuboid([4.0, 3.0, 0.3]), "surface")
    ///     .collision(Collision::Bounds);
    /// let sign = Element::new("sign", Geometry::cuboid([1.0, 0.4, 0.05]), "accent");
    /// assert_eq!(wall.collision, Collision::Bounds);
    /// assert_eq!(sign.collision, Collision::None);
    /// ```
    #[must_use]
    pub fn collision(mut self, collision: Collision) -> Self {
        self.collision = collision;
        self
    }

    /// Choose how this element's surface is projected into texture space.
    #[must_use]
    pub fn uv(mut self, mode: UvMode) -> Self {
        self.uv = mode;
        self
    }

    /// Set the complete 2D [`UvTransform`] (`scale`, `offset`, `rotation_degrees`).
    #[must_use]
    pub fn uv_transform(mut self, transform: UvTransform) -> Self {
        self.uv_transform = transform;
        self
    }

    /// Multiply projected UVs by `[u_scale, v_scale]`.
    #[must_use]
    pub fn uv_scale(mut self, scale: [f64; 2]) -> Self {
        self.uv_transform.scale = scale;
        self
    }

    /// Shift projected UVs by `[u_offset, v_offset]`.
    #[must_use]
    pub fn uv_offset(mut self, offset: [f64; 2]) -> Self {
        self.uv_transform.offset = offset;
        self
    }

    /// Rotate projected UVs counter-clockwise by `degrees` (e.g. `90.0` to turn
    /// wood grain along a horizontal beam or lintel).
    #[must_use]
    pub fn uv_rotated(mut self, degrees: f64) -> Self {
        self.uv_transform.rotation_degrees = degrees;
        self
    }

    /// Give exposed cut faces their own material binding.
    #[must_use]
    pub fn cut_material(mut self, slot: impl Into<String>) -> Self {
        self.cut_material_slot = Some(slot.into());
        self
    }

    pub(crate) fn slots(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.material_slot.as_str())
            .chain(self.cut_material_slot.as_deref())
            .chain(self.face_slots.iter().flat_map(FaceSlots::declared_slots))
            .chain(
                self.geometry
                    .cutters()
                    .into_iter()
                    .filter_map(|cutter| cutter.cut_slot.as_deref()),
            )
            .chain(
                self.fracture
                    .as_ref()
                    .map(|fracture| fracture.slot.as_str()),
            )
    }

    /// Resolve both the material slot and [`Side`] worn by one triangle of this
    /// element given its provenance and part-local unit face normal.
    #[must_use]
    pub fn resolve_face(&self, origin: FaceOrigin, local_normal: DVec3) -> (&str, Side) {
        let (slot, side, _) = self.resolve_face_zone(origin, local_normal);
        (slot, side)
    }

    /// Resolve the material slot, [`Side`] and [`ZoneId`] worn by one triangle
    /// of this element given its provenance and part-local unit face normal.
    #[must_use]
    pub fn resolve_face_zone(
        &self,
        origin: FaceOrigin,
        local_normal: DVec3,
    ) -> (&str, Side, ZoneId) {
        match origin {
            FaceOrigin::Body => {
                if let Some(face_slots) = &self.face_slots {
                    let cardinal = CardinalFace::of(local_normal);
                    let slot = face_slots
                        .slot(cardinal)
                        .unwrap_or(self.material_slot.as_str());
                    let side = if face_slots.interior_faces.contains(&cardinal) {
                        Side::Interior
                    } else {
                        self.side
                    };
                    let zone = face_slots
                        .face_zones
                        .get(&cardinal)
                        .cloned()
                        .unwrap_or_else(|| {
                            if matches!(side, Side::Interior) {
                                self.zone.clone()
                            } else {
                                ZoneId::Exterior
                            }
                        });
                    (slot, side, zone)
                } else {
                    (self.material_slot.as_str(), self.side, self.zone.clone())
                }
            }
            FaceOrigin::Cutter(_) => (self.slot_for(origin), self.side, self.zone.clone()),
        }
    }

    /// The slot a face of this element wears, given where the face came from.
    ///
    /// A body face wears the element's main slot. A cutter face wears the
    /// cutter's own slot when it names one, then the element's cut slot, then
    /// the main slot; an index past the end of the element's cutters takes the
    /// same fallback.
    pub fn slot_for(&self, origin: FaceOrigin) -> &str {
        match origin {
            FaceOrigin::Body => self.material_slot.as_str(),
            FaceOrigin::Cutter(index) => self
                .geometry
                .cutters()
                .get(index as usize)
                .and_then(|cutter| cutter.cut_slot.as_deref())
                .or(self.cut_material_slot.as_deref())
                .unwrap_or(self.material_slot.as_str()),
        }
    }
}

/// Named local frame for later attachment and entrance tooling.
/// Sockets are metadata; they do not automatically connect or snap instances.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Socket {
    /// Unique name within the part.
    pub id: String,
    /// Position and orientation relative to the part origin.
    pub pose: Pose,
    /// Where things can sit on it. Skipped when `None`, so a recipe written before reads unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<SocketSurface>,
}

impl Socket {
    /// Describe an attachment frame without imposing an architectural role.
    pub fn new(id: impl Into<String>, pose: Pose) -> Self {
        Self {
            id: id.into(),
            pose,
            surface: None,
        }
    }

    /// A socket things can sit on: `surface` lies in the socket's XZ plane, centred on its
    /// origin, with +Y up out of it and +Z toward the front.
    pub fn surface(id: impl Into<String>, pose: Pose, surface: SocketSurface) -> Self {
        Self {
            id: id.into(),
            pose,
            surface: Some(surface),
        }
    }
}

/// Reusable geometry, independent of any assembly or material palette.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Recipe-local identity, suitable for a namespaced content key.
    pub id: String,
    /// One or more solids. Elements remain separate, not implicitly unioned.
    pub elements: Vec<Element>,
    /// Attachment frames owned by this definition.
    pub sockets: Vec<Socket>,
    /// External glTF scene or mesh mounts owned by this definition.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mounts: Vec<GltfMount>,
    /// Whether a cooked file draws this part's elements collated. Off unless
    /// said. See [`PartBuilder::collated`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub collated: bool,
    /// The joints the part's elements move with. Empty unless said: see
    /// [`PartBuilder::joint`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<Joint>,
}

impl Part {
    /// Start a reusable part definition.
    pub fn builder(id: impl Into<String>) -> PartBuilder {
        PartBuilder(Self {
            id: id.into(),
            elements: Vec::new(),
            sockets: Vec::new(),
            mounts: Vec::new(),
            collated: false,
            joints: Vec::new(),
        })
    }

    /// The joint with this id, if the part declares one.
    #[must_use]
    pub fn joint(&self, id: &str) -> Option<&Joint> {
        self.joints.iter().find(|joint| joint.id == id)
    }

    /// Every material slot the part's elements wear, cut faces, face slots and shards
    /// included: what a building placing it must bind.
    #[must_use]
    pub fn slots(&self) -> BTreeSet<&str> {
        self.elements.iter().flat_map(Element::slots).collect()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "validates elements, joints, sockets and mounts of one part"
    )]
    fn validate(&self, path: &str) -> Result<(), ValidationError> {
        name(&self.id, &format!("{path}.id"))?;
        require(
            !self.elements.is_empty(),
            path,
            "part requires at least one element",
        )?;
        let mut joint_ids = BTreeSet::new();
        for joint in &self.joints {
            let path = format!("{path}.joints[{}]", joint.id);
            joint.validate(&path)?;
            unique(&mut joint_ids, &joint.id, &format!("{path}.id"))?;
        }
        let mut ids = BTreeSet::new();
        for element in &self.elements {
            let path = format!("{path}.elements[{}]", element.id);
            unique(&mut ids, &element.id, &path)?;
            dynamic(self, element, &path)?;
            name(&element.material_slot, &format!("{path}.material_slot"))?;
            if let Some(slot) = &element.cut_material_slot {
                name(slot, &format!("{path}.cut_material_slot"))?;
            }
            if let Some(room) = element.zone.room() {
                name(room, &format!("{path}.zone"))?;
            }
            if let Some(face_slots) = &element.face_slots {
                for slot in face_slots.declared_slots() {
                    name(slot, &format!("{path}.face_slots"))?;
                }
                for zone in face_slots.face_zones.values() {
                    if let Some(room) = zone.room() {
                        name(room, &format!("{path}.face_slots.face_zones"))?;
                    }
                }
            }
            if let UvMode::TrimBand {
                v_min,
                v_max,
                u_scale,
            } = element.uv
            {
                require(
                    v_min.is_finite()
                        && v_max.is_finite()
                        && v_max > v_min
                        && u_scale.is_finite()
                        && u_scale > 0.0,
                    &format!("{path}.uv"),
                    "TrimBand requires finite v_max > v_min and positive u_scale",
                )?;
            }
            element
                .uv_transform
                .validate(&format!("{path}.uv_transform"))?;
            if let Some(size) = element.lod_size {
                require(
                    size.is_finite() && size >= 0.0,
                    &format!("{path}.lod_size"),
                    &format!(
                        "a level-of-detail size is a finite number of metres, zero or more, not {size}"
                    ),
                )?;
                require(
                    !element.far,
                    &format!("{path}.lod_size"),
                    "a far element is kept at every level and takes no level-of-detail size",
                )?;
            }
            let mut portals = BTreeSet::new();
            element
                .geometry
                .validate(&format!("{path}.geometry"), &mut Scope::new(&mut portals))?;
            if self.collated {
                collated_names(element, &path)?;
            }
            if let Some(stand_in) = &element.stand_in {
                stand_in_alone(element, stand_in, portals.is_empty(), &path)?;
            }
            surface(element, &path)?;
        }
        stand_ins(&self.elements, path)?;
        let mut socket_ids = BTreeSet::new();
        for socket in &self.sockets {
            let path = format!("{path}.sockets[{}]", socket.id);
            unique(&mut socket_ids, &socket.id, &path)?;
            socket.pose.validate(&path)?;
            if let Some(surface) = &socket.surface {
                surface.validate(&format!("{path}.surface"))?;
            }
        }
        let mut mount_ids = BTreeSet::new();
        for mount in &self.mounts {
            let mpath = format!("{path}.mounts[{}]", mount.id);
            unique(&mut mount_ids, &mount.id, &mpath)?;
            validate_mount(mount, &mpath)?;
            if let Some(sock) = &mount.socket {
                require(
                    socket_ids.contains(sock.as_str()),
                    &format!("{mpath}.socket"),
                    &format!("part has no socket {sock:?}"),
                )?;
            }
        }
        Ok(())
    }
}

/// Incremental authoring helper. Finalization validates local geometry and names.
#[derive(Clone, Debug)]
#[must_use]
pub struct PartBuilder(Part);

impl PartBuilder {
    /// Add a separately named solid and its material slot.
    pub fn element(mut self, element: Element) -> Self {
        self.0.elements.push(element);
        self
    }

    /// Add an attachment frame.
    pub fn socket(mut self, socket: Socket) -> Self {
        self.0.sockets.push(socket);
        self
    }

    /// Mount an external glTF scene or asset onto this part.
    pub fn mount(mut self, mount: GltfMount) -> Self {
        self.0.mounts.push(mount);
        self
    }

    /// Declare a joint the part's elements may move with: see
    /// [`Element::on_joint`].
    ///
    /// Every placement of the part gets its own joint at run time. A joint no
    /// element names is allowed, because a coarse level of detail may drop
    /// every element of a joint and still revalidate.
    pub fn joint(mut self, joint: Joint) -> Self {
        self.0.joints.push(joint);
        self
    }

    /// Draw this part collated in a cooked file: at each level of detail, each
    /// placement of the part is one piece per material slot, cut, side and
    /// zone instead of one piece per element.
    ///
    /// A storey of a tower is dozens of elements in a dozen materials, and a
    /// renderer pays per piece. Collating copies no geometry between
    /// placements, so every placement still shares its part's meshes. The
    /// file grows in two places: where one element mesh used to serve two
    /// elements, and where a coarser level drops one element of a slot, so
    /// the rest of that slot is stored again for that level. Each element
    /// keeps the Dual-AO it would have had alone.
    ///
    /// What is given up is the element. A collated piece is culled, faded and
    /// labelled as a whole; its id starts `collated:` and
    /// [`CookedElement::members`](crate::CookedElement::members) names the
    /// elements it draws. The meshed path, collision proxies, portals and
    /// shadows are not touched. A [standalone](Element::standalone) element,
    /// such as glazing or a lamp a game swaps or animates, stays its own piece
    /// under its own id. Elements of one slot that carry different vertex
    /// data, colours or attributes, are drawn as one piece per kind.
    ///
    /// Validation refuses an element id starting `collated:` and a slot
    /// holding `:` in a collated part, since either would make two collated
    /// ids equal.
    ///
    /// This is not the concatenated level of
    /// [`LodPolicy::cell`](crate::LodPolicy::cell), which copies every piece
    /// into building space and so trades instancing for fewer pieces.
    ///
    /// ```
    /// use ashlar::{Element, Geometry, Part};
    ///
    /// let storey = Part::builder("kit:storey")
    ///     .element(Element::new("slab", Geometry::cuboid([8.0, 0.3, 8.0]), "concrete"))
    ///     .element(Element::new("wall", Geometry::cuboid([8.0, 3.0, 0.3]), "concrete"))
    ///     .collated()
    ///     .build()?;
    /// assert!(storey.collated);
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn collated(mut self) -> Self {
        self.0.collated = true;
        self
    }

    /// Finish a part. Assembly validation rechecks it after any data edits.
    pub fn build(self) -> Result<Part, ValidationError> {
        self.0.validate(&format!("parts[{}]", self.0.id))?;
        Ok(self.0)
    }
}

/// Which way an attached socket faces relative to the one it lands on.
///
/// Non-exhaustive: a further convention would not break an existing match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum Facing {
    /// The two sockets face each other. Sockets point outward along +Z, so the
    /// attached part is turned half a turn about the socket's Y axis, the way
    /// two modules meet at a shared edge. This is the default.
    #[default]
    Opposed,
    /// The two socket frames coincide exactly, for a socket that marks a
    /// direction to continue in rather than a face to meet.
    Aligned,
}

/// Derive one instance's placement from another instance's socket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    /// Socket on this instance's own part.
    pub socket: String,
    /// ID of the instance to attach to.
    pub target: String,
    /// Socket on that instance's part.
    pub target_socket: String,
    /// How the two socket frames are brought together.
    #[serde(default)]
    pub facing: Facing,
}

/// A reference to a reusable part, with assembly-local placement and palette.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct Instance {
    /// Unique identity within the building, independent of its part identity.
    pub id: String,
    /// ID of a definition in the same recipe.
    pub part: String,
    /// Placement relative to the building origin. Derived at build time when
    /// [`Self::attach`] is set, and whatever was authored here is replaced.
    pub pose: Pose,
    /// Optional socket attachment. Building resolves it into `pose`.
    #[serde(default)]
    pub attach: Option<Attachment>,
    /// Slot to material binding; takes precedence over recipe bindings.
    ///
    /// A [`Binding`] is an opaque material key, and optionally the graph
    /// parameters this instance overrides on it — which is how two instances
    /// wear two seeds of one material without a second key in the library. In
    /// RON a binding is the key alone where it overrides nothing, so a recipe
    /// written before overrides existed reads and writes unchanged.
    pub materials: BTreeMap<String, Binding>,
    /// The declared group this placement belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The level this placement starts at and the placements it replaces from
    /// there: see [`Instance::stand_in`]. `None` for one drawn from level zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stand_in: Option<StandIn>,
}

impl Instance {
    /// Reference a part without copying its geometry.
    pub fn new(id: impl Into<String>, part: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            part: part.into(),
            pose: Pose::default(),
            attach: None,
            materials: BTreeMap::new(),
            group: None,
            stand_in: None,
        }
    }

    /// Place this instance in a declared merge group.
    pub fn group(mut self, id: impl Into<String>) -> Self {
        self.group = Some(id.into());
        self
    }

    /// Draw this placement only at levels coarser than its stand-in's
    /// [`from`](StandIn::from), in place of the placements it
    /// [replaces](StandIn::replacing): see [`StandIn`]. One closed shell
    /// placed once can stand in for every storey of a tower.
    ///
    /// [`Element::stand_in`] says what the promise asks of a stand-in, and the
    /// same holds here, with instances for elements: a stand-in that replaces
    /// anything places a part with an element that is [`far`](Element::far),
    /// not interior, and drawn from the instance's first level on (no
    /// element stand-in of its own that starts later), and no element of its
    /// part carries a collision proxy or a portal. One more
    /// rule comes from how levels are stored, per part and not per placement:
    /// every placement of a part starts and ends at one level. A part placed
    /// both by a replaced instance and by a kept one would draw the replaced
    /// one at the level that replaced it, so the recipe is refused.
    ///
    /// A renderer hands a replaced placement over to its stand-in across the
    /// level boundary even when the two stand far apart; see `ashlar-bevy`.
    ///
    /// ```
    /// use ashlar::{Building, Element, Geometry, Instance, LodPolicy, Part, Pose, StandIn};
    /// let storey = Part::builder("example:storey")
    ///     .element(Element::new("walls", Geometry::cuboid([8.0, 3.0, 8.0]), "wall"))
    ///     .build()?;
    /// let shell = Part::builder("example:shell")
    ///     .element(Element::new("shell", Geometry::cuboid([8.0, 9.0, 8.0]), "wall").far())
    ///     .build()?;
    /// let mut tower = Building::builder("example:tower").part(storey).part(shell).material("wall", "plaster");
    /// for floor in 0..3 {
    ///     tower = tower.instance(
    ///         Instance::new(format!("floor-{floor}"), "example:storey")
    ///             .placed(Pose::at([0.0, 3.0 * f64::from(floor), 0.0])),
    ///     );
    /// }
    /// let tower = tower
    ///     .instance(
    ///         Instance::new("shell", "example:shell")
    ///             .stand_in(StandIn::from_size(1.0).replacing(["floor-0", "floor-1", "floor-2"])),
    ///     )
    ///     .build()?;
    /// let placed = |level: usize| tower.simplified(&LodPolicy::ladder()[level]).unwrap().unwrap().recipe().instances.len();
    /// assert_eq!([0, 1, 2].map(placed), [3, 3, 1]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn stand_in(mut self, stand_in: StandIn) -> Self {
        self.stand_in = Some(stand_in);
        self
    }

    /// Derive this instance's placement by bringing its own socket onto another
    /// instance's socket, facing it. Replaces any pose set here, and is
    /// replaced by a later [`Self::placed`].
    ///
    /// `build()` resolves attachments in dependency order, so a target may
    /// appear later in the recipe, and reports unknown sockets, unknown
    /// targets, self-attachment and cycles by path.
    ///
    /// ```
    /// use ashlar::{Building, Element, Geometry, Instance, Part, Pose, Socket, glam::DQuat};
    /// use std::f64::consts::FRAC_PI_2;
    ///
    /// let bay = Part::builder("bay")
    ///     .element(Element::new("shell", Geometry::cuboid([4.0, 3.0, 0.3]), "surface"))
    ///     .socket(Socket::new("left", Pose::default().rotated(DQuat::from_rotation_y(-FRAC_PI_2))))
    ///     .socket(Socket::new(
    ///         "right",
    ///         Pose::at([4.0, 0.0, 0.0]).rotated(DQuat::from_rotation_y(FRAC_PI_2)),
    ///     ))
    ///     .build()?;
    /// let wall = Building::builder("wall")
    ///     .part(bay)
    ///     .material("surface", "paint")
    ///     .instance(Instance::new("a", "bay"))
    ///     .instance(Instance::new("b", "bay").attach("left", "a", "right"))
    ///     .build()?;
    ///
    /// let placed = wall.instance("b").expect("resolved").pose.translation;
    /// assert!((placed.x - 4.0).abs() < 1e-9, "one bay along, not stacked");
    /// # Ok::<(), ashlar::ValidationError>(())
    /// ```
    pub fn attach(
        self,
        socket: impl Into<String>,
        target: impl Into<String>,
        target_socket: impl Into<String>,
    ) -> Self {
        self.attached(socket, target, target_socket, Facing::Opposed)
    }

    /// Attach with the two socket frames coinciding instead of facing.
    pub fn attach_aligned(
        self,
        socket: impl Into<String>,
        target: impl Into<String>,
        target_socket: impl Into<String>,
    ) -> Self {
        self.attached(socket, target, target_socket, Facing::Aligned)
    }

    fn attached(
        mut self,
        socket: impl Into<String>,
        target: impl Into<String>,
        target_socket: impl Into<String>,
        facing: Facing,
    ) -> Self {
        self.attach = Some(Attachment {
            socket: socket.into(),
            target: target.into(),
            target_socket: target_socket.into(),
            facing,
        });
        self
    }

    /// Set placement directly; arbitrary unit rotations are accepted. Clears an
    /// attachment, because two sources for one pose is an authoring mistake.
    pub fn placed(mut self, pose: Pose) -> Self {
        self.pose = pose;
        self.attach = None;
        self
    }

    /// Bind or replace one slot on this instance.
    pub fn material(mut self, slot: impl Into<String>, material: impl Into<String>) -> Self {
        self.materials
            .insert(slot.into(), Binding::new(material.into()));
        self
    }

    /// Bind or replace one slot with a binding that may override graph
    /// parameters.
    ///
    /// The per-instance half of a procedural material: the same key on every
    /// wall, and a value of its own per instance.
    ///
    /// ```
    /// use ashlar::{Binding, Instance, ParamValue};
    ///
    /// let annex = Instance::new("annex", "kit:bay").binding(
    ///     "stone",
    ///     Binding::new("metro:stone").param("variation", ParamValue::Float(0.37)),
    /// );
    /// assert_eq!(annex.materials["stone"].material, "metro:stone");
    /// ```
    pub fn binding(mut self, slot: impl Into<String>, binding: Binding) -> Self {
        self.materials.insert(slot.into(), binding);
        self
    }
}

/// A set of placed elements that is unioned into one solid and meshed once.
/// Also the unit a hit re-meshes, so its size bounds the cost of one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeGroup {
    /// Unique within the building. Instances name it.
    pub id: String,
    /// Which storey the group belongs to, for a game that hides or shows by
    /// storey. `None` when the group is not on one, such as paving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey: Option<i32>,
}

impl MergeGroup {
    /// Declare a group with no storey.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            storey: None,
        }
    }

    /// Put this group on a storey.
    #[must_use]
    pub fn storey(mut self, storey: i32) -> Self {
        self.storey = Some(storey);
        self
    }
}

/// A declared interior volume: data for a game, never geometry.
///
/// A room is not meshed and is not subtracted from any solid, so the convex
/// proxies ADR 0002 derives stay correct. It is a volume an author declares so
/// a game can ask which room a point falls in and decide what to draw; the
/// library publishes it and culls nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    /// Unique within the building.
    pub id: String,
    /// Axis-aligned extent in the room's own frame, from its origin.
    pub size: [f64; 3],
    /// Where the room's minimum corner stands in building space.
    #[serde(default)]
    pub pose: Pose,
    /// The declared merge group the room belongs to, which gives it a storey.
    /// `None` for a room that spans several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Ids of the portals that open onto this room, as marked with
    /// `Geometry::portal`. Not checked against the parts: a portal id is local
    /// to one geometry and a building may place that part many times, so which
    /// placed portal is meant is the game's to resolve by position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub portals: Vec<String>,
    /// The room's plan in its own frame, `[x, z]`, counter-clockwise, inside
    /// `[0, size[0]] × [0, size[2]]`. The room is then that prism, `size[1]` tall,
    /// and `size` its bounding box. Empty for a box room, which is every room
    /// written before this field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<[f64; 2]>,
}

impl Room {
    /// Declare a box room with no placement, group or portals.
    pub fn new(id: impl Into<String>, size: [f64; 3]) -> Self {
        Self {
            id: id.into(),
            size,
            pose: Pose::default(),
            group: None,
            portals: Vec::new(),
            outline: Vec::new(),
        }
    }

    /// Give the room a plan outline; see [`Room::outline`]. `size` stays the
    /// outline's bounding box, so set it to cover the outline.
    #[must_use]
    pub fn with_outline(mut self, outline: impl IntoIterator<Item = [f64; 2]>) -> Self {
        self.outline = outline.into_iter().collect();
        self
    }

    /// Place the room's minimum corner in building space.
    #[must_use]
    pub fn placed(mut self, pose: Pose) -> Self {
        self.pose = pose;
        self
    }

    /// Put the room in a declared merge group, which gives it a storey.
    #[must_use]
    pub fn group(mut self, id: impl Into<String>) -> Self {
        self.group = Some(id.into());
        self
    }

    /// Record one portal id that opens onto this room.
    #[must_use]
    pub fn portal(mut self, id: impl Into<String>) -> Self {
        self.portals.push(id.into());
        self
    }

    /// Whether a building-space point lies in the room, boundary included: in
    /// its box, or, for a room with an [`outline`](Room::outline), in its prism
    /// (within 1e-9 m of the outline counts as on it).
    pub fn contains(&self, point: DVec3) -> bool {
        let local = self.pose.inverse().transform_point(point);
        if !(local.y >= 0.0 && local.y <= self.size[1]) {
            return false;
        }
        if self.outline.is_empty() {
            [0, 2]
                .into_iter()
                .all(|axis| local[axis] >= 0.0 && local[axis] <= self.size[axis])
        } else {
            let outline: Vec<DVec2> = self
                .outline
                .iter()
                .map(|&[x, z]| DVec2::new(x, z))
                .collect();
            crate::footprint::ring_contains(&outline, DVec2::new(local.x, local.z))
        }
    }

    /// The eight corners of the room's bounding box in building space, for a
    /// game that draws the volume.
    pub fn corners(&self) -> [DVec3; 8] {
        let mut corners = [DVec3::ZERO; 8];
        for (index, corner) in corners.iter_mut().enumerate() {
            let local = DVec3::new(
                if index & 1 == 0 { 0.0 } else { self.size[0] },
                if index & 2 == 0 { 0.0 } else { self.size[1] },
                if index & 4 == 0 { 0.0 } else { self.size[2] },
            );
            *corner = self.pose.transform_point(local);
        }
        corners
    }
}

/// The only schema version this build of the crate understands. A recipe written
/// by a newer version is refused rather than silently reinterpreted.
pub const SCHEMA_VERSION: u32 = 1;

const fn schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Editable and serializable input, intentionally distinct from validated output.
/// The schema is experimental; this is not the existing runtime GLB manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingRecipe {
    /// Schema version of this document. Files written before the field existed
    /// deserialize as [`SCHEMA_VERSION`] 1, which is what they are.
    #[serde(default = "schema_version")]
    pub version: u32,
    /// Content identity for this assembly.
    pub id: String,
    /// Optional authoring grid in metres. A hint, not a snap or quantization rule.
    pub grid: Option<f64>,
    /// Reusable definitions, including optional unused library parts.
    pub parts: Vec<Part>,
    /// Assembly placements in authored order.
    pub instances: Vec<Instance>,
    /// Whether the elements of this building are unioned by group rather than
    /// drawn as the parts they were authored from. Off unless said: a merged
    /// group is a unique mesh, so merging gives up the instancing a repeated kit
    /// relies on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub merged: bool,
    /// Declared groups. An instance that names none is in the default group,
    /// which is the building itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<MergeGroup>,
    /// Declared interior volumes. Data a game queries; never meshed or carved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<Room>,
    /// External glTF scene or mesh mounts placed in building space (or on
    /// `"instance:socket"` anchors).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mounts: Vec<GltfMount>,
    /// Default slot bindings, allowing a palette to be swapped independently.
    ///
    /// The same [`Binding`] an instance overrides with, so a palette may pin a
    /// graph parameter for every instance that does not say otherwise.
    pub materials: BTreeMap<String, Binding>,
    /// Loose things placed by reference, each its own cooked file: see
    /// [`crate::thing`]. Skipped when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub things: Vec<ThingRef>,
}

impl BuildingRecipe {
    /// Validate raw data, including references, before handing it to a backend.
    #[allow(
        clippy::too_many_lines,
        reason = "validates parts, sockets, placements, groups and mounts"
    )]
    pub fn build(self) -> Result<Building, ValidationError> {
        require(
            self.version == SCHEMA_VERSION,
            "version",
            &format!("unknown recipe schema version, expected {SCHEMA_VERSION}"),
        )?;
        name(&self.id, "id")?;
        if let Some(grid) = self.grid {
            require(
                grid.is_finite() && grid > 0.0,
                "grid",
                "grid must be finite and positive",
            )?;
        }
        require(
            !self.instances.is_empty(),
            "instances",
            "building requires at least one instance",
        )?;
        bindings(&self.materials, "materials")?;
        let mut ids = BTreeSet::new();
        for part in &self.parts {
            let path = format!("parts[{}]", part.id);
            unique(&mut ids, &part.id, &path)?;
            part.validate(&path)?;
        }
        let mut ids = BTreeSet::new();
        for group in &self.groups {
            unique(&mut ids, &group.id, &format!("groups[{}]", group.id))?;
        }
        let mut index = Index {
            parts: self
                .parts
                .iter()
                .enumerate()
                .map(|(i, part)| (part.id.clone(), i))
                .collect(),
            slots: self
                .parts
                .iter()
                .map(|part| {
                    part.elements
                        .iter()
                        .flat_map(Element::slots)
                        .map(str::to_owned)
                        .collect()
                })
                .collect(),
            instances: BTreeMap::new(),
            groups: self
                .groups
                .iter()
                .enumerate()
                .map(|(i, group)| (group.id.clone(), i))
                .collect(),
        };
        room_volumes(&self.rooms, &index.groups)?;
        crate::thing::validate_things(&self.things, &self.rooms)?;
        let mut ids = BTreeSet::new();
        for (position, instance) in self.instances.iter().enumerate() {
            let path = format!("instances[{}]", instance.id);
            unique(&mut ids, &instance.id, &path)?;
            index.instances.insert(instance.id.clone(), position);
            if let Some(group) = &instance.group {
                require(
                    index.groups.contains_key(group.as_str()),
                    &format!("{path}.group"),
                    &format!("unknown group {group:?}"),
                )?;
            }
            instance.pose.validate(&format!("{path}.pose"))?;
            bindings(&instance.materials, &format!("{path}.materials"))?;
            let Some(part) = index.parts.get(instance.part.as_str()) else {
                return Err(ValidationError {
                    path: format!("{path}.part"),
                    reason: format!("unknown part {:?}", instance.part),
                });
            };
            let slots = &index.slots[*part];
            for slot in instance.materials.keys() {
                require(
                    slots.contains(slot.as_str()),
                    &format!("{path}.materials[{slot}]"),
                    "override names a slot absent from this part",
                )?;
            }
            for slot in slots {
                require(
                    instance.materials.contains_key(slot) || self.materials.contains_key(slot),
                    &format!("{path}.materials[{slot}]"),
                    "material slot has no binding",
                )?;
            }
        }
        instance_stand_ins(&self, &index)?;
        if self.merged {
            merged_standalone(&self.parts)?;
        }
        let mut recipe = self;
        attachments(&mut recipe, &index)?;
        for instance in &recipe.instances {
            instance
                .pose
                .validate(&format!("instances[{}].pose", instance.id))?;
        }
        let mut mount_ids = BTreeSet::new();
        for mount in &recipe.mounts {
            let mpath = format!("mounts[{}]", mount.id);
            unique(&mut mount_ids, &mount.id, &mpath)?;
            validate_mount(mount, &mpath)?;
            if let Some(anchor) = &mount.socket {
                let Some((inst_id, sock_id)) = anchor.split_once(':') else {
                    return Err(ValidationError {
                        path: format!("{mpath}.socket"),
                        reason: "building mount socket must have form \"instance:socket\"".into(),
                    });
                };
                let Some(&inst_idx) = index.instances.get(inst_id) else {
                    return Err(ValidationError {
                        path: format!("{mpath}.socket"),
                        reason: format!("unknown instance {inst_id:?}"),
                    });
                };
                let part_idx = index.parts[recipe.instances[inst_idx].part.as_str()];
                let has_socket = recipe.parts[part_idx]
                    .sockets
                    .iter()
                    .any(|socket| socket.id == sock_id);
                require(
                    has_socket,
                    &format!("{mpath}.socket"),
                    &format!("part has no socket {sock_id:?}"),
                )?;
            }
        }
        Ok(Building { recipe, index })
    }
}

/// Lookup tables built once by [`BuildingRecipe::build`], so a consumer that
/// resolves a material or a part for every instance does not rescan the recipe.
#[derive(Clone, Debug, Default)]
struct Index {
    parts: BTreeMap<String, usize>,
    instances: BTreeMap<String, usize>,
    /// Slot names used by each part, in the same order as `recipe.parts`.
    slots: Vec<BTreeSet<String>>,
    /// Position of each declared group in `recipe.groups`.
    groups: BTreeMap<String, usize>,
}

/// One merge group and the placed elements in it.
#[derive(Clone, Debug)]
pub struct GroupMembers<'a> {
    /// The group's id; the building's id for the default group.
    pub id: &'a str,
    /// The group's storey, if declared.
    pub storey: Option<i32>,
    /// Each placed element: the instance placing it and the element of that
    /// instance's part. Index in this list is the operand index a merged mesh's
    /// `FaceSource` names.
    pub members: Vec<(&'a Instance, &'a Element)>,
}

/// Validated immutable description; construction is only through checked builders
/// or [`BuildingRecipe::build`]. No deserialization path bypasses validation.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct Building {
    recipe: BuildingRecipe,
    #[serde(skip)]
    index: Index,
}

/// The index is derived from the recipe, so it is not part of a building's identity.
impl PartialEq for Building {
    fn eq(&self, other: &Self) -> bool {
        self.recipe == other.recipe
    }
}

impl Building {
    /// Begin an assembly without prescribing a grid, materials or architecture.
    pub fn builder(id: impl Into<String>) -> BuildingBuilder {
        BuildingBuilder(BuildingRecipe {
            version: SCHEMA_VERSION,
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
        })
    }

    /// The loose things this building places by reference, in the order placed.
    #[must_use]
    pub fn things(&self) -> &[ThingRef] {
        &self.recipe.things
    }

    /// Read the validated recipe without invalidating its guarantees.
    pub fn recipe(&self) -> &BuildingRecipe {
        &self.recipe
    }

    /// Return editable data; call `build` again after making changes.
    pub fn into_recipe(self) -> BuildingRecipe {
        self.recipe
    }

    /// Look up a definition by ID.
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.recipe.parts.get(*self.index.parts.get(id)?)
    }

    /// Look up a placement by ID.
    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.recipe.instances.get(*self.index.instances.get(id)?)
    }

    /// The group an instance belongs to: the one it names, or the default
    /// group, whose id is the building's own id. `None` for an unknown instance.
    pub fn group_of(&self, instance_id: &str) -> Option<&str> {
        let instance = self.instance(instance_id)?;
        Some(instance.group.as_deref().unwrap_or(self.recipe.id.as_str()))
    }

    /// The storey of the group an instance belongs to, if that group is
    /// declared and has one. The default group has none unless a group is
    /// declared under the building's own id.
    pub fn storey_of(&self, instance_id: &str) -> Option<i32> {
        let group = self.group_of(instance_id)?;
        self.recipe.groups[*self.index.groups.get(group)?].storey
    }

    /// The rooms declared on this building, in authored order.
    pub fn rooms(&self) -> &[Room] {
        &self.recipe.rooms
    }

    /// Resolve every external glTF mount declared on placed parts and on the
    /// building itself into building-space [`PlacedGltfMount`] records.
    #[must_use]
    pub fn gltf_mounts(&self) -> Vec<PlacedGltfMount> {
        let mut placed = Vec::new();
        for instance in &self.recipe.instances {
            let part = self.part(&instance.part).expect("validated part");
            for mount in &part.mounts {
                let local_pose = match &mount.socket {
                    Some(sock_id) => {
                        let sock = part
                            .sockets
                            .iter()
                            .find(|socket| socket.id == *sock_id)
                            .expect("validated part socket");
                        sock.pose.compose(mount.pose)
                    }
                    None => mount.pose,
                };
                placed.push(PlacedGltfMount {
                    id: format!("{}/{}", instance.id, mount.id),
                    asset: mount.asset.clone(),
                    pose: instance.pose.compose(local_pose),
                    scale: mount.scale,
                });
            }
        }
        for mount in &self.recipe.mounts {
            let pose = match &mount.socket {
                Some(anchor) => {
                    let (inst_id, sock_id) =
                        anchor.split_once(':').expect("validated mount anchor");
                    let instance = self.instance(inst_id).expect("validated instance");
                    let part = self.part(&instance.part).expect("validated part");
                    let sock = part
                        .sockets
                        .iter()
                        .find(|socket| socket.id == sock_id)
                        .expect("validated socket");
                    instance.pose.compose(sock.pose).compose(mount.pose)
                }
                None => mount.pose,
            };
            placed.push(PlacedGltfMount {
                id: mount.id.clone(),
                asset: mount.asset.clone(),
                pose,
                scale: mount.scale,
            });
        }
        placed
    }

    /// The first declared room containing a building-space point.
    ///
    /// Rooms may overlap, and declaration order breaks the tie: the earliest
    /// room in the recipe wins.
    pub fn room_at(&self, point: DVec3) -> Option<&Room> {
        self.recipe.rooms.iter().find(|room| room.contains(point))
    }

    /// The storey of the group a room names, if that group is declared and has
    /// one. `None` for an unknown room or a room with no group.
    pub fn room_storey(&self, room_id: &str) -> Option<i32> {
        let room = self.recipe.rooms.iter().find(|room| room.id == room_id)?;
        let group = room.group.as_deref()?;
        self.recipe.groups[*self.index.groups.get(group)?].storey
    }

    /// What a backend unions: for a merged building, every group that has at
    /// least one member, with its members in instance order and then element
    /// order. Standalone elements are members of nothing. Empty when the
    /// building is not merged.
    pub fn merge_groups(&self) -> Vec<GroupMembers<'_>> {
        if !self.recipe.merged {
            return Vec::new();
        }
        let building_id = self.recipe.id.as_str();
        let mut result = Vec::new();
        let default = self.group_members(building_id);
        if !default.is_empty() {
            result.push(GroupMembers {
                id: building_id,
                storey: self
                    .index
                    .groups
                    .get(building_id)
                    .and_then(|index| self.recipe.groups[*index].storey),
                members: default,
            });
        }
        for group in &self.recipe.groups {
            if group.id == building_id {
                continue;
            }
            let members = self.group_members(&group.id);
            if members.is_empty() {
                continue;
            }
            result.push(GroupMembers {
                id: &group.id,
                storey: group.storey,
                members,
            });
        }
        result
    }

    /// The placed, non-standalone elements of one group, in instance order and
    /// then element order. A stand-in is no member: the group is meshed as
    /// level zero draws it, and a coarser level is a building of its own whose
    /// stand-ins are plain elements.
    fn group_members(&self, id: &str) -> Vec<(&Instance, &Element)> {
        self.recipe
            .instances
            .iter()
            .filter(|instance| {
                instance.stand_in.is_none() && self.group_of(&instance.id) == Some(id)
            })
            .flat_map(|instance| {
                let part = self.part(&instance.part).expect("validated part");
                part.elements
                    .iter()
                    .filter(|element| !element.standalone && element.stand_in.is_none())
                    .map(move |element| (instance, element))
            })
            .collect()
    }

    /// Resolve the effective material key. Unknown instances or slots return None.
    pub fn material(&self, instance_id: &str, slot: &str) -> Option<&str> {
        Some(self.binding(instance_id, slot)?.material.as_str())
    }

    /// Resolve the effective binding: the material key and whatever graph
    /// parameters this instance overrides on it.
    ///
    /// The instance's own binding where it has one, the recipe's default
    /// otherwise, and never a mixture of the two — an instance that overrides a
    /// slot replaces the palette's binding rather than adding to it, exactly as
    /// it replaces the palette's key.
    pub fn binding(&self, instance_id: &str, slot: &str) -> Option<&Binding> {
        let instance = self.instance(instance_id)?;
        let part = *self.index.parts.get(instance.part.as_str())?;
        if !self.index.slots.get(part)?.contains(slot) {
            return None;
        }
        instance
            .materials
            .get(slot)
            .or_else(|| self.recipe.materials.get(slot))
    }

    /// Every slot a building actually draws, as instance id, slot and the
    /// binding in force there.
    ///
    /// The cut and cutter slots included, and a slot named by two elements of one
    /// part yielded twice, because what this enumerates is the slots the parts
    /// declare rather than the keys the palette holds. This is what validation
    /// and a material adapter walk: a slot that no element names binds nothing
    /// and is nobody's startup error, and a palette entry nothing uses is
    /// allowed on purpose.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, &str, &Binding)> {
        self.recipe.instances.iter().flat_map(move |instance| {
            let part = self.part(&instance.part).expect("validated part");
            part.elements.iter().flat_map(move |element| {
                element.slots().map(move |slot| {
                    (
                        instance.id.as_str(),
                        slot,
                        self.binding(&instance.id, slot).expect("validated binding"),
                    )
                })
            })
        })
    }
}

impl BoundSlots for Building {
    fn bound_slots(&self) -> impl Iterator<Item = (String, &Binding)> {
        self.bindings().map(|(instance, slot, binding)| {
            (format!("instances[{instance}].materials[{slot}]"), binding)
        })
    }
}

/// Fluent assembly authoring over the same data used for file interchange.
#[derive(Clone, Debug)]
#[must_use]
pub struct BuildingBuilder(BuildingRecipe);

impl BuildingBuilder {
    /// Record an optional grid hint without changing authored positions.
    pub fn grid(mut self, metres: f64) -> Self {
        self.0.grid = Some(metres);
        self
    }

    /// Register a part definition. Duplicate IDs are errors at build time.
    pub fn part(mut self, part: Part) -> Self {
        self.0.parts.push(part);
        self
    }

    /// Place a part. Forward references are allowed until build time.
    pub fn instance(mut self, instance: Instance) -> Self {
        self.0.instances.push(instance);
        self
    }

    /// Union this building's elements by group instead of drawing the parts
    /// they were authored from.
    pub fn merged(mut self) -> Self {
        self.0.merged = true;
        self
    }

    /// Declare a merge group instances may name.
    pub fn group(mut self, group: MergeGroup) -> Self {
        self.0.groups.push(group);
        self
    }

    /// Declare an interior volume a game may query.
    pub fn room(mut self, room: Room) -> Self {
        self.0.rooms.push(room);
        self
    }

    /// Mount an external glTF scene or mesh in building space (or on an
    /// `"instance:socket"` anchor).
    pub fn mount(mut self, mount: GltfMount) -> Self {
        self.0.mounts.push(mount);
        self
    }

    /// Place a loose thing by reference to its own cooked file.
    pub fn thing(mut self, thing: ThingRef) -> Self {
        self.0.things.push(thing);
        self
    }

    /// Bind or replace a default material slot using an opaque content key.
    pub fn material(mut self, slot: impl Into<String>, material: impl Into<String>) -> Self {
        self.0
            .materials
            .insert(slot.into(), Binding::new(material.into()));
        self
    }

    /// Bind or replace a default material slot with a binding that may override
    /// graph parameters.
    pub fn binding(mut self, slot: impl Into<String>, binding: Binding) -> Self {
        self.0.materials.insert(slot.into(), binding);
        self
    }

    /// Resolve references and validate the complete description.
    pub fn build(self) -> Result<Building, ValidationError> {
        self.0.build()
    }
}

/// Resolve every attachment into a pose, targets first. Attachments form a
/// forest, so one pass per remaining instance is enough to detect a cycle.
fn attachments(recipe: &mut BuildingRecipe, index: &Index) -> Result<(), ValidationError> {
    let socket = |part: usize, id: &str| -> Option<Pose> {
        recipe.parts[part]
            .sockets
            .iter()
            .find(|socket| socket.id == id)
            .map(|socket| socket.pose)
    };
    let mut pending = Vec::new();
    for (position, instance) in recipe.instances.iter().enumerate() {
        let Some(attach) = &instance.attach else {
            continue;
        };
        let path = format!("instances[{}].attach", instance.id);
        let own_part = index.parts[instance.part.as_str()];
        let own = socket(own_part, &attach.socket).ok_or_else(|| ValidationError {
            path: format!("{path}.socket"),
            reason: format!("part has no socket {:?}", attach.socket),
        })?;
        let Some(&target) = index.instances.get(attach.target.as_str()) else {
            return Err(ValidationError {
                path: format!("{path}.target"),
                reason: format!("unknown instance {:?}", attach.target),
            });
        };
        require(target != position, &path, "instance attaches to itself")?;
        let target_part = index.parts[recipe.instances[target].part.as_str()];
        let other = socket(target_part, &attach.target_socket).ok_or_else(|| ValidationError {
            path: format!("{path}.target_socket"),
            reason: format!("part has no socket {:?}", attach.target_socket),
        })?;
        let facing = match attach.facing {
            Facing::Aligned => Pose::default(),
            Facing::Opposed => Pose::default().rotated(DQuat::from_rotation_y(PI)),
        };
        pending.push((position, target, own.inverse(), other.compose(facing)));
    }
    let mut resolved: BTreeSet<usize> = (0..recipe.instances.len())
        .filter(|i| recipe.instances[*i].attach.is_none())
        .collect();
    while !pending.is_empty() {
        let mut progress = false;
        pending.retain(|(position, target, own, other)| {
            if !resolved.contains(target) {
                return true;
            }
            recipe.instances[*position].pose =
                recipe.instances[*target].pose.compose(*other).compose(*own);
            resolved.insert(*position);
            progress = true;
            false
        });
        if !progress {
            let (position, ..) = pending[0];
            return Err(ValidationError {
                path: format!("instances[{}].attach", recipe.instances[position].id),
                reason: "attachment cycle".into(),
            });
        }
    }
    Ok(())
}

/// What a dynamic element, one on a joint or fracturable, must be: a joint of
/// its own part and not both, standalone, no stand-in, no proxy on a swing,
/// a fracture of `2..=32` cells with a slot and a solid to break, and replaced
/// by no stand-in of its part.
fn dynamic(part: &Part, element: &Element, path: &str) -> Result<(), ValidationError> {
    if let Some(stand_in) = &element.stand_in {
        for target in &stand_in.replaces {
            let replaced = part.elements.iter().find(|other| other.id == *target);
            require(
                replaced.is_none_or(|other| !other.is_dynamic()),
                &format!("{path}.stand_in.replaces"),
                &format!(
                    "replaces {target:?}, which moves or breaks at run time; a stand-in stands for still geometry"
                ),
            )?;
        }
    }
    if !element.is_dynamic() {
        return Ok(());
    }
    if let Some(id) = &element.joint {
        let at = format!("{path}.joint");
        let Some(joint) = part.joint(id) else {
            return Err(ValidationError {
                path: at,
                reason: format!("part has no joint {id:?}"),
            });
        };
        require(
            element.fracture.is_none(),
            &at,
            "an element either moves with a joint or breaks, not both",
        )?;
        if matches!(joint.kind, JointKind::Swing { .. }) {
            require(
                element.collision == Collision::None,
                &format!("{path}.collision"),
                "a swing is moved by the vertex shader alone, so the CPU never knows where to put its proxy",
            )?;
        }
    }
    require(
        element.standalone,
        &format!("{path}.standalone"),
        "an element that moves or breaks at run time is its own piece: mark it standalone",
    )?;
    require(
        element.stand_in.is_none(),
        &format!("{path}.stand_in"),
        "an element that moves or breaks at run time stands in for nothing",
    )?;
    if let Some(fracture) = &element.fracture {
        require(
            (crate::fracture::MIN_CELLS..=crate::fracture::MAX_CELLS).contains(&fracture.cells),
            &format!("{path}.fracture.cells"),
            &format!(
                "a fracture cuts {} to {} cells, not {}",
                crate::fracture::MIN_CELLS,
                crate::fracture::MAX_CELLS,
                fracture.cells
            ),
        )?;
        name(&fracture.slot, &format!("{path}.fracture.slot"))?;
        require(
            !matches!(
                element.geometry.shape,
                crate::Shape::Facets { .. } | crate::Shape::SurfaceMesh { .. }
            ),
            &format!("{path}.geometry"),
            "facets are a surface with no inside, and have nothing to break",
        )?;
    }
    Ok(())
}

/// An element's occlusion factors are in `0..=1`, and facets, which have no
/// inside, declare no collision proxy.
fn surface(element: &Element, path: &str) -> Result<(), ValidationError> {
    if let Some(occlusion) = element.occlusion {
        require(
            [occlusion.ambient, occlusion.sky]
                .iter()
                .all(|value| (0.0..=1.0).contains(value)),
            &format!("{path}.occlusion"),
            &format!(
                "the occlusion factors are each between 0 and 1, not {} and {}",
                occlusion.ambient, occlusion.sky
            ),
        )?;
    }
    if matches!(
        element.geometry.shape,
        crate::Shape::Facets { .. } | crate::Shape::SurfaceMesh { .. }
    ) {
        require(
            element.collision == Collision::None,
            &format!("{path}.collision"),
            "facets are a surface with no inside and declare no collision proxy",
        )?;
    }
    Ok(())
}

/// What one stand-in element must be on its own: a finite first level, no
/// collision proxy or portal, and with a size, nothing replaced and a range
/// that is not empty.
fn stand_in_alone(
    element: &Element,
    stand_in: &StandIn,
    no_portals: bool,
    path: &str,
) -> Result<(), ValidationError> {
    let path = format!("{path}.stand_in");
    stand_in_from(stand_in, &path)?;
    require(
        !stand_in.shadow,
        &format!("{path}.shadow"),
        "an element stand-in stands where what it replaces stands, and casts no shadow for it; only an instance stand-in does",
    )?;
    require(
        element.collision == Collision::None,
        &path,
        "a stand-in has no collision proxy: proxies are level zero's, which never draws a stand-in",
    )?;
    require(
        no_portals,
        &path,
        "a stand-in marks no portal: portals are level zero's, which never draws a stand-in",
    )?;
    if let Some(size) = element.lod_size {
        require(
            stand_in.replaces.is_empty(),
            &path,
            "a stand-in that replaces elements is drawn at every level past its first; it takes no level-of-detail size",
        )?;
        require(
            size > stand_in.from,
            &path,
            &format!(
                "a stand-in from {} m with a level-of-detail size of {size} m is drawn at no level",
                stand_in.from
            ),
        )?;
    }
    Ok(())
}

/// A stand-in's first level is a finite number of metres, zero or more.
fn stand_in_from(stand_in: &StandIn, path: &str) -> Result<(), ValidationError> {
    require(
        stand_in.from.is_finite() && stand_in.from >= 0.0,
        &format!("{path}.from"),
        &format!(
            "a stand-in starts at a finite feature size in metres, zero or more, not {}",
            stand_in.from
        ),
    )
}

/// What the stand-ins among `items` promise between them, for elements of a
/// part or instances of a building: each replaces other items that exist, no
/// item is replaced twice, a replaced stand-in starts at a finer level than its
/// replacement, and one that replaces anything lasts, by `lasts`, to every
/// level past its first. A stand-in that is itself replaced must last too: it
/// ends where its replacement starts, and only lasting closes the levels
/// between.
///
/// Returns each replaced item's id with the stand-in that replaces it.
fn replacements<T>(
    items: &[T],
    id: impl Fn(&T) -> &str,
    stand_in: impl Fn(&T) -> Option<&StandIn>,
    lasts: impl Fn(&T) -> bool,
    path: impl Fn(&T) -> String,
) -> Result<BTreeMap<&str, &T>, ValidationError> {
    let by_id: BTreeMap<&str, &T> = items.iter().map(|item| (id(item), item)).collect();
    let mut replaced: BTreeMap<&str, &T> = BTreeMap::new();
    for item in items {
        let Some(stand_in) = stand_in(item) else {
            continue;
        };
        let at = format!("{}.stand_in.replaces", path(item));
        for target in &stand_in.replaces {
            require(
                target != id(item),
                &at,
                "a stand-in does not replace itself",
            )?;
            let Some(&found) = by_id.get(target.as_str()) else {
                return Err(ValidationError {
                    path: at,
                    reason: format!("replaces {target:?}, which is not there"),
                });
            };
            if let Some(earlier) = replaced.insert(id(found), item) {
                return Err(ValidationError {
                    path: at,
                    reason: format!(
                        "{target:?} is replaced by {:?} already; nothing is replaced twice",
                        id(earlier)
                    ),
                });
            }
        }
    }
    for (target, by) in &replaced {
        let (Some(inner), Some(outer)) = (stand_in(by_id[target]), stand_in(by)) else {
            continue;
        };
        require(
            inner.from < outer.from,
            &format!("{}.stand_in.from", path(by)),
            &format!(
                "replaces the stand-in {target:?}, which starts at {} m, so it starts at a larger size than that, not {} m",
                inner.from, outer.from
            ),
        )?;
    }
    for item in items {
        if let Some(stand_in) = stand_in(item)
            && !stand_in.replaces.is_empty()
        {
            require(
                lasts(item),
                &format!("{}.stand_in", path(item)),
                "a stand-in that replaces anything is drawn at every level past its first: mark it far and leave it exterior, as every level that drops the interior still draws it",
            )?;
        }
    }
    Ok(replaced)
}

/// The instance stand-ins of a building, checked together.
///
/// Besides what [`replacements`] checks, every part of a stand-in instance is
/// fit to be one, and every placement of a part starts and ends at the same
/// level. A baked level keeps meshes per part, not per placement, so a part
/// placed both by an instance that a level replaces and by one it keeps would
/// draw the replaced one there too.
fn instance_stand_ins(recipe: &BuildingRecipe, index: &Index) -> Result<(), ValidationError> {
    let part_of = |instance: &Instance| &recipe.parts[index.parts[instance.part.as_str()]];
    let replaced = replacements(
        &recipe.instances,
        |instance| instance.id.as_str(),
        |instance| instance.stand_in.as_ref(),
        |instance| {
            // Its part draws something at every level past the instance's
            // first: an element that is far, exterior, and not itself a
            // stand-in that starts later still.
            let from = instance
                .stand_in
                .as_ref()
                .map_or(0.0, |stand_in| stand_in.from);
            part_of(instance).elements.iter().any(|element| {
                lasts(element)
                    && element
                        .stand_in
                        .as_ref()
                        .is_none_or(|stand_in| stand_in.from <= from)
            })
        },
        |instance| format!("instances[{}]", instance.id),
    )?;
    let mut ranges: BTreeMap<&str, (&str, Option<u64>, Option<u64>)> = BTreeMap::new();
    for instance in &recipe.instances {
        let path = format!("instances[{}]", instance.id);
        if let Some(stand_in) = &instance.stand_in {
            stand_in_from(stand_in, &format!("{path}.stand_in"))?;
            require(
                !stand_in.shadow || !stand_in.replaces.is_empty(),
                &format!("{path}.stand_in.shadow"),
                "a stand-in that replaces nothing casts no shadow for anything",
            )?;
            let dynamic_part =
                |instance: &Instance| part_of(instance).elements.iter().any(Element::is_dynamic);
            require(
                !dynamic_part(instance),
                &format!("{path}.stand_in"),
                "a stand-in's part has an element that moves or breaks at run time; a stand-in stands for still geometry",
            )?;
            for target in &stand_in.replaces {
                let replaced = recipe.instances.iter().find(|other| other.id == *target);
                require(
                    replaced.is_none_or(|other| !dynamic_part(other)),
                    &format!("{path}.stand_in"),
                    &format!(
                        "replaces {target:?}, whose part has an element that moves or breaks at run time"
                    ),
                )?;
            }
            for element in &part_of(instance).elements {
                require(
                    element.collision == Collision::None
                        && element
                            .geometry
                            .cutters()
                            .iter()
                            .all(|cutter| cutter.portal.is_none()),
                    &format!("{path}.stand_in"),
                    &format!(
                        "element {:?} of a stand-in's part has a collision proxy or a portal; both are level zero's, which never draws a stand-in",
                        element.id
                    ),
                )?;
            }
        }
        let start = instance
            .stand_in
            .as_ref()
            .map(|stand_in| stand_in.from.to_bits());
        let end = replaced
            .get(instance.id.as_str())
            .and_then(|by| by.stand_in.as_ref())
            .map(|stand_in| stand_in.from.to_bits());
        let range =
            ranges
                .entry(instance.part.as_str())
                .or_insert((instance.id.as_str(), start, end));
        require(
            (range.1, range.2) == (start, end),
            &format!("{path}.part"),
            &format!(
                "{:?} places part {:?} too and starts or ends at another level; every placement of a part a stand-in replaces, or a stand-in places, starts and ends at one level",
                range.0, instance.part
            ),
        )?;
    }
    Ok(())
}

/// In a merged building every element but a standalone one is unioned into its
/// group. Facets have no inside to union, and an occlusion factor needs the
/// element's own surface, so either must be standalone there.
fn merged_standalone(parts: &[Part]) -> Result<(), ValidationError> {
    for part in parts {
        for element in &part.elements {
            if element.standalone {
                continue;
            }
            let path = format!("parts[{}].elements[{}]", part.id, element.id);
            require(
                !matches!(
                    element.geometry.shape,
                    crate::Shape::Facets { .. } | crate::Shape::SurfaceMesh { .. }
                ),
                &path,
                "facets in a merged building are drawn as they are, not unioned into a group: mark the element standalone",
            )?;
            require(
                element.occlusion.is_none(),
                &format!("{path}.occlusion"),
                "an occlusion factor in a merged building needs the element's own surface, not its group's union: mark the element standalone",
            )?;
        }
    }
    Ok(())
}

/// Whether `element` is drawn at every level from where it starts: far, so no
/// size rule drops it, and exterior, so dropping the interior does not.
fn lasts(element: &Element) -> bool {
    element.far && element.side != Side::Interior
}

/// The element stand-ins of one part, checked together.
fn stand_ins(elements: &[Element], path: &str) -> Result<(), ValidationError> {
    replacements(
        elements,
        |element| element.id.as_str(),
        |element| element.stand_in.as_ref(),
        lasts,
        |element| format!("{path}.elements[{}]", element.id),
    )
    .map(|_| ())
}

/// The names an element of a [collated](PartBuilder::collated) part may not
/// take, since the cooked file's collated ids are built from them.
fn collated_names(element: &Element, path: &str) -> Result<(), ValidationError> {
    require(
        !element.id.starts_with("collated:"),
        path,
        "in a collated part an id starting `collated:` is kept for the cooked file's collated elements",
    )?;
    for slot in element.slots() {
        require(
            !slot.contains(':'),
            path,
            &format!(
                "a slot of a collated part holds no `:`, which separates the fields of a collated element's id: {slot:?}"
            ),
        )?;
    }
    Ok(())
}

fn unique<'a>(ids: &mut BTreeSet<&'a str>, id: &'a str, path: &str) -> Result<(), ValidationError> {
    name(id, path)?;
    require(ids.insert(id), path, "duplicate identity")
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde dictates the signature"
)]
pub(crate) fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde dictates the signature"
)]
fn is_exterior(side: &Side) -> bool {
    *side == Side::Exterior
}

fn room_volumes(rooms: &[Room], groups: &BTreeMap<String, usize>) -> Result<(), ValidationError> {
    let mut ids = BTreeSet::new();
    for room in rooms {
        let path = format!("rooms[{}]", room.id);
        unique(&mut ids, &room.id, &path)?;
        require(
            room.size
                .iter()
                .all(|dimension| dimension.is_finite() && *dimension > 0.0),
            &format!("{path}.size"),
            "room dimensions must be finite and positive",
        )?;
        room.pose.validate(&format!("{path}.pose"))?;
        if let Some(group) = &room.group {
            require(
                groups.contains_key(group.as_str()),
                &format!("{path}.group"),
                &format!("unknown group {group:?}"),
            )?;
        }
        for portal in &room.portals {
            name(portal, &format!("{path}.portals"))?;
        }
        if !room.outline.is_empty() {
            room_outline(room, &format!("{path}.outline"))?;
        }
    }
    Ok(())
}

/// A room's plan: a simple counter-clockwise ring inside its bounding box.
fn room_outline(room: &Room, path: &str) -> Result<(), ValidationError> {
    require(
        room.outline.len() >= 3,
        path,
        "an outline needs at least 3 points",
    )?;
    require(
        room.outline.iter().flatten().all(|value| value.is_finite()),
        path,
        "outline points must be finite",
    )?;
    let ring: Vec<DVec2> = room
        .outline
        .iter()
        .map(|&[x, z]| DVec2::new(x, z))
        .collect();
    let n = ring.len();
    require(
        (0..n).all(|i| ring[i].distance(ring[(i + 1) % n]) >= 1e-3),
        path,
        "every outline edge must be at least 1 mm long",
    )?;
    require(
        crate::footprint::ring_is_simple(&ring),
        path,
        "the outline crosses or touches itself",
    )?;
    require(
        crate::footprint::ring_area(&ring) > 0.0,
        path,
        "the outline must wind counter-clockwise in [x, z], with positive area",
    )?;
    let [width, _, depth] = room.size;
    require(
        ring.iter().all(|p| {
            (-1e-6..=width + 1e-6).contains(&p.x) && (-1e-6..=depth + 1e-6).contains(&p.y)
        }),
        path,
        "the outline must lie inside the room's size, from its origin",
    )
}

fn bindings(materials: &BTreeMap<String, Binding>, path: &str) -> Result<(), ValidationError> {
    for (slot, binding) in materials {
        name(slot, path)?;
        let path = format!("{path}[{slot}]");
        name(&binding.material, &path)?;
        // An override's names and values are checked here, where they are
        // written, and against the graph itself by the adapter that holds one:
        // this crate can see that a value is finite and that a name is a name,
        // and cannot see whether the graph declares it.
        for (parameter, value) in &binding.params {
            let path = format!("{path}.params[{parameter}]");
            name(parameter, &path)?;
            require(value.is_finite(), &path, "parameter value must be finite")?;
        }
    }
    Ok(())
}

fn validate_mount(mount: &GltfMount, path: &str) -> Result<(), ValidationError> {
    require(
        !mount.asset.trim().is_empty(),
        &format!("{path}.asset"),
        "glTF mount asset path must not be empty",
    )?;
    mount.pose.validate(&format!("{path}.pose"))?;
    require(
        mount.scale.is_finite() && mount.scale > 0.0,
        &format!("{path}.scale"),
        "glTF mount scale must be finite and positive",
    )
}

const fn unit_mount_scale() -> f64 {
    1.0
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    reason = "serde dictates the signature and default scale is exact 1.0"
)]
fn is_unit_mount_scale(scale: &f64) -> bool {
    *scale == 1.0
}
