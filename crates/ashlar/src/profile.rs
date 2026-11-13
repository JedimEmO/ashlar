//! Semantic, serialisable 2D curve, arch, corner-fillet, and shell-offset AST.
//!
//! Storing structured 2D contour primitives (`Profile2D`) rather than eagerly
//! flattening point loops at authoring time serves two purposes:
//!
//! 1. **Ergonomic asset authoring**: rounded rectangles, fluted column shafts,
//!    Romanesque/Gothic pointed/ogee arches, Bézier mouldings, per-corner
//!    fillets/chamfers, and inward/outward hollow shells are single expressions.
//! 2. **Editor & LOD readiness**: every control point, fillet radius, arch rise,
//!    and shell thickness survives RON round-tripping for interactive editing,
//!    and curve subdivision scales cleanly with [`LodPolicy`](crate::LodPolicy).

use std::f64::consts::{PI, TAU};

use glam::DVec2;
use serde::{Deserialize, Serialize};

use crate::retriangulate::{point_in_polygon_2d, signed_area_2d};
use crate::{ValidationError, require};

/// Corner treatment on a vertex of a [`ProfileShape::Polygon`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum CornerStyle {
    /// Unmodified sharp vertex.
    #[default]
    Sharp,
    /// Planar bevel cutting back `distance` metres along both incident edges.
    Chamfer {
        /// Positive setback distance along each incident edge in metres.
        distance: f64,
    },
    /// Tangent circular arc of `radius` metres subdivided into `segments` chords.
    Fillet {
        /// Positive arc radius in metres.
        radius: f64,
        /// Chord subdivision count (`>= 1`).
        segments: u32,
    },
}

impl CornerStyle {
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde skip_serializing_if predicate signature"
    )]
    fn is_sharp(&self) -> bool {
        matches!(self, Self::Sharp)
    }
}

/// One 2D polygon vertex with an optional corner fillet or chamfer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corner2D {
    /// Vertex `[x, y]` coordinates in metres.
    pub point: [f64; 2],
    /// Optional bevel or tangent arc at this corner.
    #[serde(default, skip_serializing_if = "CornerStyle::is_sharp")]
    pub style: CornerStyle,
}

impl Corner2D {
    /// Sharp corner at `point`.
    #[must_use]
    pub const fn sharp(point: [f64; 2]) -> Self {
        Self {
            point,
            style: CornerStyle::Sharp,
        }
    }

    /// Chamfered corner cutting back `distance` metres on each adjacent edge.
    #[must_use]
    pub const fn chamfer(point: [f64; 2], distance: f64) -> Self {
        Self {
            point,
            style: CornerStyle::Chamfer { distance },
        }
    }

    /// Filleted corner of `radius` metres with `segments` chord subdivisions.
    #[must_use]
    pub const fn fillet(point: [f64; 2], radius: f64, segments: u32) -> Self {
        Self {
            point,
            style: CornerStyle::Fillet { radius, segments },
        }
    }
}

/// One segment of a closed [`ProfileShape::Path`] contour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Segment2D {
    /// Straight segment to `to`.
    Line {
        /// Segment endpoint `[x, y]`.
        to: [f64; 2],
    },
    /// Circular arc to `to` parameterised by CAD `bulge = tan(sweep_angle / 4)`.
    ///
    /// Positive `bulge` sweeps counter-clockwise (`+1.0` = CCW semicircle);
    /// negative sweeps clockwise; `0.0` degenerates to a straight line.
    Arc {
        /// Endpoint `[x, y]`.
        to: [f64; 2],
        /// `tan(theta / 4)` arc bulge.
        bulge: f64,
        /// Chord subdivision count (`>= 2`).
        steps: u32,
    },
    /// Quadratic Bézier curve to `to` with one off-curve `control` point.
    QuadBezier {
        /// Control point `[x, y]`.
        control: [f64; 2],
        /// Endpoint `[x, y]`.
        to: [f64; 2],
        /// Subdivision count (`>= 2`).
        steps: u32,
    },
    /// Cubic Bézier curve to `to` with two off-curve control points.
    CubicBezier {
        /// First control point `[x, y]`.
        control1: [f64; 2],
        /// Second control point `[x, y]`.
        control2: [f64; 2],
        /// Endpoint `[x, y]`.
        to: [f64; 2],
        /// Subdivision count (`>= 2`).
        steps: u32,
    },
}

/// Crown geometry of a parametric [`ProfileShape::Arch`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ArchStyle {
    /// Single-centred circular/segmental Romanesque arch (`rise <= width * 0.5`).
    #[default]
    Round,
    /// Two-centred Gothic pointed arch (Drop, Equilateral, or Lancet depending
    /// on `rise / width`, tangent to vertical jambs at the springing line;
    /// `rise >= width * 0.5`).
    Pointed,
    /// Inflected S-curve Venetian / Flamboyant Gothic ogee crown.
    Ogee,
}

/// Corner join rule when applying a signed 2D contour offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum JoinStyle2D {
    /// Extend adjacent offset edges to their miter intersection up to `limit`,
    /// falling back to a flat bevel on acute spikes.
    Miter {
        /// Maximum ratio of miter distance to `|offset|` (`>= 1.0`).
        limit: f64,
    },
    /// Flat chamfer join across convex expanding corners.
    #[default]
    Bevel,
    /// Circular arc join with `segments` steps across convex expanding corners.
    Round {
        /// Arc chord count (`>= 2`).
        segments: u32,
    },
}

/// Semantic 2D contour primitive before offset or hollowing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ProfileShape {
    /// Polygon with optional per-vertex fillets or chamfers.
    Polygon {
        /// Ordered unclosed corner loop (`>= 3` vertices).
        corners: Vec<Corner2D>,
    },
    /// Piecewise curve path implicitly closed back to `start`.
    Path {
        /// Starting point `[x, y]`.
        start: [f64; 2],
        /// Contiguous curve/line segments.
        segments: Vec<Segment2D>,
    },
    /// Axis-aligned rectangle with optional uniform corner fillet radius.
    Rect {
        /// Positive `[width, height]` in metres.
        size: [f64; 2],
        /// When `true`, centred on `[0, 0]`; when `false`, `[0, 0]..size`.
        #[serde(default, skip_serializing_if = "is_false")]
        centered: bool,
        /// Optional uniform fillet radius (`0.0` = sharp rectangle).
        #[serde(default, skip_serializing_if = "is_zero")]
        corner_radius: f64,
        /// Chord subdivisions per rounded corner when `corner_radius > 0.0`.
        #[serde(
            default = "default_corner_segments",
            skip_serializing_if = "is_default_corner_segments"
        )]
        corner_segments: u32,
    },
    /// Circle centred at `[0, 0]`.
    Circle {
        /// Positive radius in metres.
        radius: f64,
        /// Circumference segment count (`>= 3`).
        segments: u32,
    },
    /// Axis-aligned ellipse centred at `[0, 0]`.
    Ellipse {
        /// Positive `[rx, ry]` semi-axes in metres.
        radii: [f64; 2],
        /// Circumference segment count (`>= 4`).
        segments: u32,
    },
    /// Regular `sides`-gon inscribed in `radius` around `[0, 0]`.
    RegularPolygon {
        /// Positive circumradius in metres.
        radius: f64,
        /// Polygon side count (`>= 3`).
        sides: u32,
    },
    /// Alternating `outer_radius` / `inner_radius` star around `[0, 0]`.
    Star {
        /// Outer tip radius in metres.
        outer_radius: f64,
        /// Inner valley radius in metres (`0 < inner_radius < outer_radius`).
        inner_radius: f64,
        /// Number of outer star tips (`>= 3`).
        points: u32,
    },
    /// Classical fluted column / gear cross-section around `[0, 0]`.
    FlutedCircle {
        /// Outer fillet radius in metres.
        radius: f64,
        /// Radial depth of each concave flute (`0 < flute_depth < radius * 0.5`).
        flute_depth: f64,
        /// Number of flutes around the circumference (`>= 3`).
        flutes: u32,
        /// Subdivisions per flute period (`>= 3`).
        segments_per_flute: u32,
    },
    /// Architectural opening / rib / panel silhouette centred on `X = 0` with
    /// flat base at `Y = 0`, vertical jambs to `wall_height`, and a `rise` crown.
    Arch {
        /// Full horizontal span in metres (`X in [-width/2, +width/2]`).
        width: f64,
        /// Vertical jamb height before springing (`>= 0.0`).
        wall_height: f64,
        /// Crown rise above `wall_height` (`> 0.0`).
        rise: f64,
        /// Arch crown geometry (`Round`, `Pointed`, or `Ogee`).
        #[serde(default)]
        style: ArchStyle,
        /// Crown subdivision count (`>= 4`).
        segments: u32,
    },
}

/// Declarative 2D profile with optional offset, hollow shell thickness, and
/// semantic interior hole contours.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[must_use]
pub struct Profile2D {
    /// Base 2D contour shape.
    pub shape: ProfileShape,
    /// Optional translation `[dx, dy]` applied in profile space.
    #[serde(default, skip_serializing_if = "is_zero_vec2")]
    pub origin_offset: [f64; 2],
    /// Signed contour offset in metres (`> 0` expands outward, `< 0` shrinks inward).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    /// Corner join style used when `offset != 0.0` or `shell_thickness.is_some()`.
    #[serde(default, skip_serializing_if = "is_default_join")]
    pub join: JoinStyle2D,
    /// Optional inward wall thickness in metres (`> 0.0`), automatically
    /// emitting an inner hole contour offset inward by `shell_thickness`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_thickness: Option<f64>,
    /// Additional semantic interior hole contours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Profile2D>,
}

/// Concrete evaluated outer contour and interior hole rings ready for meshing.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedProfile2D {
    /// Counter-clockwise outer boundary (`>= 3` strictly non-collinear points).
    pub outer: Vec<[f64; 2]>,
    /// Disjoint interior hole boundaries strictly inside `outer`.
    pub holes: Vec<Vec<[f64; 2]>>,
}

fn default_corner_segments() -> u32 {
    4
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde skip predicate")]
fn is_default_corner_segments(v: &u32) -> bool {
    *v == 4
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde skip predicate")]
fn is_false(v: &bool) -> bool {
    !*v
}

#[cfg_attr(
    target_pointer_width = "64",
    expect(clippy::trivially_copy_pass_by_ref, reason = "serde skip predicate")
)]
fn is_zero(v: &f64) -> bool {
    v.abs() < f64::EPSILON
}

fn is_zero_vec2(v: &[f64; 2]) -> bool {
    v[0].abs() < f64::EPSILON && v[1].abs() < f64::EPSILON
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde skip predicate")]
fn is_default_join(join: &JoinStyle2D) -> bool {
    matches!(join, JoinStyle2D::Bevel)
}

impl Profile2D {
    fn from_shape(shape: ProfileShape) -> Self {
        Self {
            shape,
            origin_offset: [0.0, 0.0],
            offset: 0.0,
            join: JoinStyle2D::Miter { limit: 2.5 },
            shell_thickness: None,
            holes: Vec::new(),
        }
    }

    /// Build a sharp polygon from `[x, y]` coordinates.
    pub fn polygon(points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        Self::from_shape(ProfileShape::Polygon {
            corners: points.into_iter().map(Corner2D::sharp).collect(),
        })
    }

    /// Build a polygon with explicit per-corner fillets or chamfers.
    pub fn corners(corners: impl IntoIterator<Item = Corner2D>) -> Self {
        Self::from_shape(ProfileShape::Polygon {
            corners: corners.into_iter().collect(),
        })
    }

    /// Build a piecewise line/arc/Bézier contour starting at `start` and
    /// closing back to `start`.
    pub fn path(start: [f64; 2], segments: impl IntoIterator<Item = Segment2D>) -> Self {
        Self::from_shape(ProfileShape::Path {
            start,
            segments: segments.into_iter().collect(),
        })
    }

    /// Axis-aligned rectangle `[0, 0]..size`.
    pub fn rect(size: [f64; 2]) -> Self {
        Self::from_shape(ProfileShape::Rect {
            size,
            centered: false,
            corner_radius: 0.0,
            corner_segments: 4,
        })
    }

    /// Centred axis-aligned rectangle `[-w/2..w/2, -h/2..h/2]`.
    pub fn centered_rect(size: [f64; 2]) -> Self {
        Self::from_shape(ProfileShape::Rect {
            size,
            centered: true,
            corner_radius: 0.0,
            corner_segments: 4,
        })
    }

    /// Centred rounded rectangle with `corner_radius` and `corner_segments`.
    pub fn rounded_rect(size: [f64; 2], corner_radius: f64, corner_segments: u32) -> Self {
        Self::from_shape(ProfileShape::Rect {
            size,
            centered: true,
            corner_radius,
            corner_segments,
        })
    }

    /// Circle centred at `[0, 0]`.
    pub fn circle(radius: f64, segments: u32) -> Self {
        Self::from_shape(ProfileShape::Circle { radius, segments })
    }

    /// Ellipse centred at `[0, 0]` with semi-axes `radii`.
    pub fn ellipse(radii: [f64; 2], segments: u32) -> Self {
        Self::from_shape(ProfileShape::Ellipse { radii, segments })
    }

    /// Regular `sides`-gon around `[0, 0]`.
    pub fn regular_polygon(radius: f64, sides: u32) -> Self {
        Self::from_shape(ProfileShape::RegularPolygon { radius, sides })
    }

    /// Star contour with `points` outer tips around `[0, 0]`.
    pub fn star(outer_radius: f64, inner_radius: f64, points: u32) -> Self {
        Self::from_shape(ProfileShape::Star {
            outer_radius,
            inner_radius,
            points,
        })
    }

    /// Classical fluted column / gear contour around `[0, 0]`.
    pub fn fluted_circle(
        radius: f64,
        flute_depth: f64,
        flutes: u32,
        segments_per_flute: u32,
    ) -> Self {
        Self::from_shape(ProfileShape::FlutedCircle {
            radius,
            flute_depth,
            flutes,
            segments_per_flute,
        })
    }

    /// Architectural arch silhouette (`Round`, `Pointed`, or `Ogee`) spanning
    /// `[-width/2, +width/2]` from `Y = 0` to `wall_height + rise`.
    pub fn arch(width: f64, wall_height: f64, rise: f64, style: ArchStyle, segments: u32) -> Self {
        Self::from_shape(ProfileShape::Arch {
            width,
            wall_height,
            rise,
            style,
            segments,
        })
    }

    /// Apply a uniform fillet `(radius, segments)` to every corner of a
    /// [`ProfileShape::Polygon`].
    pub fn with_fillet_all(mut self, radius: f64, segments: u32) -> Self {
        if let ProfileShape::Polygon { corners } = &mut self.shape {
            for corner in corners {
                corner.style = CornerStyle::Fillet { radius, segments };
            }
        }
        self
    }

    /// Apply a uniform planar chamfer `distance` to every corner of a
    /// [`ProfileShape::Polygon`].
    pub fn with_chamfer_all(mut self, distance: f64) -> Self {
        if let ProfileShape::Polygon { corners } = &mut self.shape {
            for corner in corners {
                corner.style = CornerStyle::Chamfer { distance };
            }
        }
        self
    }

    /// Translate the profile in 2D by `delta`.
    pub fn translated(mut self, delta: [f64; 2]) -> Self {
        self.origin_offset = [
            self.origin_offset[0] + delta[0],
            self.origin_offset[1] + delta[1],
        ];
        self
    }

    /// Expand (`delta > 0`) or shrink (`delta < 0`) the outer contour by `delta` metres.
    pub fn offset_by(mut self, delta: f64) -> Self {
        self.offset = delta;
        self
    }

    /// Set the corner join style used by [`offset_by`](Self::offset_by) and
    /// [`hollow`](Self::hollow).
    pub fn with_join(mut self, join: JoinStyle2D) -> Self {
        self.join = join;
        self
    }

    /// Carve an automatic inward-offset interior hole leaving wall `thickness` metres.
    pub fn hollow(mut self, thickness: f64) -> Self {
        self.shell_thickness = Some(thickness);
        self
    }

    /// Add an explicit semantic interior hole contour.
    pub fn with_hole(mut self, hole: Profile2D) -> Self {
        self.holes.push(hole);
        self
    }

    /// Return a LOD-scaled copy with curve subdivision counts multiplied by
    /// `segment_scale` (`(0, 1]`).
    #[allow(
        clippy::too_many_lines,
        reason = "scales curve subdivision counts across every 2D shape variant"
    )]
    pub fn scaled_segments(&self, segment_scale: f64) -> Self {
        if segment_scale >= 1.0 {
            return self.clone();
        }
        let scale = |n: u32, min_n: u32| -> u32 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "bounded positive segment count scaled by <= 1.0"
            )]
            let s = (f64::from(n) * segment_scale.max(0.0)).round() as u32;
            s.max(min_n).min(n)
        };
        let shape = match &self.shape {
            ProfileShape::Polygon { corners } => ProfileShape::Polygon {
                corners: corners
                    .iter()
                    .map(|c| Corner2D {
                        point: c.point,
                        style: match c.style {
                            CornerStyle::Fillet { radius, segments } => CornerStyle::Fillet {
                                radius,
                                segments: scale(segments, 1),
                            },
                            other => other,
                        },
                    })
                    .collect(),
            },
            ProfileShape::Path { start, segments } => ProfileShape::Path {
                start: *start,
                segments: segments
                    .iter()
                    .map(|seg| match *seg {
                        Segment2D::Line { to } => Segment2D::Line { to },
                        Segment2D::Arc { to, bulge, steps } => Segment2D::Arc {
                            to,
                            bulge,
                            steps: scale(steps, 2),
                        },
                        Segment2D::QuadBezier { control, to, steps } => Segment2D::QuadBezier {
                            control,
                            to,
                            steps: scale(steps, 2),
                        },
                        Segment2D::CubicBezier {
                            control1,
                            control2,
                            to,
                            steps,
                        } => Segment2D::CubicBezier {
                            control1,
                            control2,
                            to,
                            steps: scale(steps, 2),
                        },
                    })
                    .collect(),
            },
            ProfileShape::Rect {
                size,
                centered,
                corner_radius,
                corner_segments,
            } => ProfileShape::Rect {
                size: *size,
                centered: *centered,
                corner_radius: *corner_radius,
                corner_segments: scale(*corner_segments, 1),
            },
            ProfileShape::Circle { radius, segments } => ProfileShape::Circle {
                radius: *radius,
                segments: scale(*segments, 8),
            },
            ProfileShape::Ellipse { radii, segments } => ProfileShape::Ellipse {
                radii: *radii,
                segments: scale(*segments, 8),
            },
            ProfileShape::RegularPolygon { radius, sides } => ProfileShape::RegularPolygon {
                radius: *radius,
                sides: *sides,
            },
            ProfileShape::Star {
                outer_radius,
                inner_radius,
                points,
            } => ProfileShape::Star {
                outer_radius: *outer_radius,
                inner_radius: *inner_radius,
                points: *points,
            },
            ProfileShape::FlutedCircle {
                radius,
                flute_depth,
                flutes,
                segments_per_flute,
            } => ProfileShape::FlutedCircle {
                radius: *radius,
                flute_depth: *flute_depth,
                flutes: *flutes,
                segments_per_flute: scale(*segments_per_flute, 2),
            },
            ProfileShape::Arch {
                width,
                wall_height,
                rise,
                style,
                segments,
            } => ProfileShape::Arch {
                width: *width,
                wall_height: *wall_height,
                rise: *rise,
                style: *style,
                segments: scale(*segments, 4),
            },
        };
        Self {
            shape,
            origin_offset: self.origin_offset,
            offset: self.offset,
            join: match self.join {
                JoinStyle2D::Round { segments } => JoinStyle2D::Round {
                    segments: scale(segments, 2),
                },
                other => other,
            },
            shell_thickness: self.shell_thickness,
            holes: self
                .holes
                .iter()
                .map(|h| h.scaled_segments(segment_scale))
                .collect(),
        }
    }

    /// Validate and evaluate this `Profile2D` into strictly clean, non-collinear,
    /// non-self-intersecting outer and hole rings.
    ///
    /// # Errors
    ///
    /// Returns a [`ValidationError`] naming `path` if any dimension, curve,
    /// fillet setback, offset, or hole nesting invariant fails.
    pub fn evaluate(&self, path: &str) -> Result<EvaluatedProfile2D, ValidationError> {
        require(
            self.origin_offset.iter().all(|v| v.is_finite()),
            &format!("{path}.origin_offset"),
            "profile origin_offset must be finite",
        )?;
        require(
            self.offset.is_finite(),
            &format!("{path}.offset"),
            "profile offset must be finite",
        )?;
        match self.join {
            JoinStyle2D::Miter { limit } => require(
                limit.is_finite() && limit >= 1.0,
                &format!("{path}.join"),
                "miter limit must be finite and >= 1.0",
            )?,
            JoinStyle2D::Round { segments } => require(
                (2..=512).contains(&segments),
                &format!("{path}.join"),
                "round join requires between 2 and 512 segments",
            )?,
            JoinStyle2D::Bevel => {}
        }

        let base_pts = evaluate_shape(&self.shape, path)?;
        let shift = DVec2::from_array(self.origin_offset);
        let shifted: Vec<DVec2> = base_pts.into_iter().map(|p| p + shift).collect();
        let mut outer_ccw = clean_ccw_ring(&shifted, path)?;

        if self.offset.abs() > 1e-12 {
            outer_ccw = offset_ccw_ring(&outer_ccw, self.offset, self.join, path)?;
        }
        validate_simple_ring(&outer_ccw, path)?;

        let mut holes_out: Vec<Vec<DVec2>> = Vec::new();
        if let Some(thickness) = self.shell_thickness {
            require(
                thickness.is_finite() && thickness > 0.0,
                &format!("{path}.shell_thickness"),
                "shell_thickness must be finite and positive",
            )?;
            let inner = offset_ccw_ring(
                &outer_ccw,
                -thickness,
                self.join,
                &format!("{path}.shell_thickness"),
            )?;
            validate_simple_ring(&inner, &format!("{path}.shell_thickness"))?;
            holes_out.push(inner);
        }

        for (idx, hole_spec) in self.holes.iter().enumerate() {
            let hole_path = format!("{path}.holes[{idx}]");
            require(
                hole_spec.holes.is_empty() && hole_spec.shell_thickness.is_none(),
                &hole_path,
                "hole profile must not carry nested holes of its own",
            )?;
            let eval_hole = hole_spec.evaluate(&hole_path)?;
            let ring: Vec<DVec2> = eval_hole
                .outer
                .into_iter()
                .map(|p| DVec2::from_array(p) + shift)
                .collect();
            holes_out.push(ring);
        }

        for (idx, hole) in holes_out.iter().enumerate() {
            let hole_path = format!("{path}.holes[{idx}]");
            require(
                !dvec2_rings_intersect(&outer_ccw, hole)
                    && point_in_polygon_2d(hole[0], &outer_ccw),
                &hole_path,
                "profile hole must lie strictly inside the outer contour",
            )?;
            for (other_idx, other) in holes_out.iter().enumerate().take(idx) {
                require(
                    !dvec2_rings_intersect(other, hole)
                        && !point_in_polygon_2d(hole[0], other)
                        && !point_in_polygon_2d(other[0], hole),
                    &hole_path,
                    &format!("profile hole overlaps or nests with holes[{other_idx}]"),
                )?;
            }
        }

        Ok(EvaluatedProfile2D {
            outer: outer_ccw.into_iter().map(|p| p.to_array()).collect(),
            holes: holes_out
                .into_iter()
                .map(|h| h.into_iter().map(|p| p.to_array()).collect())
                .collect(),
        })
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "evaluates every semantic 2D shape variant"
)]
fn evaluate_shape(shape: &ProfileShape, path: &str) -> Result<Vec<DVec2>, ValidationError> {
    match shape {
        ProfileShape::Polygon { corners } => evaluate_polygon_corners(corners, path),
        ProfileShape::Path { start, segments } => evaluate_path(*start, segments, path),
        ProfileShape::Rect {
            size: [w, h],
            centered,
            corner_radius,
            corner_segments,
        } => {
            require(
                w.is_finite() && *w > 0.0 && h.is_finite() && *h > 0.0,
                path,
                "rect size must be finite and positive",
            )?;
            require(
                corner_radius.is_finite() && *corner_radius >= 0.0,
                &format!("{path}.corner_radius"),
                "rect corner_radius must be finite and non-negative",
            )?;
            let [x0, y0] = if *centered {
                [-w * 0.5, -h * 0.5]
            } else {
                [0.0, 0.0]
            };
            let [x1, y1] = [x0 + w, y0 + h];
            let style = if *corner_radius > 0.0 {
                require(
                    *corner_radius < w.min(*h) * 0.5,
                    &format!("{path}.corner_radius"),
                    "rect corner_radius must be strictly less than half the smaller side",
                )?;
                require(
                    *corner_segments >= 1 && *corner_segments <= 512,
                    &format!("{path}.corner_segments"),
                    "rect corner_segments must be between 1 and 512",
                )?;
                CornerStyle::Fillet {
                    radius: *corner_radius,
                    segments: *corner_segments,
                }
            } else {
                CornerStyle::Sharp
            };
            evaluate_polygon_corners(
                &[
                    Corner2D {
                        point: [x0, y0],
                        style,
                    },
                    Corner2D {
                        point: [x1, y0],
                        style,
                    },
                    Corner2D {
                        point: [x1, y1],
                        style,
                    },
                    Corner2D {
                        point: [x0, y1],
                        style,
                    },
                ],
                path,
            )
        }
        ProfileShape::Circle { radius, segments } => {
            require(
                radius.is_finite() && *radius > 0.0,
                path,
                "circle radius must be finite and positive",
            )?;
            require(
                (3..=2048).contains(segments),
                path,
                "circle requires between 3 and 2048 segments",
            )?;
            Ok((0..*segments)
                .map(|i| {
                    let a = TAU * f64::from(i) / f64::from(*segments);
                    DVec2::new(radius * a.cos(), radius * a.sin())
                })
                .collect())
        }
        ProfileShape::Ellipse {
            radii: [rx, ry],
            segments,
        } => {
            require(
                rx.is_finite() && *rx > 0.0 && ry.is_finite() && *ry > 0.0,
                path,
                "ellipse radii must be finite and positive",
            )?;
            require(
                (4..=2048).contains(segments),
                path,
                "ellipse requires between 4 and 2048 segments",
            )?;
            Ok((0..*segments)
                .map(|i| {
                    let a = TAU * f64::from(i) / f64::from(*segments);
                    DVec2::new(rx * a.cos(), ry * a.sin())
                })
                .collect())
        }
        ProfileShape::RegularPolygon { radius, sides } => {
            require(
                radius.is_finite() && *radius > 0.0,
                path,
                "regular polygon radius must be finite and positive",
            )?;
            require(
                (3..=2048).contains(sides),
                path,
                "regular polygon requires between 3 and 2048 sides",
            )?;
            Ok((0..*sides)
                .map(|i| {
                    let a = TAU * f64::from(i) / f64::from(*sides);
                    DVec2::new(radius * a.cos(), radius * a.sin())
                })
                .collect())
        }
        ProfileShape::Star {
            outer_radius,
            inner_radius,
            points,
        } => {
            require(
                outer_radius.is_finite()
                    && inner_radius.is_finite()
                    && *inner_radius > 0.0
                    && *outer_radius > *inner_radius,
                path,
                "star requires 0 < inner_radius < outer_radius",
            )?;
            require(
                (3..=512).contains(points),
                path,
                "star requires between 3 and 512 points",
            )?;
            let total = points * 2;
            Ok((0..total)
                .map(|i| {
                    let r = if i % 2 == 0 {
                        *outer_radius
                    } else {
                        *inner_radius
                    };
                    let a = TAU * f64::from(i) / f64::from(total);
                    DVec2::new(r * a.cos(), r * a.sin())
                })
                .collect())
        }
        ProfileShape::FlutedCircle {
            radius,
            flute_depth,
            flutes,
            segments_per_flute,
        } => {
            require(
                radius.is_finite()
                    && flute_depth.is_finite()
                    && *radius > 0.0
                    && *flute_depth > 0.0
                    && *flute_depth < *radius * 0.5,
                path,
                "fluted circle requires 0 < flute_depth < radius * 0.5",
            )?;
            require(
                (3..=256).contains(flutes) && (2..=32).contains(segments_per_flute),
                path,
                "fluted circle requires 3..=256 flutes and 2..=32 segments_per_flute",
            )?;
            let total = flutes * segments_per_flute;
            Ok((0..total)
                .map(|i| {
                    let theta = TAU * f64::from(i) / f64::from(total);
                    let phase =
                        TAU * f64::from(i % segments_per_flute) / f64::from(*segments_per_flute);
                    // Raised outer arris between concave semicircular flutes.
                    let groove = 0.5 * (1.0 - phase.cos());
                    let r = *radius - *flute_depth * groove;
                    DVec2::new(r * theta.cos(), r * theta.sin())
                })
                .collect())
        }
        ProfileShape::Arch {
            width,
            wall_height,
            rise,
            style,
            segments,
        } => evaluate_arch(*width, *wall_height, *rise, *style, *segments, path),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "validates corner angles, setbacks, and generates fillet/chamfer vertices"
)]
fn evaluate_polygon_corners(
    corners: &[Corner2D],
    path: &str,
) -> Result<Vec<DVec2>, ValidationError> {
    require(
        corners.len() >= 3,
        path,
        "polygon profile requires at least 3 corners",
    )?;
    require(
        corners
            .iter()
            .all(|c| c.point[0].is_finite() && c.point[1].is_finite()),
        path,
        "polygon corner coordinates must be finite",
    )?;
    let n = corners.len();
    let pts: Vec<DVec2> = corners.iter().map(|c| DVec2::from_array(c.point)).collect();
    let mut setbacks = vec![0.0_f64; n];
    let mut half_angles = vec![0.0_f64; n];
    let mut u_ins = vec![DVec2::ZERO; n];
    let mut u_outs = vec![DVec2::ZERO; n];

    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let in_vec = prev - curr;
        let out_vec = next - curr;
        let len_in = in_vec.length();
        let len_out = out_vec.length();
        require(
            len_in > 1e-9 && len_out > 1e-9,
            path,
            "polygon profile contains a zero-length edge",
        )?;
        let u_in = in_vec / len_in;
        let u_out = out_vec / len_out;
        let cos_angle = u_in.dot(u_out).clamp(-1.0, 1.0);
        let angle = cos_angle.acos();
        require(
            angle > 1e-6 && (PI - angle) > 1e-6,
            path,
            "polygon profile has collinear or degenerate 180-degree corner",
        )?;
        let half = angle * 0.5;
        u_ins[i] = u_in;
        u_outs[i] = u_out;
        half_angles[i] = half;

        setbacks[i] = match corners[i].style {
            CornerStyle::Sharp => 0.0,
            CornerStyle::Chamfer { distance } => {
                require(
                    distance.is_finite() && distance > 0.0,
                    &format!("{path}.corners[{i}]"),
                    "chamfer distance must be finite and positive",
                )?;
                distance
            }
            CornerStyle::Fillet { radius, segments } => {
                require(
                    radius.is_finite() && radius > 0.0 && (1..=256).contains(&segments),
                    &format!("{path}.corners[{i}]"),
                    "fillet requires positive radius and 1..=256 segments",
                )?;
                radius / half.tan()
            }
        };
    }

    for i in 0..n {
        let next_i = (i + 1) % n;
        let edge_len = pts[i].distance(pts[next_i]);
        require(
            setbacks[i] + setbacks[next_i] < edge_len - 1e-7,
            path,
            "adjacent corner fillets or chamfers overlap along an edge",
        )?;
    }

    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        match corners[i].style {
            CornerStyle::Sharp => out.push(pts[i]),
            CornerStyle::Chamfer { distance } => {
                out.push(pts[i] + u_ins[i] * distance);
                out.push(pts[i] + u_outs[i] * distance);
            }
            CornerStyle::Fillet { radius, segments } => {
                let setback = setbacks[i];
                let t_start = pts[i] + u_ins[i] * setback;
                let t_end = pts[i] + u_outs[i] * setback;
                let bisector = (u_ins[i] + u_outs[i]).normalize();
                let center = pts[i] + bisector * (radius / half_angles[i].sin());
                let r_start = t_start - center;
                let r_end = t_end - center;
                let a0 = r_start.y.atan2(r_start.x);
                let mut delta = r_end.y.atan2(r_end.x) - a0;
                delta -= TAU * (delta / TAU).round();
                for step in 0..=segments {
                    let frac = f64::from(step) / f64::from(segments);
                    let ang = a0 + delta * frac;
                    out.push(center + DVec2::new(radius * ang.cos(), radius * ang.sin()));
                }
            }
        }
    }
    Ok(out)
}

fn evaluate_path(
    start: [f64; 2],
    segments: &[Segment2D],
    path: &str,
) -> Result<Vec<DVec2>, ValidationError> {
    require(
        start[0].is_finite() && start[1].is_finite(),
        &format!("{path}.start"),
        "path start must be finite",
    )?;
    require(
        !segments.is_empty(),
        &format!("{path}.segments"),
        "path requires at least one segment",
    )?;
    let mut cur = DVec2::from_array(start);
    let mut out = vec![cur];

    for (idx, seg) in segments.iter().enumerate() {
        let seg_path = format!("{path}.segments[{idx}]");
        match *seg {
            Segment2D::Line { to } => {
                let p_to = check_pt(to, &seg_path)?;
                out.push(p_to);
                cur = p_to;
            }
            Segment2D::Arc { to, bulge, steps } => {
                let p_to = check_pt(to, &seg_path)?;
                require(
                    bulge.is_finite() && (2..=512).contains(&steps),
                    &seg_path,
                    "arc requires finite bulge and 2..=512 steps",
                )?;
                let chord = p_to - cur;
                let chord_len = chord.length();
                require(chord_len > 1e-9, &seg_path, "arc chord has zero length")?;
                if bulge.abs() < 1e-9 {
                    out.push(p_to);
                } else {
                    let theta = 4.0 * bulge.atan();
                    let half_theta = theta * 0.5;
                    let radius = (chord_len * 0.5) / half_theta.sin().abs();
                    let mid = (cur + p_to) * 0.5;
                    let perp = DVec2::new(-chord.y, chord.x) / chord_len;
                    // Center offset from chord midpoint along left normal:
                    // d = (chord_len / 2) * cot(theta / 2) = (chord_len / 2) * (1 - b^2) / (2b)
                    let center_dist = (chord_len * 0.5) * (1.0 - bulge * bulge) / (2.0 * bulge);
                    let center = mid + perp * center_dist;
                    let a0 = (cur.y - center.y).atan2(cur.x - center.x);
                    for step in 1..=steps {
                        let ang = a0 + theta * (f64::from(step) / f64::from(steps));
                        out.push(center + DVec2::new(radius * ang.cos(), radius * ang.sin()));
                    }
                }
                cur = p_to;
            }
            Segment2D::QuadBezier { control, to, steps } => {
                let c = check_pt(control, &seg_path)?;
                let p_to = check_pt(to, &seg_path)?;
                require(
                    (2..=512).contains(&steps),
                    &seg_path,
                    "quad bezier requires 2..=512 steps",
                )?;
                for step in 1..=steps {
                    let t = f64::from(step) / f64::from(steps);
                    let mt = 1.0 - t;
                    out.push(cur * (mt * mt) + c * (2.0 * mt * t) + p_to * (t * t));
                }
                cur = p_to;
            }
            Segment2D::CubicBezier {
                control1,
                control2,
                to,
                steps,
            } => {
                let c1 = check_pt(control1, &seg_path)?;
                let c2 = check_pt(control2, &seg_path)?;
                let p_to = check_pt(to, &seg_path)?;
                require(
                    (2..=512).contains(&steps),
                    &seg_path,
                    "cubic bezier requires 2..=512 steps",
                )?;
                for step in 1..=steps {
                    let t = f64::from(step) / f64::from(steps);
                    let mt = 1.0 - t;
                    out.push(
                        cur * (mt * mt * mt)
                            + c1 * (3.0 * mt * mt * t)
                            + c2 * (3.0 * mt * t * t)
                            + p_to * (t * t * t),
                    );
                }
                cur = p_to;
            }
        }
    }
    Ok(out)
}

fn evaluate_arch(
    width: f64,
    wall_height: f64,
    rise: f64,
    style: ArchStyle,
    segments: u32,
    path: &str,
) -> Result<Vec<DVec2>, ValidationError> {
    require(
        width.is_finite()
            && width > 0.0
            && wall_height.is_finite()
            && wall_height >= 0.0
            && rise.is_finite()
            && rise > 0.0,
        path,
        "arch requires width > 0, wall_height >= 0, and rise > 0",
    )?;
    require(
        (4..=1024).contains(&segments),
        path,
        "arch requires between 4 and 1024 crown segments",
    )?;
    match style {
        ArchStyle::Round => require(
            rise <= width * 0.5 + 1e-9,
            path,
            "round arch rise must not exceed half the width (use ArchStyle::Pointed for taller crowns)",
        )?,
        // Below half the width the two arcs' centres cross the middle and
        // each arc climbs above the apex before coming down to it, an M
        // instead of a point.
        ArchStyle::Pointed => require(
            rise >= width * 0.5 - 1e-9,
            path,
            "pointed arch rise must be at least half the width (use ArchStyle::Round for flatter crowns)",
        )?,
        ArchStyle::Ogee => {}
    }
    require(
        wall_height + rise > 1e-6,
        path,
        "arch total height must be positive",
    )?;

    let half_w = width * 0.5;
    let mut pts = Vec::with_capacity(segments as usize + 5);
    if wall_height > 1e-7 {
        pts.push(DVec2::new(-half_w, 0.0));
        pts.push(DVec2::new(half_w, 0.0));
    }
    pts.push(DVec2::new(half_w, wall_height));

    match style {
        ArchStyle::Round => {
            let r = (rise * rise + half_w * half_w) / (2.0 * rise);
            let cy = wall_height + rise - r;
            let a_right = (wall_height - cy).atan2(half_w);
            let a_left = PI - a_right;
            for step in 1..segments {
                let t = f64::from(step) / f64::from(segments);
                let ang = a_right + (a_left - a_right) * t;
                pts.push(DVec2::new(r * ang.cos(), cy + r * ang.sin()));
            }
            pts.push(DVec2::new(-half_w, wall_height));
        }
        ArchStyle::Pointed => {
            // Exact two-centred Gothic arch with vertical tangency at (half_w, wall_height)
            // and crown apex at (0, wall_height + rise).
            let r = (half_w * half_w + rise * rise) / width;
            let cx = half_w - r; // Center of right haunch on y = wall_height
            let a_apex = rise.atan2(-cx);
            let half_steps = (segments / 2).max(2);
            for step in 1..half_steps {
                let ang = a_apex * (f64::from(step) / f64::from(half_steps));
                pts.push(DVec2::new(cx + r * ang.cos(), wall_height + r * ang.sin()));
            }
            pts.push(DVec2::new(0.0, wall_height + rise));
            for step in 1..half_steps {
                let ang = a_apex * (1.0 - f64::from(step) / f64::from(half_steps));
                pts.push(DVec2::new(
                    -(cx + r * ang.cos()),
                    wall_height + r * ang.sin(),
                ));
            }
            pts.push(DVec2::new(-half_w, wall_height));
        }
        ArchStyle::Ogee => {
            // Symmetric S-curve crown: vertical tangent at springing, inflecting
            // upward to a finial point at (0, wall_height + rise).
            let half_steps = (segments / 2).max(3);
            let p0 = DVec2::new(half_w, wall_height);
            let c1 = DVec2::new(half_w, wall_height + rise * 0.52);
            let c2 = DVec2::new(half_w * 0.08, wall_height + rise * 0.62);
            let p3 = DVec2::new(0.0, wall_height + rise);
            let cubic = |t: f64| -> DVec2 {
                let mt = 1.0 - t;
                p0 * (mt * mt * mt)
                    + c1 * (3.0 * mt * mt * t)
                    + c2 * (3.0 * mt * t * t)
                    + p3 * (t * t * t)
            };
            for step in 1..half_steps {
                pts.push(cubic(f64::from(step) / f64::from(half_steps)));
            }
            pts.push(p3);
            for step in 1..half_steps {
                let p = cubic(1.0 - f64::from(step) / f64::from(half_steps));
                pts.push(DVec2::new(-p.x, p.y));
            }
            pts.push(DVec2::new(-half_w, wall_height));
        }
    }
    Ok(pts)
}

fn check_pt(pt: [f64; 2], path: &str) -> Result<DVec2, ValidationError> {
    require(
        pt[0].is_finite() && pt[1].is_finite(),
        path,
        "segment coordinates must be finite",
    )?;
    Ok(DVec2::from_array(pt))
}

/// Remove near-coincident consecutive vertices and strictly collinear intermediate
/// vertices, then orient the contour counter-clockwise.
fn clean_ccw_ring(raw: &[DVec2], path: &str) -> Result<Vec<DVec2>, ValidationError> {
    let mut dedup: Vec<DVec2> = Vec::with_capacity(raw.len());
    for &p in raw {
        if dedup.last().is_none_or(|prev| prev.distance(p) > 1e-8) {
            dedup.push(p);
        }
    }
    while let (Some(&first), Some(&last)) = (dedup.first(), dedup.last()) {
        if dedup.len() <= 1 || first.distance(last) > 1e-8 {
            break;
        }
        dedup.pop();
    }

    // Iteratively strip vertices that are collinear with their immediate neighbours.
    let mut cleaned = dedup;
    loop {
        if cleaned.len() < 3 {
            break;
        }
        let n = cleaned.len();
        let mut next_pass = Vec::with_capacity(n);
        let mut changed = false;
        for i in 0..n {
            let prev = cleaned[(i + n - 1) % n];
            let curr = cleaned[i];
            let next = cleaned[(i + 1) % n];
            let e1 = curr - prev;
            let e2 = next - curr;
            let scale = e1.length() * e2.length();
            let cross = e1.perp_dot(e2).abs();
            if scale <= 1e-14 || cross <= 1e-9 * scale {
                changed = true;
            } else {
                next_pass.push(curr);
            }
        }
        cleaned = next_pass;
        if !changed {
            break;
        }
    }

    require(
        cleaned.len() >= 3,
        path,
        "profile collapses to fewer than 3 non-collinear vertices",
    )?;
    let area = signed_area_2d(&cleaned);
    require(
        area.is_finite() && area.abs() > 1e-12,
        path,
        "profile must enclose finite non-zero area",
    )?;
    if area < 0.0 {
        cleaned.reverse();
    }
    Ok(cleaned)
}

fn offset_ccw_ring(
    ring_ccw: &[DVec2],
    delta: f64,
    join: JoinStyle2D,
    path: &str,
) -> Result<Vec<DVec2>, ValidationError> {
    let n = ring_ccw.len();
    let mut normals = Vec::with_capacity(n);
    for i in 0..n {
        let edge = ring_ccw[(i + 1) % n] - ring_ccw[i];
        let dir = edge.try_normalize().ok_or_else(|| ValidationError {
            path: path.into(),
            reason: "zero-length edge before offset".into(),
        })?;
        // Outward unit normal of a CCW 2D polygon edge: rotate CW by 90 degrees.
        normals.push(DVec2::new(dir.y, -dir.x));
    }

    // `spans[i]` is the range of `raw` that vertex `i` became: one point, or
    // two or more where an expanding corner is bevelled, rounded or clipped.
    // Offset edge `i` runs from the last point of vertex `i` to the first
    // point of vertex `i + 1`.
    let mut raw = Vec::with_capacity(n * 3);
    let mut spans = Vec::with_capacity(n);
    for i in 0..n {
        let p = ring_ccw[i];
        let first = raw.len();
        let n_prev = normals[(i + n - 1) % n];
        let n_curr = normals[i];
        // Positive `turn` means a convex CCW turn; multiplying by `delta` tells
        // whether the offset expands around the outside of this corner.
        let turn = n_prev.perp_dot(n_curr);
        let expanding = turn * delta > 1e-12;

        if expanding {
            match join {
                JoinStyle2D::Bevel => {
                    raw.push(p + n_prev * delta);
                    raw.push(p + n_curr * delta);
                }
                JoinStyle2D::Round { segments } => {
                    let v0 = n_prev * delta;
                    let v1 = n_curr * delta;
                    let r = delta.abs();
                    let a0 = v0.y.atan2(v0.x);
                    let mut sweep = v1.y.atan2(v1.x) - a0;
                    sweep -= TAU * (sweep / TAU).round();
                    for s in 0..=segments {
                        let ang = a0 + sweep * (f64::from(s) / f64::from(segments));
                        raw.push(p + DVec2::new(r * ang.cos(), r * ang.sin()));
                    }
                }
                JoinStyle2D::Miter { limit } => {
                    let sum = n_prev + n_curr;
                    if let Some(bis) = sum.try_normalize() {
                        let cos_half = bis.dot(n_curr);
                        if cos_half > 1e-6 && (1.0 / cos_half) <= limit {
                            raw.push(p + bis * (delta / cos_half));
                        } else {
                            raw.push(p + n_prev * delta);
                            raw.push(p + n_curr * delta);
                        }
                    } else {
                        raw.push(p + n_prev * delta);
                        raw.push(p + n_curr * delta);
                    }
                }
            }
        } else {
            // The two offset edges meet on the bisector, `delta / cos(half
            // angle)` from the corner. That is the exact offset however sharp
            // the corner; if it overshoots the neighbouring edges, those
            // edges reverse and the check below refuses the offset.
            let sum = n_prev + n_curr;
            let bis = sum.try_normalize().ok_or_else(|| ValidationError {
                path: path.into(),
                reason: "profile offset is undefined at a corner that turns back on itself".into(),
            })?;
            raw.push(p + bis * (delta / bis.dot(n_curr)));
        }
        spans.push(first..raw.len());
    }

    // An offset larger than the local feature size turns edges round. The
    // ring's signed area alone cannot tell: a square offset inwards by more
    // than its half-width turns inside out twice and comes back
    // counter-clockwise, as the ring a smaller offset would give.
    for i in 0..n {
        let j = (i + 1) % n;
        let source = ring_ccw[j] - ring_ccw[i];
        let offset = raw[spans[j].start] - raw[spans[i].end - 1];
        require(
            offset.dot(source) > 1e-12 * source.length_squared(),
            path,
            "profile offset is larger than the profile allows: an offset edge turns round",
        )?;
    }

    let cleaned = clean_ccw_ring(&raw, path)?;
    let raw_area = signed_area_2d(&raw);
    require(
        raw_area > 1e-12,
        path,
        "inward profile offset collapsed or inverted the contour",
    )?;
    Ok(cleaned)
}

fn seg_intersects(a: DVec2, b: DVec2, c: DVec2, d: DVec2) -> bool {
    let cross = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let on_seg = |p: DVec2, q: DVec2, r: DVec2| {
        r.x >= p.x.min(q.x) - 1e-11
            && r.x <= p.x.max(q.x) + 1e-11
            && r.y >= p.y.min(q.y) - 1e-11
            && r.y <= p.y.max(q.y) + 1e-11
    };
    let [ac, ad, ca, cb] = [
        cross(a, b, c),
        cross(a, b, d),
        cross(c, d, a),
        cross(c, d, b),
    ];
    let opp = |x: f64, y: f64| (x < -1e-11 && y > 1e-11) || (x > 1e-11 && y < -1e-11);
    (opp(ac, ad) && opp(ca, cb))
        || (ac.abs() <= 1e-11 && on_seg(a, b, c))
        || (ad.abs() <= 1e-11 && on_seg(a, b, d))
        || (ca.abs() <= 1e-11 && on_seg(c, d, a))
        || (cb.abs() <= 1e-11 && on_seg(c, d, b))
}

fn dvec2_rings_intersect(a: &[DVec2], b: &[DVec2]) -> bool {
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b0 = b[j];
            let b1 = b[(j + 1) % b.len()];
            if seg_intersects(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    false
}

fn validate_simple_ring(ring: &[DVec2], path: &str) -> Result<(), ValidationError> {
    require(
        ring.len() >= 3,
        path,
        "profile requires at least 3 vertices",
    )?;
    require(
        ring_is_simple(ring),
        path,
        "evaluated profile self-intersects",
    )
}

/// Whether no two non-adjacent edges of a closed ring meet.
pub(crate) fn ring_is_simple(ring: &[DVec2]) -> bool {
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        for j in (i + 1)..n {
            if j == i + 1 || (i == 0 && j == n - 1) {
                continue;
            }
            if seg_intersects(a, b, ring[j], ring[(j + 1) % n]) {
                return false;
            }
        }
    }
    n >= 3
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn rounded_hollow_rect_and_arches_evaluate_and_roundtrip_ron() {
        let hollow_tube = Profile2D::rounded_rect([1.6, 1.0], 0.15, 6)
            .with_join(JoinStyle2D::Round { segments: 4 })
            .hollow(0.1);
        let ron_text = ron::to_string(&hollow_tube).unwrap();
        let decoded: Profile2D = ron::from_str(&ron_text).unwrap();
        assert_eq!(hollow_tube, decoded);

        let eval = decoded.evaluate("test").unwrap();
        assert!(eval.outer.len() >= 16);
        assert_eq!(eval.holes.len(), 1);

        for style in [ArchStyle::Round, ArchStyle::Pointed, ArchStyle::Ogee] {
            let rise = if style == ArchStyle::Round { 0.9 } else { 1.5 };
            let arch = Profile2D::arch(1.8, 2.0, rise, style, 16);
            let res = arch.evaluate("arch").unwrap();
            assert!(res.outer.len() >= 8);
        }

        let fluted = Profile2D::fluted_circle(0.45, 0.035, 16, 4)
            .evaluate("fluted")
            .unwrap();
        assert_eq!(fluted.outer.len(), 64);
    }

    #[test]
    fn concave_l_polygon_with_fillets_chamfers_and_inward_offset_stays_valid() {
        let l_shape = Profile2D::corners([
            Corner2D::sharp([0.0, 0.0]),
            Corner2D::chamfer([2.0, 0.0], 0.15),
            Corner2D::sharp([2.0, 0.8]),
            Corner2D::fillet([0.8, 0.8], 0.15, 5), // Concave inside fillet!
            Corner2D::sharp([0.8, 2.0]),
            Corner2D::fillet([0.0, 2.0], 0.15, 5),
        ])
        .offset_by(-0.04);

        let eval = l_shape.evaluate("l").unwrap();
        assert!(eval.outer.len() > 8);

        // Excessive inward offset collapses the 0.8 m leg and must fail cleanly.
        assert!(l_shape.offset_by(-0.5).evaluate("collapsed").is_err());
    }

    #[test]
    fn path_with_bulge_arc_and_beziers_evaluates_cleanly() {
        let goblet_section = Profile2D::path(
            [0.05, 0.0],
            [
                Segment2D::Line { to: [0.35, 0.0] },
                Segment2D::Arc {
                    to: [0.35, 0.08],
                    bulge: 1.0,
                    steps: 6,
                },
                Segment2D::CubicBezier {
                    control1: [0.12, 0.15],
                    control2: [0.12, 0.45],
                    to: [0.42, 0.65],
                    steps: 10,
                },
                Segment2D::QuadBezier {
                    control: [0.46, 0.85],
                    to: [0.38, 1.0],
                    steps: 6,
                },
                Segment2D::Line { to: [0.34, 1.0] },
                Segment2D::CubicBezier {
                    control1: [0.40, 0.82],
                    control2: [0.06, 0.52],
                    to: [0.05, 0.12],
                    steps: 10,
                },
            ],
        );
        let eval = goblet_section.evaluate("goblet").unwrap();
        assert!(eval.outer.len() >= 25);
    }
}
