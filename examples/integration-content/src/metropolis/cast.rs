//! Who lives in the metropolis and what they wear: the city's [`RoleTable`],
//! the cut that turns the wardrobe's suit into street clothes, its
//! [`ActivityTable`] and its people's days.
//!
//! This is the game's data, as the hamlet's and the station's tables are.
//! The libraries know nothing of clerks or noodle bars.
//!
//! The clothes are cut with patterns the wardrobe already has. A zipped top
//! with its yoke and pockets taken off, over tailored trousers in another
//! cloth, is what a resident wears. The knee-length coat the station's
//! botanist wears white is an overcoat in charcoal or camel. The short
//! jacket with a tall collar is a courier's in a colour seen across a
//! street, the harness over a dark suit is the patrol's, and the coverall
//! with its yoke in orange is the street works'.

use ashlar_people::BeardStyle;
use ashlar_people_cast::{
    AncestryMix, AnkleBootsPolicy, OutfitRule, RoleId, RoleProfile, RoleTable, SexPolicy,
};
use ashlar_people_life::{ActivityDef, ActivityTable, PlayedClip, Routine, Task, Where};
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{
    BeltStyle, HandStyle, JacketPattern, LegStyle, MetalKind, OutfitPreset, WardrobeSpec,
};

use crate::cast_tables::Role;

/// Dark cloth for a suit, a pair of trousers or a patrol's uniform.
const DARK: [[f32; 3]; 5] = [
    [0.020, 0.022, 0.026], // black
    [0.038, 0.040, 0.045], // charcoal
    [0.022, 0.030, 0.052], // navy
    [0.050, 0.046, 0.040], // graphite brown
    [0.030, 0.040, 0.036], // bottle
];

/// Overcoats.
const COATS: [[f32; 3]; 6] = [
    [0.030, 0.032, 0.036], // charcoal
    [0.020, 0.028, 0.055], // navy
    [0.330, 0.230, 0.110], // camel
    [0.090, 0.100, 0.070], // olive
    [0.110, 0.022, 0.030], // oxblood
    [0.200, 0.200, 0.190], // stone
];

/// Tops a resident or a stallholder wears.
const TOPS: [[f32; 3]; 8] = [
    [0.020, 0.150, 0.160], // teal
    [0.300, 0.080, 0.030], // rust
    [0.340, 0.240, 0.030], // mustard
    [0.110, 0.030, 0.110], // plum
    [0.120, 0.130, 0.140], // grey
    [0.030, 0.060, 0.170], // blue
    [0.240, 0.030, 0.040], // red
    [0.350, 0.340, 0.310], // off-white
];

/// A courier's jacket: seen across a street in the rain.
const HI_VIS: [[f32; 3]; 3] = [
    [0.520, 0.560, 0.030], // yellow-green
    [0.600, 0.200, 0.020], // orange
    [0.030, 0.420, 0.480], // cyan
];

/// The patrol's blue and the street works' orange.
const PATROL_TRIM: [f32; 3] = [0.030, 0.090, 0.300];
const WORKS_TRIM: [f32; 3] = [0.620, 0.200, 0.015];
/// The street works' coverall: a grey-green drill.
const WORKS_SUIT: [[f32; 3]; 2] = [[0.070, 0.085, 0.070], [0.085, 0.085, 0.080]];

/// The city's [`RoleTable`]: six roles, each a preset of the wardrobe's and
/// the colours it is cast in. [`cut`] finishes what a preset cannot say.
#[must_use]
#[allow(clippy::too_many_lines, reason = "one table, role by role")]
pub fn role_table() -> RoleTable {
    let mut table = RoleTable::default();
    let hair_f = vec![
        HairStyle::SidePartBob,
        HairStyle::HighPonytail,
        HairStyle::LowBun,
        HairStyle::LongWaves,
        HairStyle::CenterPart,
        HairStyle::ShortCrop,
    ];
    let hair_m = vec![
        HairStyle::ShortCrop,
        HairStyle::ShortCrop,
        HairStyle::SweptMedium,
        HairStyle::CenterPart,
    ];
    let beards = vec![
        BeardStyle::CleanShaven,
        BeardStyle::CleanShaven,
        BeardStyle::LightStubble,
        BeardStyle::HeavyStubble,
        BeardStyle::ShortBeard,
    ];
    for role in Role::CITY {
        let age_range = match role {
            Role::Clerk => [26.0, 60.0],
            Role::Courier => [19.0, 34.0],
            Role::Patrol => [24.0, 48.0],
            Role::Vendor => [24.0, 66.0],
            Role::Works => [28.0, 58.0],
            _ => [19.0, 72.0],
        };
        let muscle_range = match role {
            Role::Patrol | Role::Works | Role::Courier => [0.2, 0.7],
            _ => [-0.3, 0.3],
        };
        let (preset, primary, secondary, coat, trim) = match role {
            Role::Clerk => (
                OutfitPreset::CrewLabCoat,
                DARK.to_vec(),
                DARK.to_vec(),
                COATS.to_vec(),
                None,
            ),
            Role::Courier => (
                OutfitPreset::CrewDutyJacket,
                DARK[..2].to_vec(),
                DARK[..2].to_vec(),
                HI_VIS.to_vec(),
                None,
            ),
            Role::Patrol => (
                OutfitPreset::CrewHarness,
                DARK[..3].to_vec(),
                Vec::new(),
                Vec::new(),
                Some(PATROL_TRIM),
            ),
            Role::Works => (
                OutfitPreset::CrewJumpsuit,
                WORKS_SUIT.to_vec(),
                Vec::new(),
                Vec::new(),
                Some(WORKS_TRIM),
            ),
            _ => (
                OutfitPreset::CrewJumpsuit,
                TOPS.to_vec(),
                DARK.to_vec(),
                Vec::new(),
                None,
            ),
        };
        table.insert(RoleProfile {
            id: RoleId::from(role.key()),
            sex: SexPolicy::Any,
            female_height_m: 1.65,
            male_height_m: 1.78,
            age_range,
            muscle_range,
            weight_range: [-0.5, 0.6],
            weight_spread: true,
            ancestry: AncestryMix::Cosmopolitan,
            base_skin_roughness: 0.43,
            max_skin_roughness: 0.64,
            hair_feminine: hair_f.clone(),
            hair_masculine: hair_m.clone(),
            bald_age: 42.0,
            bald_chance: 0.3,
            beards_masculine: beards.clone(),
            dark_hair_melanin: 0.42,
            greying: [0.4, 1.0],
            outfit: OutfitRule {
                presets: vec![preset],
                disable_cloak: true,
                primary_palette: primary,
                secondary_palette: secondary,
                coat_palette: coat,
                skirt_dye_chance: 0.0,
                fixed_trim: trim,
                // A civilian's collar, zip and cuffs are their top's own colour.
                trim_from_primary: trim.is_none(),
                dress_fabric: None,
                leather_tan_range: None,
                metal_override: Some(MetalKind::ForgedSteel),
                wear_range: match role {
                    Role::Works | Role::Courier => [0.30, 0.55],
                    Role::Clerk => [0.04, 0.14],
                    _ => [0.12, 0.40],
                },
                ankle_boots: AnkleBootsPolicy::KeepPreset,
                bare_hands: !matches!(role, Role::Patrol | Role::Works),
                hat: None,
            },
            stoop_bias: 0.0,
            ..RoleProfile::default()
        });
    }
    table
}

/// What `role` wears, from what the table cast: the cut that makes a suit a
/// city's clothes.
///
/// A uniform keeps its yoke and its pockets. Everybody else's top loses
/// them, so it reads as a plain zipped top. A resident's and a
/// stallholder's legs are tailored trousers in the second cloth under a
/// plain belt, and a stallholder's sleeves end above the elbow.
#[must_use]
pub fn cut(role: Role, mut wardrobe: WardrobeSpec) -> WardrobeSpec {
    let plain = JacketPattern {
        yoke: false,
        pockets: false,
        ..JacketPattern::jumpsuit()
    };
    match role {
        Role::Tenant => {
            wardrobe.jacket = Some(plain);
            wardrobe.legs = LegStyle::TailoredTrousers;
            wardrobe.belt = BeltStyle::LeatherBelt;
        }
        Role::Vendor => {
            wardrobe.jacket = Some(JacketPattern {
                sleeve_length: 0.42,
                pockets: true,
                ..plain
            });
            wardrobe.legs = LegStyle::TailoredTrousers;
            wardrobe.belt = BeltStyle::ToolBelt;
        }
        Role::Clerk | Role::Courier => {
            wardrobe.jacket = Some(plain);
        }
        Role::Works => {
            wardrobe.hands = HandStyle::WorkGloves;
        }
        _ => {}
    }
    wardrobe
}

/// The takes of a city's work, which its people are given beside the ones
/// everybody has: reading a slate, looking up at a lamp, crouching to a
/// drain and working a panel.
pub const WORK: [&str; 4] = ["read-pad", "inspect-up", "crouch-panel", "panel"];

/// The city's [`ActivityTable`]: what each activity reads as and the clips
/// it is played in, the likeliest first. Every list ends on a clip
/// everybody is cooked with.
#[must_use]
pub fn activities() -> ActivityTable {
    let mut t = ActivityTable::core();
    t.define("eat", ActivityDef::new("at a meal").unseen());
    t.define("housework", ActivityDef::new("at home").unseen());
    t.define("office", ActivityDef::new("at work upstairs").unseen());
    t.define(
        "dine",
        ActivityDef::new("eating at the counter")
            .together()
            .clips(&["attend", "idle"])
            .voice_clips(&["talk", "idle"], &["listen", "attend", "idle"]),
    );
    t.define(
        "chat",
        ActivityDef::new("talking")
            .together()
            .clips(&["look", "idle"])
            .voice_clips(&["talk"], &["listen"]),
    );
    t.define(
        "watch",
        ActivityDef::new("looking about").clips(&["look", "idle"]),
    );
    t.define(
        "rest",
        ActivityDef::new("taking a rest").clips(&["arms-crossed", "idle"]),
    );
    t.define(
        "shelter",
        ActivityDef::new("out of the rain").clips(&["arms-crossed", "look", "idle"]),
    );
    t.define(
        "wait",
        ActivityDef::new("waiting for a tram").clips(&["look", "stand", "idle"]),
    );
    t.define(
        "read",
        ActivityDef::new("reading a slate").clips(&["read-pad", "attend", "idle"]),
    );
    t.define(
        "sell",
        ActivityDef::new("keeping the stall")
            .together()
            .clips(&["hands-on-hips", "idle"])
            .voice_clips(&["talk"], &["listen"]),
    );
    t.define(
        "browse",
        ActivityDef::new("looking over what is sold")
            .together()
            .clips(&["look", "idle"])
            .voice_clips(&["talk"], &["listen"]),
    );
    t.define(
        "guard",
        ActivityDef::new("on patrol").clips(&["arms-crossed", "look", "idle"]),
    );
    t.define(
        "deliver",
        ActivityDef::new("making a delivery").clips(&["read-pad", "look", "idle"]),
    );
    t.define(
        "mend",
        ActivityDef::new("seeing to a drain").clips(&["crouch-panel", "look", "idle"]),
    );
    t.define(
        "inspect",
        ActivityDef::new("checking a lamp").clips(&["inspect-up", "look", "idle"]),
    );
    t.define(
        "sit",
        ActivityDef::new("sitting")
            .clips(&["sit", "arms-crossed", "idle"])
            .bracket(
                Some(PlayedClip::forwards("sit-down")),
                Some(PlayedClip::forwards("get-up")),
            ),
    );
    t.define(
        "stretch",
        ActivityDef::new("stretching").clips(&["stretch", "hands-on-hips"]),
    );
    t
}

/// The days of the city's people. A task's two times are hours of the day
/// and its two lengths are seconds of play, sixty to an hour. A task at
/// `Work` is done at somebody's work or at one of their haunts near home,
/// whichever offers it (`village::HAUNTS`).
pub mod routines {
    use super::{Routine, Task, Where};
    use Where::{Home, Round, Work};

    /// The evening out that most of the city has: the market, a corner, a
    /// tram shelter while the rain is heavy, from `from` until `until`.
    fn evening(from: f32, until: f32) -> Vec<Task> {
        vec![
            Task::new("dine", Work, [from, until], [110.0, 200.0])
                .weight(8.0)
                .times(2),
            Task::new("browse", Work, [from, until], [25.0, 50.0])
                .weight(3.0)
                .times(2),
            Task::new("chat", Work, [from, until], [90.0, 200.0]).weight(5.0),
            Task::new("shelter", Work, [from, until], [30.0, 70.0]).weight(2.0),
            Task::new("watch", Work, [from, until], [20.0, 40.0]).weight(2.0),
            Task::new("sit", Work, [from, until], [60.0, 140.0]).weight(1.5),
        ]
    }

    /// An office by day and the streets after it, home before midnight.
    #[must_use]
    pub fn clerk() -> Routine {
        let mut tasks = vec![
            Task::new("wait", Work, [7.0, 8.0], [15.0, 30.0])
                .weight(3.0)
                .times(1),
            Task::new("office", Work, [8.0, 12.0], [180.0, 240.0]).must(),
            Task::new("dine", Work, [12.0, 13.5], [40.0, 70.0]).must(),
            Task::new("office", Work, [13.5, 17.5], [180.0, 240.0]).must(),
            Task::new("eat", Home, [22.5, 23.5], [30.0, 50.0]).must(),
        ];
        tasks.extend(evening(17.5, 22.5));
        Routine {
            wake: 6.5,
            bed: 23.75,
            tasks,
        }
    }

    /// The late desk: in at two, out at eleven, and the market until one.
    #[must_use]
    pub fn late_clerk() -> Routine {
        let mut tasks = vec![
            Task::new("eat", Home, [10.5, 12.0], [40.0, 70.0]).must(),
            Task::new("read", Work, [12.0, 14.0], [40.0, 80.0]).weight(2.0),
            Task::new("office", Work, [14.0, 18.0], [200.0, 260.0]).must(),
            Task::new("shelter", Work, [18.0, 20.0], [20.0, 40.0])
                .weight(3.0)
                .times(1),
            Task::new("office", Work, [18.5, 20.5], [90.0, 120.0]).must(),
        ];
        tasks.extend(evening(20.5, 0.75));
        Routine {
            wake: 10.0,
            bed: 1.5,
            tasks,
        }
    }

    /// Keeps a noodle bar from the late afternoon until the small hours.
    #[must_use]
    pub fn night_vendor() -> Routine {
        Routine {
            wake: 12.0,
            bed: 5.5,
            tasks: vec![
                Task::new("eat", Home, [12.5, 14.0], [40.0, 70.0]).must(),
                Task::new("browse", Work, [14.0, 16.0], [25.0, 50.0])
                    .weight(2.0)
                    .times(1),
                Task::new("sell", Work, [16.0, 3.0], [200.0, 400.0]).weight(20.0),
                Task::new("stretch", Work, [17.0, 3.0], [6.0, 10.0]).weight(0.8),
            ],
        }
    }

    /// Keeps a stall from late morning until midnight.
    #[must_use]
    pub fn vendor() -> Routine {
        Routine {
            wake: 8.5,
            bed: 2.5,
            tasks: vec![
                Task::new("eat", Home, [9.0, 10.0], [30.0, 50.0]).must(),
                Task::new("sell", Work, [10.5, 23.75], [200.0, 400.0]).weight(20.0),
                Task::new("stretch", Work, [11.0, 23.5], [6.0, 10.0]).weight(0.8),
                Task::new("chat", Work, [15.0, 23.0], [40.0, 90.0])
                    .weight(1.0)
                    .times(1),
            ],
        }
    }

    /// A courier's round of the tower doors, from `from` until `until`,
    /// with a counter meal in the middle of it.
    fn round(wake: f32, bed: f32, from: f32, until: f32, meal: [f32; 2]) -> Routine {
        Routine {
            wake,
            bed,
            tasks: vec![
                Task::new("deliver", Round, [from, meal[0]], [12.0, 24.0]).weight(10.0),
                Task::new("dine", Work, meal, [40.0, 70.0]).must(),
                Task::new("deliver", Round, [meal[1], until], [12.0, 24.0]).weight(10.0),
                Task::new("shelter", Work, [from, until], [20.0, 40.0]).weight(1.5),
                Task::new("read", Work, [from, until], [15.0, 30.0]).weight(1.0),
            ],
        }
    }

    /// The day's deliveries.
    #[must_use]
    pub fn courier() -> Routine {
        round(6.5, 22.0, 7.5, 20.0, [12.5, 13.5])
    }

    /// The night's deliveries.
    #[must_use]
    pub fn night_courier() -> Routine {
        round(15.0, 5.0, 16.5, 4.0, [22.0, 23.0])
    }

    /// The patrol's beat from `from` until `until`.
    fn beat(wake: f32, bed: f32, from: f32, until: f32, meal: [f32; 2]) -> Routine {
        Routine {
            wake,
            bed,
            tasks: vec![
                Task::new("guard", Round, [from, until], [60.0, 120.0]).weight(10.0),
                Task::new("watch", Work, [from, until], [20.0, 40.0]).weight(3.0),
                Task::new("dine", Work, meal, [40.0, 60.0]).must(),
                Task::new("chat", Work, [from, until], [30.0, 60.0])
                    .weight(1.0)
                    .times(2),
            ],
        }
    }

    /// The day patrol.
    #[must_use]
    pub fn patrol() -> Routine {
        beat(5.0, 21.5, 6.0, 18.5, [12.0, 13.0])
    }

    /// The night patrol.
    #[must_use]
    pub fn night_patrol() -> Routine {
        beat(16.5, 8.0, 18.0, 6.5, [0.0, 1.0])
    }

    /// Lives here: errands by day, the streets in the evening.
    #[must_use]
    pub fn resident() -> Routine {
        let mut tasks = vec![
            Task::new("housework", Home, [7.5, 16.0], [60.0, 120.0]).weight(3.0),
            Task::new("browse", Work, [9.0, 17.0], [25.0, 50.0])
                .weight(3.0)
                .times(2),
            Task::new("rest", Home, [9.0, 17.0], [30.0, 60.0]).weight(2.0),
            Task::new("sit", Work, [10.0, 17.0], [90.0, 200.0]).weight(2.0),
            Task::new("eat", Home, [12.0, 13.5], [40.0, 70.0]).must(),
            Task::new("eat", Home, [22.0, 22.75], [30.0, 50.0]).must(),
        ];
        tasks.extend(evening(17.0, 22.0));
        Routine {
            wake: 7.0,
            bed: 23.0,
            tasks,
        }
    }

    /// Up in the afternoon and out until the market shuts.
    #[must_use]
    pub fn night_owl() -> Routine {
        let mut tasks = vec![
            Task::new("eat", Home, [14.5, 16.0], [40.0, 70.0]).must(),
            Task::new("rest", Home, [16.0, 19.0], [30.0, 60.0]).weight(2.0),
            Task::new("read", Work, [16.0, 19.0], [40.0, 80.0]).weight(2.0),
        ];
        tasks.extend(evening(19.0, 3.5));
        Routine {
            wake: 14.0,
            bed: 4.5,
            tasks,
        }
    }

    /// The street works' round of drains and lamps from `from` until
    /// `until`.
    fn works_round(wake: f32, bed: f32, from: f32, until: f32, meal: [f32; 2]) -> Routine {
        Routine {
            wake,
            bed,
            tasks: vec![
                Task::new("mend", Round, [from, until], [50.0, 100.0]).weight(8.0),
                Task::new("inspect", Round, [from, until], [20.0, 40.0]).weight(6.0),
                Task::new("stretch", Work, [from, until], [6.0, 10.0]).weight(0.6),
                Task::new("dine", Work, meal, [40.0, 60.0]).must(),
                Task::new("shelter", Work, [from, until], [20.0, 40.0]).weight(1.0),
            ],
        }
    }

    /// The day's works.
    #[must_use]
    pub fn works() -> Routine {
        works_round(5.5, 21.5, 6.5, 18.0, [12.0, 13.0])
    }

    /// The night's works.
    #[must_use]
    pub fn night_works() -> Routine {
        works_round(17.0, 8.0, 18.5, 6.5, [23.5, 0.5])
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people_wardrobe::{CloakStyle, EquipmentSlot, TorsoStyle};

    use super::*;
    use crate::cast_tables::cast_person;

    #[test]
    fn a_city_role_is_known_by_its_clothes() {
        for seed in 0..40 {
            for role in Role::CITY {
                let person = cast_person(seed, role);
                assert_eq!(person, cast_person(seed, role));
                let body = person.spec.phenotype;
                assert!((1.50..=1.96).contains(&body.height_m));
                assert!((19.0..=72.0).contains(&body.age), "age {}", body.age);
                let wardrobe = &person.wardrobe;
                assert_eq!(wardrobe.torso, TorsoStyle::Jumpsuit, "{role:?}");
                assert_eq!(wardrobe.cloak, CloakStyle::None);
                let outer = wardrobe.custom_slots.get(&EquipmentSlot::Outer);
                match role {
                    Role::Clerk => assert_eq!(outer.map(String::as_str), Some("outer:lab_coat")),
                    Role::Courier => {
                        assert_eq!(outer.map(String::as_str), Some("outer:duty_jacket"));
                        assert!(HI_VIS.contains(&wardrobe.cloak_dye));
                    }
                    Role::Patrol => {
                        assert_eq!(outer.map(String::as_str), Some("outer:harness"));
                        assert_eq!(wardrobe.trim_color, PATROL_TRIM);
                    }
                    Role::Works => assert_eq!(wardrobe.trim_color, WORKS_TRIM),
                    _ => {
                        assert_eq!(outer, None);
                        assert_eq!(wardrobe.legs, LegStyle::TailoredTrousers);
                        assert!(wardrobe.jacket.is_some_and(|jacket| !jacket.yoke));
                    }
                }
            }
        }
    }

    /// Every list of clips the table plays an activity in ends on a clip
    /// every person is cooked with.
    #[test]
    fn every_activity_falls_back_on_a_clip_everybody_has() {
        for (id, def) in &activities().0 {
            for clips in [&def.clips, &def.speak_clips, &def.listen_clips] {
                if let Some(last) = clips.last() {
                    assert!(
                        crate::people::STANDING.contains(&last.as_str())
                            || crate::people::COMMON_WORK.contains(&last.as_str()),
                        "`{id}` falls back on `{last}`"
                    );
                }
            }
            assert!(!def.phrase.is_empty(), "`{id}` reads as nothing");
        }
    }

    /// Prints forty seeds of each role, to pick the cast from.
    #[test]
    #[ignore = "a table to read, not a check"]
    fn seeds() {
        for role in Role::CITY {
            for seed in 0..48 {
                let person = cast_person(seed, role);
                let body = person.spec.phenotype;
                println!(
                    "{role:?} {seed:2} {} age {:2.0} h {:.2} w {:+.1} {:?} top {:?} coat {:?} anc {:?}",
                    if body.sex > 0.0 { "F" } else { "M" },
                    body.age,
                    body.height_m,
                    body.weight,
                    person.hair,
                    person.wardrobe.primary_dye,
                    person.wardrobe.cloak_dye,
                    body.ancestry.map(|share| (share * 10.0).round()),
                );
            }
        }
    }

    /// Prints each of the city's people: their sex, years and what they wear.
    #[test]
    fn who_they_are() {
        for citizen in &crate::people::CITIZENS {
            let person = cast_person(citizen.seed, citizen.role);
            let body = person.spec.phenotype;
            println!(
                "{:14} on {:14} sex {:+.2} age {:2.0} height {:.2} hair {:?} top {:?} coat {:?}",
                citizen.name,
                citizen.body,
                body.sex,
                body.age,
                body.height_m,
                person.hair,
                person.wardrobe.primary_dye,
                person.wardrobe.cloak_dye
            );
        }
    }
}
