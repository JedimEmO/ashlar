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

/// Diagnostic: how many UV metres each element lays per world metre, by scene,
/// element and material. Run with `--ignored --nocapture`.
#[test]
#[ignore = "diagnostic print, not an assertion"]
#[expect(
    clippy::similar_names,
    clippy::many_single_char_names,
    reason = "the entries of a 2x2 Jacobian and its singular values"
)]
fn uv_density_report() {
    use ashlar_manifold::{ManifoldMesher, mesh_building};
    use std::collections::BTreeMap;
    let mesher = ManifoldMesher::default();
    for scene in [
        Scene::StoneKeep,
        Scene::TimberCottage,
        Scene::Villa,
        Scene::StoneBridge,
        Scene::Facade,
        Scene::Basic,
    ] {
        let building = building(scene).expect("building");
        let meshed = mesh_building(&building, &mesher).expect("meshes");
        // (element, material) -> (area, sum smin*area, sum smax*area, min smin, max smax)
        let mut table: BTreeMap<(String, String), [f64; 5]> = BTreeMap::new();
        let mut add =
            |key: (String, String), mesh: &ashlar::TriangleMesh, only: Option<&[usize]>| {
                for (face, [a, b, c]) in mesh.corners().enumerate() {
                    if let Some(only) = only
                        && !only.contains(&face)
                    {
                        continue;
                    }
                    let (p0, p1, p2) = (mesh.positions[a], mesh.positions[b], mesh.positions[c]);
                    let (u0, u1, u2) = (mesh.uvs[a], mesh.uvs[b], mesh.uvs[c]);
                    let e1 = p1 - p0;
                    let e2 = p2 - p0;
                    let n = e1.cross(e2);
                    let area = n.length() * 0.5;
                    if area < 1e-6 {
                        continue;
                    }
                    let t = e1.normalize();
                    let bt = n.normalize().cross(t);
                    let (a1x, a2x, a2y) = (e1.length(), e2.dot(t), e2.dot(bt));
                    let d1 = [u1[0] - u0[0], u1[1] - u0[1]];
                    let d2 = [u2[0] - u0[0], u2[1] - u0[1]];
                    // J * [[a1x, a2x], [0, a2y]] = [[d1x, d2x], [d1y, d2y]]
                    let inv = [[1.0 / a1x, -a2x / (a1x * a2y)], [0.0, 1.0 / a2y]];
                    let j = [
                        [d1[0] * inv[0][0], d1[0] * inv[0][1] + d2[0] * inv[1][1]],
                        [d1[1] * inv[0][0], d1[1] * inv[0][1] + d2[1] * inv[1][1]],
                    ];
                    let (p, q, r, s) = (j[0][0], j[0][1], j[1][0], j[1][1]);
                    let e = (p * p + q * q + r * r + s * s) * 0.5;
                    let det = (p * s - q * r).abs();
                    let disc = (e * e - det * det).max(0.0).sqrt();
                    let smax = (e + disc).sqrt();
                    let smin = (e - disc).max(0.0).sqrt();
                    let entry = table
                        .entry(key.clone())
                        .or_insert([0.0, 0.0, 0.0, f64::MAX, 0.0]);
                    entry[0] += area;
                    entry[1] += smin * area;
                    entry[2] += smax * area;
                    entry[3] = entry[3].min(smin);
                    entry[4] = entry[4].max(smax);
                }
            };
        for instance in &building.recipe().instances {
            for element in meshed.parts.get(&instance.part).into_iter().flatten() {
                let material = building
                    .binding(&instance.id, &element.material_slot)
                    .map_or_else(|| "?".to_owned(), |b| b.material.clone());
                add(
                    (format!("{}/{}", instance.part, element.id), material),
                    &element.mesh,
                    None,
                );
            }
        }
        for group in &meshed.groups {
            for batch in &group.batches {
                let mut by_operand: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
                for (face, source) in batch.mesh.sources.iter().enumerate() {
                    by_operand.entry(source.operand).or_default().push(face);
                }
                for (operand, faces) in by_operand {
                    let op = &group.operands[operand as usize];
                    add(
                        (
                            format!("{}:{}/{}", group.id, op.instance, op.element),
                            batch.binding.material.clone(),
                        ),
                        &batch.mesh,
                        Some(&faces),
                    );
                }
            }
        }
        println!("== {scene:?}");
        for ((element, material), [area, smin, smax, lo, hi]) in table {
            if area < 0.05 || material.contains("glass") || material.contains("embers") {
                continue;
            }
            println!(
                "{element:<48} {material:<28} area {area:7.2} m2  uv/m min {:.3} max {:.3}  range {lo:.3}..{hi:.3}",
                smin / area,
                smax / area
            );
        }
    }
}

/// Diagnostic: every baked definition's repeat, bake resolution and texel
/// density. Run with `--ignored --nocapture`.
#[test]
#[ignore = "diagnostic print, not an assertion"]
fn texel_density_report() {
    for (key, definition) in library::materials().materials {
        if let ashlar::Surface::Graph(bake) = &definition.surface {
            let [u, v] = definition.tile_metres;
            #[expect(clippy::cast_precision_loss, reason = "a small power of two")]
            let resolution = bake.resolution as f32;
            println!(
                "{key:<40} {u:5.2} x {v:5.2} m  {:4}  {:6.0} px/m  {:5.1} mm/texel",
                bake.resolution,
                resolution / u.max(v),
                u.max(v) / resolution * 1000.0
            );
        }
    }
}
