//! Breaking through the game path: a cooked building with two crates that
//! break into hand-made shards, spawned headless. A break swaps the intact
//! pieces for shards in one update and makes no mesh or material.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and volumes copied through the file"
)]
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::OnceLock,
};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, ConvexSolid, CookedBuilding, Element,
    ElementMesh, FaceSource, Fracture, Geometry, Instance, MaterialDefinition, MaterialLibrary,
    Part, Pose, Side, Surface, TriangleMesh, ZoneId,
    fracture::{ElementFracture, Shard},
    glam::{DQuat, DVec3},
};
use ashlar_bevy::{
    anti_tiling::AntiTilingMaterial,
    baked::{AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawned},
    fracture::{AshlarBreak, AshlarBreakables, AshlarBroken, AshlarShard},
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{asset::AssetPlugin, ecs::entity_disabling::Disabled, prelude::*};
use tempfile::TempDir;

/// The crate's edge, metres.
const SIDE: f64 = 0.9;
/// Where the two shards meet, across X.
const CUT: f64 = 0.45;

fn building() -> Building {
    Building::builder("fixture:yard")
        .part(
            Part::builder("fixture:crate")
                .element(
                    Element::new("body", Geometry::cuboid([SIDE; 3]), "crate")
                        .collision(Collision::Bounds)
                        .fracture(Fracture::new(11, 2, "splinters")),
                )
                .build()
                .unwrap(),
        )
        .part(
            Part::builder("fixture:plinth")
                .element(Element::new(
                    "stone",
                    Geometry::cuboid([1.0, 0.3, 1.0]),
                    "stone",
                ))
                .build()
                .unwrap(),
        )
        .material("crate", "test:oak")
        .material("splinters", "test:pale-oak")
        .material("stone", "test:plaster")
        .instance(Instance::new("crate-1", "fixture:crate"))
        .instance(
            Instance::new("crate-2", "fixture:crate")
                .placed(Pose::at([2.0, 0.0, 0.5]).rotated(DQuat::from_rotation_y(0.6))),
        )
        .instance(Instance::new("plinth", "fixture:plinth").placed(Pose::at([0.0, 0.0, 3.0])))
        .build()
        .unwrap()
}

/// A closed box from `min` to `max`, wound outward.
fn cuboid_mesh(min: DVec3, max: DVec3) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let c = |x: f64, y: f64, z: f64| {
        DVec3::new(
            if x > 0.5 { max.x } else { min.x },
            if y > 0.5 { max.y } else { min.y },
            if z > 0.5 { max.z } else { min.z },
        )
    };
    let quads = [
        (
            [c(0., 0., 1.), c(1., 0., 1.), c(1., 1., 1.), c(0., 1., 1.)],
            DVec3::Z,
        ),
        (
            [c(1., 0., 0.), c(0., 0., 0.), c(0., 1., 0.), c(1., 1., 0.)],
            -DVec3::Z,
        ),
        (
            [c(1., 0., 1.), c(1., 0., 0.), c(1., 1., 0.), c(1., 1., 1.)],
            DVec3::X,
        ),
        (
            [c(0., 0., 0.), c(0., 0., 1.), c(0., 1., 1.), c(0., 1., 0.)],
            -DVec3::X,
        ),
        (
            [c(0., 1., 1.), c(1., 1., 1.), c(1., 1., 0.), c(0., 1., 0.)],
            DVec3::Y,
        ),
        (
            [c(0., 0., 0.), c(1., 0., 0.), c(1., 0., 1.), c(0., 0., 1.)],
            -DVec3::Y,
        ),
    ];
    for (corners, normal) in quads {
        for face in [[0, 1, 2], [0, 2, 3]] {
            let points = face.map(|k| corners[k]);
            mesh.push_triangle(
                points,
                [normal; 3],
                points.map(|p| [p.y, p.z]),
                FaceSource::BODY,
            );
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

fn element_mesh(slot: &str, is_cut: bool, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: "body".into(),
        material_slot: slot.into(),
        is_cut,
        side: Side::Exterior,
        zone: ZoneId::Exterior,
        mesh,
    }
}

/// The half of the crate from `x0` to `x1`: its outside in the crate's slot
/// and the face the break exposes in the fracture's.
fn shard(x0: f64, x1: f64) -> Shard {
    let (min, max) = (DVec3::new(x0, 0.0, 0.0), DVec3::new(x1, SIDE, SIDE));
    // The cut face, a thin slab standing on the plane between the halves.
    let cut = cuboid_mesh(
        DVec3::new(CUT - 0.001, 0.0, 0.0),
        DVec3::new(CUT + 0.001, SIDE, SIDE),
    );
    Shard {
        meshes: vec![
            element_mesh("crate", false, cuboid_mesh(min, max)),
            element_mesh("splinters", true, cut),
        ],
        hull: ConvexSolid::from_bounds(min, max),
        centroid: (min + max) * 0.5,
        volume: (x1 - x0) * SIDE * SIDE,
    }
}

/// Two levels, the coarse one every mesh shrunk a little, and two shards for
/// the crate.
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
    .with_fractures(BTreeMap::from([(
        "fixture:crate".to_owned(),
        vec![ElementFracture {
            element: "body".into(),
            shards: vec![shard(0.0, CUT), shard(CUT, SIDE)],
        }],
    )]))
}

fn bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        baked()
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap()
    })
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
            ("test:oak".to_owned(), plain([0.5, 0.35, 0.2])),
            ("test:pale-oak".to_owned(), plain([0.8, 0.65, 0.45])),
            ("test:plaster".to_owned(), plain([0.8, 0.8, 0.75])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn root_transform() -> Transform {
    Transform::from_xyz(-4.0, 0.5, 7.0).with_rotation(Quat::from_rotation_y(-1.1))
}

#[derive(Resource, Default)]
struct Broken(Vec<AshlarBroken>);

fn collect(mut messages: MessageReader<AshlarBroken>, mut broken: ResMut<Broken>) {
    broken.0.extend(messages.read().cloned());
}

struct Fixture {
    app: App,
    root: Entity,
    _files: TempDir,
}

fn spawned() -> Fixture {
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
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .init_resource::<Broken>()
    .add_systems(Update, collect)
    .add_plugins(AshlarPlugin::default());
    let server = app.world().resource::<AssetServer>().clone();
    let root = app
        .world_mut()
        .spawn((
            AshlarBuilding {
                building: server.load("buildings/yard.ashlar"),
                materials: server.load("materials/library.materials.ron"),
            },
            root_transform(),
        ))
        .id();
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
    app.update();
    Fixture {
        app,
        root,
        _files: files,
    }
}

impl Fixture {
    fn labels(&mut self) -> Vec<(String, usize)> {
        let world = self.app.world_mut();
        world
            .query_filtered::<&AshlarPiece, Allow<Disabled>>()
            .iter(world)
            .map(|piece| (piece.label.clone(), piece.level))
            .collect()
    }

    fn shards(&mut self) -> Vec<(Entity, AshlarShard)> {
        let world = self.app.world_mut();
        world
            .query::<(Entity, &AshlarShard)>()
            .iter(world)
            .map(|(entity, shard)| (entity, shard.clone()))
            .collect()
    }

    fn entities(&mut self) -> BTreeSet<Entity> {
        let world = self.app.world_mut();
        world
            .query_filtered::<Entity, Allow<Disabled>>()
            .iter(world)
            .collect()
    }

    fn breakables(&self) -> AshlarBreakables {
        self.app
            .world()
            .get::<AshlarBreakables>(self.root)
            .unwrap()
            .clone()
    }

    fn break_element(&mut self, element: &str) {
        let building = self.root;
        self.app.world_mut().write_message(AshlarBreak {
            building,
            element: element.to_owned(),
        });
        self.app.update();
    }

    fn counts(&self) -> (usize, usize) {
        let world = self.app.world();
        (
            world.resource::<Assets<Mesh>>().len(),
            world.resource::<Assets<AntiTilingMaterial>>().len(),
        )
    }
}

#[test]
fn a_break_swaps_the_intact_pieces_for_shards_and_makes_no_mesh() {
    let mut fixture = spawned();
    let cooked = CookedBuilding::read(bytes()).unwrap();
    let shard_count = cooked
        .fracture_of("fixture:crate", "body")
        .unwrap()
        .shards
        .len();
    assert_eq!(shard_count, 2);
    let of = |labels: &[(String, usize)], label: &str| {
        let mut levels: Vec<usize> = labels
            .iter()
            .filter(|(at, _)| at == label)
            .map(|(_, level)| *level)
            .collect();
        levels.sort_unstable();
        levels
    };
    let before = fixture.labels();
    assert_eq!(of(&before, "crate-1/body"), [0, 1]);
    assert_eq!(of(&before, "crate-2/body"), [0, 1]);
    assert_eq!(
        fixture.breakables().intact,
        BTreeSet::from(["crate-1/body".to_owned(), "crate-2/body".to_owned()])
    );
    assert!(fixture.shards().is_empty());
    let counts = fixture.counts();
    fixture.app.world_mut().resource_mut::<Broken>().0.clear();

    fixture.break_element("crate-1/body");
    // The message the break sends is read the frame after.
    let after = fixture.labels();
    assert!(of(&after, "crate-1/body").is_empty(), "{after:?}");
    assert_eq!(of(&after, "crate-2/body"), [0, 1]);
    let shards = fixture.shards();
    assert_eq!(shards.len(), shard_count);
    for (entity, shard) in &shards {
        assert_eq!(shard.element, "crate-1/body");
        assert_eq!(
            fixture
                .app
                .world()
                .get::<ChildOf>(*entity)
                .unwrap()
                .parent(),
            fixture.root
        );
        // Each shard's batches, the crate's oak and the break's paler face.
        let children = fixture.app.world().get::<Children>(*entity).unwrap();
        assert_eq!(children.len(), 2);
        for &child in children {
            let piece = fixture.app.world().get::<AshlarPiece>(child).unwrap();
            assert_eq!(piece.label, format!("crate-1/body#{}", shard.index));
            assert_eq!(piece.level, 0);
        }
    }
    assert_eq!(
        fixture.counts(),
        counts,
        "a break made a mesh or a material"
    );
    let breakables = fixture.breakables();
    assert_eq!(
        breakables.intact,
        BTreeSet::from(["crate-2/body".to_owned()])
    );
    assert_eq!(
        breakables.broken,
        BTreeSet::from(["crate-1/body".to_owned()])
    );

    fixture.app.update();
    let broken = &fixture.app.world().resource::<Broken>().0;
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].building, fixture.root);
    assert_eq!(broken[0].element, "crate-1/body");
    let named: BTreeSet<Entity> = broken[0].shards.iter().copied().collect();
    let spawned: BTreeSet<Entity> = shards.iter().map(|(entity, _)| *entity).collect();
    assert_eq!(named, spawned);
    assert_eq!(broken[0].shards.len(), shard_count);

    // Again: nothing changes, and nothing is said.
    let entities = fixture.entities();
    fixture.break_element("crate-1/body");
    fixture.app.update();
    assert_eq!(fixture.entities(), entities);
    assert_eq!(fixture.app.world().resource::<Broken>().0.len(), 1);
    assert_eq!(fixture.breakables().broken.len(), 1);
}

#[test]
fn a_shard_stands_where_its_piece_of_the_crate_stood() {
    let mut fixture = spawned();
    fixture.break_element("crate-2/body");
    fixture.app.update();
    let pose = Pose::at([2.0, 0.0, 0.5]).rotated(DQuat::from_rotation_y(0.6));
    let to_part = |world: Vec3| {
        let local = root_transform()
            .compute_affine()
            .inverse()
            .transform_point3(world);
        pose.inverse().transform_point(local.as_dvec3())
    };
    let shards = fixture.shards();
    assert_eq!(shards.len(), 2);
    for (entity, shard) in shards {
        let global = *fixture.app.world().get::<GlobalTransform>(entity).unwrap();
        let x0 = if shard.index == 0 { 0.0 } else { CUT };
        let centroid = DVec3::new(x0 + CUT * 0.5, SIDE * 0.5, SIDE * 0.5);
        let expected = root_transform().transform_point(pose.transform_point(centroid).as_vec3());
        assert!(
            global.translation().distance(expected) < 1e-3,
            "shard {}: {} where {expected}",
            shard.index,
            global.translation()
        );
        assert!((f64::from(shard.volume) - CUT * SIDE * SIDE).abs() < 1e-6);
        assert_eq!(shard.hull.len(), 8);
        for point in shard.hull.iter() {
            let part = to_part(global.transform_point(*point));
            assert!(
                part.cmpge(DVec3::splat(-1e-3)).all()
                    && part.cmple(DVec3::splat(SIDE + 1e-3)).all(),
                "shard {}: hull point {point} is at {part} in the crate's frame",
                shard.index
            );
        }
        // About the centroid: the points straddle the shard's origin.
        let mean = shard.hull.iter().copied().sum::<Vec3>() / 8.0;
        assert!(mean.length() < 1e-4, "{mean}");
    }
}

#[test]
fn breaking_an_unknown_element_changes_nothing() {
    let mut fixture = spawned();
    let entities = fixture.entities();
    let breakables = fixture.breakables();
    for element in ["crate-9/body", "plinth/stone", "crate-1"] {
        fixture.break_element(element);
        fixture.app.update();
        assert_eq!(fixture.entities(), entities, "breaking {element}");
    }
    assert!(fixture.shards().is_empty());
    assert!(fixture.app.world().resource::<Broken>().0.is_empty());
    let after = fixture.breakables();
    assert_eq!(after.intact, breakables.intact);
    assert!(after.broken.is_empty());
}
