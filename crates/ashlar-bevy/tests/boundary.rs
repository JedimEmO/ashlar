//! The crate boundaries the layering rests on, read off the resolved
//! dependency graph rather than off the manifests.
//!
//! A game links `ashlar-bevy` with no features and gets the file path alone: no
//! solid kernel (`ashlar-manifold`) and no graph engine (`ashlar-material`).
//! The data and generator crates link no Bevy at all. Nothing else in the suite
//! would notice either claim breaking, because every build would still compile;
//! the only symptom would be a game's binary quietly gaining a C++ kernel or a
//! bake engine, or a pure crate gaining an engine. So the graph `cargo tree`
//! resolves is asserted here, with the edges and features a game's build would
//! resolve.
//!
//! `cargo tree` only resolves; it compiles nothing and reads no network
//! (`--offline`, and the test that runs it has already built everything it
//! names), so the whole file takes about a second.
#![allow(clippy::unwrap_used, reason = "a failure is a test failure")]
use std::{collections::BTreeSet, path::Path, process::Command};

/// The package names in the dependency graph of `package`, through `edges`,
/// with `arguments` added: the root itself included, every target platform
/// included, so a dependency gated to `wasm32` is seen as well as a native one.
fn tree(package: &str, edges: &str, arguments: &[&str]) -> BTreeSet<String> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(&workspace)
        .args(["tree", "--offline", "--target", "all", "--prefix", "none"])
        .args(["--format", "{p}", "-e", edges, "-p", package])
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "cargo tree -p {package} -e {edges} {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let names: BTreeSet<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    // An empty set would pass every absence below, so the root has to be in
    // it: what was read is a dependency graph and not an error message.
    assert!(
        names.contains(package),
        "cargo tree -p {package} did not list {package}: {names:?}"
    );
    names
}

#[test]
fn the_game_path_pulls_no_solid_kernel_and_no_graph_engine() {
    let featureless = tree("ashlar-bevy", "normal", &[]);
    assert!(featureless.contains("ashlar") && featureless.contains("bevy"));
    for absent in ["ashlar-manifold", "ashlar-material"] {
        assert!(
            !featureless.contains(absent),
            "ashlar-bevy with no features pulls {absent} as a normal dependency, so a game \
             that links it builds the tool half as well"
        );
    }

    // `strands` is the one game feature: it adds the strand crate and nothing
    // from the tool half.
    let strands = tree("ashlar-bevy", "normal", &["--features", "strands"]);
    assert!(strands.contains("ashlar-strands"));
    for absent in ["ashlar-manifold", "ashlar-material"] {
        assert!(
            !strands.contains(absent),
            "ashlar-bevy with `strands` pulls {absent}"
        );
    }
}

/// Joints and shards hand a game plain data (`AshlarJoint::physics`, a shard's
/// hull and volume) and leave the physics engine to the game, so no engine is
/// in the tree a game links, whichever one it picks.
#[test]
fn the_game_path_links_no_physics_engine() {
    for features in [&[][..], &["--features", "strands"][..]] {
        let names = tree("ashlar-bevy", "normal", features);
        for engine in ["avian3d", "bevy_rapier3d", "rapier3d", "parry3d"] {
            assert!(
                !names.contains(engine),
                "ashlar-bevy {features:?} links {engine}, so a game gets a physics engine \
                 it did not choose"
            );
        }
    }
}

/// The template game is what a developer copies, so its own graph is held to
/// the game path too: its Cargo comment says it builds no kernel and no graph
/// engine, and its walker is written against the colliders `ashlar-bevy`
/// gives, with no physics engine. The content step's crates belong to the
/// other binary, and any of them here means the game builds the tool half.
#[test]
fn the_template_game_links_no_kernel_no_graph_engine_and_no_physics_engine() {
    let names = tree("integration-game", "normal", &[]);
    assert!(
        names.contains("ashlar-bevy") && names.contains("bevy"),
        "{names:?}"
    );
    for absent in [
        "ashlar-manifold",
        "ashlar-material",
        "ashlar-content",
        "ashlar-showcase",
        // The people are cooked too: the game loads a `.person` and links what
        // draws it, not what makes it.
        "ashlar-people-bake",
        "ashlar-people-skin",
        "ashlar-people-wardrobe",
        "ashlar-people-cast",
        "avian3d",
        "bevy_rapier3d",
        "rapier3d",
        "parry3d",
    ] {
        assert!(
            !names.contains(absent),
            "integration-game links {absent}, so the template game builds what only its \
             content step or a physics engine of the game's choosing should"
        );
    }
}

#[test]
fn the_absence_check_sees_the_tool_crates_where_they_are_wired() {
    // The same reading through the edges and the feature that do bring them
    // in. Without this a change in what `cargo tree` prints, or a misspelled
    // name above, would let the absence test pass on a graph it never parsed.
    let tool = tree("ashlar-bevy", "normal", &["--features", "runtime-bake"]);
    assert!(tool.contains("ashlar-material"), "{tool:?}");
    let development = tree("ashlar-bevy", "normal,dev", &[]);
    for present in ["ashlar-manifold", "ashlar-material"] {
        assert!(development.contains(present), "{development:?}");
    }
}

#[test]
fn the_pure_crates_link_no_bevy_and_no_solid_kernel() {
    for package in [
        "ashlar",
        "ashlar-surface",
        "ashlar-organic",
        "ashlar-terrain",
        "ashlar-world",
        // All pure people data, geometry, synthesis, animation, navigation, life, scene,
        // and offline cooking crates must remain 100% Bevy-free and manifold-free.
        "ashlar-people",
        "ashlar-people-anim",
        "ashlar-people-skin",
        "ashlar-people-wardrobe",
        "ashlar-people-cast",
        "ashlar-people-gltf",
        "ashlar-people-bake",
        "ashlar-people-nav",
        "ashlar-people-life",
        "ashlar-people-scene",
    ] {
        let names = tree(package, "normal", &[]);
        let engine: Vec<&String> = names.iter().filter(|name| name.contains("bevy")).collect();
        // `bevy_mikktspace` is the pure-Rust MikkTSpace geometry crate, not the Bevy engine.
        let engine: Vec<&String> = engine
            .into_iter()
            .filter(|name| name.as_str() != "bevy_mikktspace")
            .collect();
        assert!(
            engine.is_empty(),
            "{package} is a pure crate and depends on {engine:?}"
        );
        let kernel: Vec<&String> = names
            .iter()
            .filter(|name| name.contains("manifold"))
            .collect();
        assert!(
            kernel.is_empty(),
            "{package} is a pure crate and depends on {kernel:?}"
        );
    }
}

#[test]
fn people_game_adapter_links_no_content_crates_and_building_only_games_pay_no_people_tax() {
    // Default-feature `ashlar-people-bevy` is strictly a runtime loader/player: no skin,
    // wardrobe, baker, material graph engine, or solid kernel, and no navigation or daily
    // life, which are their own optional crates.
    let people_game = tree("ashlar-people-bevy", "normal", &[]);
    for absent in [
        "ashlar-people-bake",
        "ashlar-people-skin",
        "ashlar-people-wardrobe",
        "ashlar-people-cast",
        "ashlar-people-nav",
        "ashlar-people-life",
        "ashlar-material",
        "ashlar-manifold",
    ] {
        assert!(
            !people_game.contains(absent),
            "ashlar-people-bevy with default features pulls {absent}"
        );
    }
    // Opt-in `preview` feature unlocks live studio synthesis.
    let preview = tree("ashlar-people-bevy", "normal", &["--features", "preview"]);
    assert!(preview.contains("ashlar-people-skin") && preview.contains("ashlar-people-wardrobe"));

    // Building-only games linking `ashlar-bevy` must never pull any `ashlar-people*` crate.
    let building_only = tree("ashlar-bevy", "normal", &[]);
    let people: Vec<&String> = building_only
        .iter()
        .filter(|name| name.starts_with("ashlar-people"))
        .collect();
    assert!(
        people.is_empty(),
        "ashlar-bevy with default features pulls people crates {people:?}"
    );
}
