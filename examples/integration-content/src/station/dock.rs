//! The station's dock, at the spine's west end: the docking collar where the
//! shuttle's hatch is sealed on, the airlock, and the dock hall that opens
//! onto the hab.
//!
//! The collar is a box room with a boarding tube's liner standing in it.
//! The airlock is as wide as a bulkhead's frame, so each of its two heavy
//! doors fills an end wall, and both doors face into it. The dock hall is
//! the rough end of the station: cargo racks along its south wall, a painted
//! pallet bay in front of them, crates in every corner, the suit lockers
//! and the dock's console along the north wall, and its viewport between
//! them. The dock owns the leaf of the bulkhead it shares with the hab.
//!
//! The hab's ring stands at `x = 0` and its wall outside it, so the dock's
//! ring ends 0.6 m short of it and the two walls make the junction's collar.
//!
//! The helpers here that stand a section's kit, put things down by hand and
//! hold them are the bridge's too.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use ashlar::furnish::{FurnishRoom, Furnished, RoomKind};
use ashlar::glam::DQuat;
use ashlar::{
    Building, BuildingBuilder, DoorSpec, Floorplan, Instance, Part, Pose, RoomSpec, StoreyPlan,
    WindowSpec,
};
use ashlar_showcase::parametric;
use ashlar_showcase::scifi::station::{dock as kit, doors, structure, viewport};
use ashlar_showcase::things::rules;
use ashlar_things::{
    ApplyOptions, ContentRule, Dressing, Exposure, Kit, Placement, ThingRequest, Value, apply_with,
    by_hand, check, dress_contents, outside_rooms, overlaps, walkable,
};

use super::crew::{Dressed, WALKER};
use super::{Section, hull};

/// The section's key.
pub const ID: &str = "station-dock";
/// Whether the dock is built: what the hab may ask before it seals its west
/// doorway, without building the dock to find out.
pub const BUILT: bool = true;
/// The clear height of every dock room.
pub const CLEAR: f64 = 2.8;
/// The partitions' thickness.
pub const PARTITION: f64 = 0.15;
/// The storey, and the merge group the kit joins.
pub const STOREY: &str = "deck";
/// The dock hall's east wall face, 0.6 m short of the hab's ring.
pub const EAST: f64 = -0.6;

/// A room's id, ring corners, kind, and its wall and floor slots.
pub(super) type RoomPlan = (
    &'static str,
    [f64; 2],
    [f64; 2],
    RoomKind,
    &'static str,
    &'static str,
);

/// Every room of the dock.
const ROOMS: [RoomPlan; 3] = [
    (
        "collar",
        [-17.0, -1.0],
        [-14.0, 1.0],
        RoomKind::Hall,
        "panel-dock",
        "deck-dock",
    ),
    (
        "airlock",
        [-14.0, -1.8],
        [-10.5, 1.8],
        RoomKind::Other,
        "panel-dock",
        "deck-dock",
    ),
    (
        "dock",
        [-10.5, -4.0],
        [EAST, 4.0],
        RoomKind::Store,
        "panel-dock",
        "deck-dock",
    ),
];

/// Every doorway: id, centre, width and height.
pub const DOORS: [(&str, [f64; 2], f64, f64); 3] = [
    ("airlock-outer", [-14.0, 0.0], 1.6, 2.2),
    ("airlock-inner", [-10.5, 0.0], 1.6, 2.2),
    ("bulkhead-east", [EAST, 0.0], 1.6, 2.2),
];

/// The dock hall's viewport: id, centre, width, height and sill.
pub const WINDOWS: [(&str, [f64; 2], [f64; 3]); 1] = [("dock-view", [-5.25, 4.0], [2.4, 1.0, 1.0])];

/// The dock hall's ribs.
pub const RIBS: [f64; 2] = [-7.5, -3.0];

/// The slots the dock binds over the station's palette.
const SLOTS: [(&str, &str); 3] = [
    ("panel-dock", "station:panel-dock"),
    ("deck-dock", "station:dock-deck"),
    ("band", "station:band-dock"),
];

/// A section's plan over `rooms`, `doors` and `windows`, on one storey
/// `clear` high, its slots bound to the palette and then to `slots`.
pub(super) fn plan_of(
    id: &str,
    clear: f64,
    rooms: &[RoomPlan],
    doors: &[(&str, [f64; 2], f64, f64)],
    windows: &[(&str, [f64; 2], [f64; 3])],
    slots: &[(&str, &str)],
) -> Floorplan {
    let mut storey = StoreyPlan::new(STOREY, 0, super::DECK, clear);
    for (room, min, max, _, walls, floor) in rooms {
        let size = [max[0] - min[0], max[1] - min[1]];
        storey = storey.room(
            RoomSpec::rect(*room, *min, size, *walls, *floor, "ceiling")
                .with_baseboard(false)
                .with_cornice(false),
        );
    }
    for (door, at, width, height) in doors {
        storey = storey.door(
            DoorSpec::new(*door, *at)
                .size(*width, *height)
                .with_casing(false),
        );
    }
    for (window, at, [width, height, sill]) in windows {
        storey = storey.window(
            WindowSpec::new(*window, *at)
                .dimensions(*width, *height, *sill)
                .with_glazing(false),
        );
    }
    let mut plan = Floorplan::new(id)
        .wall_thicknesses(hull::EXTERIOR_WALL, PARTITION)
        .slab_thickness(hull::SLAB)
        .exterior_slot("hull")
        .slab_slot("hull")
        .trim_slot("rib")
        .sill_slot("rib")
        .reveal_slot("rib")
        .glass_slot("glass")
        .metal_slot("rib")
        .storey(storey);
    for (slot, key) in super::palette::bindings()
        .into_iter()
        .chain(slots.iter().copied())
    {
        plan = plan.material(slot, key);
    }
    plan
}

/// A section's rooms as the furnisher reads them, each kind as `rooms` says.
pub(super) fn rooms_of(plan: &Floorplan, rooms: &[RoomPlan]) -> Result<Vec<FurnishRoom>> {
    let mut out = plan.furnishing_rooms()?;
    for room in &mut out {
        if let Some((_, _, _, kind, _, _)) = rooms.iter().find(|r| r.0 == room.id) {
            room.kind = *kind;
        }
    }
    Ok(out)
}

/// The dock's plan.
pub fn plan() -> Floorplan {
    plan_of(ID, CLEAR, &ROOMS, &DOORS, &WINDOWS, &SLOTS)
}

/// A rotation of `degrees` about `Y`.
pub(super) fn yaw(degrees: f64) -> DQuat {
    DQuat::from_rotation_y(degrees.to_radians())
}

/// A section's shell as it is built: each part added once, every instance
/// in the storey's group.
pub(super) struct Shell {
    builder: BuildingBuilder,
    parts: BTreeSet<String>,
}

impl Shell {
    /// The shell of `plan`, with no kit yet.
    pub(super) fn new(plan: &Floorplan) -> Result<Self> {
        Ok(Self {
            builder: plan.clone().into_builder()?,
            parts: BTreeSet::new(),
        })
    }

    /// Place `part` as the instance `id` at `pose`, adding the part the
    /// first time it is seen.
    pub(super) fn add(&mut self, id: impl Into<String>, part: Part, pose: Pose) {
        let key = part.id.clone();
        let builder = std::mem::replace(&mut self.builder, Building::builder("swap"));
        let builder = if self.parts.insert(key.clone()) {
            builder.part(part)
        } else {
            builder
        };
        self.builder = builder.instance(Instance::new(id, key).placed(pose).group(STOREY));
    }

    /// Declare a room the plan does not have: one the kit builds round
    /// itself, as the arboretum's dome.
    pub(super) fn room(&mut self, room: ashlar::Room) {
        let builder = std::mem::replace(&mut self.builder, Building::builder("swap"));
        self.builder = builder.room(room);
    }

    /// The shell, merged, with the palette and then `slots` bound.
    pub(super) fn build(self, slots: &[(&str, &str)]) -> Result<Building> {
        let mut builder = self.builder;
        for (slot, key) in super::palette::bindings()
            .into_iter()
            .chain(slots.iter().copied())
        {
            builder = builder.material(slot, key);
        }
        Ok(builder.merged().build()?)
    }
}

/// The pose of a piece on the wall at `x` facing `+Z` (`north` false, the
/// south wall at `z`) or `-Z` (the north wall at `z`).
fn on_wall(x: f64, z: f64, north: bool) -> Pose {
    if north {
        Pose::at([x, 0.0, z]).rotated(yaw(180.0))
    } else {
        Pose::at([x, 0.0, z])
    }
}

/// The collar: the tube's liner and ribs, the shuttle's hatch on the end
/// wall, a grating down the tube, two short strips in its crown and a guide
/// low on its side.
fn collar_kit(shell: &mut Shell) -> Result<()> {
    let (west, east) = (-17.0, -14.0 - PARTITION * 0.5);
    shell.add(
        "liner-collar",
        kit::collar_liner(
            "station-dock:collar-liner",
            east - west,
            1.0,
            CLEAR,
            [1.6, 2.2],
        )?,
        Pose::at([west, 0.0, 0.0]),
    );
    shell.add(
        "hatch-shuttle",
        kit::shuttle_hatch("station:shuttle-hatch")?,
        Pose::at([west, 0.0, 0.0]).rotated(yaw(90.0)),
    );
    shell.add(
        "grating-collar",
        structure::grating("station-dock:grating-collar", 2.7)?,
        Pose::at([-15.6, 0.0, 0.0]),
    );
    // One, between two rib rings, which stand every 0.6 m from a half pitch
    // in: the tube is small, and two lit it flat.
    shell.add(
        "light-strip-collar-1",
        structure::light_strip_of("station:light-strip-collar", 0.4)?,
        Pose::at([west + 1.8, kit::TUBE[1] - 0.004, 0.0]),
    );
    shell.add(
        "light-guide-collar-1",
        structure::light_guide("station:light-guide")?,
        Pose::at([-15.5, 0.16, kit::TUBE[0]]).rotated(yaw(180.0)),
    );
    Ok(())
}

/// The airlock's two heavy doors, each facing into it with its dressing, the
/// back frame on the dock's side, its ribs, chamfers and grating, a cycle
/// panel by each door, the vents, the beacon and the ceiling panel.
fn airlock_kit(shell: &mut Shell) -> Result<()> {
    let (outer, inner) = (-14.0 + PARTITION * 0.5, -10.5 - PARTITION * 0.5);
    let dressing = kit::airlock_dressing("station:airlock-dressing")?;
    for (door, x, turn) in [("outer", outer, 90.0), ("inner", inner, -90.0)] {
        let pose = Pose::at([x, 0.0, 0.0]).rotated(yaw(turn));
        let part = doors::bulkhead(
            &format!("station-dock:bulkhead-{door}"),
            &format!("airlock-{door}"),
            doors::Bulkhead::Door,
        )?;
        shell.add(format!("door-airlock-{door}"), part, pose);
        shell.add(format!("dressing-airlock-{door}"), dressing.clone(), pose);
    }
    shell.add(
        "back-airlock-inner",
        doors::bulkhead_back("station:bulkhead-back")?,
        Pose::at([-10.5 + PARTITION * 0.5, 0.0, 0.0]).rotated(yaw(90.0)),
    );
    let half = 1.8;
    let rib = structure::rib("station-dock:rib-airlock", half, CLEAR)?;
    let ribs = [-12.95, -11.55];
    for (k, x) in ribs.iter().enumerate() {
        shell.add(
            format!("rib-airlock-{}", k + 1),
            rib.clone(),
            Pose::at([*x, 0.0, 0.0]),
        );
    }
    let face = doors::BULKHEAD_FRAME[2];
    let r = structure::RIB * 0.5;
    let bays = [
        [outer + face, ribs[0] - r],
        [ribs[0] + r, ribs[1] - r],
        [ribs[1] + r, inner - face],
    ];
    for (k, [a, b]) in bays.into_iter().enumerate() {
        let length = b - a;
        let chamfer = structure::chamfer(
            &format!("station-dock:chamfer-{}", (length * 1000.0).round()),
            length,
            CLEAR,
            false,
        )?;
        for north in [true, false] {
            let z = if north { half } else { -half };
            let side = if north { "n" } else { "s" };
            shell.add(
                format!("chamfer-airlock-{}-{side}", k + 1),
                chamfer.clone(),
                on_wall(f64::midpoint(a, b), z, north),
            );
        }
    }
    shell.add(
        "grating-airlock",
        structure::grating("station-dock:grating-airlock", 2.9)?,
        Pose::at([-12.25, 0.0, 0.0]),
    );
    // A cycle panel by each door, on the north wall: by the inner door,
    // and by the outer one, west of the suit lockers, which hid the inner
    // door's panel from anyone coming in from the collar.
    for (id, glow, x) in [
        ("airlock-panel", "light-glow-airlock-1", -11.1),
        ("airlock-panel-outer", "light-glow-airlock-2", -13.35),
    ] {
        shell.add(
            id,
            kit::cycle_panel("station:cycle-panel")?,
            on_wall(x, half, true).compose(Pose::at([0.0, 1.3, 0.0])),
        );
        shell.add(
            glow,
            structure::light_glow("station:light-glow")?,
            on_wall(x, half, true).compose(Pose::at([0.0, 1.4, 0.035])),
        );
    }
    let vent = structure::vent("station:vent")?;
    for (k, north) in [true, false].into_iter().enumerate() {
        let z = if north { half } else { -half };
        shell.add(
            format!("vent-airlock-{}", k + 1),
            vent.clone(),
            on_wall(-13.35, z, north).compose(Pose::at([0.0, 2.2, 0.0])),
        );
    }
    shell.add(
        "light-guide-airlock-1",
        kit::beacon("station:beacon")?,
        Pose::at([-12.25, CLEAR - 0.1, -0.6]),
    );
    shell.add(
        "light-panel-airlock-1",
        structure::light_panel("station:light-panel")?,
        Pose::at([-12.25, CLEAR - 0.05, 0.5]),
    );
    Ok(())
}

/// The bays between the dock hall's ribs, west to east.
fn hall_bays() -> [[f64; 2]; 3] {
    let r = structure::RIB * 0.5;
    [
        [-10.45, RIBS[0] - r],
        [RIBS[0] + r, RIBS[1] - r],
        [RIBS[1] + r, EAST - 0.05],
    ]
}

/// The dock hall: the bulkhead onto the hab, the ribs, and lit chamfers,
/// trays and the band along both long walls; then [`hall_floor`].
fn hall_kit(shell: &mut Shell) -> Result<()> {
    shell.add(
        "door-bulkhead-east",
        doors::bulkhead("station:bulkhead", "bulkhead-east", doors::Bulkhead::Door)?,
        Pose::at([EAST, 0.0, 0.0]).rotated(yaw(-90.0)),
    );
    let half = 4.0;
    let rib = structure::rib("station-dock:rib", half, CLEAR)?;
    for (k, x) in RIBS.iter().enumerate() {
        shell.add(
            format!("rib-dock-{}", k + 1),
            rib.clone(),
            Pose::at([*x, 0.0, 0.0]),
        );
    }
    let (view_at, [view_w, _, _]) = (WINDOWS[0].1, WINDOWS[0].2);
    let mut strip = 0;
    for (k, [a, b]) in hall_bays().into_iter().enumerate() {
        let (length, middle) = (b - a, f64::midpoint(a, b));
        let mm = (length * 1000.0).round();
        for north in [true, false] {
            let z = if north { half } else { -half };
            let side = if north { "n" } else { "s" };
            let pose = on_wall(middle, z, north);
            let chamfer = structure::chamfer(
                &format!("station-dock:chamfer-{mm}-lit"),
                length,
                CLEAR,
                true,
            )?;
            shell.add(format!("chamfer-dock-{}-{side}", k + 1), chamfer, pose);
            strip += 1;
            shell.add(
                format!("light-strip-dock-{strip}"),
                structure::light_strip("station:light-strip")?,
                pose.compose(structure::strip_pose(CLEAR)),
            );
            let looped = (k % 2 == 1) == north;
            shell.add(
                format!("tray-dock-{}-{side}", k + 1),
                structure::tray(
                    &format!("station-dock:tray-{mm}-{looped}"),
                    length - 0.08,
                    if looped { 3 } else { 5 },
                    looped,
                )?,
                pose,
            );
            // The band, broken by the viewport's flange.
            let gap = if north {
                [
                    view_at[0] - view_w * 0.5 - 0.17,
                    view_at[0] + view_w * 0.5 + 0.17,
                ]
            } else {
                [f64::INFINITY, f64::INFINITY]
            };
            let pieces: Vec<[f64; 2]> = if gap[0] > a && gap[1] < b {
                vec![[a, gap[0]], [gap[1], b]]
            } else {
                vec![[a, b]]
            };
            for (j, [p, q]) in pieces.into_iter().enumerate() {
                let band = structure::band(
                    &format!("station-dock:band-{}", ((q - p) * 1000.0).round()),
                    q - p,
                )?;
                shell.add(
                    format!("band-dock-{}-{side}-{j}", k + 1),
                    band,
                    on_wall(f64::midpoint(p, q), z, north),
                );
            }
        }
    }
    hall_floor(shell)
}

/// The dock hall's viewport, the grating down the aisle, the crane over the
/// pallet bay and the bay itself, the ceiling panels, a grille and the
/// floor guides.
fn hall_floor(shell: &mut Shell) -> Result<()> {
    let half = 4.0;
    let (view_at, [view_w, view_h, sill]) = (WINDOWS[0].1, WINDOWS[0].2);
    shell.add(
        "viewport-dock-view",
        viewport::viewport(
            "station:viewport-dock",
            [view_w, view_h],
            hull::EXTERIOR_WALL,
        )?,
        Pose::at([view_at[0], sill + view_h * 0.5, view_at[1]]).rotated(yaw(180.0)),
    );
    let mut x = -10.3;
    let mut k = 0;
    while x < EAST - doors::BULKHEAD_FRAME[2] - 0.6 {
        let length = (EAST - doors::BULKHEAD_FRAME[2] - 0.05 - x).min(2.4);
        k += 1;
        shell.add(
            format!("grating-dock-{k}"),
            structure::grating(
                &format!("station-dock:grating-{}", (length * 1000.0).round()),
                length,
            )?,
            Pose::at([x + length * 0.5, 0.0, 0.0]),
        );
        x += length;
    }
    // A travelling crane over the pallet bay, its rails under the ribs'
    // beams and its hook let down over the crates.
    shell.add(
        "gantry-dock",
        kit::gantry(
            "station-dock:gantry",
            [-10.2 - PALLET[0], EAST - 0.4 - PALLET[0]],
            [-3.2, 0.3],
            [CLEAR - structure::BEAM, CLEAR],
            PALLET[1],
            1.75,
        )?,
        Pose::at([PALLET[0], 0.0, 0.0]),
    );
    shell.add(
        "pallet-dock-1",
        kit::pallet_line("station-dock:pallet-bay", PALLET_SIZE)?,
        Pose::at([PALLET[0], 0.0, PALLET[1]]),
    );
    shell.add(
        "grille-dock-1",
        structure::grille("station:grille")?,
        Pose::at([EAST, 0.0, 3.45]).rotated(yaw(-90.0)),
    );
    let panel = structure::light_panel("station:light-panel")?;
    for (k, x) in [-1.8, -9.0].into_iter().enumerate() {
        shell.add(
            format!("light-panel-dock-{}", k + 1),
            panel.clone(),
            Pose::at([x, CLEAR - 0.05, 1.9]),
        );
    }
    let guide = structure::light_guide("station:light-guide")?;
    for (k, (x, north)) in [(-2.4, true), (-8.0, false)].into_iter().enumerate() {
        let z = if north { half } else { -half };
        shell.add(
            format!("light-guide-dock-{}", k + 1),
            guide.clone(),
            on_wall(x, z, north).compose(Pose::at([0.0, 0.16, 0.0])),
        );
    }
    Ok(())
}

/// The pallet bay's middle on the deck, and its size.
const PALLET: [f64; 2] = [-5.25, -2.35];
const PALLET_SIZE: [f64; 2] = [3.9, 1.9];

/// The dock's shell with its kit, before its things.
///
/// # Errors
///
/// What the plan or a kit part refuses.
pub fn shell() -> Result<Building> {
    let mut shell = Shell::new(&plan())?;
    collar_kit(&mut shell)?;
    airlock_kit(&mut shell)?;
    hall_kit(&mut shell)?;
    shell.build(&SLOTS)
}

/// The dock's rooms as the furnisher reads them, each kind set by hand.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<FurnishRoom>> {
    rooms_of(&plan(), &ROOMS)
}

/// A thing put down by hand: its id, role and room, where it stands, its
/// turn in degrees, the thing it stands on, and its parameters and states.
pub(super) struct Hand {
    pub id: &'static str,
    pub role: &'static str,
    pub room: &'static str,
    pub at: [f64; 3],
    pub yaw: f64,
    pub on: Option<&'static str>,
    pub params: &'static [(&'static str, Value)],
    pub states: &'static [(&'static str, &'static str)],
}

impl Hand {
    /// A thing of `role` in `room` at `at`, turned `yaw` degrees.
    pub(super) const fn new(
        id: &'static str,
        role: &'static str,
        room: &'static str,
        at: [f64; 3],
        yaw: f64,
    ) -> Self {
        Self {
            id,
            role,
            room,
            at,
            yaw,
            on: None,
            params: &[],
            states: &[],
        }
    }

    /// The same, standing on `below` and nudged by `at` across.
    pub(super) const fn on(self, below: &'static str) -> Self {
        Self {
            on: Some(below),
            ..self
        }
    }

    /// The same, with `params` set.
    pub(super) const fn params(self, params: &'static [(&'static str, Value)]) -> Self {
        Self { params, ..self }
    }

    /// The same, with `states` set.
    pub(super) const fn states(self, states: &'static [(&'static str, &'static str)]) -> Self {
        Self { states, ..self }
    }
}

/// A thing's seed from its id, so adding a thing to a table moves no other.
pub(super) fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The placements of `table`: each of its role's family, drawn from its own
/// seed, and each thing that stands on another lifted onto its top.
pub(super) fn by_hands(kit: &Kit, table: &[Hand]) -> Result<Vec<Placement>> {
    let mut out: Vec<Placement> = Vec::new();
    for thing in table {
        let family = kit
            .get(thing.role)
            .map(|f| f.id().to_owned())
            .with_context(|| format!("the station's kit plays no {}", thing.role))?;
        let mut request = ThingRequest::seeded(seed_of(thing.id));
        for (name, value) in thing.params {
            request.params.insert((*name).into(), value.clone());
        }
        for (name, value) in thing.states {
            request.state.insert((*name).into(), (*value).into());
        }
        let mut at = thing.at;
        if let Some(below) = thing.on {
            let lower = out
                .iter()
                .find(|p| p.id.as_str() == below)
                .with_context(|| format!("{} stands on {below}, put down after it", thing.id))?;
            let height = kit
                .get(&lower.family)
                .map_or(0.4, |f| f.footprint(&lower.request)[1]);
            at[1] += lower.pose.translation.y + height;
        }
        let pose = Pose::at(at).rotated(yaw(thing.yaw));
        out.push(by_hand(thing.id, &family, request, pose, Some(thing.room)));
    }
    Ok(out)
}

/// Hold `placements` to `rooms`: each walkable by [`WALKER`], no two things
/// in each other and none in a wall, every one checked against the kit.
///
/// # Errors
///
/// The first room or thing that fails.
pub(super) fn held(
    shell: &Building,
    rooms: &[FurnishRoom],
    placements: &[Placement],
    kit: &Kit,
) -> Result<()> {
    let furnished = Furnished {
        rooms: parametric::hand_furnished(shell, rooms),
        parts: shell.recipe().parts.clone(),
        instances: Vec::new(),
    };
    check(placements, kit, shell, &furnished.rooms)?;
    for (room, furnished_room) in rooms.iter().zip(&furnished.rooms) {
        walkable(
            room,
            furnished_room,
            &furnished.parts,
            placements,
            kit,
            WALKER[0],
            WALKER[1],
        )
        .with_context(|| format!("{} is not walkable", room.id))?;
    }
    if let Some((a, b, depth)) = overlaps(placements, kit, parametric::OVERLAP).first() {
        anyhow::bail!("{a} passes {depth:.4} m into {b}");
    }
    if let Some((id, depth)) = outside_rooms(placements, rooms, kit, parametric::INTO_WALL).first()
    {
        anyhow::bail!("{id} passes {depth:.4} m into its room's wall");
    }
    Ok(())
}

/// Hold `placements` in `shell`, then merge each or make it loose as
/// [`super::disposition`] says.
///
/// # Errors
///
/// What the checks or the apply refuse.
pub(super) fn dressed(
    shell: Building,
    rooms: &[FurnishRoom],
    mut placements: Vec<Placement>,
    kit: &Kit,
) -> Result<Dressed> {
    held(&shell, rooms, &placements, kit)?;
    let loose = |placement: &Placement, kind: &str| {
        let meta = ashlar::ThingMeta {
            kind: kind.to_owned(),
            ..ashlar::ThingMeta::default()
        };
        super::disposition(placement, &meta) != ashlar_things::Disposition::Merged
    };
    rules::merged_detail(&mut placements, kit, &|placement, kind| {
        !loose(placement, kind)
    });
    let indoors = Exposure::indoors(super::INDOOR_SKY);
    let exposure = |_: &Placement| indoors.clone();
    let twins = |_: &Placement, _: &ashlar::ThingMeta| Vec::new();
    let applied = apply_with(
        shell,
        &placements,
        kit,
        rooms,
        &ApplyOptions {
            dir: super::THINGS_DIR,
            exposure: &exposure,
            twins: &twins,
        },
        &super::disposition,
    )?;
    Ok(Dressed {
        placements,
        things: applied.files,
        building: applied.building,
    })
}

/// A case's measures, the same on the deck as on a rack's shelf, so every
/// case of the dock is one of a few files.
const CASE: &[(&str, Value)] = &[
    ("width", Value::Float(0.7)),
    ("depth", Value::Float(0.42)),
    ("height", Value::Float(0.34)),
];
/// A crate's size, the same on the deck as on a rack's shelf, so every crate
/// of the dock is one of a few files.
const CRATE: &[(&str, Value)] = &[("size", Value::Float(0.0))];

/// The dock's things by hand: the suit lockers, the racks, the console and
/// the crates and cases in their stacks. The north wall's face is at
/// `z = 4`, the south's at `-4`, the east's at `x = -0.6` and the west's at
/// `-10.5`; a thing's origin is the middle of its back.
#[allow(clippy::too_many_lines, reason = "one table, wall by wall")]
fn hand_table() -> Vec<Hand> {
    let n = 4.0;
    let s = -4.0;
    vec![
        // The airlock's suit lockers, between its ribs.
        Hand::new(
            "airlock/lockers-n",
            "locker",
            "airlock",
            [-12.25, 0.0, 1.8],
            180.0,
        )
        .params(&[("bays", Value::Int(2))]),
        Hand::new(
            "airlock/lockers-s",
            "locker",
            "airlock",
            [-12.25, 0.0, -1.8],
            0.0,
        )
        .params(&[("bays", Value::Int(2))]),
        // The north wall, east to west: the suit rack, a stack of cases by the
        // viewport, two low crates under it, a stack west of it, the console
        // and the corner's crates.
        Hand::new("dock/suits", "locker", "dock", [-1.85, 0.0, n], 180.0)
            .params(&[("bays", Value::Int(2))]),
        Hand::new(
            "dock/case-n1",
            "chest",
            "dock",
            [-3.5, 0.0, n - 0.01],
            180.0,
        )
        .params(CASE),
        Hand::new(
            "dock/case-n2",
            "chest",
            "dock",
            [-3.52, 0.0, n - 0.03],
            176.0,
        )
        .on("dock/case-n1")
        .params(CASE),
        Hand::new(
            "dock/crate-n1",
            "crate",
            "dock",
            [-5.85, 0.0, n - 0.02],
            182.0,
        )
        .params(CRATE),
        Hand::new(
            "dock/crate-n2",
            "crate",
            "dock",
            [-4.6, 0.0, n - 0.05],
            175.0,
        )
        .params(CRATE)
        .states(&[("lid", "off")]),
        Hand::new(
            "dock/crate-n3",
            "crate",
            "dock",
            [-7.0, 0.0, n - 0.01],
            180.0,
        )
        .params(CRATE),
        Hand::new(
            "dock/crate-n4",
            "crate",
            "dock",
            [-7.03, 0.0, n - 0.04],
            184.0,
        )
        .on("dock/crate-n3")
        .params(CRATE),
        Hand::new("console-dock-1", "console", "dock", [-8.5, 0.0, n], 180.0)
            .params(&[("width", Value::Float(1.4))]),
        Hand::new(
            "dock/crate-nw1",
            "crate",
            "dock",
            [-9.85, 0.0, n - 0.01],
            180.0,
        )
        .params(CRATE),
        Hand::new(
            "dock/crate-nw2",
            "crate",
            "dock",
            [-9.82, 0.0, n - 0.05],
            176.0,
        )
        .on("dock/crate-nw1")
        .params(CRATE),
        // The south wall: four racks between the ribs.
        Hand::new("dock/rack-1", "rack", "dock", [-1.75, 0.0, s], 0.0),
        Hand::new("dock/rack-2", "rack", "dock", [-4.3, 0.0, s], 0.0),
        Hand::new("dock/rack-3", "rack", "dock", [-6.2, 0.0, s], 0.0),
        Hand::new("dock/rack-4", "rack", "dock", [-9.0, 0.0, s], 0.0),
        // The pallet bay: three stacks of two.
        Hand::new("dock/crate-p1", "crate", "dock", [-6.5, 0.0, -3.2], 0.0).params(CRATE),
        Hand::new("dock/crate-p2", "crate", "dock", [-6.48, 0.0, -3.17], 4.0)
            .on("dock/crate-p1")
            .params(CRATE),
        Hand::new("dock/crate-p3", "crate", "dock", [-5.2, 0.0, -3.18], -3.0).params(CRATE),
        Hand::new("dock/crate-p4", "crate", "dock", [-5.23, 0.0, -3.12], 2.0)
            .on("dock/crate-p3")
            .params(CRATE),
        Hand::new("dock/crate-p5", "crate", "dock", [-3.95, 0.0, -3.2], 2.0).params(CRATE),
        Hand::new("dock/crate-p6", "crate", "dock", [-3.97, 0.0, -3.16], -5.0)
            .on("dock/crate-p5")
            .params(CRATE),
        // Cases in front of the west rack.
        Hand::new("dock/case-s1", "chest", "dock", [-9.45, 0.0, -3.3], 0.0).params(CASE),
        Hand::new("dock/case-s2", "chest", "dock", [-9.43, 0.0, -3.28], 3.0)
            .on("dock/case-s1")
            .params(CASE),
        Hand::new("dock/case-s3", "chest", "dock", [-8.6, 0.0, -3.3], -2.0).params(CASE),
        // The west wall's south end and the east wall's corners.
        Hand::new("dock/crate-w1", "crate", "dock", [-10.5, 0.0, -2.75], 90.0).params(CRATE),
        Hand::new("dock/crate-w2", "crate", "dock", [-10.47, 0.0, -2.73], 94.0)
            .on("dock/crate-w1")
            .params(CRATE),
        Hand::new("dock/crate-e1", "crate", "dock", [EAST, 0.0, -2.65], -90.0).params(CRATE),
        Hand::new(
            "dock/crate-e2",
            "crate",
            "dock",
            [EAST - 0.02, 0.0, -2.63],
            -87.0,
        )
        .on("dock/crate-e1")
        .params(CRATE),
        Hand::new("dock/case-e1", "chest", "dock", [EAST, 0.0, 2.65], -90.0).params(CASE),
    ]
}

/// The station's kit with two roles for the racks: a crate and a case each
/// low and shallow enough for a shelf.
fn kit() -> Kit {
    let params = |list: &[(&str, Value)]| -> BTreeMap<String, Value> {
        list.iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    };
    super::crew::kit()
        .role("rack-crate", "scifi:crate")
        .role_params("rack-crate", params(CRATE))
        .role("rack-case", "scifi:cargo-case")
        .role_params("rack-case", params(CASE))
}

/// What the dock's racks hold: crates and cases on every shelf.
fn rack_rules() -> Vec<ContentRule> {
    let row = |id: &str, socket: &str, role: &str, fill: [f64; 2], chance: f64| ContentRule {
        id: id.into(),
        kind: "rack".into(),
        socket: socket.into(),
        rooms: Vec::new(),
        arrangement: ashlar_things::Arrangement::Row {
            role: role.into(),
            fill,
            gap: [0.03, 0.12],
            lean: 0.0,
            lying: 0.0,
        },
        chance,
    };
    vec![
        row("rack-crates", "shelf-0", "rack-crate", [0.75, 0.9], 0.95),
        row("rack-cases", "shelf-1", "rack-case", [0.5, 0.9], 0.9),
        row("rack-top", "shelf-2", "rack-case", [0.3, 0.6], 0.7),
    ]
}

/// The dock, dressed.
///
/// # Errors
///
/// What the shell, the dressing or the checks refuse.
pub fn build() -> Result<Option<Section>> {
    let shell = shell()?;
    let rooms = rooms()?;
    let kit = kit();
    let mut placements = by_hands(&kit, &hand_table())?;
    let contents = dress_contents(
        &placements,
        &rack_rules(),
        &kit,
        &Dressing {
            density: 1.0,
            tidiness: 0.4,
            seed: 0x444f_434b,
        },
    )?;
    placements.extend(contents);
    let dressed = dressed(shell, &rooms, placements, &kit)?;
    Ok(Some(Section {
        id: ID,
        plan: plan(),
        rooms,
        crew: Vec::new(),
        placements: dressed.placements,
        things: dressed.things,
        building: dressed.building,
    }))
}
