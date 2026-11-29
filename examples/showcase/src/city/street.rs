//! The street kit: carriageways, crossings, kerbed blocks and plazas, and the
//! furniture a street is read by — sodium lamps, holo billboards and signs,
//! benches, tram shelters, parked vehicles, and the skybridges that
//! join towers.
//!
//! A road segment runs twelve metres along its own +Z, its carriageway from
//! X = -6 to 6, its surface at Y = 0. An intersection and a plaza are centred
//! on their origin. A block's origin is its minimum corner; its main surface
//! is at [`KERB`](super::KERB), with lowered crossing corners. Furniture
//! stands on its origin and faces -Z, which
//! is the way a lamp's arm reaches and a sign reads.
use super::{
    Axis, BLOCK, Collision, DQuat, Element, FRAC_PI_2, Geometry, KERB, PI, Part, Pose, ROAD, ROUND,
    UvMode, ValidationError, along_x, at, beacon, plate, yaw,
};

mod vehicles;
pub(super) use vehicles::Vehicle;

/// Length of one road segment.
pub const SEGMENT: f64 = 12.0;

/// One straight carriageway segment.
fn road() -> Result<Part, ValidationError> {
    let bar = |size, corner| Geometry::cuboid(size).placed(Pose::at(corner));
    let cover =
        |radius, height, y| Geometry::cylinder(radius, height, 18).placed(Pose::at([2.8, y, 6.0]));
    let patch = Geometry::extrude(
        [
            [-2.84, 4.42],
            [-0.62, 4.56],
            [-0.73, 8.28],
            [-1.10, 8.72],
            [-2.91, 8.48],
        ],
        0.02,
    )
    .placed(Pose::at([0.0, -0.019, 0.0]));
    let lines = [-3.6, 3.5].into_iter().flat_map(|x| {
        [
            (2.0, 1.43, 0.09),
            (3.49, 3.18, 0.098),
            (6.81, 0.91, 0.074),
            (7.77, 2.20, 0.095),
        ]
        .map(move |(z, length, w)| bar([w, 0.005, length], [x, 0.001, z]))
    });
    Part::builder("city:road")
        .element(
            Element::new(
                "surface",
                bar([ROAD, 0.3, SEGMENT], [-ROAD / 2.0, -0.3, 0.0])
                    .subtract(cover(0.486, 0.10, -0.054)),
                "road",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "distant-surface",
                bar([ROAD, 0.3, SEGMENT], [-ROAD / 2.0, -0.3, 0.0]),
                "road",
            )
            .uv(UvMode::Box)
            .far()
            .stand_in(ashlar::StandIn::from_size(0.0).replacing(["surface"])),
        )
        .element(
            Element::new(
                "cover",
                cover(0.48, 0.05, -0.05).subtract(
                    bar([0.047, 0.02, 0.25], [2.59, -0.012, 5.88])
                        .arrayed(2, Pose::at([0.36, 0.0, 0.0])),
                ),
                "metal",
            )
            .lod_size(0.0),
        )
        .element(Element::new("utility-patch", patch, "asphalt").uv(UvMode::Box))
        .element(Element::new(
            "gutters",
            Geometry::union_all(
                [-5.99, 5.56].map(|x| bar([0.43, 0.016, SEGMENT - 0.035], [x, -0.014, 0.017])),
            ),
            "concrete",
        ))
        .element(Element::new(
            "edge-lines",
            Geometry::union_all(lines),
            "marking",
        ))
        .build()
}

/// A square of plain asphalt where two carriageways cross, with a drain.
fn intersection() -> Result<Part, ValidationError> {
    Part::builder("city:intersection")
        .element(
            Element::new(
                "surface",
                Geometry::cuboid([ROAD, 0.3, ROAD]).placed(Pose::at([
                    -ROAD / 2.0,
                    -0.3,
                    -ROAD / 2.0,
                ])),
                "asphalt",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(Element::new(
            "drain",
            Geometry::cuboid([0.8, 0.01, 0.5]).placed(Pose::at([3.5, 0.0, -5.2])),
            "dark",
        ))
        .build()
}

/// Zebra stripes and a stop line across a carriageway, three metres deep
/// along the road from the origin.
fn crosswalk() -> Result<Part, ValidationError> {
    let stripes = Geometry::cuboid([0.6, 0.015, 2.8])
        .placed(Pose::at([-5.4, 0.0, 0.1]))
        .arrayed(10, Pose::at([1.2, 0.0, 0.0]));
    Part::builder("city:crosswalk")
        .element(Element::new(
            "stripes",
            Geometry::union_all([
                stripes,
                Geometry::cuboid([ROAD - 0.4, 0.015, 0.35]).placed(Pose::at([
                    -ROAD / 2.0 + 0.2,
                    0.0,
                    3.4,
                ])),
            ]),
            "marking",
        ))
        .build()
}

/// A block has lowered crossing corners and sloping approaches back to the
/// pavement. Each approach is its own convex solid, so collision follows the
/// walking surface instead of leaving an invisible full-height kerb.
#[allow(
    clippy::too_many_lines,
    reason = "the paving sectors share one corner and slope contract"
)]
fn block() -> Result<Part, ValidationError> {
    let low = 0.02;
    let corner = 3.2;
    let ramp = 1.5;
    let inner = BLOCK - corner;
    let prism = |x: f64, length: f64, z: f64, depth: f64, near: f64, far: f64| {
        Geometry::hull([
            [x, -0.3, z],
            [x + length, -0.3, z],
            [x, -0.3, z + depth],
            [x + length, -0.3, z + depth],
            [x, near, z],
            [x + length, far, z],
            [x, near, z + depth],
            [x + length, far, z + depth],
        ])
    };
    let outline = [
        [corner + ramp, corner],
        [inner - ramp, corner],
        [inner, corner + ramp],
        [inner, inner - ramp],
        [inner - ramp, inner],
        [corner + ramp, inner],
        [corner, inner - ramp],
        [corner, corner + ramp],
    ];
    let mut part = Part::builder("city:pavement").element(
        Element::new(
            "surface",
            Geometry::extrude(outline, KERB + 0.3).placed(Pose::at([0.0, -0.3, 0.0])),
            "walk",
        )
        .uv(UvMode::Box)
        .collision(Collision::Hull),
    );
    let mut kerbs = Vec::new();
    for (side, (origin, turn)) in [
        ([0.0, 0.0, 0.0], 0.0),
        ([BLOCK, 0.0, 0.0], -FRAC_PI_2),
        ([BLOCK, 0.0, BLOCK], PI),
        ([0.0, 0.0, BLOCK], FRAC_PI_2),
    ]
    .into_iter()
    .enumerate()
    {
        let pose = Pose::at(origin).rotated(yaw(turn));
        // Two warning strips point towards the two crossings at this corner.
        for (n, strip_pose) in [
            (0, Pose::at([0.70, low, 0.19])),
            (1, Pose::at([0.19, low, 3.0]).rotated(yaw(FRAC_PI_2))),
        ] {
            let base = pose.compose(strip_pose);
            let tile = Geometry::cuboid([2.30, 0.012, 0.47]);
            let ribs = Geometry::cuboid([0.052, 0.009, 0.38])
                .placed(Pose::at([0.075, 0.012, 0.045]))
                .arrayed(13, Pose::at([0.173, 0.0, 0.0]));
            part = part
                .element(
                    Element::new(format!("warning-tile-{side}-{n}"), at(tile, base), "amber")
                        .lod_size(0.0),
                )
                .element(
                    Element::new(format!("tactile-ribs-{side}-{n}"), at(ribs, base), "amber")
                        .lod_size(0.0),
                );
        }
        let pieces = [
            ("crossing", prism(0.0, corner, 0.0, corner, low, low)),
            ("approach-a", prism(corner, ramp, 0.0, corner, low, KERB)),
            (
                "walk",
                prism(
                    corner + ramp,
                    BLOCK - 2.0 * (corner + ramp),
                    0.0,
                    corner,
                    KERB,
                    KERB,
                ),
            ),
            (
                "approach-b",
                prism(inner - ramp, ramp, 0.0, corner, KERB, low),
            ),
            (
                "inner-approach",
                Geometry::hull([
                    [corner, -0.3, corner],
                    [corner + ramp, -0.3, corner],
                    [corner, -0.3, corner + ramp],
                    [corner, low, corner],
                    [corner + ramp, KERB, corner],
                    [corner, KERB, corner + ramp],
                ]),
            ),
        ];
        for (name, geometry) in pieces {
            part = part.element(
                Element::new(format!("{name}-{side}"), at(geometry, pose), "walk")
                    .uv(UvMode::Box)
                    .collision(Collision::Hull),
            );
        }
        kerbs.push(at(
            Geometry::chamfered_cuboid(
                [BLOCK - 2.0 * (corner + ramp) - 0.04, KERB + 0.05, 0.32],
                0.025,
            )
            .placed(Pose::at([corner + ramp + 0.02, -0.04, -0.04])),
            pose,
        ));
        // The transition stones taper down to the two-centimetre crossing lip.
        for (x, near, far) in [
            (corner, low + 0.01, KERB + 0.01),
            (inner - ramp, KERB + 0.01, low + 0.01),
        ] {
            kerbs.push(at(
                prism(x + 0.02, ramp - 0.04, -0.04, 0.32, near, far)
                    .placed(Pose::at([0.0, 0.01, 0.0])),
                pose,
            ));
        }
    }
    part.element(Element::new("kerb", Geometry::union_all(kerbs), "concrete").uv(UvMode::Box))
        .build()
}

/// A twelve-metre square of plaza paving, laid a finger's depth proud.
fn plaza() -> Result<Part, ValidationError> {
    Part::builder("city:plaza")
        .element(
            Element::new(
                "paving",
                Geometry::cuboid([12.0, 0.02, 12.0]).placed(Pose::at([-6.0, 0.0, -6.0])),
                "plaza",
            )
            .uv(UvMode::Box),
        )
        .build()
}

/// A street lamp: a turned pole and an arm reaching out over the road.
fn lamp() -> Result<Part, ValidationError> {
    Part::builder("city:lamp")
        .element(
            Element::new(
                "pole",
                Geometry::revolve(
                    [
                        [0.0, 0.0],
                        [0.22, 0.0],
                        [0.22, 0.3],
                        [0.09, 0.5],
                        [0.07, 7.0],
                        [0.0, 7.1],
                    ],
                    16,
                ),
                "trim",
            )
            .uv(UvMode::Cylindrical { axis: Axis::Y })
            .collision(Collision::Bounds),
        )
        .element(Element::new(
            "arm",
            Geometry::cuboid([0.08, 0.08, 1.7]).placed(Pose::at([-0.04, 6.85, -1.7])),
            "trim",
        ))
        .element(
            Element::new(
                "head",
                plate([0.5, 0.18, 0.9], [-0.25, 6.67, -2.3]),
                "metal",
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new(
                "glow",
                Geometry::cuboid([0.4, 0.03, 0.8]).placed(Pose::at([-0.2, 6.64, -2.25])),
                "lamp",
            )
            .standalone()
            .far(),
        )
        .element(Element::new(
            "foot",
            Geometry::cuboid([0.58, 0.09, 0.58]).placed(Pose::at([-0.29, 0.0, -0.29])),
            "metal",
        ))
        .element(Element::new(
            "access",
            plate([0.15, 0.38, 0.06], [-0.075, 0.38, -0.14]),
            "metal",
        ))
        .element(Element::new(
            "head-fins",
            Geometry::cuboid([0.42, 0.055, 0.04])
                .placed(Pose::at([-0.21, 6.83, -2.2]))
                .arrayed(6, Pose::at([0.0, 0.0, 0.13])),
            "trim",
        ))
        .element(Element::new(
            "brace",
            Geometry::cuboid([0.06, 0.06, 1.15])
                .placed(Pose::at([-0.03, 6.38, -0.03]).rotated(DQuat::from_rotation_x(-2.72))),
            "trim",
        ))
        .build()
}

/// A holo billboard on two posts, framed in steel.
fn billboard() -> Result<Part, ValidationError> {
    let (width, height, bottom) = (7.0, 3.6, 5.0);
    let bar = |size: [f64; 3], corner: [f64; 3]| Geometry::cuboid(size).placed(Pose::at(corner));
    Part::builder("city:billboard")
        // A proxy for each post: one box round both would wall off the
        // pavement under the screen.
        .element(
            Element::new("post-a", bar([0.4, bottom, 0.4], [-2.6, 0.0, -0.2]), "trim")
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("post-b", bar([0.4, bottom, 0.4], [2.2, 0.0, -0.2]), "trim")
                .collision(Collision::Bounds),
        )
        .element(Element::new(
            "frame",
            Geometry::union_all([
                bar(
                    [width + 0.4, 0.2, 0.3],
                    [-width / 2.0 - 0.2, bottom - 0.2, -0.15],
                ),
                bar(
                    [width + 0.4, 0.2, 0.3],
                    [-width / 2.0 - 0.2, bottom + height, -0.15],
                ),
                bar([0.2, height, 0.3], [-width / 2.0 - 0.2, bottom, -0.15]),
                bar([0.2, height, 0.3], [width / 2.0, bottom, -0.15]),
            ]),
            "trim",
        ))
        .element(
            Element::new(
                "screen",
                bar([width, height, 0.2], [-width / 2.0, bottom, -0.1]),
                "holo",
            )
            .standalone()
            .far(),
        )
        .build()
}

/// A bench of steel slats on two legs.
fn bench() -> Result<Part, ValidationError> {
    let legs = [-0.72, 0.64].map(|x| {
        Geometry::union_all([
            Geometry::cuboid([0.08, 0.47, 0.08]).placed(Pose::at([x, 0.03, -0.15])),
            Geometry::cuboid([0.08, 0.91, 0.08]).placed(Pose::at([x, 0.03, 0.19])),
            plate([0.24, 0.04, 0.55], [x - 0.08, 0.0, -0.25]),
            plate([0.09, 0.06, 0.55], [x, 0.67, -0.28]),
        ])
    });
    Part::builder("city:bench")
        .element(
            Element::new(
                "seat",
                plate([1.8, 0.065, 0.085], [-0.9, 0.43, -0.25])
                    .arrayed(5, Pose::at([0.0, 0.0, 0.105])),
                "metal",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(Element::new(
            "back",
            plate([1.8, 0.095, 0.06], [-0.9, 0.61, 0.2]).arrayed(3, Pose::at([0.0, 0.13, 0.0])),
            "metal",
        ))
        .element(Element::new("legs", Geometry::union_all(legs), "trim"))
        .build()
}

/// A kerbside lean-to. Both long faces are open to the street.
fn tram_stop() -> Result<Part, ValidationError> {
    let bar = |size, corner| Geometry::cuboid(size).placed(Pose::at(corner));
    let mut part = Part::builder("city:tram-stop")
        .element(Element::new(
            "roof",
            plate([6.12, 0.14, 1.48], [-3.06, 2.54, -0.74]),
            "hull",
        ))
        .element(Element::new(
            "roof-fascia",
            bar([6.16, 0.09, 0.06], [-3.08, 2.57, -0.78]),
            "copper",
        ))
        .element(
            Element::new(
                "glow",
                bar([5.64, 0.025, 0.09], [-2.82, 2.512, -0.43]),
                "light",
            )
            .far(),
        )
        .element(
            Element::new(
                "end-glass",
                bar([0.038, 1.9, 0.86], [-2.90, 0.34, -0.43]),
                "clear",
            )
            .standalone()
            .collision(Collision::Bounds),
        )
        .element(Element::new(
            "end-rails",
            Geometry::union_all(
                [0.31, 1.04, 2.23].map(|y| bar([0.058, 0.037, 0.94], [-2.91, y, -0.47])),
            ),
            "trim",
        ))
        .element(
            Element::new(
                "bench",
                bar([3.16, 0.075, 0.12], [-1.58, 0.43, -0.19])
                    .arrayed(3, Pose::at([0.0, 0.0, 0.14])),
                "walnut",
            )
            .collision(Collision::Bounds),
        )
        .element(Element::new(
            "bench-feet",
            bar([0.12, 0.43, 0.34], [-1.18, 0.0, -0.16]).arrayed(2, Pose::at([2.24, 0.0, 0.0])),
            "trim",
        ))
        .element(Element::new(
            "header",
            bar([5.86, 0.14, 0.12], [-2.93, 2.394, 0.40]),
            "metal",
        ));
    for (i, [x, z]) in [[-2.88, -0.48], [-2.88, 0.48], [2.74, -0.48], [2.74, 0.48]]
        .into_iter()
        .enumerate()
    {
        part = part.element(
            Element::new(
                format!("post-{i}"),
                bar([0.09, 2.54, 0.09], [x - 0.045, 0.0, z - 0.045]),
                "trim",
            )
            .collision(Collision::Bounds),
        );
    }
    super::ground::print::lightbox(part).build()
}

/// Length of a skybridge: an eighteen-metre street and a metre into each tower.
pub const SKYBRIDGE: f64 = 20.0;

/// An enclosed skybridge along +X: a plated tube with a window band each
/// side, ribs, a deck and a light strip down its floor.
fn skybridge() -> Result<Part, ValidationError> {
    let radius = 2.0;
    let band =
        |z: f64| Geometry::cuboid([SKYBRIDGE - 2.0, 0.9, 0.8]).placed(Pose::at([1.0, 0.1, z]));
    Part::builder("city:skybridge")
        .element(
            Element::new(
                "tube",
                along_x(radius, SKYBRIDGE, ROUND).subtract(Geometry::union_all([
                    band(-radius - 0.3),
                    band(radius - 0.5),
                ])),
                "hull",
            )
            .cut_material("trim")
            .uv(UvMode::Cylindrical { axis: Axis::X }),
        )
        .element(
            Element::new(
                "windows",
                Geometry::union_all([
                    Geometry::cuboid([SKYBRIDGE - 2.1, 0.86, 0.04]).placed(Pose::at([
                        1.05,
                        0.12,
                        -radius + 0.25,
                    ])),
                    Geometry::cuboid([SKYBRIDGE - 2.1, 0.86, 0.04]).placed(Pose::at([
                        1.05,
                        0.12,
                        radius - 0.29,
                    ])),
                ]),
                "glass",
            )
            .standalone(),
        )
        .element(
            Element::new(
                "ribs",
                at(
                    along_x(radius + 0.08, 0.2, ROUND),
                    Pose::at([0.9, 0.0, 0.0]),
                )
                .arrayed(4, Pose::at([(SKYBRIDGE - 2.0) / 3.0, 0.0, 0.0])),
                "trim",
            )
            .uv(UvMode::Cylindrical { axis: Axis::X }),
        )
        .element(
            Element::new(
                "deck",
                Geometry::cuboid([SKYBRIDGE - 0.4, 0.1, 2.6]).placed(Pose::at([0.2, -1.3, -1.3])),
                "deck",
            )
            .uv(UvMode::Box)
            .interior()
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "floor-light",
                Geometry::cuboid([SKYBRIDGE - 1.0, 0.02, 0.1]).placed(Pose::at([0.5, -1.2, -0.05])),
                "light",
            )
            .interior()
            .standalone(),
        )
        .build()
}

/// A vertical holo sign on a steel frame, for the face of a tower.
fn facade_sign() -> Result<Part, ValidationError> {
    let (width, height) = (1.6, 10.0);
    Part::builder("city:facade-sign")
        .element(Element::new(
            "frame",
            Geometry::chamfered_cuboid([width + 0.3, height + 0.3, 0.3], 0.05).placed(Pose::at([
                -width / 2.0 - 0.15,
                -0.15,
                0.0,
            ])),
            "trim",
        ))
        .element(
            Element::new(
                "screen",
                Geometry::cuboid([width, height, 0.1]).placed(Pose::at([-width / 2.0, 0.0, -0.08])),
                "holo",
            )
            .standalone()
            .far(),
        )
        .element(beacon("cap", 0.12, [0.0, height + 0.35, 0.15]))
        .build()
}

/// A pollarded street tree. The rooted trunk and the cast grille share
/// one part so they stay together when a block streams in.
fn street_tree() -> Result<Part, ValidationError> {
    let pit = Geometry::cuboid([1.32, 0.012, 0.82]).placed(Pose::at([-0.66, 0.0, -0.41]));
    let opening = Geometry::cylinder(0.19, 0.10, 12).placed(Pose::at([0.0, -0.02, 0.0]));
    let bars = Geometry::cuboid([0.042, 0.022, 0.74])
        .placed(Pose::at([-0.60, 0.013, -0.37]))
        .arrayed(15, Pose::at([0.082, 0.0, 0.0]))
        .subtract(opening);
    let trunk = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.115, 0.0],
            [0.083, 0.34],
            [0.067, 2.22],
            [0.043, 2.82],
            [0.0, 3.15],
        ],
        9,
    );
    let mut branches = Vec::new();
    let mut leaves = Vec::new();
    for i in 0..9 {
        let theta = f64::from(i) * 2.40;
        let rise = f64::from(i % 4) * 0.23;
        let pose = Pose::default().rotated(yaw(theta));
        branches.push(at(
            Geometry::hull([
                [0.0, 1.76 + rise, -0.05],
                [-0.055, 1.78 + rise, 0.0],
                [0.06, 1.83 + rise, 0.0],
                [0.02, 2.57 + rise, 0.50],
                [-0.02, 2.62 + rise, 0.53],
            ]),
            pose,
        ));
        let crown = Geometry::hull((0..11).flat_map(|n| {
            let a = f64::from(n) * 2.40;
            let y = f64::from(n) / 10.0;
            let radius = 0.15 + 0.45 * (PI * y).sin();
            [[
                radius * a.cos(),
                2.43 + rise + y * 1.02,
                0.54 + radius * a.sin(),
            ]]
        }));
        leaves.push(at(crown, pose));
    }
    Part::builder("city:street-tree")
        .element(Element::new("earth", pit, "dark"))
        .element(Element::new("grille", bars, "metal").lod_size(0.0))
        .element(Element::new("trunk", trunk, "walnut").collision(Collision::Hull))
        .element(Element::new("forks", Geometry::union_all(branches), "walnut").lod_size(0.0))
        .element(Element::new(
            "crown",
            Geometry::union_all(leaves),
            "foliage",
        ))
        .build()
}

/// Every part of the street kit.
pub(super) fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        road()?,
        intersection()?,
        crosswalk()?,
        block()?,
        street_tree()?,
        plaza()?,
        lamp()?,
        billboard()?,
        bench()?,
        tram_stop()?,
        Vehicle::Saloon.part()?,
        Vehicle::Van.part()?,
        Vehicle::Taxi.part()?,
        skybridge()?,
        facade_sign()?,
    ])
}

/// A rotation that points a piece's -Z at `direction` on X/Z.
pub(super) fn facing(direction: [f64; 2]) -> DQuat {
    // `yaw(a)` sends -Z to (-sin a, 0, -cos a).
    yaw((-direction[0]).atan2(-direction[1]))
}
