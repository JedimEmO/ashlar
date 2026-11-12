//! A prop a game made in code, cooked to a `.ashlar` file and loaded back as a
//! game would: no cargo features, no kernel.
//!
//! A game's generator makes the meshes; here that is a pyramid whose corners
//! carry a vertex colour, a named `height` attribute a shader could read, and
//! a convex hull collider. A content step would write it with
//! `ashlar_content::Content::write_prop`; this example calls
//! `Prop::write_cooked` itself and puts the file and a one-material library in
//! a temporary asset directory, so it runs with nothing baked beforehand.
//! [`AshlarPlugin`] then loads the `.ashlar` and spawns a row of copies with
//! [`AshlarBuilding`], every copy drawing the same uploaded mesh. The coarse
//! level, a flat base, draws past 12 metres without a shadow.
//!
//! ```text
//! cargo run --example prop -p ashlar-bevy
//! ```
use std::collections::BTreeMap;

use ashlar_bevy::{
    ashlar::{
        ConvexSolid, FaceSource, MaterialDefinition, MaterialLibrary, Surface, TangentInput,
        TriangleMesh, VertexData, WELD_TOLERANCE,
        glam::DVec3,
        prop::{Prop, PropCollider, PropLevel, PropPiece},
    },
    prelude::{AshlarBuilding, AshlarPlugin},
};
use bevy::prelude::*;

/// Generate tangents using Bevy's own generator when cooking in-process without
/// `ashlar-content`.
fn bevy_tangents(input: &TangentInput<'_>) -> std::result::Result<Vec<[f32; 4]>, String> {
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

/// A pyramid over a square base, with a colour from dark at the base to light
/// at the apex and the same ramp as a named attribute.
fn pyramid(half: f64, height: f64) -> TriangleMesh {
    let apex = DVec3::new(0.0, height, 0.0);
    let base = [
        DVec3::new(-half, 0.0, -half),
        DVec3::new(half, 0.0, -half),
        DVec3::new(half, 0.0, half),
        DVec3::new(-half, 0.0, half),
    ];
    let mut faces: Vec<[DVec3; 3]> = (0..4)
        .map(|side| [base[(side + 1) % 4], base[side], apex])
        .collect();
    faces.push([base[0], base[1], base[2]]);
    faces.push([base[0], base[2], base[3]]);
    let mut mesh = TriangleMesh::default();
    for points in faces {
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize();
        let uvs = ashlar_bevy::ashlar::planar_uvs(points).expect("a sound face");
        mesh.push_triangle(points, [normal; 3], uvs, FaceSource::BODY);
    }
    #[expect(clippy::cast_possible_truncation, reason = "a ratio in 0..=1")]
    let ramp: Vec<f32> = mesh
        .positions
        .iter()
        .map(|p| (p.y / height) as f32)
        .collect();
    mesh.colors = Some(
        ramp.iter()
            .map(|t| [0.4 + 0.6 * t, 0.3 + 0.5 * t, 0.2, 1.0])
            .collect(),
    );
    mesh.attributes
        .insert("height".into(), VertexData::F32(ramp));
    mesh.weld(WELD_TOLERANCE);
    mesh
}

fn prop() -> Prop {
    let near = pyramid(1.0, 2.0);
    let far = pyramid(1.0, 0.2);
    let hull = ConvexSolid {
        vertices: near.positions.clone(),
    };
    Prop::new(
        "example:pyramid",
        vec![
            PropLevel {
                until: Some(12.0),
                pieces: vec![PropPiece {
                    mesh: near,
                    material: "example:stone".into(),
                }],
                ..PropLevel::default()
            },
            PropLevel {
                cast_shadows: false,
                pieces: vec![PropPiece {
                    mesh: far,
                    material: "example:stone".into(),
                }],
                ..PropLevel::default()
            },
        ],
        vec![PropCollider::ConvexHull(hull)],
    )
}

fn setup(mut commands: Commands, server: Res<AssetServer>) {
    for index in 0..8_u8 {
        commands.spawn((
            AshlarBuilding {
                building: server.load("props/pyramid.ashlar"),
                materials: server.load("materials/library.materials.ron"),
            },
            Transform::from_xyz(0.0, 0.0, -4.0 * f32::from(index)),
        ));
    }
    commands.spawn((
        DirectionalLight {
            illuminance: 10_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(10.0, 20.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(8.0, 4.0, 6.0).looking_at(Vec3::new(0.0, 0.0, -10.0), Vec3::Y),
    ));
}

fn main() -> Result {
    let assets = tempfile::tempdir()?;
    let write = |key: &str, bytes: &[u8]| -> std::io::Result<()> {
        let path = assets.path().join(key);
        std::fs::create_dir_all(path.parent().unwrap_or(assets.path()))?;
        std::fs::write(path, bytes)
    };
    write(
        "props/pyramid.ashlar",
        &prop().write_cooked(&bevy_tangents)?,
    )?;
    let library = MaterialLibrary {
        materials: BTreeMap::from([(
            "example:stone".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        )]),
    };
    write(
        "materials/library.materials.ron",
        ron::to_string(&library)?.as_bytes(),
    )?;

    App::new()
        .add_plugins((
            DefaultPlugins.set(AssetPlugin {
                file_path: assets.path().to_string_lossy().into_owned(),
                ..default()
            }),
            AshlarPlugin::default(),
        ))
        .add_systems(Startup, setup)
        .run();
    Ok(())
}
