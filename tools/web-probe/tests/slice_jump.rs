//! The template game's jump against the cooked settlement: no roof is within
//! a jump of anything a walker can stand on.
//!
//! A walker jumps `jump_height` and may step up one riser before it lands, so
//! the highest top it can reach is `jump_height + step_height` over whatever
//! it stands on. A roof is not meant to be walked on, so for every roof its
//! lowest point has to be farther than that, and a little more, over every
//! surface a walker could stand on within a metre of it. When this fails the
//! content has put a crate, a wall or a porch rail under an eave, and the
//! message says which roof and which top.
//!
//! "Could stand on" is checked, not assumed. A roof is no top, since one
//! reached only from another roof is unreachable when every roof is. A top
//! needs a walker's height clear above it and no roof over it, which leaves
//! out a window sill under its lintel and a shelf in a garret. And it needs a
//! way on: terrain, or something below it within a jump. That last rule
//! looks one level down, not up a whole climb, so the keep's wall walk, with
//! no stair to it, is left out, as it should be; a floor reached by a long
//! stair would count only near the stair.
//!
//! The collision world is built as `slice_walk.rs` builds it, every chunk's
//! terrain and props, every structure at its placement and every loose thing
//! at its own, with joints at their `initial` position. The loader is a copy
//! of that file's.
//!
//! It is `#[ignore]`d and meant for a release build: it reads the settlement
//! `slice-stats` cooked under `target/budgets/slice/assets` when it is there,
//! and cooks its own under `target/web-probe/slice-walk/assets` when it is
//! not. `just slice-check` runs it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a test over cooked files, where a failure is the test failing, in renderer \
              coordinates"
)]
use std::{
    collections::BTreeMap,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ashlar::{CookedBuilding, Pose, world::WorldManifest};
use ashlar_content::Content;
use bevy::math::{Affine3A, Vec3};
use integration_content::CookOptions;
use integration_game::walk::{CollisionWorld, HitKind, RayHit, Shape, WalkerSettings};

fn target() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
}

/// The cooked settlement: its manifest and every file it names, read once.
struct Settlement {
    manifest: WorldManifest,
    files: BTreeMap<String, CookedBuilding>,
}

fn settlement() -> &'static Settlement {
    static COOKED: OnceLock<Settlement> = OnceLock::new();
    COOKED.get_or_init(|| {
        let shared = target().join("budgets/slice/assets");
        let manifest = Path::new(integration_content::WORLD_DIR).join("manifest.world.ron");
        let current = std::fs::read_to_string(shared.join(&manifest))
            .is_ok_and(|text| text.contains("house-baker-yard"));
        let root = if current {
            shared
        } else {
            let own = target().join("web-probe/slice-walk/assets");
            let content = Content::new(&own)
                .threads(NonZeroUsize::new(3))
                .cache(Some(target().join("budgets/slice-cache")));
            integration_content::cook(
                &content,
                &CookOptions {
                    outputs: &[],
                    impostors: false,
                },
            )
            .unwrap();
            own
        };
        let text = std::fs::read_to_string(root.join(&manifest)).unwrap();
        let manifest = ashlar_world::parse_manifest_ron(&text).unwrap();
        let mut files = BTreeMap::new();
        for chunk in &manifest.chunks {
            let paths = std::iter::once(&chunk.terrain_asset).chain(
                chunk
                    .structures
                    .iter()
                    .chain(&chunk.props)
                    .map(|p| &p.asset),
            );
            for path in paths {
                files.entry(path.clone()).or_insert_with(|| {
                    CookedBuilding::read(&std::fs::read(root.join(path)).unwrap()).unwrap()
                });
            }
        }
        // And every loose thing's file the structures name, each read once.
        let things: Vec<String> = files
            .values()
            .flat_map(|cooked| cooked.things.iter().map(|thing| thing.asset.clone()))
            .collect();
        for path in things {
            files.entry(path.clone()).or_insert_with(|| {
                CookedBuilding::read(&std::fs::read(root.join(&path)).unwrap()).unwrap()
            });
        }
        Settlement { manifest, files }
    })
}

fn affine(pose: &Pose, scale: f64) -> Affine3A {
    Affine3A::from_scale_rotation_translation(
        Vec3::splat(scale as f32),
        pose.rotation.as_quat(),
        pose.translation.as_vec3(),
    )
}

/// The file stem of a structure's asset path: `timber-cottage`.
fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".ashlar").unwrap_or(name)
}

/// A roof proxy in the world: whose it is and its points.
struct Roof {
    name: String,
    points: Vec<Vec3>,
}

/// What the test walks among.
struct Scene {
    /// Everything the walker collides with but the roofs, joints at their
    /// `initial`.
    world: CollisionWorld,
    /// The roofs alone.
    covers: CollisionWorld,
    /// Every static proxy whose instance or element names a roof.
    roofs: Vec<Roof>,
    /// The file stem each owner placed.
    names: BTreeMap<u64, String>,
}

fn scene() -> Scene {
    let settlement = settlement();
    let settings = WalkerSettings::default();
    let mut world = CollisionWorld::new();
    let mut covers = CollisionWorld::new();
    let mut roofs = Vec::new();
    let mut names = BTreeMap::new();
    let mut owner = 0;
    for chunk in &settlement.manifest.chunks {
        owner += 1;
        names.insert(owner, stem(&chunk.terrain_asset).to_owned());
        let terrain = &settlement.files[&chunk.terrain_asset];
        world.add_cooked(
            owner,
            terrain,
            affine(&Pose::at(chunk.terrain_translation), 1.0),
            |index| terrain.joints[index].initial,
            settings.soft_sphere,
        );
        for placed in chunk.structures.iter().chain(&chunk.props) {
            owner += 1;
            names.insert(owner, stem(&placed.asset).to_owned());
            let cooked = &settlement.files[&placed.asset];
            let transform = affine(&placed.pose(), placed.scale);
            world.add_cooked(
                owner,
                cooked,
                transform,
                |index| cooked.joints[index].initial,
                settings.soft_sphere,
            );
            // Its loose things: a bucket or a lantern is something to stand
            // on as much as a crate is.
            for thing in &cooked.things {
                owner += 1;
                names.insert(owner, stem(&thing.asset).to_owned());
                let file = &settlement.files[&thing.asset];
                world.add_cooked(
                    owner,
                    file,
                    affine(&placed.pose().compose(thing.pose), placed.scale),
                    |index| file.joints[index].initial,
                    settings.soft_sphere,
                );
            }
            for collider in cooked.colliders() {
                if collider.instance.contains("roof") || collider.element.contains("roof") {
                    // A roof is no top to jump from: one reached only from
                    // another roof is unreachable when every roof is.
                    world.remove_element(owner, &collider.instance, &collider.element);
                    let points: Vec<Vec3> = collider
                        .solid
                        .vertices
                        .iter()
                        .map(|p| transform.transform_point3(p.as_vec3()))
                        .collect();
                    covers.add(owner, Shape::Points(points.clone().into()));
                    roofs.push(Roof {
                        name: format!(
                            "{}/{}/{}",
                            stem(&placed.asset),
                            collider.instance,
                            collider.element
                        ),
                        points,
                    });
                }
            }
        }
    }
    Scene {
        world,
        covers,
        roofs,
        names,
    }
}

/// The grid a roof's surroundings are sampled on, metres.
const SAMPLE: f32 = 0.25;

/// How far around a roof's box a top counts, metres.
const AROUND: f32 = 1.0;

/// How much higher than a walker's reach a roof's lowest point must stand,
/// metres.
const MARGIN: f32 = 0.05;

/// The surface straight below `from` within `depth`, if a walker could stand
/// on it.
///
/// A ray that starts inside something is in a wall. A surface steeper than
/// the walker's steepest ground is not a top. A top with less than a walker's
/// height clear above it, a sill under a lintel, is no place to stand, and a
/// top with a roof over it within a jump, a shelf in a garret, is under that
/// roof and not beside it.
fn top_below(scene: &Scene, from: Vec3, depth: f32, settings: &WalkerSettings) -> Option<RayHit> {
    let reach = settings.jump_height + settings.step_height;
    let hit = scene.world.cast_ray(from, Vec3::NEG_Y, depth)?;
    let above = hit.point + Vec3::Y * 0.05;
    let stands = hit.distance > 0.01
        && hit.normal.y >= settings.max_slope.cos()
        && scene
            .world
            .cast_ray(above, Vec3::Y, settings.height)
            .is_none()
        && scene
            .covers
            .cast_ray(above, Vec3::Y, reach + settings.height)
            .is_none();
    stands.then_some(hit)
}

/// Whether a walker could get onto `top` by a jump or a step: it is terrain,
/// or something it could stand on lies below it within a jump and a metre
/// around. One level of that, not the whole climb: a wall walk with no way
/// up is not reached, and a floor reached by a long stair is taken as reached
/// only near the stair. It is an approximation, said plainly.
fn reached(scene: &Scene, top: &RayHit, settings: &WalkerSettings) -> bool {
    if top.kind == HitKind::Terrain {
        return true;
    }
    let reach = settings.jump_height + settings.step_height;
    let mut dx = -AROUND;
    while dx <= AROUND {
        let mut dz = -AROUND;
        while dz <= AROUND {
            let from = top.point + Vec3::new(dx, -0.05, dz);
            if top_below(scene, from, reach, settings).is_some() {
                return true;
            }
            dz += SAMPLE;
        }
        dx += SAMPLE;
    }
    false
}

/// The highest surface a walker could stand on and get onto, within
/// [`AROUND`] of `roof`'s box and below its lowest point. Each sample casts a
/// ray straight down from just under the roof's lowest point.
fn highest_top(scene: &Scene, roof: &Roof, settings: &WalkerSettings) -> Option<RayHit> {
    let low = roof
        .points
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    let (min, max) = roof.points.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(min, max), &p| (min.min(p), max.max(p)),
    );
    let mut tops = Vec::new();
    let mut x = min.x - AROUND;
    while x <= max.x + AROUND {
        let mut z = min.z - AROUND;
        while z <= max.z + AROUND {
            // Under the roof itself is inside the building it covers.
            let under = (min.x..=max.x).contains(&x) && (min.z..=max.z).contains(&z);
            if !under {
                let from = Vec3::new(x, low - 0.02, z);
                let depth = scene
                    .world
                    .ground_at(x, z)
                    .map_or(60.0, |ground| (from.y - ground).max(0.0) + 0.1);
                tops.extend(top_below(scene, from, depth, settings));
            }
            z += SAMPLE;
        }
        x += SAMPLE;
    }
    tops.sort_by(|a, b| b.point.y.total_cmp(&a.point.y));
    let reach = settings.jump_height + settings.step_height;
    tops.into_iter().find(|top| {
        // To stand on the roof a walker's head must clear its lowest point
        // by its own height. A ceiling lower than that over the top stops
        // the jump first: a washstand upstairs is under its own ceiling,
        // not beside the eave of the next slab.
        let start = top.point + Vec3::Y * 0.05;
        let capped = scene
            .world
            .cast_ray(start, Vec3::Y, reach + settings.height)
            .is_some_and(|over| start.y + over.distance < low + settings.height);
        !capped && reached(scene, top, settings)
    })
}

#[test]
#[ignore = "cooks the settlement; run in release with `just slice-check`"]
fn no_roof_is_within_a_jump_of_anything_to_stand_on() {
    let settings = WalkerSettings::default();
    let reach = settings.jump_height + settings.step_height;
    let scene = scene();
    let roofs = &scene.roofs;
    assert!(!roofs.is_empty(), "the settlement has no roofs");
    let mut close = Vec::new();
    let mut nearest = f32::INFINITY;
    for roof in roofs {
        let low = roof
            .points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        let Some(top) = highest_top(&scene, roof, &settings) else {
            continue;
        };
        let gap = low - top.point.y;
        nearest = nearest.min(gap);
        if gap <= reach + MARGIN {
            let what = match (&top.element, scene.names.get(&top.owner)) {
                (Some((instance, element)), Some(name)) => format!("{name}/{instance}/{element}"),
                (None, Some(name)) => format!("{name} ({:?})", top.kind),
                _ => format!("{:?}", top.kind),
            };
            close.push(format!(
                "{}: its lowest point is {gap:.2} m over {what} at {}",
                roof.name, top.point
            ));
        }
    }
    eprintln!(
        "{} roof proxies; the nearest stands {nearest:.2} m over something to stand on, against \
         a reach of {reach:.2} m",
        roofs.len()
    );
    assert!(
        close.is_empty(),
        "roofs within a jump of a top:\n{}",
        close.join("\n")
    );
}
