//! Parked vehicles face local -Z. The tyre tread touches Y = 0.
use ashlar::{
    Collision, Element, Geometry, LoftStation, Part, PartBuilder, Pose, Profile2D, StandIn,
    ValidationError,
};
use glam::{DQuat, DVec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::super::{along_x, at, plate};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::city) enum Vehicle {
    Saloon,
    Van,
    Taxi,
}

// The sill and roof rings of the passenger compartment. Front and rear are
// signed Z coordinates, so the rake of each windscreen comes from its rings.
#[derive(Clone, Copy)]
struct Ring {
    width: f64,
    front: f64,
    rear: f64,
    y: f64,
}

impl Ring {
    fn point(self, across: f64, along: f64) -> [f64; 3] {
        [
            self.width * across,
            self.y,
            self.front + (self.rear - self.front) * along,
        ]
    }

    fn station(self) -> LoftStation {
        let w = self.width;
        let front = self.front;
        let rear = self.rear;
        // A broad centre to the windscreen, then two changes of rake into
        // each pillar. These corners continue around the cant rails.
        let flank = [
            [w * 0.78, front],
            [w * 0.94, front + 0.055],
            [w, front + 0.17],
            [w, rear - 0.20],
            [w * 0.93, rear - 0.06],
            [w * 0.77, rear],
        ];
        LoftStation::at_y(
            self.y,
            Profile2D::polygon(
                flank
                    .into_iter()
                    .map(|[x, z]| [x, -z])
                    .chain(flank.into_iter().rev().map(|[x, z]| [-x, -z])),
            ),
        )
    }
}

struct Coachwork {
    end: f64,
    width: f64,
    axle: f64,
    sill: Ring,
    roof: Ring,
}

impl Vehicle {
    fn dimensions(self) -> Coachwork {
        let (end, width, axle, sill, roof) = match self {
            Self::Saloon => (2.26, 0.90, 1.38, (-1.23, 1.65, 0.835), (-0.42, 0.93, 1.375)),
            Self::Van => (2.52, 0.98, 1.54, (-1.84, 2.35, 0.845), (-1.13, 2.20, 2.02)),
            Self::Taxi => (2.23, 0.92, 1.35, (-1.45, 1.83, 0.84), (-0.69, 1.32, 1.545)),
        };
        Coachwork {
            end,
            width,
            axle,
            sill: Ring {
                width: width - 0.051,
                front: sill.0,
                rear: sill.1,
                y: sill.2,
            },
            roof: Ring {
                width: width - 0.235,
                front: roof.0,
                rear: roof.1,
                y: roof.2,
            },
        }
    }

    pub(in crate::city) fn id(self) -> &'static str {
        match self {
            Self::Saloon => "city:saloon",
            Self::Van => "city:panel-van",
            Self::Taxi => "city:taxi",
        }
    }

    pub(super) fn part(self) -> Result<Part, ValidationError> {
        let car = self.dimensions();
        let (cab, panes) = car.cabin(self);
        let mut part = Part::builder(self.id())
            .collated()
            .element(
                Element::new("coachwork", car.body(self), "enamel")
                    .collision(Collision::Hull)
                    .far(),
            )
            .element(
                Element::new(
                    "cab",
                    cab,
                    if self == Self::Taxi {
                        "marking"
                    } else {
                        "enamel"
                    },
                )
                .collision(Collision::Hull)
                .far(),
            )
            .element(Element::new("glazing", panes, "windscreen").far())
            .element(
                Element::new("distant-body", car.distant_body(), "enamel")
                    .far()
                    .stand_in(StandIn::from_size(1.0).replacing(["coachwork"])),
            );
        part = car.wheels(part);
        part = car.end_fittings(part);
        part = car.door_fittings(part, self);
        if self == Self::Taxi {
            let y = car.roof.y + 0.073;
            part = part
                .element(Element::new("hire-lettering", hire_lettering(y), "dark").lod_size(0.0))
                .element(
                    Element::new(
                        "meter-plinth",
                        plate([0.66, 0.06, 0.29], [-0.33, y - 0.01, -0.14]),
                        "dark",
                    )
                    .lod_size(1.0),
                )
                .element(
                    Element::new(
                        "hire-lamp",
                        Geometry::hull([(-0.12, 0.29), (0.12, 0.29)].into_iter().flat_map(
                            |(z, w)| {
                                [
                                    [-w, y + 0.05, z],
                                    [w, y + 0.05, z],
                                    [-w + 0.06, y + 0.20, z * 0.65],
                                    [w - 0.06, y + 0.20, z * 0.65],
                                ]
                            },
                        )),
                        "hire-lamp",
                    )
                    .far(),
                );
        }
        part.build()
    }
}

impl Coachwork {
    fn body(&self, kind: Vehicle) -> Geometry {
        let w = self.width;
        let e = self.end;
        let sections = [
            (-e, w - 0.24, 0.66, 0.315),
            (-e + 0.065, w - 0.135, 0.706, 0.27),
            (-e + 0.24, w - 0.038, 0.764, 0.235),
            (-self.axle, w, 0.836, 0.212),
            (-0.62, w - 0.012, 0.903, 0.196),
            (0.42, w - 0.012, 0.925, 0.196),
            (self.axle, w, 0.941, 0.21),
            (e - 0.29, w - 0.018, 0.916, 0.25),
            (e - 0.08, w - 0.096, 0.863, 0.286),
            (e, w - 0.19, 0.822, 0.302),
        ];
        let body = Geometry::loft(sections.map(|(z, w, top, y)| {
            let flank = [
                [w - 0.125, y],
                [w - 0.052, y + 0.082],
                [w - 0.036, top - 0.28],
                [w, top - 0.142],
                [w - 0.011, top - 0.113],
                [w - 0.061, top - 0.079],
                [w * 0.74, top - 0.029],
            ];
            let points = flank
                .into_iter()
                .chain([[0.0, top]])
                .chain(flank.into_iter().rev().map(|[x, y]| [-x, y]));
            LoftStation::at_z(z, Profile2D::polygon(points))
        }));
        let mut pockets = Vec::new();
        for z in [-self.axle, self.axle] {
            for x in [-w - 0.14, w - 0.30] {
                pockets.push(at(along_x(0.427, 0.44, 28), Pose::at([x, 0.34, z])));
            }
        }
        let mut door_presses = Vec::new();
        // Shallow pressed shut lines run from the shoulder down to the sill.
        // On the rear door the lower edge turns forward to clear the wheel.
        for side in [-1.0, 1.0] {
            let divide = if kind == Vehicle::Van { -0.34 } else { -0.04 };
            for (top, foot) in [
                (self.sill.front + 0.14, -self.axle + 0.39),
                (divide, divide - 0.045),
                (self.sill.rear - 0.30, self.axle - 0.41),
            ] {
                door_presses.push(side_press(
                    w + 0.018,
                    side,
                    &[
                        [top, 0.916],
                        [top + 0.011, 0.916],
                        [foot + 0.011, 0.316],
                        [foot, 0.316],
                    ],
                    0.103,
                ));
            }
            for z in [
                divide - 0.18,
                if kind == Vehicle::Van {
                    0.24
                } else {
                    self.axle - 0.29
                },
            ] {
                door_presses.push(side_press(
                    w + 0.018,
                    side,
                    &[
                        [z - 0.096, 0.753],
                        [z + 0.076, 0.753],
                        [z + 0.110, 0.774],
                        [z + 0.108, 0.809],
                        [z - 0.076, 0.809],
                        [z - 0.107, 0.787],
                    ],
                    0.087,
                ));
            }
        }
        for end in [-1.0, 1.0] {
            for side in [-1.0, 1.0] {
                pockets.push(self.light_pocket(side, end, 0.0, -0.11, 0.07));
            }
        }
        pockets.push(self.intake(-0.12, 0.08));
        pockets.push(plate([0.56, 0.16, 0.14], [-0.28, 0.51, e - 0.07]));
        body.subtract(Geometry::union_all(pockets))
            .subtract(Geometry::union_all(door_presses).cut_material("dark"))
    }

    fn intake(&self, inner: f64, outer: f64) -> Geometry {
        Geometry::hull([inner, outer].into_iter().flat_map(|d| {
            [
                [-0.39, 0.408, -self.end - d],
                [0.39, 0.408, -self.end - d],
                [-0.340, 0.544, -self.end - d],
                [0.340, 0.544, -self.end - d],
            ]
        }))
    }

    fn light_pocket(&self, side: f64, end: f64, inset: f64, inner: f64, outer: f64) -> Geometry {
        let y = if end < 0.0 { 0.545 } else { 0.653 };
        let w = self.width;
        let section = [
            [w - 0.47 + inset, y + inset, 0.0],
            [w - 0.235, y + inset + 0.009, -0.041],
            [w - 0.109 - inset, y + 0.048 + inset, -0.175],
            [w - 0.114 - inset, y + 0.139 - inset, -0.188],
            [w - 0.241, y + 0.116 - inset, -0.059],
            [w - 0.435 + inset, y + 0.105 - inset, 0.0],
        ];
        Geometry::hull(
            section.into_iter().flat_map(|[x, y, z]| {
                [inner, outer].map(|d| [side * x, y, end * (self.end + z + d)])
            }),
        )
    }

    fn distant_body(&self) -> Geometry {
        Geometry::hull(
            [
                (-self.end + 0.126, self.width - 0.18, 0.67),
                (-self.axle, self.width, 0.87),
                (self.axle, self.width, 0.94),
                (self.end - 0.098, self.width - 0.13, 0.80),
            ]
            .into_iter()
            .flat_map(|(z, width, top)| {
                [-1.0, 1.0].into_iter().flat_map(move |s| {
                    [
                        [s * (width - 0.07), 0.25, z],
                        [s * width, top - 0.08, z],
                        [s * (width - 0.13), top, z],
                    ]
                })
            }),
        )
    }

    // Cut the reveal first. The pane sits behind the pillars and its outer
    // edge leaves a dark return all around the glass.
    fn cabin(&self, kind: Vehicle) -> (Geometry, Geometry) {
        let crown = Ring {
            width: self.roof.width - 0.10,
            front: self.roof.front + 0.12,
            rear: self.roof.rear - 0.14,
            y: self.roof.y + 0.060,
        };
        let ridge = Ring {
            width: crown.width - 0.20,
            front: crown.front + 0.19,
            rear: crown.rear - 0.20,
            y: crown.y + 0.018,
        };
        let mut frame = Geometry::loft([
            self.sill.station(),
            self.roof.station(),
            crown.station(),
            ridge.station(),
        ]);
        let mut panes = Vec::new();
        let mut pane = |coords: &[[f64; 3]], face: DVec3| {
            let corners: Vec<_> = coords
                .iter()
                .map(|&[x, z, h]| {
                    DVec3::from_array(self.sill.point(x, z))
                        .lerp(DVec3::from_array(self.roof.point(x, z)), h)
                })
                .collect();
            let centre = corners.iter().sum::<DVec3>()
                / f64::from(u32::try_from(corners.len()).expect("pane corners"));
            let plug = |scale, depths: [f64; 2]| {
                Geometry::hull(corners.iter().flat_map(|p| {
                    let p = centre.lerp(*p, scale);
                    depths.map(move |d| (p + face * d).to_array())
                }))
            };
            panes.push((plug(1.0, [-0.045, 0.08]), plug(0.985, [-0.046, -0.022])));
        };
        for (z, face) in [(0.0, DVec3::NEG_Z), (1.0, DVec3::Z)] {
            if kind == Vehicle::Van && face.z > 0.0 {
                continue;
            }
            pane(
                &[
                    [-0.84, z, 0.068],
                    [0.84, z, 0.068],
                    [0.88, z, 0.18],
                    [0.86, z, 0.91],
                    [0.72, z, 0.978],
                    [-0.72, z, 0.978],
                    [-0.86, z, 0.91],
                    [-0.88, z, 0.18],
                ],
                face,
            );
        }
        for side in [-1.0, 1.0] {
            let spans: &[(f64, f64)] = if kind == Vehicle::Van {
                &[(0.06, 0.363)]
            } else {
                &[(0.070, 0.49), (0.523, 0.935)]
            };
            for &(a, b) in spans {
                pane(
                    &[
                        [side, a, 0.135],
                        [side, b - 0.025, 0.135],
                        [side, b, 0.17],
                        [side, b - 0.014, 0.89],
                        [side, b - 0.04, 0.946],
                        [side, a + 0.039, 0.946],
                        [side, a + 0.012, 0.86],
                    ],
                    DVec3::X * side,
                );
            }
        }
        let (cuts, glass): (Vec<_>, Vec<_>) = panes.into_iter().unzip();
        frame = frame.subtract(Geometry::union_all(cuts).cut_material("dark"));
        (frame, Geometry::union_all(glass))
    }

    fn wheels(&self, part: PartBuilder) -> PartBuilder {
        let wheels = |solid: Geometry| {
            Geometry::union_all([-1.0, 1.0].into_iter().flat_map(|side| {
                let solid = solid.clone();
                [-self.axle, self.axle].map(|z| {
                    at(
                        solid.clone(),
                        Pose::at([side * (self.width - 0.223), 0.340, z])
                            .rotated(DQuat::from_rotation_z(-side * FRAC_PI_2)),
                    )
                })
            }))
        };
        let tread = Geometry::revolve(
            [
                [0.0, 0.0],
                [0.286, 0.005],
                [0.324, 0.025],
                [0.340, 0.060],
                [0.340, 0.148],
                [0.334, 0.180],
                [0.316, 0.206],
                [0.286, 0.224],
                [0.251, 0.230],
                [0.223, 0.215],
                [0.218, 0.167],
                [0.0, 0.167],
            ],
            24,
        );
        // Five pierced webs leave the tyre's dark inner face visible behind
        // the metal disc. The ring of metal outside the webs is the rim.
        let polar = |rad: f64, angle: f64| [rad * angle.cos(), rad * angle.sin()];
        let outline = (0..20).map(|k| polar(0.229, TAU * f64::from(k) / 20.0));
        let vents = (0..5).map(|k| {
            let a = TAU * f64::from(k) / 5.0;
            [
                polar(0.073, a),
                polar(0.191, a - 0.28),
                polar(0.200, a + 0.24),
                polar(0.104, a + 0.41),
            ]
        });
        let hubs =
            Geometry::extrude_with_holes(outline, vents, 0.022).placed(Pose::at([0., 0.174, 0.]));
        let rim = Geometry::revolve(
            [
                [0.207, 0.192],
                [0.214, 0.190],
                [0.235, 0.220],
                [0.234, 0.232],
                [0.221, 0.234],
            ],
            20,
        );
        let boss = Geometry::revolve(
            [
                [0.0, 0.194],
                [0.082, 0.194],
                [0.073, 0.218],
                [0.046, 0.235],
                [0.0, 0.236],
            ],
            12,
        );
        let studs = Geometry::union_all((0..5).map(|k| {
            let a = TAU * (f64::from(k) + 0.5) / 5.0;
            Geometry::cylinder(0.014, 0.027, 6).placed(Pose::at([
                0.094 * a.cos(),
                0.195,
                0.094 * a.sin(),
            ]))
        }));
        part.element(Element::new("rim-and-boss", wheels(rim.union(boss)), "metal").lod_size(0.0))
            .element(Element::new("wheel-nuts", wheels(studs), "trim").lod_size(0.0))
            .element(Element::new("tyres", wheels(tread), "tyre").lod_size(0.0))
            .element(Element::new("hubcaps", wheels(hubs), "trim").lod_size(0.0))
            .element(
                Element::new(
                    "distant-tyres",
                    wheels(Geometry::cylinder(0.340, 0.202, 16)),
                    "tyre",
                )
                .far()
                .stand_in(StandIn::from_size(0.0).replacing(["tyres"])),
            )
    }

    fn end_fittings(&self, mut part: PartBuilder) -> PartBuilder {
        let e = self.end;
        let w = self.width;
        // Each bumper follows the nose around both corners. The lamps sit
        // above it on the flat portion of the nose and the tail.
        let bumpers = [-1.0, 1.0].map(|end| {
            Geometry::hull(
                [
                    (0.0, w - 0.264),
                    (0.063, w - 0.174),
                    (0.154, w - 0.095),
                    (0.285, w - 0.046),
                ]
                .into_iter()
                .flat_map(|(inset, width)| {
                    let z = end * (e + 0.014 - inset);
                    [-width, width].into_iter().flat_map(move |x| {
                        [[x, 0.303 - inset * 0.11, z], [x, 0.406 - inset * 0.10, z]]
                    })
                }),
            )
        });
        part = part
            .element(Element::new("bumpers", Geometry::union_all(bumpers), "rocker").lod_size(1.0))
            .element(
                Element::new(
                    "registration",
                    plate([0.48, 0.111, 0.018], [-0.24, 0.531, e - 0.067]),
                    "marking",
                )
                .lod_size(0.0),
            );
        part = part
            .element(Element::new("radiator", self.intake(-0.125, -0.063), "dark").lod_size(0.0))
            .element(
                Element::new(
                    "grille-slats",
                    Geometry::cuboid([0.687, 0.012, 0.020])
                        .placed(Pose::at([-0.3435, 0.431, -e + 0.036]))
                        .arrayed(3, Pose::at([0., 0.035, 0.])),
                    "metal",
                )
                .lod_size(0.0),
            );
        for (id, slot, end) in [
            ("headlamps", "headlamp", -1.0),
            ("tail-lamps", "tail-lamp", 1.0),
        ] {
            let housings =
                [-1.0, 1.0].map(|side| self.light_pocket(side, end, 0.005, -0.114, -0.052));
            let lenses = if end < 0.0 {
                Geometry::union_all([-1.0, 1.0].into_iter().flat_map(|side| {
                    [
                        (w - 0.37, 0.597, 0.053, 0.034),
                        (w - 0.272, 0.607, 0.088, 0.030),
                    ]
                    .map(|(x, y, z, r)| {
                        Geometry::cylinder(r, 0.015, 8).placed(
                            Pose::at([side * x, y, -e + z])
                                .rotated(DQuat::from_rotation_x(-FRAC_PI_2)),
                        )
                    })
                }))
            } else {
                Geometry::union_all(
                    [-1.0, 1.0].map(|side| self.light_pocket(side, end, 0.018, -0.062, -0.027)),
                )
            };
            part = part
                .element(
                    Element::new(
                        format!("{id}-bowls"),
                        Geometry::union_all(housings),
                        "windscreen",
                    )
                    .lod_size(1.0),
                )
                .element(Element::new(id, lenses, slot).standalone().far());
        }
        part
    }

    fn door_fittings(&self, mut part: PartBuilder, kind: Vehicle) -> PartBuilder {
        let w = self.width;
        let mirror_z = self.sill.front + 0.27;
        let mirrors = [-1.0, 1.0].map(|s| {
            Geometry::hull([
                [s * (w - 0.10), self.sill.y + 0.06, mirror_z],
                [s * (w - 0.10), self.sill.y + 0.11, mirror_z + 0.08],
                [s * (w + 0.10), self.sill.y + 0.12, mirror_z - 0.05],
                [s * (w + 0.16), self.sill.y + 0.18, mirror_z + 0.035],
                [s * (w + 0.14), self.sill.y + 0.22, mirror_z + 0.11],
                [s * (w + 0.025), self.sill.y + 0.20, mirror_z + 0.12],
                [s * (w + 0.04), self.sill.y + 0.105, mirror_z + 0.11],
            ])
        });
        part = part
            .element(Element::new("mirrors", Geometry::union_all(mirrors), "metal").lod_size(0.0));
        let handles = [-1.0, 1.0].into_iter().flat_map(|side| {
            let zs = if kind == Vehicle::Van {
                [-0.52, 0.24]
            } else {
                [-0.22, self.axle - 0.29]
            };
            zs.map(|z| {
                side_press(
                    w - 0.036,
                    side,
                    &[
                        [z - 0.072, 0.781],
                        [z + 0.071, 0.781],
                        [z + 0.083, 0.798],
                        [z - 0.063, 0.798],
                    ],
                    0.022,
                )
            })
        });
        part = part.element(
            Element::new("flush-handles", Geometry::union_all(handles), "metal").lod_size(0.0),
        );
        let mut lips = Vec::new();
        for side in [-1.0, 1.0] {
            for z in [-self.axle, self.axle] {
                let arc = |radius: f64, k: u32| {
                    let a = (-0.077 + 1.154 * f64::from(k) / 14.0) * PI;
                    [z + radius * a.cos(), 0.34 + radius * a.sin()]
                };
                let lip: Vec<_> = (0..=14)
                    .map(|k| arc(0.447, k))
                    .chain((0..=14).rev().map(|k| arc(0.414, k)))
                    .collect();
                lips.push(side_press(w + 0.021, side, &lip, 0.085));
            }
            lips.push(side_press(
                w - 0.011,
                side,
                &[
                    [-self.axle + 0.438, 0.26],
                    [self.axle - 0.425, 0.26],
                    [self.axle - 0.47, 0.342],
                    [-self.axle + 0.50, 0.328],
                ],
                0.070,
            ));
        }
        part = part.element(
            Element::new("arches-and-sills", Geometry::union_all(lips), "rocker").lod_size(0.0),
        );
        if kind == Vehicle::Van {
            part = self.cargo_doors(part);
        }
        part
    }

    fn cargo_doors(&self, mut part: PartBuilder) -> PartBuilder {
        let width = |y| {
            self.sill.width
                + (self.roof.width - self.sill.width) * (y - self.sill.y)
                    / (self.roof.y - self.sill.y)
        };
        for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
            let panel = |bottom, top, front, rear, relief| {
                Geometry::hull(
                    [
                        (front, bottom),
                        (rear, bottom),
                        (rear, top - 0.08),
                        (rear - 0.08, top),
                        (front + 0.07, top),
                        (front, top - 0.07),
                    ]
                    .into_iter()
                    .flat_map(|(z, y)| [0.0, relief].map(|d| [side * (width(y) + d), y, z])),
                )
            };
            part = part
                .element(
                    Element::new(
                        format!("slider-gasket-{i}"),
                        panel(0.867, 1.92, -0.42, 1.21, 0.014),
                        "dark",
                    )
                    .lod_size(0.0),
                )
                .element(
                    Element::new(
                        format!("sliding-leaf-{i}"),
                        panel(0.89, 1.896, -0.395, 1.184, 0.024),
                        "enamel",
                    )
                    .lod_size(0.0),
                )
                .element(
                    Element::new(
                        format!("runner-{i}"),
                        panel(1.22, 1.316, 0.92, 2.04, 0.042),
                        "metal",
                    )
                    .lod_size(0.0),
                )
                .element(
                    Element::new(
                        format!("rub-strip-{i}"),
                        side_press(
                            self.width - 0.008,
                            side,
                            &[[-1.14, 0.706], [2.02, 0.706], [1.98, 0.78], [-1.11, 0.78]],
                            0.055,
                        ),
                        "rocker",
                    )
                    .lod_size(0.0),
                );
            let rear_leaf = Geometry::hull([0.035, 0.948].into_iter().flat_map(|h| {
                let y = self.sill.y + (self.roof.y - self.sill.y) * h;
                let z = self.sill.rear + (self.roof.rear - self.sill.rear) * h;
                [0.017, width(y) * 0.745]
                    .into_iter()
                    .flat_map(move |x| [-0.006, 0.023].map(|d| [x * side, y, z + d]))
            }));
            part = part
                .element(Element::new(format!("rear-leaf-{i}"), rear_leaf, "enamel").lod_size(0.0));
        }
        part = part.element(
            Element::new(
                "cargo-latch",
                plate([0.19, 0.055, 0.06], [0.05, 1.07, self.sill.rear - 0.020]),
                "metal",
            )
            .lod_size(0.0),
        );
        part
    }
}

// Raised lettering follows the sloped front and back of the amber lens.
fn hire_lettering(roof_y: f64) -> Geometry {
    let letters: &[(&[[i32; 2]], i32)] = &[
        (
            &[
                [0, 0],
                [4, 0],
                [4, 1],
                [2, 1],
                [2, 5],
                [1, 5],
                [1, 1],
                [0, 1],
            ],
            0,
        ),
        (&[[0, 5], [1, 0], [3, 0], [4, 5], [3, 5], [2, 2], [1, 5]], 5),
        (
            &[
                [0, 0],
                [1, 0],
                [2, 1],
                [3, 0],
                [4, 0],
                [3, 2],
                [4, 5],
                [3, 5],
                [2, 3],
                [1, 5],
                [0, 5],
                [1, 2],
            ],
            10,
        ),
        (&[[0, 0], [1, 0], [1, 5], [0, 5]], 15),
    ];
    let word = Geometry::union_all(letters.iter().map(|(glyph, start)| {
        Geometry::extrude(
            glyph.iter().map(|[x, y]| {
                [
                    0.020 * f64::from(start + x - 8),
                    0.018 * f64::from(*y) - 0.090,
                ]
            }),
            0.003,
        )
    }));
    let crossbar = Geometry::cuboid([0.043, 0.003, 0.012]).placed(Pose::at([-0.044, 0., -0.037]));
    let word = word.union(crossbar);
    // In this frame +Z runs down the letters and +Y faces the reader.
    let face = at(
        word,
        Pose::at([0., roof_y + 0.079, 0.113])
            .rotated(DQuat::from_rotation_x(FRAC_PI_2 - 0.28_f64.atan())),
    );
    Geometry::union_all([
        face.clone(),
        at(face, Pose::default().rotated(DQuat::from_rotation_y(PI))),
    ])
}

fn side_press(width: f64, side: f64, profile: &[[f64; 2]], depth: f64) -> Geometry {
    Geometry::extrude(profile.iter().map(|&[z, y]| [side * y, z]), depth).placed(
        Pose::at([side * width, 0.0, 0.0]).rotated(DQuat::from_rotation_z(side * FRAC_PI_2)),
    )
}
