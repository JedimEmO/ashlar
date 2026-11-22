//! The station's exterior and hull: the exterior builds the same twice and
//! meshes closed, its wings and its shuttle keep their outlines at every
//! level, nothing of it comes within half a metre of a pane or stands in a
//! room's walls, and the hull covers every room and rings every outer
//! viewport, only those; cooked, both keep to the design's budgets.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts and cooked sizes"
)]

use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::{Building, CookedBuilding, MeshedBuilding, TriangleMesh};
use ashlar_content::Content;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use integration_content::station::{self, Section, dock, exterior, hab, hull};

fn sections() -> Vec<Section> {
    station::sections().expect("the station builds")
}

fn the_exterior() -> Building {
    exterior::build()
        .expect("the exterior builds")
        .expect("the exterior is built")
}

fn meshed(building: &Building) -> MeshedBuilding {
    mesh_building(building, &ManifoldMesher::default()).expect("meshes")
}

/// Every triangle of `meshed` in building space, by instance id.
fn triangles(meshed: &MeshedBuilding) -> Vec<(String, [DVec3; 3])> {
    let mut out = Vec::new();
    for instance in &meshed.building.recipe().instances {
        let Some(elements) = meshed.parts.get(&instance.part) else {
            continue;
        };
        for element in elements {
            let mesh = &element.mesh;
            for corners in mesh.corners() {
                let points = corners.map(|k| instance.pose.transform_point(mesh.positions[k]));
                out.push((instance.id.clone(), points));
            }
        }
    }
    out
}

/// Points over a triangle no more than about 0.2 m apart.
fn samples([a, b, c]: [DVec3; 3]) -> Vec<DVec3> {
    let longest = (a - b).length().max((b - c).length()).max((c - a).length());
    let steps = ((longest / 0.2).ceil() as usize).clamp(1, 60);
    let mut out = Vec::new();
    for i in 0..=steps {
        for j in 0..=steps - i {
            let along = [i as f64 / steps as f64, j as f64 / steps as f64];
            out.push(a + (b - a) * along[0] + (c - a) * along[1]);
        }
    }
    out
}

fn open_edges(meshes: &[&TriangleMesh]) -> usize {
    let key = |p: DVec3| [p.x, p.y, p.z].map(|v| (v * 1e6).round() as i64);
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for mesh in meshes {
        for corners in mesh.corners() {
            let points = corners.map(|index| key(mesh.positions[index]));
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (from, to) = (points[a], points[b]);
                if from < to {
                    *edges.entry((from, to)).or_default() += 1;
                } else if to < from {
                    *edges.entry((to, from)).or_default() -= 1;
                }
            }
        }
    }
    edges.values().filter(|count| **count != 0).count()
}

#[test]
fn the_exterior_and_the_hull_build_the_same_twice() {
    assert!(
        the_exterior().recipe() == the_exterior().recipe(),
        "two builds of the exterior differ"
    );
    let built = sections();
    let a = hull::build(&built).expect("the hull builds");
    let b = hull::build(&built).expect("the hull builds");
    assert!(a.recipe() == b.recipe(), "two builds of the hull differ");
    let keys = station::structure_keys();
    assert!(
        keys.iter().any(|key| key == station::EXTERIOR),
        "the station places no exterior: {keys:?}"
    );
}

#[test]
fn every_exterior_piece_meshes_closed() {
    let meshed = meshed(&the_exterior());
    let mut open = Vec::new();
    for (part, elements) in &meshed.parts {
        let mut by_id: BTreeMap<&str, Vec<&TriangleMesh>> = BTreeMap::new();
        for element in elements {
            assert!(
                element.mesh.triangle_count() > 0,
                "{part}/{} meshes empty",
                element.id
            );
            by_id
                .entry(element.id.as_str())
                .or_default()
                .push(&element.mesh);
        }
        for (id, meshes) in by_id {
            let edges = open_edges(&meshes);
            if edges > 0 {
                open.push(format!("{part}/{id}: {edges} open edges"));
            }
        }
    }
    assert_eq!(open, Vec::<String>::new(), "open elements");
    let colliders: usize = meshed.part_colliders.values().map(Vec::len).sum();
    assert_eq!(colliders, 0, "nothing outside is reached by a walker");
}

/// The bounds of every triangle of instance `id`, in building space.
fn bounds_of(meshed: &MeshedBuilding, id: &str) -> Option<[DVec3; 2]> {
    triangles(meshed)
        .into_iter()
        .filter(|(instance, _)| instance == id)
        .flat_map(|(_, points)| points)
        .fold(None, |bounds, p| {
            Some(bounds.map_or([p, p], |[lo, hi]: [DVec3; 2]| [lo.min(p), hi.max(p)]))
        })
}

#[test]
fn the_wings_and_the_shuttle_keep_their_outlines_at_every_level() {
    let building = the_exterior();
    let near = meshed(&building);
    let ladder = exterior::ladder();
    for (level, policy) in ladder.iter().enumerate().skip(1) {
        let coarse = building
            .simplified(policy)
            .expect("the exterior simplifies")
            .expect("the exterior survives the level");
        let far = meshed(&coarse);
        for id in exterior::OUTLINES {
            let [lo, hi] = bounds_of(&near, id).unwrap_or_else(|| panic!("no {id} at level 0"));
            let [flo, fhi] =
                bounds_of(&far, id).unwrap_or_else(|| panic!("no {id} at level {level}"));
            let off = (lo - flo).abs().max((hi - fhi).abs()).max_element();
            assert!(
                off <= 0.05,
                "{id} at level {level} is {off:.3} m off its outline: {lo} {hi} against {flo} {fhi}"
            );
        }
    }
}

#[test]
fn past_level_zero_the_truss_has_no_lattice_and_every_viewport_sees_the_wings_past_it() {
    // The battens and diagonals are a few centimetres across, under a pixel
    // at the wings' distance, and shimmered there in the cabin's viewport.
    let ladder = exterior::ladder();
    assert_eq!(ladder[0].until, Some(exterior::NEAR));
    let truss = ashlar_showcase::scifi::station::exterior::truss("t", 8.0, 1.2, 1.6)
        .expect("the truss builds");
    let far: Vec<String> = truss
        .simplified(&ladder[1])
        .expect("the truss simplifies")
        .elements
        .iter()
        .map(|element| element.id.clone())
        .collect();
    assert_eq!(far, ["longerons"], "the truss at level 1");
    // A level's crossfade runs a tenth past its end.
    let past = f64::from(exterior::NEAR) * 1.1;
    let building = the_exterior();
    let wings: Vec<_> = building
        .recipe()
        .instances
        .iter()
        .filter(|instance| instance.id.starts_with("wing-"))
        .collect();
    assert_eq!(wings.len(), 2);
    for section in &sections() {
        for opening in hull::openings(section) {
            let at = DVec3::from_array(opening.at);
            for wing in &wings {
                let off = (wing.pose.transform_point(DVec3::ZERO) - at).length();
                assert!(
                    off > past,
                    "{}'s viewport at {at} is {off:.1} m from {}, inside level 0",
                    section.id,
                    wing.id
                );
            }
        }
    }
}

/// A viewport's reveal: the box its pane stands in, through the wall.
struct Reveal {
    id: String,
    min: DVec3,
    max: DVec3,
}

fn reveals(sections: &[Section]) -> Vec<Reveal> {
    let mut out = Vec::new();
    for section in sections {
        for room in &section.rooms {
            for o in room.openings.iter().filter(|o| !o.door) {
                let at = DVec3::new(o.at[0], 0.0, o.at[1]);
                let inward = DVec3::new(o.inward[0], 0.0, o.inward[1]);
                let along = DVec3::new(-inward.z, 0.0, inward.x);
                let ends = [
                    at + along * (o.width * 0.5) + DVec3::Y * (room.floor + o.sill),
                    at - along * (o.width * 0.5) - inward * hull::EXTERIOR_WALL
                        + DVec3::Y * (room.floor + o.head),
                ];
                out.push(Reveal {
                    id: format!("{}/{} at {:?}", section.id, room.id, o.at),
                    min: ends[0].min(ends[1]),
                    max: ends[0].max(ends[1]),
                });
            }
        }
    }
    out
}

#[test]
fn no_part_of_the_exterior_comes_within_half_a_metre_of_a_pane() {
    let built = sections();
    let reveals = reveals(&built);
    assert!(reveals.len() >= 10, "{} viewports", reveals.len());
    let meshed = meshed(&the_exterior());
    let mut nearest: BTreeMap<String, (f64, String)> = BTreeMap::new();
    for (instance, triangle) in triangles(&meshed) {
        for p in samples(triangle) {
            for reveal in &reveals {
                let gap = (p - p.clamp(reveal.min, reveal.max)).length();
                let entry = nearest
                    .entry(reveal.id.clone())
                    .or_insert((f64::INFINITY, String::new()));
                if gap < entry.0 {
                    *entry = (gap, instance.clone());
                }
            }
        }
    }
    let close: Vec<String> = nearest
        .iter()
        .filter(|(_, (gap, _))| *gap < 0.5)
        .map(|(pane, (gap, instance))| format!("{instance} is {gap:.2} m from {pane}"))
        .collect();
    assert_eq!(close, Vec::<String>::new(), "too close to a pane");
}

#[test]
fn nothing_of_the_exterior_stands_in_a_room_or_its_walls() {
    let built = sections();
    let mut solids = Vec::new();
    for section in &built {
        for room in &section.rooms {
            let (mut lo, mut hi) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
            for [x, z] in &room.ring {
                lo = lo.min(DVec3::new(*x, 0.0, *z));
                hi = hi.max(DVec3::new(*x, 0.0, *z));
            }
            let grow = DVec3::new(hull::EXTERIOR_WALL, 0.0, hull::EXTERIOR_WALL);
            let base = DVec3::Y * (room.floor - hull::SLAB);
            let top = DVec3::Y * (room.floor + room.height + hull::CEILING + hull::PLATE);
            solids.push((
                format!("{}/{}", section.id, room.id),
                lo - grow + base,
                hi + grow + top,
            ));
        }
    }
    let meshed = meshed(&the_exterior());
    let mut inside: BTreeMap<String, String> = BTreeMap::new();
    for (instance, triangle) in triangles(&meshed) {
        for p in samples(triangle) {
            for (room, lo, hi) in &solids {
                let tolerance = DVec3::splat(0.01);
                if p.cmpgt(*lo + tolerance).all() && p.cmplt(*hi - tolerance).all() {
                    inside.insert(instance.clone(), room.clone());
                }
            }
        }
    }
    assert_eq!(
        inside,
        BTreeMap::new(),
        "exterior pieces inside the station"
    );
}

#[test]
fn the_docking_ring_and_port_stand_on_the_docks_own_collar() {
    let built = sections();
    let dock = built
        .iter()
        .find(|section| section.id == dock::ID)
        .expect("the dock is built");
    let collar = dock
        .rooms
        .iter()
        .find(|room| room.id == "collar")
        .expect("the dock has a collar");
    let xs: Vec<f64> = collar.ring.iter().map(|[x, _]| *x).collect();
    let zs: Vec<f64> = collar.ring.iter().map(|[_, z]| *z).collect();
    let fold = |values: &[f64]| {
        values
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], v| {
                [lo.min(*v), hi.max(*v)]
            })
    };
    let [x0, x1] = fold(&xs);
    let [z0, z1] = fold(&zs);
    let [[cx0, cz0], [cx1, cz1]] = exterior::COLLAR;
    // The east end is the airlock's partition, whose face stands half a
    // partition inside the ring; the west wall and the sides are outer
    // walls, whose faces are the ring.
    let half = dock::PARTITION * 0.5;
    for (ours, theirs) in [(cx0, x0), (cx1 - half, x1), (cz0, z0), (cz1, z1)] {
        assert!(
            (ours - theirs).abs() < 1e-6,
            "the exterior's collar {:?} is not the dock's [{x0}, {z0}] to [{x1}, {z1}]",
            exterior::COLLAR
        );
    }
}

#[test]
fn the_hull_covers_every_room_meets_at_each_junction_and_rings_only_outer_viewports() {
    let built = sections();
    let mut rings = 0;
    for section in &built {
        let covers = hull::covers(section, &built);
        for (room, cover) in section.rooms.iter().zip(&covers) {
            for [x, z] in &room.ring {
                let wall = hull::EXTERIOR_WALL - 1e-9;
                assert!(
                    x - wall >= cover.min[0] - 1e-9
                        && x + wall <= cover.max[0] + 1e-9
                        && z - wall >= cover.min[1] - 1e-9
                        && z + wall <= cover.max[1] + 1e-9,
                    "{}/{}: the cover {cover:?} leaves the wall at [{x}, {z}] open",
                    section.id,
                    room.id
                );
            }
        }
        rings += hull::openings(section).len();
    }
    // Back to back, two sections' roofs meet on the line between their
    // walls, and neither runs on over the other.
    for pair in built.windows(2) {
        let east = hull::covers(&pair[0], &built)
            .iter()
            .map(|cover| cover.max[0])
            .fold(f64::NEG_INFINITY, f64::max);
        let west = hull::covers(&pair[1], &built)
            .iter()
            .map(|cover| cover.min[0])
            .fold(f64::INFINITY, f64::min);
        assert!(
            (east - west).abs() < 1e-6,
            "{} ends at {east} and {} starts at {west}",
            pair[0].id,
            pair[1].id
        );
    }
    // The hab's south-east corner, east of the mess and south of the galley,
    // has no room under it, and no roof over it.
    let hab = built
        .iter()
        .find(|section| section.id == hab::ID)
        .expect("the hab is built");
    let corner = [12.5, -6.6];
    assert!(
        !hull::covers(hab, &built).iter().any(|cover| {
            (cover.min[0]..=cover.max[0]).contains(&corner[0])
                && (cover.min[1]..=cover.max[1]).contains(&corner[1])
        }),
        "the hull roofs the void off the hab's galley"
    );
    // Two cabins, three hydroponics viewports, four on the bridge and one in
    // the dock: the galley's serving hatch is between two rooms and has no
    // ring.
    assert_eq!(rings, 10, "{rings} bezel rings");
}

#[test]
#[ignore = "cooks the exterior and the hull; run in release"]
fn the_exterior_and_the_hull_keep_to_their_budgets() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("station-exterior");
    std::fs::remove_dir_all(&root).ok();
    let content = Content::new(&root).threads(std::num::NonZeroUsize::new(3));
    let built = sections();
    let structures = BTreeMap::from([
        (
            station::HULL.to_owned(),
            hull::build(&built).expect("builds"),
        ),
        (station::EXTERIOR.to_owned(), the_exterior()),
    ]);
    let (_, definitions) = station::palette::materials();
    let flat =
        integration_content::flatten(structures, Vec::new(), &definitions).expect("flattens");
    let mut over = Vec::new();
    for (key, building) in &flat.structures {
        let path = station::structure_path(key);
        content
            .write_building(&path, building, &station::ladder_of(key))
            .expect("cooks");
        let bytes = std::fs::read(root.join(&path)).expect("reads");
        let cooked = CookedBuilding::read(&bytes).expect("reads back");
        let triangles = cooked.triangles();
        println!(
            "{key}: {triangles:?} triangles by level, {} bytes",
            bytes.len()
        );
        let (most, heaviest) = if key == station::HULL {
            (20_000, 500_000)
        } else {
            (60_000, 1_500_000)
        };
        if triangles[0] > most || bytes.len() > heaviest {
            over.push(format!(
                "{key}: {} triangles, {} bytes",
                triangles[0],
                bytes.len()
            ));
        }
    }
    std::fs::remove_dir_all(&root).ok();
    assert!(over.is_empty(), "{over:#?}");
}
