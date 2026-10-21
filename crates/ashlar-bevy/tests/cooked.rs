//! The cooked building (version 2) through the game path: the same building
//! written both ways spawns the same pieces, bands, proxies and spaces, and a
//! cooked mesh is the full mesh quantised, with the tangents the renderer used
//! to compute at spawn.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, Element, Geometry, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Room, Surface,
};
use ashlar_bevy::baked::{
    AshlarBuilding, AshlarCollider, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpaces,
    AshlarSpawned, BakedBuildingAsset,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    asset::AssetPlugin, camera::primitives::Aabb, camera::visibility::VisibilityRange, prelude::*,
};
use tempfile::TempDir;

/// A bay: a wall with a doorway marked as a portal and a bounds proxy, and a
/// small standalone light that the coarse level leaves out.
fn bay() -> Part {
    Part::builder("test:bay")
        .element(
            Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.0, 2.1, 0.5])
                        .placed(Pose::at([1.5, -0.05, -0.1]))
                        .portal("door"),
                ),
                "wall",
            )
            .cut_material("reveal")
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "lamp",
                Geometry::cuboid([0.3, 0.1, 0.1]).placed(Pose::at([1.85, 2.4, -0.1])),
                "light",
            )
            .standalone(),
        )
        .build()
        .unwrap()
}

fn building() -> Building {
    Building::builder("test:row")
        .part(bay())
        .material("wall", "test:plaster")
        .material("reveal", "test:steel")
        .material("light", "test:light")
        .instance(Instance::new("a", "test:bay"))
        .instance(Instance::new("b", "test:bay").placed(Pose::at([4.0, 0.0, 0.0])))
        .room(
            Room::new("inside", [8.0, 3.0, 3.0])
                .placed(Pose::at([0.0, 0.0, 0.3]))
                .portal("door"),
        )
        .build()
        .unwrap()
}

/// Two levels: the building as meshed until 50 m, then the same without its
/// lamps to any distance.
fn baked() -> BakedBuilding {
    let meshed = mesh_building(&building(), &ManifoldMesher::default()).unwrap();
    let coarse = meshed
        .parts
        .iter()
        .map(|(id, elements)| {
            let kept = elements
                .iter()
                .filter(|element| element.id != "lamp")
                .cloned()
                .collect();
            (id.clone(), kept)
        })
        .collect();
    BakedBuilding::new(
        meshed.building.clone(),
        vec![
            BakedLevel {
                until: Some(50.0),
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
            ("test:steel".to_owned(), plain([0.5, 0.5, 0.5])),
            ("test:light".to_owned(), plain([1.0, 1.0, 0.9])),
        ]),
    }
}

fn write(root: &Path, key: &str, bytes: &[u8]) {
    let path = root.join(key);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn app(root: &Path) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default());
    app
}

fn spawn(app: &mut App, building: &str, library: &str) -> Entity {
    let server = app.world().resource::<AssetServer>().clone();
    app.world_mut()
        .spawn(AshlarBuilding {
            building: server.load(building.to_owned()),
            materials: server.load(library.to_owned()),
        })
        .id()
}

/// Run frames until every root is spawned or failed.
fn settle(app: &mut App, roots: &[Entity]) {
    for _ in 0..3000 {
        app.update();
        if roots.iter().all(|root| {
            let entity = app.world().entity(*root);
            entity.contains::<AshlarSpawned>() || entity.contains::<AshlarFailed>()
        }) {
            return;
        }
    }
    panic!("the buildings never finished spawning");
}

/// What the renderer computed at spawn before the cooked file: Bevy's own
/// generator over a mesh built from the same arrays.
fn bevy_tangents(input: &ashlar::TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    let mut mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, input.positions.to_vec())
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, input.normals.to_vec())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, input.uvs.to_vec())
    .with_inserted_indices(bevy::mesh::Indices::U32(input.indices.to_vec()));
    mesh.generate_tangents().map_err(|e| e.to_string())?;
    match mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
        Some(bevy::mesh::VertexAttributeValues::Float32x4(tangents)) => Ok(tangents.clone()),
        other => Err(format!("no tangents: {other:?}")),
    }
}

fn fixture(cooked: bool) -> TempDir {
    let root = TempDir::new().unwrap();
    let baked = baked();
    let bytes = if cooked {
        baked.write_cooked(&bevy_tangents).unwrap()
    } else {
        baked.write().unwrap()
    };
    write(root.path(), "buildings/row.ashlar", &bytes);
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    root
}

/// What a spawned building is, without its meshes: each piece's label, level,
/// transform, band and material, then its proxies and spaces.
type Seen = (
    Vec<(String, usize, [f32; 3], [f32; 4], Option<(f32, f32)>)>,
    Vec<(String, String, Vec<[f32; 3]>)>,
    usize,
    usize,
    Vec<String>,
);

fn spawned(cooked: bool) -> (App, Entity, Seen) {
    let root = fixture(cooked);
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(
        !app.world().entity(one).contains::<AshlarFailed>(),
        "{:?}",
        app.world().entity(one).get::<AshlarFailed>()
    );
    let world = app.world_mut();
    let mut pieces: Vec<_> = world
        .query::<(
            &AshlarPiece,
            &Transform,
            &VisibilityRange,
            &MeshMaterial3d<StandardMaterial>,
        )>()
        .iter(world)
        .map(|(piece, transform, range, _)| {
            (
                piece.label.clone(),
                piece.level,
                transform.translation.to_array(),
                transform.rotation.to_array(),
                Some((range.start_margin.end, range.end_margin.start)),
            )
        })
        .collect();
    pieces.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut proxies: Vec<_> = world
        .query::<&AshlarCollider>()
        .iter(world)
        .map(|c| {
            (
                c.instance.clone(),
                c.element.clone(),
                c.vertices.iter().map(Vec3::to_array).collect(),
            )
        })
        .collect();
    proxies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let spaces = world.get::<AshlarSpaces>(one).unwrap();
    let rooms = spaces.rooms.len();
    let portals = spaces.portals.len();
    let ids = spaces.rooms.iter().map(|r| r.id.clone()).collect();
    let seen = (pieces, proxies, rooms, portals, ids);
    // Keep the temp directory alive until the app is done by leaking it into
    // the app's lifetime: the files are read already, so drop it here.
    drop(root);
    (app, one, seen)
}

#[test]
fn a_cooked_building_spawns_what_the_full_one_does() {
    let (_, _, full) = spawned(false);
    let (_, _, cooked) = spawned(true);
    assert_eq!(full.0.len(), cooked.0.len(), "the same number of pieces");
    assert_eq!(full.0, cooked.0, "the same labels, levels, poses and bands");
    assert_eq!(full.1, cooked.1, "the same collision proxies");
    assert_eq!((full.2, full.3, full.4), (cooked.2, cooked.3, cooked.4));
    assert!(
        !cooked.1.is_empty() && cooked.3 > 0,
        "there is something to compare"
    );
}

#[test]
fn a_cooked_piece_carries_its_box_and_its_mesh_is_the_full_one_quantised() {
    let (mut full_app, _, _) = spawned(false);
    let (mut cooked_app, _, _) = spawned(true);
    let collect = |app: &mut App| {
        let world = app.world_mut();
        let mut out: Vec<(String, usize, Handle<Mesh>, Option<Aabb>)> = world
            .query::<(&AshlarPiece, &Mesh3d, Option<&Aabb>)>()
            .iter(world)
            .map(|(p, m, a)| (p.label.clone(), p.level, m.0.clone(), a.copied()))
            .collect();
        out.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        out
    };
    let full = collect(&mut full_app);
    let cooked = collect(&mut cooked_app);
    assert_eq!(full.len(), cooked.len());
    for ((label, _, full_mesh, full_box), (_, _, cooked_mesh, cooked_box)) in
        full.iter().zip(&cooked)
    {
        let full_mesh = full_app
            .world()
            .resource::<Assets<Mesh>>()
            .get(full_mesh)
            .unwrap();
        let cooked_mesh = cooked_app
            .world()
            .resource::<Assets<Mesh>>()
            .get(cooked_mesh)
            .unwrap();
        assert!(full_box.is_none(), "the full path leaves the box to Bevy");
        let cooked_box = cooked_box.expect("a cooked piece carries its box");
        let positions = |m: &Mesh| {
            m.attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap()
                .to_vec()
        };
        let normals = |m: &Mesh| {
            m.attribute(Mesh::ATTRIBUTE_NORMAL)
                .unwrap()
                .as_float3()
                .unwrap()
                .to_vec()
        };
        let uvs = |m: &Mesh| match m.attribute(Mesh::ATTRIBUTE_UV_0).unwrap() {
            bevy::mesh::VertexAttributeValues::Float32x2(v) => v.clone(),
            other => panic!("{other:?}"),
        };
        let tangents = |m: &Mesh| match m.attribute(Mesh::ATTRIBUTE_TANGENT).unwrap() {
            bevy::mesh::VertexAttributeValues::Float32x4(v) => v.clone(),
            other => panic!("{other:?}"),
        };
        let (fp, fn_, fu, ft) = (
            positions(full_mesh),
            normals(full_mesh),
            uvs(full_mesh),
            tangents(full_mesh),
        );
        let (cp, cn, cu, ct) = (
            positions(cooked_mesh),
            normals(cooked_mesh),
            uvs(cooked_mesh),
            tangents(cooked_mesh),
        );
        assert_eq!(
            full_mesh.indices().unwrap().len(),
            cooked_mesh.indices().unwrap().len(),
            "{label}: the same triangles"
        );
        // The box is the cooked positions'.
        for p in &cp {
            let p = Vec3::from(*p);
            assert!(
                p.cmpge(Vec3::from(cooked_box.min())).all()
                    && p.cmple(Vec3::from(cooked_box.max())).all()
            );
        }
        // Every cooked vertex is a full vertex, quantised, with its tangent.
        let extent = (Vec3::from_array(cp.iter().fold([f32::MIN; 3], |a, p| {
            [a[0].max(p[0]), a[1].max(p[1]), a[2].max(p[2])]
        })) - Vec3::from_array(cp.iter().fold([f32::MAX; 3], |a, p| {
            [a[0].min(p[0]), a[1].min(p[1]), a[2].min(p[2])]
        })))
        .max_element();
        let quantum = (extent / 65535.0).max(1e-6) * 2.0 + 1e-5;
        for i in 0..cp.len() {
            let found = (0..fp.len()).find(|&j| {
                Vec3::from(fp[j]).distance(Vec3::from(cp[i])) <= quantum
                    && Vec2::from(fu[j]).distance(Vec2::from(cu[i])) <= quantum.max(1e-3)
                    && Vec3::from(fn_[j]).dot(Vec3::from(cn[i])) > 0.9999
            });
            let j =
                found.unwrap_or_else(|| panic!("{label}: cooked vertex {i} has no full vertex"));
            let (a, b) = (
                Vec3::new(ft[j][0], ft[j][1], ft[j][2]),
                Vec3::new(ct[i][0], ct[i][1], ct[i][2]),
            );
            let degrees = a.dot(b).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(degrees < 1.0, "{label}: tangent {a:?} against {b:?}");
            assert_eq!(ft[j][3], ct[i][3], "{label}: handedness");
        }
    }
}

#[test]
fn a_cooked_building_is_dressed_and_checked_like_a_full_one() {
    // A library that lacks a material the building wears is refused by name.
    let root = fixture(true);
    let mut poor = library();
    poor.materials.remove("test:steel");
    write(
        root.path(),
        "materials/poor.materials.ron",
        ron::to_string(&poor).unwrap().as_bytes(),
    );
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/row.ashlar",
        "materials/poor.materials.ron",
    );
    settle(&mut app, &[one]);
    let failed = app
        .world()
        .entity(one)
        .get::<AshlarFailed>()
        .expect("refused");
    assert!(failed.0.contains("test:steel"), "{}", failed.0);
}

#[test]
fn both_kinds_load_as_one_asset_type() {
    let (full_app, full_root, _) = spawned(false);
    let (cooked_app, cooked_root, _) = spawned(true);
    let kind = |app: &App, root: Entity| {
        let handle = &app.world().get::<AshlarBuilding>(root).unwrap().building;
        let asset = app
            .world()
            .resource::<Assets<BakedBuildingAsset>>()
            .get(handle)
            .unwrap();
        (
            asset.full().is_some(),
            asset.cooked().is_some(),
            asset.mesh_handles().len(),
        )
    };
    assert_eq!(kind(&full_app, full_root), (true, false, 0));
    let (is_full, is_cooked, meshes) = kind(&cooked_app, cooked_root);
    assert!(!is_full && is_cooked && meshes > 0);
    let _ = AshlarSpawned;
}

/// The content step's generator is Bevy's: the same bytes of tangent for every
/// mesh of the building, which is what lets a baked tangent stand for the one
/// the renderer used to compute at spawn.
#[test]
fn the_content_steps_tangents_are_bevys() {
    let full = baked();
    let meshes = full
        .levels
        .iter()
        .flat_map(|level| level.parts.values().flatten().map(|e| &e.mesh));
    let mut count = 0;
    for mesh in meshes.filter(|mesh| !mesh.positions.is_empty()) {
        let positions: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|p| p.as_vec3().to_array())
            .collect();
        let normals: Vec<[f32; 3]> = mesh
            .normals
            .iter()
            .map(|n| n.as_vec3().to_array())
            .collect();
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the renderer's own narrowing"
        )]
        let uvs: Vec<[f32; 2]> = mesh
            .uvs
            .iter()
            .map(|uv| [uv[0] as f32, uv[1] as f32])
            .collect();
        let input = ashlar::TangentInput {
            indices: &mesh.indices,
            positions: &positions,
            normals: &normals,
            uvs: &uvs,
        };
        assert_eq!(
            ashlar_content::mikktspace_tangents(&input).unwrap(),
            bevy_tangents(&input).unwrap()
        );
        count += 1;
    }
    assert!(count > 2, "there are meshes to compare");
}
