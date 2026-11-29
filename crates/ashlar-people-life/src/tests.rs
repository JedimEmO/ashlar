use glam::Vec2;

use super::*;

fn test_activities() -> ActivityTable {
    let mut t = ActivityTable::core();
    t.define("eat", ActivityDef::new("at a meal").unseen());
    t.define("housework", ActivityDef::new("about the house").unseen());
    t.define("chat", ActivityDef::new("talking").together());
    t.define("watch", ActivityDef::new("looking about"));
    t.define("rest", ActivityDef::new("taking a rest"));
    t.define("draw_water", ActivityDef::new("drawing water"));
    t.define("hoe", ActivityDef::new("hoeing"));
    t.define("weed", ActivityDef::new("weeding"));
    t.define("sweep", ActivityDef::new("sweeping"));
    t.define("chop", ActivityDef::new("splitting wood"));
    t.define("sell", ActivityDef::new("keeping the stall").together());
    t.define(
        "browse",
        ActivityDef::new("looking over the stall").together(),
    );
    t.define("guard", ActivityDef::new("on watch"));
    t.define("sit", ActivityDef::new("sitting"));
    t.define("stretch", ActivityDef::new("stretching"));
    t.define("tend_lamp", ActivityDef::new("seeing to the lamp"));
    t
}

fn farmer_routine() -> Routine {
    Routine {
        wake: 5.25,
        bed: 21.0,
        tasks: vec![
            Task::new("draw_water", Where::Anywhere, [5.0, 8.0], [20.0, 35.0])
                .weight(6.0)
                .times(1),
            Task::new("hoe", Where::Work, [5.5, 11.5], [90.0, 180.0]).weight(5.0),
            Task::new("weed", Where::Work, [6.0, 17.5], [70.0, 140.0]).weight(3.0),
            Task::new("stretch", Where::Work, [8.0, 17.0], [6.0, 10.0]).weight(0.6),
            Task::new("eat", Where::Home, [11.5, 13.0], [40.0, 70.0]).must(),
            Task::new("hoe", Where::Work, [13.0, 17.0], [90.0, 180.0]).weight(4.0),
            Task::new("chop", Where::Home, [15.0, 18.5], [60.0, 110.0])
                .weight(2.0)
                .times(1),
            Task::new("chat", Where::Anywhere, [17.0, 20.0], [60.0, 150.0]).weight(5.0),
            Task::new("rest", Where::Anywhere, [17.0, 20.0], [30.0, 60.0]).weight(1.5),
            Task::new("eat", Where::Home, [18.5, 20.5], [40.0, 70.0]).must(),
        ],
    }
}

fn villager_routine() -> Routine {
    Routine {
        wake: 6.25,
        bed: 21.5,
        tasks: vec![
            Task::new("sweep", Where::Home, [6.5, 10.0], [45.0, 80.0])
                .weight(5.0)
                .times(1),
            Task::new("draw_water", Where::Anywhere, [6.5, 10.0], [20.0, 35.0])
                .weight(5.0)
                .times(1),
            Task::new("browse", Where::Anywhere, [8.0, 16.5], [25.0, 50.0])
                .weight(3.0)
                .times(2),
            Task::new("weed", Where::Home, [8.0, 17.0], [70.0, 140.0])
                .weight(2.0)
                .times(2),
            Task::new("housework", Where::Home, [8.0, 17.0], [60.0, 120.0]).weight(2.0),
            Task::new("chat", Where::Anywhere, [9.0, 20.5], [60.0, 150.0]).weight(3.0),
            Task::new("eat", Where::Home, [12.0, 13.5], [40.0, 70.0]).must(),
            Task::new("sit", Where::Anywhere, [13.0, 20.0], [90.0, 200.0]).weight(1.5),
            Task::new("draw_water", Where::Anywhere, [16.0, 18.5], [20.0, 35.0])
                .weight(2.0)
                .times(1),
            Task::new("eat", Where::Home, [18.5, 20.5], [40.0, 70.0]).must(),
        ],
    }
}

fn merchant_routine() -> Routine {
    Routine {
        wake: 6.5,
        bed: 22.0,
        tasks: vec![
            Task::new("sweep", Where::Work, [6.75, 8.5], [45.0, 80.0])
                .weight(3.0)
                .times(1),
            Task::new("sell", Where::Work, [7.5, 12.5], [150.0, 300.0]).weight(20.0),
            Task::new("eat", Where::Home, [12.5, 13.5], [40.0, 70.0]).must(),
            Task::new("sell", Where::Work, [13.0, 18.0], [150.0, 300.0]).weight(20.0),
            Task::new("stretch", Where::Work, [9.0, 17.5], [6.0, 10.0]).weight(1.0),
            Task::new("chat", Where::Anywhere, [18.0, 21.0], [60.0, 150.0]).weight(4.0),
            Task::new("eat", Where::Home, [19.0, 21.0], [40.0, 70.0]).must(),
        ],
    }
}

fn guard_routine() -> Routine {
    Routine {
        wake: 5.75,
        bed: 22.5,
        tasks: vec![
            Task::new("tend_lamp", Where::Round, [5.9, 6.4], [6.0, 9.0]).must(),
            Task::new("tend_lamp", Where::Round, [15.5, 16.0], [6.0, 9.0]).must(),
            Task::new("guard", Where::Work, [6.0, 22.0], [120.0, 240.0]).weight(10.0),
            Task::new("watch", Where::Anywhere, [6.0, 22.0], [20.0, 40.0]).weight(3.0),
            Task::new("eat", Where::Home, [12.0, 13.5], [40.0, 70.0]).must(),
            Task::new("chat", Where::Anywhere, [16.0, 21.0], [60.0, 150.0])
                .weight(1.5)
                .times(2),
            Task::new("eat", Where::Home, [19.0, 20.5], [40.0, 70.0]).must(),
        ],
    }
}

fn elder_routine() -> Routine {
    Routine {
        wake: 7.5,
        bed: 20.0,
        tasks: vec![
            Task::new("sit", Where::Anywhere, [8.0, 18.5], [90.0, 200.0]).weight(6.0),
            Task::new("chat", Where::Anywhere, [9.0, 19.0], [60.0, 150.0]).weight(5.0),
            Task::new("watch", Where::Anywhere, [8.0, 18.5], [20.0, 40.0]).weight(2.0),
            Task::new("weed", Where::Home, [9.0, 11.5], [70.0, 140.0])
                .weight(2.0)
                .times(1),
            Task::new("eat", Where::Home, [12.0, 13.5], [40.0, 70.0]).must(),
            Task::new("housework", Where::Home, [13.5, 15.0], [60.0, 120.0])
                .weight(8.0)
                .times(1),
            Task::new("eat", Where::Home, [17.5, 19.0], [40.0, 70.0]).must(),
        ],
    }
}

fn traveller_routine() -> Routine {
    Routine {
        wake: 8.0,
        bed: 18.5,
        tasks: vec![
            Task::new("watch", Where::Anywhere, [8.0, 18.0], [20.0, 40.0]).weight(3.0),
            Task::new("browse", Where::Anywhere, [8.0, 17.0], [25.0, 50.0])
                .weight(4.0)
                .times(2),
            Task::new("draw_water", Where::Anywhere, [8.0, 17.0], [20.0, 35.0])
                .weight(3.0)
                .times(1),
            Task::new("sit", Where::Anywhere, [10.0, 17.0], [90.0, 200.0]).weight(3.0),
            Task::new("chat", Where::Anywhere, [9.0, 17.5], [60.0, 150.0]).weight(3.0),
            Task::new("rest", Where::Anywhere, [9.0, 17.5], [30.0, 60.0]).weight(2.0),
        ],
    }
}

fn spot(at: [f32; 2], facing: [f32; 2], doing: &[&str]) -> Spot {
    Spot::new(at, facing, doing)
}

fn home(name: &str, node: u16, door: [f32; 2]) -> Place {
    Place {
        name: name.to_owned(),
        node,
        spots: vec![
            spot(door, [0.0, 1.0], &["sleep", "eat", "housework"]),
            spot(
                [door[0] + 1.5, door[1] - 1.0],
                [0.0, -1.0],
                &["sweep", "weed", "chop"],
            ),
        ],
        tools: Vec::new(),
    }
}

fn resident(name: &str, calling: &str, home: u16, work: &[u16], routine: Routine) -> Resident {
    Resident {
        name: name.to_owned(),
        calling: calling.to_owned(),
        home,
        work: work.to_vec(),
        pace: 1.2,
        hurry: 0.0,
        seed: u64::from(home) * 77 + 5,
        routine,
        stride: 0.0,
        setting_out: None,
        stopping: None,
    }
}

fn hamlet() -> Village {
    Village {
        seconds_per_hour: 60.0,
        nodes: vec![
            [-20.0, 0.0],
            [0.0, 0.0],
            [20.0, 0.0],
            [40.0, 0.0],
            [60.0, 0.0],
            [20.0, 15.0],
            [20.0, -18.0],
        ],
        node_heights: Vec::new(),
        node_storeys: Vec::new(),
        ways: vec![[0, 1], [1, 2], [2, 3], [3, 4], [2, 5], [2, 6]],
        narrows: Vec::new(),
        places: vec![
            home("the first house", 1, [0.0, 4.0]),
            home("the second house", 1, [3.0, -4.0]),
            home("the third house", 3, [40.0, 4.0]),
            home("the fourth house", 3, [43.0, -4.0]),
            Place {
                name: "the well".to_owned(),
                node: 5,
                spots: vec![
                    spot([19.0, 16.0], [1.0, 0.0], &["draw_water"]),
                    spot([21.0, 16.0], [-1.0, 0.0], &["draw_water"]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the green".to_owned(),
                node: 5,
                spots: vec![
                    spot([24.0, 20.0], [1.0, 0.0], &["chat", "rest", "watch"]),
                    spot([25.6, 20.0], [-1.0, 0.0], &["chat", "rest", "watch"]),
                    spot([24.8, 21.4], [0.0, -1.0], &["chat", "rest", "watch"]),
                    spot([28.0, 23.0], [0.0, -1.0], &["sit"]),
                    spot([29.0, 23.0], [0.0, -1.0], &["sit"]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the field".to_owned(),
                node: 6,
                spots: vec![
                    spot([18.0, -22.0], [1.0, 0.0], &["hoe", "weed", "stretch"]),
                    spot([24.0, -24.0], [-1.0, 0.0], &["hoe", "weed", "stretch"]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the stall".to_owned(),
                node: 2,
                spots: vec![
                    spot([22.0, 3.5], [0.0, -1.0], &["sell", "sweep", "stretch"]),
                    spot([21.4, 2.0], [0.0, 1.0], &["browse"]),
                    spot([22.8, 2.0], [0.0, 1.0], &["browse"]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the east post".to_owned(),
                node: 4,
                spots: vec![spot([60.0, 1.5], [1.0, 0.0], &["guard", "watch"])],
                tools: Vec::new(),
            },
            Place {
                name: "the west lamp".to_owned(),
                node: 1,
                spots: vec![spot([1.0, 2.0], [0.0, 1.0], &["tend_lamp"])],
                tools: Vec::new(),
            },
            Place {
                name: "the east lamp".to_owned(),
                node: 3,
                spots: vec![spot([41.0, 2.0], [0.0, 1.0], &["tend_lamp"])],
                tools: Vec::new(),
            },
            Place {
                name: "the road west".to_owned(),
                node: 0,
                spots: vec![spot([-20.0, 0.5], [1.0, 0.0], &["away"])],
                tools: Vec::new(),
            },
        ],
        residents: vec![
            resident("farmer", "farmer", 0, &[6], farmer_routine()),
            resident("villager", "villager", 1, &[], villager_routine()),
            resident("merchant", "merchant", 2, &[7], merchant_routine()),
            resident("guard", "guard", 3, &[8, 9, 10], guard_routine()),
            resident("elder", "elder", 1, &[], elder_routine()),
            resident("traveller", "traveller", 11, &[], traveller_routine()),
        ],
        activities: test_activities(),
        indoor_activity: Some(ActivityId::from("housework")),
        keep_right: None,
        walls: Vec::new(),
    }
}

fn life() -> Life {
    Life::new(hamlet()).expect("the hamlet is sound")
}

#[test]
fn a_day_runs_from_waking_to_waking_without_a_gap_and_ends_where_it_began() {
    let mut life = life();
    for resident in 0..life.village().residents.len() {
        for day in 1..=4 {
            let noon = life.time_of(day, 12.0);
            let plan = life.plan_at(resident, noon);
            let first = plan.steps.first().expect("a day has steps");
            let last = plan.steps.last().expect("a day has steps");
            assert!((last.end - first.start - 24.0 * 60.0).abs() < 1e-6);
            for pair in plan.steps.windows(2) {
                assert!((pair[0].end - pair[1].start).abs() < 1e-9);
                assert!(pair[0].end >= pair[0].start);
            }
            let home = life.village().residents[resident].home;
            assert_eq!(first.place(), home);
            assert_eq!(last.place(), home);
            assert!(
                last.doing_str() == ActivityId::SLEEP || last.doing_str() == ActivityId::AWAY,
                "{:?}",
                last.doing()
            );
        }
    }
}

#[test]
fn nobody_jumps_and_nobody_walks_faster_than_their_pace() {
    let mut life = life();
    for resident in 0..life.village().residents.len() {
        let pace = life.village().residents[resident].pace;
        let mut before: Option<Moment> = None;
        let mut time = life.time_of(1, 0.0);
        let end = life.time_of(4, 0.0);
        while time < end {
            let now = life.moment(resident, time);
            if let Some(before) = before {
                let moved = now.at.distance(before.at);
                assert!(
                    moved <= pace * 0.25 * 1.05 + 1e-3,
                    "{} moved {moved} m in a quarter second at {}",
                    life.village().residents[resident].name,
                    clock(life.hour_at(time)),
                );
                if now.seen && before.seen {
                    let turned = before.facing.angle_to(now.facing).abs();
                    assert!(
                        turned < 1.3,
                        "{} turned {turned} rad in a quarter second at {}",
                        life.village().residents[resident].name,
                        clock(life.hour_at(time)),
                    );
                }
            }
            before = Some(now);
            time += 0.25;
        }
    }
}

#[test]
fn the_same_village_gives_the_same_days_whoever_is_asked_first() {
    let (mut one, mut other) = (life(), life());
    let time = one.time_of(3, 15.0);
    let people = one.village().residents.len();
    let forwards: Vec<_> = (0..people).map(|r| one.plan_at(r, time)).collect();
    let mut backwards: Vec<_> = (0..people).rev().map(|r| other.plan_at(r, time)).collect();
    backwards.reverse();
    assert_eq!(forwards, backwards);
    let late = one.moment(0, time + 5000.0);
    let _ = one.moment(0, time - 5000.0);
    assert_eq!(one.moment(0, time + 5000.0), late);
}

#[test]
fn no_two_people_are_seen_standing_on_one_spot() {
    let mut life = life();
    let people = life.village().residents.len();
    let mut time = life.time_of(1, 0.0);
    let end = life.time_of(6, 0.0);
    while time < end {
        let standing: Vec<(usize, Moment)> = (0..people)
            .map(|resident| (resident, life.moment(resident, time)))
            .filter(|(_, moment)| moment.seen && !moment.doing.is(ActivityId::WALK))
            .collect();
        for (at, (one, a)) in standing.iter().enumerate() {
            for (other, b) in &standing[at + 1..] {
                assert!(
                    a.at.distance(b.at) > 0.5,
                    "{one} and {other} share a spot at {}",
                    clock(life.hour_at(time))
                );
            }
        }
        time += 7.0;
    }
}

#[test]
fn nobody_misses_a_meal_and_no_two_days_are_the_same() {
    let mut life = life();
    let farmer = 0;
    let mut days = Vec::new();
    for day in 1..=5 {
        let plan = life.plan_at(farmer, life.time_of(day, 12.0));
        let meals = plan
            .steps
            .iter()
            .filter(|step| step.doing_str() == "eat")
            .count();
        assert_eq!(meals, 2);
        days.push(life.diary(farmer, life.time_of(day, 12.0)));
    }
    days.dedup();
    assert_eq!(days.len(), 5);
}

#[test]
fn people_who_meet_face_one_another_and_take_turns() {
    let mut life = life();
    let people = life.village().residents.len();
    let mut met = 0;
    let mut time = life.time_of(1, 0.0);
    let end = life.time_of(8, 0.0);
    while time < end {
        let company: Vec<Moment> = (0..people)
            .map(|resident| life.moment(resident, time))
            .filter(|moment| moment.voice != Voice::Alone)
            .collect();
        for moment in &company {
            let others: Vec<&Moment> = company
                .iter()
                .filter(|other| other.place == moment.place && other.at != moment.at)
                .collect();
            assert_ne!(others.len(), 0);
            let speaking = company
                .iter()
                .filter(|m| m.place == moment.place && m.voice == Voice::Speaking)
                .count();
            assert_eq!(speaking, 1);
            let settled = |m: &Moment| m.into > 2.0 * TURN && m.left > 2.0 * TURN;
            #[allow(clippy::cast_possible_truncation, reason = "seconds into a turn")]
            let into_turn = time.rem_euclid(crate::SAY) as f32;
            if settled(moment) && others.iter().all(|other| settled(other)) && into_turn > HEED {
                let centre = others.iter().map(|other| other.at).sum::<Vec2>()
                    / f32::from(u8::try_from(others.len()).unwrap_or(u8::MAX));
                let towards = (centre - moment.at).normalize();
                let speaker = company
                    .iter()
                    .find(|m| m.place == moment.place && m.voice == Voice::Speaking)
                    .expect("one speaks");
                if moment.voice == Voice::Speaking {
                    assert!(moment.facing.dot(towards) > 0.99);
                    assert_eq!(moment.heeds, Some(centre));
                } else {
                    let them = (speaker.at - moment.at).normalize();
                    let half = towards.angle_to(them) * 0.5;
                    assert!((towards.angle_to(moment.facing) - half).abs() < 0.02);
                    assert_eq!(moment.heeds, Some(speaker.at));
                }
            }
            met += 1;
        }
        time += 11.0;
    }
    assert!(met > 20, "in a week people meet: {met}");
}

#[test]
fn a_company_turns_to_the_next_speaker_by_degrees() {
    let mut life = life();
    let people = life.village().residents.len();
    let step = 1.0 / 60.0;
    let mut changes = 0;
    let mut time = life.time_of(1, 6.0);
    let end = life.time_of(3, 0.0);
    while time < end && changes < 12 {
        let passing = (time / crate::SAY).ceil() * crate::SAY;
        for resident in 0..people {
            let before = life.moment(resident, passing - 0.05);
            let after = life.moment(resident, passing + 1.5);
            if before.voice == Voice::Alone || after.voice == Voice::Alone {
                continue;
            }
            if before
                .heeds
                .zip(after.heeds)
                .is_none_or(|(a, b)| a.distance(b) < 0.1)
            {
                continue;
            }
            changes += 1;
            let mut last = before;
            let mut t = passing - 0.05;
            while t < passing + 1.5 {
                t += step;
                let now = life.moment(resident, t);
                assert!(now.facing.angle_to(last.facing).abs() < 0.05);
                if let (Some(a), Some(b)) = (now.heeds, last.heeds) {
                    assert!(a.distance(b) < 0.1);
                }
                last = now;
            }
        }
        time = passing + 0.1;
    }
    assert!(changes > 3);
}

#[test]
fn a_traveller_is_away_by_night_and_about_by_day() {
    let mut life = life();
    let traveller = 5;
    let night = life.moment(traveller, life.time_of(2, 2.0));
    assert_eq!((night.doing.as_str(), night.seen), ("away", false));
    let seen = (0..200)
        .filter(|&minute| {
            let time = life.time_of(2, 9.0) + f64::from(minute) * 2.5;
            life.moment(traveller, time).seen
        })
        .count();
    assert!(seen > 150);
}

#[test]
fn a_day_reads_as_a_diary_and_roundtrips_ron() {
    let mut life = life();
    let time = life.time_of(1, 12.0);
    let diary = life.diary(0, time);
    assert!(diary[0].starts_with("05:15 about the house at the first house"));
    assert!(
        diary
            .iter()
            .any(|line| line.contains("hoeing at the field"))
    );
    assert!(diary.last().is_some_and(|line| line.contains("asleep")));
    assert_eq!(clock(6.5), "06:30");
    assert_eq!(clock(23.999), "23:59");
    let about = life.about(0, life.time_of(1, 2.0));
    assert_eq!(about, "asleep at the first house");
    let start = life.time_of(1, 5.25);
    let at_the_well = (0..2000)
        .map(|second| start + f64::from(second))
        .find(|&time| life.moment(0, time).doing == "draw_water")
        .expect("a farmer draws water in the morning");
    let then = life.then(0, at_the_well).expect("the day goes on");
    assert_eq!(life.village().places[usize::from(then)].name, "the field");

    let village = hamlet();
    let text = ron::ser::to_string(&village).expect("it writes");
    let read: Village = ron::from_str(&text).expect("it reads");
    assert_eq!(read, village);
}

#[test]
#[ignore = "prints a day of everybody's, to read"]
fn print_a_day() {
    let mut life = life();
    for resident in 0..life.village().residents.len() {
        println!("== {}", life.village().residents[resident].name);
        for line in life.diary(resident, life.time_of(2, 12.0)) {
            println!("  {line}");
        }
    }
}

#[test]
fn a_village_that_does_not_hold_together_is_refused() {
    let mut cut = hamlet();
    cut.ways.retain(|way| *way != [2, 6]);
    assert!(matches!(Life::new(cut), Err(VillageError::NoWay { .. })));

    let mut homeless = hamlet();
    homeless.residents[0].home = 4;
    assert!(matches!(
        Life::new(homeless),
        Err(VillageError::Resident(_))
    ));

    let mut nowhere = hamlet();
    nowhere.places[4].spots.clear();
    assert_eq!(
        Life::new(nowhere).err(),
        Some(VillageError::Empty("the well".to_owned()))
    );

    // Every activity a village names is one its table defines.
    let unknown = |village: Village| match Life::new(village).err() {
        Some(VillageError::Activity { activity, .. }) => Some(activity.0),
        _ => None,
    };
    let mut misspelt = hamlet();
    misspelt.residents[0].routine.tasks[1].doing = ActivityId::from("hoeing");
    assert_eq!(unknown(misspelt), Some("hoeing".to_owned()));
    let mut odd_spot = hamlet();
    odd_spot.places[4].spots[1]
        .doing
        .push(ActivityId::from("fish"));
    assert_eq!(unknown(odd_spot), Some("fish".to_owned()));
    let mut odd_tool = hamlet();
    odd_tool.places[6].tools.push(Tool {
        doing: ActivityId::from("dig"),
        thing: "spade".to_owned(),
        spot: None,
        grip: [0.0; 3],
        both_hands: true,
        socket: None,
    });
    assert_eq!(unknown(odd_tool), Some("dig".to_owned()));
    let mut odd_indoors = hamlet();
    odd_indoors.indoor_activity = Some(ActivityId::from("knit"));
    assert_eq!(unknown(odd_indoors), Some("knit".to_owned()));
    // The core five need no definition.
    let mut bare = hamlet();
    bare.activities
        .0
        .retain(|id, _| !id.is(ActivityId::SLEEP) && !id.is(ActivityId::IDLE));
    assert!(Life::new(bare).is_ok());

    let mut lost = hamlet();
    lost.residents[2].work = vec![40];
    assert!(matches!(
        Life::new(lost),
        Err(VillageError::Index {
            kind: "place",
            index: 40,
            ..
        })
    ));
}

#[test]
fn the_lamps_are_seen_to_at_dusk_and_at_dawn_every_one_and_on_time() {
    let mut life = life();
    let guard = 3;
    let lamps: Vec<u16> = vec![9, 10];
    let tend = ActivityId::from("tend_lamp");
    for day in 1..=5 {
        let plan = life.plan_at(guard, life.time_of(day, 12.0));
        for (from, until) in [(5.9, 6.4), (15.5, 16.0)] {
            let round: Vec<&Step> = plan
                .steps
                .iter()
                .filter(|step| {
                    let hour = life.hour_at(step.start);
                    step.doing_str() == "tend_lamp" && hour >= from && hour < until + 3.0
                })
                .collect();
            let mut seen: Vec<u16> = round.iter().map(|step| step.place()).collect();
            seen.sort_unstable();
            assert_eq!(seen, lamps);
            let begun = life.hour_at(round[0].start);
            assert!(begun < until + 1.5);
        }
    }
    let evening = life.time_of(2, 22.0);
    let (began, ended) = life
        .last_did(guard, evening, &tend, 9)
        .expect("it was seen to today");
    assert!(life.hour_at(began) > 15.0);
    assert!(ended > began && ended < evening);
    let small_hours = life.time_of(3, 3.0);
    let (began, _) = life
        .last_did(guard, small_hours, &tend, 9)
        .expect("it was seen to yesterday");
    assert!(began < life.time_of(3, 0.0) && life.hour_at(began) > 15.0);
}

#[test]
fn detour_stack_composes_storm_and_scene_without_deadlock() {
    let mut life = life();
    let farmer = 0;
    let start = life.time_of(2, 8.0);
    let t0 = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing == "hoe" && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("farmer hoes in the morning");

    // 1. Storm sends farmer home.
    life.send_home(farmer, t0);
    assert!(life.sent_home(farmer));

    // 2. Scene takes farmer mid-storm; storm remains remembered on stack.
    life.take(farmer, t0 + 5.0);
    assert!(life.taken(farmer));
    assert!(life.sent_home(farmer));

    // 3. Scene ends while storm is STILL active: farmer immediately heads home and stays indoors!
    let back = t0 + 30.0;
    life.give_back(farmer, back, None);
    assert!(!life.taken(farmer));
    assert!(life.sent_home(farmer));
    let sheltered = life.moment(farmer, back + 400.0);
    assert_eq!(sheltered.place, life.village().residents[farmer].home);
    assert!(!sheltered.seen);

    // 4. Storm ends: farmer returns to scheduled day.
    life.call_back(farmer, back + 400.0);
    assert!(!life.sent_home(farmer));

    // 5. Scene taken first, storm starts AND ends while taken: give_back returns directly to day.
    let t1 = back + 800.0;
    life.take(farmer, t1);
    life.send_home(farmer, t1 + 10.0);
    assert!(life.sent_home(farmer) && life.taken(farmer));
    life.call_back(farmer, t1 + 20.0);
    assert!(!life.sent_home(farmer) && life.taken(farmer));
    life.give_back(farmer, t1 + 30.0, None);
    assert!(!life.taken(farmer) && !life.sent_home(farmer));
}

#[test]
fn one_sent_home_walks_there_stays_in_and_walks_back_into_their_day() {
    let mut life = life();
    let farmer = 0;
    // Somewhere in the morning the farmer is at work in the field, in plain sight.
    let start = life.time_of(2, 8.0);
    let sent = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing == "hoe" && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("a farmer hoes in the morning");
    life.send_home(farmer, sent);
    assert!(life.sent_home(farmer));
    let home = life.village().residents[farmer].home;
    assert_eq!(
        life.then(farmer, sent),
        Some(home),
        "home is where they go next"
    );
    // They walk home without a jump, and are indoors when they get there.
    let pace = life.village().residents[farmer].pace;
    let mut before = life.moment(farmer, sent);
    let mut time = sent;
    let called = sent + 400.0;
    while time < called {
        time += 0.25;
        let now = life.moment(farmer, time);
        assert!(
            now.at.distance(before.at) <= pace * 0.25 * 1.05 + 1e-3,
            "a jump on the way home"
        );
        before = now;
    }
    assert_eq!(
        (before.place, before.seen),
        (home, false),
        "home and indoors"
    );
    assert_eq!(before.doing, "housework");

    // Called back, they walk out to what their plan has them at, and from then on they
    // are exactly where their plan says.
    life.call_back(farmer, called);
    assert!(!life.sent_home(farmer));
    let mut untouched = self::life();
    let mut agreed = None;
    while time < called + 3000.0 {
        time += 0.25;
        let now = life.moment(farmer, time);
        assert!(
            now.at.distance(before.at) <= pace * 0.25 * 1.05 + 1e-3,
            "a jump on the way back at {}",
            clock(life.hour_at(time))
        );
        let planned = untouched.moment(farmer, time);
        if agreed.is_none() && now.at == planned.at && now.doing == planned.doing && now.seen {
            agreed = Some(time);
        }
        if let Some(since) = agreed
            && time > since + f64::from(TURN)
        {
            assert_eq!(now.at, planned.at, "back in their day, they stay in it");
            assert_eq!(now.doing, planned.doing);
        }
        before = now;
    }
    assert!(agreed.is_some(), "they got back into their day");
}

#[test]
fn one_sent_home_while_walking_finishes_the_walk_and_one_at_home_stays() {
    let mut life = life();
    let farmer = 0;
    let start = life.time_of(2, 5.0);
    let walking = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing.is(ActivityId::WALK) && moment.left > 4.0
        })
        .expect("a farmer walks to work");
    let heading_for = life.moment(farmer, walking).place;
    life.send_home(farmer, walking);
    let next = life.moment(farmer, walking + 2.0);
    assert_eq!(
        (next.doing.as_str(), next.place),
        (ActivityId::WALK, heading_for)
    );

    // Asleep at night, being sent home changes nothing, and nor does being called back.
    let elder = 4;
    let night = life.time_of(2, 2.0);
    let asleep = life.moment(elder, night);
    life.send_home(elder, night);
    assert_eq!(life.moment(elder, night + 1.0).at, asleep.at);
    life.call_back(elder, night + 50.0);
    let later = life.moment(elder, night + 60.0);
    assert_eq!((later.at, later.seen), (asleep.at, false));
}

#[test]
fn one_sent_home_while_walking_turns_for_home_where_the_walk_ends() {
    let mut life = life();
    let farmer = 0;
    let start = life.time_of(2, 5.0);
    let walking = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing.is(ActivityId::WALK) && moment.left > 4.0
        })
        .expect("a farmer walks to work");
    life.send_home(farmer, walking);
    // From the walk they were on to the one home, they never turn more than a sixth of a
    // turn in a thirtieth of a second, and they stand while they turn.
    let mut before = life.moment(farmer, walking);
    let mut stood = false;
    for step in 1..(120 * 30) {
        let now = life.moment(farmer, walking + f64::from(step) / 30.0);
        if !now.seen {
            break;
        }
        let turned = before.facing.angle_to(now.facing).abs();
        assert!(
            turned < 1.05 / 6.0,
            "turned {turned:.2} rad in a frame, {:?}",
            now.doing
        );
        stood |= now.doing.is(ActivityId::IDLE);
        before = now;
    }
    assert!(stood, "they stood to turn for home");
}

#[test]
fn one_who_can_hurry_runs_home_and_walks_back_out() {
    let mut village = hamlet();
    let farmer = 0;
    let pace = village.residents[farmer].pace;
    village.residents[farmer].hurry = 3.0;
    let mut life = Life::new(village).expect("the hamlet is sound");
    let start = life.time_of(2, 8.0);
    let sent = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing == "hoe" && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("a farmer hoes in the morning");
    life.send_home(farmer, sent);
    // On the way home they go at their hurry, and no faster.
    let mut before = life.moment(farmer, sent);
    let mut ran = false;
    let mut time = sent;
    while before.seen {
        time += 0.25;
        let now = life.moment(farmer, time);
        assert!(now.at.distance(before.at) <= 3.0 * 0.25 * 1.05 + 1e-3);
        if now.doing.is(ActivityId::WALK) {
            assert!((now.pace - 3.0).abs() < 1e-3, "{}", now.pace);
            ran = true;
        }
        before = now;
    }
    assert!(ran, "they went home");
    // Called back, they walk.
    life.call_back(farmer, time + 30.0);
    let out = (0..4000)
        .map(|second| time + 30.0 + f64::from(second))
        .map(|time| life.moment(farmer, time))
        .find(|moment| moment.doing.is(ActivityId::WALK))
        .expect("they come out again");
    assert!((out.pace - pace).abs() < 1e-3, "{}", out.pace);
}

/// Walks `resident` on from `time` to `until` a quarter second at a time, and holds that
/// they never jump or turn faster than a person can; then, if `plan` is given, that once
/// they agree with it they stay with it. Returns the moment at `until` and when they
/// first agreed.
fn walk_on(
    life: &mut Life,
    resident: usize,
    (time, until): (f64, f64),
    mut plan: Option<&mut Life>,
) -> (Moment, Option<f64>) {
    let pace = life.village().residents[resident].pace;
    let mut before = life.moment(resident, time);
    let mut agreed = None;
    let mut time = time;
    while time < until {
        time += 0.25;
        let now = life.moment(resident, time);
        assert!(
            now.at.distance(before.at) <= pace * 0.25 * 1.05 + 1e-3,
            "a jump at {}: {before:?} then {now:?}",
            clock(life.hour_at(time))
        );
        if now.seen && before.seen {
            let turned = before.facing.angle_to(now.facing).abs();
            assert!(
                turned < 1.3,
                "a turn of {turned} rad at {}",
                clock(life.hour_at(time))
            );
        }
        if let Some(plan) = plan.as_deref_mut() {
            let planned = plan.moment(resident, time);
            if agreed.is_none() && now.at == planned.at && now.doing == planned.doing && now.seen {
                agreed = Some(time);
            }
            if let Some(since) = agreed
                && time > since + f64::from(TURN)
            {
                assert_eq!(now.at, planned.at, "back in their day, they stay in it");
                assert_eq!(now.doing, planned.doing);
            }
        }
        before = now;
    }
    (before, agreed)
}

#[test]
fn one_taken_stays_where_they_stood_and_given_back_walks_into_their_day() {
    let mut life = life();
    let farmer = 0;
    let start = life.time_of(2, 8.0);
    let taken = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing == "hoe" && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("a farmer hoes in the morning");
    let was = life.moment(farmer, taken);
    life.take(farmer, taken);
    assert!(life.taken(farmer) && !life.sent_home(farmer));
    // Held, they are where they were and as they were, whatever the clock does.
    for later in [0.0, 1.0, 60.0, 5000.0] {
        let held = life.moment(farmer, taken + later);
        assert_eq!((held.at, held.facing), (was.at, was.facing));
        assert_eq!((held.doing.as_str(), held.seen), ("hoe", true));
    }
    // Neither a storm nor its passing moves one who is held.
    life.send_home(farmer, taken + 10.0);
    life.call_back(farmer, taken + 20.0);
    assert!(life.taken(farmer));

    // Given back, they walk without a jump to what their plan has them at, and from then
    // on are exactly where it says.
    let given = taken + 600.0;
    life.give_back(farmer, given, None);
    assert!(!life.taken(farmer));
    walk_on(&mut life, farmer, (taken, given), None);
    let mut untouched = self::life();
    let (_, agreed) = walk_on(
        &mut life,
        farmer,
        (given, given + 3000.0),
        Some(&mut untouched),
    );
    assert!(agreed.is_some(), "they got back into their day");
}

#[test]
fn one_taken_while_walking_stands_and_one_put_elsewhere_walks_back_from_there() {
    let mut life = life();
    let farmer = 0;
    let start = life.time_of(2, 5.0);
    let walking = (0..4000)
        .map(|second| start + f64::from(second))
        .find(|&time| {
            let moment = life.moment(farmer, time);
            moment.doing.is(ActivityId::WALK) && moment.into > 3.0 && moment.left > 4.0
        })
        .expect("a farmer walks to work");
    let was = life.moment(farmer, walking);
    let a_little_before = life.moment(farmer, walking - 1.0);
    life.take(farmer, walking);
    // Up to the moment they were taken they went as they were going.
    let then = life.moment(farmer, walking - 1.0);
    assert!(then.at.distance(a_little_before.at) < 1e-4);
    assert!(then.doing.is(ActivityId::WALK));
    let held = life.moment(farmer, walking + 30.0);
    assert_eq!((held.at, held.facing), (was.at, was.facing));
    assert_eq!(
        held.doing,
        ActivityId::idle(),
        "one held from a walk stands"
    );

    // Something in play walked them eight metres off and turned them round.
    let given = walking + 120.0;
    let put = was.at + Vec2::new(6.0, 5.3);
    let facing = -was.facing;
    life.give_back(farmer, given, Some((put, facing)));
    let back = life.moment(farmer, given);
    assert_eq!((back.at, back.facing), (put, facing));
    assert!(back.seen);
    let mut untouched = self::life();
    let (_, agreed) = walk_on(
        &mut life,
        farmer,
        (given, given + 3000.0),
        Some(&mut untouched),
    );
    assert!(agreed.is_some(), "they got back into their day");
}

#[test]
fn one_taken_while_asleep_is_given_back_indoors_and_stays_in() {
    let mut life = life();
    let elder = 4;
    let night = life.time_of(2, 2.0);
    let asleep = life.moment(elder, night);
    life.take(elder, night);
    life.give_back(elder, night + 50.0, None);
    let later = life.moment(elder, night + 60.0);
    assert_eq!((later.at, later.seen), (asleep.at, false));
    let mut untouched = self::life();
    assert_eq!(
        life.moment(elder, night + 600.0),
        untouched.moment(elder, night + 600.0)
    );
}

#[test]
fn one_tool_is_in_one_pair_of_hands_for_the_whole_of_a_stay() {
    let mut village = hamlet();
    village.places[6].tools.push(Tool {
        doing: ActivityId::from("hoe"),
        thing: "rake".to_owned(),
        spot: None,
        grip: [0.1, 0.015, 0.25],
        both_hands: true,
        socket: None,
    });
    let mut second = resident("farmhand", "farmer", 0, &[6], farmer_routine());
    second.seed = 9001;
    village.residents.push(second);
    let farmers = [0, village.residents.len() - 1];
    let mut life = Life::new(village.clone()).expect("the hamlet is sound");
    let mut overlapped = false;
    let mut held = 0;
    for day in 1..=4 {
        let start = life.time_of(day, 5.0);
        for &farmer in &farmers {
            let plan = life.plan_at(farmer, start);
            for step in &plan.steps {
                if step.doing_str() != "hoe" {
                    continue;
                }
                let times =
                    [0.01, 0.5, 0.99].map(|share| step.start + (step.end - step.start) * share);
                let takes = times.map(|time| life.takes_tool(farmer, time));
                assert!(takes.iter().all(|t| *t == takes[0]), "{farmer} {takes:?}");
                held += usize::from(takes[0]);
            }
        }
        let mut time = start;
        while time < start + 20.0 * 3600.0 {
            let both = farmers.map(|farmer| life.takes_tool(farmer, time));
            assert!(!(both[0] && both[1]), "both hold the rake at {time}");
            let hoeing = farmers.map(|farmer| life.moment(farmer, time).doing == "hoe");
            overlapped |= hoeing[0] && hoeing[1];
            time += 30.0;
        }
    }
    assert!(held > 0);
    assert!(overlapped);

    village.places[6].tools[0].spot = Some(1);
    let mut life = Life::new(village).expect("the hamlet is sound");
    for day in 1..=4 {
        let start = life.time_of(day, 5.0);
        for &farmer in &farmers {
            let plan = life.plan_at(farmer, start);
            for step in &plan.steps {
                if let StepKind::Stay { doing, spot, .. } = &step.kind
                    && doing == "hoe"
                {
                    let middle = f64::midpoint(step.start, step.end);
                    if *spot != 1 {
                        assert!(!life.takes_tool(farmer, middle));
                    }
                }
            }
        }
    }
}

#[test]
fn a_tool_does_not_change_hands_at_midnight() {
    let mut village = hamlet();
    // A second spot at the east post, and a lantern there for whoever stands guard.
    let post = 8;
    village.places[post]
        .spots
        .push(spot([60.0, -1.5], [1.0, 0.0], &["guard", "watch"]));
    village.places[post].tools.push(Tool {
        doing: ActivityId::from("guard"),
        thing: "lantern".to_owned(),
        spot: None,
        grip: [0.0, 0.1, 0.0],
        both_hands: false,
        socket: None,
    });
    // Two watchmen from one house: the first stands guard from about 22:45 for fifty
    // minutes, the second from about 23:10 for seventy, over midnight.
    let watch = |from: f32, minutes: f32| Routine {
        wake: 21.0,
        bed: 6.0,
        tasks: vec![Task::new("guard", Where::Work, [from, from + 0.1], [minutes, minutes]).must()],
    };
    village.residents.push(resident(
        "first watch",
        "watchman",
        2,
        &[8],
        watch(22.5, 50.0),
    ));
    village.residents.push(resident(
        "second watch",
        "watchman",
        2,
        &[8],
        watch(22.9, 70.0),
    ));
    let second = village.residents.len() - 1;
    let first = second - 1;
    let mut life = Life::new(village).expect("the hamlet is sound");
    let guarding = |life: &mut Life, resident: usize, day: u32| {
        let plan = life.plan_at(resident, life.time_of(day, 23.0));
        plan.steps
            .iter()
            .find(|step| step.doing_str() == "guard")
            .map(|step| (step.start, step.end))
            .expect("they stand guard")
    };
    for day in 1..=3 {
        let midnight = life.time_of(day + 1, 0.0);
        let (a, b) = (
            guarding(&mut life, first, day),
            guarding(&mut life, second, day),
        );
        assert!(a.0 < b.0 && b.0 < a.1, "the two overlap: {a:?} {b:?}");
        assert!(a.1 < midnight && b.1 > midnight, "{a:?} {b:?} {midnight}");
        // The first has it from first to last, the second never, before midnight or after.
        for time in [a.0 + 1.0, a.1 - 1.0] {
            assert!(life.takes_tool(first, time));
        }
        for time in [b.0 + 1.0, midnight - 1.0, midnight + 1.0, b.1 - 1.0] {
            assert!(
                !life.takes_tool(second, time),
                "the lantern goes to the second watch at {}",
                clock(life.hour_at(time))
            );
        }
        // Asked in the other order, after midnight first, it is the same.
        let mut fresh = Life::new(life.village().clone()).expect("the hamlet is sound");
        assert!(!fresh.takes_tool(second, midnight + 1.0));
        assert!(!fresh.takes_tool(second, midnight - 1.0));
    }
}

/// A clip of setting out that gathers pace from a stand to `pace` over `seconds`, and one
/// of stopping that loses it.
fn gathers(pace: f32, seconds: f32) -> (Gather, Gather) {
    let steps = 60;
    #[allow(clippy::cast_precision_loss, reason = "a few steps")]
    let at = |index: usize| index as f32 / steps as f32 * seconds;
    let start = (0..=steps)
        .map(|index| pace * at(index) * at(index) / (2.0 * seconds))
        .collect();
    let stop = (0..=steps)
        .map(|index| pace * at(index) - pace * at(index) * at(index) / (2.0 * seconds))
        .collect();
    (
        Gather {
            seconds,
            metres: start,
        },
        Gather {
            seconds,
            metres: stop,
        },
    )
}

#[test]
fn a_walk_sets_out_and_stops_in_its_clips_and_arrives_when_the_plan_says() {
    let (start, stop) = gathers(1.2, 2.0);
    let (walked, gait) = along(0.5, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
    assert_eq!(gait, Gait::SettingOut(0.5));
    assert!((walked - start.at(0.5)).abs() < 1e-6);
    let (end, gait) = along(40.0, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
    assert!((end - 40.0).abs() < 1e-4);
    assert_eq!(gait, Gait::Stopping(2.0));
    let (_, gait) = along(38.0 - 1e-4, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
    let Gait::Striding { metres, since } = gait else {
        panic!("striding before the stop: {gait:?}");
    };
    let loops = metres / 1.4;
    assert!((loops - loops.round()).abs() < 1e-3, "{loops} loops");
    assert!((since.expect("it set out") - 36.0).abs() < 1e-3);
    // No jump anywhere, and never back.
    let mut was = 0.0;
    let mut t = 0.0;
    while t <= 40.0 {
        let (now, _) = along(t, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
        assert!(now >= was - 1e-5, "back at {t}");
        assert!(
            now - was < 1.25 * 1.2 / 60.0 + 1e-4,
            "a jump at {t}: {was} to {now}"
        );
        was = now;
        t += 1.0 / 60.0;
    }
    // A walk too short to make the time up in leaves the stop out, then both.
    let (_, gait) = along(3.0, 6.0, 6.0, (Some(&start), Some(&stop)), 1.4);
    assert!(
        matches!(gait, Gait::Striding { .. } | Gait::SettingOut(_)),
        "{gait:?}"
    );
    let (walked, gait) = along(1.0, 2.0, 2.0, (Some(&start), Some(&stop)), 1.4);
    assert_eq!(gait, Gait::Even);
    assert!((walked - 1.0).abs() < 1e-6);
}

#[test]
fn a_walker_with_clips_of_setting_out_and_stopping_is_where_the_plan_says_at_any_time() {
    let (start, stop) = gathers(1.2, 2.0);
    let mut village = hamlet();
    for resident in &mut village.residents {
        resident.setting_out = Some(start.clone());
        resident.stopping = Some(stop.clone());
        resident.stride = 1.4;
    }
    let mut life = Life::new(village).expect("the hamlet is sound");
    let mut ended = 0;
    for resident in 0..6 {
        let plan = life.plan_at(resident, life.time_of(1, 12.0));
        for (number, step) in plan.steps.iter().enumerate() {
            let StepKind::Go { walk, .. } = &step.kind else {
                continue;
            };
            // It is where the plan says at both ends, whatever was asked before.
            let first = life.moment(resident, step.start + 1e-3);
            let last = life.moment(resident, step.end - 1e-3);
            assert!(
                first.at.distance(walk.at(0.0)) < 0.05,
                "{resident} {number}"
            );
            assert!(
                last.at.distance(walk.at(walk.length())) < 0.05,
                "{resident} {number}"
            );
            if matches!(last.gait, Gait::Stopping(_)) {
                ended += 1;
            }
        }
    }
    assert!(ended > 3, "walks come to a stand in their clip: {ended}");
}
