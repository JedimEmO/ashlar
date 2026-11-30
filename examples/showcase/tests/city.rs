//! The city kit: every piece is a closed solid, every scene builds, meshes and
//! binds, the interiors are rooms a proxy does not fill, and a metropolis is
//! the same city for the same seed.
#![allow(clippy::unwrap_used, reason = "test fixtures")]
mod common;

use std::collections::BTreeMap;

use ashlar::{GeometryMesher, Side};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::{Scene, building, city, library};
use glam::{DVec2, DVec3};

#[test]
fn every_piece_of_the_kit_is_a_closed_solid() {
    let mesher = ManifoldMesher::default();
    for part in city::parts().unwrap() {
        for element in &part.elements {
            let mut mesh = mesher
                .mesh(&element.geometry)
                .unwrap_or_else(|error| panic!("{}/{}: {error}", part.id, element.id));
            mesh.unweld();
            assert!(
                mesh.triangle_count() > 0,
                "{}/{} is empty",
                part.id,
                element.id
            );
            assert!(
                if matches!(element.geometry.shape, ashlar::Shape::SurfaceMesh { .. }) {
                    mesh.is_consistent()
                        && element.standalone
                        && element.collision == ashlar::Collision::None
                } else {
                    common::closed(&mesh, 1e6)
                },
                "{}/{} is not closed",
                part.id,
                element.id
            );
            assert_eq!(
                common::degenerate_triangles(&mesh, 1e6),
                0,
                "{}/{} has triangles with two corners on one point",
                part.id,
                element.id
            );
        }
    }
}

#[test]
fn every_scene_builds_meshes_and_binds_its_slots() {
    let definitions = library::materials();
    for scene in [
        Scene::CityKit,
        Scene::CityBlock,
        Scene::CityTower,
        Scene::CityLandmark,
        Scene::Metropolis,
    ] {
        let started = std::time::Instant::now();
        let building = building(scene).unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        definitions
            .check_for(&building)
            .unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        let meshed = mesh_building(&building, &ManifoldMesher::default())
            .unwrap_or_else(|error| panic!("{scene:?}: {error}"));
        let unique: usize = meshed
            .parts
            .values()
            .flatten()
            .map(|element| element.mesh.triangle_count())
            .sum();
        let recipe = building.recipe();
        println!(
            "{scene:?}: {unique} unique triangles, {} instances, {} rooms, {:.1?}",
            recipe.instances.len(),
            recipe.rooms.len(),
            started.elapsed()
        );
        assert!(unique < 400_000, "{scene:?}: {unique}");
    }
}

#[test]
#[ignore = "an eight by eight city; run it by name to measure it"]
fn the_large_metropolis_builds_and_meshes() {
    let started = std::time::Instant::now();
    let building = building(Scene::MetropolisLarge).unwrap();
    library::materials().check_for(&building).unwrap();
    let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
    let unique: usize = meshed
        .parts
        .values()
        .flatten()
        .map(|element| element.mesh.triangle_count())
        .sum();
    let placed: usize = building
        .recipe()
        .instances
        .iter()
        .map(|instance| {
            meshed.parts.get(&instance.part).map_or(0, |elements| {
                elements
                    .iter()
                    .map(|element| element.mesh.triangle_count())
                    .sum()
            })
        })
        .sum();
    println!(
        "MetropolisLarge: {unique} unique triangles, {placed} drawn, {} instances, {} rooms, {:.1?}",
        building.recipe().instances.len(),
        building.recipe().rooms.len(),
        started.elapsed()
    );
}

/// Whether `point` lies in the X/Z shadow of a triangle.
fn point_in_triangle_xz(point: DVec2, triangle: [DVec3; 3]) -> bool {
    let [a, b, c] = triangle.map(|v| DVec2::new(v.x, v.z));
    let side = |p: DVec2, q: DVec2, r: DVec2| (q - p).perp_dot(r - p);
    let (d1, d2, d3) = (side(a, b, point), side(b, c, point), side(c, a, point));
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

/// Whether an interior face at `level`, facing `up` or down, lies under or
/// over `point` on X/Z.
fn interior_face(meshed: &ashlar::MeshedBuilding, point: DVec2, level: f64, up: bool) -> bool {
    meshed
        .pieces()
        .filter(|piece| piece.side == Side::Interior)
        .any(|piece| {
            piece.mesh.corners().any(|corners| {
                let triangle =
                    corners.map(|index| piece.pose.transform_point(piece.mesh.positions[index]));
                let normal = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]);
                normal.y.abs() > 0.99 * normal.length()
                    && (normal.y > 0.0) == up
                    && triangle.iter().all(|v| (v.y - level).abs() < 1e-4)
                    && point_in_triangle_xz(point, triangle)
            })
        })
}

#[test]
fn every_room_has_an_interior_floor_and_ceiling_and_no_proxy_fills_it() {
    for family in [
        city::Kind::Tower,
        city::Kind::Tenement,
        city::Kind::Landmark,
    ] {
        let building = city::tower_scene(family).unwrap();
        let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
        let colliders = meshed.colliders();
        let rooms = building.rooms();
        assert!(rooms.len() >= 8, "{family:?} has {} rooms", rooms.len());
        for room in rooms {
            let size = DVec3::from_array(room.size);
            let centre = room.pose.transform_point(size / 2.0);
            let floor = room
                .pose
                .transform_point(DVec3::new(size.x / 2.0, 0.0, size.z / 2.0));
            let ceiling = room
                .pose
                .transform_point(DVec3::new(size.x / 2.0, size.y, size.z / 2.0));
            let at = DVec2::new(centre.x, centre.z);
            assert!(
                interior_face(&meshed, at, floor.y, true),
                "{family:?}: {} has no interior floor at {floor}",
                room.id
            );
            assert!(
                interior_face(&meshed, at, ceiling.y, false),
                "{family:?}: {} has no interior ceiling at {ceiling}",
                room.id
            );
            for collider in &colliders {
                let [low, high] = collider.solid.bounds().unwrap();
                let inside =
                    (0..3).all(|axis| low[axis] < centre[axis] && centre[axis] < high[axis]);
                assert!(
                    !inside,
                    "{family:?}: {}/{} fills room {}",
                    collider.instance, collider.element, room.id
                );
            }
            assert!(
                building.room_storey(&room.id).is_some(),
                "{} has a storey",
                room.id
            );
        }
    }
}

#[test]
fn a_metropolis_is_the_same_city_for_the_same_seed() {
    let one = city::metropolis(11, [3, 2]).unwrap();
    let two = city::metropolis(11, [3, 2]).unwrap();
    let other = city::metropolis(12, [3, 2]).unwrap();
    assert_eq!(one.recipe(), two.recipe());
    assert_ne!(one.recipe().instances, other.recipe().instances);
}

#[test]
fn every_piece_scene_builds_and_binds() {
    let definitions = library::materials();
    let names = city::piece_names();
    assert!(names.len() >= 40, "{names:?}");
    for name in names {
        let building = city::piece(&name).unwrap_or_else(|error| panic!("{name}: {error}"));
        definitions
            .check_for(&building)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

/// A lobby's leaves are a part of their own, each on a slider that shuts the
/// entrance, and nothing of the lobby itself stands in the doorway: a leaf
/// slid open leaves it clear.
#[test]
fn glazed_lobby_leaves_slide_and_leave_the_portal_clear_of_static_collision() {
    let parts = city::parts().unwrap();
    let doors = parts
        .iter()
        .find(|part| part.id == "city:lobby-doors")
        .expect("the lobby's doors are a part");
    let leaves: Vec<_> = doors
        .elements
        .iter()
        .filter(|element| element.id.starts_with("door-glass-"))
        .collect();
    assert_eq!(leaves.len(), 2, "a pair of glazed leaves");
    assert_eq!(doors.joints.len(), 2, "a slider each");
    for joint in &doors.joints {
        assert_eq!(joint.closes, ["entrance"], "{}", joint.id);
        assert!(joint.kind.limits().is_some(), "{} slides", joint.id);
    }
    for element in &doors.elements {
        assert!(
            element.joint.is_some(),
            "{} must move with its leaf",
            element.id
        );
    }
    for leaf in &leaves {
        assert_eq!(leaf.material_slot, "glass");
        assert_eq!(leaf.collision, ashlar::Collision::Bounds, "{}", leaf.id);
    }
    let mut checked = 0;
    for part in parts
        .iter()
        .filter(|part| part.elements.iter().any(|element| element.id == "portal"))
    {
        checked += 1;
        assert!(
            part.elements
                .iter()
                .all(|element| !element.id.starts_with("door-")),
            "{} keeps no leaf of its own",
            part.id
        );
        let width = part
            .elements
            .iter()
            .filter_map(|element| element.geometry.bounds())
            .fold(0.0_f64, |width, [_, high]| width.max(high.x));
        let building = city::piece(part.id.strip_prefix("city:").unwrap()).unwrap();
        let meshed = mesh_building(&building, &ManifoldMesher::default()).unwrap();
        // Sample both leaves' walking lanes, through the full surround depth.
        // Testing the published proxies catches a future surround or threshold
        // proxy that would fill the opening.
        for leaf in &leaves {
            let [low, high] = leaf.geometry.bounds().unwrap();
            // The doors stand about the middle of the lobby's front.
            let x = (width / 2.0).round() + f64::midpoint(low.x, high.x);
            for z in [-0.4, 0.0, 0.3, 0.6, 0.9] {
                let point = DVec3::new(x, 1.5, z);
                for proxy in &meshed.part_colliders[&part.id] {
                    let [low, high] = proxy.solid.bounds().unwrap();
                    assert!(
                        !(point.cmpgt(low).all() && point.cmplt(high).all()),
                        "{}/{} blocks the entrance at {point}",
                        part.id,
                        proxy.id
                    );
                }
            }
        }
    }
    assert_eq!(
        checked, 5,
        "every tower family, landmark and tenement lobby"
    );
}

/// The 4 x 4 metropolis draws no more than its budget at any level of detail.
///
/// Detail is cheap to add one part at a time and expensive in a city of five
/// thousand instances, so the drawn totals are held here: level 0, what is
/// drawn within sixty metres, at 4.29 M triangles, and the coarse levels at
/// what they cost when the budget was set (2026-09-26). Raising a limit is a
/// decision to make on purpose, with the numbers in the commit message.
#[test]
fn metropolis_retains_the_recovered_draw_budget_at_every_level() {
    let city = building(Scene::Metropolis).unwrap();
    let limits = [4_290_131, 1_230_146, 785_082];
    for (lod, (policy, limit)) in ashlar::LodPolicy::ladder().iter().zip(limits).enumerate() {
        let level = city.simplified(policy).unwrap().unwrap();
        let mesh = mesh_building(&level, &ManifoldMesher::default()).unwrap();
        let drawn: usize = mesh.pieces().map(|piece| piece.mesh.triangle_count()).sum();
        println!("LOD {lod}: {drawn} / {limit}");
        assert!(drawn <= limit, "LOD {lod}: {drawn} exceeds {limit}");
    }
}

/// `scene` cooked down `ladder`.
fn cooked(scene: Scene, ladder: &[ashlar::LodPolicy]) -> ashlar::CookedBuilding {
    let tangents = |input: &ashlar::TangentInput<'_>| -> Result<Vec<[f32; 4]>, String> {
        Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()])
    };
    let tower = building(scene).unwrap();
    let baked = ashlar_manifold::bake(&tower, ladder, &ManifoldMesher::default()).unwrap();
    ashlar::CookedBuilding::read(&baked.write_cooked(&tangents).unwrap()).unwrap()
}

/// The city tower cooked down the default ladder.
fn cooked_tower() -> ashlar::CookedBuilding {
    cooked(Scene::CityTower, &ashlar::LodPolicy::ladder())
}

/// One placed triangle of a cooked level: its corners, their UVs, its unit
/// normal and the material it wears.
struct Placed {
    corners: [DVec3; 3],
    uvs: [[f64; 2]; 3],
    normal: DVec3,
    material: String,
}

/// The placed triangles of `piece`.
fn placed(cooked: &ashlar::CookedBuilding, piece: &ashlar::CookedPiece<'_>) -> Vec<Placed> {
    let mesh = &cooked.meshes[piece.mesh as usize];
    mesh.indices
        .to_u32()
        .chunks(3)
        .map(|t| {
            let corners = [0, 1, 2].map(|k| {
                piece
                    .pose
                    .transform_point(DVec3::from(mesh.positions[t[k] as usize].map(f64::from)))
            });
            let uvs = [0, 1, 2].map(|k| mesh.uvs[t[k] as usize].map(f64::from));
            Placed {
                corners,
                uvs,
                normal: (corners[1] - corners[0])
                    .cross(corners[2] - corners[0])
                    .normalize_or_zero(),
                material: piece.binding.material.clone(),
            }
        })
        .collect()
}

/// The UV of `face` at the foot of `point` on its plane, if the foot lies on
/// the triangle.
fn uv_on(face: &Placed, point: DVec3) -> Option<[f64; 2]> {
    let [p0, p1, p2] = face.corners;
    let foot = point - face.normal * (point - p0).dot(face.normal);
    let (edge1, edge2, offset) = (p1 - p0, p2 - p0, foot - p0);
    let (e11, e12, e22) = (edge1.dot(edge1), edge1.dot(edge2), edge2.dot(edge2));
    let den = e11 * e22 - e12 * e12;
    if den.abs() < 1e-12 {
        return None;
    }
    let w1 = (e22 * offset.dot(edge1) - e12 * offset.dot(edge2)) / den;
    let w2 = (e11 * offset.dot(edge2) - e12 * offset.dot(edge1)) / den;
    if w1 < -1e-6 || w2 < -1e-6 || w1 + w2 > 1.0 + 1e-6 {
        return None;
    }
    let w0 = 1.0 - w1 - w2;
    Some([0, 1].map(|k| w0 * face.uvs[0][k] + w1 * face.uvs[1][k] + w2 * face.uvs[2][k]))
}

/// What the hand-over checks of a cooked city: how many level-1 pane
/// triangles stand in front of a far facade face, and how many of those
/// light another glazing than the far window behind them. Cooked down the
/// default ladder's last two levels, the two either side of the hand-over.
fn handover(scene: Scene) -> (usize, Vec<String>) {
    let ladder = ashlar::LodPolicy::ladder();
    let cooked = cooked(scene, &ladder[1..]);
    let [near_level, far_level] = [0, 1];
    let library = scene.materials().unwrap();
    // A building's placements are its prefix and one more segment.
    let tower_of = |instance: &str| {
        instance
            .rsplit_once('/')
            .map_or(instance, |(prefix, _)| prefix)
            .to_owned()
    };
    let mut far: BTreeMap<String, Vec<Placed>> = BTreeMap::new();
    for piece in cooked.pieces(far_level) {
        let ashlar::PieceOrigin::Element { instance, .. } = piece.origin else {
            continue;
        };
        if piece.binding.material.starts_with("showcase:far-") {
            // A face read at one point is not a window grid.
            let faces = placed(&cooked, &piece).into_iter().filter(|face| {
                let span = |k: usize| {
                    let values = face.uvs.map(|uv| uv[k]);
                    values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        - values.iter().copied().fold(f64::INFINITY, f64::min)
                };
                span(0) + span(1) > 0.05
            });
            far.entry(tower_of(instance)).or_default().extend(faces);
        }
    }
    let glazings = [
        "showcase:window-dark",
        "showcase:window-dim",
        "showcase:window-warm",
        "showcase:window-cold",
    ];
    let mut checked = 0;
    let mut wrong = Vec::new();
    for piece in cooked.pieces(near_level) {
        let Some(near) = glazings.iter().position(|g| *g == piece.binding.material) else {
            continue;
        };
        let ashlar::PieceOrigin::Element { instance, .. } = piece.origin else {
            continue;
        };
        let Some(faces) = far.get(&tower_of(instance)) else {
            continue;
        };
        for pane in placed(&cooked, &piece) {
            let area = (pane.corners[1] - pane.corners[0])
                .cross(pane.corners[2] - pane.corners[0])
                .length()
                / 2.0;
            // A pane's face, not its four-centimetre edges.
            if pane.normal.y.abs() > 0.2 || area < 0.3 {
                continue;
            }
            let middle = (pane.corners[0] + pane.corners[1] + pane.corners[2]) / 3.0;
            let Some((face, uv)) = faces.iter().find_map(|face| {
                (face.normal.dot(pane.normal) > 0.99
                    && (middle - face.corners[0]).dot(face.normal).abs() < 0.9)
                    .then(|| uv_on(face, middle).map(|uv| (face, uv)))
                    .flatten()
            }) else {
                continue;
            };
            let definition = &library.materials[&face.material];
            let lights = definition.window_lights.unwrap();
            #[allow(clippy::cast_possible_truncation, reason = "a window cell")]
            let cell = [0, 1].map(|k| {
                (uv[k] / f64::from(definition.tile_metres[k]) * f64::from(lights.cells[k])).floor()
                    as i32
            });
            let far_glazing = lights.glazing(cell[1], cell[0]);
            checked += 1;
            if far_glazing != near {
                wrong.push(format!(
                    "{instance}: {} lights {} where the far window in row {} column {} is {}",
                    face.material, glazings[near], cell[1], cell[0], glazings[far_glazing]
                ));
            }
        }
    }
    (checked, wrong)
}

/// Every lit pane of every level-1 storey stands in front of a far window
/// that the shader lights in the same glazing, so the hand-over keeps every
/// office as it was: the storeys and the stand-in ask the same pattern for
/// the same row and class. Over the kit, which stands every style at one,
/// two and three tiers, every crown and every topper.
#[test]
fn every_pane_of_the_kit_hands_over_to_the_far_window_behind_it() {
    let (checked, wrong) = handover(Scene::CityKit);
    println!("{checked} pane triangles in front of a far window");
    assert!(checked > 2_000, "only {checked} panes checked");
    assert!(
        wrong.is_empty(),
        "{} of {checked} panes light another glazing than the far window behind them: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// The tower's pieces at `level`, each with its material and its mesh's
/// corners placed.
fn tower_pieces(
    cooked: &ashlar::CookedBuilding,
    level: usize,
) -> Vec<(String, String, Vec<DVec3>)> {
    cooked
        .pieces(level)
        .filter_map(|piece| {
            let ashlar::PieceOrigin::Element {
                instance, element, ..
            } = piece.origin
            else {
                return None;
            };
            instance.starts_with("tower/").then(|| {
                let mesh = &cooked.meshes[piece.mesh as usize];
                let corners = mesh
                    .positions
                    .iter()
                    .map(|p| piece.pose.transform_point(DVec3::from(p.map(f64::from))))
                    .collect();
                (
                    format!("{instance}/{element}"),
                    piece.binding.material.clone(),
                    corners,
                )
            })
        })
        .collect()
}

/// Every building of the metropolis places one stand-in for its storeys,
/// ceilings, roofs and vents, and nothing of another building; every run of
/// fire escapes places one stack for the run.
#[test]
fn every_tower_of_the_metropolis_places_one_stand_in() {
    let city = building(Scene::Metropolis).unwrap();
    let recipe = city.recipe();
    let (stand_ins, stacks): (Vec<&ashlar::Instance>, Vec<&ashlar::Instance>) = recipe
        .instances
        .iter()
        .filter(|instance| instance.stand_in.is_some())
        .partition(|instance| instance.id.ends_with("/stand-in"));
    let escapes = recipe
        .instances
        .iter()
        .filter(|i| i.part == "city:fire-escape")
        .count();
    let stacked: usize = stacks
        .iter()
        .map(|stack| {
            assert!(
                stack.part.starts_with("city:fire-escape-stack-"),
                "{}",
                stack.id
            );
            stack.stand_in.as_ref().unwrap().replaces.len()
        })
        .sum();
    assert_eq!(stacked, escapes, "every fire escape is in one stack");
    let lobbies = recipe
        .instances
        .iter()
        .filter(|i| i.id.ends_with("/000"))
        .count();
    assert_eq!(stand_ins.len(), lobbies, "one stand-in a building");
    for stand_in in stand_ins {
        let prefix = stand_in.id.trim_end_matches("/stand-in");
        let replaces = &stand_in.stand_in.as_ref().unwrap().replaces;
        assert!(
            replaces
                .iter()
                .all(|id| id.starts_with(&format!("{prefix}/"))),
            "{prefix}"
        );
        assert!(
            replaces.contains(&format!("{prefix}/000")),
            "{prefix} replaces its lobby"
        );
    }
}

/// At its last level the tower is a handful of pieces, where its storeys,
/// crown and topper were hundreds: one for its facade, one for its neon and
/// one for its shop. It stands where its storeys stood, its outline theirs to
/// within ten centimetres, and its facade bakes about as dark as theirs, so
/// the hand-over does not brighten the tower by day.
#[test]
fn the_tower_stands_in_with_few_pieces_the_same_outline_and_the_same_shade() {
    let cooked = cooked_tower();
    let near = tower_pieces(&cooked, 1);
    let far = tower_pieces(&cooked, 2);
    println!(
        "tower pieces: level 1 {}, level 2 {}",
        near.len(),
        far.len()
    );
    let labels: Vec<&String> = far.iter().map(|(label, ..)| label).collect();
    assert!(
        far.len() <= 5,
        "level 2 draws {} pieces: {labels:?}",
        far.len()
    );
    assert!(
        near.len() > 100,
        "level 1 draws the storeys: {}",
        near.len()
    );
    assert!(
        far.iter()
            .all(|(label, ..)| label.starts_with("tower/stand-in/"))
    );

    // The stand-in's facade against the storeys it replaces. Their fins and
    // slab edges (dark concrete) stand up to forty centimetres proud and are
    // thin, so level 2 drops them with or without a stand-in.
    let bounds = |pieces: &[(String, String, Vec<DVec3>)], keep: &dyn Fn(&str, &str) -> bool| {
        pieces
            .iter()
            .filter(|(label, material, _)| keep(label, material))
            .flat_map(|(.., corners)| corners)
            .fold(
                [DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)],
                |[low, high], p| [low.min(*p), high.max(*p)],
            )
    };
    let storeys = |label: &str, material: &str| {
        let placement = label.split('/').nth(1).unwrap_or_default();
        placement.chars().all(|c| c.is_ascii_digit())
            && material != "showcase:dark-concrete"
            && !label.ends_with("/ceiling")
    };
    let [near_low, near_high] = bounds(&near, &storeys);
    let [far_low, far_high] = bounds(&far, &|label: &str, material: &str| {
        label.starts_with("tower/stand-in/") && material.starts_with("showcase:far-")
    });
    // Within the faces' inset, the parapet's coping lip and the lobby
    // canopy's nose: ten centimetres across. The far level's top is its
    // crown's and its topper's.
    for axis in [0, 2] {
        assert!(
            (near_low[axis] - far_low[axis]).abs() < 0.11
                && (near_high[axis] - far_high[axis]).abs() < 0.11,
            "the storeys span {near_low}..{near_high}, the stand-in {far_low}..{far_high}"
        );
    }
    assert!((near_low.y - far_low.y).abs() < 0.11 && far_high.y >= near_high.y - 0.11);

    // Area-weighted ambient occlusion and sky visibility of the faces of
    // `materials` that look sideways, at one level.
    let shade = |level: usize, materials: &[&str]| {
        let mut sum = [0.0_f64; 3];
        for piece in cooked.pieces(level) {
            if !materials.contains(&piece.binding.material.as_str())
                || !matches!(piece.origin, ashlar::PieceOrigin::Element { instance, .. } if instance.starts_with("tower/"))
            {
                continue;
            }
            let mesh = &cooked.meshes[piece.mesh as usize];
            for t in mesh.indices.to_u32().chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]]
                    .map(|i| DVec3::from(mesh.positions[i as usize].map(f64::from)));
                let normal = (b - a).cross(c - a);
                if normal.length() == 0.0 || normal.normalize().y.abs() > 0.5 {
                    continue;
                }
                let area = normal.length() / 2.0;
                for &i in t {
                    let surface = mesh.surface_data[i as usize];
                    sum[0] += area * f64::from(surface[0]) / 765.0;
                    sum[1] += area * f64::from(surface[1]) / 765.0;
                }
                sum[2] += area;
            }
        }
        [sum[0] / sum[2], sum[1] / sum[2]]
    };
    let [near_ao, near_sky] = shade(
        1,
        &[
            "showcase:window-dark",
            "showcase:window-dim",
            "showcase:window-warm",
            "showcase:window-cold",
            "showcase:stained-concrete",
        ],
    );
    let [far_ao, far_sky] = shade(2, &["showcase:far-frame"]);
    println!("level 1 ao {near_ao:.3} sky {near_sky:.3}, level 2 ao {far_ao:.3} sky {far_sky:.3}");
    assert!(
        (near_ao - far_ao).abs() < 0.1 && (near_sky - far_sky).abs() < 0.1,
        "level 1 bakes ao {near_ao:.3} sky {near_sky:.3}, the stand-in ao {far_ao:.3} sky {far_sky:.3}"
    );
}
