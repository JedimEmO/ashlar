//! The hamlet as its people know it: where they live, where they work, and the ways
//! between.
//!
//! The content step writes this as `people/hamlet.village.ron`, and the game plans its
//! people's days from the file. Every number here comes from the settlement: a door is
//! a house's doorstep, a way is a spur, the well is the common's well.
//!
//! A person's pace is the speed their walk travels at on their own legs, which is known
//! only once they are cooked. [`village`] takes it from the caller.

use ashlar_people_life::{ActivityId, Place, Resident, Routine, Spot, Tool, Village};

use ashlar::glam::Vec2;

use crate::{
    cast_tables::{hamlet_activities, hamlet_routines},
    houses,
    people::VILLAGERS,
    settlement, streets,
};

/// The village's file, under the game's assets.
pub const VILLAGE_FILE: &str = "people/hamlet.village.ron";

/// Seconds of play an hour of the settlement's day takes: a day runs in 24 minutes.
pub const SECONDS_PER_HOUR: f32 = 60.0;

#[allow(
    clippy::cast_possible_truncation,
    reason = "the settlement is a few hundred metres across, which an f32 holds to the millimetre"
)]
const fn single([x, z]: [f64; 2]) -> [f32; 2] {
    [x as f32, z as f32]
}

/// The points the ways run between. The first eleven are the road, west to east; the
/// rest are the spurs to the doors, the green and the field.
pub const NODES: [[f32; 2]; 40] = [
    [-14.0, 64.9],    // 0: the road west of the hamlet
    [0.0, 64.0],      // 1
    [14.0, 62.83],    // 2: the foot of the baker's path
    [16.0, 62.67],    // 3: the foot of the clerk's path
    [24.0, 62.0],     // 4
    [45.5, 60.8],     // 5: the foot of the green's path
    [56.0, 60.0],     // 6: the foot of the smallholder's path
    [70.0, 61.2],     // 7: the foot of the field's path
    [82.0, 62.4],     // 8: the foot of the woodcutter's path
    [107.0, 64.0],    // 9
    [115.5, 64.0],    // 10: the foot of the bridge
    [14.0, 68.6],     // 11: the baker's gate
    [16.0, 53.75],    // 12: the clerk's gate
    [56.0, 70.0],     // 13: the smallholder's gate
    [45.0, 72.0],     // 14: the green's path
    [43.93, 83.45],   // 15: before the green's cottage
    [44.5, 79.2],     // 16: where the weaver's path and the stones leave the green's
    [50.5, 87.0],     // 17: the weaver's path
    [55.0, 92.9],     // 18: the weaver's gate
    [83.0, 76.0],     // 19: the woodcutter's path
    [83.5, 91.26],    // 20: before the woodcutter's door
    [32.0, 77.5],     // 21: before the well
    [42.7, 78.7],     // 22: the east end of the stepping stones
    [29.0, 84.1],     // 23: before the stall
    [29.5, 78.4],     // 24: round the well
    [36.0, 79.2],     // 25: before the benches
    [26.6, 84.6],     // 26: round the stall
    [26.6, 87.4],     // 27: behind the stall
    [68.0, 69.5],     // 28: the field's corner
    [37.4, 77.4],     // 29: the grass where people stand and talk
    [80.4, 93.0],     // 30: the woodcutter's yard
    [43.6, 62.6],     // 31: before the notice board
    [14.0, 70.1],     // 32: the baker's doorstep
    [55.0, 94.4],     // 33: the weaver's doorstep
    [56.0, 71.5],     // 34: the smallholder's doorstep
    [16.0, 52.25],    // 35: the clerk's doorstep
    [43.043, 86.313], // 36: the doorstep of the cottage on the green
    [83.5, 93.76],    // 37: the foot of the woodcutter's porch
    [68.3, 73.3],     // 38: the west end of the strip between the field's first two rows
    [68.3, 75.7],     // 39: and of the strip between the last two
];

/// The nodes a walker goes straight over: the four gates, the six doorsteps, and the two
/// beside the well, whose lanes would take a walker over its wall.
pub const NARROWS: [u16; 12] = [11, 12, 13, 18, 21, 24, 32, 33, 34, 35, 36, 37];

/// How far in front of a bench's seat a sitter's feet are, metres: `sit-down` ends with its
/// hips 0.43 m of the take behind its feet, a little less on most bodies, and sitting and
/// getting up follow it, so the hips stay where it put them.
pub const SEAT_REACH: f32 = 0.40;

/// How far inside its door a house's people stand to be indoors, from the doorstep, metres:
/// the 1.2 m the doorstep stands out, and a stride and a half past the wall.
pub const INDOORS: f32 = 2.7;

/// The ways between the nodes.
pub const WAYS: [[u16; 2]; 39] = [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 4],
    [4, 5],
    [5, 6],
    [6, 7],
    [7, 8],
    [8, 9],
    [9, 10],
    [2, 11],
    [3, 12],
    [6, 13],
    [5, 14],
    [14, 16],
    [16, 15],
    [16, 17],
    [17, 18],
    [8, 19],
    [19, 20],
    [16, 22],
    [22, 25],
    [25, 21],
    [21, 24],
    [24, 23],
    [23, 26],
    [26, 27],
    [7, 28],
    [25, 29],
    [20, 30],
    [5, 31],
    [11, 32],
    [18, 33],
    [13, 34],
    [12, 35],
    [15, 36],
    [20, 37],
    [28, 38],
    [38, 39],
];

/// What each villager is to the village: their name in [`VILLAGERS`], their calling, the
/// place they live at and the places they work at, by name.
const HOUSEHOLDS: [(&str, &str, &str, &[&str]); 11] = [
    (
        "road-merchant",
        "stallkeeper",
        "the baker's house",
        &["the stall"],
    ),
    (
        "road-farmer",
        "smallholder",
        "the smallholding",
        &["the field"],
    ),
    (
        "green-farmer",
        "woodcutter",
        "the woodcutter's cottage",
        &["the woodcutter's cottage"],
    ),
    (
        "road-guard",
        "watchman",
        "the clerk's house",
        &["the bridge", "the west road"],
    ),
    ("road-villager", "clerk", "the clerk's house", &[]),
    ("green-villager", "weaver", "the weaver's house", &[]),
    ("green-elder", "elder", "the cottage on the green", &[]),
    ("road-traveller", "traveller", "the road west", &[]),
    ("road-baker", "baker", "the baker's house", &[]),
    ("field-hand", "farmhand", "the smallholding", &["the field"]),
    (
        "night-guard",
        "night watchman",
        "the weaver's house",
        &["the bridge", "the west road"],
    ),
];

fn routine(calling: &str) -> Routine {
    match calling {
        "stallkeeper" => hamlet_routines::merchant(),
        "smallholder" | "farmhand" => hamlet_routines::farmer(),
        "night watchman" => hamlet_routines::night_watch(),
        "woodcutter" => hamlet_routines::wright(),
        "watchman" => hamlet_routines::guard(),
        "elder" => hamlet_routines::elder(),
        "traveller" => hamlet_routines::traveller(),
        _ => hamlet_routines::villager(),
    }
}

/// The tool called `name` among the street's, for the work `doing` at the place's spot
/// number `spot`, held as [`streets::grip_of`] says.
fn tool(doing: &str, name: &str, spot: u16) -> Tool {
    let (grip, both_hands) = streets::grip_of(name);
    Tool {
        doing: ActivityId::from(doing),
        thing: streets::tool_id(name),
        spot: Some(spot),
        grip,
        both_hands,
        socket: None,
    }
}

/// A house. Its people are indoors a few steps past the door, which they come to over
/// the doorstep, `step`, and so through the door; beside the door is a spot for the work
/// of the doorstep. `faces` is the way the door faces, out of the house.
fn house(name: &str, step: u16, faces: [f32; 2], beside: [f32; 2], broom: &str) -> Place {
    let door = NODES[usize::from(step)];
    let indoors = [door[0] - faces[0] * INDOORS, door[1] - faces[1] * INDOORS];
    Place {
        name: name.to_owned(),
        node: step,
        spots: vec![
            Spot::new(
                indoors,
                [-faces[0], -faces[1]],
                &["sleep", "eat", "housework"],
            ),
            Spot::new(beside, faces, &["sweep", "stretch"]),
        ],
        tools: vec![tool("sweep", broom, 1)],
    }
}

/// The six houses, in the order of their doorsteps among the nodes.
fn homes() -> Vec<Place> {
    let [baker, weaver, smallholder, clerk] = houses::HOUSE_DOORS.map(single);
    let green_door = single(settlement::GREEN_DOOR);
    let green_faces = single(settlement::green_door_facing());
    let cottage_door = single(settlement::COTTAGE_DOOR);
    let south = [0.0, -1.0];
    let north = [0.0, 1.0];
    let mut woodcutter = house(
        "the woodcutter's cottage",
        37,
        south,
        [cottage_door[0] + 1.6, cottage_door[1] - 0.4],
        "carried-broom-woodcutter",
    );
    // The porch is deeper than a doorstep: its foot is 2.74 m from the wall.
    woodcutter.spots[0].at = [cottage_door[0], cottage_door[1] + 4.3];
    // The yard west of the porch, where the wood is split and things mended.
    woodcutter.spots.extend([
        Spot::new([79.6, 94.4], [1.0, 0.0], &["chop", "stretch"]).by(30),
        Spot::new([79.2, 92.2], north, &["hammer"]).by(30),
    ]);
    woodcutter.tools.extend([
        tool("chop", "carried-axe", 2),
        tool("hammer", "carried-hammer", 3),
    ]);
    vec![
        house(
            "the baker's house",
            32,
            south,
            [baker[0] + 1.5, baker[1] - 0.3],
            "carried-broom-baker",
        ),
        house(
            "the weaver's house",
            33,
            south,
            [weaver[0] - 1.5, weaver[1] - 0.2],
            "carried-broom-weaver",
        ),
        house(
            "the smallholding",
            34,
            south,
            [smallholder[0] + 1.5, smallholder[1] - 0.3],
            "carried-broom-smallholder",
        ),
        house(
            "the clerk's house",
            35,
            north,
            [clerk[0] - 1.5, clerk[1] + 0.3],
            "carried-broom-clerk",
        ),
        house(
            "the cottage on the green",
            36,
            green_faces,
            [green_door[0] + 1.3, green_door[1] - 1.1],
            "carried-broom-green",
        ),
        woodcutter,
    ]
}

/// The places, in the order the village's file holds them.
#[must_use]
#[allow(clippy::too_many_lines, reason = "static hamlet place table")]
pub fn places() -> Vec<Place> {
    let well = single(streets::WELL);
    let stall = single(streets::STALL);
    let board = single(streets::NOTICE_BOARD);
    let green = single(settlement::GREEN);
    let south = [0.0, -1.0];
    let north = [0.0, 1.0];
    let beds = streets::FIELD_BEDS.map(|x| single([x, 0.0])[0]);
    let rows = streets::FIELD_ROWS.map(|z| single([0.0, z])[1]);
    let strips = [
        f32::midpoint(rows[0], rows[1]),
        f32::midpoint(rows[1], rows[2]),
    ];
    let mut places = homes();
    places.extend([
        Place {
            name: "the well".to_owned(),
            node: 21,
            // The well faces the road, and its crank is drawn from the front.
            spots: vec![Spot::new([well[0], well[1] - 1.25], north, &["draw_water"])],
            tools: Vec::new(),
        },
        Place {
            name: "the green".to_owned(),
            node: 29,
            spots: vec![
                // Three on the grass south of the benches, turned in on one another.
                Spot::new([36.6, 76.4], [1.0, 0.2], &["chat", "rest", "watch"]),
                Spot::new([38.3, 76.6], [-1.0, 0.2], &["chat", "rest", "watch"]),
                Spot::new([37.5, 77.9], [0.0, -1.0], &["chat", "rest", "watch"]),
                // The benches either side of the lamp face the road. A sitter's spot is
                // where their feet are, out in front of the seat.
                Spot::new(
                    [green[0] - 2.2, green[1] - 1.05 - SEAT_REACH],
                    south,
                    &["sit"],
                )
                .by(25),
                Spot::new(
                    [green[0] + 2.2, green[1] - 1.05 - SEAT_REACH],
                    south,
                    &["sit"],
                )
                .by(25),
            ],
            tools: Vec::new(),
        },
        Place {
            name: "the stall".to_owned(),
            node: 23,
            spots: vec![
                // Its goods face the road. The keeper stands behind them.
                Spot::new(
                    [stall[0], stall[1] + 1.3],
                    south,
                    &["sell", "sweep", "stretch"],
                )
                .by(27),
                Spot::new([stall[0] - 0.7, stall[1] - 1.5], north, &["browse"]),
                Spot::new([stall[0] + 0.8, stall[1] - 1.6], north, &["browse"]),
            ],
            tools: vec![tool("sweep", "carried-broom-stall", 0)],
        },
        Place {
            name: "the field".to_owned(),
            node: 38,
            // On the strips between the rows, each facing a bed. The rake lies at the
            // one most worked at.
            spots: vec![
                Spot::new([beds[0], strips[0]], south, &["hoe", "weed", "stretch"]),
                Spot::new(
                    [beds[1] + 0.4, strips[0]],
                    north,
                    &["hoe", "weed", "stretch"],
                ),
                Spot::new(
                    [beds[1] - 0.6, strips[1]],
                    north,
                    &["hoe", "weed", "stretch"],
                )
                .by(39),
            ],
            tools: vec![tool("hoe", "carried-rake", 1)],
        },
        Place {
            name: "the notice board".to_owned(),
            node: 31,
            spots: vec![Spot::new([board[0], board[1] - 1.2], north, &["watch"])],
            tools: Vec::new(),
        },
        Place {
            name: "the bridge".to_owned(),
            node: 10,
            spots: vec![Spot::new([113.6, 65.7], [1.0, 0.0], &["guard", "watch"])],
            tools: Vec::new(),
        },
        Place {
            name: "the west road".to_owned(),
            node: 1,
            spots: vec![Spot::new([1.5, 65.9], [-1.0, 0.0], &["guard", "watch"])],
            tools: Vec::new(),
        },
        Place {
            name: "the road west".to_owned(),
            node: 0,
            spots: vec![Spot::new([-14.0, 65.4], [1.0, 0.0], &["away"])],
            tools: Vec::new(),
        },
    ]);
    places
}

/// The street's lamps as places: each a node on the road where it passes the lamp, and a
/// spot at the lamp's foot on the road's side of it, facing it. Named west to east.
fn lamp_places(
    lamps: &[[f32; 2]],
    nodes: &mut Vec<[f32; 2]>,
    ways: &mut Vec<[u16; 2]>,
) -> Vec<Place> {
    const NAMES: [&str; 8] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
    ];
    let mut lamps = lamps.to_vec();
    lamps.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out = Vec::new();
    for (lamp, name) in lamps.into_iter().zip(NAMES) {
        // The road is the first eleven nodes, in a line. The lamp's node is the nearest
        // point of it, and joins the two ends of the stretch it is on.
        let post = Vec2::from(lamp);
        let nearest = (0..10_u16)
            .map(|at| {
                let (a, b) = (
                    Vec2::from(NODES[usize::from(at)]),
                    Vec2::from(NODES[usize::from(at) + 1]),
                );
                let along = ((post - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                (at, a.lerp(b, along))
            })
            .min_by(|a, b| a.1.distance(post).total_cmp(&b.1.distance(post)));
        let Some((stretch, on_road)) = nearest else {
            continue;
        };
        let Ok(node) = u16::try_from(nodes.len()) else {
            continue;
        };
        nodes.push(on_road.to_array());
        ways.extend([[stretch, node], [node, stretch + 1]]);
        let towards = (post - on_road).normalize_or(Vec2::Y);
        out.push(Place {
            name: format!("the {name} lamp"),
            node,
            spots: vec![Spot::new(
                (post - towards * 0.7).to_array(),
                towards.to_array(),
                &["tend_lamp"],
            )],
            tools: Vec::new(),
        });
    }
    out
}

/// Who does not run, whatever falls from the sky.
const UNHURRIED: [&str; 1] = ["elder"];

/// The hamlet, with each villager walking and hurrying at the paces `pace_of` gives for
/// their name, and the street's lamps at `lamps`, world `[x, z]`, for the watchman to see to.
///
/// # Panics
///
/// When a household names a villager or a place that is not there: both lists are in
/// this crate, and a test holds them together.
#[must_use]
pub fn village(pace_of: impl Fn(&str) -> [f32; 2], lamps: &[[f32; 2]]) -> Village {
    let mut places = places();
    let (mut nodes, mut ways) = (NODES.to_vec(), WAYS.to_vec());
    let lit = lamp_places(lamps, &mut nodes, &mut ways);
    let lamp_names: Vec<String> = lit.iter().map(|lamp| lamp.name.clone()).collect();
    places.extend(lit);
    let place = |name: &str| {
        let at = places
            .iter()
            .position(|place| place.name == name)
            .unwrap_or_else(|| panic!("no place is called {name}"));
        u16::try_from(at).expect("a handful of places")
    };
    let residents = HOUSEHOLDS
        .iter()
        .map(|&(name, calling, home, work)| {
            let villager = VILLAGERS
                .iter()
                .find(|villager| villager.name == name)
                .unwrap_or_else(|| panic!("no villager is called {name}"));
            Resident {
                name: name.to_owned(),
                calling: calling.to_owned(),
                home: place(home),
                work: work
                    .iter()
                    .copied()
                    // The lamps are the watchman's, as many as the street has.
                    .chain(
                        lamp_names
                            .iter()
                            .map(String::as_str)
                            .filter(|_| calling == "watchman"),
                    )
                    .map(place)
                    .collect(),
                pace: pace_of(name)[0],
                hurry: if UNHURRIED.contains(&calling) {
                    0.0
                } else {
                    pace_of(name)[1]
                },
                seed: villager.seed,
                routine: routine(calling),
                // Their walk's clips, which the content step reads from their cooked body.
                stride: 0.0,
                setting_out: None,
                stopping: None,
            }
        })
        .collect();
    Village {
        seconds_per_hour: SECONDS_PER_HOUR,
        nodes,
        node_heights: Vec::new(),
        node_storeys: Vec::new(),
        ways,
        narrows: NARROWS.to_vec(),
        places,
        residents,
        keep_right: None,
        walls: Vec::new(),
        activities: hamlet_activities(),
        indoor_activity: Some(ActivityId::from("housework")),
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people_life::Life;

    use super::*;

    /// Two lamps, about where the street's first two stand.
    const LAMPS: [[f32; 2]; 2] = [[16.2, 65.5], [37.7, 58.3]];

    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a walk measured every five centimetres, a few hundred steps"
    )]
    fn nobody_walks_over_the_well() {
        use ashlar_people_nav::{End, KEEP_RIGHT, Navigator, Ways};
        use glam::Vec2;
        let village = village(|_| [1.2, 2.6], &LAMPS);
        let ways = Ways::new(&village.nodes, &village.ways, &village.narrows).expect("ways");
        let well = Vec2::from(single(streets::WELL));
        // The well's wall is 0.8 m from its middle, and a person's feet and legs reach a
        // fifth of a metre either side of where they walk.
        let clear = 0.8 + 0.2;
        let ends: Vec<End> = village
            .places
            .iter()
            .flat_map(|place| {
                place
                    .spots
                    .iter()
                    .map(move |spot| End::by(Vec2::from(spot.at), spot.node.unwrap_or(place.node)))
            })
            .collect();
        for from in &ends {
            for to in &ends {
                for lane in [KEEP_RIGHT - 0.25, KEEP_RIGHT + 0.25] {
                    let walk = ways.walk(*from, *to, lane);
                    let near = (0..=(walk.length() * 20.0) as usize)
                        .map(|step| walk.at(step as f32 / 20.0).distance(well))
                        .fold(f32::INFINITY, f32::min);
                    assert!(
                        near >= clear,
                        "from {:?} to {:?} the walk passes {near:.2} m from the well",
                        from.at,
                        to.at
                    );
                }
            }
        }
    }

    #[test]
    fn the_hamlet_holds_together_and_everybody_in_it_has_a_day() {
        let mut life = Life::new(village(|_| [1.2, 2.6], &LAMPS)).expect("the hamlet is sound");
        assert_eq!(life.village().residents.len(), VILLAGERS.len());
        for resident in 0..VILLAGERS.len() {
            let noon = life.time_of(2, 12.0);
            let diary = life.diary(resident, noon);
            assert!(diary.len() >= 4, "{diary:?}");
        }
    }

    #[test]
    fn the_smallholder_works_the_field_and_the_stallkeeper_keeps_the_stall() {
        let mut life = Life::new(village(|_| [1.2, 2.6], &LAMPS)).expect("the hamlet is sound");
        let named = |life: &Life, name: &str| {
            life.village()
                .residents
                .iter()
                .position(|resident| resident.name == name)
                .expect("they live here")
        };
        let (smallholder, keeper) = (named(&life, "road-farmer"), named(&life, "road-merchant"));
        let noon = life.time_of(3, 12.0);
        let field = life.diary(smallholder, noon).join("\n");
        assert!(field.contains("hoeing at the field"), "{field}");
        let stall = life.diary(keeper, noon).join("\n");
        assert!(stall.contains("keeping the stall at the stall"), "{stall}");
        let watchman = named(&life, "road-guard");
        let lamps = life.diary(watchman, noon).join("\n");
        for lamp in ["the first lamp", "the second lamp"] {
            assert_eq!(
                lamps
                    .matches(&format!("seeing to the lamp at {lamp}"))
                    .count(),
                2,
                "{lamp} is seen to at dawn and at dusk:\n{lamps}"
            );
        }
    }

    /// The watch scene at 17:36 has the night watchman come in off the road to the
    /// watchman's post, so he is not on it before then, and he goes home to eat at
    /// midnight, which is a long walk from the bridge.
    #[test]
    fn the_night_watchman_comes_on_after_dusk_and_eats_at_midnight() {
        let mut life = Life::new(village(|_| [1.2, 2.6], &LAMPS)).expect("the hamlet is sound");
        let night = life
            .village()
            .residents
            .iter()
            .position(|resident| resident.calling == "night watchman")
            .expect("the hamlet has a night watchman");
        for day in 1..=4 {
            let plan = life.plan_at(night, life.time_of(day, 20.0));
            let guards: Vec<f32> = plan
                .steps
                .iter()
                .filter(|step| step.doing_str() == "guard")
                .map(|step| life.hour_at(step.start))
                .collect();
            assert!(!guards.is_empty(), "day {day}: no watch kept");
            assert!(
                guards.iter().all(|&hour| hour >= 19.0 || hour < 7.0),
                "day {day}: on watch at {guards:?}"
            );
            let midnight_meal = plan
                .steps
                .iter()
                .any(|step| step.doing_str() == "eat" && life.hour_at(step.start) < 2.5);
            assert!(
                midnight_meal,
                "day {day}: no meal at midnight:\n{}",
                life.diary(night, life.time_of(day, 20.0)).join("\n")
            );
        }
    }

    #[test]
    #[ignore = "prints a day of everybody's, to read"]
    fn print_a_day() {
        let mut life = Life::new(village(|_| [1.2, 2.6], &LAMPS)).expect("the hamlet is sound");
        for resident in 0..VILLAGERS.len() {
            let about = &life.village().residents[resident];
            println!("== {} the {}", about.name, about.calling);
            for line in life.diary(resident, life.time_of(2, 12.0)) {
                println!("  {line}");
            }
        }
    }
}
