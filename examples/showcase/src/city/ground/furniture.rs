//! Furniture origins are on the floor, centred across the piece, facing -Z.
use super::{Geometry, Part, Pose, ValidationError, at, block, inside, plate, solid};
use ashlar_cloth::{CushionSpec, cushion};

fn lathe(profile: &[[f64; 2]], segments: u32) -> Geometry {
    Geometry::revolve(profile.iter().copied(), segments)
}

fn seat(id: &str, width: f64, booth: bool) -> Result<Part, ValidationError> {
    let mut p = Part::builder(id);
    let feet = [-1.0, 1.0].into_iter().flat_map(|side| {
        [-0.23, 0.22].map(|z| {
            block(
                [0.065, 0.32, 0.065],
                [side * (width * 0.5 - 0.11) - 0.032, 0.0, z],
            )
        })
    });
    p = p
        .element(inside("feet", Geometry::union_all(feet), "copper"))
        .element(solid(
            "seat-rail",
            plate([width, 0.12, 0.66], [-width * 0.5, 0.29, -0.33]),
            "walnut",
        ));
    let count = if booth { 3 } else { 1 };
    let w = width / f64::from(count);
    for i in 0..count {
        let x = -width * 0.5 + w * (f64::from(i) + 0.5);
        let spec = CushionSpec {
            size: [w - 0.018, 0.62],
            height: 0.145,
            edge: 0.065,
            corner: 0.055,
            fullness: 0.66,
            pinch: 0.09,
            resolution: 0.12,
            ..CushionSpec::default()
        };
        let pad = cushion(&spec)?.0;
        p = p.element(inside(
            format!("squab-{i}"),
            at(pad, Pose::at([x, 0.408, -0.025])),
            "jade",
        ));
        let h = if booth { 0.76 } else { 0.47 };
        let back = Geometry::chamfered_cuboid([w - 0.024, h, 0.14], 0.045).placed(
            Pose::at([x - w * 0.5 + 0.012, 0.415, 0.19])
                .rotated(glam::DQuat::from_rotation_x(0.11)),
        );
        p = p.element(inside(format!("back-pad-{i}"), back, "jade"));
    }
    p.element(solid(
        "back-rail",
        plate(
            [width + 0.024, 0.14, 0.09],
            [-width * 0.5 - 0.012, 0.77, 0.328],
        ),
        "walnut",
    ))
    .build()
}

fn counter() -> Result<Part, ValidationError> {
    let flutes = (0..20).map(|n| {
        Geometry::extrude(
            [
                [-0.020, 0.0],
                [0.020, 0.0],
                [0.012, -0.025],
                [-0.012, -0.025],
            ],
            0.78,
        )
        .placed(Pose::at([-1.27 + f64::from(n) * 0.134, 0.16, -0.37]))
    });
    Part::builder("city:fluted-counter")
        .element(inside(
            "toe-kick",
            plate([2.54, 0.16, 0.62], [-1.27, 0.0, -0.31]),
            "metal",
        ))
        .element(solid(
            "carcase",
            plate([2.74, 0.87, 0.74], [-1.37, 0.13, -0.37]),
            "walnut",
        ))
        .element(inside("reeds", Geometry::union_all(flutes), "walnut"))
        .element(inside(
            "edge-band",
            plate([2.83, 0.035, 0.87], [-1.415, 1.0, -0.435]),
            "copper",
        ))
        .element(inside(
            "worktop",
            plate([2.9, 0.09, 0.94], [-1.45, 1.035, -0.47]),
            "ceramic",
        ))
        .build()
}

fn shelf() -> Result<Part, ValidationError> {
    let uprights = [-1.3, 1.24].map(|x| block([0.06, 2.18, 0.32], [x, 0.0, -0.16]));
    let boards = [0.34, 0.86, 1.38, 1.90].map(|y| block([2.66, 0.055, 0.42], [-1.33, y, -0.21]));
    Part::builder("city:display-rack")
        .element(solid(
            "rack-back",
            block([2.58, 2.12, 0.06], [-1.29, 0.045, 0.155]),
            "lit-tile",
        ))
        .element(inside("posts", Geometry::union_all(uprights), "copper"))
        .element(solid("shelves", Geometry::union_all(boards), "walnut"))
        .build()
}

fn table() -> Result<Part, ValidationError> {
    Part::builder("city:bistro-table")
        .element(solid(
            "cast-foot",
            lathe(
                &[
                    [0.0, 0.0],
                    [0.32, 0.0],
                    [0.34, 0.025],
                    [0.30, 0.052],
                    [0.09, 0.10],
                    [0.055, 0.14],
                    [0.055, 0.66],
                    [0.15, 0.685],
                    [0.0, 0.685],
                ],
                12,
            ),
            "metal",
        ))
        .element(solid(
            "brass-rim",
            Geometry::cylinder(0.52, 0.038, 16).placed(Pose::at([0.0, 0.685, 0.0])),
            "copper",
        ))
        .element(inside(
            "top",
            Geometry::cylinder(0.51, 0.022, 16).placed(Pose::at([0.0, 0.723, 0.0])),
            "walnut",
        ))
        .build()
}

fn stool() -> Result<Part, ValidationError> {
    let ring = lathe(
        &[
            [0.185, 0.27],
            [0.20, 0.27],
            [0.21, 0.28],
            [0.21, 0.30],
            [0.19, 0.30],
            [0.185, 0.29],
        ],
        12,
    );
    Part::builder("city:counter-stool")
        .element(solid(
            "pedestal",
            lathe(
                &[
                    [0.0, 0.0],
                    [0.23, 0.0],
                    [0.25, 0.018],
                    [0.20, 0.05],
                    [0.055, 0.085],
                    [0.045, 0.58],
                    [0.16, 0.62],
                    [0.0, 0.62],
                ],
                12,
            ),
            "metal",
        ))
        .element(inside(
            "foot-rest",
            ring.union(block([0.38, 0.018, 0.025], [-0.19, 0.28, -0.0125])),
            "copper",
        ))
        .element(solid(
            "seat",
            lathe(
                &[
                    [0.0, 0.62],
                    [0.20, 0.62],
                    [0.24, 0.65],
                    [0.235, 0.70],
                    [0.20, 0.722],
                    [0.0, 0.722],
                ],
                16,
            ),
            "jade",
        ))
        .build()
}

fn lamp(id: &str, pendant: bool) -> Result<Part, ValidationError> {
    let mut p = Part::builder(id);
    if pendant {
        p = p
            .element(inside(
                "suspension",
                Geometry::cylinder(0.013, 0.90, 8).placed(Pose::at([0.0, 0.35, 0.0])),
                "metal",
            ))
            .element(inside(
                "shade",
                lathe(
                    &[
                        [0.27, 0.025],
                        [0.29, 0.032],
                        [0.29, 0.065],
                        [0.18, 0.23],
                        [0.07, 0.345],
                        [0.052, 0.36],
                        [0.0, 0.36],
                        [0.0, 0.32],
                        [0.06, 0.315],
                        [0.16, 0.215],
                    ],
                    16,
                ),
                "copper",
            ))
            .element(inside(
                "opal",
                lathe(
                    &[
                        [0.0, 0.0],
                        [0.18, 0.006],
                        [0.267, 0.031],
                        [0.25, 0.055],
                        [0.0, 0.055],
                    ],
                    16,
                ),
                "opal",
            ));
    } else {
        p = p
            .element(inside(
                "channel",
                block([1.8, 0.09, 0.24], [-0.9, 0.037, -0.12]),
                "copper",
            ))
            .element(inside(
                "diffuser",
                plate([1.72, 0.045, 0.18], [-0.86, 0.0, -0.09]),
                "opal",
            ));
    }
    p.build()
}

pub(super) fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        seat("city:banquette", 1.86, true)?,
        seat("city:dining-chair", 0.54, false)?,
        counter()?,
        shelf()?,
        table()?,
        stool()?,
        lamp("city:tenant-strip", false)?,
        lamp("city:opal-pendant", true)?,
    ])
}
