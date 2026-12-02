//! Print the triangles per level of detail, piece by piece, and the vertices
//! of each level, for every preset.
//!
//! `cargo run -p ashlar-organic --example organic_stats`

use ashlar::prop::Prop;
use ashlar_organic::{
    DeadwoodSpec, GrassSpec, RockSpec, TreeSpec, generate_deadwood, generate_grass, generate_rock,
    generate_tree,
};

fn row(prop: &Prop) {
    let levels: Vec<String> = prop
        .levels
        .iter()
        .map(|level| {
            let pieces: Vec<String> = level
                .pieces
                .iter()
                .map(|p| p.mesh.triangle_count().to_string())
                .collect();
            format!(
                "{:>6} ({}) {:>6}v",
                level
                    .pieces
                    .iter()
                    .map(|p| p.mesh.triangle_count())
                    .sum::<usize>(),
                pieces.join("+"),
                level
                    .pieces
                    .iter()
                    .map(|p| p.mesh.positions.len())
                    .sum::<usize>()
            )
        })
        .collect();
    println!("{:<22} {}", prop.id, levels.join("  "));
}

fn main() -> Result<(), ashlar::ValidationError> {
    println!(
        "prop                   LOD0 (pieces) vertices  LOD1 (pieces) vertices  LOD2 (pieces) vertices"
    );
    for spec in [
        TreeSpec::broadleaf("broadleaf", 19),
        TreeSpec::pine("pine", 37),
        TreeSpec::shrub("shrub", 73),
        TreeSpec::birch("birch", 61),
        TreeSpec::cypress("cypress", 73),
        TreeSpec::olive("olive", 19),
        TreeSpec::fern("fern", 89),
        TreeSpec::reeds("reeds", 17),
    ] {
        row(&generate_tree(&spec)?);
    }
    for spec in [
        RockSpec::boulder("boulder", 41),
        RockSpec::cliff("cliff", 17),
        RockSpec::talus("talus", 129),
        RockSpec::columnar_basalt("basalt", 31),
        RockSpec::sandstone_hoodoo("hoodoo", 23),
        RockSpec::mossy_erratic("erratic", 179),
        RockSpec::river_boulder("river-boulder", 211),
    ] {
        row(&generate_rock(&spec)?);
    }
    for spec in [
        DeadwoodSpec::fallen_log("log", 103),
        DeadwoodSpec::stump("stump", 151),
    ] {
        row(&generate_deadwood(&spec)?);
    }
    for spec in [
        GrassSpec::meadow("meadow-tuft", 21),
        GrassSpec::lawn("lawn-tuft", 22),
        GrassSpec::dry_tall("dry-tuft", 23),
    ] {
        row(&generate_grass(&spec)?);
    }
    Ok(())
}
