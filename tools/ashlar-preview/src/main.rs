//! The bundled preview binary: the showcase catalog in the generic preview tool.
//!
//! Everything specific to this content is the table below. A game writes the
//! same thing over its own buildings and never depends on `ashlar-showcase`.
use std::sync::OnceLock;

use anyhow::{Context, Result};
use ashlar::{MeshedBuilding, Pose, glam::DVec3, prop::Prop};
use ashlar_preview::{Catalog, Options, Scene, run};
use ashlar_showcase as showcase;

#[expect(
    clippy::too_many_lines,
    reason = "registers the complete preview scene catalog in one table"
)]
fn catalog() -> Catalog {
    let mut catalog = Catalog::new();
    for (name, scene, display) in showcase::Scene::ALL {
        let mut entry =
            Scene::new(name, move || Ok(showcase::building(scene)?)).display_name(display);
        if scene.materials().is_some() {
            entry = entry
                .materials(move || scene.materials().unwrap_or_default())
                .graphs(move || scene.graphs().unwrap_or_default());
        }
        catalog = catalog.scene(entry);
    }
    // A sheet and a close-up of every baked material in the default library,
    // off the library itself: a material added there gets both without a
    // second list to keep in step.
    for name in showcase::sheet::names() {
        let sheet = name.clone();
        let detail = name.clone();
        let library = name.clone();
        let library_detail = name.clone();
        catalog = catalog
            .scene(
                Scene::new(format!("sheet-{name}"), move || {
                    Ok(showcase::sheet::building(&sheet)?)
                })
                .display_name(format!("Material sheet: {name}"))
                .materials(move || showcase::sheet::definitions(&library))
                .graphs(showcase::materials::graphs),
            )
            .scene(
                Scene::new(format!("detail-{name}"), move || {
                    Ok(showcase::sheet::detail(&detail)?)
                })
                .display_name(format!("Close-up: {name}"))
                .materials(move || showcase::sheet::definitions(&library_detail))
                .graphs(showcase::materials::graphs),
            );
    }
    // One scene per piece of the sci-fi kit, for looking at the piece itself.
    for name in showcase::scifi::piece_names() {
        let piece = name.clone();
        catalog = catalog.scene(
            Scene::new(format!("scifi-{name}"), move || {
                Ok(showcase::scifi::piece(&piece)?)
            })
            .display_name(format!("Sci-fi kit: {name}"))
            .materials(showcase::library::materials)
            .graphs(showcase::materials::graphs),
        );
    }
    // A tenement on its own, and one scene per part of the city kit; the
    // tower and the landmark are scenes of the showcase's own.
    catalog = catalog.scene(
        Scene::new("city-tenement", || {
            Ok(showcase::city::tower_scene(showcase::city::Kind::Tenement)?)
        })
        .display_name("City tenement")
        .materials(showcase::library::materials)
        .graphs(showcase::materials::graphs),
    );
    for name in showcase::city::piece_names() {
        let piece = name.clone();
        catalog = catalog.scene(
            Scene::new(format!("city-{name}"), move || {
                Ok(showcase::city::piece(&piece)?)
            })
            .display_name(format!("City kit: {name}"))
            .materials(showcase::library::materials)
            .graphs(showcase::materials::graphs),
        );
    }
    let library = |scene: Scene| {
        scene
            .materials(showcase::library::materials)
            .graphs(showcase::materials::graphs)
    };
    let mesh = |building: &ashlar::Building| {
        ashlar_manifold::mesh_building(building, &ashlar_manifold::ManifoldMesher::default())
    };
    catalog = catalog
        .scene(library(
            props_scene("outcrop", || {
                Ok((None, showcase::organic::outcrop_props()?))
            })
            .display_name("Geological cliff & boulder outcrop"),
        ))
        .scene(library(
            props_scene("grove", || Ok((None, showcase::organic::grove_props()?)))
                .display_name("Broadleaf & conifer grove"),
        ))
        .scene(library(
            props_scene("alpine", move || {
                let villa = mesh(&showcase::villa::building()?)?;
                Ok((Some(villa), showcase::organic::alpine_props()?))
            })
            .display_name("Alpine villa, terrain & forest"),
        ))
        .scene(library(
            props_scene("autumn-grove", || {
                Ok((None, showcase::organic::autumn_grove_props()?))
            })
            .display_name("Autumn silver birch & oak woodland"),
        ))
        .scene(library(
            props_scene("canyon", || Ok((None, showcase::organic::canyon_props()?)))
                .display_name("Arid red-sandstone canyon & hoodoos"),
        ))
        .scene(library(
            props_scene("timberline", move || {
                let cottage = mesh(&showcase::cottage::building()?)?;
                Ok((Some(cottage), showcase::organic::timberline_props()?))
            })
            .display_name("Snowy timberline cottage & basalt crags"),
        ))
        .scene(library(
            props_scene("mediterranean", || {
                Ok((None, showcase::organic::mediterranean_props()?))
            })
            .display_name("Mediterranean olive & cypress hillside"),
        ))
        .scene(library(
            props_scene("river-hamlet", move || {
                let (building, props) = showcase::hamlet::river_hamlet_parts()?;
                Ok((Some(mesh(&building)?), props))
            })
            .display_name("River valley hamlet: stone keep, arch bridge & cottage"),
        ))
        .scene(library(
            props_scene("river-kingdom", move || {
                let (building, props) = showcase::world::river_kingdom_parts()?;
                Ok((Some(mesh(&building)?), props))
            })
            .display_name("Stitched 2x2 multi-chunk river kingdom (104m x 104m)"),
        ))
        .scene(library(
            props_scene("ivy-keep", move || {
                let keep = mesh(&showcase::keep::carved()?)?;
                let ivy = showcase::ivy::keep_ivy(&keep)?;
                Ok((Some(keep), vec![(ivy, Pose::default(), 1.0)]))
            })
            .display_name("Stone keep with ivy and gargoyles"),
        ));
    catalog.default_scene("outpost")
}

/// A scene's meshed building, if it has one, and the props placed around it.
type Parts = (Option<MeshedBuilding>, Vec<(Prop, Pose, f64)>);

/// A scene of props, and a building if it has one, in which every prop draws
/// the level its distance from the nearest eye calls for: leaf cards close by
/// and mass cards far off, as a game would draw them. The parts are built once
/// and composed again for each set of eyes.
fn props_scene<F>(name: &'static str, parts: F) -> Scene
where
    F: Fn() -> Result<Parts> + Send + Sync + 'static,
{
    let built = OnceLock::<Parts>::new();
    Scene::seen_from(name, move |eyes: &[DVec3]| {
        let (building, placed) = if let Some(parts) = built.get() {
            parts
        } else {
            let parts = parts()?;
            built.get_or_init(|| parts)
        };
        compose(&format!("showcase:{name}"), building.as_ref(), placed, eyes)
    })
}

/// `building`, or a scene of props alone named `id`, with `placed` each at
/// the level its distance from the nearest of `eyes` calls for, or at its
/// nearest level when there are no eyes.
fn compose(
    id: &str,
    building: Option<&MeshedBuilding>,
    placed: &[(Prop, Pose, f64)],
    eyes: &[DVec3],
) -> Result<MeshedBuilding> {
    let Some(&first_eye) = eyes.first() else {
        return Ok(match building {
            Some(building) => building.clone().with_props(placed)?,
            None => MeshedBuilding::from_props(id, placed)?,
        });
    };
    // The nearest eye of each placement, and its distance from it.
    let nearest: Vec<(usize, f64)> = placed
        .iter()
        .map(|(_, pose, _)| {
            eyes.iter()
                .map(|eye| (pose.translation - *eye).length())
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, (pose.translation - first_eye).length()))
        })
        .collect();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a camera distance in metres, read as the runtime reads it"
    )]
    let draws = |index: usize| placed[index].0.level_at(nearest[index].1 as f32).is_some();
    // A scene of props alone starts from one that draws something from where
    // it is seen; a prop that draws nothing there is left out either way.
    let (mut meshed, skip) = if let Some(building) = building {
        (building.clone(), None)
    } else {
        let start = (0..placed.len())
            .find(|&index| draws(index))
            .context("no prop in the scene draws anything from these eyes")?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a camera distance in metres, read as the runtime reads it"
        )]
        let distance = nearest[start].1 as f32;
        let meshed =
            MeshedBuilding::from_props_at(id, std::slice::from_ref(&placed[start]), distance)?;
        (meshed, Some(start))
    };
    for (eye_index, eye) in eyes.iter().enumerate() {
        let seen: Vec<(Prop, Pose, f64)> = placed
            .iter()
            .enumerate()
            .filter(|&(index, _)| {
                Some(index) != skip && nearest[index].0 == eye_index && draws(index)
            })
            .map(|(_, placement)| placement.clone())
            .collect();
        meshed = meshed.with_props_seen_from(&seen, *eye)?;
    }
    Ok(meshed)
}

/// The showcase's reference things, as the preview's things gallery draws them.
fn things(only: &[String]) -> Result<ashlar_preview::ThingGallery> {
    use ashlar_preview::{ThingLadder, ThingSheet, ThingStill};
    use showcase::things::gallery;
    let sheets = gallery::sheets_of(only)?
        .into_iter()
        .map(|sheet| ThingSheet {
            name: sheet.name,
            title: sheet.title,
            family: sheet.family,
            building: sheet.building,
            stills: sheet
                .stills
                .into_iter()
                .map(|still| ThingStill {
                    name: still.name,
                    yaw: still.yaw,
                    pitch: still.pitch,
                    distance: still.distance,
                    raking: still.raking,
                    wireframe: still.wireframe,
                })
                .collect(),
        })
        .collect();
    let ladders = if only.is_empty() {
        gallery::ladders()?
    } else {
        Vec::new()
    };
    let ladders = ladders
        .into_iter()
        .map(|ladder| ThingLadder {
            family: ladder.family,
            levels: ladder.levels,
            default: ladder.default,
            seeds: ladder.seeds,
        })
        .collect();
    Ok(ashlar_preview::ThingGallery {
        sheets,
        ladders,
        materials: showcase::library::materials(),
        graphs: showcase::materials::graphs(),
    })
}

fn main() -> Result<()> {
    let catalog = catalog();
    let options = Options::parse_for(&catalog);
    if options.things.is_some() {
        return ashlar_preview::run_things(things(&options.things_only)?, &options);
    }
    run(&catalog, options)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ashlar::glam::DQuat;
    use ashlar_manifold::ManifoldMesher;

    use super::*;

    /// Eyes `distance` from a point 2 m above the grove's middle, at the
    /// gallery's three angles (front, rear, elevated).
    fn gallery_eyes(distance: f64) -> Vec<DVec3> {
        [
            (-0.5, 0.25),
            (std::f64::consts::PI - 0.5, 0.25),
            (-0.65, 0.65),
        ]
        .iter()
        .map(|&(yaw, pitch)| {
            let rotation = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch);
            DVec3::Y * 2.0 + rotation * DVec3::NEG_Z * distance
        })
        .collect()
    }

    /// The levels each oak and pine placement draws, by instance id: a level
    /// is in an element's name, `piece-N` for level zero and `lK-piece-N`
    /// for level K.
    fn tree_levels(meshed: &MeshedBuilding) -> Vec<(String, String, BTreeSet<usize>)> {
        meshed
            .building
            .recipe()
            .instances
            .iter()
            .filter(|instance| {
                instance.part.starts_with("prop:showcase:oak")
                    || instance.part.starts_with("prop:showcase:pine")
            })
            .map(|instance| {
                let levels = meshed.parts[&instance.part]
                    .iter()
                    .map(|element| {
                        element
                            .id
                            .strip_prefix('l')
                            .and_then(|rest| rest.split_once('-'))
                            .map_or(0, |(level, _)| level.parse().expect("a level number"))
                    })
                    .collect();
                (instance.id.clone(), instance.part.clone(), levels)
            })
            .collect()
    }

    fn last_level(part: &str) -> usize {
        let props = showcase::organic::grove_props().expect("the grove's props");
        let (prop, ..) = props
            .iter()
            .find(|(prop, ..)| part.starts_with(&format!("prop:{}", prop.id)))
            .expect("the part's prop");
        prop.levels.len() - 1
    }

    #[test]
    fn the_grove_draws_leaf_cards_alone_at_15_m_and_mass_cards_alone_at_120_m() {
        let catalog = catalog();
        let grove = catalog.require("grove").expect("the grove");
        let mesher = ManifoldMesher::default();

        let near = grove
            .build_meshed_seen_from(&mesher, &gallery_eyes(15.0))
            .expect("the grove from 15 m");
        let trees = tree_levels(&near);
        assert_eq!(trees.len(), 5, "two oaks and three pines");
        for (id, _, levels) in &trees {
            assert_eq!(
                levels,
                &BTreeSet::from([0]),
                "{id} at 15 m: leaf cards only"
            );
        }

        let far = grove
            .build_meshed_seen_from(&mesher, &gallery_eyes(120.0))
            .expect("the grove from 120 m");
        let trees = tree_levels(&far);
        assert_eq!(trees.len(), 5);
        for (id, part, levels) in &trees {
            assert_eq!(
                levels,
                &BTreeSet::from([last_level(part)]),
                "{id} at 120 m: mass cards only"
            );
        }
    }

    #[test]
    fn a_scene_of_props_starts_from_the_first_prop_that_draws_from_its_eyes() {
        let mut placed = showcase::organic::grove_props().expect("the grove's props");
        let mut boulder = placed
            .iter()
            .find(|(prop, ..)| prop.id.contains("boulder"))
            .cloned()
            .expect("a boulder");
        boulder.0.id = "showcase:near-boulder".into();
        if let Some(last) = boulder.0.levels.last_mut() {
            last.until = Some(50.0);
        }
        placed.insert(0, boulder);
        let meshed =
            compose("showcase:test", None, &placed, &gallery_eyes(200.0)).expect("the rest draws");
        let parts: Vec<&str> = meshed
            .building
            .recipe()
            .instances
            .iter()
            .map(|instance| instance.part.as_str())
            .collect();
        assert!(
            !parts.iter().any(|part| part.contains("near-boulder")),
            "the boulder draws nothing past 50 m: {parts:?}"
        );
        assert_eq!(parts.len(), placed.len() - 1, "{parts:?}");

        let nothing = compose("showcase:test", None, &placed[..1], &gallery_eyes(200.0));
        assert!(nothing.is_err(), "a scene that draws nothing says so");
    }
}
