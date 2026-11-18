//! Joints through the game path: a cooked building with doors, a double door,
//! a banner, a windmill and a sliding gate, spawned headless. Each joint is an
//! entity under the root with its pieces under it; the driver moves it, a
//! shut door closes its portal to the culler, and the tags, holds and reloads
//! that walk a root's pieces walk a joint's too.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::too_many_lines,
    reason = "fixtures built in the test, and positions the driver lands on exactly"
)]
use std::{collections::BTreeMap, path::Path, sync::OnceLock, time::Duration};

use ashlar::{
    Axis, BakedBuilding, BakedLevel, Building, Collision, CookedBuilding, Element, Geometry,
    Instance, Joint, MaterialDefinition, MaterialLibrary, Part, Pose, Room, Surface,
    glam::{DQuat, DVec3},
};
use ashlar_bevy::{
    anti_tiling::{AshlarInstanceOverrides, SWAY_TAG_CODE, pack_instance_tag},
    baked::{AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpaces, AshlarSpawned},
    joints::{
        AshlarJoint, AshlarJointChanged, AshlarJointColliders, AshlarJointPhysicsKind,
        AshlarJoints, AshlarShutPortals, HINGE_SPEED,
    },
    levels::AshlarLevelHold,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    asset::AssetPlugin,
    camera::{primitives::Aabb, visibility::VisibilityPlugin},
    ecs::entity_disabling::Disabled,
    mesh::{MeshTag, skinning::SkinnedMeshInverseBindposes},
    prelude::*,
    time::TimeUpdateStrategy,
};
use tempfile::TempDir;

const FRAME: f64 = 1.0 / 60.0;

/// A wall with a doorway marked as portal `door`, a leaf and its iron on hinge
/// `leaf` at the doorway's left jamb, and a block in the room behind it. The
/// iron is on the room's side and in the room's zone, as an interior door's
/// leaf would be.
fn door() -> Part {
    Part::builder("fixture:door")
        .element(Element::new(
            "frame",
            Geometry::cuboid([3.0, 2.6, 0.2]).subtract(
                Geometry::cuboid([1.0, 2.15, 0.6])
                    .placed(Pose::at([1.0, -0.05, -0.2]))
                    .portal("door"),
            ),
            "wall",
        ))
        .element(
            Element::new(
                "leaf_panel",
                Geometry::cuboid([1.0, 2.1, 0.05]).placed(Pose::at([1.0, 0.0, 0.075])),
                "door",
            )
            .collision(Collision::Bounds)
            .on_joint("leaf"),
        )
        .element(
            Element::new(
                "leaf_iron",
                Geometry::cuboid([0.6, 0.05, 0.02]).placed(Pose::at([1.1, 1.0, 0.125])),
                "iron",
            )
            .in_room("inside")
            .on_joint("leaf"),
        )
        .element(
            Element::new(
                "inside",
                Geometry::cuboid([1.0, 0.5, 1.0]).placed(Pose::at([1.0, 0.0, 1.5])),
                "wall",
            )
            .in_room("inside"),
        )
        .joint(Joint::hinge("leaf", Pose::at([1.0, 0.0, 0.1]), Axis::Y, [0.0, 1.6]).closing("door"))
        .build()
        .unwrap()
}

/// A two-metre doorway, portal `double`, shut by two leaves hung from either
/// jamb.
fn double_door() -> Part {
    Part::builder("fixture:double")
        .element(Element::new(
            "frame",
            Geometry::cuboid([4.0, 2.6, 0.2]).subtract(
                Geometry::cuboid([2.0, 2.15, 0.6])
                    .placed(Pose::at([1.0, -0.05, -0.2]))
                    .portal("double"),
            ),
            "wall",
        ))
        .element(
            Element::new(
                "leaf_l",
                Geometry::cuboid([1.0, 2.1, 0.05]).placed(Pose::at([1.0, 0.0, 0.075])),
                "door",
            )
            .on_joint("left"),
        )
        .element(
            Element::new(
                "leaf_r",
                Geometry::cuboid([1.0, 2.1, 0.05]).placed(Pose::at([2.0, 0.0, 0.075])),
                "door",
            )
            .on_joint("right"),
        )
        .joint(
            Joint::hinge("left", Pose::at([1.0, 0.0, 0.1]), Axis::Y, [0.0, 1.6]).closing("double"),
        )
        .joint(
            Joint::hinge("right", Pose::at([3.0, 0.0, 0.1]), Axis::Y, [-1.6, 0.0])
                .closing("double"),
        )
        .build()
        .unwrap()
}

/// A rod along X at 2.5 m and a cloth hung from it on a flexing swing.
fn banner() -> Part {
    Part::builder("fixture:banner")
        .element(Element::new(
            "rod",
            Geometry::cuboid([1.0, 0.03, 0.03]).placed(Pose::at([0.0, 2.5, 0.0])),
            "iron",
        ))
        .element(
            Element::new(
                "cloth",
                Geometry::cuboid([0.8, 1.2, 0.015]).placed(Pose::at([0.1, 1.28, 0.0])),
                "door",
            )
            .on_joint("cloth"),
        )
        .joint(Joint::swing("cloth", Pose::at([0.0, 2.5, 0.0075]), 0.35).flexing())
        .build()
        .unwrap()
}

/// One sail on a rotor about Z at 3 m.
fn mill() -> Part {
    Part::builder("fixture:mill")
        .element(
            Element::new(
                "sail",
                Geometry::cuboid([0.2, 3.0, 0.05]).placed(Pose::at([-0.1, 3.0, 0.0])),
                "door",
            )
            .on_joint("sails"),
        )
        .joint(Joint::rotor(
            "sails",
            Pose::at([0.0, 3.0, 0.0]),
            Axis::Z,
            0.9,
        ))
        .build()
        .unwrap()
}

/// A boarded gate on a slider along its frame's X, turned off the part's axes,
/// standing half a metre open when spawned.
fn gate() -> Part {
    Part::builder("fixture:gate")
        .element(
            Element::new("boards", Geometry::cuboid([2.0, 1.5, 0.06]), "door")
                .collision(Collision::Bounds)
                .on_joint("gate"),
        )
        .joint(
            Joint::slider(
                "gate",
                Pose::default().rotated(DQuat::from_rotation_y(0.3)),
                Axis::X,
                [0.0, 2.0],
            )
            .starting_at(0.5),
        )
        .build()
        .unwrap()
}

fn building() -> Building {
    Building::builder("fixture:yard")
        .part(door())
        .part(double_door())
        .part(banner())
        .part(mill())
        .part(gate())
        .material("wall", "test:plaster")
        .material("door", "test:oak")
        .material("iron", "test:iron")
        .instance(Instance::new("a", "fixture:door"))
        // Close together, so a camera can stand where the whole coarse level
        // is out of a hold's reach.
        .instance(
            Instance::new("b", "fixture:door")
                .placed(Pose::at([5.0, 0.0, 0.0]).rotated(DQuat::from_rotation_y(0.5))),
        )
        .instance(Instance::new("pair", "fixture:double").placed(Pose::at([-6.0, 0.0, 0.0])))
        .instance(Instance::new("flag", "fixture:banner").placed(Pose::at([0.0, 0.0, -4.0])))
        .instance(Instance::new("mill", "fixture:mill").placed(Pose::at([0.0, 0.0, -8.0])))
        .instance(Instance::new("yard", "fixture:gate").placed(Pose::at([0.0, 0.0, 5.0])))
        .room(
            Room::new("inside", [3.0, 2.6, 3.0])
                .placed(Pose::at([0.0, 0.0, 0.2]))
                .portal("door"),
        )
        .build()
        .unwrap()
}

/// Two levels: as meshed until 30 m, then every mesh shrunk a little, so each
/// element is a piece of its own at either level.
fn baked() -> BakedBuilding {
    let meshed = mesh_building(&building(), &ManifoldMesher::default()).unwrap();
    let mut coarse = meshed.parts.clone();
    for element in coarse.values_mut().flatten() {
        for position in &mut element.mesh.positions {
            *position *= 0.999;
        }
    }
    BakedBuilding::new(
        meshed.building.clone(),
        vec![
            BakedLevel {
                until: Some(30.0),
                parts: meshed.parts.clone(),
                groups: Vec::new(),
            },
            BakedLevel {
                until: None,
                parts: coarse,
                groups: Vec::new(),
            },
        ],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
}

/// The cooked file, made once for every test in this binary.
fn bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        baked()
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap()
    })
}

fn cooked() -> CookedBuilding {
    CookedBuilding::read(bytes()).unwrap()
}

fn plain(color: [f32; 3]) -> MaterialDefinition {
    MaterialDefinition {
        base_color: color,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

fn library() -> MaterialLibrary {
    MaterialLibrary {
        materials: BTreeMap::from([
            ("test:plaster".to_owned(), plain([0.8, 0.8, 0.75])),
            ("test:oak".to_owned(), plain([0.5, 0.35, 0.2])),
            ("test:iron".to_owned(), plain([0.2, 0.2, 0.2])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Where the root stands: off the origin and turned.
fn root_transform() -> Transform {
    Transform::from_xyz(5.0, 1.0, -3.0).with_rotation(Quat::from_rotation_y(0.7))
}

/// Every joint change the plugin sent, in order.
#[derive(Resource, Default)]
struct Changes(Vec<AshlarJointChanged>);

fn collect(mut messages: MessageReader<AshlarJointChanged>, mut changes: ResMut<Changes>) {
    changes.0.extend(messages.read().cloned());
}

struct Fixture {
    app: App,
    root: Entity,
    _files: TempDir,
}

/// A headless app with the building spawned and settled, frames of exactly
/// 1/60 s, and `with` applied to the root before it spawns.
fn spawned(with: impl FnOnce(&mut EntityWorldMut)) -> Fixture {
    let files = TempDir::new().unwrap();
    write(files.path(), "buildings/yard.ashlar", bytes());
    write(
        files.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: files.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
        VisibilityPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .init_asset::<SkinnedMeshInverseBindposes>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
        FRAME,
    )))
    .init_resource::<Changes>()
    .add_systems(Update, collect)
    .add_plugins(AshlarPlugin::default());
    let server = app.world().resource::<AssetServer>().clone();
    let mut root = app.world_mut().spawn((
        AshlarBuilding {
            building: server.load("buildings/yard.ashlar"),
            materials: server.load("materials/library.materials.ron"),
        },
        root_transform(),
    ));
    with(&mut root);
    let root = root.id();
    for _ in 0..3000 {
        app.update();
        let entity = app.world().entity(root);
        if entity.contains::<AshlarSpawned>() {
            break;
        }
        assert!(
            !entity.contains::<AshlarFailed>(),
            "{:?}",
            entity.get::<AshlarFailed>()
        );
    }
    assert!(app.world().entity(root).contains::<AshlarSpawned>());
    // One more, so the spawn's commands and a first propagation have run.
    app.update();
    Fixture {
        app,
        root,
        _files: files,
    }
}

impl Fixture {
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.app.update();
        }
    }

    fn joint_entity(&self, id: &str) -> Entity {
        self.app
            .world()
            .get::<AshlarJoints>(self.root)
            .unwrap()
            .get(id)
            .unwrap_or_else(|| panic!("no joint {id}"))
    }

    fn joint(&self, id: &str) -> &AshlarJoint {
        self.app
            .world()
            .get::<AshlarJoint>(self.joint_entity(id))
            .unwrap()
    }

    fn joint_mut(&mut self, id: &str) -> Mut<'_, AshlarJoint> {
        let entity = self.joint_entity(id);
        self.app.world_mut().get_mut::<AshlarJoint>(entity).unwrap()
    }

    /// Every piece, disabled or not: its entity, what it is and its parent.
    fn pieces(&mut self) -> Vec<(Entity, AshlarPiece, Entity)> {
        let world = self.app.world_mut();
        world
            .query_filtered::<(Entity, &AshlarPiece, &ChildOf), Allow<Disabled>>()
            .iter(world)
            .map(|(entity, piece, parent)| (entity, piece.clone(), parent.parent()))
            .collect()
    }

    fn piece(&mut self, label: &str, level: usize) -> Entity {
        self.pieces()
            .into_iter()
            .find(|(_, piece, _)| piece.label == label && piece.level == level)
            .unwrap_or_else(|| panic!("no piece {label} at level {level}"))
            .0
    }

    fn shut(&self) -> Vec<bool> {
        self.app
            .world()
            .get::<AshlarShutPortals>(self.root)
            .unwrap()
            .0
            .clone()
    }

    fn portal(&self, instance: &str, id: &str) -> usize {
        self.app
            .world()
            .get::<AshlarSpaces>(self.root)
            .unwrap()
            .portals
            .iter()
            .position(|portal| portal.instance == instance && portal.id == id)
            .unwrap_or_else(|| panic!("no portal {instance}/{id}"))
    }
}

/// The index in the cooked file of the joint `id` of placement `instance`.
fn cooked_joint(cooked: &CookedBuilding, instance: &str, id: &str) -> usize {
    let at = cooked
        .instances
        .iter()
        .position(|placed| placed.id == instance)
        .unwrap();
    cooked.joint_of(u32::try_from(at).unwrap(), id).unwrap()
}

fn close(a: Vec3, b: Vec3, tolerance: f32) -> bool {
    a.distance(b) <= tolerance
}

#[test]
fn a_jointed_building_spawns_one_entity_per_joint_with_its_pieces_under_it() {
    let mut fixture = spawned(|_| {});
    let cooked = cooked();
    let ids: Vec<&str> = fixture
        .app
        .world()
        .get::<AshlarJoints>(fixture.root)
        .unwrap()
        .iter()
        .map(|(id, _)| id)
        .collect();
    let ids: Vec<String> = ids.into_iter().map(str::to_owned).collect();
    for wanted in [
        "a/leaf",
        "b/leaf",
        "pair/left",
        "pair/right",
        "flag/cloth",
        "mill/sails",
        "yard/gate",
    ] {
        assert!(ids.iter().any(|id| id == wanted), "{wanted} not in {ids:?}");
    }
    assert_eq!(ids.len(), cooked.joints.len());

    for instance in ["a", "b"] {
        let node = fixture.joint_entity(&format!("{instance}/leaf"));
        assert_eq!(
            fixture.app.world().get::<ChildOf>(node).unwrap().parent(),
            fixture.root
        );
        let mut levels = Vec::new();
        for (entity, piece, parent) in fixture.pieces() {
            if piece.label.starts_with(&format!("{instance}/leaf_")) {
                assert_eq!(parent, node, "{} at level {}", piece.label, piece.level);
                assert_eq!(
                    *fixture.app.world().get::<Transform>(entity).unwrap(),
                    Transform::IDENTITY
                );
                levels.push((piece.label, piece.level));
            } else {
                assert_ne!(parent, node, "{} hangs under {instance}/leaf", piece.label);
            }
        }
        levels.sort();
        assert_eq!(
            levels,
            [
                (format!("{instance}/leaf_iron"), 0),
                (format!("{instance}/leaf_iron"), 1),
                (format!("{instance}/leaf_panel"), 0),
                (format!("{instance}/leaf_panel"), 1),
            ]
        );
        // The proxy of the leaf moves with it; its iron has none.
        let colliders = fixture
            .app
            .world()
            .get::<AshlarJointColliders>(node)
            .unwrap();
        assert_eq!(colliders.0.len(), 1);
        assert_eq!(colliders.0[0].element, "leaf_panel");
    }

    // Every joint stands where its position puts it, and the gate starts
    // where the recipe says, half a metre along its slide, which the cooked
    // file's own pose agrees with.
    for (id, node) in fixture
        .app
        .world()
        .get::<AshlarJoints>(fixture.root)
        .unwrap()
        .iter()
        .collect::<Vec<_>>()
    {
        let joint = fixture.app.world().get::<AshlarJoint>(node).unwrap();
        let transform = *fixture.app.world().get::<Transform>(node).unwrap();
        assert_eq!(transform, joint.transform_at(joint.position), "{id}");
    }
    let gate = fixture.joint("yard/gate");
    assert_eq!(gate.position, 0.5);
    let pose = cooked.joint_pose(cooked_joint(&cooked, "yard", "gate"), 0.5);
    let at = gate.transform_at(gate.position);
    assert!(
        close(at.translation, pose.translation.as_vec3(), 1e-5),
        "{at:?} {pose:?}"
    );
    assert!(at.rotation.angle_between(pose.rotation.as_quat()) < 1e-5);
}

#[test]
fn opening_a_door_turns_it_to_its_limit_at_its_speed() {
    let mut fixture = spawned(|_| {});
    fixture.app.world_mut().resource_mut::<Changes>().0.clear();
    assert_eq!(fixture.joint("a/leaf").position, 0.0);
    assert!(fixture.joint("a/leaf").is_shut());
    fixture.joint_mut("a/leaf").open();
    assert_eq!(fixture.joint("a/leaf").target, 1.6);

    fixture.frames(30);
    let half = fixture.joint("a/leaf").position;
    assert!(
        (half - 0.75).abs() <= 0.02,
        "after 0.5 s at {HINGE_SPEED} rad/s: {half}"
    );
    fixture.frames(90);
    let joint = fixture.joint("a/leaf").clone();
    assert_eq!(joint.position, 1.6);
    assert!(!joint.is_moving());

    // The leaf's far top corner, through the propagated transforms, stands
    // where the cooked pose of the joint at the limit puts it.
    let panel = fixture.piece("a/leaf_panel", 0);
    let aabb = *fixture.app.world().get::<Aabb>(panel).unwrap();
    let corner = Vec3::from(aabb.center + aabb.half_extents);
    let drawn = fixture
        .app
        .world()
        .get::<GlobalTransform>(panel)
        .unwrap()
        .transform_point(corner);
    let cooked = cooked();
    let pose = cooked.joint_pose(cooked_joint(&cooked, "a", "leaf"), 1.6);
    let expected =
        root_transform().transform_point(pose.transform_point(corner.as_dvec3()).as_vec3());
    assert!(close(drawn, expected, 1e-4), "{drawn} {expected}");
    let by_joint =
        root_transform().transform_point(joint.transform_at(1.6).transform_point(corner));
    assert!(close(drawn, by_joint, 1e-4), "{drawn} {by_joint}");

    let changes = &fixture.app.world().resource::<Changes>().0;
    let leaf = fixture.joint_entity("a/leaf");
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].joint, leaf);
    assert_eq!(changes[0].building, fixture.root);
    assert!(!changes[0].shut);
}

/// Stand the camera at `eye` looking at `target`, both in the building's
/// frame, with a 60 degree, 16:9 perspective.
fn look(app: &mut App, camera: Entity, eye: Vec3, target: Vec3) {
    let root = root_transform();
    let mut entity = app.world_mut().entity_mut(camera);
    *entity.get_mut::<Transform>().unwrap() =
        Transform::from_translation(root.transform_point(eye))
            .looking_at(root.transform_point(target), Vec3::Y);
    entity.get_mut::<Camera>().unwrap().computed.clip_from_view =
        Mat4::perspective_infinite_reverse_rh(std::f32::consts::FRAC_PI_3, 16.0 / 9.0, 0.1);
}

fn shown(app: &App, entity: Entity) -> bool {
    app.world()
        .entity(entity)
        .get::<InheritedVisibility>()
        .unwrap()
        .get()
}

#[test]
fn a_shut_door_closes_its_portal_and_an_open_one_does_not() {
    let mut fixture = spawned(|_| {});
    let camera = fixture
        .app
        .world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY))
        .id();
    // Outside, in front of placement a's door, looking in through it.
    look(
        &mut fixture.app,
        camera,
        Vec3::new(1.5, 1.2, -6.0),
        Vec3::new(1.5, 1.0, 1.5),
    );
    fixture.frames(2);
    let door = fixture.portal("a", "door");
    assert_eq!(fixture.joint("a/leaf").closes, vec![door]);
    assert!(fixture.shut()[door]);
    let inside = [fixture.piece("a/inside", 0), fixture.piece("a/inside", 1)];
    for piece in inside {
        assert!(!shown(&fixture.app, piece), "the room behind a shut door");
    }
    // The wall it stands in is outside and always drawn.
    let frame = fixture.piece("a/frame", 0);
    assert!(shown(&fixture.app, frame));
    // The shut leaf fills the doorway, so it is drawn although its iron is in
    // the room the door has just shut out of view.
    let iron = fixture.piece("a/leaf_iron", 0);
    assert!(
        shown(&fixture.app, iron),
        "a shut door's piece in its room's zone"
    );

    fixture.joint_mut("a/leaf").open();
    fixture.frames(120);
    assert!(!fixture.shut()[door]);
    for piece in inside {
        assert!(shown(&fixture.app, piece), "the room behind an open door");
    }

    fixture.joint_mut("a/leaf").close();
    fixture.frames(120);
    assert!(fixture.shut()[door]);
    for piece in inside {
        assert!(
            !shown(&fixture.app, piece),
            "the room behind a door shut again"
        );
    }
    assert!(
        shown(&fixture.app, iron),
        "a door shut again, in its room's zone"
    );
}

#[test]
fn a_portal_two_leaves_shut_opens_when_either_opens() {
    let mut fixture = spawned(|_| {});
    let doorway = fixture.portal("pair", "double");
    assert_eq!(fixture.joint("pair/left").closes, vec![doorway]);
    assert_eq!(fixture.joint("pair/right").closes, vec![doorway]);
    assert!(fixture.shut()[doorway]);
    // Stand each leaf where it is told, with the driver holding it there.
    let stand = |fixture: &mut Fixture, left: f32, right: f32| {
        for (id, at) in [("pair/left", left), ("pair/right", right)] {
            let mut joint = fixture.joint_mut(id);
            joint.position = at;
            joint.target = at;
        }
        fixture.frames(1);
        fixture.shut()[doorway]
    };
    assert!(!stand(&mut fixture, 1.0, 0.0), "the left leaf open");
    assert!(!stand(&mut fixture, 0.0, -1.0), "the right leaf open");
    assert!(!stand(&mut fixture, 1.0, -1.0), "both open");
    assert!(stand(&mut fixture, 0.0, 0.0), "both shut");
    assert!(
        stand(&mut fixture, 0.01, -0.01),
        "both within the shut angle"
    );
}

#[test]
fn an_undriven_joint_reads_its_position_from_its_transform() {
    let mut fixture = spawned(|_| {});
    let node = fixture.joint_entity("b/leaf");
    let rest = fixture.joint("b/leaf").rest;
    fixture.joint_mut("b/leaf").driven = false;
    // Turned 0.4 rad about the hinge and knocked 0.01 rad off it, as a
    // physics engine's solver leaves a body.
    let knocked = rest
        .mul_transform(Transform::from_rotation(Quat::from_rotation_y(0.4)))
        .mul_transform(Transform::from_rotation(Quat::from_rotation_x(0.01)));
    *fixture.app.world_mut().get_mut::<Transform>(node).unwrap() = knocked;
    fixture.frames(1);
    let position = fixture.joint("b/leaf").position;
    assert!((position - 0.4).abs() < 1e-4, "{position}");
    assert_eq!(
        *fixture.app.world().get::<Transform>(node).unwrap(),
        knocked,
        "the driver wrote the transform of an undriven joint"
    );

    // A slider reads its offset along the slide the same way.
    let gate = fixture.joint_entity("yard/gate");
    let joint = fixture.joint("yard/gate").clone();
    fixture.joint_mut("yard/gate").driven = false;
    let slid = joint.transform_at(1.25);
    *fixture.app.world_mut().get_mut::<Transform>(gate).unwrap() = slid;
    fixture.frames(1);
    let position = fixture.joint("yard/gate").position;
    assert!((position - 1.25).abs() < 1e-4, "{position}");
}

#[test]
fn a_rotor_turns_at_its_speed_and_wraps() {
    let mut fixture = spawned(|_| {});
    let start = fixture.joint("mill/sails").position;
    assert_eq!(fixture.joint("mill/sails").speed, 0.9);
    for _ in 0..600 {
        fixture.frames(1);
        let position = fixture.joint("mill/sails").position;
        assert!(
            (0.0..std::f32::consts::TAU).contains(&position),
            "{position}"
        );
    }
    let position = fixture.joint("mill/sails").position;
    let expected = (start + 9.0).rem_euclid(std::f32::consts::TAU);
    assert!((position - expected).abs() < 0.01, "{position} {expected}");
    assert!(fixture.joint("mill/sails").is_moving());
}

#[test]
fn joint_pieces_are_tagged_held_and_reloaded_like_direct_ones() {
    let overrides = AshlarInstanceOverrides {
        tint: [0.9, 0.8, 1.1],
        wear: 0.2,
        wetness: 0.5,
        seed: 5,
    };
    let mut fixture = spawned(|root| {
        root.insert((overrides, AshlarLevelHold::default()));
    });
    let camera = fixture
        .app
        .world_mut()
        .spawn((Camera3d::default(), Transform::IDENTITY))
        .id();
    let tag =
        |fixture: &Fixture, entity: Entity| fixture.app.world().get::<MeshTag>(entity).unwrap().0;
    fixture.frames(2);
    let [frame, panel, rod] =
        ["a/frame", "a/leaf_panel", "flag/rod"].map(|label| fixture.piece(label, 0));
    let direct = tag(&fixture, frame);
    assert_eq!(tag(&fixture, panel), direct);
    assert_ne!(direct & !0xfff, 0, "the overrides are in the tag");
    for level in [0, 1] {
        let cloth = fixture.piece("flag/cloth", level);
        let cloth = tag(&fixture, cloth);
        assert_eq!(cloth & 0xfff, SWAY_TAG_CODE);
        assert_eq!(cloth & !0xfff, direct & !0xfff);
    }
    // The rod the cloth hangs from does not sway.
    assert_eq!(tag(&fixture, rod), direct);

    // Among the placements, the coarse level is out of play, whether a piece
    // hangs from the root or from a joint; 200 m off, the fine level is. The
    // near eye stands inside the layout because a level in play keeps its
    // late margin, and every coarse origin is then within it of the eye.
    let disabled = |fixture: &mut Fixture, label: &str, level: usize| {
        let piece = fixture.piece(label, level);
        fixture.app.world().entity(piece).contains::<Disabled>()
    };
    let eye = |fixture: &mut Fixture, local: Vec3| {
        let world = root_transform().transform_point(local);
        *fixture
            .app
            .world_mut()
            .get_mut::<Transform>(camera)
            .unwrap() = Transform::from_translation(world);
        fixture.frames(3);
    };
    let near = Vec3::new(0.0, 1.5, -1.5);
    for at in [near, Vec3::new(1.5, 1.5, -200.0), near] {
        eye(&mut fixture, at);
        let far = at.z < -100.0;
        for label in ["a/frame", "a/leaf_panel", "flag/cloth"] {
            assert_eq!(
                disabled(&mut fixture, label, 0),
                far,
                "{label} at level 0, eye {at}"
            );
            assert_eq!(
                disabled(&mut fixture, label, 1),
                !far,
                "{label} at level 1, eye {at}"
            );
        }
    }

    // A reload respawns the joints, and does not leave the old ones behind.
    let count = |fixture: &mut Fixture| {
        let world = fixture.app.world_mut();
        let joints = world
            .query_filtered::<(), (With<AshlarJoint>, Allow<Disabled>)>()
            .iter(world)
            .count();
        let pieces = world
            .query_filtered::<(), (With<AshlarPiece>, Allow<Disabled>)>()
            .iter(world)
            .count();
        (joints, pieces)
    };
    let before = count(&mut fixture);
    let handle = fixture
        .app
        .world()
        .get::<AshlarBuilding>(fixture.root)
        .unwrap()
        .building
        .clone();
    let old_leaf = fixture.joint_entity("a/leaf");
    // A mutable borrow of the asset is what marks it modified, and a
    // modified asset is what respawns the buildings wearing it.
    let _ = fixture
        .app
        .world_mut()
        .resource_mut::<Assets<ashlar_bevy::baked::BakedBuildingAsset>>()
        .get_mut(&handle)
        .unwrap()
        .cooked_mut();
    fixture.frames(5);
    assert!(
        fixture
            .app
            .world()
            .entity(fixture.root)
            .contains::<AshlarSpawned>()
    );
    assert_ne!(
        fixture.joint_entity("a/leaf"),
        old_leaf,
        "the building was not respawned"
    );
    assert!(fixture.app.world().get_entity(old_leaf).is_err());
    assert_eq!(count(&mut fixture), before);
    assert_eq!(before.0, cooked().joints.len());
}

#[test]
fn the_sway_tag_never_meets_a_height() {
    let overrides = AshlarInstanceOverrides {
        seed: 3,
        ..AshlarInstanceOverrides::default()
    };
    for centimetres in -20_000_i32..=50_000 {
        #[allow(clippy::cast_precision_loss, reason = "centimetres within ±50,000")]
        let y = centimetres as f32 / 100.0;
        for with in [None, Some(&overrides)] {
            let code = pack_instance_tag(Some(y), true, with) & 0xfff;
            assert_ne!(
                code, SWAY_TAG_CODE,
                "a height of {y} m packs to the sway code"
            );
            assert_ne!(
                code, 0xfff,
                "a height of {y} m packs to the no-gradient code"
            );
            assert_ne!(code, 0, "a height of {y} m packs to untagged");
        }
    }
}

#[test]
fn the_physics_view_of_a_hinge_is_its_pivot_axis_and_limits() {
    let fixture = spawned(|_| {});
    let cooked = cooked();
    let pose =
        |instance: &str, id: &str| cooked.joint_pose(cooked_joint(&cooked, instance, id), 0.0);

    let hinge = fixture.joint("b/leaf");
    let physics = hinge.physics();
    assert_eq!(physics.kind, AshlarJointPhysicsKind::Revolute);
    assert_eq!(physics.anchor, hinge.rest.translation);
    assert!(close(
        physics.anchor,
        pose("b", "leaf").translation.as_vec3(),
        1e-5
    ));
    assert!(close(physics.axis, hinge.rest.rotation * Vec3::Y, 1e-6));
    assert!(close(
        physics.axis,
        (pose("b", "leaf").rotation * DVec3::Y).as_vec3(),
        1e-5
    ));
    assert_eq!(physics.limits, Some([0.0, 1.6]));
    assert_eq!(physics.motor_speed, None);

    let slider = fixture.joint("yard/gate");
    let physics = slider.physics();
    assert_eq!(physics.kind, AshlarJointPhysicsKind::Prismatic);
    assert!(close(
        physics.axis,
        (pose("yard", "gate").rotation * DVec3::X).as_vec3(),
        1e-5
    ));
    assert_eq!(physics.limits, Some([0.0, 2.0]));

    let rotor = fixture.joint("mill/sails").physics();
    assert_eq!(rotor.kind, AshlarJointPhysicsKind::Motor);
    assert_eq!(rotor.motor_speed, Some(0.9));
    assert_eq!(rotor.limits, None);
    assert!(close(rotor.axis, Vec3::Z, 1e-6));

    let swing = fixture.joint("flag/cloth").physics();
    assert_eq!(swing.kind, AshlarJointPhysicsKind::None);
    assert_eq!(swing.limits, None);
}
