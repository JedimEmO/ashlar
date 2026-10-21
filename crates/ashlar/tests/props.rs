//! Named vertex data on a mesh, and the prop file that carries it: what every
//! mesh operation does with colours and attributes, a prop written and read
//! back exactly, and every kind of bad file refused by kind.
#![allow(
    clippy::float_cmp,
    reason = "vertex data is copied, never computed, so it compares exactly"
)]
use std::collections::BTreeMap;

use ashlar::{
    ConvexSolid, FaceSource, TriangleMesh, UvMode, VertexData, WELD_TOLERANCE,
    impostor::ImpostorLayout,
    prop::{self, ImpostorRef, Prop, PropCollider, PropError, PropLevel, PropPiece},
};
use glam::DVec3;

/// A unit quad of two triangles, welded, facing +Z, lifted by `height`.
fn quad(height: f64) -> TriangleMesh {
    let corners = [
        DVec3::new(0.0, height, 0.0),
        DVec3::new(1.0, height, 0.0),
        DVec3::new(1.0, height + 1.0, 0.0),
        DVec3::new(0.0, height + 1.0, 0.0),
    ];
    let mut mesh = TriangleMesh::default();
    for face in [[0, 1, 2], [0, 2, 3]] {
        let points = face.map(|i| corners[i]);
        mesh.push_triangle(
            points,
            [DVec3::Z; 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
    }
    mesh.weld(WELD_TOLERANCE);
    mesh
}

/// The quad with a colour per vertex and one attribute of every width, each
/// value distinct per vertex and exactly an `f32`.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "four vertices"
)]
fn painted(height: f64) -> TriangleMesh {
    let mut mesh = quad(height);
    let n = mesh.positions.len();
    let f = |i: usize| i as f32 * 0.25;
    mesh.colors = Some((0..n).map(|i| [f(i), 0.5, 1.0 - f(i), 1.0]).collect());
    mesh.attributes = BTreeMap::from([
        ("ao".to_owned(), VertexData::F32((0..n).map(f).collect())),
        (
            "gradient".to_owned(),
            VertexData::F32x2((0..n).map(|i| [f(i), 1.0]).collect()),
        ),
        (
            "pivot".to_owned(),
            VertexData::F32x3((0..n).map(|i| [f(i), 2.0, -f(i)]).collect()),
        ),
        (
            "sway".to_owned(),
            VertexData::F32x4((0..n).map(|i| [f(i), 0.0, 0.0, 1.0]).collect()),
        ),
        (
            "branch".to_owned(),
            VertexData::U32((0..n).map(|i| i as u32 * 3).collect()),
        ),
    ]);
    mesh
}

fn cylinder() -> PropCollider {
    PropCollider::Cylinder {
        base: DVec3::ZERO,
        height: 2.0,
        radius: 0.25,
    }
}

/// Three levels: a painted quad pair that casts shadows, the same first quad
/// alone to 80 m without shadows, and an impostor beyond.
fn tree() -> Prop {
    Prop::new(
        "test:tree",
        vec![
            PropLevel {
                until: Some(20.0),
                cast_shadows: true,
                pieces: vec![
                    PropPiece {
                        mesh: painted(0.0),
                        material: "test:bark".into(),
                    },
                    PropPiece {
                        mesh: painted(1.0),
                        material: "test:leaf".into(),
                    },
                ],
                impostor: None,
            },
            PropLevel {
                until: Some(80.0),
                cast_shadows: false,
                pieces: vec![PropPiece {
                    mesh: painted(0.0),
                    material: "test:bark".into(),
                }],
                impostor: None,
            },
            PropLevel {
                until: None,
                cast_shadows: false,
                pieces: Vec::new(),
                impostor: Some(ImpostorRef {
                    albedo: "impostors/tree/albedo.ktx2".into(),
                    normal_depth: "impostors/tree/normal-depth.ktx2".into(),
                    layout: ImpostorLayout {
                        frames: 8,
                        frame_px: 128,
                        radius: 1.5,
                        centre: [0.5, 1.0, 0.0],
                        hemispherical: true,
                    },
                }),
            },
        ],
        vec![
            cylinder(),
            PropCollider::Capsule {
                a: DVec3::new(0.0, 0.5, 0.0),
                b: DVec3::new(0.0, 1.5, 0.0),
                radius: 0.5,
            },
            PropCollider::ConvexHull(ConvexSolid::from_bounds(
                DVec3::new(-0.5, 1.0, -0.5),
                DVec3::new(0.5, 2.0, 0.5),
            )),
        ],
    )
}

// ------------------------------------------------------------------ vertex data

#[test]
fn vertex_data_is_checked_by_path() {
    assert!(painted(0.0).check("mesh").is_ok());
    assert!(painted(0.0).is_consistent());

    let mut short = painted(0.0);
    short.colors.as_mut().expect("colours").pop();
    assert!(!short.is_consistent());
    let error = short.check("mesh").expect_err("a short colour stream");
    assert_eq!(error.path, "mesh.colors");

    let mut attribute = painted(0.0);
    attribute
        .attributes
        .insert("pivot".into(), VertexData::F32x3(vec![[0.0; 3]]));
    assert!(!attribute.is_consistent());
    let error = attribute.check("mesh").expect_err("a short attribute");
    assert_eq!(error.path, "mesh.attributes[pivot]");

    let mut blank = quad(0.0);
    blank
        .attributes
        .insert(" ".into(), VertexData::F32(vec![0.0; 4]));
    let error = blank.check("mesh").expect_err("a blank name");
    assert_eq!(error.path, "mesh.attributes[ ]");

    let mut nan = painted(0.0);
    nan.colors.as_mut().expect("colours")[1][2] = f32::NAN;
    let error = nan.check("mesh").expect_err("a NaN colour");
    assert_eq!(error.path, "mesh.colors");

    let mut nan = painted(0.0);
    nan.attributes.insert(
        "ao".into(),
        VertexData::F32(vec![0.0, f32::INFINITY, 0.0, 0.0]),
    );
    let error = nan.check("mesh").expect_err("an infinite attribute");
    assert_eq!(error.path, "mesh.attributes[ao]");
}

/// Two quads sharing an edge whose corners agree on everything but colour:
/// welding must not merge them, and must keep each vertex's own data.
#[test]
fn welding_keeps_vertices_whose_data_differs() {
    let mut mesh = TriangleMesh::default();
    let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
    let mut colours = Vec::new();
    for colour in [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]] {
        mesh.push_triangle(
            points,
            [DVec3::Z; 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
        colours.extend([colour; 3]);
    }
    mesh.colors = Some(colours);
    mesh.attributes
        .insert("id".into(), VertexData::U32(vec![7, 7, 7, 9, 9, 9]));
    mesh.weld(WELD_TOLERANCE);
    assert!(mesh.is_consistent());
    assert_eq!(
        mesh.positions.len(),
        6,
        "different colours are different vertices"
    );
    for corners in mesh.corners() {
        let colours = mesh.colors.as_ref().expect("colours");
        let VertexData::U32(ids) = &mesh.attributes["id"] else {
            panic!("the stream keeps its width");
        };
        let first = corners[0];
        for corner in corners {
            assert_eq!(colours[corner], colours[first]);
            assert_eq!(ids[corner], ids[first]);
        }
    }

    // The same data everywhere welds as geometry alone would.
    let mut same = quad(0.0);
    same.unweld();
    let n = same.positions.len();
    same.colors = Some(vec![[0.5; 4]; n]);
    same.attributes
        .insert("ao".into(), VertexData::F32(vec![1.0; n]));
    same.weld(WELD_TOLERANCE);
    assert_eq!(same.positions.len(), 4);
    assert!(same.is_consistent());
}

#[test]
fn unwelding_and_projecting_carry_vertex_data_to_every_corner() {
    let welded = painted(0.0);
    let mut soup = welded.clone();
    soup.unweld();
    assert!(soup.is_consistent());
    assert_eq!(soup.positions.len(), 6);
    let colours = soup.colors.as_ref().expect("colours");
    for (corner, old) in welded.indices.iter().enumerate() {
        assert_eq!(
            colours[corner],
            welded.colors.as_ref().expect("colours")[*old as usize]
        );
    }
    let VertexData::F32x3(pivots) = &soup.attributes["pivot"] else {
        panic!("the stream keeps its width");
    };
    let VertexData::F32x3(before) = &welded.attributes["pivot"] else {
        panic!("the stream keeps its width");
    };
    for (corner, old) in welded.indices.iter().enumerate() {
        assert_eq!(pivots[corner], before[*old as usize]);
    }

    // Welding the soup again gives the welded mesh back.
    soup.weld(WELD_TOLERANCE);
    assert_eq!(soup, welded);

    let mut projected = painted(0.0);
    assert!(projected.project_uvs(UvMode::Box));
    assert!(projected.is_consistent());
    projected.weld(WELD_TOLERANCE);
    assert!(projected.is_consistent());
    assert!(projected.check("mesh").is_ok());
}

#[test]
fn appending_carries_vertex_data_and_refuses_a_mismatch() {
    let mut merged = TriangleMesh::default();
    merged
        .append(&painted(0.0))
        .expect("an empty mesh takes the layout");
    merged
        .append(&painted(1.0))
        .expect("the same layout appends");
    assert!(merged.is_consistent());
    assert_eq!(merged.positions.len(), 8);
    assert_eq!(merged.triangle_count(), 4);
    assert_eq!(merged.indices[6..], [4, 5, 6, 4, 6, 7]);
    assert_eq!(merged.attributes["branch"].len(), 8);

    let before = merged.clone();
    let error = merged.append(&quad(2.0)).expect_err("no colours");
    assert_eq!(error.path, "colors");
    let mut narrower = painted(2.0);
    narrower
        .attributes
        .insert("pivot".into(), VertexData::F32x2(vec![[0.0; 2]; 4]));
    let error = merged.append(&narrower).expect_err("a different width");
    assert_eq!(error.path, "attributes[pivot]");
    let mut extra = painted(2.0);
    extra
        .attributes
        .insert("extra".into(), VertexData::F32(vec![0.0; 4]));
    let error = merged
        .append(&extra)
        .expect_err("an attribute this mesh lacks");
    assert_eq!(error.path, "attributes[extra]");
    assert_eq!(merged, before, "a refusal appends nothing");

    let mut plain = quad(0.0);
    plain.append(&quad(1.0)).expect("no data on either side");
    assert!(!plain.has_vertex_data());
    assert!(plain.is_consistent());
}

// ------------------------------------------------------------------ props

#[test]
fn a_prop_round_trips_exactly() {
    let tree = tree();
    tree.check().expect("the fixture checks");
    let bytes = tree.write().expect("writes");
    assert_eq!(&bytes[..12], &prop::IDENTIFIER);
    assert_eq!(&bytes[12..16], &prop::VERSION.to_le_bytes());
    let back = Prop::read(&bytes).expect("reads");
    assert_eq!(back, tree);
    assert_eq!(back.triangles(), vec![4, 2, 0]);
    assert_eq!(back.write().expect("writes again"), bytes);
}

#[test]
fn a_prop_fits_its_bounds_around_meshes_and_colliders() {
    let [min, max] = tree().bounds;
    // The capsule's radius reaches half a metre either side of the trunk, and
    // the second quad reaches two metres up.
    assert_eq!(min, DVec3::new(-0.5, 0.0, -0.5));
    assert_eq!(max, DVec3::new(1.0, 2.0, 0.5));
}

#[test]
fn a_mesh_two_levels_share_is_stored_once() {
    let once = Prop::new(
        "test:one",
        vec![PropLevel {
            pieces: vec![PropPiece {
                mesh: painted(0.0),
                material: "test:bark".into(),
            }],
            ..PropLevel::default()
        }],
        Vec::new(),
    );
    // Level one of the tree draws level zero's first piece again.
    let shared = tree().write().expect("writes").len();
    let mut distinct = tree();
    distinct.levels[1].pieces[0].mesh = painted(5.0);
    let distinct = distinct.write().expect("writes").len();
    let one_mesh = once.write().expect("writes").len();
    assert!(shared < distinct, "{shared} < {distinct}");
    assert!(distinct - shared > one_mesh / 2);
}

#[test]
fn a_prop_is_checked_by_path() {
    let path = |prop: Prop| prop.check().expect_err("refused").path;

    let mut blank = tree();
    blank.id = String::new();
    assert_eq!(path(blank), "id");

    let mut none = tree();
    none.levels.clear();
    assert_eq!(path(none), "levels");

    let mut backwards = tree();
    backwards.levels[1].until = Some(10.0);
    assert_eq!(path(backwards), "levels[1].until");

    let mut negative = tree();
    negative.levels[0].until = Some(-1.0);
    assert_eq!(path(negative), "levels[0].until");

    let mut open = tree();
    open.levels[0].until = None;
    assert_eq!(path(open), "levels[0].until");

    let mut both = tree();
    both.levels[2].pieces = both.levels[1].pieces.clone();
    assert_eq!(path(both), "levels[2].pieces");

    let mut early = tree();
    early.levels[1].impostor = early.levels[2].impostor.clone();
    early.levels[1].pieces.clear();
    assert_eq!(path(early), "levels[1].impostor");

    let mut empty = tree();
    empty.levels[1].pieces.clear();
    assert_eq!(path(empty), "levels[1].pieces");

    let mut unnamed = tree();
    unnamed.levels[0].pieces[1].material = " ".into();
    assert_eq!(path(unnamed), "levels[0].pieces[1].material");

    let mut short = tree();
    short.levels[0].pieces[0].mesh.uvs.pop();
    assert_eq!(path(short), "levels[0].pieces[0].mesh.uvs");

    let mut frames = tree();
    frames.levels[2]
        .impostor
        .as_mut()
        .expect("impostor")
        .layout
        .frames = 1;
    assert_eq!(path(frames), "levels[2].impostor.layout.frames");

    let mut key = tree();
    key.levels[2]
        .impostor
        .as_mut()
        .expect("impostor")
        .normal_depth = String::new();
    assert_eq!(path(key), "levels[2].impostor.normal_depth");

    let mut flat = tree();
    flat.colliders[2] = PropCollider::ConvexHull(ConvexSolid {
        vertices: vec![DVec3::ZERO, DVec3::X, DVec3::Y],
    });
    assert_eq!(path(flat), "colliders[2]");

    let mut thin = tree();
    thin.colliders[0] = PropCollider::Cylinder {
        base: DVec3::ZERO,
        height: 1.0,
        radius: 0.0,
    };
    assert_eq!(path(thin), "colliders[0].radius");

    let mut capsule = tree();
    capsule.colliders[1] = PropCollider::Capsule {
        a: DVec3::ZERO,
        b: DVec3::NAN,
        radius: 1.0,
    };
    assert_eq!(path(capsule), "colliders[1]");

    let mut inverted = tree();
    inverted.bounds = [DVec3::ONE, DVec3::ZERO];
    assert_eq!(path(inverted), "bounds");

    // A prop that does not check does not write either.
    let mut unwritable = tree();
    unwritable.levels.clear();
    assert!(matches!(unwritable.write(), Err(PropError::Invalid(_))));
}

/// The file's sections, so a case can change one and put it back together
/// with honest lengths.
fn split(bytes: &[u8]) -> (String, Vec<u8>) {
    let length = u64::from_le_bytes(bytes[16..24].try_into().expect("eight bytes"));
    let length = usize::try_from(length).expect("fits");
    let manifest = String::from_utf8(bytes[24..24 + length].to_vec()).expect("UTF-8");
    (manifest, bytes[24 + length..].to_vec())
}

fn join(manifest: &str, rest: &[u8]) -> Vec<u8> {
    let mut bytes = prop::IDENTIFIER.to_vec();
    bytes.extend_from_slice(&prop::VERSION.to_le_bytes());
    bytes.extend_from_slice(&(manifest.len() as u64).to_le_bytes());
    bytes.extend_from_slice(manifest.as_bytes());
    bytes.extend_from_slice(rest);
    bytes
}

#[test]
fn bad_prop_files_are_refused_by_kind() {
    let bytes = tree().write().expect("writes");

    assert!(matches!(
        Prop::read(b"not a prop at all"),
        Err(PropError::Identifier)
    ));
    let mut building = ashlar::baked_file::IDENTIFIER.to_vec();
    building.extend_from_slice(&bytes[12..]);
    assert!(
        matches!(Prop::read(&building), Err(PropError::Identifier)),
        "a building's identifier is not a prop's"
    );

    let mut version = bytes.clone();
    version[12..16].copy_from_slice(&7u32.to_le_bytes());
    assert!(matches!(Prop::read(&version), Err(PropError::Version(7))));

    for cut in (0..bytes.len()).step_by(7) {
        assert!(Prop::read(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    assert!(matches!(
        Prop::read(&bytes[..bytes.len() - 1]),
        Err(PropError::Truncated(_))
    ));

    let (manifest, rest) = split(&bytes);
    assert_eq!(join(&manifest, &rest), bytes, "split and join agree");

    let garbled = join(&manifest.replace("levels", "lebels"), &rest);
    assert!(matches!(Prop::read(&garbled), Err(PropError::Manifest(_))));

    let missing = join(&manifest.replace("mesh: 0", "mesh: 99"), &rest);
    assert!(matches!(Prop::read(&missing), Err(PropError::Mesh(_))));

    let invalid = join(&manifest.replace("frames: 8", "frames: 1"), &rest);
    assert!(
        matches!(Prop::read(&invalid), Err(PropError::Invalid(error)) if error.path == "levels[2].impostor.layout.frames")
    );

    // The first record's flags word: counts are three u32 words in, after the
    // mesh count and table length.
    let mut flags = rest.clone();
    flags[16 + 12..16 + 16].copy_from_slice(&(1u32 << 5).to_le_bytes());
    assert!(matches!(
        Prop::read(&join(&manifest, &flags)),
        Err(PropError::Mesh(_))
    ));
}

/// A prop reads with nothing but this crate: what a server does for colliders.
#[test]
fn a_server_reads_colliders_off_the_file() {
    let prop = Prop::read(&tree().write().expect("writes")).expect("reads");
    assert_eq!(prop.colliders.len(), 3);
    assert_eq!(prop.colliders[0], cylinder());
    assert_eq!(
        prop.colliders[0].bounds(),
        [DVec3::new(-0.25, 0.0, -0.25), DVec3::new(0.25, 2.0, 0.25)]
    );
}

#[test]
fn tables_round_trip_and_are_checked() {
    let mut prop = tree();
    prop.tables.insert(
        "pivots".to_owned(),
        vec![0.0, 1.5, 0.0, -1.0, 0.0, 1.0, 0.0, 4.0],
    );
    let back = Prop::read(&prop.write().expect("writes")).expect("reads");
    assert_eq!(back.tables, prop.tables);
    prop.tables.insert("bad".to_owned(), vec![f32::NAN]);
    let error = prop.check().expect_err("a NaN is refused");
    assert!(error.to_string().contains("tables[bad]"), "{error}");
}

#[test]
fn a_prop_of_body_faces_stores_no_face_sources_and_reads_them_back() {
    let prop = |source: FaceSource| {
        let mut mesh = quad(0.0);
        mesh.sources = vec![source; mesh.triangle_count()];
        Prop::new(
            "test:flat",
            vec![PropLevel {
                pieces: vec![PropPiece {
                    mesh,
                    material: "test:bark".into(),
                }],
                ..PropLevel::default()
            }],
            Vec::new(),
        )
    };
    let body = prop(FaceSource::BODY);
    let cut = prop(FaceSource::cutter(1));
    let (body_bytes, cut_bytes) = (body.write().expect("writes"), cut.write().expect("writes"));
    // Two triangles at eight bytes each.
    assert_eq!(cut_bytes.len() - body_bytes.len(), 16);
    assert_eq!(Prop::read(&body_bytes).expect("reads"), body);
    assert_eq!(Prop::read(&cut_bytes).expect("reads"), cut);
}
