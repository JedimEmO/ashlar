//! A cabin's fittings: the fold-down desk with its screen and flip seat, a
//! shelf and a rail of wall hooks.
//!
//! Each is authored in its wall's frame, centred on `X`: the wall face at
//! `Z = 0`, the room towards `+Z` and `Y` up from the deck. What things stand
//! on is a socket with a surface, `top`; what hangs is on hook sockets
//! `peg-0`, `peg-1` and so on.

use ashlar::{
    Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Socket, SocketSurface, UvMode,
    ValidationError,
};
use ashlar_cloth::{CushionSpec, Dent, cushion};
use glam::DQuat;

use super::{bevelled, boxed, rod_z, rounded, solid, tuned};

/// The desk's top: width, depth and height.
pub const DESK: [f64; 3] = [1.0, 0.5, 0.75];
/// The shelf's width, depth and the height of its top.
pub const SHELF: [f64; 3] = [0.9, 0.22, 1.62];
/// The hooks' height on the wall and their spacing.
pub const HOOKS: [f64; 2] = [1.62, 0.2];

/// The fold-down desk: a top [`DESK`] on a wall rail and two struts, a
/// screen on the wall over it, and a flip seat on a pedestal in front.
/// Things stand on its `top`.
///
/// # Errors
///
/// What the part refuses.
pub fn fold_desk(id: &str) -> Result<Part, ValidationError> {
    let [w, d, y] = DESK;
    let x = w * 0.5;
    let struts = Geometry::union_all([
        Geometry::sweep(
            [
                [-0.015, -0.01],
                [0.015, -0.01],
                [0.015, 0.01],
                [-0.015, 0.01],
            ],
            [[-x + 0.1, y - 0.42, 0.01], [-x + 0.1, y - 0.03, d - 0.08]],
        ),
        Geometry::sweep(
            [
                [-0.015, -0.01],
                [0.015, -0.01],
                [0.015, 0.01],
                [-0.015, 0.01],
            ],
            [[x - 0.1, y - 0.42, 0.01], [x - 0.1, y - 0.03, d - 0.08]],
        ),
        boxed([-x - 0.04, y - 0.46, 0.0], [x + 0.04, y - 0.38, 0.012]),
        boxed([-x - 0.04, y - 0.04, 0.0], [x + 0.04, y, 0.02]),
    ]);
    let seat_z = d + 0.32;
    Part::builder(id)
        .element(
            solid(
                "top",
                rounded([-x, y - 0.03, 0.0], [x, y, d], 0.012),
                "desk",
            )
            .interior(),
        )
        .element(Element::new("struts", struts, "rib").interior())
        .element(
            Element::new(
                "screen-frame",
                bevelled([-0.34, y + 0.28, 0.0], [0.34, y + 0.72, 0.035], 0.008),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "screen",
                boxed([-0.3, y + 0.32, 0.035], [0.3, y + 0.68, 0.04]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            solid(
                "seat",
                seat_cushion()?.placed(Pose::at([0.0, 0.428, seat_z])),
                "cushion",
            )
            .uv(UvMode::Intrinsic)
            .interior(),
        )
        .element(
            Element::new(
                "seat-pan",
                rounded(
                    [-0.19, 0.415, seat_z - 0.18],
                    [0.19, 0.432, seat_z + 0.18],
                    0.006,
                ),
                "rib",
            )
            .interior(),
        )
        .element(
            Element::new(
                "pedestal",
                Geometry::union_all([
                    Geometry::cylinder(0.03, 0.42, 14).placed(Pose::at([0.0, 0.0, seat_z])),
                    Geometry::cylinder(0.16, 0.02, 20).placed(Pose::at([0.0, 0.0, seat_z])),
                ]),
                "rib",
            )
            .interior(),
        )
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, y, d * 0.5]),
            SocketSurface::new([w - 0.06, d - 0.06]).clear(0.26),
        ))
        .build()
}

/// The flip seat's cushion, bottom at `y = 0` and centred: a pad stitched
/// down in three rows of buttons, its seam wrinkled where it has been sat on.
fn seat_cushion() -> Result<Geometry, ValidationError> {
    let tufts = (0..3)
        .flat_map(|i| {
            (0..3).map(move |j| [-0.12 + 0.12 * f64::from(i), -0.11 + 0.11 * f64::from(j)])
        })
        .collect();
    let (geometry, _) = cushion(&CushionSpec {
        size: [0.4, 0.38],
        corner: 0.035,
        height: 0.07,
        edge: 0.045,
        fullness: 0.7,
        pinch: 0.1,
        tufts,
        tuft_depth: 0.012,
        dents: vec![Dent {
            at: [0.0, 0.02],
            radius: 0.15,
            depth: 0.01,
        }],
        resolution: 0.012,
        wrinkle: 0.002,
        seed: 7,
        ..CushionSpec::default()
    })?;
    Ok(geometry)
}

/// A shelf [`SHELF`] on two brackets with a lip at its front. Things stand
/// on its `top`.
///
/// # Errors
///
/// What the part refuses.
pub fn shelf(id: &str) -> Result<Part, ValidationError> {
    let [w, d, y] = SHELF;
    let x = w * 0.5;
    let brackets = Geometry::union_all([
        boxed([-x + 0.08, y - 0.2, 0.0], [-x + 0.1, y - 0.02, 0.012]),
        boxed([x - 0.1, y - 0.2, 0.0], [x - 0.08, y - 0.02, 0.012]),
        Geometry::sweep(
            [
                [-0.01, -0.006],
                [0.01, -0.006],
                [0.01, 0.006],
                [-0.01, 0.006],
            ],
            [
                [-x + 0.09, y - 0.19, 0.012],
                [-x + 0.09, y - 0.025, d - 0.03],
            ],
        ),
        Geometry::sweep(
            [
                [-0.01, -0.006],
                [0.01, -0.006],
                [0.01, 0.006],
                [-0.01, 0.006],
            ],
            [[x - 0.09, y - 0.19, 0.012], [x - 0.09, y - 0.025, d - 0.03]],
        ),
    ]);
    Part::builder(id)
        .element(
            Element::new(
                "board",
                bevelled([-x, y - 0.025, 0.0], [x, y, d], 0.004),
                "tray",
            )
            .interior(),
        )
        .element(
            Element::new("lip", boxed([-x, y, d - 0.012], [x, y + 0.03, d]), "tray").interior(),
        )
        .element(Element::new("brackets", brackets, "rib").interior())
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, y, (d - 0.012) * 0.5]),
            SocketSurface::new([w - 0.04, d - 0.04]).clear(0.32),
        ))
        .build()
}

/// A rail of `count` wall hooks at [`HOOKS`], each a socket `peg-{k}` at the
/// hook's tip.
///
/// # Errors
///
/// What the part refuses.
pub fn hooks(id: &str, count: u32) -> Result<Part, ValidationError> {
    let [y, pitch] = HOOKS;
    let span = pitch * f64::from(count.max(1) - 1);
    let x0 = -span * 0.5;
    let mut pegs = Vec::new();
    let mut part = Part::builder(id).element(
        Element::new(
            "rail",
            bevelled(
                [x0 - 0.08, y - 0.03, 0.0],
                [x0 + span + 0.08, y + 0.03, 0.015],
                0.004,
            ),
            "rib",
        )
        .interior(),
    );
    for k in 0..count {
        let x = x0 + pitch * f64::from(k);
        pegs.push(rod_z(0.008, 0.015, 0.07, x, y, 10));
        pegs.push(Geometry::sweep(
            super::circle(0.008, 8),
            [[x, y - 0.006, 0.07], [x, y + 0.035, 0.085]],
        ));
        part = part.socket(Socket::new(
            format!("peg-{k}"),
            Pose::at([x, y + 0.02, 0.07]),
        ));
    }
    part.element(Element::new("pegs", Geometry::union_all(pegs), "tray").interior())
        .build()
}

/// The kit bag's body: across, up and how thick it is in the middle.
pub const BAG: [f64; 3] = [0.36, 0.44, 0.16];

/// A kit bag hung by its strap from the hook at `peg` (`[x, y]` on a rail
/// of [`hooks`], in the same wall frame): a stuffed canvas body slumped
/// against the wall, a flap over its mouth held by two straps with buckles,
/// and the carrying strap looped over the hook. A jacket of two flat sheets
/// read as a tarp; a bag's bulk and straps read at a glance.
///
/// # Errors
///
/// What the part or its cushion refuses.
pub fn bag(id: &str, peg: [f64; 2]) -> Result<Part, ValidationError> {
    let [w, h, t] = BAG;
    let [x, hook] = peg;
    let top = hook - 0.12;
    let mid = top - h * 0.5;
    // A cushion stood on its edge: its thickness out from the wall, its
    // plan's depth down the wall.
    let upright = |y: f64, z: f64| {
        Pose::at([x, y, z]).rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2))
    };
    let (body, _) = cushion(&CushionSpec {
        size: [w, h],
        corner: 0.06,
        height: t,
        edge: 0.07,
        fullness: 0.55,
        pinch: 0.25,
        dents: vec![Dent {
            at: [0.05, 0.1],
            radius: 0.12,
            depth: 0.025,
        }],
        resolution: 0.018,
        wrinkle: 0.005,
        seed: 11,
        ..CushionSpec::default()
    })?;
    let (flap, _) = cushion(&CushionSpec {
        size: [w - 0.03, 0.16],
        corner: 0.04,
        height: 0.018,
        edge: 0.012,
        fullness: 0.8,
        pinch: 0.0,
        resolution: 0.02,
        wrinkle: 0.002,
        seed: 12,
        ..CushionSpec::default()
    })?;
    // The flap lies over the top of the body's face, where it is about as
    // thick as its middle.
    let face = 0.012 + t * 0.82;
    let strap = Geometry::sweep(
        super::circle(0.007, 8),
        [
            [x - w * 0.32, top - 0.03, 0.04],
            [x - 0.02, hook + 0.035, 0.075],
            [x + 0.02, hook + 0.035, 0.075],
            [x + w * 0.32, top - 0.03, 0.04],
        ],
    );
    let mut ties = Vec::new();
    let mut buckles = Vec::new();
    for side in [-1.0, 1.0] {
        let bx = x + side * w * 0.22;
        ties.push(boxed(
            [bx - 0.016, top - 0.2, face - 0.004],
            [bx + 0.016, top - 0.02, face + 0.022],
        ));
        buckles.push(bevelled(
            [bx - 0.022, top - 0.17, face + 0.018],
            [bx + 0.022, top - 0.135, face + 0.028],
            0.003,
        ));
    }
    Part::builder(id)
        .element(
            Element::new("body", body.placed(upright(mid, 0.012)), "cushion")
                .uv(UvMode::Intrinsic)
                .interior(),
        )
        .element(
            Element::new(
                "flap",
                flap.placed(upright(top - 0.07, face - 0.012)),
                "cushion",
            )
            .uv(UvMode::Intrinsic)
            .interior(),
        )
        .element(Element::new("strap", strap, "cable-black").interior())
        .element(Element::new("ties", Geometry::union_all(ties), "cable-black").interior())
        .element(Element::new("buckles", Geometry::union_all(buckles), "rib").interior())
        .build()
}

/// One of each fitting.
///
/// # Errors
///
/// The first that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        fold_desk("station:fold-desk")?,
        shelf("station:shelf")?,
        hooks("station:hooks", 3)?,
        bag("station:bag", [-0.1, HOOKS[0]])?,
    ])
}

/// The desk's top, a painted composite worn through at its edges and where
/// a mug has stood, and the seat's cushion, a heavy blue-grey twill: a vinyl
/// read as smooth plastic under the strip over it.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut seat = tuned(
        "library:wool-twill",
        &[
            ("color", Color([0.06, 0.08, 0.11])),
            ("stripes", Float(0.0)),
        ],
    );
    // A blanket's pale sheen lit the seat white under the strip right over
    // it: a dyed upholstery's rim is its own blue.
    seat.sheen = Some(ashlar::SheenProfile {
        color: [0.12, 0.15, 0.2],
        roughness: 0.6,
    });
    vec![
        (
            "station:desk-top".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.17, 0.19, 0.22])), ("wear", Float(0.42))],
            ),
        ),
        ("station:seat-cushion".to_owned(), seat),
    ]
}
