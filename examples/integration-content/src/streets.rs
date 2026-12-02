//! The common on the green and the furniture of the street: what tells a
//! stranger that people meet here and that the road goes somewhere.
//!
//! The common is a structure of its own at the green's lamp, [`COMMON`], with
//! no pad: a well with stepping stones to it from the green's spur, a market
//! stall with its goods facing the road, two benches by the lamp, a notice
//! board by the road and a bucket by the well. Each chunk the west road
//! crosses gets a `street-{cx}-{cz}` structure of lamp posts along the road,
//! a post every [`LAMP_EVERY`] metres on alternate sides, and the signposts
//! at the two spurs that leave it for the cottage and the green.
//!
//! Like the yards, these are built after the world is generated and stand on
//! its graded ground: a thing stands 2 cm under the lowest corner of its
//! footprint, so none floats on a slope.
use anyhow::{Context, Result};
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar::{Building, Pose, ThingFile};
use ashlar_showcase::things::{self, Style, rules};
use ashlar_things::{
    ApplyOptions, Exposure, Household, Kit, Placement, ThingClass, ThingRequest, Value, along,
    apply_with, by_hand, dress_contents, overlaps,
};
use ashlar_world::{GeneratedWorld, ScatterClearing, WorldStructure};

use crate::houses::{self, THINGS_DIR};
use crate::settlement::{self, GREEN};
use crate::yards::{self, to_plan, to_world};

/// The common's structure id and asset key.
pub const COMMON: &str = "common";
/// The chunks the west road crosses, each with its street structure.
pub const STREET_CHUNKS: [[i32; 2]; 2] = [[0, 1], [1, 1]];
/// How far apart the lamp posts stand along the road, metres.
pub const LAMP_EVERY: f64 = 24.0;
/// How far off the road's centreline a lamp post stands, metres.
pub const LAMP_OFF: f64 = 2.8;
/// Where along the road the lamp posts start and end, world `x`.
pub const LAMP_RANGE: [f64; 2] = [-10.0, 100.0];
/// The middle of a lamp post's lantern in the post's own frame: what the
/// game lights at night.
pub const LAMP_LANTERN: [f64; 3] = [0.0, 2.45, 0.65];

/// How far apart the stepping stones to the well are laid, middle to
/// middle: a stride.
pub const STONE_EVERY: f64 = 0.75;

/// The well, the stall and the notice board on the common, world `[x, z]`.
pub const WELL: [f64; 2] = [GREEN[0] - 4.0, GREEN[1] - 3.0];
/// See [`WELL`].
pub const STALL: [f64; 2] = [GREEN[0] - 7.0, GREEN[1] + 4.0];
/// See [`WELL`].
pub const NOTICE_BOARD: [f64; 2] = [43.0, 64.5];
/// What the id of a tool somebody takes up for their work holds. Such a tool is drawn
/// loose, so the game can put it in a hand.
pub const CARRIED: &str = "carried-";

/// A tool that lies where it is used until somebody takes it up: its name, its family,
/// which tool of the family, and near where it lies, as world `[x, z]`, which says the
/// street it is laid in. Where it lies is where the hands of the one who takes it up come
/// down: see [`laid`].
pub type Tool = (&'static str, &'static str, Option<&'static str>, [f64; 2]);

/// Where the grips of a person's right hand and left come down in putting a thing down,
/// and so in picking one up with the same clip played backwards, in the person's own space:
/// `+Z` ahead, `+X` to their left, `y` up from the ground. The mean of the nine bodies the
/// template cooks, measured with the `stay_ends` example of `ashlar-people-anim`; each
/// body's own grips come down within 5 cm of it along the ground, and the game closes
/// what is left over 0.15 s, `GRASP` in `ashlar-people-life-bevy`.
pub const PUT_DOWN_GRIPS: [[f64; 3]; 2] = [[-0.019, 0.053, 0.479], [0.087, 0.029, 0.483]];

/// Where on the tool called `name` it is held, in its own frame, and whether it takes two
/// hands. A tool lies flat in its file: its handle along `x` with the head at `-x`, the
/// middle of its length at the origin, and the handle's line `z` metres in from the
/// origin's edge, where `z` is half the head's width.
///
/// A tool for two hands is held there by the hand nearer the chest, and its head lies past
/// the other. Where along the handle is measured on the takes of its work with the
/// `stay_ends` example of `ashlar-people-anim`, as the reach from the near hand at which
/// the head comes down to the ground in the stroke: about 1.05 m for the rake in `hoe` and
/// 1.1 m for the broom in `sweep`. Held at the top of the handle the head would be in the
/// ground for two thirds of the stroke, as much as half a metre deep, so the near hand
/// holds the rake 0.42 m from its top and the broom 0.52 m from its top. The axe is held
/// 8 cm from the end away from its head, and the hammer, in one hand, 9 cm from it.
#[must_use]
pub fn grip_of(name: &str) -> ([f32; 3], bool) {
    if name.contains("broom") {
        ([0.29, 0.015, 0.12], true)
    } else if name.contains("rake") {
        ([0.31, 0.015, 0.175], true)
    } else if name.contains("axe") {
        ([0.32, 0.015, 0.04], true)
    } else {
        ([0.08, 0.015, 0.085], false)
    }
}

/// The take a tool is worked in, by the work it is for: the clip the planned day plays for
/// it first.
fn work_take(doing: &ashlar_people_life::ActivityId) -> Option<&'static str> {
    match doing.as_str() {
        "hoe" => Some("hoe"),
        "sweep" => Some("sweep"),
        "chop" => Some("chop"),
        "hammer" => Some("hammer"),
        _ => None,
    }
}

/// Whether the take of the work `doing` works furthest from the chest with the right hand,
/// as `Clip::far_hand` finds it on a person: the head of a tool for two hands lies past
/// that hand, in the hands and on the ground alike.
fn works_right(doing: &ashlar_people_life::ActivityId) -> bool {
    work_take(doing).is_none_or(works_right_in)
}

/// Whether the take called `take` works furthest from the chest with the right hand, as
/// `Clip::far_hand` finds it on a person.
///
/// # Panics
///
/// When the take is not in the repository.
pub(crate) fn works_right_in(take: &'static str) -> bool {
    use std::collections::BTreeMap;
    use std::sync::{Mutex, OnceLock};
    static READ: OnceLock<Mutex<BTreeMap<&'static str, bool>>> = OnceLock::new();
    let mut read = READ
        .get_or_init(Mutex::default)
        .lock()
        .expect("not poisoned");
    *read.entry(take).or_insert_with(|| {
        let source = std::path::Path::new(crate::people::SOURCE).join("motion");
        let sidecar = std::fs::read(source.join(format!("{take}.json")))
            .unwrap_or_else(|_| panic!("the sidecar of {take}"));
        let read: ashlar_people_bake::anim::Take =
            serde_json::from_slice(&sidecar).unwrap_or_else(|_| panic!("{take}'s sidecar"));
        let npz = std::fs::read(source.join(format!("{take}.npz")))
            .unwrap_or_else(|_| panic!("the take {take}"));
        let motion = ashlar_people_bake::anim::Motion::from_npz(&npz)
            .unwrap_or_else(|_| panic!("{take} reads"));
        let [left, right] = ashlar_people_bake::anim::reaches_of(
            &motion,
            &ashlar_people_bake::anim::Retarget::from(&read),
        );
        right >= left
    })
}

/// Where the tool called `name` lies, as the middle of its footprint, world `[x, z]`, and
/// its yaw: flat, the way its work holds it, for whoever stands at the spot it is taken up
/// at. A tool for two hands lies along the line from where the near hand comes down to
/// where the far one does, its head past the far one, and the point it is held at where
/// the near one comes down; a tool for one hand under the right hand.
///
/// # Panics
///
/// When no tool is called `name`, when no place's tools name it with a spot, or when the
/// kit has no family of its.
#[must_use]
pub fn laid(name: &str, kit: &Kit, request: &ThingRequest) -> ([f64; 2], f64) {
    let id = tool_id(name);
    let (place, spot, doing) = crate::village::places()
        .into_iter()
        .find_map(|place| {
            let tool = place.tools.iter().find(|tool| tool.thing == id)?;
            let (spot, doing) = (tool.spot?, tool.doing.clone());
            Some((place.clone(), spot, doing))
        })
        .unwrap_or_else(|| panic!("no place lays {name} at a spot"));
    let spot = &place.spots[usize::from(spot)];
    let facing = DVec2::new(f64::from(spot.facing[0]), f64::from(spot.facing[1]));
    let turn = DQuat::from_rotation_y(facing.x.atan2(facing.y));
    let stand = DVec3::new(f64::from(spot.at[0]), 0.0, f64::from(spot.at[1]));
    let [right, left] = PUT_DOWN_GRIPS.map(|grip| stand + turn * DVec3::from_array(grip));
    // It lies the way its work holds it: held by the near hand, its head past the far one.
    // A tool for one hand is in the right.
    let (grip, both_hands) = grip_of(name);
    let (near, far) = if both_hands && !works_right(&doing) {
        (right, left)
    } else if both_hands {
        (left, right)
    } else {
        (right, right + (right - left))
    };
    // Its `+x` runs from the head to the end it is held at.
    let along = (near - far).with_y(0.0).normalize_or(turn * DVec3::X);
    let yaw = (-along.z).atan2(along.x);
    let family = TOOLS
        .iter()
        .find(|tool| tool.0 == name)
        .map_or_else(|| panic!("no tool is called {name}"), |tool| tool.1);
    let [_, _, deep] = kit
        .get(family)
        .unwrap_or_else(|| panic!("no family {family}"))
        .footprint(request);
    let held = DVec3::new(f64::from(grip[0]), 0.0, f64::from(grip[2]) - 0.5 * deep);
    let middle = near - DQuat::from_rotation_y(yaw) * held;
    ([middle.x, middle.z], yaw)
}

/// The tools of the hamlet's work: a rake at the field, a broom by each door and behind
/// the stall, and an axe and a hammer in the woodcutter's yard.
pub const TOOLS: [Tool; 10] = [
    (
        "carried-rake",
        "village:hand-tool",
        Some("rake"),
        [68.9, 74.6],
    ),
    (
        "carried-broom-stall",
        "village:broom",
        None,
        [STALL[0] + 1.5, STALL[1] + 1.3],
    ),
    ("carried-broom-baker", "village:broom", None, [16.4, 70.5]),
    ("carried-broom-weaver", "village:broom", None, [52.6, 94.7]),
    (
        "carried-broom-smallholder",
        "village:broom",
        None,
        [58.4, 71.7],
    ),
    ("carried-broom-clerk", "village:broom", None, [13.6, 52.0]),
    ("carried-broom-green", "village:broom", None, [45.3, 84.7]),
    (
        "carried-broom-woodcutter",
        "village:broom",
        None,
        [86.0, 93.5],
    ),
    (
        "carried-axe",
        "village:hand-tool",
        Some("axe"),
        [80.1, 95.3],
    ),
    (
        "carried-hammer",
        "village:hand-tool",
        Some("hammer"),
        [78.6, 92.9],
    ),
];

/// The block the woodcutter splits on, before where he stands.
pub const CHOPPING_BLOCK: [f64; 2] = [80.55, 94.4];

/// What the id of every street lamp post holds.
pub const LAMP_POST: &str = "-lamp-post-";
/// The suffix of a street lamp's dark twin: `{digest}@out.ashlar`.
pub const LAMP_OUT: &str = "out";

/// Where the street's lamp posts stand in the world, from the streets as they were built.
#[must_use]
pub fn lamp_posts(built: &[Built]) -> Vec<[f64; 2]> {
    built
        .iter()
        .flat_map(|street| {
            street
                .placements
                .iter()
                .filter(|placement| placement.id.0.contains(LAMP_POST))
                .map(|placement| {
                    let at = placement.pose.translation;
                    yards::to_world(street.pose, [at.x, at.z])
                })
        })
        .collect()
}

/// The chunk a point of the world is in.
fn chunk_of(at: [f64; 2]) -> [i32; 2] {
    let size = settlement::CHUNK_SIZE;
    #[expect(clippy::cast_possible_truncation, reason = "a chunk's index")]
    let chunk = at.map(|v| (v / size + 0.5).floor() as i32);
    chunk
}

/// The id the game knows the tool called `name` by: its street's id, and its name.
///
/// # Panics
///
/// When no tool is called `name`; the list is this module's.
#[must_use]
pub fn tool_id(name: &str) -> String {
    let (_, _, _, at) = TOOLS
        .iter()
        .find(|tool| tool.0 == name)
        .unwrap_or_else(|| panic!("no tool is called {name}"));
    format!("{}-{name}", street_id(chunk_of(*at)))
}

/// The field's rows, each the world `z` of the middle of its beds, south to north.
pub const FIELD_ROWS: [f64; 3] = [72.1, 74.5, 76.9];
/// The world `x` of the middle of each bed of a row, west to east.
pub const FIELD_BEDS: [f64; 3] = [70.4, 73.0, 75.6];
/// A bed of the field: its length along the row and its width, metres.
pub const FIELD_BED: [f64; 2] = [2.4, 1.0];

/// The ground the common and the field keep clear of grass and understory:
/// round the well and its bucket, under the stall and the broom behind it,
/// along the stepping stones from the green's spur to the well, at the foot
/// of the notice board, and the field with the rake beside it.
///
/// Each thins over 0.6 m past its box. The lamp posts, the signposts and
/// what the households keep on the verge stand in the grass.
#[must_use]
pub fn clearings() -> Vec<ScatterClearing> {
    let margin = 0.6;
    let boxed =
        |centre: [f64; 2], half: [f64; 2]| ScatterClearing::new(centre, half).with_margin(margin);
    // The stones run from the spur's edge to 1.3 m before the well.
    let to = DVec2::new(WELL[0], WELL[1] - 1.3);
    let from = DVec2::from_array(nearest_on(&settlement::green_spur().points, to.to_array()));
    let along = to - from;
    let field_x = [TOOLS[0].3[0] - 0.8, FIELD_BEDS[2] + 2.6 + 0.6];
    let field_z = [
        FIELD_ROWS[0] - 0.5 * FIELD_BED[1] - 0.3,
        FIELD_ROWS[2] + 0.5 * FIELD_BED[1] + 0.3,
    ];
    vec![
        boxed([WELL[0] + 0.4, WELL[1] + 0.2], [1.9, 1.6]),
        boxed([STALL[0] + 0.4, STALL[1] + 0.3], [2.4, 1.8]),
        boxed(NOTICE_BOARD, [0.9, 0.4]),
        ScatterClearing::new(
            (from + 0.5 * along).to_array(),
            [0.5 * along.length(), 0.45],
        )
        .with_yaw(-along.y.atan2(along.x))
        .with_margin(0.4),
        boxed(
            [
                f64::midpoint(field_x[0], field_x[1]),
                f64::midpoint(field_z[0], field_z[1]),
            ],
            [
                0.5 * (field_x[1] - field_x[0]),
                0.5 * (field_z[1] - field_z[0]),
            ],
        ),
    ]
}

/// What the common and the streets are, as the content step cooks them.
#[derive(Clone, Debug)]
pub struct Built {
    /// Its structure id.
    pub id: String,
    /// Where the world placed it.
    pub pose: Pose,
    /// Every thing in it.
    pub placements: Vec<Placement>,
    /// The merged things, the loose ones by reference.
    pub building: Building,
    /// The loose things' files.
    pub things: Vec<ThingFile>,
}

/// The id of the part a building of things is begun with, and taken out of.
const PLACEHOLDER: &str = "placeholder";

/// The common's structure: at the green's lamp, turned as the green is, with
/// no pad.
#[must_use]
pub fn common_structure() -> WorldStructure {
    WorldStructure::new(COMMON, COMMON, GREEN, 0.0)
}

/// The id of the street structure of `chunk`.
#[must_use]
pub fn street_id([cx, cz]: [i32; 2]) -> String {
    format!("street-{cx}-{cz}")
}

/// A chunk's street structure: at its middle, with no pad.
#[must_use]
pub fn street_structure(chunk: [i32; 2]) -> WorldStructure {
    let id = street_id(chunk);
    let size = settlement::CHUNK_SIZE;
    WorldStructure::new(
        &id,
        &id,
        [f64::from(chunk[0]) * size, f64::from(chunk[1]) * size],
        0.0,
    )
}

/// The kit the common and the streets are dressed from: the village's for a
/// household of no one in particular.
fn kit() -> Kit {
    rules::household_kit(Style::Village, &public())
}

/// The village itself, as the household its common is dressed for.
fn public() -> Household {
    Household::new("miller", 0.5, 0.7, ashlar_things::fnv1a(COMMON))
}

/// `family` asked for `request` with the middle of its footprint at plan
/// `at`, facing `yaw` radians about `+Y`, standing 2 cm under its
/// footprint's lowest corner on `height`.
fn grounded(
    kit: &Kit,
    id: &str,
    family: &str,
    request: ThingRequest,
    at: [f64; 2],
    yaw: f64,
    height: &dyn Fn(f64, f64) -> f64,
) -> Result<Placement> {
    let [across, _, deep] = kit
        .get(family)
        .with_context(|| format!("no family {family}"))?
        .footprint(&request);
    let turn = DQuat::from_rotation_y(yaw);
    let back = DVec3::new(at[0], 0.0, at[1]) - turn * DVec3::new(0.0, 0.0, 0.5 * deep);
    let pose = Pose::at(back.to_array()).rotated(turn);
    let low = [(-0.5, 0.0), (0.5, 0.0), (0.5, 1.0), (-0.5, 1.0)]
        .iter()
        .map(|(x, z)| {
            let p = pose.transform_point(DVec3::new(x * across, 0.0, z * deep));
            height(p.x, p.z)
        })
        .fold(f64::INFINITY, f64::min);
    let mut pose = pose;
    pose.translation.y = low - 0.02;
    Ok(by_hand(id, family, request, pose, None))
}

/// A tool laid on the ground with its middle at plan `at`, turned by `yaw`: along the
/// slope under its handle, so the point it is held at lies on the ground where the hand
/// comes down to it, where [`grounded`] would sink the higher end into a slope to keep the
/// lowest corner on it.
fn lying(
    kit: &Kit,
    id: &str,
    family: &str,
    request: ThingRequest,
    at: [f64; 2],
    yaw: f64,
    height: &dyn Fn(f64, f64) -> f64,
) -> Result<Placement> {
    let [across, _, deep] = kit
        .get(family)
        .with_context(|| format!("no family {family}"))?
        .footprint(&request);
    let turn = DQuat::from_rotation_y(yaw);
    let middle = DVec3::new(at[0], 0.0, at[1]);
    let end = |side: f64| {
        let point = middle + turn * DVec3::new(side * 0.5 * across, 0.0, 0.0);
        height(point.x, point.z)
    };
    let rise = (end(1.0) - end(-1.0)).atan2(across);
    let rotation = turn * DQuat::from_rotation_z(rise);
    let back = middle - rotation * DVec3::new(0.0, 0.0, 0.5 * deep);
    let mut pose = Pose::at(back.to_array()).rotated(rotation);
    // A hair into the ground, so no light shows under it.
    pose.translation.y = height(middle.x, middle.z) - 0.005;
    Ok(by_hand(id, family, request, pose, None))
}

/// A yaw that turns a thing's front (`+Z`) toward the plan direction
/// `toward`.
fn facing(toward: DVec2) -> f64 {
    toward.x.atan2(toward.y)
}

/// A stone, the lantern and every other thing outdoors is merged or loose as
/// a house's are, under the open sky.
fn applied(id: &str, placements: &[Placement], kit: &Kit) -> Result<(Building, Vec<ThingFile>)> {
    // Merged: every thing in the default group, batched by material.
    let mut builder = Building::builder(format!("integration:{id}")).merged();
    for (slot, key) in things::bindings() {
        builder = builder.material(slot, key);
    }
    // Out of doors, dressed stone is the darker field stone.
    builder = builder.material("dressed_stone", crate::palette::FIELD_STONE);
    // A building holds at least one instance, and the things are added to
    // one: a placeholder stands in until they are, and goes after.
    let placeholder = ashlar::Part::builder(PLACEHOLDER)
        .element(ashlar::Element::new(
            "mark",
            ashlar::Geometry::cuboid([0.01, 0.01, 0.01]),
            "weathered",
        ))
        .build()?;
    let building = builder
        .part(placeholder)
        .instance(ashlar::Instance::new(PLACEHOLDER, PLACEHOLDER))
        .build()?;
    let mut placements = placements.to_vec();
    rules::merged_detail(&mut placements, kit, &|placement, kind| {
        !houses::is_loose(placement, kind)
    });
    let outdoors = Exposure {
        sky: 1.0,
        class: Some(ThingClass::outdoor()),
    };
    let dressed = apply_with(
        building,
        &placements,
        kit,
        &[],
        &ApplyOptions {
            dir: THINGS_DIR,
            exposure: &|_| outdoors.clone(),
            twins: &houses::lit_twins,
        },
        &houses::slice_disposition,
    )
    .with_context(|| format!("applying {id}'s things"))?;
    let mut recipe = dressed.building.into_recipe();
    recipe
        .instances
        .retain(|instance| instance.id != PLACEHOLDER);
    recipe.parts.retain(|part| part.id != PLACEHOLDER);
    Ok((recipe.build()?, dressed.files))
}

/// The common, its structure placed at `pose` over `world`'s ground.
///
/// # Errors
///
/// A family refuses, two things stand in each other, or the building does
/// not validate.
pub fn common(world: &GeneratedWorld, pose: Pose) -> Result<Built> {
    let kit = kit();
    let height = yards::ground_of(world, pose);
    let plan = |p: [f64; 2]| to_plan(pose, p);
    let seeded = |name: &str| ThingRequest::seeded(ashlar_things::fnv1a(&format!("common/{name}")));
    let road = DVec2::new(0.0, -1.0);
    let mut out = Vec::new();
    out.push(grounded(
        &kit,
        "common/well",
        "village:well",
        seeded("well"),
        plan(WELL),
        facing(road),
        &height,
    )?);
    let well = DVec2::from_array(plan(WELL));
    out.push(grounded(
        &kit,
        "common/well-bucket",
        "village:bucket",
        seeded("bucket"),
        (well + DVec2::new(1.25, 0.6)).to_array(),
        0.4,
        &height,
    )?);
    out.push(grounded(
        &kit,
        "common/stall",
        "village:market-stall",
        seeded("stall"),
        plan(STALL),
        facing(road),
        &height,
    )?);
    for (k, x) in [-2.2_f64, 2.2].into_iter().enumerate() {
        out.push(grounded(
            &kit,
            &format!("common/bench-{k}"),
            "village:bench",
            seeded(&format!("bench-{k}")).with_param("length", Value::Float(1.4)),
            [x, -1.0],
            facing(road),
            &height,
        )?);
    }
    out.push(grounded(
        &kit,
        "common/notice-board",
        "village:notice-board",
        seeded("notice-board"),
        plan(NOTICE_BOARD),
        facing(road),
        &height,
    )?);
    // Stepping stones from the green's spur to the well's front.
    let spur = settlement::green_spur();
    let near = nearest_on(
        &spur.points,
        to_world(pose, (well + DVec2::new(0.0, -1.3)).to_array()),
    );
    let from = DVec2::from_array(plan(near));
    let to = well + DVec2::new(0.0, -1.3);
    let start = from + (to - from).normalize_or_zero() * (0.5 * spur.width + 0.5);
    for (k, at) in along(&[start.to_array(), to.to_array()], STONE_EVERY, 0.0, 0.0)
        .into_iter()
        .enumerate()
    {
        let [x, _, z] = at.translation.to_array();
        out.push(grounded(
            &kit,
            &format!("common/stone-{k}"),
            "village:stepping-stone",
            seeded(&format!("stone-{k}")),
            [x, z],
            0.15 * f64::from(u32::try_from(k % 3).unwrap_or(0)),
            &height,
        )?);
    }
    let contents = dress_contents(
        &out,
        &rules::content_rules(Style::Village, &public()),
        &kit,
        &public().dressing(),
    )?;
    out.extend(contents);
    if let Some((a, b, depth)) = overlaps(&out, &kit, 0.002).first() {
        anyhow::bail!("the common: {a} passes {depth:.3} m into {b}");
    }
    let (building, things) = applied(COMMON, &out, &kit)?;
    Ok(Built {
        id: COMMON.into(),
        pose,
        placements: out,
        building,
        things,
    })
}

/// The point of the polyline `path` nearest `p`.
#[allow(
    clippy::many_single_char_names,
    reason = "a segment's ends and a point, as geometry names them"
)]
fn nearest_on(path: &[[f64; 2]], p: [f64; 2]) -> [f64; 2] {
    let p = DVec2::from_array(p);
    let mut best = (f64::INFINITY, p);
    for pair in path.windows(2) {
        let (a, b) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let q = a + ab * t;
        if q.distance(p) < best.0 {
            best = (q.distance(p), q);
        }
    }
    best.1.to_array()
}

/// Whether a world point stands clear of every spur, every yard's parcel and
/// every scattered trunk by `margin`: a lamp post or a signpost may stand
/// there.
fn clear(world: &GeneratedWorld, at: [f64; 2], margin: f64, parcels: &[Vec<[f64; 2]>]) -> bool {
    let p = DVec2::from_array(at);
    let off_spurs = settlement::spurs().iter().all(|road| {
        let q = DVec2::from_array(nearest_on(&road.points, at));
        q.distance(p) > 0.5 * road.width + margin
    });
    let off_lots = parcels.iter().all(|ring| {
        let q = DVec2::from_array(nearest_on(&[ring.as_slice(), &ring[..1]].concat(), at));
        !inside(ring, p) && q.distance(p) > margin
    });
    let off_trunks = yards::trunks(world)
        .iter()
        .all(|t| DVec2::from_array(*t).distance(p) > yards::TRUNK + margin);
    off_spurs && off_lots && off_trunks
}

/// Whether `p` lies inside `ring`, by crossings.
fn inside(ring: &[[f64; 2]], p: DVec2) -> bool {
    let mut inside = false;
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if (a[1] > p.y) != (b[1] > p.y) && p.x < a[0] + (p.y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

/// Every yard's parcel in the world.
fn parcels(yards: &[yards::Yard]) -> Vec<Vec<[f64; 2]>> {
    yards
        .iter()
        .map(|yard| {
            yard.lot
                .parcel
                .iter()
                .map(|p| to_world(yard.pose, *p))
                .collect()
        })
        .collect()
}

/// The lamp posts and signposts of the whole street, in the world: id,
/// family, request and world pose on the plan.
fn street_things(
    world: &GeneratedWorld,
    yards: &[yards::Yard],
) -> Vec<(String, &'static str, ThingRequest, [f64; 2], f64)> {
    let road = settlement::west_road();
    let parcels = parcels(yards);
    let mut out = Vec::new();
    // Where along the road `x` reaches the start of the range.
    let mut s0 = 0.0;
    let mut start = 0.0;
    for pair in road.points.windows(2) {
        let (a, b) = (DVec2::from_array(pair[0]), DVec2::from_array(pair[1]));
        if a.x <= LAMP_RANGE[0] && b.x > LAMP_RANGE[0] {
            s0 = start + (LAMP_RANGE[0] - a.x) / (b.x - a.x) * a.distance(b);
        }
        start += a.distance(b);
    }
    let mut k = 0;
    let mut s = s0;
    loop {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        // Slide a post along the road until it stands clear of the spurs,
        // the yards and the trees.
        let found = [0.0, 2.0, -2.0, 4.0, -4.0, 6.0, -6.0, 8.0, -8.0]
            .iter()
            .find_map(|slide| {
                let pose = along(&road.points, 1e9, side * LAMP_OFF, s + slide)
                    .into_iter()
                    .next()?;
                let at = [pose.translation.x, pose.translation.z];
                clear(world, at, 0.6, &parcels).then_some((at, pose))
            });
        if let Some((at, pose)) = found {
            if at[0] > LAMP_RANGE[1] {
                break;
            }
            let forward = pose.rotation * DVec3::Z;
            out.push((
                format!("lamp-post-{k}"),
                "village:lamp-post",
                ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/lamp-{k}"))),
                at,
                facing(DVec2::new(forward.x, forward.z)),
            ));
        }
        k += 1;
        s += LAMP_EVERY;
        if s > start {
            break;
        }
    }
    // A signpost at each spur's foot, on the north side and west of the
    // spur, its boards to the bridge, the keep and the green.
    let targets = [
        ("wave", settlement::BRIDGE),
        ("key", settlement::KEEP_GATE),
        ("wheat", GREEN),
    ];
    for (name, foot) in [("cottage", [82.0, 62.4]), ("green", [GREEN[0] + 9.5, 60.8])] {
        let candidates = [[-2.4, 3.2], [2.4, 3.2], [-3.2, 3.4], [3.2, 3.4]];
        let Some(at) = candidates
            .iter()
            .map(|[dx, dz]| [foot[0] + dx, foot[1] + dz])
            .find(|at| clear(world, *at, 0.5, &parcels))
        else {
            continue;
        };
        let mut request =
            ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/sign-{name}")))
                .with_param("arms", Value::Int(3));
        for (k, (symbol, to)) in targets.iter().enumerate() {
            let d = DVec2::from_array(*to) - DVec2::from_array(at);
            let heading = (-d.y).atan2(d.x);
            request = request
                .with_param(format!("heading-{k}"), Value::Float(heading))
                .with_param(format!("symbol-{k}"), Value::Choice((*symbol).into()));
        }
        out.push((
            format!("signpost-{name}"),
            "village:signpost",
            request,
            at,
            0.0,
        ));
    }
    out.extend(roadside(world, &parcels));
    out.extend(field(world, &parcels));
    // The tools lie flat where they are used, whatever else stands there: a tool is
    // small, and somebody is about to pick it up.
    let kit = kit();
    for (name, family, tool, _) in TOOLS {
        let mut request = ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/{name}")))
            .with_state("rest", "flat");
        if let Some(tool) = tool {
            request = request.with_param("tool", Value::Choice(tool.into()));
        }
        let (at, yaw) = laid(name, &kit, &request);
        out.push((name.into(), family, request, at, yaw));
    }
    out.push((
        "chopping-block".into(),
        "village:chopping-block",
        ThingRequest::seeded(ashlar_things::fnv1a("street/chopping-block")),
        CHOPPING_BLOCK,
        0.0,
    ));
    out
}

/// The smallholder's field, east of the yard: three rows of three beds running east,
/// with a strip to walk between the rows, and a scarecrow at its east end. A bed that
/// would stand on a trunk is left out.
fn field(
    world: &GeneratedWorld,
    parcels: &[Vec<[f64; 2]>],
) -> Vec<(String, &'static str, ThingRequest, [f64; 2], f64)> {
    let mut out = Vec::new();
    for (row, z) in FIELD_ROWS.into_iter().enumerate() {
        for (bed, x) in FIELD_BEDS.into_iter().enumerate() {
            let at = [x, z];
            if !clear(world, at, 1.3, parcels) {
                continue;
            }
            let name = format!("field-bed-{row}-{bed}");
            let request = ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/{name}")))
                .with_param("length", Value::Float(FIELD_BED[0]))
                .with_param("width", Value::Float(FIELD_BED[1]));
            out.push((name, "village:garden-bed", request, at, 0.0));
        }
    }
    let scarecrow = [FIELD_BEDS[2] + 2.6, FIELD_ROWS[1]];
    if clear(world, scarecrow, 0.6, parcels) {
        out.push((
            "field-scarecrow".into(),
            "village:scarecrow",
            ThingRequest::seeded(ashlar_things::fnv1a("street/field-scarecrow")),
            scarecrow,
            facing(DVec2::new(-1.0, 0.0)),
        ));
    }
    out
}

/// What the households keep by the road outside their yards, beside the
/// foot of each house's spur: a bench to sit and watch the road from, the
/// baker's crates, barrel and flour sack waiting to go in, the smallholder's
/// handcart and sacks, and a trough by the green's spur. Each thing stands on
/// the verge between the road and the yards, at the first of a few places
/// along it that keeps off the road, the spurs, the yards and the trees.
fn roadside(
    world: &GeneratedWorld,
    parcels: &[Vec<[f64; 2]>],
) -> Vec<(String, &'static str, ThingRequest, [f64; 2], f64)> {
    let road = settlement::west_road();
    let off_road = |at: [f64; 2], reach: f64| {
        let q = DVec2::from_array(nearest_on(&road.points, at));
        q.distance(DVec2::from_array(at)) > 0.5 * road.width + 0.6 + reach
    };
    let mut out = Vec::new();
    let seeded = |name: &str| ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/{name}")));
    let mut feet: Vec<(&str, &str, Vec<[f64; 2]>)> = houses::SITES
        .iter()
        .zip(houses::HOUSE_DOORS)
        .map(|(site, door)| (site.id, site.household.0, houses::spur(site, door).points))
        .collect();
    feet.push(("green", "", settlement::green_spur().points));
    for (house, occupation, spur) in feet {
        let (Some(foot), Some(before)) = (spur.last(), spur.iter().rev().nth(1)) else {
            continue;
        };
        let (foot, before) = (DVec2::from_array(*foot), DVec2::from_array(*before));
        let inward = (before - foot).normalize_or(DVec2::Y);
        let across = inward.perp();
        let things: Vec<(&str, &'static str, ThingRequest, f64)> = match (house, occupation) {
            ("green", _) => vec![("trough", "village:trough", seeded("trough"), 0.9)],
            (_, "baker") => vec![
                (
                    "bench",
                    "village:bench",
                    seeded(&format!("{house}-bench")).with_param("length", Value::Float(1.4)),
                    0.8,
                ),
                (
                    "crates",
                    "village:crate",
                    seeded(&format!("{house}-crates")).with_param("stack", Value::Int(2)),
                    0.5,
                ),
                (
                    "barrel",
                    "village:barrel",
                    seeded(&format!("{house}-barrel")),
                    0.4,
                ),
                (
                    "sack",
                    "village:sack",
                    seeded(&format!("{house}-sack")),
                    0.3,
                ),
            ],
            (_, "smallholder") => vec![
                (
                    "cart",
                    "village:handcart",
                    seeded(&format!("{house}-cart")),
                    1.4,
                ),
                (
                    "sack",
                    "village:sack",
                    seeded(&format!("{house}-sack")),
                    0.3,
                ),
            ],
            _ => vec![(
                "bench",
                "village:bench",
                seeded(&format!("{house}-bench")).with_param("length", Value::Float(1.4)),
                0.8,
            )],
        };
        // Alternate sides of the spur, out along the verge.
        let mut taken: Vec<(DVec2, f64)> = Vec::new();
        for (k, (name, family, request, reach)) in things.into_iter().enumerate() {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let found = [2.2, 2.8, 3.4, 4.2, 5.0].iter().find_map(|along| {
                [2.6, 3.0, 3.6].iter().find_map(|out| {
                    let at = foot + across * (side * along) + inward * out;
                    let at_a = at.to_array();
                    (off_road(at_a, reach)
                        && clear(world, at_a, reach + 0.3, parcels)
                        && taken.iter().all(|(p, r)| p.distance(at) > r + reach + 0.2))
                    .then_some(at)
                })
            });
            let Some(at) = found else {
                continue;
            };
            taken.push((at, reach));
            out.push((
                format!("{house}-{name}"),
                family,
                request,
                at.to_array(),
                facing(-inward),
            ));
        }
    }
    out
}

/// The street structure of `chunk`, placed at `pose`, with the lamp posts
/// and signposts that stand in the chunk; `None` for a chunk with none.
///
/// # Errors
///
/// A family refuses or the building does not validate.
pub fn street(
    chunk: [i32; 2],
    world: &GeneratedWorld,
    yards: &[yards::Yard],
    pose: Pose,
) -> Result<Option<Built>> {
    let kit = kit();
    let id = street_id(chunk);
    let height = yards::ground_of(world, pose);
    let size = settlement::CHUNK_SIZE;
    let mut out = Vec::new();
    for (name, family, request, at, yaw) in street_things(world, yards) {
        let owner = [at[0], at[1]].map(|v| (v / size + 0.5).floor());
        #[expect(clippy::cast_possible_truncation, reason = "a chunk's index")]
        if [owner[0] as i32, owner[1] as i32] != chunk {
            continue;
        }
        let place = if name.starts_with(CARRIED) {
            lying
        } else {
            grounded
        };
        out.push(place(
            &kit,
            &format!("{id}-{name}"),
            family,
            request,
            to_plan(pose, at),
            yaw,
            &height,
        )?);
    }
    if out.is_empty() {
        return Ok(None);
    }
    let (building, things) = applied(&id, &out, &kit)?;
    Ok(Some(Built {
        id,
        pose,
        placements: out,
        building,
        things,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_lies_where_the_hands_of_whoever_takes_it_up_come_down() {
        let kit = kit();
        for (name, family, tool, near) in TOOLS {
            let mut request = ThingRequest::seeded(ashlar_things::fnv1a(&format!("street/{name}")))
                .with_state("rest", "flat");
            if let Some(tool) = tool {
                request = request.with_param("tool", Value::Choice(tool.into()));
            }
            let (at, yaw) = laid(name, &kit, &request);
            assert_eq!(chunk_of(at), chunk_of(near), "{name} is laid in its street");
            // The point it is held at is where the near hand comes down, at the spot: the
            // left, for every take of work holds its tool's head past the right, and the
            // right for the hammer, which is held in one.
            let [_, _, deep] = kit.get(family).expect("a family").footprint(&request);
            let (grip, both_hands) = grip_of(name);
            let turn = DQuat::from_rotation_y(yaw);
            let held = DVec3::new(at[0], 0.0, at[1])
                + turn * DVec3::new(f64::from(grip[0]), 0.0, f64::from(grip[2]) - 0.5 * deep);
            let id = tool_id(name);
            let places = crate::village::places();
            let (place, spot) = places
                .iter()
                .find_map(|place| {
                    let spot = place.tools.iter().find(|tool| tool.thing == id)?.spot?;
                    Some((place, spot))
                })
                .expect("a spot");
            let spot = &place.spots[usize::from(spot)];
            let stand = DVec3::new(f64::from(spot.at[0]), 0.0, f64::from(spot.at[1]));
            let facing = DVec2::new(f64::from(spot.facing[0]), f64::from(spot.facing[1]));
            let hand = stand
                + DQuat::from_rotation_y(facing.x.atan2(facing.y))
                    * DVec3::from_array(PUT_DOWN_GRIPS[usize::from(both_hands)]).with_y(0.0);
            assert!(held.distance(hand) < 1e-6, "{name}: {held} and {hand}");
            // And its head, at its `-x`, is past the far hand: to the person's right.
            let headward = turn * DVec3::NEG_X;
            let right = DQuat::from_rotation_y(facing.x.atan2(facing.y)) * DVec3::NEG_X;
            assert!(
                headward.dot(right) > 0.9,
                "{name} lies with its head to the right"
            );
            assert!(
                (stand.distance(held) - 0.48).abs() < 0.02,
                "{name} lies half a metre before the spot"
            );
        }
    }
}
