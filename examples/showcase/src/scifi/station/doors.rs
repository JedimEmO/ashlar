//! The station's doors: the sliding bulkhead between sections, its back
//! frame, the cabin hatch and the open arch frame.
//!
//! A door is authored in its doorway's frame: the middle of the opening at
//! the part origin on the deck, `X` along the wall, `Y` up and `+Z` into the
//! room the door faces. A bulkhead's origin is on that room's wall face and
//! the wall runs back from it to `-Z`; a hatch's is on the partition's middle
//! plane.
//!
//! A door's leaves slide on [`Joint::slider`]s that each `close` the
//! doorway's portal, so a plain `Floorplan` doorway with one of these in it
//! shuts for the portal culler while its leaves stand shut. Authored shut:
//! position zero covers the opening, and the open limit stands every leaf
//! inside its housing, clear of the opening. A seal is the same piece with
//! no joints, its lamp red and a red bar across its leaves, where a
//! neighbouring section is not built.

use ashlar::{
    Axis, Element, Geometry, Joint, MaterialDefinition, ParamValue, Part, PartBuilder, Pose,
    ValidationError,
};

use super::{bevelled, boxed, rounded, solid, tuned};

/// A bulkhead's clear opening, width by height.
pub const BULKHEAD: [f64; 2] = [1.6, 2.2];
/// A bulkhead frame's width, height and how far it stands proud.
pub const BULKHEAD_FRAME: [f64; 3] = [3.6, 2.75, 0.16];
/// How far each bulkhead leaf slides open.
pub const BULKHEAD_SLIDE: f64 = 0.85;
/// Where a bulkhead's leaves run inside its frame, from and to along `Z`.
pub const LEAF_TRACK: [f64; 2] = [0.05, 0.11];
/// The threshold plate's width and depth, back from the frame's face.
pub const SILL: [f64; 2] = [1.6, 0.62];
/// The height of a bulkhead leaf's stepped seam.
const STEP: f64 = 1.1;

/// What a bulkhead is for: a door that slides, or a seal that does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bulkhead {
    /// Two leaves on sliders closing `door`'s portal, its lamp green.
    Door,
    /// The leaves fixed shut and the lamp red.
    Seal,
}

/// How far either side of the middle the stepped seam runs, below and above
/// [`STEP`].
const JOG: f64 = 0.04;

/// One leaf of a bulkhead, `side` -1 for `leaf-a` (it opens to `-X`) and +1
/// for `leaf-b`, meeting its twin in a stepped seam.
///
/// Below the step the seam is [`JOG`] to `+X` of the middle, above it as far
/// to `-X`, so the two leaves lock together. Each leaf's face is cut back
/// along its edge of the seam, so shut, the two show a dark V a little over
/// 2 cm wide that turns at the step. A hairline between two leaves of one
/// paint is lost at the far end of a corridor; the V reads there.
fn leaf_geometry(side: f64) -> Geometry {
    let [w, h] = BULKHEAD;
    let outer = side * (w * 0.5 + 0.02);
    let [z0, z1] = LEAF_TRACK;
    let span = |seam: f64, y0: f64, y1: f64| {
        let (a, b) = if side < 0.0 {
            (outer, seam)
        } else {
            (seam, outer)
        };
        boxed([a, y0, z0], [b, y1, z1])
    };
    let (g, deep) = (0.011, z1 - 0.012);
    let groove = Geometry::union_all([
        boxed([JOG - g, 0.0, deep], [JOG + g, STEP + g, z1 + 0.01]),
        boxed([-JOG - g, STEP - g, deep], [JOG + g, STEP + g, z1 + 0.01]),
        boxed([-JOG - g, STEP - g, deep], [-JOG + g, h + 0.01, z1 + 0.01]),
    ]);
    Geometry::union_all([span(JOG, 0.02, STEP), span(-JOG, STEP, h)])
        .subtract(groove.cut_material("dark"))
}

/// The bulkhead's leaves, their chevrons and the viewing slit, on their
/// joints when the piece is a door.
fn leaves(mut part: PartBuilder, door: &str, kind: Bulkhead) -> PartBuilder {
    let [w, _] = BULKHEAD;
    for (name, side) in [("leaf-a", -1.0), ("leaf-b", 1.0)] {
        let mut body = leaf_geometry(side);
        if side > 0.0 {
            // The viewing slit, a dark recess at eye height.
            body = body.subtract(
                boxed(
                    [0.28, 1.42, LEAF_TRACK[1] - 0.025],
                    [0.36, 1.8, LEAF_TRACK[1] + 0.01],
                )
                .cut_material("dark"),
            );
        }
        let (a, b) = if side < 0.0 {
            (-w * 0.5, -0.04)
        } else {
            (0.04, w * 0.5)
        };
        let chevrons = boxed([a, 0.05, LEAF_TRACK[1]], [b, 0.42, LEAF_TRACK[1] + 0.004]);
        let ribs = Geometry::union_all([
            boxed(
                [a + 0.05, 0.6, LEAF_TRACK[1]],
                [b - 0.05, 0.64, LEAF_TRACK[1] + 0.01],
            ),
            boxed(
                [a + 0.05, 2.0, LEAF_TRACK[1]],
                [b - 0.05, 2.04, LEAF_TRACK[1] + 0.01],
            ),
        ]);
        let mut leaf = solid(name, body, "door").interior();
        let mut stripe = Element::new(format!("{name}-chevrons"), chevrons, "hazard").interior();
        let mut ribbed = Element::new(format!("{name}-ribs"), ribs, "rib").interior();
        if kind == Bulkhead::Door {
            leaf = leaf.on_joint(name);
            stripe = stripe.on_joint(name);
            ribbed = ribbed.on_joint(name);
            let range = if side < 0.0 {
                [-BULKHEAD_SLIDE, 0.0]
            } else {
                [0.0, BULKHEAD_SLIDE]
            };
            part = part.joint(
                Joint::slider(name, Pose::at([0.0, 0.0, 0.08]), Axis::X, range).closing(door),
            );
        } else {
            leaf = leaf.standalone();
            // A seal says so where it is seen: a red bar across each leaf at
            // head height, under the rib, which a lamp over the frame's head
            // is not from a doorway's length away.
            part = part.element(
                Element::new(
                    format!("{name}-sealed"),
                    rounded(
                        [a + 0.12, 1.86, LEAF_TRACK[1]],
                        [b - 0.12, 1.92, LEAF_TRACK[1] + 0.014],
                        0.006,
                    ),
                    "lamp-red",
                )
                .interior()
                .standalone(),
            );
        }
        part = part.element(leaf).element(stripe).element(ribbed);
    }
    part
}

/// A sliding bulkhead in a doorway of [`BULKHEAD`]: a frame of
/// [`BULKHEAD_FRAME`] standing proud of the wall with a housing either side
/// for the leaves, hazard stripes down the jambs, a status lamp over the
/// head, the `panel` that works it and a threshold `sill` reaching back
/// across the wall and the collar beyond it. Two leaves 0.82 m wide meet in
/// a stepped seam and each slides [`BULKHEAD_SLIDE`] into its housing.
///
/// A [`Bulkhead::Door`]'s leaves are on sliders `leaf-a` and `leaf-b` that
/// close `door`; a [`Bulkhead::Seal`] has no joints.
///
/// # Errors
///
/// What the part refuses.
pub fn bulkhead(id: &str, door: &str, kind: Bulkhead) -> Result<Part, ValidationError> {
    let [w, h] = BULKHEAD;
    let [fw, fh, proud] = BULKHEAD_FRAME;
    let (x0, x1) = (w * 0.5, fw * 0.5);
    let mut part = Part::builder(id);
    for (side, sign) in [("east", 1.0), ("west", -1.0)] {
        let (a, b) = if sign > 0.0 { (x0, x1) } else { (-x1, -x0) };
        let housing = bevelled([a, 0.0, 0.0], [b, fh, proud], 0.02).subtract(
            boxed(
                [a + 0.08, 0.18, proud - 0.012],
                [b - 0.08, fh - 0.5, proud + 0.01],
            )
            .cut_material("rib"),
        );
        let (s0, s1) = if sign > 0.0 {
            (x0, x0 + 0.07)
        } else {
            (-x0 - 0.07, -x0)
        };
        part = part
            .element(solid(&format!("housing-{side}"), housing, "door").interior())
            .element(
                Element::new(
                    format!("jamb-{side}"),
                    boxed([s0, 0.0, proud], [s1, h, proud + 0.004]),
                    "hazard",
                )
                .interior(),
            );
    }
    let lamp = if kind == Bulkhead::Door {
        "lamp-green"
    } else {
        "lamp-red"
    };
    part = part
        .element(
            Element::new(
                "head",
                bevelled([-x0, h, 0.0], [x0, fh, proud], 0.015),
                "door",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp",
                rounded(
                    [-0.09, h + 0.2, proud],
                    [0.09, h + 0.27, proud + 0.03],
                    0.008,
                ),
                lamp,
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "panel",
                rounded(
                    [x0 + 0.18, 1.12, proud],
                    [x0 + 0.36, 1.42, proud + 0.035],
                    0.006,
                ),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "sill",
                bevelled(
                    [-SILL[0] * 0.5, 0.0, proud - SILL[1]],
                    [SILL[0] * 0.5, 0.022, proud],
                    0.004,
                ),
                "hazard-floor",
            )
            .interior(),
        );
    leaves(part, door, kind).build()
}

/// The frame on the other side of a junction from a [`bulkhead`]: jambs and
/// a head 0.10 m proud round an opening of [`BULKHEAD`], with hazard stripes
/// on the jambs, narrow enough for a corridor 2.25 m wide.
///
/// # Errors
///
/// What the part refuses.
pub fn bulkhead_back(id: &str) -> Result<Part, ValidationError> {
    let [w, h] = BULKHEAD;
    let (x0, x1, proud) = (w * 0.5, 1.05, 0.10);
    let mut part = Part::builder(id).element(
        Element::new(
            "head",
            bevelled([-x1, h, 0.0], [x1, h + 0.3, proud], 0.015),
            "rib",
        )
        .interior(),
    );
    for (side, sign) in [("east", 1.0), ("west", -1.0)] {
        let (a, b) = if sign > 0.0 { (x0, x1) } else { (-x1, -x0) };
        let (s0, s1) = if sign > 0.0 {
            (x0, x0 + 0.06)
        } else {
            (-x0 - 0.06, -x0)
        };
        part = part
            .element(
                solid(
                    &format!("jamb-{side}"),
                    bevelled([a, 0.0, 0.0], [b, h, proud], 0.015),
                    "rib",
                )
                .interior(),
            )
            .element(
                Element::new(
                    format!("stripe-{side}"),
                    boxed([s0, 0.0, proud], [s1, h, proud + 0.004]),
                    "hazard",
                )
                .interior(),
            );
    }
    part.build()
}

/// A cabin hatch's measures: clear width, how far its housing reaches past
/// the opening and to which side (`+1` towards `+X`).
#[derive(Clone, Copy, Debug)]
pub struct Hatch {
    /// The clear opening's width; the height is 2.1 m.
    pub width: f64,
    /// How far the housing reaches past the opening's edge.
    pub housing: f64,
    /// `+1.0` when the leaf slides to `+X`, `-1.0` to `-X`.
    pub side: f64,
    /// Whether the leaf slides; a fixed one is a seal.
    pub sliding: bool,
}

/// The hatch's height.
pub const HATCH_HEIGHT: f64 = 2.1;

/// A cabin hatch in a partition `2 * half` thick: on the corridor side
/// (`-Z`) a surround 0.06 m proud whose head stays under the trays; on the
/// room side a frame 2.45 m high and 0.12 m deep whose housing holds the
/// leaf. The leaf is 2 cm wider than the opening and slides its width plus
/// nothing more into the housing on its joint `leaf`, which closes `door`.
/// A hatch that does not slide has its lamp red.
///
/// # Errors
///
/// What the part refuses.
pub fn hatch(id: &str, door: &str, half: f64, spec: Hatch) -> Result<Part, ValidationError> {
    let (x0, h) = (spec.width * 0.5, HATCH_HEIGHT);
    let s = spec.side;
    let mut part = Part::builder(id);
    // The corridor side.
    let back = [-half - 0.06, -half];
    for (name, a, b) in [("jamb-a", -x0 - 0.2, -x0), ("jamb-b", x0, x0 + 0.2)] {
        part = part.element(
            solid(
                &format!("surround-{name}"),
                bevelled([a, 0.0, back[0]], [b, 2.2, back[1]], 0.01),
                "rib",
            )
            .interior(),
        );
    }
    part = part.element(
        Element::new(
            "surround-head",
            bevelled([-x0 - 0.2, h, back[0]], [x0 + 0.2, 2.2, back[1]], 0.008),
            "rib",
        )
        .interior(),
    );
    // The room side: the far jamb, the head and the housing.
    let front = [half, half + 0.12];
    let far = -s * x0;
    let (ja, jb) = if s > 0.0 {
        (far - 0.15, far)
    } else {
        (far, far + 0.15)
    };
    let reach = s * (x0 + spec.housing);
    let (ha, hb) = if s > 0.0 { (x0, reach) } else { (reach, -x0) };
    let lamp = if spec.sliding {
        "lamp-green"
    } else {
        "lamp-red"
    };
    part = part
        .element(
            solid(
                "jamb",
                bevelled([ja, 0.0, front[0]], [jb, h, front[1]], 0.01),
                "door",
            )
            .interior(),
        )
        .element(
            Element::new(
                "head",
                bevelled(
                    [ja.min(ha), h, front[0]],
                    [jb.max(hb), 2.45, front[1]],
                    0.012,
                ),
                "door",
            )
            .interior(),
        )
        .element(
            solid(
                "housing",
                bevelled([ha, 0.0, front[0]], [hb, h, front[1]], 0.015),
                "door",
            )
            .interior(),
        )
        .element(
            Element::new(
                "lamp",
                rounded([-0.07, 2.14, back[0] - 0.02], [0.07, 2.19, back[0]], 0.006),
                lamp,
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "panel",
                rounded(
                    [s * (x0 + 0.06) - 0.05, 1.1, back[0] - 0.02],
                    [s * (x0 + 0.06) + 0.05, 1.32, back[0]],
                    0.005,
                ),
                "screen",
            )
            .interior()
            .standalone(),
        );
    // The leaf: the opening's width and 2 cm over on the housing's side.
    let (la, lb) = if s > 0.0 {
        (-x0, x0 + 0.02)
    } else {
        (-x0 - 0.02, x0)
    };
    let track = [half + 0.035, half + 0.085];
    let body = boxed([la, 0.01, track[0]], [lb, h - 0.005, track[1]]).subtract(
        boxed(
            [la + 0.12, 1.45, track[1] - 0.012],
            [lb - 0.12, 1.75, track[1] + 0.01],
        )
        .cut_material("dark"),
    );
    let trim = Geometry::union_all([
        boxed(
            [la + 0.04, 0.05, track[1]],
            [lb - 0.04, 0.35, track[1] + 0.004],
        ),
        boxed(
            [la + 0.04, 1.9, track[1]],
            [lb - 0.04, 1.94, track[1] + 0.008],
        ),
    ]);
    let mut leaf = solid("leaf", body, "door").interior();
    let mut kick = Element::new("leaf-trim", trim, "hazard").interior();
    if spec.sliding {
        let range = if s > 0.0 {
            [0.0, spec.width]
        } else {
            [-spec.width, 0.0]
        };
        part = part.joint(
            Joint::slider("leaf", Pose::at([0.0, 0.0, half + 0.06]), Axis::X, range).closing(door),
        );
        leaf = leaf.on_joint("leaf");
        kick = kick.on_joint("leaf");
    } else {
        leaf = leaf.standalone();
    }
    part.element(leaf).element(kick).build()
}

/// An open arch's frame round an opening `width` by `height` in a partition
/// `2 * half` thick: jambs and a head 0.07 m proud on both sides, the
/// corridor's head kept under the trays.
///
/// # Errors
///
/// What the part refuses.
pub fn arch_frame(id: &str, width: f64, height: f64, half: f64) -> Result<Part, ValidationError> {
    let x0 = width * 0.5;
    let mut part = Part::builder(id);
    for (face, z0, z1) in [("back", -half - 0.07, -half), ("front", half, half + 0.07)] {
        let top = if z0 < 0.0 {
            (height + 0.015).min(2.215)
        } else {
            height + 0.18
        };
        for (name, a, b) in [("a", -x0 - 0.16, -x0), ("b", x0, x0 + 0.16)] {
            part = part.element(
                solid(
                    &format!("{face}-jamb-{name}"),
                    bevelled([a, 0.0, z0], [b, top, z1], 0.012),
                    "rib",
                )
                .interior(),
            );
        }
        part = part.element(
            Element::new(
                format!("{face}-head"),
                boxed([-x0 - 0.16, height, z0], [x0 + 0.16, top, z1]),
                "rib",
            )
            .interior(),
        );
    }
    part.build()
}

/// A fixed shutter behind an open arch of `width` by `height` in a partition
/// `2 * half` thick, on its room side (`+Z`) just past the
/// [`arch_frame`]'s front, with the red bar of a seal facing back through
/// the arch: what closes a room that is not dressed yet while the arch is in
/// the walk's view.
///
/// # Errors
///
/// What the part refuses.
pub fn arch_seal(id: &str, width: f64, height: f64, half: f64) -> Result<Part, ValidationError> {
    let x = width * 0.5 + 0.1;
    let z = [half + 0.075, half + 0.125];
    let ribs = Geometry::union_all([
        boxed([-x + 0.06, 0.6, z[0] - 0.01], [x - 0.06, 0.64, z[0]]),
        boxed([-x + 0.06, 2.0, z[0] - 0.01], [x - 0.06, 2.04, z[0]]),
    ]);
    Part::builder(id)
        .element(
            solid(
                "shutter",
                boxed([-x, 0.01, z[0]], [x, height + 0.1, z[1]]),
                "door",
            )
            .interior()
            .standalone(),
        )
        .element(Element::new("ribs", ribs, "rib").interior())
        .element(
            Element::new(
                "sealed",
                rounded(
                    [-x + 0.15, 1.86, z[0] - 0.014],
                    [x - 0.15, 1.92, z[0]],
                    0.006,
                ),
                "lamp-red",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// One of each door at the hab's sizes.
///
/// # Errors
///
/// The first door that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        bulkhead("station:bulkhead", "bulkhead", Bulkhead::Door)?,
        bulkhead("station:seal", "bulkhead", Bulkhead::Seal)?,
        bulkhead_back("station:bulkhead-back")?,
        hatch(
            "station:hatch",
            "hatch",
            0.075,
            Hatch {
                width: 1.0,
                housing: 1.1,
                side: 1.0,
                sliding: true,
            },
        )?,
        arch_frame("station:arch-frame", 1.8, 2.2, 0.075)?,
        arch_seal("station:arch-seal", 1.8, 2.2, 0.075)?,
    ])
}

/// The doors' leaf paint, chipped at its knocks rather than flaked all over.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    vec![(
        "station:door-leaf".to_owned(),
        tuned(
            "library:painted-metal",
            &[("color", Color([0.30, 0.32, 0.33])), ("wear", Float(0.28))],
        ),
    )]
}
