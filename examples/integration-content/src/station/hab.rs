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
use ashlar_showcase::scifi::station::{cabin, doors, galley, structure, viewport};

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
///
/// The head is 2.25 m across, too narrow for a 1 m leaf to slide clear of a
/// 1 m doorway, so its door is 0.8 m and stands west of the middle, its leaf
/// sliding east into a housing inside the room.
pub const DOORS: [(&str, [f64; 2], f64, f64); 9] = [
    ("bulkhead-west", [0.0, 0.0], 1.6, 2.2),
    ("bulkhead-east", [14.0, 0.0], 1.6, 2.2),
    ("cabin-1-door", [1.2, 1.2], 1.0, 2.1),
    ("cabin-2-door", [6.0, 1.2], 1.0, 2.1),
    ("head-door", [7.95, 1.2], 0.8, 2.1),
    ("stores-door", [10.8, 1.2], 1.2, 2.1),
    ("mess-arch", [3.6, -1.2], 1.8, 2.2),
    ("galley-door", [10.8, -1.2], 1.0, 2.1),
    // The way to the arboretum, between the mess's tables; the arboretum's
    // lobby owns the bulkhead.
    ("arboretum-door", [super::arboretum::DOOR_X, -7.2], 1.6, 2.2),
];

/// The serving hatch from the galley to the mess: id, centre, width, height
/// and sill. It is an opening over the galley's counter, not a doorway, so
/// its sill clears the counter's upstand.
pub const PASS: (&str, [f64; 2], [f64; 3]) = ("pass", [8.4, -3.2], [1.6, 1.0, 1.05]);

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
    for (id, at, [width, height, sill]) in WINDOWS.into_iter().chain([PASS]) {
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
/// seal, a sliding hatch into every room off the corridor and the mess's
/// open arch.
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
    // Every room's hatch slides into a housing on the room's side. The
    // galley's is turned, so its room is to the south.
    for (id, at, spec, turned) in [
        (
            "cabin-1-door",
            [1.2, 1.2],
            hatch(1.0, 1.1, 1.0, true),
            false,
        ),
        (
            "cabin-2-door",
            [6.0, 1.2],
            hatch(1.0, 1.1, -1.0, true),
            false,
        ),
        ("head-door", [7.95, 1.2], hatch(0.8, 0.9, 1.0, true), false),
        (
            "stores-door",
            [10.8, 1.2],
            hatch(1.2, 1.3, 1.0, true),
            false,
        ),
        (
            "galley-door",
            [10.8, -1.2],
            hatch(1.0, 1.1, 1.0, true),
            true,
        ),
    ] {
        let room = id.trim_end_matches("-door");
        let part = doors::hatch(&format!("station-hab:hatch-{room}"), id, half, spec)?;
        let pose = Pose::at([at[0], 0.0, at[1]]).rotated(yaw(if turned { PI } else { 0.0 }));
        kit.add(format!("door-{id}"), part, pose);
    }
    // The back frame of the junction with the arboretum, in the mess's south
    // wall between its tables.
    kit.add(
        "back-arboretum-door",
        doors::bulkhead_back("station:bulkhead-back")?,
        Pose::at([super::arboretum::DOOR_X, 0.0, -7.2]),
    );
    kit.add(
        "arch-mess-arch",
        doors::arch_frame("station:arch-frame", 1.8, 2.2, half)?,
        Pose::at([3.6, 0.0, -1.2]).rotated(yaw(PI)),
    );
    Ok(())
}

/// The rooms' fittings and lights: viewports, a ceiling panel in the head,
/// the stores, the mess and the galley, each cabin's fittings and lights,
/// and the service rooms' kit.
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
    for (id, at) in [
        ("head-1", [8.4, 3.6]),
        // Over the aisle in front of the racks, so the light falls on their
        // shelves and not on the floor between them.
        ("stores-1", [11.66, 3.55]),
        ("stores-2", [12.55, 2.45]),
        // The mess is 50 m², three cabins' floor: a row over the counter,
        // the arch and the sideboard, and one over each table.
        ("mess-1", [4.0, -3.4]),
        ("mess-4", [1.3, -3.7]),
        ("mess-5", [6.9, -3.7]),
        ("mess-2", [2.0, -5.8]),
        ("mess-3", [5.6, -5.8]),
        ("galley-1", [11.2, -3.2]),
    ] {
        kit.add(
            format!("light-panel-{id}"),
            panel.clone(),
            Pose::at([at[0], CLEAR - 0.05, at[1]]),
        );
    }
    for cabin in &CABINS {
        cabin_kit(kit, cabin)?;
    }
    galley_kit(kit)?;
    mess_kit(kit)?;
    head_kit(kit)?;
    // A strip over the racks on the north wall, lighting their shelves.
    kit.add(
        "light-strip-stores-1",
        structure::light_strip("station:light-strip")?,
        Pose::at([11.65, 2.45, 5.2 - 0.042]),
    );
    kit.add(
        "tools-stores-1",
        galley::tool_board("station-hab:tool-board", 1.6)?,
        Pose::at([STORES_WEST, 0.0, 3.2]).rotated(yaw(FRAC_PI_2)),
    );
    Ok(())
}

/// A cabin's walls and where its fittings go: its id, its west and east
/// wall faces, whether the desk is on the east wall (the bunk on the west)
/// and the middle of its viewport.
pub struct Cabin {
    /// The room's id.
    pub id: &'static str,
    /// The west wall's face.
    pub west: f64,
    /// The east wall's face.
    pub east: f64,
    /// Whether the desk is on the east wall and the bunk on the west.
    pub desk_east: bool,
    /// The middle of the viewport along the north wall.
    pub view: f64,
}

impl Cabin {
    /// The face of the wall the desk, shelf and hooks hang on.
    #[must_use]
    pub const fn desk_wall(&self) -> f64 {
        if self.desk_east { self.east } else { self.west }
    }

    /// The face of the wall the bunk stands against.
    #[must_use]
    pub const fn bunk_wall(&self) -> f64 {
        if self.desk_east { self.west } else { self.east }
    }

    /// `+1` when the room lies towards `+X` of the desk's wall, `-1` when
    /// towards `-X`.
    #[must_use]
    pub const fn inward(&self) -> f64 {
        if self.desk_east { -1.0 } else { 1.0 }
    }

    /// The turn that faces a piece on the desk's wall into the room.
    const fn desk_turn(&self) -> f64 {
        if self.desk_east {
            -FRAC_PI_2
        } else {
            FRAC_PI_2
        }
    }
}

/// The two cabins: the engineer's, desk on the east wall, and the
/// botanist's, its mirror, desk on the west wall.
pub const CABINS: [Cabin; 2] = [
    Cabin {
        id: "cabin-1",
        west: 0.0,
        east: 3.6 - PARTITION * 0.5,
        desk_east: true,
        view: 1.8,
    },
    Cabin {
        id: "cabin-2",
        west: 3.6 + PARTITION * 0.5,
        east: 7.2 - PARTITION * 0.5,
        desk_east: false,
        view: 5.4,
    },
];

/// The stores' west wall face.
pub const STORES_WEST: f64 = 9.6 + PARTITION * 0.5;

/// A cabin's fittings and lights: a rib across it, the desk with its
/// screen, the shelf over it and the hooks on its wall, a grille low under
/// the viewport, and the lights each seen from the door: a strip over the
/// viewport, a short one under the shelf over the desk, a warm reading lamp
/// over the pillow clear of the bunk's head shelf, and a floor guide beside
/// the bunk for the night.
fn cabin_kit(kit: &mut Kit, cabin: &Cabin) -> Result<()> {
    let id = cabin.id;
    let half = (cabin.east - cabin.west) * 0.5;
    kit.add(
        format!("rib-{id}"),
        structure::rib(&format!("station-hab:rib-{id}"), half, CLEAR)?,
        Pose::at([cabin.west + half, 0.0, 2.4]).rotated(yaw(FRAC_PI_2)),
    );
    let wall = cabin.desk_wall();
    let on_wall = |z: f64| Pose::at([wall, 0.0, z]).rotated(yaw(cabin.desk_turn()));
    kit.add(
        format!("desk-{id}"),
        cabin::fold_desk("station:fold-desk")?,
        on_wall(DESK_Z),
    );
    kit.add(
        format!("light-glow-{id}-1"),
        structure::light_glow("station:light-glow")?,
        on_wall(DESK_Z).compose(Pose::at([0.0, cabin::DESK[2] + 0.5, 0.046])),
    );
    kit.add(
        format!("shelf-{id}"),
        cabin::shelf("station:shelf")?,
        on_wall(DESK_Z),
    );
    // What hangs is 0.3 to 0.9 m of cloth or bag, so the hooks go on the free
    // run of the desk's wall between the desk and the locker.
    kit.add(
        format!("hooks-{id}"),
        cabin::hooks("station:hooks", 2)?,
        on_wall(HOOKS_Z),
    );
    // A kit bag on the first hook; the second is free.
    kit.add(
        format!("bag-{id}"),
        cabin::bag("station:bag", [-0.1, cabin::HOOKS[0]])?,
        on_wall(HOOKS_Z),
    );
    let north = 5.2;
    kit.add(
        format!("grille-{id}-1"),
        structure::grille("station:grille")?,
        Pose::at([cabin.view, 0.0, north]).rotated(yaw(PI)),
    );
    kit.add(
        format!("light-strip-{id}-1"),
        structure::light_strip("station:light-strip")?,
        Pose::at([cabin.view, 2.45, north - 0.042]),
    );
    let [_, depth, top] = cabin::SHELF;
    kit.add(
        format!("light-strip-{id}-2"),
        structure::light_strip_of("station:light-strip-short", 0.6)?,
        Pose::at([
            wall + cabin.inward() * depth * 0.55,
            top - 0.025 - 0.035,
            DESK_Z,
        ])
        .rotated(yaw(FRAC_PI_2)),
    );
    let bunk = cabin.bunk_wall();
    kit.add(
        format!("light-lamp-{id}-1"),
        structure::light_lamp("station:light-lamp")?,
        Pose::at([bunk, 1.3, 4.62]).rotated(yaw(-cabin.desk_turn())),
    );
    kit.add(
        format!("light-guide-{id}-1"),
        structure::light_guide("station:light-guide")?,
        Pose::at([bunk - cabin.inward() * 1.12, 0.16, north]).rotated(yaw(PI)),
    );
    Ok(())
}

/// The galley's south wall face.
const GALLEY_SOUTH: f64 = -5.2;
/// The galley's east wall face.
const GALLEY_EAST: f64 = 14.0;
/// The galley's west wall face, on the pass.
const GALLEY_WEST: f64 = 8.4 + PARTITION * 0.5;
/// The mess's north wall face.
const MESS_NORTH: f64 = -1.2 - PARTITION * 0.5;

/// Where the galley's long counter runs along its south wall: its middle,
/// its length and the sink's offset along it.
pub const GALLEY_COUNTER: [f64; 3] = [10.2, 3.3, -0.5];
/// The dispenser counter's middle along the galley's east wall.
pub const DISPENSER_Z: f64 = -2.95;

/// The galley: the long counter with its sink under overhead lockers and a
/// strip light, the oven stack beside it, the cold store and the dispenser
/// counter on the east wall, and a counter under the pass.
fn galley_kit(kit: &mut Kit) -> Result<()> {
    let [middle, length, sink] = GALLEY_COUNTER;
    let south = Pose::at([middle, 0.0, GALLEY_SOUTH]);
    kit.add(
        "counter-galley-1",
        galley::counter("station-hab:counter-sink", length, Some(sink))?,
        south,
    );
    kit.add(
        "lockers-galley-1",
        galley::lockers("station-hab:lockers-galley", length)?,
        south,
    );
    kit.add(
        "light-strip-galley-1",
        structure::light_strip_of("station:light-strip-1200", 1.2)?,
        Pose::at([middle, galley::LOCKER[0] - 0.055, GALLEY_SOUTH + 0.26]),
    );
    kit.add(
        "oven-galley-1",
        galley::oven("station:oven")?,
        Pose::at([
            middle + length * 0.5 + 0.05 + galley::OVEN[0] * 0.5,
            0.0,
            GALLEY_SOUTH,
        ]),
    );
    let east = |z: f64| Pose::at([GALLEY_EAST, 0.0, z]).rotated(yaw(-FRAC_PI_2));
    kit.add(
        "cold-store-galley-1",
        galley::cold_store("station:cold-store")?,
        east(-4.35),
    );
    kit.add(
        "counter-galley-2",
        galley::counter("station-hab:counter-1200", 1.2, None)?,
        east(DISPENSER_Z),
    );
    kit.add(
        "dispenser-galley-1",
        galley::dispenser("station:dispenser")?,
        east(DISPENSER_Z - 0.3).compose(Pose::at([0.0, galley::COUNTER[0], 0.0])),
    );
    // A strip over the dispenser and the cold store on the east wall.
    kit.add(
        "light-strip-galley-2",
        structure::light_strip("station:light-strip")?,
        east(-3.6).compose(Pose::at([0.0, 2.45, 0.042])),
    );
    kit.add(
        "counter-galley-3",
        galley::counter("station-hab:counter-2000", 2.0, None)?,
        Pose::at([GALLEY_WEST, 0.0, PASS.1[1]]).rotated(yaw(FRAC_PI_2)),
    );
    Ok(())
}

/// The mess's tables, against the south wall.
pub const MESS_TABLES: [[f64; 2]; 2] = [[1.85, -6.29], [5.75, -6.29]];

/// The mess: two tables against the south wall either side of the doorway
/// to the arboretum, a sideboard under lockers
/// on the north wall east of the arch with a strip under them, and a
/// counter on the west wall under the wall screen that shows the planet.
fn mess_kit(kit: &mut Kit) -> Result<()> {
    let table = galley::table("station-hab:mess-table", 1.8)?;
    for (k, [x, z]) in MESS_TABLES.into_iter().enumerate() {
        kit.add(
            format!("table-mess-{}", k + 1),
            table.clone(),
            Pose::at([x, 0.0, z]).rotated(yaw(FRAC_PI_2)),
        );
    }
    let north = Pose::at([6.25, 0.0, MESS_NORTH]).rotated(yaw(PI));
    kit.add(
        "counter-mess-1",
        galley::counter("station-hab:counter-3000", 3.0, None)?,
        north,
    );
    kit.add(
        "lockers-mess-1",
        galley::lockers("station-hab:lockers-mess", 3.0)?,
        north,
    );
    kit.add(
        "light-strip-mess-1",
        structure::light_strip_of("station:light-strip-1200", 1.2)?,
        north.compose(Pose::at([0.0, galley::LOCKER[0] - 0.055, 0.26])),
    );
    // Night guides low on the walls, on the west wall by the lockers and on
    // the east wall under the pass.
    let guide = structure::light_guide("station:light-guide")?;
    kit.add(
        "light-guide-mess-1",
        guide.clone(),
        Pose::at([0.0, 0.16, -2.98]).rotated(yaw(FRAC_PI_2)),
    );
    kit.add(
        "light-guide-mess-2",
        guide,
        Pose::at([8.4 - PARTITION * 0.5, 0.16, -5.1]).rotated(yaw(-FRAC_PI_2)),
    );
    let west = Pose::at([0.0, 0.0, -4.4]).rotated(yaw(FRAC_PI_2));
    kit.add(
        "counter-mess-2",
        galley::counter("station-hab:counter-2400", 2.4, None)?,
        west,
    );
    kit.add(
        "screen-mess-1",
        galley::wall_screen("station:wall-screen", [1.2, 0.7])?,
        west.compose(Pose::at([0.0, 1.3, 0.0])),
    );
    kit.add(
        "light-glow-mess-1",
        structure::light_glow("station:light-glow")?,
        west.compose(Pose::at([0.0, 1.65, 0.05])),
    );
    Ok(())
}

/// The head: the wash unit on the east wall under a strip, the toilet on the
/// north wall, and the first-aid cabinet and the towel rail on the west.
fn head_kit(kit: &mut Kit) -> Result<()> {
    let (west, east) = (7.2 + PARTITION * 0.5, 9.6 - PARTITION * 0.5);
    let wash = Pose::at([east, 0.0, 3.2]).rotated(yaw(-FRAC_PI_2));
    kit.add("wash-head-1", galley::wash_unit("station:wash-unit")?, wash);
    kit.add(
        "light-strip-head-1",
        structure::light_strip_of("station:light-strip-short", 0.6)?,
        wash.compose(Pose::at([0.0, 1.95, 0.07])),
    );
    kit.add(
        "toilet-head-1",
        galley::toilet("station:toilet")?,
        Pose::at([8.4, 0.0, 5.2]).rotated(yaw(PI)),
    );
    let on_west = |z: f64| Pose::at([west, 0.0, z]).rotated(yaw(FRAC_PI_2));
    kit.add(
        "first-aid-head-1",
        galley::first_aid("station:first-aid")?,
        on_west(2.9),
    );
    kit.add(
        "towels-head-1",
        galley::towel_rail("station:towel-rail")?,
        on_west(4.2),
    );
    Ok(())
}

/// The desk's middle along its cabin's wall.
pub const DESK_Z: f64 = 3.1;
/// The hooks' middle along their cabin's wall.
pub const HOOKS_Z: f64 = 4.15;

/// Whether `point` lies inside `ring`, by the crossings of a ray along `+X`.
fn in_ring(ring: &[[f64; 2]], point: [f64; 2]) -> bool {
    let mut inside = false;
    for (k, a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % ring.len()];
        if (a[1] > point[1]) != (b[1] > point[1]) {
            let x = a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if point[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// A kick plate along the foot of every wall of every room, broken at its
/// doorways. The deck's dirt and the scuffs of boots gather there, which a
/// wall panel's own dirt, repeating with its panels, does not show.
fn kick_plates(kit: &mut Kit, rooms: &[ashlar::furnish::FurnishRoom]) -> Result<()> {
    let mut count = 0;
    for room in rooms {
        let ring = &room.ring;
        for (k, a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            let along = [b[0] - a[0], b[1] - a[1]];
            let length = along[0].hypot(along[1]);
            if length < 0.4 {
                continue;
            }
            let dir = [along[0] / length, along[1] / length];
            let mid = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
            let mut normal = [-dir[1], dir[0]];
            if !in_ring(ring, [mid[0] + normal[0] * 0.05, mid[1] + normal[1] * 0.05]) {
                normal = [dir[1], -dir[0]];
            }
            // Each doorway on this wall, as a span along it.
            let mut gaps: Vec<[f64; 2]> = room
                .openings
                .iter()
                .filter(|o| o.door)
                .filter_map(|o| {
                    let off = [o.at[0] - a[0], o.at[1] - a[1]];
                    let out = off[0] * normal[0] + off[1] * normal[1];
                    let t = off[0] * dir[0] + off[1] * dir[1];
                    (out.abs() < 0.2 && t > -0.1 && t < length + 0.1)
                        .then_some([t - o.width * 0.5 - 0.05, t + o.width * 0.5 + 0.05])
                })
                .collect();
            gaps.sort_by(|p, q| p[0].total_cmp(&q[0]));
            for [from, to] in between([0.0, length], &gaps, 0.3) {
                let size = to - from;
                let t = f64::midpoint(from, to);
                count += 1;
                kit.add(
                    format!("kick-{}-{count}", room.id),
                    structure::kick(
                        &format!("station-hab:kick-{}", (size * 1000.0).round()),
                        size,
                    )?,
                    Pose::at([a[0] + dir[0] * t, room.floor, a[1] + dir[1] * t])
                        .rotated(yaw(normal[0].atan2(normal[1]))),
                );
            }
        }
    }
    Ok(())
}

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
    kick_plates(&mut kit, &rooms()?)?;
    for (slot, key) in super::palette::bindings() {
        let builder = std::mem::replace(&mut kit.builder, ashlar::Building::builder("swap"));
        kit.builder = builder.material(slot, key);
    }
    Ok(kit.builder.merged().build()?)
}

/// The hab's rooms as the furnisher reads them, each kind set by hand.
///
/// The pass is left out of the mess's and the galley's openings. The hull
/// rings every opening a room lists that is not a door as a viewport on the
/// outside of its wall, and the pass is a hatch over a counter between two
/// rooms, so it would hang a bezel in the galley.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<ashlar::furnish::FurnishRoom>> {
    let mut rooms = plan().furnishing_rooms()?;
    let (_, [x, z], _) = PASS;
    for room in &mut rooms {
        if let Some(planned) = ROOMS.iter().find(|r| r.id == room.id) {
            room.kind = planned.kind;
        }
        room.openings
            .retain(|o| o.door || (o.at[0] - x).abs() > 0.2 || (o.at[1] - z).abs() > 0.2);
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
