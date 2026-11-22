//! The works section: a corridor with hydroponics to the north and
//! engineering to the south, x 14.6 to 28.
//!
//! The works is taller than the hab, 3.6 m clear, so its plant fits. Its
//! corridor and its hydroponics hang a service ceiling of open grating at
//! [`SERVICE`], the void over it dark, and the corridor's kit stands under
//! that ceiling as the hab's stands under its own: ribs, chamfers with
//! strips, trays, pipes, the handrail, a grating down the deck and the
//! works' teal band. Engineering is open to the roof round its reactor.
//!
//! The section starts 0.6 m east of the hab's ring, since a plan stands its
//! exterior walls outside its rings and two sections back to back make a
//! collar of both walls. The hab owns the leaf at that junction; the works
//! has the back frame, and owns the leaf at its own east end.
//!
//! Hydroponics is the botanist's: three rows of racks, a tray on each
//! bay of the bottom tier, greens and herbs over them, and the seed benches
//! along the viewports. Engineering is the engineer's: the reactor in its
//! railed ring, the generators under their hoods, the manifold, the breaker,
//! the workbench and its tool wall, and the stores of a working plant.

use std::f64::consts::{FRAC_PI_2, PI};

use anyhow::{Context, Result};
use ashlar::furnish::{FurnishRoom, Furnished, RoomKind};
use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Building, BuildingBuilder, DoorSpec, Floorplan, Instance, Part, Pose, RoomSpec, StoreyPlan,
    WindowSpec,
};
use ashlar_showcase::parametric;
use ashlar_showcase::scifi::station::{doors, engineering, hydro, structure, viewport};
use ashlar_showcase::things::rules;
use ashlar_things::{
    ApplyOptions, Arrangement, Exposure, Household, Placement, SplitMix64, SurfaceRequest,
    ThingRequest, Value, apply_with, arrange, by_hand, check, on_surface, outside_rooms, overlaps,
    walkable,
};

use super::Section;

/// The section's key.
pub const ID: &str = "station-works";
/// Whether the works is built: what the station asks before it seals a
/// neighbour's doorway onto it.
pub const BUILT: bool = true;
/// The west edge of every works ring: the hab's ring and both exterior walls.
pub const WEST: f64 = 14.6;
/// The east edge.
pub const EAST: f64 = 28.0;
/// The clear height of every works room.
pub const CLEAR: f64 = 3.6;
/// The underside of the service ceiling in the corridor and hydroponics.
pub const SERVICE: f64 = hydro::SERVICE;
/// The partitions' thickness.
pub const PARTITION: f64 = 0.15;
/// The corridor's half width between its wall faces.
pub const HALF: f64 = 1.2 - PARTITION * 0.5;
/// The ribs along the corridor, clear of the bulkhead frames on its walls.
pub const RIBS: [f64; 3] = [15.4, 23.2, 25.6];
/// The storey, and the merge group the kit joins.
pub const STOREY: &str = "deck";
/// The reactor's axis in plan.
pub const REACTOR: [f64; 2] = [21.0, -5.2];
/// Hydroponics' south wall face, on the corridor's partition.
pub const HYDRO_SOUTH: f64 = 1.2 + PARTITION * 0.5;
/// Engineering's north wall face.
pub const ENGINEERING_NORTH: f64 = -1.2 - PARTITION * 0.5;

/// A room's ring, kind and wall and floor slots.
struct Plan {
    id: &'static str,
    min: [f64; 2],
    max: [f64; 2],
    kind: RoomKind,
    walls: &'static str,
    floor: &'static str,
}

/// Every room of the works.
const ROOMS: [Plan; 3] = [
    Plan {
        id: "corridor",
        min: [WEST, -1.2],
        max: [EAST, 1.2],
        kind: RoomKind::Hall,
        walls: "panel",
        floor: "deck",
    },
    Plan {
        id: "hydro",
        min: [WEST, 1.2],
        max: [EAST, 8.2],
        kind: RoomKind::Store,
        walls: "panel-hydro",
        floor: "deck",
    },
    Plan {
        id: "engineering",
        min: [WEST, -9.2],
        max: [EAST, -1.2],
        kind: RoomKind::Other,
        walls: "panel",
        floor: "deck-works",
    },
];

/// Every doorway: id, centre, width and height.
pub const DOORS: [(&str, [f64; 2], f64, f64); 4] = [
    ("bulkhead-west", [WEST, 0.0], 1.6, 2.2),
    ("bulkhead-east", [EAST, 0.0], 1.6, 2.2),
    ("hydro-door", [21.0, 1.2], 1.6, 2.2),
    ("engineering-door", [17.6, -1.2], 1.6, 2.2),
];

/// Every viewport: id, centre, width, height and sill.
pub const WINDOWS: [(&str, [f64; 2], [f64; 3]); 3] = [
    ("hydro-view-1", [17.4, 8.2], [1.6, 1.0, 1.0]),
    ("hydro-view-2", [21.0, 8.2], [1.6, 1.0, 1.0]),
    ("hydro-view-3", [24.6, 8.2], [1.6, 1.0, 1.0]),
];

/// The slots the works wears over the station's: its industrial panels and
/// teal band in place of the hab's, the hydroponics' cleaner panels, its
/// deck plate, and what its own kit pieces wear.
#[must_use]
pub fn bindings() -> Vec<(&'static str, &'static str)> {
    let mut out = super::palette::bindings();
    out.extend([
        ("panel", "station:panel-works"),
        ("band", "station:band-works"),
        ("panel-hydro", "station:panel-hydro"),
        ("deck-works", "station:deck-works"),
    ]);
    out.extend(hydro::SLOTS);
    out.extend(engineering::SLOTS);
    out
}

/// The works' plan.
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
    for (slot, key) in bindings() {
        plan = plan.material(slot, key);
    }
    plan
}

/// A rotation about `Y`.
fn yaw(angle: f64) -> DQuat {
    DQuat::from_rotation_y(angle)
}

/// The turn that faces a thing or a wall piece's `+Z` along `inward`.
fn facing(inward: [f64; 2]) -> DQuat {
    yaw(inward[0].atan2(inward[1]))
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
            let builder = std::mem::replace(&mut self.builder, Building::builder("swap"));
            self.builder = builder.part(part);
        }
    }

    fn add(&mut self, id: impl Into<String>, part: Part, pose: Pose) {
        let key = part.id.clone();
        self.part(part);
        let builder = std::mem::replace(&mut self.builder, Building::builder("swap"));
        self.builder = builder.instance(Instance::new(id, key).placed(pose).group(STOREY));
    }
}

/// The span along `X` each side-wall bulkhead's frame takes on the
/// corridor's north or south wall, with a little room.
fn frames(north: bool) -> Vec<[f64; 2]> {
    let half = doors::BULKHEAD_FRAME[0] * 0.5 + 0.05;
    let z = if north { 1.2 } else { -1.2 };
    DOORS
        .iter()
        .filter(|(_, at, _, _)| (at[1] - z).abs() < 1e-9)
        .map(|(_, at, _, _)| [at[0] - half, at[0] + half])
        .collect()
}

/// The corridor's bays between its ribs, west to east, clear of the back
/// frame at the west end and the bulkhead's frame at the east.
fn bays() -> Vec<[f64; 2]> {
    let half = structure::RIB * 0.5;
    let mut edges = vec![WEST + 0.12];
    for x in RIBS {
        edges.push(x - half);
        edges.push(x + half);
    }
    edges.push(EAST - doors::BULKHEAD_FRAME[2] - 0.01);
    edges.chunks(2).map(|pair| [pair[0], pair[1]]).collect()
}

/// `span` less `gaps`, every piece longer than `least`.
fn between(span: [f64; 2], gaps: &[[f64; 2]], least: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let mut from = span[0];
    for gap in gaps {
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

/// What overhead a bay's side holds: the stretches with a chamfer and the
/// stretches over a door frame, where the service ceiling reaches the wall.
fn overhead(bay: [f64; 2], north: bool) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let chamfered = between(bay, &frames(north), 0.4);
    let bare = between(bay, &chamfered, 0.02);
    (chamfered, bare)
}

/// The longest piece of cable tray laid in one.
const BAY_TRAY: f64 = 2.4;

/// The corridor overhead: ribs, chamfers and their strips, trays, and the
/// service ceiling between and over them.
fn corridor_overhead(kit: &mut Kit) -> Result<()> {
    let rib = structure::rib("station-works:rib", HALF, SERVICE)?;
    for (k, x) in RIBS.iter().enumerate() {
        kit.add(
            format!("rib-{}", k + 1),
            rib.clone(),
            Pose::at([*x, 0.0, 0.0]),
        );
    }
    let inner = HALF - structure::CHAMFER;
    let mut strip = 0;
    for (k, bay) in bays().into_iter().enumerate() {
        let (a, b) = (bay[0], bay[1]);
        kit.add(
            format!("service-{}", k + 1),
            hydro::service_plate(
                &format!("station-works:service-{}", (1000.0 * (b - a)).round()),
                [b - a, 2.0 * inner],
                0.6,
            )?,
            Pose::at([f64::midpoint(a, b), SERVICE, 0.0]),
        );
        for north in [true, false] {
            let side = if north { "n" } else { "s" };
            let (chamfered, bare) = overhead(bay, north);
            for (j, [c, d]) in chamfered.into_iter().enumerate() {
                let length = d - c;
                let mm = (length * 1000.0).round();
                let lit = length >= 1.6;
                let pose = on_corridor(f64::midpoint(c, d), north);
                kit.add(
                    format!("chamfer-{}-{side}-{j}", k + 1),
                    structure::chamfer(
                        &format!("station-works:chamfer-{mm}-{lit}"),
                        length,
                        SERVICE,
                        lit,
                    )?,
                    pose,
                );
                if lit {
                    strip += 1;
                    kit.add(
                        format!("light-strip-corridor-{strip}"),
                        structure::light_strip("station:light-strip")?,
                        pose.compose(structure::strip_pose(SERVICE)),
                    );
                }
                // A tray runs at most a bay's length; a longer stretch takes
                // two end to end, as a run of tray is laid.
                let pieces = (length / BAY_TRAY).ceil().max(1.0);
                let each = length / pieces;
                if each >= 0.7 {
                    let looped = (k + j) % 2 == 1;
                    let tray = structure::tray(
                        &format!("station-works:tray-{}-{looped}", (each * 1000.0).round()),
                        each - 0.08,
                        if looped { 3 } else { 5 },
                        looped,
                    )?;
                    let mut x = c + each * 0.5;
                    let mut t = 0;
                    while x < d {
                        kit.add(
                            format!("tray-{}-{side}-{j}-{t}", k + 1),
                            tray.clone(),
                            on_corridor(x, north),
                        );
                        x += each;
                        t += 1;
                    }
                }
            }
            for (j, [c, d]) in bare.into_iter().enumerate() {
                let z = if north { 1.0 } else { -1.0 } * (inner + structure::CHAMFER * 0.5);
                kit.add(
                    format!("service-{}-{side}-{j}", k + 1),
                    hydro::service_plate(
                        &format!("station-works:service-edge-{}", (1000.0 * (d - c)).round()),
                        [d - c, structure::CHAMFER],
                        0.6,
                    )?,
                    Pose::at([f64::midpoint(c, d), SERVICE, z]),
                );
            }
        }
    }
    Ok(())
}

/// The corridor's walls and deck: bands, the pipes and handrail on the
/// south wall, a grille, guides and the grating.
fn corridor_walls(kit: &mut Kit) -> Result<()> {
    for north in [true, false] {
        let side = if north { "n" } else { "s" };
        for (k, bay) in bays().into_iter().enumerate() {
            for (j, [a, b]) in between(bay, &frames(north), 0.3).into_iter().enumerate() {
                let length = b - a;
                kit.add(
                    format!("band-{}-{side}-{j}", k + 1),
                    structure::band(
                        &format!("station-works:band-{}", (length * 1000.0).round()),
                        length,
                    )?,
                    on_corridor(f64::midpoint(a, b), north),
                );
            }
        }
    }
    let end = EAST - doors::BULKHEAD_FRAME[2] - 0.05;
    for (k, [a, b]) in between([WEST + 0.12, end], &frames(false), 0.5)
        .into_iter()
        .enumerate()
    {
        let length = b - a;
        let flanges: Vec<f64> = RIBS.iter().map(|x| x - a).collect();
        let valve = (a < 24.4 && 24.4 < b).then_some(24.4 - a);
        let mm = (length * 1000.0).round();
        kit.add(
            format!("pipes-{}", k + 1),
            structure::pipe_run(
                &format!("station-works:pipes-{mm}-{k}"),
                length,
                &flanges,
                valve,
            )?,
            Pose::at([a, 0.0, -HALF]),
        );
        kit.add(
            format!("rail-{}", k + 1),
            structure::handrail(&format!("station-works:rail-{mm}-{k}"), length, &flanges)?,
            Pose::at([a, 0.0, -HALF]),
        );
    }
    kit.add(
        "grille-corridor-1",
        structure::grille("station:grille")?,
        on_corridor(24.4, true),
    );
    let guide = structure::light_guide("station:light-guide")?;
    for (k, (x, north)) in [(17.0, true), (26.6, false)].into_iter().enumerate() {
        kit.add(
            format!("light-guide-corridor-{}", k + 1),
            guide.clone(),
            on_corridor(x, north).compose(Pose::at([0.0, 0.16, 0.0])),
        );
    }
    let mut x = WEST + 0.2;
    let mut k = 0;
    while x < end - 0.3 {
        let length = (end - x).min(2.4);
        k += 1;
        kit.add(
            format!("grating-{k}"),
            structure::grating(
                &format!("station-works:grating-{}", (length * 1000.0).round()),
                length,
            )?,
            Pose::at([x + length * 0.5, 0.0, 0.0]),
        );
        x += length;
    }
    Ok(())
}

/// The doors: the back frame at the west end, the east bulkhead and its seal
/// when the bridge is not built, and a bulkhead into each side room with its
/// back frame on the room's side.
fn door_kit(kit: &mut Kit, east_built: bool) -> Result<()> {
    let (west, east) = (yaw(-FRAC_PI_2), yaw(FRAC_PI_2));
    kit.add(
        "back-bulkhead-west",
        doors::bulkhead_back("station:bulkhead-back")?,
        Pose::at([WEST, 0.0, 0.0]).rotated(east),
    );
    kit.add(
        "door-bulkhead-east",
        doors::bulkhead("station:bulkhead", "bulkhead-east", doors::Bulkhead::Door)?,
        Pose::at([EAST, 0.0, 0.0]).rotated(west),
    );
    if !east_built {
        kit.add(
            "seal-bulkhead-east",
            doors::bulkhead("station:seal", "bulkhead-east", doors::Bulkhead::Seal)?,
            Pose::at([EAST + 2.0 * super::hull::EXTERIOR_WALL, 0.0, 0.0]).rotated(west),
        );
    }
    for (door, x, north) in [
        ("hydro-door", 21.0, true),
        ("engineering-door", 17.6, false),
    ] {
        let (face, back, turn) = if north {
            (HALF, HYDRO_SOUTH, PI)
        } else {
            (-HALF, ENGINEERING_NORTH, 0.0)
        };
        kit.add(
            format!("door-{door}"),
            doors::bulkhead(
                &format!("station-works:bulkhead-{door}"),
                door,
                doors::Bulkhead::Door,
            )?,
            Pose::at([x, 0.0, face]).rotated(yaw(turn)),
        );
        kit.add(
            format!("back-{door}"),
            doors::bulkhead_back("station:bulkhead-back")?,
            Pose::at([x, 0.0, back]).rotated(yaw(turn + PI)),
        );
    }
    Ok(())
}

/// The three rows of racks in hydroponics, each a west and an east half:
/// the row against the south wall faces north, the middle row faces south
/// and the north row north, so each aisle has racks' fronts on it.
/// Each entry is a name and the pose of a rack's back middle.
#[must_use]
pub fn racks() -> Vec<(String, Pose)> {
    let length = hydro::rack_length(RACK_BAYS);
    let west = WEST + length * 0.5;
    let east = 22.1 + length * 0.5;
    let mut out = Vec::new();
    for (row, back, north) in [
        ("s", HYDRO_SOUTH, true),
        ("m", 3.55, false),
        ("n", 4.65, true),
    ] {
        for (half, x) in [("w", west), ("e", east)] {
            let turn = if north { 0.0 } else { PI };
            out.push((
                format!("{row}{half}"),
                Pose::at([x, 0.0, back]).rotated(yaw(turn)),
            ));
        }
    }
    out
}

/// How many bays a hydroponic rack has.
pub const RACK_BAYS: u32 = 4;

/// Where the seed benches stand along the north wall, between the
/// viewports: west and east ends.
pub const BENCHES: [[f64; 2]; 4] = [[WEST, 16.55], [18.25, 20.15], [21.85, 23.75], [25.45, EAST]];

/// Hydroponics' kit: the service ceiling, its panels, the racks and their
/// grow lights over the aisles, the seed benches, the tanks, the mister and
/// the viewports.
fn hydro_kit(kit: &mut Kit) -> Result<()> {
    let middle = f64::midpoint(WEST, EAST);
    let depth = 8.2 - HYDRO_SOUTH;
    kit.add(
        "service-hydro",
        hydro::service_plate("station-works:service-hydro", [EAST - WEST, depth], 1.2)?,
        Pose::at([middle, SERVICE, HYDRO_SOUTH + depth * 0.5]),
    );
    // Panels between the service ceiling's tees, which hang every 1.2 m
    // either side of the room's middle: over the south aisle in the west,
    // the middle aisle in the east, the cross aisle and the north bay.
    let panel = structure::light_panel("station:light-panel")?;
    for (k, [x, z]) in [
        [middle - 3.6, 2.41],
        [middle + 3.6, 4.1],
        [middle, 3.3],
        [middle, 6.9],
    ]
    .into_iter()
    .enumerate()
    {
        kit.add(
            format!("light-panel-hydro-{}", k + 1),
            panel.clone(),
            Pose::at([x, SERVICE - 0.05, z]),
        );
    }
    let grow = hydro::grow_light("station:grow-light", 2.0)?;
    for (k, (name, pose)) in racks().into_iter().enumerate() {
        kit.add(
            format!("rack-{name}"),
            hydro::rack(
                &format!("station-works:rack-{name}"),
                RACK_BAYS,
                u32::try_from(k).unwrap_or(0) + 1,
            )?,
            pose,
        );
        // Over the aisle in front of the rack, tipped back onto its tiers.
        let aim = DVec3::new(0.0, -1.0, -0.75).normalize();
        kit.add(
            format!("light-glow-hydro-{}", k + 1),
            grow.clone(),
            pose.compose(
                Pose::at([0.0, SERVICE - 0.06, hydro::RACK_DEPTH + 0.3])
                    .rotated(DQuat::from_rotation_arc(DVec3::Z, aim)),
            ),
        );
    }
    let north = yaw(PI);
    for (k, [a, b]) in BENCHES.into_iter().enumerate() {
        kit.add(
            format!("bench-hydro-{}", k + 1),
            hydro::seed_bench(
                &format!("station-works:seed-bench-{}", (1000.0 * (b - a)).round()),
                b - a,
            )?,
            Pose::at([f64::midpoint(a, b), 0.0, 8.2]).rotated(north),
        );
    }
    let tank = hydro::tank("station:tank")?;
    for (k, pose) in [
        Pose::at([EAST, 0.0, 2.41]).rotated(yaw(-FRAC_PI_2)),
        Pose::at([EAST, 0.0, 4.1]).rotated(yaw(-FRAC_PI_2)),
        Pose::at([WEST, 0.0, 5.65]).rotated(yaw(FRAC_PI_2)),
    ]
    .into_iter()
    .enumerate()
    {
        kit.add(format!("tank-hydro-{}", k + 1), tank.clone(), pose);
    }
    kit.add(
        "mist-hydro-1",
        hydro::mister("station:mister")?,
        Pose::at([19.2, 2.3, 8.2 - hydro::MIST_OUT]).rotated(north),
    );
    kit.add(
        "light-guide-hydro-1",
        structure::light_guide("station:light-guide")?,
        Pose::at([21.0, 0.16, 8.2]).rotated(north),
    );
    let view = viewport::viewport(
        "station-works:viewport",
        [1.6, 1.0],
        super::hull::EXTERIOR_WALL,
    )?;
    for (id, at, [_, height, sill]) in WINDOWS {
        kit.add(
            format!("viewport-{id}"),
            view.clone(),
            Pose::at([at[0], sill + height * 0.5, at[1]]).rotated(north),
        );
    }
    Ok(())
}

/// Where the generators stand on engineering's east wall, along `Z`.
pub const GENERATORS: [f64; 2] = [-4.1, -6.4];

/// Engineering's kit: the reactor in its ring, the lights round its core,
/// the hoods over the generators, the manifold, the breaker, the workbench
/// and its tool wall, a steam vent and the ceiling panels.
fn engineering_kit(kit: &mut Kit) -> Result<()> {
    let [rx, rz] = REACTOR;
    kit.add(
        "reactor",
        engineering::reactor("station:reactor", CLEAR)?,
        Pose::at([rx, 0.0, rz]),
    );
    kit.add(
        "reactor-ring",
        engineering::reactor_rail("reactor-ring", REACTOR)?,
        Pose::default(),
    );
    let glow = structure::light_glow("station:light-glow")?;
    // Inside the core, facing out of it: north towards the door and east
    // towards the generators.
    for (k, out) in [[0.0, 1.0], [1.0, 0.0]].into_iter().enumerate() {
        kit.add(
            format!("light-glow-engineering-{}", k + 1),
            glow.clone(),
            Pose::at([rx + out[0] * 0.45, 1.7, rz + out[1] * 0.45]).rotated(facing(out)),
        );
    }
    let west = yaw(-FRAC_PI_2);
    for (k, z) in GENERATORS.into_iter().enumerate() {
        kit.add(
            format!("hood-{}", k + 1),
            engineering::exhaust_hood("station:hood", CLEAR)?,
            Pose::at([EAST - GENERATOR_DEPTH * 0.5, 0.0, z]),
        );
    }
    kit.add(
        "manifold-1",
        engineering::manifold("station-works:manifold", 6.0)?,
        Pose::at([22.0, 0.0, -9.2]),
    );
    kit.add(
        "vent-engineering-1",
        structure::vent("station:vent")?,
        Pose::at([25.35, 1.6, -9.2]),
    );
    kit.add(
        "breaker-works",
        engineering::breaker("station:breaker")?,
        Pose::at([EAST, 0.0, BREAKER_Z]).rotated(west),
    );
    kit.add(
        "bench-engineering",
        engineering::workbench("station-works:workbench", 2.2)?,
        Pose::at([BENCH_X, 0.0, -9.2]),
    );
    kit.add(
        "tools-engineering",
        engineering::tool_wall("station-works:tool-wall", 2.0, 0.24)?,
        Pose::at([BENCH_X, 0.0, -9.2]),
    );
    // Beams across the ceiling, clear of the reactor's head, a strip under
    // each; the panels hang between them.
    let beam =
        engineering::ceiling_beam("station-works:beam", ENGINEERING_NORTH - (-9.2), BEAM_DEPTH)?;
    let strip = structure::light_strip("station:light-strip")?;
    let middle = f64::midpoint(ENGINEERING_NORTH, -9.2);
    for (k, x) in BEAMS.into_iter().enumerate() {
        kit.add(
            format!("beam-{}", k + 1),
            beam.clone(),
            Pose::at([x, CLEAR, middle]),
        );
        let z = if k % 2 == 0 { -3.4 } else { -7.0 };
        kit.add(
            format!("light-strip-engineering-{}", k + 1),
            strip.clone(),
            Pose::at([x, CLEAR - BEAM_DEPTH - 0.034, z]).rotated(yaw(FRAC_PI_2)),
        );
    }
    let panel = structure::light_panel("station:light-panel")?;
    for (k, [x, z]) in [[17.4, -4.6], [24.8, -4.6], [21.0, -8.3]]
        .into_iter()
        .enumerate()
    {
        kit.add(
            format!("light-panel-engineering-{}", k + 1),
            panel.clone(),
            Pose::at([x, CLEAR - 0.05, z]),
        );
    }
    kit.add(
        "light-guide-engineering-1",
        structure::light_guide("station:light-guide")?,
        Pose::at([20.0, 0.16, ENGINEERING_NORTH]).rotated(yaw(PI)),
    );
    Ok(())
}

/// Where the beams cross engineering's ceiling, clear of the reactor's head.
pub const BEAMS: [f64; 4] = [16.2, 18.6, 23.4, 25.8];
/// How deep they hang.
const BEAM_DEPTH: f64 = 0.3;
/// How deep a generator is off its wall: its footprint's depth.
const GENERATOR_DEPTH: f64 = 1.12;
/// Where the breaker stands on engineering's east wall.
pub const BREAKER_Z: f64 = -2.5;
/// The middle of the workbench along engineering's south wall.
pub const BENCH_X: f64 = 16.2;

/// The works' shell with its kit, and the bridge's seal while the bridge is
/// not built.
///
/// # Errors
///
/// What the plan or a kit part refuses.
pub fn shell() -> Result<Building> {
    let east_built = super::bridge::BUILT;
    let mut kit = Kit {
        builder: plan().into_builder()?,
        parts: std::collections::BTreeSet::new(),
    };
    corridor_overhead(&mut kit)?;
    corridor_walls(&mut kit)?;
    door_kit(&mut kit, east_built)?;
    hydro_kit(&mut kit)?;
    engineering_kit(&mut kit)?;
    for (slot, key) in bindings() {
        let builder = std::mem::replace(&mut kit.builder, Building::builder("swap"));
        kit.builder = builder.material(slot, key);
    }
    Ok(kit.builder.merged().build()?)
}

/// The works' rooms as the furnisher reads them, each kind set by hand.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<FurnishRoom>> {
    let mut rooms = plan().furnishing_rooms()?;
    for room in &mut rooms {
        if let Some(planned) = ROOMS.iter().find(|r| r.id == room.id) {
            room.kind = planned.kind;
        }
    }
    Ok(rooms)
}

/// The places in each room a walker must still reach once it is dressed,
/// beyond its doors: the viewport the tour looks out of, the aisles between
/// the racks, the benches, the breaker, the generators and the ring.
#[must_use]
pub fn waypoints() -> Vec<(&'static str, [f64; 3])> {
    vec![
        ("hydro", [21.0, 0.0, 7.3]),
        ("hydro", [17.0, 0.0, 2.4]),
        ("hydro", [25.0, 0.0, 2.4]),
        ("hydro", [17.0, 0.0, 4.1]),
        ("hydro", [25.0, 0.0, 4.1]),
        ("hydro", [16.0, 0.0, 6.4]),
        ("hydro", [26.6, 0.0, 6.4]),
        ("engineering", [23.5, 0.0, -3.0]),
        ("engineering", [21.0, 0.0, -1.9]),
        ("engineering", [BENCH_X, 0.0, -8.0]),
        ("engineering", [27.0, 0.0, BREAKER_Z]),
        ("engineering", [26.2, 0.0, -5.25]),
        ("engineering", [21.0, 0.0, -7.6]),
        ("engineering", [18.4, 0.0, -5.2]),
    ]
}

/// The works' crew: the botanist in hydroponics, rank 0.4 and tidiness 0.7,
/// and the engineer in engineering, the same engineer the hab's cabin is.
#[must_use]
pub fn crew() -> Vec<(String, Household)> {
    let engineer = super::crew::hab_crew()
        .into_iter()
        .find(|(room, _)| room == "cabin-1")
        .map_or_else(
            || Household::new("engineer", 0.55, 0.3, 0x5354_4154_494f_4e01),
            |(_, household)| household,
        );
    vec![
        (
            "hydro".to_owned(),
            Household::new("botanist", 0.4, 0.7, 0x5354_4154_494f_4e02),
        ),
        ("engineering".to_owned(), engineer),
    ]
}

/// A thing's seed from its id, so adding a thing moves no other.
fn seed_of(id: &str) -> u64 {
    ashlar_things::fnv1a(id)
}

/// The id of the family playing `role` in `kit`.
fn family_of(kit: &ashlar_things::Kit, role: &str) -> Result<String> {
    kit.get(role)
        .map(|family| family.id().to_owned())
        .with_context(|| format!("the station's kit plays no {role}"))
}

/// A thing of `role` put by hand at `pose`, its parameters and states set.
fn put(
    kit: &ashlar_things::Kit,
    id: &str,
    role: &str,
    room: &str,
    pose: Pose,
    params: &[(&str, Value)],
    states: &[(&str, &str)],
) -> Result<Placement> {
    let family = family_of(kit, role)?;
    // The seed folds to the family's variants, so things alike share one
    // file; the full seed still tints and wears each copy its own way.
    let seed = seed_of(id);
    let variants = kit
        .get(&family)
        .map_or(1, |family| u64::from(family.variants().max(1)));
    let mut request = ThingRequest::seeded(seed % variants);
    for (name, value) in params {
        request.params.insert((*name).into(), value.clone());
    }
    for (name, value) in states {
        request.state.insert((*name).into(), (*value).into());
    }
    let mut placement = by_hand(id, &family, request, pose, Some(room));
    placement.look = seed;
    Ok(placement)
}

/// How the works draws each thing: as the station does, but a hydroponic
/// tray is loose. Two dozen trays merged into hydroponics would be five
/// thousand triangles each, three times the room's budget; loose, they are
/// one file drawn two dozen times.
#[must_use]
pub fn disposition(placement: &Placement, meta: &ashlar::ThingMeta) -> ashlar_things::Disposition {
    if placement.family == TRAY_FAMILY {
        ashlar_things::Disposition::Instanced
    } else {
        super::disposition(placement, meta)
    }
}

/// The hydroponic tray's family.
const TRAY_FAMILY: &str = "scifi:hydro-tray";

/// `placement`'s footprint, `[across, up, deep]`.
fn size(kit: &ashlar_things::Kit, placement: &Placement) -> [f64; 3] {
    kit.get(&placement.family)
        .map_or([0.5; 3], |family| family.footprint(&placement.request))
}

/// One thing of a row along a wall: its id, role, parameters and states,
/// and whether it stands on the one before it.
struct Along {
    id: String,
    role: &'static str,
    params: Vec<(&'static str, Value)>,
    states: Vec<(&'static str, &'static str)>,
    stacked: bool,
}

impl Along {
    fn new(id: impl Into<String>, role: &'static str) -> Self {
        Self {
            id: id.into(),
            role,
            params: Vec::new(),
            states: Vec::new(),
            stacked: false,
        }
    }

    fn with(mut self, name: &'static str, value: Value) -> Self {
        self.params.push((name, value));
        self
    }

    fn state(mut self, name: &'static str, value: &'static str) -> Self {
        self.states.push((name, value));
        self
    }

    fn on_last(mut self) -> Self {
        self.stacked = true;
        self
    }
}

/// Things side by side along a wall, their backs to it: the wall's face
/// through `start`, `inward` into `room`, the row running along the facing
/// frame's `+X`, `gap` between neighbours. A stacked thing stands on the one
/// before it; each stack is as wide as its widest thing, which goes at the
/// bottom, and the rest are centred over it.
fn along_wall(
    kit: &ashlar_things::Kit,
    room: &str,
    start: [f64; 2],
    inward: [f64; 2],
    gap: f64,
    items: Vec<Along>,
) -> Result<Vec<Placement>> {
    let turn = facing(inward);
    let run = turn * DVec3::X;
    let mut stacks: Vec<Vec<Placement>> = Vec::new();
    for item in items {
        let placement = put(
            kit,
            &item.id,
            item.role,
            room,
            Pose::default(),
            &item.params,
            &item.states,
        )?;
        match stacks.last_mut() {
            Some(stack) if item.stacked => stack.push(placement),
            _ => stacks.push(vec![placement]),
        }
    }
    let mut out = Vec::new();
    let mut s = 0.0;
    for mut stack in stacks {
        stack.sort_by(|a, b| size(kit, b)[0].total_cmp(&size(kit, a)[0]));
        let across = size(kit, &stack[0])[0];
        let middle = DVec3::new(start[0], 0.0, start[1]) + run * (s + across * 0.5);
        let mut y = 0.0;
        for mut placement in stack {
            placement.pose = Pose::at((middle + DVec3::Y * y).to_array()).rotated(turn);
            y += size(kit, &placement)[1];
            out.push(placement);
        }
        s += across + gap;
    }
    Ok(out)
}

/// Where a socket of an instance of `building` stands, building frame.
fn socket_pose(building: &Building, instance: &str, socket: &str) -> Result<Pose> {
    let placed = building
        .instance(instance)
        .with_context(|| format!("no instance {instance}"))?;
    let part = building
        .part(&placed.part)
        .with_context(|| format!("no part {}", placed.part))?;
    let found = part
        .sockets
        .iter()
        .find(|s| s.id == socket)
        .with_context(|| format!("{} has no socket {socket}", placed.part))?;
    Ok(placed.pose.compose(found.pose))
}

/// An arrangement on one of `shell`'s sockets, for one of the crew.
fn on_fitting(
    shell: &Building,
    kit: &ashlar_things::Kit,
    host: &str,
    socket: &str,
    arrangement: Arrangement,
    who: &Household,
) -> Result<Vec<Placement>> {
    Ok(on_surface(
        shell,
        &SurfaceRequest {
            id: host.into(),
            host: host.into(),
            socket: socket.into(),
            arrangement,
            tidiness: who.tidiness,
            seed: who.seed ^ seed_of(host),
        },
        kit,
    )?)
}

/// Roles and weights, as an arrangement takes them.
fn roles(list: &[(&str, f64)]) -> Vec<(String, f64)> {
    list.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect()
}

/// What stands on each shelf of a cargo rack placed as `rack`: crates and
/// cases piled one layer deep, each hosted on its shelf.
fn on_rack(
    kit: &ashlar_things::Kit,
    rack: &Placement,
    room: &str,
    who: &Household,
) -> Result<Vec<Placement>> {
    let family = kit
        .get(&rack.family)
        .with_context(|| format!("no family {}", rack.family))?;
    let made = family.make(&rack.request)?;
    let mut out = Vec::new();
    for socket in &made.part.sockets {
        let Some(surface) = &socket.surface else {
            continue;
        };
        let mut rng = SplitMix64::new(who.seed ^ seed_of(&format!("{}/{}", rack.id, socket.id)));
        let arranged = arrange(
            &Arrangement::Pile {
                roles: roles(&[("crate", 1.0)]),
                count: [1, 3],
                layers: 1,
                support: 0.8,
                gap: [0.03, 0.08],
            },
            surface,
            kit,
            who.tidiness,
            &mut rng,
        )?;
        let at = rack.pose.compose(socket.pose);
        for item in arranged {
            let id = format!("{}/{}/{}#{}", rack.id, socket.id, item.role, item.index);
            let mut placement = by_hand(
                &id,
                &family_of(kit, &item.role)?,
                item.request,
                at.compose(item.pose),
                Some(room),
            );
            placement.look = item.look;
            placement.host = Some(rack.id.as_str().to_owned());
            placement.socket = Some(socket.id.clone());
            out.push(placement);
        }
    }
    Ok(out)
}

/// Hydroponics, dressed for the botanist: a tray in every bay of every
/// rack's bottom tier, floor lights down the middle aisle, her locker and
/// the stores in the north bay, and her slates, packets and a mug on the
/// benches.
fn hydro_things(
    shell: &Building,
    kit: &ashlar_things::Kit,
    botanist: &Household,
) -> Result<Vec<Placement>> {
    let mut out = Vec::new();
    for (name, rack) in racks() {
        for (k, x) in hydro::bay_middles(RACK_BAYS).into_iter().enumerate() {
            // Every tray is the one file, at the merged thing's detail.
            let mut tray = put(
                kit,
                &format!("hydro/tray-{name}-{k}"),
                "hydro-tray",
                "hydro",
                rack.compose(Pose::at([x, 0.0, hydro::TRAY_BACK])),
                &[("detail", Value::Choice("merged".into()))],
                &[],
            )?;
            tray.request.seed = 0;
            out.push(tray);
        }
    }
    let aisle = f64::midpoint(WEST + hydro::rack_length(RACK_BAYS), 22.1);
    for (k, z) in [3.3, 4.5, 5.9, 7.0].into_iter().enumerate() {
        out.push(put(
            kit,
            &format!("hydro/floor-light-{k}"),
            "floor-light",
            "hydro",
            Pose::at([aisle, 0.0, z - 0.04]).rotated(yaw(FRAC_PI_2)),
            &[],
            &[],
        )?);
    }
    // Her locker on the west wall of the north bay, and the stores on the
    // east wall facing it.
    out.extend(along_wall(
        kit,
        "hydro",
        [WEST, 7.05],
        [1.0, 0.0],
        0.05,
        vec![Along::new("hydro/locker", "locker").with("bays", Value::Int(2))],
    )?);
    out.extend(along_wall(
        kit,
        "hydro",
        [EAST, 5.5],
        [-1.0, 0.0],
        0.06,
        vec![
            Along::new("hydro/crate-1", "crate").with("size", Value::Float(0.2)),
            Along::new("hydro/crate-2", "crate")
                .state("lid", "off")
                .on_last(),
            Along::new("hydro/case-1", "chest"),
            Along::new("hydro/case-2", "chest").on_last(),
        ],
    )?);
    let ask = |host: &str, list: &[(&str, f64)], count: [u32; 2]| {
        on_fitting(
            shell,
            kit,
            host,
            "top",
            Arrangement::Scatter {
                roles: roles(list),
                count,
                spacing: 0.16,
            },
            botanist,
        )
    };
    out.extend(ask(
        "bench-hydro-1",
        &[("shelf-item", 2.0), ("cup", 0.6)],
        [3, 5],
    )?);
    out.extend(ask(
        "bench-hydro-2",
        &[("shelf-item", 2.0), ("tool", 0.8), ("plate", 0.6)],
        [3, 5],
    )?);
    out.extend(ask(
        "bench-hydro-4",
        &[("shelf-item", 1.5), ("cup", 1.0)],
        [3, 6],
    )?);
    // The schedule on the third bench, where she reads it at the viewport.
    let top = socket_pose(shell, "bench-hydro-3", "top")?;
    let mut terminal = put(
        kit,
        "console-hydro-1",
        "terminal",
        "hydro",
        Pose::default(),
        &[("mount", Value::Choice("desk".into()))],
        &[],
    )?;
    let deep = size(kit, &terminal)[2];
    terminal.pose = top.compose(Pose::at([0.0, 0.0, -deep * 0.5 - 0.02]));
    terminal.host = Some("bench-hydro-3".into());
    terminal.socket = Some("top".into());
    out.push(terminal);
    Ok(out)
}

/// Engineering, dressed for the engineer: the generators, her console, the
/// lockers, cargo racks with crates on them, crates and cases stacked along
/// the walls, floor lights round the ring, and her tools on the wall and
/// the bench.
#[allow(clippy::too_many_lines, reason = "one room's things, wall by wall")]
fn engineering_things(
    shell: &Building,
    kit: &ashlar_things::Kit,
    engineer: &Household,
) -> Result<Vec<Placement>> {
    let room = "engineering";
    let mut out = Vec::new();
    for (k, z) in GENERATORS.into_iter().enumerate() {
        out.push(put(
            kit,
            &format!("engineering/generator-{}", k + 1),
            "generator",
            room,
            Pose::at([EAST, 0.0, z]).rotated(yaw(-FRAC_PI_2)),
            &[],
            &[],
        )?);
    }
    let south = [0.0, -1.0];
    out.push(put(
        kit,
        "console-engineering-1",
        "console",
        room,
        Pose::at([23.6, 0.0, ENGINEERING_NORTH]).rotated(facing(south)),
        &[("width", Value::Float(1.4))],
        &[],
    )?);
    // The north wall: the stores rack west of the door, her lockers and a
    // crate east of the console.
    let rack_n = put(
        kit,
        "engineering/rack-1",
        "rack",
        room,
        Pose::at([15.55, 0.0, ENGINEERING_NORTH]).rotated(facing(south)),
        &[],
        &[],
    )?;
    out.extend(on_rack(kit, &rack_n, room, engineer)?);
    out.push(rack_n);
    out.extend(along_wall(
        kit,
        room,
        [26.7, ENGINEERING_NORTH],
        south,
        0.08,
        vec![
            Along::new("engineering/lockers", "locker").with("bays", Value::Int(2)),
            Along::new("engineering/crate-ne", "crate").with("size", Value::Float(0.0)),
        ],
    )?);
    // The east wall: a case under the breaker.
    out.extend(along_wall(
        kit,
        room,
        [EAST, BREAKER_Z - 0.3],
        [-1.0, 0.0],
        0.05,
        vec![Along::new("engineering/case-breaker", "chest")],
    )?);
    // The west wall, north to south: crates, cases stacked two high, a
    // locker for her suit and more crates.
    out.extend(along_wall(
        kit,
        room,
        [WEST, -2.0],
        [1.0, 0.0],
        0.08,
        vec![
            Along::new("engineering/crate-w1", "crate").with("size", Value::Float(0.5)),
            Along::new("engineering/crate-w2", "crate").on_last(),
            Along::new("engineering/case-w1", "chest"),
            Along::new("engineering/case-w2", "chest").on_last(),
            Along::new("engineering/case-w3", "chest"),
            Along::new("engineering/case-w4", "chest").on_last(),
            Along::new("engineering/case-w5", "chest"),
            Along::new("engineering/case-w6", "chest").on_last(),
            Along::new("engineering/locker-w", "locker").with("bays", Value::Int(2)),
            Along::new("engineering/crate-w3", "crate").with("size", Value::Float(0.4)),
            Along::new("engineering/crate-w4", "crate").on_last(),
        ],
    )?);
    // The south wall: crates between the bench and the manifold, and the
    // second cargo rack east of the vent.
    out.extend(along_wall(
        kit,
        room,
        [17.5, -9.2],
        [0.0, 1.0],
        0.05,
        vec![
            Along::new("engineering/crate-s1", "crate").with("size", Value::Float(0.6)),
            Along::new("engineering/crate-s2", "crate").on_last(),
        ],
    )?);
    let rack_s = put(
        kit,
        "engineering/rack-2",
        "rack",
        room,
        Pose::at([26.65, 0.0, -9.2]),
        &[],
        &[],
    )?;
    out.extend(on_rack(kit, &rack_s, room, engineer)?);
    out.push(rack_s);
    // Floor lights let into the deck round the ring.
    let [rx, rz] = REACTOR;
    for (k, (dx, dz, turn)) in [
        (0.0, 2.15, 0.0),
        (0.0, -2.15, 0.0),
        (-2.15, 0.0, FRAC_PI_2),
        (2.15, 0.0, FRAC_PI_2),
        (-2.15, -1.6, FRAC_PI_2),
        (2.15, 1.6, FRAC_PI_2),
    ]
    .into_iter()
    .enumerate()
    {
        out.push(put(
            kit,
            &format!("engineering/floor-light-{k}"),
            "floor-light",
            room,
            Pose::at([rx + dx, 0.0, rz + dz - 0.04]).rotated(yaw(turn)),
            &[],
            &[],
        )?);
    }
    // Her tools: on the wall over the bench, and the ones in use on it with
    // a mug and a slate.
    out.extend(on_fitting(
        shell,
        kit,
        "tools-engineering",
        "peg-",
        Arrangement::Hang {
            roles: roles(&[("tool", 1.0)]),
            hooks: "peg-".into(),
            chance: 0.8,
        },
        engineer,
    )?);
    out.extend(on_fitting(
        shell,
        kit,
        "bench-engineering",
        "top",
        Arrangement::Scatter {
            roles: roles(&[("tool", 3.0), ("cup", 0.8), ("shelf-item", 1.0)]),
            count: [5, 7],
            spacing: 0.15,
        },
        engineer,
    )?);
    Ok(out)
}

/// Every room of `rooms` as the dressing checks read it, with the works'
/// [`waypoints`] among each room's approach points.
#[must_use]
pub fn furnished(shell: &Building, rooms: &[FurnishRoom]) -> Furnished {
    let mut furnished = parametric::hand_furnished(shell, rooms);
    for room in &mut furnished {
        for (id, point) in waypoints() {
            if room.id == id {
                room.approach.push(point);
            }
        }
    }
    Furnished {
        rooms: furnished,
        parts: shell.recipe().parts.clone(),
        instances: Vec::new(),
    }
}

/// Hold `placements` to `rooms`: each walkable by the crew's walker to every
/// door and waypoint, no two things in each other and none in a wall, every
/// one checked against the kit.
fn held(
    shell: &Building,
    rooms: &[FurnishRoom],
    placements: &[Placement],
    kit: &ashlar_things::Kit,
) -> Result<()> {
    let furnished = furnished(shell, rooms);
    check(placements, kit, shell, &furnished.rooms)?;
    for (room, furnished_room) in rooms.iter().zip(&furnished.rooms) {
        walkable(
            room,
            furnished_room,
            &furnished.parts,
            placements,
            kit,
            super::crew::WALKER[0],
            super::crew::WALKER[1],
        )?;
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

/// The works, dressed, or `None` while it is not built.
///
/// # Errors
///
/// What the shell, the dressing or the checks refuse.
pub fn build() -> Result<Option<Section>> {
    if !BUILT {
        return Ok(None);
    }
    let shell = shell()?;
    let rooms = rooms()?;
    let crew = crew();
    let kit = super::crew::kit();
    let who = |room: &str| {
        crew.iter()
            .find(|(id, _)| id == room)
            .map(|(_, household)| household.clone())
            .with_context(|| format!("no one keeps {room}"))
    };
    let mut placements = hydro_things(&shell, &kit, &who("hydro")?)?;
    placements.extend(engineering_things(&shell, &kit, &who("engineering")?)?);
    held(&shell, &rooms, &placements, &kit)?;
    let merged = |placement: &Placement, kind: &str| {
        let meta = ashlar::ThingMeta {
            kind: kind.to_owned(),
            ..ashlar::ThingMeta::default()
        };
        disposition(placement, &meta) == ashlar_things::Disposition::Merged
    };
    rules::merged_detail(&mut placements, &kit, &merged);
    let indoors = Exposure::indoors(super::INDOOR_SKY);
    let exposure = |_: &Placement| indoors.clone();
    let twins = |_: &Placement, _: &ashlar::ThingMeta| Vec::new();
    let applied = apply_with(
        shell,
        &placements,
        &kit,
        &rooms,
        &ApplyOptions {
            dir: super::THINGS_DIR,
            exposure: &exposure,
            twins: &twins,
        },
        &disposition,
    )?;
    Ok(Some(Section {
        id: ID,
        plan: plan(),
        rooms,
        crew,
        placements,
        things: applied.files,
        building: applied.building,
    }))
}
