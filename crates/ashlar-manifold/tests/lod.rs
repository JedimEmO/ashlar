//! `bake`: a building meshed once per level of a ladder.
#![allow(
    clippy::unwrap_used,
    reason = "test fixtures, where a failure is the test failing"
)]
use ashlar::{
    BakedBuilding, Building, Collision, Element, Geometry, Instance, LodPolicy, MergeGroup, Part,
    Pose, Side,
};
use ashlar_manifold::{ManifoldMesher, bake};

fn room() -> Part {
    Part::builder("test:room")
        .element(
            Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
                    Geometry::cuboid([1.0, 2.1, 0.5])
                        .placed(Pose::at([1.5, 0.0, -0.1]))
                        .portal("door"),
                ),
                "wall",
            )
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "liner",
                Geometry::cuboid([4.0, 3.0, 0.02]).placed(Pose::at([0.0, 0.0, 0.3])),
                "liner",
            )
            .interior(),
        )
        .element(Element::new(
            "column",
            Geometry::cylinder(0.3, 3.0, 48).placed(Pose::at([-1.0, 0.0, 0.0])),
            "trim",
        ))
        .build()
        .unwrap()
}

fn plain() -> Part {
    Part::builder("test:slab")
        .element(Element::new(
            "slab",
            Geometry::cuboid([4.0, 0.2, 4.0]),
            "floor",
        ))
        .build()
        .unwrap()
}

fn lamp() -> Part {
    Part::builder("test:lamp")
        .element(Element::new("lamp", Geometry::cuboid([0.2; 3]), "light"))
        .build()
        .unwrap()
}

fn building(merged: bool) -> Building {
    let mut builder = Building::builder("test:site")
        .part(room())
        .part(plain())
        .part(lamp())
        .material("wall", "plaster")
        .material("liner", "paint")
        .material("trim", "steel")
        .material("floor", "concrete")
        .material("light", "glow")
        .group(MergeGroup::new("ground").storey(0))
        .instance(Instance::new("room", "test:room").group("ground"))
        .instance(
            Instance::new("slab", "test:slab")
                .placed(Pose::at([0.0, -0.2, 0.0]))
                .group("ground"),
        )
        .instance(Instance::new("lamp", "test:lamp").placed(Pose::at([2.0, 2.5, 1.0])));
    if merged {
        builder = builder.merged();
    }
    builder.build().unwrap()
}

fn ladder() -> Vec<LodPolicy> {
    LodPolicy::ladder()
}

#[test]
fn an_empty_ladder_is_the_building_as_authored_to_any_distance() {
    let baked = bake(&building(false), &[], &ManifoldMesher::default()).unwrap();
    assert_eq!(baked.levels.len(), 1);
    assert_eq!(baked.levels[0].until, None);
}

#[test]
fn each_level_simplifies_and_an_unchanged_part_is_the_level_before() {
    let baked = bake(&building(false), &ladder(), &ManifoldMesher::default()).unwrap();
    assert_eq!(baked.levels.len(), 3);
    let triangles = baked.triangles();
    assert!(
        triangles[1] < triangles[0] && triangles[2] <= triangles[1],
        "{triangles:?}"
    );
    // The slab has nothing to simplify, so its meshes are level zero's.
    assert_eq!(
        baked.levels[0].parts["test:slab"][0].mesh,
        baked.levels[2].parts["test:slab"][0].mesh
    );
    // The lamp is gone past level zero, and the level still draws.
    assert!(!baked.levels[1].parts.contains_key("test:lamp"));
    let pieces = baked.level(1).unwrap().pieces().count();
    assert!(pieces > 0);
    // The liner is interior and gone; the column has fewer segments.
    let room = &baked.levels[1].parts["test:room"];
    assert!(room.iter().all(|element| element.side == Side::Exterior));
    let column = |level: usize| {
        baked.levels[level].parts["test:room"]
            .iter()
            .find(|element| element.id == "column")
            .unwrap()
            .mesh
            .triangle_count()
    };
    assert!(column(1) < column(0), "{} {}", column(0), column(1));
    // Colliders and portals are level zero's at every level.
    assert_eq!(baked.level(2).unwrap().colliders().len(), 1);
    assert_eq!(baked.level(2).unwrap().portals().len(), 1);
}

#[test]
fn a_merged_building_is_merged_at_every_level() {
    let baked = bake(&building(true), &ladder(), &ManifoldMesher::default()).unwrap();
    for (index, level) in baked.levels.iter().enumerate() {
        // The ungrouped lamp is the default group's only member, and it is
        // gone past level zero; the ground group is merged at every level.
        let expected = if index == 0 { 2 } else { 1 };
        assert_eq!(level.groups.len(), expected, "level {index}");
        assert!(level.groups.iter().any(|group| group.id == "ground"));
        if index > 0 {
            assert!(
                level
                    .groups
                    .iter()
                    .flat_map(|group| &group.batches)
                    .all(|batch| batch.side == Side::Exterior),
                "level {index} keeps the interior"
            );
        }
    }
    let bytes = baked.write().unwrap();
    let back = BakedBuilding::read(&bytes).unwrap();
    assert_eq!(back.triangles(), baked.triangles());
}

#[test]
fn a_prop_that_vanishes_at_a_distance_bakes_an_empty_level() {
    use ashlar::{Building, Element, Geometry, Instance, LodPolicy, Part};
    use ashlar_manifold::{ManifoldMesher, bake};
    let post = Building::builder("test:post")
        .part(
            Part::builder("test:post")
                .element(Element::new(
                    "pole",
                    Geometry::cylinder(0.05, 1.2, 12),
                    "metal",
                ))
                .build()
                .expect("a post"),
        )
        .instance(Instance::new("post", "test:post"))
        .material("metal", "test:steel")
        .build()
        .expect("a post building");
    let baked = bake(&post, &LodPolicy::ladder(), &ManifoldMesher::default())
        .expect("a small prop bakes at every level");
    let triangles = baked.triangles();
    assert!(triangles[0] > 0);
    assert_eq!(*triangles.last().expect("levels"), 0, "{triangles:?}");
    let back = ashlar::BakedBuilding::read(&baked.write().expect("writes")).expect("reads");
    assert_eq!(back.triangles(), triangles);
}

/// Counts what the kernel is asked to do, so a test can tell a part that was
/// reused from one that was meshed again with the same result.
#[derive(Default)]
struct Counting {
    inner: ManifoldMesher,
    meshes: std::sync::atomic::AtomicUsize,
    groups: std::sync::atomic::AtomicUsize,
}

impl ashlar::GeometryMesher for Counting {
    fn mesh(&self, geometry: &ashlar::Geometry) -> Result<ashlar::TriangleMesh, ashlar::MeshError> {
        self.meshes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.inner.mesh(geometry)
    }

    fn mesh_group(
        &self,
        solids: &[ashlar::PlacedGeometry<'_>],
    ) -> Result<ashlar::GroupMesh, ashlar::MeshError> {
        self.groups
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.inner.mesh_group(solids)
    }

    fn portals(
        &self,
        geometry: &ashlar::Geometry,
    ) -> Result<Vec<ashlar::PortalShape>, ashlar::MeshError> {
        self.inner.portals(geometry)
    }
}

/// The kernel calls one bake makes: element meshes and group unions.
fn calls(building: &Building, ladder: &[LodPolicy]) -> (usize, usize) {
    let counting = Counting::default();
    bake(building, ladder, &counting).unwrap();
    (counting.meshes.into_inner(), counting.groups.into_inner())
}

fn joined(policy: LodPolicy, cell: ashlar::LodCell) -> LodPolicy {
    LodPolicy {
        cell: Some(cell),
        ..policy
    }
}

#[test]
fn a_cell_level_is_stored_as_groups_and_is_the_level_before_joined() {
    use ashlar::LodCell;
    let site = building(false);
    let ladder = vec![
        LodPolicy::full(Some(60.0)),
        LodPolicy::ladder()[1],
        joined(
            LodPolicy {
                until: None,
                ..LodPolicy::ladder()[1]
            },
            LodCell::Side(2.0),
        ),
    ];
    let baked = bake(&site, &ladder, &ManifoldMesher::default()).unwrap();
    assert!(
        baked.levels[2].parts.is_empty(),
        "a joined level has no parts"
    );
    assert!(!baked.levels[2].groups.is_empty());
    assert!(
        baked.levels[2]
            .groups
            .iter()
            .all(|group| group.id.starts_with("cell:2m:") && group.storey.is_none())
    );
    let triangles = baked.triangles();
    assert_eq!(triangles[2], triangles[1], "joining keeps every triangle");
    // The same simplification as level 1, so its parts were level 1's, and
    // joining them again here gives the same groups.
    let again = baked
        .level(1)
        .unwrap()
        .concatenated(LodCell::Side(2.0))
        .unwrap();
    assert_eq!(again.len(), baked.levels[2].groups.len());
    for (ours, theirs) in again.iter().zip(&baked.levels[2].groups) {
        assert_eq!(ours.id, theirs.id);
        assert_eq!(ours.operands, theirs.operands);
        for (a, b) in ours.batches.iter().zip(&theirs.batches) {
            assert_eq!(a.mesh, b.mesh);
        }
    }
    // Joining the last level asks the kernel for nothing: the bake costs what
    // the two levels before it cost.
    assert_eq!(calls(&site, &ladder), calls(&site, &ladder[..2]));

    let bytes = baked.write().unwrap();
    let back = BakedBuilding::read(&bytes).unwrap();
    assert!(back.levels[2].parts.is_empty());
    assert_eq!(back.triangles(), triangles);
    assert!(
        bake(&site, &ladder, &ManifoldMesher::default())
            .unwrap()
            .write()
            .unwrap()
            == bytes,
        "the same bake is the same bytes"
    );
}

#[test]
fn a_level_after_a_joined_one_still_reuses_what_did_not_change() {
    use ashlar::LodCell;
    let site = building(false);
    let plain = vec![LodPolicy::full(Some(60.0)), LodPolicy::ladder()[2]];
    // A skyline in the middle: the authored building, joined. It simplifies
    // nothing, so it meshes nothing, and the level after it compares against
    // it as placed pieces, so the slab is still not meshed again.
    let with_skyline = vec![
        plain[0],
        joined(LodPolicy::full(Some(250.0)), LodCell::Whole),
        plain[1],
    ];
    assert_eq!(calls(&site, &with_skyline), calls(&site, &plain));
    let baked = bake(&site, &with_skyline, &ManifoldMesher::default()).unwrap();
    assert_eq!(baked.levels[1].groups.len(), 1);
    assert_eq!(baked.levels[1].groups[0].id, "cell:whole");
    assert_eq!(
        baked.levels[0].parts["test:slab"][0].mesh,
        baked.levels[2].parts["test:slab"][0].mesh
    );
    assert_eq!(baked.triangles()[1], baked.triangles()[0]);
}

#[test]
fn a_merged_building_joins_its_groups_and_its_standalone_elements() {
    use ashlar::LodCell;
    let site = building(true);
    let ladder = vec![
        LodPolicy::full(Some(60.0)),
        joined(LodPolicy::ladder()[2], LodCell::Whole),
    ];
    let baked = bake(&site, &ladder, &ManifoldMesher::default()).unwrap();
    let unjoined = bake(
        &site,
        &[LodPolicy::full(Some(60.0)), LodPolicy::ladder()[2]],
        &ManifoldMesher::default(),
    )
    .unwrap();
    assert_eq!(baked.triangles(), unjoined.triangles());
    let level = &baked.levels[1];
    assert!(level.parts.is_empty());
    assert_eq!(level.groups.len(), 1);
    let operands: Vec<(&str, &str)> = level.groups[0]
        .operands
        .iter()
        .map(|o| (o.instance.as_str(), o.element.as_str()))
        .collect();
    assert!(operands.contains(&("room", "wall")), "{operands:?}");
    assert!(operands.contains(&("slab", "slab")), "{operands:?}");
    // The merge group's faces name their placed elements through the new
    // operands.
    for batch in &level.groups[0].batches {
        for source in &batch.mesh.sources {
            assert!((source.operand as usize) < operands.len());
        }
    }
}

#[test]
fn a_joined_level_where_nothing_survives_is_empty() {
    use ashlar::{Building, Element, Geometry, Instance, LodCell, Part};
    let post = Building::builder("test:post")
        .part(
            Part::builder("test:post")
                .element(Element::new(
                    "pole",
                    Geometry::cylinder(0.05, 1.2, 12),
                    "metal",
                ))
                .build()
                .unwrap(),
        )
        .instance(Instance::new("post", "test:post"))
        .material("metal", "test:steel")
        .build()
        .unwrap();
    let ladder = vec![
        LodPolicy::full(Some(60.0)),
        joined(LodPolicy::ladder()[2], LodCell::Side(50.0)),
    ];
    let baked = bake(&post, &ladder, &ManifoldMesher::default()).unwrap();
    assert!(baked.levels[1].parts.is_empty() && baked.levels[1].groups.is_empty());
    let back = BakedBuilding::read(&baked.write().unwrap()).unwrap();
    assert_eq!(back.triangles(), vec![baked.triangles()[0], 0]);
}

#[test]
fn a_bad_cell_is_refused_before_anything_is_meshed() {
    use ashlar::LodCell;
    let ladder = vec![
        LodPolicy::full(Some(60.0)),
        joined(LodPolicy::ladder()[2], LodCell::Side(0.0)),
    ];
    let error = bake(&building(false), &ladder, &ManifoldMesher::default()).unwrap_err();
    assert_eq!(error.path, "levels[1].cell");
    assert!(error.reason.contains("positive"), "{error}");
}

#[test]
fn a_cell_on_level_zero_still_takes_the_authored_meshes() {
    use ashlar::LodCell;
    let site = building(false);
    let skyline = [joined(LodPolicy::default(), LodCell::Whole)];
    assert_eq!(
        calls(&site, &skyline),
        calls(&site, &[LodPolicy::default()])
    );
    let baked = bake(&site, &skyline, &ManifoldMesher::default()).unwrap();
    assert_eq!(baked.levels.len(), 1);
    assert!(baked.levels[0].parts.is_empty());
    assert_eq!(baked.levels[0].groups.len(), 1);
    // Collision and portals are the authored building's, as at every level.
    assert_eq!(baked.level(0).unwrap().colliders().len(), 1);
    assert_eq!(baked.level(0).unwrap().portals().len(), 1);

    // A skyline meant to be a few entities leaves them out, as the guide
    // says, and the file still writes and reads.
    let mut bare = baked;
    bare.part_colliders.clear();
    bare.part_portals.clear();
    let back = BakedBuilding::read(&bare.write().unwrap()).unwrap();
    assert_eq!(
        back.level(0).unwrap().colliders(),
        [] as [ashlar::InstanceCollider; 0]
    );
    assert_eq!(back.level(0).unwrap().portals(), [] as [ashlar::Portal; 0]);
    assert_eq!(back.triangles(), bare.triangles());
}
