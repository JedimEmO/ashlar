//! The station's bridge, at the spine's east end: one room behind the
//! works, three tall viewports in its east wall and a wide one in its north.
//!
//! A horseshoe of four consoles faces in round the helm, open to the west,
//! with two helm seats inside it; the chart table stands between it and the
//! door. Equipment cabinets, a wall console and the pilot's lockers line the
//! walls under the blue band. It is the clean end of the station: pale
//! panels with little grime, a dark composite deck, ribs and lit chamfers,
//! and no trays or pipes in sight.
//!
//! The works owns the leaf of the bulkhead between them, so the bridge has
//! an open doorway with a back frame. While the works is not built, a seal
//! stands where its leaf will be.

use anyhow::Result;
use ashlar::furnish::{FurnishRoom, RoomKind};
use ashlar::glam::DQuat;
use ashlar::{Building, Floorplan, Pose};
use ashlar_showcase::scifi::station::{bridge as kit, doors, structure, viewport};
use ashlar_things::{Arrangement, Household, Kit, Placement, SurfaceRequest, Value, on_surface};

use super::dock::{Hand, RoomPlan, Shell, by_hands, dressed, plan_of, rooms_of, yaw};
use super::{Section, hull};

/// The section's key.
pub const ID: &str = "station-bridge";
/// Whether the bridge is built: what the works asks before it seals its
/// east doorway, without building the bridge to find out.
pub const BUILT: bool = true;
/// The bridge's clear height.
pub const CLEAR: f64 = 3.0;
/// The bridge's west wall face, 0.6 m past the works' ring.
pub const WEST: f64 = 28.6;
/// The bridge's east wall face.
pub const EAST: f64 = 38.0;
/// Half the bridge's width, north to south.
pub const HALF: f64 = 5.0;
/// The middle of the helm, which the horseshoe of consoles faces.
pub const HELM: [f64; 2] = [34.0, 0.0];
/// How far the horseshoe's consoles stand back from the helm.
pub const HORSESHOE: f64 = 2.4;
/// The angles of the horseshoe's consoles round the helm, degrees from `+X`
/// towards `+Z`.
pub const CONSOLES: [f64; 4] = [-67.5, -22.5, 22.5, 67.5];
/// The ribs across the bridge.
pub const RIBS: [f64; 2] = [31.2, 35.8];
/// The chart table's middle.
pub const CHART: [f64; 2] = [31.8, 0.0];

/// The bridge.
const ROOMS: [RoomPlan; 1] = [(
    "bridge",
    [WEST, -HALF],
    [EAST, HALF],
    RoomKind::Study,
    "panel-bridge",
    "deck-bridge",
)];

/// The doorway onto the works.
pub const DOORS: [(&str, [f64; 2], f64, f64); 1] = [("bulkhead-west", [WEST, 0.0], 1.6, 2.2)];

/// Every viewport: id, centre, width, height and sill.
pub const WINDOWS: [(&str, [f64; 2], [f64; 3]); 4] = [
    ("bridge-view-1", [EAST, -3.2], [2.6, 1.8, 0.7]),
    ("bridge-view-2", [EAST, 0.0], [2.6, 1.8, 0.7]),
    ("bridge-view-3", [EAST, 3.2], [2.6, 1.8, 0.7]),
    ("bridge-view-north", [33.0, HALF], [3.0, 1.4, 0.9]),
];

/// The slots the bridge binds over the station's palette.
const SLOTS: [(&str, &str); 4] = [
    ("panel-bridge", "station:panel-bridge"),
    ("glass", "station:viewport-glass-bridge"),
    ("deck-bridge", "station:bridge-deck"),
    ("band", "station:band-bridge"),
];

/// The bridge's plan.
pub fn plan() -> Floorplan {
    plan_of(ID, CLEAR, &ROOMS, &DOORS, &WINDOWS, &SLOTS)
}

/// The pose of a piece on the north (`north`) or south wall at `x`, facing
/// into the room.
fn on_wall(x: f64, north: bool) -> Pose {
    if north {
        Pose::at([x, 0.0, HALF]).rotated(yaw(180.0))
    } else {
        Pose::at([x, 0.0, -HALF])
    }
}

/// The bays between the ribs, west to east.
fn bays() -> [[f64; 2]; 3] {
    let r = structure::RIB * 0.5;
    [
        [WEST + 0.05, RIBS[0] - r],
        [RIBS[0] + r, RIBS[1] - r],
        [RIBS[1] + r, EAST - 0.05],
    ]
}

/// The span of the north wall the north viewport and its flange take.
fn north_view() -> [f64; 2] {
    let (at, [width, _, _]) = (WINDOWS[3].1, WINDOWS[3].2);
    [at[0] - width * 0.5 - 0.17, at[0] + width * 0.5 + 0.17]
}

/// The structure: the back frame at the door, or a seal beyond it, the
/// ribs, a lit chamfer in each bay of both long walls, and the band.
fn structure_kit(shell: &mut Shell, sealed: bool) -> Result<()> {
    shell.add(
        "back-bulkhead-west",
        doors::bulkhead_back("station:bulkhead-back")?,
        Pose::at([WEST, 0.0, 0.0]).rotated(yaw(90.0)),
    );
    if sealed {
        let collar = 2.0 * hull::EXTERIOR_WALL;
        shell.add(
            "seal-bulkhead-west",
            doors::bulkhead("station:seal", "bulkhead-west", doors::Bulkhead::Seal)?,
            Pose::at([WEST - collar, 0.0, 0.0]).rotated(yaw(90.0)),
        );
    }
    let rib = structure::rib("station-bridge:rib", HALF, CLEAR)?;
    for (k, x) in RIBS.iter().enumerate() {
        shell.add(
            format!("rib-bridge-{}", k + 1),
            rib.clone(),
            Pose::at([*x, 0.0, 0.0]),
        );
    }
    let gap = north_view();
    let mut strip = 0;
    for (k, [a, b]) in bays().into_iter().enumerate() {
        let (length, middle) = (b - a, f64::midpoint(a, b));
        for north in [true, false] {
            let side = if north { "n" } else { "s" };
            let pose = on_wall(middle, north);
            shell.add(
                format!("chamfer-bridge-{}-{side}", k + 1),
                structure::chamfer(
                    &format!("station-bridge:chamfer-{}", (length * 1000.0).round()),
                    length,
                    CLEAR,
                    true,
                )?,
                pose,
            );
            strip += 1;
            shell.add(
                format!("light-strip-bridge-{strip}"),
                structure::light_strip("station:light-strip")?,
                pose.compose(structure::strip_pose(CLEAR)),
            );
            let pieces = if north && gap[0] < b && gap[1] > a {
                vec![[a, gap[0]], [gap[1], b]]
            } else {
                vec![[a, b]]
            };
            for (j, [p, q]) in pieces.into_iter().enumerate() {
                if q - p < 0.3 {
                    continue;
                }
                shell.add(
                    format!("band-bridge-{}-{side}-{j}", k + 1),
                    structure::band(
                        &format!("station-bridge:band-{}", ((q - p) * 1000.0).round()),
                        q - p,
                    )?,
                    on_wall(f64::midpoint(p, q), north),
                );
            }
        }
    }
    for (j, [p, q]) in [[-HALF + 0.05, -1.15], [1.15, HALF - 0.05]]
        .into_iter()
        .enumerate()
    {
        shell.add(
            format!("band-bridge-w-{j}"),
            structure::band(
                &format!("station-bridge:band-{}", ((q - p) * 1000.0).round()),
                q - p,
            )?,
            Pose::at([WEST, 0.0, f64::midpoint(p, q)]).rotated(yaw(90.0)),
        );
    }
    Ok(())
}

/// The fittings: the viewports, the helm seats, the chart table and its
/// glow, the cabinets along the walls and the ceiling panels.
fn fittings_kit(shell: &mut Shell) -> Result<()> {
    for (id, at, [width, height, sill]) in WINDOWS {
        let north = at[1] >= HALF - 1e-9;
        let turn = if north { 180.0 } else { -90.0 };
        shell.add(
            format!("viewport-{id}"),
            viewport::viewport(
                &format!("station-bridge:viewport-{}", (width * 1000.0).round()),
                [width, height],
                hull::EXTERIOR_WALL,
            )?,
            Pose::at([at[0], sill + height * 0.5, at[1]]).rotated(yaw(turn)),
        );
    }
    let seat = kit::helm_seat("station:helm-seat")?;
    for (k, angle) in [-22.5_f64, 22.5].into_iter().enumerate() {
        let (s, c) = angle.to_radians().sin_cos();
        shell.add(
            format!("seat-helm-{}", k + 1),
            seat.clone(),
            Pose::at([HELM[0] + 1.22 * c, 0.0, HELM[1] + 1.22 * s]).rotated(yaw(90.0 - angle)),
        );
    }
    shell.add(
        "chart-bridge",
        kit::chart_table("station:chart-table")?,
        Pose::at([CHART[0], 0.0, CHART[1]]),
    );
    shell.add(
        "light-glow-bridge-1",
        structure::light_glow("station:light-glow")?,
        Pose::at([CHART[0], kit::CHART[2] - 0.026, CHART[1]])
            .rotated(DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)),
    );
    for (id, width, x, north) in CABINETS {
        shell.add(
            id,
            kit::cabinet(
                &format!("station-bridge:cabinet-{}", (width * 1000.0).round()),
                width,
            )?,
            on_wall(x, north),
        );
    }
    for (id, z) in [("cabinet-bridge-w1", -3.2), ("cabinet-bridge-w2", 3.2)] {
        shell.add(
            id,
            kit::cabinet("station-bridge:cabinet-1800", 1.8)?,
            Pose::at([WEST, 0.0, z]).rotated(yaw(90.0)),
        );
    }
    // The halo hangs under the ribs' beams, a ring of light over the helm.
    shell.add(
        "halo-bridge",
        kit::halo("station:halo", 2.6, HALO_DROP)?,
        Pose::at([HELM[0], CLEAR - HALO_DROP, HELM[1]]),
    );
    let panel = structure::light_panel("station:light-panel")?;
    // Over the chart table, over the helm inside the halo, and two along
    // the east wall that light the viewports' bezels and the consoles' backs.
    for (k, [x, z]) in [[30.0, 0.0], HELM, [37.3, -1.6], [37.3, 1.6]]
        .into_iter()
        .enumerate()
    {
        shell.add(
            format!("light-panel-bridge-{}", k + 1),
            panel.clone(),
            Pose::at([x, CLEAR - 0.05, z]),
        );
    }
    let guide = structure::light_guide("station:light-guide")?;
    for (k, north) in [true, false].into_iter().enumerate() {
        shell.add(
            format!("light-guide-bridge-{}", k + 1),
            guide.clone(),
            on_wall(WEST + 0.3, north).compose(Pose::at([0.0, 0.16, 0.0])),
        );
    }
    Ok(())
}

/// How far the halo over the helm hangs under the ceiling.
const HALO_DROP: f64 = structure::BEAM + 0.1;

/// The cabinets on the long walls: id, width, middle and whether on the
/// north wall.
const CABINETS: [(&str, f64, f64, bool); 4] = [
    ("cabinet-bridge-s1", 1.8, 29.95, false),
    ("cabinet-bridge-s2", 1.8, 34.6, false),
    ("cabinet-bridge-s3", 1.2, 36.9, false),
    ("cabinet-bridge-n1", 1.8, 29.95, true),
];

/// The bridge's shell with its kit, before its things.
///
/// # Errors
///
/// What the plan or a kit part refuses.
pub fn shell() -> Result<Building> {
    let mut shell = Shell::new(&plan())?;
    structure_kit(&mut shell, !super::works::BUILT)?;
    fittings_kit(&mut shell)?;
    shell.build(&SLOTS)
}

/// The bridge's rooms as the furnisher reads them.
///
/// # Errors
///
/// What the plan refuses.
pub fn rooms() -> Result<Vec<FurnishRoom>> {
    rooms_of(&plan(), &ROOMS)
}

/// The pilot, who keeps the bridge: rank 0.8, tidiness 0.9.
#[must_use]
pub fn crew() -> Vec<(String, Household)> {
    vec![(
        "bridge".to_owned(),
        Household::new("pilot", 0.8, 0.9, 0x5354_4154_494f_4e04),
    )]
}

/// The bridge's things by hand: the horseshoe's consoles, each facing the
/// helm, the wall console, and the pilot's lockers and a service panel on
/// the north wall.
fn hand_table() -> Vec<Hand> {
    const WIDE: &[(&str, Value)] = &[("width", Value::Float(1.4))];
    const IDS: [&str; 4] = [
        "console-bridge-1",
        "console-bridge-2",
        "console-bridge-3",
        "console-bridge-4",
    ];
    let mut out: Vec<Hand> = CONSOLES
        .iter()
        .zip(IDS)
        .map(|(angle, id)| {
            let (s, c) = angle.to_radians().sin_cos();
            Hand::new(
                id,
                "console",
                "bridge",
                [HELM[0] + HORSESHOE * c, 0.0, HELM[1] + HORSESHOE * s],
                -90.0 - angle,
            )
            .params(WIDE)
        })
        .collect();
    out.push(
        Hand::new(
            "console-bridge-5",
            "console",
            "bridge",
            [32.4, 0.0, -HALF],
            0.0,
        )
        .params(&[("width", Value::Float(1.6))]),
    );
    out.push(
        Hand::new(
            "bridge/lockers",
            "locker",
            "bridge",
            [36.9, 0.0, HALF],
            180.0,
        )
        .params(&[("bays", Value::Int(2))]),
    );
    out.push(
        Hand::new(
            "bridge/lockers-2",
            "locker",
            "bridge",
            [35.15, 0.0, HALF],
            180.0,
        )
        .params(&[("bays", Value::Int(2))]),
    );
    out
}

/// What the pilot keeps on the cabinets' tops and the chart table.
fn surface_things(shell: &Building, kit: &Kit, pilot: &Household) -> Result<Vec<Placement>> {
    let roles = |list: &[(&str, f64)]| list.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect();
    let mut out = Vec::new();
    let hosts = [
        ("chart-bridge", 1_u64, [2, 3]),
        ("cabinet-bridge-s1", 2, [2, 4]),
        ("cabinet-bridge-s2", 3, [2, 3]),
        ("cabinet-bridge-n1", 4, [2, 4]),
        ("cabinet-bridge-w1", 5, [1, 3]),
        ("cabinet-bridge-w2", 6, [2, 3]),
    ];
    for (host, seed, count) in hosts {
        out.extend(on_surface(
            shell,
            &SurfaceRequest {
                id: format!("bridge/{host}"),
                host: host.into(),
                socket: "top".into(),
                arrangement: Arrangement::Scatter {
                    roles: roles(&[
                        ("book", 1.2),
                        ("shelf-item", 1.4),
                        ("cup", 0.6),
                        ("plate", 0.3),
                    ]),
                    count,
                    spacing: 0.16,
                },
                tidiness: pilot.tidiness,
                seed: pilot.seed ^ seed,
            },
            kit,
        )?);
    }
    Ok(out)
}

/// The bridge, dressed.
///
/// # Errors
///
/// What the shell, the dressing or the checks refuse.
pub fn build() -> Result<Option<Section>> {
    let shell = shell()?;
    let rooms = rooms()?;
    let crew = crew();
    let kit = super::crew::kit();
    let mut placements = by_hands(&kit, &hand_table())?;
    placements.extend(surface_things(&shell, &kit, &crew[0].1)?);
    let dressed = dressed(shell, &rooms, placements, &kit)?;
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
