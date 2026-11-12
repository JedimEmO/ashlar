//! A prop's nearest level baked into an impostor, end to end: a cut-out leaf
//! graph and a plain bark, the atlas written through the content step, the
//! prop written with the impostor as its last level and read back.
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use ashlar::{
    Alpha, Bake, FaceSource, MaterialDefinition, MaterialLibrary, Surface, TriangleMesh,
    glam::DVec3,
    prop::{Prop, PropLevel, PropPiece},
};
use ashlar_content::{Content, ContentError, ImpostorSettings};
use ashlar_material::{
    Input, MaterialGraph, MaterialGraphLibrary, PbrOutput,
    nodes::{Mix, Shape, ShapeKind},
};

/// A capsule of leaf on transparent black: opacity is the capsule.
fn leaf_graph() -> MaterialGraph {
    MaterialGraph::builder("test:leaf")
        .node(
            "blade",
            Shape::new(ShapeKind::Capsule).size(0.2).length(0.5),
        )
        .node(
            "colour",
            Mix::new(
                Input::color([0.0, 0.0, 0.0]),
                Input::color([0.1, 0.4, 0.05]),
                "blade",
            ),
        )
        .output(PbrOutput::new().base_color("colour").opacity("blade"))
        .into_graph()
}

fn graphs() -> MaterialGraphLibrary {
    let mut graphs = MaterialGraphLibrary::default();
    graphs.insert(leaf_graph());
    graphs
}

/// The leaf cut out and two-sided, and a plain bark.
fn definitions(alpha: Alpha) -> MaterialLibrary {
    MaterialLibrary {
        materials: BTreeMap::from([
            (
                "test:leaf".to_owned(),
                MaterialDefinition {
                    base_color: [1.0, 1.0, 1.0],
                    tile_metres: [1.0, 1.0],
                    alpha,
                    double_sided: true,
                    surface: Surface::Graph(Bake {
                        graph: "test:leaf".into(),
                        params: BTreeMap::new(),
                        resolution: 256,
                    }),
                    ..MaterialDefinition::default()
                },
            ),
            (
                "test:bark".to_owned(),
                MaterialDefinition {
                    base_color: [0.3, 0.2, 0.1],
                    surface: Surface::Plain,
                    ..MaterialDefinition::default()
                },
            ),
        ]),
    }
}

/// An upright quad `size` across at `centre`, facing `normal`, UVs 0..1.
fn card(centre: DVec3, across: DVec3, up: DVec3) -> TriangleMesh {
    let corners = [
        centre - across - up,
        centre + across - up,
        centre + across + up,
        centre - across + up,
    ];
    let uv = |p: DVec3| {
        let d = p - centre;
        [
            d.dot(across) / across.length_squared() * 0.5 + 0.5,
            d.dot(up) / up.length_squared() * 0.5 + 0.5,
        ]
    };
    let normal = across.cross(up).normalize();
    let mut mesh = TriangleMesh::default();
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|i| corners[i]);
        mesh.push_triangle(points, [normal; 3], points.map(uv), FaceSource::BODY);
    }
    mesh
}

/// A trunk and a few leaf cards, one level to any distance.
fn sapling() -> Prop {
    let mut leaves = TriangleMesh::default();
    for (angle, height) in [(0.0_f64, 1.6), (0.8, 1.8), (1.6, 2.0), (2.4, 2.2)] {
        let (sin, cos) = angle.sin_cos();
        let quad = card(
            DVec3::new(0.0, height, 0.0),
            DVec3::new(cos, 0.0, sin) * 0.6,
            DVec3::Y * 0.6,
        );
        leaves.append(&quad).expect("cards append");
    }
    let trunk = card(DVec3::new(0.0, 0.8, 0.0), DVec3::X * 0.08, DVec3::Y * 0.8);
    Prop::new(
        "test:sapling",
        vec![PropLevel {
            pieces: vec![
                PropPiece {
                    mesh: trunk,
                    material: "test:bark".into(),
                },
                PropPiece {
                    mesh: leaves,
                    material: "test:leaf".into(),
                },
            ],
            ..PropLevel::default()
        }],
        Vec::new(),
    )
}

fn settings() -> ImpostorSettings {
    ImpostorSettings {
        frames: 6,
        frame_px: 32,
        hemispherical: true,
        grade: None,
    }
}

/// The share of level 0's texels whose alpha is at least a half.
fn coverage(bytes: &[u8]) -> f32 {
    let reader = ktx2::Reader::new(bytes).expect("a KTX2 file");
    let level = reader.levels().next().expect("level 0");
    let texels = zstd::decode_all(level.data).expect("zstd");
    let alpha: Vec<u8> = texels.as_chunks::<4>().0.iter().map(|t| t[3]).collect();
    let over = u32::try_from(alpha.iter().filter(|a| **a >= 128).count()).expect("a small atlas");
    let all = u32::try_from(alpha.len()).expect("a small atlas");
    // Exact below 2^24, and a 192-texel atlas is far below it.
    #[allow(clippy::cast_precision_loss, reason = "texel counts of a small atlas")]
    let share = over as f32 / all as f32;
    share
}

#[test]
fn a_prop_gets_an_impostor_level_the_game_path_reads() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path()).threads(NonZeroUsize::new(2));
    let mut prop = sapling();
    let written = content
        .write_impostor(
            "props/sapling",
            &prop,
            &graphs(),
            &definitions(Alpha::Mask { cutoff: 0.5 }),
            settings(),
        )
        .expect("the impostor bakes");
    assert!(!written.cached);
    let impostor = written.impostor.clone();
    assert_eq!(impostor.albedo, "props/sapling/albedo.ktx2");
    assert_eq!(impostor.normal_depth, "props/sapling/normal-depth.ktx2");
    assert_eq!((impostor.layout.frames, impostor.layout.frame_px), (6, 32));
    assert!(impostor.layout.hemispherical);
    assert!(impostor.layout.radius > 1.0, "{:?}", impostor.layout);

    prop.levels[0].until = Some(40.0);
    prop.levels.push(PropLevel {
        cast_shadows: false,
        impostor: Some(impostor.clone()),
        ..PropLevel::default()
    });
    content
        .write_prop("props/sapling.ashlar", &prop)
        .expect("the prop writes");
    let back = ashlar::CookedBuilding::read(
        &std::fs::read(root.path().join("props/sapling.ashlar")).expect("written"),
    )
    .expect("reads back");
    assert_eq!(back.levels[1].impostor.as_ref(), Some(&impostor));

    let albedo = std::fs::read(root.path().join(&impostor.albedo)).expect("the albedo is written");
    let normal_depth =
        std::fs::read(root.path().join(&impostor.normal_depth)).expect("the normals are written");
    assert_eq!(written.bytes, albedo.len() + normal_depth.len());
    let info = ashlar_material::ktx2::inspect(&albedo).expect("a KTX2 file");
    assert_eq!((info.width, info.levels), (192, 4));
    let cut = coverage(&albedo);
    assert!(cut > 0.01, "the atlas pictures something: {cut}");

    // The cut-out is the leaf's: the same prop with the leaf drawn solid
    // covers more of every frame.
    let solid = Content::new(root.path())
        .write_impostor(
            "props/solid",
            &sapling(),
            &graphs(),
            &definitions(Alpha::Opaque),
            settings(),
        )
        .expect("the impostor bakes");
    let whole =
        coverage(&std::fs::read(root.path().join(&solid.impostor.albedo)).expect("written"));
    assert!(whole > cut * 1.2, "solid {whole} against cut out {cut}");
}

#[test]
fn a_cached_impostor_is_the_same_files() {
    let root = tempfile::tempdir().expect("a temp dir");
    let cache = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path())
        .threads(NonZeroUsize::new(2))
        .cache(Some(cache.path()));
    let bake = || {
        content
            .write_impostor(
                "props/sapling",
                &sapling(),
                &graphs(),
                &definitions(Alpha::Mask { cutoff: 0.5 }),
                settings(),
            )
            .expect("the impostor bakes")
    };
    let first = bake();
    let bytes = std::fs::read(root.path().join(&first.impostor.albedo)).expect("written");
    std::fs::remove_dir_all(root.path().join("props")).expect("removed");
    let second = bake();
    assert!(!first.cached && second.cached);
    assert_eq!(first.impostor, second.impostor);
    assert_eq!(
        std::fs::read(root.path().join(&second.impostor.albedo)).expect("rewritten"),
        bytes
    );
}

#[test]
fn a_material_the_step_cannot_picture_is_named() {
    let root = tempfile::tempdir().expect("a temp dir");
    let content = Content::new(root.path());
    let mut files = definitions(Alpha::Opaque);
    files
        .materials
        .get_mut("test:leaf")
        .expect("the leaf")
        .surface = Surface::Files {
        base_color: Some("materials/leaf/base.ktx2".into()),
        normal: None,
        orm: None,
        height: None,
        emissive: None,
        baked_from: None,
    };
    let error = content
        .write_impostor("props/x", &sapling(), &graphs(), &files, settings())
        .expect_err("files are refused");
    assert!(
        matches!(&error, ContentError::ImpostorSource { reason, .. } if reason.contains("test:leaf") && reason.contains("texture files")),
        "{error}"
    );

    let mut missing = definitions(Alpha::Opaque);
    missing.materials.remove("test:bark");
    let error = content
        .write_impostor("props/x", &sapling(), &graphs(), &missing, settings())
        .expect_err("a missing key is refused");
    assert!(error.to_string().contains("test:bark"), "{error}");
}
