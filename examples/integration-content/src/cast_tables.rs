//! Game-specific population role tables, activity tables, and daily routines for the
//! medieval hamlet and orbital station vertical slices.
//!
//! Neither `ashlar-people-cast` nor `ashlar-people-life` hardcodes genres, dyes, roles, or
//! activities: games supply their own serializable [`RoleTable`], [`ActivityTable`], and
//! [`Routine`] definitions here (or load them from RON/JSON files).

use std::sync::OnceLock;

use ashlar_people::BeardStyle;
use ashlar_people_cast::{
    AncestryMix, AnkleBootsPolicy, CastPerson, HatRule, OutfitRule, RoleId, RoleProfile, RoleTable,
    SexPolicy,
};
use ashlar_people_life::{ActivityDef, ActivityTable, PlayedClip, Routine, Task, Where};
use ashlar_people_skin::HairStyle;
use ashlar_people_wardrobe::{MetalKind, OutfitPreset};

/// Dyes the hamlet owns, as linear RGB: undyed linen and wool, and plant dyes.
const VILLAGE_CLOTH: [[f32; 3]; 10] = [
    [0.19, 0.16, 0.11],    // undyed linen
    [0.085, 0.066, 0.045], // undyed brown wool
    [0.030, 0.050, 0.085], // woad blue
    [0.060, 0.090, 0.115], // faded woad
    [0.115, 0.028, 0.022], // madder red
    [0.060, 0.045, 0.032], // walnut brown
    [0.150, 0.115, 0.030], // weld yellow
    [0.040, 0.065, 0.035], // moss green
    [0.040, 0.038, 0.038], // charcoal
    [0.100, 0.092, 0.080], // ash grey
];

const VILLAGE_SECONDARY: [[f32; 3]; 4] = [
    VILLAGE_CLOTH[1],
    VILLAGE_CLOTH[8],
    VILLAGE_CLOTH[9],
    VILLAGE_CLOTH[0],
];

const SUIT_PALETTE: [[f32; 3]; 4] = [
    [0.050, 0.056, 0.064], // slate
    [0.038, 0.040, 0.045], // charcoal
    [0.068, 0.070, 0.068], // mid grey
    [0.046, 0.052, 0.044], // grey-green
];

const COAT_PALETTE: [[f32; 3]; 2] = [[0.62, 0.63, 0.61], [0.55, 0.58, 0.59]];

/// The station's departments, each with one colour, few enough to tell apart at ten metres.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Department {
    /// The bridge: cobalt blue.
    Command,
    /// The machines: safety orange.
    Engineering,
    /// Hydroponics and medical: green.
    Sciences,
    /// Galley, stores and dock: yellow.
    Services,
}

impl Department {
    /// Linear RGB trim colour for this department.
    #[must_use]
    pub const fn colour(self) -> [f32; 3] {
        match self {
            Self::Command => [0.030, 0.075, 0.250],
            Self::Engineering => [0.46, 0.105, 0.012],
            Self::Sciences => [0.022, 0.175, 0.105],
            Self::Services => [0.44, 0.33, 0.025],
        }
    }
}

/// Roles used by the hamlet and station vertical slices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Works the land: tunic, trousers, boots, often a hat.
    Farmer,
    /// Keeps a house or stall: dress.
    Villager,
    /// Buys and sells: doublet and boots.
    Merchant,
    /// Stands watch: padded coat.
    Guard,
    /// Passing through: long worn coat.
    Traveller,
    /// Village elder: robe.
    Elder,
    /// Station bridge watch officer.
    Officer,
    /// Station engineer.
    Engineer,
    /// Station reactor technician.
    Technician,
    /// Station botanist.
    Botanist,
    /// Station medic.
    Medic,
    /// Station cook.
    Cook,
    /// Station dock hand.
    DockHand,
    /// City office worker: a long coat over a dark suit.
    Clerk,
    /// City stallholder: a short-sleeved top and a money belt.
    Vendor,
    /// City courier: a bright short jacket.
    Courier,
    /// City patrol: a dark suit under a harness.
    Patrol,
    /// City resident: a zipped top and trousers.
    Tenant,
    /// City street works: a coverall with a bright yoke.
    Works,
}

impl Role {
    /// All six hamlet roles.
    pub const HAMLET: [Self; 6] = [
        Self::Farmer,
        Self::Villager,
        Self::Merchant,
        Self::Guard,
        Self::Traveller,
        Self::Elder,
    ];

    /// All seven station crew roles.
    pub const CREW: [Self; 7] = [
        Self::Officer,
        Self::Engineer,
        Self::Technician,
        Self::Botanist,
        Self::Medic,
        Self::Cook,
        Self::DockHand,
    ];

    /// All six metropolis roles.
    pub const CITY: [Self; 6] = [
        Self::Clerk,
        Self::Vendor,
        Self::Courier,
        Self::Patrol,
        Self::Tenant,
        Self::Works,
    ];

    /// Stable string key in the data-driven [`RoleTable`].
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Farmer => "farmer",
            Self::Villager => "villager",
            Self::Merchant => "merchant",
            Self::Guard => "guard",
            Self::Traveller => "traveller",
            Self::Elder => "elder",
            Self::Officer => "officer",
            Self::Engineer => "engineer",
            Self::Technician => "technician",
            Self::Botanist => "botanist",
            Self::Medic => "medic",
            Self::Cook => "cook",
            Self::DockHand => "dock_hand",
            Self::Clerk => "clerk",
            Self::Vendor => "vendor",
            Self::Courier => "courier",
            Self::Patrol => "patrol",
            Self::Tenant => "tenant",
            Self::Works => "works",
        }
    }

    /// Whether this role belongs to the orbital station crew.
    #[must_use]
    pub fn is_crew(self) -> bool {
        Self::CREW.contains(&self)
    }

    /// Whether this role belongs to the metropolis.
    #[must_use]
    pub fn is_city(self) -> bool {
        Self::CITY.contains(&self)
    }

    /// Department colour for station crew roles.
    #[must_use]
    pub const fn department(self) -> Option<Department> {
        match self {
            Self::Officer => Some(Department::Command),
            Self::Engineer | Self::Technician => Some(Department::Engineering),
            Self::Botanist | Self::Medic => Some(Department::Sciences),
            Self::Cook | Self::DockHand => Some(Department::Services),
            _ => None,
        }
    }
}

/// Builds the medieval hamlet [`RoleTable`].
#[must_use]
pub fn hamlet_role_table() -> RoleTable {
    let mut table = RoleTable::default();
    for role in Role::HAMLET {
        table.insert(hamlet_profile(role));
    }
    table
}

/// Builds the orbital station [`RoleTable`].
#[must_use]
pub fn station_role_table() -> RoleTable {
    let mut table = RoleTable::default();
    let crew_hair_f = vec![
        HairStyle::LowBun,
        HairStyle::HighPonytail,
        HairStyle::SidePartBob,
        HairStyle::LowBun,
    ];
    let crew_hair_m = vec![
        HairStyle::ShortCrop,
        HairStyle::ShortCrop,
        HairStyle::SweptMedium,
    ];
    let crew_beards = vec![
        BeardStyle::CleanShaven,
        BeardStyle::CleanShaven,
        BeardStyle::LightStubble,
        BeardStyle::HeavyStubble,
        BeardStyle::ShortBeard,
    ];

    for role in Role::CREW {
        let age_range = match role {
            Role::Officer => [34.0, 58.0],
            Role::Technician | Role::DockHand => [22.0, 45.0],
            _ => [26.0, 56.0],
        };
        let muscle_range = match role {
            Role::DockHand | Role::Engineer | Role::Technician => [0.2, 0.7],
            _ => [-0.15, 0.35],
        };
        let preset = match role {
            Role::Officer => OutfitPreset::CrewDutyJacket,
            Role::Engineer | Role::Technician | Role::DockHand => OutfitPreset::CrewHarness,
            Role::Botanist | Role::Medic => OutfitPreset::CrewLabCoat,
            _ => OutfitPreset::CrewJumpsuit,
        };
        let wear_range = match role {
            Role::Engineer | Role::Technician | Role::DockHand => [0.25, 0.50],
            _ => [0.06, 0.18],
        };
        table.insert(RoleProfile {
            id: RoleId::from(role.key()),
            sex: SexPolicy::Any,
            female_height_m: 1.65,
            male_height_m: 1.78,
            age_range,
            muscle_range,
            weight_range: [-0.5, 0.5],
            weight_spread: true,
            ancestry: AncestryMix::Cosmopolitan,
            base_skin_roughness: 0.42,
            max_skin_roughness: 0.60,
            hair_feminine: crew_hair_f.clone(),
            hair_masculine: crew_hair_m.clone(),
            bald_age: 40.0,
            bald_chance: 0.3,
            beards_masculine: crew_beards.clone(),
            dark_hair_melanin: 0.40,
            greying: [0.4, 1.0],
            outfit: OutfitRule {
                presets: vec![preset],
                disable_cloak: true,
                primary_palette: SUIT_PALETTE.to_vec(),
                secondary_palette: Vec::new(),
                coat_palette: if preset == OutfitPreset::CrewLabCoat {
                    COAT_PALETTE.to_vec()
                } else {
                    Vec::new()
                },
                skirt_dye_chance: 0.0,
                fixed_trim: role.department().map(Department::colour),
                trim_from_primary: false,
                dress_fabric: None,
                leather_tan_range: None,
                metal_override: Some(MetalKind::ForgedSteel),
                wear_range,
                ankle_boots: AnkleBootsPolicy::KeepPreset,
                bare_hands: role == Role::Engineer,
                hat: None,
            },
            stoop_bias: 0.0,
            ..RoleProfile::default()
        });
    }
    table
}

/// Casts a person for either vertical slice using the cached [`RoleTable`]s.
///
/// # Panics
///
/// Never panics: every [`Role`] variant is registered in its table.
#[must_use]
pub fn cast_person(seed: u64, role: Role) -> CastPerson {
    static HAMLET: OnceLock<RoleTable> = OnceLock::new();
    static STATION: OnceLock<RoleTable> = OnceLock::new();
    static CITY: OnceLock<RoleTable> = OnceLock::new();
    let table = if role.is_crew() {
        STATION.get_or_init(station_role_table)
    } else if role.is_city() {
        CITY.get_or_init(crate::metropolis::cast::role_table)
    } else {
        HAMLET.get_or_init(hamlet_role_table)
    };
    let mut person = table
        .cast(seed, role.key())
        .expect("role is present in vertical-slice RoleTable");
    if role.is_city() {
        // The table picks a preset and its colours; the cut that makes it a
        // city's clothes is the metropolis's own.
        person.wardrobe = crate::metropolis::cast::cut(role, person.wardrobe);
    }
    person
}

fn hamlet_outfit(role: Role) -> OutfitRule {
    let presets = match role {
        Role::Farmer => vec![OutfitPreset::Commoner],
        Role::Villager => vec![OutfitPreset::Sundress, OutfitPreset::KeyholeDress],
        Role::Merchant => vec![OutfitPreset::Scholar],
        Role::Guard => vec![OutfitPreset::Gambeson],
        Role::Traveller => vec![OutfitPreset::Traveler],
        _ => vec![OutfitPreset::Robe],
    };
    let wear_range = match role {
        Role::Merchant => [0.08, 0.20],
        Role::Traveller | Role::Farmer => [0.35, 0.65],
        _ => [0.15, 0.45],
    };
    let ankle_boots = match role {
        Role::Farmer => AnkleBootsPolicy::Always,
        Role::Villager => AnkleBootsPolicy::MasculineOnly,
        _ => AnkleBootsPolicy::KeepPreset,
    };
    let hat = matches!(role, Role::Farmer | Role::Traveller).then(|| HatRule {
        chance: 0.5,
        brim_m: [0.085, 0.115],
        crown_m: [0.10, 0.13],
        felt_palette: vec![[0.42, 0.33, 0.16], [0.10, 0.08, 0.06]],
    });
    OutfitRule {
        presets,
        disable_cloak: true,
        primary_palette: VILLAGE_CLOTH.to_vec(),
        secondary_palette: VILLAGE_SECONDARY.to_vec(),
        coat_palette: Vec::new(),
        skirt_dye_chance: if role == Role::Villager { 0.4 } else { 0.0 },
        fixed_trim: None,
        trim_from_primary: true,
        dress_fabric: (role == Role::Villager).then(|| "cloth:linen".into()),
        leather_tan_range: Some([0.7, 1.2]),
        metal_override: None,
        wear_range,
        ankle_boots,
        bare_hands: false,
        hat,
    }
}

fn hamlet_profile(role: Role) -> RoleProfile {
    let sex = match role {
        Role::Villager => SexPolicy::Feminine,
        Role::Guard => SexPolicy::Masculine,
        _ => SexPolicy::Any,
    };
    let age_range = match role {
        Role::Elder => [58.0, 78.0],
        Role::Guard => [22.0, 45.0],
        Role::Merchant => [30.0, 60.0],
        _ => [19.0, 62.0],
    };
    let muscle_range = match role {
        Role::Farmer | Role::Guard => [0.25, 0.75],
        Role::Merchant | Role::Elder => [-0.3, 0.1],
        _ => [-0.1, 0.4],
    };
    let (weight_range, weight_spread) = if role == Role::Merchant {
        ([0.0, 0.6], false)
    } else {
        ([-0.45, 0.45], true)
    };
    RoleProfile {
        id: RoleId::from(role.key()),
        sex,
        female_height_m: 1.64,
        male_height_m: 1.77,
        age_range,
        muscle_range,
        weight_range,
        weight_spread,
        ancestry: AncestryMix::LocalWithVisitors {
            local: [0.82, 0.06, 0.12],
            visitor_chance: 0.15,
        },
        base_skin_roughness: if matches!(role, Role::Farmer | Role::Traveller) {
            0.49
        } else {
            0.44
        },
        max_skin_roughness: 0.68,
        hair_feminine: vec![
            HairStyle::LowBun,
            HairStyle::LowBun,
            HairStyle::HighPonytail,
            HairStyle::SidePartBob,
            HairStyle::CenterPart,
            HairStyle::LongWaves,
        ],
        hair_masculine: vec![
            HairStyle::ShortCrop,
            HairStyle::ShortCrop,
            HairStyle::SweptMedium,
            HairStyle::CenterPart,
        ],
        bald_age: 50.0,
        bald_chance: 0.3,
        beards_masculine: vec![
            BeardStyle::CleanShaven,
            BeardStyle::LightStubble,
            BeardStyle::HeavyStubble,
            BeardStyle::ShortBeard,
            BeardStyle::ShortBeard,
        ],
        dark_hair_melanin: 0.45,
        greying: [0.5, 1.0],
        outfit: hamlet_outfit(role),
        stoop_bias: if role == Role::Farmer { 0.03 } else { 0.0 },
        ..RoleProfile::default()
    }
}

/// The hamlet's [`ActivityTable`]: what each activity reads as, and the clips it is played
/// in, the likeliest first. Every list ends on a clip every villager is cooked with.
#[must_use]
pub fn hamlet_activities() -> ActivityTable {
    let mut t = ActivityTable::core();
    t.define("eat", ActivityDef::new("at a meal").unseen());
    t.define("housework", ActivityDef::new("about the house").unseen());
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
        "draw_water",
        ActivityDef::new("drawing water").clips(&["draw-water", "hands-on-hips"]),
    );
    t.define(
        "hoe",
        ActivityDef::new("hoeing").clips(&["hoe", "hands-on-hips"]),
    );
    t.define("weed", ActivityDef::new("weeding").clips(&["weed", "look"]));
    t.define(
        "sweep",
        ActivityDef::new("sweeping").clips(&["sweep", "look"]),
    );
    t.define(
        "chop",
        ActivityDef::new("splitting wood").clips(&["chop", "hands-on-hips"]),
    );
    t.define(
        "hammer",
        ActivityDef::new("hammering").clips(&["hammer", "hands-on-hips"]),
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
        ActivityDef::new("looking over the stall")
            .together()
            .clips(&["look", "idle"])
            .voice_clips(&["talk"], &["listen"]),
    );
    t.define(
        "guard",
        ActivityDef::new("on watch").clips(&["arms-crossed", "idle"]),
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
    t.define(
        "tend_lamp",
        ActivityDef::new("seeing to the lamp").clips(&["tend-lamp", "look"]),
    );
    t
}

/// The station's [`ActivityTable`], read and played as the hamlet's is.
#[must_use]
pub fn station_activities() -> ActivityTable {
    let mut t = ActivityTable::core();
    t.define("housework", ActivityDef::new("about the house").unseen());
    t.define(
        "dine",
        ActivityDef::new("at a meal")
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
        "guard",
        ActivityDef::new("on watch").clips(&["arms-crossed", "idle"]),
    );
    t.define(
        "operate",
        ActivityDef::new("at the controls").clips(&["console", "look", "idle"]),
    );
    t.define(
        "adjust",
        ActivityDef::new("working a panel").clips(&["panel", "console", "idle"]),
    );
    t.define(
        "cook",
        ActivityDef::new("cooking").clips(&["panel", "console", "idle"]),
    );
    t.define(
        "read",
        ActivityDef::new("reading").clips(&["read-pad", "attend", "idle"]),
    );
    t.define(
        "inspect",
        ActivityDef::new("looking things over").clips(&["inspect-up", "look", "idle"]),
    );
    t.define(
        "mend",
        ActivityDef::new("mending").clips(&["crouch-panel", "hammer", "idle"]),
    );
    t.define(
        "tend",
        ActivityDef::new("tending the plants").clips(&["tend-rack", "weed", "idle"]),
    );
    t
}

/// The hamlet's residents' days.
pub mod hamlet_routines {
    use super::{Routine, Task, Where};

    /// Up before the sun, on the land until the evening, and on the green after.
    #[must_use]
    pub fn farmer() -> Routine {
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

    /// Mends what the village breaks: a morning at the bench, an afternoon about the houses.
    #[must_use]
    pub fn wright() -> Routine {
        Routine {
            wake: 6.0,
            bed: 21.5,
            tasks: vec![
                Task::new("draw_water", Where::Anywhere, [6.0, 8.0], [20.0, 35.0])
                    .weight(4.0)
                    .times(1),
                Task::new("hammer", Where::Work, [6.5, 12.0], [80.0, 160.0]).weight(6.0),
                Task::new("chop", Where::Work, [7.0, 17.0], [60.0, 110.0]).weight(3.0),
                Task::new("eat", Where::Home, [12.0, 13.5], [40.0, 70.0]).must(),
                Task::new("hammer", Where::Work, [13.0, 17.5], [80.0, 160.0]).weight(5.0),
                Task::new("stretch", Where::Work, [8.0, 17.0], [6.0, 10.0]).weight(0.6),
                Task::new("chat", Where::Anywhere, [17.0, 21.0], [60.0, 150.0]).weight(5.0),
                Task::new("eat", Where::Home, [18.5, 20.5], [40.0, 70.0]).must(),
            ],
        }
    }

    /// The house first, then errands, and a good deal of the day in talk.
    #[must_use]
    pub fn villager() -> Routine {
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

    /// Sets out a stall in the morning and keeps it until the light goes.
    #[must_use]
    pub fn merchant() -> Routine {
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

    /// Stands the posts by day, with a look in at the green between them, and sees to
    /// the lamps at either end of it.
    #[must_use]
    pub fn guard() -> Routine {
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

    /// Sleeps by day and stands watch from dusk to first light, with a meal at midnight.
    #[must_use]
    pub fn night_watch() -> Routine {
        Routine {
            wake: 17.5,
            bed: 7.0,
            tasks: vec![
                Task::new("eat", Where::Home, [18.0, 19.0], [40.0, 70.0]).must(),
                Task::new("chat", Where::Anywhere, [19.0, 21.0], [60.0, 120.0])
                    .weight(2.0)
                    .times(1),
                Task::new("guard", Where::Work, [19.0, 6.0], [100.0, 200.0]).weight(10.0),
                Task::new("watch", Where::Anywhere, [19.0, 6.0], [20.0, 40.0]).weight(4.0),
                Task::new("eat", Where::Home, [0.0, 1.0], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Up late, out to a seat in the sun, and home early.
    #[must_use]
    pub fn elder() -> Routine {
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

    /// Comes in off the road in the morning, sees the place, and is gone by evening.
    /// Their home is the road out.
    #[must_use]
    pub fn traveller() -> Routine {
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
}

#[cfg(test)]
mod tests {
    use ashlar_people_wardrobe::{CloakStyle, TorsoStyle};

    use super::*;

    #[test]
    fn a_hamlet_role_is_recognisable_by_its_clothes_and_years() {
        for seed in 0..50 {
            assert!(cast_person(seed, Role::Elder).spec.phenotype.age >= 58.0);
            assert!(cast_person(seed, Role::Villager).spec.phenotype.sex > 0.0);
            assert!(cast_person(seed, Role::Guard).spec.phenotype.sex < 0.0);
            for role in Role::HAMLET {
                let person = cast_person(seed, role);
                assert_eq!(person, cast_person(seed, role));
                let body = person.spec.phenotype;
                assert!((1.50..=1.96).contains(&body.height_m));
                assert!((19.0..=78.0).contains(&body.age), "age {}", body.age);
                assert!(body.sex.abs() >= 0.6);
                assert_eq!(person.wardrobe.cloak, CloakStyle::None);
            }
        }
    }

    #[test]
    fn a_crew_wears_its_department_and_its_suit() {
        for seed in 0..40 {
            for role in Role::CREW {
                let person = cast_person(seed, role);
                let body = person.spec.phenotype;
                assert!((1.50..=1.96).contains(&body.height_m));
                assert!((22.0..=58.0).contains(&body.age), "age {}", body.age);
                assert!(body.sex.abs() >= 0.6);
                assert!((body.ancestry.iter().sum::<f32>() - 1.0).abs() < 1e-3);
                assert_eq!(
                    Some(person.wardrobe.trim_color),
                    role.department().map(Department::colour)
                );
                assert_eq!(person.wardrobe.torso, TorsoStyle::Jumpsuit, "{role:?}");
                assert_eq!(person.wardrobe.cloak, CloakStyle::None);
            }
        }
    }

    /// Every list of clips either table plays an activity in ends on a clip every person
    /// is cooked with, and the station defines every activity its people do.
    #[test]
    fn every_activity_falls_back_on_a_clip_everybody_has() {
        for table in [hamlet_activities(), station_activities()] {
            for (id, def) in &table.0 {
                for clips in [&def.clips, &def.speak_clips, &def.listen_clips] {
                    if let Some(last) = clips.last() {
                        assert!(
                            crate::people::STANDING.contains(&last.as_str()),
                            "`{id}` falls back on `{last}`"
                        );
                    }
                }
                assert!(!def.phrase.is_empty(), "`{id}` reads as nothing");
            }
        }
        assert_eq!(
            station_activities()
                .get(&"cook".into())
                .map(|def| def.phrase.as_str()),
            Some("cooking")
        );
    }
}
