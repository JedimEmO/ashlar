//! What the demo shows: the scenes, where their files are, and a line about
//! each material in the gallery.
//!
//! Plain data, with nothing from Bevy but the name of a copy of the maps,
//! because the content step reads the same list to decide what to bake: a
//! scene listed here and not baked is a 404 in the browser, and one baked and
//! not listed is download size nobody sees.

use ashlar_bevy::prelude::MapCopy;

/// The directory under the asset root the scene materials are exported to.
pub const SCENE_MATERIALS: &str = "materials";

/// The file-backed library every scene wears, relative to the asset root.
pub const SCENE_LIBRARY: &str = "materials/library.materials.ron";

/// The directory under the asset root the gallery's maps are exported to.
pub const GALLERY_MATERIALS: &str = "gallery";

/// The file-backed library the gallery shows, relative to the asset root.
pub const GALLERY_LIBRARY: &str = "gallery/library.materials.ron";

/// The block-compressed copy of [`SCENE_MATERIALS`]: BC7, BC5 and BC6H, a
/// quarter of the GPU memory, for an adapter that samples BC.
pub const SCENE_MATERIALS_BC: &str = "materials-bc";

/// The library naming [`SCENE_MATERIALS_BC`].
pub const SCENE_LIBRARY_BC: &str = "materials-bc/library.materials.ron";

/// The block-compressed copy of [`GALLERY_MATERIALS`].
pub const GALLERY_MATERIALS_BC: &str = "gallery-bc";

/// The library naming [`GALLERY_MATERIALS_BC`].
pub const GALLERY_LIBRARY_BC: &str = "gallery-bc/library.materials.ron";

/// The ASTC copy of [`SCENE_MATERIALS`]: ASTC 4x4, a quarter of the GPU
/// memory, for an adapter that samples ASTC and not BC, which is a phone's.
pub const SCENE_MATERIALS_ASTC: &str = "materials-astc";

/// The library naming [`SCENE_MATERIALS_ASTC`].
pub const SCENE_LIBRARY_ASTC: &str = "materials-astc/library.materials.ron";

/// The ASTC copy of [`GALLERY_MATERIALS`].
pub const GALLERY_MATERIALS_ASTC: &str = "gallery-astc";

/// The library naming [`GALLERY_MATERIALS_ASTC`].
pub const GALLERY_LIBRARY_ASTC: &str = "gallery-astc/library.materials.ron";

/// The copies of the maps the content step writes, which the app chooses
/// among with [`MapCopy::best`].
pub const COPIES: [MapCopy; 3] = [MapCopy::Raw, MapCopy::BlockCompressed, MapCopy::Astc];

/// The scene library of `copy`.
#[must_use]
pub const fn scene_library(copy: MapCopy) -> &'static str {
    match copy {
        MapCopy::BlockCompressed => SCENE_LIBRARY_BC,
        MapCopy::Astc => SCENE_LIBRARY_ASTC,
        _ => SCENE_LIBRARY,
    }
}

/// The gallery library of `copy`.
#[must_use]
pub const fn gallery_library(copy: MapCopy) -> &'static str {
    match copy {
        MapCopy::BlockCompressed => GALLERY_LIBRARY_BC,
        MapCopy::Astc => GALLERY_LIBRARY_ASTC,
        _ => GALLERY_LIBRARY,
    }
}

/// The raw library to load in place of `library` when `library` is a
/// compressed copy, BC or ASTC, that is not there or will not load; `None`
/// for a raw library.
#[must_use]
pub fn raw_library(library: &str) -> Option<&'static str> {
    match library {
        SCENE_LIBRARY_BC | SCENE_LIBRARY_ASTC => Some(SCENE_LIBRARY),
        GALLERY_LIBRARY_BC | GALLERY_LIBRARY_ASTC => Some(GALLERY_LIBRARY),
        _ => None,
    }
}

/// The least resolution a scene material is baked at for the web, in texels
/// per repeat. A graph whose finest lattice is finer is baked at its lattice,
/// which a bake has to resolve; see [`resolution`]. A quarter of the texels of
/// the library's own 512, because a map is a download here. Most library
/// graphs lay a 512 lattice and bake at 512 regardless; the floor is what the
/// plainer ones save.
pub const SCENE_RESOLUTION: u32 = 256;

/// The least resolution the gallery's files are baked at, and that a slider
/// re-bakes at. The same number, so a slider moved and moved back is the
/// picture the page opened on.
pub const GALLERY_RESOLUTION: u32 = 256;

/// The resolution a graph bakes at under `params`: `floor`, or the graph's
/// finest lattice where that is finer, since a bake refuses to sample a
/// lattice it cannot resolve. A graph that does not build answers `floor`
/// and lets the bake say why.
#[must_use]
pub fn resolution(
    graphs: &ashlar_material::MaterialGraphLibrary,
    key: &str,
    params: &std::collections::BTreeMap<String, ashlar::ParamValue>,
    floor: u32,
) -> u32 {
    graphs
        .get(key)
        .and_then(|graph| graph.with_params(params).ok())
        .and_then(|graph| graph.build_in(graphs).ok())
        .map_or(floor, |material| {
            let [u, v] = material.finest_lattice();
            u.max(v).next_power_of_two().max(floor)
        })
}

/// One scene of the demo.
#[derive(Clone, Copy, Debug)]
pub struct DemoScene {
    /// The showcase's name for it, which is also its file name.
    pub name: &'static str,
    /// The heading in the picker.
    pub title: &'static str,
    /// One sentence under the heading.
    pub blurb: &'static str,
    /// Whether it opens by night, which is how the dark city was lit to be
    /// seen.
    pub night: bool,
    /// How far the opening view stands off, as a share of the building's
    /// diagonal. A city is framed from inside itself; a house from across the
    /// garden.
    pub distance: f32,
    /// How far above the horizon the opening view looks down, in radians.
    pub pitch: f32,
}

impl DemoScene {
    /// The baked building, relative to the asset root: a `.ashlar` file
    /// gzipped, because a static host serves it as an opaque binary and does
    /// not compress it, and a baked building is mostly repeated floats that
    /// deflate to an eighth.
    #[must_use]
    pub fn path(&self) -> String {
        format!("buildings/{}.ashlar.gz", self.name)
    }
}

/// Every scene the demo offers, in picker order. The showcase's other scenes
/// are kit sheets and test fixtures: a study bay, one facade, a sci-fi kit laid
/// out in rows.
pub const SCENES: [DemoScene; 12] = [
    DemoScene {
        name: "hero-gallery",
        title: "Hero asset gallery",
        blurb: "Gothic groin vault, stained glass, clinker boat hull, glazed amphorae and forged arms.",
        night: false,
        distance: 1.15,
        pitch: 0.28,
    },
    DemoScene {
        name: "metropolis",
        title: "Metropolis",
        blurb: "A seeded dark city of four by four blocks: towers, back alleys, neon.",
        night: true,
        distance: 0.55,
        pitch: 0.32,
    },
    DemoScene {
        name: "keep-yard",
        title: "Keep with a working yard",
        blurb: "A walkable tower keep whose gates open and shut, beside a yard with a turning windmill, a sliding gate, banners in the wind and crates and a wall to break.",
        night: false,
        distance: 0.95,
        pitch: 0.30,
    },
    DemoScene {
        name: "timber-cottage",
        title: "Timber cottage",
        blurb: "A two-storey half-timbered country house with a stone chimney, a framed porch and furnished rooms.",
        night: false,
        distance: 1.35,
        pitch: 0.30,
    },
    DemoScene {
        name: "stone-bridge",
        title: "Stone arch bridge",
        blurb: "A humpback twin-arch masonry bridge with triangular cutwaters and warden lantern.",
        night: false,
        distance: 1.15,
        pitch: 0.26,
    },
    DemoScene {
        name: "city-block",
        title: "City block",
        blurb: "One block of four towers, their back alleys and its streets.",
        night: true,
        distance: 0.75,
        pitch: 0.35,
    },
    DemoScene {
        name: "city-alley",
        title: "Back alleys",
        blurb: "A block of low towers, close enough to walk between.",
        night: true,
        distance: 0.8,
        pitch: 0.3,
    },
    DemoScene {
        name: "city-landmark",
        title: "Landmark tower",
        blurb: "One hundred and ten storeys on its block.",
        night: true,
        distance: 0.7,
        pitch: 0.2,
    },
    DemoScene {
        name: "corporate-block",
        title: "Corporate courtyard",
        blurb: "Three structures of one kit around a paved forecourt.",
        night: false,
        distance: 1.5,
        pitch: 0.3,
    },
    DemoScene {
        name: "interior",
        title: "House with an interior",
        blurb: "Two storeys with rooms, floors and stairs: cut a storey to look in.",
        night: false,
        distance: 2.2,
        pitch: 0.4,
    },
    DemoScene {
        name: "scifi-colony",
        title: "Sci-fi colony",
        blurb: "A corporate colony: hab tower, pods, walkway tubes and prefab modules.",
        night: false,
        distance: 0.8,
        pitch: 0.3,
    },
    DemoScene {
        name: "scifi-outpost",
        title: "Desert outpost",
        blurb: "A walled homestead of adobe domes and vaporators.",
        night: false,
        distance: 0.8,
        pitch: 0.32,
    },
];

/// The scene called `name`.
#[must_use]
pub fn scene(name: &str) -> Option<&'static DemoScene> {
    SCENES.iter().find(|scene| scene.name == name)
}

/// A line about a library material, for the panel. The library carries no
/// prose of its own, so it lives here, next to the one page that shows it.
#[must_use]
pub fn describe(key: &str) -> &'static str {
    match key.trim_start_matches("library:") {
        "adobe" => "Hand-laid earth render over mud brick, cracked and patched.",
        "ashlar-blocks" => "Squared, dressed stone blocks in coursed rows.",
        "asphalt" => "Bitumen and aggregate, worn and patched.",
        "basalt" => "Columnar volcanic basalt with polygonal cooling joints and vesicles.",
        "beam-oak" => "Hewn green oak for a frame, its grain along the member, with drying checks.",
        "bedrock" => "Stratified mountain granite and slate with shear fissures and quartz veins.",
        "birch-bark" => "Papery white silver-birch bark with horizontal lenticels and amber peels.",
        "brick" => "Running-bond brick after ambientCG Bricks097.",
        "brick-moss-light" => "The library brick with a light growth of moss in its joints.",
        "brick-moss-heavy" => "The library brick with moss over the courses as well.",
        "brushed-steel" => "Directional ground steel with fine anisotropic polishing streaks.",
        "ceramic-tile" => "Glazed square tiles with grout lines.",
        "clay-roof-tiles" => "Lapped clay roof tiles in overlapping courses.",
        "soi-cobblestone" => "Rounded setts after the SOI cobblestone scan.",
        "soi-cobblestone-moss-light" => "The cobblestone with moss between the setts.",
        "soi-cobblestone-moss-heavy" => "The cobblestone mostly under moss.",
        "corrugated-steel" => "Corrugated sheet steel, painted and rusting at the laps.",
        "curtain-wall" => "Glazed curtain wall with mullions and lit floors.",
        "damaged-plaster" => "Plaster fallen away to the brick behind.",
        "dark-recess" => "The near-black of a deep opening.",
        "deck-grating" => "Open steel bar grating over a dark sub-floor, sci-fi.",
        "desert-sand" => "Wind-rippled sand.",
        "dressed-stone" => "Tooled freestone with no joints, for mouldings, quoins and sills.",
        "emissive-strip" => "A lit strip light.",
        "forged-iron" => "Hand-hammered forged iron with dark mill-scale bowls and bright ridges.",
        "formed-concrete" => "Board- and panel-formed concrete with tie holes.",
        "glass" => "Dark facade glazing for buildings with no modelled interior.",
        "window-glass" => "A clear pane you see through from both sides, with faint smudges.",
        "viewport-glass" => {
            "A station viewport's thick pane, greasy with prints and catching a streak of the room's light."
        }
        "glazed-ceramic" => "Kiln-glazed ceramic with craquelure crazing under a glossy coat.",
        "grass" => "A lawn's surface; in the preview it grows blades too.",
        "hazard-paint" => "Worn yellow-and-black hazard stripes over steel.",
        "holo-sign" => "A holographic sign's scanlines.",
        "hull-plating" => "Riveted hull plates in bands, sci-fi.",
        "interior-panelling" => "Lit interior wall panels, sci-fi.",
        "moss-carpet" => "A dense moss carpet.",
        "office-window" => "An office window with blinds, lit or dark by its emissive.",
        "far-facade" => "A tower's facade drawn for far off, its windows lit one by one.",
        "painted-boards" => "Painted timber boards, weathered at the edges.",
        "painted-metal" => "Painted steel, chipped at the edges.",
        "pantiles" => "Mediterranean S-profile clay pantiles in lapped courses.",
        "paving-slabs" => "Concrete paving slabs, with moss in the joints.",
        "plaster" => "Painted plaster over an uneven wall.",
        "red-sandstone" => "Cross-bedded canyon red sandstone with wind-carved ironstone ledges.",
        "road" => "A road surface with lane markings.",
        "roof-scales" => "Overlapping fish-scale slate shingles laid in staggered courses.",
        "rubble" => "Loose broken stone.",
        "rusted-steel" => "Steel far gone to rust.",
        "shopfront" => "A lit shop window.",
        "signage-ink" => "Printed signage.",
        "snow" => "Wind-drifted alpine snowpack with sculpted sastrugi ripples.",
        "stained-concrete" => "Concrete streaked and stained by weather.",
        "stained-glass" => "Cathedral jewel stained-glass panes set in dark pewter lead cames.",
        "station-panel" => "Painted station wall panels with seams, fasteners and grime, sci-fi.",
        "steel" => "Bare brushed steel.",
        "stone-cladding" => "Stone cladding panels on a grid.",
        "tread-plate" => "Diamond tread plate.",
        "tree-bark" => "Deeply furrowed oak and pine bark with cambium crevices and lichen.",
        "varnished-oak" => "Quarter-sawn knotted oak joinery under a glossy clearcoat varnish.",
        "window-band" => "A band of lit windows.",
        "wood-floor" => "Wood floor boards after ambientCG WoodFloor043.",
        "woven-banner" => "Heavy heraldic twill banner cloth with raised metallic gold brocade.",
        "anodised-metal" => "Anodised aluminium with a fine brushed grain and bright wear.",
        "book-cloth" => "Bookbinding cloth in an atlas of sixteen dyes with gilt rules.",
        "joinery-oak" => "Planed furniture oak with long grain and ringed end grain.",
        "leather" => {
            "Leather with a pebbled grain, creased in patches and burnished on its crowns."
        }
        "linen-weave" => "Plain-woven linen at two millimetres a thread.",
        "moulded-polymer" => "Moulded polymer with a fine mould stipple, scuffed in patches.",
        "paper-block" => "The cut edge of a block of leaves, striated and yellowed.",
        "ripstop" => "Ripstop nylon with a five millimetre reinforcing grid.",
        "status-strip" => "A strip of small status lights, some lit.",
        "ticking" => "Striped mattress ticking over a low plain weave.",
        "wool-twill" => "Woollen twill blanket cloth with a diagonal rib and woven stripes.",
        "wicker" => "Round willow withies woven over stakes, each its own shade, peeled in places.",
        "straw" => "Gold straw stems along the grain with dark gaps, loose, baled or coiled.",
        "weathered-wood" => {
            "Silvered timber worn to ridges and furrows, with open checks and lichen."
        }
        "rope" => "Laid three-strand rope, its strands twisting round at the lay.",
        "drystone" => "Flat field stones in rough courses with deep dark voids and no mortar.",
        "produce" => "A loaf's crust, a cheese's rind, onion skin, dried herbs or a leaf.",
        "screen" => "Eight lit displays: text, a waveform, a map, a table and a warning.",
        "painted-canvas" => "Eight small oil paintings under a cracked and yellowed varnish.",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_library_material_has_a_line_in_the_gallery() {
        let missing: Vec<String> = ashlar_material::stdlib::materials()
            .materials
            .into_keys()
            .filter(|key| describe(key).is_empty())
            .collect();
        assert!(missing.is_empty(), "no description for {missing:?}");
    }

    #[test]
    fn each_compressed_library_falls_back_to_its_raw_copy() {
        for copy in COPIES {
            let compressed = copy != MapCopy::Raw;
            for (library, raw) in [
                (scene_library(copy), SCENE_LIBRARY),
                (gallery_library(copy), GALLERY_LIBRARY),
            ] {
                let fallback = raw_library(library);
                assert_eq!(fallback, compressed.then_some(raw), "{library}");
            }
        }
        assert_eq!(scene_library(MapCopy::Astc), SCENE_LIBRARY_ASTC);
        assert_eq!(gallery_library(MapCopy::Astc), GALLERY_LIBRARY_ASTC);
    }

    #[test]
    fn scene_names_are_unique_and_found_by_name() {
        for demo in &SCENES {
            assert_eq!(scene(demo.name).map(|found| found.title), Some(demo.title));
        }
    }

    #[test]
    fn a_count_that_lays_a_finer_lattice_raises_the_resolution() {
        let graphs = ashlar_material::stdlib::graphs();
        let brick = resolution(
            &graphs,
            "library:brick",
            &std::collections::BTreeMap::new(),
            256,
        );
        assert!(brick >= 256 && brick.is_power_of_two());
        assert_eq!(
            resolution(
                &graphs,
                "library:no-such-graph",
                &std::collections::BTreeMap::new(),
                256
            ),
            256
        );
    }
}
