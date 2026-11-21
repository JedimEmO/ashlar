//! The settlement's palette: the showcase's materials tuned to look old, worn
//! and earthy in this game, and only in this game.
//!
//! The showcase's library is bright and clean, which suits a gallery that
//! shows each material at its best. Lived in, it reads as a clinic: white
//! plaster, pale floors, saturated paint and a blue glaze. [`tune`] takes the
//! same definitions and moves them toward a hand-made village. The walls
//! become a tallow lime-wash with the thrown coat showing, stained in patches
//! and damp at the floor; the paints are old and chipped at the edges; the
//! floors are dark boards, ochre flags and terracotta tile; and the glow of a
//! lit window seen from afar is lamplight, not daylight.
//!
//! A base colour here multiplies what the material's graph bakes, so a
//! material whose graph bakes near white takes its colour from it, and one
//! that bakes its own colour takes a tint. One graph is baked anew: the
//! interior plaster's `smoothness` drops from 1.0 to 0.55 so the thrown coat
//! shows, so its maps, which the four coloured walls cloned from it wear
//! too, are a bake of the settlement's own. Every other material keeps the
//! showcase's maps.
use ashlar::{AntiTiling, MaterialDefinition, MaterialLibrary, ParamValue, SmartProfile, Surface};

/// The lime plaster the interior walls, ceilings and coloured walls share:
/// the thrown coat showing faintly, a tallow wash, stains a metre or two
/// across from the anti-tiling's macro tint, grime in the corners and damp at
/// the floor.
const PLASTER_SMOOTHNESS: f32 = 0.55;
/// The wash on the interior plaster.
const PLASTER: [f32; 3] = [0.90, 0.84, 0.72];
/// The wear and grime of the interior plaster.
const PLASTER_SMART: SmartProfile = SmartProfile {
    edge_wear: 0.25,
    cavity_grime: 0.40,
    moss: 0.0,
    rising_damp: 0.16,
    tint_variation: 0.20,
    micro_detail: 0.25,
};
/// The wear of every paint: chipped arrises and grime in the panels.
const PAINT_SMART: SmartProfile = SmartProfile {
    edge_wear: 0.35,
    cavity_grime: 0.40,
    moss: 0.0,
    rising_damp: 0.0,
    tint_variation: 0.15,
    micro_detail: 0.20,
};

/// The coloured walls, each the interior plaster in its own wash.
pub const WALLS: [(&str, [f32; 3]); 4] = [
    ("showcase:plaster-ochre", [0.86, 0.68, 0.44]),
    ("showcase:plaster-sage", [0.64, 0.68, 0.54]),
    ("showcase:plaster-blue", [0.60, 0.63, 0.64]),
    ("showcase:plaster-rose", [0.80, 0.62, 0.52]),
];

/// The paints: an old cream, bottle green, slate, oxblood and a black gone
/// brown.
pub const PAINTS: [(&str, [f32; 3]); 5] = [
    ("showcase:paint-white", [0.78, 0.74, 0.64]),
    ("showcase:paint-green", [0.20, 0.30, 0.22]),
    ("showcase:paint-blue", [0.30, 0.35, 0.40]),
    ("showcase:paint-oxblood", [0.34, 0.15, 0.14]),
    ("showcase:paint-black", [0.10, 0.09, 0.08]),
];

/// Base colours set as they are: the facades, the cloths, the floors and the
/// turf.
pub const COLOURS: [(&str, [f32; 3]); 11] = [
    ("showcase:lime-wash", [0.88, 0.84, 0.74]),
    ("showcase:render-ochre", [0.84, 0.66, 0.44]),
    ("showcase:linen", [0.76, 0.71, 0.60]),
    ("showcase:rug-madder", [0.46, 0.24, 0.19]),
    ("showcase:rug-indigo", [0.20, 0.23, 0.32]),
    ("showcase:curtain-madder", [0.60, 0.32, 0.24]),
    ("library:wood-floor", [0.80, 0.70, 0.58]),
    ("library:paving-slabs", [0.80, 0.72, 0.60]),
    ("library:ceramic-tile", [0.70, 0.44, 0.30]),
    // The splat reads its layers' base colours, not its own, so the grass
    // is tinted on its turf layer.
    ("showcase:alpine-turf", [0.86, 0.84, 0.70]),
    ("showcase:interior-plaster", PLASTER),
];

/// The stone the yards, the common and the street are built of where a
/// thing wears dressed stone: the well's kerb, a gate's pillars, a stepping
/// stone. The library's dressed stone is a pale ashlar, and in the open sun a
/// well read near white; this is a darker, warmer field stone over the same
/// surface.
pub const FIELD_STONE: &str = "integration:field-stone";
/// How [`FIELD_STONE`] tints the dressed stone it is cut from.
pub const FIELD_STONE_TINT: [f32; 3] = [0.58, 0.54, 0.47];
/// Weathered oak in the slice: browner than the library's silver-grey, so a
/// post, a cart or a stall reads as wood in the sun and not as pale paint.
/// `silver` turns brown wood grey on the ridges; `color` is the wood under it.
pub const WEATHERED_SILVER: f32 = 0.25;
/// See [`WEATHERED_SILVER`].
pub const WEATHERED_COLOR: [f32; 3] = [0.15, 0.095, 0.05];
/// How the weathered oak's definition tints its maps.
pub const WEATHERED_TINT: [f32; 3] = [0.82, 0.76, 0.68];
/// A market awning's ticking, cream and madder, deep enough to read in sun.
pub const AWNING: [[f32; 3]; 2] = [[0.56, 0.49, 0.38], [0.40, 0.07, 0.04]];

/// The glow of a lit window seen from afar, about 2500 K.
pub const WINDOW_GLOW: [f32; 3] = [1.25, 0.55, 0.16];
/// The panes that glow from afar.
pub const GLAZED: [&str; 3] = [
    "library:window-glass",
    "showcase:leaded-glass",
    "showcase:keep-window-glass",
];
/// What each channel of a far pane's lit room is multiplied by: the house's
/// `[4.6, 3.1, 1.6]` becomes `[4.4, 1.9, 0.5]`, lamplight and not daylight.
pub const FAR_ROOM_WARMTH: [f32; 3] = [4.4 / 4.6, 1.9 / 3.1, 0.5 / 1.6];
/// The far panes whose virtual rooms are lit.
pub const FAR_PANES: [&str; 3] = [
    "showcase:house-glass-far",
    "showcase:cottage-glass",
    "showcase:keep-glass",
];

/// Tune the showcase's `definitions` to the settlement's palette. Keys the
/// library lacks are skipped, so a library without one of them still tunes
/// the rest.
pub fn tune(definitions: &mut MaterialLibrary) {
    let materials = &mut definitions.materials;
    if let Some(plaster) = materials.get_mut("showcase:interior-plaster") {
        if let Surface::Graph(bake) = &mut plaster.surface {
            bake.params
                .insert("smoothness".into(), ParamValue::Float(PLASTER_SMOOTHNESS));
        }
        plaster.anti_tiling = Some(AntiTiling::default());
        plaster.smart = Some(PLASTER_SMART);
    }
    for (key, colour) in COLOURS {
        if let Some(definition) = materials.get_mut(key) {
            definition.base_color = colour;
        }
    }
    // The coloured walls are the plaster above in another wash; the linen,
    // also cut from the plaster, keeps its own surface and only takes its
    // colour.
    if let Some(plaster) = materials.get("showcase:interior-plaster").cloned() {
        for (key, colour) in WALLS {
            if materials.contains_key(key) {
                materials.insert(
                    key.into(),
                    MaterialDefinition {
                        base_color: colour,
                        ..plaster.clone()
                    },
                );
            }
        }
    }
    for (key, colour) in PAINTS {
        if let Some(paint) = materials.get_mut(key) {
            paint.base_color = colour;
            paint.smart = Some(PAINT_SMART);
        }
    }
    if let Some(lime) = materials.get_mut("showcase:lime-wash") {
        let smart = lime.smart.get_or_insert_with(SmartProfile::default);
        smart.rising_damp = 0.40;
        smart.tint_variation = 0.14;
    }
    if let Some(floor) = materials.get_mut("library:wood-floor") {
        floor.smart = Some(SmartProfile {
            edge_wear: 0.15,
            cavity_grime: 0.35,
            tint_variation: 0.15,
            ..floor.smart.unwrap_or_default()
        });
    }
    if let Some(flags) = materials.get_mut("library:paving-slabs") {
        flags
            .smart
            .get_or_insert_with(SmartProfile::default)
            .cavity_grime = 0.45;
    }
    weathered(materials);
    for key in GLAZED {
        if let Some(glazing) = materials.get_mut(key).and_then(|d| d.glazing.as_mut()) {
            glazing.glow = WINDOW_GLOW;
        }
    }
    for key in FAR_PANES {
        if let Some(mapping) = materials
            .get_mut(key)
            .and_then(|d| d.interior_mapping.as_mut())
        {
            for (channel, warmth) in mapping.emission.iter_mut().zip(FAR_ROOM_WARMTH) {
                *channel *= warmth;
            }
        }
    }
}

/// The things left out of doors: weathered oak browner, the awning deeper,
/// and [`FIELD_STONE`] cut from the dressed stone.
fn weathered(materials: &mut std::collections::BTreeMap<String, MaterialDefinition>) {
    let set = |definition: &mut MaterialDefinition, name: &str, value: ParamValue| {
        if let Surface::Graph(bake) = &mut definition.surface {
            bake.params.insert(name.into(), value);
        }
    };
    let tint = |definition: &mut MaterialDefinition, by: [f32; 3]| {
        for (channel, k) in definition.base_color.iter_mut().zip(by) {
            *channel *= k;
        }
    };
    if let Some(oak) = materials.get_mut("showcase:weathered-oak") {
        set(oak, "silver", ParamValue::Float(WEATHERED_SILVER));
        set(oak, "color", ParamValue::Color(WEATHERED_COLOR));
        tint(oak, WEATHERED_TINT);
    }
    if let Some(awning) = materials.get_mut("showcase:awning") {
        set(awning, "color", ParamValue::Color(AWNING[0]));
        set(awning, "stripe", ParamValue::Color(AWNING[1]));
    }
    if let Some(mut stone) = materials.get("library:dressed-stone").cloned() {
        tint(&mut stone, FIELD_STONE_TINT);
        materials.insert(FIELD_STONE.into(), stone);
    }
}
