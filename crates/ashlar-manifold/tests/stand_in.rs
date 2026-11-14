//! Stand-ins through the mesher and the cook: level zero never meshes one,
//! the level it starts at draws it in place of what it replaces, and the
//! cooked file says which placements a stand-in replaces.
#![allow(
    clippy::unwrap_used,
    clippy::unnecessary_wraps,
    reason = "fixtures built by hand; a tangent generator with the signature the cook asks for"
)]

use ashlar::{
    Building, Collision, CookedBuilding, Element, Geometry, Instance, LodPolicy, Part, Pose,
    StandIn, TangentInput,
};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};

fn tangents(input: &TangentInput<'_>) -> Result<Vec<[f32; 4]>, String> {
    Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
}

/// Three storeys, each with a door panel that stands in from level 1, and a
/// shell placed once that stands in for all three from level 2.
fn tower() -> Building {
    let storey = Part::builder("test:storey")
        .element(
            Element::new("walls", Geometry::cuboid([8.0, 3.0, 8.0]), "wall")
                .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "panel",
                Geometry::cuboid([1.0, 2.0, 0.1]).placed(Pose::at([3.0, 0.0, -0.1])),
                "door",
            )
            .stand_in(StandIn::from_size(0.0))
            .lod_size(1.0),
        )
        .build()
        .unwrap();
    let shell = Part::builder("test:shell")
        .element(Element::new("shell", Geometry::cuboid([8.0, 9.0, 8.0]), "wall").far())
        .build()
        .unwrap();
    let mut builder = Building::builder("test:tower")
        .part(storey)
        .part(shell)
        .material("wall", "test:plaster")
        .material("door", "test:door");
    for floor in 0..3 {
        builder = builder.instance(
            Instance::new(format!("floor-{floor}"), "test:storey").placed(Pose::at([
                0.0,
                3.0 * f64::from(floor),
                0.0,
            ])),
        );
    }
    builder
        .instance(
            Instance::new("shell", "test:shell")
                .placed(Pose::at([0.0, 4.5, 0.0]))
                .stand_in(StandIn::from_size(1.0).replacing(["floor-0", "floor-1", "floor-2"])),
        )
        .build()
        .unwrap()
}

fn element_ids(level: &ashlar::BakedLevel, part: &str) -> Vec<String> {
    level
        .parts
        .get(part)
        .map(|elements| elements.iter().map(|e| e.id.clone()).collect())
        .unwrap_or_default()
}

#[test]
fn level_zero_meshes_no_stand_in() {
    let meshed = mesh_building(&tower(), &ManifoldMesher::default()).unwrap();
    assert!(!meshed.parts.contains_key("test:shell"));
    let storey: Vec<&str> = meshed.parts["test:storey"]
        .iter()
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(storey, ["walls"]);
    assert_eq!(
        meshed.colliders().len(),
        3,
        "one proxy a storey, none from the shell"
    );
    let pieces = meshed.pieces().count();
    assert_eq!(pieces, 3, "the three storeys' walls");
}

#[test]
fn each_level_draws_either_the_storeys_or_their_stand_in() {
    let baked = bake(&tower(), &LodPolicy::ladder(), &ManifoldMesher::default()).unwrap();
    let [zero, one, two] = &baked.levels[..] else {
        panic!("three levels");
    };
    assert_eq!(element_ids(zero, "test:storey"), ["walls"]);
    assert_eq!(element_ids(one, "test:storey"), ["walls", "panel"]);
    assert_eq!(
        element_ids(two, "test:storey"),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        element_ids(zero, "test:shell"),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        element_ids(one, "test:shell"),
        [] as [std::string::String; 0]
    );
    assert_eq!(element_ids(two, "test:shell"), ["shell"]);
    let drawn = |level: usize| -> Vec<String> {
        baked
            .level(level)
            .unwrap()
            .pieces()
            .map(|piece| piece.label())
            .collect()
    };
    assert_eq!(drawn(2).len(), 1, "{:?}", drawn(2));
    assert_eq!(drawn(1).len(), 6, "{:?}", drawn(1));
}

#[test]
fn the_cooked_file_names_what_a_stand_in_replaces() {
    let baked = bake(&tower(), &LodPolicy::ladder(), &ManifoldMesher::default()).unwrap();
    let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    let shell = cooked.instances.iter().find(|i| i.id == "shell").unwrap();
    let replaced: Vec<&str> = shell
        .replaces
        .iter()
        .map(|&at| cooked.instances[at as usize].id.as_str())
        .collect();
    assert_eq!(replaced, ["floor-0", "floor-1", "floor-2"]);
    assert!(
        !shell.shadow,
        "the shell does not say it casts for the storeys"
    );
    assert!(
        cooked
            .instances
            .iter()
            .filter(|i| i.id != "shell")
            .all(|i| i.replaces.is_empty())
    );
    // One that says so carries it into the file.
    let mut recipe = tower().into_recipe();
    let stand_in = recipe
        .instances
        .iter_mut()
        .find(|i| i.id == "shell")
        .unwrap();
    stand_in.stand_in = stand_in.stand_in.take().map(StandIn::casting_shadow);
    let baked = bake(
        &recipe.build().unwrap(),
        &LodPolicy::ladder(),
        &ManifoldMesher::default(),
    )
    .unwrap();
    let casting = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
    assert!(
        casting
            .instances
            .iter()
            .find(|i| i.id == "shell")
            .unwrap()
            .shadow
    );
    assert!(
        casting
            .instances
            .iter()
            .filter(|i| i.id != "shell")
            .all(|i| !i.shadow)
    );
    assert_eq!(cooked.pieces(2).count(), 1);
    assert_eq!(cooked.pieces(0).count(), 3);
    assert_eq!(cooked.colliders().len(), 3);

    // A building with no stand-in writes no `replaces`.
    let plain = Building::builder("test:plain")
        .part(
            Part::builder("test:box")
                .element(Element::new("box", Geometry::cuboid([1.0; 3]), "wall"))
                .build()
                .unwrap(),
        )
        .instance(Instance::new("one", "test:box"))
        .material("wall", "test:plaster")
        .build()
        .unwrap();
    let bytes = bake(&plain, &LodPolicy::ladder(), &ManifoldMesher::default())
        .unwrap()
        .write_cooked(&tangents)
        .unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("replaces") && !text.contains("shadow:"));
}

#[test]
fn facets_mesh_as_two_triangles_a_quad_facing_their_front() {
    use ashlar::{GeometryMesher, UvMode};
    let pane = |x: f64| {
        [
            [x + 1.0, 0.7, -0.01],
            [x, 0.7, -0.01],
            [x, 3.4, -0.01],
            [x + 1.0, 3.4, -0.01],
        ]
    };
    let geometry = Geometry::facets([pane(0.0), pane(2.0)]).placed(Pose::at([0.0, 1.0, 0.0]));
    let mesh = ManifoldMesher::default().mesh(&geometry).unwrap();
    assert_eq!(mesh.triangle_count(), 4);
    for corners in mesh.corners() {
        let [a, b, c] = corners.map(|i| mesh.positions[i]);
        assert!((b - a).cross(c - a).z < 0.0, "every triangle faces -Z");
    }
    assert!(mesh.normals.iter().all(|n| (n.z + 1.0).abs() < 1e-12));
    assert!(
        mesh.positions.iter().all(|p| p.y >= 1.7 - 1e-12),
        "placed by its pose"
    );

    // As an element, it is mapped like any face and meshes as level zero.
    let part = Part::builder("test:panes")
        .element(Element::new("panes", geometry.clone(), "glass").uv(UvMode::Box))
        .build()
        .unwrap();
    let building = Building::builder("test:facets")
        .part(part)
        .instance(Instance::new("one", "test:panes"))
        .material("glass", "test:glass")
        .build()
        .unwrap();
    let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
    let uvs = &meshed.parts["test:panes"][0].mesh.uvs;
    assert!(
        uvs.iter().any(|uv| uv[1] > 4.0),
        "box mapping reads Y: {uvs:?}"
    );

    // Facets have no inside: no boolean, no proxy.
    assert!(
        Geometry::union_all([geometry.clone(), Geometry::cuboid([1.0; 3])])
            .check()
            .is_err()
    );
    assert!(
        Part::builder("test:bad")
            .element(Element::new("p", geometry, "glass").collision(Collision::Bounds))
            .build()
            .is_err()
    );
    let bent = [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.5],
        [1.0, 1.0, 0.0],
    ];
    assert!(Geometry::facets([bent]).check().is_err(), "not flat");
    let bow = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    assert!(Geometry::facets([bow]).check().is_err(), "not convex");
    let none: [[[f64; 3]; 4]; 0] = [];
    assert!(Geometry::facets(none).check().is_err(), "empty");
}

/// A merged building unions each group, and facets have no inside, so a
/// facets element there is refused unless standalone, and a standalone one
/// bakes and round-trips through RON.
#[test]
fn facets_in_a_merged_building_are_standalone() {
    let pane = [
        [1.0, 0.7, -0.01],
        [0.0, 0.7, -0.01],
        [0.0, 2.4, -0.01],
        [1.0, 2.4, -0.01],
    ];
    let building = |standalone: bool| {
        let mut panes = Element::new("pane", Geometry::facets([pane]), "glass");
        if standalone {
            panes = panes.standalone();
        }
        Building::builder("test:merged")
            .part(
                Part::builder("test:bay")
                    .element(Element::new(
                        "wall",
                        Geometry::cuboid([4.0, 3.0, 0.3]),
                        "wall",
                    ))
                    .element(panes)
                    .build()
                    .unwrap(),
            )
            .material("wall", "test:wall")
            .material("glass", "test:glass")
            .merged()
            .instance(Instance::new("a", "test:bay"))
            .build()
    };
    let error = building(false).unwrap_err();
    assert_eq!(
        error.path, "parts[test:bay].elements[pane]",
        "{}",
        error.reason
    );
    assert!(error.reason.contains("standalone"), "{}", error.reason);

    let building = building(true).unwrap();
    let baked = bake(&building, &LodPolicy::ladder(), &ManifoldMesher::default()).unwrap();
    baked.write_cooked(&tangents).unwrap();

    let text = ron::to_string(building.recipe()).unwrap();
    assert!(text.contains("Facets"), "{text}");
    let back: ashlar::BuildingRecipe = ron::from_str(&text).unwrap();
    assert_eq!(back.build().unwrap(), building);
}

/// An element's occlusion factors scale what the rays bake on its cooked
/// surface, alone or collated with others of its slot.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the alone and the collated cook side by side"
)]
fn an_occlusion_factor_scales_the_cooked_surface() {
    use ashlar::Occlusion;
    let pane = |x: f64| {
        [
            [x + 1.0, 0.7, -0.01],
            [x, 0.7, -0.01],
            [x, 2.4, -0.01],
            [x + 1.0, 2.4, -0.01],
        ]
    };
    let part = |collated: bool, occlusion: Option<Occlusion>| {
        let mut panes = Element::new("panes", Geometry::facets([pane(0.0)]), "glass");
        if let Some(occlusion) = occlusion {
            panes = panes.occlusion(occlusion);
        }
        let mut part = Part::builder("test:face")
            .element(Element::new(
                "wall",
                Geometry::cuboid([4.0, 3.0, 0.3]),
                "wall",
            ))
            .element(panes)
            .element(Element::new("more", Geometry::facets([pane(2.0)]), "glass"));
        if collated {
            part = part.collated();
        }
        part.build().unwrap()
    };
    for collated in [false, true] {
        // Each vertex's ambient occlusion and sky visibility on the glass.
        let surface = |occlusion: Option<Occlusion>| -> Vec<[u8; 2]> {
            let building = Building::builder("test:shaded")
                .part(part(collated, occlusion))
                .material("wall", "test:wall")
                .material("glass", "test:glass")
                .instance(Instance::new("one", "test:face"))
                .build()
                .unwrap();
            let text = ron::to_string(building.recipe()).unwrap();
            let back: ashlar::BuildingRecipe = ron::from_str(&text).unwrap();
            assert_eq!(back.build().unwrap(), building, "the occlusion round-trips");
            let baked = bake(&building, &LodPolicy::ladder(), &ManifoldMesher::default()).unwrap();
            let cooked = CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap();
            cooked
                .pieces(0)
                .filter(|piece| piece.binding.material == "test:glass")
                .flat_map(|piece| &cooked.meshes[piece.mesh as usize].surface_data)
                .map(|s| [s[0], s[1]])
                .collect()
        };
        let open = surface(None);
        let shaded = surface(Some(Occlusion::new(0.5, 0.25)));
        assert_eq!(open.len(), 8, "two panes of four corners: {open:?}");
        assert!(
            open.iter().all(|s| s[1] > 128),
            "the rays find the sky: {open:?}"
        );
        // The cook orders vertices its own way, so compare them as sets: the
        // scaled pane's corners are the open ones halved and quartered, the
        // other pane's are as they were. Rounding half up in integers is the
        // cook's rounding of a byte times a factor.
        let scaled: Vec<[u8; 2]> = open
            .iter()
            .map(|s| [u16::from(s[0]).div_ceil(2), (u16::from(s[1]) + 2) / 4])
            .map(|s| s.map(|v| u8::try_from(v).unwrap()))
            .collect();
        assert!(
            shaded
                .iter()
                .all(|s| scaled.contains(s) || open.contains(s)),
            "collated {collated}: {shaded:?} from {open:?}"
        );
        assert_eq!(
            shaded.iter().filter(|s| scaled.contains(s)).count(),
            4,
            "collated {collated}: one pane of four corners is scaled: {shaded:?} from {open:?}"
        );
    }

    let refused = |occlusion: Occlusion| {
        Part::builder("test:bad")
            .element(Element::new("p", Geometry::facets([pane(0.0)]), "glass").occlusion(occlusion))
            .build()
            .unwrap_err()
    };
    for bad in [
        Occlusion::new(1.5, 0.5),
        Occlusion::new(0.5, -0.1),
        Occlusion::new(f32::NAN, 0.5),
    ] {
        let error = refused(bad);
        assert!(
            error.path.ends_with("elements[p].occlusion"),
            "{}: {}",
            error.path,
            error.reason
        );
    }
    let merged = Building::builder("test:merged")
        .part(
            Part::builder("test:bay")
                .element(
                    Element::new("wall", Geometry::cuboid([4.0, 3.0, 0.3]), "wall")
                        .occlusion(Occlusion::new(0.5, 0.5)),
                )
                .build()
                .unwrap(),
        )
        .material("wall", "test:wall")
        .merged()
        .instance(Instance::new("a", "test:bay"))
        .build()
        .unwrap_err();
    assert!(
        merged.path.ends_with("elements[wall].occlusion"),
        "{}: {}",
        merged.path,
        merged.reason
    );
}
