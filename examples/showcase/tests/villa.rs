//! End-to-end architectural tests for `Floorplan`, `Stair`, `Railing`, `Roof`
//! and `Scene::Villa`.
#![allow(
    clippy::similar_names,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "test fixtures and vertex-average statistics"
)]
use ashlar::glam::DVec3;
use ashlar::{Roof, RoofStyle, Side, Stair, ZoneId};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::{Scene, building};

#[test]
fn villa_meshes_cleanly_with_room_zones_portals_and_walkable_openings() {
    let villa = building(Scene::Villa).expect("villa recipe builds");
    assert_eq!(villa.rooms().len(), 6);

    let mesher = ManifoldMesher::default();
    let meshed = mesh_building(&villa, &mesher).expect("villa meshes cleanly");

    // Every one of the 6 rooms must produce interior-tagged pieces carrying its
    // exact `ZoneId::Room(...)` for portal culling.
    for room_id in ["foyer", "living", "kitchen", "gallery", "master", "study"] {
        let target = ZoneId::Room(room_id.into());
        let room_pieces: Vec<_> = meshed
            .pieces()
            .filter(|piece| piece.zone == &target)
            .collect();
        assert!(
            !room_pieces.is_empty(),
            "room {room_id} must own ZoneId::Room geometry batches"
        );
        for piece in room_pieces {
            assert_eq!(
                piece.side,
                Side::Interior,
                "ZoneId::Room({room_id}) piece must be Side::Interior"
            );
        }
    }

    // All 7 doorways + 13 windows = 20 portals published in building space.
    let portals = meshed.portals();
    assert_eq!(portals.len(), 20);
    for door_id in [
        "front-door",
        "garden-door",
        "door-foyer-living",
        "door-foyer-kitchen",
        "door-living-kitchen",
        "door-gallery-master",
        "door-gallery-study",
    ] {
        assert!(
            portals.iter().any(|p| p.id == door_id),
            "missing doorway portal {door_id}"
        );
    }

    // Walkability check 1: no collider AABB may obstruct the clear walkthrough
    // probe at chest height (`1.1 m` above storey floor) at the centre of any doorway!
    let colliders = meshed.colliders();
    assert!(!colliders.is_empty());

    let door_probes = [
        ("front-door", DVec3::new(2.45, 0.20 + 1.1, -0.14)),
        ("garden-door", DVec3::new(2.45, 0.20 + 1.1, 7.5 + 0.14)),
        ("door-foyer-living", DVec3::new(4.5, 0.20 + 1.1, 2.25)),
        ("door-foyer-kitchen", DVec3::new(4.5, 0.20 + 1.1, 6.0)),
        ("door-living-kitchen", DVec3::new(7.5, 0.20 + 1.1, 4.5)),
        ("door-gallery-master", DVec3::new(4.5, 3.40 + 1.1, 2.25)),
        ("door-gallery-study", DVec3::new(4.5, 3.40 + 1.1, 6.0)),
    ];

    for (name, probe) in door_probes {
        for col in &colliders {
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for &v in &col.solid.vertices {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let inside = (0..3).all(|a| probe[a] >= lo[a] && probe[a] <= hi[a]);
            assert!(
                !inside,
                "doorway {name} at {probe} is blocked by collider {}:{} ({lo}..{hi})",
                col.instance, col.element
            );
        }
    }

    // Walkability check 2: the upper stairwell cutout must be open at slab
    // elevation `Y = 3.30 m` (midway inside the `3.20..3.40` upper floor slab)
    // above the middle of the staircase so a player walking up the stairs is
    // never blocked by the upper floor slab!
    let stair_headroom_probe = DVec3::new(0.90, 3.30, 3.00);
    for col in &colliders {
        if col.instance.starts_with("floor_upper") {
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for &v in &col.solid.vertices {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let inside = (0..3)
                .all(|a| stair_headroom_probe[a] >= lo[a] && stair_headroom_probe[a] <= hi[a]);
            assert!(
                !inside,
                "stairwell cutout blocked by upper slab collider {}:{}",
                col.instance, col.element
            );
        }
    }
}

#[test]
fn all_stair_shapes_and_roof_styles_mesh_watertight() {
    let mesher = ManifoldMesher::default();

    let stairs = [
        Stair::straight("test:straight", 3.0, 1.0)
            .build()
            .expect("straight"),
        Stair::l_landing("test:l", 3.2, 1.0, 9)
            .build()
            .expect("l_landing"),
        Stair::u_switchback("test:u", 3.4, 1.0, 0.16)
            .build()
            .expect("u_switchback"),
    ];
    let roofs = [
        Roof::new(
            "test:gable-x",
            RoofStyle::Gable {
                ridge_along_x: true,
            },
            [8.0, 6.0],
            2.0,
        )
        .build()
        .expect("gable x"),
        Roof::new(
            "test:gable-z",
            RoofStyle::Gable {
                ridge_along_x: false,
            },
            [6.0, 8.0],
            2.0,
        )
        .build()
        .expect("gable z"),
        Roof::new("test:hip", RoofStyle::Hip, [9.0, 6.5], 2.1)
            .build()
            .expect("hip"),
        Roof::new("test:shed", RoofStyle::Shed, [7.0, 5.0], 1.6)
            .build()
            .expect("shed"),
        Roof::new(
            "test:mansard",
            RoofStyle::Mansard {
                curb_inset: 0.9,
                curb_height_ratio: 0.72,
            },
            [8.5, 6.5],
            2.4,
        )
        .build()
        .expect("mansard"),
    ];

    let mut b = ashlar::Building::builder("test:arch-gallery")
        .material("floor", "test:oak")
        .material("trim", "test:trim")
        .material("metal", "test:metal")
        .material("roof", "test:roof")
        .material("facade", "test:wall");

    for (idx, part) in stairs.into_iter().chain(roofs).enumerate() {
        let id = part.id.clone();
        b = b.part(part).instance(
            ashlar::Instance::new(format!("inst_{idx}"), id).placed(ashlar::Pose::at([
                f64::from(idx as u32) * 14.0,
                0.0,
                0.0,
            ])),
        );
    }

    let built = b.build().expect("arch gallery builds");
    let meshed = mesh_building(&built, &mesher).expect("arch gallery meshes");
    assert!(meshed.pieces().count() >= 20);
    assert!(meshed.colliders().len() >= 8);
}

#[test]
fn cooked_villa_bakes_dual_ao_sky_visibility_and_curvature() {
    let villa = building(Scene::Villa).expect("villa builds");
    let baked = ashlar_manifold::bake(
        &villa,
        &[
            ashlar::LodPolicy::full(Some(80.0)),
            ashlar::LodPolicy::full(None),
        ],
        &ManifoldMesher::default(),
    )
    .expect("villa bakes");
    let cooked_bytes = baked
        .write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
        .expect("villa cooks");
    let cooked = ashlar::CookedBuilding::read(&cooked_bytes).expect("cooked villa reads");

    // Exterior roof piece should have high average sky visibility, whereas
    // interior ceiling pieces (`ZoneId::Room(...)`) must have near-zero sky
    // visibility so outdoor IBL never leaks into enclosed rooms!
    let mut roof_sky_sum = 0u64;
    let mut roof_verts = 0u64;
    let mut ceiling_sky_sum = 0u64;
    let mut ceiling_verts = 0u64;

    for piece in cooked.pieces(0) {
        let cm = &cooked.meshes[piece.mesh as usize];
        assert_eq!(cm.oct_frames.len(), cm.positions.len());
        assert_eq!(cm.surface_data.len(), cm.positions.len());

        if piece.binding.material == "library:clay-roof-tiles" {
            for s in &cm.surface_data {
                roof_sky_sum += u64::from(s[1]);
                roof_verts += 1;
            }
        }
        if matches!(piece.zone, ZoneId::Room(_))
            && matches!(
                piece.origin,
                ashlar::PieceOrigin::Element {
                    element: "ceiling",
                    ..
                }
            )
        {
            for s in &cm.surface_data {
                ceiling_sky_sum += u64::from(s[1]);
                ceiling_verts += 1;
            }
        }
    }

    assert!(roof_verts > 0 && ceiling_verts > 0);
    let roof_sky_avg = roof_sky_sum as f64 / roof_verts as f64;
    let ceiling_sky_avg = ceiling_sky_sum as f64 / ceiling_verts as f64;
    assert!(
        roof_sky_avg > 150.0,
        "outdoor roof must see open sky (avg = {roof_sky_avg:.1}/255)"
    );
    assert!(
        ceiling_sky_avg < 25.0,
        "indoor room ceilings must block outdoor sky dome (avg = {ceiling_sky_avg:.1}/255)"
    );
}

#[test]
fn timber_cottage_meshes_with_walkable_doors_furnishings_and_lod_culling() {
    let cottage = building(Scene::TimberCottage).expect("timber cottage builds");
    assert_eq!(cottage.rooms().len(), 6);

    let mesher = ManifoldMesher::default();
    let meshed = mesh_building(&cottage, &mesher).expect("timber cottage meshes");

    for room_id in ["hall", "parlour", "pantry", "landing", "chamber", "garret"] {
        let target = ZoneId::Room(room_id.into());
        let room_pieces: Vec<_> = meshed
            .pieces()
            .filter(|piece| piece.zone == &target)
            .collect();
        assert!(
            !room_pieces.is_empty(),
            "cottage room {room_id} must own ZoneId::Room geometry"
        );
        assert!(room_pieces.iter().all(|p| p.side == Side::Interior));
    }

    // Verify all 7 doorway portals remain completely clear of wall and furniture colliders!
    let colliders = meshed.colliders();
    let door_probes = [
        ("front-door", DVec3::new(2.30, 0.22 + 1.1, -0.13)),
        ("back-door", DVec3::new(3.60, 0.22 + 1.1, 7.0 + 0.13)),
        ("door-hall-parlour", DVec3::new(5.40, 0.22 + 1.1, 2.10)),
        ("door-hall-pantry", DVec3::new(5.40, 0.22 + 1.1, 5.60)),
        ("door-parlour-pantry", DVec3::new(7.50, 0.22 + 1.1, 4.20)),
        ("door-landing-chamber", DVec3::new(4.50, 3.27 + 1.1, 2.10)),
        ("door-landing-garret", DVec3::new(4.50, 3.27 + 1.1, 5.60)),
    ];
    for (name, probe) in door_probes {
        for col in &colliders {
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for &v in &col.solid.vertices {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let inside = (0..3).all(|a| probe[a] >= lo[a] && probe[a] <= hi[a]);
            assert!(
                !inside,
                "cottage doorway {name} at {probe} blocked by {}:{} ({lo}..{hi})",
                col.instance, col.element
            );
        }
    }

    // Verify coarse LODs cull all `.interior()` furniture and room surfaces!
    let baked = ashlar_manifold::bake(&cottage, &ashlar::LodPolicy::ladder(), &mesher)
        .expect("cottage bakes down LOD ladder");
    let tris = baked.triangles();
    assert!(
        tris[0] > tris[1] && tris[1] > tris[2],
        "cottage LOD tris: {tris:?}"
    );
    for level in &baked.levels[1..] {
        for group in &level.groups {
            assert!(
                group.batches.iter().all(|b| b.side == Side::Exterior),
                "coarse LOD group {} kept interior batch",
                group.id
            );
        }
    }
}

#[test]
fn biome_showcase_dioramas_assemble_and_validate() {
    for (name, res) in [
        ("autumn-grove", ashlar_showcase::organic::autumn_grove()),
        ("canyon", ashlar_showcase::organic::canyon()),
        ("mediterranean", ashlar_showcase::organic::mediterranean()),
    ] {
        let scene = res.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            scene.building.recipe().instances.len() >= 10,
            "{name} expected >= 10 instances"
        );
        assert!(scene.pieces().count() >= 10, "{name} expected >= 10 pieces");
    }
    let props = ashlar_showcase::organic::timberline_props().expect("timberline props");
    assert!(props.len() >= 10);
}
