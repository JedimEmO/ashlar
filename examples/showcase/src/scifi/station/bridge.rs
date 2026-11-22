//! The bridge's kit: the helm seats, the lit chart table and the equipment
//! cabinets that line its walls, which the dock borrows too.
//!
//! A seat or the table stands on the deck with its middle at the part origin
//! and its front towards `+Z`. A cabinet is authored in its wall's frame, as
//! the rest of the kit is: the wall face at `Z = 0` and the room towards
//! `+Z`. What things stand on is a socket with a surface, `top`.

use ashlar::{
    Element, Geometry, MaterialDefinition, ParamValue, Part, Pose, Socket, SocketSurface, UvMode,
    ValidationError,
};
use ashlar_cloth::{CushionSpec, Dent, cushion};
use glam::DQuat;

use super::{bevelled, boxed, rod_z, rounded, solid, tuned};

/// The chart table's top: across, deep and its height.
pub const CHART: [f64; 3] = [1.4, 0.9, 0.95];
/// A wall cabinet's height and depth.
pub const CABINET: [f64; 2] = [0.92, 0.5];

/// A seat's pad, its bottom at `y = 0` and centred, `size` across and deep,
/// buttoned in two rows and dented where it is sat on.
fn pad(size: [f64; 2], seed: u64) -> Result<Geometry, ValidationError> {
    let tufts = [-0.1, 0.1]
        .into_iter()
        .flat_map(|x| [-0.08, 0.08].map(|z| [x, z]))
        .collect();
    let (geometry, _) = cushion(&CushionSpec {
        size,
        corner: 0.04,
        height: 0.075,
        edge: 0.05,
        fullness: 0.7,
        pinch: 0.1,
        tufts,
        tuft_depth: 0.012,
        dents: vec![Dent {
            at: [0.0, 0.02],
            radius: 0.15,
            depth: 0.012,
        }],
        resolution: 0.014,
        wrinkle: 0.002,
        seed,
        ..CushionSpec::default()
    })?;
    Ok(geometry)
}

/// A helm seat on a pedestal bolted to the deck: a padded seat and back on
/// a steel shell, two arm rests and a foot ring, facing `+Z`. The pedestal
/// and the seat collide as their bounds.
///
/// # Errors
///
/// What the part refuses.
pub fn helm_seat(id: &str) -> Result<Part, ValidationError> {
    let seat_y = 0.46;
    let lean = DQuat::from_rotation_x(-0.22);
    let back = Pose::at([0.0, seat_y + 0.05, -0.2]).rotated(lean);
    let shell = Geometry::union_all([
        rounded([-0.25, seat_y - 0.05, -0.24], [0.25, seat_y, 0.24], 0.02),
        rounded([-0.25, 0.0, -0.06], [0.25, 0.62, 0.0], 0.02).placed(back),
    ]);
    let arms = Geometry::union_all([-0.27, 0.27].into_iter().flat_map(|x| {
        [
            rounded(
                [x - 0.03, seat_y + 0.2, -0.18],
                [x + 0.03, seat_y + 0.24, 0.16],
                0.012,
            ),
            boxed(
                [x - 0.015, seat_y - 0.02, -0.12],
                [x + 0.015, seat_y + 0.2, -0.08],
            ),
        ]
    }));
    let pedestal = Geometry::union_all([
        Geometry::cylinder(0.045, seat_y - 0.05, 16),
        Geometry::cylinder(0.24, 0.025, 28),
        Geometry::sweep_closed(
            super::circle(0.011, 8),
            (0..20).map(|k| {
                let t = std::f64::consts::TAU * f64::from(k) / 20.0;
                [0.2 * t.cos(), 0.2, 0.2 * t.sin()]
            }),
        ),
        Geometry::cylinder(0.008, 0.2, 8).placed(Pose::at([0.0, 0.0, 0.2])),
    ]);
    Part::builder(id)
        .element(solid("pedestal", pedestal, "rib").interior())
        .element(solid("shell", shell, "tray").interior())
        .element(Element::new("arms", arms, "rib").interior())
        .element(
            Element::new(
                "seat",
                pad([0.44, 0.42], 11)?.placed(Pose::at([0.0, seat_y, 0.01])),
                "cushion",
            )
            .uv(UvMode::Intrinsic)
            .interior(),
        )
        .element(
            Element::new(
                "back",
                pad([0.42, 0.5], 12)?.placed(
                    back.compose(
                        Pose::at([0.0, 0.33, 0.0])
                            .rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
                    ),
                ),
                "cushion",
            )
            .uv(UvMode::Intrinsic)
            .interior(),
        )
        .build()
}

/// The chart table: a lit glass top [`CHART`] in a steel rim on a plinth
/// with a kick recess, the chart's glow under the glass. Things lie on its
/// `top`, the rim's ledge round the glass.
///
/// # Errors
///
/// What the part refuses.
pub fn chart_table(id: &str) -> Result<Part, ValidationError> {
    let [across, deep, y] = CHART;
    let (x, z) = (across * 0.5, deep * 0.5);
    let rim = bevelled([-x, y - 0.06, -z], [x, y, z], 0.012).subtract(boxed(
        [-x + 0.07, y - 0.02, -z + 0.07],
        [x - 0.07, y + 0.01, z - 0.07],
    ));
    let plinth = bevelled(
        [-x + 0.12, 0.08, -z + 0.12],
        [x - 0.12, y - 0.06, z - 0.12],
        0.015,
    )
    .union(boxed(
        [-x + 0.17, 0.0, -z + 0.17],
        [x - 0.17, 0.08, z - 0.17],
    ));
    // Access panels round the plinth: a seam under the rim, a seam at knee
    // height, and two upright seams on each long face and one on each end.
    let (px, pz, seam) = (x - 0.12, z - 0.12, 0.004);
    let mut seams = Vec::new();
    for yy in [0.42, y - 0.14] {
        seams.push(
            boxed(
                [-px - 0.01, yy - seam, -pz - 0.01],
                [px + 0.01, yy + seam, pz + 0.01],
            )
            .subtract(boxed(
                [-px + 0.008, yy - 0.01, -pz + 0.008],
                [px - 0.008, yy + 0.01, pz - 0.008],
            )),
        );
    }
    for sx in [-0.35, 0.35] {
        seams.push(
            boxed(
                [sx - seam, 0.1, -pz - 0.01],
                [sx + seam, y - 0.08, pz + 0.01],
            )
            .subtract(boxed(
                [sx - 0.01, 0.09, -pz + 0.008],
                [sx + 0.01, y - 0.07, pz - 0.008],
            )),
        );
    }
    seams.push(
        boxed([-px - 0.01, 0.1, -seam], [px + 0.01, y - 0.08, seam]).subtract(boxed(
            [-px + 0.008, 0.09, -0.01],
            [px - 0.008, y - 0.07, 0.01],
        )),
    );
    let plinth = plinth.subtract(Geometry::union_all(seams).cut_material("dark"));
    Part::builder(id)
        .element(solid("plinth", plinth, "tray").interior())
        .element(Element::new("rim", rim, "rib").interior())
        .element(
            Element::new(
                "chart",
                boxed(
                    [-x + 0.07, y - 0.025, -z + 0.07],
                    [x - 0.07, y - 0.02, z - 0.07],
                ),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "glass",
                boxed(
                    [-x + 0.07, y - 0.018, -z + 0.07],
                    [x - 0.07, y - 0.012, z - 0.07],
                ),
                "glass",
            )
            .interior()
            .standalone(),
        )
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, y - 0.012, 0.0]),
            SocketSurface::new([across - 0.16, deep - 0.16]).clear(0.3),
        ))
        .build()
}

/// An equipment cabinet `width` along its wall, [`CABINET`] high and deep:
/// a carcass on a kick plinth, doors two to a bay with recessed pulls, a
/// louvred bay at one end, a status strip under its top and a worn top
/// things stand on.
///
/// # Errors
///
/// What the part refuses.
pub fn cabinet(id: &str, width: f64) -> Result<Part, ValidationError> {
    let [h, d] = CABINET;
    let x = width * 0.5;
    let bays = (1..=8_u32)
        .min_by(|a, b| {
            let off = |n: u32| (width / f64::from(n) - 0.6).abs();
            off(*a).total_cmp(&off(*b))
        })
        .unwrap_or(1);
    let bay = width / f64::from(bays);
    let mut cuts = Vec::new();
    let mut louvres = Vec::new();
    for k in 0..bays {
        let x0 = -x + bay * f64::from(k);
        // A seam between the bays and a pull recess in each door.
        cuts.push(boxed(
            [x0 - 0.003, 0.1, d - 0.006],
            [x0 + 0.003, h - 0.08, d + 0.01],
        ));
        cuts.push(boxed(
            [x0 + bay * 0.5 - 0.06, h - 0.2, d - 0.012],
            [x0 + bay * 0.5 + 0.06, h - 0.17, d + 0.01],
        ));
        if k == bays - 1 {
            for j in 0..6 {
                let y = 0.2 + 0.06 * f64::from(j);
                louvres.push(boxed(
                    [x0 + 0.06, y, d - 0.008],
                    [x0 + bay - 0.06, y + 0.025, d + 0.01],
                ));
            }
        }
    }
    cuts.extend(louvres);
    let carcass = bevelled([-x, 0.08, 0.0], [x, h - 0.03, d], 0.008)
        .subtract(Geometry::union_all(cuts).cut_material("dark"));
    Part::builder(id)
        .element(solid("carcass", carcass, "door").interior())
        .element(
            Element::new(
                "plinth",
                boxed([-x + 0.02, 0.0, 0.0], [x - 0.02, 0.08, d - 0.06]),
                "dark",
            )
            .interior(),
        )
        .element(
            Element::new(
                "top",
                bevelled([-x - 0.01, h - 0.03, 0.0], [x + 0.01, h, d + 0.015], 0.006),
                "desk",
            )
            .interior(),
        )
        .element(
            Element::new(
                "status",
                boxed([-x + 0.06, h - 0.075, d], [-x + 0.36, h - 0.06, d + 0.004]),
                "screen",
            )
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "port",
                rod_z(0.025, d, d + 0.01, x - 0.12, h - 0.065, 12),
                "lamp-green",
            )
            .interior()
            .standalone(),
        )
        .socket(Socket::surface(
            "top",
            Pose::at([0.0, h, d * 0.5]),
            SocketSurface::new([width - 0.06, d - 0.06]).clear(0.4),
        ))
        .build()
}

/// A ring hung under the ceiling over the helm, its middle at the part
/// origin under the ring: a soffit `radius` across its outside and 0.4 m
/// deep in plan, a lit ring let into its underside, and four hangers up to
/// a ceiling `drop` over it.
///
/// # Errors
///
/// What the part refuses.
pub fn halo(id: &str, radius: f64, drop: f64) -> Result<Part, ValidationError> {
    let ring = |outer: f64, inner: f64, y0: f64, y1: f64| {
        Geometry::cylinder(outer, y1 - y0, 48)
            .placed(Pose::at([0.0, y0, 0.0]))
            .subtract(
                Geometry::cylinder(inner, y1 - y0 + 0.02, 48).placed(Pose::at([
                    0.0,
                    y0 - 0.01,
                    0.0,
                ])),
            )
    };
    let soffit = ring(radius, radius - 0.4, 0.0, 0.1)
        .subtract(ring(radius - 0.17, radius - 0.23, -0.01, 0.02).cut_material("dark"));
    let lit = ring(radius - 0.175, radius - 0.225, 0.006, 0.02);
    let hangers: Vec<Geometry> = (0..4)
        .map(|k| {
            let t = std::f64::consts::TAU * (f64::from(k) + 0.5) / 4.0;
            let (x, z) = ((radius - 0.2) * t.cos(), (radius - 0.2) * t.sin());
            Geometry::cylinder(0.015, drop - 0.1, 8).placed(Pose::at([x, 0.1, z]))
        })
        .collect();
    Part::builder(id)
        .element(Element::new("soffit", soffit, "ceiling").interior())
        .element(Element::new("lit", lit, "light").interior().standalone())
        .element(Element::new("hangers", Geometry::union_all(hangers), "rib").interior())
        .build()
}

/// One of each piece.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        helm_seat("station:helm-seat")?,
        chart_table("station:chart-table")?,
        cabinet("station:cabinet", 1.8)?,
        halo("station:halo", 2.6, 0.2)?,
    ])
}

/// The bridge's paint: clean pale walls with little grime, a dark composite
/// deck, the blue band and its cleaner glass.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    // Panes this size show the glass graph's 1.6 m repeat of prints and
    // streaks twice over; a pilot's glass is wiped more often than a
    // cabin's.
    let mut glass = tuned(
        "library:viewport-glass",
        &[("smudge", Float(0.35)), ("streak", Float(0.12))],
    );
    glass.emissive = [0.6, 0.7, 0.7];
    vec![
        ("station:viewport-glass-bridge".to_owned(), glass),
        (
            "station:panel-bridge".to_owned(),
            tuned(
                "library:station-panel",
                &[
                    ("color", Color([0.56, 0.58, 0.60])),
                    ("accent", Color([0.16, 0.22, 0.32])),
                    ("grime", Float(0.35)),
                    ("wear", Float(0.25)),
                ],
            ),
        ),
        (
            "station:bridge-deck".to_owned(),
            tuned(
                "library:hull-plating",
                &[("color", Color([0.11, 0.12, 0.14])), ("wear", Float(0.25))],
            ),
        ),
        (
            "station:band-bridge".to_owned(),
            tuned(
                "library:hazard-paint",
                &[
                    ("color_a", Color([0.08, 0.24, 0.62])),
                    ("stripes", Float(0.0)),
                    ("wear", Float(0.2)),
                ],
            ),
        ),
    ]
}
