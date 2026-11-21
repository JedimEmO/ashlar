//! Shapes several family files share: staves and hoops, split logs, rope, nails, riven
//! stakes, the bucket and the lantern, cut-out symbols, and a memo for what is costly to
//! make.
//!
//! Each helper answers plain [`Geometry`] in a frame of its own, said in its doc, so a
//! family places it, gives it a slot and a UV mode, and limits it to its levels. The bucket
//! and the lantern answer their elements as `(id, geometry, slot)`, because the bucket
//! family and the well hang the same bucket, and the lantern family and the lamp post the
//! same lantern.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::{Mutex, OnceLock, PoisonError};

use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Geometry, LoftStation, Pose, Profile2D, Spine3D};
use ashlar_things::{SplitMix64, fnv1a};

/// How wide a stave seam is at the vessel's face.
const SEAM_WIDTH: f64 = 0.002;
/// How deep a stave seam cuts.
const SEAM_DEPTH: f64 = 0.0015;
/// How far past the face a seam's cutter reaches, so it cuts clean.
const SEAM_PROUD: f64 = 0.002;
/// The fewest staves a hoop is sized to hug: its inside clears the middle of a stave this
/// wide.
const HOOP_STAVES: f64 = 12.0;
/// How far a hoop's outer edges are eased.
const HOOP_EASE: f64 = 0.00075;

/// `geometry` moved by `pose` after its own placement.
fn moved(geometry: Geometry, pose: Pose) -> Geometry {
    let own = geometry.pose;
    geometry.placed(pose.compose(own))
}

/// The outer radius of a revolve profile `[r, y]` at height `y`: the largest radius any of its
/// edges has there, and 0 off the profile.
#[must_use]
pub fn outer_radius(profile: &[[f64; 2]], y: f64) -> f64 {
    let n = profile.len();
    (0..n)
        .filter_map(|k| {
            let ([r0, y0], [r1, y1]) = (profile[k], profile[(k + 1) % n]);
            if (y - y0) * (y - y1) > 0.0 {
                return None;
            }
            if (y1 - y0).abs() < 1e-12 {
                return Some(r0.max(r1));
            }
            Some(r0 + (r1 - r0) * (y - y0) / (y1 - y0))
        })
        .fold(0.0, f64::max)
}

/// A staved vessel: a revolve of `profile` with `staves` facets and a V seam 2 mm wide and
/// 1.5 mm deep between staves, cut by a ring of wedge cutters. Barrels, buckets, churns.
///
/// `profile` is a closed revolve profile `[r, y]`, counter-clockwise, its inside and floor
/// included; the vessel stands on +Y about the Y axis. A seam runs the height of the
/// profile's outer face at every stave join, following its bulge: each cutter is a loft of
/// a V through one station at each height the profile has a point at. Without `seam` (a
/// merged or distant vessel) it is the faceted revolve alone.
pub fn staved(profile: &[[f64; 2]], staves: u32, seam: bool) -> Geometry {
    let body = Geometry::revolve(profile.to_vec(), staves);
    if !seam || staves < 3 || profile.len() < 3 {
        return body;
    }
    let mut heights: Vec<f64> = profile.iter().map(|p| p[1]).collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let (Some(&lo), Some(&hi)) = (heights.first(), heights.last()) else {
        return body;
    };
    // Past both ends, so the seam cuts clean through the chime and the foot.
    let mut stations: Vec<(f64, f64)> = vec![(lo - SEAM_PROUD, outer_radius(profile, lo))];
    stations.extend(heights.iter().map(|y| (*y, outer_radius(profile, *y))));
    stations.push((hi + SEAM_PROUD, outer_radius(profile, hi)));
    let reach = SEAM_WIDTH * 0.5 * (SEAM_DEPTH + SEAM_PROUD) / SEAM_DEPTH;
    let cutters: Vec<Geometry> = (0..staves)
        .map(|k| {
            // The revolve's vertex `k`, in a station's plane: `[x, y]` there is `[X, -Z]`, and
            // the revolve turns from +X toward -Z.
            let angle = TAU * f64::from(k) / f64::from(staves);
            let (out, side) = (
                DVec2::new(angle.cos(), angle.sin()),
                DVec2::new(-angle.sin(), angle.cos()),
            );
            Geometry::loft(stations.iter().map(|(y, r)| {
                let apex = out * (r - SEAM_DEPTH);
                let face = out * (r + SEAM_PROUD);
                LoftStation::at_y(
                    *y,
                    Profile2D::polygon([
                        apex.to_array(),
                        (face - side * reach).to_array(),
                        (face + side * reach).to_array(),
                    ]),
                )
            }))
        })
        .collect();
    body.subtract(Geometry::union_all(cutters))
}

/// A flat iron band round a revolve at height `y`, following its radius there.
///
/// `width` is the band's height, `thick` how far it stands proud of the profile's outer
/// radius, and `segments` how many facets it turns in: as many as the vessel's staves, so
/// each facet of the band lies on a stave, costs the least. Its inside sits under the middle
/// of a stave of a 12-stave vessel, so it hugs a vessel of 12 staves or more with no gap;
/// its outer edges are eased 0.75 mm, and it follows the profile through its middle height.
pub fn hoop(profile: &[[f64; 2]], y: f64, width: f64, thick: f64, segments: u32) -> Geometry {
    let heights: Vec<f64> = (0..=2)
        .map(|k| y - width * 0.5 + width * f64::from(k) / 2.0)
        .collect();
    let inner = |y: f64| outer_radius(profile, y) * (PI / HOOP_STAVES).cos() - 0.0005;
    let outer = |y: f64| outer_radius(profile, y) + thick;
    let ease = HOOP_EASE.min(thick * 0.4).min(width * 0.2);
    let (bottom, middle, top) = (heights[0], heights[1], heights[2]);
    let points = vec![
        [inner(bottom), bottom],
        [outer(bottom) - ease, bottom],
        [outer(bottom), bottom + ease],
        [outer(middle), middle],
        [outer(top), top - ease],
        [outer(top) - ease, top],
        [inner(top), top],
        [inner(middle), middle],
    ];
    Geometry::revolve(without_collinear(points), segments)
}

/// A closed outline with every point that lies on the line through its neighbours left out:
/// a band round a straight-sided vessel has no bend at its middle heights.
fn without_collinear(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let n = points.len();
    let kept: Vec<[f64; 2]> = (0..n)
        .filter(|&k| {
            let [a, b, c] =
                [points[(k + n - 1) % n], points[k], points[(k + 1) % n]].map(DVec2::from_array);
            let (u, v) = (b - a, c - b);
            u.perp_dot(v).abs() > 1e-9 * u.length().max(1e-9) * v.length().max(1e-9)
        })
        .map(|k| points[k])
        .collect();
    if kept.len() >= 3 { kept } else { points }
}

/// A split log: a sector of a circle (`radius`, `wedge` radians) swept `length`, its bark arc
/// a separate element; `seed` jitters the section.
///
/// The log lies along +Z from 0 to `length`, its bark up: the sector's point is on the Z axis
/// and its arc above it, symmetric about +Y. The bark is a band about a tenth of the radius
/// deep that the wood runs 1.5 mm into, and it stops a millimetre short of each end, so the
/// two never share a face. Answers `[wood, bark]`.
pub fn split_log(length: f64, radius: f64, wedge: f64, seed: u64) -> [Geometry; 2] {
    let mut rng = SplitMix64::new(seed ^ fnv1a("split-log"));
    let wedge = wedge.clamp(0.3, TAU * 0.45);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a wedge of at most a turn, in steps of a fifth of a radian"
    )]
    let steps = ((wedge / 0.35).ceil() as u32).clamp(3, 12);
    let bark = (radius * 0.1).clamp(0.004, 0.012);
    let radii: Vec<f64> = (0..=steps)
        .map(|_| radius * (1.0 + rng.range(-0.05, 0.05)))
        .collect();
    // From the arc's right end over to its left: counter-clockwise in the section's plane.
    let at = |k: u32, r: f64| {
        let theta = wedge * 0.5 - wedge * f64::from(k) / f64::from(steps);
        [r * theta.sin(), r * theta.cos()]
    };
    let apex = [
        rng.range(-0.1, 0.1) * radius * 0.2,
        rng.range(0.0, 0.1) * radius,
    ];
    let mut wood = vec![apex];
    wood.extend((0..=steps).map(|k| at(k, radii[k as usize] - bark + 0.0015)));
    let mut band: Vec<[f64; 2]> = (0..=steps).map(|k| at(k, radii[k as usize])).collect();
    band.extend((0..=steps).rev().map(|k| at(k, radii[k as usize] - bark)));
    // The section is drawn in the extrusion's X/Z and extruded along +Y; a quarter turn about
    // X lays it along -Z with the section's Z up, and the log is moved back onto 0 to `length`.
    let lay = |at: f64| Pose::at([0.0, 0.0, at]).rotated(DQuat::from_rotation_x(-FRAC_PI_2));
    [
        Geometry::extrude(wood, length).placed(lay(length)),
        Geometry::extrude(band, length - 0.002).placed(lay(length - 0.001)),
    ]
}

/// A rope or twine along `spine`, `radius` thick, mapped intrinsic.
///
/// The element that wears it takes `UvMode::Intrinsic`, so its fibres run along it.
pub fn rope(spine: Spine3D, radius: f64, segments: u32) -> Geometry {
    Geometry::sweep_curve(Profile2D::circle(radius, segments.max(3)), spine)
}

/// A domed nail head of `radius` at `at`, facing `normal`.
///
/// Its foot sinks 15 % of the radius under `at`, so it reads driven home, and its dome
/// stands half the radius proud.
pub fn nail(at: [f64; 3], normal: [f64; 3], radius: f64) -> Geometry {
    let r = radius;
    let profile = [
        [0.0, -r * 0.15],
        [r, -r * 0.15],
        [r, r * 0.05],
        [r * 0.85, r * 0.3],
        [r * 0.55, r * 0.45],
        [0.0, r * 0.5],
    ];
    let up = DVec3::from_array(normal).normalize_or(DVec3::Y);
    Geometry::revolve(profile, 10)
        .placed(Pose::at(at).rotated(DQuat::from_rotation_arc(DVec3::Y, up)))
}

/// A riven stake or post: a sweep of a jittered `sides`-gon of `size` from `foot` to `top`,
/// sharpened over `point` at the top when `point > 0`.
///
/// `size` is `[across, deep]`; the polygon's corners are jittered in angle and radius by the
/// seed, so no two stakes of a hurdle are one stake. Sharpened, it tapers over its last
/// `point` metres to an eighth of its size.
pub fn riven(
    foot: [f64; 3],
    top: [f64; 3],
    size: [f64; 2],
    sides: u32,
    point: f64,
    seed: u64,
) -> Geometry {
    let mut rng = SplitMix64::new(seed ^ fnv1a("riven"));
    let sides = sides.max(3);
    let section: Vec<[f64; 2]> = (0..sides)
        .map(|k| {
            let angle = TAU * (f64::from(k) + rng.range(-0.15, 0.15)) / f64::from(sides);
            let scale = 1.0 + rng.range(-0.12, 0.08);
            [
                angle.cos() * size[0] * 0.5 * scale,
                angle.sin() * size[1] * 0.5 * scale,
            ]
        })
        .collect();
    let (a, b) = (DVec3::from_array(foot), DVec3::from_array(top));
    let along = (b - a).normalize_or(DVec3::Y);
    let hint = if along.y.abs() > 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let station = |at: DVec3, scale: f64| {
        LoftStation::frame(
            at.to_array(),
            along.to_array(),
            hint,
            Profile2D::polygon(section.iter().map(|p| [p[0] * scale, p[1] * scale])),
        )
    };
    let length = a.distance(b);
    let mut stations = vec![station(a, 1.0)];
    if point > 0.0 && point < length {
        stations.push(station(b - along * point, 1.0));
        stations.push(station(b, 0.125));
    } else {
        stations.push(station(b, 1.0));
    }
    Geometry::loft(stations)
}

/// The closed profile `[r, y]` of a bucket's staves: a floor recessed 18 mm over the chime,
/// 12 mm walls tapering from `top` to `bottom` (diameters) over `height`.
fn bucket_profile(height: f64, top: f64, bottom: f64) -> Vec<[f64; 2]> {
    let (rt, rb, wall) = (top * 0.5, bottom * 0.5, 0.012);
    let inner = |y: f64| rb + (rt - rb) * y / height - wall;
    vec![
        [0.0, 0.018],
        [inner(0.018), 0.018],
        [inner(0.0), 0.0],
        [rb, 0.0],
        [rt, height],
        [rt - wall, height],
        [inner(0.034), 0.034],
        [0.0, 0.034],
    ]
}

/// The bucket's body and bail, for the bucket family and the well.
///
/// Twelve staves with their seams, tapering from `top` to `bottom` (diameters) over
/// `height`, about the Y axis on its base; two iron hoops at a fifth and four fifths of its
/// height; two ear lugs at the rim on ±X; and an iron bail of 3.5 mm wire, a half circle
/// from ear to ear, lying down 70° toward +Z. `seed` moves the hoops a few millimetres. Slots
/// `furniture` for the staves and `iron` for the rest; the family swaps `weathered` in.
#[must_use]
pub fn bucket(
    height: f64,
    top: f64,
    bottom: f64,
    seed: u64,
) -> Vec<(String, Geometry, &'static str)> {
    let mut rng = SplitMix64::new(seed ^ fnv1a("bucket"));
    let profile = bucket_profile(height, top, bottom);
    let mut out = vec![("staves".to_owned(), staved(&profile, 12, true), "furniture")];
    for (k, share) in [0.2, 0.8].into_iter().enumerate() {
        let y = height * share + rng.range(-0.004, 0.004);
        out.push((
            format!("hoop-{k}"),
            hoop(&profile, y, 0.022, 0.0025, 12),
            "iron",
        ));
    }
    // The ears: lugs on the staves under the rim, where the bail turns.
    let pivot = height - 0.042;
    let ear = |side: f64| {
        let r = outer_radius(&profile, pivot);
        let x0 = if side > 0.0 { r - 0.004 } else { -r - 0.008 };
        Geometry::rounded_box([0.012, 0.036, 0.024], 0.003, 1).placed(Pose::at([
            x0,
            pivot - 0.018,
            -0.012,
        ]))
    };
    out.push((
        "ears".to_owned(),
        Geometry::union_all([ear(1.0), ear(-1.0)]),
        "iron",
    ));
    let reach = outer_radius(&profile, pivot) + 0.008;
    let arc = Spine3D::arc_3pt(
        [-reach, pivot, 0.0],
        [0.0, pivot + reach, 0.0],
        [reach, pivot, 0.0],
        10,
    );
    let lie = Pose::at([0.0, pivot, 0.0])
        .rotated(DQuat::from_rotation_x(70_f64.to_radians()))
        .compose(Pose::at([0.0, -pivot, 0.0]));
    out.push(("bail".to_owned(), moved(rope(arc, 0.0035, 6), lie), "iron"));
    out
}

/// A lantern's body, panes and ring, for the lantern family and the lamp post.
///
/// `height` tall from its base to the top of its ring, 0.13 m square (its roof 0.142), about
/// the Y axis: a base plate, four corner posts, a cap, four panes inset 2 mm between the
/// posts, a pyramid top overhanging the cap with a vent slot in each face, a ring to hang it by, a candle inside and two hinge pins on
/// the door's post. The ring's top is at `height`. Lit, the panes wear `lamp`; unlit, `horn`.
/// Slots `cast_iron`, `horn` or `lamp`, and `tallow`. Its heights scale with `height` from a
/// lantern 0.24 tall, its width does not.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one thing, built part by part in order"
)]
pub fn lantern(height: f64, lit: bool) -> Vec<(String, Geometry, &'static str)> {
    let s = height / 0.24;
    let (half, post) = (0.065, 0.012);
    let (base, cap, roof, ring_at) = (0.018 * s, 0.168 * s, 0.212 * s, 0.224 * s);
    let ring = 0.012 * s;
    let iron = |min: [f64; 3], max: [f64; 3], radius: f64| {
        let size = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        Geometry::rounded_box(size, radius.min(size[0].min(size[2]) * 0.4), 1).placed(Pose::at(min))
    };
    let mut out = Vec::new();
    out.push((
        "base".to_owned(),
        iron([-half, 0.0, -half], [half, base, half], 0.003),
        "cast_iron",
    ));
    let corner = half - post * 0.5 - 0.004;
    // Square posts with their arrises taken off 1.5 mm: eight sides, no cap rounding.
    let (h, c) = (post * 0.5, 0.0015);
    let section = [
        [h, -h + c],
        [h, h - c],
        [h - c, h],
        [-h + c, h],
        [-h, h - c],
        [-h, -h + c],
        [-h + c, -h],
        [h - c, -h],
    ];
    let posts = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| {
        Geometry::extrude(section, cap - base).placed(Pose::at([x * corner, base, z * corner]))
    });
    out.push(("posts".to_owned(), Geometry::union_all(posts), "cast_iron"));
    out.push((
        "cap".to_owned(),
        iron([-half, cap, -half], [half, cap + 0.012 * s, half], 0.003),
        "cast_iron",
    ));
    // The panes: between the posts, 2 mm in from their faces.
    let face = corner + post * 0.5 - 0.002;
    let span = (corner - post * 0.5) * 2.0;
    let pane = |turn: f64| {
        Geometry::cuboid([span, cap - base, 0.003]).placed(
            Pose::default()
                .rotated(DQuat::from_rotation_y(turn))
                .compose(Pose::at([-span * 0.5, base, face - 0.003])),
        )
    };
    out.push((
        "panes".to_owned(),
        Geometry::union_all([0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2].map(pane)),
        if lit { "lamp" } else { "horn" },
    ));
    // The top: a pyramid from the cap, overhanging it 6 mm, to a small square under the ring,
    // a vent in each face.
    let eave = cap + 0.012 * s;
    let (peak, over) = (0.012, half + 0.006);
    let pyramid = Geometry::hull([
        [-over, eave, -over],
        [over, eave, -over],
        [over, eave, over],
        [-over, eave, over],
        [-peak, roof, -peak],
        [peak, roof, -peak],
        [peak, roof, peak],
        [-peak, roof, peak],
    ]);
    let vent_y = eave + (roof - eave) * 0.35;
    let vents = [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2].map(|turn| {
        Geometry::cuboid([0.03, 0.005 * s, 0.03]).placed(
            Pose::default()
                .rotated(DQuat::from_rotation_y(turn))
                .compose(Pose::at([-0.015, vent_y, half * 0.55])),
        )
    });
    out.push((
        "top".to_owned(),
        pyramid.subtract(Geometry::union_all(vents)),
        "cast_iron",
    ));
    let loop_points: Vec<[f64; 3]> = (0..10)
        .map(|k| {
            let a = FRAC_PI_2 + TAU * f64::from(k) / 10.0;
            [ring * a.cos(), ring_at + ring * a.sin(), 0.0]
        })
        .collect();
    out.push((
        "ring".to_owned(),
        Geometry::sweep_curve_closed(
            Profile2D::circle(0.0025 * s.max(0.5), 6),
            Spine3D::polyline(loop_points),
        ),
        "cast_iron",
    ));
    out.push((
        "candle".to_owned(),
        Geometry::cylinder(0.011, 0.07 * s, 12).placed(Pose::at([0.0, base, 0.0])),
        "tallow",
    ));
    let pins = [0.05 * s, 0.13 * s].map(|y| {
        Geometry::cylinder(0.003, 0.02, 6).placed(Pose::at([
            corner + post * 0.5 + 0.002,
            y,
            corner,
        ]))
    });
    out.push(("pins".to_owned(), Geometry::union_all(pins), "cast_iron"));
    out
}

/// Points round a half ellipse from angle `from` through `sweep`, centre `c`, radii `r`.
fn arc(c: [f64; 2], r: [f64; 2], from: f64, sweep: f64, steps: u32) -> Vec<[f64; 2]> {
    (0..=steps)
        .map(|k| {
            let a = from + sweep * f64::from(k) / f64::from(steps);
            [c[0] + r[0] * a.cos(), c[1] + r[1] * a.sin()]
        })
        .collect()
}

/// A cut-out symbol outline (`loaf`, `shuttle`, `quill`, `tankard`, `key`, `wheat`, `wave`),
/// within a unit square, counter-clockwise.
///
/// A sign raises it as an extrusion a few millimetres proud: the outline is simple, has no
/// hole and keeps 5 % off the square's sides. `None` for a name it does not know.
#[must_use]
pub fn symbol(name: &str) -> Option<Vec<[f64; 2]>> {
    let points = match name {
        // A cob: a flat base and a dome.
        "loaf" => {
            let mut p = vec![[0.08, 0.22], [0.92, 0.22]];
            p.extend(arc([0.5, 0.26], [0.42, 0.5], 0.1, PI - 0.2, 12));
            p
        }
        // A weaver's shuttle: a lens pointed at both ends.
        "shuttle" => {
            let mut p = arc([0.5, 0.85], [0.6, 0.55], -PI * 0.5 - 0.72, 1.44, 8);
            p.extend(arc([0.5, 0.15], [0.6, 0.55], PI * 0.5 - 0.72, 1.44, 8));
            p
        }
        // A quill: a narrow vane along the diagonal with its shaft at the foot.
        "quill" => vec![
            [0.1, 0.06],
            [0.18, 0.1],
            [0.42, 0.3],
            [0.68, 0.5],
            [0.88, 0.76],
            [0.92, 0.94],
            [0.74, 0.9],
            [0.5, 0.72],
            [0.3, 0.5],
            [0.16, 0.24],
        ],
        // A tankard: its body, its handle off the right and its lid's thumb-piece.
        "tankard" => vec![
            [0.18, 0.08],
            [0.66, 0.08],
            [0.66, 0.24],
            [0.86, 0.3],
            [0.9, 0.5],
            [0.86, 0.66],
            [0.66, 0.7],
            [0.66, 0.8],
            [0.72, 0.88],
            [0.62, 0.92],
            [0.14, 0.86],
            [0.18, 0.8],
        ],
        // A key: its shaft and two bits along the bottom, then round its bow on the left.
        "key" => {
            let mut p = vec![
                [0.4, 0.44],
                [0.7, 0.44],
                [0.7, 0.24],
                [0.78, 0.24],
                [0.78, 0.34],
                [0.86, 0.34],
                [0.86, 0.24],
                [0.94, 0.24],
                [0.94, 0.56],
                [0.4, 0.56],
            ];
            p.extend(arc([0.24, 0.5], [0.18, 0.18], 0.45, TAU - 0.9, 14));
            p
        }
        // An ear of wheat: a tapered head of grains up a stalk.
        "wheat" => {
            let mut right = vec![[0.53, 0.05]];
            let mut left = vec![[0.47, 0.05]];
            for k in 0..6 {
                let y = 0.3 + 0.1 * f64::from(k);
                let w = 0.16 - 0.018 * f64::from(k);
                right.extend([[0.53, y - 0.05], [0.5 + w, y]]);
                left.extend([[0.47, y - 0.05], [0.5 - w, y]]);
            }
            right.push([0.5, 0.95]);
            let mut p = right;
            p.extend(left.into_iter().rev());
            p
        }
        // Water: a band with a wave along its top and bottom.
        "wave" => {
            let mut p: Vec<[f64; 2]> = (0..=16)
                .map(|k| {
                    let x = 0.05 + 0.9 * f64::from(k) / 16.0;
                    [x, 0.3 + 0.1 * (x * TAU * 1.5).sin()]
                })
                .collect();
            p.extend((0..=16).rev().map(|k| {
                let x = 0.05 + 0.9 * f64::from(k) / 16.0;
                [x, 0.6 + 0.1 * (x * TAU * 1.5).sin()]
            }));
            p
        }
        _ => return None,
    };
    Some(points)
}

thread_local! {
    /// Whether [`memo`] makes every value afresh on this thread: see [`fresh`].
    static FRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with [`memo`] making every value afresh on this thread, keeping nothing and reading
/// nothing kept: how a test makes a thing twice and compares two makes, not a make and its copy.
pub fn fresh<R>(f: impl FnOnce() -> R) -> R {
    let was = FRESH.with(|fresh| fresh.replace(true));
    let out = f();
    FRESH.with(|fresh| fresh.set(was));
    out
}

/// What [`memo`] holds: values by type and key.
type Memo = Mutex<HashMap<(TypeId, String), Box<dyn Any + Send>>>;

/// Memoise an expensive make (a drape) by key for the life of the process; deterministic.
///
/// The first call for a key makes the value and keeps a copy; every later call for that key
/// and type answers the copy. The key must name everything the make reads, so the same key
/// is the same value. Two threads asking for one key at once may both make it, and the
/// copies are the same. The lock is not held while `make` runs, so a make may memoise too.
pub fn memo<T: Clone + Send + 'static>(key: &str, make: impl FnOnce() -> T) -> T {
    static MEMO: OnceLock<Memo> = OnceLock::new();
    if FRESH.with(std::cell::Cell::get) {
        return make();
    }
    let memo = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
    let id = (TypeId::of::<T>(), key.to_owned());
    if let Some(value) = memo
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)
        .and_then(|value| value.downcast_ref::<T>())
    {
        return value.clone();
    }
    let value = make();
    memo.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(id)
        .or_insert_with(|| Box::new(value.clone()));
    value
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod tests {
    use std::collections::BTreeMap;

    use ashlar::{Building, Element, Instance, Part, UvMode};
    use ashlar_manifold::{ManifoldMesher, mesh_building};

    use super::*;

    /// A building of these elements, each slot bound to one library material.
    fn building(elements: Vec<(String, Geometry, &'static str)>) -> Building {
        let mut part = Part::builder("test:shape");
        let mut slots = std::collections::BTreeSet::new();
        for (id, geometry, slot) in elements {
            slots.insert(slot);
            part = part.element(Element::new(id, geometry, slot).uv(UvMode::Box));
        }
        let mut builder = Building::builder("test:shapes")
            .instance(Instance::new("shape", "test:shape"))
            .part(part.build().expect("a part"));
        for slot in slots {
            builder = builder.material(slot, "library:wood-floor");
        }
        builder.build().expect("a building")
    }

    /// Triangles each element draws at level 0, and the elements whose edges are not all
    /// matched: an open mesh.
    fn meshed(
        elements: Vec<(String, Geometry, &'static str)>,
    ) -> (BTreeMap<String, usize>, Vec<String>) {
        let meshed =
            mesh_building(&building(elements), &ManifoldMesher::default()).expect("meshes");
        #[allow(clippy::cast_possible_truncation, reason = "positions within a metre")]
        let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
        let mut triangles = BTreeMap::new();
        let mut open = Vec::new();
        for elements in meshed.parts.values() {
            let mut edges: BTreeMap<&str, BTreeMap<([i64; 3], [i64; 3]), i32>> = BTreeMap::new();
            for element in elements {
                *triangles.entry(element.id.clone()).or_default() += element.mesh.triangle_count();
                let mine = edges.entry(element.id.as_str()).or_default();
                for corners in element.mesh.corners() {
                    let p = corners.map(|i| key(element.mesh.positions[i]));
                    for k in 0..3 {
                        if p[k] != p[(k + 1) % 3] {
                            *mine.entry((p[k], p[(k + 1) % 3])).or_default() += 1;
                        }
                    }
                }
            }
            for (id, edges) in edges {
                if edges
                    .iter()
                    .any(|((a, b), n)| edges.get(&(*b, *a)).copied().unwrap_or(0) != *n)
                {
                    open.push(id.to_owned());
                }
            }
        }
        (triangles, open)
    }

    fn barrel() -> Vec<[f64; 2]> {
        // A barrel's profile: chime, bulge, chime, the heads recessed 15 mm.
        let (h, bilge, head, wall) = (0.8, 0.28, 0.24, 0.018);
        let r = |y: f64| head + (bilge - head) * (1.0 - ((y / h) * 2.0 - 1.0).powi(2));
        let mut outer: Vec<[f64; 2]> = (0..=10)
            .map(|k| {
                let y = h * f64::from(k) / 10.0;
                [r(y), y]
            })
            .collect();
        let mut p = vec![[0.0, 0.015], [head - wall, 0.015], [head - wall, 0.0]];
        p.append(&mut outer);
        p.extend([[head - wall, h], [head - wall, h - 0.015], [0.0, h - 0.015]]);
        p
    }

    #[test]
    fn the_outer_radius_is_the_widest_edge_at_a_height() {
        let profile = barrel();
        assert!((outer_radius(&profile, 0.4) - 0.28).abs() < 1e-9);
        assert!((outer_radius(&profile, 0.0) - 0.24).abs() < 1e-9);
        assert_eq!(outer_radius(&profile, 2.0), 0.0);
    }

    #[test]
    fn a_staved_barrel_with_its_hoops_meshes_closed_at_its_count() {
        let profile = barrel();
        let mut elements = vec![("staves".to_owned(), staved(&profile, 18, true), "furniture")];
        for (k, y) in [0.08, 0.25, 0.55, 0.72].into_iter().enumerate() {
            elements.push((
                format!("hoop-{k}"),
                hoop(&profile, y, 0.032, 0.003, 18),
                "iron",
            ));
        }
        let (triangles, open) = meshed(elements);
        assert!(open.is_empty(), "{open:?}");
        let seamless = meshed(vec![(
            "staves".to_owned(),
            staved(&profile, 18, false),
            "furniture",
        )]);
        // Pinned: the seams cost what they cost, and a barrel stays under its 3,500.
        assert_eq!(triangles["staves"], 1_400, "staves {triangles:?}");
        assert_eq!(seamless.0["staves"], 536, "seamless staves");
        assert_eq!(triangles["hoop-0"], 288, "a hoop");
        assert!(triangles.values().sum::<usize>() < 3_500);
    }

    #[test]
    fn a_split_log_and_its_bark_mesh_closed_at_their_count() {
        let [wood, bark] = split_log(0.45, 0.07, 1.4, 3);
        let (triangles, open) = meshed(vec![
            ("wood".to_owned(), wood, "furniture"),
            ("bark".to_owned(), bark, "bark"),
        ]);
        assert!(open.is_empty(), "{open:?}");
        assert_eq!((triangles["wood"], triangles["bark"]), (20, 36));
    }

    #[test]
    fn rope_nail_and_stake_mesh_closed_at_their_count() {
        let coil = Spine3D::helix(0.1, 0.4, 5.0, 80);
        let (triangles, open) = meshed(vec![
            ("rope".to_owned(), rope(coil, 0.009, 8), "rope"),
            (
                "nail".to_owned(),
                nail([0.0, 0.5, 0.0], [0.0, 0.0, 1.0], 0.004),
                "iron",
            ),
            (
                "stake".to_owned(),
                riven([0.3, 0.0, 0.0], [0.3, 1.1, 0.02], [0.05, 0.04], 7, 0.08, 9),
                "weathered",
            ),
        ]);
        assert!(open.is_empty(), "{open:?}");
        assert_eq!(
            (triangles["rope"], triangles["nail"], triangles["stake"]),
            (1_292, 78, 38)
        );
    }

    #[test]
    fn the_bucket_meshes_closed_at_its_count() {
        let (triangles, open) = meshed(bucket(0.28, 0.30, 0.25, 1));
        assert!(open.is_empty(), "{open:?}");
        // The bucket family's ceiling is 900 at level 0, its water disc to come.
        assert_eq!(triangles.values().sum::<usize>(), 820, "{triangles:?}");
    }

    #[test]
    fn the_lantern_meshes_closed_at_its_count_and_its_ring_tops_it() {
        for lit in [false, true] {
            let elements = lantern(0.24, lit);
            let panes = elements.iter().find(|e| e.0 == "panes").expect("panes");
            assert_eq!(panes.2, if lit { "lamp" } else { "horn" });
            let top = elements
                .iter()
                .filter_map(|e| e.1.bounds())
                .map(|[_, hi]| hi.y)
                .fold(f64::NEG_INFINITY, f64::max);
            assert!((top - 0.24).abs() < 0.002, "the ring tops out at {top}");
            let (triangles, open) = meshed(elements);
            assert!(open.is_empty(), "{open:?}");
            // The lantern family's ceiling is 900 at level 0.
            assert_eq!(triangles.values().sum::<usize>(), 576, "{triangles:?}");
        }
    }

    #[test]
    fn every_symbol_is_a_simple_outline_in_the_unit_square() {
        for name in [
            "loaf", "shuttle", "quill", "tankard", "key", "wheat", "wave",
        ] {
            let points = symbol(name).unwrap_or_else(|| panic!("{name}"));
            assert!(
                points.iter().flatten().all(|v| (0.0..=1.0).contains(v)),
                "{name}"
            );
            let area: f64 = (0..points.len())
                .map(|k| {
                    let (a, b) = (points[k], points[(k + 1) % points.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum();
            assert!(area > 0.0, "{name} is not counter-clockwise");
            Geometry::extrude(points, 0.003)
                .check()
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        assert!(symbol("anchor").is_none());
    }

    #[test]
    fn memo_makes_once_a_key() {
        let mut made = 0;
        let a = memo("test:memo-a", || {
            made += 1;
            vec![1.0_f64, 2.0]
        });
        let b = memo("test:memo-a", || {
            made += 1;
            vec![3.0_f64]
        });
        assert_eq!((a, b, made), (vec![1.0, 2.0], vec![1.0, 2.0], 1));
        // Another type under the same key is its own value.
        assert_eq!(memo("test:memo-a", || 7_u32), 7);
    }

    #[test]
    fn fresh_makes_every_value_and_keeps_none() {
        let kept = memo("test:memo-fresh", || 1_u64);
        assert_eq!(fresh(|| memo("test:memo-fresh", || 2_u64)), 2);
        assert_eq!(fresh(|| memo("test:memo-fresh-new", || 3_u64)), 3);
        assert_eq!(memo("test:memo-fresh", || 4_u64), kept);
        assert_eq!(
            memo("test:memo-fresh-new", || 5_u64),
            5,
            "a fresh make is not kept"
        );
    }
}
