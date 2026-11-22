//! The station's crew, and what they leave in their rooms.
//!
//! Five people keep the station: an engineer, a botanist, a cook, a pilot
//! and a medic. Each is a [`Household`] whose wealth stands for rank. A room
//! is dressed in two passes. The hero pieces go first, by hand, where a
//! person would put them: the bunk along the wall with its head under the
//! viewport, the locker in the corner, the cargo case under the bunk. Then
//! what that person keeps on and around them goes on the fittings the kit
//! gave the room, the desk's top, the shelf and the hooks, drawn from the
//! crew member's own seed so two cabins are never dressed alike.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use ashlar::furnish::{FurnishRoom, Furnished};
use ashlar::glam::DQuat;
use ashlar::glam::DVec3;
use ashlar::{Building, Pose, ThingFile};
use ashlar_showcase::parametric;
use ashlar_showcase::scifi::station::structure;
use ashlar_showcase::things::{self, Style, rules};
use ashlar_things::{
    ApplyOptions, Arrangement, Exposure, Household, Kit, Occupation, Placement, SurfaceRequest,
    ThingRequest, Value, apply_with, by_hand, check, on_surface, outside_rooms, overlaps, walkable,
};

/// The five occupations a station's crew draws from, with the rank and
/// tidiness each ranges over.
pub const CREW: [Occupation; 5] = [
    Occupation {
        id: "engineer",
        weight: 1.0,
        wealth: [0.45, 0.65],
        tidiness: [0.2, 0.4],
    },
    Occupation {
        id: "botanist",
        weight: 1.0,
        wealth: [0.3, 0.5],
        tidiness: [0.6, 0.8],
    },
    Occupation {
        id: "cook",
        weight: 1.0,
        wealth: [0.25, 0.45],
        tidiness: [0.7, 0.9],
    },
    Occupation {
        id: "pilot",
        weight: 1.0,
        wealth: [0.7, 0.9],
        tidiness: [0.8, 1.0],
    },
    Occupation {
        id: "medic",
        weight: 1.0,
        wealth: [0.5, 0.7],
        tidiness: [0.7, 0.9],
    },
];

/// The walker every station room is held walkable by.
pub const WALKER: [f64; 2] = parametric::WALKER;

/// The hab's crew: the engineer in cabin-1, rank 0.55 and tidiness 0.3.
#[must_use]
pub fn hab_crew() -> Vec<(String, Household)> {
    vec![(
        "cabin-1".to_owned(),
        Household::new("engineer", 0.55, 0.3, 0x5354_4154_494f_4e01),
    )]
}

/// What a section's dressing hands back.
#[derive(Clone, Debug)]
pub struct Dressed {
    /// Every placement, before it was merged or made loose.
    pub placements: Vec<Placement>,
    /// The loose things' files.
    pub things: Vec<ThingFile>,
    /// The section with its merged things and its loose ones by reference.
    pub building: Building,
}

/// Where the bunk's foot stands along cabin-1's west wall: its south end.
const BUNK_FOOT: f64 = 4.17 - 1.025;

/// Cabin-1's south wall face.
const CABIN_SOUTH: f64 = 1.2 + 0.075;

/// Cabin-1's east wall face.
const CABIN_EAST: f64 = 3.6 - 0.075;

/// A thing put down by hand.
struct Put {
    id: &'static str,
    role: &'static str,
    room: &'static str,
    at: [f64; 3],
    yaw: f64,
    params: &'static [(&'static str, Value)],
    states: &'static [(&'static str, &'static str)],
}

/// A thing's seed from its id, so adding a thing to a table moves no other.
fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The id of the family playing `role` in `kit`.
fn family_of(kit: &Kit, role: &str) -> Result<String> {
    kit.get(role)
        .map(|family| family.id().to_owned())
        .with_context(|| format!("the station's kit plays no {role}"))
}

impl Put {
    /// A thing of `role` in `room` at `at`, turned `yaw` degrees, with its
    /// parameters drawn and its states the family's defaults.
    const fn new(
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
            params: &[],
            states: &[],
        }
    }

    /// The same, with `params` set.
    const fn params(self, params: &'static [(&'static str, Value)]) -> Self {
        Self { params, ..self }
    }

    /// The same, with `states` set.
    const fn states(self, states: &'static [(&'static str, &'static str)]) -> Self {
        Self { states, ..self }
    }
}

/// A placement of the family playing `role` in `kit`.
fn put(kit: &Kit, thing: &Put, seed: u64) -> Result<Placement> {
    let family = family_of(kit, thing.role)?;
    let mut request = ThingRequest::seeded(seed);
    for (name, value) in thing.params {
        request.params.insert((*name).into(), value.clone());
    }
    for (name, value) in thing.states {
        request.state.insert((*name).into(), (*value).into());
    }
    let pose = Pose::at(thing.at).rotated(DQuat::from_rotation_y(thing.yaw.to_radians()));
    Ok(by_hand(thing.id, &family, request, pose, Some(thing.room)))
}

/// The engineer's hero pieces and the corridor's, as the table has them:
/// where each first stands, before [`fitted`] fits it to its neighbours.
fn hand_table() -> [Put; 10] {
    // Cabin-1's wall faces: west at x 0, east at 3.525, south at 1.275,
    // north at 5.2. A thing's origin is the middle of its back edge.
    const PANEL: &[(&str, Value)] = &[("width", Value::Float(0.9)), ("height", Value::Float(1.2))];
    const PHOTO: &[(&str, Value)] = &[
        ("width", Value::Float(0.25)),
        ("height", Value::Float(0.2)),
        ("cell", Value::Int(5)),
    ];
    [
        // Along the west wall, its head to the north under the viewport and
        // its foot by the case: turned to face the room, the bunk's head is
        // on its left.
        Put::new("cabin-1/bunk", "bed", "cabin-1", [0.0, 0.0, 4.17], 90.0)
            .params(&[("drawers", Value::Int(2))])
            .states(&[("bedding", "slept-in"), ("head", "left")]),
        // A photo from home on the rib by the desk, where she sees it as she
        // works.
        Put::new(
            "cabin-1/photo",
            "picture",
            "cabin-1",
            [CABIN_EAST - structure::PILASTER, 1.12, 2.4],
            -90.0,
        )
        .params(PHOTO),
        Put::new(
            "cabin-1/locker",
            "locker",
            "cabin-1",
            [3.2, 0.0, 5.2],
            180.0,
        )
        .params(&[("bays", Value::Int(2))])
        .states(&[("doors", "shut")]),
        Put::new("cabin-1/case", "chest", "cabin-1", [0.0, 0.0, 2.84], 90.0),
        Put::new(
            "cabin-1/panel",
            "service-panel",
            "cabin-1",
            [0.0, 0.42, 1.775],
            90.0,
        )
        .params(PANEL),
        // A stack of crates in the south-east corner, the second on the first.
        Put::new(
            "cabin-1/crate-1",
            "crate",
            "cabin-1",
            [CABIN_EAST - 0.012, 0.0, 1.62],
            -90.0,
        ),
        Put::new(
            "cabin-1/crate-2",
            "crate",
            "cabin-1",
            [CABIN_EAST - 0.07, 0.0, 1.6],
            -94.0,
        ),
        // In front of the last rib, clear of the stores' door and of the
        // bulkhead's approach; the second case stands on the first.
        Put::new(
            "corridor/case-1",
            "chest",
            "corridor",
            [12.0, 0.0, 0.995],
            180.0,
        ),
        Put::new(
            "corridor/case-2",
            "chest",
            "corridor",
            [12.02, 0.0, 0.985],
            184.0,
        ),
        Put::new(
            "corridor/panel",
            "service-panel",
            "corridor",
            [super::hab::PANEL_X, 1.0, -1.125],
            0.0,
        )
        .params(PANEL),
    ]
}

/// A footprint of `placement`'s family, or `fallback` when the kit has none.
fn footprint(kit: &Kit, placement: &Placement, fallback: [f64; 3]) -> [f64; 3] {
    kit.get(&placement.family)
        .map_or(fallback, |family| family.footprint(&placement.request))
}

/// Fit the hand things to their sizes: the case between the bunk's foot and
/// the rib, the crates off the south wall, the locker into its corner, and
/// the upper case and crate on the lower ones.
fn fitted(kit: &Kit, out: &mut [Placement]) {
    let find = |out: &[Placement], id: &str| out.iter().position(|p| p.id.as_str() == id);
    if let Some(k) = find(out, "cabin-1/case") {
        let [width, _, _] = footprint(kit, &out[k], [0.55, 0.5, 0.5]);
        out[k].pose.translation.z = BUNK_FOOT - 0.03 - width * 0.5;
    }
    for id in ["cabin-1/crate-1", "cabin-1/crate-2"] {
        if let Some(k) = find(out, id) {
            let [width, _, _] = footprint(kit, &out[k], [0.5, 0.4, 0.5]);
            out[k].pose.translation.z = CABIN_SOUTH + 0.03 + width * 0.5;
        }
    }
    if let Some(k) = find(out, "cabin-1/locker") {
        let [width, _, _] = footprint(kit, &out[k], [0.6, 2.0, 0.5]);
        out[k].pose.translation.x = CABIN_EAST - width * 0.5 - 0.005;
    }
    for (lower, upper) in [
        ("corridor/case-1", "corridor/case-2"),
        ("cabin-1/crate-1", "cabin-1/crate-2"),
    ] {
        if let (Some(below), Some(above)) = (find(out, lower), find(out, upper)) {
            let height = footprint(kit, &out[below], [0.4, 0.4, 0.4])[1];
            out[above].pose.translation.y += height;
        }
    }
}

/// The engineer's hero pieces and the corridor's, by hand.
fn hand_things(kit: &Kit) -> Result<Vec<Placement>> {
    let mut out: Vec<Placement> = hand_table()
        .iter()
        .map(|thing| put(kit, thing, seed_of(thing.id)))
        .collect::<Result<_>>()?;
    if let Some(bunk) = out.iter_mut().find(|p| p.id.as_str() == "cabin-1/bunk") {
        bunk.request
            .params
            .insert("shell".into(), Value::Choice("open".into()));
    }
    if let Some(photo) = out.iter_mut().find(|p| p.id.as_str() == "cabin-1/photo") {
        photo
            .request
            .params
            .insert("frame".into(), Value::Choice("dark".into()));
    }
    fitted(kit, &mut out);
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

/// What the engineer keeps on her desk, her shelf and her hooks.
fn cabin_things(shell: &Building, kit: &Kit, engineer: &Household) -> Result<Vec<Placement>> {
    let ask = |host: &str, socket: &str, id: &str, arrangement: Arrangement, seed: u64| {
        on_surface(
            shell,
            &SurfaceRequest {
                id: id.into(),
                host: host.into(),
                socket: socket.into(),
                arrangement,
                tidiness: engineer.tidiness,
                seed: engineer.seed ^ seed,
            },
            kit,
        )
    };
    let roles = |list: &[(&str, f64)]| list.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect();
    let mut out = ask(
        "desk-cabin-1",
        "top",
        "cabin-1/desk",
        Arrangement::Scatter {
            roles: roles(&[
                ("cup", 1.0),
                ("book", 1.2),
                ("shelf-item", 2.0),
                ("spoon", 0.6),
                ("plate", 0.8),
            ]),
            count: [5, 7],
            spacing: 0.13,
        },
        1,
    )?;
    out.extend(ask(
        "shelf-cabin-1",
        "top",
        "cabin-1/shelf",
        Arrangement::Row {
            role: "shelf-item".into(),
            fill: [0.3, 0.38],
            gap: [0.004, 0.02],
            lean: 0.5,
            lying: 0.3,
        },
        2,
    )?);
    // The row stands from one end; a plant in a tray takes the other.
    let ledge = socket_pose(shell, "shelf-cabin-1", "top")?;
    let planter = family_of(kit, "hydro-tray")?;
    let request = ThingRequest::seeded(engineer.seed ^ 3);
    let [width, _, depth] = kit
        .get(&planter)
        .map_or([0.3, 0.1, 0.2], |f| f.footprint(&request));
    let free = ashlar_showcase::scifi::station::cabin::SHELF[0] * 0.5 - 0.03;
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for placement in out
        .iter()
        .filter(|p| p.id.as_str().contains("cabin-1/shelf"))
    {
        let reach = kit
            .get(&placement.family)
            .map_or(0.03, |f| f.footprint(&placement.request)[0] * 0.5);
        let x = (ledge.rotation.inverse() * (placement.pose.translation - ledge.translation)).x;
        low = low.min(x - reach);
        high = high.max(x + reach);
    }
    let end = if free - high >= width + 0.01 {
        Some(free - width * 0.5)
    } else if low + free >= width + 0.01 {
        Some(width * 0.5 - free)
    } else {
        None
    };
    if let Some(x) = end {
        let at = ledge.compose(Pose::at([x, 0.0, -depth * 0.5]));
        out.push(by_hand(
            "cabin-1/plant",
            &planter,
            request,
            at,
            Some("cabin-1"),
        ));
    }
    // Her jacket and a towel on the hooks.
    for (k, (id, length)) in [("cabin-1/jacket", 1.0)].into_iter().enumerate() {
        let family = family_of(kit, "cloak")?;
        let mut request = ThingRequest::seeded(engineer.seed ^ (10 + k as u64));
        request.params.insert("length".into(), Value::Float(length));
        let hook = kit
            .get(&family)
            .and_then(|f| f.hook(&request))
            .context("a cloak hangs from a hook")?;
        let peg = socket_pose(shell, "hooks-cabin-1", &format!("peg-{k}"))?;
        let pose = peg.compose(Pose::at((-DVec3::from_array(hook)).to_array()));
        out.push(by_hand(id, &family, request, pose, Some("cabin-1")));
    }
    Ok(out)
}

/// `building`'s parts, for the walk check's furniture heights.
fn parts_of(building: &Building) -> Vec<ashlar::Part> {
    building.recipe().parts.clone()
}

/// Hold `placements` to `rooms`: each walkable by [`WALKER`], no two things
/// in each other and none in a wall, every one checked against the kit.
fn held(
    shell: &Building,
    rooms: &[FurnishRoom],
    placements: &[Placement],
    kit: &Kit,
) -> Result<()> {
    let furnished = Furnished {
        rooms: parametric::hand_furnished(shell, rooms),
        parts: parts_of(shell),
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

/// The station's kit of things: the sci-fi roles, with the jacket's cloak and
/// the photo's frame.
#[must_use]
pub fn kit() -> Kit {
    let mut kit = things::kit(Style::Scifi);
    if kit.get("village:cloak").is_none()
        && let Some(cloak) = things::families()
            .into_iter()
            .find(|f| f.id() == "village:cloak")
    {
        kit = kit.with_shared(cloak);
    }
    if kit.get("village:picture").is_none()
        && let Some(picture) = things::families()
            .into_iter()
            .find(|f| f.id() == "village:picture")
    {
        kit = kit.with_shared(picture);
    }
    kit.role("cloak", "village:cloak")
        .role("picture", "village:picture")
}

/// Dress the hab's `shell`: the hero pieces by hand, then the engineer's
/// things on her cabin's fittings, held walkable and apart, then merged or
/// made loose by [`super::disposition`].
///
/// # Errors
///
/// What a family, an arrangement, the checks or the apply refuse.
pub fn dress_hab(
    shell: Building,
    rooms: &[FurnishRoom],
    crew: &[(String, Household)],
) -> Result<Dressed> {
    let kit = kit();
    let engineer = crew
        .iter()
        .find(|(room, _)| room == "cabin-1")
        .map(|(_, household)| household)
        .context("the hab has its engineer")?;
    let mut placements = hand_things(&kit)?;
    placements.extend(cabin_things(&shell, &kit, engineer)?);
    held(&shell, rooms, &placements, &kit)?;
    let loose = |placement: &Placement, kind: &str| {
        let meta = ashlar::ThingMeta {
            kind: kind.to_owned(),
            ..ashlar::ThingMeta::default()
        };
        super::disposition(placement, &meta) != ashlar_things::Disposition::Merged
    };
    // Her jacket keeps its whole drape: thinned to every other point, as
    // merged cloth is, it hangs at arm's length from the desk in facets.
    rules::merged_detail(&mut placements, &kit, &|placement, kind| {
        !loose(placement, kind) && placement.id.as_str() != "cabin-1/jacket"
    });
    let indoors = Exposure::indoors(super::INDOOR_SKY);
    let exposure = |_: &Placement| indoors.clone();
    let twins = |_: &Placement, _: &ashlar::ThingMeta| Vec::new();
    let applied = apply_with(
        shell,
        &placements,
        &kit,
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

/// The slots the things bind, less the ones the station's kit binds itself.
#[must_use]
pub fn thing_bindings() -> BTreeMap<&'static str, &'static str> {
    let mut out: BTreeMap<&str, &str> = things::bindings().into_iter().collect();
    out.insert("cloak", "library:ripstop");
    // The bunk's tube in powder-coated steel, its blanket a striped wool
    // twill and its curtain a grey-blue ripstop, so the bed reads against
    // the cabin's panels.
    out.insert("anodised", "station:tube");
    out.insert("thermal", "station:blanket");
    out.insert("curtain_dark", "station:curtain");
    // The photo's dark frame: no station thing wears weathered wood.
    out.insert("weathered", "station:frame");
    out
}
