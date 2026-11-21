//! Every building resolves its slots and overrides through the unified library.
use ashlar::{BoundSlots, ParamValue};
use ashlar_showcase::{Scene, building, library, materials};

#[test]
fn every_building_slot_and_parameter_resolves_in_the_shared_library() {
    let definitions = library::materials();
    let graphs = materials::graphs();
    for scene in [
        Scene::Facade,
        Scene::Entrance,
        Scene::Outpost,
        Scene::Office,
        Scene::Corporate,
        Scene::CorporateMerged,
        Scene::CorporateAnnex,
        Scene::CorporateBlock,
        Scene::CorporateBlockMerged,
        Scene::Interior,
        Scene::Villa,
        Scene::TimberCottage,
        Scene::ScifiKit,
        Scene::ScifiOutpost,
        Scene::ScifiColony,
        Scene::CityKit,
        Scene::CityBlock,
        Scene::Metropolis,
        Scene::CityTower,
        Scene::CityLandmark,
        Scene::HeroGallery,
    ] {
        let building = building(scene).expect("building");
        definitions.check_for(&building).expect("all slots resolve");
        for (path, binding) in building.bound_slots() {
            let definition = &definitions.materials[&binding.material];
            if let Some(key) = definition.surface.graph() {
                let mut params = definition.surface.params().cloned().unwrap_or_default();
                params.extend(binding.params.clone());
                graphs
                    .get(key)
                    .expect("graph")
                    .with_params(&params)
                    .unwrap_or_else(|error| panic!("{path}: {error}"))
                    .build_in(&graphs)
                    .unwrap_or_else(|error| panic!("{path}: {error}"));
            }
        }
    }
}

#[test]
fn house_finishes_are_timber_roof_clay_and_smooth_interior_render() {
    let house = building(Scene::Interior).expect("house");
    let recipe = house.recipe();
    assert_eq!(recipe.materials["floor"].material, "library:wood-floor");
    assert_eq!(recipe.materials["roof"].material, "library:clay-roof-tiles");
    assert_eq!(recipe.materials["stone"].material, "library:plaster");
    let definitions = library::materials();
    let smooth = &definitions.materials[&recipe.materials["spine"].material];
    assert_eq!(smooth.surface.graph(), Some("library:plaster"));
    assert_eq!(
        smooth.surface.params().expect("params")["smoothness"],
        ParamValue::Float(1.0)
    );
    let floor = recipe
        .parts
        .iter()
        .find(|p| p.id == "house:floor")
        .expect("floor");
    assert!(floor.elements.iter().any(|e| e.material_slot == "floor"));
}

#[test]
fn every_things_material_resolves_and_the_atlases_are_never_tiled_by_a_lattice() {
    let definitions = library::materials();
    let graphs = materials::graphs();
    for key in library::THINGS_MATERIALS {
        let definition = definitions
            .materials
            .get(key)
            .unwrap_or_else(|| panic!("{key} is not defined"));
        definition
            .check(key)
            .unwrap_or_else(|error| panic!("{error}"));
        let graph = definition
            .surface
            .graph()
            .unwrap_or_else(|| panic!("{key} is not over a graph"));
        let params = definition.surface.params().cloned().unwrap_or_default();
        graphs
            .get(graph)
            .unwrap_or_else(|| panic!("{key} names {graph}, which the library lacks"))
            .with_params(&params)
            .unwrap_or_else(|error| panic!("{key}: {error}"))
            .build_in(&graphs)
            .unwrap_or_else(|error| panic!("{key}: {error}"));
    }
    for key in library::THINGS_ATLASES {
        assert!(
            definitions.materials[key].anti_tiling.is_none(),
            "{key} is an atlas, and a lattice would mix its cells"
        );
    }
    // The end grain is the joinery oak turned to its end, not a graph of its own.
    let end = &definitions.materials["showcase:oak-end-grain"];
    assert_eq!(end.surface.graph(), Some("library:joinery-oak"));
    assert_eq!(
        end.surface.params().expect("params")["end_grain"],
        ParamValue::Float(1.0)
    );
}

#[test]
fn every_populate_material_is_defined_and_bakes() {
    use ashlar_material::bake::{BakeRequest, rasterise};
    let definitions = library::materials();
    let graphs = materials::graphs();
    let mut keys: Vec<&str> = library::POPULATE_MATERIALS.to_vec();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(
        keys.len(),
        library::POPULATE_MATERIALS.len(),
        "a key is listed twice"
    );
    for key in library::POPULATE_MATERIALS {
        let definition = definitions
            .materials
            .get(key)
            .unwrap_or_else(|| panic!("{key} is not defined"));
        definition
            .check(key)
            .unwrap_or_else(|error| panic!("{error}"));
        let Some(graph) = definition.surface.graph() else {
            // A flat colour: nothing to bake, and nothing to tile.
            assert!(
                definition.anti_tiling.is_none(),
                "{key} is flat and needs no lattice"
            );
            continue;
        };
        let params = definition.surface.params().cloned().unwrap_or_default();
        let graph = graphs
            .get(graph)
            .unwrap_or_else(|| panic!("{key} names {graph}, which the library lacks"));
        graph
            .with_params(&params)
            .unwrap_or_else(|error| panic!("{key}: {error}"))
            .build_in(&graphs)
            .unwrap_or_else(|error| panic!("{key}: {error}"));
        // The bake every definition makes when it is registered.
        let ashlar::Surface::Graph(bake) = &definition.surface else {
            panic!("{key} is over a graph but is not baked");
        };
        let (planes, _) = rasterise(&BakeRequest {
            graph,
            library: &graphs,
            params: &params,
            resolution: bake.resolution,
            mips: false,
            threads: std::num::NonZeroUsize::new(4),
        })
        .unwrap_or_else(|error| panic!("{key} does not bake: {error:?}"));
        assert!(
            planes.base_color.iter().flatten().all(|c| c.is_finite()),
            "{key} bakes a colour that is not a number"
        );
    }
    for key in library::POPULATE_ATLASES {
        assert!(
            definitions.materials[key].anti_tiling.is_none(),
            "{key} is an atlas, and a lattice would mix its cells"
        );
    }
    // A screen switched off is the same screen with nothing lit.
    let off = &definitions.materials["showcase:screen-off"];
    assert_eq!(off.emissive, [0.0; 3]);
    assert_eq!(off.surface.graph(), Some("library:screen"));
}
