//! The content step of a small game: author its buildings in Rust, pick its
//! materials from the default library, and bake both into the game's assets.
//!
//! ```text
//! cargo run --release -p integration-content                      # maps as baked
//! cargo run --release -p integration-content --features bc,astc   # and BC and ASTC copies
//! cargo run --release -p integration-game
//! ```
//!
//! Everything here is the game's own. The kit is two parts, a cottage and a
//! lamp post; the village places them and gives each cottage its own adobe
//! colour, which the content step resolves into a material of its own. Two
//! library materials get the game's own tuning: the adobe reads its maps
//! through the anti-tiling lattice, and the roof tiles have parallax relief.
//! A phone's `SurfaceQuality::HANDHELD` turns both off.
//!
//! The maps go to `materials/` as baked, which every device samples. Built
//! with `--features bc`, the step also writes `materials-bc/`: BC7, BC5 and
//! BC6H, a quarter of the memory on a desktop GPU, and nothing a phone can
//! sample. With `--features astc` it writes `materials-astc/`: ASTC 4x4, a
//! quarter of the memory on a phone, which most desktop GPUs cannot sample.
//! The game loads the copy `MapCopy::best` names for its adapter among the
//! ones that are there, and the raw one when that copy will not load.
use std::f64::consts::PI;

use anyhow::Result;
use ashlar::{
    AntiTiling, Binding, Building, Collision, CookedBuilding, Element, Geometry, Instance,
    LodPolicy, ParamValue, Part, Pose, Room, glam::DQuat,
};
use ashlar_content::{Content, MaterialOutput, TextureEncoding, flatten_overrides};
use ashlar_material::stdlib;

/// Where the game reads its assets, relative to this crate.
const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../integration-game/assets");

/// A cottage: adobe walls with a door and two windows cut through them, a
/// chimney, sills, a floor, a pitched roof of clay tiles, and glass. The
/// door's cutter is a portal, so a game knows where the way in is.
///
/// The part is collated: each placement cooks to one piece per material slot,
/// cut and side instead of one per element. The chimney joins the walls'
/// piece and its cap joins the sills', while the glass, which is standalone,
/// stays a piece of its own so a game can still find and swap it. A kit part
/// placed hundreds of times is where that pays, because past a few thousand
/// pieces in view it is the pieces that cost the frame.
fn cottage() -> Result<Part> {
    let walls = Geometry::cuboid([6.0, 3.0, 5.0])
        .subtract(
            Geometry::cuboid([5.4, 3.2, 4.4])
                .placed(Pose::at([0.3, 0.2, 0.3]))
                .union(Geometry::cuboid([1.2, 1.2, 0.5]).placed(Pose::at([0.8, 1.1, -0.1])))
                .union(Geometry::cuboid([1.2, 1.2, 0.5]).placed(Pose::at([4.0, 1.1, -0.1]))),
        )
        .subtract(
            Geometry::cuboid([1.0, 2.1, 0.6])
                .placed(Pose::at([2.5, 0.2, -0.15]))
                .portal("door"),
        );
    // A gable profile in X/Z-as-height, extruded along the cottage's depth.
    let roof = Geometry::extrude([[-0.4, 0.0], [6.4, 0.0], [3.0, 2.2]], 5.8).placed(
        // A quarter turn about X stands the profile up and runs it along -Z,
        // so it starts at the back eave and ends at the front one.
        Pose::at([0.0, 3.0, 5.4]).rotated(DQuat::from_rotation_x(-PI / 2.0)),
    );
    Ok(Part::builder("village:cottage")
        .element(
            Element::new("walls", walls, "wall")
                .cut_material("trim")
                .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "floor",
                Geometry::cuboid([5.4, 0.2, 4.4]).placed(Pose::at([0.3, 0.0, 0.3])),
                "floor",
            )
            .interior(),
        )
        .element(Element::new("roof", roof, "roof").collision(Collision::Hull))
        // Up through one slope of the roof, to about a metre above it.
        .element(Element::new(
            "chimney",
            Geometry::cuboid([0.6, 2.0, 0.6]).placed(Pose::at([4.5, 3.0, 3.0])),
            "wall",
        ))
        .element(Element::new(
            "chimney-cap",
            Geometry::cuboid([0.8, 0.12, 0.8]).placed(Pose::at([4.4, 5.0, 2.9])),
            "trim",
        ))
        .element(Element::new(
            "sills",
            Geometry::union_all([
                Geometry::cuboid([1.4, 0.1, 0.3]).placed(Pose::at([0.7, 1.0, -0.2])),
                Geometry::cuboid([1.4, 0.1, 0.3]).placed(Pose::at([3.9, 1.0, -0.2])),
            ]),
            "trim",
        ))
        .element(
            Element::new(
                "glass",
                Geometry::union_all([
                    Geometry::cuboid([1.2, 1.2, 0.03]).placed(Pose::at([0.8, 1.1, 0.14])),
                    Geometry::cuboid([1.2, 1.2, 0.03]).placed(Pose::at([4.0, 1.1, 0.14])),
                ]),
                "glass",
            )
            .standalone(),
        )
        .collated()
        .build()?)
}

/// A lamp post with a lit head, collated like the cottage.
fn lamp() -> Result<Part> {
    Ok(Part::builder("village:lamp")
        .element(
            Element::new("post", Geometry::cylinder(0.08, 3.2, 16), "trim")
                .collision(Collision::Bounds),
        )
        .element(Element::new(
            "light",
            Geometry::cylinder(0.22, 0.12, 16).placed(Pose::at([0.0, 3.2, 0.0])),
            "light",
        ))
        .collated()
        .build()?)
}

/// Three cottages round a lamp, each in its own adobe colour.
fn village() -> Result<Building> {
    let mut builder = Building::builder("village:green")
        .part(cottage()?)
        .part(lamp()?)
        .material("wall", "library:adobe")
        .material("trim", "library:formed-concrete")
        .material("floor", "library:wood-floor")
        .material("roof", "library:clay-roof-tiles")
        .material("glass", "library:glass")
        .material("light", "library:emissive-strip")
        .instance(Instance::new("lamp", "village:lamp").placed(Pose::at([0.0, 0.0, 0.0])));
    // Earth colours in linear albedo, around the library's own 0.38, 0.26,
    // 0.15: a sunlit wall reads several times brighter than its albedo, so
    // three pale colours all come out a similar off-white.
    for (index, (x, z, turn, colour)) in [
        (-10.0, 2.0, 0.4, [0.46, 0.30, 0.17]),
        (4.0, 4.0, -0.3, [0.30, 0.27, 0.24]),
        (-3.0, -10.0, PI, [0.52, 0.40, 0.24]),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("cottage-{index}");
        builder = builder
            .instance(
                Instance::new(&id, "village:cottage")
                    .placed(Pose::at([x, 0.0, z]).rotated(DQuat::from_rotation_y(turn)))
                    // A binding with parameters is a material of its own; the
                    // content step bakes one set per distinct colour.
                    .binding(
                        "wall",
                        Binding::new("library:adobe").param("color", ParamValue::Color(colour)),
                    ),
            )
            .room(
                Room::new(format!("{id}/room"), [5.4, 2.6, 4.4])
                    .placed(
                        Pose::at([x, 0.0, z])
                            .rotated(DQuat::from_rotation_y(turn))
                            .compose(Pose::at([0.3, 0.2, 0.3])),
                    )
                    .portal("door"),
            );
    }
    Ok(builder.build()?)
}

fn main() -> Result<()> {
    // Only the materials the village wears, from the default library; a game
    // adds its own graphs and definitions to both before this.
    let graphs = stdlib::graphs();
    let mut definitions = stdlib::materials();
    let used = [
        "library:adobe",
        "library:formed-concrete",
        "library:wood-floor",
        "library:clay-roof-tiles",
        "library:glass",
        "library:emissive-strip",
    ];
    definitions
        .materials
        .retain(|key, _| used.contains(&key.as_str()));
    // The game's tuning. Earth plaster has no structure at the scale of a
    // repeat, which is what the lattice suits; tile courses would break where
    // its cells meet, so the roof gets relief instead.
    if let Some(adobe) = definitions.materials.get_mut("library:adobe") {
        adobe.anti_tiling = Some(AntiTiling::default());
    }
    if let Some(tiles) = definitions.materials.get_mut("library:clay-roof-tiles") {
        tiles.parallax_depth = 0.024;
    }

    // `ship` does the three steps below in one call for a single copy of the
    // maps. Two copies are baked once and written twice, so the steps are
    // spelled out: resolve each instance's overrides into materials of their
    // own, bake and write the maps in every copy, then cook the buildings.
    let content = Content::new(ASSETS).resolution(Some(512));
    let (buildings, definitions) = flatten_overrides(&[village()?], &definitions)?;
    let mut outputs = vec![MaterialOutput {
        directory: "materials",
        encoding: TextureEncoding::Raw,
    }];
    for (wanted, directory, encoding) in [
        (
            cfg!(feature = "bc"),
            "materials-bc",
            TextureEncoding::BlockCompressed,
        ),
        (
            cfg!(feature = "astc"),
            "materials-astc",
            TextureEncoding::Astc,
        ),
    ] {
        if wanted {
            outputs.push(MaterialOutput {
                directory,
                encoding,
            });
        } else {
            // A copy left by an earlier run with the feature would be loaded
            // in place of the maps this run wrote.
            let stale = std::path::Path::new(ASSETS).join(directory);
            if stale.exists() {
                std::fs::remove_dir_all(&stale)?;
            }
        }
    }
    let materials = content.write_materials_as(&graphs, &definitions, &outputs)?;
    let paths = ["buildings/village.ashlar".to_owned()];
    let written = content.write_buildings(
        &paths.into_iter().zip(buildings).collect::<Vec<_>>(),
        &LodPolicy::ladder(),
    )?;
    let directories: Vec<&str> = outputs.iter().map(|output| output.directory).collect();
    let cooked = CookedBuilding::read(&std::fs::read(
        std::path::Path::new(ASSETS).join(&written[0].0),
    )?)?;
    let pieces: Vec<usize> = (0..cooked.levels.len())
        .map(|level| cooked.pieces(level).count())
        .collect();
    println!(
        "{} material sets into {}; village pieces by level {pieces:?}, triangles {:?}",
        materials[0].sets.len(),
        directories.join(" and "),
        written[0].1.triangles
    );
    Ok(())
}
