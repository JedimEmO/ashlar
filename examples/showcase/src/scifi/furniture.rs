//! Furniture for the kit's interiors: bunks, tables, stools, consoles, lockers,
//! shelving, a galley counter and a holo-table, and the hab pod's service panel,
//! terminal, floor lights, slate and cable.
//!
//! The bunk, console, lockers, crate and the pod's devices are the reference
//! things' sci-fi families, made once and turned to the kit's frame by
//! `from_family`; the rest are drawn here.
//!
//! Every piece stands on its own origin at floor level, its footprint centred
//! on it and its working face towards -Z, so a room places it by a pose on
//! its floor facing where the piece should face. Every element is
//! `interior()`, so a camera that hides the exterior still sees the room
//! furnished, and `standalone()`, so a merged building keeps furniture out of
//! its storey solids. Large pieces carry a `Bounds` proxy to walk round;
//! stools and lights carry none.
use ashlar::{
    Axis, Collision, Element, Geometry, Part, Pose, Socket, SocketSurface, UvMode, ValidationError,
};
use ashlar_things::{ThingRequest, Value};
use glam::DQuat;

use super::{ROUND, SMALL, luminous, plate};

/// An interior, standalone furniture element.
fn fitting(id: &str, geometry: Geometry, slot: &str) -> Element {
    Element::new(id, geometry, slot).interior().standalone()
}

/// The slots the reference things' sci-fi families wear that [`super::PALETTE`] does not
/// bind, and what the kit binds them to: the keys the things' own bindings use.
pub(crate) const FAMILY_PALETTE: [(&str, &str); 20] = [
    ("case", "showcase:cargo-polymer"),
    ("anodised", "showcase:case-metal"),
    ("steel", "showcase:case-metal"),
    ("rubber", "showcase:case-rubber"),
    ("status_green", "showcase:status-green"),
    ("status_red", "showcase:status-red"),
    ("label", "library:signage-ink"),
    ("lamp", "showcase:lamp-glow"),
    ("screen", "showcase:slate-screen"),
    ("screen_atlas", "showcase:screen-cyan"),
    ("screen_off", "showcase:screen-off"),
    ("void", "library:dark-recess"),
    ("conduit", "showcase:conduit"),
    ("glow", "showcase:core-glow"),
    ("thermal", "showcase:thermal-blanket"),
    ("foam", "showcase:pod-foam"),
    ("pillow", "showcase:bedsheet"),
    ("curtain_dark", "showcase:case-rubber"),
    ("hydro_water", "showcase:still-water"),
    ("lettuce", "showcase:leaf"),
];

/// Which way a family's thing is turned to stand in the kit.
#[derive(Clone, Copy)]
enum Facing {
    /// As the family makes it, front to +Z: the bunk, whose kit placements face it so.
    AsMade,
    /// Front to -Z, the kit's working face.
    Kit,
}

/// A reference family's thing as a piece of kit furniture: made once a process, renamed
/// `id`, centred on the origin and turned by `facing`, every element interior and
/// standalone.
fn from_family(
    id: &str,
    family: &str,
    request: &ThingRequest,
    facing: Facing,
) -> Result<Part, ValidationError> {
    let key = format!("scifi-kit:{id}:{}", request.key(family));
    crate::things::shapes::memo(&key, || {
        let maker = crate::things::families()
            .into_iter()
            .find(|candidate| candidate.id() == family)
            .ok_or_else(|| ValidationError {
                path: format!("parts[{id}]"),
                reason: format!("no family {family}"),
            })?;
        let [_, _, d] = maker.footprint(request);
        let mut part = maker.make(request)?.part;
        let to_kit = match facing {
            Facing::AsMade => Pose::at([0.0, 0.0, -d * 0.5]),
            Facing::Kit => {
                Pose::at([0.0, 0.0, d * 0.5]).rotated(DQuat::from_rotation_y(std::f64::consts::PI))
            }
        };
        id.clone_into(&mut part.id);
        for element in &mut part.elements {
            let own = element.geometry.pose;
            element.geometry = element.geometry.clone().placed(to_kit.compose(own));
            *element = element.clone().interior().standalone();
        }
        for socket in &mut part.sockets {
            socket.pose = to_kit.compose(socket.pose);
        }
        for joint in &mut part.joints {
            joint.frame = to_kit.compose(joint.frame);
        }
        Ok(part)
    })
}

/// A request at full detail with `params` set.
fn full(params: &[(&str, Value)]) -> ThingRequest {
    let mut request = ThingRequest::seeded(0).with_param("detail", Value::Choice("full".into()));
    for (name, value) in params {
        request = request.with_param(*name, value.clone());
    }
    request
}

/// A bunk: the reference `scifi:bunk`, an open moulded frame with a quilted foam mattress
/// and a thermal blanket, its open side to +Z as the kit's placements face it.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn bunk() -> Result<Part, ValidationError> {
    from_family(
        "scifi:bunk",
        "scifi:bunk",
        &ThingRequest::seeded(0).with_param("shell", Value::Choice("open".into())),
        Facing::AsMade,
    )
}

/// A round table on a turned pedestal.
///
/// # Errors
///
/// If the part does not validate.
pub fn table() -> Result<Part, ValidationError> {
    let pedestal = vec![
        [0.0, 0.0],
        [0.32, 0.0],
        [0.32, 0.04],
        [0.08, 0.12],
        [0.06, 0.7],
        [0.12, 0.72],
        [0.0, 0.72],
    ];
    Part::builder("scifi:table")
        .element(
            fitting("pedestal", Geometry::revolve(pedestal, SMALL), "trim")
                .uv(UvMode::Cylindrical { axis: Axis::Y }),
        )
        .element(
            fitting(
                "top",
                Geometry::cylinder(0.55, 0.05, ROUND).placed(Pose::at([0.0, 0.72, 0.0])),
                "hull",
            )
            .uv(UvMode::Cylindrical { axis: Axis::Y })
            .collision(Collision::Bounds),
        )
        .element(fitting(
            "top-edge",
            Geometry::revolve(
                [[0.53, 0.73], [0.57, 0.73], [0.57, 0.765], [0.53, 0.765]],
                ROUND,
            ),
            "trim",
        ))
        .build()
}

/// A stool: a turned seat on a single post.
///
/// # Errors
///
/// If the part does not validate.
pub fn stool() -> Result<Part, ValidationError> {
    let profile = vec![
        [0.0, 0.0],
        [0.2, 0.0],
        [0.2, 0.03],
        [0.04, 0.08],
        [0.035, 0.42],
        [0.19, 0.44],
        [0.2, 0.48],
        [0.0, 0.49],
    ];
    Part::builder("scifi:stool")
        .element(
            fitting("body", Geometry::revolve(profile, SMALL), "trim")
                .uv(UvMode::Cylindrical { axis: Axis::Y }),
        )
        .element(fitting(
            "seat-pad",
            Geometry::revolve(
                [
                    [0.0, 0.48],
                    [0.17, 0.48],
                    [0.18, 0.5],
                    [0.16, 0.535],
                    [0.0, 0.535],
                ],
                SMALL,
            ),
            "cushion",
        ))
        .element(fitting(
            "foot-ring",
            Geometry::revolve(
                [[0.12, 0.16], [0.15, 0.16], [0.15, 0.19], [0.12, 0.19]],
                SMALL,
            ),
            "trim",
        ))
        .element(fitting(
            "foot-ring-spokes",
            plate([0.28, 0.03, 0.035], [-0.14, 0.16, -0.0175]),
            "trim",
        ))
        .build()
}

/// A console: the reference `scifi:console`, 1.4 m wide, its operator at -Z.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn console() -> Result<Part, ValidationError> {
    from_family(
        "scifi:console",
        "scifi:console",
        &full(&[("width", Value::Float(1.4))]),
        Facing::Kit,
    )
}

/// A bank of three lockers: the reference `scifi:locker`, doors toward -Z and shut.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn lockers() -> Result<Part, ValidationError> {
    from_family(
        "scifi:lockers",
        "scifi:locker",
        &full(&[("bays", Value::Int(3))]),
        Facing::Kit,
    )
}

/// The hab pod's lockers: the bank of three with one door standing open.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn pod_lockers() -> Result<Part, ValidationError> {
    from_family(
        "scifi:pod-lockers",
        "scifi:locker",
        &full(&[("bays", Value::Int(3))]).with_state("doors", "one-open"),
        Facing::Kit,
    )
}

/// Open shelving loaded with small crates. 1.6 m wide, 0.5 deep.
///
/// # Errors
///
/// If the part does not validate.
pub fn shelving() -> Result<Part, ValidationError> {
    let shelves = Geometry::cuboid([1.6, 0.04, 0.5])
        .placed(Pose::at([-0.8, 0.3, -0.25]))
        .arrayed(4, Pose::at([0.0, 0.5, 0.0]));
    let posts = Geometry::union_all([-0.8, 0.75].map(|x| {
        Geometry::union_all(
            [-0.25, 0.2].map(|z| Geometry::cuboid([0.05, 1.9, 0.05]).placed(Pose::at([x, 0.0, z]))),
        )
    }));
    let boxes = Geometry::union_all([
        plate([0.45, 0.3, 0.38], [-0.7, 0.34, -0.2]),
        plate([0.35, 0.25, 0.36], [0.1, 0.34, -0.2]),
        plate([0.5, 0.35, 0.4], [-0.3, 0.84, -0.2]),
        plate([0.3, 0.2, 0.3], [0.35, 0.84, -0.15]),
        plate([0.6, 0.3, 0.4], [-0.72, 1.34, -0.2]),
    ]);
    // The top shelf and the free end of the one under it are surfaces a row of cartridges
    // stands on; the kit faces -Z, so each surface is turned to face it.
    let facing = DQuat::from_rotation_y(std::f64::consts::PI);
    Part::builder("scifi:shelving")
        .socket(Socket::surface(
            "shelf-2",
            Pose::at([0.32, 1.34, 0.0]).rotated(facing),
            SocketSurface::new([0.76, 0.42])
                .clear(0.45)
                .holding(["book"]),
        ))
        .socket(Socket::surface(
            "shelf-3",
            Pose::at([-0.025, 1.84, 0.0]).rotated(facing),
            SocketSurface::new([1.44, 0.42]).holding(["book"]),
        ))
        .element(
            fitting("rack", Geometry::union_all([shelves, posts]), "rust")
                .collision(Collision::Bounds),
        )
        .element(fitting("boxes", boxes, "hull").uv(UvMode::Box))
        .element(fitting(
            "rear-bracing",
            Geometry::union_all([
                super::brace([-0.76, 0.2, 0.225], [0.76, 1.83, 0.225], 0.023),
                super::brace([0.76, 0.2, 0.225], [-0.76, 1.83, 0.225], 0.023),
            ]),
            "trim",
        ))
        .build()
}

/// A galley counter: cabinets under a worktop with a sink and a glowing hob,
/// wall cupboards over it. 2.0 m wide and 0.62 deep.
///
/// # Errors
///
/// If the part does not validate.
pub fn galley() -> Result<Part, ValidationError> {
    let counter = Geometry::chamfered_cuboid([2.0, 0.88, 0.62], 0.02)
        .placed(Pose::at([-1.0, 0.0, -0.31]))
        .subtract(Geometry::cuboid([0.5, 0.2, 0.4]).placed(Pose::at([0.3, 0.74, -0.2])));
    Part::builder("scifi:galley")
        .element(
            fitting("counter", counter, "hull")
                .cut_material("trim")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(fitting(
            "hob",
            plate([0.5, 0.025, 0.4], [-0.75, 0.88, -0.2]),
            "dark",
        ))
        .element(fitting(
            "cupboards",
            plate([2.0, 0.6, 0.36], [-1.0, 1.45, -0.05]),
            "hull",
        ))
        .element(fitting(
            "under-light",
            luminous([1.8, 0.03, 0.05], [-0.9, 1.42, -0.02]),
            "light",
        ))
        .element(fitting(
            "cupboard-doors",
            Geometry::cuboid([0.47, 0.54, 0.02])
                .placed(Pose::at([-0.97, 1.48, -0.07]))
                .arrayed(4, Pose::at([0.49, 0.0, 0.0])),
            "trim",
        ))
        .element(fitting(
            "cabinet-doors",
            plate([0.57, 0.65, 0.035], [-0.92, 0.13, -0.335])
                .arrayed(3, Pose::at([0.63, 0.0, 0.0])),
            "trim",
        ))
        .element(fitting(
            "handles",
            plate([0.24, 0.04, 0.035], [-0.76, 0.69, -0.36]).arrayed(3, Pose::at([0.63, 0.0, 0.0])),
            "hull",
        ))
        .element(fitting(
            "tap",
            Geometry::union_all([
                Geometry::cylinder(0.025, 0.24, 10).placed(Pose::at([0.56, 0.86, 0.24])),
                super::brace([0.56, 1.085, 0.24], [0.56, 1.085, 0.03], 0.025),
            ]),
            "trim",
        ))
        .element(fitting(
            "hob-rings",
            Geometry::revolve(
                [[0.06, 0.0], [0.08, 0.0], [0.08, 0.012], [0.06, 0.012]],
                SMALL,
            )
            .placed(Pose::at([-0.63, 0.907, 0.0]))
            .arrayed(2, Pose::at([0.25, 0.0, 0.0])),
            "warning",
        ))
        .element(fitting(
            "menu-frame",
            plate([0.27, 0.42, 0.045], [-0.94, 0.98, 0.21]),
            "trim",
        ))
        .element(fitting(
            "menu-lines",
            luminous([0.17, 0.035, 0.02], [-0.89, 1.05, 0.195])
                .arrayed(3, Pose::at([0.0, 0.1, 0.0])),
            "neon",
        ))
        .element(fitting(
            "backsplash",
            plate([1.94, 0.75, 0.065], [-0.97, 0.86, 0.26]),
            "trim",
        ))
        .build()
}

/// A holo-table: a turned pedestal under a glowing disc and a faint
/// projection column.
///
/// # Errors
///
/// If the part does not validate.
pub fn holo_table() -> Result<Part, ValidationError> {
    let base = vec![
        [0.0, 0.0],
        [0.7, 0.0],
        [0.7, 0.1],
        [0.45, 0.3],
        [0.4, 0.82],
        [0.62, 0.9],
        [0.62, 0.96],
        [0.0, 0.96],
    ];
    Part::builder("scifi:holo-table")
        .element(
            fitting("base", Geometry::revolve(base, ROUND), "hull")
                .uv(UvMode::Cylindrical { axis: Axis::Y })
                .collision(Collision::Bounds),
        )
        .element(
            fitting(
                "disc",
                Geometry::cylinder(0.55, 0.02, ROUND).placed(Pose::at([0.0, 0.96, 0.0])),
                "light",
            )
            .uv(UvMode::Cylindrical { axis: Axis::Y }),
        )
        .element(fitting(
            "projection",
            Geometry::revolve([[0.0, 0.98], [0.3, 0.98], [0.12, 1.7], [0.0, 1.72]], SMALL),
            "light",
        ))
        .element(fitting(
            "ring",
            Geometry::cylinder(0.64, 0.03, ROUND)
                .subtract(Geometry::cylinder(0.6, 0.1, ROUND).placed(Pose::at([0.0, -0.03, 0.0])))
                .placed(Pose::at([0.0, 0.9, 0.0])),
            "trim",
        ))
        .element(fitting(
            "control-pads",
            plate([0.15, 0.035, 0.1], [-0.075, 0.955, -0.56]).arrayed(
                4,
                Pose::default().rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
            ),
            "trim",
        ))
        .build()
}

/// A ceiling light: a round glowing panel in a steel ring, hung at the part
/// origin (the ceiling) and reaching down from it.
///
/// # Errors
///
/// If the part does not validate.
pub fn ceiling_light() -> Result<Part, ValidationError> {
    Part::builder("scifi:ceiling-light")
        .element(fitting(
            "ring",
            Geometry::cylinder(0.42, 0.06, ROUND).placed(Pose::at([0.0, -0.06, 0.0])),
            "trim",
        ))
        .element(fitting(
            "panel",
            Geometry::cylinder(0.36, 0.02, ROUND).placed(Pose::at([0.0, -0.08, 0.0])),
            "light",
        ))
        .element(fitting(
            "guard",
            Geometry::union_all([
                plate([0.74, 0.035, 0.025], [-0.37, -0.1, -0.0125]),
                plate([0.025, 0.035, 0.74], [-0.0125, -0.1, -0.37]),
            ]),
            "trim",
        ))
        .build()
}

/// A storage crate small enough for a room: the reference `scifi:crate` at its largest,
/// 0.8 by 0.6 by 0.6 m, lid on.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn crate_small() -> Result<Part, ValidationError> {
    from_family(
        "scifi:crate-small",
        "scifi:crate",
        &full(&[("size", Value::Float(1.0))]),
        Facing::Kit,
    )
}

/// A service panel for the pod's bulkhead: the reference `scifi:wall-panel`, 0.9 by 1.2 m
/// with three conduits and its vent, its conduits to -Z and centred as every kit piece is.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn service_panel() -> Result<Part, ValidationError> {
    from_family(
        "scifi:service-panel",
        "scifi:wall-panel",
        &full(&[
            ("width", Value::Float(0.9)),
            ("height", Value::Float(1.2)),
            ("conduits", Value::Int(3)),
        ])
        .with_state("vent", "1"),
        Facing::Kit,
    )
}

/// A terminal for a wall: the reference `scifi:terminal`, wall mounted, its screen to -Z.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn wall_terminal() -> Result<Part, ValidationError> {
    from_family(
        "scifi:wall-terminal",
        "scifi:terminal",
        &full(&[("mount", Value::Choice("wall".into()))]),
        Facing::Kit,
    )
}

/// A light strip let into a deck: the reference `scifi:floor-light`.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn floor_light() -> Result<Part, ValidationError> {
    from_family(
        "scifi:floor-light",
        "scifi:floor-light",
        &full(&[]),
        Facing::Kit,
    )
}

/// A slate to lie on a console: the reference `scifi:slate`.
///
/// # Errors
///
/// If the family refuses the request or the part does not validate.
pub fn slate() -> Result<Part, ValidationError> {
    from_family(
        "scifi:pod-slate",
        "scifi:slate",
        &ThingRequest::seeded(3),
        Facing::Kit,
    )
}

/// A cable from `a` to `b` sagging `sag`, as one part: the hab pod's, from its service
/// panel up to its ceiling.
///
/// # Errors
///
/// If the part does not validate.
pub fn pod_cable() -> Result<Part, ValidationError> {
    Part::builder("scifi:pod-cable")
        .element(
            fitting(
                "cable",
                crate::things::scifi_devices::cable(POD_CABLE[0], POD_CABLE[1], 0.22, 0.014),
                "rubber",
            )
            .uv(UvMode::Intrinsic),
        )
        .build()
}

/// Where the pod's cable runs from and to, in the pod's axis frame: out of the top of the
/// service panel on the east bulkhead, up to the ceiling over the console.
pub(crate) const POD_CABLE: [[f64; 3]; 2] = [[2.396, 0.23, -0.73], [1.7, 1.78, -0.5]];

/// Every furniture part.
///
/// # Errors
///
/// If a part does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        bunk()?,
        table()?,
        stool()?,
        console()?,
        lockers()?,
        pod_lockers()?,
        shelving()?,
        galley()?,
        holo_table()?,
        ceiling_light()?,
        crate_small()?,
        service_panel()?,
        wall_terminal()?,
        floor_light()?,
        slate()?,
        pod_cable()?,
    ])
}
