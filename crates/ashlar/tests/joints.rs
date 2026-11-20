//! Joints on parts: what they allow, how validation holds them, and how the
//! cooked file stores a jointed element about its pivot, apart from the static
//! proxies and occluders. Built by hand, with no kernel.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::too_many_lines,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand, positions compared after an exact quantisation, one table of refusals, and a generator with the signature the cook asks for"
)]
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

use ashlar::fracture::{ElementFracture, Shard};
use ashlar::{
    Axis, BakedBuilding, BakedError, BakedLevel, Building, BuildingRecipe, Collision, ConvexSolid,
    CookedBuilding, CookedJoint, Element, ElementCollider, ElementMesh, FaceSource, Fracture,
    Geometry, Instance, Joint, JointKind, Part, PortalShape, Pose, Side, StandIn, TangentInput,
    TriangleMesh, ZoneId,
};
use glam::{DQuat, DVec3};

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// A grid of `nx` by `ny` quads in the XY plane, `size` across, from `origin`,
/// facing +Z, welded.
fn sheet(nx: usize, ny: usize, size: [f64; 2], origin: DVec3) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let step = [size[0] / nx as f64, size[1] / ny as f64];
    let at = |i: usize, j: usize| origin + DVec3::new(i as f64 * step[0], j as f64 * step[1], 0.0);
    for i in 0..nx {
        for j in 0..ny {
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            for face in [[0, 1, 2], [0, 2, 3]] {
                let points = face.map(|k| corners[k]);
                mesh.push_triangle(
                    points,
                    [DVec3::Z; 3],
                    points.map(|p| [p.x, p.y]),
                    FaceSource::BODY,
                );
            }
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn element_mesh(id: &str, slot: &str, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: id.into(),
        material_slot: slot.into(),
        is_cut: false,
        side: Side::Exterior,
        zone: ZoneId::Exterior,
        mesh,
    }
}

/// Where `pose` puts each point of `mesh`.
fn placed(mesh: &TriangleMesh, pose: Pose) -> Vec<DVec3> {
    mesh.positions
        .iter()
        .map(|&p| pose.transform_point(p))
        .collect()
}

/// The decoded positions of cooked mesh `index`.
fn decoded(cooked: &CookedBuilding, index: u32) -> Vec<DVec3> {
    cooked.meshes[index as usize]
        .positions
        .iter()
        .map(|p| DVec3::from_array(p.map(f64::from)))
        .collect()
}

/// Every point of `a` lies within `tolerance` of some point of `b`, and back.
fn same_points(a: &[DVec3], b: &[DVec3], tolerance: f64) -> bool {
    let near = |from: &[DVec3], to: &[DVec3]| {
        from.iter()
            .all(|p| to.iter().any(|q| p.distance(*q) <= tolerance))
    };
    !a.is_empty() && near(a, b) && near(b, a)
}

// ------------------------------------------------------------- the motion

#[test]
fn a_hinge_turns_about_its_axis_and_a_slider_moves_along_it() {
    // A part-space point of a jointed element stands, at a position, where
    // `pose_at(position) ∘ frame⁻¹` puts it.
    let moved = |joint: &Joint, position: f64, point: DVec3| {
        joint
            .pose_at(position)
            .compose(joint.frame.inverse())
            .transform_point(point)
    };
    let hinge = Joint::hinge("h", Pose::at([1.0, 0.0, 0.0]), Axis::Y, [0.0, PI]);
    let edge = moved(&hinge, FRAC_PI_2, DVec3::new(2.0, 0.0, 0.0));
    assert!(
        edge.abs_diff_eq(DVec3::new(1.0, 0.0, -1.0), 1e-12),
        "{edge}"
    );
    // The pivot itself does not move.
    assert!(
        moved(&hinge, 1.0, DVec3::new(1.0, 0.0, 0.0)).abs_diff_eq(DVec3::new(1.0, 0.0, 0.0), 1e-12)
    );

    let slider = Joint::slider("s", Pose::at([0.3, 0.2, -4.0]), Axis::X, [-1.0, 2.0]);
    let slid = moved(&slider, 0.5, DVec3::new(1.0, 0.0, 0.0));
    assert!(slid.abs_diff_eq(DVec3::new(1.5, 0.0, 0.0), 1e-12), "{slid}");

    let frame = DVec3::new(0.0, 5.6, 2.0);
    let rotor = Joint::rotor("r", Pose::at(frame.to_array()), Axis::Z, 0.9);
    let spun = moved(&rotor, PI, DVec3::X + frame);
    assert!(spun.abs_diff_eq(-DVec3::X + frame, 1e-12), "{spun}");

    // A turned frame turns the axis with it: a slider along a frame rotated a
    // quarter turn about Y slides along -Z of the part.
    let turned = Joint::slider(
        "t",
        Pose::default().rotated(DQuat::from_rotation_y(FRAC_PI_2)),
        Axis::X,
        [0.0, 1.0],
    );
    let along = moved(&turned, 1.0, DVec3::ZERO);
    assert!(
        along.abs_diff_eq(DVec3::new(0.0, 0.0, -1.0), 1e-12),
        "{along}"
    );

    let swing = Joint::swing("w", Pose::at([1.0, 2.0, 3.0]), 0.2).flexing();
    assert_eq!(swing.kind.motion(0.7), Pose::default());
    assert_eq!(swing.pose_at(0.7), swing.frame);
    assert_eq!(
        swing.kind,
        JointKind::Swing {
            max_angle: 0.2,
            flex: true
        }
    );
    assert_eq!(hinge.kind.limits(), Some([0.0, PI]));
    assert_eq!(rotor.kind.limits(), None);
    assert!(hinge.kind.shuts() && slider.kind.shuts());
    assert!(!rotor.kind.shuts() && !swing.kind.shuts());
}

// ------------------------------------------------------------- validation

/// A door part: a still frame, and a leaf on `joint`.
fn door(joint: Joint, leaf: Element) -> Part {
    Part::builder("fixture:door")
        .element(Element::new(
            "frame",
            Geometry::cuboid([1.2, 2.2, 0.1]),
            "wood",
        ))
        .element(leaf)
        .joint(joint)
        .build()
        .unwrap_or_else(|error| panic!("{error}"))
}

fn leaf() -> Element {
    Element::new("leaf", Geometry::cuboid([1.0, 2.0, 0.05]), "wood")
}

fn hinge() -> Joint {
    Joint::hinge("leaf", Pose::default(), Axis::Y, [0.0, 1.6])
}

/// The path a part made of `joints` and `elements` is refused at.
fn part_refused(joints: Vec<Joint>, elements: Vec<Element>) -> String {
    let mut part = Part::builder("fixture:door");
    for element in elements {
        part = part.element(element);
    }
    for joint in joints {
        part = part.joint(joint);
    }
    match part.build() {
        Ok(_) => panic!("built a part that should be refused"),
        Err(error) => error.path,
    }
}

#[test]
fn joints_and_fractures_are_refused_by_path() {
    let at = "parts[fixture:door]";
    let jointed = || leaf().on_joint("leaf");
    let cases: Vec<(Vec<Joint>, Vec<Element>, String)> = vec![
        // The joint's id.
        (
            vec![Joint::hinge(" ", Pose::default(), Axis::Y, [0.0, 1.0])],
            vec![leaf()],
            format!("{at}.joints[ ].id"),
        ),
        (
            vec![hinge(), hinge()],
            vec![jointed()],
            format!("{at}.joints[leaf].id"),
        ),
        // Its frame.
        (
            vec![Joint::hinge(
                "leaf",
                Pose::default().rotated(DQuat::from_xyzw(0.0, 0.0, 0.0, 2.0)),
                Axis::Y,
                [0.0, 1.0],
            )],
            vec![jointed()],
            format!("{at}.joints[leaf].frame"),
        ),
        // Its kind's bounds, each in turn.
        (
            vec![Joint::hinge("leaf", Pose::default(), Axis::Y, [0.1, 1.0])],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::hinge("leaf", Pose::default(), Axis::Y, [-4.0, 4.0])],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::hinge("leaf", Pose::default(), Axis::Y, [0.0, 0.0])],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::slider("leaf", Pose::default(), Axis::X, [0.0, 51.0])],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::slider(
                "leaf",
                Pose::default(),
                Axis::X,
                [f64::NAN, 1.0],
            )],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::rotor("leaf", Pose::default(), Axis::Z, 21.0)],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::swing("leaf", Pose::default(), 0.36)],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        (
            vec![Joint::swing("leaf", Pose::default(), 0.0)],
            vec![jointed()],
            format!("{at}.joints[leaf].kind"),
        ),
        // Where it starts.
        (
            vec![hinge().starting_at(f64::NAN)],
            vec![jointed()],
            format!("{at}.joints[leaf].initial"),
        ),
        (
            vec![hinge().starting_at(-0.1)],
            vec![jointed()],
            format!("{at}.joints[leaf].initial"),
        ),
        (
            vec![Joint::slider("leaf", Pose::default(), Axis::X, [0.0, 2.3]).starting_at(2.4)],
            vec![jointed()],
            format!("{at}.joints[leaf].initial"),
        ),
        (
            vec![Joint::swing("leaf", Pose::default(), 0.2).starting_at(0.1)],
            vec![jointed()],
            format!("{at}.joints[leaf].initial"),
        ),
        // What it shuts.
        (
            vec![hinge().closing("")],
            vec![jointed()],
            format!("{at}.joints[leaf].closes"),
        ),
        (
            vec![Joint::rotor("leaf", Pose::default(), Axis::Z, 1.0).closing("door")],
            vec![jointed()],
            format!("{at}.joints[leaf].closes"),
        ),
        (
            vec![Joint::swing("leaf", Pose::default(), 0.2).closing("door")],
            vec![jointed()],
            format!("{at}.joints[leaf].closes"),
        ),
        // The element's joint.
        (
            vec![hinge()],
            vec![leaf().on_joint("gate")],
            format!("{at}.elements[leaf].joint"),
        ),
        (
            vec![hinge()],
            vec![jointed().fracture(Fracture::new(1, 4, "splinters"))],
            format!("{at}.elements[leaf].joint"),
        ),
        // Dynamic and not standalone, as a deserialized recipe can be.
        (
            vec![hinge()],
            vec![Element {
                standalone: false,
                ..jointed()
            }],
            format!("{at}.elements[leaf].standalone"),
        ),
        (
            vec![],
            vec![Element {
                standalone: false,
                ..leaf().fracture(Fracture::new(1, 4, "splinters"))
            }],
            format!("{at}.elements[leaf].standalone"),
        ),
        // A stand-in that moves.
        (
            vec![hinge()],
            vec![jointed().stand_in(StandIn::from_size(0.0))],
            format!("{at}.elements[leaf].stand_in"),
        ),
        (
            vec![],
            vec![
                leaf()
                    .fracture(Fracture::new(1, 4, "splinters"))
                    .stand_in(StandIn::from_size(0.0)),
            ],
            format!("{at}.elements[leaf].stand_in"),
        ),
        // A proxy on a swing.
        (
            vec![Joint::swing("leaf", Pose::default(), 0.2)],
            vec![jointed().collision(Collision::Bounds)],
            format!("{at}.elements[leaf].collision"),
        ),
        // The fracture.
        (
            vec![],
            vec![leaf().fracture(Fracture::new(1, 1, "splinters"))],
            format!("{at}.elements[leaf].fracture.cells"),
        ),
        (
            vec![],
            vec![leaf().fracture(Fracture::new(1, 33, "splinters"))],
            format!("{at}.elements[leaf].fracture.cells"),
        ),
        (
            vec![],
            vec![leaf().fracture(Fracture::new(1, 8, " "))],
            format!("{at}.elements[leaf].fracture.slot"),
        ),
        (
            vec![],
            vec![
                Element::new(
                    "leaf",
                    Geometry::facets([[
                        [0.0, 0.0, 0.0],
                        [1.0, 0.0, 0.0],
                        [1.0, 1.0, 0.0],
                        [0.0, 1.0, 0.0],
                    ]]),
                    "wood",
                )
                .fracture(Fracture::new(1, 8, "splinters")),
            ],
            format!("{at}.elements[leaf].geometry"),
        ),
        // A stand-in replacing what moves or breaks.
        (
            vec![hinge()],
            vec![
                jointed(),
                Element::new("shut", Geometry::cuboid([1.0, 2.0, 0.05]), "wood")
                    .far()
                    .stand_in(StandIn::from_size(1.0).replacing(["leaf"])),
            ],
            format!("{at}.elements[shut].stand_in.replaces"),
        ),
        (
            vec![],
            vec![
                leaf().fracture(Fracture::new(1, 4, "splinters")),
                Element::new("shut", Geometry::cuboid([1.0, 2.0, 0.05]), "wood")
                    .far()
                    .stand_in(StandIn::from_size(1.0).replacing(["leaf"])),
            ],
            format!("{at}.elements[shut].stand_in.replaces"),
        ),
    ];
    for (joints, elements, path) in cases {
        assert_eq!(part_refused(joints, elements), path);
    }

    // Each of the same parts, put right, builds: the refusals above are the
    // rule they name and nothing else.
    door(hinge().starting_at(1.2).closing("door"), jointed());
    door(
        Joint::slider("leaf", Pose::default(), Axis::X, [-2.3, 0.0]).starting_at(-2.3),
        jointed(),
    );
    door(
        Joint::rotor("leaf", Pose::default(), Axis::Z, -20.0).starting_at(100.0),
        jointed().collision(Collision::Bounds),
    );
    door(
        Joint::swing("leaf", Pose::default(), 0.35).flexing(),
        jointed(),
    );
    // A joint no element names is allowed.
    door(hinge(), leaf());

    // An instance stand-in may neither place nor replace what moves.
    let shell = Part::builder("fixture:shell")
        .element(Element::new("shell", Geometry::cuboid([4.0, 3.0, 4.0]), "wood").far())
        .build()
        .unwrap();
    let instance_refused = |instances: Vec<Instance>| {
        let mut building = Building::builder("fixture:yard")
            .part(door(hinge(), jointed()))
            .part(shell.clone())
            .material("wood", "fixture:oak");
        for instance in instances {
            building = building.instance(instance);
        }
        building.build().map(|_| ()).unwrap_err().path
    };
    assert_eq!(
        instance_refused(vec![
            Instance::new("a", "fixture:shell"),
            Instance::new("far", "fixture:door").stand_in(StandIn::from_size(1.0)),
        ]),
        "instances[far].stand_in"
    );
    assert_eq!(
        instance_refused(vec![
            Instance::new("a", "fixture:door"),
            Instance::new("far", "fixture:shell")
                .stand_in(StandIn::from_size(1.0).replacing(["a"])),
        ]),
        "instances[far].stand_in"
    );
}

#[test]
fn on_joint_and_fracture_make_an_element_standalone() {
    let jointed = leaf().on_joint("leaf");
    assert!(jointed.standalone && jointed.is_dynamic());
    assert_eq!(jointed.joint.as_deref(), Some("leaf"));
    let breaking = leaf().fracture(Fracture::new(7, 8, "splinters"));
    assert!(breaking.standalone && breaking.is_dynamic());
    assert_eq!(breaking.fracture, Some(Fracture::new(7, 8, "splinters")));
    assert!(!leaf().is_dynamic() && !leaf().standalone);

    // A recipe read from text bypasses the setter, so validation holds it.
    let recipe = Building::builder("fixture:porch")
        .part(door(hinge(), jointed))
        .instance(Instance::new("a", "fixture:door"))
        .material("wood", "fixture:oak")
        .build()
        .unwrap()
        .into_recipe();
    let text = ron::to_string(&recipe).unwrap();
    assert_eq!(text.matches("standalone:true").count(), 1, "{text}");
    let read: BuildingRecipe =
        ron::from_str(&text.replace("standalone:true", "standalone:false")).unwrap();
    assert_eq!(
        read.build().unwrap_err().path,
        "parts[fixture:door].elements[leaf].standalone"
    );
    let read: BuildingRecipe = ron::from_str(&text).unwrap();
    assert!(read.build().is_ok());
}

#[test]
fn an_old_recipe_reads_and_writes_unchanged() {
    // A recipe written before joints and fractures existed.
    let old = r#"(
        id: "fixture:shed",
        grid: None,
        parts: [(
            id: "fixture:shed",
            elements: [(
                id: "body",
                geometry: (shape: Cuboid(size: (2.0, 2.0, 2.0)), pose: (translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0))),
                material_slot: "wall",
                cut_material_slot: None,
                uv: Box,
                collision: Bounds,
                standalone: true,
            )],
            sockets: [],
        )],
        instances: [(id: "one", part: "fixture:shed", pose: (translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0)), materials: {})],
        materials: {"wall": "fixture:plaster"},
    )"#;
    let recipe: BuildingRecipe = ron::from_str(old).unwrap();
    let building = recipe.build().unwrap();
    let element = &building.part("fixture:shed").unwrap().elements[0];
    assert!(element.joint.is_none() && element.fracture.is_none());
    assert_eq!(building.part("fixture:shed").unwrap().joints.len(), 0);
    let written = ron::to_string(building.recipe()).unwrap();
    for key in ["joints", "joint:", "fracture"] {
        assert!(!written.contains(key), "{key} in {written}");
    }

    // One with all of them round-trips to an equal building.
    let new = Building::builder("fixture:yard")
        .part(door(
            hinge().starting_at(0.4).closing("door").closing("hall"),
            leaf().on_joint("leaf").collision(Collision::Bounds),
        ))
        .part(
            Part::builder("fixture:crate")
                .element(
                    Element::new("body", Geometry::cuboid([0.9; 3]), "wood")
                        .fracture(Fracture::new(11, 8, "splinters")),
                )
                .element(
                    Element::new("flag", Geometry::cuboid([0.8, 1.8, 0.01]), "cloth")
                        .on_joint("flag"),
                )
                .joint(
                    Joint::swing(
                        "flag",
                        Pose::at([0.0, 3.5, 0.0]).rotated(DQuat::from_rotation_y(0.3)),
                        0.25,
                    )
                    .flexing(),
                )
                .joint(Joint::rotor(
                    "sails",
                    Pose::at([0.0, 5.6, 0.0]),
                    Axis::Z,
                    0.9,
                ))
                .build()
                .unwrap(),
        )
        .instance(Instance::new("a", "fixture:door"))
        .instance(Instance::new("crate-1", "fixture:crate"))
        .material("wood", "fixture:oak")
        .material("splinters", "fixture:varnished-oak")
        .material("cloth", "fixture:banner")
        .build()
        .unwrap();
    let text = ron::ser::to_string_pretty(new.recipe(), ron::ser::PrettyConfig::default()).unwrap();
    for key in [
        "joints", "joint:", "fracture", "closes", "initial", "Swing", "Rotor", "Hinge",
    ] {
        assert!(text.contains(key), "{key} missing from {text}");
    }
    let back: BuildingRecipe = ron::from_str(&text).unwrap();
    assert_eq!(back.build().unwrap(), new);
}

// ------------------------------------------------------------- the cook

const LEAF_INITIAL: f64 = 0.7;

/// A door leaf, a 1.0 × 2.0 m quad from x = 0 to 1, on a hinge at x = 0.5,
/// standing open at `LEAF_INITIAL`, with a proxy; and a still wall. The door
/// part is placed once, turned and moved.
fn hung_door() -> (BakedBuilding, Pose) {
    let part = Part::builder("fixture:door")
        .element(
            Element::new("leaf", Geometry::cuboid([1.0, 2.0, 0.05]), "wood")
                .collision(Collision::Bounds)
                .on_joint("leaf"),
        )
        .element(
            Element::new("wall", Geometry::cuboid([3.0, 3.0, 0.2]), "stone")
                .collision(Collision::Bounds),
        )
        .joint(
            Joint::hinge("leaf", Pose::at([0.5, 0.0, 0.0]), Axis::Y, [0.0, 1.6])
                .starting_at(LEAF_INITIAL),
        )
        .build()
        .unwrap();
    let pose = Pose {
        translation: DVec3::new(4.0, 0.5, -2.0),
        rotation: DQuat::from_rotation_y(0.4),
    };
    let building = Building::builder("fixture:porch")
        .part(part)
        .instance(Instance::new("a", "fixture:door").placed(pose))
        .material("wood", "fixture:oak")
        .material("stone", "fixture:granite")
        .build()
        .unwrap();
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:door".to_owned(),
            vec![
                element_mesh("leaf", "wood", sheet(2, 4, [1.0, 2.0], DVec3::ZERO)),
                element_mesh(
                    "wall",
                    "stone",
                    sheet(3, 3, [3.0, 3.0], DVec3::new(-1.0, 0.0, -0.5)),
                ),
            ],
        )]),
        groups: Vec::new(),
    };
    let colliders = BTreeMap::from([(
        "fixture:door".to_owned(),
        vec![
            ElementCollider {
                id: "leaf".into(),
                solid: ConvexSolid::from_bounds(DVec3::ZERO, DVec3::new(1.0, 2.0, 0.05)),
            },
            ElementCollider {
                id: "wall".into(),
                solid: ConvexSolid::from_bounds(
                    DVec3::new(-1.0, 0.0, -0.7),
                    DVec3::new(2.0, 3.0, -0.5),
                ),
            },
        ],
    )]);
    (
        BakedBuilding::new(building, vec![level], colliders, BTreeMap::new()),
        pose,
    )
}

#[test]
fn a_jointed_element_cooks_about_its_pivot_and_stands_where_it_was_authored() {
    let (baked, pose) = hung_door();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let elements = &cooked.levels[0].parts["fixture:door"];
    let leaf = elements
        .iter()
        .find(|element| element.id == "leaf")
        .unwrap();
    let wall = elements
        .iter()
        .find(|element| element.id == "wall")
        .unwrap();
    assert_eq!(leaf.joint.as_deref(), Some("leaf"));
    assert_eq!(wall.joint, None);

    // About its pivot: the hinge at x = 0.5 is the mesh origin.
    let positions = decoded(&cooked, leaf.mesh);
    let (low, high) = positions
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
            (low.min(p.x), high.max(p.x))
        });
    assert!(
        (low + 0.5).abs() < 1e-6 && (high - 0.5).abs() < 1e-6,
        "{low}..{high}"
    );
    // The still wall stays in part space.
    let wall_x = decoded(&cooked, wall.mesh)
        .iter()
        .fold(f64::INFINITY, |low, p| low.min(p.x));
    assert!((wall_x + 1.0).abs() < 1e-6, "{wall_x}");

    assert_eq!(cooked.joints.len(), 1);
    let joint = cooked.joint_of(0, "leaf").unwrap();
    assert_eq!(cooked.joint_of(0, "gate"), None);
    assert_eq!(cooked.joint_of(1, "leaf"), None);
    let piece = cooked
        .pieces(0)
        .find(|piece| {
            matches!(
                piece.origin,
                ashlar::PieceOrigin::Element {
                    element: "leaf",
                    ..
                }
            )
        })
        .unwrap();
    assert_eq!(piece.joint, Some(joint));
    assert_eq!(piece.pose, cooked.joint_pose(joint, LEAF_INITIAL));
    let still = cooked
        .pieces(0)
        .find(|piece| {
            matches!(
                piece.origin,
                ashlar::PieceOrigin::Element {
                    element: "wall",
                    ..
                }
            )
        })
        .unwrap();
    assert_eq!((still.joint, still.pose), (None, pose));

    // Placed at zero, the decoded leaf is where it was authored, to the
    // quantisation's millimetre; at its initial angle, it is not.
    let authored = placed(&sheet(2, 4, [1.0, 2.0], DVec3::ZERO), pose);
    let shut: Vec<DVec3> = positions
        .iter()
        .map(|&p| cooked.joint_pose(joint, 0.0).transform_point(p))
        .collect();
    assert!(same_points(&shut, &authored, 1e-3));
    let open: Vec<DVec3> = positions
        .iter()
        .map(|&p| piece.pose.transform_point(p))
        .collect();
    assert!(!same_points(&open, &authored, 1e-3));
}

#[test]
fn a_jointed_proxy_leaves_the_static_set_for_its_joint() {
    let (baked, pose) = hung_door();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let statics = cooked.colliders();
    assert_eq!(
        statics
            .iter()
            .map(|c| c.element.as_str())
            .collect::<Vec<_>>(),
        ["wall"]
    );
    let joint = cooked.joint_of(0, "leaf").unwrap();
    let moving = cooked.joint_colliders(joint);
    assert_eq!(moving.len(), 1);
    assert_eq!(
        (moving[0].instance.as_str(), moving[0].element.as_str()),
        ("a", "leaf")
    );
    let authored = ConvexSolid::from_bounds(DVec3::ZERO, DVec3::new(1.0, 2.0, 0.05)).placed(pose);
    let shut = moving[0].solid.placed(cooked.joint_pose(joint, 0.0));
    assert_eq!(shut.vertices.len(), authored.vertices.len());
    for (a, b) in shut.vertices.iter().zip(&authored.vertices) {
        assert!(a.abs_diff_eq(*b, 1e-9), "{a} against {b}");
    }
    // In the joint's frame, the hinge line is the origin.
    assert!(
        moving[0]
            .solid
            .vertices
            .iter()
            .any(|p| p.abs_diff_eq(DVec3::new(-0.5, 0.0, 0.0), 1e-9))
    );

    let meshed = baked.level(0).unwrap();
    assert_eq!(
        meshed
            .colliders()
            .iter()
            .map(|c| c.element.as_str())
            .collect::<Vec<_>>(),
        ["wall"]
    );
}

/// A wall part placing portal "door" twice, 3 m apart, and a door part placed
/// at each of `doors`, its hinge at its origin, shutting "door".
fn doors_in_a_wall(doors: &[(&str, f64)]) -> BakedBuilding {
    let wall = Part::builder("fixture:wall")
        .element(Element::new(
            "wall",
            Geometry::cuboid([8.0, 3.0, 0.3]),
            "stone",
        ))
        .build()
        .unwrap();
    let door = Part::builder("fixture:door")
        .element(leaf().collision(Collision::Bounds).on_joint("leaf"))
        .joint(hinge().closing("door"))
        .build()
        .unwrap();
    let mut building = Building::builder("fixture:hall")
        .part(wall)
        .part(door)
        .instance(Instance::new("wall", "fixture:wall"))
        .material("stone", "fixture:granite")
        .material("wood", "fixture:oak");
    for (id, x) in doors {
        building =
            building.instance(Instance::new(*id, "fixture:door").placed(Pose::at([*x, 0.0, 0.4])));
    }
    let opening = |x: f64| PortalShape {
        id: "door".into(),
        corners: [
            DVec3::new(x, 0.0, 0.15),
            DVec3::new(x + 1.0, 0.0, 0.15),
            DVec3::new(x + 1.0, 2.0, 0.15),
            DVec3::new(x, 2.0, 0.15),
        ],
        normal: DVec3::Z,
    };
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([
            (
                "fixture:wall".to_owned(),
                vec![element_mesh(
                    "wall",
                    "stone",
                    sheet(2, 2, [8.0, 3.0], DVec3::ZERO),
                )],
            ),
            (
                "fixture:door".to_owned(),
                vec![element_mesh(
                    "leaf",
                    "wood",
                    sheet(1, 1, [1.0, 2.0], DVec3::ZERO),
                )],
            ),
        ]),
        groups: Vec::new(),
    };
    BakedBuilding::new(
        building.build().unwrap(),
        vec![level],
        BTreeMap::new(),
        BTreeMap::from([(
            "fixture:wall".to_owned(),
            vec![
                ("wall".to_owned(), opening(1.0)),
                ("wall".to_owned(), opening(4.0)),
            ],
        )]),
    )
}

#[test]
fn a_joint_shuts_the_portal_nearest_its_pivot() {
    // The door at x = 4 comes first, so the indices are not the order the
    // doors were placed in.
    let cooked = CookedBuilding::read(
        &doors_in_a_wall(&[("east", 4.0), ("west", 1.0)])
            .write_cooked(&tangents)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(cooked.portals.len(), 2);
    assert_eq!(cooked.portals[0].corners[0][0], 1.0);
    let closes = |id: &str| {
        let instance = cooked.instances.iter().position(|i| i.id == id).unwrap();
        let joint = cooked
            .joint_of(u32::try_from(instance).unwrap(), "leaf")
            .unwrap();
        cooked.joints[joint].closes.clone()
    };
    assert_eq!(closes("east"), [1]);
    assert_eq!(closes("west"), [0]);

    // A door with no "door" portal within 2 m of its hinge.
    let error = doors_in_a_wall(&[("west", 1.0), ("stray", 9.5)])
        .write_cooked(&tangents)
        .unwrap_err();
    let BakedError::Recipe(error) = error else {
        panic!("{error}");
    };
    assert_eq!(error.path, "parts[fixture:door].joints[leaf].closes[0]");
    assert!(error.reason.contains("stray"), "{}", error.reason);
}

#[test]
fn a_swing_carries_its_lever_in_the_wind_weight() {
    // A rigid lamp and a flexing 2 m banner, each at the largest angle; a door
    // on a hinge and a still post.
    let part = Part::builder("fixture:post")
        .element(Element::new("lamp", Geometry::cuboid([0.2; 3]), "metal").on_joint("lamp"))
        .element(
            Element::new("banner", Geometry::cuboid([1.0, 2.0, 0.01]), "cloth").on_joint("banner"),
        )
        .element(Element::new("half", Geometry::cuboid([1.0, 2.0, 0.01]), "cloth").on_joint("half"))
        .element(leaf().on_joint("leaf"))
        .element(Element::new(
            "post",
            Geometry::cuboid([0.2, 3.5, 0.2]),
            "metal",
        ))
        .joint(Joint::swing("lamp", Pose::at([2.0, 2.4, 0.0]), 0.35))
        .joint(Joint::swing("banner", Pose::at([0.0, 3.0, 0.5]), 0.35).flexing())
        .joint(Joint::swing("half", Pose::at([0.0, 3.0, 1.5]), 0.175).flexing())
        .joint(hinge())
        .build()
        .unwrap();
    let building = Building::builder("fixture:yard")
        .part(part)
        .instance(Instance::new("a", "fixture:post"))
        .material("metal", "fixture:iron")
        .material("cloth", "fixture:banner")
        .material("wood", "fixture:oak")
        .build()
        .unwrap();
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:post".to_owned(),
            vec![
                element_mesh(
                    "lamp",
                    "metal",
                    sheet(2, 2, [0.2, 0.2], DVec3::new(1.9, 2.0, 0.0)),
                ),
                element_mesh(
                    "banner",
                    "cloth",
                    sheet(2, 4, [1.0, 2.0], DVec3::new(0.0, 1.0, 0.5)),
                ),
                element_mesh(
                    "half",
                    "cloth",
                    sheet(2, 4, [1.0, 2.0], DVec3::new(0.0, 1.0, 1.5)),
                ),
                element_mesh(
                    "leaf",
                    "wood",
                    sheet(2, 4, [1.0, 2.0], DVec3::new(3.0, 0.0, 0.0)),
                ),
                element_mesh(
                    "post",
                    "metal",
                    sheet(1, 4, [0.2, 3.5], DVec3::new(-0.5, 0.0, 0.0)),
                ),
            ],
        )]),
        groups: Vec::new(),
    };
    let baked = BakedBuilding::new(building, vec![level], BTreeMap::new(), BTreeMap::new());
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let mesh = |id: &str| {
        let element = cooked.levels[0].parts["fixture:post"]
            .iter()
            .find(|element| element.id == id)
            .unwrap();
        &cooked.meshes[element.mesh as usize]
    };
    let weights = |id: &str| -> Vec<(f32, u8)> {
        let mesh = mesh(id);
        mesh.positions
            .iter()
            .zip(&mesh.surface_data)
            .map(|(p, s)| (p[1], s[3] >> 2))
            .collect()
    };
    assert!(
        weights("lamp").iter().all(|&(_, w)| w == 63),
        "{:?}",
        weights("lamp")
    );
    let banner = weights("banner");
    assert_eq!(banner.len(), 15);
    for (y, w) in &banner {
        // In the joint's frame: the pivot row at 0, the hem at -2.
        match y {
            y if y.abs() < 1e-4 => assert_eq!(*w, 0, "pivot row"),
            y if (y + 2.0).abs() < 1e-4 => assert_eq!(*w, 63, "hem"),
            y if (y + 1.0).abs() < 1e-4 => assert!(*w == 31 || *w == 32, "half-way {w}"),
            _ => {}
        }
    }
    assert!(banner.iter().any(|(y, _)| (y + 1.0).abs() < 1e-4));
    // Half the largest angle is half the lever, all the way down.
    let half = weights("half");
    assert!(
        half.iter()
            .any(|&(y, w)| (y + 2.0).abs() < 1e-4 && (w == 31 || w == 32)),
        "{half:?}"
    );
    assert!(half.iter().all(|&(_, w)| w <= 32));
    for id in ["leaf", "post"] {
        assert!(
            weights(id).iter().all(|&(_, w)| w == 0),
            "{id}: {:?}",
            weights(id)
        );
    }
}

/// A wall facing +Z and a 1 × 2 m leaf 2 cm in front of it, on a hinge or not.
fn leaf_before_a_wall(jointed: bool) -> CookedBuilding {
    let mut leaf = Element::new("leaf", Geometry::cuboid([1.0, 2.0, 0.02]), "wood");
    if jointed {
        leaf = leaf.on_joint("leaf");
    }
    let part = Part::builder("fixture:door")
        .element(leaf)
        .element(Element::new(
            "wall",
            Geometry::cuboid([3.0, 3.0, 0.2]),
            "stone",
        ))
        .joint(Joint::hinge(
            "leaf",
            Pose::at([1.0, 0.0, 0.02]),
            Axis::Y,
            [0.0, 1.6],
        ))
        .build()
        .unwrap();
    let building = Building::builder("fixture:porch")
        .part(part)
        .instance(Instance::new("a", "fixture:door"))
        .material("wood", "fixture:oak")
        .material("stone", "fixture:granite")
        .build()
        .unwrap();
    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:door".to_owned(),
            vec![
                element_mesh(
                    "leaf",
                    "wood",
                    sheet(2, 4, [1.0, 2.0], DVec3::new(1.0, 0.5, 0.02)),
                ),
                element_mesh("wall", "stone", sheet(12, 12, [3.0, 3.0], DVec3::ZERO)),
            ],
        )]),
        groups: Vec::new(),
    };
    let baked = BakedBuilding::new(building, vec![level], BTreeMap::new(), BTreeMap::new());
    CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap()
}

#[test]
fn a_jointed_element_casts_no_baked_occlusion() {
    // The wall vertices well inside the leaf's footprint.
    let behind = |cooked: &CookedBuilding| -> Vec<u8> {
        let wall = cooked.levels[0].parts["fixture:door"]
            .iter()
            .find(|element| element.id == "wall")
            .unwrap();
        let mesh = &cooked.meshes[wall.mesh as usize];
        mesh.positions
            .iter()
            .zip(&mesh.surface_data)
            .filter(|(p, _)| (1.2..=1.8).contains(&p[0]) && (0.8..=2.2).contains(&p[1]))
            .map(|(_, s)| s[0])
            .collect()
    };
    let open = behind(&leaf_before_a_wall(true));
    let shaded = behind(&leaf_before_a_wall(false));
    assert!(!open.is_empty() && open.len() == shaded.len());
    assert!(open.iter().all(|&ao| ao > 240), "jointed: {open:?}");
    assert!(shaded.iter().all(|&ao| ao < 200), "still: {shaded:?}");
}

#[test]
fn a_version_two_file_is_refused() {
    let (baked, _) = hung_door();
    let mut bytes = baked.write_cooked(&tangents).unwrap();
    assert!(CookedBuilding::is_cooked(&bytes));
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 5);
    bytes[12..16].copy_from_slice(&2_u32.to_le_bytes());
    assert!(!CookedBuilding::is_cooked(&bytes));
    let error = CookedBuilding::read(&bytes).unwrap_err();
    assert!(matches!(error, BakedError::Version(2)), "{error}");
    assert!(error.to_string().contains("version 2"), "{error}");
}

/// A door on a hinge and a crate that breaks into two hand-made shards.
fn door_and_crate() -> BakedBuilding {
    let (door, _) = hung_door();
    let mut recipe = door.building().clone().into_recipe();
    recipe.parts.push(
        Part::builder("fixture:crate")
            .element(
                Element::new("body", Geometry::cuboid([1.0; 3]), "wood")
                    .collision(Collision::Bounds)
                    .fracture(Fracture::new(11, 2, "splinters")),
            )
            .build()
            .unwrap(),
    );
    recipe
        .instances
        .push(Instance::new("crate-1", "fixture:crate").placed(Pose::at([0.0, 0.0, 3.0])));
    recipe
        .instances
        .push(Instance::new("crate-2", "fixture:crate").placed(Pose::at([2.0, 0.0, 3.0])));
    recipe.materials.insert(
        "splinters".into(),
        ashlar::Binding::new("fixture:varnished-oak"),
    );
    let building = recipe.build().unwrap();
    let mut levels = door.levels.clone();
    levels[0].parts.insert(
        "fixture:crate".into(),
        vec![element_mesh(
            "body",
            "wood",
            sheet(1, 1, [1.0, 1.0], DVec3::ZERO),
        )],
    );
    let mut colliders = door.part_colliders.clone();
    colliders.insert(
        "fixture:crate".into(),
        vec![ElementCollider {
            id: "body".into(),
            solid: ConvexSolid::from_bounds(DVec3::ZERO, DVec3::ONE),
        }],
    );
    let shard = |x: f64| Shard {
        meshes: vec![
            element_mesh(
                "body",
                "wood",
                sheet(1, 2, [0.5, 1.0], DVec3::new(x, 0.0, 1.0)),
            ),
            ElementMesh {
                is_cut: true,
                ..element_mesh(
                    "body",
                    "splinters",
                    sheet(2, 1, [0.5, 1.0], DVec3::new(x, 0.0, 0.5)),
                )
            },
        ],
        hull: ConvexSolid::from_bounds(DVec3::new(x, 0.0, 0.0), DVec3::new(x + 0.5, 1.0, 1.0)),
        centroid: DVec3::new(x + 0.25, 0.5, 0.5),
        volume: 0.5,
    };
    BakedBuilding::new(building, levels, colliders, BTreeMap::new()).with_fractures(BTreeMap::from(
        [(
            "fixture:crate".to_owned(),
            vec![ElementFracture {
                element: "body".into(),
                shards: vec![shard(0.0), shard(0.5)],
            }],
        )],
    ))
}

/// `bytes` with its manifest replaced by what `edit` makes of it.
fn edited(bytes: &[u8], edit: impl FnOnce(&mut CookedBuilding)) -> Vec<u8> {
    let length = usize::try_from(u64::from_le_bytes(bytes[16..24].try_into().unwrap())).unwrap();
    let mut manifest: CookedBuilding =
        ron::from_str(std::str::from_utf8(&bytes[24..24 + length]).unwrap()).unwrap();
    edit(&mut manifest);
    let text = ron::to_string(&manifest).unwrap();
    let mut out = bytes[..16].to_vec();
    out.extend_from_slice(&(text.len() as u64).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&bytes[24 + length..]);
    out
}

#[test]
fn joints_and_fractures_survive_the_cooked_file() {
    let baked = door_and_crate();
    let bytes = baked.write_cooked(&tangents).unwrap();
    let cooked = CookedBuilding::read(&bytes).unwrap();

    assert_eq!(
        cooked.joints,
        [CookedJoint {
            id: "leaf".into(),
            instance: 0,
            frame: Pose::at([0.5, 0.0, 0.0]),
            kind: JointKind::Hinge {
                axis: Axis::Y,
                limits: [0.0, 1.6]
            },
            initial: LEAF_INITIAL,
            closes: Vec::new(),
        }]
    );
    // Once per part, however many crates there are.
    assert_eq!(cooked.fractures.len(), 1);
    let fracture = cooked.fracture_of("fixture:crate", "body").unwrap();
    assert!(cooked.fracture_of("fixture:crate", "lid").is_none());
    assert_eq!(fracture.shards.len(), 2);
    let made = &baked.fractures["fixture:crate"][0].shards;
    for (shard, made) in fracture.shards.iter().zip(made) {
        assert_eq!(shard.centroid, made.centroid.to_array());
        assert_eq!(shard.volume, made.volume);
        assert_eq!(cooked.hulls[shard.hull as usize], made.hull.vertices);
        assert_eq!(
            shard
                .batches
                .iter()
                .map(|b| (b.material_slot.as_str(), b.is_cut))
                .collect::<Vec<_>>(),
            [("wood", false), ("splinters", true)]
        );
        // Each batch decodes, about the shard's centroid.
        for (batch, source) in shard.batches.iter().zip(&made.meshes) {
            let points: Vec<DVec3> = decoded(&cooked, batch.mesh)
                .into_iter()
                .map(|p| p + made.centroid)
                .collect();
            assert!(same_points(&points, &source.mesh.positions, 1e-3));
            assert!(
                cooked.meshes[batch.mesh as usize]
                    .surface_data
                    .iter()
                    .all(|s| s[0] == 255 && s[1] == 255),
                "a shard bakes no occlusion"
            );
        }
    }
    // The crate's intact proxy is static until it breaks.
    assert!(
        cooked
            .colliders()
            .iter()
            .any(|c| c.instance == "crate-2" && c.element == "body")
    );

    // The manifest round-trips through RON unchanged.
    assert!(CookedBuilding::read(&edited(&bytes, |_| ())).is_ok());
    let refused = |edit: fn(&mut CookedBuilding)| {
        CookedBuilding::read(&edited(&bytes, edit))
            .unwrap_err()
            .to_string()
    };
    assert!(refused(|c| c.joints[0].instance = 99).contains("instance 99"));
    assert!(refused(|c| c.fractures[0].shards[0].batches[0].mesh = 999).contains("mesh 999"));
    assert!(refused(|c| c.fractures[0].shards[1].hull = 999).contains("hull 999"));
    assert!(refused(|c| c.fractures[0].shards[0].volume = 0.0).contains("volume"));
    assert!(refused(|c| c.joints[0].closes = vec![3]).contains("portal 3"));
    assert!(refused(|c| c.joints.clear()).contains("joint leaf"));
}
