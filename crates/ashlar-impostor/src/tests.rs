use std::num::NonZeroUsize;

use ashlar::glam::DVec3;
use ashlar::{TriangleMesh, VertexData};
use ashlar_material::bake::PlaneFormat;
use ashlar_material::ktx2::{self, Supercompression};

use super::*;

/// An axis-aligned cube, `half` from its centre to each face, with a vertex
/// per face corner so every face has its own normal and UVs in metres.
fn cube(half: f64) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
        for sign in [1.0, -1.0] {
            let normal = axis * sign;
            let u = if axis == DVec3::Y {
                DVec3::X
            } else {
                DVec3::Y.cross(normal)
            };
            let v = normal.cross(u);
            let first = u32::try_from(mesh.positions.len()).expect("few vertices");
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                mesh.positions.push((normal + u * a + v * b) * half);
                mesh.normals.push(normal);
                mesh.uvs.push([(a + 1.0) * half, (b + 1.0) * half]);
            }
            mesh.indices
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    mesh
}

/// A horizontal square facing up, `half` from its centre to each edge, with
/// `u` along `+X` and `v` along `+Z`, or `u` along `-X` when `mirrored`.
fn floor(half: f64, mirrored: bool) -> TriangleMesh {
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    TriangleMesh {
        positions: corners
            .iter()
            .map(|(x, z)| DVec3::new(x * half, 0.0, z * half))
            .collect(),
        normals: vec![DVec3::Y; 4],
        uvs: corners
            .iter()
            .map(|(x, z)| {
                let u = if mirrored { 1.0 - x } else { x + 1.0 };
                [u * half, (z + 1.0) * half]
            })
            .collect(),
        // Wound so the face normal is +Y.
        indices: vec![0, 2, 1, 0, 3, 2],
        ..TriangleMesh::default()
    }
}

fn request<'a>(pieces: &'a [ImpostorPiece<'a>], frames: u32, frame_px: u32) -> ImpostorRequest<'a> {
    ImpostorRequest {
        pieces,
        frames,
        frame_px,
        hemispherical: true,
        threads: NonZeroUsize::new(2),
        grade: None,
    }
}

/// The four bytes of texel `(x, y)` of frame `(column, row)`.
fn texel(atlas: &ImpostorAtlas, map: &[u8], frame: [u32; 2], x: u32, y: u32) -> [u8; 4] {
    let px = atlas.layout.frame_px;
    let size = atlas.size() as usize;
    let at = (((frame[1] * px + y) as usize) * size + (frame[0] * px + x) as usize) * 4;
    [map[at], map[at + 1], map[at + 2], map[at + 3]]
}

#[test]
fn an_atlas_is_frames_by_frames_of_the_size_asked_for() {
    let mesh = cube(1.0);
    let material = PieceMaterial::solid([0.5, 0.5, 0.5, 1.0]);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    let atlas = bake(&request(&pieces, 4, 32)).expect("a bake");
    assert_eq!(atlas.size(), 128);
    assert_eq!(atlas.albedo.len(), 128 * 128 * 4);
    assert_eq!(atlas.normal_depth.len(), 128 * 128 * 4);
    assert_eq!((atlas.layout.frames, atlas.layout.frame_px), (4, 32));
    assert!(atlas.layout.centre.iter().all(|c| c.abs() < 1e-9));
    assert!((atlas.layout.radius - 3.0_f32.sqrt()).abs() < 1e-6);
    // Every frame has the cube in it: the sphere is sized for all of them.
    for row in 0..4 {
        for column in 0..4 {
            assert_eq!(texel(&atlas, &atlas.albedo, [column, row], 16, 16)[3], 255);
        }
    }
}

#[test]
fn a_bake_is_the_same_bytes_whatever_the_threads() {
    let mesh = cube(1.0);
    let leaf = floor(1.5, false);
    let solid = PieceMaterial::solid([0.8, 0.3, 0.1, 1.0]);
    let cut = PieceMaterial {
        base_color: checker(),
        alpha_cutoff: Some(0.5),
        double_sided: true,
        tile_metres: [0.75, 0.75],
        ..PieceMaterial::solid([0.2, 0.7, 0.2, 1.0])
    };
    let pieces = [
        ImpostorPiece {
            mesh: &mesh,
            material: &solid,
        },
        ImpostorPiece {
            mesh: &leaf,
            material: &cut,
        },
    ];
    let one = bake(&ImpostorRequest {
        threads: NonZeroUsize::new(1),
        grade: None,
        ..request(&pieces, 5, 32)
    })
    .expect("a bake");
    let many = bake(&ImpostorRequest {
        threads: NonZeroUsize::new(7),
        grade: None,
        ..request(&pieces, 5, 32)
    })
    .expect("a bake");
    let again = bake(&ImpostorRequest {
        threads: NonZeroUsize::new(7),
        grade: None,
        ..request(&pieces, 5, 32)
    })
    .expect("a bake");
    assert!(one == many, "one thread and seven disagree");
    assert!(many == again, "two runs disagree");
    assert!(one.mips() == many.mips(), "the chains disagree");
}

/// A 4x4 checker of opaque white and transparent black.
fn checker() -> Rgba8 {
    let mut texels = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            let on = (x + y) % 2 == 0;
            texels.extend_from_slice(if on { &[255; 4] } else { &[0; 4] });
        }
    }
    Rgba8 {
        width: 4,
        height: 4,
        texels,
    }
}

#[test]
fn an_opaque_cube_from_above_fills_its_square_and_nothing_past_it() {
    let mesh = cube(1.0);
    let material = PieceMaterial::solid([0.8, 0.1, 0.1, 1.0]);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    // Three frames across puts the middle frame exactly overhead.
    let atlas = bake(&request(&pieces, 3, 32)).expect("a bake");
    let top = [1, 1];
    // The top face spans x and z in -1..1 of a sphere of radius sqrt(3):
    // texels 6.8 to 25.2 of 32, in both directions.
    let middle = texel(&atlas, &atlas.albedo, top, 16, 16);
    assert_eq!(middle[3], 255, "{middle:?}");
    for (x, y) in [(8, 8), (23, 8), (8, 23), (23, 23), (16, 8), (8, 16)] {
        assert_eq!(
            texel(&atlas, &atlas.albedo, top, x, y)[3],
            255,
            "inside at {x},{y}"
        );
    }
    // The frame's corners are outside the sphere's silhouette, and the texels
    // just off the square are outside the cube's.
    for (x, y) in [
        (0, 0),
        (31, 0),
        (0, 31),
        (31, 31),
        (4, 16),
        (16, 4),
        (27, 16),
        (16, 27),
    ] {
        assert_eq!(
            texel(&atlas, &atlas.albedo, top, x, y)[3],
            0,
            "outside at {x},{y}"
        );
    }
    // Straight up, and the top face is at y = 1 of a sphere of radius sqrt(3):
    // a depth of 0.5 - 1 / (2 sqrt 3).
    let nd = texel(&atlas, &atlas.normal_depth, top, 16, 16);
    assert!(
        nd[0].abs_diff(128) <= 1 && nd[1] == 255 && nd[2].abs_diff(128) <= 1,
        "{nd:?}"
    );
    let depth = 0.5 - 1.0 / (2.0 * 3.0_f64.sqrt());
    assert!(
        (f64::from(nd[3]) / 255.0 - depth).abs() < 1.0 / 255.0,
        "{nd:?}"
    );
    // The colour just past the edge is the cube's, spread by the padding,
    // not black.
    let padded = texel(&atlas, &atlas.albedo, top, 5, 16);
    assert_eq!(padded[3], 0);
    assert!(padded[0] > 200 && padded[1] < 120, "{padded:?}");
}

#[test]
fn a_cut_out_is_cut_and_an_opaque_piece_is_not() {
    // Left half opaque, right half clear: a 2x1 map over one repeat.
    let halves = Rgba8 {
        width: 2,
        height: 1,
        texels: vec![255, 255, 255, 255, 255, 255, 255, 0],
    };
    let mesh = floor(1.0, false);
    let cut = PieceMaterial {
        base_color: halves.clone(),
        tile_metres: [2.0, 2.0],
        alpha_cutoff: Some(0.5),
        ..PieceMaterial::solid([1.0; 4])
    };
    let opaque = PieceMaterial {
        alpha_cutoff: None,
        ..cut.clone()
    };
    let top = [1, 1];
    for (material, right) in [(&cut, 0), (&opaque, 255)] {
        let pieces = [ImpostorPiece {
            mesh: &mesh,
            material,
        }];
        let atlas = bake(&request(&pieces, 3, 32)).expect("a bake");
        // Overhead, right is +X: x = -0.5 is texel 10 and x = +0.5 texel 21
        // of a sphere of radius sqrt(2).
        assert_eq!(texel(&atlas, &atlas.albedo, top, 10, 16)[3], 255);
        assert_eq!(texel(&atlas, &atlas.albedo, top, 21, 16)[3], right);
    }
    // The coverage of the cut-out is about half the opaque one.
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &cut,
    }];
    let half = bake(&request(&pieces, 3, 32))
        .expect("a bake")
        .coverage(CUTOFF);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &opaque,
    }];
    let whole = bake(&request(&pieces, 3, 32))
        .expect("a bake")
        .coverage(CUTOFF);
    assert!((half / whole - 0.5).abs() < 0.08, "{half} of {whole}");
}

#[test]
fn a_back_face_is_drawn_only_when_its_piece_has_two_sides() {
    // The floor seen from below: a full octahedral grid folds the lower
    // hemisphere into its corners, so its corner frames look up at it.
    let mesh = floor(1.0, false);
    for (double_sided, expected) in [(false, 0), (true, 255)] {
        let material = PieceMaterial {
            double_sided,
            ..PieceMaterial::solid([1.0; 4])
        };
        let pieces = [ImpostorPiece {
            mesh: &mesh,
            material: &material,
        }];
        let atlas = bake(&ImpostorRequest {
            hemispherical: false,
            ..request(&pieces, 3, 32)
        })
        .expect("a bake");
        let below = atlas.layout.frame_direction(0, 0);
        assert!(below.y < -0.5, "{below}");
        let seen = texel(&atlas, &atlas.albedo, [0, 0], 16, 16);
        assert_eq!(seen[3], expected, "double sided {double_sided}");
        if double_sided {
            // Lit as the side the camera sees: facing down.
            let nd = texel(&atlas, &atlas.normal_depth, [0, 0], 16, 16);
            assert!(nd[1] < 10, "{nd:?}");
        }
    }
    // Or with the normal as the mesh has it, for a crown of leaf cards.
    let kept = PieceMaterial {
        double_sided: true,
        back_normal: BackNormal::Keep,
        ..PieceMaterial::solid([1.0; 4])
    };
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &kept,
    }];
    let atlas = bake(&ImpostorRequest {
        hemispherical: false,
        ..request(&pieces, 3, 32)
    })
    .expect("a bake");
    assert_eq!(texel(&atlas, &atlas.normal_depth, [0, 0], 16, 16)[1], 255);
}

#[test]
fn a_normal_map_tilts_along_the_uv_gradient_it_was_drawn_on() {
    // A map leaning towards +U by thirty degrees, and one leaning towards +V.
    let lean = |rgb: [u8; 3]| Rgba8 {
        width: 1,
        height: 1,
        texels: vec![rgb[0], rgb[1], rgb[2], 255],
    };
    let towards_u = lean([191, 128, 238]);
    let towards_v = lean([128, 191, 238]);
    let top = [1, 1];
    let tilt = |mesh: &TriangleMesh, map: &Rgba8| {
        let material = PieceMaterial {
            normal: Some(map.clone()),
            ..PieceMaterial::solid([1.0; 4])
        };
        let pieces = [ImpostorPiece {
            mesh,
            material: &material,
        }];
        let atlas = bake(&request(&pieces, 3, 32)).expect("a bake");
        let nd = texel(&atlas, &atlas.normal_depth, top, 16, 16);
        [
            f64::from(nd[0]) / 255.0 * 2.0 - 1.0,
            f64::from(nd[1]) / 255.0 * 2.0 - 1.0,
            f64::from(nd[2]) / 255.0 * 2.0 - 1.0,
        ]
    };
    let plain = floor(1.0, false);
    let mirrored = floor(1.0, true);
    let along_u = tilt(&plain, &towards_u);
    assert!(
        (along_u[0] - 0.5).abs() < 0.03 && along_u[2].abs() < 0.03,
        "{along_u:?}"
    );
    let mirrored_u = tilt(&mirrored, &towards_u);
    assert!((mirrored_u[0] + 0.5).abs() < 0.03, "{mirrored_u:?}");
    // `v` runs along +Z here, and green is +V.
    let along_v = tilt(&plain, &towards_v);
    assert!(
        (along_v[2] - 0.5).abs() < 0.03 && along_v[0].abs() < 0.03,
        "{along_v:?}"
    );
}

#[test]
fn the_chain_halves_to_the_smallest_frame_and_keeps_coverage() {
    let mesh = floor(1.0, false);
    let material = PieceMaterial {
        base_color: checker(),
        tile_metres: [0.5, 0.5],
        alpha_cutoff: Some(0.5),
        double_sided: true,
        ..PieceMaterial::solid([0.3, 0.6, 0.2, 1.0])
    };
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    let atlas = bake(&request(&pieces, 4, 64)).expect("a bake");
    let maps = atlas.mips();
    // 64, 32, 16, 8, 4 texels a frame.
    assert_eq!(maps.albedo.mips.len(), 5);
    assert_eq!(maps.normal_depth.mips.len(), 5);
    assert_eq!(maps.albedo.format, PlaneFormat::Rgba8Srgb);
    assert_eq!(maps.normal_depth.format, PlaneFormat::Rgba8Unorm);
    assert_eq!(maps.albedo.mips[0], atlas.albedo);
    for (level, bytes) in maps.albedo.mips.iter().enumerate() {
        let size = 256 >> level;
        assert_eq!(bytes.len(), size * size * 4, "level {level}");
    }
    let target = atlas.coverage(CUTOFF);
    for (level, bytes) in maps.albedo.mips.iter().enumerate().take(4) {
        let coverage = mips::coverage_of(bytes, CUTOFF);
        assert!(
            (coverage - target).abs() <= target * 0.1,
            "level {level} covers {coverage} against {target}"
        );
    }
}

#[test]
fn both_maps_are_ktx2_files_a_loader_reads() {
    let mesh = cube(0.5);
    let material = PieceMaterial::solid([0.5, 0.5, 0.5, 1.0]);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    let atlas = bake(&request(&pieces, 6, 16)).expect("a bake");
    let files = atlas.ktx2(Supercompression::None).expect("two files");
    for (bytes, format) in [
        (&files.albedo, PlaneFormat::Rgba8Srgb),
        (&files.normal_depth, PlaneFormat::Rgba8Unorm),
    ] {
        let info = ktx2::inspect(bytes).expect("a KTX2 file");
        assert_eq!((info.width, info.height, info.levels), (96, 96, 3));
        assert_eq!(info.plane_format(), Some(format));
        let reader = ::ktx2::Reader::new(bytes.as_slice()).expect("parsed");
        assert_eq!(reader.header().level_count, 3);
        assert_eq!(reader.header().pixel_width, 96);
    }
}

#[cfg(feature = "zstd")]
#[test]
fn both_maps_can_be_supercompressed() {
    let mesh = cube(0.5);
    let material = PieceMaterial::solid([0.5, 0.5, 0.5, 1.0]);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    let atlas = bake(&request(&pieces, 6, 16)).expect("a bake");
    let plain = atlas.ktx2(Supercompression::None).expect("two files");
    let small = atlas.ktx2(Supercompression::Zstd).expect("two files");
    for (small, plain) in [
        (&small.albedo, &plain.albedo),
        (&small.normal_depth, &plain.normal_depth),
    ] {
        let info = ktx2::inspect(small).expect("a KTX2 file");
        assert_eq!(info.supercompression, ktx2::ZSTD_SCHEME);
        assert_eq!(info.levels, 3);
        assert!(small.len() < plain.len());
    }
}

#[test]
fn a_malformed_request_is_refused_before_anything_is_drawn() {
    let mesh = cube(1.0);
    let material = PieceMaterial::solid([1.0; 4]);
    let pieces = [ImpostorPiece {
        mesh: &mesh,
        material: &material,
    }];
    assert_eq!(
        bake(&request(&pieces, 1, 32)),
        Err(ImpostorError::Frames(1))
    );
    assert_eq!(
        bake(&request(&pieces, 4, 48)),
        Err(ImpostorError::FramePx(48))
    );
    assert_eq!(
        bake(&request(&pieces, 64, 512)),
        Err(ImpostorError::Atlas(32768))
    );
    assert_eq!(bake(&request(&[], 4, 32)), Err(ImpostorError::Empty));
    let broken = TriangleMesh {
        indices: vec![0, 1, 99],
        ..cube(1.0)
    };
    let pieces = [ImpostorPiece {
        mesh: &broken,
        material: &material,
    }];
    assert!(matches!(
        bake(&request(&pieces, 4, 32)),
        Err(ImpostorError::Piece { piece: 0, .. })
    ));
}

/// A tree-like prop of about fifteen thousand triangles: a trunk cylinder and
/// several thousand cut-out leaf cards. `cargo test --release -p
/// ashlar-impostor -- --ignored --nocapture` prints how long a 12x12 bake at
/// 256 texels a frame takes.
#[test]
#[ignore = "a timing, not a check"]
fn bake_time_for_fifteen_thousand_triangles() {
    let (trunk, leaves) = tree();
    let bark = PieceMaterial::solid([0.25, 0.16, 0.1, 1.0]);
    let leaf = PieceMaterial {
        base_color: checker(),
        tile_metres: [0.2, 0.2],
        alpha_cutoff: Some(0.5),
        double_sided: true,
        ..PieceMaterial::solid([0.2, 0.5, 0.15, 1.0])
    };
    let pieces = [
        ImpostorPiece {
            mesh: &trunk,
            material: &bark,
        },
        ImpostorPiece {
            mesh: &leaves,
            material: &leaf,
        },
    ];
    let triangles = (trunk.indices.len() + leaves.indices.len()) / 3;
    let start = std::time::Instant::now();
    let atlas = bake(&ImpostorRequest {
        threads: None,
        grade: None,
        ..request(&pieces, 12, 256)
    })
    .expect("a bake");
    let baked = start.elapsed();
    let _ = atlas.mips();
    let chained = start.elapsed();
    println!(
        "{triangles} triangles, 12x12 frames of 256: bake {baked:?}, with the mip chain {chained:?}, \
         on {} threads",
        std::thread::available_parallelism().map_or(1, NonZeroUsize::get)
    );
    let one = std::time::Instant::now();
    let _ = bake(&ImpostorRequest {
        threads: NonZeroUsize::new(1),
        grade: None,
        ..request(&pieces, 12, 256)
    })
    .expect("a bake");
    println!("on one thread: {:?}", one.elapsed());
}

/// A trunk of 2560 triangles and 6250 leaf cards of two each.
#[allow(
    clippy::cast_precision_loss,
    reason = "small loop counters turned into angles and offsets"
)]
fn tree() -> (TriangleMesh, TriangleMesh) {
    let mut trunk = TriangleMesh::default();
    let (segments, rings) = (64_u32, 20_u32);
    for ring in 0..=rings {
        let y = f64::from(ring) / f64::from(rings) * 4.0;
        for segment in 0..=segments {
            let angle = f64::from(segment) / f64::from(segments) * std::f64::consts::TAU;
            let normal = DVec3::new(angle.cos(), 0.0, angle.sin());
            trunk.positions.push(normal * 0.2 + DVec3::Y * y);
            trunk.normals.push(normal);
            trunk.uvs.push([angle * 0.2, y]);
        }
    }
    let stride = segments + 1;
    for ring in 0..rings {
        for segment in 0..segments {
            let a = ring * stride + segment;
            let (b, c, d) = (a + 1, a + stride, a + stride + 1);
            trunk.indices.extend([a, c, b, b, c, d]);
        }
    }
    let mut leaves = TriangleMesh::default();
    let mut state = 0x2545_f491_u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    for _ in 0..6250 {
        let centre = DVec3::new(
            random() * 4.0 - 2.0,
            3.0 + random() * 3.0,
            random() * 4.0 - 2.0,
        );
        let angle = random() * std::f64::consts::TAU;
        let u = DVec3::new(angle.cos(), 0.0, angle.sin()) * 0.15;
        let v = DVec3::new(random() - 0.5, 1.0, random() - 0.5).normalize() * 0.15;
        let normal = u.cross(v).normalize();
        let first = u32::try_from(leaves.positions.len()).expect("few vertices");
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            leaves.positions.push(centre + u * a + v * b);
            leaves.normals.push(normal);
            leaves.uvs.push([(a + 1.0) * 0.1, (b + 1.0) * 0.1]);
        }
        leaves
            .indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    (trunk, leaves)
}

#[test]
fn a_vertex_grade_darkens_the_deep_side_and_leaves_a_plain_mesh_alone() {
    let plain = floor(1.0, false);
    let mut graded = floor(1.0, false);
    // Depth one on every vertex, curvature zero.
    graded.attributes.insert(
        "shade".to_owned(),
        VertexData::F32x4(vec![[1.0, 0.5, 0.0, 1.0]; 4]),
    );
    let mut material = PieceMaterial::solid([0.5, 0.5, 0.5, 1.0]);
    material.alpha_cutoff = Some(0.1);
    let opaque = PieceMaterial::solid([0.5, 0.5, 0.5, 1.0]);
    let bake_as = |mesh: &TriangleMesh, material: &PieceMaterial, grade| {
        let pieces = [ImpostorPiece { mesh, material }];
        let mut asked = request(&pieces, 2, 16);
        asked.grade = grade;
        bake(&asked).expect("a bake")
    };
    let bake_with = |mesh: &TriangleMesh, grade| bake_as(mesh, &material, grade);
    let grade = Some(VertexGrade {
        attribute: "shade",
        core: [0.5, 0.5, 0.5],
        lift: 0.0,
    });
    let still = bake_with(&graded, None);
    let dark = bake_with(&graded, grade);
    let unmarked = bake_with(&plain, grade);
    let at = |atlas: &ImpostorAtlas| texel(atlas, &atlas.albedo, [0, 1], 8, 8);
    assert!(
        at(&dark)[0] < at(&still)[0],
        "{:?} {:?}",
        at(&dark),
        at(&still)
    );
    assert_eq!(unmarked.albedo, bake_with(&plain, None).albedo);
    // An opaque piece (bark, rock) is left alone even with the attribute.
    assert_eq!(
        bake_as(&graded, &opaque, grade).albedo,
        bake_as(&graded, &opaque, None).albedo
    );
}
