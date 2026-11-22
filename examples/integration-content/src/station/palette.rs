//! The station's palette: the showcase's library with the station kit's
//! definitions in it, and the slots a station section binds.
//!
//! The kit's own definitions live with the kit, in the showcase's
//! `scifi::station` modules, so a gallery scene and the game wear the same
//! station. What is the game's alone is said here: the slots a hand-written
//! section's plan names beyond the kit's, and which key each one wears.
use ashlar::MaterialLibrary;
use ashlar_material::MaterialGraphLibrary;

/// The slots a section's plan names beyond the kit's palette, and their keys.
pub const PLAN_SLOTS: [(&str, &str); 1] = [("deck-cabin", "station:cabin-deck")];

/// The graphs and definitions the station cooks against: the showcase's,
/// which hold the station kit's, and the cabin's composite deck.
#[must_use]
pub fn materials() -> (MaterialGraphLibrary, MaterialLibrary) {
    let graphs = ashlar_showcase::materials::graphs();
    let mut definitions = ashlar_showcase::library::materials();
    // The cabin's deck is composite plates on the hull's own bond, seamed
    // and screwed down, a hatch or a grille here and there, and walked to
    // bare metal at the arrises: a moulded floor with no seam read as one
    // grey sheet of plastic.
    let deck = tuned(
        &definitions,
        "library:hull-plating",
        &[
            ("color", ashlar::ParamValue::Color([0.15, 0.16, 0.17])),
            ("wear", ashlar::ParamValue::Float(0.4)),
        ],
    );
    definitions
        .materials
        .insert("station:cabin-deck".into(), deck);
    // The bunk's tube is powder-coated: bare anodised tube in a room with
    // nothing bright about it to mirror read as a black cage.
    let tube = tuned(
        &definitions,
        "library:painted-metal",
        &[
            ("color", ashlar::ParamValue::Color([0.52, 0.54, 0.55])),
            ("wear", ashlar::ParamValue::Float(0.25)),
        ],
    );
    definitions.materials.insert("station:tube".into(), tube);
    // The curtain's own colour is baked in: a tint on the definition only
    // multiplies the ripstop's dark default, and that is near black.
    let curtain = tuned(
        &definitions,
        "library:ripstop",
        &[("color", ashlar::ParamValue::Color([0.34, 0.4, 0.46]))],
    );
    definitions
        .materials
        .insert("station:curtain".into(), curtain);
    // Her blanket is a wool twill from home, grey-blue with a rust stripe
    // woven across it, as the village beds' are: one ripstop tone read as
    // a sheet of plastic.
    let blanket = tuned(
        &definitions,
        "showcase:blanket-indigo",
        &[
            ("color", ashlar::ParamValue::Color([0.15, 0.19, 0.25])),
            (
                "stripe_color",
                ashlar::ParamValue::Color([0.66, 0.33, 0.12]),
            ),
        ],
    );
    definitions
        .materials
        .insert("station:blanket".into(), blanket);
    // The photo's frame, a thin black polymer moulding.
    let frame = tuned(
        &definitions,
        "library:moulded-polymer",
        &[("color", ashlar::ParamValue::Color([0.05, 0.05, 0.055]))],
    );
    definitions.materials.insert("station:frame".into(), frame);
    // Lockers, crates, cases and mugs in an olive enamel, scuffed and
    // chipped and worn to the steel at every edge and handle, with dirt in
    // the vents and seams.
    let mut case = tuned(
        &definitions,
        "library:painted-metal",
        &[
            ("color", ashlar::ParamValue::Color([0.2, 0.23, 0.17])),
            ("wear", ashlar::ParamValue::Float(0.62)),
        ],
    );
    case.smart = Some(ashlar::SmartProfile {
        edge_wear: 0.75,
        cavity_grime: 0.6,
        moss: 0.0,
        rising_damp: 0.25,
        tint_variation: 0.12,
        micro_detail: 0.3,
    });
    definitions.materials.insert("station:case".into(), case);
    (graphs, definitions)
}

/// A copy of `definitions`' `key` with each graph parameter of `params` set.
fn tuned(
    definitions: &MaterialLibrary,
    key: &str,
    params: &[(&str, ashlar::ParamValue)],
) -> ashlar::MaterialDefinition {
    let mut definition = definitions.materials[key].clone();
    if let ashlar::Surface::Graph(bake) = &mut definition.surface {
        for (name, value) in params {
            bake.params.insert((*name).into(), *value);
        }
    }
    definition
}

/// Every slot a station section binds and its key: the things' slots, then
/// the kit's palette and [`PLAN_SLOTS`] over them, so a slot both name wears
/// the station's key.
#[must_use]
pub fn bindings() -> Vec<(&'static str, &'static str)> {
    let mut out = super::crew::thing_bindings();
    out.extend(ashlar_showcase::scifi::station::PALETTE);
    out.extend(PLAN_SLOTS);
    out.into_iter().collect()
}
