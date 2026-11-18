//! Parametric architectural assemblies: walkable stairs, balustrades and pitched roofs.
//!
//! Each builder produces a validated [`Part`] ready to place into any
//! [`crate::BuildingBuilder`] (including one produced by
//! [`crate::floorplan::Floorplan::into_builder`]):
//!
//! - [`Stair`] builds [`StairShape::Straight`], [`StairShape::LLanding`] and
//!   [`StairShape::USwitchback`] flights with chamfered treads, risers, sloped
//!   stringers, swept handrails and balusters. Each flight's treads carry one
//!   [`Collision::Hull`], whose top is the line through the nosings, so a
//!   first-person capsule steps onto the first tread and then slides up the
//!   flight without snagging on every riser.
//! - [`Railing`] builds a swept balustrade along any 3D polyline spine (for
//!   stairwell galleries, balconies and porches) with optional safety collision.
//! - [`Roof`] builds [`RoofStyle::Gable`], [`RoofStyle::Hip`],
//!   [`RoofStyle::Shed`] and [`RoofStyle::Mansard`] roofs with overhangs,
//!   gable walls, swept fascia moldings and ridge caps.
#![allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "parametric stair flight geometry, baluster spacing and roof hull vertices"
)]

use glam::{DMat3, DQuat, DVec3};

use crate::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError, ZoneId, require};

/// Most risers one [`Stair`] may have. Far above any storey; it exists so an
/// absurd rise is refused instead of building millions of treads.
const MAX_STEPS: u32 = 1000;

/// Risers in the first flight of a switchback. The first flight takes the odd
/// one, so the returning flight ends at or in front of the origin and the
/// stair stays inside [`Stair::footprint`].
fn switchback_first_flight(total_steps: u32) -> u32 {
    total_steps.div_ceil(2)
}

/// How far a riser's foot stands above the tread or floor below: three times
/// the depth a coplanar check calls one plane, so it does not share a plane with
/// the carriage under the flight.
const RISER_CLEAR: f64 = 0.003;

/// How far a bottom newel post's foot stands above the floor: clear of the
/// carriage's underside and of the first riser's foot both.
const NEWEL_CLEAR: f64 = 0.006;

/// Geometry layout of a [`Stair`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StairShape {
    /// Single straight flight rising along `+Z` from `[0, 0, 0]`.
    Straight,
    /// Two flights separated by a quarter-turn (`90°`) landing: flight 1 rises
    /// along `+Z`, then flight 2 turns along `+X`.
    LLanding {
        /// Number of risers in the lower flight before the landing.
        first_flight_steps: u32,
    },
    /// Two parallel opposing flights separated by a half-turn (`180°`) landing
    /// with `well_gap` metres between the two flights.
    USwitchback {
        /// Horizontal clearance gap between the ascending and returning flights.
        well_gap: f64,
    },
}

/// Parametric walkable staircase builder.
#[derive(Clone, Debug)]
#[must_use]
pub struct Stair {
    id: String,
    shape: StairShape,
    total_rise: f64,
    width: f64,
    target_riser: f64,
    tread_going: f64,
    tread_slot: String,
    carriage_slot: String,
    rail_slot: String,
    railing_left: bool,
    railing_right: bool,
    rail_height: f64,
    zone: ZoneId,
}

impl Stair {
    /// Start a straight staircase rising `total_rise` metres with `width` metres.
    pub fn straight(id: impl Into<String>, total_rise: f64, width: f64) -> Self {
        Self::with_shape(id, StairShape::Straight, total_rise, width)
    }

    /// Start an L-shaped quarter-turn landing staircase.
    pub fn l_landing(
        id: impl Into<String>,
        total_rise: f64,
        width: f64,
        first_flight_steps: u32,
    ) -> Self {
        Self::with_shape(
            id,
            StairShape::LLanding { first_flight_steps },
            total_rise,
            width,
        )
    }

    /// Start a U-shaped `180°` switchback staircase.
    pub fn u_switchback(id: impl Into<String>, total_rise: f64, width: f64, well_gap: f64) -> Self {
        Self::with_shape(id, StairShape::USwitchback { well_gap }, total_rise, width)
    }

    fn with_shape(id: impl Into<String>, shape: StairShape, total_rise: f64, width: f64) -> Self {
        Self {
            id: id.into(),
            shape,
            total_rise,
            width,
            target_riser: 0.178,
            tread_going: 0.26,
            tread_slot: "floor".into(),
            carriage_slot: "trim".into(),
            rail_slot: "metal".into(),
            railing_left: true,
            railing_right: true,
            rail_height: 0.92,
            zone: ZoneId::Exterior,
        }
    }

    /// Set horizontal tread going (run per step) and target riser height in metres.
    pub fn step_profile(mut self, going: f64, target_riser: f64) -> Self {
        self.tread_going = going;
        self.target_riser = target_riser;
        self
    }

    /// Set material slots for `(treads, risers_and_stringers, railings)`.
    pub fn slots(
        mut self,
        tread_slot: impl Into<String>,
        carriage_slot: impl Into<String>,
        rail_slot: impl Into<String>,
    ) -> Self {
        self.tread_slot = tread_slot.into();
        self.carriage_slot = carriage_slot.into();
        self.rail_slot = rail_slot.into();
        self
    }

    /// Enable or disable railings on the `(left, right)` sides when ascending.
    pub fn railings(mut self, left: bool, right: bool) -> Self {
        self.railing_left = left;
        self.railing_right = right;
        self
    }

    /// Assign this staircase to a spatial [`ZoneId`] (e.g. `ZoneId::Room("foyer".into())`).
    pub fn zone(mut self, zone: ZoneId) -> Self {
        self.zone = zone;
        self
    }

    /// Total horizontal footprint `[size_x, size_z]` occupied by this stair in
    /// its own local frame, useful when sizing a [`crate::floorplan::Cutout`].
    ///
    /// Treads overhang the first riser by their nosing and the bottom newel
    /// posts by a few centimetres more, so allow for that when cutting a well.
    #[must_use]
    pub fn footprint(&self) -> [f64; 2] {
        let total_steps = self.total_steps();
        match self.shape {
            StairShape::Straight => [self.width, f64::from(total_steps) * self.tread_going],
            StairShape::LLanding { first_flight_steps } => {
                let n1 = first_flight_steps.clamp(1, total_steps - 1);
                let n2 = total_steps - n1;
                [
                    self.width + f64::from(n2) * self.tread_going,
                    f64::from(n1) * self.tread_going + self.width,
                ]
            }
            StairShape::USwitchback { well_gap } => {
                let n1 = switchback_first_flight(total_steps);
                [
                    self.width * 2.0 + well_gap,
                    f64::from(n1) * self.tread_going + self.width,
                ]
            }
        }
    }

    /// Number of risers: the total rise over the target riser, rounded, and
    /// at least two. Only meaningful once [`Self::build`] has checked the
    /// inputs are finite.
    fn total_steps(&self) -> u32 {
        ((self.total_rise / self.target_riser).round() as u32).max(2)
    }

    /// Build the validated [`Part`].
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`], addressed `parts[<id>].<field>`, if a
    /// dimension is not finite or too small to walk, if the flight would need
    /// more than 1000 risers, or if an L landing's first flight does
    /// not leave steps for the second.
    pub fn build(self) -> Result<Part, ValidationError> {
        let path = |field: &str| format!("parts[{}].{field}", self.id);
        require(
            self.total_rise.is_finite() && self.total_rise > 0.3,
            &path("total_rise"),
            "stair total_rise must be finite and over 0.3 m",
        )?;
        require(
            self.width.is_finite() && self.width > 0.4,
            &path("width"),
            "stair width must be finite and over 0.4 m",
        )?;
        require(
            self.tread_going.is_finite() && self.tread_going > 0.15,
            &path("tread_going"),
            "stair tread going must be finite and over 0.15 m",
        )?;
        require(
            self.target_riser.is_finite() && self.target_riser > 0.08,
            &path("target_riser"),
            "stair target riser must be finite and over 0.08 m",
        )?;
        require(
            self.rail_height.is_finite() && self.rail_height > 0.0,
            &path("rail_height"),
            "stair rail height must be finite and positive",
        )?;
        require(
            self.total_rise / self.target_riser <= f64::from(MAX_STEPS),
            &path("total_rise"),
            &format!("stair would need more than {MAX_STEPS} risers"),
        )?;
        let total_steps = self.total_steps();
        let riser = self.total_rise / f64::from(total_steps);

        let mut elements = Vec::new();
        match self.shape {
            StairShape::Straight => {
                self.emit_flight(&mut elements, "f0", total_steps, riser, Pose::default());
            }
            StairShape::LLanding { first_flight_steps } => {
                require(
                    first_flight_steps >= 1 && first_flight_steps < total_steps,
                    &path("first_flight_steps"),
                    "first_flight_steps must split total_steps across both flights",
                )?;
                // The landing is flush with the top of flight 1; flight 2
                // climbs the remaining risers from it.
                let n1 = first_flight_steps;
                let n2 = total_steps - n1;
                self.emit_flight(&mut elements, "f1", n1, riser, Pose::default());

                let land_y = f64::from(n1) * riser;
                let land_z = f64::from(n1) * self.tread_going;
                self.emit_landing(
                    &mut elements,
                    "landing",
                    [0.0, land_y, land_z],
                    [self.width, self.width],
                );

                // Second flight starts at `[width, land_y, land_z]` and rises along `+X`
                // (local `+Z` rotated by `+90°` around Y maps `+Z -> +X`, `+X -> -Z` so `[0..width]` spans `[land_z .. land_z + width]` when placed at `[width, land_y, land_z + width]`).
                let rot = DQuat::from_mat3(&DMat3::from_cols(-DVec3::Z, DVec3::Y, DVec3::X));
                let pose2 = Pose::at([self.width, land_y, land_z + self.width]).rotated(rot);
                self.emit_flight(&mut elements, "f2", n2, riser, pose2);
            }
            StairShape::USwitchback { well_gap } => {
                require(
                    well_gap.is_finite() && well_gap >= 0.04,
                    &path("shape.well_gap"),
                    "USwitchback well_gap must be finite and at least 0.04 m",
                )?;
                let n1 = switchback_first_flight(total_steps);
                let n2 = total_steps - n1;
                self.emit_flight(&mut elements, "f1", n1, riser, Pose::default());

                let land_y = f64::from(n1) * riser;
                let land_z = f64::from(n1) * self.tread_going;
                let total_w = self.width * 2.0 + well_gap;
                self.emit_landing(
                    &mut elements,
                    "landing",
                    [0.0, land_y, land_z],
                    [total_w, self.width],
                );

                // Second flight returns along `-Z` on the `+X` side (`[width + well_gap .. 2*width + well_gap]`).
                let rot = DQuat::from_mat3(&DMat3::from_cols(-DVec3::X, DVec3::Y, -DVec3::Z));
                let pose2 = Pose::at([total_w, land_y, land_z]).rotated(rot);
                self.emit_flight(&mut elements, "f2", n2, riser, pose2);
            }
        }

        let mut p = Part::builder(self.id);
        for el in elements {
            p = p.element(el);
        }
        p.build()
    }

    fn emit_landing(
        &self,
        out: &mut Vec<Element>,
        tag: &str,
        top_min: [f64; 3],
        size_xz: [f64; 2],
    ) {
        let [pos_x, pos_y, pos_z] = top_min;
        let [width, depth] = size_xz;
        let slab_h = 0.14;
        out.push(
            Element::new(
                format!("{tag}_deck"),
                Geometry::cuboid([width, 0.035, depth]).placed(Pose::at([
                    pos_x,
                    pos_y - 0.035,
                    pos_z,
                ])),
                &self.tread_slot,
            )
            .zone(self.zone.clone())
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .standalone(),
        );
        out.push(
            Element::new(
                format!("{tag}_frame"),
                Geometry::cuboid([width - 0.03, slab_h - 0.037, depth - 0.03]).placed(Pose::at([
                    pos_x + 0.015,
                    pos_y - slab_h,
                    pos_z + 0.015,
                ])),
                &self.carriage_slot,
            )
            .zone(self.zone.clone())
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .standalone(),
        );
    }

    fn emit_flight(&self, out: &mut Vec<Element>, tag: &str, steps: u32, riser: f64, pose: Pose) {
        let tread_t = 0.036;
        let nosing = 0.022;
        let stringer_w = 0.04;
        let tread_inset = stringer_w + 0.002;
        let tread_w = (self.width - 2.0 * tread_inset).max(0.2);
        let run = f64::from(steps) * self.tread_going;
        let rise = f64::from(steps) * riser;

        let mut treads = Vec::with_capacity(steps as usize);
        let mut risers = Vec::with_capacity(steps as usize);
        for i in 0..steps {
            let y_top = f64::from(i + 1) * riser;
            let z_start = f64::from(i) * self.tread_going;
            treads.push(
                Geometry::chamfered_cuboid(
                    [tread_w, tread_t, self.tread_going + nosing - 0.002],
                    0.006,
                )
                .placed(pose.compose(Pose::at([
                    tread_inset,
                    y_top - tread_t,
                    z_start - nosing,
                ]))),
            );
            // Each riser stands a little clear of the tread below it, and the first
            // as far clear of the floor: a bottom within a millimetre of the
            // carriage's would fight it for depth where the flight is seen from
            // under a well.
            risers.push(
                Geometry::cuboid([
                    tread_w - 0.004,
                    riser - tread_t - RISER_CLEAR - 0.001,
                    0.018,
                ])
                .placed(pose.compose(Pose::at([
                    tread_inset + 0.002,
                    f64::from(i) * riser + RISER_CLEAR,
                    z_start + 0.002,
                ]))),
            );
        }

        // The hull of the treads is the walkable proxy: its top is the line
        // through the nosings, which every tread top touches, so a capsule
        // rides the flight at tread height without catching on a riser.
        let treads_geom = union_all(treads);
        out.push(
            Element::new(format!("{tag}_treads"), treads_geom, &self.tread_slot)
                .zone(self.zone.clone())
                .uv(UvMode::Box)
                .collision(Collision::Hull)
                .standalone(),
        );

        let risers_geom = union_all(risers);
        out.push(
            Element::new(format!("{tag}_risers"), risers_geom, &self.carriage_slot)
                .zone(self.zone.clone())
                .uv(UvMode::Box)
                .standalone(),
        );

        // The solid carriage under the flight. Its top runs from the foot of
        // the first riser to the top nosing, a full riser below the nosing
        // line, so it is drawn but has no collision: a capsule standing on it
        // would sink into the treads.
        //
        // It stands between the stringers, its sides on their inner faces, so its
        // underside and theirs never share the floor's plane.
        let (ramp_l, ramp_r) = (stringer_w, self.width - stringer_w);
        let ramp_pts_local = [
            [ramp_l, 0.0, -nosing],
            [ramp_r, 0.0, -nosing],
            [ramp_l, rise, run - nosing],
            [ramp_r, rise, run - nosing],
            [ramp_l, 0.0, self.tread_going * 0.6],
            [ramp_r, 0.0, self.tread_going * 0.6],
            [ramp_l, (rise - 0.14).max(0.02), run],
            [ramp_r, (rise - 0.14).max(0.02), run],
        ];
        let ramp_geom = Geometry::hull(
            ramp_pts_local.map(|p| pose.transform_point(DVec3::from_array(p)).to_array()),
        );
        out.push(
            Element::new(format!("{tag}_ramp"), ramp_geom, &self.carriage_slot)
                .zone(self.zone.clone())
                .uv(UvMode::Box)
                .standalone(),
        );

        // Sloped side stringers on left (`x = 0..0.04`) and right (`x = width-0.04..width`).
        for (side_name, sx) in [("left", 0.0), ("right", self.width - 0.04)] {
            let stringer_pts = [
                [sx, 0.0, 0.0],
                [sx + 0.04, 0.0, 0.0],
                [sx, 0.0, self.tread_going],
                [sx + 0.04, 0.0, self.tread_going],
                [sx, rise, run],
                [sx + 0.04, rise, run],
                [sx, (rise - 0.22).max(0.04), run],
                [sx + 0.04, (rise - 0.22).max(0.04), run],
            ];
            let s_geom = Geometry::hull(
                stringer_pts.map(|p| pose.transform_point(DVec3::from_array(p)).to_array()),
            );
            out.push(
                Element::new(
                    format!("{tag}_stringer_{side_name}"),
                    s_geom,
                    &self.carriage_slot,
                )
                .zone(self.zone.clone())
                .uv(UvMode::Box)
                .standalone(),
            );
        }

        // Swept handrails + balusters + newel posts.
        let rail_section = [
            [-0.024, -0.018],
            [0.024, -0.018],
            [0.020, 0.018],
            [-0.020, 0.018],
        ];
        for (enabled, side_name, rx) in [
            (self.railing_left, "left", 0.025),
            (self.railing_right, "right", self.width - 0.025),
        ] {
            if !enabled {
                continue;
            }
            let p_bot = pose
                .transform_point(DVec3::new(rx, riser * 0.5 + self.rail_height, 0.0))
                .to_array();
            let p_top = pose
                .transform_point(DVec3::new(rx, rise + self.rail_height, run))
                .to_array();
            out.push(
                Element::new(
                    format!("{tag}_handrail_{side_name}"),
                    Geometry::sweep(rail_section, [p_bot, p_top]),
                    &self.rail_slot,
                )
                .zone(self.zone.clone())
                .standalone(),
            );

            // Newel posts at bottom and top + two balusters per step. The bottom
            // post stands on the stringer and the carriage it is let into, its foot
            // just above the floor so it does not share their undersides' plane.
            let mut posts = Vec::new();
            posts.push(
                Geometry::chamfered_cuboid(
                    [0.055, self.rail_height + riser * 0.6 - NEWEL_CLEAR, 0.055],
                    0.006,
                )
                .placed(pose.compose(Pose::at([rx - 0.0275, NEWEL_CLEAR, -0.02]))),
            );
            posts.push(
                Geometry::chamfered_cuboid([0.055, self.rail_height + 0.08, 0.055], 0.006)
                    .placed(pose.compose(Pose::at([rx - 0.0275, rise - 0.04, run - 0.035]))),
            );
            for i in 0..steps {
                let z_b = (f64::from(i) + 0.45) * self.tread_going;
                let y_b = f64::from(i + 1) * riser;
                let y_rail = riser * 0.5 + self.rail_height + (z_b / run) * (rise - riser * 0.5);
                if y_rail > y_b + 0.1 {
                    posts.push(
                        Geometry::cuboid([0.018, y_rail - y_b, 0.018])
                            .placed(pose.compose(Pose::at([rx - 0.009, y_b, z_b - 0.009]))),
                    );
                }
            }
            out.push(
                Element::new(
                    format!("{tag}_balusters_{side_name}"),
                    union_all(posts),
                    &self.rail_slot,
                )
                .zone(self.zone.clone())
                .uv(UvMode::Box)
                .standalone(),
            );
        }
    }
}

/// Parametric balustrade / guardrail along a 3D polyline spine.
#[derive(Clone, Debug)]
#[must_use]
pub struct Railing {
    id: String,
    path: Vec<[f64; 3]>,
    height: f64,
    baluster_spacing: f64,
    slot: String,
    collision: bool,
    zone: ZoneId,
}

impl Railing {
    /// Start a railing of `height` metres along `path` (`>= 2` 3D points).
    pub fn new(
        id: impl Into<String>,
        path: impl IntoIterator<Item = [f64; 3]>,
        height: f64,
    ) -> Self {
        Self {
            id: id.into(),
            path: path.into_iter().collect(),
            height,
            baluster_spacing: 0.14,
            slot: "metal".into(),
            collision: true,
            zone: ZoneId::Exterior,
        }
    }

    /// Set the material slot name (`"metal"` by default).
    pub fn slot(mut self, slot: impl Into<String>) -> Self {
        self.slot = slot.into();
        self
    }

    /// Enable or disable safety collision walls along each railing segment.
    pub fn with_collision(mut self, collision: bool) -> Self {
        self.collision = collision;
        self
    }

    /// Assign this railing to a spatial [`ZoneId`].
    pub fn zone(mut self, zone: ZoneId) -> Self {
        self.zone = zone;
        self
    }

    /// Build the validated [`Part`].
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`], addressed `parts[<id>].<field>`, if fewer
    /// than 2 path points are supplied, a point is not finite, or `height` is
    /// not finite and over 0.2 m.
    pub fn build(self) -> Result<Part, ValidationError> {
        require(
            self.path.len() >= 2 && self.path.iter().flatten().all(|v| v.is_finite()),
            &format!("parts[{}].path", self.id),
            "railing requires at least 2 finite path points",
        )?;
        require(
            self.height.is_finite() && self.height > 0.2,
            &format!("parts[{}].height", self.id),
            "railing height must be finite and over 0.2 m",
        )?;
        let top_path: Vec<[f64; 3]> = self
            .path
            .iter()
            .map(|&[x, y, z]| [x, y + self.height, z])
            .collect();
        let bot_path: Vec<[f64; 3]> = self
            .path
            .iter()
            .map(|&[x, y, z]| [x, y + 0.07, z])
            .collect();
        let top_sec = [
            [-0.025, -0.018],
            [0.025, -0.018],
            [0.020, 0.018],
            [-0.020, 0.018],
        ];
        let bot_sec = [
            [-0.016, -0.012],
            [0.016, -0.012],
            [0.016, 0.012],
            [-0.016, 0.012],
        ];

        let mut part = Part::builder(self.id)
            .element(
                Element::new("top_rail", Geometry::sweep(top_sec, top_path), &self.slot)
                    .zone(self.zone.clone())
                    .standalone(),
            )
            .element(
                Element::new("shoe_rail", Geometry::sweep(bot_sec, bot_path), &self.slot)
                    .zone(self.zone.clone())
                    .standalone(),
            );

        let mut posts = Vec::new();
        for &[px, py, pz] in &self.path {
            posts.push(
                Geometry::chamfered_cuboid([0.056, self.height + 0.04, 0.056], 0.006)
                    .placed(Pose::at([px - 0.028, py, pz - 0.028])),
            );
        }
        for (seg_i, pair) in self.path.windows(2).enumerate() {
            let start = DVec3::from_array(pair[0]);
            let end = DVec3::from_array(pair[1]);
            let len = (end - start).length();
            let count = ((len / self.baluster_spacing).floor() as u32).saturating_sub(1);
            for k in 1..=count {
                let frac = f64::from(k) / f64::from(count + 1);
                let mid = start.lerp(end, frac);
                posts.push(
                    Geometry::cuboid([0.018, self.height - 0.08, 0.018]).placed(Pose::at([
                        mid.x - 0.009,
                        mid.y + 0.07,
                        mid.z - 0.009,
                    ])),
                );
            }
            if self.collision && len > 0.05 {
                let dir_xz = DVec3::new(end.x - start.x, 0.0, end.z - start.z);
                if let Some(ux) = dir_xz.try_normalize() {
                    let uz = ux.cross(DVec3::Y);
                    let perp = uz * 0.025;
                    let curb_pts = [
                        (start - perp).to_array(),
                        (start + perp).to_array(),
                        (end - perp).to_array(),
                        (end + perp).to_array(),
                        (start - perp + DVec3::Y * 0.05).to_array(),
                        (start + perp + DVec3::Y * 0.05).to_array(),
                        (end - perp + DVec3::Y * 0.05).to_array(),
                        (end + perp + DVec3::Y * 0.05).to_array(),
                    ];
                    part = part.element(
                        Element::new(
                            format!("curb_{seg_i}"),
                            Geometry::hull(curb_pts),
                            &self.slot,
                        )
                        .zone(self.zone.clone())
                        .uv(UvMode::Box)
                        .collision(Collision::Hull)
                        .standalone(),
                    );
                }
            }
        }

        part = part.element(
            Element::new("posts", union_all(posts), &self.slot)
                .zone(self.zone)
                .uv(UvMode::Box)
                .standalone(),
        );
        part.build()
    }
}

/// Architectural silhouette of a [`Roof`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RoofStyle {
    /// Two-slope gable roof with triangular end walls; ridge runs along X when
    /// `ridge_along_x` is `true`, otherwise along Z.
    Gable {
        /// Whether the ridge runs parallel to the X axis.
        ridge_along_x: bool,
    },
    /// Four-slope hipped roof sloping inward from all four eaves.
    Hip,
    /// Single-pitch modern skillion/shed roof rising from `-Z` toward `+Z`.
    Shed,
    /// Dual-pitch French mansard roof with a steep lower curb and shallow
    /// upper deck. The upper deck is hipped, with its ridge along the longer
    /// side.
    Mansard {
        /// Horizontal inset of the break line from the wall line, in metres:
        /// positive, and at least 5 cm short of half the shorter side so the
        /// upper deck keeps an area.
        curb_inset: f64,
        /// Fraction of `ridge_height` reached at the mansard break, strictly
        /// between 0 and 1; `0.55..0.85` reads as a mansard.
        curb_height_ratio: f64,
    },
}

/// Parametric pitched roof builder covering `[0..width_x, 0..depth_z]` (with
/// optional eave overhangs extending outward past that footprint).
#[derive(Clone, Debug)]
#[must_use]
#[allow(
    clippy::struct_field_names,
    reason = "roof_slot, wall_slot and trim_slot name the three architectural material slots"
)]
pub struct Roof {
    id: String,
    style: RoofStyle,
    size_xz: [f64; 2],
    ridge_height: f64,
    overhang: f64,
    deck_thickness: f64,
    roof_slot: String,
    wall_slot: String,
    trim_slot: String,
}

impl Roof {
    /// Start a pitched roof of `style` over `[width_x, depth_z]` rising to `ridge_height`.
    pub fn new(
        id: impl Into<String>,
        style: RoofStyle,
        size_xz: [f64; 2],
        ridge_height: f64,
    ) -> Self {
        Self {
            id: id.into(),
            style,
            size_xz,
            ridge_height,
            overhang: 0.35,
            deck_thickness: 0.16,
            roof_slot: "roof".into(),
            wall_slot: "facade".into(),
            trim_slot: "trim".into(),
        }
    }

    /// Set eave and rake overhang distance in metres (`0.35 m` by default).
    pub fn overhang(mut self, overhang: f64) -> Self {
        self.overhang = overhang;
        self
    }

    /// Set material slots for `(shingles_or_metal, gable_walls, fascia_and_ridge)`.
    pub fn slots(
        mut self,
        roof_slot: impl Into<String>,
        wall_slot: impl Into<String>,
        trim_slot: impl Into<String>,
    ) -> Self {
        self.roof_slot = roof_slot.into();
        self.wall_slot = wall_slot.into();
        self.trim_slot = trim_slot.into();
        self
    }

    /// Build the validated [`Part`].
    ///
    /// Gable and shed walls rise to the underside of the deck, so no wedge of
    /// attic is left open under the eaves. Where the deck overhangs the wall
    /// lines they go on half way into it, which hides the seam. With no
    /// overhang the deck's rake and eave faces lie on the wall lines, so a
    /// sunk wall would put a face over the same band facing the same way in
    /// another material; there the wall stops at the underside and the two
    /// solids touch back to back.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`], addressed `parts[<id>].<field>`, if a
    /// dimension is not finite or too small, or if a mansard's break cannot
    /// be built (see [`RoofStyle::Mansard`]). Nothing is clamped.
    #[allow(
        clippy::many_single_char_names,
        reason = "compact geometric coordinates (w, d, h, oh, t) across four roof styles"
    )]
    pub fn build(self) -> Result<Part, ValidationError> {
        let [w, d] = self.size_xz;
        let h = self.ridge_height;
        let oh = self.overhang;
        let t = self.deck_thickness;
        let path = |field: &str| format!("parts[{}].{field}", self.id);
        require(
            w.is_finite() && d.is_finite() && w > 0.5 && d > 0.5,
            &path("size_xz"),
            "roof footprint must be finite and over 0.5 m on each side",
        )?;
        require(
            h.is_finite() && h > 0.2,
            &path("ridge_height"),
            "roof ridge height must be finite and over 0.2 m",
        )?;
        require(
            oh.is_finite() && oh >= 0.0,
            &path("overhang"),
            "roof overhang must be finite and not negative",
        )?;
        if let RoofStyle::Mansard {
            curb_inset,
            curb_height_ratio,
        } = self.style
        {
            require(
                curb_inset.is_finite() && curb_inset > 0.0 && curb_inset < w.min(d) * 0.5 - 0.05,
                &path("style.curb_inset"),
                "mansard curb inset must be positive and at least 5 cm short of half the \
                 shorter side",
            )?;
            require(
                curb_height_ratio.is_finite() && curb_height_ratio > 0.0 && curb_height_ratio < 1.0,
                &path("style.curb_height_ratio"),
                "mansard curb height ratio must lie strictly between 0 and 1",
            )?;
        }

        let mut p = Part::builder(self.id);
        let fascia_ring = [
            [-oh, 0.0, -oh],
            [w + oh, 0.0, -oh],
            [w + oh, 0.0, d + oh],
            [-oh, 0.0, d + oh],
        ];
        let fascia_top = (t - 0.018).max(0.04);
        let sink = if oh > 1e-3 { t * 0.5 } else { 0.0 };
        let fascia_sec = [
            [-0.034, -0.02],
            [-0.002, -0.02],
            [-0.002, fascia_top],
            [-0.034, fascia_top],
        ];

        match self.style {
            RoofStyle::Gable { ridge_along_x } => {
                if ridge_along_x {
                    let mid_z = d * 0.5;
                    let eave_top = h * oh / (mid_z + oh) + sink;
                    // Front slope (-Z eave to mid_z ridge) & back slope (+Z eave to mid_z ridge).
                    let front_slope = Geometry::hull([
                        [-oh, 0.0, -oh],
                        [w + oh, 0.0, -oh],
                        [-oh, t, -oh],
                        [w + oh, t, -oh],
                        [-oh, h, mid_z],
                        [w + oh, h, mid_z],
                        [-oh, h + t, mid_z],
                        [w + oh, h + t, mid_z],
                    ]);
                    let back_slope = Geometry::hull([
                        [-oh, 0.0, d + oh],
                        [w + oh, 0.0, d + oh],
                        [-oh, t, d + oh],
                        [w + oh, t, d + oh],
                        [-oh, h, mid_z],
                        [w + oh, h, mid_z],
                        [-oh, h + t, mid_z],
                        [w + oh, h + t, mid_z],
                    ]);
                    p = p
                        .element(
                            Element::new("slopes", front_slope.union(back_slope), &self.roof_slot)
                                .uv(UvMode::Box)
                                .collision(Collision::Hull)
                                .standalone(),
                        )
                        .element(
                            Element::new(
                                "gable_walls",
                                Geometry::hull([
                                    [0.0, 0.0, 0.0],
                                    [w, 0.0, 0.0],
                                    [0.0, 0.0, d],
                                    [w, 0.0, d],
                                    [0.0, eave_top, 0.0],
                                    [w, eave_top, 0.0],
                                    [0.0, eave_top, d],
                                    [w, eave_top, d],
                                    [0.0, h + sink, mid_z],
                                    [w, h + sink, mid_z],
                                ]),
                                &self.wall_slot,
                            )
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                        )
                        .element(
                            Element::new(
                                "ridge_cap",
                                Geometry::sweep(
                                    [[-0.09, -0.02], [0.0, 0.06], [0.09, -0.02], [0.0, 0.02]],
                                    [[-oh, h + t, mid_z], [w + oh, h + t, mid_z]],
                                ),
                                &self.trim_slot,
                            )
                            .standalone(),
                        );
                } else {
                    let mid_x = w * 0.5;
                    let eave_top = h * oh / (mid_x + oh) + sink;
                    let left_slope = Geometry::hull([
                        [-oh, 0.0, -oh],
                        [-oh, 0.0, d + oh],
                        [-oh, t, -oh],
                        [-oh, t, d + oh],
                        [mid_x, h, -oh],
                        [mid_x, h, d + oh],
                        [mid_x, h + t, -oh],
                        [mid_x, h + t, d + oh],
                    ]);
                    let right_slope = Geometry::hull([
                        [w + oh, 0.0, -oh],
                        [w + oh, 0.0, d + oh],
                        [w + oh, t, -oh],
                        [w + oh, t, d + oh],
                        [mid_x, h, -oh],
                        [mid_x, h, d + oh],
                        [mid_x, h + t, -oh],
                        [mid_x, h + t, d + oh],
                    ]);
                    p = p
                        .element(
                            Element::new("slopes", left_slope.union(right_slope), &self.roof_slot)
                                .uv(UvMode::Box)
                                .collision(Collision::Hull)
                                .standalone(),
                        )
                        .element(
                            Element::new(
                                "gable_walls",
                                Geometry::hull([
                                    [0.0, 0.0, 0.0],
                                    [w, 0.0, 0.0],
                                    [0.0, 0.0, d],
                                    [w, 0.0, d],
                                    [0.0, eave_top, 0.0],
                                    [0.0, eave_top, d],
                                    [w, eave_top, 0.0],
                                    [w, eave_top, d],
                                    [mid_x, h + sink, 0.0],
                                    [mid_x, h + sink, d],
                                ]),
                                &self.wall_slot,
                            )
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                        )
                        .element(
                            Element::new(
                                "ridge_cap",
                                Geometry::sweep(
                                    [[-0.09, -0.02], [0.0, 0.06], [0.09, -0.02], [0.0, 0.02]],
                                    [[mid_x, h + t, -oh], [mid_x, h + t, d + oh]],
                                ),
                                &self.trim_slot,
                            )
                            .standalone(),
                        );
                }
                p = p.element(
                    Element::new(
                        "eave_fascia",
                        Geometry::sweep_closed(fascia_sec, fascia_ring),
                        &self.trim_slot,
                    )
                    .standalone(),
                );
            }
            RoofStyle::Hip => {
                let mut pts = vec![
                    [-oh, 0.0, -oh],
                    [w + oh, 0.0, -oh],
                    [w + oh, 0.0, d + oh],
                    [-oh, 0.0, d + oh],
                    [-oh, t, -oh],
                    [w + oh, t, -oh],
                    [w + oh, t, d + oh],
                    [-oh, t, d + oh],
                ];
                if (w - d).abs() < 0.2 {
                    pts.push([w * 0.5, h + t, d * 0.5]);
                } else if w > d {
                    let inset = d * 0.5;
                    pts.push([inset, h + t, d * 0.5]);
                    pts.push([w - inset, h + t, d * 0.5]);
                } else {
                    let inset = w * 0.5;
                    pts.push([w * 0.5, h + t, inset]);
                    pts.push([w * 0.5, h + t, d - inset]);
                }
                // Face slots go by the dominant axis of a face's normal. While
                // the slopes are no steeper than 45 degrees they read as top
                // faces, and the only side faces are the vertical eave edges,
                // which take the trim. A steeper roof's slopes are side faces
                // themselves and must keep the roof slot.
                let mut face_slots = crate::FaceSlots::new().bottom(&self.trim_slot);
                if h <= w.min(d) * 0.5 + oh {
                    face_slots = face_slots
                        .front(&self.trim_slot)
                        .back(&self.trim_slot)
                        .left(&self.trim_slot)
                        .right(&self.trim_slot);
                }
                p = p
                    .element(
                        Element::new("hip_mass", Geometry::hull(pts), &self.roof_slot)
                            .face_slots(face_slots)
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                    )
                    .element(
                        Element::new(
                            "eave_fascia",
                            Geometry::sweep_closed(fascia_sec, fascia_ring),
                            &self.trim_slot,
                        )
                        .standalone(),
                    );
            }
            RoofStyle::Shed => {
                let slab = Geometry::hull([
                    [-oh, 0.0, -oh],
                    [w + oh, 0.0, -oh],
                    [-oh, t, -oh],
                    [w + oh, t, -oh],
                    [-oh, h, d + oh],
                    [w + oh, h, d + oh],
                    [-oh, h + t, d + oh],
                    [w + oh, h + t, d + oh],
                ]);
                let underside = |z: f64| h * (z + oh) / (d + 2.0 * oh);
                let (low, high) = (underside(0.0) + sink, underside(d) + sink);
                let wedge = Geometry::hull([
                    [0.0, 0.0, 0.0],
                    [w, 0.0, 0.0],
                    [0.0, 0.0, d],
                    [w, 0.0, d],
                    [0.0, low, 0.0],
                    [w, low, 0.0],
                    [0.0, high, d],
                    [w, high, d],
                ]);
                p = p
                    .element(
                        Element::new("shed_deck", slab, &self.roof_slot)
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                    )
                    .element(
                        Element::new("shed_walls", wedge, &self.wall_slot)
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                    );
            }
            RoofStyle::Mansard {
                curb_inset,
                curb_height_ratio,
            } => {
                let inset = curb_inset;
                let h_curb = h * curb_height_ratio;
                // The upper deck is hipped at equal slopes, so its ridge runs
                // along the longer side and shrinks to an apex on a square.
                let (upper_w, upper_d) = (w - 2.0 * inset, d - 2.0 * inset);
                let half = upper_w.min(upper_d) * 0.5;
                let ridge = if upper_w > upper_d {
                    vec![
                        [inset + half, h + t, d * 0.5],
                        [w - inset - half, h + t, d * 0.5],
                    ]
                } else if upper_d > upper_w {
                    vec![
                        [w * 0.5, h + t, inset + half],
                        [w * 0.5, h + t, d - inset - half],
                    ]
                } else {
                    vec![[w * 0.5, h + t, d * 0.5]]
                };
                let lower = Geometry::hull([
                    [-oh, 0.0, -oh],
                    [w + oh, 0.0, -oh],
                    [w + oh, 0.0, d + oh],
                    [-oh, 0.0, d + oh],
                    [inset, h_curb, inset],
                    [w - inset, h_curb, inset],
                    [w - inset, h_curb, d - inset],
                    [inset, h_curb, d - inset],
                ]);
                let upper = Geometry::hull(
                    [
                        [inset, h_curb, inset],
                        [w - inset, h_curb, inset],
                        [w - inset, h_curb, d - inset],
                        [inset, h_curb, d - inset],
                    ]
                    .into_iter()
                    .chain(ridge),
                );
                let break_ring = [
                    [inset - 0.04, h_curb, inset - 0.04],
                    [w - inset + 0.04, h_curb, inset - 0.04],
                    [w - inset + 0.04, h_curb, d - inset + 0.04],
                    [inset - 0.04, h_curb, d - inset + 0.04],
                ];
                p = p
                    .element(
                        Element::new("mansard_curb", lower, &self.roof_slot)
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                    )
                    .element(
                        Element::new("mansard_cap", upper, &self.roof_slot)
                            .uv(UvMode::Box)
                            .collision(Collision::Hull)
                            .standalone(),
                    )
                    .element(
                        Element::new(
                            "mansard_cornice",
                            Geometry::sweep_closed(fascia_sec, break_ring),
                            &self.trim_slot,
                        )
                        .standalone(),
                    )
                    .element(
                        Element::new(
                            "eave_fascia",
                            Geometry::sweep_closed(fascia_sec, fascia_ring),
                            &self.trim_slot,
                        )
                        .standalone(),
                    );
            }
        }

        p.build()
    }
}

fn union_all(mut solids: Vec<Geometry>) -> Geometry {
    if solids.len() == 1 {
        solids.remove(0)
    } else {
        Geometry::union_all(solids)
    }
}
