#![allow(clippy::unwrap_used, reason = "test fixtures")]
//! Conformance tests for Core Track 1 hero geometry fundamentals:
//! `Profile2D`, `Spine3D`, `Shape::Intersection`, `CapBevel` (cylinder + concave
//! extrusion with holes), `Shape::Loft`, `Shape::Deform` (`Taper`, `Twist`,
//! `Bend`, `SculptWobble`), `Geometry::chain_along`, CSG-preserved `Intrinsic` /
//! `TrimBand` UVs, `UvTransform`, `MeshedBuilding::pick_ray`, and `CachedMesher`.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use ashlar::{
    ArchStyle, Axis, Building, BuildingRecipe, CapBevel, Corner2D, Element, FaceOrigin, Geometry,
    GeometryMesher, Instance, LodPolicy, LoftStation, Part, Pose, Profile2D, Spine3D, TriangleMesh,
    UvMode, UvTransform,
    glam::{DQuat, DVec3},
};
use ashlar_manifold::{CachedMesher, ManifoldMesher, mesh_building};

fn eval_unwelded(geometry: &Geometry) -> TriangleMesh {
    let mut mesh = ManifoldMesher::default().mesh(geometry).expect("meshes");
    assert!(mesh.is_consistent());
    mesh.unweld();
    mesh
}

fn volume(mesh: &TriangleMesh) -> f64 {
    mesh.triangles()
        .map(|[a, b, c]| a.dot(b.cross(c)) / 6.0)
        .sum()
}

fn assert_closed_manifold(mesh: &TriangleMesh) {
    let mut copy = mesh.clone();
    copy.unweld();
    let mut edges = BTreeMap::new();
    let key = |p: DVec3| p.to_array().map(|v| if v == 0.0 { 0 } else { v.to_bits() });
    for tri in copy.positions.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let ka = key(tri[a]);
            let kb = key(tri[b]);
            let entry = edges.entry((ka.min(kb), ka.max(kb))).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += if ka < kb { 1 } else { -1 };
        }
    }
    assert!(
        !edges.is_empty() && edges.values().all(|&e| e == (2, 0)),
        "expected closed 2-manifold surface; non-(2,0) edges: {}",
        edges.values().filter(|&&e| e != (2, 0)).count()
    );
    assert_eq!(copy.positions.len(), copy.normals.len());
    assert_eq!(copy.positions.len(), copy.uvs.len());
    assert!(copy.uvs.iter().flatten().all(|v| v.is_finite()));
    for (tri, norms) in copy
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .zip(copy.normals.as_chunks::<3>().0)
    {
        let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]).normalize();
        for &sn in norms {
            assert!((sn.length() - 1.0).abs() < 1e-6);
            assert!(n.dot(sn) > 0.0, "inward shading normal {sn:?} vs {n:?}");
        }
    }
}

#[test]
fn gothic_groin_vault_intersection_and_pointed_arch_profiles_are_closed_and_roundtrip_ron() {
    // Two perpendicular pointed barrel vaults intersected to form a Gothic groin vault!
    let arch = Profile2D::arch(4.0, 1.2, 2.6, ArchStyle::Pointed, 16);
    let vault_z = Geometry::extrude_profile(arch.clone(), 4.4)
        .placed(Pose::at([0.0, 0.0, -2.2]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    let vault_x = Geometry::extrude_profile(arch, 4.4).placed(
        Pose::at([-2.2, 0.0, 0.0])
            .rotated(DQuat::from_rotation_y(FRAC_PI_2) * DQuat::from_rotation_x(FRAC_PI_2)),
    );
    // Subtract a thinner inner groin vault to leave a vaulted stone shell!
    let inner_arch = Profile2D::arch(3.4, 1.2, 2.2, ArchStyle::Pointed, 16);
    let inner_z = Geometry::extrude_profile(inner_arch.clone(), 5.0)
        .placed(Pose::at([0.0, -0.1, -2.5]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    let inner_x = Geometry::extrude_profile(inner_arch, 5.0).placed(
        Pose::at([-2.5, -0.1, 0.0])
            .rotated(DQuat::from_rotation_y(FRAC_PI_2) * DQuat::from_rotation_x(FRAC_PI_2)),
    );
    let groin_shell = vault_z
        .intersect(vault_x)
        .subtract(inner_z.intersect(inner_x));

    let mesh = eval_unwelded(&groin_shell);
    assert_closed_manifold(&mesh);
    assert!(volume(&mesh) > 1.0);

    // Full BuildingRecipe RON round-trip and LOD simplification check.
    let part = Part::builder("test:groin_vault")
        .element(Element::new("vault", groin_shell, "stone"))
        .build()
        .unwrap();
    let building = Building::builder("test:chapel")
        .part(part)
        .instance(Instance::new("bay-0", "test:groin_vault"))
        .material("stone", "test:limestone")
        .build()
        .unwrap();
    let ron_text = ron::to_string(building.recipe()).unwrap();
    let reparsed: BuildingRecipe = ron::from_str(&ron_text).unwrap();
    assert_eq!(&reparsed, building.recipe());

    let coarse = building
        .simplified(&LodPolicy {
            min_feature: 0.5,
            segment_scale: 0.5,
            ..LodPolicy::default()
        })
        .unwrap()
        .expect("vault survives coarse LOD without expanding");
    let coarse_meshed = mesh_building(&coarse, &ManifoldMesher::default()).unwrap();
    assert_closed_manifold(&coarse_meshed.parts["test:groin_vault"][0].mesh);
}

#[test]
fn cap_bevels_on_cylinders_and_concave_holed_extrusions_are_watertight() {
    let coin = Geometry::beveled_cylinder(0.6, 0.25, 32, CapBevel::fillet(0.05, 4));
    let coin_mesh = eval_unwelded(&coin);
    assert_closed_manifold(&coin_mesh);
    let full_cyl_vol = std::f64::consts::PI * 0.6 * 0.6 * 0.25;
    let coin_vol = volume(&coin_mesh);
    assert!(
        coin_vol > full_cyl_vol * 0.85 && coin_vol < full_cyl_vol,
        "filleted cylinder volume {coin_vol} should be slightly less than {full_cyl_vol}"
    );

    // Concave L-shaped stone slab with an interior hole AND filleted top/bottom cap bevels!
    let l_slab = Profile2D::corners([
        Corner2D::sharp([0.0, 0.0]),
        Corner2D::fillet([3.0, 0.0], 0.2, 4),
        Corner2D::sharp([3.0, 1.4]),
        Corner2D::fillet([1.4, 1.4], 0.15, 4),
        Corner2D::sharp([1.4, 3.0]),
        Corner2D::chamfer([0.0, 3.0], 0.2),
    ])
    .with_hole(Profile2D::circle(0.28, 16).translated([0.7, 0.7]));

    let beveled_slab =
        Geometry::extrude_profile(l_slab, 0.4).with_cap_bevel(CapBevel::fillet(0.04, 3));
    let slab_mesh = eval_unwelded(&beveled_slab);
    assert_closed_manifold(&slab_mesh);
    assert!(volume(&slab_mesh) > 1.5);
    assert!(
        slab_mesh.cut_faces().all(|c| !c),
        "cap bevel belongs to the primitive's own body, not a Difference cutter"
    );
}

#[test]
fn multi_station_loft_participates_in_csg_booleans_and_stays_closed() {
    // Boat hull / forged blade loft sliced with a socket mortise subtraction!
    let loft = Geometry::loft([
        LoftStation::at_z(-1.5, Profile2D::rounded_rect([0.3, 0.4], 0.05, 3)),
        LoftStation::at_z(0.0, Profile2D::rounded_rect([1.2, 0.7], 0.18, 5)),
        LoftStation::at_z(
            1.5,
            Profile2D::corners([
                Corner2D::sharp([-0.08, -0.35]),
                Corner2D::sharp([0.08, -0.35]),
                Corner2D::fillet([0.12, 0.35], 0.03, 3),
                Corner2D::fillet([-0.12, 0.35], 0.03, 3),
            ]),
        ),
    ])
    .subtract(Geometry::cuboid([0.5, 0.4, 1.2]).placed(Pose::at([-0.25, 0.05, -0.6])));

    let mesh = eval_unwelded(&loft);
    assert_closed_manifold(&mesh);
    assert!(mesh.cut_faces().any(|c| c), "mortise cut faces preserved");
}

#[test]
fn spatial_deformers_and_catenary_chain_links_produce_closed_manifolds() {
    let beam = Geometry::cuboid([0.24, 2.4, 0.24]).placed(Pose::at([-0.12, 0.0, -0.12]));
    let twisted = beam.clone().twisted(Axis::Y, [0.0, 2.4], 90.0, 0.08);
    let bent = beam.clone().bent(Axis::Y, Axis::X, [0.0, 2.4], 60.0, 0.08);
    let tapered_hewn = beam
        .tapered(Axis::Y, [0.0, 2.4], [1.2, 1.2], [0.65, 0.65], 0.08)
        .sculpt_wobble(0.012, 3.0, 42, 0.08);

    for deformed in [&twisted, &bent, &tapered_hewn] {
        let m = eval_unwelded(deformed);
        assert_closed_manifold(&m);
        assert!(volume(&m) > 0.05);
    }

    let chain = Geometry::chain_along(
        &Spine3D::catenary([0.0, 2.0, 0.0], [3.0, 1.6, 0.5], 0.65, 24),
        0.22,
        0.13,
        0.028,
        10,
    )
    .expect("valid catenary chain");
    let chain_mesh = eval_unwelded(&chain);
    assert_closed_manifold(&chain_mesh);
    assert!(volume(&chain_mesh) > 0.001);
}

/// The intrinsic UV the welded `mesh` gives the surface point `point` on a
/// face turned towards `normal`, interpolated over the triangle that holds it.
fn uv_at(mesh: &TriangleMesh, point: DVec3, normal: DVec3) -> Option<[f64; 2]> {
    for corners in mesh.corners() {
        let [pa, pb, pc] = corners.map(|i| mesh.positions[i]);
        let Some(face) = (pb - pa).cross(pc - pa).try_normalize() else {
            continue;
        };
        if face.dot(normal) < 0.999 || (point - pa).dot(face).abs() > 1e-7 {
            continue;
        }
        // Barycentric weights in the triangle's plane.
        let (e1, e2, rel) = (pb - pa, pc - pa, point - pa);
        let (d11, d12, d22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
        let (r1, r2) = (rel.dot(e1), rel.dot(e2));
        let denom = d11 * d22 - d12 * d12;
        let wb = (d22 * r1 - d12 * r2) / denom;
        let wc = (d11 * r2 - d12 * r1) / denom;
        let wa = 1.0 - wb - wc;
        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
            continue;
        }
        let [ua, ub, uc] = corners.map(|i| mesh.uvs[i]);
        return Some([
            ua[0] * wa + ub[0] * wb + uc[0] * wc,
            ua[1] * wa + ub[1] * wb + uc[1] * wc,
        ]);
    }
    None
}

#[test]
fn intrinsic_and_trimband_uvs_survive_csg_subtraction_and_merged_groups_with_uv_transform() {
    // Swept pointed arch molding cut by a keystone notch!
    let spine = Spine3D::arc_3pt([-1.5, 0.0, 0.0], [0.0, 1.5, 0.0], [1.5, 0.0, 0.0], 20);
    let molding_profile = Profile2D::rounded_rect([0.22, 0.16], 0.03, 3);
    let molding = Geometry::sweep_curve(molding_profile, spine);
    let cut_arch = molding.clone().subtract(
        Geometry::cuboid([0.3, 0.4, 0.4])
            .placed(Pose::at([-0.15, 1.35, -0.2]))
            .cut_material("cut_stone"),
    );
    // The moulding meshed on its own carries the intrinsic UVs every
    // surviving face must keep, cut or merged.
    let alone = ManifoldMesher::default().mesh(&molding).unwrap();

    let part = Part::builder("test:arch")
        .element(
            Element::new("rib", cut_arch, "trim_stone")
                .uv(UvMode::TrimBand {
                    v_min: 0.25,
                    v_max: 0.50,
                    u_scale: 2.0,
                })
                .uv_offset([0.5, 0.0]),
        )
        .build()
        .unwrap();

    let instance_at = DVec3::new(2.0, 1.0, -0.5);
    for merged in [false, true] {
        let mut builder = Building::builder("test:arch_test")
            .part(part.clone())
            .instance(Instance::new("arch-0", "test:arch").placed(Pose::at(instance_at.to_array())))
            .material("trim_stone", "mat:trim")
            .material("cut_stone", "mat:cut");
        if merged {
            builder = builder.merged();
        }
        let building = builder.build().unwrap();
        let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();

        let trim_pieces: Vec<_> = meshed
            .pieces()
            .filter(|p| p.binding.material == "mat:trim")
            .collect();
        assert_eq!(trim_pieces.len(), 1);
        let piece = &trim_pieces[0];
        assert_ne!(piece.mesh.uvs, [] as [[f64; 2]; 0]);

        // Every corner maps through the band exactly as the moulding alone
        // maps there: `u = 2 s + 0.5`, `v = 0.25 + 0.25 t`, with `t` read
        // modulo one turn because a corner on the profile's seam is both 0
        // and 1.
        let mut compared = 0;
        for corners in piece.mesh.corners() {
            let points = corners.map(|i| piece.pose.transform_point(piece.mesh.positions[i]));
            let normal = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize();
            for (i, point) in corners.into_iter().zip(points) {
                let [arc, perimeter] = uv_at(&alone, point - instance_at, normal)
                    .unwrap_or_else(|| panic!("merged={merged}: {point} is not on the moulding"));
                let [got_u, got_v] = piece.mesh.uvs[i];
                assert!(
                    (got_u - (2.0 * arc + 0.5)).abs() < 1e-6,
                    "merged={merged}: U {got_u} at {point}, expected {}",
                    2.0 * arc + 0.5
                );
                let band = (got_v - 0.25) / 0.25 - perimeter;
                assert!(
                    (band - band.round()).abs() < 1e-6
                        && (0.25 - 1e-9..=0.5 + 1e-9).contains(&got_v),
                    "merged={merged}: V {got_v} at {point}, expected 0.25 + 0.25 * {perimeter}"
                );
                compared += 1;
            }
        }
        assert!(
            compared > 100,
            "merged={merged}: only {compared} corners compared"
        );
    }

    // Verify 90-degree UV rotation turns X-span into V-span on a beam.
    let beam_part = Part::builder("test:beam")
        .element(
            Element::new("timber", Geometry::cuboid([3.0, 0.2, 0.2]), "oak")
                .uv(UvMode::Box)
                .uv_transform(UvTransform::IDENTITY.scaled([2.0, 1.0]).rotated(90.0)),
        )
        .build()
        .unwrap();
    let beam_bldg = Building::builder("test:beam_bldg")
        .part(beam_part)
        .instance(Instance::new("b0", "test:beam"))
        .material("oak", "mat:oak")
        .build()
        .unwrap();
    let beam_meshed = mesh_building(&beam_bldg, &ManifoldMesher::default()).unwrap();
    let beam_uvs = &beam_meshed.parts["test:beam"][0].mesh.uvs;
    let v_span = beam_uvs
        .iter()
        .map(|uv| uv[1])
        .fold(f64::NEG_INFINITY, f64::max)
        - beam_uvs
            .iter()
            .map(|uv| uv[1])
            .fold(f64::INFINITY, f64::min);
    assert!(
        (v_span - 6.0).abs() < 1e-6,
        "3.0 m beam scaled 2x and rotated 90 deg should span 6.0 in V, got {v_span}"
    );
}

#[test]
fn pick_ray_and_cached_mesher_resolve_provenance_across_instanced_and_merged_buildings() {
    let wall_geom = Geometry::cuboid([4.0, 3.0, 0.4]).subtract(
        Geometry::cuboid([1.2, 2.0, 0.8])
            .placed(Pose::at([1.4, 0.2, -0.2]))
            .cut_material("reveal"),
    );
    let wall_part = Part::builder("kit:wall")
        .element(Element::new("masonry", wall_geom, "stone"))
        .element(
            Element::new(
                "lintel",
                Geometry::cuboid([1.6, 0.25, 0.46]).placed(Pose::at([1.2, 2.2, -0.03])),
                "timber",
            )
            .standalone(),
        )
        .build()
        .unwrap();

    let cache = CachedMesher::default();
    assert!(cache.is_empty());

    for merged in [false, true] {
        let mut builder = Building::builder("kit:house")
            .part(wall_part.clone())
            .instance(Instance::new("north", "kit:wall").placed(Pose::at([0.0, 0.0, 0.0])))
            .instance(Instance::new("east", "kit:wall").placed(Pose::at([5.0, 0.0, 0.0])))
            .material("stone", "mat:stone")
            .material("reveal", "mat:reveal")
            .material("timber", "mat:oak");
        if merged {
            builder = builder.merged();
        }
        let bldg = builder.build().unwrap();
        let meshed = mesh_building(&bldg, &cache).unwrap();

        // 1. Ray hitting `east` masonry body at `(5.5, 1.5, 2.0) -> -Z`.
        let hit_body = meshed
            .pick_ray(DVec3::new(5.5, 1.5, 2.0), DVec3::NEG_Z)
            .expect("hits east wall body");
        assert_eq!(hit_body.picked.instance, "east");
        assert_eq!(hit_body.picked.part, "kit:wall");
        assert_eq!(hit_body.picked.element, "masonry");
        assert_eq!(hit_body.picked.slot, "stone");
        assert_eq!(hit_body.picked.face_origin, FaceOrigin::Body);
        assert!((hit_body.point.z - 0.4).abs() < 1e-6);
        assert!(hit_body.normal.dot(DVec3::Z) > 0.99);

        // 2. Ray grazing inside `north` window opening toward `+X` jamb reveal!
        let hit_reveal = meshed
            .pick_ray(DVec3::new(2.0, 1.0, 0.2), DVec3::X)
            .expect("hits north window jamb reveal");
        assert_eq!(hit_reveal.picked.instance, "north");
        assert_eq!(hit_reveal.picked.element, "masonry");
        assert_eq!(hit_reveal.picked.slot, "reveal");
        assert_eq!(hit_reveal.picked.face_origin, FaceOrigin::Cutter(0));
        assert!((hit_reveal.point.x - 2.6).abs() < 1e-6);

        // 3. Ray hitting standalone `lintel` on `north`!
        let hit_lintel = meshed
            .pick_ray(DVec3::new(2.0, 2.32, 2.0), DVec3::NEG_Z)
            .expect("hits north lintel");
        assert_eq!(hit_lintel.picked.instance, "north");
        assert_eq!(hit_lintel.picked.element, "lintel");
        assert_eq!(hit_lintel.picked.slot, "timber");
        assert_eq!(hit_lintel.picked.face_origin, FaceOrigin::Body);
    }

    // Second pass over the same parts hit `CachedMesher` instead of re-evaluating!
    let stats = cache.stats();
    assert!(
        stats.mesh_hits >= 2 && stats.mesh_misses == 2,
        "expected 2 unique element misses and >=2 cache hits, got {stats:?}"
    );
}
