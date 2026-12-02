//! Light indoors: the lamps, fires, candles and window light of the rooms near
//! the camera, and the camera's exposure opening up when it steps inside.
//!
//! The sun's shadow and the sky stop at a building's walls, so a room seen
//! through its window, or stood in, is lit by its own fixtures or by the
//! indoor bounce alone. Every spawned structure root that is not a far spawn
//! gets one light per [`Fixture`] of its rooms: a pendant at its bulb, a fire
//! in a hearth or a range, a candle's flame, a lamp in a room with no
//! pendant, and a cone of daylight at each window. How each kind shines is
//! the current look's [`LampLook`], in [`Lamps`]: whether it is a spot or a
//! point, its colour and power by day and by night, and its flicker.
//!
//! The lights are cheap to have and costly to draw. Each frame only the
//! nearest within [`RoomLights::reach`] are drawn, up to a cap per kind and
//! one in all. A light with no shadow lights through walls and floors, so
//! four rules keep a lamp in its room. A pendant's range ends a little past
//! its room's far corner and short of the floor under it. The fixtures of a
//! room the portals do not let the camera see are off, from inside a house
//! or from the street; inside one, so are the lamps of its other storeys but
//! the stair's. The pendants of the camera's room and then of the rooms it
//! sees, nearest first, cast shadows, as many as [`RoomLights::shadows`]
//! allows, and from outside the nearest seen rooms' pendants do. And every
//! light that casts no shadow stops short of every room the camera sees but
//! its own, the camera's room among them, so two rooms seen at once do not
//! light each other through the wall between them.
//!
//! What the camera sees changes as it turns, so the cut is eased and held.
//! A cut light's reach eases toward its cut with a time constant of
//! [`CUT_SECONDS`], and a room the camera stops seeing still cuts for
//! [`CUT_HOLD`]; a still being placed takes both at once. The lights of the
//! camera's own room are never cut: turning on the spot changes none of
//! them. The price is a leak: a candle by a partition lights a little of the
//! room seen through the door beside it.
//!
//! That rule has a price. A bulb hangs 1.2 to 1.8 m from the next room, so a
//! lamp cut short of a seen neighbour can leave its own room's far corner a
//! little darker than its pool would make it; a lamp that would reach less
//! than 0.5 m is turned off. A shadowed spot is soft under a temporal lens
//! when the look gives its lamps a radius ([`SoftLamps`]).
//!
//! A sunlit facade takes 3,200 to 14,000 lux and a room under its lamp a few
//! hundred, so one exposure for both leaves a room near black. While the
//! camera is inside a room the exposure eases down by the look's
//! [`LampLook::open_ev`], by day and by night, as an eye adapts on stepping
//! in, and back up on stepping out.
//!
//! In the station the look's [`LampLook::station_ev`] is the whole exposure,
//! and its [`LampLook::station_bounce`] the light off the walls. A section
//! whose power is off ([`StationPower`]) has its strips and panels dark and
//! its guides red, and while the camera stands in it ([`StationDark`]) the
//! eye opens further and the bounce turns the emergency light's red. One
//! strip of the works' corridor fails now and then
//! ([`station::FAULTY_STRIP`]), on the steps of `AshlarClock`, so a still
//! holds it. In the station a spot is cut short of a seen room only where
//! its cone meets it ([`cone_to_box`]), and one shadow goes first to the
//! nearest ceiling panel of another room ahead of the camera, so a room seen
//! through a hatch keeps the pool on its floor.
//!
//! The lights live here, not in `ashlar-bevy`: what a room's lamp looks like
//! and how many a frame can afford are a game's choices. Copy or replace the
//! module and [`fixtures`](crate::fixtures); the look writes [`Lamps`], and
//! nothing else in the slice depends on them.
use std::collections::{HashMap, HashSet};

use ashlar_bevy::{
    ashlar::{
        CookedInstance, Room,
        furnish::{LAMP_DROP, lamp_point},
    },
    environment::AshlarSoftShadow,
    portals::visible_rooms_with_shut,
    prelude::{
        AshlarBuilding, AshlarClock, AshlarShutPortals, AshlarSpaces, AshlarSpawnBeyond,
        BakedBuildingAsset,
    },
};
use bevy::{
    camera::Exposure,
    light::{
        VolumetricLight,
        cluster::{ClusterConfig, ClusterFarZMode, ClusterZConfig},
    },
    prelude::*,
};

use crate::{
    SliceCamera,
    colliders::Player,
    fixtures::{Fixture, fixtures, street_lights},
    place::Place,
    sky::{DayCycle, Weather, sun_elevation},
};

/// What lights a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixtureKind {
    /// A pendant lamp, lit at its bulb.
    Pendant,
    /// A room's light where it has no pendant, under the middle of its
    /// ceiling.
    Lamp,
    /// The fire in a hearth.
    Hearth,
    /// The fire in a kitchen range.
    Range,
    /// A candle's flame.
    Candle,
    /// Daylight through a window.
    Window,
    /// A lamp post's lantern or a brazier in the open, lit by night.
    Street,
    /// A station's light strip in a ceiling chamfer, tipped towards the
    /// room's middle.
    Strip,
    /// A station's ceiling panel, pointing down.
    Panel,
    /// The glow of a screen or a console, out of its face.
    Glow,
    /// A station's floor guide and emergency light: dark on the day shift.
    Guide,
    /// A grow light over a hydroponics rack, a `light-glow-hydro-` part: a
    /// magenta-white spot onto the rack's tiers. It counts as a glow.
    Grow,
    /// A grow lamp high in a garden's dome, a `light-canopy-` part: a broad
    /// spot of near daylight down onto the garden from overhead, the light
    /// a garden grows by. It counts as a lamp.
    Canopy,
}

/// How one kind of fixture shines in a look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixtureLook {
    /// Whether this kind is lit at all.
    pub on: bool,
    /// Linear RGB by day and by night, brightest channel 1.
    pub colour: [[f32; 3]; 2],
    /// Lumens by day and by night. A candle that burns only at night has 0
    /// by day, a window 0 at night.
    pub lumens: [f32; 2],
    /// Spot cone `(outer, inner)` in radians; `None` is a point light.
    pub cone: Option<(f32, f32)>,
    /// Relative flicker amplitude, 0 for none.
    pub flicker: f32,
}

/// Linear RGB of a black body, normalised to its brightest channel.
mod kelvin {
    pub const K1800: [f32; 3] = [1.0, 0.209, 0.0];
    pub const K1900: [f32; 3] = [1.0, 0.227, 0.0];
    pub const K2200: [f32; 3] = [1.0, 0.292, 0.025];
    pub const K2500: [f32; 3] = [1.0, 0.356, 0.065];
    pub const K5500: [f32; 3] = [1.0, 0.839, 0.745];
    pub const K7500: [f32; 3] = [0.831, 0.855, 1.0];
}

/// A kind of fixture that is not lit.
const OFF: FixtureLook = FixtureLook {
    on: false,
    colour: [[1.0; 3]; 2],
    lumens: [0.0; 2],
    cone: None,
    flicker: 0.0,
};

/// A fixture lit the same at every hour.
const fn steady(colour: [f32; 3], lumens: [f32; 2], cone: Option<(f32, f32)>) -> FixtureLook {
    FixtureLook {
        on: true,
        colour: [colour, colour],
        lumens,
        cone,
        flicker: 0.0,
    }
}

/// A fire or a flame: a spot that flickers.
const fn fire(colour: [f32; 3], lumens: [f32; 2], cone: (f32, f32), flicker: f32) -> FixtureLook {
    FixtureLook {
        on: true,
        colour: [colour, colour],
        lumens,
        cone: Some(cone),
        flicker,
    }
}

/// How a look lights rooms and how far the camera's exposure opens in one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LampLook {
    /// A pendant, at its bulb.
    pub pendant: FixtureLook,
    /// A room's light where it has no pendant.
    pub lamp: FixtureLook,
    /// A hearth's fire.
    pub hearth: FixtureLook,
    /// A kitchen range's fire.
    pub range: FixtureLook,
    /// A candle.
    pub candle: FixtureLook,
    /// Daylight through a window.
    pub window: FixtureLook,
    /// A lamp post's lantern or a brazier in the open, by night.
    pub street: FixtureLook,
    /// What a full storm leaves of the window light, and its colour then.
    pub window_storm: (f32, [f32; 3]),
    /// Stops the exposure opens indoors, by day and by night.
    pub open_ev: [f32; 2],
    /// A station's light strip, by the day shift and the night shift.
    pub strip: FixtureLook,
    /// A station's ceiling panel.
    pub panel: FixtureLook,
    /// A screen's or a console's glow.
    pub glow: FixtureLook,
    /// A station's floor guide.
    pub guide: FixtureLook,
    /// A hydroponics grow light.
    pub grow: FixtureLook,
    /// A garden's grow lamp under its dome.
    pub canopy: FixtureLook,
    /// A window in the station: the planet's light, the same at every hour.
    pub planetshine: FixtureLook,
    /// A station's warm lamp, a `light-lamp-` part: the one warm light in a
    /// cabin, a reading lamp over a bunk.
    pub accent: FixtureLook,
    /// Stops the exposure opens in the station, on the day shift and the
    /// night shift. The station is indoors throughout, so this is all the
    /// look's exposure there.
    pub station_ev: [f32; 2],
    /// The bounce a station room keeps on the day shift and the night shift,
    /// cd/m², in the strips' colour of that shift. Low, so a room has the
    /// pools of its fixtures and dark between them, and lower by night.
    pub station_bounce: [f32; 2],
    /// Further stops the exposure opens while the camera's section has no
    /// power ([`StationDark`]): the eye adapts to the emergency light.
    pub station_dark_ev: f32,
    /// The bounce a station room keeps with its section's power off, cd/m²,
    /// in the emergency light's red.
    pub station_dark_bounce: f32,
}

impl LampLook {
    /// The lamps before the look pass, with the leaks and the shadowed disc
    /// over the pendant fixed: a white point light at each pendant's bulb,
    /// no fires or candles, and a neutral cone of daylight at each window.
    pub const PLAIN: Self = Self {
        pendant: FixtureLook {
            on: true,
            colour: [[1.0, 0.84, 0.66], [1.0, 0.70, 0.42]],
            lumens: [25_000.0, 100_000.0],
            cone: None,
            flicker: 0.0,
        },
        lamp: FixtureLook {
            on: true,
            colour: [[1.0, 0.84, 0.66], [1.0, 0.70, 0.42]],
            lumens: [25_000.0, 100_000.0],
            cone: None,
            flicker: 0.0,
        },
        hearth: OFF,
        range: OFF,
        candle: OFF,
        window: steady(kelvin::K5500, [30_000.0, 0.0], Some((1.05, 0.35))),
        street: steady(kelvin::K2200, [0.0, 9_000.0], None),
        window_storm: (0.45, [0.85, 0.87, 0.95]),
        open_ev: [1.5, 0.5],
        strip: station::STRIP,
        panel: station::PANEL,
        glow: station::GLOW,
        guide: station::GUIDE,
        grow: station::GROW,
        canopy: station::CANOPY,
        planetshine: station::PLANETSHINE,
        accent: station::ACCENT,
        // Plain has no haze to lift its shadows and its tonemapper crushes
        // what is under a hundredth of white to black, so it opens the
        // furthest and keeps the most bounce: everything in it must read.
        station_ev: [3.2, 4.4],
        station_bounce: [16.0, 5.0],
        station_dark_ev: 2.2,
        station_dark_bounce: 8.0,
    };

    /// Pools of warm lamplight: a 2500 K pendant pointing down, fires that
    /// flicker, candles at night, and cool daylight by the windows.
    pub const SOFT: Self = Self {
        pendant: steady(kelvin::K2500, [20_000.0, 80_000.0], Some((1.45, 1.10))),
        lamp: steady(kelvin::K2500, [12_000.0, 45_000.0], None),
        hearth: fire(kelvin::K1900, [14_000.0, 14_000.0], (1.45, 0.70), 0.12),
        range: fire(kelvin::K1900, [7_000.0, 7_000.0], (1.40, 0.70), 0.10),
        candle: fire(kelvin::K1900, [0.0, 2_500.0], (1.45, 0.90), 0.06),
        window: steady(kelvin::K7500, [40_000.0, 0.0], Some((1.05, 0.35))),
        street: fire(kelvin::K1900, [0.0, 9_000.0], (1.45, 0.90), 0.04),
        window_storm: (0.45, [0.85, 0.87, 0.95]),
        open_ev: [2.0, 1.0],
        strip: station::STRIP,
        panel: station::PANEL,
        glow: station::GLOW,
        guide: station::GUIDE,
        grow: station::GROW,
        canopy: station::CANOPY,
        planetshine: station::PLANETSHINE,
        accent: station::ACCENT,
        // The bounce lifts the ceiling between the strips, which they do
        // not light, out of the haze: at 7 it was a murk.
        station_ev: [2.0, 2.6],
        station_bounce: [13.0, 3.6],
        station_dark_ev: 1.6,
        station_dark_bounce: 4.5,
    };

    /// Soft pushed further: dimmer, redder lamps in narrower cones, and
    /// brighter fires.
    pub const HEAVY: Self = Self {
        pendant: steady(kelvin::K2200, [16_000.0, 64_000.0], Some((1.40, 1.00))),
        lamp: steady(kelvin::K2200, [10_000.0, 36_000.0], None),
        hearth: fire(kelvin::K1800, [16_000.0, 16_000.0], (1.45, 0.70), 0.16),
        range: fire(kelvin::K1900, [8_000.0, 8_000.0], (1.40, 0.70), 0.10),
        candle: fire(kelvin::K1900, [0.0, 2_700.0], (1.45, 0.90), 0.06),
        window: steady(kelvin::K7500, [34_000.0, 0.0], Some((1.05, 0.35))),
        street: fire(kelvin::K1800, [0.0, 8_000.0], (1.45, 0.90), 0.05),
        window_storm: (0.45, [0.85, 0.87, 0.95]),
        open_ev: [1.8, 0.8],
        strip: station::STRIP,
        panel: station::PANEL,
        glow: station::GLOW,
        guide: station::GUIDE,
        grow: station::GROW,
        canopy: station::CANOPY,
        planetshine: station::PLANETSHINE,
        accent: station::ACCENT,
        // A stop under soft, with less bounce: darker, and the pools of the
        // strips stand out further.
        // By night the eye opens further than soft's does: at 1.9 stops and
        // a bounce of 1.4 a cabin's walls past the lamp's pool were black.
        station_ev: [1.3, 2.5],
        station_bounce: [8.0, 3.0],
        station_dark_ev: 1.4,
        station_dark_bounce: 3.0,
    };

    /// How `kind` shines.
    #[must_use]
    pub fn of(&self, kind: FixtureKind) -> &FixtureLook {
        match kind {
            FixtureKind::Pendant => &self.pendant,
            FixtureKind::Lamp => &self.lamp,
            FixtureKind::Hearth => &self.hearth,
            FixtureKind::Range => &self.range,
            FixtureKind::Candle => &self.candle,
            FixtureKind::Window => &self.window,
            FixtureKind::Street => &self.street,
            FixtureKind::Strip => &self.strip,
            FixtureKind::Panel => &self.panel,
            FixtureKind::Glow => &self.glow,
            FixtureKind::Guide => &self.guide,
            FixtureKind::Grow => &self.grow,
            FixtureKind::Canopy => &self.canopy,
        }
    }

    /// How `kind` shines in `place`: a window in the station is
    /// [`LampLook::planetshine`], a lamp there is its warm
    /// [`LampLook::accent`], and everything else as [`LampLook::of`].
    #[must_use]
    pub fn of_in(&self, kind: FixtureKind, place: Place) -> &FixtureLook {
        match (place, kind) {
            (Place::Station, FixtureKind::Window) => &self.planetshine,
            (Place::Station, FixtureKind::Lamp) => &self.accent,
            _ => self.of(kind),
        }
    }
}

/// How the station's fixtures shine before a look tunes them.
///
/// The strips are cool white on the day shift and fall to an eighth, amber,
/// on the night shift; the ceiling panels of the rooms fall further, since
/// their crew sleep; the guides are dark by day and amber by night; a
/// viewport lets in the planet's blue at every hour, and a cabin's reading
/// lamp is its one warm light. The settlement's looks carry these unchanged:
/// nothing there is a strip.
pub mod station {
    use super::FixtureLook;

    /// A strip: a spot 1.2 rad wide, 0.5 rad at full. Bluer than the 4,500 K
    /// the lens is, so it still reads cool under `soft`'s warm grade.
    pub const STRIP: FixtureLook = FixtureLook {
        on: true,
        colour: [[0.74, 0.86, 1.0], [1.0, 0.55, 0.22]],
        lumens: [16_000.0, 2_000.0],
        cone: Some((1.2, 0.5)),
        flicker: 0.0,
    };
    /// A ceiling panel, pointing down: a pool under it, not the whole room.
    /// At 1.0 rad the cone washed a room evenly and left no pool; the
    /// narrower cone gives up the light it threw on the walls, so it burns
    /// a fifth brighter than a strip. By night it keeps about a strip's
    /// light: at 900 lm a mess with nobody in it was black.
    pub const PANEL: FixtureLook = FixtureLook {
        on: true,
        colour: [[0.80, 0.89, 1.0], [1.0, 0.55, 0.22]],
        lumens: [19_000.0, 1_800.0],
        cone: Some((0.8, 0.4)),
        flicker: 0.0,
    };
    /// A cabin's reading lamp, about 2,700 K, in a tight cone, the same on
    /// both shifts: someone reads by it at any hour.
    pub const ACCENT: FixtureLook = FixtureLook {
        on: true,
        colour: [[1.0, 0.64, 0.33], [1.0, 0.58, 0.28]],
        lumens: [2_400.0, 1_600.0],
        cone: Some((0.85, 0.35)),
        flicker: 0.0,
    };
    /// How far a lamp reaches, metres.
    pub const ACCENT_RANGE: f32 = 3.0;
    /// A screen's cyan glow, a point light reaching 1.5 m.
    pub const GLOW: FixtureLook = FixtureLook {
        on: true,
        colour: [[0.35, 0.85, 1.0], [0.35, 0.85, 1.0]],
        lumens: [600.0, 600.0],
        cone: None,
        flicker: 0.0,
    };
    /// A floor guide: amber by night.
    pub const GUIDE: FixtureLook = FixtureLook {
        on: true,
        colour: [[1.0, 0.55, 0.12], [1.0, 0.55, 0.12]],
        lumens: [0.0, 400.0],
        cone: None,
        flicker: 0.0,
    };
    /// The planet's light through a viewport.
    pub const PLANETSHINE: FixtureLook = FixtureLook {
        on: true,
        colour: [[0.70, 0.82, 1.0], [0.70, 0.82, 1.0]],
        lumens: [4_000.0, 4_000.0],
        cone: Some((1.05, 0.35)),
        flicker: 0.0,
    };
    /// A grow light: a full-spectrum pink-white, the red and blue a plant
    /// takes with green enough that its leaves read green, in a cone onto its
    /// rack's tiers. At a green of 0.55 and 26,000 lm the leaves were dark
    /// domes. The plants keep their own day, so it is the same on both
    /// shifts.
    pub const GROW: FixtureLook = FixtureLook {
        on: true,
        colour: [[1.0, 0.84, 0.92], [1.0, 0.84, 0.92]],
        lumens: [34_000.0, 34_000.0],
        cone: Some((1.1, 0.55)),
        flicker: 0.0,
    };
    /// How far a grow light reaches, metres: from under the service ceiling
    /// to the deck in front of its rack.
    pub const GROW_RANGE: f32 = 4.5;
    /// A garden's grow lamp, high under its dome: near daylight in a broad
    /// cone by day, and by night a seventh of it, blue, as a garden's night
    /// is kept for what grows in it; enough that the dome glows from outside
    /// on the night shift.
    pub const CANOPY: FixtureLook = FixtureLook {
        on: true,
        colour: [[1.0, 0.94, 0.84], [0.62, 0.74, 1.0]],
        lumens: [450_000.0, 60_000.0],
        cone: Some((0.85, 0.45)),
        flicker: 0.0,
    };
    /// How far a garden's grow lamp reaches, metres: from under a dome's
    /// ribs down past the garden's floor.
    pub const CANOPY_RANGE: f32 = 16.0;
    /// The grow lamps the arboretum hangs, which the desktop's budget lights
    /// every one of: the content step's `station::arboretum::lamps`.
    pub const CANOPIES: usize = 11;
    /// A guide with its section's power off: red, at every hour.
    pub const EMERGENCY: ([f32; 3], f32) = ([1.0, 0.08, 0.04], 800.0);
    /// How far a glow reaches, metres.
    pub const GLOW_RANGE: f32 = 1.5;

    /// The station's one failing strip, a lived-in fault: the structure it
    /// stands in and its id. It is the fourth strip of the works' corridor,
    /// the second corridor on the walk.
    pub const FAULTY_STRIP: (&str, &str) = ("station-works", "light-strip-corridor-4");
    /// The share of the failing strip's light left in a drop-out.
    pub const FAULT_DIM: f32 = 0.08;
    /// How many steps of the clock a drop-out lasts: three sixtieths of a
    /// second, a stutter and not a blink.
    pub const FAULT_BURST: u64 = 3;
    /// The share of bursts the failing strip drops out in.
    pub const FAULT_SHARE: f64 = 0.02;
    /// What the failing strip's bursts are counted from: chosen so the
    /// step every still holds the clock at, `capture::SETTLE_STEPS`, is lit.
    pub const FAULT_SALT: u64 = 3;

    /// What the failing strip gives at `step` of `AshlarClock`, a factor on
    /// its light: [`FAULT_DIM`] in one burst of [`FAULT_BURST`] steps in
    /// fifty, chosen by a hash of the burst, and 1 otherwise. It follows the
    /// clock and nothing else, so a held clock holds it, as a still, a
    /// flicker check and a ghost hold theirs.
    #[must_use]
    pub fn fault(step: u64) -> f32 {
        let mut x = (step / FAULT_BURST)
            .wrapping_add(FAULT_SALT)
            .wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
        #[expect(clippy::cast_precision_loss, reason = "a hash to a share")]
        let share = (x >> 11) as f64 / (1_u64 << 53) as f64;
        if share < FAULT_SHARE { FAULT_DIM } else { 1.0 }
    }
    /// How far a guide reaches, metres.
    pub const GUIDE_RANGE: f32 = 2.0;
}

/// Which of the station's sections have power: the works and the hab. The
/// play layer's breaker writes it; with a section's power off its strips and
/// panels are dark and every guide in it burns red at
/// [`station::EMERGENCY`].
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StationPower {
    /// The works: the corridor, hydroponics and engineering.
    pub works: bool,
    /// The hab: the corridor, the cabins, the head, the stores, the mess and
    /// the galley.
    pub hab: bool,
}

impl Default for StationPower {
    fn default() -> Self {
        Self {
            works: true,
            hab: true,
        }
    }
}

impl StationPower {
    /// Whether the section a structure is cooked from has power, by the
    /// structure's file: a file of `station-works` or `station-hab` asks
    /// those, and any other has power.
    #[must_use]
    pub fn powers(&self, file: &str) -> bool {
        if file.contains("station-works") {
            self.works
        } else if file.contains("station-hab") {
            self.hab
        } else {
            true
        }
    }
}

/// The look's lamps. The look writes it and the lights read it; it starts
/// [`LampLook::SOFT`].
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct Lamps(pub LampLook);

impl Default for Lamps {
    fn default() -> Self {
        Self(LampLook::SOFT)
    }
}

/// How many room lights a frame draws, of each kind and in all, how far
/// away, and how many shadows they may cast.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct RoomLights {
    /// The most lights drawn at once.
    pub max: usize,
    /// The most pendants and lamps.
    pub lamps: usize,
    /// The most hearth and range fires.
    pub fires: usize,
    /// The most candles.
    pub candles: usize,
    /// The most windows.
    pub windows: usize,
    /// The most lamp posts and braziers in the open, nearest the camera.
    pub streets: usize,
    /// The most screen and console glows.
    pub glows: usize,
    /// The most floor guides and emergency lights.
    pub guides: usize,
    /// The most grow lamps under a garden's dome. They are a kind of their
    /// own and take no strip's or panel's slot; which of a dome's are lit
    /// when it has more is [`spread`]'s choice and not the nearest's.
    pub canopies: usize,
    /// The most lamps and canopies together. Each canopy lit leaves one
    /// fewer for the lamps, so a tier with few lights keeps to its count
    /// with a garden in view.
    pub lamp_pool: usize,
    /// Metres from the camera to a room's box past which its lights are off.
    /// The far pane's glow starts here, so a window lit by a real light hands
    /// over to a glowing one.
    pub reach: f32,
    /// Shadow units: a spot's shadow costs one, a point light's cube three.
    pub shadows: u32,
}

impl Default for RoomLights {
    /// 28 lights to 40 m (12 lamps, 3 fires, 3 candles and 10 windows) and
    /// three spot shadows, natively and in a browser; and beside them, by
    /// night, the 6 street lights nearest the camera.
    fn default() -> Self {
        Self {
            max: 28,
            lamps: 12,
            fires: 3,
            candles: 3,
            windows: 10,
            streets: 6,
            glows: 6,
            guides: 4,
            canopies: 12,
            lamp_pool: 24,
            reach: 40.0,
            shadows: 3,
        }
    }
}

impl RoomLights {
    /// The station's budget: 28 lights, 12 strips and panels, 6 glows, 4
    /// guides and 4 viewports' planetshine, and two spare, with three spot
    /// shadows. On the handheld tier 8 with no shadows: 5 strips and panels
    /// and one of each other kind.
    ///
    /// The arboretum's grow lamps are counted apart ([`Self::canopies`]):
    /// every one of its [`station::CANOPIES`] on the desktop, beside the 12
    /// strips and panels and inside the same 28, so the most lights a frame
    /// draws is what it was; in the garden those eleven were lit already.
    /// What it costs is where the garden and several rooms are seen at once:
    /// up to eleven spots without shadows more than the twelve lamps, where
    /// the cap used to turn the lobby's and the mess's strips off instead.
    /// The handheld tier lights two of them, chosen to cover the garden
    /// ([`spread`]) and made up toward the light of all
    /// ([`CANOPY_MAKE_UP`]), out of its five lamps and not beside them.
    #[must_use]
    pub fn station(handheld: bool) -> Self {
        if handheld {
            Self {
                max: 8,
                lamps: 5,
                canopies: 2,
                lamp_pool: 5,
                glows: 1,
                guides: 1,
                windows: 1,
                fires: 0,
                candles: 0,
                streets: 0,
                shadows: 0,
                ..Self::default()
            }
        } else {
            Self {
                max: 28,
                lamps: 12,
                canopies: station::CANOPIES,
                lamp_pool: 12 + station::CANOPIES,
                glows: 6,
                guides: 4,
                windows: 4,
                fires: 0,
                candles: 0,
                streets: 0,
                ..Self::default()
            }
        }
    }

    /// The cap on `kind`.
    #[must_use]
    pub fn cap(&self, kind: FixtureKind) -> usize {
        match kind {
            FixtureKind::Pendant | FixtureKind::Lamp | FixtureKind::Strip | FixtureKind::Panel => {
                self.lamps
            }
            FixtureKind::Canopy => self.canopies,
            FixtureKind::Hearth | FixtureKind::Range => self.fires,
            FixtureKind::Candle => self.candles,
            FixtureKind::Window => self.windows,
            FixtureKind::Street => self.streets,
            FixtureKind::Glow | FixtureKind::Grow => self.glows,
            FixtureKind::Guide => self.guides,
        }
    }
}

/// The share of a cap `kind` draws from: pendants, lamps, strips and panels
/// one, fires one, a garden's canopy lamps one of their own.
fn cap_group(kind: FixtureKind) -> usize {
    match kind {
        FixtureKind::Pendant | FixtureKind::Lamp | FixtureKind::Strip | FixtureKind::Panel => 0,
        FixtureKind::Canopy => 7,
        FixtureKind::Hearth | FixtureKind::Range => 1,
        FixtureKind::Candle => 2,
        FixtureKind::Window => 3,
        FixtureKind::Street => 4,
        FixtureKind::Glow | FixtureKind::Grow => 5,
        FixtureKind::Guide => 6,
    }
}

/// The most a lit canopy lamp is turned up to make up for those of its
/// garden a budget leaves off: two of eleven at three times their light give
/// a little over half of the eleven's.
pub const CANOPY_MAKE_UP: f32 = 3.0;

/// What each lit canopy lamp is multiplied by when `lit` of `wanted` are on:
/// the light of the ones left off, shared among the ones lit, up to
/// [`CANOPY_MAKE_UP`].
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "a handful of lamps")]
pub fn canopy_make_up(wanted: usize, lit: usize) -> f32 {
    if lit == 0 || wanted <= lit {
        1.0
    } else {
        (wanted as f32 / lit as f32).min(CANOPY_MAKE_UP)
    }
}

/// Which `most` of `lamps`, each where it hangs and the way it points, a
/// budget lights when it cannot light them all: indices into `lamps`.
///
/// The nearest few would light one side of a garden and leave the rest
/// dark, and would change as the camera walks. So the choice is the lamps'
/// own and the same from anywhere: first the one that points most nearly
/// straight down, which covers the most floor, and then, one at a time, the
/// one farthest from every lamp chosen. Equals go to the lower `x`, then
/// `z`, then `y`.
#[must_use]
pub fn spread(lamps: &[(Vec3, Vec3)], most: usize) -> Vec<usize> {
    let by_place = |a: usize, b: usize| {
        let (a, b) = (lamps[a].0, lamps[b].0);
        a.x.total_cmp(&b.x)
            .then(a.z.total_cmp(&b.z))
            .then(a.y.total_cmp(&b.y))
    };
    // In thousandths, so two lamps hung plumb are equals whatever their
    // poses' last bits say.
    let down = |index: usize| (lamps[index].1.normalize_or_zero().y * 1000.0).round();
    let mut left: Vec<usize> = (0..lamps.len()).collect();
    left.sort_by(|&a, &b| by_place(a, b));
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < most && !left.is_empty() {
        // `left` is in place order and `min_by`/`max_by` keep the first and
        // the last of equals, so each is asked the way that keeps the first.
        let next = if chosen.is_empty() {
            left.iter()
                .copied()
                .min_by(|&a, &b| down(a).total_cmp(&down(b)))
        } else {
            let clear = |index: usize| {
                chosen
                    .iter()
                    .map(|&lit| lamps[lit].0.distance(lamps[index].0))
                    .fold(f32::INFINITY, f32::min)
            };
            left.iter()
                .rev()
                .copied()
                .max_by(|&a, &b| clear(a).total_cmp(&clear(b)))
        };
        let Some(next) = next else {
            break;
        };
        left.retain(|&index| index != next);
        chosen.push(next);
    }
    chosen
}

/// The radius a shadowed spot's penumbra has, metres, or `None` for a hard
/// shadow. The look writes it: only under a temporal lens, whose resolve
/// averages the soft shadow's taps.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct SoftLamps(pub Option<f32>);

/// Bevy's default exposure, which the slice draws outdoors with.
pub const OUTDOOR_EV: f32 = Exposure::EV100_BLENDER;
/// The exposure's time constants, seconds: stepping out into the light, and
/// stepping into a room. An eye closes fast and opens slowly.
pub const ADAPT_SECONDS: [f32; 2] = [0.35, 0.9];
/// How far inside a room the camera must be to count as in it, and how far
/// out to count as out again, so standing in a doorway does not flicker.
pub const HYSTERESIS: f32 = 0.1;
/// How far outside its nearest room the station's camera is still indoors,
/// metres: past the 0.6 m collar between two sections' rooms, and short of
/// the hull's outer face, which stands 0.6 m out from a room and more.
pub const STATION_INDOORS: f32 = 0.5;
/// The exposure outside the station, two stops under a street's: the sun
/// is 1,500 lux ([`crate::space::SUN_LUX`]), not a street's, and the hull in
/// it sits near the top of the range, where the shade under the
/// floodlights and the lit viewports are not lost.
pub const STATION_OUTDOOR_EV: f32 = OUTDOOR_EV - 2.0;
/// How near a pendant's light its shadow starts, metres: past the far rim of
/// its own shade, 0.25 m from the bulb, so the shade casts nothing.
pub const PENDANT_NEAR_Z: f32 = 0.30;

/// One fixture's light, a child of its structure's root.
#[derive(Component, Clone, Debug)]
pub struct RoomLight {
    /// The root it hangs under.
    pub root: Entity,
    /// The room it lights, in the root's frame.
    pub room: Room,
    /// What it is and where, in the root's frame.
    pub fixture: Fixture,
    /// Its flicker's phase, seconds, so two fires do not flicker as one.
    pub phase: f32,
    /// The cooked file of its root, empty for a root with none; the station's
    /// power is per file ([`StationPower::powers`]).
    pub structure: String,
}

/// On a building root: its furniture's placements, where they do not come
/// from a cooked [`AshlarBuilding`]. The lights are hung from these instead.
#[derive(Component, Clone, Debug, Default)]
pub struct RoomFurniture(pub Vec<CookedInstance>);

/// On a building root whose lights are hung.
#[derive(Component, Clone, Copy, Debug)]
pub struct LightsHung;

/// Whether the camera stands in a station section with its power off, as
/// [`adapt_exposure`] found it: the eye opens further, and the look's bounce
/// is the emergency light's.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StationDark(pub bool);

/// Whether the camera is inside a room now, with hysteresis.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Indoors(pub bool);

/// Which rooms near the camera it can see, as [`rank_lights`] worked it out
/// this frame. The air reads it, so a fire in a room the portals hide is
/// hidden by the same rule as its light.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct RoomSight {
    /// The root and the room the camera stands in, and that room's floor
    /// height in its building's frame.
    pub within: Option<(Entity, String, f64)>,
    /// The rooms each root within [`RoomLights::reach`] shows through its
    /// open portals.
    pub seen: HashMap<Entity, HashSet<String>>,
}

impl RoomSight {
    /// Whether what stands in `room` under the root `owner` is out of sight: its room
    /// is one the portals hide, or it is on another storey of the house the
    /// camera is in and not on the stair, whose well the camera looks up and
    /// down.
    #[must_use]
    pub fn hides(&self, owner: Entity, room: &Room) -> bool {
        let unseen = self
            .seen
            .get(&owner)
            .is_some_and(|seen| !seen.contains(&room.id));
        unseen
            || self.within.as_ref().is_some_and(|(here, _, floor)| {
                *here == owner
                    && (room.pose.translation.y - floor).abs() > 1.0
                    && !room.id.contains("stair")
            })
    }
}

/// Registers the room lights, the look's [`Lamps`], and the indoor exposure.
pub fn plugin(app: &mut App) {
    app.init_resource::<RoomLights>()
        .init_resource::<Lamps>()
        .init_resource::<Indoors>()
        .init_resource::<StationDark>()
        .init_resource::<RoomSight>()
        .init_resource::<SoftLamps>()
        .add_systems(
            PostUpdate,
            (hang_lights, (rank_lights, adapt_exposure))
                .chain()
                .after(TransformSystems::Propagate),
        )
        .add_systems(
            PostUpdate,
            (hang_street_lights, light_streets)
                .chain()
                .after(TransformSystems::Propagate),
        )
        .add_systems(Update, station_clusters);
}

/// How deep the station camera's light clusters go, metres: past
/// [`RoomLights::reach`], so every light drawn is in them.
pub const STATION_CLUSTER_FAR: f32 = 48.0;
/// How deep they go while the camera is outside the hull, metres: past the
/// far end of the station from any outside shot.
pub const STATION_OUTDOOR_CLUSTER_FAR: f32 = 300.0;

/// The station camera's light clusters, to a fixed depth.
///
/// Bevy sizes the clusters by default to the farthest reach of the lights
/// drawn, but never under the first slice's 5 m. In a small room with one
/// light drawn, as the docking collar is, that reach can come to 5 m or
/// less; the slices then have no depth between them, no fragment finds
/// its cluster and the light lights nothing. A fixed far plane keeps them
/// apart. The settlement keeps Bevy's default.
pub fn station_clusters(
    mut commands: Commands,
    place: Option<Res<Place>>,
    indoors: Res<Indoors>,
    cameras: Query<(Entity, Option<&ClusterConfig>), With<SliceCamera>>,
) {
    if place.is_none_or(|place| *place != Place::Station) {
        return;
    }
    // Outside the hull the floodlights are drawn, and a view of the whole
    // station stands well past the rooms' depth.
    let far = if indoors.0 {
        STATION_CLUSTER_FAR
    } else {
        STATION_OUTDOOR_CLUSTER_FAR
    };
    for (camera, config) in &cameras {
        let fixed = matches!(
            config,
            Some(ClusterConfig::FixedZ {
                z_config: ClusterZConfig {
                    far_z_mode: ClusterFarZMode::Constant(depth),
                    ..
                },
                ..
            }) if (*depth - far).abs() < 1e-3
        );
        if !fixed {
            commands.entity(camera).insert(ClusterConfig::FixedZ {
                total: 4096,
                z_slices: 24,
                z_config: ClusterZConfig {
                    far_z_mode: ClusterFarZMode::Constant(far),
                    ..ClusterZConfig::default()
                },
                dynamic_resizing: true,
            });
        }
    }
}

/// A lamp post's or a brazier's light in the open, a child of its
/// structure's root.
#[derive(Component, Clone, Copy, Debug)]
pub struct StreetLight {
    /// What it is and where, in the root's frame.
    pub fixture: Fixture,
    /// Its flicker's phase, seconds.
    pub phase: f32,
}

/// On a structure root whose street lights are hung.
#[derive(Component, Clone, Copy, Debug)]
pub struct StreetLightsHung;

/// A street light within this many metres of a lamp somebody sees to is that lamp.
pub const TENDED_WITHIN: f32 = 1.5;

/// How far from the camera a street light may be drawn, metres.
pub const STREET_REACH: f32 = 70.0;

/// Hang a point light, unlit, at each of a spawned root's
/// [`street_lights`], once its cooked file has loaded.
#[allow(clippy::type_complexity, reason = "a Bevy query names what it reads")]
pub fn hang_street_lights(
    mut commands: Commands,
    buildings: Option<Res<Assets<BakedBuildingAsset>>>,
    roots: Query<
        (Entity, &AshlarBuilding),
        (Without<StreetLightsHung>, Without<AshlarSpawnBeyond>),
    >,
) {
    let Some(buildings) = buildings else {
        return;
    };
    for (root, building) in &roots {
        let Some(asset) = buildings.get(&building.building) else {
            continue;
        };
        for fixture in street_lights(&asset.cooked().instances, &asset.cooked().things) {
            commands.spawn((
                Name::new("Street light"),
                StreetLight {
                    fixture,
                    phase: phase(fixture.at),
                },
                point_light(&fixture),
                Transform::from_translation(fixture.at),
                Visibility::Hidden,
                ChildOf(root),
            ));
        }
        commands.entity(root).insert(StreetLightsHung);
    }
}

/// Light by night the [`RoomLights::streets`] street lights nearest the
/// camera within [`STREET_REACH`], each as the look's
/// [`LampLook::street`] says, and leave the rest off. By day they are all
/// off.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn light_streets(
    budget: Res<RoomLights>,
    lamps: Res<Lamps>,
    time: Res<Time>,
    day: Option<Res<DayCycle>>,
    tended: Option<Res<crate::people::LampsTended>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    mut lights: Query<(
        &StreetLight,
        &GlobalTransform,
        &mut PointLight,
        &mut Visibility,
    )>,
) {
    let shine = lamps.0.street;
    let by_the_hour = night(day.map_or(12.0, |day| day.hour));
    // A lamp somebody sees to is as dark as night when they have lit it and off when
    // they have put it out, whatever the hour. Any other is lit by the hour.
    let darks: Vec<f32> = lights
        .iter()
        .map(|(_, at, _, _)| {
            let at = at.translation().xz();
            tended
                .as_ref()
                .and_then(|tended| {
                    tended
                        .0
                        .iter()
                        .find(|(post, _)| post.distance(at) < TENDED_WITHIN)
                })
                .map_or(by_the_hour, |(_, lit)| if *lit { 1.0 } else { 0.0 })
        })
        .collect();
    let lumens_at = |dark: f32| shine.lumens[0] + (shine.lumens[1] - shine.lumens[0]) * dark;
    let eye = cameras.iter().next().map(GlobalTransform::translation);
    let mut ranked: Vec<(f32, usize)> = lights
        .iter()
        .enumerate()
        .filter(|(k, _)| shine.on && lumens_at(darks[*k]) >= 1.0)
        .map(|(k, (_, at, _, _))| {
            (
                eye.map_or(f32::INFINITY, |eye| eye.distance(at.translation())),
                k,
            )
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lit: HashSet<usize> = ranked
        .iter()
        .filter(|(distance, _)| *distance <= STREET_REACH)
        .take(budget.streets)
        .map(|(_, k)| *k)
        .collect();
    let t = time.elapsed_secs();
    for (k, (light, _, mut point, mut visibility)) in lights.iter_mut().enumerate() {
        let on = lit.contains(&k);
        let dark = darks[k];
        let lumens = lumens_at(dark);
        let want = if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(want);
        if on {
            let colour = std::array::from_fn::<f32, 3, _>(|c| {
                shine.colour[0][c] + (shine.colour[1][c] - shine.colour[0][c]) * dark
            });
            point.color = Color::linear_rgb(colour[0], colour[1], colour[2]);
            point.intensity = lumens * flicker(shine.flicker, t + light.phase);
        }
    }
}

/// How far under a room's lamp point its lamp hangs where it has no pendant,
/// metres: as far under it as a pendant's shade reaches, so it lights the
/// ceiling and the walls alike.
pub const UNDER_SHADE: f64 = 0.55;

/// Where a room's lamp hangs where it has no pendant, in its building's
/// frame: under [`lamp_point`] by [`UNDER_SHADE`].
#[must_use]
pub fn light_point(room: &Room) -> Vec3 {
    (lamp_point(room) - ashlar_bevy::ashlar::glam::DVec3::Y * UNDER_SHADE).as_vec3()
}

/// How far a room's lamp reaches before [`LAMP_REACH`](crate::fixtures::LAMP_REACH):
/// 1.4 times the way from where it hangs to the room's far corner, and 0.5 m
/// more, kept between 4 and 8 m.
///
/// Bevy fades a light out toward its range, by `(1 - (d / range)^4)^2`, so
/// a range that only just reaches the corners leaves the far walls at a third
/// of the light they should have. At 1.4 times they keep about four fifths.
#[must_use]
pub fn range(room: &Room) -> f32 {
    let [x, y, z] = room.size;
    let half_diagonal = (x * x + z * z).sqrt() * 0.5;
    let drop = y - LAMP_DROP + UNDER_SHADE;
    #[expect(clippy::cast_possible_truncation, reason = "metres")]
    let range = (1.4 * (half_diagonal * half_diagonal + drop * drop).sqrt() + 0.5) as f32;
    range.clamp(4.0, 8.0)
}

/// A spot's transform: at `at`, its `-Z` along `aim`.
fn aimed(at: Vec3, aim: Vec3) -> Transform {
    let up = if aim.y.abs() > 0.9 { Vec3::Z } else { Vec3::Y };
    Transform::from_translation(at).looking_to(aim, up)
}

/// A spot light for `fixture`, unlit until [`rank_lights`] sets it.
fn spot_light(fixture: &Fixture, cone: (f32, f32)) -> SpotLight {
    SpotLight {
        intensity: 0.0,
        range: fixture.range,
        radius: 0.05,
        shadow_maps_enabled: false,
        shadow_map_near_z: near_z(fixture.kind),
        outer_angle: cone.0,
        inner_angle: cone.1,
        ..default()
    }
}

/// A point light for `fixture`, unlit until [`rank_lights`] sets it.
fn point_light(fixture: &Fixture) -> PointLight {
    PointLight {
        intensity: 0.0,
        range: fixture.range,
        radius: 0.05,
        shadow_maps_enabled: false,
        shadow_map_near_z: near_z(fixture.kind),
        ..default()
    }
}

/// Where a light's shadow starts: past the shade for a pendant.
fn near_z(kind: FixtureKind) -> f32 {
    if kind == FixtureKind::Pendant {
        PENDANT_NEAR_Z
    } else {
        PointLight::DEFAULT_SHADOW_MAP_NEAR_Z
    }
}

/// A flicker phase for a fixture at `at`, seconds, from its position.
fn phase(at: Vec3) -> f32 {
    let n = (at.x * 12.9898 + at.y * 78.233 + at.z * 37.719).sin() * 43_758.547;
    n.fract().abs() * 10.0
}

/// Hang the lights of every root that has spawned near: one per fixture of
/// its rooms, read from its cooked furniture (or its [`RoomFurniture`]) and
/// its spaces. A root whose spaces change (a reload) loses its old lights
/// first. A root whose cooked file has not loaded yet is tried again next
/// frame.
#[allow(clippy::type_complexity, reason = "a Bevy query names what it reads")]
pub fn hang_lights(
    mut commands: Commands,
    lamps: Res<Lamps>,
    buildings: Option<Res<Assets<BakedBuildingAsset>>>,
    roots: Query<
        (
            Entity,
            Ref<AshlarSpaces>,
            Option<&AshlarBuilding>,
            Option<&RoomFurniture>,
            Option<&Children>,
            Has<LightsHung>,
        ),
        Without<AshlarSpawnBeyond>,
    >,
    lights: Query<(), With<RoomLight>>,
    place: Option<Res<Place>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    for (root, spaces, building, furniture, children, hung) in &roots {
        if hung && !spaces.is_changed() {
            continue;
        }
        let instances: &[CookedInstance] = if let Some(furniture) = furniture {
            &furniture.0
        } else if let Some(building) = building {
            let Some(asset) = buildings
                .as_ref()
                .and_then(|assets| assets.get(&building.building))
            else {
                continue;
            };
            &asset.cooked().instances
        } else {
            &[]
        };
        for child in children.into_iter().flatten() {
            if lights.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        let structure = building
            .and_then(|building| building.building.path())
            .map_or_else(String::new, ToString::to_string);
        // A city block has a room and a lamp on every storey of every
        // tower, thousands a block, and the walker reaches its ground
        // floors only: the rest glow by their panes and need no light.
        let walked = (place == Place::Metropolis).then(|| crate::city::walked(&spaces));
        let spaces: &AshlarSpaces = walked.as_ref().unwrap_or(&spaces);
        for fixture in fixtures(instances, spaces) {
            let room = spaces.rooms[fixture.room].clone();
            let mut light = commands.spawn((
                Name::new(format!("{:?} {}", fixture.kind, room.id)),
                RoomLight {
                    root,
                    room,
                    fixture,
                    phase: phase(fixture.at),
                    structure: structure.clone(),
                },
                aimed(fixture.at, fixture.aim),
                Visibility::Hidden,
                ChildOf(root),
            ));
            match lamps.0.of_in(fixture.kind, place).cone {
                Some(cone) => light.insert(spot_light(&fixture, cone)),
                None => light.insert(point_light(&fixture)),
            };
        }
        commands.entity(root).insert(LightsHung);
    }
}

/// `point`, in the world, in `room`'s own frame under a root placed at
/// `placed`.
fn local(placed: &GlobalTransform, room: &Room, point: Vec3) -> Vec3 {
    let in_root = placed.affine().inverse().transform_point3(point);
    room.pose
        .inverse()
        .transform_point(in_root.as_dvec3())
        .as_vec3()
}

/// A world direction `way` in `room`'s own frame, the room standing in the
/// root placed at `placed`.
fn local_way(placed: &GlobalTransform, room: &Room, way: Vec3) -> Vec3 {
    let in_root = placed.affine().inverse().transform_vector3(way);
    (room.pose.rotation.inverse() * in_root.as_dvec3()).as_vec3()
}

/// A room's box, metres, in its own frame from the origin.
fn box_size(room: &Room) -> Vec3 {
    Vec3::from_array(room.size.map(|s| {
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let s = s as f32;
        s
    }))
}

/// Metres from `p`, in a room's own frame, to the room's box: zero inside.
fn to_box(room: &Room, p: Vec3) -> f32 {
    let size = box_size(room);
    (Vec3::ZERO - p).max(p - size).max(Vec3::ZERO).length()
}

/// How many rays round a spot's rim [`cone_to_box`] casts.
pub const RIM_SPOKES: u32 = 72;

/// Metres from a spot at `p` aiming along `aim`, its cone `outer` radians
/// wide, to the part of a room's box its cone takes in, all in the room's own
/// frame, or infinity when its cone meets the box nowhere within `most`.
///
/// It is `to_box` when the box's nearest point is inside the cone. When
/// it is not, the nearest point the cone takes in lies on the cone's rim,
/// since the box and the cone are both convex, so it is the nearest of
/// [`RIM_SPOKES`] rays down the rim. A box the rim grazes between two rays
/// is missed, where a spot gives next to nothing.
#[must_use]
pub fn cone_to_box(room: &Room, p: Vec3, aim: Vec3, outer: f32, most: f32) -> f32 {
    let size = box_size(room);
    let aim = aim.normalize_or(Vec3::NEG_Y);
    let nearest = p.clamp(Vec3::ZERO, size) - p;
    if nearest.length() < 1e-4 || nearest.normalize().dot(aim) >= outer.cos() {
        return nearest.length();
    }
    let across = aim.any_orthonormal_vector();
    let up = aim.cross(across);
    let mut gap = f32::INFINITY;
    for spoke in 0..RIM_SPOKES {
        #[expect(clippy::cast_precision_loss, reason = "a few spokes")]
        let turn = std::f32::consts::TAU * spoke as f32 / RIM_SPOKES as f32;
        let way = aim * outer.cos() + (across * turn.cos() + up * turn.sin()) * outer.sin();
        if let Some(t) = ray_box(p, way, size)
            && t <= most
        {
            gap = gap.min(t);
        }
    }
    gap
}

/// Where a ray from `p` along `way` enters the box from the origin to
/// `size`, metres along it, zero when `p` is inside, or `None` when it
/// misses.
fn ray_box(p: Vec3, way: Vec3, size: Vec3) -> Option<f32> {
    let (mut near, mut far) = (0.0_f32, f32::INFINITY);
    for axis in 0..3 {
        let (from, along, to) = (p[axis], way[axis], size[axis]);
        if along.abs() < 1e-6 {
            if from < 0.0 || from > to {
                return None;
            }
            continue;
        }
        let (low, high) = ((0.0 - from) / along, (to - from) / along);
        near = near.max(low.min(high));
        far = far.min(low.max(high));
    }
    (far >= near).then_some(near)
}

/// Whether `p`, in a room's own frame, is inside the room by `margin` (out
/// by `-margin` when it is negative): within its height, and inside its
/// outline when it has one, its box when not.
#[must_use]
pub fn inside(room: &Room, p: Vec3, margin: f32) -> bool {
    let size = room.size.map(|s| {
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let s = s as f32;
        s
    });
    if p.y < margin || p.y > size[1] - margin {
        return false;
    }
    if room.outline.len() < 3 {
        return p.x >= margin
            && p.x <= size[0] - margin
            && p.z >= margin
            && p.z <= size[2] - margin;
    }
    let ring: Vec<Vec2> = room
        .outline
        .iter()
        .map(|&[x, z]| {
            #[expect(clippy::cast_possible_truncation, reason = "metres")]
            let point = Vec2::new(x as f32, z as f32);
            point
        })
        .collect();
    let q = Vec2::new(p.x, p.z);
    let mut odd = false;
    let mut edge = f32::INFINITY;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (b.x - a.x) * (q.y - a.y) / (b.y - a.y) {
            odd = !odd;
        }
        let ab = b - *a;
        let t = ((q - *a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        edge = edge.min(q.distance(*a + ab * t));
    }
    if margin >= 0.0 {
        odd && edge >= margin
    } else {
        odd || edge <= -margin
    }
}

/// The night factor: 0 by day, 1 once the sun is 0.1 rad under the horizon.
#[must_use]
pub fn night(hour: f32) -> f32 {
    ((0.05 - sun_elevation(hour)) / 0.15).clamp(0.0, 1.0)
}

/// The night factor in `place`: [`night`] in the settlement, and the night
/// shift ([`crate::space::night_shift`]) in the station, whose clock is the
/// ship's and not the sun's.
#[must_use]
pub fn night_at(place: Place, hour: f32) -> f32 {
    match place {
        Place::Settlement | Place::Metropolis => night(hour),
        Place::Station => crate::space::night_shift(hour),
    }
}

/// How far the camera moves, metres, or turns, radians, before the rooms it
/// can see are worked out again.
pub const SIGHT_MOVE: f32 = 0.25;
/// See [`SIGHT_MOVE`].
pub const SIGHT_TURN: f32 = 3.0 * std::f32::consts::PI / 180.0;

/// The rooms of one building the camera can see through its open portals,
/// from inside it or from outside through its windows and doors, kept until
/// the camera moves [`SIGHT_MOVE`] or turns [`SIGHT_TURN`], or a door opens
/// or shuts.
#[derive(Debug, Default)]
pub struct Sight {
    root: Option<Entity>,
    eye: Vec3,
    forward: Vec3,
    shut: Vec<bool>,
    rooms: HashSet<String>,
}

impl Sight {
    /// The rooms of `spaces`, under a root placed at `placed`, that a camera
    /// at `camera` with `clip_from_view` sees.
    fn rooms(
        &mut self,
        root: Entity,
        (placed, spaces, shut): (&GlobalTransform, &AshlarSpaces, &[bool]),
        camera: &GlobalTransform,
        clip_from_view: Mat4,
    ) -> &HashSet<String> {
        let eye = camera.translation();
        let forward = camera.forward().as_vec3();
        let fresh = self.root == Some(root)
            && self.eye.distance(eye) < SIGHT_MOVE
            && self.forward.angle_between(forward) < SIGHT_TURN
            && self.shut == shut;
        if !fresh {
            let world_from_local = Mat4::from(placed.affine());
            let view_from_world = Mat4::from(camera.affine().inverse());
            let clip_from_local = clip_from_view * view_from_world * world_from_local;
            let cam_local = placed.affine().inverse().transform_point3(eye);
            self.rooms = visible_rooms_with_shut(spaces, cam_local, &clip_from_local, shut);
            self.root = Some(root);
            self.eye = eye;
            self.forward = forward;
            self.shut = shut.to_vec();
        }
        &self.rooms
    }
}

/// How long a room the camera stops seeing still cuts the lights near it
/// short, seconds, so a door at the edge of the view does not turn a lamp's
/// reach up and down as the camera sways.
pub const CUT_HOLD: f32 = 1.0;
/// The time constant a cut light's reach eases by toward its cut, seconds.
pub const CUT_SECONDS: f32 = 0.25;
/// The reach under which a cut light is turned off, metres.
pub const CUT_OFF: f32 = 0.5;

/// The rooms [`rank_lights`] cuts lights short of, and each cut light's
/// reach last frame.
#[derive(Default)]
pub struct Cuts {
    /// Each root's rooms, with the time each was last seen.
    held: HashMap<Entity, HashMap<String, f32>>,
    /// Each cut light's eased reach, metres.
    reach: HashMap<Entity, f32>,
}

impl Cuts {
    /// Note the rooms seen `now` and forget the ones not seen for
    /// [`CUT_HOLD`], or every one not seen now while a still is `placed`.
    fn hold(
        &mut self,
        seen: &HashMap<Entity, HashSet<String>>,
        near: &HashSet<Entity>,
        now: f32,
        placed: bool,
    ) {
        self.held.retain(|root, _| near.contains(root));
        for (root, ids) in seen {
            let rooms = self.held.entry(*root).or_default();
            for id in ids {
                rooms.insert(id.clone(), now);
            }
        }
        for rooms in self.held.values_mut() {
            rooms.retain(|_, last| {
                let age = now - *last;
                (0.0..=CUT_HOLD).contains(&age) && !(placed && age > 0.0)
            });
        }
    }

    /// Each root's rooms that cut.
    fn rooms(&self) -> impl Iterator<Item = (Entity, HashSet<&String>)> + '_ {
        self.held
            .iter()
            .map(|(root, rooms)| (*root, rooms.keys().collect()))
    }
}

/// What [`rank_lights`] knows of one light.
struct Ranked {
    /// Metres from the camera to its room's box.
    distance: f32,
    /// Whether the camera stands in its room.
    within: bool,
    root: Entity,
    /// Its room's floor, building frame.
    floor: f64,
    /// Lumens and colour for the hour and the weather, flicker aside.
    lumens: f32,
    colour: [f32; 3],
    /// Where it is in the world.
    at: Vec3,
}

/// The flicker of a fire `t` seconds in, as a factor on its power.
#[must_use]
pub fn flicker(amplitude: f32, t: f32) -> f32 {
    use std::f32::consts::TAU;
    1.0 + amplitude * (0.6 * (TAU * 5.3 * t).sin() + 0.4 * (TAU * 8.9 * t + 1.7).sin())
}

/// The camera's projection: its own if it has one, the slice's otherwise.
fn clip_from_view(projection: Option<&Projection>) -> Mat4 {
    use bevy::camera::CameraProjection;
    match projection {
        Some(projection) => projection.get_clip_from_view(),
        None => PerspectiveProjection {
            fov: 65f32.to_radians(),
            aspect_ratio: 1.6,
            ..default()
        }
        .get_clip_from_view(),
    }
}

/// Whether two lengths or angles differ by more than a rounding.
fn differs(a: f32, b: f32) -> bool {
    (a - b).abs() > 1e-4
}

/// What `light` gives now, lumens and colour, flicker aside: its look's at
/// the night factor `dark` and `storm` of the way into a storm, in `place`.
/// A station light in a section with its power off is dark, strip, panel,
/// grow light and lamp alike, and a guide is red; a screen keeps its glow.
fn shine_now(
    look: &LampLook,
    light: &RoomLight,
    (place, power): (Place, StationPower),
    dark: f32,
    storm: f32,
) -> (f32, [f32; 3]) {
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let kind = light.fixture.kind;
    let shine = look.of_in(kind, place);
    let mut lumens = mix(shine.lumens[0], shine.lumens[1], dark) * light.fixture.gain;
    let mut colour: [f32; 3] =
        std::array::from_fn(|k| mix(shine.colour[0][k], shine.colour[1][k], dark));
    if kind == FixtureKind::Window && place == Place::Settlement {
        let (share, grey) = look.window_storm;
        lumens *= mix(1.0, share, storm);
        colour = std::array::from_fn(|k| mix(colour[k], grey[k], storm));
    }
    if !shine.on {
        lumens = 0.0;
    }
    if place == Place::Station && !power.powers(&light.structure) {
        match kind {
            FixtureKind::Strip
            | FixtureKind::Panel
            | FixtureKind::Grow
            | FixtureKind::Lamp
            | FixtureKind::Canopy => {
                lumens = 0.0;
            }
            FixtureKind::Guide => (colour, lumens) = station::EMERGENCY,
            _ => {}
        }
    }
    (lumens, colour)
}

/// Turn on the nearest lights within reach, as many of each kind as the
/// budget allows, set their power and colour for the hour, the weather and
/// the look, give shadows to the pendants of the camera's room and the rooms
/// it sees, and cut the rest but the camera's room's short of every other
/// room the camera sees or saw within [`CUT_HOLD`], eased.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::implicit_hasher,
    reason = "a Bevy system's parameters are its inputs, its `Local` its own; one pass over \
              the lights"
)]
pub fn rank_lights(
    mut commands: Commands,
    (budget, soft_lamps): (Res<RoomLights>, Option<Res<SoftLamps>>),
    lamps: Res<Lamps>,
    (time, clock): (Res<Time>, Option<Res<AshlarClock>>),
    mut sight: ResMut<RoomSight>,
    day: Option<Res<DayCycle>>,
    weather: Option<Res<Weather>>,
    cameras: Query<(&GlobalTransform, Option<&Projection>), With<SliceCamera>>,
    roots: Query<(
        &GlobalTransform,
        Option<&AshlarSpaces>,
        Option<&AshlarShutPortals>,
    )>,
    mut lights: Query<(
        Entity,
        &RoomLight,
        Option<&mut PointLight>,
        Option<&mut SpotLight>,
        &mut Visibility,
        Has<VolumetricLight>,
        Option<&AshlarSoftShadow>,
    )>,
    players: Query<&Player>,
    (mut sights, mut cuts): (Local<HashMap<Entity, Sight>>, Local<Cuts>),
    (place, power): (Option<Res<Place>>, Option<Res<StationPower>>),
) {
    let Some((camera, projection)) = cameras.iter().next() else {
        sight.set_if_neq(RoomSight::default());
        return;
    };
    let place = place.map_or(Place::Settlement, |place| *place);
    let power = power.map_or_else(StationPower::default, |power| *power);
    let eye = camera.translation();
    let dark = night_at(place, day.map_or(12.0, |day| day.hour));
    let storm = weather.map_or(0.0, |weather| weather.level.clamp(0.0, 1.0));
    let look = lamps.0;

    let mut ranked: Vec<Ranked> = Vec::new();
    for (_, light, ..) in &lights {
        let (lumens, colour) = shine_now(&look, light, (place, power), dark, storm);
        let Ok((root, ..)) = roots.get(light.root) else {
            ranked.push(Ranked {
                distance: f32::INFINITY,
                within: false,
                root: light.root,
                floor: 0.0,
                lumens: 0.0,
                colour,
                at: Vec3::ZERO,
            });
            continue;
        };
        let p = local(root, &light.room, eye);
        ranked.push(Ranked {
            distance: to_box(&light.room, p),
            within: inside(&light.room, p, 0.0),
            root: light.root,
            floor: light.room.pose.translation.y,
            lumens,
            colour,
            at: root.transform_point(light.fixture.at),
        });
    }
    let mut order: Vec<usize> = (0..ranked.len()).collect();
    // By the way to each light's room. In the station and the city, among the lights of
    // one room, the camera's own among them, by the way to the light: the
    // shadows go to the strips overhead and not to the far end of a
    // corridor. A house's room has one lamp, and keeps its order.
    order.sort_by(|&a, &b| {
        let by_room = ranked[a].distance.total_cmp(&ranked[b].distance);
        if place == Place::Settlement {
            by_room
        } else {
            by_room.then(
                eye.distance(ranked[a].at)
                    .total_cmp(&eye.distance(ranked[b].at)),
            )
        }
    });
    let which: Vec<&RoomLight> = lights.iter().map(|(_, light, ..)| light).collect();
    // The camera's room, if it is in one: the nearest it is inside.
    let within = order.iter().copied().find(|&index| ranked[index].within);
    // The rooms of each building in reach the camera can see through open
    // portals: from inside the camera's own, from outside through the
    // windows and doors of the others.
    let near: HashSet<Entity> = ranked
        .iter()
        .filter(|light| light.distance <= budget.reach)
        .map(|light| light.root)
        .collect();
    sights.retain(|root, _| near.contains(root));
    // A city block is one root of thousands of rooms behind glass, so what
    // the camera sees of it changes with every step and turn: asking is
    // work over every one of them and turned its lights up and down. Its lights are
    // ranked by distance alone, and a strip's reach already ends at its
    // room's walls.
    for &root in near.iter().filter(|_| place != Place::Metropolis) {
        let Ok((placed, Some(spaces), shut)) = roots.get(root) else {
            continue;
        };
        let shut = shut.map_or(&[][..], |shut| shut.0.as_slice());
        sights.entry(root).or_default().rooms(
            root,
            (placed, spaces, shut),
            camera,
            clip_from_view(projection),
        );
    }
    sight.set_if_neq(RoomSight {
        within: within.map(|here| {
            (
                ranked[here].root,
                which[here].room.id.clone(),
                ranked[here].floor,
            )
        }),
        seen: sights
            .iter()
            .map(|(root, seen)| (*root, seen.rooms.clone()))
            .collect(),
    });
    // A light without a shadow lights through floors and walls. A room the
    // portals hide is dark, seen from inside its house or from the street.
    // Inside a house, a lamp on another storey lights the walls of the room
    // you stand in from above; it is left off, but for the stair's, which
    // you look up and down the well at.
    let hidden = |index: usize| sight.hides(ranked[index].root, &which[index].room);
    // A garden's canopy lamps that could be lit, and which of them the
    // budget lights: chosen to cover the garden and not by nearness
    // ([`spread`]). Each one lit comes out of the pool the lamps share with
    // them, so they neither starve the strips of the rooms beside the
    // garden nor add to a small tier's count.
    let canopies: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&index| {
            which[index].fixture.kind == FixtureKind::Canopy
                && ranked[index].distance <= budget.reach
                && ranked[index].lumens >= 1.0
                && !hidden(index)
        })
        .collect();
    let hung: Vec<(Vec3, Vec3)> = canopies
        .iter()
        .map(|&index| (ranked[index].at, which[index].fixture.aim))
        .collect();
    let lit: HashSet<usize> = spread(&hung, budget.canopies.min(budget.lamp_pool))
        .into_iter()
        .map(|chosen| canopies[chosen])
        .collect();
    let lamps_cap = budget.lamps.min(budget.lamp_pool.saturating_sub(lit.len()));
    let mut on = vec![false; ranked.len()];
    let mut drawn = 0;
    let mut per_kind = [0_usize; 8];
    for &index in &order {
        if drawn == budget.max || ranked[index].distance > budget.reach {
            break;
        }
        let kind = which[index].fixture.kind;
        let group = cap_group(kind);
        let full = match kind {
            FixtureKind::Canopy => !lit.contains(&index),
            _ if group == 0 => per_kind[group] >= lamps_cap,
            _ => per_kind[group] >= budget.cap(kind),
        };
        if ranked[index].lumens < 1.0 || full || hidden(index) {
            continue;
        }
        on[index] = true;
        per_kind[group] += 1;
        drawn += 1;
    }
    // The canopies lit carry some of the light of those left off.
    let make_up = canopy_make_up(
        canopies.len(),
        canopies.iter().filter(|&&index| on[index]).count(),
    );
    if (make_up - 1.0).abs() > f32::EPSILON {
        for &index in &canopies {
            ranked[index].lumens *= make_up;
        }
    }
    // Shadows: the camera's room's pendant, then the pendants of the rooms
    // of its house it sees, nearest first; from outside, the pendants of the
    // rooms seen, nearest first. A spot costs one unit and a point light
    // three.
    let mut shadowed = vec![false; ranked.len()];
    let mut range = which
        .iter()
        .map(|light| light.fixture.range)
        .collect::<Vec<f32>>();
    let mut units = budget.shadows;
    let same_house =
        |index: usize| within.is_none_or(|here| ranked[index].root == ranked[here].root);
    let hanging = |index: usize| {
        on[index]
            && same_house(index)
            && matches!(
                which[index].fixture.kind,
                FixtureKind::Pendant | FixtureKind::Lamp | FixtureKind::Strip | FixtureKind::Panel
            )
    };
    let mine = |index: usize| {
        within.is_some_and(|here| {
            ranked[index].root == ranked[here].root && which[index].room.id == which[here].room.id
        })
    };
    // In the station one unit goes first to the nearest ceiling panel of
    // another room ahead of the camera: a panel without a shadow is cut short
    // of the room the camera stands in, and of every room it sees, and the
    // floor under it went black, as the galley's did through the serving
    // hatch. A station room has panels and strips enough that its own pools
    // keep the rest.
    let forward = camera.forward();
    let across = (place == Place::Station)
        .then(|| {
            order.iter().copied().find(|&i| {
                hanging(i)
                    && !mine(i)
                    && which[i].fixture.kind == FixtureKind::Panel
                    && forward.dot(ranked[i].at - eye) > 0.0
            })
        })
        .flatten();
    let first = order.iter().copied().filter(|&i| hanging(i) && mine(i));
    let then = order
        .iter()
        .copied()
        .filter(|&i| hanging(i) && !mine(i) && Some(i) != across);
    for index in across.into_iter().chain(first).chain(then) {
        let cost = if look.of_in(which[index].fixture.kind, place).cone.is_some() {
            1
        } else {
            3
        };
        if cost <= units {
            units -= cost;
            shadowed[index] = true;
        }
    }
    // Every light that casts no shadow, whatever its kind, stops short of
    // every room the camera sees but its own, the camera's room among them,
    // so it cannot light one through a wall: the lights the shadow units did
    // not reach. The camera's own room's lights are left whole, so turning
    // in a room changes none of its lights.
    let now = time.elapsed_secs();
    let placing = players.iter().any(|player| !player.controlled);
    cuts.hold(&sight.seen, &near, now, placing);
    let mut seen: Vec<(Entity, &Room)> = Vec::new();
    if let Some(here) = within {
        seen.push((ranked[here].root, &which[here].room));
    }
    for (root, ids) in cuts.rooms() {
        let Ok((_, Some(spaces), _)) = roots.get(root) else {
            continue;
        };
        seen.extend(
            spaces
                .rooms
                .iter()
                .filter(|room| ids.contains(&room.id))
                .map(|room| (root, room)),
        );
    }
    let entities: Vec<Entity> = lights.iter().map(|(entity, ..)| entity).collect();
    let mut eased = HashMap::new();
    for index in 0..ranked.len() {
        if !on[index] || shadowed[index] || mine(index) {
            continue;
        }
        let whole = range[index];
        // In the station a spot is cut short of a room only where its cone
        // meets it: a galley's ceiling panel seen through the serving hatch
        // lights its own floor, which a cut to the nearest point of the mess
        // beyond the partition left black.
        let fixture = &which[index].fixture;
        let cone = look
            .of_in(fixture.kind, place)
            .cone
            .filter(|_| place == Place::Station)
            .map(|(outer, _)| outer);
        let aim = roots
            .get(ranked[index].root)
            .map_or(fixture.aim, |(own, ..)| {
                own.affine().transform_vector3(fixture.aim)
            });
        for &(root, room) in &seen {
            if root == ranked[index].root && room.id == which[index].room.id {
                continue;
            }
            let Ok((placed, ..)) = roots.get(root) else {
                continue;
            };
            let at = local(placed, room, ranked[index].at);
            let gap = match cone {
                Some(outer) => {
                    cone_to_box(room, at, local_way(placed, room, aim), outer, range[index])
                }
                None => to_box(room, at),
            };
            if range[index] >= gap {
                range[index] = gap - 0.05;
            }
        }
        // Eased toward the cut, either way, so a room coming into view
        // through a door fades a lamp's reach in a quarter of a second
        // rather than snapping it; at once for a light just turned on and
        // while a still is placed.
        let target = range[index];
        let reach = match cuts.reach.get(&entities[index]) {
            Some(&last) if !placing => {
                let follow = 1.0 - (-time.delta_secs() / CUT_SECONDS).exp();
                last + (target - last) * follow
            }
            _ => target,
        };
        eased.insert(entities[index], reach);
        range[index] = reach.min(whole);
        if reach < whole && range[index] < CUT_OFF {
            on[index] = false;
        }
    }
    cuts.reach = eased;

    // The fires flicker on ashlar's clock, so a held still holds them.
    #[expect(clippy::cast_possible_truncation, reason = "seconds of play")]
    let t = clock
        .as_ref()
        .map_or_else(|| time.elapsed_secs(), |clock| clock.seconds() as f32);
    // And the failing strip drops out on the same clock's steps.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "steps of play"
    )]
    let step = clock.as_ref().map_or_else(
        || (time.elapsed_secs_f64() / f64::from(AshlarClock::STEP_SECONDS)) as u64,
        |clock| clock.steps(),
    );
    let failing = |light: &RoomLight| {
        place == Place::Station
            && light.fixture.fault
            && light.structure.contains(station::FAULTY_STRIP.0)
    };
    let lamp_radius = soft_lamps.and_then(|soft| soft.0);
    for (index, (entity, light, point, spot, mut visibility, volumetric, soft)) in
        lights.iter_mut().enumerate()
    {
        // A shadowed spot is soft while the look gives its lamps a radius.
        let soft_wanted = lamp_radius.filter(|_| shadowed[index] && spot.is_some());
        match (soft_wanted, soft) {
            (Some(radius), Some(soft)) if differs(soft.size, radius) => {
                commands
                    .entity(entity)
                    .insert(AshlarSoftShadow::lamp(radius));
            }
            (Some(radius), None) => {
                commands
                    .entity(entity)
                    .insert(AshlarSoftShadow::lamp(radius));
            }
            (None, Some(_)) => {
                commands.entity(entity).remove::<AshlarSoftShadow>();
            }
            _ => {}
        }
        // Haze scatters a light only while it casts a shadow, which keeps an
        // unshadowed lamp from glowing through a wall; Bevy needs both. And
        // only by night: by day the sun's beams are the haze's, and a lamp's
        // cone filling the room would bury them. A fire never does: the haze
        // a hand from a point light is as bright as the light, and a
        // hearth's stands in its own flames, which it drew over as a white
        // ball with the pot's legs dark in it.
        let scatters = shadowed[index]
            && match light.fixture.kind {
                FixtureKind::Pendant | FixtureKind::Lamp => dark >= 0.5,
                // The station's haze is lit by its strips on either shift:
                // no sun's beams stand in it by day.
                FixtureKind::Strip | FixtureKind::Panel => true,
                _ => false,
            };
        if scatters && !volumetric {
            commands.entity(entity).insert(VolumetricLight);
        } else if !scatters && volumetric {
            commands.entity(entity).remove::<VolumetricLight>();
        }
        let wanted = if on[index] {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        visibility.set_if_neq(wanted);
        let fixture = &light.fixture;
        let shine = look.of_in(fixture.kind, place);
        // A look that turns a spot into a point, or back, swaps the light.
        match (shine.cone, point.is_some(), spot.is_some()) {
            (Some(cone), true, _) | (Some(cone), false, false) => {
                commands
                    .entity(entity)
                    .remove::<PointLight>()
                    .insert(spot_light(fixture, cone));
                continue;
            }
            (None, _, true) | (None, false, false) => {
                commands
                    .entity(entity)
                    .remove::<SpotLight>()
                    .insert(point_light(fixture));
                continue;
            }
            _ => {}
        }
        let [red, green, blue] = ranked[index].colour;
        let colour = Color::linear_rgb(red, green, blue);
        let mut lumens = ranked[index].lumens * flicker(shine.flicker, t + light.phase);
        if failing(light) {
            lumens *= station::fault(step);
        }
        let shadows = shadowed[index];
        let reach = range[index];
        if let Some(mut point) = point {
            if point.shadow_maps_enabled != shadows
                || (point.intensity - lumens).abs() > 1.0
                || point.color != colour
                || differs(point.range, reach)
            {
                point.shadow_maps_enabled = shadows;
                point.intensity = lumens;
                point.color = colour;
                point.range = reach;
            }
        } else if let Some(mut spot) = spot {
            let (outer, inner) = shine.cone.unwrap_or((spot.outer_angle, spot.inner_angle));
            if spot.shadow_maps_enabled != shadows
                || (spot.intensity - lumens).abs() > 1.0
                || spot.color != colour
                || differs(spot.range, reach)
                || differs(spot.outer_angle, outer)
                || differs(spot.inner_angle, inner)
            {
                spot.shadow_maps_enabled = shadows;
                spot.intensity = lumens;
                spot.color = colour;
                spot.range = reach;
                spot.outer_angle = outer;
                spot.inner_angle = inner;
            }
        }
    }
}

/// Every room light's kind and the rooms it is in, for a test or a HUD: how
/// many of each kind are drawn now.
#[must_use]
pub fn drawn_by_kind<'a>(
    lights: impl Iterator<Item = (&'a RoomLight, &'a Visibility)>,
) -> HashMap<FixtureKind, usize> {
    let mut counts = HashMap::new();
    for (light, visibility) in lights {
        if *visibility != Visibility::Hidden {
            *counts.entry(light.fixture.kind).or_insert(0) += 1;
        }
    }
    counts
}

/// Ease the camera's exposure toward the indoor or the outdoor value; set it
/// at once while no player is controlled, as in a still, which is taken a
/// fixed number of frames after it is placed.
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn adapt_exposure(
    mut commands: Commands,
    time: Res<Time>,
    day: Option<Res<DayCycle>>,
    lamps: Res<Lamps>,
    mut indoors: ResMut<Indoors>,
    mut cameras: Query<(Entity, &GlobalTransform, Option<&mut Exposure>), With<SliceCamera>>,
    players: Query<&Player>,
    roots: Query<&GlobalTransform>,
    lights: Query<&RoomLight>,
    place: Option<Res<Place>>,
    (power, mut station_dark): (Option<Res<StationPower>>, ResMut<StationDark>),
) {
    let Some((camera, at, exposure)) = cameras.iter_mut().next() else {
        return;
    };
    let place = place.map_or(Place::Settlement, |place| *place);
    let eye = at.translation();
    // In by the margin to come in, out by it to go out. The station is
    // indoors anywhere within [`STATION_INDOORS`] of a room, its bulkhead
    // collars that stand in no room among it; a free camera outside its
    // hull is out in the sun.
    let margin = if indoors.0 { -HYSTERESIS } else { HYSTERESIS };
    let margin = if place == Place::Station {
        margin - STATION_INDOORS
    } else {
        margin
    };
    let now = lights.iter().any(|light| {
        roots
            .get(light.root)
            .is_ok_and(|root| inside(&light.room, local(root, &light.room, eye), margin))
    });
    indoors.set_if_neq(Indoors(now));
    // The section the camera stands in, by the structure of a light of the
    // room it is in, and whether that has power.
    let dark = place == Place::Station
        && power.as_deref().is_some_and(|power| {
            lights.iter().any(|light| {
                !power.powers(&light.structure)
                    && roots
                        .get(light.root)
                        .is_ok_and(|root| inside(&light.room, local(root, &light.room, eye), 0.0))
            })
        });
    station_dark.set_if_neq(StationDark(dark));

    let n = night_at(place, day.map_or(12.0, |day| day.hour));
    let [day_ev, night_ev] = match place {
        Place::Settlement | Place::Metropolis => lamps.0.open_ev,
        // The night shift's strips are an eighth of the day's, where a
        // house's lamps burn brighter by night, so the eye opens a little
        // further; not so far that the night reads as the day.
        Place::Station => lamps.0.station_ev,
    };
    let mut open = day_ev + (night_ev - day_ev) * n;
    if dark {
        open += lamps.0.station_dark_ev;
    }
    let outdoor = match place {
        Place::Settlement => OUTDOOR_EV,
        // A city at night is exposed for its lamps and signs, not for its
        // sky: a stop and a half down, so the canyon between them is dark.
        Place::Metropolis => OUTDOOR_EV + crate::city::NIGHT_STOPS * n,
        Place::Station => STATION_OUTDOOR_EV,
    };
    let target = if now { OUTDOOR_EV - open } else { outdoor };
    let Some(mut exposure) = exposure else {
        commands
            .entity(camera)
            .insert(Exposure { ev100: OUTDOOR_EV });
        return;
    };
    let placed = players.iter().any(|player| !player.controlled);
    let [out_seconds, in_seconds] = ADAPT_SECONDS;
    let seconds = if target > exposure.ev100 {
        out_seconds
    } else {
        in_seconds
    };
    let follow = if placed {
        1.0
    } else {
        1.0 - (-time.delta_secs() / seconds).exp()
    };
    let ev = exposure.ev100 + (target - exposure.ev100) * follow;
    if (ev - exposure.ev100).abs() > 1e-5 {
        exposure.ev100 = ev;
    }
}
