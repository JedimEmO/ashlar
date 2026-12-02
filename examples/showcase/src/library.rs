//! The showcase's material library: the default library's definitions, and
//! the few that are particular to the showcase's own scenes.
//!
//! Everything here is Rust, as the graphs are. A scene hands this library and
//! [`crate::materials::graphs`] to the renderer as they are, and every
//! `Surface::Graph` in it is baked when the material is registered; the
//! content step (`ashlar_content::Content`, run by the `content` example) turns
//! the same library into files.
use ashlar::{
    AnisotropyProfile, Bake, ClearcoatProfile, GlazingProfile, InteriorMapping, MaterialDefinition,
    MaterialLibrary, ParamValue, SheenProfile, SmartProfile, StainedGlassProfile,
    SubsurfaceProfile, Surface, TerrainSplat, WaterProfile,
};
use std::collections::BTreeMap;

/// The default surfaces, the four compiled demonstrations, the smooth interior
/// plaster, the corporate kit's customizations and the dark city's.
#[expect(
    clippy::too_many_lines,
    reason = "registers the complete showcase material catalog in one table"
)]
pub fn materials() -> MaterialLibrary {
    let mut library = ashlar_material::stdlib::materials();
    for (key, base, graph) in [
        (
            "showcase:concrete-wet",
            "library:formed-concrete",
            "showcase:concrete-wet",
        ),
        (
            "showcase:concrete-cut-aware",
            "library:formed-concrete",
            "showcase:concrete-cut-aware",
        ),
        (
            "showcase:brick-weathered",
            "library:brick",
            "showcase:brick-weathered",
        ),
        ("showcase:light", "library:emissive-strip", "showcase:strip"),
    ] {
        let mut definition = library.materials[base].clone();
        definition.surface = Surface::Shader {
            graph: graph.into(),
            params: if key == "showcase:concrete-wet" {
                BTreeMap::from([(
                    "wetness".into(),
                    ParamValue::Float(crate::materials::CONCRETE_WETNESS),
                )])
            } else {
                BTreeMap::new()
            },
        };
        if key == "showcase:light" {
            definition.tile_metres = crate::materials::STRIP_TILE_METRES;
        }
        library.materials.insert(key.into(), definition);
    }
    let mut smooth = library.materials["library:plaster"].clone();
    if let Surface::Graph(bake) = &mut smooth.surface {
        bake.params
            .insert("smoothness".into(), ParamValue::Float(1.0));
    }
    library
        .materials
        .insert("showcase:interior-plaster".into(), smooth);
    library.materials.extend(corporate_materials().materials);
    library.materials.extend(crate::scifi::station::materials());
    // A clipped hedge or a tree's crown: the lawn's surface without the
    // strands, which a crown seen from the street has no use for.
    let mut hedge = library.materials["library:grass"].clone();
    hedge.strands = None;
    library
        .materials
        .insert("showcase:hedge".into(), hedge.clone());

    // Organic & terrain showcase surfaces: furrowed tree bark, alpha-cutout
    // broadleaf/conifer bough cards, alpine turf, and cleaved weathered bedrock.
    library
        .materials
        .extend(ashlar_material::foliage::materials().materials);

    let mut turf = hedge.clone();
    turf.anti_tiling = Some(ashlar::AntiTiling::default());
    turf.subsurface = Some(SubsurfaceProfile {
        color: [0.82, 1.18, 0.30],
        strength: 0.24,
        distortion: 0.42,
        power: 4.5,
    });
    turf.smart = Some(SmartProfile {
        edge_wear: 0.20,
        cavity_grime: 0.30,
        moss: 0.34,
        rising_damp: 0.0,
        tint_variation: 0.08,
        micro_detail: 0.18,
    });
    library
        .materials
        .insert("showcase:alpine-turf".into(), turf.clone());

    let mut autumn_turf = turf.clone();
    if let Surface::Graph(bake) = &mut autumn_turf.surface {
        bake.params
            .insert("lushness".into(), ParamValue::Float(0.28));
        bake.params
            .insert("dryness".into(), ParamValue::Float(0.72));
        bake.params
            .insert("tip_brightness".into(), ParamValue::Float(0.80));
    }
    autumn_turf.base_color = [1.0, 0.88, 0.62];
    autumn_turf.subsurface = Some(SubsurfaceProfile {
        color: [1.18, 0.92, 0.28],
        strength: 0.24,
        distortion: 0.42,
        power: 4.4,
    });
    autumn_turf.smart = Some(SmartProfile {
        edge_wear: 0.24,
        cavity_grime: 0.36,
        moss: 0.42,
        rising_damp: 0.0,
        tint_variation: 0.16,
        micro_detail: 0.18,
    });
    library
        .materials
        .insert("showcase:autumn-turf".into(), autumn_turf);

    let mut med_turf = turf;
    if let Surface::Graph(bake) = &mut med_turf.surface {
        bake.params
            .insert("lushness".into(), ParamValue::Float(0.36));
        bake.params
            .insert("dryness".into(), ParamValue::Float(0.64));
        bake.params
            .insert("tip_brightness".into(), ParamValue::Float(0.74));
    }
    med_turf.base_color = [1.0, 0.94, 0.76];
    med_turf.smart = Some(SmartProfile {
        edge_wear: 0.28,
        cavity_grime: 0.28,
        moss: 0.12,
        rising_damp: 0.0,
        tint_variation: 0.14,
        micro_detail: 0.18,
    });
    library
        .materials
        .insert("showcase:mediterranean-turf".into(), med_turf);

    let foliage = library.materials["foliage:broadleaf-sprig"].clone();
    library.materials.insert("showcase:foliage".into(), foliage);

    // The keep's ivy wears the broadleaf sprig, darker and bluer than the
    // oak's and with no autumn in it: ivy is evergreen.
    let mut ivy_leaves = library.materials["foliage:broadleaf-sprig"].clone();
    if let Surface::Graph(bake) = &mut ivy_leaves.surface {
        bake.params
            .insert("foliage".into(), ParamValue::Color([0.040, 0.078, 0.026]));
        bake.params.insert("autumn".into(), ParamValue::Float(0.0));
    }
    library
        .materials
        .insert("showcase:ivy-leaves".into(), ivy_leaves);

    let pine_foliage = library.materials["foliage:pine-bough"].clone();
    library
        .materials
        .insert("showcase:pine-foliage".into(), pine_foliage);

    let mut bark = library.materials["library:tree-bark"].clone();
    bark.anti_tiling = Some(ashlar::AntiTiling::default());
    bark.smart = Some(SmartProfile {
        edge_wear: 0.18,
        cavity_grime: 0.48,
        moss: 0.32,
        rising_damp: 0.28,
        tint_variation: 0.12,
        micro_detail: 0.38,
    });
    library
        .materials
        .insert("library:tree-bark".into(), bark.clone());
    library.materials.insert("showcase:bark".into(), bark);

    let mut birch_bark = library.materials["library:birch-bark"].clone();
    birch_bark.anti_tiling = Some(ashlar::AntiTiling::default());
    birch_bark.subsurface = Some(SubsurfaceProfile {
        color: [1.08, 0.92, 0.72],
        strength: 0.22,
        distortion: 0.46,
        power: 4.5,
    });
    birch_bark.smart = Some(SmartProfile {
        edge_wear: 0.12,
        cavity_grime: 0.34,
        moss: 0.22,
        rising_damp: 0.32,
        tint_variation: 0.08,
        micro_detail: 0.28,
    });
    library
        .materials
        .insert("library:birch-bark".into(), birch_bark);

    let mut cliff_rock = library.materials["library:bedrock"].clone();
    cliff_rock.anti_tiling = Some(ashlar::AntiTiling::default());
    cliff_rock.smart = Some(SmartProfile {
        edge_wear: 0.44,
        cavity_grime: 0.56,
        moss: 0.48,
        rising_damp: 0.24,
        tint_variation: 0.14,
        micro_detail: 0.44,
    });
    library
        .materials
        .insert("library:bedrock".into(), cliff_rock.clone());
    library
        .materials
        .insert("showcase:cliff-rock".into(), cliff_rock.clone());

    let mut mossy_rock = cliff_rock;
    mossy_rock.smart = Some(SmartProfile {
        edge_wear: 0.36,
        cavity_grime: 0.58,
        moss: 0.78,
        rising_damp: 0.30,
        tint_variation: 0.14,
        micro_detail: 0.42,
    });
    library
        .materials
        .insert("showcase:mossy-rock".into(), mossy_rock);

    for (geo_key, profile) in [
        (
            "library:red-sandstone",
            SmartProfile {
                edge_wear: 0.42,
                cavity_grime: 0.48,
                moss: 0.0,
                rising_damp: 0.14,
                tint_variation: 0.12,
                micro_detail: 0.42,
            },
        ),
        (
            "library:basalt",
            SmartProfile {
                edge_wear: 0.46,
                cavity_grime: 0.54,
                moss: 0.18,
                rising_damp: 0.22,
                tint_variation: 0.10,
                micro_detail: 0.45,
            },
        ),
        (
            "library:snow",
            SmartProfile {
                edge_wear: 0.10,
                cavity_grime: 0.14,
                moss: 0.0,
                rising_damp: 0.0,
                tint_variation: 0.05,
                micro_detail: 0.14,
            },
        ),
        (
            "library:desert-sand",
            SmartProfile {
                edge_wear: 0.16,
                cavity_grime: 0.22,
                moss: 0.0,
                rising_damp: 0.0,
                tint_variation: 0.08,
                micro_detail: 0.22,
            },
        ),
    ] {
        if let Some(def) = library.materials.get_mut(geo_key) {
            def.anti_tiling = Some(ashlar::AntiTiling::default());
            def.smart = Some(profile);
            if geo_key == "library:desert-sand" {
                def.base_color = [0.76, 0.50, 0.34];
            } else if geo_key == "library:snow" {
                def.subsurface = Some(SubsurfaceProfile {
                    color: [0.52, 0.88, 1.32],
                    strength: 0.62,
                    distortion: 0.48,
                    power: 3.2,
                });
            } else if geo_key == "library:red-sandstone" {
                def.subsurface = Some(SubsurfaceProfile {
                    color: [1.18, 0.52, 0.28],
                    strength: 0.24,
                    distortion: 0.52,
                    power: 4.8,
                });
            }
        }
    }

    // Timber-framed cottage & rustic interior furnishing materials.
    let mut dark_oak = library.materials["library:wood-floor"].clone();
    if let Surface::Graph(bake) = &mut dark_oak.surface {
        bake.params
            .insert("varnish".into(), ParamValue::Float(0.10));
        bake.params.insert("wear".into(), ParamValue::Float(0.68));
    }
    dark_oak.base_color = [0.42, 0.32, 0.24];
    dark_oak.smart = Some(SmartProfile {
        edge_wear: 0.30,
        cavity_grime: 0.42,
        moss: 0.06,
        rising_damp: 0.22,
        tint_variation: 0.10,
        micro_detail: 0.34,
    });
    library
        .materials
        .insert("showcase:dark-oak".into(), dark_oak);

    // A close-studded frame's oak: the beam timber's grain along every
    // member, aged far darker than the library's seasoned heartwood, as an
    // old frame under centuries of oil and soot is, and not silvered. Its
    // grain is a pattern, so the repeat is only varied by the macro tint,
    // never cut by the lattice.
    let mut beam_oak = library.materials["library:beam-oak"].clone();
    if let Surface::Graph(bake) = &mut beam_oak.surface {
        bake.params
            .insert("color".into(), ParamValue::Color([0.07, 0.04, 0.02]));
        bake.params
            .insert("silvering".into(), ParamValue::Float(0.0));
    }
    beam_oak.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    beam_oak.parallax_depth = 0.006;
    // Little edge wear: the smart profile's wear lightens an arris towards a
    // worn stone's grey, which on a dark oak reads as dust.
    beam_oak.smart = Some(SmartProfile {
        edge_wear: 0.08,
        cavity_grime: 0.36,
        moss: 0.04,
        rising_damp: 0.20,
        tint_variation: 0.12,
        micro_detail: 0.20,
    });
    library
        .materials
        .insert("showcase:beam-oak".into(), beam_oak);

    let mut lime_wash = library.materials["library:plaster"].clone();
    lime_wash.base_color = [1.0, 0.96, 0.88];
    lime_wash.smart = Some(SmartProfile {
        edge_wear: 0.22,
        cavity_grime: 0.34,
        moss: 0.08,
        rising_damp: 0.28,
        tint_variation: 0.08,
        micro_detail: 0.24,
    });
    library
        .materials
        .insert("showcase:lime-wash".into(), lime_wash);

    let mut linen = library.materials["showcase:interior-plaster"].clone();
    linen.base_color = [0.96, 0.92, 0.84];
    linen.subsurface = Some(SubsurfaceProfile {
        color: [1.06, 0.98, 0.84],
        strength: 0.32,
        distortion: 0.42,
        power: 3.8,
    });
    library.materials.insert("showcase:linen".into(), linen);

    library.materials.insert(
        "showcase:book-red".into(),
        MaterialDefinition {
            base_color: [0.22, 0.048, 0.038],
            roughness: 0.68,
            ..MaterialDefinition::default()
        },
    );
    library.materials.insert(
        "showcase:book-blue".into(),
        MaterialDefinition {
            base_color: [0.042, 0.088, 0.18],
            roughness: 0.68,
            ..MaterialDefinition::default()
        },
    );
    library.materials.insert(
        "showcase:embers".into(),
        MaterialDefinition {
            base_color: [0.45, 0.12, 0.02],
            roughness: 0.85,
            emissive: [5.8, 1.8, 0.22],
            ..MaterialDefinition::default()
        },
    );
    // A bed of coals: dark, with a red-orange glow that stays under white.
    // A definition's `emissive` is drawn as written, whatever the camera's
    // exposure, so at the lamps' 5.8 a hearth's bed was a flat white slab in
    // every look. No graph, so no maps to bake.
    library.materials.insert(
        "showcase:coals".into(),
        MaterialDefinition {
            base_color: [0.05, 0.022, 0.016],
            roughness: 0.9,
            emissive: [0.42, 0.05, 0.003],
            ..MaterialDefinition::default()
        },
    );
    let mut cottage_glass = library.materials["library:glass"].clone();
    cottage_glass.interior_mapping = Some(InteriorMapping {
        room_size: [3.6, 2.7, 3.8],
        emission: [5.4, 3.6, 1.8],
        night_lit_fraction: 0.92,
        glass_reflectance: 0.12,
        blinds: 0.0,
    });
    library
        .materials
        .insert("showcase:cottage-glass".into(), cottage_glass);
    let mut keep_glass = library.materials["library:glass"].clone();
    keep_glass.interior_mapping = Some(InteriorMapping {
        room_size: [4.2, 3.6, 4.4],
        emission: [6.0, 3.8, 1.6],
        night_lit_fraction: 0.95,
        glass_reflectance: 0.14,
        blinds: 0.0,
    });
    library
        .materials
        .insert("showcase:keep-glass".into(), keep_glass);
    village_materials(&mut library);
    things_materials(&mut library);
    populate_materials(&mut library);
    library.materials.insert(
        "showcase:river-water".into(),
        MaterialDefinition {
            base_color: [0.22, 0.48, 0.46],
            roughness: 0.065,
            metallic: 0.0,
            tile_metres: [3.0, 3.0],
            water: Some(WaterProfile {
                deep_color: [0.008, 0.038, 0.052],
                clarity: 1.85,
                wave_amplitude: 0.42,
                wave_speed: 1.15,
                flow_direction: [0.85, 0.52],
                foam_strength: 0.72,
                ..WaterProfile::default()
            }),
            ..MaterialDefinition::default()
        },
    );
    let mut wet_riverbed = library.materials["library:rubble"].clone();
    wet_riverbed.base_color = [0.46, 0.50, 0.40];
    wet_riverbed.anti_tiling = Some(ashlar::AntiTiling::default());
    wet_riverbed.smart = Some(SmartProfile {
        edge_wear: 0.26,
        cavity_grime: 0.52,
        moss: 0.45,
        rising_damp: 0.35,
        tint_variation: 0.12,
        micro_detail: 0.34,
    });
    library
        .materials
        .insert("showcase:riverbed".into(), wet_riverbed);
    library.materials.extend(dark_city_materials().materials);
    library.materials.insert(
        "showcase:trim-stone".into(),
        MaterialDefinition {
            tile_metres: [2.0, 2.0],
            roughness: 1.0,
            metallic: 1.0,
            surface: Surface::Graph(Bake {
                graph: "trim:architectural".into(),
                params: BTreeMap::new(),
                resolution: 512,
            }),
            smart: Some(SmartProfile {
                edge_wear: 0.36,
                cavity_grime: 0.42,
                moss: 0.16,
                rising_damp: 0.25,
                tint_variation: 0.08,
                micro_detail: 0.36,
            }),
            ..MaterialDefinition::default()
        },
    );
    for (key, profile) in [
        (
            "library:ashlar-blocks",
            SmartProfile {
                edge_wear: 0.34,
                cavity_grime: 0.38,
                moss: 0.20,
                rising_damp: 0.30,
                tint_variation: 0.12,
                micro_detail: 0.38,
            },
        ),
        (
            "library:soi-cobblestone",
            SmartProfile {
                edge_wear: 0.28,
                cavity_grime: 0.44,
                moss: 0.24,
                rising_damp: 0.26,
                tint_variation: 0.12,
                micro_detail: 0.34,
            },
        ),
        (
            "library:brick",
            SmartProfile {
                edge_wear: 0.24,
                cavity_grime: 0.36,
                moss: 0.14,
                rising_damp: 0.28,
                tint_variation: 0.12,
                micro_detail: 0.30,
            },
        ),
        (
            "library:rubble",
            SmartProfile {
                edge_wear: 0.36,
                cavity_grime: 0.48,
                moss: 0.30,
                rising_damp: 0.28,
                tint_variation: 0.14,
                micro_detail: 0.40,
            },
        ),
        (
            "library:paving-slabs",
            SmartProfile {
                edge_wear: 0.22,
                cavity_grime: 0.32,
                moss: 0.14,
                rising_damp: 0.20,
                tint_variation: 0.10,
                micro_detail: 0.28,
            },
        ),
        (
            "library:rusted-steel",
            SmartProfile {
                edge_wear: 0.42,
                cavity_grime: 0.34,
                moss: 0.0,
                rising_damp: 0.18,
                tint_variation: 0.08,
                micro_detail: 0.22,
            },
        ),
        (
            "library:corrugated-steel",
            SmartProfile {
                edge_wear: 0.34,
                cavity_grime: 0.30,
                moss: 0.0,
                rising_damp: 0.16,
                tint_variation: 0.08,
                micro_detail: 0.16,
            },
        ),
        (
            "library:stone-cladding",
            SmartProfile {
                edge_wear: 0.26,
                cavity_grime: 0.32,
                moss: 0.10,
                rising_damp: 0.24,
                tint_variation: 0.10,
                micro_detail: 0.32,
            },
        ),
        (
            "library:clay-roof-tiles",
            SmartProfile {
                edge_wear: 0.24,
                cavity_grime: 0.40,
                moss: 0.28,
                rising_damp: 0.0,
                tint_variation: 0.14,
                micro_detail: 0.24,
            },
        ),
        (
            "library:pantiles",
            SmartProfile {
                edge_wear: 0.20,
                cavity_grime: 0.34,
                moss: 0.10,
                rising_damp: 0.0,
                tint_variation: 0.14,
                micro_detail: 0.20,
            },
        ),
        (
            "library:dressed-stone",
            SmartProfile {
                edge_wear: 0.40,
                cavity_grime: 0.36,
                moss: 0.12,
                rising_damp: 0.24,
                tint_variation: 0.10,
                micro_detail: 0.30,
            },
        ),
        (
            "library:plaster",
            SmartProfile {
                edge_wear: 0.20,
                cavity_grime: 0.30,
                moss: 0.05,
                rising_damp: 0.26,
                tint_variation: 0.10,
                micro_detail: 0.22,
            },
        ),
        (
            "library:formed-concrete",
            SmartProfile {
                edge_wear: 0.30,
                cavity_grime: 0.36,
                moss: 0.14,
                rising_damp: 0.32,
                tint_variation: 0.08,
                micro_detail: 0.26,
            },
        ),
        (
            "showcase:dark-metal",
            SmartProfile {
                edge_wear: 0.38,
                cavity_grime: 0.28,
                moss: 0.0,
                rising_damp: 0.0,
                tint_variation: 0.05,
                micro_detail: 0.18,
            },
        ),
    ] {
        if let Some(def) = library.materials.get_mut(key) {
            def.smart = Some(profile);
        }
    }
    for (key, profile) in [
        ("library:soi-cobblestone", 0.024_f32),
        ("library:soi-cobblestone-moss-light", 0.024),
        ("showcase:riverbed", 0.024),
        ("library:rubble", 0.026),
        ("library:clay-roof-tiles", 0.024),
        ("library:pantiles", 0.03),
        ("library:dressed-stone", 0.004),
        ("library:bedrock", 0.022),
        ("showcase:cliff-rock", 0.022),
        ("showcase:mossy-rock", 0.022),
        ("library:red-sandstone", 0.020),
        ("library:basalt", 0.022),
        ("library:ashlar-blocks", 0.018),
        ("library:tree-bark", 0.018),
        ("showcase:bark", 0.018),
        ("library:birch-bark", 0.012),
        ("library:brick", 0.014),
        ("library:stone-cladding", 0.014),
        ("showcase:corporate-stone", 0.014),
        ("library:paving-slabs", 0.012),
    ] {
        if let Some(def) = library.materials.get_mut(key) {
            def.parallax_depth = profile;
        }
    }

    // Tooling and tile courses are patterns: vary their repeat by the macro
    // tint alone, where the lattice would cut them.
    for key in ["library:dressed-stone", "library:pantiles"] {
        if let Some(def) = library.materials.get_mut(key) {
            def.anti_tiling = Some(ashlar::AntiTiling::macro_only());
        }
    }

    let mut canyon_talus = library.materials["library:rubble"].clone();
    canyon_talus.base_color = [0.78, 0.48, 0.32];
    canyon_talus.parallax_depth = 0.026;
    canyon_talus.horizon_occlusion = Some(1.38);
    canyon_talus.subsurface = Some(SubsurfaceProfile {
        color: [1.18, 0.52, 0.28],
        strength: 0.22,
        distortion: 0.52,
        power: 4.8,
    });
    canyon_talus.anti_tiling = Some(ashlar::AntiTiling::default());
    canyon_talus.smart = Some(SmartProfile {
        edge_wear: 0.38,
        cavity_grime: 0.44,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.12,
        micro_detail: 0.38,
    });
    library
        .materials
        .insert("showcase:canyon-talus".into(), canyon_talus);

    // Stronger sub-horizon specular/normal occlusion on deeply cleaved rock, cobble,
    // rubble, ashlar masonry and furrowed bark so sky cubemap reflections never leak
    // inside shadowed fissures or mortar joints.
    for (key, horizon) in [
        ("library:bedrock", 1.42),
        ("showcase:cliff-rock", 1.42),
        ("showcase:mossy-rock", 1.40),
        ("library:basalt", 1.45),
        ("library:red-sandstone", 1.38),
        ("library:rubble", 1.40),
        ("library:soi-cobblestone", 1.36),
        ("library:soi-cobblestone-moss-light", 1.36),
        ("library:soi-cobblestone-moss-heavy", 1.36),
        ("library:ashlar-blocks", 1.32),
        ("library:tree-bark", 1.34),
        ("showcase:bark", 1.34),
        ("library:birch-bark", 1.18),
    ] {
        if let Some(def) = library.materials.get_mut(key) {
            def.horizon_occlusion = Some(horizon);
        }
    }

    // 4-layer height-modulated terrain splat definitions (`[turf, rock, scree, road]`).
    for (splat_key, layers, sharpness, moss) in [
        (
            "showcase:valley-terrain",
            [
                "showcase:alpine-turf",
                "showcase:cliff-rock",
                "showcase:riverbed",
                "library:soi-cobblestone",
            ],
            0.80_f32,
            0.16_f32,
        ),
        (
            "showcase:alpine-terrain",
            [
                "showcase:alpine-turf",
                "showcase:cliff-rock",
                "library:rubble",
                "library:soi-cobblestone",
            ],
            0.78,
            0.14,
        ),
        (
            "showcase:autumn-terrain",
            [
                "showcase:autumn-turf",
                "showcase:mossy-rock",
                "library:moss-carpet",
                "library:soi-cobblestone-moss-light",
            ],
            0.78,
            0.22,
        ),
        (
            "showcase:canyon-terrain",
            [
                "library:desert-sand",
                "library:red-sandstone",
                "showcase:canyon-talus",
                "showcase:canyon-talus",
            ],
            0.78,
            0.0,
        ),
        (
            "showcase:timberline-terrain",
            [
                "library:snow",
                "library:basalt",
                "library:basalt",
                "library:basalt",
            ],
            0.80,
            0.0,
        ),
        (
            "showcase:mediterranean-terrain",
            [
                "showcase:mediterranean-turf",
                "showcase:cliff-rock",
                "library:rubble",
                "library:soi-cobblestone",
            ],
            0.78,
            0.06,
        ),
    ] {
        library.materials.insert(
            splat_key.into(),
            MaterialDefinition {
                anti_tiling: Some(ashlar::AntiTiling::default()),
                smart: Some(SmartProfile {
                    edge_wear: 0.14,
                    cavity_grime: 0.28,
                    moss,
                    rising_damp: 0.0,
                    tint_variation: 0.0,
                    micro_detail: 0.22,
                }),
                terrain_splat: Some(TerrainSplat {
                    layers: layers.map(String::from),
                    height_sharpness: sharpness,
                    triplanar_rock: true,
                }),
                ..MaterialDefinition::default()
            },
        );
    }

    // Hero gallery multi-lobe & craft surfaces (Core Tracks 2 & 3).
    let rescale = |def: &mut MaterialDefinition, metres: f32| {
        def.tile_scale = Some(metres / def.tile_metres[0]);
        def.tile_metres = [metres, metres];
    };

    // A cathedral's ashlar is laid bigger than a keep's: 0.3 m courses of
    // 0.6 m blocks (0.21 to 0.39 m and 0.42 to 0.78 m), at 1.2 times the
    // library's 0.25 m by 0.5 m.
    let mut gothic_ashlar = library.materials["library:ashlar-blocks"].clone();
    rescale(&mut gothic_ashlar, 2.4);
    gothic_ashlar.base_color = [0.96, 0.92, 0.84];
    gothic_ashlar.parallax_depth = 0.016;
    gothic_ashlar.horizon_occlusion = Some(1.30);
    gothic_ashlar.anti_tiling = Some(ashlar::AntiTiling::default());
    gothic_ashlar.smart = Some(SmartProfile {
        edge_wear: 0.42,
        cavity_grime: 0.44,
        moss: 0.14,
        rising_damp: 0.30,
        tint_variation: 0.08,
        micro_detail: 0.28,
    });
    library
        .materials
        .insert("showcase:gothic-ashlar".into(), gothic_ashlar);

    let mut gallery_paving = library.materials["library:paving-slabs"].clone();
    rescale(&mut gallery_paving, 2.20);
    gallery_paving.parallax_depth = 0.012;
    gallery_paving.horizon_occlusion = Some(1.22);
    gallery_paving.anti_tiling = Some(ashlar::AntiTiling::default());
    gallery_paving.smart = Some(SmartProfile {
        edge_wear: 0.28,
        cavity_grime: 0.36,
        moss: 0.12,
        rising_damp: 0.0,
        tint_variation: 0.08,
        micro_detail: 0.22,
    });
    library
        .materials
        .insert("showcase:gallery-paving".into(), gallery_paving);

    // At the library's own 0.8 m repeat: 0.2 m boards, a joiner's oak. The
    // 1.35 m this was laid at made them 0.34 m wide.
    let mut varnished_oak = library.materials["library:varnished-oak"].clone();
    let oak_base_tile = varnished_oak.tile_metres[0];
    varnished_oak.anti_tiling = Some(ashlar::AntiTiling::default());
    varnished_oak.clearcoat = Some(ClearcoatProfile {
        strength: 0.88,
        roughness: 0.06,
    });
    varnished_oak.smart = Some(SmartProfile {
        edge_wear: 0.22,
        cavity_grime: 0.26,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.06,
        micro_detail: 0.14,
    });
    library
        .materials
        .insert("showcase:varnished-oak".into(), varnished_oak.clone());

    // An oiled hull rather than a varnished one: with a mirror coat the
    // flanks reflect the bright sky at a grazing angle and read as grey, not
    // oak, since there is nothing local in the reflection.
    let mut hull_oak = varnished_oak;
    if let Surface::Graph(bake) = &mut hull_oak.surface {
        bake.params
            .insert("color".into(), ParamValue::Color([0.34, 0.17, 0.07]));
        bake.params.insert("gloss".into(), ParamValue::Float(0.1));
    }
    hull_oak.tile_metres = [1.20, 1.20];
    hull_oak.tile_scale = Some(1.20 / oak_base_tile);
    hull_oak.clearcoat = None;
    library
        .materials
        .insert("showcase:hull-oak".into(), hull_oak);

    for (key, color, crazing, coat_rough) in [
        ("showcase:glaze-cobalt", [0.07, 0.24, 0.56], 0.62, 0.042),
        ("showcase:glaze-celadon", [0.14, 0.38, 0.30], 0.56, 0.046),
        ("showcase:glaze-ochre", [0.56, 0.24, 0.07], 0.68, 0.050),
    ] {
        let mut glaze = library.materials["library:glazed-ceramic"].clone();
        if let Surface::Graph(bake) = &mut glaze.surface {
            bake.params.insert("color".into(), ParamValue::Color(color));
            bake.params
                .insert("crazing".into(), ParamValue::Float(crazing));
        }
        rescale(&mut glaze, 0.75);
        glaze.anti_tiling = Some(ashlar::AntiTiling::default());
        glaze.clearcoat = Some(ClearcoatProfile {
            strength: 0.96,
            roughness: coat_rough,
        });
        glaze.smart = Some(SmartProfile {
            edge_wear: 0.16,
            cavity_grime: 0.24,
            moss: 0.0,
            rising_damp: 0.0,
            tint_variation: 0.04,
            micro_detail: 0.08,
        });
        library.materials.insert(key.into(), glaze);
    }

    let mut brushed_steel = library.materials["library:brushed-steel"].clone();
    rescale(&mut brushed_steel, 0.85);
    brushed_steel.anti_tiling = Some(ashlar::AntiTiling {
        rotate: false,
        ..ashlar::AntiTiling::default()
    });
    brushed_steel.anisotropy = Some(AnisotropyProfile {
        strength: 0.82,
        rotation: 0.0,
    });
    brushed_steel.smart = Some(SmartProfile {
        edge_wear: 0.36,
        cavity_grime: 0.22,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.03,
        micro_detail: 0.10,
    });
    library
        .materials
        .insert("showcase:brushed-steel".into(), brushed_steel.clone());

    let mut gilded_bronze = brushed_steel;
    if let Surface::Graph(bake) = &mut gilded_bronze.surface {
        // Old gilding, worn and dulled: a deeper gold, and rough enough that
        // the open sky it mirrors under the vault blurs into its own tint.
        bake.params
            .insert("color".into(), ParamValue::Color([0.74, 0.47, 0.13]));
        bake.params
            .insert("roughness".into(), ParamValue::Float(0.36));
    }
    gilded_bronze.anisotropy = Some(AnisotropyProfile {
        strength: 0.68,
        rotation: std::f32::consts::FRAC_PI_2,
    });
    library
        .materials
        .insert("showcase:gilded-bronze".into(), gilded_bronze);

    let mut forged_iron = library.materials["library:forged-iron"].clone();
    rescale(&mut forged_iron, 0.85);
    forged_iron.parallax_depth = 0.008;
    forged_iron.anti_tiling = Some(ashlar::AntiTiling::default());
    forged_iron.smart = Some(SmartProfile {
        edge_wear: 0.52,
        cavity_grime: 0.42,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.05,
        micro_detail: 0.18,
    });
    library
        .materials
        .insert("showcase:forged-iron".into(), forged_iron);

    let mut roof_scales = library.materials["library:roof-scales"].clone();
    if let Surface::Graph(bake) = &mut roof_scales.surface {
        bake.params
            .insert("color".into(), ParamValue::Color([0.11, 0.16, 0.20]));
        bake.params
            .insert("roughness".into(), ParamValue::Float(0.42));
    }
    // At the library's own 1.6 m repeat: 0.2 m slates. The 0.85 m this was
    // laid at made them 0.11 m, a shingle rather than a slate.
    roof_scales.parallax_depth = 0.018;
    roof_scales.horizon_occlusion = Some(1.28);
    // Slates are a pattern: the lattice cut them in straight lines every
    // half repeat, so the repeat is varied by the macro tint alone.
    roof_scales.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    roof_scales.smart = Some(SmartProfile {
        edge_wear: 0.34,
        cavity_grime: 0.40,
        moss: 0.16,
        rising_damp: 0.0,
        tint_variation: 0.08,
        micro_detail: 0.22,
    });
    library
        .materials
        .insert("showcase:roof-scales".into(), roof_scales);

    for (key, cloth_rgb, sheen_rgb) in [
        (
            "showcase:woven-banner-crimson",
            [0.50, 0.06, 0.09],
            [0.48, 0.22, 0.16],
        ),
        (
            "showcase:woven-banner-azure",
            [0.07, 0.16, 0.48],
            [0.24, 0.34, 0.54],
        ),
    ] {
        let mut banner = library.materials["library:woven-banner"].clone();
        if let Surface::Graph(bake) = &mut banner.surface {
            bake.params
                .insert("color".into(), ParamValue::Color(cloth_rgb));
            bake.params
                .insert("brocade".into(), ParamValue::Float(0.32));
        }
        rescale(&mut banner, 0.95);
        banner.double_sided = true;
        banner.anti_tiling = Some(ashlar::AntiTiling {
            rotate: false,
            ..ashlar::AntiTiling::default()
        });
        banner.sheen = Some(SheenProfile {
            color: sheen_rgb,
            roughness: 0.46,
        });
        banner.smart = Some(SmartProfile {
            edge_wear: 0.18,
            cavity_grime: 0.24,
            moss: 0.0,
            rising_damp: 0.0,
            tint_variation: 0.04,
            micro_detail: 0.16,
        });
        library.materials.insert(key.into(), banner);
    }

    let mut stained_glass = library.materials["library:stained-glass"].clone();
    if let Surface::Graph(bake) = &mut stained_glass.surface {
        bake.params.insert("glow".into(), ParamValue::Float(0.26));
    }
    rescale(&mut stained_glass, 1.05);
    stained_glass.double_sided = true;
    stained_glass.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    stained_glass.stained_glass = Some(StainedGlassProfile {
        transmission: 0.86,
        thickness: 0.78,
        ior: 1.52,
        glow: 0.38,
    });
    library
        .materials
        .insert("showcase:stained-glass".into(), stained_glass);

    library
}

/// A copy of `base` with its graph's parameter `name` set to `value`.
fn with_param(
    library: &MaterialLibrary,
    base: &str,
    name: &str,
    value: ParamValue,
) -> MaterialDefinition {
    let mut definition = library.materials[base].clone();
    if let Surface::Graph(bake) = &mut definition.surface {
        bake.params.insert(name.into(), value);
    }
    definition
}

/// The village houses' materials: glass near and far, renders, paints, roof tiles, interior
/// plasters, cloth and the lamps.
///
/// The paints and cloths each bake their graph once, near white, and take their colour from
/// the definition's base colour, so five paints share one set of maps and three cloths
/// another.
#[allow(
    clippy::too_many_lines,
    reason = "the village's materials in one place"
)]
fn village_materials(library: &mut MaterialLibrary) {
    let window = library.materials["library:window-glass"].clone();
    for (key, tint, opacity, reflectance, glow) in [
        (
            "showcase:leaded-glass",
            [0.84, 0.92, 0.86],
            0.18,
            0.045,
            [1.3, 0.85, 0.45],
        ),
        (
            "showcase:keep-window-glass",
            [0.86, 0.90, 0.88],
            0.16,
            0.04,
            [1.3, 0.85, 0.40],
        ),
    ] {
        let mut glass = window.clone();
        glass.glazing = Some(GlazingProfile {
            tint,
            opacity,
            reflectance,
            glow,
            glow_from: 40.0,
        });
        library.materials.insert(key.into(), glass);
    }
    let mut far = library.materials["library:glass"].clone();
    far.interior_mapping = Some(InteriorMapping {
        room_size: [3.4, 2.7, 3.6],
        emission: [4.6, 3.1, 1.6],
        night_lit_fraction: 1.0,
        glass_reflectance: 0.08,
        blinds: 0.0,
    });
    library
        .materials
        .insert("showcase:house-glass-far".into(), far);

    let mut ochre = library.materials["showcase:lime-wash"].clone();
    ochre.base_color = [1.0, 0.80, 0.55];
    library
        .materials
        .insert("showcase:render-ochre".into(), ochre);

    let boards = with_param(
        library,
        "library:painted-boards",
        "color",
        ParamValue::Color([0.86, 0.86, 0.84]),
    );
    for (key, colour) in [
        ("showcase:paint-white", [0.92, 0.90, 0.85]),
        ("showcase:paint-green", [0.35, 0.50, 0.38]),
        ("showcase:paint-blue", [0.36, 0.45, 0.62]),
        ("showcase:paint-oxblood", [0.45, 0.16, 0.13]),
        ("showcase:paint-black", [0.12, 0.12, 0.12]),
    ] {
        let mut paint = boards.clone();
        paint.base_color = colour;
        library.materials.insert(key.into(), paint);
    }

    let mut dark_tiles = library.materials["library:clay-roof-tiles"].clone();
    dark_tiles.base_color = [0.72, 0.72, 0.72];
    library
        .materials
        .insert("showcase:clay-tiles-dark".into(), dark_tiles);

    for (key, colour) in [
        ("showcase:plaster-ochre", [1.0, 0.86, 0.62]),
        ("showcase:plaster-sage", [0.78, 0.86, 0.72]),
        ("showcase:plaster-blue", [0.74, 0.82, 0.92]),
        ("showcase:plaster-rose", [0.98, 0.80, 0.76]),
    ] {
        let mut plaster = library.materials["showcase:interior-plaster"].clone();
        plaster.base_color = colour;
        library.materials.insert(key.into(), plaster);
    }

    let mut cloth = with_param(
        library,
        "library:woven-banner",
        "color",
        ParamValue::Color([0.82, 0.80, 0.76]),
    );
    cloth.sheen = Some(SheenProfile {
        color: [0.5, 0.46, 0.42],
        roughness: 0.5,
    });
    for (key, colour) in [
        ("showcase:rug-madder", [0.62, 0.22, 0.16]),
        ("showcase:rug-indigo", [0.22, 0.28, 0.48]),
        ("showcase:curtain-madder", [0.78, 0.38, 0.30]),
    ] {
        let mut weave = cloth.clone();
        weave.base_color = colour;
        library.materials.insert(key.into(), weave);
    }

    library.materials.insert(
        "showcase:lamp-glow".into(),
        MaterialDefinition {
            base_color: [0.90, 0.85, 0.70],
            roughness: 0.4,
            emissive: [8.0, 3.3, 0.85],
            ..MaterialDefinition::default()
        },
    );
    // A pendant's shade: warm parchment that glows by itself, as a shade lit from inside
    // does. No graph, so no maps to bake.
    library.materials.insert(
        "showcase:lamp-shade".into(),
        MaterialDefinition {
            base_color: [0.78, 0.64, 0.42],
            roughness: 0.85,
            emissive: [2.2, 0.95, 0.26],
            ..MaterialDefinition::default()
        },
    );
    // The household's bowls, jugs, basins, pots and tub: a brown earthenware glaze, lightly
    // crazed and worn at the rims, in place of the library's blue. The colour is linear: a
    // lamp-lit glaze of 0.48 reads as cream, so the brown is darker than it looks written down.
    let mut earthenware = library.materials["library:glazed-ceramic"].clone();
    if let Surface::Graph(bake) = &mut earthenware.surface {
        bake.params
            .insert("color".into(), ParamValue::Color([0.30, 0.17, 0.08]));
        bake.params
            .insert("crazing".into(), ParamValue::Float(0.25));
    }
    // At the library's 0.35 m tile a crazing cell is two centimetres across, so a cup
    // reads as crazy paving. A glaze crazes in cells of a few millimetres: a 0.12 m tile
    // makes them about 7 mm, and lighter.
    if let Surface::Graph(bake) = &mut earthenware.surface {
        bake.params
            .insert("crazing".into(), ParamValue::Float(0.15));
    }
    earthenware.tile_scale = Some(0.12 / earthenware.tile_metres[0]);
    earthenware.tile_metres = [0.12, 0.12];
    earthenware.clearcoat = Some(ClearcoatProfile {
        strength: 0.6,
        roughness: 0.18,
    });
    earthenware.smart = Some(SmartProfile {
        edge_wear: 0.20,
        cavity_grime: 0.30,
        ..SmartProfile::default()
    });
    library
        .materials
        .insert("showcase:earthenware".into(), earthenware);
}

/// The definitions the reference things wear, in the order
/// `things_materials` adds them.
pub const THINGS_MATERIALS: [&str; 19] = [
    "showcase:furniture-oak",
    "showcase:furniture-oak-inner",
    "showcase:oak-end-grain",
    "showcase:bedsheet",
    "showcase:blanket-madder",
    "showcase:blanket-indigo",
    "showcase:mattress-ticking",
    "showcase:book-cloth",
    "showcase:book-leather",
    "showcase:page-block",
    "showcase:cargo-polymer",
    "showcase:case-rubber",
    "showcase:case-metal",
    "showcase:status-green",
    "showcase:status-red",
    "showcase:thermal-blanket",
    "showcase:pod-foam",
    "showcase:slate-screen",
    "showcase:pewter",
];

/// The atlas definitions among [`THINGS_MATERIALS`]: a cell is picked by the
/// element's UV offset, so the anti-tiling lattice, which would mix cells,
/// stays off.
pub const THINGS_ATLASES: [&str; 3] = [
    "showcase:book-cloth",
    "showcase:book-leather",
    "showcase:slate-screen",
];

/// The reference things' materials: furniture oak, bedding, books and the
/// sci-fi kit's cases, each over a library graph.
///
/// Woven and grained surfaces are patterns, so their repeat is varied by the
/// macro tint alone; the atlases and the end grain take no anti-tiling at
/// all, because the lattice would mix cells or cut rings.
#[allow(clippy::too_many_lines, reason = "the things' materials in one place")]
fn things_materials(library: &mut MaterialLibrary) {
    let quiet = |edge_wear: f32, cavity_grime: f32| SmartProfile {
        edge_wear,
        cavity_grime,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.08,
        micro_detail: 0.16,
    };
    let rescale = |def: &mut MaterialDefinition, metres: f32| {
        def.tile_scale = Some(metres / def.tile_metres[0]);
        def.tile_metres = [metres, metres];
    };

    // Oak aged dark under oil and soot, as a farmhouse's furniture is. Its
    // edge wear is low: the smart profile lightens an arris toward grey,
    // which on a dark oak reads as dust.
    let mut oak = with_param(
        library,
        "library:joinery-oak",
        "color",
        ParamValue::Color([0.19, 0.11, 0.055]),
    );
    oak.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    oak.smart = Some(quiet(0.10, 0.38));
    library
        .materials
        .insert("showcase:furniture-oak".into(), oak.clone());
    // The inside of a chest: unoiled, darker, with no coat.
    let mut inner = oak.clone();
    inner.base_color = [0.62, 0.6, 0.58];
    inner.clearcoat = None;
    library
        .materials
        .insert("showcase:furniture-oak-inner".into(), inner);
    // End grain at 0.4 m a repeat: rings of about five millimetres.
    let mut end = oak;
    if let Surface::Graph(bake) = &mut end.surface {
        bake.params
            .insert("end_grain".into(), ParamValue::Float(1.0));
    }
    rescale(&mut end, 0.4);
    end.anti_tiling = None;
    end.clearcoat = None;
    end.smart = Some(quiet(0.0, 0.4));
    library
        .materials
        .insert("showcase:oak-end-grain".into(), end);

    let mut sheet = with_param(
        library,
        "library:linen-weave",
        "color",
        ParamValue::Color([0.82, 0.79, 0.71]),
    );
    sheet.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    sheet.smart = Some(quiet(0.0, 0.25));
    library.materials.insert("showcase:bedsheet".into(), sheet);

    for (key, ground, stripe) in [
        (
            "showcase:blanket-madder",
            [0.30, 0.065, 0.04],
            [0.62, 0.52, 0.34],
        ),
        (
            "showcase:blanket-indigo",
            [0.045, 0.07, 0.17],
            [0.56, 0.50, 0.40],
        ),
    ] {
        let mut blanket = with_param(
            library,
            "library:wool-twill",
            "color",
            ParamValue::Color(ground),
        );
        if let Surface::Graph(bake) = &mut blanket.surface {
            bake.params
                .insert("stripe_color".into(), ParamValue::Color(stripe));
            bake.params.insert("stripes".into(), ParamValue::Float(1.0));
        }
        blanket.anti_tiling = Some(ashlar::AntiTiling::macro_only());
        blanket.smart = Some(quiet(0.0, 0.3));
        library.materials.insert(key.into(), blanket);
    }

    let mut ticking = library.materials["library:ticking"].clone();
    ticking.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    ticking.smart = Some(quiet(0.0, 0.3));
    library
        .materials
        .insert("showcase:mattress-ticking".into(), ticking.clone());
    let mut foam = ticking;
    if let Surface::Graph(bake) = &mut foam.surface {
        bake.params
            .insert("color".into(), ParamValue::Color([0.50, 0.53, 0.55]));
        bake.params.insert("stripes".into(), ParamValue::Float(0.0));
    }
    library.materials.insert("showcase:pod-foam".into(), foam);

    let mut cloth = library.materials["library:book-cloth"].clone();
    cloth.anti_tiling = None;
    cloth.smart = Some(quiet(0.0, 0.3));
    library
        .materials
        .insert("showcase:book-cloth".into(), cloth.clone());
    // Every cell a hide: a shelf of leather bindings.
    let mut bound = cloth;
    if let Surface::Graph(bake) = &mut bound.surface {
        bake.params.insert("leather".into(), ParamValue::Float(1.0));
    }
    // A dressed hide has a little polish; more and it is a plastic folder.
    bound.clearcoat = Some(ClearcoatProfile {
        strength: 0.1,
        roughness: 0.45,
    });
    library
        .materials
        .insert("showcase:book-leather".into(), bound);

    let mut pages = library.materials["library:paper-block"].clone();
    pages.smart = Some(quiet(0.0, 0.35));
    library
        .materials
        .insert("showcase:page-block".into(), pages);

    for (key, colour, roughness, scuff, wear) in [
        (
            "showcase:cargo-polymer",
            [0.17, 0.19, 0.14],
            0.55,
            0.5,
            0.30,
        ),
        (
            "showcase:case-rubber",
            [0.035, 0.035, 0.037],
            0.85,
            0.3,
            0.0,
        ),
    ] {
        let mut polymer = with_param(
            library,
            "library:moulded-polymer",
            "color",
            ParamValue::Color(colour),
        );
        if let Surface::Graph(bake) = &mut polymer.surface {
            bake.params
                .insert("roughness".into(), ParamValue::Float(roughness));
            bake.params.insert("scuff".into(), ParamValue::Float(scuff));
        }
        polymer.smart = Some(quiet(wear, 0.35));
        library.materials.insert(key.into(), polymer);
    }

    // Edge wear on a metal brightens and smooths an arris: the dye worn
    // through to the aluminium.
    let mut metal = library.materials["library:anodised-metal"].clone();
    metal.smart = Some(quiet(0.45, 0.25));
    library
        .materials
        .insert("showcase:case-metal".into(), metal);

    for (key, colour) in [
        ("showcase:status-green", [0.2, 1.0, 0.35]),
        ("showcase:status-red", [1.0, 0.12, 0.06]),
    ] {
        let mut status = with_param(
            library,
            "library:status-strip",
            "color",
            ParamValue::Color(colour),
        );
        if let Surface::Graph(bake) = &mut status.surface {
            bake.params.insert("lit".into(), ParamValue::Float(16.0));
        }
        library.materials.insert(key.into(), status);
    }
    // A slate's screen: the strip's cells at four millimetres, two in five
    // lit at random, in a cool cyan and dimmer than a status light.
    let mut screen = with_param(
        library,
        "library:status-strip",
        "color",
        ParamValue::Color([0.3, 0.8, 1.0]),
    );
    if let Surface::Graph(bake) = &mut screen.surface {
        bake.params.insert("lit".into(), ParamValue::Float(0.0));
        bake.params
            .insert("scatter".into(), ParamValue::Float(0.42));
    }
    rescale(&mut screen, 0.064);
    screen.emissive = [2.5; 3];
    screen.anti_tiling = None;
    library
        .materials
        .insert("showcase:slate-screen".into(), screen);

    let mut thermal = with_param(
        library,
        "library:ripstop",
        "color",
        ParamValue::Color([0.40, 0.42, 0.44]),
    );
    if let Surface::Graph(bake) = &mut thermal.surface {
        bake.params
            .insert("metallic".into(), ParamValue::Float(0.35));
    }
    thermal.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    library
        .materials
        .insert("showcase:thermal-blanket".into(), thermal);

    // Pewter for a tankard: the forged iron, lighter and well polished.
    let mut pewter = with_param(
        library,
        "library:forged-iron",
        "tint",
        ParamValue::Color([0.70, 0.70, 0.68]),
    );
    if let Surface::Graph(bake) = &mut pewter.surface {
        bake.params.insert("polish".into(), ParamValue::Float(0.8));
    }
    rescale(&mut pewter, 0.5);
    pewter.smart = Some(quiet(0.3, 0.3));
    library.materials.insert("showcase:pewter".into(), pewter);
}

/// The definitions the populated settlement's things wear, in the order
/// `populate_materials` adds them: sixteen over the yard's, kitchen's and
/// walls' graphs, thirteen over graphs the library already had, and six flat
/// colours with no maps.
pub const POPULATE_MATERIALS: [&str; 35] = [
    "showcase:weathered-oak",
    "showcase:withy",
    "showcase:wattle",
    "showcase:straw",
    "showcase:skep",
    "showcase:hemp-rope",
    "showcase:twine",
    "showcase:drystone",
    "showcase:crust",
    "showcase:cheese-rind",
    "showcase:onion-skin",
    "showcase:dried-herb",
    "showcase:leaf",
    "showcase:screen-cyan",
    "showcase:screen-off",
    "showcase:painting",
    "showcase:sacking",
    "showcase:stoneware",
    "showcase:bottle-glass",
    "showcase:copper",
    "showcase:cast-iron",
    "showcase:cloak-wool",
    "showcase:wall-hanging",
    "showcase:awning",
    "showcase:painted-board",
    "showcase:picket-white",
    "showcase:garden-soil",
    "showcase:conduit",
    "showcase:core-glow",
    "showcase:tallow",
    "showcase:cheese-paste",
    "showcase:stew",
    "showcase:still-water",
    "showcase:torch-pitch",
    "showcase:parchment",
];

/// The atlas definitions among [`POPULATE_MATERIALS`], which take no
/// anti-tiling lattice.
pub const POPULATE_ATLASES: [&str; 3] = [
    "showcase:screen-cyan",
    "showcase:screen-off",
    "showcase:painting",
];

/// The populated settlement's materials: yard and barn surfaces, food,
/// screens and paintings over the new graphs; sacking, glazes, metals, wool
/// and paint over the old ones; and wax, cheese, stew, water, pitch and
/// parchment as flat colours.
///
/// Things outdoors take a smart profile with moss and damp; things indoors a
/// quiet one. Woven, laid and coursed surfaces are patterns, so their repeat
/// is varied by the macro tint alone, and the atlases take no anti-tiling.
#[allow(
    clippy::too_many_lines,
    reason = "the populated settlement's materials in one place"
)]
fn populate_materials(library: &mut MaterialLibrary) {
    let quiet = |edge_wear: f32, cavity_grime: f32| SmartProfile {
        edge_wear,
        cavity_grime,
        moss: 0.0,
        rising_damp: 0.0,
        tint_variation: 0.08,
        micro_detail: 0.16,
    };
    let outdoor = |edge_wear: f32, cavity_grime: f32, moss: f32| SmartProfile {
        edge_wear,
        cavity_grime,
        moss,
        rising_damp: 0.2,
        tint_variation: 0.12,
        micro_detail: 0.22,
    };
    let rescale = |def: &mut MaterialDefinition, metres: f32| {
        let scale = metres / def.tile_metres[0];
        def.tile_scale = Some(scale);
        def.tile_metres = [metres, def.tile_metres[1] * scale];
    };
    let set = |def: &mut MaterialDefinition, name: &str, value: ParamValue| {
        if let Surface::Graph(bake) = &mut def.surface {
            bake.params.insert(name.into(), value);
        }
    };
    let insert = |library: &mut MaterialLibrary, key: &str, def: MaterialDefinition| {
        library.materials.insert(key.into(), def);
    };

    // Over the new graphs.
    let mut oak = library.materials["library:weathered-wood"].clone();
    oak.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    oak.smart = Some(outdoor(0.22, 0.42, 0.10));
    insert(library, "showcase:weathered-oak", oak);

    let mut withy = library.materials["library:wicker"].clone();
    withy.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    withy.smart = Some(quiet(0.0, 0.35));
    insert(library, "showcase:withy", withy.clone());
    // A hurdle's rods: the wattle weave laid at 0.6 m, so a rod is 15 to 19
    // millimetres and the sails 15 cm apart.
    let mut wattle = withy;
    set(&mut wattle, "pattern", ParamValue::Float(2.0));
    set(&mut wattle, "peel", ParamValue::Float(0.05));
    rescale(&mut wattle, 0.6);
    wattle.smart = Some(outdoor(0.0, 0.4, 0.12));
    insert(library, "showcase:wattle", wattle);

    let mut straw = library.materials["library:straw"].clone();
    set(&mut straw, "form", ParamValue::Float(1.0));
    straw.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    straw.smart = Some(quiet(0.0, 0.3));
    insert(library, "showcase:straw", straw.clone());
    let mut skep = straw;
    set(&mut skep, "form", ParamValue::Float(2.0));
    set(&mut skep, "weather", ParamValue::Float(0.35));
    skep.smart = Some(outdoor(0.0, 0.35, 0.04));
    insert(library, "showcase:skep", skep);

    let mut rope = library.materials["library:rope"].clone();
    rope.anti_tiling = None;
    rope.smart = Some(quiet(0.0, 0.3));
    insert(library, "showcase:hemp-rope", rope.clone());
    // Twine: a tight lay and paler, hairier fibre.
    let mut twine = rope;
    set(&mut twine, "lay", ParamValue::Float(0.015));
    set(&mut twine, "fuzz", ParamValue::Float(0.6));
    set(&mut twine, "color", ParamValue::Color([0.55, 0.46, 0.31]));
    insert(library, "showcase:twine", twine);

    let mut drystone = library.materials["library:drystone"].clone();
    drystone.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    drystone.smart = Some(outdoor(0.2, 0.45, 0.2));
    insert(library, "showcase:drystone", drystone);

    for (key, kind) in [
        ("showcase:crust", 0.0),
        ("showcase:cheese-rind", 1.0),
        ("showcase:onion-skin", 2.0),
        ("showcase:dried-herb", 3.0),
        ("showcase:leaf", 4.0),
    ] {
        let mut food = library.materials["library:produce"].clone();
        set(&mut food, "kind", ParamValue::Float(kind));
        food.anti_tiling = Some(ashlar::AntiTiling::macro_only());
        insert(library, key, food);
    }

    let mut screen = library.materials["library:screen"].clone();
    screen.anti_tiling = None;
    insert(library, "showcase:screen-cyan", screen.clone());
    // A screen switched off: the glass and bezel, with nothing lit.
    let mut off = screen;
    set(&mut off, "glow", ParamValue::Float(0.0));
    off.emissive = [0.0; 3];
    insert(library, "showcase:screen-off", off);

    let mut painting = library.materials["library:painted-canvas"].clone();
    painting.anti_tiling = None;
    painting.smart = Some(quiet(0.0, 0.25));
    insert(library, "showcase:painting", painting);

    // Over the graphs the library already had.
    // Sacking: a coarse tan linen, soiled, with threads of about six
    // millimetres.
    let mut sacking = with_param(
        library,
        "library:linen-weave",
        "color",
        ParamValue::Color([0.40, 0.30, 0.17]),
    );
    set(&mut sacking, "soil", ParamValue::Float(0.6));
    rescale(&mut sacking, 0.75);
    sacking.subsurface = None;
    sacking.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    sacking.smart = Some(quiet(0.0, 0.4));
    insert(library, "showcase:sacking", sacking);

    // A salt glaze: grey-brown, barely crazed, half matt.
    let mut stoneware = with_param(
        library,
        "library:glazed-ceramic",
        "color",
        ParamValue::Color([0.30, 0.25, 0.18]),
    );
    set(&mut stoneware, "crazing", ParamValue::Float(0.05));
    stoneware.tile_scale = Some(0.12 / stoneware.tile_metres[0]);
    stoneware.tile_metres = [0.12, 0.12];
    stoneware.clearcoat = Some(ClearcoatProfile {
        strength: 0.4,
        roughness: 0.3,
    });
    stoneware.smart = Some(quiet(0.2, 0.3));
    insert(library, "showcase:stoneware", stoneware.clone());
    // Bottle glass: a deep green, smooth under a strong coat.
    let mut bottle = stoneware;
    set(&mut bottle, "color", ParamValue::Color([0.02, 0.07, 0.03]));
    set(&mut bottle, "crazing", ParamValue::Float(0.0));
    bottle.clearcoat = Some(ClearcoatProfile {
        strength: 0.9,
        roughness: 0.04,
    });
    bottle.smart = Some(quiet(0.05, 0.2));
    insert(library, "showcase:bottle-glass", bottle);

    let mut copper = with_param(
        library,
        "library:forged-iron",
        "tint",
        ParamValue::Color([0.80, 0.46, 0.30]),
    );
    set(&mut copper, "polish", ParamValue::Float(0.35));
    rescale(&mut copper, 0.5);
    copper.smart = Some(quiet(0.35, 0.4));
    insert(library, "showcase:copper", copper);
    let mut cast = with_param(
        library,
        "library:forged-iron",
        "tint",
        ParamValue::Color([0.20, 0.20, 0.21]),
    );
    set(&mut cast, "polish", ParamValue::Float(0.2));
    rescale(&mut cast, 0.5);
    cast.smart = Some(quiet(0.4, 0.45));
    insert(library, "showcase:cast-iron", cast);

    let mut cloak = with_param(
        library,
        "library:wool-twill",
        "color",
        ParamValue::Color([0.10, 0.10, 0.065]),
    );
    set(&mut cloak, "stripes", ParamValue::Float(0.0));
    cloak.double_sided = true;
    cloak.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    cloak.smart = Some(quiet(0.0, 0.3));
    insert(library, "showcase:cloak-wool", cloak);
    let mut hanging = with_param(
        library,
        "library:wool-twill",
        "color",
        ParamValue::Color([0.28, 0.09, 0.045]),
    );
    set(
        &mut hanging,
        "stripe_color",
        ParamValue::Color([0.55, 0.42, 0.16]),
    );
    set(&mut hanging, "stripes", ParamValue::Float(1.0));
    hanging.double_sided = true;
    hanging.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    hanging.smart = Some(quiet(0.0, 0.3));
    insert(library, "showcase:wall-hanging", hanging);

    // An awning: ticking at six times its size, so a stripe is nine
    // centimetres, in cream and a faded red.
    let mut awning = with_param(
        library,
        "library:ticking",
        "color",
        ParamValue::Color([0.70, 0.66, 0.55]),
    );
    set(&mut awning, "stripe", ParamValue::Color([0.36, 0.06, 0.04]));
    rescale(&mut awning, 3.0);
    awning.double_sided = true;
    awning.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    awning.smart = Some(outdoor(0.0, 0.35, 0.0));
    insert(library, "showcase:awning", awning);

    let mut board = with_param(
        library,
        "library:painted-boards",
        "color",
        ParamValue::Color([0.22, 0.32, 0.25]),
    );
    board.anti_tiling = Some(ashlar::AntiTiling::macro_only());
    board.smart = Some(outdoor(0.3, 0.35, 0.04));
    insert(library, "showcase:painted-board", board.clone());
    let mut picket = board;
    set(&mut picket, "color", ParamValue::Color([0.78, 0.75, 0.66]));
    set(&mut picket, "age", ParamValue::Float(0.55));
    picket.smart = Some(outdoor(0.35, 0.4, 0.08));
    insert(library, "showcase:picket-white", picket);

    // Dug soil: the rubble's broken stone, taken to a dark brown and laid at
    // 0.3 m, so the stones are crumbs of earth.
    let mut soil = with_param(library, "library:rubble", "dust", ParamValue::Float(0.2));
    soil.base_color = [0.42, 0.30, 0.20];
    rescale(&mut soil, 0.3);
    soil.anti_tiling = Some(ashlar::AntiTiling::default());
    insert(library, "showcase:garden-soil", soil);

    let mut conduit = with_param(
        library,
        "library:painted-metal",
        "color",
        ParamValue::Color([0.45, 0.42, 0.25]),
    );
    set(&mut conduit, "wear", ParamValue::Float(0.3));
    conduit.smart = Some(quiet(0.3, 0.3));
    insert(library, "showcase:conduit", conduit);

    let mut glow = library.materials["library:emissive-strip"].clone();
    glow.base_color = [0.55, 0.92, 1.0];
    glow.emissive = [1.5, 4.0, 5.0];
    insert(library, "showcase:core-glow", glow);

    // Flat, with no graph and no maps.
    let flat = |base_color: [f32; 3], roughness: f32| MaterialDefinition {
        base_color,
        roughness,
        ..MaterialDefinition::default()
    };
    // Wax lets the light through, as a lit candle shows.
    let mut tallow = flat([0.86, 0.80, 0.62], 0.55);
    tallow.subsurface = Some(SubsurfaceProfile {
        color: [1.0, 0.86, 0.62],
        strength: 0.4,
        distortion: 0.4,
        power: 3.0,
    });
    insert(library, "showcase:tallow", tallow);
    let mut paste = flat([0.74, 0.58, 0.28], 0.6);
    paste.subsurface = Some(SubsurfaceProfile {
        color: [1.0, 0.85, 0.5],
        strength: 0.2,
        distortion: 0.3,
        power: 3.0,
    });
    insert(library, "showcase:cheese-paste", paste);
    insert(library, "showcase:stew", flat([0.16, 0.07, 0.03], 0.25));
    insert(
        library,
        "showcase:still-water",
        flat([0.02, 0.03, 0.03], 0.05),
    );
    insert(
        library,
        "showcase:torch-pitch",
        flat([0.03, 0.025, 0.02], 0.45),
    );
    insert(library, "showcase:parchment", flat([0.66, 0.56, 0.40], 0.8));
}

/// Corporate customizations: a repeat that closes across 3.8 m storeys and
/// two lit facade accents. All textured surfaces instance the default graphs.
pub fn corporate_materials() -> MaterialLibrary {
    let defaults = ashlar_material::stdlib::materials();
    let mut materials = BTreeMap::new();
    for (key, base) in [
        ("showcase:corporate-stone", "library:stone-cladding"),
        ("showcase:corporate-concrete", "library:formed-concrete"),
    ] {
        let mut definition = defaults.materials[base].clone();
        definition.tile_scale = Some(1.9 / definition.tile_metres[0]);
        definition.tile_metres = [1.9; 2];
        definition.smart = Some(SmartProfile {
            edge_wear: 0.22,
            cavity_grime: 0.28,
            moss: 0.0,
            rising_damp: 0.22,
            tint_variation: 0.08,
            micro_detail: 0.26,
        });
        materials.insert(key.into(), definition);
    }
    let mut glass = defaults.materials["library:glass"].clone();
    glass.interior_mapping = Some(InteriorMapping {
        room_size: [4.0, 3.8, 4.5],
        emission: [4.2, 3.6, 2.7],
        night_lit_fraction: 0.42,
        glass_reflectance: 0.14,
        ..InteriorMapping::default()
    });
    materials.insert("showcase:corporate-glass".into(), glass);

    let mut occupied = defaults.materials["library:glass"].clone();
    occupied.emissive = [0.0; 3];
    occupied.interior_mapping = Some(InteriorMapping {
        room_size: [4.0, 3.8, 4.5],
        emission: [6.4, 5.0, 3.4],
        night_lit_fraction: 0.94,
        glass_reflectance: 0.10,
        ..InteriorMapping::default()
    });
    materials.insert("showcase:occupied-glass".into(), occupied);
    materials.insert(
        "showcase:signal".into(),
        MaterialDefinition {
            base_color: [0.55, 0.24, 0.045],
            roughness: 0.55,
            emissive: [0.8, 0.3, 0.05],
            ..MaterialDefinition::default()
        },
    );
    MaterialLibrary { materials }
}

/// The dark city's surfaces: stained and dark concrete, wet streets, neon,
/// windows lit from inside and sodium street light.
///
/// Every textured one instances a default graph with a handful of bindings,
/// because each distinct binding is its own bake; the lit ones differ only in
/// the definition's `emissive`, which costs nothing.
#[expect(clippy::too_many_lines, reason = "one library, key by key")]
pub fn dark_city_materials() -> MaterialLibrary {
    let defaults = ashlar_material::stdlib::materials();
    let bound = |base: &str, params: &[(&str, ParamValue)]| {
        let mut definition = defaults.materials[base].clone();
        if let Surface::Graph(bake) = &mut definition.surface {
            for (name, value) in params {
                bake.params.insert((*name).into(), *value);
            }
        }
        definition
    };
    let mut materials = BTreeMap::new();
    // Vehicle enamel, smoked safety glass and the optical faces inside the
    // lamp bowls. Road grit belongs to the separate wheel lips and rockers.
    for (key, base_color, roughness, metallic) in [
        ("showcase:car-graphite", [0.25, 0.25, 0.28], 0.29, 0.39),
        ("showcase:car-oxblood", [0.49, 0.16, 0.15], 0.28, 0.32),
        ("showcase:car-blue", [0.18, 0.31, 0.40], 0.27, 0.42),
        ("showcase:car-pewter", [0.60, 0.60, 0.61], 0.31, 0.52),
        ("showcase:car-glass", [0.081, 0.089, 0.084], 0.18, 0.12),
    ] {
        materials.insert(
            key.into(),
            MaterialDefinition {
                base_color,
                roughness,
                metallic,
                ..MaterialDefinition::default()
            },
        );
    }
    for (key, base_color, emissive) in [
        ("showcase:headlamp", [0.53, 0.58, 0.58], [0.63, 0.70, 0.72]),
        (
            "showcase:hire-lamp",
            [0.81, 0.53, 0.13],
            [1.45, 0.70, 0.085],
        ),
        (
            "showcase:tail-lamp",
            [0.44, 0.045, 0.029],
            [0.82, 0.015, 0.007],
        ),
    ] {
        materials.insert(
            key.into(),
            MaterialDefinition {
                base_color,
                emissive,
                roughness: 0.23,
                metallic: 0.12,
                ..MaterialDefinition::default()
            },
        );
    }
    let concrete = |color: [f32; 3]| {
        let mut definition = bound(
            "library:formed-concrete",
            &[("color", ParamValue::Color(color))],
        );
        definition.tile_scale = Some(1.9 / definition.tile_metres[0]);
        definition.tile_metres = [1.9; 2];
        definition
    };
    materials.insert(
        "showcase:stained-concrete".into(),
        defaults.materials["library:stained-concrete"].clone(),
    );
    materials.insert(
        "showcase:dark-concrete".into(),
        concrete([0.024, 0.024, 0.026]),
    );
    // Rain on everything underfoot: the same three ground graphs, wet.
    let wet = ("wet", ParamValue::Float(1.0));
    materials.insert(
        "showcase:dark-paving".into(),
        bound(
            "library:paving-slabs",
            &[
                ("moss", ParamValue::Float(0.0)),
                ("tint", ParamValue::Color([0.2, 0.24, 0.5])),
                wet,
            ],
        ),
    );
    // Wet asphalt is far darker than dry: the definition's multiplier takes
    // the rest of the way the rain's own darkening does not.
    for (key, base) in [
        ("showcase:wet-road", "library:road"),
        ("showcase:wet-asphalt", "library:asphalt"),
    ] {
        let mut definition = bound(base, &[wet]);
        definition.base_color = [0.7; 3];
        materials.insert(key.into(), definition);
    }
    // A tenement's wall: the same stained concrete, warmer, with every
    // streak and all the grime at its foot.
    materials.insert(
        "showcase:alley-wall".into(),
        bound(
            "library:stained-concrete",
            &[
                ("color", ParamValue::Color([0.03, 0.027, 0.024])),
                ("streaks", ParamValue::Float(1.0)),
                ("grime", ParamValue::Float(1.0)),
            ],
        ),
    );
    materials.insert(
        "showcase:dark-metal".into(),
        bound(
            "library:painted-metal",
            &[
                ("color", ParamValue::Color([0.03, 0.035, 0.04])),
                ("wear", ParamValue::Float(0.4)),
            ],
        ),
    );
    for (key, emissive) in [
        ("showcase:neon-magenta", [8.0, 0.5, 5.0]),
        ("showcase:neon-cyan", [0.4, 6.0, 8.0]),
        ("showcase:neon-amber", [8.0, 3.2, 0.4]),
        ("showcase:neon-green", [1.0, 8.0, 2.0]),
    ] {
        let mut neon = defaults.materials["library:emissive-strip"].clone();
        neon.base_color = [0.12; 3];
        neon.emissive = emissive;
        materials.insert(key.into(), neon);
    }
    // Every pane is one office bake: dark ones with the faintest light left
    // on behind them, lit ones in three colours, each shifted a quarter repeat
    // so a warm storey's blinds are not a cold one's.
    for (key, emissive, shift) in [
        ("showcase:window-dark", [0.012, 0.014, 0.02], 0.0),
        ("showcase:window-dim", [0.16, 0.18, 0.24], 0.25),
        ("showcase:window-warm", [0.95, 0.52, 0.2], 0.5),
        ("showcase:window-cold", [0.42, 0.66, 1.0], 0.75),
    ] {
        let mut window = defaults.materials["library:office-window"].clone();
        window.emissive = emissive;
        window.uv_offset = [shift, 0.0];
        materials.insert(key.into(), window);
    }
    // A tower's far facade, one bake per family of storeys, lit window by
    // window in the pattern its storeys light.
    materials.extend(crate::city::far_materials(&defaults));
    for (key, base_color, emissive) in [
        ("showcase:booth-jade", [0.042, 0.24, 0.19], [0.0; 3]),
        ("showcase:opal-lens", [0.86, 0.73, 0.51], [5.25, 3.9, 2.65]),
        (
            "showcase:backlit-tile",
            [0.19, 0.46, 0.38],
            [0.11, 0.29, 0.21],
        ),
        (
            "showcase:print-stock",
            [0.84, 0.76, 0.58],
            [0.42, 0.32, 0.18],
        ),
        (
            "showcase:printed-ochre",
            [0.75, 0.28, 0.075],
            [0.22, 0.055, 0.012],
        ),
        (
            "showcase:printed-teal",
            [0.025, 0.16, 0.15],
            [0.006, 0.045, 0.038],
        ),
    ] {
        materials.insert(
            key.into(),
            MaterialDefinition {
                base_color,
                emissive,
                roughness: 0.56,
                ..MaterialDefinition::default()
            },
        );
    }
    // A lobby's shop, lit warm; the colours are in the bake.
    let mut shop = defaults.materials["library:shopfront"].clone();
    shop.emissive = [1.0, 0.9, 0.78];
    materials.insert("showcase:shopfront".into(), shop);
    materials.insert(
        "showcase:sodium".into(),
        MaterialDefinition {
            base_color: [0.6, 0.36, 0.1],
            roughness: 0.5,
            emissive: [10.0, 4.2, 0.8],
            ..MaterialDefinition::default()
        },
    );
    for (key, color) in [
        ("showcase:holo-magenta", [1.0, 0.08, 0.62]),
        ("showcase:holo-cyan", [0.08, 0.72, 1.0]),
    ] {
        materials.insert(
            key.into(),
            bound("library:holo-sign", &[("color", ParamValue::Color(color))]),
        );
    }
    MaterialLibrary { materials }
}
