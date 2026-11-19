//! `GlazingProfile`: the ranges it keeps, the profiles it cannot be drawn
//! with, and a library written before it reading and writing as it did.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test; a failure is a test failure"
)]

use ashlar_surface::{
    Alpha, GlazingProfile, InteriorMapping, MaterialDefinition, StainedGlassProfile,
    StrandSettings, TerrainSplat, WaterProfile, WindowLights,
};

fn glazed() -> MaterialDefinition {
    MaterialDefinition {
        glazing: Some(GlazingProfile::default()),
        ..MaterialDefinition::default()
    }
}

fn refused_at(definition: &MaterialDefinition) -> String {
    definition
        .check("materials[pane]")
        .expect_err("the definition must be refused")
        .path
}

#[test]
fn glazing_refuses_out_of_range_values_by_path() {
    glazed().check("materials[pane]").unwrap();
    let cases: [(fn(&mut GlazingProfile), &str); 7] = [
        (|g| g.opacity = 0.7, "opacity"),
        // The shader reads opacity 0 as no glazing and would draw the pane as
        // an opaque slab with no shadow.
        (|g| g.opacity = 0.0, "opacity"),
        (|g| g.opacity = -0.1, "opacity"),
        (|g| g.tint = [0.9, 1.2, 0.9], "tint"),
        (|g| g.reflectance = 0.3, "reflectance"),
        (|g| g.glow = [0.2, -0.1, 0.0], "glow"),
        (|g| g.glow_from = 2000.0, "glow_from"),
    ];
    for (spoil, field) in cases {
        let mut definition = glazed();
        spoil(definition.glazing.as_mut().unwrap());
        assert_eq!(
            refused_at(&definition),
            format!("materials[pane].glazing.{field}"),
            "a glazing {field} out of range is refused at its own path"
        );
    }
    // The ends of each range are in it.
    let mut edge = glazed();
    edge.glazing = Some(GlazingProfile {
        tint: [0.0, 1.0, 0.5],
        opacity: 0.6,
        reflectance: 0.2,
        glow: [0.0, 8.0, 0.0],
        glow_from: 1000.0,
    });
    edge.check("materials[pane]").unwrap();
    edge.glazing.as_mut().unwrap().opacity = 0.001;
    edge.check("materials[pane]").unwrap();
}

#[test]
fn glazing_refuses_the_profiles_it_cannot_be_drawn_with() {
    let cases: [(fn(&mut MaterialDefinition), &str); 6] = [
        (
            |d| d.stained_glass = Some(StainedGlassProfile::default()),
            "stained glass",
        ),
        (|d| d.water = Some(WaterProfile::default()), "water"),
        (
            |d| d.interior_mapping = Some(InteriorMapping::default()),
            "interior mapping",
        ),
        (
            |d| d.window_lights = Some(WindowLights::default()),
            "window lights",
        ),
        (|d| d.alpha = Alpha::Mask { cutoff: 0.5 }, "a mask"),
        (|d| d.diffuse_transmission = 0.3, "diffuse transmission"),
    ];
    for (spoil, what) in cases {
        let mut definition = glazed();
        spoil(&mut definition);
        assert_eq!(
            refused_at(&definition),
            "materials[pane].glazing",
            "glazing with {what} is refused at the glazing"
        );
        // And each of them is fine without the glazing.
        definition.glazing = None;
        definition
            .check("materials[pane]")
            .unwrap_or_else(|error| panic!("{what} alone is a valid definition, but: {error}"));
    }
    // A splat and strands are refused at the glazing before anything about
    // them is checked.
    let mut splat = glazed();
    splat.terrain_splat = Some(TerrainSplat::default());
    assert_eq!(refused_at(&splat), "materials[pane].glazing");
    let mut strands = glazed();
    strands.strands = Some(StrandSettings::new(["blades"]).baked_set("strands/lawn"));
    assert_eq!(refused_at(&strands), "materials[pane].glazing");
}

#[test]
fn a_library_without_glazing_serialises_as_before() {
    let plain = MaterialDefinition {
        base_color: [0.5, 0.4, 0.3],
        ..MaterialDefinition::default()
    };
    let text = ron::to_string(&plain).unwrap();
    assert!(
        !text.contains("glazing"),
        "a definition with no glazing writes no glazing key: {text}"
    );
    let back: MaterialDefinition = ron::from_str(&text).unwrap();
    assert_eq!(back, plain);

    let pane = MaterialDefinition {
        glazing: Some(GlazingProfile {
            glow: [1.2, 0.8, 0.42],
            ..GlazingProfile::default()
        }),
        ..plain
    };
    let text = ron::to_string(&pane).unwrap();
    assert!(text.contains("glazing"), "{text}");
    let back: MaterialDefinition = ron::from_str(&text).unwrap();
    assert_eq!(back, pane);
    // A profile written with only some of its fields takes the defaults for
    // the rest.
    let partial: MaterialDefinition = ron::from_str("(glazing: Some((opacity: 0.2)))").unwrap();
    assert_eq!(
        partial.glazing,
        Some(GlazingProfile {
            opacity: 0.2,
            ..GlazingProfile::default()
        })
    );
}

#[test]
fn glazing_asks_for_the_surface_extension() {
    assert!(!MaterialDefinition::default().uses_surface_extension());
    assert!(glazed().uses_surface_extension());
}
