//! The acceptance test of generated buildings: every one the solver builds meshes with no two
//! faces fighting for depth anywhere, unfiltered, and every room can be walked to from the street
//! through the doors and stairs the mesher found.
//!
//! The room graph is read from the meshed portals and the declared rooms, not from what the
//! solver meant, so a door the floorplan dropped or a stair that lands in the wrong room shows
//! here. Each stair's well is checked from the mesh too: straight up from the middle of its first
//! flight, 1.5 m above its foot, nothing of the floor above is in the way.
//!
//! One building meshes at a time; run with `--test-threads=1`.
#![allow(
    clippy::many_single_char_names,
    reason = "ray and triangle algebra in its textbook letters"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;

use ashlar::furnish::{Catalogue, FurnishRoom, FurnitureItem, LAMP_DROP, Mount, RoomKind};
use ashlar::glam::DVec3;
use ashlar::layout::{
    HouseSize, RoomEnd, furnish_rooms, generate, room_graph, rooms_of, seeded_house, seeded_spec,
    with_furniture,
};
use ashlar::{Building, Element, Geometry, MeshedBuilding, Part, Pose, ValidationError, ZoneId};
use ashlar_manifold::{ManifoldMesher, mesh_building};

/// How many of a sweep's lots the solver may refuse: 5 % of them, rounded down.
fn allowed_refusals(lots: usize) -> usize {
    lots / 20
}

/// Whether the ray from `from` going `dir` meets the triangle within `reach`.
fn hits(from: DVec3, dir: DVec3, reach: f64, [a, b, c]: [DVec3; 3]) -> bool {
    let (e1, e2) = (b - a, c - a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = from - a;
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && t > 1e-9 && t <= reach
}

/// The middle of a stair's first flight in plan, from its treads' bounds.
fn first_flight_middle(building: &Building, instance: &str) -> DVec3 {
    let placed = building.instance(instance).expect("the stair is placed");
    let part = building.part(&placed.part).expect("the stair's part");
    let treads = part
        .elements
        .iter()
        .find(|e| e.id == "f1_treads")
        .expect("a switchback's first flight");
    let [lo, hi] = treads.geometry.bounds().expect("the treads have bounds");
    placed.pose.transform_point((lo + hi) * 0.5)
}

/// Everything wrong with one generated building, or nothing.
#[expect(
    clippy::too_many_lines,
    reason = "one acceptance check after another, in the order the stage states them"
)]
fn check(
    seed: u64,
    building: &Building,
    meshed: &MeshedBuilding,
    stairs: &[ashlar::layout::StairLink],
) -> String {
    let mut wrong = String::new();
    for overlap in meshed.coplanar_overlaps() {
        let _ = writeln!(
            wrong,
            "seed {seed}: {} ({}) and {} ({}) share {:.5} m^2 at {:.3} facing {:.3}, covered {}",
            overlap.first,
            overlap.first_binding.material,
            overlap.second,
            overlap.second_binding.material,
            overlap.area,
            overlap.point,
            overlap.normal,
            overlap.covered
        );
    }
    let graph = match room_graph(building, &meshed.portals(), stairs) {
        Ok(graph) => graph,
        Err(why) => {
            let _ = writeln!(wrong, "seed {seed}: {why}");
            return wrong;
        }
    };
    let every: BTreeSet<String> = building.rooms().iter().map(|r| r.id.clone()).collect();
    let reached = graph.reachable_from_exterior();
    for room in every.difference(&reached) {
        let _ = writeln!(
            wrong,
            "seed {seed}: room {room} cannot be reached from the street"
        );
    }
    let street: Vec<_> = graph
        .links
        .iter()
        .filter(|l| l.a == RoomEnd::Exterior || l.b == RoomEnd::Exterior)
        .collect();
    let on_ground = street.iter().all(|l| {
        [&l.a, &l.b].into_iter().all(|end| match end {
            RoomEnd::Room(id) => building.room_storey(id) == Some(0),
            RoomEnd::Exterior => true,
        })
    });
    if street.len() != 1 || !on_ground {
        let _ = writeln!(
            wrong,
            "seed {seed}: {} doors join the exterior, on the ground: {on_ground}",
            street.len()
        );
    }
    for stair in stairs {
        let storey = building
            .room_storey(&stair.lower)
            .expect("the stair's room has a storey");
        let above = format!("s{}", storey + 1);
        // The ceiling panels under that floor are standalone, placed in the storey below's
        // ceiling group, so they are in no merged batch.
        let ceilings = format!("s{storey}_ceilings");
        let middle = first_flight_middle(building, &stair.instance);
        let from = DVec3::new(middle.x, stair.foot.y + 1.5, middle.z);
        let ceiling = building
            .rooms()
            .iter()
            .find(|r| r.id == stair.upper)
            .map(|r| r.pose.translation.y + r.size[1])
            .expect("the stair's upper room");
        let reach = ceiling - from.y;
        let roofed = meshed
            .groups
            .iter()
            .filter(|g| g.id == above)
            .flat_map(|g| g.batches.iter())
            .flat_map(|b| b.mesh.triangles())
            .any(|t| hits(from, DVec3::Y, reach, t));
        if roofed {
            let _ = writeln!(
                wrong,
                "seed {seed}: the floor of storey {} is over stair {} at {from}",
                storey + 1,
                stair.instance
            );
        }
        let lidded = building
            .recipe()
            .instances
            .iter()
            .filter(|i| i.group.as_deref() == Some(ceilings.as_str()))
            .flat_map(|i| {
                meshed
                    .parts
                    .get(&i.part)
                    .into_iter()
                    .flatten()
                    .flat_map(|e| {
                        e.mesh
                            .triangles()
                            .map(|t| t.map(|p| i.pose.transform_point(p)))
                    })
            })
            .any(|t| hits(from, DVec3::Y, reach, t));
        if lidded {
            let _ = writeln!(
                wrong,
                "seed {seed}: the ceiling of storey {storey} is over stair {} at {from}",
                stair.instance
            );
        }
    }
    wrong
}

/// Generate, mesh and check every seed, printing each refusal and failing on anything wrong or
/// on more refusals than the sweep allows.
fn sweep(seeds: std::ops::Range<u64>) {
    let kernel = ManifoldMesher::default();
    let lots = seeds.clone().count();
    let mut refused = Vec::new();
    let mut wrong = String::new();
    for seed in seeds {
        let spec = seeded_spec(seed);
        let generated = match generate(&spec) {
            Ok(generated) => generated,
            Err(e) => {
                println!("seed {seed} refused at {}: {}", e.path, e.reason);
                refused.push(seed);
                continue;
            }
        };
        let meshed = match mesh_building(&generated.building, &kernel) {
            Ok(meshed) => meshed,
            Err(e) => {
                let _ = writeln!(wrong, "seed {seed}: does not mesh: {e}");
                continue;
            }
        };
        wrong.push_str(&check(
            seed,
            &generated.building,
            &meshed,
            &generated.report.stair_links,
        ));
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(
        refused.len() <= allowed_refusals(lots),
        "{} of {lots} lots refused, more than {}: {refused:?}",
        refused.len(),
        allowed_refusals(lots)
    );
}

#[test]
fn generated_buildings_fight_nothing_and_reach_every_room() {
    // Eight of each family, since the family is the seed modulo six.
    sweep(0..48);
}

#[test]
#[ignore = "300 buildings: run in release"]
fn a_wide_sweep_of_seeds_holds_the_same() {
    sweep(0..300);
}

/// Boxes the sizes of the showcase's household pieces, each in the slot `furniture`.
struct Boxes(Vec<FurnitureItem>);

impl Boxes {
    fn new() -> Self {
        use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
        let item = |id: &str, size: [f64; 3], mount: Mount, kinds: &[RoomKind]| FurnitureItem {
            kinds: kinds.to_vec(),
            ..FurnitureItem::new(id, size, mount)
        };
        let required = |item: FurnitureItem| FurnitureItem {
            required: true,
            count: [1, 1],
            ..item
        };
        Self(vec![
            required(FurnitureItem::new(
                "pendant",
                [0.40, 0.70, 0.40],
                Mount::Ceiling,
            )),
            required(item("bench-pegs", [1.20, 1.75, 0.40], Mount::Wall, &[Hall])),
            item(
                "chest",
                [0.96, 0.49, 0.54],
                Mount::Wall,
                &[Hall, Bedroom, Store],
            ),
            item(
                "bookshelf",
                [1.42, 2.04, 0.38],
                Mount::Wall,
                &[Living, Study],
            ),
            FurnitureItem {
                min_area: 11.0,
                ..item(
                    "table-set",
                    [1.92, 0.78, 1.60],
                    Mount::Centre,
                    &[Kitchen, Living],
                )
            },
            FurnitureItem {
                flat: true,
                min_area: 6.0,
                ..item(
                    "rug",
                    [1.80, 0.013, 1.20],
                    Mount::Centre,
                    &[Living, Bedroom, Hall],
                )
            },
            required(FurnitureItem {
                to_ceiling: true,
                min_area: 12.0,
                ..item("hearth", [1.72, 2.68, 0.70], Mount::Wall, &[Living])
            }),
            required(FurnitureItem {
                to_ceiling: true,
                ..item("range", [1.40, 2.68, 0.67], Mount::Wall, &[Kitchen])
            }),
            required(item("bed", [1.52, 1.06, 2.06], Mount::Wall, &[Bedroom])),
            item("wardrobe", [1.10, 2.00, 0.60], Mount::Wall, &[Bedroom]),
            required(item("washstand", [0.80, 0.85, 0.50], Mount::Wall, &[Bath])),
            item("tub", [1.60, 0.60, 0.75], Mount::Corner, &[Bath]),
            item(
                "barrels",
                [0.60, 0.90, 0.60],
                Mount::Corner,
                &[Store, Kitchen],
            ),
            required(item("crates", [0.80, 0.70, 0.60], Mount::Wall, &[Store])),
            required(item("desk", [1.10, 0.76, 0.60], Mount::Wall, &[Study])),
            FurnitureItem::new("candle", [0.12, 0.30, 0.12], Mount::OnTop("chest".into())),
        ])
    }
}

impl Catalogue for Boxes {
    fn items(&self) -> &[FurnitureItem] {
        &self.0
    }

    fn part(&self, item: &str, part_id: &str, room: &FurnishRoom) -> Result<Part, ValidationError> {
        let found = self
            .0
            .iter()
            .find(|i| i.id == item)
            .expect("the item is ours");
        let [w, mut h, d] = found.size;
        // The ceiling's board hangs 2 cm under the clear height, and its cornice's top is
        // there too: a piece to the ceiling stops 5 mm short of both.
        if found.to_ceiling {
            h = room.height - 0.025;
        }
        // A rug floats a millimetre so the table standing on it shares no plane with it; a
        // pendant's top is sunk 5 mm into the ceiling's board.
        let (y, h) = match found.mount {
            Mount::Ceiling => (LAMP_DROP - 0.005 - h, h),
            _ if found.flat => (0.001, h),
            _ => (0.0, h),
        };
        let (x, z) = (
            -w * 0.5,
            if found.mount == Mount::Ceiling {
                -d * 0.5
            } else {
                0.0
            },
        );
        Part::builder(part_id)
            .element(
                Element::new(
                    "body",
                    Geometry::chamfered_cuboid([w, h, d], 0.004).placed(Pose::at([x, y, z])),
                    "furniture",
                )
                .zone(ZoneId::Room(room.id.clone()))
                .interior(),
            )
            .build()
    }
}

#[test]
fn dressed_houses_mesh_clean_and_reach_every_room() {
    let kernel = ManifoldMesher::default();
    let catalogue = Boxes::new();
    let mut wrong = String::new();
    for (k, size) in HouseSize::ALL.into_iter().enumerate() {
        for seed in 0..12 {
            let mut spec = seeded_house(size, seed);
            spec.materials
                .insert("furniture".into(), "library:wood-floor".into());
            let generated = generate(&spec).unwrap_or_else(|e| {
                panic!(
                    "{size:?} seed {seed} is refused at {}: {}",
                    e.path, e.reason
                )
            });
            let furnished = furnish_rooms(&rooms_of(&generated), &catalogue, "furniture:", seed)
                .expect("furnishes");
            let building = with_furniture(generated.building.clone(), &furnished)
                .expect("the furniture joins the building");
            let meshed = match mesh_building(&building, &kernel) {
                Ok(meshed) => meshed,
                Err(e) => {
                    let _ = writeln!(wrong, "{size:?} seed {seed}: does not mesh: {e}");
                    continue;
                }
            };
            let report = check(
                (k as u64) * 1000 + seed,
                &building,
                &meshed,
                &generated.report.stair_links,
            );
            if !report.is_empty() {
                let _ = writeln!(wrong, "{size:?} seed {seed}:\n{report}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
