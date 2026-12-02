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
use ashlar_showcase::scifi::station::exterior as kit;
use integration_content::station::{self, Section, dock, exterior, hab, hull, skin};

fn sections() -> Vec<Section> {
    station::sections().expect("the station builds")
}

fn the_exterior() -> Building {
    exterior::build(&sections())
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
fn the_truss_keeps_its_lattice_to_level_one_and_every_viewport_sees_the_wings_past_level_zero() {
    // The battens and diagonals are a tenth of a metre, two pixels at the
    // fifty metres a viewport sees the far arm from, and the truss reads as
    // a lattice out to the first coarse level; past it, four longerons.
    let ladder = exterior::ladder();
    assert_eq!(ladder[0].until, Some(exterior::NEAR));
    let truss = ashlar_showcase::scifi::station::exterior::truss(
        "t",
        kit::SEGMENT,
        kit::TRUSS,
        kit::TRUSS_BAY,
    )
    .expect("the truss builds");
    let at = |level: usize| -> Vec<String> {
        truss
            .simplified(&ladder[level])
            .expect("the truss simplifies")
            .elements
            .iter()
            .map(|element| element.id.clone())
            .collect()
    };
    assert_eq!(
        at(1),
        ["longerons", "battens", "diagonals"],
        "the truss at level 1"
    );
    assert_eq!(at(2), ["longerons"], "the truss at level 2");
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

/// A viewport's reveal: the box its pane stands in, through the wall, and
/// the box straight out in front of it, five metres out from the wall's
/// outer face and two centimetres in from the opening's edges.
struct Reveal {
    id: String,
    min: DVec3,
    max: DVec3,
    front: [DVec3; 2],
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
                let face = at - inward * hull::EXTERIOR_WALL;
                let inset = o.width * 0.5 - 0.02;
                let front = [
                    face + along * inset + DVec3::Y * (room.floor + o.sill + 0.02),
                    face - along * inset - inward * 5.0 + DVec3::Y * (room.floor + o.head - 0.02),
                ];
                out.push(Reveal {
                    id: format!("{}/{} at {:?}", section.id, room.id, o.at),
                    min: ends[0].min(ends[1]),
                    max: ends[0].max(ends[1]),
                    front: [front[0].min(front[1]), front[0].max(front[1])],
                });
            }
        }
    }
    out
}

#[test]
fn no_part_of_the_exterior_comes_within_half_a_metre_of_a_pane() {
    // The skin rings every viewport with its surround, which meets the
    // opening's edge and flares out of the view: it may stand at the pane's
    // reveal but never in front of it. Everything else keeps half a metre.
    let built = sections();
    let reveals = reveals(&built);
    assert!(reveals.len() >= 10, "{} viewports", reveals.len());
    let meshed = meshed(&the_exterior());
    let mut nearest: BTreeMap<String, (f64, String)> = BTreeMap::new();
    let mut in_front: BTreeMap<String, String> = BTreeMap::new();
    for (instance, triangle) in triangles(&meshed) {
        let skin = instance.starts_with("skin-");
        for p in samples(triangle) {
            for reveal in &reveals {
                if skin {
                    let [lo, hi] = reveal.front;
                    if p.cmpgt(lo).all() && p.cmplt(hi).all() {
                        in_front.insert(reveal.id.clone(), instance.clone());
                    }
                    continue;
                }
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
    assert_eq!(in_front, BTreeMap::new(), "the skin in front of a pane");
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
    // Back to back, two sections of the spine's roofs meet on the line
    // between their walls, and neither runs on over the other. The
    // arboretum stands off the spine, across it.
    let spine: Vec<Section> = built
        .iter()
        .filter(|section| station::SECTIONS.contains(&section.id))
        .cloned()
        .collect();
    for pair in spine.windows(2) {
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
            (60_000, 1_600_000)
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

/// The world bounds of every triangle of the instance `id` of `building`.
fn instance_bounds(building: &Building, id: &str) -> [DVec3; 2] {
    bounds_of(&meshed(building), id).unwrap_or_else(|| panic!("no {id}"))
}

#[test]
fn every_viewport_the_plans_cut_runs_out_through_a_lined_tunnel() {
    // Each viewport a room's plan cuts in an outer wall has a tunnel out
    // through the tube, lined on all four sides from the wall to its mouth,
    // so the eye inside sees the lining and not the tube's inside; and the
    // skin leaves its opening clear, which the pane test above holds.
    let built = sections();
    let meshed = meshed(&the_exterior());
    let points: Vec<DVec3> = triangles(&meshed)
        .into_iter()
        .filter(|(instance, _)| instance.starts_with("skin-"))
        .flat_map(|(_, triangle)| samples(triangle))
        .collect();
    let mut bare = Vec::new();
    let mut count = 0;
    for section in &built {
        let shells = skin::shells(section).expect("the section has tubes");
        let tunnels = skin::tunnels(section, &shells);
        assert_eq!(
            tunnels.len(),
            hull::openings(section).len(),
            "{}: a viewport with no tunnel",
            section.id
        );
        for tunnel in tunnels {
            count += 1;
            let opening = tunnel.opening;
            let at = DVec3::from_array(opening.at);
            let out = DVec3::from_array(opening.normal);
            let along = DVec3::Y.cross(out);
            let [w, h] = opening.size;
            let sides = [
                (along, w * 0.5),
                (-along, w * 0.5),
                (DVec3::Y, h * 0.5),
                (-DVec3::Y, h * 0.5),
            ];
            for (way, reach) in sides {
                // Halfway out, the lining stands just past the flared hole.
                let s = tunnel.depth * 0.5;
                let near = points.iter().any(|p| {
                    let d = *p - at;
                    let past = d.dot(way) - reach - s * tunnel.flare;
                    (d.dot(out) - s).abs() < 0.15 && (0.0..=skin::LINER + 0.05).contains(&past)
                });
                if !near {
                    bare.push(format!("{} at {at} towards {way}", section.id));
                }
            }
        }
    }
    assert!(count >= 10, "{count} viewports");
    assert_eq!(bare, Vec::<String>::new(), "tunnel sides with no lining");
}

#[test]
fn every_room_and_its_hull_plates_stand_inside_a_tube() {
    // Each room's box, out to the hull plates' overhang and from the belly's
    // underside to the roof's top, lies inside the tube of its span, and in
    // a shoulder inside the taper from the larger tube to the smaller.
    let built = sections();
    let shells = skin::station_shells(&built).expect("the tubes");
    let mut out = Vec::new();
    for section in &built {
        let h = skin::heights(section).expect("heights");
        let grow = hull::OVERHANG;
        if section.id == station::arboretum::ID {
            // The arboretum's lobby runs across the spine and is wrapped by a
            // tube of its own, an ellipse about the lobby's axis: its room's
            // box, out to the plates' overhang either side, stands inside it
            // along the whole of the room. Its dome is wrapped by the drum.
            let tube = station::arboretum::lobby_tube_frame();
            let rects = skin::rects(section);
            assert_eq!(rects.len(), 1, "the lobby is the arboretum's one room");
            for [lo, hi] in rects {
                assert!(
                    tube.z[0] <= lo[1] && hi[1] <= tube.z[1],
                    "the lobby runs from {} to {} and its tube from {} to {}",
                    lo[1],
                    hi[1],
                    tube.z[0],
                    tube.z[1]
                );
                for x in [lo[0] - grow, hi[0] + grow] {
                    for y in [h.belly, h.roof] {
                        if !tube.holds([x, y]) {
                            out.push(format!("{} [{x:.2}, {y:.2}]", section.id));
                        }
                    }
                }
            }
            continue;
        }
        for [lo, hi] in skin::rects(section) {
            for k in 0..=20 {
                let x = lo[0] + (hi[0] - lo[0]) * f64::from(k) / 20.0;
                for y in [h.belly, h.roof] {
                    for z in [lo[1] - grow, hi[1] + grow] {
                        let inside = shells
                            .iter()
                            .filter(|s| {
                                s.section == section.id && s.x[0] - 1e-6 <= x && x <= s.x[1] + 1e-6
                            })
                            .any(|s| s.holds([y, z]));
                        if !inside {
                            out.push(format!("{} [{x:.2}, {y:.2}, {z:.2}]", section.id));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(out, Vec::<String>::new(), "room corners outside every tube");
    for (x, larger, smaller, towards) in skin::shoulders(&shells) {
        let length = skin::shoulder_length(&smaller);
        for k in 0..=10 {
            let t = f64::from(k) / 10.0;
            let at = x + towards * length * t;
            let taper = skin::taper(&larger, &smaller, t);
            let [a, b] = smaller.radii;
            for angle in 0..16 {
                let turn = std::f64::consts::TAU * f64::from(angle) / 16.0;
                let point = [
                    smaller.centre[0] + b * turn.sin() * 0.999,
                    smaller.centre[1] + a * turn.cos() * 0.999,
                ];
                assert!(
                    taper.holds(point),
                    "the shoulder at {x} does not hold the smaller tube at {at:.2}"
                );
            }
        }
    }
}

#[test]
fn the_skin_follows_a_section_moved_in_its_plan() {
    // Move the bridge's rooms and viewports 2.4 m north, as a plan moved
    // would: its skin, its surrounds, its floodlights and its collar move
    // with it, by exactly that.
    let built = sections();
    let mut moved = built.clone();
    let shift = 2.4;
    let bridge = moved
        .iter_mut()
        .find(|section| section.id == station::bridge::ID)
        .expect("the bridge is built");
    for room in &mut bridge.rooms {
        for corner in &mut room.ring {
            corner[1] += shift;
        }
        for opening in &mut room.openings {
            opening.at[1] += shift;
        }
    }
    let before = exterior::build(&built).expect("builds").expect("built");
    let after = exterior::build(&moved).expect("builds").expect("built");
    let id = format!("skin-{}", station::bridge::ID);
    let [lo, hi] = instance_bounds(&before, &id);
    let [mlo, mhi] = instance_bounds(&after, &id);
    let by = DVec3::Z * shift;
    let off = (mlo - lo - by)
        .abs()
        .max((mhi - hi - by).abs())
        .max_element();
    assert!(
        off < 1e-4,
        "the bridge's skin moved {mlo}..{mhi} from {lo}..{hi}"
    );
    let floods = |building: &Building| -> Vec<DVec3> {
        building
            .recipe()
            .instances
            .iter()
            .filter(|i| {
                i.id.starts_with(&format!("{}{}", skin::FLOOD, station::bridge::ID))
            })
            .map(|i| i.pose.translation)
            .collect()
    };
    let (a, b) = (floods(&before), floods(&after));
    assert!(!a.is_empty() && a.len() == b.len(), "{a:?} {b:?}");
    for (a, b) in a.iter().zip(&b) {
        assert!(
            (*b - *a - by).length() < 1e-6,
            "a floodlight at {a} went to {b}"
        );
    }
    // The works meets the bridge, and the wall the bridge uncovers is the
    // works' to dress now; the sections away from it keep theirs.
    for section in &built {
        if [
            station::bridge::ID,
            station::works::ID,
            station::arboretum::ID,
        ]
        .contains(&section.id)
        {
            continue;
        }
        let id = format!("skin-{}", section.id);
        assert_eq!(
            instance_bounds(&before, &id),
            instance_bounds(&after, &id),
            "{id} moved with the bridge"
        );
    }
}
