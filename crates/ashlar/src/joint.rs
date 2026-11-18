//! Joints: the frames a part's elements turn, slide or sway about.
//!
//! A [`Joint`] belongs to a [`Part`](crate::Part), and an
//! [`Element`](crate::Element) names the joint it moves with. Every placement
//! of the part gets its own joint at run time, so a door part placed twice is
//! two doors. Position zero is the geometry as authored, and for a door, a gate
//! or a slider that is shut.
//!
//! The joint is data. Nothing here moves anything: a cooked file stores a
//! jointed element's mesh in its joint's frame, and a renderer drives it.
//!
//! ```
//! use ashlar::{Axis, Joint, Pose, glam::DVec3};
//! use std::f64::consts::FRAC_PI_2;
//!
//! // A door hung on a post at x = 1, opening a quarter turn about Y.
//! let hinge = Joint::hinge("leaf", Pose::at([1.0, 0.0, 0.0]), Axis::Y, [0.0, FRAC_PI_2]);
//! // The free edge of the leaf, two metres along X in part space, swings round to -Z.
//! let edge = hinge.pose_at(FRAC_PI_2).compose(hinge.frame.inverse());
//! assert!(edge.transform_point(DVec3::new(2.0, 0.0, 0.0)).abs_diff_eq(DVec3::new(1.0, 0.0, -1.0), 1e-12));
//! ```
use glam::DQuat;
use serde::{Deserialize, Serialize};

use crate::{Axis, Pose, ValidationError, name, require};

/// The largest angle a swing reaches at wind weight one under the default wind.
pub const SWAY_MAX_ANGLE: f64 = 0.35;

/// How far from a joint's pivot, in metres, the cook looks for a portal the
/// joint shuts.
pub const CLOSES_REACH: f64 = 2.0;

/// The longest travel a slider may declare, in metres.
const SLIDER_SPAN: f64 = 50.0;

/// The fastest a rotor may spin, in radians a second.
const ROTOR_SPEED: f64 = 20.0;

/// What a joint lets its elements do relative to the rest of their part.
///
/// Non-exhaustive: a further kind of joint would not break an existing match.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub enum JointKind {
    /// Turns about `axis` of the joint frame, between `limits` radians.
    ///
    /// `limits[0] <= 0.0 <= limits[1]`, `limits[0] < limits[1]`, and the span
    /// is at most a whole turn.
    Hinge {
        /// The axis of the joint frame it turns about.
        axis: Axis,
        /// The least and greatest angle, in radians.
        limits: [f64; 2],
    },
    /// Slides along `axis` of the joint frame, between `range` metres.
    ///
    /// `range[0] <= 0.0 <= range[1]`, `range[0] < range[1]`, and the span is at
    /// most 50 m.
    Slider {
        /// The axis of the joint frame it slides along.
        axis: Axis,
        /// The least and greatest offset, in metres.
        range: [f64; 2],
    },
    /// Turns about `axis` without limit, at `speed` radians a second once
    /// spawned. The sign is the direction, and `|speed|` is at most 20.
    Rotor {
        /// The axis of the joint frame it turns about.
        axis: Axis,
        /// Radians a second.
        speed: f64,
    },
    /// Sways in the wind about the joint frame's +X axis, the rod it hangs
    /// from, with -Y down. The vertex shader draws it; nothing on the CPU
    /// moves it.
    ///
    /// `max_angle` is in `(0, SWAY_MAX_ANGLE]`. A rigid swing turns as one
    /// piece; a flexing one bends, its angle growing from zero at the pivot to
    /// `max_angle` at its lowest vertex.
    Swing {
        /// The angle at full weight under the default wind, in radians.
        max_angle: f64,
        /// Whether the piece bends rather than swinging rigidly.
        flex: bool,
    },
}

impl JointKind {
    /// The motion at `position`, in the joint frame: a rotation about the axis
    /// by `position` radians for a hinge or a rotor, a translation along it by
    /// `position` metres for a slider, and the identity for a swing.
    pub fn motion(&self, position: f64) -> Pose {
        match *self {
            Self::Hinge { axis, .. } | Self::Rotor { axis, .. } => {
                Pose::default().rotated(DQuat::from_axis_angle(axis.unit(), position))
            }
            Self::Slider { axis, .. } => Pose {
                translation: axis.unit() * position,
                rotation: DQuat::IDENTITY,
            },
            Self::Swing { .. } => Pose::default(),
        }
    }

    /// The least and greatest position of a hinge or a slider; `None` for a
    /// rotor or a swing, which have none.
    #[must_use]
    pub fn limits(&self) -> Option<[f64; 2]> {
        match *self {
            Self::Hinge { limits, .. } => Some(limits),
            Self::Slider { range, .. } => Some(range),
            Self::Rotor { .. } | Self::Swing { .. } => None,
        }
    }

    /// Whether the joint can shut a portal: a hinge or a slider can, since
    /// each has a position zero it comes back to.
    #[must_use]
    pub fn shuts(&self) -> bool {
        matches!(self, Self::Hinge { .. } | Self::Slider { .. })
    }

    /// The bounds each kind declares, refused at `path`.
    fn validate(&self, path: &str) -> Result<(), ValidationError> {
        match *self {
            Self::Hinge { limits, .. } => span(limits, std::f64::consts::TAU, "radians", path),
            Self::Slider { range, .. } => span(range, SLIDER_SPAN, "metres", path),
            Self::Rotor { speed, .. } => require(
                speed.is_finite() && speed.abs() <= ROTOR_SPEED,
                path,
                &format!(
                    "a rotor spins at a finite speed of at most {ROTOR_SPEED} radians a second either way, not {speed}"
                ),
            ),
            Self::Swing { max_angle, .. } => require(
                max_angle.is_finite() && max_angle > 0.0 && max_angle <= SWAY_MAX_ANGLE,
                path,
                &format!(
                    "a swing's largest angle is more than zero and at most {SWAY_MAX_ANGLE} radians, not {max_angle}"
                ),
            ),
        }
    }
}

/// Limits that hold zero, are not empty, and span at most `most`.
fn span(limits: [f64; 2], most: f64, unit: &str, path: &str) -> Result<(), ValidationError> {
    let [low, high] = limits;
    require(
        low.is_finite()
            && high.is_finite()
            && low <= 0.0
            && high >= 0.0
            && low < high
            && high - low <= most,
        path,
        &format!(
            "limits are finite, hold zero, are not empty and span at most {most} {unit}, not [{low}, {high}]"
        ),
    )
}

/// One joint of a part: a frame, what it allows, where it starts and what it
/// shuts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    /// Unique within the part.
    pub id: String,
    /// The pivot and axes, in part space.
    pub frame: Pose,
    /// What the joint allows.
    pub kind: JointKind,
    /// Where a spawned building puts it, in radians or metres. Zero is the
    /// authored geometry. A hinge or a slider starts within its limits, a
    /// rotor at any finite angle, and a swing at zero.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub initial: f64,
    /// The portal ids this joint shuts while it stands at zero: a
    /// [`Geometry::portal`](crate::Geometry::portal) id, or a
    /// [`DoorSpec`](crate::DoorSpec) or [`WindowSpec`](crate::WindowSpec) id.
    /// A hinge or a slider only.
    ///
    /// The cook resolves each id to the nearest placed portal of that id
    /// within [`CLOSES_REACH`] of the pivot, and refuses one with none there.
    /// Validation cannot, because a coarse level closes openings and drops
    /// their portals.
    ///
    /// The portal culler never hides the elements of a joint that closes a
    /// portal, whatever zone they are in. Shut, a door in room A is what
    /// fills the doorway seen from room B, and room A is out of view from B,
    /// so its zone alone would hide the door with the room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closes: Vec<String>,
}

impl Joint {
    fn new(id: impl Into<String>, frame: Pose, kind: JointKind) -> Self {
        Self {
            id: id.into(),
            frame,
            kind,
            initial: 0.0,
            closes: Vec::new(),
        }
    }

    /// A hinge about `axis` of `frame`, between `limits` radians.
    pub fn hinge(id: impl Into<String>, frame: Pose, axis: Axis, limits: [f64; 2]) -> Self {
        Self::new(id, frame, JointKind::Hinge { axis, limits })
    }

    /// A slider along `axis` of `frame`, between `range` metres.
    pub fn slider(id: impl Into<String>, frame: Pose, axis: Axis, range: [f64; 2]) -> Self {
        Self::new(id, frame, JointKind::Slider { axis, range })
    }

    /// A rotor about `axis` of `frame`, spinning at `speed` radians a second.
    pub fn rotor(id: impl Into<String>, frame: Pose, axis: Axis, speed: f64) -> Self {
        Self::new(id, frame, JointKind::Rotor { axis, speed })
    }

    /// A rigid swing hanging from the +X axis of `frame`, at most `max_angle`
    /// radians; [`flexing`](Self::flexing) makes it bend.
    pub fn swing(id: impl Into<String>, frame: Pose, max_angle: f64) -> Self {
        Self::new(
            id,
            frame,
            JointKind::Swing {
                max_angle,
                flex: false,
            },
        )
    }

    /// Make a swing bend, its angle growing with depth below the pivot. Does
    /// nothing to any other kind.
    #[must_use]
    pub fn flexing(mut self) -> Self {
        if let JointKind::Swing { flex, .. } = &mut self.kind {
            *flex = true;
        }
        self
    }

    /// Start a spawned building's joint at `position` rather than at zero.
    #[must_use]
    pub fn starting_at(mut self, position: f64) -> Self {
        self.initial = position;
        self
    }

    /// Shut the portal with id `portal` while the joint stands at zero.
    #[must_use]
    pub fn closing(mut self, portal: impl Into<String>) -> Self {
        self.closes.push(portal.into());
        self
    }

    /// Where the joint's elements stand in part space at `position`:
    /// `frame ∘ kind.motion(position)`. A part-space point of a jointed
    /// element is placed by this composed with `frame.inverse()`.
    pub fn pose_at(&self, position: f64) -> Pose {
        self.frame.compose(self.kind.motion(position))
    }

    /// Check the joint on its own, every rule addressed under `path`, which
    /// names the joint as `parts[p].joints[j]`.
    pub(crate) fn validate(&self, path: &str) -> Result<(), ValidationError> {
        name(&self.id, &format!("{path}.id"))?;
        self.frame.validate(&format!("{path}.frame"))?;
        self.kind.validate(&format!("{path}.kind"))?;
        let initial = format!("{path}.initial");
        require(
            self.initial.is_finite(),
            &initial,
            &format!("a joint starts at a finite position, not {}", self.initial),
        )?;
        if let Some([low, high]) = self.kind.limits() {
            require(
                (low..=high).contains(&self.initial),
                &initial,
                &format!(
                    "a joint starts within its limits [{low}, {high}], not at {}",
                    self.initial
                ),
            )?;
        }
        if matches!(self.kind, JointKind::Swing { .. }) {
            require(
                is_zero(&self.initial),
                &initial,
                "a swing is drawn by the wind alone and starts at zero",
            )?;
        }
        let closes = format!("{path}.closes");
        for portal in &self.closes {
            name(portal, &closes)?;
        }
        require(
            self.closes.is_empty() || self.kind.shuts(),
            &closes,
            "only a hinge or a slider comes back to zero and shuts a portal",
        )
    }
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    reason = "serde dictates the signature, and only an exact zero is left out"
)]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}
