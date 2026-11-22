//! The hab section: a corridor with two cabins, a head and the stores to the
//! north and the mess and galley to the south, x 0 to 14.
//!
//! The plan is written by hand, room by room, and the kit stands in it: a
//! rib every bay, a chamfer panel in each upper corner between ribs with a
//! strip light in alternate ones, trays, pipes, the handrail, a grating down
//! the deck and the amber band. The corridor and the engineer's cabin are
//! dressed; the other rooms are lit and bare, their hatches fixed shut.

use std::f64::consts::{FRAC_PI_2, PI};

use anyhow::Result;
use ashlar::furnish::RoomKind;
use ashlar::glam::DQuat;
use ashlar::{
    BuildingBuilder, DoorSpec, Floorplan, Instance, Part, Pose, RoomSpec, StoreyPlan, WindowSpec,
};
use ashlar_showcase::scifi::station::{cabin, doors, structure, viewport};

use super::Section;

/// The section's key.
pub const ID: &str = "station-hab";
/// The clear height of every hab room.
pub const CLEAR: f64 = 2.8;
/// The corridor's half width between its wall faces.
pub const HALF: f64 = 1.2 - PARTITION * 0.5;
/// The partitions' thickness.
pub const PARTITION: f64 = 0.15;
/// The corridor's east end.
pub const LENGTH: f64 = 14.0;
/// The ribs along the corridor.
pub const RIBS: [f64; 5] = [2.4, 4.8, 7.2, 9.6, 12.0];
/// The storey, and the merge group the kit joins.
pub const STOREY: &str = "deck";

/// A room's ring, kind and wall, floor and ceiling slots.
struct Plan {
    id: &'static str,
    min: [f64; 2],
    max: [f64; 2],
    kind: RoomKind,
    walls: &'static str,
    floor: &'static str,
}

/// Every room of the hab.
const ROOMS: [Plan; 7] = [
    Plan {
        id: "corridor",
        min: [0.0, -1.2],
        max: [14.0, 1.2],
        kind: RoomKind::Hall,
        walls: "panel",
        floor: "deck",
    },
    Plan {
        id: "cabin-1",
        min: [0.0, 1.2],
        max: [3.6, 5.2],
        kind: RoomKind::Bedroom,
        walls: "panel-cabin",
        floor: "deck-cabin",
    },
    Plan {
        id: "cabin-2",
        min: [3.6, 1.2],
        max: [7.2, 5.2],
        kind: RoomKind::Bedroom,
        walls: "panel-cabin",
        floor: "deck-cabin",
    },
    Plan {
        id: "head",
        min: [7.2, 1.2],
        max: [9.6, 5.2],
        kind: RoomKind::Bath,
        walls: "panel-cabin",
        floor: "deck",
    },
    Plan {
        id: "stores",
        min: [9.6, 1.2],
        max: [14.0, 5.2],
        kind: RoomKind::Store,
        walls: "panel",
        floor: "deck",
    },
    Plan {
        id: "mess",
        min: [0.0, -7.2],
        max: [8.4, -1.2],
        kind: RoomKind::Living,
        walls: "panel-cabin",
        floor: "deck-cabin",
    },
    Plan {
        id: "galley",
        min: [8.4, -5.2],
        max: [14.0, -1.2],
        kind: RoomKind::Kitchen,
        walls: "panel",
        floor: "deck",
    },
];

/// Every doorway: id, centre, width and height.
pub const DOORS: [(&str, [f64; 2], f64, f64); 9] = [
    ("bulkhead-west", [0.0, 0.0], 1.6, 2.2),
    ("bulkhead-east", [14.0, 0.0], 1.6, 2.2),
    ("cabin-1-door", [1.2, 1.2], 1.0, 2.1),
    ("cabin-2-door", [6.0, 1.2], 1.0, 2.1),
    ("head-door", [8.4, 1.2], 1.0, 2.1),
    ("stores-door", [10.8, 1.2], 1.2, 2.1),
    ("mess-arch", [3.6, -1.2], 1.8, 2.2),
    ("galley-door", [10.8, -1.2], 1.0, 2.1),
    ("pass", [8.4, -3.2], 1.6, 2.1),
];

/// Every viewport: id, centre, width, height and sill.
pub const WINDOWS: [(&str, [f64; 2], [f64; 3]); 2] = [
    ("cabin-1-view", [1.8, 5.2], [1.4, 0.8, 1.05]),
    ("cabin-2-view", [5.4, 5.2], [1.4, 0.8, 1.05]),
];

/// The hab's plan.
pub fn plan() -> Floorplan {
    let mut storey = StoreyPlan::new(STOREY, 0, super::DECK, CLEAR);
    for room in &ROOMS {
        let size = [room.max[0] - room.min[0], room.max[1] - room.min[1]];
        storey = storey.room(
            RoomSpec::rect(room.id, room.min, size, room.walls, room.floor, "ceiling")
                .with_baseboard(false)
                .with_cornice(false),
        );
    }
    for (id, at, width, height) in DOORS {
        storey = storey.door(DoorSpec::new(id, at).size(width, height).with_casing(false));
    }
    for (id, at, [width, height, sill]) in WINDOWS {
        storey = storey.window(
            WindowSpec::new(id, at)
                .dimensions(width, height, sill)
                .with_glazing(false),
        );
    }
    let mut plan = Floorplan::new(ID)
        .wall_thicknesses(super::hull::EXTERIOR_WALL, PARTITION)
        .slab_thickness(super::hull::SLAB)
        .exterior_slot("hull")
        .slab_slot("hull")
        .trim_slot("rib")
        .sill_slot("rib")
        .reveal_slot("rib")
        .glass_slot("glass")
        .metal_slot("rib")
        .storey(storey);
    for (slot, key) in super::palette::bindings() {
        plan = plan.material(slot, key);
    }
    plan
}

/// A rotation about `Y`.
fn yaw(angle: f64) -> DQuat {
    DQuat::from_rotation_y(angle)
}

/// The pose of a wall-frame piece at `x` on the corridor's north or south
/// wall.
fn on_corridor(x: f64, north: bool) -> Pose {
    if north {
        Pose::at([x, 0.0, HALF]).rotated(yaw(PI))
    } else {
        Pose::at([x, 0.0, -HALF])
    }
}

/// A kit builder: parts added once, instances in the storey's group.
struct Kit {
    builder: BuildingBuilder,
    parts: std::collections::BTreeSet<String>,
}

impl Kit {
    fn part(&mut self, part: Part) {
        if self.parts.insert(part.id.clone()) {
            let builder = std::mem::replace(&mut self.builder, ashlar::Building::builder("swap"));
            self.builder = builder.part(part);
        }
    }

    fn place(&mut self, id: impl Into<String>, part: &str, pose: Pose) {
        let builder = std::mem::replace(&mut self.builder, ashlar::Building::builder("swap"));
        self.builder = builder.instance(Instance::new(id, part).placed(pose).group(STOREY));
    }

    fn add(&mut self, id: impl Into<String>, part: Part, pose: Pose) {
        let key = part.id.clone();
        self.part(part);
        self.place(id, &key, pose);
    }
}

/// The corridor's bays between its ribs, west to east, clear of the back
/// frame at the west end and the bulkhead's frame at the east.
fn bays() -> Vec<[f64; 2]> {
    let half = structure::RIB * 0.5;
    let mut edges = vec![0.1];
    for x in RIBS {
        edges.push(x - half);
        edges.push(x + half);
    }
    edges.push(LENGTH - doors::BULKHEAD_FRAME[2]);
    edges.chunks(2).map(|pair| [pair[0], pair[1]]).collect()
}

/// The spans of the corridor's `north` or south wall a doorway's frame
/// takes, west to east.
fn openings(north: bool) -> Vec<[f64; 2]> {
    let z = if north { 1.2 } else { -1.2 };
    let mut spans: Vec<[f64; 2]> = DOORS
        .iter()
        .filter(|(_, at, _, _)| (at[1] - z).abs() < 1e-9)
        .map(|(_, at, width, _)| [at[0] - width * 0.5 - 0.25, at[0] + width * 0.5 + 0.25])
        .collect();
    if !north {
        // The service panel in bay 3.
        spans.push([PANEL_X - 0.5, PANEL_X + 0.5]);
    }
    spans.sort_by(|a, b| a[0].total_cmp(&b[0]));
    spans
}

/// Where the corridor's service panel stands on the south wall of bay 3.
pub const PANEL_X: f64 = 6.0;

/// `span` less the doorway spans of `wall`, the pieces longer than `least`.
fn between(span: [f64; 2], wall: &[[f64; 2]], least: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let mut from = span[0];
    for gap in wall {
        if gap[1] <= from || gap[0] >= span[1] {
            continue;
        }
        if gap[0] - from > least {
            out.push([from, gap[0]]);
        }
        from = from.max(gap[1]);
    }
    if span[1] - from > least {
        out.push([from, span[1]]);
    }
    out
}

/// The corridor's structure: ribs, chamfers and strips, trays and bands.
fn corridor_overhead(kit: &mut Kit) -> Result<()> {
    let rib = structure::rib("station-hab:rib", HALF, CLEAR)?;
    for (k, x) in RIBS.iter().enumerate() {
        kit.add(
            format!("rib-{}", k + 1),
            rib.clone(),
            Pose::at([*x, 0.0, 0.0]),
        );
    }
    let mut strip = 0;
    for (k, [a, b]) in bays().into_iter().enumerate() {
        let (length, middle) = (b - a, f64::midpoint(a, b));
        let mm = (length * 1000.0).round();
        for north in [true, false] {
            let lit = (k % 2 == 0) == north;
            let pose = on_corridor(middle, north);
            let side = if north { "n" } else { "s" };
            let chamfer = structure::chamfer(
                &format!("station-hab:chamfer-{mm}-{lit}"),
                length,
                CLEAR,
                lit,
            )?;
            kit.add(format!("chamfer-{}-{side}", k + 1), chamfer, pose);
            if lit {
                strip += 1;
                kit.add(
                    format!("light-strip-corridor-{strip}"),
                    structure::light_strip("station:light-strip")?,
                    pose.compose(structure::strip_pose(CLEAR)),
                );
            }
            let looped = (k % 2 == 1) == north;
            let tray = structure::tray(
                &format!("station-hab:tray-{mm}-{looped}"),
                length - 0.08,
                if looped { 3 } else { 4 },
                looped,
            )?;
            kit.add(format!("tray-{}-{side}", k + 1), tray, pose);
        }
    }
    Ok(())
}

/// The corridor's walls and deck: bands, pipes, the handrail, grilles,
/// guides and the grating.
fn corridor_walls(kit: &mut Kit) -> Result<()> {
    for north in [true, false] {
        let wall = openings(north);
        let side = if north { "n" } else { "s" };
        for (k, bay) in bays().into_iter().enumerate() {
            for (j, [a, b]) in between(bay, &wall, 0.3).into_iter().enumerate() {
                let length = b - a;
                let band = structure::band(
                    &format!("station-hab:band-{}", (length * 1000.0).round()),
                    length,
                )?;
                kit.add(
                    format!("band-{}-{side}-{j}", k + 1),
                    band,
                    on_corridor(f64::midpoint(a, b), north),
                );
            }
        }
    }
    let south: Vec<[f64; 2]> = openings(false)
        .into_iter()
        .filter(|span| !(span[0] < PANEL_X && PANEL_X < span[1] && span[1] - span[0] < 1.01))
        .collect();
    for (k, [a, b]) in between([0.1, LENGTH - doors::BULKHEAD_FRAME[2] - 0.05], &south, 0.5)
        .into_iter()
        .enumerate()
    {
        let length = b - a;
        let flanges: Vec<f64> = RIBS.iter().map(|x| x - a).collect();
        let valve = (a < 6.0 && 6.0 < b).then_some(6.0 - a);
        let mm = (length * 1000.0).round();
        kit.add(
            format!("pipes-{}", k + 1),
            structure::pipe_run(
                &format!("station-hab:pipes-{mm}-{k}"),
                length,
                &flanges,
                valve,
            )?,
            Pose::at([a, 0.0, -HALF]),
        );
        kit.add(
            format!("rail-{}", k + 1),
            structure::handrail(&format!("station-hab:rail-{mm}-{k}"), length, &flanges)?,
            Pose::at([a, 0.0, -HALF]),
        );
    }
    let grille = structure::grille("station:grille")?;
    kit.add("grille-corridor-1", grille.clone(), on_corridor(3.6, true));
    kit.add("grille-corridor-2", grille, on_corridor(8.4, false));
    let guide = structure::light_guide("station:light-guide")?;
    for (k, (x, north)) in [(4.3, true), (12.9, false)].into_iter().enumerate() {
        let pose = on_corridor(x, north).compose(Pose::at([0.0, 0.16, 0.0]));
        kit.add(
            format!("light-guide-corridor-{}", k + 1),
            guide.clone(),
            pose,
        );
    }
    let mut x = 0.2;
    let mut k = 0;
    while x < LENGTH - 0.5 {
        let length = (LENGTH - doors::BULKHEAD_FRAME[2] - 0.05 - x).min(2.4);
        let grating = structure::grating(
            &format!("station-hab:grating-{}", (length * 1000.0).round()),
            length,
        )?;
        k += 1;
        kit.add(
            format!("grating-{k}"),
            grating,
            Pose::at([x + length * 0.5, 0.0, 0.0]),
        );
        x += length;
    }
    Ok(())
}

/// The doors: the east bulkhead and its seal, the west back frame and its
/// seal, cabin-1's hatch, and every other hatch fixed shut.
fn door_kit(kit: &mut Kit, west_built: bool, east_built: bool) -> Result<()> {
    let west = yaw(-FRAC_PI_2);
    let east = yaw(FRAC_PI_2);
    kit.add(
        "door-bulkhead-east",
        doors::bulkhead("station:bulkhead", "bulkhead-east", doors::Bulkhead::Door)?,
        Pose::at([LENGTH, 0.0, 0.0]).rotated(west),
    );
    let collar = 2.0 * super::hull::EXTERIOR_WALL;
    if !east_built {
        kit.add(
            "seal-bulkhead-east",
            doors::bulkhead("station:seal", "bulkhead-east", doors::Bulkhead::Seal)?,
            Pose::at([LENGTH + collar, 0.0, 0.0]).rotated(west),
        );
    }
    kit.add(
        "back-bulkhead-west",
        doors::bulkhead_back("station:bulkhead-back")?,
        Pose::at([0.0, 0.0, 0.0]).rotated(east),
    );
    if !west_built {
        kit.add(
            "seal-bulkhead-west",
            doors::bulkhead("station:seal", "bulkhead-west", doors::Bulkhead::Seal)?,
            Pose::at([-collar, 0.0, 0.0]).rotated(east),
        );
    }
    let half = PARTITION * 0.5;
    let hatch = |width: f64, housing: f64, side: f64, sliding: bool| doors::Hatch {
        width,
        housing,
        side,
        sliding,
    };
    kit.add(
        "door-cabin-1-door",
        doors::hatch(
            "station-hab:hatch-cabin-1",
            "cabin-1-door",
            half,
            hatch(1.0, 1.1, 1.0, true),
        )?,
        Pose::at([1.2, 0.0, 1.2]),
    );
    for (id, at, spec, turned) in [
        (
            "cabin-2-door",
            [6.0, 1.2],
            hatch(1.0, 1.1, -1.0, false),
            false,
        ),
        ("head-door", [8.4, 1.2], hatch(1.0, 0.55, 1.0, false), false),
        (
            "stores-door",
            [10.8, 1.2],
            hatch(1.2, 1.3, 1.0, false),
            false,
        ),
        (
            "galley-door",
            [10.8, -1.2],
            hatch(1.0, 1.1, 1.0, false),
            true,
        ),
    ] {
        let part = doors::hatch(&format!("station-hab:seal-{id}"), id, half, spec)?;
        let pose = Pose::at([at[0], 0.0, at[1]]).rotated(yaw(if turned { PI } else { 0.0 }));
        kit.add(format!("seal-{id}"), part, pose);
    }
    kit.add(
        "arch-mess-arch",
        doors::arch_frame("station:arch-frame", 1.8, 2.2, half)?,
        Pose::at([3.6, 0.0, -1.2]).rotated(yaw(PI)),
    );
    // The mess is bare until it is dressed, and the arch stands in the
    // corridor's first view, so it is shut behind the arch as the other bare
    // rooms' hatches are. Dressing the mess takes this out.
    kit.add(
        "seal-mess-arch",
        doors::arch_seal("station:arch-seal", 1.8, 2.2, half)?,
        Pose::at([3.6, 0.0, -1.2]).rotated(yaw(PI)),
    );
    Ok(())
}

/// The rooms' fittings and lights: viewports, the cabin's rib, desk, shelf
/// and hooks, a ceiling panel in every other room off the corridor, and the
/// cabin's own lights.
fn room_kit(kit: &mut Kit) -> Result<()> {
    let view = viewport::viewport("station:viewport", [1.4, 0.8], super::hull::EXTERIOR_WALL)?;
    for (id, at, [_, height, sill]) in WINDOWS {
        kit.add(
            format!("viewport-{id}"),
            view.clone(),
            Pose::at([at[0], sill + height * 0.5, at[1]]).rotated(yaw(PI)),
        );
    }
    let panel = structure::light_panel("station:light-panel")?;
    for (room, at) in [
        ("cabin-2", [5.4, 3.3]),
        ("head", [8.4, 3.2]),
        ("stores", [11.8, 3.2]),
        ("mess", [4.2, -4.2]),
        ("galley", [11.2, -3.2]),
    ] {
        kit.add(
            format!("light-panel-{room}-1"),
            panel.clone(),
            Pose::at([at[0], CLEAR - 0.05, at[1]]),
        );
    }
    // Cabin-1: a rib across it, the desk on its east wall, the shelf over
    // it, the hooks by the door, a grille low on the south wall.
    let east = 3.6 - PARTITION * 0.5;
    let cabin_half = east * 0.5;
    kit.add(
        "rib-cabin-1",
        structure::rib("station-hab:rib-cabin", cabin_half, CLEAR)?,
        Pose::at([cabin_half, 0.0, 2.4]).rotated(yaw(FRAC_PI_2)),
    );
    let on_east = |z: f64| Pose::at([east, 0.0, z]).rotated(yaw(-FRAC_PI_2));
    kit.add(
        "desk-cabin-1",
        cabin::fold_desk("station:fold-desk")?,
        on_east(DESK_Z),
    );
    kit.add(
        "light-glow-cabin-1-1",
        structure::light_glow("station:light-glow")?,
        on_east(DESK_Z).compose(Pose::at([0.0, cabin::DESK[2] + 0.5, 0.046])),
    );
    kit.add(
        "shelf-cabin-1",
        cabin::shelf("station:shelf")?,
        on_east(DESK_Z),
    );
    // A jacket is 0.9 m of cloth, so its hooks go on the free run of the
    // east wall between the desk and the locker.
    kit.add(
        "hooks-cabin-1",
        cabin::hooks("station:hooks", 2)?,
        on_east(HOOKS_Z),
    );
    kit.add(
        "grille-cabin-1-1",
        structure::grille("station:grille")?,
        Pose::at([1.8, 0.0, 5.2]).rotated(yaw(PI)),
    );
    cabin_lights(kit, east)
}

/// Cabin-1's lights, each where it is seen from the door: a strip on the
/// north wall over the viewport, a short one under the shelf over the desk,
/// the engineer's warm reading lamp on the west wall over her pillow, clear
/// of the bunk's head shelf, and a floor guide beside the bunk for the
/// night.
fn cabin_lights(kit: &mut Kit, east: f64) -> Result<()> {
    let north = 5.2;
    kit.add(
        "light-strip-cabin-1-1",
        structure::light_strip("station:light-strip")?,
        Pose::at([1.8, 2.45, north - 0.042]),
    );
    let [_, depth, top] = cabin::SHELF;
    kit.add(
        "light-strip-cabin-1-2",
        structure::light_strip_of("station:light-strip-short", 0.6)?,
        Pose::at([east - depth * 0.55, top - 0.025 - 0.035, DESK_Z]).rotated(yaw(FRAC_PI_2)),
    );
    kit.add(
        "light-lamp-cabin-1-1",
        structure::light_lamp("station:light-lamp")?,
        Pose::at([0.0, 1.3, 4.62]).rotated(yaw(FRAC_PI_2)),
    );
    kit.add(
        "light-guide-cabin-1-1",
        structure::light_guide("station:light-guide")?,
        Pose::at([1.12, 0.16, north]).rotated(yaw(PI)),
    );
    Ok(())
}

/// The desk's middle along cabin-1's east wall.
pub const DESK_Z: f64 = 3.1;
/// The hooks' middle along cabin-1's east wall.
pub const HOOKS_Z: f64 = 4.15;

/// The hab's shell with its kit and seals, before its things.
///
/// # Errors
///
/// What the plan or a kit part refuses.
pub fn shell() -> Result<ashlar::Building> {
    let west_built = super::neighbour_built(ID, 0)?;
    let east_built = super::neighbour_built(ID, 1)?;
    let mut kit = Kit {
        builder: plan().into_builder()?,
        parts: std::collections::BTreeSet::new(),
    };
    corridor_overhead(&mut kit)?;
    corridor_walls(&mut kit)?;
    door_kit(&mut kit, west_built, east_built)?;
    room_kit(&mut kit)?;
    for (slot, key) in super::palette::bindings() {
        let builder = std::mem::replace(&mut kit.builder, ashlar::Building::builder("swap"));
        kit.builder = builder.material(slot, key);
    }
    Ok(kit.builder.merged().build()?)
}

/// The hab's rooms as the furnisher reads them, each kind set by hand.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<ashlar::furnish::FurnishRoom>> {
    let mut rooms = plan().furnishing_rooms()?;
    for room in &mut rooms {
        if let Some(planned) = ROOMS.iter().find(|r| r.id == room.id) {
            room.kind = planned.kind;
        }
    }
    Ok(rooms)
}

/// The hab, dressed.
///
/// # Errors
///
/// What the shell, the dressing or the checks refuse.
pub fn build() -> Result<Option<Section>> {
    let shell = shell()?;
    let rooms = rooms()?;
    let crew = super::crew::hab_crew();
    let dressed = super::crew::dress_hab(shell, &rooms, &crew)?;
    Ok(Some(Section {
        id: ID,
        plan: plan(),
        rooms,
        crew,
        placements: dressed.placements,
        things: dressed.things,
        building: dressed.building,
    }))
}
