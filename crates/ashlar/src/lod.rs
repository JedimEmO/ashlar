//! Levels of detail as simplified recipes.
//!
//! A coarser level of a building is not a decimated mesh. The recipe is
//! procedural, so a simpler building is a simpler recipe: fewer segments round
//! every cylinder and revolve, the small cutters — a window reveal, a porthole,
//! a vent slot — left out so the facade texture carries them, the thin
//! elements — trim, rails, sills, props, furniture — dropped, and the interior
//! side dropped entirely. An element that glows declares itself
//! [`far`](Element::far) and stays, and an element whose own size is the
//! wrong measure declares the size it is judged by with
//! [`lod_size`](Element::lod_size). Those say where an element's levels end;
//! a [`StandIn`] says where they start, and what it replaces from there. A
//! [`LodPolicy`] says which and from what distance, and the mesher
//! evaluates the simplified parts exactly as it evaluates the authored ones, so
//! every level is a closed, correctly shaded and correctly mapped solid, and a
//! level's texture lines up with the next one's. See ADR 0006.
//!
//! # Concatenated levels
//!
//! A coarse level simplifies triangles and leaves the number of pieces almost
//! alone: a city of kits is thousands of placed elements at any distance, and a
//! renderer pays per piece. A policy with a [`cell`](LodPolicy::cell) bakes its
//! level *concatenated*: every placed piece of that level is copied into
//! building space and joined, per square cell of the building's ground plane
//! and per material binding, into one batch (see
//! [`MeshedBuilding::concatenated`](crate::MeshedBuilding::concatenated)). The
//! level then costs pieces by the area it covers, not by what stands in it, and
//! [`LodCell::Whole`] makes the whole building one cell: a skyline.
//!
//! The price is instancing. A concatenated batch is unique geometry, so in that
//! level every copy of a part is its own triangles in memory: the level's unique
//! triangles equal its drawn triangles. A level of a building that places one
//! window a thousand times stores a thousand windows. That is the trade to make
//! for a far level, where the triangles are few and the pieces are what costs,
//! and the wrong one for a near level of a repeated kit.
//!
//! ```
//! use ashlar::{Element, Geometry, LodPolicy, Part, Pose};
//! let wall = Part::builder("example:wall")
//!     .element(Element::new(
//!         "body",
//!         Geometry::cuboid([4.0, 3.0, 0.3])
//!             .subtract(Geometry::cuboid([0.2, 0.2, 0.5]).placed(Pose::at([1.0, 1.0, -0.1]))),
//!         "wall",
//!     ))
//!     .element(Element::new("sign", Geometry::cuboid([0.3, 0.1, 0.02]), "sign"))
//!     .build()?;
//! let far = LodPolicy { min_feature: 0.5, ..LodPolicy::default() };
//! let simple = wall.simplified(&far).expect("the wall survives");
//! assert_eq!(simple.elements.len(), 1, "the sign is gone");
//! assert!(simple.elements[0].geometry.cutters().is_empty(), "so is the vent");
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{Building, Element, Geometry, Part, Shape, Side, ValidationError, require};

/// How a concatenated level divides the building into batches: see
/// [`LodPolicy::cell`].
///
/// An enum rather than a side length that admits infinity, because "the whole
/// building" is a decision and not a very large number, and because RON, JSON
/// and a hand-edited ladder all agree on how to write a variant name.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LodCell {
    /// Square cells of this side, in metres, on the building's XZ plane, from
    /// the building's origin. Cell `(i, j)` holds every piece whose placed
    /// bounds' centre has `floor(x / side) == i` and `floor(z / side) == j`.
    Side(f64),
    /// One cell for the whole building, however large: the building is one
    /// batch per binding and side.
    Whole,
}

impl LodCell {
    /// Refuse a side that is not a positive, finite number of metres.
    ///
    /// Infinity is refused along with zero, negative sides and NaN, so that the
    /// whole building has one spelling, [`LodCell::Whole`], and one cell id.
    ///
    /// # Errors
    ///
    /// A [`ValidationError`] at `path` naming the side.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        match *self {
            Self::Side(side) => require(
                side.is_finite() && side > 0.0,
                path,
                &format!(
                    "a concatenation cell side must be a positive number of metres, not {side}; \
                     for one cell over the whole building use LodCell::Whole"
                ),
            ),
            Self::Whole => Ok(()),
        }
    }

    /// The cell a point on the building's plan falls in. The whole building is
    /// cell `(0, 0)`.
    #[must_use]
    pub fn of(&self, x: f64, z: f64) -> (i64, i64) {
        match *self {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a cell index of a building far smaller than 2^63 cells; `as` saturates"
            )]
            Self::Side(side) => ((x / side).floor() as i64, (z / side).floor() as i64),
            Self::Whole => (0, 0),
        }
    }
}

/// How one level of detail simplifies a building, and where it takes over.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LodPolicy {
    /// Distance in metres from the camera at which this level stops drawing
    /// and the next one starts. `None` draws to any distance, which is what
    /// the last level of a ladder usually wants.
    #[serde(default)]
    pub until: Option<f32>,
    /// Metres. An element or a union member thinner than this is left out,
    /// and so is a cutter whose opening is narrower than this. Thin is judged
    /// by the middle of a solid's three extents: the narrower side of its
    /// broadest face, which is how wide it looks from where it looks
    /// widest. A sill three metres long and twenty centimetres deep is twenty
    /// centimetres of anything at a distance, and a cutter's depth runs past
    /// the faces it opens, so a hole is its narrower side too. A dropped
    /// cutter is a hole that is no longer cut; at the distance this level
    /// draws, the material's texture carries it. An element marked
    /// [`far`](Element::far) is never dropped, nor are its union members, and
    /// an element with an [`lod_size`](Element::lod_size) is judged by that
    /// size instead of its own. A [`StandIn`] is drawn only where this is
    /// larger than its `from`, and what it replaces only where it is not.
    #[serde(default)]
    pub min_feature: f64,
    /// Multiplies the segment count of every cylinder and revolve, in
    /// `(0, 1]`. Never below [`MIN_SEGMENTS`], and never above what was
    /// authored.
    #[serde(default = "one")]
    pub segment_scale: f64,
    /// Leave out every [`Side::Interior`] element: nothing inside a building
    /// is seen from the distance a coarse level draws at.
    #[serde(default)]
    pub drop_interior: bool,
    /// Bake this level concatenated: every placed piece copied into building
    /// space and joined into one batch per cell, binding and side, so the
    /// level draws as a handful of pieces however many elements stand in it.
    /// `None`, the default, draws the level as placed pieces that share their
    /// part's meshes. See
    /// [`MeshedBuilding::concatenated`](crate::MeshedBuilding::concatenated)
    /// for how pieces are joined.
    ///
    /// The price is instancing: a joined batch is unique geometry, so in that
    /// level every placed copy of a part is its own triangles in the file and
    /// in GPU memory, and the level's unique triangles equal its drawn ones.
    /// The right trade for a far level, where the triangles are few and the
    /// pieces are what costs; the wrong one for a near level of a repeated kit.
    /// A cell's batches carry no storey. The file still carries level zero's
    /// collision proxies and portals, which a renderer may spawn whatever the
    /// levels are; a skyline clears them on the baked building before writing
    /// it. See ADR 0006, amendment of 2026-09-28.
    ///
    /// Concatenation happens after simplification, so a policy may do both:
    /// a coarse level with a cell is simplified first and then joined.
    #[serde(default)]
    pub cell: Option<LodCell>,
}

/// Where an element or an instance starts to exist on the ladder, and what it
/// replaces from there: a stand-in.
///
/// Every level-of-detail rule is written in one unit, the
/// [`min_feature`](LodPolicy::min_feature) of a level, so an element's levels
/// are a range of feature sizes. Its own size, or
/// [`lod_size`](Element::lod_size), or [`far`](Element::far) for no end, says
/// where the range ends. A stand-in says where it begins: the element exists
/// only at a level whose feature size is larger than [`from`](Self::from), so
/// never at a level that simplifies nothing, such as the authored building.
/// Whatever it [`replaces`](Self::replaces) exists only at
/// a level whose feature size is at most `from`. The two ranges meet at one
/// number, so at no level are both drawn and at every level one of them is.
///
/// On an [`Element`] the ids are elements of the same part; on an
/// [`Instance`](crate::Instance) they are instances of the same building,
/// which is how one closed shell stands in for every storey of a tower.
///
/// ```
/// use ashlar::{Element, Geometry, LodPolicy, Part, StandIn};
/// let bay = Part::builder("example:bay")
///     .element(Element::new("wall", Geometry::cuboid([4.0, 3.0, 0.3]), "wall"))
///     .element(Element::new("sill", Geometry::cuboid([1.2, 0.1, 0.2]), "stone"))
///     .element(
///         Element::new("block", Geometry::cuboid([4.0, 3.0, 0.3]), "wall")
///             .stand_in(StandIn::from_size(1.0).replacing(["wall", "sill"]))
///             .far(),
///     )
///     .build()?;
/// let ids = |level: usize| -> Vec<String> {
///     let part = bay.simplified(&LodPolicy::ladder()[level]).unwrap();
///     part.elements.into_iter().map(|e| e.id).collect()
/// };
/// assert_eq!(ids(1), ["wall"], "the sill is thin at level 1, and the block is not yet drawn");
/// assert_eq!(ids(2), ["block"]);
/// # Ok::<(), ashlar::ValidationError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandIn {
    /// Metres of feature size. A level whose
    /// [`min_feature`](LodPolicy::min_feature) is larger draws the stand-in
    /// and not what it replaces; a level whose feature size is at most this
    /// draws what it replaces and not the stand-in. Finite and zero or more.
    pub from: f64,
    /// The ids it replaces: elements of its own part for an element, instances
    /// of its own building for an instance. Empty for an element that only
    /// starts later, such as a panel that closes a door once the room behind
    /// it is no longer drawn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
    /// Whether this stand-in's shadow is the shadow of what it replaces, so a
    /// renderer may cast it at every distance in their place: see
    /// [`casting_shadow`](Self::casting_shadow). Instance stand-ins only.
    #[serde(default, skip_serializing_if = "crate::recipe::is_false")]
    pub shadow: bool,
}

impl StandIn {
    /// A stand-in drawn at every level whose feature size is larger than
    /// `metres`, replacing nothing yet.
    #[must_use]
    pub fn from_size(metres: f64) -> Self {
        Self {
            from: metres,
            replaces: Vec::new(),
            shadow: false,
        }
    }

    /// Say that this stand-in casts the shadow of the placements it replaces.
    ///
    /// The sun's shadow maps draw every caster in reach of the camera, so a
    /// city's storeys cast in full detail far past where they are drawn in
    /// it, and a street view casts tens of thousands of pieces. A closed
    /// shell standing for a tower's storeys casts nearly the shadow they do,
    /// in a few pieces. A renderer may then draw the stand-in alone into the
    /// shadow maps at every distance and let what it replaces cast nothing;
    /// `ashlar-bevy` does when the app asks it to. Leave it off for a
    /// stand-in whose shadow is not the shadow of what it replaces, such as a
    /// simplified fire escape whose landings a player stands under.
    ///
    /// Only an [`Instance`](crate::Instance) stand-in that replaces something
    /// can cast for it; validation refuses it on an element.
    #[must_use]
    pub fn casting_shadow(mut self) -> Self {
        self.shadow = true;
        self
    }

    /// Replace these ids from this stand-in's first level on.
    #[must_use]
    pub fn replacing(mut self, ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.replaces.extend(ids.into_iter().map(Into::into));
        self
    }

    /// Whether a level of `policy` draws the stand-in. A NaN feature size
    /// draws what it replaces, as the thin rule keeps an element under one.
    #[must_use]
    pub fn starts_at(&self, policy: &LodPolicy) -> bool {
        policy.min_feature > self.from
    }
}

/// The fewest segments a simplified cylinder or revolve keeps round a turn.
///
/// Twelve: twelve facets turn 30 degrees per edge, staying strictly below the
/// default 45-degree shading crease so round columns, pipes and domes remain
/// smoothly shaded at every coarse level of detail.
pub const MIN_SEGMENTS: u32 = 12;

fn one() -> f64 {
    1.0
}

impl Default for LodPolicy {
    /// The authored building, to any distance.
    fn default() -> Self {
        Self {
            until: None,
            min_feature: 0.0,
            segment_scale: 1.0,
            drop_interior: false,
            cell: None,
        }
    }
}

impl LodPolicy {
    /// The level as authored, drawn out to `until` metres.
    #[must_use]
    pub fn full(until: Option<f32>) -> Self {
        Self {
            until,
            ..Self::default()
        }
    }

    /// Whether this policy changes nothing: it simplifies nothing and draws
    /// the level as placed pieces. A policy with a [`cell`](Self::cell) is not
    /// the identity even when it simplifies nothing, because its level is drawn
    /// differently; [`simplifies`](Self::simplifies) asks about the recipe
    /// alone.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        !self.simplifies() && self.cell.is_none()
    }

    /// Whether this policy leaves anything of the recipe out or coarsens it,
    /// whatever it does with what is left.
    ///
    /// Written as "not plainly the identity" so that a NaN in either number
    /// counts as simplifying: [`Building::simplified`] runs a NaN scale down to
    /// the fewest segments, and a level zero that trusted this answer to skip
    /// simplifying would disagree with every later level of the same policy.
    #[must_use]
    pub fn simplifies(&self) -> bool {
        !(self.min_feature <= 0.0 && self.segment_scale >= 1.0 && !self.drop_interior)
    }

    /// Refuse what a content step must not bake: a concatenation cell whose
    /// side is not a positive, finite number of metres (see [`LodCell::check`]).
    ///
    /// # Errors
    ///
    /// A [`ValidationError`] at `{path}.cell`.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        match &self.cell {
            Some(cell) => cell.check(&format!("{path}.cell")),
            None => Ok(()),
        }
    }

    /// A default ladder of three levels, for buildings at the scale of the
    /// showcase's houses, kits and towers. A game tunes its own.
    ///
    /// - **Level 0, to 60 m:** as authored, inside and out.
    /// - **Level 1, to 250 m:** no interior; nothing smaller than 35 cm, which
    ///   takes the furniture, props, rivets, sills and reveals; half the
    ///   segments round.
    /// - **Level 2, beyond:** nothing smaller than 1.5 m, which leaves walls,
    ///   slabs, roofs, towers and the openings a storey is made of; a quarter
    ///   of the segments.
    ///
    /// The distances are where each level's dropped detail falls under a
    /// couple of pixels at a 60-degree field of view on a 1080p screen: a
    /// 35 cm feature is about two pixels at 250 m, and 1.5 m is about two at a
    /// kilometre.
    #[must_use]
    pub fn ladder() -> Vec<Self> {
        vec![
            Self::full(Some(60.0)),
            Self {
                until: Some(250.0),
                min_feature: 0.35,
                segment_scale: 0.5,
                drop_interior: true,
                cell: None,
            },
            Self {
                until: None,
                min_feature: 1.5,
                segment_scale: 0.25,
                drop_interior: true,
                cell: None,
            },
        ]
    }

    fn segments(&self, authored: u32) -> u32 {
        if self.segment_scale >= 1.0 {
            return authored;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive count scaled by at most one"
        )]
        let scaled = (f64::from(authored) * self.segment_scale.max(0.0)).round() as u32;
        scaled.max(MIN_SEGMENTS).min(authored)
    }

    /// Whether a solid is thinner than the feature size: the middle of its
    /// three extents. For a solid that is the narrower side of its broadest
    /// face — a rail's five centimetres, a slab's width — and for a cutter
    /// through a wall, which runs past both faces, the opening's narrower side:
    /// a vent's twenty centimetres, a door's metre.
    fn thin(&self, geometry: &Geometry) -> bool {
        self.min_feature > 0.0 && judged_size(geometry).is_none_or(|size| size < self.min_feature)
    }
}

/// The size the thin rule judges a solid by: the middle of its three placed
/// extents. `None` for a solid with no bounds, which the rule counts as thin.
///
/// A recipe that gives an element the size of another solid, as the
/// [`Floorplan`](crate::Floorplan) gives a pane its opening's, takes it from
/// here, so the two are compared with one number and go at one level.
pub(crate) fn judged_size(geometry: &Geometry) -> Option<f64> {
    geometry.placed_bounds().map(|[low, high]| {
        let mut extents = (high - low).to_array();
        extents.sort_by(f64::total_cmp);
        extents[1]
    })
}

impl Geometry {
    /// This expression with `policy` applied: segment counts scaled, and every
    /// union member and cutter thinner than the policy's feature size left out.
    /// `None` when nothing survives.
    ///
    /// The expression's own size is not judged here — an element's is, by
    /// [`Part::simplified`] — because a small solid on its own is what its
    /// caller decides to keep or drop.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "simplifies every solid shape variant"
    )]
    pub fn simplified(&self, policy: &LodPolicy) -> Option<Self> {
        let shape = match &self.shape {
            Shape::Cylinder {
                radius,
                height,
                segments,
                bevel,
            } => Shape::Cylinder {
                radius: *radius,
                height: *height,
                segments: policy.segments(*segments),
                bevel: bevel
                    .filter(|b| {
                        !(policy.min_feature > 0.0
                            && b.inset.max(b.height) * 2.0 < policy.min_feature)
                    })
                    .map(|b| b.scaled_segments(policy.segment_scale)),
            },
            Shape::Extrusion {
                profile,
                holes,
                shape_2d,
                depth,
                bevel,
            } => Shape::Extrusion {
                profile: profile.clone(),
                holes: holes.clone(),
                shape_2d: shape_2d
                    .as_ref()
                    .map(|s| s.scaled_segments(policy.segment_scale)),
                depth: *depth,
                bevel: bevel
                    .filter(|b| {
                        !(policy.min_feature > 0.0
                            && b.inset.max(b.height) * 2.0 < policy.min_feature)
                    })
                    .map(|b| b.scaled_segments(policy.segment_scale)),
            },
            Shape::Sweep {
                profile,
                shape_2d,
                path,
                spine_3d,
                closed,
                scale_end,
                twist_degrees,
            } => Shape::Sweep {
                profile: profile.clone(),
                shape_2d: shape_2d
                    .as_ref()
                    .map(|s| s.scaled_segments(policy.segment_scale)),
                path: path.clone(),
                spine_3d: spine_3d
                    .as_ref()
                    .map(|s| s.scaled_segments(policy.segment_scale)),
                closed: *closed,
                scale_end: *scale_end,
                twist_degrees: *twist_degrees,
            },
            Shape::Loft { stations, closed } => Shape::Loft {
                stations: stations
                    .iter()
                    .map(|st| st.scaled_segments(policy.segment_scale))
                    .collect(),
                closed: *closed,
            },
            Shape::Revolve {
                profile,
                shape_2d,
                segments,
                sweep,
            } => Shape::Revolve {
                profile: profile.clone(),
                shape_2d: shape_2d
                    .as_ref()
                    .map(|s| s.scaled_segments(policy.segment_scale)),
                segments: policy.segments(*segments),
                sweep: *sweep,
            },
            // The field loses its fine tooling and thin members, and the edge
            // grows as the segment counts shrink: half the segments is twice
            // the edge, a quarter of the triangles.
            Shape::Sdf { field, edge } => Shape::Sdf {
                field: field.simplified(policy.min_feature)?,
                edge: (*edge / policy.segment_scale.clamp(0.1, 1.0)).min(crate::sdf::MAX_SDF_EDGE),
            },
            // Every second row and column at half the segments, every fourth
            // at a quarter, borders kept: the same drape, coarser, so a level
            // change does not move a fold.
            Shape::Grid {
                points,
                columns,
                uvs,
                back,
            } => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a step of one to ten"
                )]
                let step = (1.0 / policy.segment_scale.clamp(0.1, 1.0)).round() as usize;
                let (points, columns, uvs, back) =
                    crate::grid::subsampled(points, *columns as usize, uvs, back, step);
                Shape::Grid {
                    points,
                    columns: u32::try_from(columns).ok()?,
                    uvs,
                    back,
                }
            }
            Shape::Difference { solid, cutters } => {
                let solid = solid.simplified(policy)?;
                let cutters: Vec<Self> = cutters
                    .iter()
                    .filter(|cutter| !policy.thin(cutter))
                    .filter_map(|cutter| cutter.simplified(policy))
                    .collect();
                if cutters.is_empty() {
                    return Some(solid.replacing(self));
                }
                Shape::Difference {
                    solid: Box::new(solid),
                    cutters,
                }
            }
            Shape::Union { solids } => {
                let mut solids: Vec<Self> = solids
                    .iter()
                    .filter(|solid| !policy.thin(solid))
                    .filter_map(|solid| solid.simplified(policy))
                    .collect();
                match solids.len() {
                    0 => return None,
                    1 => return solids.pop().map(|solid| solid.replacing(self)),
                    _ => Shape::Union { solids },
                }
            }
            Shape::Intersection { solids } => {
                // Every operand of an intersection bounds the result; dropping
                // one would enlarge the volume, so every operand simplifies in
                // place and if any operand disappears the intersection is empty.
                let mut out = Vec::with_capacity(solids.len());
                for s in solids {
                    out.push(s.simplified(policy)?);
                }
                Shape::Intersection { solids: out }
            }
            Shape::Array { solid, count, step } => {
                if policy.thin(solid) {
                    return None;
                }
                Shape::Array {
                    solid: Box::new(solid.simplified(policy)?),
                    count: *count,
                    step: *step,
                }
            }
            Shape::Mirror { solid, plane } => Shape::Mirror {
                solid: Box::new(solid.simplified(policy)?),
                plane: *plane,
            },
            Shape::Deform {
                solid,
                deformer,
                max_edge,
            } => {
                let child = solid.simplified(policy)?;
                if let crate::Deformer::SculptWobble { amplitude, .. } = *deformer
                    && policy.min_feature > 0.0
                    && amplitude * 4.0 < policy.min_feature
                {
                    return Some(child.replacing(self));
                }
                let scale = policy.segment_scale.clamp(0.1, 1.0);
                Shape::Deform {
                    solid: Box::new(child),
                    deformer: *deformer,
                    max_edge: *max_edge / scale,
                }
            }
            other => other.clone(),
        };
        Some(Self {
            shape,
            ..self.clone()
        })
    }

    /// This expression with every member and every hole kept and its segments
    /// coarsened, except an opening narrower than the policy's feature size.
    ///
    /// An opening is a cutter that carries a portal: a door or a window,
    /// wherever it sits in the expression that [`Geometry::cutters`] walks.
    /// What fills it, a pane or a leaf, is an element judged by its own size,
    /// and it goes at about the opening's size. An opening kept open after its
    /// fill is gone is a hole through the wall, so it closes at that level as
    /// it would in an element that is not kept whole.
    fn kept_whole(&self, policy: &LodPolicy) -> Option<Self> {
        self.closing_openings(policy).simplified(&LodPolicy {
            min_feature: 0.0,
            ..*policy
        })
    }

    /// This expression without the openings `policy` finds thin, walking the
    /// nodes [`Geometry::cutters`] walks.
    fn closing_openings(&self, policy: &LodPolicy) -> Self {
        let shape = match &self.shape {
            Shape::Difference { solid, cutters } => {
                let solid = solid.closing_openings(policy);
                let cutters: Vec<Self> = cutters
                    .iter()
                    .filter(|cutter| cutter.portal.is_none() || !policy.thin(cutter))
                    .cloned()
                    .collect();
                if cutters.is_empty() {
                    return solid.replacing(self);
                }
                Shape::Difference {
                    solid: Box::new(solid),
                    cutters,
                }
            }
            Shape::Union { solids } => Shape::Union {
                solids: solids.iter().map(|s| s.closing_openings(policy)).collect(),
            },
            Shape::Intersection { solids } => Shape::Intersection {
                solids: solids.iter().map(|s| s.closing_openings(policy)).collect(),
            },
            Shape::Array { solid, count, step } => Shape::Array {
                solid: Box::new(solid.closing_openings(policy)),
                count: *count,
                step: *step,
            },
            Shape::Mirror { solid, plane } => Shape::Mirror {
                solid: Box::new(solid.closing_openings(policy)),
                plane: *plane,
            },
            Shape::Deform {
                solid,
                deformer,
                max_edge,
            } => Shape::Deform {
                solid: Box::new(solid.closing_openings(policy)),
                deformer: *deformer,
                max_edge: *max_edge,
            },
            _ => return self.clone(),
        };
        Self {
            shape,
            ..self.clone()
        }
    }

    /// This expression moved by `pose`, after the placement it already has:
    /// what a wrapping node's pose does to the one child that replaces it.
    /// This geometry standing in for `parent`, which simplified down to it:
    /// under the parent's pose, and wearing the parent's cutter slot and portal
    /// when it has none of its own. A door cutter that was a union of a frame
    /// and a leaf and lost the leaf is still the door, in the door's slot.
    fn replacing(mut self, parent: &Self) -> Self {
        self.pose = parent.pose.compose(self.pose);
        if self.cut_slot.is_none() {
            self.cut_slot.clone_from(&parent.cut_slot);
        }
        if self.portal.is_none() {
            self.portal.clone_from(&parent.portal);
        }
        self
    }
}

impl Part {
    /// This part with `policy` applied to every element; see
    /// [`Geometry::simplified`]. An element is dropped when it is interior and
    /// the policy drops the interior, when it is thinner than the
    /// policy's feature size, or when nothing of its geometry survives.
    /// Sockets are kept. `None` when no element survives.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "simplifies every solid shape variant"
    )]
    pub fn simplified(&self, policy: &LodPolicy) -> Option<Self> {
        // What a stand-in drawn at this level replaces is not drawn here.
        let replaced: BTreeSet<&str> = self
            .elements
            .iter()
            .filter_map(|element| element.stand_in.as_ref())
            .filter(|stand_in| stand_in.starts_at(policy))
            .flat_map(|stand_in| stand_in.replaces.iter().map(String::as_str))
            .collect();
        let elements: Vec<Element> = self
            .elements
            .iter()
            .filter(|element| {
                element
                    .stand_in
                    .as_ref()
                    .is_none_or(|stand_in| stand_in.starts_at(policy))
                    && !replaced.contains(element.id.as_str())
            })
            .filter(|element| !(policy.drop_interior && element.side == Side::Interior))
            .filter(|element| match element.lod_size {
                // Kept unless plainly smaller, so a NaN feature size keeps it
                // as the thin rule does.
                Some(size) => size.partial_cmp(&policy.min_feature) != Some(Ordering::Less),
                None => element.far || !policy.thin(&element.geometry),
            })
            .filter_map(|element| {
                // A far, sized or stand-in element keeps every member and
                // every hole but an opening its fill no longer fills; only its
                // segments coarsen.
                let geometry =
                    if element.far || element.lod_size.is_some() || element.stand_in.is_some() {
                        element.geometry.kept_whole(policy)?
                    } else {
                        element.geometry.simplified(policy)?
                    };
                // The level is plain: its stand-ins are elements like any
                // other, and what they replaced is gone.
                Some(Element {
                    geometry,
                    stand_in: None,
                    ..element.clone()
                })
            })
            .collect();
        (!elements.is_empty()).then(|| Self {
            elements,
            ..self.clone()
        })
    }
}

impl Building {
    /// This building with `policy` applied to every part; see
    /// [`Part::simplified`].
    ///
    /// A part nothing of which survives is removed, and so are the instances
    /// that placed it. Every surviving instance keeps the pose it was resolved
    /// to, with its attachment cleared — the part it was attached to may be
    /// gone — and only the slot overrides its simplified part still uses.
    /// Merge groups, rooms and the palette are kept, so a merged building
    /// stays merged and a room keeps its storey.
    ///
    /// `Ok(None)` when nothing survives: a lamp post has no level past the
    /// distance at which everything in it is smaller than `min_feature`, and a
    /// baked level for it is simply empty.
    ///
    /// # Errors
    ///
    /// If the simplified recipe does not validate, which would be a bug in the
    /// simplification rather than something content can cause.
    pub fn simplified(&self, policy: &LodPolicy) -> Result<Option<Self>, ValidationError> {
        let mut recipe = self.recipe().clone();
        // Instance stand-ins first: one drawn here takes the place of what it
        // replaces, one not yet drawn is left out, and the level is plain.
        let replaced: BTreeSet<String> = recipe
            .instances
            .iter()
            .filter_map(|instance| instance.stand_in.as_ref())
            .filter(|stand_in| stand_in.starts_at(policy))
            .flat_map(|stand_in| stand_in.replaces.iter().cloned())
            .collect();
        recipe.instances.retain(|instance| {
            instance
                .stand_in
                .as_ref()
                .is_none_or(|stand_in| stand_in.starts_at(policy))
                && !replaced.contains(&instance.id)
        });
        for instance in &mut recipe.instances {
            instance.stand_in = None;
        }
        let used: BTreeSet<&str> = recipe.instances.iter().map(|i| i.part.as_str()).collect();
        let parts: Vec<Part> = recipe
            .parts
            .iter()
            .filter(|part| used.contains(part.id.as_str()))
            .filter_map(|part| part.simplified(policy))
            .collect();
        let slots = |part: &str| -> BTreeSet<String> {
            parts
                .iter()
                .find(|p| p.id == part)
                .map(|p| {
                    p.elements
                        .iter()
                        .flat_map(|e| e.slots().map(str::to_owned).collect::<Vec<_>>())
                        .collect()
                })
                .unwrap_or_default()
        };
        let kept: BTreeSet<String> = parts.iter().map(|p| p.id.clone()).collect();
        recipe
            .instances
            .retain(|instance| kept.contains(&instance.part));
        let kept_instances: BTreeSet<String> =
            recipe.instances.iter().map(|i| i.id.clone()).collect();
        recipe.mounts.retain(|mount| {
            mount
                .socket
                .as_deref()
                .and_then(|anchor| anchor.split_once(':'))
                .is_none_or(|(inst, _)| kept_instances.contains(inst))
        });
        for instance in &mut recipe.instances {
            instance.attach = None;
            let used = slots(&instance.part);
            instance.materials.retain(|slot, _| used.contains(slot));
        }
        recipe.parts = parts;
        if recipe.instances.is_empty() {
            return Ok(None);
        }
        recipe.build().map(Some)
    }
}
