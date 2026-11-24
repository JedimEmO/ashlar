//! Glazing: a window pane drawn blended over what is behind it.
//!
//! What the material is built as, what a cooked pane is spawned with, and what
//! the shader text declares. Whether the pane shows the room behind it is
//! `tests/draw.rs`'s to say, on a GPU.
#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "fixtures built in the test, and values the code copies from the same literals"
)]
mod common;

use std::collections::BTreeMap;

use ashlar::{
    BakedBuilding, BakedLevel, Building, Element, Geometry, GlazingProfile, Instance,
    MaterialDefinition, MaterialLibrary, Part, Pose, Surface,
};
use ashlar_bevy::{
    anti_tiling::{WGSL, ashlar_surface_for},
    baked::{AshlarBuilding, AshlarFailed, AshlarPiece, AshlarPlugin, AshlarSpawned},
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::{asset::AssetPlugin, light::NotShadowCaster, prelude::*};
use common::write;
use tempfile::TempDir;

fn glazed(profile: GlazingProfile) -> MaterialDefinition {
    MaterialDefinition {
        surface: Surface::Plain,
        glazing: Some(profile),
        ..MaterialDefinition::default()
    }
}

#[test]
fn a_glazed_definition_is_premultiplied_and_unmasked() {
    let profile = GlazingProfile {
        tint: [0.8, 0.9, 0.85],
        opacity: 0.18,
        reflectance: 0.045,
        glow: [1.3, 0.85, 0.45],
        glow_from: 35.0,
    };
    // Asked double sided and half metal, it is still a one-sided dielectric:
    // a pane is a closed box whose faces are each drawn from their own side.
    let definition = MaterialDefinition {
        double_sided: true,
        metallic: 0.5,
        ..glazed(profile)
    };
    let built = ashlar_surface_for(
        StandardMaterial {
            metallic: 0.5,
            double_sided: true,
            cull_mode: None,
            ..default()
        },
        &definition,
    );
    assert_eq!(built.base.alpha_mode, AlphaMode::Premultiplied);
    assert!(!built.base.double_sided);
    assert_eq!(built.base.cull_mode, StandardMaterial::default().cull_mode);
    assert_eq!(built.base.metallic, 0.0);
    assert_eq!(
        built.extension.uniform.glazing,
        Vec4::new(0.8, 0.9, 0.85, 0.18)
    );
    assert_eq!(
        built.extension.uniform.glazing_glow,
        Vec4::new(1.3, 0.85, 0.45, 35.0)
    );
    assert_eq!(
        built.extension.uniform.surface_polish.z, 0.0,
        "a pane holds no puddles"
    );

    // Without glazing the rows are zero, and the shader's branch is not taken.
    let plain = ashlar_surface_for(StandardMaterial::default(), &MaterialDefinition::default());
    assert_eq!(plain.extension.uniform.glazing, Vec4::ZERO);
    assert_eq!(plain.extension.uniform.glazing_glow, Vec4::ZERO);
    assert_eq!(plain.base.alpha_mode, AlphaMode::Opaque);
}

#[test]
fn glazing_reflectance_is_converted_to_bevys_reflectance() {
    for (f0, bevy) in [(0.04, 0.5), (0.09, 0.75), (0.0, 0.0)] {
        let built = ashlar_surface_for(
            StandardMaterial::default(),
            &glazed(GlazingProfile {
                reflectance: f0,
                ..GlazingProfile::default()
            }),
        );
        assert!(
            (built.base.reflectance - bevy).abs() < 1e-6,
            "F0 {f0} is Bevy's {bevy}, not {}",
            built.base.reflectance
        );
    }
}

/// A frame of four bars round a pane, the pane in slot `glass`.
fn window() -> Part {
    let bar = |id: &str, size: [f64; 3], at: [f64; 3]| {
        Element::new(id, Geometry::cuboid(size).placed(Pose::at(at)), "frame").standalone()
    };
    Part::builder("test:window")
        .element(bar("head", [1.2, 0.1, 0.1], [0.0, 1.3, 0.0]))
        .element(bar("foot", [1.2, 0.1, 0.1], [0.0, 0.0, 0.0]))
        .element(bar("left", [0.1, 1.2, 0.1], [0.0, 0.1, 0.0]))
        .element(bar("right", [0.1, 1.2, 0.1], [1.1, 0.1, 0.0]))
        .element(
            Element::new(
                "pane",
                Geometry::cuboid([1.0, 1.2, 0.01]).placed(Pose::at([0.1, 0.1, 0.045])),
                "glass",
            )
            .standalone(),
        )
        .build()
        .unwrap()
}

fn cooked_window() -> Vec<u8> {
    let building = Building::builder("test:glazed")
        .part(window())
        .material("frame", "test:oak")
        .material("glass", "test:window-glass")
        .instance(Instance::new("w", "test:window"))
        .build()
        .unwrap();
    let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
    BakedBuilding::new(
        meshed.building.clone(),
        vec![BakedLevel {
            until: None,
            parts: meshed.parts.clone(),
            groups: Vec::new(),
        }],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    )
    .write_cooked(&|input: &ashlar::TangentInput<'_>| {
        Ok::<_, String>(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
    })
    .unwrap()
}

#[test]
fn a_glazed_piece_casts_no_shadow() {
    let root = TempDir::new().unwrap();
    write(root.path(), "buildings/window.ashlar", &cooked_window());
    let library = MaterialLibrary {
        materials: BTreeMap::from([
            (
                "test:oak".to_owned(),
                MaterialDefinition {
                    surface: Surface::Plain,
                    ..MaterialDefinition::default()
                },
            ),
            (
                "test:window-glass".to_owned(),
                glazed(GlazingProfile::default()),
            ),
        ]),
    };
    write(
        root.path(),
        "materials/library.materials.ron",
        ron::to_string(&library).unwrap().as_bytes(),
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.path().to_string_lossy().into_owned(),
            ..default()
        },
        TransformPlugin,
    ))
    .init_asset::<Mesh>()
    .init_asset::<Image>()
    .init_asset::<StandardMaterial>()
    .add_plugins(AshlarPlugin::default());
    let server = app.world().resource::<AssetServer>().clone();
    let building = app
        .world_mut()
        .spawn(AshlarBuilding {
            building: server.load("buildings/window.ashlar"),
            materials: server.load("materials/library.materials.ron"),
        })
        .id();
    for _ in 0..3000 {
        app.update();
        let entity = app.world().entity(building);
        if entity.contains::<AshlarSpawned>() || entity.contains::<AshlarFailed>() {
            break;
        }
    }
    assert!(
        app.world().entity(building).contains::<AshlarSpawned>(),
        "the window spawned"
    );
    let world = app.world_mut();
    let mut query = world.query::<(&AshlarPiece, Has<NotShadowCaster>)>();
    let pieces: Vec<(String, bool)> = query
        .iter(world)
        .map(|(piece, quiet)| (piece.label.clone(), quiet))
        .collect();
    let panes: Vec<_> = pieces
        .iter()
        .filter(|(label, _)| label.contains("pane"))
        .collect();
    let frames: Vec<_> = pieces
        .iter()
        .filter(|(label, _)| !label.contains("pane"))
        .collect();
    assert!(!panes.is_empty() && frames.len() >= 4, "{pieces:?}");
    for (label, quiet) in panes {
        assert!(*quiet, "the pane {label} lets the sun through");
    }
    for (label, quiet) in frames {
        assert!(!*quiet, "the frame {label} casts its shadow");
    }
}

#[test]
fn the_wgsl_has_one_glazing_branch_and_no_new_binding() {
    let bindings: Vec<&str> = WGSL
        .lines()
        .filter(|line| line.contains("@binding("))
        // A binding may carry an `@if` guard before its group.
        .map(|line| {
            let declared = line.split(" var").next().unwrap().trim();
            declared
                .find("@group(")
                .map_or(declared, |at| &declared[at..])
        })
        .collect();
    let mut expected = vec!["@group(0) @binding(1)".to_owned()];
    expected.extend(
        (100..=113).map(|b| format!("@group(constants::MATERIAL_BIND_GROUP) @binding({b})")),
    );
    let mut found: Vec<String> = bindings.iter().map(ToString::to_string).collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected, "glazing binds nothing of its own");

    assert_eq!(
        WGSL.matches("ashlar_anti_tiling.glazing;").count(),
        1,
        "the glazing row is read once"
    );
    assert_eq!(
        WGSL.matches("if is_glazing {").count(),
        2,
        "one branch on the colour and one after lighting"
    );
    assert!(WGSL.contains("ashlar_anti_tiling.glazing_glow"));
    assert!(WGSL.contains("    glazing: vec4<f32>,\n"));
    assert!(WGSL.contains("    glazing_glow: vec4<f32>,\n"));
    assert!(
        !WGSL
            .lines()
            .any(|line| line.contains("@if(") && line.contains("GLAZ")),
        "glazing is a runtime branch, not a shader def"
    );
}

/// A pane's smudges come from its albedo map alone. Read from the lit colour
/// instead, a pane with a base colour of 0.3 covers 1.4 times its opacity
/// everywhere, and rain or grime clouds it further.
#[test]
fn a_panes_smudge_reads_the_albedo_map_and_nothing_else() {
    let smudge: Vec<&str> = WGSL
        .lines()
        .filter(|line| line.contains("let smudge ="))
        .collect();
    assert_eq!(smudge.len(), 1, "one smudge term: {smudge:?}");
    assert!(
        smudge[0].contains("map_albedo") && !smudge[0].contains("smart_color"),
        "the smudge reads the map's texel, not the weathered colour: {}",
        smudge[0]
    );
    let writes: Vec<&str> = WGSL
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("map_albedo =") || line.starts_with("var map_albedo"))
        .collect();
    assert_eq!(
        writes,
        [
            "var map_albedo = vec3<f32>(1.0);",
            "map_albedo = read.base_color.rgb;"
        ],
        "map_albedo is the read texel and is written nowhere else"
    );
}
