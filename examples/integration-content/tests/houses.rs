//! The settlement's houses and its adobe cottage: four houses that differ,
//! furnished by the kind of each room, no window that paints a made-up room
//! near, ivy that keeps off its walls and out of its openings, a cottage you
//! can walk into, and what each house costs to cook.
//!
//! Every test but the cost test generates and meshes; the cost test cooks
//! the four houses and is ignored, so run it in release.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test over the settlement's own buildings, where a failure is the test failing"
)]
use std::collections::BTreeSet;
use std::sync::OnceLock;

use ashlar::furnish::{Placed, RoomKind};
use ashlar::glam::DVec3;
use ashlar::layout::HouseSize;
use ashlar::roof::RoofSpec;
use ashlar::{Building, CookedBuilding, LodPolicy, MaterialLibrary};
use ashlar_content::Content;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_organic::ivy::LEAF_CLEARANCE;
use ashlar_organic::{IvyHost, grow_ivy};
use integration_content::houses::{self, House, IvyPlan, SITES};
use integration_content::{kit, materials, structures_of};

/// The four houses, generated and furnished once for every test here.
fn built() -> &'static [House] {
    static HOUSES: OnceLock<Vec<House>> = OnceLock::new();
    HOUSES.get_or_init(|| houses::houses().expect("the houses generate"))
}

/// What a house looks like from the street, for telling two apart.
fn looks(house: &House) -> [String; 4] {
    let family = format!("{:?}", sized(house.site.id));
    let roof = match &house.spec.roof {
        RoofSpec::Hip { .. } => "hip",
        RoofSpec::Gable { .. } => "gable",
        RoofSpec::Mansard { .. } => "mansard",
    };
    [
        family,
        house.spec.storeys.len().to_string(),
        roof.to_owned(),
        house.spec.materials["facade"].clone(),
    ]
}

/// The size of the village house called `id`.
fn sized(id: &str) -> HouseSize {
    ashlar_showcase::parametric::VILLAGE
        .into_iter()
        .find(|(name, ..)| *name == id)
        .map(|(_, size, _)| size)
        .unwrap()
}

#[test]
fn the_houses_differ() {
    let houses = built();
    assert_eq!(houses.len(), 4);
    for (i, a) in houses.iter().enumerate() {
        for b in &houses[i + 1..] {
            let (la, lb) = (looks(a), looks(b));
            let differ = la.iter().zip(&lb).filter(|(x, y)| x != y).count();
            assert!(
                differ >= 3,
                "{} {la:?} and {} {lb:?} differ in {differ} of footprint, storeys, roof and \
                 facade",
                a.site.id,
                b.site.id
            );
        }
        // Each house generated the roof it asked for.
        assert_eq!(
            a.generated.report.roof_fallback, None,
            "{}'s roof fell back",
            a.site.id
        );
    }
}

/// The items one room was given.
fn items(placed: &[Placed]) -> BTreeSet<&str> {
    placed.iter().map(|p| p.item.as_str()).collect()
}

#[test]
fn every_house_room_is_furnished_by_its_kind() {
    for house in built() {
        let report = &house.generated.report;
        assert_eq!(house.furnished.rooms.len(), report.rooms.len());
        for room in &house.furnished.rooms {
            let kind = report
                .rooms
                .iter()
                .find(|r| r.id == room.id)
                .map(|r| r.kind)
                .unwrap();
            let have = items(&room.placed);
            let at = format!("{}/{} ({kind:?}) has {have:?}", house.site.id, room.id);
            assert!(
                room.missing.is_empty(),
                "{at} and misses {:?}",
                room.missing
            );
            assert!(have.contains("pendant"), "{at}: no pendant");
            let wanted = match kind {
                RoomKind::Kitchen => Some("range"),
                RoomKind::Bedroom => Some("bed"),
                RoomKind::Hall => Some("bench-pegs"),
                _ => None,
            };
            if let Some(item) = wanted {
                assert!(have.contains(item), "{at}: no {item}");
            }
        }
    }
}

/// The definition every slot of `building` binds at level 0, element by
/// element, as `instance/element`.
fn level_zero_bindings<'a>(
    building: &Building,
    library: &'a MaterialLibrary,
) -> Vec<(String, &'a ashlar::MaterialDefinition)> {
    let ladder = LodPolicy::ladder();
    let near = building.simplified(&ladder[0]).unwrap().unwrap();
    let recipe = near.recipe();
    let mut found = Vec::new();
    for instance in &recipe.instances {
        let part = near.part(&instance.part).unwrap();
        for element in &part.elements {
            let slot = &element.material_slot;
            let binding = instance
                .materials
                .get(slot)
                .or_else(|| recipe.materials.get(slot))
                .unwrap_or_else(|| panic!("{slot} is bound"));
            let definition = library
                .materials
                .get(&binding.material)
                .unwrap_or_else(|| panic!("{} is in the library", binding.material));
            found.push((format!("{}/{}", instance.id, element.id), definition));
        }
    }
    found
}

#[test]
fn no_near_pane_is_interior_mapped() {
    let (_, library) = materials();
    let world = ashlar_world::generate_world(&integration_content::settlement::spec()).unwrap();
    let structures = structures_of(built(), &world).unwrap();
    let mut panes = 0;
    for (key, building) in &structures.buildings {
        if building.rooms().is_empty() {
            continue;
        }
        for (element, definition) in level_zero_bindings(building, &library) {
            assert!(
                definition.interior_mapping.is_none(),
                "{key}: {element} paints a made-up room at level 0"
            );
            panes += usize::from(definition.glazing.is_some());
        }
    }
    // The cottage's casements, the keep's lights, the green's two windows and
    // every house window are clear glass near.
    assert!(panes > 40, "only {panes} glazed elements at level 0");
}

/// The six axis directions the inside test casts along.
const AXES: [DVec3; 6] = [
    DVec3::X,
    DVec3::NEG_X,
    DVec3::Y,
    DVec3::NEG_Y,
    DVec3::Z,
    DVec3::NEG_Z,
];

/// Whether `point` is inside the host: the first face met along at least five
/// of the six axis rays is a back face, as the showcase's ivy test votes.
fn inside(host: &IvyHost, point: DVec3) -> bool {
    AXES.iter()
        .filter(|&&dir| {
            host.hit(point, dir, 30.0)
                .is_some_and(|(_, normal)| normal.dot(dir) > 0.0)
        })
        .count()
        >= 5
}

#[test]
fn the_ivy_conforms_to_its_houses() {
    let mut grown = 0;
    for house in built() {
        let Some((spec, host)) = house.ivy_spec().unwrap() else {
            assert_eq!(house.site.ivy, IvyPlan::None);
            continue;
        };
        let wanted = match house.site.ivy {
            IvyPlan::WestEnd { roots } => roots,
            IvyPlan::FrontCorners { per_corner } => 2 * per_corner,
            IvyPlan::None => 0,
        };
        assert_eq!(
            spec.roots.len(),
            wanted,
            "{}: roots {:?}",
            house.site.id,
            spec.roots
        );
        // Ivy starts on the ground, not on the footing under it.
        assert!(
            spec.roots.iter().all(|root| root[1] >= 0.0),
            "{}: a root under the ground, {:?}",
            house.site.id,
            spec.roots
        );
        let ivy = grow_ivy(&spec, &host).unwrap();
        let mut failures = Vec::new();
        let mut leaves = 0;
        for (level_index, level) in ivy.levels.iter().enumerate() {
            for piece in &level.pieces {
                let leaf = piece.material == spec.leaf_material;
                let least = if leaf { LEAF_CLEARANCE - 0.001 } else { 0.004 };
                for &v in &piece.mesh.positions {
                    leaves += usize::from(leaf && level_index == 0);
                    if host.keep_out().iter().any(|keep| keep.contains(v)) {
                        failures.push(format!("level {level_index}: {v:?} in a keep-out"));
                    }
                    let clearance = host.clearance(v, 0.02);
                    if clearance < least {
                        failures.push(format!(
                            "level {level_index}: {v:?} {clearance:.4} m from the house"
                        ));
                    }
                    if inside(&host, v) {
                        failures.push(format!("level {level_index}: {v:?} inside the house"));
                    }
                }
            }
        }
        let first: Vec<&String> = failures.iter().take(10).collect();
        assert!(
            failures.is_empty(),
            "{}: {} failures, the first {first:#?}",
            house.site.id,
            failures.len()
        );
        assert!(leaves > 500, "{}: {leaves} leaf vertices", house.site.id);
        grown += 1;
    }
    assert_eq!(grown, 2, "two houses carry ivy");
}

/// The green's lamp post burns as warm as the lamps indoors: its head glows red over blue,
/// as `the_lamps_glow_warm` holds the household's.
#[test]
fn the_green_s_lamp_post_glows_warm() {
    let green = kit::village().unwrap();
    let (_, library) = materials();
    let key = green.material("lamp", "light").expect("the lamp's head");
    let [r, g, b] = library.materials[key].emissive;
    assert!(
        r > 0.0 && b / r <= 0.3 && g / r <= 0.5,
        "the lamp's head wears {key}, which glows {:?}",
        [r, g, b]
    );
}

#[test]
fn the_adobe_cottage_has_a_collider_per_wall_and_none_in_its_doorway() {
    let green = kit::village().unwrap();
    let meshed = mesh_building(&green, &ManifoldMesher::default()).unwrap();
    let colliders = meshed.colliders();
    let cottage: Vec<_> = colliders
        .iter()
        .filter(|c| c.instance == "cottage")
        .collect();
    let (x, z, turn, _) = kit::COTTAGE;
    let place = ashlar::Pose::at([x, 0.0, z]).rotated(ashlar::glam::DQuat::from_rotation_y(turn));
    let inside = |solid: &ashlar::ConvexSolid, local: [f64; 3]| {
        // Every proxy here is a posed box: inside is inside its local bounds.
        let back = place.inverse();
        let points: Vec<DVec3> = solid
            .vertices
            .iter()
            .map(|&v| back.transform_point(v))
            .collect();
        let low = points.iter().copied().fold(DVec3::INFINITY, DVec3::min);
        let high = points.iter().copied().fold(DVec3::NEG_INFINITY, DVec3::max);
        let p = DVec3::from(local);
        p.cmpge(low).all() && p.cmple(high).all()
    };
    // Half a metre inside the doorway, a metre up.
    let doorway = [kit::DOOR[0], 1.0, 0.5];
    let blocking: Vec<&str> = cottage
        .iter()
        .filter(|c| inside(&c.solid, doorway))
        .map(|c| c.element.as_str())
        .collect();
    assert!(blocking.is_empty(), "{blocking:?} stand in the doorway");
    // And in the doorway itself, in the wall's thickness.
    let threshold = [kit::DOOR[0], 1.0, 0.15];
    assert!(
        !cottage.iter().any(|c| inside(&c.solid, threshold)),
        "a static proxy fills the doorway"
    );
    // The threshold stone under the door is solid, so the walker steps onto
    // it and not into it from the ground.
    let stone = [kit::DOOR[0], 0.1, 0.15];
    assert!(
        cottage.iter().any(|c| inside(&c.solid, stone)),
        "the threshold under the door has no collider"
    );
    // Each of the four walls has a collider of its own: a point in the middle
    // of each wall's thickness, at 1.5 m, is in one.
    for (wall, point) in [
        ("back", [3.0, 1.5, 4.85]),
        ("west", [0.15, 1.5, 2.5]),
        ("east", [5.85, 1.5, 2.5]),
        ("front, beside the door", [2.25, 1.5, 0.15]),
        ("front, under a window", [1.4, 0.5, 0.15]),
    ] {
        assert!(
            cottage.iter().any(|c| inside(&c.solid, point)),
            "the {wall} wall has no collider"
        );
    }
    // The door's leaf is on its joint, not among the static proxies.
    assert!(!cottage.iter().any(|c| c.element == "leaf-door"));
    assert!(meshed.building.recipe().parts.iter().any(|part| {
        part.joints
            .iter()
            .any(|joint| joint.id == "door" && joint.closes == ["door".to_owned()])
    }));
    // The room lists the door and both windows.
    let room = &meshed.building.rooms()[0];
    assert_eq!(room.id, kit::ROOM);
    for portal in ["door", "window-west", "window-east"] {
        assert!(room.portals.iter().any(|p| p == portal), "{portal}");
    }
}

/// Every room's ceiling but the stair's has a proxy, so a jump cannot carry
/// the walker into the roof, and no proxy reaches outside its house: the box
/// round a chamfered room's ceiling stood a metre out past the chamfer.
#[test]
fn every_ceiling_proxy_stays_inside_its_house() {
    for house in built() {
        let meshed = mesh_building(&house.building, &ManifoldMesher::default()).unwrap();
        let footprint = &house.spec.footprint;
        let mut ceilings = 0;
        for collider in meshed.colliders().iter().filter(|c| c.element == "ceiling") {
            ceilings += 1;
            for v in &collider.solid.vertices {
                let p = ashlar::glam::DVec2::new(v.x, v.z);
                // The footprint is the walls' outer face; a ceiling stops at
                // their inner one.
                assert!(
                    footprint.contains(p),
                    "{}: {}'s ceiling proxy reaches outside the house at {p}",
                    house.site.id,
                    collider.instance
                );
            }
        }
        let rooms = house
            .generated
            .report
            .rooms
            .iter()
            .filter(|room| room.kind != RoomKind::Stair)
            .count();
        assert_eq!(
            ceilings, rooms,
            "{}: a ceiling proxy per room but the stair's",
            house.site.id
        );
    }
}

/// The stack placements of a house's building: each `:chimney-` placement's
/// id and pose.
fn stack_placements(building: &Building) -> Vec<(&str, ashlar::Pose)> {
    building
        .recipe()
        .instances
        .iter()
        .filter(|instance| instance.id.contains(":chimney-"))
        .map(|instance| (instance.id.as_str(), instance.pose))
        .collect()
}

/// Plan distance between two points, `[x, z]` of each.
fn plan_distance(a: DVec3, b: DVec3) -> f64 {
    (a.x - b.x).hypot(a.z - b.z)
}

/// Every hearth and range has a stack over it, found the way a game finds it:
/// a `:chimney-` placement in the cooked building, within 0.35 m in plan of
/// the middle of the fire's breast. The breast is read from its own proxy,
/// not from the rule that placed the stack. Two fires may share one stack
/// within [`houses::SHARED_FLUE`], and then the stack says it serves both.
#[test]
fn every_fire_of_every_house_has_a_stack_over_it() {
    let mut failures = Vec::new();
    for house in built() {
        let meshed = mesh_building(&house.building, &ManifoldMesher::default()).unwrap();
        let stacks = stack_placements(&house.building);
        assert!(!stacks.is_empty(), "{} has no stack", house.site.id);
        let mut fires = 0;
        for collider in meshed.colliders() {
            let is_fire = collider.element == "breast"
                && (collider.instance.contains("-hearth-")
                    || collider.instance.contains("-range-"));
            if !is_fire {
                continue;
            }
            fires += 1;
            let low = collider
                .solid
                .vertices
                .iter()
                .copied()
                .fold(DVec3::INFINITY, DVec3::min);
            let high = collider
                .solid
                .vertices
                .iter()
                .copied()
                .fold(DVec3::NEG_INFINITY, DVec3::max);
            let middle = 0.5 * (low + high);
            let Some((id, distance)) = stacks
                .iter()
                .map(|(id, pose)| (*id, plan_distance(pose.translation, middle)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            let shared = house
                .stacks
                .iter()
                .find(|stack| stack.id == id)
                .is_some_and(|stack| {
                    stack.fires.len() > 1 && stack.fires.contains(&collider.instance)
                });
            if !(distance <= 0.35 || (shared && distance <= houses::SHARED_FLUE)) {
                failures.push(format!(
                    "{}: {}'s nearest stack {id} is {distance:.2} m off",
                    house.site.id, collider.instance
                ));
            }
        }
        // A living room's hearth and a kitchen's range in every house.
        assert!(fires >= 2, "{}: {fires} fires", house.site.id);
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Each stack stands through its roof and not into the house under it. Cast
/// straight down onto the house meshed without its stacks, the roof under a
/// stack's middle is a metre, give or take 0.15 m, under the cap's top, and
/// the shaft's foot is at least 0.3 m under that surface. Under each of the
/// shaft's corners the roof is above the foot too, so no gap shows under a
/// downhill face, and the foot stays above the top of the walls, so it never
/// reaches into a room.
#[test]
fn every_stack_stands_through_its_roof() {
    let mut failures = Vec::new();
    for house in built() {
        let bare = mesh_building(&house.generated.building, &ManifoldMesher::default()).unwrap();
        let roof_at = |x: f64, z: f64| {
            bare.pick_ray(DVec3::new(x, 60.0, z), DVec3::NEG_Y)
                .map(|hit| hit.point.y)
        };
        let eave = house
            .building
            .recipe()
            .instances
            .iter()
            .find(|instance| instance.id == "roof")
            .unwrap()
            .pose
            .translation
            .y;
        for (id, pose) in stack_placements(&house.building) {
            let part = house.building.part(id).unwrap();
            let shaft = part.elements.iter().find(|e| e.id == "stack").unwrap();
            let [low, high] = shaft.geometry.bounds().unwrap();
            let foot = pose.translation.y + low.y;
            let top = pose.translation;
            let Some(roof) = roof_at(top.x, top.z) else {
                failures.push(format!("{id}: no roof under its middle"));
                continue;
            };
            let under = top.y - roof;
            if !(0.85..=1.15).contains(&under) {
                failures.push(format!(
                    "{id}: the roof is {under:.3} m under the cap's top"
                ));
            }
            if roof - foot < 0.3 {
                failures.push(format!(
                    "{id}: the foot is {:.3} m under the roof",
                    roof - foot
                ));
            }
            for (x, z) in [
                (low.x, low.z),
                (high.x, low.z),
                (high.x, high.z),
                (low.x, high.z),
            ] {
                let corner = roof_at(top.x + x, top.z + z);
                if corner.is_none_or(|y| y <= foot) {
                    failures.push(format!(
                        "{id}: the roof under [{x}, {z}] is {corner:?}, the foot {foot:.3}"
                    ));
                }
            }
            if foot <= eave {
                failures.push(format!(
                    "{id}: the foot {foot:.3} is under the eave at {eave:.3}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The dressed and furnished houses with their stacks mesh with no coplanar
/// overlap, unfiltered, as `ashlar-manifold`'s generated-building test holds
/// for houses without stacks.
#[test]
fn the_houses_with_stacks_fight_nothing_for_depth() {
    let mut wrong = Vec::new();
    for house in built() {
        assert!(!house.stacks.is_empty(), "{} has no stack", house.site.id);
        let meshed = mesh_building(&house.building, &ManifoldMesher::default()).unwrap();
        for overlap in meshed.coplanar_overlaps() {
            wrong.push(format!(
                "{}: {} ({}) and {} ({}) share {:.5} m^2 at {:.3}",
                house.site.id,
                overlap.first,
                overlap.first_binding.material,
                overlap.second,
                overlap.second_binding.material,
                overlap.area,
                overlap.point
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `building` without its chimney stacks, for weighing what they cost.
fn without_stacks(building: &Building) -> Building {
    let mut recipe = building.clone().into_recipe();
    recipe
        .instances
        .retain(|instance| !instance.id.contains(":chimney-"));
    recipe.parts.retain(|part| !part.id.contains(":chimney-"));
    recipe.build().unwrap()
}

/// What one cooked house costs: pieces near and far, joints, level-0
/// triangles and bytes.
#[derive(Debug)]
struct Cost {
    near: usize,
    far: usize,
    joints: usize,
    triangles: usize,
    bytes: usize,
}

/// A far chunk spawns the levels drawn past this many metres: the load
/// distance less the far ring's 20 m overhang.
const FAR_FILTER: f32 = 80.0;

fn cost(cooked: &CookedBuilding, bytes: usize) -> Cost {
    let pieces = |level: usize| cooked.pieces(level).count();
    let far = (0..cooked.levels.len())
        .filter(|&level| {
            cooked.levels[level]
                .until
                .is_none_or(|until| until > FAR_FILTER)
        })
        .map(pieces)
        .sum();
    Cost {
        near: (0..cooked.levels.len()).map(pieces).sum(),
        far,
        joints: cooked.joints.len(),
        triangles: cooked.triangles()[0],
        bytes,
    }
}

#[test]
#[ignore = "cooks the four houses; run in release"]
fn each_house_costs_what_the_design_allows() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("integration-houses");
    let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/integration-content/cache");
    let content = Content::new(&root)
        .threads(std::num::NonZeroUsize::new(3))
        .cache(Some(cache));
    let ladder = LodPolicy::ladder();
    let mut over = Vec::new();
    for house in built() {
        let cook = |name: &str, building: &Building| {
            let path = format!("{name}.ashlar");
            let written = content
                .write_building_with_props(&path, building, &ladder, &house.props().unwrap())
                .unwrap();
            let cooked = CookedBuilding::read(&std::fs::read(root.join(&path)).unwrap()).unwrap();
            let levels: Vec<usize> = (0..cooked.levels.len())
                .map(|level| cooked.pieces(level).count())
                .collect();
            (cost(&cooked, written.bytes), levels)
        };
        let (cost, levels) = cook(house.site.id, &house.building);
        let (bare, bare_levels) = cook(
            &format!("{}-bare", house.site.id),
            &without_stacks(&house.building),
        );
        println!("{}: {cost:?}, without its stacks {bare:?}", house.site.id);
        // Each stack is a shaft and a cap, unioned with the roof, so it may
        // add at most two pieces to any level.
        let stacks = house.stacks.len();
        assert_eq!(levels.len(), bare_levels.len());
        for (level, (with, without)) in levels.iter().zip(&bare_levels).enumerate() {
            assert!(
                *with <= without + 2 * stacks,
                "{}'s {stacks} stacks add {} pieces to level {level}",
                house.site.id,
                with.saturating_sub(*without)
            );
        }
        // The design's ceilings were 220 near, 55 far and 900 KB. The
        // generator merges each storey's trim into its batches (frames,
        // sills, stools, curtains, shutters, baseboards, casings, ceilings
        // and cornices), which took the four from 390 to 447 near down to 118
        // to 284. What is left on its own is the glass, which is drawn
        // blended, the leaves on their joints, the far panes and plain
        // frames that stand in from level 1, the stair's 20 pieces and the
        // roof's. The farmhouse measured 219 near and 67 far, the stone house
        // 284 and 92 and, with its ivy, 1.12 MB, the mansard brick house 274
        // and 104. Dressed with things, the stone house measured 342 near,
        // 96 far, 7 joints (its foot chest's lid among them), 131,360
        // level-0 triangles and 2.59 MB, and the brick house 103 far; most of
        // the triangles are the beds' cloth and the merged books on the
        // shelves. These ceilings are the worst of them and a tenth more, and
        // then two pieces a level for each chimney stack. The things design
        // asked for 2.2 MB a house beside 160,000 triangles, which a house at
        // 20 bytes a triangle cannot meet; the bytes follow the triangles.
        // Populated, each house carries its floors', walls' and contents'
        // set dressing merged into its rooms (sacks, shelves of crocks,
        // pictures, tools on a rack) and a cupboard's doors on hinges, so the
        // populate design raised the ceilings on purpose: 460 near, 14
        // joints, 175,000 level-0 triangles and 3.3 MB. The far ceiling
        // stays, since set dressing goes with the house's level 1. The
        // catalogue's barrels, crates and candles are the families' at
        // `detail = merged`, since they union into the storey: the stone
        // house measured 391 near, 96 far, 7 joints, 154,623 triangles and
        // 3,258,286 bytes. The populate tuning dressed every room's free
        // floor, wall and sills and raised the bytes by a quarter, the most
        // it allowed: the stone house, eight rooms at its household's own
        // density, measured 424 near, 96 far, 7 joints, 175,463 triangles and
        // 4,099,352 bytes, the brick house 136,387 and 3,329,573. A set
        // dressing triangle costs more bytes than a wall's, about 30, so the
        // bytes bind first: 4,125,000 is the quarter over 3.3 MB the tuning
        // was allowed, and the triangles' ceiling is the stone house's and a
        // little.
        if cost.near > 460 + 2 * stacks * levels.len()
            || cost.far > 113 + 2 * stacks * levels.len()
            || cost.joints > 14
            || cost.triangles > 180_000
            || cost.bytes > 4_125_000
        {
            over.push((house.site.id, cost));
        }
    }
    std::fs::remove_dir_all(&root).ok();
    assert!(over.is_empty(), "over the design's ceilings: {over:#?}");
}

#[test]
fn every_site_is_a_village_house_in_its_own_palette() {
    let ids: Vec<&str> = SITES.iter().map(|site| site.id).collect();
    let village: Vec<&str> = ashlar_showcase::parametric::VILLAGE
        .iter()
        .map(|(name, ..)| *name)
        .collect();
    assert_eq!(ids, village);
    let facades: BTreeSet<&String> = built()
        .iter()
        .map(|h| &h.spec.materials["facade"])
        .collect();
    assert_eq!(facades.len(), 4, "{facades:?}");
}

#[test]
fn the_views_are_where_the_plans_put_them_and_clear_of_furniture() {
    use integration_content::settlement::{GREEN, Plot};
    let (x, z, turn, _) = kit::COTTAGE;
    let green = Plot {
        centre: [GREEN[0] + x, GREEN[1] + z],
        yaw: turn,
        offset: [0.0, 0.0],
    };
    for view in houses::VIEWS {
        let house = built().iter().find(|house| house.site.id == view.house);
        let plot = house.map_or(green, |house| house.plot);
        for (plan, world, what) in [
            (view.plan_at, view.at, "at"),
            (view.plan_towards, view.towards, "towards"),
        ] {
            let placed = plot.plan_point(plan[0], plan[1]);
            assert!(
                (placed[0] - world[0]).abs() < 2e-3 && (placed[1] - world[1]).abs() < 2e-3,
                "{}: {what} is {placed:?}, written {world:?}",
                view.name
            );
        }
        // A view inside a house stands 0.3 m, the walker's radius, clear of
        // every piece of furniture on its storey but the flat ones, and of
        // every thing the game put on a floor by hand.
        let Some(house) = house else { continue };
        let floor = 2.9 * f64::from(view.storey);
        let kit = ashlar_showcase::things::kit(ashlar_showcase::things::Style::Village);
        let by_hand: Vec<(String, [[f64; 2]; 4], f64)> = house
            .placements
            .iter()
            .filter(|placement| placement.host.is_none())
            .map(|placement| {
                let [across, _, deep] = kit
                    .get(&placement.family)
                    .expect("a family of the kit")
                    .footprint(&placement.request);
                let corner = |x: f64, z: f64| {
                    let at = placement.pose.transform_point(DVec3::new(x, 0.0, z));
                    [at.x, at.z]
                };
                let half = 0.5 * across;
                (
                    placement.id.as_str().to_owned(),
                    [
                        corner(-half, 0.0),
                        corner(half, 0.0),
                        corner(half, deep),
                        corner(-half, deep),
                    ],
                    placement.pose.translation.y,
                )
            })
            .collect();
        for room in &house.furnished.rooms {
            let placed_here = room
                .placed
                .iter()
                .filter(|placed| placed.item != "rug")
                .map(|placed| {
                    (
                        format!("{}'s {}", room.id, placed.item),
                        placed.footprint,
                        placed.pose.translation.y,
                    )
                });
            let hand_here = by_hand
                .iter()
                .filter(|(id, ..)| id.starts_with(&room.id))
                .cloned();
            for (what, footprint, height) in placed_here.chain(hand_here) {
                if (height - floor).abs() > 1.0 {
                    continue;
                }
                let low = footprint
                    .iter()
                    .fold([f64::INFINITY; 2], |m, c| [m[0].min(c[0]), m[1].min(c[1])]);
                let high = footprint.iter().fold([f64::NEG_INFINITY; 2], |m, c| {
                    [m[0].max(c[0]), m[1].max(c[1])]
                });
                let [px, pz] = view.plan_at;
                let gap = ((low[0] - px).max(px - high[0]).max(0.0))
                    .hypot((low[1] - pz).max(pz - high[1]).max(0.0));
                assert!(
                    gap >= 0.3 || what.ends_with(" pendant"),
                    "{}: {:.2} m from {what}",
                    view.name,
                    gap,
                );
            }
        }
    }
}

/// Whether a ray straight down from `origin` meets the triangle within `reach`.
#[allow(
    clippy::many_single_char_names,
    reason = "a triangle's corners and barycentrics read best in their letters"
)]
fn down_hit(t: &[ashlar::glam::Vec3; 3], origin: DVec3, reach: f64) -> bool {
    let [a, b, c] = t.map(ashlar::glam::Vec3::as_dvec3);
    // Barycentric test in plan, then the height of the plane there.
    let d = (b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z);
    if d.abs() < 1e-12 {
        return false;
    }
    let u = ((origin.x - a.x) * (c.z - a.z) - (c.x - a.x) * (origin.z - a.z)) / d;
    let v = ((b.x - a.x) * (origin.z - a.z) - (origin.x - a.x) * (b.z - a.z)) / d;
    if u < 0.0 || v < 0.0 || u + v > 1.0 {
        return false;
    }
    let y = a.y + u * (b.y - a.y) + v * (c.y - a.y);
    y <= origin.y && origin.y - y <= reach
}

/// The stair core of every two-storey house has a floor under its flights on the ground
/// storey: a ray cast down from 10 cm over the finished floor, anywhere on a 25 cm grid inside
/// the core's room line, meets a face of the house within 2 cm of the floor, so no ground
/// shows beside the foot of the stair.
#[test]
fn the_stair_core_has_a_floor_on_the_ground_storey() {
    let mut missed = Vec::new();
    for house in built() {
        let Some(core) = house
            .generated
            .report
            .rooms
            .iter()
            .find(|r| r.id == "stair-0")
        else {
            continue;
        };
        let meshed =
            mesh_building(&house.building, &ManifoldMesher::default()).expect("the house meshes");
        let mut triangles = Vec::new();
        for piece in meshed.pieces() {
            ashlar::occlusion::append_world_triangles(piece.mesh, piece.pose, &mut triangles);
        }
        let (lo, hi) = core.ring.iter().fold(
            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
            |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            },
        );
        let mut probes = 0;
        let mut x = lo[0] + 0.15;
        while x < hi[0] - 0.15 {
            let mut z = lo[1] + 0.15;
            while z < hi[1] - 0.15 {
                probes += 1;
                let origin = DVec3::new(x, core.floor + 0.10, z);
                if !triangles.iter().any(|t| down_hit(t, origin, 0.12)) {
                    missed.push(format!("{} at [{x:.2}, {z:.2}]", house.site.id));
                }
                z += 0.25;
            }
            x += 0.25;
        }
        assert!(probes > 40, "{}: {probes} probes", house.site.id);
    }
    assert!(missed.is_empty(), "no floor under\n{}", missed.join("\n"));
}

/// The ids of the rules that placed something in `house`: the part of a
/// placement's id between its last `/` before the `#` and the `#`.
fn rules_placed(house: &House) -> BTreeSet<String> {
    house
        .placements
        .iter()
        .filter_map(|placement| {
            let (path, _) = placement.id.as_str().rsplit_once('#')?;
            Some(path.rsplit('/').next()?.to_owned())
        })
        .collect()
}

#[test]
fn each_site_dresses_as_its_household() {
    let wooden = |house: &House| {
        house.placements.iter().any(|placement| {
            placement.family == "village:cup"
                && placement.request.params.get("ware")
                    == Some(&ashlar_things::Value::Choice("wood".into()))
        })
    };
    for house in built() {
        let (occupation, wealth, tidiness) = house.site.household;
        assert_eq!(house.household.occupation, occupation, "{}", house.site.id);
        assert!((house.household.wealth - wealth).abs() < 1e-12);
        assert!((house.household.tidiness - tidiness).abs() < 1e-12);
        let placed = rules_placed(house);
        let at = format!("{} ({occupation}) placed by {placed:?}", house.site.id);
        match occupation {
            "weaver" => assert!(placed.contains("weaver-wheel"), "{at}"),
            "smallholder" => {
                assert!(wooden(house), "{at}: no wooden cup in a poor house");
            }
            "clerk" => {
                assert!(placed.contains("wall-picture"), "{at}: no picture");
                assert!(!wooden(house), "{at}: a wooden cup in a rich house");
            }
            "baker" => assert!(!wooden(house), "{at}"),
            other => panic!("{} has no household rule for {other}", house.site.id),
        }
        // Every house is dressed past its furniture: on its floors or walls.
        assert!(
            house.placements.iter().any(|placement| {
                let id = placement.id.as_str();
                id.contains("/floor/") || id.contains("/wall/")
            }),
            "{at}: nothing on a floor or a wall"
        );
    }
}

#[test]
fn every_room_is_walkable_with_its_things() {
    // `House::new` refuses a house a room of which is cut in two; this holds
    // it again from what the house kept, foot chests and all.
    for house in built() {
        let kit = ashlar_showcase::things::rules::household_kit(
            ashlar_showcase::things::Style::Village,
            &house.household,
        );
        let rooms = houses::rooms(house);
        let mut walked = 0;
        for room in &rooms {
            let Some(furnished) = house.furnished.rooms.iter().find(|each| each.id == room.id)
            else {
                continue;
            };
            ashlar_things::walkable(
                room,
                furnished,
                &house.furnished.parts,
                &house.placements,
                &kit,
                houses::WALKER[0],
                houses::WALKER[1],
            )
            .unwrap_or_else(|error| panic!("{}: {error}", house.site.id));
            walked += 1;
        }
        assert!(walked >= 4, "{} walked {walked} rooms", house.site.id);
    }
}

#[test]
fn no_thing_passes_into_a_wall_or_another_thing() {
    for house in built() {
        let kit = ashlar_showcase::things::rules::household_kit(
            ashlar_showcase::things::Style::Village,
            &house.household,
        );
        let pairs = ashlar_things::overlaps(&house.placements, &kit, 0.002);
        assert!(pairs.is_empty(), "{}: {pairs:?}", house.site.id);
        let walled =
            ashlar_things::outside_rooms(&house.placements, &houses::rooms(house), &kit, 0.005);
        assert!(walled.is_empty(), "{}: {walled:?}", house.site.id);
    }
}
