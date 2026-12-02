//! What a streamed world's scatter draws, counted for `world-frames`: the
//! settings the template game draws the settlement's strata with, the draws
//! each pass queues for them, and the plants in view.
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Arc, Mutex},
};

use ashlar_bevy::scatter::{
    Reach, ScatterChunk, ScatterChunkBuilt, ScatterLayerSettings, ScatterSettings, ScatterTile,
    Thinning, TileLevel, tiles::SHARE_EDGE,
};
use bevy::{
    core_pipeline::{
        core_3d::{AlphaMask3d, Opaque3d},
        prepass::{AlphaMask3dPrepass, Opaque3dPrepass},
    },
    pbr::Shadow,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        render_phase::{BinnedPhaseItem, ViewBinnedRenderPhases},
    },
};

/// The settings `integration_game::scatter::settings` gives the settlement's
/// four strata, written out again because the probe's binaries do not link
/// the game. `tests/scatter_settings.rs` holds the two to each other.
#[must_use]
pub fn settlement_scatter(handheld: bool) -> ScatterSettings {
    use integration_content::settlement::{GROUND_COVER, REEDS, TREES, UNDERSTORY};

    let mut settings = ScatterSettings::default();
    settings.handover.dissolve = 0.04;
    let mut cover = ScatterLayerSettings::ground_cover();
    let mut understory = ScatterLayerSettings::PLANTS;
    if handheld {
        cover.thinning = Thinning {
            thin_from: 5.0,
            thin_to: 22.0,
            keep: 0.25,
        };
        cover.reach = Reach {
            fade_from: 24.0,
            end: 40.0,
        };
        understory.thinning = Thinning {
            thin_from: 12.0,
            thin_to: 40.0,
            keep: 0.4,
        };
        settings.shadows = false;
    }
    settings.strata.insert(GROUND_COVER.into(), cover);
    settings.strata.insert(UNDERSTORY.into(), understory);
    settings.strata.insert(
        TREES.into(),
        ScatterLayerSettings {
            follow_slope: 1.0,
            min_tile_side: Some(64.0),
            ..ScatterLayerSettings::PLANTS
        },
    );
    let reeds = ScatterLayerSettings {
        shadows: false,
        follow_slope: 0.0,
        heavy_wood: 1.0,
        sway: 1.7,
        ..understory
    };
    settings.strata.insert(REEDS.into(), reeds);
    settings.species.insert(
        "fern".into(),
        ScatterLayerSettings {
            shadows: false,
            follow_slope: 1.0,
            ..understory
        },
    );
    for species in ["reeds-a", "reeds-b"] {
        settings.species.insert(species.into(), reeds);
    }
    settings
}

/// The draws the last frame queued that are no mesh entity's, which in a
/// world drawn through `AshlarPlugin` and `ScatterPlugin` are scatter's: in
/// the main pass, in the camera's prepass, and in every shadow view together.
#[derive(Resource, Clone, Default)]
pub struct ScatterDraws(Arc<Mutex<[usize; 3]>>);

impl ScatterDraws {
    /// `[main pass, prepass, shadow passes]` of the last frame rendered.
    #[must_use]
    pub fn last(&self) -> [usize; 3] {
        self.0.lock().map(|held| *held).unwrap_or_default()
    }
}

fn non_mesh<P: BinnedPhaseItem>(phases: &ViewBinnedRenderPhases<P>) -> usize {
    phases
        .0
        .values()
        .flat_map(|phase| phase.non_mesh_items.values())
        .map(|bin| bin.entities.len())
        .sum()
}

fn count_draws(
    (opaque, mask): (
        Res<ViewBinnedRenderPhases<Opaque3d>>,
        Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    ),
    (prepass_opaque, prepass_mask): (
        Res<ViewBinnedRenderPhases<Opaque3dPrepass>>,
        Res<ViewBinnedRenderPhases<AlphaMask3dPrepass>>,
    ),
    shadow: Res<ViewBinnedRenderPhases<Shadow>>,
    draws: Res<ScatterDraws>,
) {
    if let Ok(mut held) = draws.0.lock() {
        *held = [
            non_mesh(&opaque) + non_mesh(&mask),
            non_mesh(&prepass_opaque) + non_mesh(&prepass_mask),
            non_mesh(&shadow),
        ];
    }
}

/// Count scatter's draws every frame into a [`ScatterDraws`] the main world
/// can read.
pub fn count_scatter_draws(app: &mut App) {
    let draws = ScatterDraws::default();
    app.insert_resource(draws.clone());
    app.sub_app_mut(RenderApp)
        .insert_resource(draws)
        .add_systems(
            Render,
            count_draws
                .after(RenderSystems::PhaseSort)
                .before(RenderSystems::Render),
        );
}

/// Scatter chunks whose tiles are built, and those still waiting for their
/// files.
pub fn scatter_chunks(world: &mut World) -> (Vec<Entity>, usize) {
    let mut built = Vec::new();
    let mut waiting = 0;
    for (entity, is_built) in world
        .query_filtered::<(Entity, Has<ScatterChunkBuilt>), With<ScatterChunk>>()
        .iter(world)
    {
        if is_built {
            built.push(entity);
        } else {
            waiting += 1;
        }
    }
    (built, waiting)
}

/// One stratum's share of a view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StratumCount {
    /// Tiles spawned, in view or not.
    pub tiles: usize,
    /// Tiles Bevy found in some view.
    pub tiles_in_view: usize,
    /// Plants in every spawned tile.
    pub plants: u64,
    /// Plants the tiles in view hand the GPU, over every rung they draw.
    pub handed: u64,
    /// Plants of the tiles in view that the vertex stage draws at any size,
    /// worked out here by its own rule from the camera's place.
    pub shown: u64,
}

/// What every stratum's scatter draws from `eye`, as the fields of a JSON
/// object: `"scatter":{"<stratum>":{...}},"scatter_draws":{...}`. Empty for a
/// world that draws no scatter.
pub fn census(world: &mut World, eye: Vec3) -> String {
    let settings = world
        .get_resource::<ScatterSettings>()
        .cloned()
        .unwrap_or_default();
    let mut strata: BTreeMap<String, StratumCount> = BTreeMap::new();
    for (tile, visible, transform) in world
        .query::<(&ScatterTile, &ViewVisibility, &GlobalTransform)>()
        .iter(world)
    {
        let count = strata.entry(tile.stratum().to_owned()).or_default();
        count.tiles += 1;
        count.plants += tile.points().count() as u64;
        if !visible.get() {
            continue;
        }
        count.tiles_in_view += 1;
        count.handed += u64::from(tile.drawn());
        let layer = settings.layer_of(tile.species(), tile.stratum());
        #[expect(clippy::cast_precision_loss, reason = "a tile's plants")]
        for (index, (_, point)) in tile.points().enumerate() {
            let rank = (index as f32 + 0.5) / tile.shown().max(1) as f32;
            let distance = transform
                .transform_point(Vec3::from(point.position))
                .distance(eye);
            if layer.share(distance) * (1.0 + SHARE_EDGE) > rank
                && tile.level_of(distance, point.seed) != TileLevel::Beyond
            {
                count.shown += 1;
            }
        }
    }
    let mut out = String::from("\"scatter\":{");
    for (index, (stratum, count)) in strata.iter().enumerate() {
        let _ = write!(
            out,
            "{}\"{stratum}\":{{\"tiles\":{},\"tiles_in_view\":{},\"plants\":{},\"handed\":{},\
             \"shown\":{}}}",
            if index == 0 { "" } else { "," },
            count.tiles,
            count.tiles_in_view,
            count.plants,
            count.handed,
            count.shown
        );
    }
    let [main, prepass, shadow] = world
        .get_resource::<ScatterDraws>()
        .map(ScatterDraws::last)
        .unwrap_or_default();
    let _ = write!(
        out,
        "}},\"scatter_draws\":{{\"main\":{main},\"prepass\":{prepass},\"shadow\":{shadow}}}"
    );
    out
}
