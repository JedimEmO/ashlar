//! People-ecosystem dependency boundary tests, runnable completely offline
//! without needing `ashlar-manifold` or Bevy compiled.
#![allow(clippy::unwrap_used, reason = "a failure is a test failure")]

use std::{collections::BTreeSet, path::Path, process::Command};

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
    assert!(
        names.contains(package),
        "cargo tree -p {package} did not list {package}: {names:?}"
    );
    names
}

#[test]
fn pure_people_crates_link_zero_bevy_and_zero_manifold() {
    for package in [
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
        let bevy: Vec<&String> = names
            .iter()
            .filter(|name| name.contains("bevy") && name.as_str() != "bevy_mikktspace")
            .collect();
        assert!(
            bevy.is_empty(),
            "{package} is a pure/offline crate and must not depend on Bevy: {bevy:?}"
        );
        let manifold: Vec<&String> = names
            .iter()
            .filter(|name| name.contains("manifold"))
            .collect();
        assert!(
            manifold.is_empty(),
            "{package} is a pure/offline crate and must not depend on manifold: {manifold:?}"
        );
    }
}

#[test]
fn people_game_adapter_and_building_adapter_stay_isolated() {
    let people_game = tree("ashlar-people-bevy", "normal", &[]);
    for absent in [
        "ashlar-people-bake",
        "ashlar-people-skin",
        "ashlar-people-wardrobe",
        "ashlar-people-cast",
        "ashlar-material",
        "ashlar-manifold",
    ] {
        assert!(
            !people_game.contains(absent),
            "ashlar-people-bevy default features pulled {absent}"
        );
    }

    let preview = tree("ashlar-people-bevy", "normal", &["--features", "preview"]);
    assert!(preview.contains("ashlar-people-skin") && preview.contains("ashlar-people-wardrobe"));

    let building_only = tree("ashlar-bevy", "normal", &[]);
    let people: Vec<&String> = building_only
        .iter()
        .filter(|name| name.starts_with("ashlar-people"))
        .collect();
    assert!(
        people.is_empty(),
        "ashlar-bevy default features pulled people crates {people:?}"
    );
}
