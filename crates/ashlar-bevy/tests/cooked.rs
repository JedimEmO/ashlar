//! The cooked building (version 2) through the game path: a cooked mesh is the
//! source mesh quantised, carries its render-world `Aabb` and the tangents the
//! renderer used to compute at spawn, and refuses a library missing any bound
//! material.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and bands the plugin computes from the same literals"
)]
use std::{collections::BTreeMap, path::Path};

use ashlar::{
    BakedBuilding, BakedLevel, Building, Collision, Element, Geometry, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Room, Surface, TerrainSplat, TriangleMesh,
    VertexData,
    prop::{Prop, PropLevel, PropPiece},
};
use ashlar_bevy::{
    ATTRIBUTE_ASHLAR_FRAME, ATTRIBUTE_ASHLAR_SPLAT, ATTRIBUTE_ASHLAR_SURFACE,
    baked::{
        AshlarBuilding, AshlarColliders, AshlarFailed, AshlarPiece, AshlarPlugin,
        AshlarShadowCaster, AshlarSpaces, AshlarSpawned, BakedBuildingAsset,
    },
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{
    asset::AssetPlugin,
    camera::primitives::Aabb,
    camera::visibility::{RenderLayers, VisibilityRange},
    light::NotShadowCaster,
    prelude::*,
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
    app_with(root, AshlarPlugin::default())
}

fn app_with(root: &Path, plugin: AshlarPlugin) -> App {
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
    .add_plugins(plugin);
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

fn fixture() -> TempDir {
    let root = TempDir::new().unwrap();
    let bytes = baked().write_cooked(&bevy_tangents).unwrap();
    write(root.path(), "buildings/row.ashlar", &bytes);
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    root
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "compares every vertex stream and bound of a cooked building against the source"
)]
fn a_cooked_piece_carries_its_box_and_its_mesh_is_the_source_one_quantised() {
    let source = baked();
    let level_zero = source.level(0).unwrap();
    let mut references: Vec<(String, usize, Mesh)> = level_zero
        .pieces()
        .filter(|piece| !piece.mesh.positions.is_empty())
        .map(|piece| {
            let uploaded = ashlar_bevy::mesh(piece.mesh).unwrap();
            let count = uploaded.indices().unwrap().len();
            (piece.label(), count, uploaded)
        })
        .collect();
    references.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));

    let root = fixture();
    let mut cooked_app = app(root.path());
    let one = spawn(
        &mut cooked_app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut cooked_app, &[one]);
    assert!(!cooked_app.world().entity(one).contains::<AshlarFailed>());

    let world = cooked_app.world_mut();
    let mut cooked: Vec<(String, usize, Handle<Mesh>, Option<Aabb>)> = world
        .query::<(&AshlarPiece, &Mesh3d, Option<&Aabb>, &VisibilityRange)>()
        .iter(world)
        .map(|(p, m, a, _)| (p.label.clone(), p.level, m.0.clone(), a.copied()))
        .collect();
    assert_eq!(cooked.len(), references.len());

    let colliders = world.get::<AshlarColliders>(one).unwrap();
    assert_eq!(colliders.parts.len(), 2);
    let spaces = world.get::<AshlarSpaces>(one).unwrap();
    assert_eq!(spaces.rooms.len(), 1);
    assert_eq!(spaces.portals.len(), 2);

    let asset_handle = &world.get::<AshlarBuilding>(one).unwrap().building;
    let asset = world
        .resource::<Assets<BakedBuildingAsset>>()
        .get(asset_handle)
        .unwrap();
    assert!(!asset.mesh_handles().is_empty());
    assert_eq!(asset.mesh_handles().len(), asset.mesh_bounds().len());

    let oct_decode = |e: [i16; 2]| -> [f32; 3] {
        let mut x = (f32::from(e[0]) / 32767.0).clamp(-1.0, 1.0);
        let mut y = (f32::from(e[1]) / 32767.0).clamp(-1.0, 1.0);
        let z = 1.0 - x.abs() - y.abs();
        if z < 0.0 {
            let (ox, oy) = (x, y);
            x = (1.0 - oy.abs()) * if ox >= 0.0 { 1.0 } else { -1.0 };
            y = (1.0 - ox.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
        }
        Vec3::new(x, y, z).normalize_or_zero().to_array()
    };

    let meshes = world.resource::<Assets<Mesh>>();
    cooked.sort_by(|a, b| {
        let len_a = meshes.get(&a.2).unwrap().indices().unwrap().len();
        let len_b = meshes.get(&b.2).unwrap().indices().unwrap().len();
        (&a.0, len_a).cmp(&(&b.0, len_b))
    });
    for ((label, _, full_mesh), (_, _, cooked_handle, cooked_box)) in references.iter().zip(&cooked)
    {
        let cooked_mesh = meshes.get(cooked_handle).unwrap();
        assert_eq!(cooked_mesh.get_vertex_size(), 32, "{label}: 32B stride");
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
        let frames = match cooked_mesh.attribute(ATTRIBUTE_ASHLAR_FRAME).unwrap() {
            bevy::mesh::VertexAttributeValues::Snorm16x4(v) => v.clone(),
            other => panic!("{other:?}"),
        };
        let surfaces = match cooked_mesh.attribute(ATTRIBUTE_ASHLAR_SURFACE).unwrap() {
            bevy::mesh::VertexAttributeValues::Unorm8x4(v) => v.clone(),
            other => panic!("{other:?}"),
        };
        let (fp, fn_, fu, ft) = (
            positions(full_mesh),
            normals(full_mesh),
            uvs(full_mesh),
            tangents(full_mesh),
        );
        let cp = positions(cooked_mesh);
        let cu = uvs(cooked_mesh);
        let cn: Vec<[f32; 3]> = frames.iter().map(|f| oct_decode([f[0], f[1]])).collect();
        let ct: Vec<[f32; 4]> = frames
            .iter()
            .zip(&surfaces)
            .map(|(f, s)| {
                let t = oct_decode([f[2], f[3]]);
                let sign = if (s[3] & 2) != 0 { -1.0 } else { 1.0 };
                [t[0], t[1], t[2], sign]
            })
            .collect();
        assert_eq!(
            full_mesh.indices().unwrap().len(),
            cooked_mesh.indices().unwrap().len(),
            "{label}: the same triangles"
        );
        for p in &cp {
            let p = Vec3::from(*p);
            assert!(
                p.cmpge(Vec3::from(cooked_box.min())).all()
                    && p.cmple(Vec3::from(cooked_box.max())).all()
            );
        }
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
fn a_cooked_building_refuses_a_library_missing_any_bound_material() {
    let root = fixture();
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
fn version_one_baked_building_bytes_are_rejected_at_runtime() {
    let root = TempDir::new().unwrap();
    write(
        root.path(),
        "buildings/legacy.ashlar",
        &baked().write().unwrap(),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = app(root.path());
    let legacy = spawn(
        &mut app,
        "buildings/legacy.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[legacy]);
    assert!(app.world().entity(legacy).contains::<AshlarFailed>());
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

fn splatted_meadow_prop() -> Prop {
    use ashlar::glam::DVec3;

    let mut top = TriangleMesh {
        positions: vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 2.0),
            DVec3::new(2.0, 0.0, 2.0),
            DVec3::new(4.0, 0.0, 2.0),
        ],
        normals: vec![DVec3::Y; 6],
        uvs: vec![
            [0.0, 0.0],
            [2.0, 0.0],
            [4.0, 0.0],
            [0.0, 2.0],
            [2.0, 2.0],
            [4.0, 2.0],
        ],
        indices: vec![0, 3, 4, 0, 4, 1, 1, 4, 5, 1, 5, 2],
        sources: vec![ashlar::FaceSource::BODY; 4],
        ..TriangleMesh::default()
    };
    let expected_splats = [
        [255_u8, 0, 0, 0],
        [128, 0, 0, 127],
        [0, 0, 0, 255],
        [200, 30, 25, 0],
        [90, 20, 15, 130],
        [0, 15, 10, 230],
    ];
    top.attributes.insert(
        "ashlar:splat".to_owned(),
        VertexData::U32(
            expected_splats
                .iter()
                .copied()
                .map(u32::from_le_bytes)
                .collect(),
        ),
    );
    top.attributes
        .insert("ashlar:ao_sky".to_owned(), VertexData::F32(vec![0.9; 6]));
    top.attributes
        .insert("ashlar:curvature".to_owned(), VertexData::F32(vec![0.5; 6]));

    let skirt = TriangleMesh {
        positions: vec![
            DVec3::new(0.0, -1.0, 0.0),
            DVec3::new(4.0, -1.0, 0.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 0.0),
        ],
        normals: vec![DVec3::NEG_Z; 4],
        uvs: vec![[0.0, -1.0], [4.0, -1.0], [4.0, 0.0], [0.0, 0.0]],
        indices: vec![0, 1, 2, 0, 2, 3],
        sources: vec![ashlar::FaceSource::BODY; 2],
        ..TriangleMesh::default()
    };

    Prop::new(
        "test:meadow",
        vec![PropLevel {
            pieces: vec![
                PropPiece {
                    mesh: top,
                    material: "test:valley-terrain".into(),
                },
                PropPiece {
                    mesh: skirt,
                    material: "test:steel".into(),
                },
            ],
            ..PropLevel::default()
        }],
        Vec::new(),
    )
}

fn splatted_library() -> MaterialLibrary {
    let mut lib = library();
    lib.materials
        .insert("test:grass".to_owned(), plain([0.18, 0.42, 0.14]));
    lib.materials
        .insert("test:cobble".to_owned(), plain([0.42, 0.40, 0.36]));
    lib.materials.insert(
        "test:valley-terrain".to_owned(),
        MaterialDefinition {
            base_color: [1.0, 1.0, 1.0],
            surface: Surface::Plain,
            terrain_splat: Some(TerrainSplat {
                layers: [
                    "test:grass".to_owned(),
                    "test:steel".to_owned(),
                    "test:plaster".to_owned(),
                    "test:cobble".to_owned(),
                ],
                height_sharpness: 0.8,
                triplanar_rock: true,
            }),
            ..MaterialDefinition::default()
        },
    );
    lib
}

#[test]
fn a_cooked_splatted_terrain_prop_carries_its_weights_and_leaves_building_stride_at_32_bytes() {
    let prop = splatted_meadow_prop();

    let root = TempDir::new().unwrap();
    write(
        root.path(),
        "buildings/row.ashlar",
        &baked().write_cooked(&bevy_tangents).unwrap(),
    );
    write(
        root.path(),
        "props/meadow.ashlar",
        &prop.write_cooked(&bevy_tangents).unwrap(),
    );
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&splatted_library()).unwrap().as_bytes(),
    );

    let mut cooked_app = app(root.path());
    let row = spawn(
        &mut cooked_app,
        "buildings/row.ashlar",
        "materials/library.materials.ron",
    );
    let meadow = spawn(
        &mut cooked_app,
        "props/meadow.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut cooked_app, &[row, meadow]);
    // Run one extra update so `assemble_pending_splat_arrays` finalises the array stack.
    cooked_app.update();

    assert!(!cooked_app.world().entity(row).contains::<AshlarFailed>());
    assert!(!cooked_app.world().entity(meadow).contains::<AshlarFailed>());

    let world = cooked_app.world_mut();
    let pieces: Vec<(String, Handle<Mesh>)> = world
        .query::<(&AshlarPiece, &Mesh3d)>()
        .iter(world)
        .map(|(p, m)| (p.label.clone(), m.0.clone()))
        .collect();
    let meshes = world.resource::<Assets<Mesh>>();
    let mut saw_splat_piece = false;
    let mut non_splat_pieces = 0_usize;
    for (label, handle) in &pieces {
        let mesh = meshes.get(handle).unwrap();
        if mesh.count_vertices() == 6 {
            saw_splat_piece = true;
            assert_eq!(mesh.get_vertex_size(), 36, "{label}: 36B splat stride");
            let splats = match mesh.attribute(ATTRIBUTE_ASHLAR_SPLAT).unwrap() {
                bevy::mesh::VertexAttributeValues::Unorm8x4(v) => v,
                other => panic!("unexpected splat format: {other:?}"),
            };
            assert_eq!(splats.len(), 6);
            for w in splats {
                let sum = u16::from(w[0]) + u16::from(w[1]) + u16::from(w[2]) + u16::from(w[3]);
                assert_eq!(sum, 255, "splat weights stay normalised: {w:?}");
            }
        } else {
            non_splat_pieces += 1;
            assert_eq!(
                mesh.get_vertex_size(),
                32,
                "{label}: non-splat piece stays 32B"
            );
            assert!(mesh.attribute(ATTRIBUTE_ASHLAR_SPLAT).is_none());
        }
    }
    assert!(saw_splat_piece, "cooked terrain top piece was spawned");
    assert!(non_splat_pieces >= 3, "skirt + building pieces stayed 32B");

    let anti_tiled = world.resource::<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>();
    let splat_mats: Vec<_> = anti_tiled
        .iter()
        .filter(|(_, m)| m.extension.splat_base_color.is_some())
        .collect();
    assert_eq!(splat_mats.len(), 1);
    for (_, mat) in anti_tiled.iter() {
        assert!(mat.extension.pending_splat.is_none());
    }
    let (_, splat_mat) = splat_mats[0];
    assert!(splat_mat.extension.splat_normal.is_some());
    assert!(splat_mat.extension.splat_orm.is_some());
    assert!(splat_mat.extension.splat_height.is_some());
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "cooks a two-chunk world end-to-end and steps WorldStreamOrigin across load, hysteresis, and unload bands"
)]
fn a_cooked_multi_chunk_world_streams_chunks_in_and_out_with_hysteresis() {
    use ashlar_bevy::world::{
        AshlarLoadedChunks, AshlarWorld, AshlarWorldChunk, WorldManifestAsset, WorldStreamOrigin,
    };
    use ashlar_organic::RockSpec;
    use ashlar_world::{
        BiomeScatterRule, StructurePad, WorldBiome, WorldPropArchetype, WorldSpec, WorldStructure,
        WorldTerrainConfig, generate_world,
    };

    let root = TempDir::new().unwrap();
    let content = ashlar_content::Content::new(root.path());

    // Build a 2x2 stitched world (`chunk_size = 60 m`, squares x and z in -30..30 and 30..90)
    // with load = 20 m and unload = 25 m, measured to the nearest point of a chunk's square,
    // so moving WorldStreamOrigin exercises streaming + hysteresis.
    let mut rock_spec = RockSpec::boulder("test:boulder", 5);
    rock_spec.material = "test:steel".into();

    let world_spec = WorldSpec::new("test:kingdom", 1234, 60.0, WorldBiome::Alpine)
        .with_rect_chunks(0..=1, 0..=1)
        .with_stream_distances(20.0, 25.0)
        .with_terrain_config(WorldTerrainConfig {
            grid_resolution: [17, 17],
            splat_material: Some("test:plaster".into()),
            ..WorldTerrainConfig::default()
        })
        .with_structure(
            WorldStructure::new("keep-0-0", "row", [4.0, -4.0], 0.0)
                .with_pad(StructurePad::auto([5.0, 3.0], 3.0)),
        )
        .with_archetype(WorldPropArchetype::rock("boulder", rock_spec))
        .with_scatter(BiomeScatterRule::new(
            "boulders",
            vec!["boulder".into()],
            16.0,
            4,
        ));

    let mut generated = generate_world(&world_spec).unwrap();
    // Bind outer cliff skirts to a material in `library()` so featureless runtime needs no graphs.
    for terrain_prop in generated.terrain_chunks.values_mut() {
        for lvl in &mut terrain_prop.levels {
            for piece in &mut lvl.pieces {
                if piece.material != "test:plaster" {
                    piece.material = "test:steel".into();
                }
            }
        }
    }

    let mut structures = BTreeMap::new();
    structures.insert("row".to_owned(), building());
    let written = content
        .write_world("worlds/kingdom", &generated, &structures, &[])
        .unwrap();
    assert_eq!(written.chunks_written, 4);
    assert_eq!(written.props_written, 1);
    assert_eq!(written.structures_written, 1);

    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );

    let mut world_app = app(root.path());
    let server = world_app.world().resource::<AssetServer>();
    let manifest_handle: Handle<WorldManifestAsset> = server.load(&written.manifest_path);
    let materials_handle = server.load("materials/library.materials.ron");

    let origin = world_app
        .world_mut()
        .spawn((WorldStreamOrigin, Transform::from_xyz(0.0, 5.0, 0.0)))
        .id();
    let world_entity = world_app
        .world_mut()
        .spawn((
            AshlarWorld::new(manifest_handle.clone(), materials_handle),
            Transform::IDENTITY,
        ))
        .id();

    // Wait for WorldManifestAsset + streamed [0, 0] children to settle.
    for _ in 0..300 {
        world_app.update();
        let w = world_app.world();
        let manifest_ready = w
            .resource::<Assets<WorldManifestAsset>>()
            .get(&manifest_handle)
            .is_some();
        let all_buildings_spawned = {
            let mut q = world_app
                .world_mut()
                .query_filtered::<Entity, (With<AshlarBuilding>, Without<AshlarSpawned>)>();
            let pending = q.iter(world_app.world()).count();
            let mut q_spawned = world_app
                .world_mut()
                .query_filtered::<Entity, With<AshlarSpawned>>();
            let ready = q_spawned.iter(world_app.world()).count();
            manifest_ready && ready >= 2 && pending == 0
        };
        if all_buildings_spawned {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    // 1. At (0, 0), ONLY chunk [0, 0] is within 20 m (`[1,0]` & `[0,1]` are 30 m from their squares).
    {
        let loaded = world_app
            .world()
            .get::<AshlarLoadedChunks>(world_entity)
            .unwrap();
        assert_eq!(loaded.active.len(), 1);
        assert!(loaded.active.contains_key(&[0, 0]));
        let mut failed_q = world_app.world_mut().query::<&AshlarFailed>();
        assert_eq!(failed_q.iter(world_app.world()).count(), 0);
    }

    // 2. Move origin to (30, 0): on the shared edge of [0, 0] and [1, 0] -> both active (one per frame).
    world_app
        .world_mut()
        .entity_mut(origin)
        .insert(Transform::from_xyz(30.0, 5.0, 0.0));
    world_app.update();
    world_app.update();
    {
        let loaded = world_app
            .world()
            .get::<AshlarLoadedChunks>(world_entity)
            .unwrap();
        assert_eq!(loaded.active.len(), 2);
        assert!(loaded.active.contains_key(&[0, 0]));
        assert!(loaded.active.contains_key(&[1, 0]));
    }

    // 3. Move origin to (48, 0): 18 m from [0, 0]'s square (inside unload = 25 m) -> hysteresis retains [0, 0].
    world_app
        .world_mut()
        .entity_mut(origin)
        .insert(Transform::from_xyz(48.0, 5.0, 0.0));
    world_app.update();
    world_app.update();
    {
        let loaded = world_app
            .world()
            .get::<AshlarLoadedChunks>(world_entity)
            .unwrap();
        assert_eq!(
            loaded.active.len(),
            2,
            "hysteresis must retain [0, 0] inside the 25 m unload distance"
        );
    }

    // 4. Move origin to (65, 0): 35 m > 25 m from [0, 0]'s square, inside [1, 0] -> [0, 0] unloads.
    world_app
        .world_mut()
        .entity_mut(origin)
        .insert(Transform::from_xyz(65.0, 5.0, 0.0));
    world_app.update();
    world_app.update();
    {
        let loaded = world_app
            .world()
            .get::<AshlarLoadedChunks>(world_entity)
            .unwrap();
        assert_eq!(loaded.active.len(), 1);
        assert!(loaded.active.contains_key(&[1, 0]));
        let mut chunk_q = world_app.world_mut().query::<&AshlarWorldChunk>();
        let coords: Vec<[i32; 2]> = chunk_q.iter(world_app.world()).map(|c| c.coords).collect();
        assert_eq!(coords, vec![[1, 0]]);
    }
}

/// A row of eight collated bays, 32 m long: placed pieces to 50 m, then 8 m
/// cells.
fn collated_row() -> BakedBuilding {
    use ashlar::{LodCell, LodPolicy};
    let mut recipe = building().into_recipe();
    recipe.parts[0].collated = true;
    for index in 2..8 {
        recipe.instances.push(
            Instance::new(format!("i{index}"), "test:bay").placed(Pose::at([
                4.0 * f64::from(index),
                0.0,
                0.0,
            ])),
        );
    }
    let ladder = [
        LodPolicy::full(Some(50.0)),
        LodPolicy {
            until: None,
            cell: Some(LodCell::Side(8.0)),
            ..LodPolicy::default()
        },
    ];
    ashlar_manifold::bake(
        &recipe.build().unwrap(),
        &ladder,
        &ManifoldMesher::default(),
    )
    .unwrap()
}

#[test]
fn a_collated_piece_hands_over_to_the_cells_that_hold_its_members() {
    let baked = collated_row();
    let bytes = baked.write_cooked(&bevy_tangents).unwrap();
    let cooked = ashlar::CookedBuilding::read(&bytes).unwrap();
    // Each cell's pivot, and the cell each placed element went into.
    let mut pivots = BTreeMap::new();
    let mut cell_of = BTreeMap::new();
    for group in &cooked.levels[1].groups {
        let [low, high] = group.bounds.unwrap();
        pivots.insert(group.id.clone(), ((low + high) * 0.5).as_vec3());
        for operand in &group.operands {
            cell_of.insert(
                (operand.instance.clone(), operand.element.clone()),
                group.id.clone(),
            );
        }
    }
    // A collated piece is labelled by its collated id; its members are what
    // the cells name.
    let members: BTreeMap<String, Vec<String>> = cooked
        .pieces(0)
        .filter_map(|piece| match piece.origin {
            ashlar::PieceOrigin::Element {
                instance,
                element,
                members,
                ..
            } => Some((format!("{instance}/{element}"), members.to_vec())),
            _ => None,
        })
        .collect();
    assert!(members.keys().any(|label| label.contains("/collated:wall")));

    let root = TempDir::new().unwrap();
    write(root.path(), "buildings/collated.ashlar", &bytes);
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/collated.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(!app.world().entity(one).contains::<AshlarFailed>());
    let world = app.world_mut();
    let mut pieces = world.query::<(&AshlarPiece, &Transform, &VisibilityRange)>();
    let mut handed = 0;
    for (piece, transform, range) in pieces.iter(world) {
        if piece.level != 0 || piece.label.ends_with("/lamp") {
            continue;
        }
        let (instance, _) = piece.label.split_once('/').unwrap();
        let reach = members[&piece.label]
            .iter()
            .filter_map(|member| cell_of.get(&(instance.to_owned(), member.clone())))
            .map(|cell| transform.translation.distance(pivots[cell]))
            .fold(0.0_f32, f32::max);
        assert!(reach > 0.0, "{} is in no cell", piece.label);
        assert_eq!(
            range.end_margin,
            55.0 + reach..60.0 + reach,
            "{} runs on by its distance to the farthest cell holding it and a margin",
            piece.label
        );
        handed += 1;
    }
    assert!(
        handed >= 16,
        "every placement's wall and reveal handed over"
    );
}

/// Four storeys a stand-in shell replaces from level 1, the shell placed at
/// the stack's middle, and an annex beside them whose body a stand-in element
/// of its own replaces at the same level. With `cell`, level 1 is
/// concatenated into cells of that side.
fn stand_in_tower(cell: Option<f64>) -> BakedBuilding {
    use ashlar::{LodCell, LodPolicy, StandIn};
    let storey = Part::builder("test:storey")
        .element(Element::new(
            "walls",
            Geometry::cuboid([8.0, 3.0, 8.0]),
            "wall",
        ))
        .element(
            Element::new(
                "lamp",
                Geometry::cuboid([0.3, 0.1, 0.1]).placed(Pose::at([3.0, 2.4, -0.1])),
                "light",
            )
            .standalone(),
        )
        .build()
        .unwrap();
    let shell = Part::builder("test:shell")
        .element(
            Element::new(
                "shell",
                Geometry::cuboid([7.8, 11.8, 7.8]).placed(Pose::at([-3.9, -5.9, -3.9])),
                "wall",
            )
            .far(),
        )
        .build()
        .unwrap();
    let annex = Part::builder("test:annex")
        .element(Element::new("body", Geometry::cuboid([6.0, 3.0, 6.0]), "wall").far())
        .element(
            Element::new("block", Geometry::cuboid([5.9, 2.9, 5.9]), "wall")
                .stand_in(StandIn::from_size(1.0).replacing(["body"]))
                .far(),
        )
        .build()
        .unwrap();
    let mut builder = Building::builder("test:stand-in")
        .part(storey)
        .part(shell)
        .part(annex)
        .material("wall", "test:plaster")
        .material("light", "test:light")
        .instance(Instance::new("annex", "test:annex").placed(Pose::at([20.0, 0.0, 0.0])));
    let floors: Vec<String> = (0..4).map(|floor| format!("floor-{floor}")).collect();
    for (floor, id) in (0_u8..).zip(&floors) {
        builder = builder.instance(Instance::new(id, "test:storey").placed(Pose::at([
            0.0,
            3.0 * f64::from(floor),
            0.0,
        ])));
    }
    let building = builder
        .instance(
            Instance::new("shell", "test:shell")
                .placed(Pose::at([4.0, 6.0, 4.0]))
                .stand_in(StandIn::from_size(1.0).replacing(floors).casting_shadow()),
        )
        .build()
        .unwrap();
    let ladder = [
        LodPolicy::full(Some(50.0)),
        LodPolicy {
            until: None,
            min_feature: 2.0,
            cell: cell.map(LodCell::Side),
            ..LodPolicy::default()
        },
    ];
    ashlar_manifold::bake(&building, &ladder, &ManifoldMesher::default()).unwrap()
}

/// Whether a band draws its piece whole, with nothing dithered away, at `d`.
fn whole(range: &VisibilityRange, d: f32) -> bool {
    d >= range.start_margin.end && d < range.end_margin.start
}

/// Spawn `baked` and return every piece's label, level, origin and band.
fn spawned_bands(baked: &BakedBuilding) -> Vec<(String, usize, Vec3, VisibilityRange)> {
    let bytes = baked.write_cooked(&bevy_tangents).unwrap();
    let root = TempDir::new().unwrap();
    write(root.path(), "buildings/tower.ashlar", &bytes);
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = app(root.path());
    let one = spawn(
        &mut app,
        "buildings/tower.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(!app.world().entity(one).contains::<AshlarFailed>());
    let world = app.world_mut();
    let mut query = world.query::<(&AshlarPiece, &Transform, &VisibilityRange)>();
    query
        .iter(world)
        .map(|(piece, transform, range)| {
            (
                piece.label.clone(),
                piece.level,
                transform.translation,
                range.clone(),
            )
        })
        .collect()
}

/// Sweep eyes through the hand-over and assert that wherever a piece of
/// `replaced` is fading or gone, the piece `by` that takes over is whole.
/// Returns how many such points were checked.
fn no_hole(
    replaced: &[(Vec3, VisibilityRange)],
    by: (Vec3, &VisibilityRange),
    what: &str,
) -> usize {
    let mut checked = 0;
    for step in 0..400_u16 {
        let d = f32::from(step) * 0.25 + 30.0;
        for (yaw, height) in [(0.0_f32, 1.5_f32), (1.3, 30.0), (2.6, -20.0), (4.0, 12.0)] {
            let eye = Vec3::new(yaw.cos() * d, height, yaw.sin() * d);
            let taken = whole(by.1, eye.distance(by.0));
            for (at, range) in replaced {
                if !whole(range, eye.distance(*at)) {
                    assert!(
                        taken,
                        "a hole at {eye}: {what} at {at} is fading or gone and what takes over is not whole"
                    );
                    checked += 1;
                }
            }
        }
    }
    checked
}

#[test]
fn a_stand_in_takes_over_its_placements_with_no_hole_and_no_pop() {
    let pieces = spawned_bands(&stand_in_tower(None));
    let find = |label: &str| {
        pieces
            .iter()
            .find(|(l, ..)| l == label)
            .unwrap_or_else(|| panic!("no piece {label}"))
    };
    let (_, _, shell_at, shell) = find("shell/shell");
    assert_eq!(
        shell.start_margin,
        50.0..55.0,
        "the shell starts where level 1 does"
    );
    assert_eq!(shell.end_margin.start, f32::MAX);

    // Each storey's walls are drawn on by their distance to the shell, so a
    // camera that has left a storey's band is always inside the shell's.
    let walls: Vec<_> = (0..4)
        .map(|floor| find(&format!("floor-{floor}/walls")))
        .collect();
    for (label, _, at, range) in &walls {
        let reach = at.distance(*shell_at);
        assert!(reach > 4.0, "{label} stands away from the shell");
        assert_eq!(range.start_margin, 0.0..0.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert!(
            near(range.end_margin.start, 55.0 + reach) && near(range.end_margin.end, 60.0 + reach),
            "{label} runs on by its distance to the shell and a margin: {:?}",
            range.end_margin
        );
    }
    let bands: Vec<_> = walls
        .iter()
        .map(|(_, _, at, range)| (*at, range.clone()))
        .collect();
    let checked = no_hole(&bands, (*shell_at, shell), "a storey");
    assert!(checked > 100, "the sweep crossed the hand-over: {checked}");

    // An element stand-in stands where its placement does and crossfades
    // with what it replaces over the same margin, so neither pops.
    let (_, _, body_at, body) = find("annex/body");
    let (_, _, block_at, block) = find("annex/block");
    assert_eq!(body_at, block_at);
    assert_eq!(body.end_margin, 50.0..55.0);
    assert_eq!(block.start_margin, body.end_margin);
    // Every piece of a replaced placement is handed over, the lamp level 1
    // would have dropped anyway included: the file says what a stand-in
    // replaces, not why each piece ends.
    let (_, _, lamp_at, lamp) = find("floor-3/lamp");
    let reach = lamp_at.distance(*shell_at);
    assert!(
        (lamp.end_margin.start - 55.0 - reach).abs() < 1e-3,
        "{:?}",
        lamp.end_margin
    );
}

/// Concatenated into a cell, the shell and the annex's block are drawn about
/// the cell's pivot, so the storeys and the annex's body are drawn on by
/// their distance to it.
#[test]
fn a_stand_in_in_a_cell_takes_over_with_no_hole() {
    let pieces = spawned_bands(&stand_in_tower(Some(64.0)));
    let cells: Vec<_> = pieces.iter().filter(|(_, level, ..)| *level == 1).collect();
    let labels: Vec<&String> = cells.iter().map(|(label, ..)| label).collect();
    assert_eq!(cells.len(), 1, "one cell, one material: {labels:?}");
    let (label, _, cell_at, cell) = cells[0];
    assert!(label.starts_with("cell:"), "{label}");
    let mut checked = 0;
    for name in [
        "floor-0/walls",
        "floor-1/walls",
        "floor-2/walls",
        "floor-3/walls",
        "annex/body",
    ] {
        let (_, _, at, range) = pieces
            .iter()
            .find(|(l, ..)| l == name)
            .unwrap_or_else(|| panic!("no piece {name}"));
        let reach = at.distance(*cell_at);
        assert!(reach > 1.0, "{name} stands away from the cell's pivot");
        assert!(
            (range.end_margin.start - 55.0 - reach).abs() < 1e-3,
            "{name} runs on by its distance to the cell and a margin: {:?}",
            range.end_margin
        );
        checked += no_hole(&[(*at, range.clone())], (*cell_at, cell), name);
    }
    assert!(checked > 100, "the sweep crossed the hand-over: {checked}");
}

/// Each spawned piece's label, whether it casts, whether it is a stand-in's
/// shadow copy, its render layers and whether it has a band.
fn casting(
    baked: &BakedBuilding,
    layer: Option<usize>,
) -> Vec<(String, bool, bool, Option<RenderLayers>, bool)> {
    let bytes = baked.write_cooked(&bevy_tangents).unwrap();
    let root = TempDir::new().unwrap();
    write(root.path(), "buildings/tower.ashlar", &bytes);
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library()).unwrap().as_bytes(),
    );
    let mut app = app_with(
        root.path(),
        AshlarPlugin {
            stand_in_shadows: layer,
            ..AshlarPlugin::default()
        },
    );
    let one = spawn(
        &mut app,
        "buildings/tower.ashlar",
        "materials/library.materials.ron",
    );
    settle(&mut app, &[one]);
    assert!(!app.world().entity(one).contains::<AshlarFailed>());
    let world = app.world_mut();
    let mut query = world.query::<(
        &AshlarPiece,
        Has<NotShadowCaster>,
        Has<AshlarShadowCaster>,
        Option<&RenderLayers>,
        Has<VisibilityRange>,
    )>();
    query
        .iter(world)
        .map(|(piece, quiet, copy, layers, band)| {
            (piece.label.clone(), !quiet, copy, layers.cloned(), band)
        })
        .collect()
}

/// With the option set, the stand-in shell is spawned once more on the
/// shadow layer with no band, and the storeys it replaces cast nothing; the
/// annex, which no casting stand-in replaces, casts as drawn. Without it,
/// or where the shell is drawn only inside a cell batch and has no piece of
/// its own to copy, everything casts as drawn.
#[test]
fn a_casting_stand_in_casts_for_what_it_replaces_on_its_own_layer() {
    let pieces = casting(&stand_in_tower(None), Some(5));
    let copies: Vec<_> = pieces.iter().filter(|p| p.2).collect();
    assert_eq!(
        copies.len(),
        1,
        "one copy of the shell's one piece: {copies:?}"
    );
    let (label, casts, _, layers, band) = copies[0];
    assert_eq!(label, "shell/shell");
    assert!(*casts && !*band, "the copy casts at every distance");
    assert_eq!(layers.as_ref(), Some(&RenderLayers::layer(5)));
    for (label, casts, copy, layers, _) in &pieces {
        if *copy {
            continue;
        }
        assert!(layers.is_none(), "{label} stays on the scene's layer");
        let storey = label.starts_with("floor-");
        let lamp = label.ends_with("/lamp");
        if storey && !lamp {
            assert!(
                !casts,
                "{label} is replaced by a casting stand-in and casts nothing"
            );
        }
        if label.starts_with("annex/") || label == "shell/shell" {
            assert!(casts, "{label} casts as drawn");
        }
    }

    let plain = casting(&stand_in_tower(None), None);
    assert!(plain.iter().all(|p| !p.2), "no copies without the option");
    assert!(
        plain
            .iter()
            .filter(|p| p.0.ends_with("/walls"))
            .all(|p| p.1),
        "without the option the storeys cast"
    );

    let celled = casting(&stand_in_tower(Some(64.0)), Some(5));
    assert!(
        celled.iter().all(|p| !p.2),
        "a shell inside a cell has no piece to copy"
    );
    assert!(
        celled
            .iter()
            .filter(|p| p.0.ends_with("/walls"))
            .all(|p| p.1),
        "so the storeys cast as drawn"
    );
}
