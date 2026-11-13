//! Procedural organic & terrain showcase scenes composed from `ashlar-organic`
//! and `ashlar-terrain` props.

use ashlar::prop::Prop;
use ashlar::{MeshedBuilding, Pose, ValidationError, glam::DVec3};
use ashlar_organic::{
    DeadwoodSpec, RockSpec, TreeSpec, generate_deadwood, generate_rock, generate_tree,
};
use ashlar_terrain::{BuildingPad, ScatterRule, TerrainSpec, generate_terrain};

fn offset_pose(mut pose: Pose, offset: [f64; 3]) -> Pose {
    pose.translation += DVec3::from_array(offset);
    pose
}

/// Geological outcrop study: a stratified cliff escarpment flanked by Voronoi-faceted
/// granite boulders, angular talus blocks and mountain shrubs rooted into a rocky shelf.
///
/// The cliff, boulders, talus and shrubs, placed as `(Prop, Pose, scale)`: what [`outcrop`] composes,
/// for a caller that picks each prop's level itself.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, rock, shrub or assembly validation.
pub fn outcrop_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let mut plinth_spec = TerrainSpec::alpine("showcase:outcrop-plinth", 19);
    plinth_spec.size_xz = [18.0, 18.0];
    plinth_spec.grid_resolution = [41, 41];
    plinth_spec.height_amplitude = 2.0;
    plinth_spec.skirt_depth = 2.8;
    let plinth = generate_terrain(&plinth_spec)?;

    let cliff = generate_rock(
        &RockSpec::cliff("showcase:cliff-main", 17).with_material("showcase:cliff-rock"),
    )?;
    let boulder_a = generate_rock(
        &RockSpec::boulder("showcase:boulder-a", 41)
            .with_dimensions([3.1, 1.65, 2.6])
            .with_material("showcase:cliff-rock"),
    )?;
    let boulder_b = generate_rock(
        &RockSpec::boulder("showcase:boulder-b", 83)
            .with_dimensions([2.2, 1.25, 1.9])
            .with_material("showcase:cliff-rock"),
    )?;
    let talus_a = generate_rock(
        &RockSpec::talus("showcase:talus-a", 129).with_material("showcase:cliff-rock"),
    )?;
    let talus_b = generate_rock(
        &RockSpec::talus("showcase:talus-b", 211).with_material("showcase:cliff-rock"),
    )?;
    let shrub = generate_tree(&TreeSpec::shrub("showcase:rock-shrub", 59))?;

    // Default preview camera (`front`, yaw = -0.5) stands on the `-Z` side looking
    // toward `+Z`, so place the cliff escarpment at `+Z` facing `-Z` and arrange
    // boulders, talus slabs and mountain shrubs across its `-Z` foreground apron!
    let placed = vec![
        (plinth, Pose::default(), 1.0),
        (
            cliff,
            plinth_spec.embed_pose(0.0, 2.2, 0.0, 2.6, 0.24, 0.0),
            1.0,
        ),
        (
            boulder_a,
            plinth_spec.embed_pose(-3.5, -1.8, 0.55, 1.3, 0.06, 0.45),
            1.0,
        ),
        (
            boulder_b,
            plinth_spec.embed_pose(3.2, -1.5, -0.85, 1.0, 0.05, 0.45),
            1.0,
        ),
        (
            talus_a.clone(),
            plinth_spec.embed_pose(-1.2, -2.8, 0.35, 0.85, 0.04, 0.58),
            1.0,
        ),
        (
            talus_b,
            plinth_spec.embed_pose(1.3, -2.5, 1.40, 0.85, 0.04, 0.58),
            1.0,
        ),
        (
            talus_a,
            plinth_spec.embed_pose(4.5, -0.4, -1.9, 0.70, 0.04, 0.58),
            0.82,
        ),
        (
            shrub.clone(),
            plinth_spec.embed_pose(-4.8, -0.5, 0.0, 0.5, 0.08, 0.30),
            1.0,
        ),
        (
            shrub,
            plinth_spec.embed_pose(2.4, -3.2, 1.2, 0.5, 0.08, 0.30),
            0.85,
        ),
    ];
    Ok(placed)
}

/// [`outcrop_props`] composed into one scene, every prop at its nearest level.
///
/// # Errors
///
/// As [`outcrop_props`].
pub fn outcrop() -> Result<MeshedBuilding, ValidationError> {
    MeshedBuilding::from_props("showcase:outcrop", &outcrop_props()?)
}

/// Botanical grove study: broadleaf oaks, alpine pines, multi-stem shrubs and
/// mossy field boulders on a gentle meadow knoll.
///
/// The knoll, trees, shrubs and boulders, placed as `(Prop, Pose, scale)`: what [`grove`] composes,
/// for a caller that picks each prop's level itself.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, tree, rock or assembly validation.
pub fn grove_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let mut knoll_spec = TerrainSpec::alpine("showcase:grove-knoll", 31);
    knoll_spec.size_xz = [26.0, 26.0];
    knoll_spec.grid_resolution = [49, 49];
    knoll_spec.height_amplitude = 2.8;
    knoll_spec.skirt_depth = 1.8;
    let knoll = generate_terrain(&knoll_spec)?;

    let oak = generate_tree(&TreeSpec::broadleaf("showcase:oak", 19))?;
    let pine = generate_tree(&TreeSpec::pine("showcase:pine", 37))?;
    let shrub = generate_tree(&TreeSpec::shrub("showcase:shrub", 73))?;
    let boulder = generate_rock(
        &RockSpec::boulder("showcase:grove-boulder", 97).with_material("showcase:cliff-rock"),
    )?;

    let tree_at = |x: f64, z: f64, yaw: f64| knoll_spec.embed_pose(x, z, yaw, 0.55, 0.08, 0.06);
    let shrub_at = |x: f64, z: f64, yaw: f64| knoll_spec.embed_pose(x, z, yaw, 0.55, 0.08, 0.32);
    let rock_at = |x: f64, z: f64, yaw: f64| knoll_spec.embed_pose(x, z, yaw, 1.15, 0.06, 0.48);

    let placed = vec![
        (knoll, Pose::default(), 1.0),
        (oak.clone(), tree_at(-3.8, 1.6, 0.25), 1.0),
        (oak, tree_at(5.2, -3.4, 2.15), 0.86),
        (pine.clone(), tree_at(3.0, 3.6, -0.60), 1.0),
        (pine.clone(), tree_at(-6.2, -4.6, 1.10), 0.92),
        (pine, tree_at(0.4, -6.2, 2.75), 1.08),
        (shrub.clone(), shrub_at(-1.0, 4.8, 0.4), 1.0),
        (shrub.clone(), shrub_at(6.4, 1.2, 1.8), 0.90),
        (shrub, shrub_at(-6.8, 3.2, -1.1), 1.12),
        (boulder.clone(), rock_at(0.6, 0.8, 0.7), 0.95),
        (boulder, rock_at(-3.4, -3.8, -0.9), 0.76),
    ];
    Ok(placed)
}

/// [`grove_props`] composed into one scene, every prop at its nearest level.
///
/// # Errors
///
/// As [`grove_props`].
pub fn grove() -> Result<MeshedBuilding, ValidationError> {
    MeshedBuilding::from_props("showcase:grove", &grove_props()?)
}

/// Environment props `(Prop, Pose, scale)` for the `alpine` estate scene: a
/// `48 m × 48 m` alpine terrain chunk with a flat foundation pad graded at
/// `Y = 0.0` under the two-storey `villa` (`[0..11.5, 0..7.5]`), surrounded by
/// cliffs, boulders, oaks, pines and shrubs.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, rock or tree generation.
pub fn alpine_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let terrain_offset = [5.75, -3.40, 3.75];

    let pad = BuildingPad::new([0.0, 0.8], [8.2, 6.8], -terrain_offset[1], 6.0);
    let mut spec = TerrainSpec::alpine("showcase:alpine-terrain", 53).with_pad(pad);
    spec.size_xz = [48.0, 48.0];
    spec.grid_resolution = [65, 65];
    spec.height_amplitude = 7.2;
    spec.skirt_depth = 3.2;

    let terrain = generate_terrain(&spec)?;
    let cliff = generate_rock(
        &RockSpec::cliff("showcase:alpine-cliff", 61)
            .with_dimensions([10.5, 8.0, 4.6])
            .with_material("showcase:cliff-rock"),
    )?;
    let boulder = generate_rock(
        &RockSpec::boulder("showcase:alpine-boulder", 79).with_material("showcase:cliff-rock"),
    )?;
    let oak = generate_tree(&TreeSpec::broadleaf("showcase:alpine-oak", 107))?;
    let pine = generate_tree(&TreeSpec::pine("showcase:alpine-pine", 149))?;
    let shrub = generate_tree(&TreeSpec::shrub("showcase:alpine-shrub", 193))?;

    let mut placed = Vec::new();
    placed.push((terrain, Pose::at(terrain_offset), 1.0));

    let world_embed = |lx: f64, lz: f64, yaw: f64, r: f64, sink: f64, align: f64| -> Pose {
        offset_pose(spec.embed_pose(lx, lz, yaw, r, sink, align), terrain_offset)
    };

    // Craggy cliff backdrop on the `+Z` mountain ridge behind the villa, facing `-Z` toward the camera.
    placed.push((cliff, world_embed(3.5, 16.5, -0.22, 2.8, 0.30, 0.0), 1.0));

    // Deterministic scatter of pines, oaks, boulders and shrubs outside the villa pad.
    let tree_rule = ScatterRule {
        id_prefix: "tree".into(),
        asset: "trees/alpine.glb".into(),
        spacing: 9.2,
        max_slope_degrees: 30.0,
        scale_range: [0.85, 1.12],
        max_count: 14,
    };
    for (idx, (local_pose, scale)) in spec.sample_scatter(&tree_rule, 11).into_iter().enumerate() {
        let world_pose = Pose {
            translation: DVec3::from_array(terrain_offset) + local_pose.translation
                - DVec3::Y * 0.10,
            rotation: local_pose.rotation,
        };
        let tree = if idx % 3 == 0 {
            oak.clone()
        } else {
            pine.clone()
        };
        placed.push((tree, world_pose, scale));
    }

    for (lx, lz, yaw, sc) in [
        (-13.5, 6.0, 0.6, 1.05),
        (14.0, 8.5, -0.8, 0.88),
        (12.5, -11.0, 1.4, 1.15),
        (-14.0, -9.5, -1.7, 0.92),
    ] {
        placed.push((
            boulder.clone(),
            world_embed(lx, lz, yaw, 1.25 * sc, 0.07, 0.48),
            sc,
        ));
    }
    for (lx, lz, yaw, sc) in [
        (-9.5, 4.5, 0.3, 1.0),
        (9.8, 5.2, 1.5, 0.95),
        (-8.8, -5.8, -0.5, 1.05),
    ] {
        placed.push((shrub.clone(), world_embed(lx, lz, yaw, 0.6, 0.08, 0.32), sc));
    }

    Ok(placed)
}

/// Autumn birch & oak woodland study: clumped white-barked golden silver birches,
/// fiery russet oak, fern rosettes, mossy fallen logs, fluted tree stumps and
/// mossy glacial erratics in a sunlit glade.
///
/// The glade, trees, ferns, deadwood and erratics, placed as `(Prop, Pose, scale)`: what [`autumn_grove`] composes,
/// for a caller that picks each prop's level itself.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, tree, deadwood or rock validation.
pub fn autumn_grove_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let mut terrain_spec = TerrainSpec::autumn_woodland("showcase:autumn-terrain", 43);
    terrain_spec.size_xz = [28.0, 28.0];
    terrain_spec.height_amplitude = 3.0;
    let terrain = generate_terrain(&terrain_spec)?;

    let birch_gold_a = generate_tree(&TreeSpec::birch_autumn("showcase:birch-gold-a", 13))?;
    let birch_gold_b = generate_tree(&TreeSpec::birch_autumn("showcase:birch-gold-b", 29))?;
    let birch_green = generate_tree(&TreeSpec::birch("showcase:birch-green", 53))?;
    let oak_amber = generate_tree(&TreeSpec::oak_autumn("showcase:oak-amber", 71))?;
    let fern = generate_tree(&TreeSpec::fern("showcase:woodland-fern", 89))?;
    let oak_log = generate_deadwood(&DeadwoodSpec::fallen_log("showcase:fallen-oak-log", 103))?;
    let birch_log = generate_deadwood(
        &DeadwoodSpec::fallen_log("showcase:fallen-birch-log", 127)
            .with_materials("library:birch-bark", "library:wood-floor"),
    )?;
    let stump = generate_deadwood(&DeadwoodSpec::stump("showcase:mossy-stump", 151))?;
    let erratic = generate_rock(
        &RockSpec::mossy_erratic("showcase:autumn-erratic", 179)
            .with_material("showcase:mossy-rock"),
    )?;

    let tree_at = |x: f64, z: f64, yaw: f64| terrain_spec.embed_pose(x, z, yaw, 0.60, 0.08, 0.06);
    let rock_at = |x: f64, z: f64, yaw: f64| terrain_spec.embed_pose(x, z, yaw, 1.25, 0.06, 0.48);
    let log_at = |x: f64, z: f64, yaw: f64| terrain_spec.embed_pose(x, z, yaw, 1.50, 0.07, 0.88);
    let stump_at = |x: f64, z: f64, yaw: f64| terrain_spec.embed_pose(x, z, yaw, 0.55, 0.08, 0.35);
    let fern_at = |x: f64, z: f64, yaw: f64| terrain_spec.embed_pose(x, z, yaw, 0.45, 0.05, 0.72);

    let placed = vec![
        (terrain, Pose::default(), 1.0),
        // Midground & background trees framing a sunlit glade open to `-Z`
        (oak_amber, tree_at(1.2, 4.4, 0.35), 1.0),
        (birch_gold_a.clone(), tree_at(-4.6, 0.6, 0.20), 1.02),
        (birch_gold_b.clone(), tree_at(4.4, -0.4, -0.75), 0.96),
        (birch_gold_a, tree_at(-2.0, 6.8, 1.45), 0.92),
        (birch_gold_b, tree_at(6.6, 5.2, 2.10), 1.05),
        (birch_green, tree_at(-8.0, -1.8, -0.50), 0.94),
        // Foreground deadwood, stumps & mossy erratics nestled into the forest slope
        (oak_log, log_at(-2.4, -3.6, 0.42), 1.0),
        (birch_log.clone(), log_at(4.8, 2.4, -0.88), 0.85),
        (birch_log, log_at(3.8, -5.2, 0.55), 0.90),
        (stump.clone(), stump_at(2.4, -3.8, 0.65), 1.0),
        (stump, stump_at(-5.8, 3.2, -1.20), 0.86),
        (erratic.clone(), rock_at(0.4, -1.4, 0.55), 0.92),
        (erratic.clone(), rock_at(6.2, -3.4, 1.15), 0.84),
        (erratic, rock_at(-4.4, -5.8, -0.95), 0.78),
        // Lush woodland fern clusters around logs, stumps and boulders
        (fern.clone(), fern_at(-0.8, -3.2, 0.2), 1.05),
        (fern.clone(), fern_at(-3.6, -2.8, 1.4), 0.95),
        (fern.clone(), fern_at(1.5, -4.4, -0.6), 1.0),
        (fern.clone(), fern_at(3.3, -3.1, 2.1), 0.90),
        (fern.clone(), fern_at(5.1, -4.6, 0.8), 1.02),
        (fern.clone(), fern_at(2.4, -6.4, -1.2), 0.94),
        (fern.clone(), fern_at(-3.4, 1.2, 0.9), 1.10),
        (fern.clone(), fern_at(2.2, 0.6, -1.5), 0.96),
        (fern, fern_at(-0.4, 1.8, 2.6), 1.02),
    ];
    Ok(placed)
}

/// [`autumn_grove_props`] composed into one scene, every prop at its nearest level.
///
/// # Errors
///
/// As [`autumn_grove_props`].
pub fn autumn_grove() -> Result<MeshedBuilding, ValidationError> {
    MeshedBuilding::from_props("showcase:autumn-grove", &autumn_grove_props()?)
}

/// Arid cross-bedded red-sandstone canyon study: wind-carved hoodoo spires with
/// overhanging caprocks, terraced Navajo sandstone cliffs, wind-rippled desert
/// sand and canyon scrub.
///
/// The canyon floor, cliffs, hoodoos, boulders and scrub, placed as `(Prop, Pose, scale)`: what [`canyon`] composes,
/// for a caller that picks each prop's level itself.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, rock or shrub validation.
pub fn canyon_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let mut spec = TerrainSpec::canyon("showcase:canyon-terrain", 67);
    spec.size_xz = [38.0, 38.0];
    spec.height_amplitude = 5.8;
    let terrain = generate_terrain(&spec)?;

    let hoodoo_hero = generate_rock(
        &RockSpec::sandstone_hoodoo("showcase:hoodoo-hero", 23).with_dimensions([4.8, 7.6, 4.2]),
    )?;
    let hoodoo_west = generate_rock(
        &RockSpec::sandstone_hoodoo("showcase:hoodoo-west", 59).with_dimensions([4.2, 6.4, 3.6]),
    )?;
    let hoodoo_east = generate_rock(
        &RockSpec::sandstone_hoodoo("showcase:hoodoo-east", 71).with_dimensions([3.6, 5.4, 3.2]),
    )?;
    let mesa_wall = generate_rock(
        &RockSpec::cliff("showcase:canyon-wall", 83)
            .with_dimensions([13.5, 9.2, 5.2])
            .with_material("library:red-sandstone"),
    )?;
    let slab_boulder = generate_rock(
        &RockSpec::boulder("showcase:canyon-boulder", 109)
            .with_dimensions([3.2, 1.65, 2.6])
            .with_material("library:red-sandstone"),
    )?;
    let canyon_talus = generate_rock(
        &RockSpec::talus("showcase:canyon-talus", 137).with_material("library:red-sandstone"),
    )?;
    let scrub = generate_tree(
        &TreeSpec::shrub("showcase:desert-scrub", 163)
            .with_materials("library:tree-bark", "foliage:olive-sprig"),
    )?;

    let spire_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 2.0, 0.22, 0.0);
    let rock_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 1.25, 0.06, 0.45);
    let talus_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 0.85, 0.04, 0.58);
    let scrub_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 0.55, 0.08, 0.30);

    let placed = vec![
        (terrain, Pose::default(), 1.0),
        (
            mesa_wall,
            spec.embed_pose(-0.6, 10.2, -0.14, 3.2, 0.32, 0.0),
            1.0,
        ),
        (hoodoo_hero, spire_at(3.2, 2.2, -0.28), 1.0),
        (hoodoo_west, spire_at(-4.8, 0.8, 0.52), 1.0),
        (hoodoo_east, spire_at(8.4, -2.6, -0.65), 1.0),
        (slab_boulder.clone(), rock_at(-1.6, -3.4, 0.40), 1.0),
        (slab_boulder, rock_at(6.4, -2.8, -1.05), 0.86),
        (canyon_talus.clone(), talus_at(1.4, -4.2, 0.85), 1.05),
        (canyon_talus.clone(), talus_at(-5.8, -3.8, -0.60), 0.95),
        (canyon_talus, talus_at(3.8, -1.2, 1.90), 0.88),
        (scrub.clone(), scrub_at(-3.4, -4.8, 0.3), 0.82),
        (scrub.clone(), scrub_at(2.8, -5.4, 1.7), 0.74),
        (scrub, scrub_at(-7.2, 3.4, -0.9), 0.90),
    ];
    Ok(placed)
}

/// [`canyon_props`] composed into one scene, every prop at its nearest level.
///
/// # Errors
///
/// As [`canyon_props`].
pub fn canyon() -> Result<MeshedBuilding, ValidationError> {
    MeshedBuilding::from_props("showcase:canyon", &canyon_props()?)
}

/// Environment props `(Prop, Pose, scale)` for the `timberline` scene: a snowy
/// high-altitude mountain ridge graded around our walkable `timber-cottage`,
/// flanked by hexagonal `ColumnarBasalt` outcrops and snow-laden alpine spruces.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, basalt or snowy spruce generation.
pub fn timberline_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let offset = [4.80, -3.20, 3.50];

    let pad = BuildingPad::new([0.0, 0.2], [7.8, 6.2], -offset[1], 5.8);
    let mut spec = TerrainSpec::snowy_timberline("showcase:timberline-terrain", 73).with_pad(pad);
    spec.size_xz = [48.0, 48.0];
    spec.height_amplitude = 7.4;

    let terrain = generate_terrain(&spec)?;
    let basalt_colonnade = generate_rock(
        &RockSpec::columnar_basalt("showcase:basalt-colonnade", 31)
            .with_dimensions([4.6, 4.8, 4.2]),
    )?;
    let basalt_step = generate_rock(
        &RockSpec::columnar_basalt("showcase:basalt-step", 67).with_dimensions([3.2, 3.3, 3.0]),
    )?;
    let basalt_crag = generate_rock(
        &RockSpec::cliff("showcase:basalt-crag", 97)
            .with_dimensions([11.0, 8.4, 4.8])
            .with_material("library:basalt"),
    )?;
    let snowy_spruce = generate_tree(&TreeSpec::snowy_pine("showcase:snowy-spruce", 131))?;

    let mut placed = Vec::new();
    placed.push((terrain, Pose::at(offset), 1.0));

    let world_embed = |lx: f64, lz: f64, yaw: f64, r: f64, sink: f64, align: f64| -> Pose {
        offset_pose(spec.embed_pose(lx, lz, yaw, r, sink, align), offset)
    };

    // Dark basalt crag backdrop + prominent foreground/flanking hexagonal basalt colonnades!
    placed.push((
        basalt_crag,
        world_embed(2.5, 16.0, -0.18, 2.8, 0.30, 0.0),
        1.0,
    ));
    placed.push((
        basalt_colonnade.clone(),
        world_embed(-11.2, 1.5, 0.32, 2.0, 0.22, 0.08),
        1.0,
    ));
    placed.push((
        basalt_colonnade,
        world_embed(12.4, 6.8, -0.55, 2.2, 0.24, 0.08),
        1.12,
    ));
    placed.push((
        basalt_step.clone(),
        world_embed(-9.2, -7.2, 0.45, 1.2, 0.06, 0.08),
        1.0,
    ));
    placed.push((
        basalt_step,
        world_embed(8.6, -7.6, -0.72, 1.2, 0.06, 0.08),
        0.94,
    ));

    let spruce_rule = ScatterRule {
        id_prefix: "spruce".into(),
        asset: "trees/snowy_spruce.glb".into(),
        spacing: 9.0,
        max_slope_degrees: 30.0,
        scale_range: [0.86, 1.14],
        max_count: 14,
    };
    for (local_pose, scale) in spec.sample_scatter(&spruce_rule, 19) {
        let world_pose = Pose {
            translation: DVec3::from_array(offset) + local_pose.translation - DVec3::Y * 0.10,
            rotation: local_pose.rotation,
        };
        placed.push((snowy_spruce.clone(), world_pose, scale));
    }

    Ok(placed)
}

/// Mediterranean olive & cypress grove study: ancient gnarled olive trees with
/// twisted trunks and silvery crowns beside tall flame-shaped Tuscan cypresses
/// on a sun-warmed terraced limestone hillside.
///
/// The hillside, olives, cypresses, stones and shrubs, placed as `(Prop, Pose, scale)`: what [`mediterranean`] composes,
/// for a caller that picks each prop's level itself.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from terrain, tree or boulder validation.
pub fn mediterranean_props() -> Result<Vec<(Prop, Pose, f64)>, ValidationError> {
    let mut spec = TerrainSpec::mediterranean("showcase:med-terrain", 89);
    spec.size_xz = [30.0, 30.0];
    spec.height_amplitude = 3.8;
    let terrain = generate_terrain(&spec)?;

    let olive_a = generate_tree(&TreeSpec::olive("showcase:olive-a", 19))?;
    let olive_b = generate_tree(&TreeSpec::olive("showcase:olive-b", 47))?;
    let cypress_a = generate_tree(&TreeSpec::cypress("showcase:cypress-a", 73))?;
    let cypress_b = generate_tree(&TreeSpec::cypress("showcase:cypress-b", 107))?;
    let shrub = generate_tree(
        &TreeSpec::shrub("showcase:med-herb", 139)
            .with_materials("library:tree-bark", "foliage:olive-sprig"),
    )?;
    let stone = generate_rock(
        &RockSpec::boulder("showcase:med-stone", 167).with_material("showcase:cliff-rock"),
    )?;

    let tree_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 0.60, 0.08, 0.06);
    let rock_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 1.15, 0.06, 0.48);
    let shrub_at = |x: f64, z: f64, yaw: f64| spec.embed_pose(x, z, yaw, 0.55, 0.08, 0.32);

    let placed = vec![
        (terrain, Pose::default(), 1.0),
        (olive_a.clone(), tree_at(-3.2, -1.2, 0.35), 1.05),
        (olive_b, tree_at(3.6, 0.4, -0.85), 0.96),
        (olive_a, tree_at(0.4, 5.4, 1.75), 0.90),
        (cypress_a.clone(), tree_at(-6.2, 3.8, 0.15), 1.04),
        (cypress_b.clone(), tree_at(-4.4, 5.6, 0.90), 0.94),
        (cypress_a, tree_at(6.2, 4.4, -0.45), 1.08),
        (cypress_b, tree_at(7.6, -2.4, 1.30), 0.92),
        (stone.clone(), rock_at(0.2, -3.4, 0.60), 0.88),
        (stone, rock_at(-5.6, -3.8, -1.10), 0.76),
        (shrub.clone(), shrub_at(-1.6, -4.6, 0.4), 0.88),
        (shrub.clone(), shrub_at(2.8, -3.8, 1.6), 0.82),
        (shrub, shrub_at(5.4, -4.6, -0.7), 0.92),
    ];
    Ok(placed)
}

/// [`mediterranean_props`] composed into one scene, every prop at its nearest level.
///
/// # Errors
///
/// As [`mediterranean_props`].
pub fn mediterranean() -> Result<MeshedBuilding, ValidationError> {
    MeshedBuilding::from_props("showcase:mediterranean", &mediterranean_props()?)
}
