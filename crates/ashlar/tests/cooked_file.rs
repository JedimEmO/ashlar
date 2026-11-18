//! The cooked building file, version 4: what a game draws, quantised, with its
//! tangents baked, and none of the recipe. Built by hand, with no kernel.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand, a handedness that is exactly one or minus one, and a generator with the signature the cook asks for"
)]
use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedError, BakedLevel, Binding, BoundSlots, Building, CookedBuilding,
    CookedIndices, Element, ElementCollider, ElementMesh, FaceSource, Geometry, GroupBatch,
    Instance, MergedGroup, Operand, Part, PieceOrigin, Pose, Side, TangentInput, TriangleMesh,
    decode_mesh, encode_mesh,
};
use glam::{DQuat, DVec3};

/// A flat grid of `n` by `n` quads in the XY plane, facing +Z, UVs the XY
/// metres, welded; every `cut_every`th quad is a cut face (0 for none).
fn grid(n: usize, size: f64, origin: DVec3, cut_every: usize) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let step = size / n as f64;
    let at = |i: usize, j: usize| origin + DVec3::new(i as f64 * step, j as f64 * step, 0.0);
    for i in 0..n {
        for j in 0..n {
            let source = if cut_every > 0 && (i * n + j).is_multiple_of(cut_every) {
                FaceSource::cutter(1)
            } else {
                FaceSource::BODY
            };
            let corners = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            for face in [[0, 1, 2], [0, 2, 3]] {
                let points = face.map(|k| corners[k]);
                mesh.push_triangle(points, [DVec3::Z; 3], points.map(|p| [p.x, p.y]), source);
            }
        }
    }
    mesh.weld(ashlar::WELD_TOLERANCE);
    mesh
}

/// A tangent generator for the fixtures, which are flat and mapped with UVs
/// that are their XY metres: the tangent is the direction U grows in, with
/// the handedness the normal and the bitangent make. The real one is
/// mikktspace, which `ashlar-content` passes and `ashlar-bevy`'s tests hold
/// to Bevy's own.
fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    let mut sums = vec![glam::Vec3::ZERO; input.positions.len()];
    for face in input.indices.as_chunks::<3>().0 {
        let [a, b, c] = face.map(|i| i as usize);
        let p = |i: usize| glam::Vec3::from(input.positions[i]);
        let uv = |i: usize| glam::Vec2::from(input.uvs[i]);
        let (e1, e2) = (p(b) - p(a), p(c) - p(a));
        let (d1, d2) = (uv(b) - uv(a), uv(c) - uv(a));
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() > 1e-12 {
            let t = (e1 * d2.y - e2 * d1.y) / det;
            for i in [a, b, c] {
                sums[i] += t;
            }
        }
    }
    Ok(sums
        .into_iter()
        .map(|t| {
            let t = t.normalize_or_zero();
            [t.x, t.y, t.z, 1.0]
        })
        .collect())
}

fn building() -> Building {
    Building::builder("fixture:row")
        .part(
            Part::builder("fixture:bay")
                .element(Element::new(
                    "body",
                    Geometry::cuboid([2.0, 3.0, 0.2]),
                    "wall",
                ))
                .element(Element::new(
                    "trim",
                    Geometry::cuboid([2.0, 0.2, 0.3]),
                    "trim",
                ))
                .build()
                .expect("a part"),
        )
        .instance(Instance::new("one", "fixture:bay"))
        .instance(
            Instance::new("two", "fixture:bay")
                .placed(Pose {
                    translation: DVec3::new(5.0, 0.0, 1.0),
                    rotation: DQuat::from_rotation_y(0.5),
                })
                .material("wall", "fixture:brick"),
        )
        .material("wall", "fixture:plaster")
        .material("trim", "fixture:timber")
        .build()
        .expect("a building")
}

fn element(id: &str, slot: &str, mesh: TriangleMesh) -> ElementMesh {
    ElementMesh {
        id: id.into(),
        material_slot: slot.into(),
        is_cut: false,
        side: Side::Exterior,
        zone: ashlar::ZoneId::Exterior,
        mesh,
    }
}

fn baked() -> BakedBuilding {
    let level = |until: Option<f32>, n: usize| BakedLevel {
        until,
        parts: BTreeMap::from([(
            "fixture:bay".to_owned(),
            vec![
                element("body", "wall", grid(n, 3.0, DVec3::new(10.0, -2.0, 0.0), 5)),
                element("trim", "trim", grid(1, 2.0, DVec3::ZERO, 0)),
            ],
        )]),
        groups: Vec::new(),
    };
    let mut baked = BakedBuilding::new(
        building(),
        vec![level(Some(40.0), 6), level(None, 2)],
        BTreeMap::from([(
            "fixture:bay".to_owned(),
            vec![ElementCollider {
                id: "body".into(),
                solid: ashlar::ConvexSolid::from_bounds(DVec3::ZERO, DVec3::new(2.0, 3.0, 0.2)),
            }],
        )]),
        BTreeMap::new(),
    );
    baked.levels[0].groups = vec![MergedGroup {
        id: "fixture:row".into(),
        storey: Some(0),
        operands: vec![Operand {
            instance: "one".into(),
            element: "body".into(),
        }],
        batches: vec![GroupBatch {
            binding: Binding::new("fixture:plaster"),
            side: Side::Exterior,
            zone: ashlar::ZoneId::Exterior,
            mesh: grid(3, 4.0, DVec3::new(100.0, 50.0, 7.0), 0),
        }],
        bounds: Some([DVec3::new(100.0, 50.0, 7.0), DVec3::new(104.0, 54.0, 7.0)]),
    }];
    baked
}

fn angle(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (a, b) = (glam::Vec3::from(a), glam::Vec3::from(b));
    let (a, b) = (a.normalize(), b.normalize());
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

#[test]
fn a_cooked_building_keeps_the_structure_a_game_draws() {
    let full = baked();
    let bytes = full.write_cooked(&tangents).expect("cooks");
    assert!(CookedBuilding::is_cooked(&bytes));
    assert!(!CookedBuilding::is_cooked(&full.write().expect("writes")));
    let cooked = CookedBuilding::read(&bytes).expect("reads");

    assert_eq!(cooked.id, "fixture:row");
    assert_eq!(cooked.levels.len(), 2);
    assert_eq!(cooked.levels[0].until, Some(40.0));
    assert_eq!(cooked.instances.len(), 2);
    assert_eq!(
        cooked.instances[1].pose,
        full.building().recipe().instances[1].pose
    );
    // Two instances, two palettes: the second wears brick.
    assert_eq!(cooked.palettes.len(), 2);
    assert_eq!(
        cooked
            .binding_of(&cooked.instances[1], "wall")
            .unwrap()
            .material,
        "fixture:brick"
    );
    assert_eq!(
        cooked
            .binding_of(&cooked.instances[1], "trim")
            .unwrap()
            .material,
        "fixture:timber"
    );

    // The piece walk is the meshed building's, in the same order, with the
    // same bindings and poses, at every level.
    for level in 0..2 {
        let meshed = full.level(level).unwrap();
        let theirs: Vec<_> = meshed.pieces().collect();
        let ours: Vec<_> = cooked.pieces(level).collect();
        assert_eq!(theirs.len(), ours.len(), "level {level}");
        for (theirs, ours) in theirs.iter().zip(&ours) {
            assert_eq!(theirs.origin, ours.origin);
            assert_eq!(theirs.binding, ours.binding);
            assert_eq!(theirs.storey, ours.storey);
            assert_eq!(theirs.side, ours.side);
            assert_eq!(theirs.pose, ours.pose);
        }
    }

    // The material library is checked against the bindings the instances wear.
    let mut library = ashlar::MaterialLibrary::default();
    assert!(library.check_for(&cooked).is_err());
    for key in ["fixture:plaster", "fixture:brick", "fixture:timber"] {
        library
            .materials
            .insert(key.into(), ashlar::MaterialDefinition::default());
    }
    library
        .check_for(&cooked)
        .expect("every binding has a definition");
    assert_eq!(cooked.bound_slots().count(), 4);

    // The proxies place as the meshed building places them.
    let theirs = full.level(0).unwrap().colliders();
    let ours = cooked.colliders();
    assert_eq!(theirs.len(), ours.len());
    for (theirs, ours) in theirs.iter().zip(&ours) {
        assert_eq!(
            (&theirs.instance, &theirs.element),
            (&ours.instance, &ours.element)
        );
        assert_eq!(theirs.solid, ours.solid);
    }
}

#[test]
fn a_part_a_coarser_level_left_alone_is_one_mesh() {
    let full = baked();
    let cooked = CookedBuilding::read(&full.write_cooked(&tangents).unwrap()).unwrap();
    let trim = |level: usize| cooked.levels[level].parts["fixture:bay"][1].mesh;
    assert_eq!(trim(0), trim(1), "the trim did not change between levels");
    let body = |level: usize| cooked.levels[level].parts["fixture:bay"][0].mesh;
    assert_ne!(body(0), body(1));
}

#[test]
fn a_quantised_vertex_is_within_one_quantum_of_its_source() {
    let full = baked();
    let cooked = CookedBuilding::read(&full.write_cooked(&tangents).unwrap()).unwrap();
    // The group's mesh is moved to its pivot, the centre of its bounds.
    let pivot = ((DVec3::new(100.0, 50.0, 7.0) + DVec3::new(104.0, 54.0, 7.0)) * 0.5).as_vec3();
    for (source, cooked_at) in [
        (
            &full.levels[0].parts["fixture:bay"][0].mesh,
            cooked.levels[0].parts["fixture:bay"][0].mesh,
        ),
        (
            &full.levels[0].groups[0].batches[0].mesh,
            cooked.levels[0].groups[0].batches[0].mesh,
        ),
    ] {
        let mesh = &cooked.meshes[cooked_at as usize];
        let moved = pivot != glam::Vec3::ZERO
            && std::ptr::eq(source, &raw const full.levels[0].groups[0].batches[0].mesh);
        let [low, high] = mesh.bounds();
        let extent = [0, 1, 2].map(|a| high[a] - low[a]);
        // Every source vertex has a cooked vertex within one quantum of it.
        for p in &source.positions {
            let mut want = p.as_vec3();
            if moved {
                want -= pivot;
            }
            let best = mesh
                .positions
                .iter()
                .map(|q| {
                    (0..3)
                        .map(|a| (q[a] - want[a]).abs() / (extent[a] / 65535.0).max(1e-9))
                        .fold(0.0, f32::max)
                })
                .fold(f32::INFINITY, f32::min);
            assert!(best <= 1.0, "a vertex is {best} quanta from the source");
        }
        // A flat quad faces +Z with the tangent along +X (UV u runs along x).
        for ((n, t), uv) in mesh.normals.iter().zip(&mesh.tangents).zip(&mesh.uvs) {
            assert!(angle(*n, [0.0, 0.0, 1.0]) < 0.01, "normal {n:?}");
            assert!(
                angle([t[0], t[1], t[2]], [1.0, 0.0, 0.0]) < 1.0,
                "tangent {t:?}"
            );
            assert_eq!(t[3].abs(), 1.0);
            assert!(uv.iter().all(|c| c.is_finite()));
        }
        assert!(matches!(mesh.indices, CookedIndices::U16(_)));
    }
}

#[test]
fn the_cut_flag_survives_as_a_vertex_stream() {
    let full = baked();
    let cooked = CookedBuilding::read(&full.write_cooked(&tangents).unwrap()).unwrap();
    let body = &cooked.meshes[cooked.levels[0].parts["fixture:bay"][0].mesh as usize];
    let cut = body
        .cut
        .as_ref()
        .expect("a mesh with cut faces has the stream");
    assert_eq!(cut.len(), body.positions.len());
    assert!(cut.iter().any(|c| c[0] == 1.0) && cut.iter().any(|c| c[0] == 0.0));
    let trim = &cooked.meshes[cooked.levels[0].parts["fixture:bay"][1].mesh as usize];
    assert!(trim.cut.is_none(), "an uncut mesh costs no stream");
}

#[test]
fn a_big_mesh_gets_wide_indices() {
    let mesh = grid(260, 100.0, DVec3::new(-50.0, -50.0, 0.0), 0);
    assert!(mesh.positions.len() > 65_535);
    let record = encode_mesh(&mesh, [0.0; 3], &tangents).expect("encodes");
    let back = decode_mesh(&record).expect("decodes");
    assert!(matches!(back.indices, CookedIndices::U32(_)));
    assert_eq!(back.positions.len(), mesh.positions.len());
    assert_eq!(back.indices.len(), mesh.indices.len());
}

#[test]
fn the_cooked_record_is_far_smaller_than_the_full_one() {
    let mesh = grid(60, 30.0, DVec3::ZERO, 0);
    let full = mesh.positions.len() * 32 + mesh.indices.len() * 4 + mesh.sources.len() * 8;
    let record = encode_mesh(&mesh, [0.0; 3], &tangents).unwrap();
    assert!(record.len() * 4 < full, "{} against {full}", record.len());
}

#[test]
fn version_one_still_reads_and_the_readers_say_which_they_are() {
    let full = baked();
    let v1 = full.write().expect("writes");
    let v2 = full.write_cooked(&tangents).expect("cooks");
    assert!(BakedBuilding::read(&v1).is_ok());
    assert!(matches!(
        BakedBuilding::read(&v2),
        Err(BakedError::Version(4))
    ));
    assert!(matches!(
        CookedBuilding::read(&v1),
        Err(BakedError::Version(1))
    ));
    assert!(v2.len() < v1.len());
}

#[test]
fn a_truncated_cooked_file_is_refused_everywhere() {
    let bytes = baked().write_cooked(&tangents).unwrap();
    for cut in (0..bytes.len()).step_by(37) {
        assert!(CookedBuilding::read(&bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn the_octahedral_normal_is_within_a_hundredth_of_a_degree() {
    let mut state = 0x9E37_79B9_u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    };
    for _ in 0..2000 {
        let v = glam::Vec3::new(next(), next(), next()).normalize_or_zero();
        if v == glam::Vec3::ZERO {
            continue;
        }
        // A mesh of one triangle whose normal is v, read back.
        let mut mesh = TriangleMesh::default();
        let points = [DVec3::ZERO, DVec3::X, DVec3::Y];
        mesh.push_triangle(
            points,
            [v.as_dvec3(); 3],
            points.map(|p| [p.x, p.y]),
            FaceSource::BODY,
        );
        let back = decode_mesh(&encode_mesh(&mesh, [0.0; 3], &tangents).unwrap()).unwrap();
        for n in &back.normals {
            assert!(angle(*n, v.to_array()) < 0.01, "{v:?} read back as {n:?}");
        }
    }
}

#[test]
fn cooked_meshes_and_props_carry_vertex_colors_attributes_and_colliders() {
    use ashlar::VertexData;
    use ashlar::prop::{Prop, PropCollider, PropLevel, PropPiece};

    let mut mesh = grid(1, 1.0, DVec3::ZERO, 0);
    let n = mesh.positions.len();
    mesh.colors = Some((0..n).map(|i| [i as f32 * 0.1, 0.5, 0.25, 1.0]).collect());
    mesh.attributes.insert(
        "wind_pivot".into(),
        VertexData::F32x3((0..n).map(|i| [0.0, i as f32, 1.0]).collect()),
    );
    let count = u32::try_from(n).unwrap();
    mesh.attributes
        .insert("branch_id".into(), VertexData::U32((0..count).collect()));

    let prop = Prop::new(
        "fixture:oak",
        vec![PropLevel {
            until: None,
            cast_shadows: false,
            pieces: vec![PropPiece {
                mesh: mesh.clone(),
                material: "fixture:bark".into(),
            }],
            impostor: None,
        }],
        vec![PropCollider::Cylinder {
            base: DVec3::ZERO,
            height: 2.0,
            radius: 0.4,
        }],
    );

    let bytes = prop.write_cooked(&tangents).expect("prop cooks");
    assert!(CookedBuilding::is_cooked(&bytes));
    let cooked = CookedBuilding::read(&bytes).expect("cooked prop reads");
    assert_eq!(cooked.id, "fixture:oak");
    assert!(!cooked.levels[0].cast_shadows);
    assert_eq!(cooked.triangles(), vec![2]);
    assert_eq!(cooked.root_colliders, prop.colliders);
    assert_eq!(cooked.bound_slots().count(), 1);
    let decoded = &cooked.meshes[0];
    assert!(decoded.colors.is_some());
    assert_eq!(
        decoded.colors.as_ref().unwrap().len(),
        decoded.positions.len()
    );
    assert_eq!(decoded.attributes.len(), 2);
}

#[test]
fn a_cooked_piece_names_what_it_is_a_piece_of() {
    let cooked = CookedBuilding::read(&baked().write_cooked(&tangents).unwrap()).unwrap();
    let origins: Vec<_> = cooked.pieces(0).map(|p| p.origin).collect();
    assert!(matches!(
        origins[0],
        PieceOrigin::Group {
            group: "fixture:row",
            batch: 0
        }
    ));
    assert!(
        origins[1..]
            .iter()
            .all(|o| matches!(o, PieceOrigin::Element { .. }))
    );
}

#[test]
fn gltf_mounts_resolve_part_and_building_sockets_into_cooked_files() {
    use ashlar::{GltfMount, Socket};

    let bay = Part::builder("fixture:mounted_bay")
        .element(Element::new(
            "body",
            Geometry::cuboid([2.0, 3.0, 0.2]),
            "wall",
        ))
        .socket(Socket::new(" sconce ".trim(), Pose::at([1.0, 2.0, 0.2])))
        .mount(
            GltfMount::new("lamp", "models/wall_lamp.glb#Scene0")
                .on_socket("sconce")
                .scaled(1.25),
        )
        .build()
        .expect("valid part with mount");

    let bldg = Building::builder("fixture:mounted")
        .part(bay)
        .instance(Instance::new("east", "fixture:mounted_bay").placed(Pose::at([4.0, 0.0, 0.0])))
        .mount(
            GltfMount::new("statue", "models/statue.glb#Scene0")
                .on_socket("east:sconce")
                .placed(Pose::at([0.0, 0.0, 1.5])),
        )
        .material("wall", "fixture:plaster")
        .build()
        .expect("valid building with mounts");

    let resolved = bldg.gltf_mounts();
    assert_eq!(resolved.len(), 2);
    assert_eq!(resolved[0].id, "east/lamp");
    assert!(
        resolved[0]
            .pose
            .translation
            .abs_diff_eq(DVec3::new(5.0, 2.0, 0.2), 1e-9)
    );
    assert_eq!(resolved[0].scale, 1.25);
    assert_eq!(resolved[1].id, "statue");
    assert!(
        resolved[1]
            .pose
            .translation
            .abs_diff_eq(DVec3::new(5.0, 2.0, 1.7), 1e-9)
    );

    let level = BakedLevel {
        until: None,
        parts: BTreeMap::from([(
            "fixture:mounted_bay".to_owned(),
            vec![element("body", "wall", grid(1, 2.0, DVec3::ZERO, 0))],
        )]),
        groups: Vec::new(),
    };
    let baked = BakedBuilding::new(bldg, vec![level], BTreeMap::new(), BTreeMap::new());
    let bytes = baked.write_cooked(&tangents).expect("cooks");
    let cooked = CookedBuilding::read(&bytes).expect("reads");
    assert_eq!(cooked.mounts, resolved);
}
