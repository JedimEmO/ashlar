//! High-level 2D multi-storey floorplan and room-graph authoring API.
//!
//! [`Floorplan`] compiles polygon [`RoomSpec`] layouts across one or more
//! [`StoreyPlan`]s into a validated [`Building`]:
//!
//! - **Rooms are simple polygons.** Exterior walls meet at any corner from 60
//!   to 300 degrees: a right angle is closed by extending one wall by its
//!   thickness, as a rectangular plan always was, and any other corner is
//!   mitred. Partitions meet each other at right angles only, and an exterior
//!   wall at 20 to 160 degrees; a slanted one is pushed into the exterior
//!   wall until both corners of its end are buried. A room that is not a
//!   rectangle gets a [`Room`] with a plan
//!   [outline](crate::Room::outline), so it is a prism and not its box, and a
//!   non-convex one collides as convex floor pieces. A room with a corner
//!   under 50 degrees has no cornice, because a closed sweep cannot turn that
//!   sharply. Rooms that overlap are refused.
//! - **Non-overlapping wall topology**: room boundaries are split at every
//!   T-junction and paired so shared interior walls become a single solid
//!   partition dressed on each side via [`FaceSlots`] and [`ZoneId::Room`], and
//!   unpaired boundaries become exterior shell walls (`+Z` inward room finish,
//!   `-Z` outward facade finish) whose convex corners are closed by extending
//!   one wall of each pair by the wall thickness.
//! - **Walkable doorway & window openings**: openings slice each wall into
//!   non-overlapping jamb piers, sills, lintels (`Collision::Bounds`) and a
//!   thin reveal collar carrying `Geometry::portal` (`Collision::None`), so
//!   first-person capsules walk freely through every doorway while walls block
//!   everywhere else. Every piece of an exterior wall, and the slab apron
//!   beneath it, is [`far`](crate::Element::far), so a coarse level of detail
//!   never opens a gap between two windows or along a floor line. A glazed
//!   window closes at the level its pane and frame go at, which are judged by
//!   the opening's own size (see [`Element::lod_size`](crate::Element::lod_size)).
//!   A door or an unglazed window in an exterior wall has no fill of its own,
//!   so the plan gives it one: a shut leaf in the middle of the wall, in the
//!   trim for a door and in the reveal for a window, that
//!   [stands in](crate::StandIn) from the first level past level zero, where
//!   the default ladder drops the interior, until the opening closes at its
//!   own size. Level zero walks through the doorway, and no level shows a hole
//!   onto a room it no longer draws. The leaf starts by feature size, not by
//!   whether a level drops the interior, so it matches the default ladder,
//!   whose first level past zero is the one that drops it. A ladder of your
//!   own keeps the two together by giving every level that drops the
//!   interior a feature size above zero, and none that keeps it.
//! - **Stairwell cutouts**: [`Cutout`] holes pierce structural slabs and
//!   ceilings using `Geometry::extrude_with_holes` while decomposing slab
//!   collision into walkable strips around the opening. A cutout must lie in
//!   one room, an axis-aligned rectangle, clear of its walls, and must not
//!   cross a wall of the storey below, whose ceiling it pierces; the room
//!   below it must be a rectangle too.
//! - **Architectural millwork**: swept 3D mitered door casings, window frames,
//!   projecting exterior sills, standalone glazing panes, room-clipped
//!   baseboards and closed-loop ceiling cornices tagged with each room's
//!   [`ZoneId`]. Cornices, ceilings and baseboards follow the face of each
//!   wall, stepping where a side changes from partition to exterior wall.
#![allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_precision_loss,
    reason = "architectural plan compilation, polygon decomposition and millwork layout"
)]

use std::collections::{BTreeMap, BTreeSet};

use glam::{DMat3, DQuat, DVec2, DVec3};

mod walls;

use self::walls::{FaceEdge, WallEnds};
use crate::footprint::{clean_ring, ring_area, ring_is_simple, rings_overlap};
use crate::retriangulate::signed_area_2d;
use crate::{
    Building, BuildingBuilder, CardinalFace, Collision, Element, FaceSlots, Geometry, Instance,
    MergeGroup, Part, Pose, Room, StandIn, UvMode, ValidationError, ZoneId, require,
};

/// Margin around a portal cutter inside its reveal collar so `portal_shape`
/// sees solid jambs on every non-pierced side while keeping doorway colliders
/// completely clear.
const COLLAR_PAD: f64 = 0.04;

/// Distance past both faces of a wall that a boolean cutter extends.
const CUT_MARGIN: f64 = 0.05;

/// Thickness of the leaf that shuts an exterior opening at a coarse level.
const SHUT: f64 = 0.04;

/// Marks a wall piece [`far`](Element::far) when it belongs to an exterior
/// wall. A partition is seen only from inside, and a coarse level drops the
/// interior, so its pieces follow the thin rule.
trait FarWhen {
    fn with_far(self, far: bool) -> Self;
}

impl FarWhen for Element {
    fn with_far(mut self, far: bool) -> Self {
        self.far = far;
        self
    }
}

/// Ceiling plasterboard thickness hung beneath the upper slab or roof.
const CEILING_THICKNESS: f64 = 0.02;

/// Thinnest wall left above an opening's reveal collar. Anything thinner is a
/// sliver of a box no game would want, so the opening must either stop this
/// far short of the ceiling or be refused.
const MIN_LINTEL: f64 = 0.05;

/// How far the ceiling cornice reaches out from the wall face.
const CORNICE_DEPTH: f64 = 0.062;

/// Clearance a cutout keeps from the wall faces of its room, so the hole never
/// shares an edge with the slab's outline.
const CUTOUT_CLEARANCE: f64 = 0.01;

/// Shortest side a room may have, in metres.
const MIN_ROOM_EDGE: f64 = 0.2;

/// Smallest floor a room may have, in square metres.
const MIN_ROOM_AREA: f64 = 0.5;

/// Sharpest corner a room's cornice can turn, in degrees: a closed sweep
/// refuses a turn over 133 degrees, which is a corner under 47.
const MIN_CORNICE_CORNER: f64 = 50.0;

/// One room footprint and its interior surface slots within a [`StoreyPlan`].
#[derive(Clone, Debug, PartialEq)]
pub struct RoomSpec {
    /// Unique identifier of this room within the building (used for [`Room`]
    /// and [`ZoneId::Room`]).
    pub id: String,
    /// Unclosed 2D room boundary `[x, z]` in building metres: a simple
    /// polygon, starting at any corner, in either winding. Collinear and
    /// repeated points are dropped. What is left needs at least three corners,
    /// sides of at least 0.2 m and a floor over 0.5 m²; the angles its walls
    /// may meet at are in the module documentation.
    pub polygon: Vec<[f64; 2]>,
    /// Material slot applied to this room's interior wall faces.
    pub wall_slot: String,
    /// Material slot applied to this room's finished floor surface.
    pub floor_slot: String,
    /// Material slot applied to this room's ceiling surface.
    pub ceiling_slot: String,
    /// Whether to sweep a molded baseboard skirting along this room's walls
    /// (automatically interrupted at doorways).
    pub baseboard: bool,
    /// Whether to sweep a closed mitered ceiling cornice around this room.
    pub cornice: bool,
}

impl RoomSpec {
    /// Define an axis-aligned rectangular room from `min_xz` with `size_xz`
    /// (`[width_x, depth_z]`).
    #[must_use]
    pub fn rect(
        id: impl Into<String>,
        min_xz: [f64; 2],
        size_xz: [f64; 2],
        wall_slot: impl Into<String>,
        floor_slot: impl Into<String>,
        ceiling_slot: impl Into<String>,
    ) -> Self {
        let [x0, z0] = min_xz;
        let [w, d] = size_xz;
        Self::polygon(
            id,
            [[x0, z0], [x0 + w, z0], [x0 + w, z0 + d], [x0, z0 + d]],
            wall_slot,
            floor_slot,
            ceiling_slot,
        )
    }

    /// Define a room from an unclosed `[x, z]` loop, any simple polygon; the
    /// `polygon` field says what it must be, and [`Self::rect`] writes the
    /// usual rectangle.
    #[must_use]
    pub fn polygon(
        id: impl Into<String>,
        polygon: impl IntoIterator<Item = [f64; 2]>,
        wall_slot: impl Into<String>,
        floor_slot: impl Into<String>,
        ceiling_slot: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            polygon: polygon.into_iter().collect(),
            wall_slot: wall_slot.into(),
            floor_slot: floor_slot.into(),
            ceiling_slot: ceiling_slot.into(),
            baseboard: true,
            cornice: true,
        }
    }

    /// Enable or disable swept baseboard trim inside this room.
    #[must_use]
    pub fn with_baseboard(mut self, enabled: bool) -> Self {
        self.baseboard = enabled;
        self
    }

    /// Enable or disable swept ceiling cornice molding inside this room.
    #[must_use]
    pub fn with_cornice(mut self, enabled: bool) -> Self {
        self.cornice = enabled;
        self
    }
}

/// A walkable doorway opening placed on the wall passing through `at` `[x, z]`.
#[derive(Clone, Debug, PartialEq)]
pub struct DoorSpec {
    /// Unique identifier for this doorway and its published [`crate::Portal`].
    pub id: String,
    /// Centre `[x, z]` of the doorway along its host wall edge.
    pub at: [f64; 2],
    /// Clear opening width in metres.
    pub width: f64,
    /// Clear opening height in metres.
    pub height: f64,
    /// Whether to sweep 3D mitered casings around both faces of the doorway.
    pub casing: bool,
}

impl DoorSpec {
    /// Standard `1.0 m x 2.15 m` walkable doorway centred at `at` `[x, z]`.
    #[must_use]
    pub fn new(id: impl Into<String>, at: [f64; 2]) -> Self {
        Self {
            id: id.into(),
            at,
            width: 1.0,
            height: 2.15,
            casing: true,
        }
    }

    /// Override clear doorway `[width, height]` in metres.
    #[must_use]
    pub fn size(mut self, width: f64, height: f64) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Enable or disable swept door casings.
    #[must_use]
    pub fn with_casing(mut self, casing: bool) -> Self {
        self.casing = casing;
        self
    }
}

/// A window opening placed on the wall passing through `at` `[x, z]`.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSpec {
    /// Unique identifier for this window and its published [`crate::Portal`].
    pub id: String,
    /// Centre `[x, z]` of the window along its host wall edge.
    pub at: [f64; 2],
    /// Clear window width in metres.
    pub width: f64,
    /// Clear window height in metres.
    pub height: f64,
    /// Sill height above the storey's finished floor in metres.
    pub sill_height: f64,
    /// Whether to emit a standalone glazing pane, mitered frame and exterior sill.
    pub glazing: bool,
}

impl WindowSpec {
    /// Standard `1.3 m x 1.35 m` window at `0.85 m` sill height centred at `at`.
    #[must_use]
    pub fn new(id: impl Into<String>, at: [f64; 2]) -> Self {
        Self {
            id: id.into(),
            at,
            width: 1.3,
            height: 1.35,
            sill_height: 0.85,
            glazing: true,
        }
    }

    /// Override clear window `[width, height]` and `sill_height` in metres.
    #[must_use]
    pub fn dimensions(mut self, width: f64, height: f64, sill_height: f64) -> Self {
        self.width = width;
        self.height = height;
        self.sill_height = sill_height;
        self
    }

    /// Enable or disable the standalone glass pane and swept window frame.
    #[must_use]
    pub fn with_glazing(mut self, glazing: bool) -> Self {
        self.glazing = glazing;
        self
    }
}

/// Axis-aligned rectangular opening cut through a storey's floor slab (and the
/// ceiling of any room directly beneath it), used for stairwells and atriums.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    /// Identifier of this slab opening.
    pub id: String,
    /// Minimum `[x, z]` corner in building metres.
    pub min_xz: [f64; 2],
    /// Positive `[width_x, depth_z]` size in building metres.
    pub size_xz: [f64; 2],
}

impl Cutout {
    /// Declare a rectangular slab cutout from `min_xz` with `size_xz`.
    #[must_use]
    pub fn rect(id: impl Into<String>, min_xz: [f64; 2], size_xz: [f64; 2]) -> Self {
        Self {
            id: id.into(),
            min_xz,
            size_xz,
        }
    }

    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        (
            self.min_xz,
            [
                self.min_xz[0] + self.size_xz[0],
                self.min_xz[1] + self.size_xz[1],
            ],
        )
    }

    fn polygon(&self) -> Vec<[f64; 2]> {
        let ([x0, z0], [x1, z1]) = self.bounds();
        vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
    }

    fn extent(&self) -> [f64; 4] {
        let ([x0, z0], [x1, z1]) = self.bounds();
        [x0, z0, x1, z1]
    }
}

/// One horizontal storey within a [`Floorplan`].
#[derive(Clone, Debug, PartialEq)]
pub struct StoreyPlan {
    /// Unique identifier for this storey (also used for its [`MergeGroup`]).
    pub id: String,
    /// Integer storey index (`0` for ground, `1` for first upper floor, etc.).
    pub index: i32,
    /// Finished floor elevation `Y` in building metres.
    pub elevation: f64,
    /// Clear floor-to-ceiling height in metres.
    pub clear_height: f64,
    /// Rooms occupying this storey.
    pub rooms: Vec<RoomSpec>,
    /// Walkable doorways on this storey's exterior or interior walls.
    pub doors: Vec<DoorSpec>,
    /// Windows on this storey's walls.
    pub windows: Vec<WindowSpec>,
    /// Stairwell or atrium holes cut out of this storey's floor slab.
    pub cutouts: Vec<Cutout>,
}

impl StoreyPlan {
    /// Start a storey plan at finished floor `elevation` with `clear_height`.
    #[must_use]
    pub fn new(id: impl Into<String>, index: i32, elevation: f64, clear_height: f64) -> Self {
        Self {
            id: id.into(),
            index,
            elevation,
            clear_height,
            rooms: Vec::new(),
            doors: Vec::new(),
            windows: Vec::new(),
            cutouts: Vec::new(),
        }
    }

    /// Add a room to this storey.
    #[must_use]
    pub fn room(mut self, room: RoomSpec) -> Self {
        self.rooms.push(room);
        self
    }

    /// Add a doorway opening to this storey.
    #[must_use]
    pub fn door(mut self, door: DoorSpec) -> Self {
        self.doors.push(door);
        self
    }

    /// Add a window opening to this storey.
    #[must_use]
    pub fn window(mut self, window: WindowSpec) -> Self {
        self.windows.push(window);
        self
    }

    /// Cut a stairwell or atrium hole out of this storey's floor slab.
    #[must_use]
    pub fn cutout(mut self, cutout: Cutout) -> Self {
        self.cutouts.push(cutout);
        self
    }
}

/// Multi-storey 2D architectural floorplan builder.
#[derive(Clone, Debug)]
#[must_use]
pub struct Floorplan {
    id: String,
    storeys: Vec<StoreyPlan>,
    exterior_wall_thickness: f64,
    partition_wall_thickness: f64,
    slab_thickness: f64,
    exterior_slot: String,
    slab_slot: String,
    trim_slot: String,
    sill_slot: String,
    reveal_slot: String,
    glass_slot: String,
    materials: BTreeMap<String, String>,
}

impl Floorplan {
    /// Start a multi-storey floorplan for building `id`.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            storeys: Vec::new(),
            exterior_wall_thickness: 0.28,
            partition_wall_thickness: 0.14,
            slab_thickness: 0.20,
            exterior_slot: "facade".into(),
            slab_slot: "structure".into(),
            trim_slot: "trim".into(),
            sill_slot: "sill".into(),
            reveal_slot: "reveal".into(),
            glass_slot: "glass".into(),
            materials: BTreeMap::new(),
        }
    }

    /// Set exterior shell wall and interior partition thicknesses in metres.
    pub fn wall_thicknesses(mut self, exterior: f64, partition: f64) -> Self {
        self.exterior_wall_thickness = exterior;
        self.partition_wall_thickness = partition;
        self
    }

    /// Set structural floor slab thickness in metres.
    pub fn slab_thickness(mut self, thickness: f64) -> Self {
        self.slab_thickness = thickness;
        self
    }

    /// Override the default exterior facade material slot name (`"facade"`).
    pub fn exterior_slot(mut self, slot: impl Into<String>) -> Self {
        self.exterior_slot = slot.into();
        self
    }

    /// Override the structural slab edge/underside material slot (`"structure"`).
    pub fn slab_slot(mut self, slot: impl Into<String>) -> Self {
        self.slab_slot = slot.into();
        self
    }

    /// Override the millwork trim material slot (`"trim"`).
    pub fn trim_slot(mut self, slot: impl Into<String>) -> Self {
        self.trim_slot = slot.into();
        self
    }

    /// Override the window sill material slot (`"sill"`).
    pub fn sill_slot(mut self, slot: impl Into<String>) -> Self {
        self.sill_slot = slot.into();
        self
    }

    /// Override the opening reveal material slot (`"reveal"`).
    pub fn reveal_slot(mut self, slot: impl Into<String>) -> Self {
        self.reveal_slot = slot.into();
        self
    }

    /// Override the window glazing material slot (`"glass"`).
    pub fn glass_slot(mut self, slot: impl Into<String>) -> Self {
        self.glass_slot = slot.into();
        self
    }

    /// Add one [`StoreyPlan`] to the building.
    pub fn storey(mut self, storey: StoreyPlan) -> Self {
        self.storeys.push(storey);
        self
    }

    /// Bind a material slot to a library material key on the resulting [`BuildingBuilder`].
    pub fn material(mut self, slot: impl Into<String>, key: impl Into<String>) -> Self {
        self.materials.insert(slot.into(), key.into());
        self
    }

    /// Compile all storeys into a [`BuildingBuilder`] so callers can attach
    /// roofs, stairs, props, porches or glTF mounts before calling `.build()`.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`] if a room is not a simple polygon with
    /// sides of at least 0.2 m and over 0.5 m² of floor, rooms overlap, an
    /// exterior corner is outside 60 to 300 degrees, partitions meet at other
    /// than right angles, a partition meets an exterior wall outside 20 to 160
    /// degrees or too near its end to be buried in it, a wall is too short for
    /// the mitres at its ends, a storey's slab would cut into the storey below,
    /// an opening is not finite, does not fit on one wall run (past any mitre),
    /// overlaps another or leaves a lintel thinner than 5 cm, a cutout is not
    /// inside one rectangular room clear of its walls or crosses a wall or a
    /// room that is not a rectangle on the storey below, or any generated
    /// part fails validation. A room's error is at
    /// `storeys[{storey}].rooms[{room}]`, an angle's at the room on the left
    /// of the wall that meets it, and its reason names the angle and where.
    pub fn into_builder(self) -> Result<BuildingBuilder, ValidationError> {
        require(
            !self.storeys.is_empty(),
            "floorplan.storeys",
            "floorplan requires at least one storey",
        )?;
        require(
            [
                self.exterior_wall_thickness,
                self.partition_wall_thickness,
                self.slab_thickness,
            ]
            .iter()
            .all(|t| t.is_finite())
                && self.exterior_wall_thickness > COLLAR_PAD * 1.5
                && self.partition_wall_thickness > COLLAR_PAD * 1.5
                && self.slab_thickness > 0.02,
            "floorplan.thicknesses",
            "wall and slab thicknesses must be finite, positive and exceed reveal collar \
             clearance",
        )?;
        // Where two partitions meet at a reflex corner of the building, the
        // square between their halves is filled by the two exterior walls
        // overlapping there, which needs them at least half a partition thick.
        require(
            self.exterior_wall_thickness >= self.partition_wall_thickness * 0.5,
            "floorplan.thicknesses",
            "exterior walls must be at least half as thick as partitions",
        )?;

        let layouts = self.validate_storeys()?;

        let mut builder = Building::builder(&self.id).merged();
        for (slot, key) in &self.materials {
            builder = builder.material(slot, key);
        }

        for (s_idx, (storey, layout)) in self.storeys.iter().zip(&layouts).enumerate() {
            let s_path = format!("storeys[{}]", storey.id);
            let norm_rooms = &layout.rooms;

            let ceil_group_id = format!("{}_ceilings", storey.id);
            builder = builder
                .group(MergeGroup::new(&storey.id).storey(storey.index))
                .group(MergeGroup::new(&ceil_group_id).storey(storey.index + 1));

            let upper_cutouts: &[Cutout] = self
                .storeys
                .get(s_idx + 1)
                .map_or(&[], |next| next.cutouts.as_slice());

            // 1. The room boundaries as wall runs split at every junction,
            //    shared partitions paired, and every corner closed; validation
            //    did both.
            let walls = &layout.walls;

            // 2. Match doors and windows onto wall segments and record portals
            //    per room.
            let mut wall_openings: Vec<Vec<WallOpening>> = vec![Vec::new(); walls.len()];
            let mut room_portals: BTreeMap<String, Vec<String>> = BTreeMap::new();

            for door in &storey.doors {
                let d_path = format!("{s_path}.doors[{}]", door.id);
                require(
                    door.width.is_finite()
                        && door.width > 0.3
                        && door.at.iter().all(|v| v.is_finite()),
                    &d_path,
                    "door position must be finite and its width over 0.3 m",
                )?;
                let (w_idx, offset) = match_opening_to_wall(walls, door.at, door.width, &d_path)?;
                require(
                    door.height.is_finite()
                        && door.height > 0.2
                        && door.height + COLLAR_PAD + MIN_LINTEL <= storey.clear_height,
                    &d_path,
                    "door height must leave a lintel of at least 5 cm under the storey clear_height",
                )?;
                wall_openings[w_idx].push(WallOpening {
                    id: door.id.clone(),
                    centre: offset,
                    width: door.width,
                    bottom: 0.0,
                    height: door.height,
                    kind: OpeningKind::Door {
                        casing: door.casing,
                    },
                });
                let wall = &walls[w_idx];
                room_portals
                    .entry(norm_rooms[wall.room_front].id.clone())
                    .or_default()
                    .push(door.id.clone());
                if let Some(back_idx) = wall.room_back {
                    room_portals
                        .entry(norm_rooms[back_idx].id.clone())
                        .or_default()
                        .push(door.id.clone());
                }
            }

            for win in &storey.windows {
                let w_path = format!("{s_path}.windows[{}]", win.id);
                require(
                    win.width.is_finite()
                        && win.width > 0.15
                        && win.at.iter().all(|v| v.is_finite()),
                    &w_path,
                    "window position must be finite and its width over 0.15 m",
                )?;
                let (w_idx, offset) = match_opening_to_wall(walls, win.at, win.width, &w_path)?;
                require(
                    win.sill_height.is_finite()
                        && win.height.is_finite()
                        && win.sill_height >= COLLAR_PAD * 1.5
                        && win.height > 0.15
                        && win.sill_height + win.height + COLLAR_PAD + MIN_LINTEL
                            <= storey.clear_height,
                    &w_path,
                    "window sill and head must fit inside storey clear_height with a lintel \
                     of at least 5 cm",
                )?;
                wall_openings[w_idx].push(WallOpening {
                    id: win.id.clone(),
                    centre: offset,
                    width: win.width,
                    bottom: win.sill_height,
                    height: win.height,
                    kind: OpeningKind::Window {
                        glazing: win.glazing,
                    },
                });
                let wall = &walls[w_idx];
                room_portals
                    .entry(norm_rooms[wall.room_front].id.clone())
                    .or_default()
                    .push(win.id.clone());
                if let Some(back_idx) = wall.room_back {
                    room_portals
                        .entry(norm_rooms[back_idx].id.clone())
                        .or_default()
                        .push(win.id.clone());
                }
            }

            // 3. Emit wall parts & instances (shell + walkable colliders + millwork).
            for (w_idx, wall) in walls.iter().enumerate() {
                let mut ops = std::mem::take(&mut wall_openings[w_idx]);
                ops.sort_by(|a, b| a.centre.total_cmp(&b.centre));
                validate_non_overlapping_openings(&ops, walls::opening_range(wall), &s_path)?;

                let part_id = format!("{}:wall_{}_{w_idx}", self.id, storey.id);
                let inst_id = format!("wall_{}_{w_idx}", storey.id);
                let part =
                    self.build_wall_part(&part_id, wall, &ops, norm_rooms, storey.clear_height)?;
                let dir = (wall.b - wall.a) / wall.length;
                let u_x = DVec3::new(dir.x, 0.0, dir.y);
                let u_z = DVec3::new(-dir.y, 0.0, dir.x);
                let rot = DQuat::from_mat3(&DMat3::from_cols(u_x, DVec3::Y, u_z));
                let pose = Pose::at([wall.a.x, storey.elevation, wall.a.y]).rotated(rot);

                builder = builder.part(part).instance(
                    Instance::new(inst_id, part_id)
                        .placed(pose)
                        .group(&storey.id),
                );
            }

            // 4. Emit per-room floor slabs (with cutout holes & walkable split
            //    collision), ceiling panels, swept baseboards, swept cornices,
            //    and `ashlar::Room` volumes.
            for (r_idx, room) in norm_rooms.iter().enumerate() {
                let floor_part_id = format!("{}:floor_{}_{}", self.id, storey.id, room.id);
                let floor_inst_id = format!("floor_{}_{}", storey.id, room.id);
                let (floor_part, ceil_part) = self.build_room_floor_and_trim_part(
                    &floor_part_id,
                    r_idx,
                    room,
                    layout.interiors[r_idx],
                    storey,
                    walls,
                    upper_cutouts,
                )?;
                let ceil_part_id = ceil_part.id.clone();
                let ceil_inst_id = format!("ceil_{}_{}", storey.id, room.id);
                builder = builder
                    .part(floor_part)
                    .instance(
                        Instance::new(floor_inst_id, floor_part_id)
                            .placed(Pose::at([0.0, storey.elevation, 0.0]))
                            .group(&storey.id),
                    )
                    .part(ceil_part)
                    .instance(
                        Instance::new(ceil_inst_id, ceil_part_id)
                            .placed(Pose::at([0.0, storey.elevation, 0.0]))
                            .group(&ceil_group_id),
                    );

                let (min_pt, max_pt) = polygon_bounds(&room.polygon);
                let mut room_vol = Room::new(
                    &room.id,
                    [
                        max_pt.x - min_pt.x,
                        storey.clear_height,
                        max_pt.y - min_pt.y,
                    ],
                )
                .placed(Pose::at([min_pt.x, storey.elevation, min_pt.y]))
                .group(&storey.id);
                if layout.interiors[r_idx].is_none() {
                    // Not a rectangle: the room is the prism of its plan.
                    room_vol = room_vol.with_outline(
                        room.polygon
                            .iter()
                            .map(|&[x, z]| [x - min_pt.x, z - min_pt.y]),
                    );
                }
                if let Some(portals) = room_portals.get(&room.id) {
                    for pid in portals {
                        room_vol = room_vol.portal(pid);
                    }
                }
                builder = builder.room(room_vol);
            }

            // Exterior perimeter slab apron under exterior walls so exterior
            // walls sit on solid masonry rather than overhanging air.
            if let Some(apron_part) = self.build_exterior_slab_apron(&storey.id, walls)? {
                let apron_id = apron_part.id.clone();
                builder = builder.part(apron_part).instance(
                    Instance::new(format!("slab_apron_{}", storey.id), apron_id)
                        .placed(Pose::at([0.0, storey.elevation, 0.0]))
                        .group(&storey.id),
                );
            }
        }

        Ok(builder)
    }

    /// Compile and validate the complete [`Building`].
    ///
    /// # Errors
    ///
    /// Propagates any [`ValidationError`] from [`Self::into_builder`] or
    /// [`BuildingBuilder::build`].
    pub fn build(self) -> Result<Building, ValidationError> {
        self.into_builder()?.build()
    }

    /// Check every storey's rooms and cutouts and normalise the rooms to
    /// counter-clockwise rectangles, so for every directed edge `a -> b`
    /// local `+Z` points into the room.
    fn validate_storeys(&self) -> Result<Vec<StoreyLayout>, ValidationError> {
        let mut global_rooms = BTreeSet::new();
        let mut layouts: Vec<StoreyLayout> = Vec::with_capacity(self.storeys.len());
        for (s_idx, storey) in self.storeys.iter().enumerate() {
            let s_path = format!("storeys[{}]", storey.id);
            require(
                storey.clear_height.is_finite() && storey.clear_height > 0.5,
                &format!("{s_path}.clear_height"),
                "storey clear_height must be finite and exceed 0.5 m",
            )?;
            require(
                storey.elevation.is_finite(),
                &format!("{s_path}.elevation"),
                "storey elevation must be finite",
            )?;
            if let Some(below) = s_idx.checked_sub(1).map(|i| &self.storeys[i]) {
                // The slab hangs under the finished floor and the ceiling
                // below it, so it must clear that storey's clear height.
                require(
                    storey.elevation - self.slab_thickness
                        >= below.elevation + below.clear_height - 1e-6,
                    &format!("{s_path}.elevation"),
                    &format!(
                        "storey slab would cut into storey {:?}: its floor must be at least \
                         {:.3} m",
                        below.id,
                        below.elevation + below.clear_height + self.slab_thickness
                    ),
                )?;
            }
            require(
                !storey.rooms.is_empty(),
                &format!("{s_path}.rooms"),
                "storey requires at least one room",
            )?;

            let mut rooms = Vec::with_capacity(storey.rooms.len());
            for room in &storey.rooms {
                let r_path = format!("{s_path}.rooms[{}]", room.id);
                require(
                    global_rooms.insert(room.id.clone()),
                    &r_path,
                    &format!("duplicate room id {:?}", room.id),
                )?;
                rooms.push(normalized_room(room, &r_path)?);
            }
            let (rooms, is_rect): (Vec<RoomSpec>, Vec<bool>) = rooms.into_iter().unzip();
            let rects: Vec<[f64; 4]> = rooms.iter().map(|room| rect_of(&room.polygon)).collect();
            refuse_overlapping_rooms(&rooms, &rects, &is_rect, &s_path)?;

            let mut walls = decompose_walls(&rooms, &s_path)?;
            walls::shape_walls(
                &mut walls,
                &rooms,
                self.exterior_wall_thickness,
                self.partition_wall_thickness,
                &s_path,
            )?;
            let interiors: Vec<Option<[f64; 4]>> = (0..rooms.len())
                .map(|r| {
                    is_rect[r].then(|| {
                        interior_rect(r, rects[r], &walls, self.partition_wall_thickness * 0.5)
                    })
                })
                .collect();
            for (c_idx, cutout) in storey.cutouts.iter().enumerate() {
                let c_path = format!("{s_path}.cutouts[{}]", cutout.id);
                let c = cutout.extent();
                require(
                    c.iter().all(|v| v.is_finite())
                        && cutout.size_xz[0] > 0.05
                        && cutout.size_xz[1] > 0.05,
                    &c_path,
                    "cutout must be finite and over 5 cm on each side",
                )?;
                let homes = rooms_under(&rooms, &rects, &is_rect, cutout);
                let clear = |inside: [f64; 4]| {
                    rect_contains(
                        [
                            inside[0] + CUTOUT_CLEARANCE,
                            inside[1] + CUTOUT_CLEARANCE,
                            inside[2] - CUTOUT_CLEARANCE,
                            inside[3] - CUTOUT_CLEARANCE,
                        ],
                        c,
                    )
                };
                if let [home] = homes[..] {
                    require(
                        is_rect[home],
                        &c_path,
                        &format!(
                            "cutout lies in room {:?}, which is not an axis-aligned rectangle; \
                             a cutout needs a rectangular room",
                            rooms[home].id
                        ),
                    )?;
                }
                require(
                    homes.len() == 1 && interiors[homes[0]].is_some_and(clear),
                    &c_path,
                    "cutout must lie inside one room, at least 1 cm clear of its wall faces",
                )?;
                if let Some(other) = storey.cutouts[..c_idx]
                    .iter()
                    .find(|o| rects_overlap(o.extent(), c))
                {
                    return Err(ValidationError {
                        path: c_path,
                        reason: format!("cutout overlaps cutout {:?}", other.id),
                    });
                }
                if let Some(below) = s_idx.checked_sub(1).map(|i| &layouts[i]) {
                    // The hole pierces the ceiling of whichever room is
                    // under it, which must take it whole.
                    let is_rect: Vec<bool> = below.interiors.iter().map(Option::is_some).collect();
                    for r in rooms_under(&below.rooms, &below.rects, &is_rect, cutout) {
                        let Some(interior) = below.interiors[r] else {
                            return Err(ValidationError {
                                path: c_path,
                                reason: format!(
                                    "cutout is over room {:?} on the storey below, which is not \
                                     an axis-aligned rectangle; its ceiling cannot take a hole",
                                    below.rooms[r].id
                                ),
                            });
                        };
                        require(
                            clear(interior),
                            &c_path,
                            &format!(
                                "cutout crosses a wall of room {:?} on the storey below",
                                below.rooms[r].id
                            ),
                        )?;
                    }
                }
            }
            layouts.push(StoreyLayout {
                rooms,
                rects,
                interiors,
                walls,
            });
        }
        Ok(layouts)
    }

    fn build_wall_part(
        &self,
        part_id: &str,
        wall: &WallSeg,
        ops: &[WallOpening],
        rooms: &[RoomSpec],
        height: f64,
    ) -> Result<Part, ValidationError> {
        let front_room = &rooms[wall.room_front];
        let is_exterior = wall.room_back.is_none();
        let (z0, thickness, back_slot, back_zone) = if let Some(back_idx) = wall.room_back {
            let back_room = &rooms[back_idx];
            (
                -self.partition_wall_thickness * 0.5,
                self.partition_wall_thickness,
                back_room.wall_slot.clone(),
                ZoneId::Room(back_room.id.clone()),
            )
        } else {
            (
                -self.exterior_wall_thickness,
                self.exterior_wall_thickness,
                self.exterior_slot.clone(),
                ZoneId::Exterior,
            )
        };

        let mut face_slots = FaceSlots::new()
            .front(&front_room.wall_slot)
            .face_zone(CardinalFace::Front, ZoneId::Room(front_room.id.clone()))
            .back(&back_slot)
            .face_zone(CardinalFace::Back, back_zone.clone());

        let base_slot = if is_exterior {
            self.exterior_slot.clone()
        } else {
            // Partition end caps / top / bottom belong inside the interior envelope.
            face_slots = face_slots
                .left(&front_room.wall_slot)
                .face_zone(CardinalFace::Left, ZoneId::Room(front_room.id.clone()))
                .right(&front_room.wall_slot)
                .face_zone(CardinalFace::Right, ZoneId::Room(front_room.id.clone()))
                .top(&front_room.wall_slot)
                .face_zone(CardinalFace::Top, ZoneId::Room(front_room.id.clone()))
                .bottom(&front_room.wall_slot)
                .face_zone(CardinalFace::Bottom, ZoneId::Room(front_room.id.clone()));
            front_room.wall_slot.clone()
        };

        let ends = WallEnds::of(wall);

        let mut p = Part::builder(part_id);
        let wall_box = |xa: f64, xb: f64, ya: f64, yb: f64| {
            Geometry::cuboid([xb - xa, yb - ya, thickness]).placed(Pose::at([xa, ya, z0]))
        };
        // A piece from `from` to `to`, each `[x on the room face, x on the far
        // face]`: a box where both ends are square, which is every piece of a
        // rectangular plan, and the hull of its plan's corners where a mitre
        // slants an end. A hull keeps its corners exactly where they are given,
        // so the piece fuses with the boxes beside it; an extrusion goes
        // through the kernel's cross-sections, which move a corner by a
        // nanometre and leave the two faces apart.
        let piece = |from: [f64; 2], to: [f64; 2], ya: f64, yb: f64| {
            if walls::square(from, to) {
                return (wall_box(from[0], to[0], ya, yb), Collision::Bounds);
            }
            let plan = walls::piece_plan(from, to, z0 + thickness, z0)
                .expect("validation keeps every wall piece longer than its mitres");
            (walls::prism(&plan, ya, yb), Collision::Hull)
        };

        if ops.is_empty() {
            let (shell, collision) = piece(ends.start, ends.end, 0.0, height);
            p = p.element(
                Element::new("shell", shell, &base_slot)
                    .face_slots(face_slots)
                    .uv(UvMode::Box)
                    .collision(collision)
                    .with_far(is_exterior),
            );
            return p.build();
        }

        // Slice wall into non-overlapping solid piers (`Collision::Bounds`)
        // plus opening collars (`Collision::None`) carrying `portal` cutters.
        // Every piece of an exterior wall is far: a pier between two windows
        // is narrower than a coarse level's feature size, and dropping it
        // would open the wall. A collar's opening still closes at the level
        // its pane goes at.
        let mut cursor = ends.start;
        for (idx, op) in ops.iter().enumerate() {
            let c_lo = op.centre - op.width * 0.5 - COLLAR_PAD;
            let c_hi = op.centre + op.width * 0.5 + COLLAR_PAD;
            if c_lo - cursor[0].min(cursor[1]) > 1e-4 {
                let (pier, collision) = piece(cursor, [c_lo; 2], 0.0, height);
                p = p.element(
                    Element::new(format!("pier_{idx}"), pier, &base_slot)
                        .face_slots(face_slots.clone())
                        .uv(UvMode::Box)
                        .collision(collision)
                        .with_far(is_exterior),
                );
            }

            let head_hi = op.bottom + op.height + COLLAR_PAD;
            if height - head_hi > 1e-4 {
                p = p.element(
                    Element::new(
                        format!("lintel_{idx}"),
                        wall_box(c_lo, c_hi, head_hi, height),
                        &base_slot,
                    )
                    .face_slots(face_slots.clone())
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds)
                    .with_far(is_exterior),
                );
            }

            let (collar_y0, cutter_y0, cutter_h) = if op.bottom > COLLAR_PAD {
                let sill_lo = op.bottom - COLLAR_PAD;
                if sill_lo > 1e-4 {
                    p = p.element(
                        Element::new(
                            format!("sill_wall_{idx}"),
                            wall_box(c_lo, c_hi, 0.0, sill_lo),
                            &base_slot,
                        )
                        .face_slots(face_slots.clone())
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds)
                        .with_far(is_exterior),
                    );
                }
                (sill_lo, op.bottom, op.height)
            } else {
                (0.0, -CUT_MARGIN, op.height + CUT_MARGIN)
            };

            let cutter = Geometry::cuboid([op.width, cutter_h, thickness + 2.0 * CUT_MARGIN])
                .placed(Pose::at([
                    op.centre - op.width * 0.5,
                    cutter_y0,
                    z0 - CUT_MARGIN,
                ]))
                .portal(&op.id)
                .cut_material(&self.reveal_slot);
            // The size the level-of-detail rule judges the opening by. The
            // pane and frame are judged by it too, so they go at exactly the
            // level the opening closes at.
            let opening_size = crate::lod::judged_size(&cutter).unwrap_or(0.0);

            let collar = wall_box(c_lo, c_hi, collar_y0, head_hi).subtract(cutter);
            p = p.element(
                Element::new(format!("collar_{idx}"), collar, &base_slot)
                    .face_slots(face_slots.clone())
                    .cut_material(&self.reveal_slot)
                    .uv(UvMode::Box)
                    .with_far(is_exterior),
            );

            // An exterior opening nothing fills is a hole onto the interior,
            // and a coarser level drops the interior. A shut leaf mid-wall
            // stands in from the first level past level zero until the
            // opening itself closes: in the trim for a door, in the reveal
            // for a bare window.
            let filled = matches!(op.kind, OpeningKind::Window { glazing: true });
            if is_exterior && !filled {
                let slot = match op.kind {
                    OpeningKind::Door { .. } => &self.trim_slot,
                    OpeningKind::Window { .. } => &self.reveal_slot,
                };
                p = p.element(
                    Element::new(
                        format!("shut_{idx}"),
                        Geometry::cuboid([op.width, op.height, SHUT]).placed(Pose::at([
                            op.centre - op.width * 0.5,
                            op.bottom,
                            z0 + (thickness - SHUT) * 0.5,
                        ])),
                        slot,
                    )
                    .uv(UvMode::Box)
                    .stand_in(StandIn::from_size(0.0))
                    .lod_size(opening_size),
                );
            }

            // Swept architectural millwork for doors and windows.
            match op.kind {
                OpeningKind::Door { casing } if casing => {
                    let x0 = op.centre - op.width * 0.5;
                    let x1 = op.centre + op.width * 0.5;
                    let yh = op.height;
                    // Front (+Z) casing inside `front_room`: an open sweep up
                    // one jamb, across the head and down the other.
                    let front_z = z0 + thickness;
                    let front_path = [
                        [x0 - 0.035, 0.0, front_z + 0.01],
                        [x0 - 0.035, yh + 0.035, front_z + 0.01],
                        [x1 + 0.035, yh + 0.035, front_z + 0.01],
                        [x1 + 0.035, 0.0, front_z + 0.01],
                    ];
                    let casing_section = [
                        [-0.035, -0.01],
                        [0.035, -0.01],
                        [0.030, 0.012],
                        [-0.035, 0.012],
                    ];
                    p = p.element(
                        Element::new(
                            format!("door_casing_front_{idx}"),
                            Geometry::sweep(casing_section, front_path),
                            &self.trim_slot,
                        )
                        .zone(ZoneId::Room(front_room.id.clone()))
                        .standalone(),
                    );

                    // Back (-Z) casing (either exterior or `back_room`). The
                    // path runs the other way round, which turns the section's
                    // first axis about; its second keeps its sense, so the
                    // section is turned half a turn as well. Otherwise the
                    // casing would sink 2 mm into the wall, its flat edge on
                    // the plane of the reveal.
                    let back_path = [
                        [x1 + 0.035, 0.0, z0 - 0.01],
                        [x1 + 0.035, yh + 0.035, z0 - 0.01],
                        [x0 - 0.035, yh + 0.035, z0 - 0.01],
                        [x0 - 0.035, 0.0, z0 - 0.01],
                    ];
                    let back_section = casing_section.map(|[u, v]| [-u, -v]);
                    p = p.element(
                        Element::new(
                            format!("door_casing_back_{idx}"),
                            Geometry::sweep(back_section, back_path),
                            &self.trim_slot,
                        )
                        .zone(back_zone.clone())
                        .standalone(),
                    );
                }
                OpeningKind::Window { glazing } if glazing => {
                    let x0 = op.centre - op.width * 0.5;
                    let x1 = op.centre + op.width * 0.5;
                    let y0 = op.bottom;
                    let y1 = op.bottom + op.height;
                    let z_mid = z0 + thickness * 0.5;

                    // Closed mitered window frame centred in the wall reveal.
                    let frame_ring = [
                        [x0 + 0.02, y0 + 0.02, z_mid],
                        [x1 - 0.02, y0 + 0.02, z_mid],
                        [x1 - 0.02, y1 - 0.02, z_mid],
                        [x0 + 0.02, y1 - 0.02, z_mid],
                    ];
                    let frame_section = [
                        [-0.025, -0.035],
                        [0.025, -0.035],
                        [0.025, 0.035],
                        [-0.025, 0.035],
                    ];
                    p = p.element(
                        Element::new(
                            format!("win_frame_{idx}"),
                            Geometry::sweep_closed(frame_section, frame_ring),
                            &self.trim_slot,
                        )
                        .zone(back_zone.clone())
                        .standalone()
                        .lod_size(opening_size),
                    );

                    // Projecting sill on outward (-Z) face & interior stool on (+Z) face.
                    let sill_depth = thickness + 0.09;
                    p = p.element(
                        Element::new(
                            format!("win_sill_{idx}"),
                            Geometry::chamfered_cuboid([op.width + 0.12, 0.045, sill_depth], 0.008)
                                .placed(Pose::at([x0 - 0.06, y0 - 0.025, z0 - 0.06])),
                            &self.sill_slot,
                        )
                        .zone(back_zone.clone())
                        .uv(UvMode::Box)
                        .standalone(),
                    );

                    // Standalone glazing pane (kept out of solid union & BVH AO).
                    p = p.element(
                        Element::new(
                            format!("win_glass_{idx}"),
                            Geometry::cuboid([op.width - 0.04, op.height - 0.04, 0.016])
                                .placed(Pose::at([x0 + 0.02, y0 + 0.02, z_mid - 0.008])),
                            &self.glass_slot,
                        )
                        .zone(back_zone.clone())
                        .uv(UvMode::Box)
                        .collision(Collision::Bounds)
                        .standalone()
                        .lod_size(opening_size),
                    );
                }
                _ => {}
            }

            cursor = [c_hi; 2];
        }

        if ends.end[0].max(ends.end[1]) - cursor[0] > 1e-4 {
            let (pier, collision) = piece(cursor, ends.end, 0.0, height);
            p = p.element(
                Element::new("pier_end", pier, &base_slot)
                    .face_slots(face_slots)
                    .uv(UvMode::Box)
                    .collision(collision)
                    .with_far(is_exterior),
            );
        }

        p.build()
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one room's slab, ceiling and trim need its storey, walls and the cutouts above"
    )]
    fn build_room_floor_and_trim_part(
        &self,
        part_id: &str,
        r_idx: usize,
        room: &RoomSpec,
        interior: Option<[f64; 4]>,
        storey: &StoreyPlan,
        walls: &[WallSeg],
        upper_cutouts: &[Cutout],
    ) -> Result<(Part, Part), ValidationError> {
        let mut p = Part::builder(part_id);
        let room_rect = rect_of(&room.polygon);
        // Validation lets a cutout into a rectangular room only, and a room
        // that is not one may still share a bounding box with a cutout.
        let pierced = |cutouts: &[Cutout]| {
            if interior.is_some() {
                cutouts_in_rect(room_rect, cutouts)
            } else {
                Vec::new()
            }
        };
        let floor_cutouts = pierced(&storey.cutouts);
        let floor_holes: Vec<Vec<[f64; 2]>> = floor_cutouts.iter().map(Cutout::polygon).collect();
        let floor_geom = if floor_holes.is_empty() {
            Geometry::extrude(room.polygon.clone(), self.slab_thickness)
        } else {
            Geometry::extrude_with_holes(room.polygon.clone(), floor_holes, self.slab_thickness)
        }
        .placed(Pose::at([0.0, -self.slab_thickness, 0.0]));

        let slab_faces = FaceSlots::new()
            .top(&room.floor_slot)
            .face_zone(CardinalFace::Top, ZoneId::Room(room.id.clone()));

        let plan = ring_of(&room.polygon);
        if interior.is_none() && walls::is_convex(&plan) {
            p = p.element(
                Element::new("floor_slab", floor_geom, &self.slab_slot)
                    .face_slots(slab_faces)
                    .uv(UvMode::Box)
                    .collision(Collision::Hull),
            );
        } else if interior.is_none() {
            // A hull would fill the notch of a room that is not convex, so it
            // collides as convex prisms, a centimetre under the floor as the
            // strips round a cutout are.
            p = p.element(
                Element::new("floor_slab", floor_geom, &self.slab_slot)
                    .face_slots(slab_faces)
                    .uv(UvMode::Box),
            );
            for (s_i, piece) in walls::convex_pieces(&plan).into_iter().enumerate() {
                p = p.element(
                    Element::new(
                        format!("floor_col_{s_i}"),
                        walls::prism(
                            &piece.iter().map(DVec2::to_array).collect::<Vec<_>>(),
                            -self.slab_thickness,
                            -0.01,
                        ),
                        &self.slab_slot,
                    )
                    .uv(UvMode::Box)
                    .collision(Collision::Hull),
                );
            }
        } else if floor_cutouts.is_empty() {
            p = p.element(
                Element::new("floor_slab", floor_geom, &self.slab_slot)
                    .face_slots(slab_faces)
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
            );
        } else {
            // A pierced slab's bounds would close the hole, so its collision
            // is the room's rectangle less this room's own cutouts, as strips.
            p = p.element(
                Element::new("floor_slab", floor_geom, &self.slab_slot)
                    .face_slots(slab_faces)
                    .uv(UvMode::Box),
            );
            let strips = subtract_cutouts_from_rect(room_rect, &floor_cutouts);
            for (s_i, [x0, z0, x1, z1]) in strips.into_iter().enumerate() {
                p = p.element(
                    Element::new(
                        format!("floor_col_{s_i}"),
                        Geometry::cuboid([x1 - x0, self.slab_thickness - 0.01, z1 - z0])
                            .placed(Pose::at([x0, -self.slab_thickness, z0])),
                        &self.slab_slot,
                    )
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                );
            }
        }

        // Ceiling plasterboard hung at the top of the room, pierced by any
        // upper-storey stairwell cutouts that open into this room. Emitted as a
        // separate part assigned to `storey + 1` so top-down cutaway slicing
        // (`max_storey = s`) lifts the lid off storey `s` cleanly while keeping
        // ceilings `Side::Interior` + `ZoneId::Room` during first-person play.
        //
        // The panel fills the room to the faces of its walls, not to the room
        // line: half of a partition stands inside the line, and a panel over
        // it would put its top on the plane of the partition's.
        let faces = walls::face_edges(r_idx, room, walls, self.partition_wall_thickness * 0.5);
        let face_ring: Vec<DVec2> = faces.iter().map(|edge| edge.a).collect();
        let ceiling_cutouts = pierced(upper_cutouts);
        let ceiling_holes: Vec<Vec<[f64; 2]>> =
            ceiling_cutouts.iter().map(Cutout::polygon).collect();
        let face_plan: Vec<[f64; 2]> = face_ring.iter().map(DVec2::to_array).collect();
        let ceiling_geom = if ceiling_holes.is_empty() {
            Geometry::extrude(face_plan, CEILING_THICKNESS)
        } else {
            Geometry::extrude_with_holes(face_plan, ceiling_holes, CEILING_THICKNESS)
        }
        .placed(Pose::at([
            0.0,
            storey.clear_height - CEILING_THICKNESS,
            0.0,
        ]));

        let mut ceil_builder = Part::builder(format!("{part_id}-ceiling")).element(
            Element::new("ceiling", ceiling_geom, &room.ceiling_slot)
                .in_room(&room.id)
                .uv(UvMode::Box)
                .standalone(),
        );

        // Swept ceiling cornice round the faces of the room's walls, lifted
        // with the ceiling. A well in the ceiling that comes within the
        // cornice's reach of a wall would leave it hanging over the hole, so
        // that room goes without.
        let reach = CORNICE_DEPTH + CUTOUT_CLEARANCE;
        let cornice_clear = ceiling_cutouts.iter().all(|c| {
            interior.is_some_and(|interior| {
                rect_contains(
                    [
                        interior[0] + reach,
                        interior[1] + reach,
                        interior[2] - reach,
                        interior[3] - reach,
                    ],
                    c.extent(),
                )
            })
        });
        // A closed sweep cannot turn a corner much sharper than this.
        let cornice_turns = (0..face_ring.len())
            .all(|k| walls::interior_angle(&face_ring, k).to_degrees() >= MIN_CORNICE_CORNER);
        if room.cornice && cornice_clear && cornice_turns {
            let y_top = storey.clear_height - CEILING_THICKNESS;
            let cornice_ring: Vec<[f64; 3]> = face_ring.iter().map(|v| [v.x, y_top, v.y]).collect();
            let cornice_profile = [
                [0.0, 0.0],
                [0.0, -0.065],
                [0.020, -0.065],
                [0.042, -0.032],
                [CORNICE_DEPTH, 0.0],
            ];
            ceil_builder = ceil_builder.element(
                Element::new(
                    "cornice",
                    Geometry::sweep_closed(cornice_profile, cornice_ring),
                    &self.trim_slot,
                )
                .in_room(&room.id)
                .standalone(),
            );
        }
        let ceil_part = ceil_builder.build()?;

        // Swept baseboard skirtings along each wall face of this room, neatly
        // interrupted at doorways. Each stops short of the faces at its ends,
        // far enough at a sharp corner that it never reaches its neighbour.
        if room.baseboard {
            let baseboard_profile = [
                [0.0, 0.0],
                [0.016, 0.0],
                [0.016, 0.072],
                [0.009, 0.095],
                [0.0, 0.095],
            ];
            let trim = |k: usize| {
                let angle = walls::interior_angle(&face_ring, k);
                if angle < std::f64::consts::PI - 1e-9 {
                    (0.016 / (angle * 0.5).tan() + 0.004).max(0.02)
                } else {
                    0.02
                }
            };
            let mut run_idx = 0usize;
            for (
                k,
                &FaceEdge {
                    a: p0,
                    b: p1,
                    offset,
                },
            ) in faces.iter().enumerate()
            {
                let Some(offset) = offset else {
                    continue;
                };
                let dir = (p1 - p0).normalize();
                let inward = DVec2::new(-dir.y, dir.x);
                let (trim_a, trim_b) = (trim(k), trim((k + 1) % faces.len()));
                let base_a = p0 + dir * trim_a;
                let len = (p1 - p0).length() - trim_a - trim_b;
                if len <= 0.12 {
                    continue;
                }

                // Collect door intervals along `p0 -> p1`. A door stands on
                // the room line, `offset` behind this face.
                let mut blocked: Vec<[f64; 2]> = storey
                    .doors
                    .iter()
                    .filter_map(|d| {
                        let rel = DVec2::from_array(d.at) - p0;
                        let perp = (rel.dot(inward) + offset).abs();
                        let t = rel.dot(dir);
                        if perp < 0.05 && t > 0.0 && t < (p1 - p0).length() {
                            let half = d.width * 0.5 + 0.07;
                            Some([(t - half - trim_a).max(0.0), (t + half - trim_a).min(len)])
                        } else {
                            None
                        }
                    })
                    .collect();
                blocked.sort_by(|a, b| a[0].total_cmp(&b[0]));

                let mut cur = 0.0;
                for [b0, b1] in blocked {
                    if b0 - cur > 0.08 {
                        let s0 = base_a + dir * cur;
                        let s1 = base_a + dir * b0;
                        p = p.element(
                            Element::new(
                                format!("baseboard_{run_idx}"),
                                Geometry::sweep(
                                    baseboard_profile,
                                    [[s0.x, 0.0, s0.y], [s1.x, 0.0, s1.y]],
                                ),
                                &self.trim_slot,
                            )
                            .in_room(&room.id)
                            .standalone(),
                        );
                        run_idx += 1;
                    }
                    cur = cur.max(b1);
                }
                if len - cur > 0.08 {
                    let s0 = base_a + dir * cur;
                    let s1 = base_a + dir * len;
                    p = p.element(
                        Element::new(
                            format!("baseboard_{run_idx}"),
                            Geometry::sweep(
                                baseboard_profile,
                                [[s0.x, 0.0, s0.y], [s1.x, 0.0, s1.y]],
                            ),
                            &self.trim_slot,
                        )
                        .in_room(&room.id)
                        .standalone(),
                    );
                    run_idx += 1;
                }
            }
        }

        Ok((p.build()?, ceil_part))
    }

    fn build_exterior_slab_apron(
        &self,
        storey_id: &str,
        walls: &[WallSeg],
    ) -> Result<Option<Part>, ValidationError> {
        let ext_walls: Vec<&WallSeg> = walls.iter().filter(|w| w.room_back.is_none()).collect();
        if ext_walls.is_empty() {
            return Ok(None);
        }
        let mut p = Part::builder(format!("{}:slab_apron_{storey_id}", self.id));
        for (idx, wall) in ext_walls.iter().enumerate() {
            let dir = (wall.b - wall.a) / wall.length;
            let u_x = DVec3::new(dir.x, 0.0, dir.y);
            let u_z = DVec3::new(-dir.y, 0.0, dir.x);
            let rot = DQuat::from_mat3(&DMat3::from_cols(u_x, DVec3::Y, u_z));
            let ends = WallEnds::of(wall);
            let pose = Pose::at([wall.a.x, -self.slab_thickness, wall.a.y]).rotated(rot);
            let (geom, collision) = if walls::square(ends.start, ends.end) {
                let (x0, x1) = (ends.start[0], ends.end[0]);
                (
                    Geometry::cuboid([x1 - x0, self.slab_thickness, self.exterior_wall_thickness])
                        .placed(pose.compose(Pose::at([x0, 0.0, -self.exterior_wall_thickness]))),
                    Collision::Bounds,
                )
            } else {
                // Mitred as the wall above it is.
                let plan =
                    walls::piece_plan(ends.start, ends.end, 0.0, -self.exterior_wall_thickness)
                        .expect("validation keeps every wall longer than its mitres");
                (
                    walls::prism(&plan, 0.0, self.slab_thickness).placed(pose),
                    Collision::Hull,
                )
            };
            // Far: the apron is slab-high, thinner than a coarse level's
            // feature size, and without it the facade opens along the floor.
            p = p.element(
                Element::new(format!("apron_{idx}"), geom, &self.slab_slot)
                    .uv(UvMode::Box)
                    .collision(collision)
                    .far(),
            );
        }
        Ok(Some(p.build()?))
    }
}

/// One storey's rooms once validated.
struct StoreyLayout {
    /// Rooms with their polygons wound counter-clockwise.
    rooms: Vec<RoomSpec>,
    /// `[x0, z0, x1, z1]` of each room's bounds.
    rects: Vec<[f64; 4]>,
    /// For a room that is an axis-aligned rectangle, the part of it inside
    /// its wall faces (see [`interior_rect`]); `None` for any other room.
    interiors: Vec<Option<[f64; 4]>>,
    /// The storey's wall runs with their corners closed.
    walls: Vec<WallSeg>,
}

/// The part of rectangular room `r` inside its wall faces. Exterior walls
/// stand outside the room line, so a side that is all exterior keeps it; a
/// partition is centred on the line, so a side that is a partition anywhere
/// is moved in by half a partition along its whole length.
fn interior_rect(r: usize, rect: [f64; 4], walls: &[WallSeg], half_partition: f64) -> [f64; 4] {
    let [x0, z0, x1, z1] = rect;
    let shared = |along_x: bool, at: f64| {
        walls.iter().any(|w| {
            (w.room_front == r || w.room_back == Some(r))
                && w.room_back.is_some()
                && if along_x {
                    (w.a.y - at).abs() < 1e-6 && (w.b.y - at).abs() < 1e-6
                } else {
                    (w.a.x - at).abs() < 1e-6 && (w.b.x - at).abs() < 1e-6
                }
        })
    };
    let inset = |is_shared: bool| if is_shared { half_partition } else { 0.0 };
    [
        x0 + inset(shared(false, x0)),
        z0 + inset(shared(true, z0)),
        x1 - inset(shared(false, x1)),
        z1 - inset(shared(true, z1)),
    ]
}

#[derive(Clone, Debug)]
struct WallSeg {
    a: DVec2,
    b: DVec2,
    length: f64,
    room_front: usize,
    room_back: Option<usize>,
    /// How far a square start reaches back past `a`.
    extend_start: f64,
    /// How far a square end reaches on past `b`.
    extend_end: f64,
    /// For a mitred exterior start, where the far face starts along the wall
    /// (negative at a convex corner); the room face starts at 0.
    mitre_start: Option<f64>,
    /// For a mitred exterior end, where the far face ends along the wall; the
    /// room face ends at the wall's length.
    mitre_end: Option<f64>,
}

/// One run of wall as a plan decomposes it: split at every room vertex on it, and paired where two rooms share it.
#[derive(Clone, Debug, PartialEq)]
pub struct WallRun {
    /// Where the run starts.
    pub a: [f64; 2],
    /// Where the run ends.
    pub b: [f64; 2],
    /// The room on the left of `a -> b`.
    pub front: String,
    /// The room on the right, or `None` for an exterior wall.
    pub back: Option<String>,
}

/// The wall runs of one storey's rooms, in the order `Floorplan` builds them. An opening fits a run when its centre
/// lies on it and `width / 2 + 0.04` (the reveal collar) stays inside it, past any mitre overhang at its ends.
///
/// The angle rules of the module documentation are not checked here; [`Floorplan::into_builder`] checks them.
///
/// # Errors
///
/// What room validation refuses (path `rooms[{id}]`).
pub fn wall_runs(rooms: &[RoomSpec]) -> Result<Vec<WallRun>, ValidationError> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::with_capacity(rooms.len());
    for room in rooms {
        let path = format!("rooms[{}]", room.id);
        require(
            seen.insert(room.id.as_str()),
            &path,
            &format!("duplicate room id {:?}", room.id),
        )?;
        normalized.push(normalized_room(room, &path)?);
    }
    let (rooms, is_rect): (Vec<RoomSpec>, Vec<bool>) = normalized.into_iter().unzip();
    let rects: Vec<[f64; 4]> = rooms.iter().map(|room| rect_of(&room.polygon)).collect();
    refuse_overlapping_rooms(&rooms, &rects, &is_rect, "")?;
    let walls = decompose_walls(&rooms, "rooms")?;
    Ok(walls
        .into_iter()
        .map(|w| WallRun {
            a: w.a.to_array(),
            b: w.b.to_array(),
            front: rooms[w.room_front].id.clone(),
            back: w.room_back.map(|r| rooms[r].id.clone()),
        })
        .collect())
}

/// `room` with its polygon cleaned and wound counter-clockwise, and whether
/// it is an axis-aligned rectangle. A rectangle given as four corners keeps
/// its corners in the order given, reversed if it was clockwise, so a
/// rectangular plan builds exactly what it always did.
fn normalized_room(room: &RoomSpec, path: &str) -> Result<(RoomSpec, bool), ValidationError> {
    let mut spec = room.clone();
    let ring = if let Some(corners) = axis_aligned_rect(&room.polygon) {
        spec.polygon = corners;
        ring_of(&spec.polygon)
    } else {
        require(
            room.polygon.iter().flatten().all(|v| v.is_finite()),
            path,
            "room polygon must be finite",
        )?;
        clean_ring(&ring_of(&room.polygon), 1e-6)
    };
    require(
        ring.len() >= 3 && ring_is_simple(&ring),
        path,
        "room polygon must be a simple polygon with some area once its repeated and \
         collinear points are dropped",
    )?;
    let area = ring_area(&ring);
    require(
        area > MIN_ROOM_AREA,
        path,
        &format!("room floor of {area:.3} m² is not over {MIN_ROOM_AREA} m²"),
    )?;
    for (k, v) in ring.iter().enumerate() {
        let next = ring[(k + 1) % ring.len()];
        let side = v.distance(next);
        require(
            side >= MIN_ROOM_EDGE,
            path,
            &format!(
                "room side from [{:.3}, {:.3}] is {side:.3} m, under {MIN_ROOM_EDGE} m",
                v.x, v.y
            ),
        )?;
    }
    if axis_aligned_rect(&room.polygon).is_some() {
        return Ok((spec, true));
    }
    spec.polygon = ring.iter().map(DVec2::to_array).collect();
    let corners = axis_aligned_rect(&spec.polygon);
    let is_rect = corners.is_some();
    if let Some(corners) = corners {
        spec.polygon = corners;
    }
    Ok((spec, is_rect))
}

/// Refuse the first room that shares floor with an earlier one, at
/// `{path}.rooms[{id}]` (or `rooms[{id}]` when `path` is empty).
fn refuse_overlapping_rooms(
    rooms: &[RoomSpec],
    rects: &[[f64; 4]],
    is_rect: &[bool],
    path: &str,
) -> Result<(), ValidationError> {
    for (r, room) in rooms.iter().enumerate() {
        let other = (0..r).find(|&o| {
            rects_overlap(rects[o], rects[r])
                && ((is_rect[o] && is_rect[r])
                    || rings_overlap(&ring_of(&rooms[o].polygon), &ring_of(&room.polygon)))
        });
        if let Some(other) = other {
            let rooms_path = if path.is_empty() {
                format!("rooms[{}]", room.id)
            } else {
                format!("{path}.rooms[{}]", room.id)
            };
            return Err(ValidationError {
                path: rooms_path,
                reason: format!("room overlaps room {:?}", rooms[other].id),
            });
        }
    }
    Ok(())
}

/// The rooms a cutout shares floor with.
fn rooms_under(
    rooms: &[RoomSpec],
    rects: &[[f64; 4]],
    is_rect: &[bool],
    cutout: &Cutout,
) -> Vec<usize> {
    let c = cutout.extent();
    let hole = ring_of(&cutout.polygon());
    (0..rooms.len())
        .filter(|&r| {
            rects_overlap(rects[r], c)
                && (is_rect[r] || rings_overlap(&ring_of(&rooms[r].polygon), &hole))
        })
        .collect()
}

fn ring_of(polygon: &[[f64; 2]]) -> Vec<DVec2> {
    polygon.iter().copied().map(DVec2::from_array).collect()
}

#[derive(Clone, Copy, Debug)]
enum OpeningKind {
    Door { casing: bool },
    Window { glazing: bool },
}

#[derive(Clone, Debug)]
struct WallOpening {
    id: String,
    centre: f64,
    width: f64,
    bottom: f64,
    height: f64,
    kind: OpeningKind,
}

fn decompose_walls(rooms: &[RoomSpec], path: &str) -> Result<Vec<WallSeg>, ValidationError> {
    #[derive(Clone)]
    struct DirectedEdge {
        a: DVec2,
        b: DVec2,
        room: usize,
    }

    let mut raw = Vec::new();
    let mut all_verts = Vec::new();
    for (r_idx, room) in rooms.iter().enumerate() {
        let n = room.polygon.len();
        for i in 0..n {
            let a = DVec2::from_array(room.polygon[i]);
            let b = DVec2::from_array(room.polygon[(i + 1) % n]);
            require(
                (b - a).length() > 1e-3,
                path,
                "room polygon contains a zero-length edge",
            )?;
            raw.push(DirectedEdge { a, b, room: r_idx });
            all_verts.push(a);
        }
    }

    // Split every directed edge at any room vertex lying strictly inside `(a, b)`
    // so T-junctions decompose into exact matching sub-edges.
    let mut split_edges = Vec::new();
    for edge in &raw {
        let ab = edge.b - edge.a;
        let len = ab.length();
        let dir = ab / len;
        let mut ts = vec![0.0_f64, len];
        for &v in &all_verts {
            let rel = v - edge.a;
            let t = rel.dot(dir);
            let perp = (rel - dir * t).length();
            if perp < 1e-4 && t > 1e-4 && t < len - 1e-4 {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        for pair in ts.windows(2) {
            split_edges.push(DirectedEdge {
                a: edge.a + dir * pair[0],
                b: edge.a + dir * pair[1],
                room: edge.room,
            });
        }
    }

    // Pair opposing collinear sub-edges `(a -> b, room_i)` and `(b -> a, room_j)`.
    let mut used = vec![false; split_edges.len()];
    let mut walls = Vec::new();
    for i in 0..split_edges.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let e = &split_edges[i];
        let mut back = None;
        for j in (i + 1)..split_edges.len() {
            if !used[j]
                && split_edges[j].a.distance(e.b) < 1e-4
                && split_edges[j].b.distance(e.a) < 1e-4
            {
                require(
                    split_edges[j].room != e.room,
                    path,
                    "room polygon self-overlaps an edge",
                )?;
                used[j] = true;
                back = Some(split_edges[j].room);
                break;
            }
        }
        walls.push(WallSeg {
            a: e.a,
            b: e.b,
            length: (e.b - e.a).length(),
            room_front: e.room,
            room_back: back,
            extend_start: 0.0,
            extend_end: 0.0,
            mitre_start: None,
            mitre_end: None,
        });
    }

    Ok(walls)
}

fn match_opening_to_wall(
    walls: &[WallSeg],
    at: [f64; 2],
    width: f64,
    path: &str,
) -> Result<(usize, f64), ValidationError> {
    let pt = DVec2::from_array(at);
    let mut best: Option<(usize, f64, f64)> = None;
    for (idx, wall) in walls.iter().enumerate() {
        let dir = (wall.b - wall.a) / wall.length;
        let rel = pt - wall.a;
        let t = rel.dot(dir);
        let perp = (rel - dir * t).length();
        // Past any mitre: a collar there would stand clear of the far face.
        let [lo, hi] = walls::opening_range(wall);
        if perp < 0.05
            && t - lo >= width * 0.5 + COLLAR_PAD
            && t <= hi - width * 0.5 - COLLAR_PAD
            && best.is_none_or(|(_, _, b_perp)| perp < b_perp)
        {
            best = Some((idx, t, perp));
        }
    }
    let Some((w_idx, offset, _)) = best else {
        return Err(ValidationError {
            path: path.to_owned(),
            reason: format!(
                "opening at [{:.2}, {:.2}] (width {:.2} m) does not fit inside any single wall segment",
                at[0], at[1], width
            ),
        });
    };
    Ok((w_idx, offset))
}

fn validate_non_overlapping_openings(
    ops: &[WallOpening],
    [wall_lo, wall_hi]: [f64; 2],
    path: &str,
) -> Result<(), ValidationError> {
    for (i, op) in ops.iter().enumerate() {
        let lo = op.centre - op.width * 0.5 - COLLAR_PAD;
        let hi = op.centre + op.width * 0.5 + COLLAR_PAD;
        require(
            lo >= wall_lo - 1e-6 && hi <= wall_hi + 1e-6,
            path,
            &format!("opening {:?} exceeds wall segment bounds", op.id),
        )?;
        if i > 0 {
            let prev = &ops[i - 1];
            let prev_hi = prev.centre + prev.width * 0.5 + COLLAR_PAD;
            require(
                lo >= prev_hi - 1e-6,
                path,
                &format!(
                    "openings {:?} and {:?} overlap on the same wall",
                    prev.id, op.id
                ),
            )?;
        }
    }
    Ok(())
}

fn polygon_bounds(poly: &[[f64; 2]]) -> (DVec2, DVec2) {
    let mut min_pt = DVec2::splat(f64::INFINITY);
    let mut max_pt = DVec2::splat(f64::NEG_INFINITY);
    for &p in poly {
        let v = DVec2::from_array(p);
        min_pt = min_pt.min(v);
        max_pt = max_pt.max(v);
    }
    (min_pt, max_pt)
}

/// `[x0, z0, x1, z1]` of a polygon's bounds, which for a validated room is
/// the room itself.
fn rect_of(poly: &[[f64; 2]]) -> [f64; 4] {
    let (min_pt, max_pt) = polygon_bounds(poly);
    [min_pt.x, min_pt.y, max_pt.x, max_pt.y]
}

/// Whether two rectangles share an area, not just an edge or a corner.
fn rects_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[2].min(b[2]) - a[0].max(b[0]) > 1e-6 && a[3].min(b[3]) - a[1].max(b[1]) > 1e-6
}

/// Whether `inner` lies within `outer`, edges allowed to touch.
fn rect_contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    inner[0] >= outer[0] - 1e-9
        && inner[1] >= outer[1] - 1e-9
        && inner[2] <= outer[2] + 1e-9
        && inner[3] <= outer[3] + 1e-9
}

/// The four corners of an axis-aligned rectangle, counter-clockwise in
/// `(x, z)`, or `None` for any other polygon.
fn axis_aligned_rect(poly: &[[f64; 2]]) -> Option<Vec<[f64; 2]>> {
    if poly.len() != 4 || poly.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    // `Some(true)` for a side along x, `Some(false)` along z, `None` for a
    // slanted or vanishing one.
    let side = |i: usize| {
        let [ax, az] = poly[i];
        let [bx, bz] = poly[(i + 1) % 4];
        let along_x = (az - bz).abs() <= 1e-9 && (ax - bx).abs() > 1e-3;
        let along_z = (ax - bx).abs() <= 1e-9 && (az - bz).abs() > 1e-3;
        match (along_x, along_z) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    };
    // Four sides that alternate between the axes close a rectangle.
    let first = side(0)?;
    for i in 1..4 {
        if side(i)? != (first == (i % 2 == 0)) {
            return None;
        }
    }
    let ring: Vec<DVec2> = poly.iter().copied().map(DVec2::from_array).collect();
    let mut corners = poly.to_vec();
    if signed_area_2d(&ring) < 0.0 {
        corners.reverse();
    }
    Some(corners)
}

/// The cutouts that pierce a room's rectangle. Validation has already made
/// sure each one either lies inside a room or misses it entirely.
fn cutouts_in_rect(rect: [f64; 4], cutouts: &[Cutout]) -> Vec<Cutout> {
    cutouts
        .iter()
        .filter(|c| rects_overlap(rect, c.extent()))
        .cloned()
        .collect()
}

fn subtract_cutouts_from_rect(rect: [f64; 4], cutouts: &[Cutout]) -> Vec<[f64; 4]> {
    let mut rects = vec![rect];
    for cutout in cutouts {
        let ([cx0, cz0], [cx1, cz1]) = cutout.bounds();
        let mut next = Vec::new();
        for [x0, z0, x1, z1] in rects {
            let ix0 = x0.max(cx0);
            let iz0 = z0.max(cz0);
            let ix1 = x1.min(cx1);
            let iz1 = z1.min(cz1);
            if ix1 - ix0 <= 1e-4 || iz1 - iz0 <= 1e-4 {
                next.push([x0, z0, x1, z1]);
                continue;
            }
            if ix0 - x0 > 1e-4 {
                next.push([x0, z0, ix0, z1]);
            }
            if x1 - ix1 > 1e-4 {
                next.push([ix1, z0, x1, z1]);
            }
            if iz0 - z0 > 1e-4 {
                next.push([ix0, z0, ix1, iz0]);
            }
            if z1 - iz1 > 1e-4 {
                next.push([ix0, iz1, ix1, z1]);
            }
        }
        rects = next;
    }
    rects
}
