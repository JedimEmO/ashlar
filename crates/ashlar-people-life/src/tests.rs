use glam::Vec2;

use super::*;
use crate::village::Activity::{
    Away, Browse, Chat, Chop, DrawWater, Eat, Guard, Hoe, Housework, Rest, Sell, Sit, Sleep,
    Stretch, Sweep, TendLamp, Watch, Weed,
};

fn spot(at: [f32; 2], facing: [f32; 2], doing: &[Activity]) -> Spot {
    Spot::new(at, facing, doing)
}

fn home(name: &str, node: u16, door: [f32; 2]) -> Place {
    Place {
        name: name.to_owned(),
        node,
        spots: vec![
            spot(door, [0.0, 1.0], &[Sleep, Eat, Housework]),
            spot(
                [door[0] + 1.5, door[1] - 1.0],
                [0.0, -1.0],
                &[Sweep, Weed, Chop],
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

/// A street running east with four houses on it, a well and a green north of it, a field
/// to the south, a stall, a post at the east end, and the road out to the west.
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
                    spot([19.0, 16.0], [1.0, 0.0], &[DrawWater]),
                    spot([21.0, 16.0], [-1.0, 0.0], &[DrawWater]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the green".to_owned(),
                node: 5,
                spots: vec![
                    spot([24.0, 20.0], [1.0, 0.0], &[Chat, Rest, Watch]),
                    spot([25.6, 20.0], [-1.0, 0.0], &[Chat, Rest, Watch]),
                    spot([24.8, 21.4], [0.0, -1.0], &[Chat, Rest, Watch]),
                    spot([28.0, 23.0], [0.0, -1.0], &[Sit]),
                    spot([29.0, 23.0], [0.0, -1.0], &[Sit]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the field".to_owned(),
                node: 6,
                spots: vec![
                    spot([18.0, -22.0], [1.0, 0.0], &[Hoe, Weed, Stretch]),
                    spot([24.0, -24.0], [-1.0, 0.0], &[Hoe, Weed, Stretch]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the stall".to_owned(),
                node: 2,
                spots: vec![
                    spot([22.0, 3.5], [0.0, -1.0], &[Sell, Sweep, Stretch]),
                    spot([21.4, 2.0], [0.0, 1.0], &[Browse]),
                    spot([22.8, 2.0], [0.0, 1.0], &[Browse]),
                ],
                tools: Vec::new(),
            },
            Place {
                name: "the east post".to_owned(),
                node: 4,
                spots: vec![spot([60.0, 1.5], [1.0, 0.0], &[Guard, Watch])],
                tools: Vec::new(),
            },
            Place {
                name: "the west lamp".to_owned(),
                node: 1,
                spots: vec![spot([1.0, 2.0], [0.0, 1.0], &[TendLamp])],
                tools: Vec::new(),
            },
            Place {
                name: "the east lamp".to_owned(),
                node: 3,
                spots: vec![spot([41.0, 2.0], [0.0, 1.0], &[TendLamp])],
                tools: Vec::new(),
            },
            Place {
                name: "the road west".to_owned(),
                node: 0,
                spots: vec![spot([-20.0, 0.5], [1.0, 0.0], &[Away])],
                tools: Vec::new(),
            },
        ],
        residents: vec![
            resident("farmer", "farmer", 0, &[6], Routine::farmer()),
            resident("villager", "villager", 1, &[], Routine::villager()),
            resident("merchant", "merchant", 2, &[7], Routine::merchant()),
            resident("guard", "guard", 3, &[8, 9, 10], Routine::guard()),
            resident("elder", "elder", 1, &[], Routine::elder()),
            resident("traveller", "traveller", 11, &[], Routine::traveller()),
        ],
        keep_right: None,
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
            assert!(
                (last.end - first.start - 24.0 * 60.0).abs() < 1e-6,
                "a day is a day long"
            );
            for pair in plan.steps.windows(2) {
                assert!((pair[0].end - pair[1].start).abs() < 1e-9, "no gap");
                assert!(pair[0].end >= pair[0].start, "no step runs backwards");
            }
            let home = life.village().residents[resident].home;
            assert_eq!(first.place(), home);
            assert_eq!(last.place(), home);
            assert!(matches!(last.doing(), Sleep | Away), "{:?}", last.doing());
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
                        "{} turned {turned} rad in a quarter second at {}: {before:?} then {now:?}",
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
    // And a moment can be asked for out of order.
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
            .filter(|(_, moment)| moment.seen && moment.doing != Activity::Walk)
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
        let meals = plan.steps.iter().filter(|step| step.doing() == Eat).count();
        assert_eq!(meals, 2, "a farmer eats at noon and in the evening");
        days.push(life.diary(farmer, life.time_of(day, 12.0)));
    }
    days.dedup();
    assert_eq!(days.len(), 5, "five days, each its own");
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
            assert!(!others.is_empty(), "company is more than one");
            let speaking = company
                .iter()
                .filter(|m| m.place == moment.place && m.voice == Voice::Speaking)
                .count();
            assert_eq!(speaking, 1, "one speaks at a time");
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
                    assert!(
                        moment.facing.dot(towards) > 0.99,
                        "the speaker faces the others"
                    );
                    assert_eq!(moment.heeds, Some(centre));
                } else {
                    // A listener faces half way from the others to the speaker, and looks
                    // at the speaker.
                    let them = (speaker.at - moment.at).normalize();
                    let half = towards.angle_to(them) * 0.5;
                    assert!(
                        (towards.angle_to(moment.facing) - half).abs() < 0.02,
                        "a listener turns half way to the speaker"
                    );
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
        // Each time a turn passes, everybody in company is followed over it frame by frame.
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
                assert!(
                    now.facing.angle_to(last.facing).abs() < 0.05,
                    "{resident} turned {} rad in a frame at {t}",
                    now.facing.angle_to(last.facing)
                );
                if let (Some(a), Some(b)) = (now.heeds, last.heeds) {
                    assert!(a.distance(b) < 0.1, "{resident}'s look jumped at {t}");
                }
                last = now;
            }
        }
        time = passing + 0.1;
    }
    assert!(
        changes > 3,
        "a turn passes among people in company: {changes}"
    );
}

#[test]
fn a_traveller_is_away_by_night_and_about_by_day() {
    let mut life = life();
    let traveller = 5;
    let night = life.moment(traveller, life.time_of(2, 2.0));
    assert_eq!((night.doing, night.seen), (Away, false));
    let seen = (0..200)
        .filter(|&minute| {
            let time = life.time_of(2, 9.0) + f64::from(minute) * 2.5;
            life.moment(traveller, time).seen
        })
        .count();
    assert!(seen > 150, "a traveller is in the village by day: {seen}");
}

#[test]
fn a_day_reads_as_a_diary() {
    let mut life = life();
    let time = life.time_of(1, 12.0);
    let diary = life.diary(0, time);
    assert!(
        diary[0].starts_with("05:15 about the house at the first house"),
        "{diary:?}"
    );
    assert!(
        diary
            .iter()
            .any(|line| line.contains("hoeing at the field")),
        "{diary:?}"
    );
    assert!(diary.last().is_some_and(|line| line.contains("asleep")));
    assert_eq!(clock(6.5), "06:30");
    assert_eq!(clock(23.999), "23:59");
    let about = life.about(0, life.time_of(1, 2.0));
    assert_eq!(about, "asleep at the first house");
    // Asleep before the day has begun, a farmer's next place is in the next plan: none
    // is named. At the well in the morning, the field is.
    let start = life.time_of(1, 5.25);
    let at_the_well = (0..2000)
        .map(|second| start + f64::from(second))
        .find(|&time| life.moment(0, time).doing == DrawWater)
        .expect("a farmer draws water in the morning");
    let then = life.then(0, at_the_well).expect("the day goes on");
    assert_eq!(life.village().places[usize::from(then)].name, "the field");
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
fn a_village_is_written_and_read_as_text() {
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
fn the_lamps_are_seen_to_at_dusk_and_at_dawn_every_one_and_on_time() {
    let mut life = life();
    let guard = 3;
    let lamps: Vec<u16> = [9, 10].to_vec();
    for day in 1..=5 {
        let plan = life.plan_at(guard, life.time_of(day, 12.0));
        for (from, until) in [(5.9, 6.4), (15.5, 16.0)] {
            // The round begins in its hour and takes in every lamp, one after another.
            let round: Vec<&Step> = plan
                .steps
                .iter()
                .filter(|step| {
                    let hour = life.hour_at(step.start);
                    step.doing() == TendLamp && hour >= from && hour < until + 3.0
                })
                .collect();
            let mut seen: Vec<u16> = round.iter().map(|step| step.place()).collect();
            seen.sort_unstable();
            assert_eq!(seen, lamps, "day {day}, the round of {from}");
            let begun = life.hour_at(round[0].start);
            // He sets off within the hour; the walk to the first lamp is after that.
            assert!(begun < until + 1.5, "day {day}: the first lamp at {begun}");
        }
    }
    // A lamp seen to in the evening is known to have been.
    let evening = life.time_of(2, 22.0);
    let (began, ended) = life
        .last_did(guard, evening, TendLamp, 9)
        .expect("it was seen to today");
    assert!(life.hour_at(began) > 15.0, "{}", clock(life.hour_at(began)));
    assert!(ended > began && ended < evening);
    // And before dawn the last time was the evening before.
    let small_hours = life.time_of(3, 3.0);
    let (began, _) = life
        .last_did(guard, small_hours, TendLamp, 9)
        .expect("it was seen to yesterday");
    assert!(began < life.time_of(3, 0.0) && life.hour_at(began) > 15.0);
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
            moment.doing == Hoe && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("a farmer hoes in the morning");
    life.send_home(farmer, sent);
    assert!(life.sent_home(farmer));
    // They walk home without a jump, and are indoors when they get there.
    let home = life.village().residents[farmer].home;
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
    assert_eq!(before.doing, Housework);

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
        before = now;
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
            moment.doing == Activity::Walk && moment.left > 4.0
        })
        .expect("a farmer walks to work");
    let heading_for = life.moment(farmer, walking).place;
    life.send_home(farmer, walking);
    let next = life.moment(farmer, walking + 2.0);
    assert_eq!((next.doing, next.place), (Activity::Walk, heading_for));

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
            moment.doing == Activity::Walk && moment.left > 4.0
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
        stood |= now.doing == Activity::Idle;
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
            moment.doing == Hoe && moment.into > 5.0 && moment.left > 5.0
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
        if now.doing == Activity::Walk {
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
        .find(|moment| moment.doing == Activity::Walk)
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
        before = now;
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
            moment.doing == Hoe && moment.into > 5.0 && moment.left > 5.0
        })
        .expect("a farmer hoes in the morning");
    let was = life.moment(farmer, taken);
    life.take(farmer, taken);
    assert!(life.taken(farmer) && !life.sent_home(farmer));
    // Held, they are where they were and as they were, whatever the clock does.
    for later in [0.0, 1.0, 60.0, 5000.0] {
        let held = life.moment(farmer, taken + later);
        assert_eq!((held.at, held.facing), (was.at, was.facing));
        assert_eq!((held.doing, held.seen), (Hoe, true));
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
            moment.doing == Activity::Walk && moment.into > 3.0 && moment.left > 4.0
        })
        .expect("a farmer walks to work");
    let was = life.moment(farmer, walking);
    let a_little_before = life.moment(farmer, walking - 1.0);
    life.take(farmer, walking);
    // Up to the moment they were taken they went as they were going.
    let then = life.moment(farmer, walking - 1.0);
    assert!(then.at.distance(a_little_before.at) < 1e-4);
    assert_eq!(then.doing, Activity::Walk);
    let held = life.moment(farmer, walking + 30.0);
    assert_eq!((held.at, held.facing), (was.at, was.facing));
    assert_eq!(held.doing, Activity::Idle, "one held from a walk stands");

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
        doing: Hoe,
        thing: "rake".to_owned(),
        spot: None,
        grip: [0.1, 0.015, 0.25],
        both_hands: true,
    });
    // A second farmer at the same field, so their spells of hoeing overlap.
    let mut second = resident("farmhand", "farmer", 0, &[6], Routine::farmer());
    second.seed = 9001;
    village.residents.push(second);
    let farmers = [0, village.residents.len() - 1];
    let mut life = Life::new(village.clone()).expect("the hamlet is sound");
    let mut overlapped = false;
    let mut held = 0;
    for day in 1..=4 {
        let start = life.time_of(day, 5.0);
        // Each stay at the hoe either takes the rake from its first moment to its last, or
        // never does.
        for &farmer in &farmers {
            let plan = life.plan_at(farmer, start);
            for step in &plan.steps {
                if !matches!(step.kind, StepKind::Stay { doing: Hoe, .. }) {
                    continue;
                }
                let times =
                    [0.01, 0.5, 0.99].map(|share| step.start + (step.end - step.start) * share);
                let takes = times.map(|time| life.takes_tool(farmer, time));
                assert!(takes.iter().all(|t| *t == takes[0]), "{farmer} {takes:?}");
                held += usize::from(takes[0]);
            }
        }
        // At no time are both holding it.
        let mut time = start;
        while time < start + 20.0 * 3600.0 {
            let both = farmers.map(|farmer| life.takes_tool(farmer, time));
            assert!(!(both[0] && both[1]), "both hold the rake at {time}");
            let hoeing = farmers.map(|farmer| life.moment(farmer, time).doing == Hoe);
            overlapped |= hoeing[0] && hoeing[1];
            time += 30.0;
        }
    }
    assert!(held > 0, "somebody takes it up");
    assert!(overlapped, "the test needs two at the hoe at once");
    // A tool that lies at one spot is taken up only by whoever works there.
    village.places[6].tools[0].spot = Some(1);
    let mut life = Life::new(village).expect("the hamlet is sound");
    for day in 1..=4 {
        let start = life.time_of(day, 5.0);
        for &farmer in &farmers {
            let plan = life.plan_at(farmer, start);
            for step in &plan.steps {
                if let StepKind::Stay {
                    doing: Hoe, spot, ..
                } = step.kind
                {
                    let middle = f64::midpoint(step.start, step.end);
                    if spot != 1 {
                        assert!(!life.takes_tool(farmer, middle));
                    }
                }
            }
        }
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
    // Forty metres in forty seconds, at a metre a second where the loop goes 1.2.
    let (walked, gait) = along(0.5, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
    assert_eq!(gait, Gait::SettingOut(0.5));
    assert!((walked - start.at(0.5)).abs() < 1e-6);
    let (end, gait) = along(40.0, 40.0, 40.0, (Some(&start), Some(&stop)), 1.4);
    assert!((end - 40.0).abs() < 1e-4, "it arrives: {end}");
    assert_eq!(gait, Gait::Stopping(2.0));
    // The loop ends on a whole number of loops where the stop begins.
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
