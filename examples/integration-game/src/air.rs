//! The air: haze the light shows in, fire, chimney smoke and the dust that
//! hangs in a sunbeam.
//!
//! The library draws the haze and simulates the particles; this module says
//! where they are and what they look like. [`effects`] reads a building's
//! cooked placements and rooms, as [`fixtures`](crate::fixtures) does, and
//! answers every effect it has: a flame and embers at each hearth and each
//! brazier, a flame at each range, candle and torch, smoke at each chimney,
//! and motes filling each room with a window. [`emitter`] turns one into an `AshlarEmitter` from the
//! slice's own presets, in a look, by night and in a storm.
//!
//! Fires and candles hang under near roots only, as the room lights do; smoke
//! hangs under every root, near and far, since a plume is seen from across
//! the village. The keep's smoke is hung by hand at
//! [`KEEP_CHIMNEY`], the worked example of an
//! effect placed without cooked data. A fire in a room the portals hide is
//! hidden by the rule its light follows ([`RoomSight::hides`]), and a candle
//! burns by night only, as its light does.
//!
//! Motes go in the camera's room and the nearest room it sees from inside
//! the same house, two rooms at most, and none while it is outdoors. Haze
//! and motes are the look's ([`AirLook`]): `plain` has neither and stays the
//! baseline. Flames, embers and smoke are the world, the same in every look.
//!
//! The haze is a house's, not the street's: it fills the box of the rooms
//! of the house the camera is in, or of the nearest house while it is
//! outdoors ([`house_box`], [`HAZE_HOUSE_RANGE`]). So a beam shows in a
//! room, and through a doorway from the street, while the sunlit air of the
//! street, which is all beam, is not laid as a veil over the village or over
//! the view out of a window. The street's own mist is the distance fog's.
//!
//! The station has no sun, so its air is its own. A `vent-` part leaks
//! steam out of its nozzle, which rises about 0.6 m and is gone in two
//! seconds; a `mist-` part, a hydroponics mister, lets mist fall slow and
//! cool over the racks under it. Motes hang only in a room with grow lights,
//! lit by them: a station room's viewport lets in no beam, and dust on its
//! dark metal read as stars. The haze is the look's
//! [`AirLook::haze_station`], the same on both shifts, and shows only in the
//! cones of the strips and panels that cast shadows, which are the
//! camera's room's nearest.
use std::collections::{HashMap, HashSet};

use ashlar_bevy::{
    ashlar::{CookedInstance, Room},
    prelude::{
        AshlarBuilding, AshlarClock, AshlarEffect, AshlarEmitter, AshlarHaze, AshlarHazeBox,
        AshlarSpaces, AshlarSpawnBeyond, BakedBuildingAsset, MAX_EMITTER_CAPACITY, ParticleBlend,
        ParticleLight, ParticleSprite, SpawnShape, SurfaceQuality,
    },
};
use bevy::prelude::*;

use crate::{
    SliceCamera,
    fixtures::{BRAZIER_FIRE, TORCH_FLAME, fixtures, room_of},
    landmarks::KEEP_CHIMNEY,
    lights::{FixtureKind, RoomFurniture, RoomSight, adapt_exposure, night_at, rank_lights},
    look::{K4000, Looks},
    place::Place,
    sky::{DayCycle, Weather},
};

/// What an effect is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectKind {
    /// Flames over a hearth's embers.
    HearthFlame,
    /// Sparks rising from a hearth.
    HearthEmbers,
    /// Flames in a range's fire door.
    RangeFlame,
    /// A candle's flame.
    CandleFlame,
    /// Smoke from a chimney.
    ChimneySmoke,
    /// Dust hanging in a room's air.
    Motes,
    /// Steam from a station vent's nozzle, out of the wall and up.
    Steam,
    /// Mist from a hydroponics mister, falling slow and spreading low.
    Mist,
    /// Spray at the foot of a waterfall: thrown up, lit by the sun, carried
    /// off by the wind.
    Spray,
    /// Dust and pollen in a grow room, lit by its grow lights and not by
    /// the sun.
    GrowMotes,
}

/// One effect of a building, in its building's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    /// What it is.
    pub kind: EffectKind,
    /// The room it is in, an index into [`AshlarSpaces::rooms`]; `None` for
    /// smoke, which is outdoors.
    pub room: Option<usize>,
    /// Where it is born, building frame.
    pub at: Vec3,
    /// The way its spawn shape faces, a level unit vector: a fire's front, a
    /// room's `+Z`.
    pub aim: Vec3,
    /// The size of the place it is born in, metres: a fire's bed, a room
    /// shrunk from its walls.
    pub extent: Vec3,
    /// Its random numbers' seed, a hash of the placement's id or the room's,
    /// so it does not depend on the order things spawned in.
    pub seed: u32,
}

/// A household hearth's ember bed, in its part's frame: the top of the
/// embers, which lie at y 0.12 to 0.165 and z 0.16 to 0.46.
pub const HEARTH_EMBERS: [f32; 3] = [0.0, 0.17, 0.31];
/// The bed's width and depth, metres.
pub const HEARTH_BED: [f32; 2] = [0.50, 0.26];
/// A showcase fireplace's ember bed, in its part's frame: the top of the
/// embers at y 0.195, z 0.10 to 0.34.
pub const FIREPLACE_EMBERS: [f32; 3] = [0.0, 0.20, 0.22];
/// The bed's width and depth, metres.
pub const FIREPLACE_BED: [f32; 2] = [0.56, 0.22];
/// The foot of a range's fire, in its part's frame: in the fire door's
/// recess, in front of the fire's face at z 0.60 and behind the iron's at
/// 0.62.
pub const RANGE_DOOR: [f32; 3] = [-0.25, 0.32, 0.607];
/// The door's width, metres.
pub const RANGE_DOOR_WIDTH: f32 = 0.24;
/// The foot of a candle's flame, in its part's frame: the wick, just under
/// the flame the part models.
pub const CANDLE_WICK: [f32; 3] = [0.0, 0.272, 0.06];
/// How far over a chimney pot's origin its smoke leaves: the pot's height.
pub const POT_HEIGHT: f32 = 0.50;
/// Where a station vent's steam leaves, in its part's frame: the mouth of
/// its nozzle, 0.17 m out of the wall.
pub const VENT_NOZZLE: [f32; 3] = [0.0, 0.0, 0.17];
/// Where a mister's mist leaves, in its part's frame: the tips of the
/// nozzles under its bar.
pub const MIST_BAR: [f32; 3] = [0.0, -0.062, 0.0];
/// How long the row of a mister's nozzles is, metres.
pub const MIST_LENGTH: f32 = 1.0;
/// How high over a grow room's floor its motes hang, metres: under the
/// grow lights, not in the void over the service ceiling.
pub const GROW_MOTES_TOP: f32 = 2.6;
/// How far motes keep from a room's walls, floor and ceiling, metres.
pub const MOTE_MARGIN: f32 = 0.2;
/// Motes a cubic metre of room holds at a look's `motes` of 1.
pub const MOTES_PER_CUBIC_METRE: f32 = 70.0;
/// What the sun's light on a mote is multiplied by.
pub const MOTE_SUN: f32 = 8.0;
/// And a lamp's.
pub const MOTE_LAMPS: f32 = 0.12;
/// `soft`'s gain on the light the haze scatters by day. With the asymmetry
/// of 0.25 a beam seen from the side shows, and a camera standing in it and
/// looking at the window is not blinded; at 0.55 and a gain of 10 it was.
pub const LIGHT_DAY: f32 = 5.5;
/// And by night.
pub const LIGHT_NIGHT: f32 = 0.12;
/// Ray-march steps in a house: a beam's edge crosses few steps of a short
/// ray, and the fewer they are the coarser the haze's dither grain.
pub const STEPS_IN: u32 = 96;
/// Half the edge of the box of haze round the camera, metres, for a look
/// with haze in the street; a house's haze is in the house's own box.
pub const HAZE_REACH: f32 = 24.0;
/// How far a house's box of haze stands out from its rooms, metres: the
/// thickness of a wall, so a beam starts at the pane and not at the plaster.
pub const HAZE_WALL: f32 = 0.3;
/// How near the camera a house must be for its rooms to hold haze while the
/// camera is outdoors, metres from its box.
pub const HAZE_HOUSE_RANGE: f32 = 40.0;

/// How a look draws the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirLook {
    /// Haze density per metre in a house's rooms, by day, by night and in a
    /// full storm.
    pub haze_in: [f32; 3],
    /// The same in a box round the camera where no house is near. Every look
    /// has none: sunlit air scatters along the whole of every ray, so any
    /// density that shows a shaft under a tree is a veil over the village.
    pub haze_out: [f32; 3],
    /// The share of the density that scatters.
    pub scattering: f32,
    /// Henyey-Greenstein asymmetry: toward 1, beams brighter looking into
    /// the light.
    pub asymmetry: f32,
    /// A gain on the scattered light by day and by night. By night the haze
    /// shows the shadowed pendants' cones, a lamp a metre or two away, and
    /// takes far less than the sun's beams do.
    pub light: [f32; 2],
    /// Linear tint of the scattered light.
    pub tint: [f32; 3],
    /// Ray-march steps indoors and outdoors.
    pub steps: [u32; 2],
    /// What the motes' rate is multiplied by; 0 is none.
    pub motes: f32,
    /// Haze density per metre in the station, the same on both shifts.
    pub haze_station: f32,
    /// The gain on the light the station's haze scatters.
    pub light_station: f32,
}

impl AirLook {
    /// No haze and no motes: the baseline.
    pub const PLAIN: Self = Self {
        haze_in: [0.0; 3],
        haze_out: [0.0; 3],
        scattering: 0.0,
        asymmetry: 0.0,
        light: [0.0; 2],
        tint: [1.0; 3],
        steps: [32, 48],
        motes: 0.0,
        haze_station: 0.0,
        light_station: 0.0,
    };

    /// Beams indoors and motes in the light.
    pub const SOFT: Self = Self {
        haze_in: [0.035, 0.02, 0.03],
        haze_out: [0.0; 3],
        scattering: 0.9,
        asymmetry: 0.25,
        light: [LIGHT_DAY, LIGHT_NIGHT],
        tint: warm(0.5),
        steps: [STEPS_IN, 48],
        motes: 1.0,
        haze_station: 0.010,
        light_station: LIGHT_STATION,
    };

    /// `soft` thicker: heavier beams and more dust.
    pub const HEAVY: Self = Self {
        haze_in: [0.06, 0.035, 0.05],
        haze_out: [0.0; 3],
        scattering: 0.9,
        asymmetry: 0.3,
        light: [LIGHT_DAY * 1.25, LIGHT_NIGHT * 1.25],
        tint: warm(0.6),
        steps: [STEPS_IN, 48],
        motes: 1.6,
        haze_station: 0.018,
        light_station: LIGHT_STATION,
    };
}

/// [`K4000`] taken `share` of the way from white.
const fn warm(share: f32) -> [f32; 3] {
    [
        1.0 + (K4000[0] - 1.0) * share,
        1.0 + (K4000[1] - 1.0) * share,
        1.0 + (K4000[2] - 1.0) * share,
    ]
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// A level density, by day, by night and in a storm, at a night factor of
/// `night` and `storm` of the way into a storm.
fn by_weather(density: [f32; 3], night: f32, storm: f32) -> f32 {
    mix(
        mix(density[0], density[1], night.clamp(0.0, 1.0)),
        density[2],
        storm.clamp(0.0, 1.0),
    )
}

/// The camera's haze in `air` at a night factor of `night`, `storm` of the
/// way into a storm, and `indoors` of the way from the street's haze (0) to
/// a house's (1). [`AshlarHaze::OFF`] where the look has none.
#[must_use]
pub fn haze_for(air: &AirLook, night: f32, storm: f32, indoors: f32) -> AshlarHaze {
    let density = mix(
        by_weather(air.haze_out, night, storm),
        by_weather(air.haze_in, night, storm),
        indoors.clamp(0.0, 1.0),
    );
    if density <= 0.0 {
        return AshlarHaze::OFF;
    }
    let [r, g, b] = air.tint;
    let light = mix(air.light[0], air.light[1], night.clamp(0.0, 1.0));
    AshlarHaze::new(density, air.scattering, air.asymmetry, light)
        .with_steps(if indoors >= 0.5 {
            air.steps[0]
        } else {
            air.steps[1]
        })
        .with_reach(HAZE_REACH)
        .with_tint(LinearRgba::rgb(r, g, b))
}

/// The gain on the light the station's haze scatters, on either shift, in
/// `soft` and `heavy`.
pub const LIGHT_STATION: f32 = 0.25;

/// The camera's haze in the station in `air`: [`AirLook::haze_station`],
/// thinner than a house's, the same on both shifts, lit by the strips and
/// panels that cast shadows, which are the camera's room's nearest. No
/// sun's beam stands in it, only the strips' cones, and at a house's
/// density the cones filled a cabin with fog.
#[must_use]
pub fn station_haze(air: &AirLook) -> AshlarHaze {
    let density = air.haze_station;
    if density <= 0.0 {
        return AshlarHaze::OFF;
    }
    let [r, g, b] = air.tint;
    AshlarHaze::new(density, air.scattering, air.asymmetry, air.light_station)
        .with_steps(air.steps[0])
        .with_reach(HAZE_REACH)
        .with_tint(LinearRgba::rgb(r, g, b))
}

/// FNV-1a of `text`, with `salt` folded in: a seed that depends on a name
/// and nothing else.
#[must_use]
pub fn seed_of(text: &str, salt: u32) -> u32 {
    let mut hash: u32 = 0x811c_9dc5 ^ salt;
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// The level way a pose's `+Z` points.
fn level(rotation: Quat, ahead: Vec3) -> Vec3 {
    let turned = rotation * ahead;
    Vec3::new(turned.x, 0.0, turned.z).normalize_or(Vec3::Z)
}

/// Every effect of a building: a flame and embers at each hearth fixture, a
/// flame at each range and candle, smoke from each `:chimney-` placement and
/// each `chimney_pot` placement (its pose plus [`POT_HEIGHT`]), and motes
/// filling each room that has a window, shrunk [`MOTE_MARGIN`] from its
/// walls. A placement in no room makes no fire but a brazier, which burns in
/// the open. A pure function, as
/// `fixtures` is.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the placements, one over the rooms"
)]
pub fn effects(instances: &[CookedInstance], spaces: &AshlarSpaces) -> Vec<Effect> {
    let rooms = &spaces.rooms;
    let mut out = Vec::new();
    for instance in instances {
        let id = instance.id.as_str();
        let pose = instance.pose;
        let rotation = pose.rotation.as_quat();
        let place = |offset: [f32; 3]| {
            pose.transform_point(Vec3::from_array(offset).as_dvec3())
                .as_vec3()
        };
        if id.contains(":chimney-") || id.contains("chimney_pot") {
            let lift = if id.contains("chimney_pot") {
                POT_HEIGHT
            } else {
                0.0
            };
            out.push(Effect {
                kind: EffectKind::ChimneySmoke,
                room: None,
                at: place([0.0, lift, 0.0]),
                aim: Vec3::Z,
                extent: Vec3::new(0.3, 0.0, 0.3),
                seed: seed_of(id, 0),
            });
            continue;
        }
        // A station's steam vent and mister, by their ids' prefixes.
        if let Some((kind, foot, extent)) = if id.starts_with("vent-") {
            Some((EffectKind::Steam, VENT_NOZZLE, Vec3::new(0.04, 0.0, 0.04)))
        } else if id.starts_with("mist-") {
            Some((
                EffectKind::Mist,
                MIST_BAR,
                Vec3::new(MIST_LENGTH, 0.0, 0.04),
            ))
        } else {
            None
        } {
            let at = place(foot);
            out.push(Effect {
                kind,
                room: room_of(rooms, at),
                at,
                aim: level(rotation, Vec3::Z),
                extent,
                seed: seed_of(id, 0),
            });
            continue;
        }
        // The fires, in the order `fixtures` tells them apart.
        let (kinds, foot, bed, ahead): (&[EffectKind], [f32; 3], Vec3, Vec3) =
            if id.contains("pendant") {
                continue;
            } else if id.contains("-hearth-") {
                (
                    &[EffectKind::HearthFlame, EffectKind::HearthEmbers],
                    HEARTH_EMBERS,
                    Vec3::new(HEARTH_BED[0], 0.0, HEARTH_BED[1]),
                    Vec3::Z,
                )
            } else if instance.part.ends_with("-hearth") {
                (
                    &[EffectKind::HearthFlame, EffectKind::HearthEmbers],
                    FIREPLACE_EMBERS,
                    Vec3::new(FIREPLACE_BED[0], 0.0, FIREPLACE_BED[1]),
                    Vec3::NEG_Z,
                )
            } else if id.contains("-range-") {
                (
                    &[EffectKind::RangeFlame],
                    RANGE_DOOR,
                    Vec3::new(RANGE_DOOR_WIDTH, 0.0, 0.004),
                    Vec3::Z,
                )
            } else if id.contains("candle-on-") {
                (&[EffectKind::CandleFlame], CANDLE_WICK, Vec3::ZERO, Vec3::Z)
            } else if id.contains("-torch-") {
                // A torch's pitched head burns as a candle's wick does, larger.
                (&[EffectKind::CandleFlame], TORCH_FLAME, Vec3::ZERO, Vec3::Z)
            } else if id.contains("-brazier") {
                (
                    &[EffectKind::HearthFlame, EffectKind::HearthEmbers],
                    BRAZIER_FIRE,
                    Vec3::new(0.3, 0.0, 0.3),
                    Vec3::Z,
                )
            } else {
                continue;
            };
        let at = place(foot);
        // A brazier in the open burns in no room, as a chimney smokes.
        let room = room_of(rooms, at);
        if room.is_none() && !id.contains("-brazier") {
            continue;
        }
        // The bed's own axes: its width along the part's `X`.
        let aim = level(rotation, Vec3::Z);
        let front = level(rotation, ahead);
        for (index, kind) in kinds.iter().enumerate() {
            out.push(Effect {
                kind: *kind,
                room,
                at,
                aim: if *kind == EffectKind::HearthEmbers {
                    front
                } else {
                    aim
                },
                extent: bed,
                #[expect(clippy::cast_possible_truncation, reason = "one or two kinds")]
                seed: seed_of(id, index as u32),
            });
        }
    }
    // Motes in a house's room with a window, which the sun's beams show
    // them in, and in a station's grow room alone, under its grow lights. A
    // station room's viewport lets in no sun, and motes there read as stars
    // on dark metal.
    let lit = fixtures(instances, spaces);
    let rooms_of = |kinds: &[FixtureKind]| -> HashSet<usize> {
        lit.iter()
            .filter(|fixture| kinds.contains(&fixture.kind))
            .map(|fixture| fixture.room)
            .collect()
    };
    let windowed = rooms_of(&[FixtureKind::Window]);
    let station = rooms_of(&[
        FixtureKind::Strip,
        FixtureKind::Panel,
        FixtureKind::Glow,
        FixtureKind::Guide,
        FixtureKind::Grow,
    ]);
    let grown = rooms_of(&[FixtureKind::Grow]);
    let mut dusty: Vec<usize> = windowed
        .difference(&station)
        .chain(grown.iter())
        .copied()
        .collect();
    dusty.sort_unstable();
    for index in dusty {
        let room = &rooms[index];
        let grow = grown.contains(&index);
        #[expect(clippy::cast_possible_truncation, reason = "metres")]
        let size = Vec3::new(
            room.size[0] as f32,
            if grow {
                (room.size[1] as f32).min(GROW_MOTES_TOP)
            } else {
                room.size[1] as f32
            },
            room.size[2] as f32,
        );
        let extent = (size - Vec3::splat(2.0 * MOTE_MARGIN)).max(Vec3::splat(0.1));
        let rotation = room.pose.rotation.as_quat();
        out.push(Effect {
            kind: if grow {
                EffectKind::GrowMotes
            } else {
                EffectKind::Motes
            },
            room: Some(index),
            at: room.pose.transform_point((size * 0.5).as_dvec3()).as_vec3(),
            aim: level(rotation, Vec3::Z),
            extent,
            seed: seed_of(&room.id, 7),
        });
    }
    out
}

/// A linear colour at `scale` of `rgb`, with `alpha`.
fn colour(rgb: [f32; 3], scale: f32, alpha: f32) -> LinearRgba {
    LinearRgba::new(rgb[0] * scale, rgb[1] * scale, rgb[2] * scale, alpha)
}

/// A blackbody's colour at 1900 K, linear RGB with its brightest channel 1.
const K1900: [f32; 3] = [1.0, 0.227, 0.0];
/// At 1800 K.
const K1800: [f32; 3] = [1.0, 0.209, 0.0];
/// A flame's colour where it is born, hottest: a yellow orange.
const FLAME_CORE: [f32; 3] = [1.0, 0.36, 0.015];
/// The flame's colour as it dies: a deep red.
const EMBER_RED: [f32; 3] = [0.55, 0.035, 0.0];
/// A flame's glow, cd/m² per unit of colour. Flames are alpha-blended, so
/// a dozen of them deep is no brighter than one; added, the heart of the fire
/// was a white blob. At 270 a flame is under white in every look by night:
/// `soft` and `heavy` draw anything brighter pale, as their tonemappers do,
/// and at 800 the flames there were cream. Dim, a thin flame is the colour
/// of the wall behind it, so the hearth's are many and stand over one
/// another until the fire has a body.
const HEARTH_GLOW: f32 = 270.0;
/// Smoke's colour, a brownish grey.
const SMOKE: [f32; 3] = [0.17, 0.155, 0.14];
/// Puffs a chimney makes a second when dry; twice as many in a full storm.
const SMOKE_RATE: f32 = 6.0;
/// The sky's fill on smoke by day, cd/m² per unit of colour.
const SMOKE_FILL: f32 = 2000.0;
/// Steam's colour, a cool white.
const STEAM: [f32; 3] = [0.82, 0.85, 0.88];
/// Mist's colour, cooler and greener than steam: water over plants.
const MIST: [f32; 3] = [0.70, 0.82, 0.86];
/// A station room's fill on steam and mist, cd/m² per unit of colour: the
/// light off the walls round it, so a plume between the strips' pools does
/// not go black.
const STEAM_FILL: f32 = 9.0;
/// Puffs a steam vent makes a second: a slow leak. The airlock's cycle
/// raises its own puffs in the play layer.
pub const STEAM_RATE: f32 = 14.0;
/// What a grow light's light on a mote is multiplied by: a grow room's dust
/// shows under its bars, as a house's shows in a sunbeam.
pub const GROW_MOTE_LAMPS: f32 = 1.2;

/// What `kind` makes, born over `extent`, before the look and the hour.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the presets, one table")]
pub fn preset(kind: EffectKind, extent: Vec3) -> AshlarEffect {
    let bed = SpawnShape::Box {
        half: Vec3::new(extent.x * 0.5, 0.01, extent.z * 0.5),
    };
    match kind {
        EffectKind::HearthFlame => AshlarEffect {
            rate: 170.0,
            lifetime: [0.3, 0.6],
            prewarm: 1.0,
            // The flames crowd the middle of the bed.
            shape: SpawnShape::Box {
                half: Vec3::new(extent.x * 0.35, 0.01, extent.z * 0.35),
            },
            direction: Vec3::Y,
            spread: 0.3,
            speed: [0.3, 0.5],
            acceleration: Vec3::new(0.0, 1.2, 0.0),
            turbulence: [0.8, 0.08],
            size: [0.15, 0.05],
            size_jitter: 0.4,
            colour: [colour(FLAME_CORE, 1.0, 1.0), colour(EMBER_RED, 1.0, 0.8)],
            emissive: HEARTH_GLOW,
            fade: [0.1, 0.4],
            sprite: ParticleSprite::Flame,
            blend: ParticleBlend::Alpha,
            light: ParticleLight::UNLIT,
            soft: 0.04,
            bounds: 0.6,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::HearthEmbers => AshlarEffect {
            rate: 5.0,
            lifetime: [1.5, 3.0],
            prewarm: 3.0,
            shape: bed,
            direction: Vec3::Y,
            spread: 0.6,
            speed: [0.6, 1.0],
            acceleration: Vec3::new(0.0, -0.5, 0.0),
            drag: 0.3,
            turbulence: [0.5, 0.3],
            size: [0.008, 0.006],
            size_jitter: 0.3,
            colour: [colour(K1800, 1.0, 1.0), colour(EMBER_RED, 1.0, 1.0)],
            emissive: 4000.0,
            fade: [0.05, 0.5],
            sprite: ParticleSprite::Soft,
            blend: ParticleBlend::Add,
            light: ParticleLight::UNLIT,
            soft: 0.0,
            bounds: 2.0,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::RangeFlame => AshlarEffect {
            rate: 40.0,
            lifetime: [0.3, 0.5],
            prewarm: 1.0,
            shape: SpawnShape::Box {
                half: Vec3::new(extent.x * 0.5, 0.01, extent.z * 0.5),
            },
            direction: Vec3::Y,
            spread: 0.3,
            speed: [0.2, 0.35],
            acceleration: Vec3::new(0.0, 1.2, 0.0),
            turbulence: [0.3, 0.1],
            size: [0.08, 0.03],
            size_jitter: 0.3,
            colour: [colour(FLAME_CORE, 1.0, 1.0), colour(EMBER_RED, 1.0, 0.8)],
            emissive: HEARTH_GLOW,
            fade: [0.1, 0.4],
            sprite: ParticleSprite::Flame,
            blend: ParticleBlend::Alpha,
            light: ParticleLight::UNLIT,
            soft: 0.01,
            bounds: 0.4,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::CandleFlame => AshlarEffect {
            rate: 30.0,
            lifetime: [0.12, 0.18],
            prewarm: 0.5,
            shape: SpawnShape::Point,
            direction: Vec3::Y,
            spread: 0.0,
            speed: [0.15, 0.15],
            size: [0.012, 0.008],
            size_jitter: 0.1,
            colour: [colour(K1900, 1.0, 1.0), colour(K1900, 1.0, 1.0)],
            emissive: 1500.0,
            fade: [0.2, 0.3],
            sprite: ParticleSprite::Flame,
            blend: ParticleBlend::Add,
            light: ParticleLight::UNLIT,
            soft: 0.0,
            bounds: 0.1,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::ChimneySmoke => AshlarEffect {
            rate: SMOKE_RATE,
            lifetime: [5.0, 8.0],
            // Room for a storm's double rate, so the ring keeps its size as
            // the storm comes in and the plume is not hung again.
            capacity: 110,
            prewarm: 8.0,
            shape: SpawnShape::Disc {
                radius: extent.x * 0.5,
            },
            direction: Vec3::Y,
            spread: 0.2,
            speed: [0.8, 1.2],
            acceleration: Vec3::new(0.0, 0.5, 0.0),
            drag: 0.4,
            wind: 1.0,
            turbulence: [0.4, 1.5],
            size: [0.4, 2.4],
            size_jitter: 0.25,
            colour: [colour(SMOKE, 1.0, 0.55), colour(SMOKE, 1.0, 0.0)],
            emissive: 0.0,
            fade: [0.08, 0.3],
            sprite: ParticleSprite::Puff,
            blend: ParticleBlend::Alpha,
            light: ParticleLight {
                sun: 1.0,
                lamps: 1.0,
                ambient: LinearRgba::rgb(SMOKE_FILL, SMOKE_FILL, SMOKE_FILL),
            },
            soft: 0.5,
            bounds: 12.0,
        },
        EffectKind::Steam => AshlarEffect {
            rate: STEAM_RATE,
            lifetime: [1.2, 2.0],
            prewarm: 2.0,
            shape: SpawnShape::Point,
            // Out of the nozzle, level, and buoyant: it slows in a hand and
            // rises about 0.6 m before it is gone.
            direction: Vec3::Z,
            spread: 0.18,
            speed: [0.7, 1.0],
            acceleration: Vec3::new(0.0, 0.55, 0.0),
            drag: 1.6,
            wind: 0.0,
            turbulence: [0.25, 0.3],
            size: [0.05, 0.42],
            size_jitter: 0.3,
            colour: [colour(STEAM, 1.0, 0.55), colour(STEAM, 1.0, 0.0)],
            emissive: 0.0,
            fade: [0.06, 0.5],
            sprite: ParticleSprite::Puff,
            blend: ParticleBlend::Alpha,
            light: ParticleLight {
                sun: 0.0,
                lamps: 1.0,
                ambient: LinearRgba::rgb(STEAM_FILL, STEAM_FILL, STEAM_FILL),
            },
            soft: 0.15,
            bounds: 1.2,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::Spray => {
            let mist = preset(EffectKind::Mist, extent);
            AshlarEffect {
                rate: 110.0,
                lifetime: [1.0, 2.8],
                prewarm: 2.8,
                direction: Vec3::Y,
                spread: 1.1,
                speed: [0.3, 1.5],
                acceleration: Vec3::new(0.0, -0.3, 0.0),
                wind: 0.6,
                size: [0.45, 1.5],
                colour: [colour(MIST, 1.0, 0.16), colour(MIST, 1.0, 0.0)],
                // It comes out of the water and not out of a box: a puff
                // is a third of its life becoming visible.
                fade: [0.35, 0.5],
                soft: 0.6,
                light: ParticleLight {
                    sun: 1.0,
                    ..mist.light
                },
                ..mist
            }
        }
        EffectKind::Mist => AshlarEffect {
            rate: 40.0,
            lifetime: [4.0, 7.0],
            prewarm: 7.0,
            shape: SpawnShape::Box {
                half: Vec3::new(extent.x * 0.5, 0.01, extent.z * 0.5),
            },
            // Down out of the nozzles, slow, and heavier than the air: it
            // falls to the tiers and spreads over them.
            direction: Vec3::NEG_Y,
            spread: 0.5,
            speed: [0.08, 0.18],
            acceleration: Vec3::new(0.0, -0.06, 0.0),
            drag: 0.9,
            wind: 0.0,
            turbulence: [0.06, 0.6],
            size: [0.12, 0.9],
            size_jitter: 0.35,
            colour: [colour(MIST, 1.0, 0.4), colour(MIST, 1.0, 0.0)],
            emissive: 0.0,
            fade: [0.15, 0.5],
            sprite: ParticleSprite::Puff,
            blend: ParticleBlend::Alpha,
            light: ParticleLight {
                sun: 0.0,
                lamps: 1.0,
                ambient: LinearRgba::rgb(STEAM_FILL, STEAM_FILL, STEAM_FILL),
            },
            soft: 0.3,
            bounds: 2.5,
            ..AshlarEffect::DEFAULT
        },
        EffectKind::GrowMotes => AshlarEffect {
            light: ParticleLight {
                sun: 0.0,
                lamps: GROW_MOTE_LAMPS,
                ambient: LinearRgba::NONE,
            },
            colour: [
                LinearRgba::new(0.42, 0.46, 0.36, 1.0),
                LinearRgba::new(0.42, 0.46, 0.36, 1.0),
            ],
            ..preset(EffectKind::Motes, extent)
        },
        EffectKind::Motes => {
            let volume = (extent.x * extent.y * extent.z).max(0.0);
            AshlarEffect {
                // As many born a second as die, at a mean life of 9 s: short
                // enough that a still's six settled seconds fill the room.
                rate: MOTES_PER_CUBIC_METRE * volume / 9.0,
                lifetime: [6.0, 12.0],
                prewarm: 12.0,
                shape: SpawnShape::Box { half: extent * 0.5 },
                direction: Vec3::Y,
                spread: std::f32::consts::PI,
                speed: [0.0, 0.02],
                drag: 0.5,
                turbulence: [0.03, 0.5],
                size: [0.009, 0.009],
                size_jitter: 0.5,
                colour: [
                    LinearRgba::new(0.5, 0.46, 0.4, 1.0),
                    LinearRgba::new(0.5, 0.46, 0.4, 1.0),
                ],
                emissive: 0.0,
                fade: [0.1, 0.1],
                sprite: ParticleSprite::Soft,
                blend: ParticleBlend::Add,
                // A mote glints in the sun, far brighter than a wall would
                // be, and is only a trace under a lamp: dust shows in the
                // beam and is faint out of it.
                light: ParticleLight {
                    sun: MOTE_SUN,
                    lamps: MOTE_LAMPS,
                    ambient: LinearRgba::NONE,
                },
                soft: 0.0,
                bounds: extent.length() * 0.5,
                ..AshlarEffect::DEFAULT
            }
        }
    }
}

/// The sky's fill on smoke, cd/m² per unit of colour: daylight, a trace by
/// night, half of it in a full storm.
fn smoke_fill(night: f32, storm: f32) -> f32 {
    mix(SMOKE_FILL, 6.0, night.clamp(0.0, 1.0)) * mix(1.0, 0.5, storm.clamp(0.0, 1.0))
}

/// The game's emitter for `effect` in `look` at a night factor of `night`
/// and `storm` of the way into a storm.
///
/// A look multiplies the motes into the effect's own rate, so its ring is
/// sized for them. A candle's rate is 0 by day: it goes out, and its last
/// flames burn down. Smoke takes the sky's fill by the hour.
#[must_use]
pub fn emitter(effect: &Effect, look: &AirLook, night: f32, storm: f32) -> AshlarEmitter {
    let mut made = preset(effect.kind, effect.extent);
    let mut rate = 1.0;
    let (draw, sim) = match effect.kind {
        EffectKind::ChimneySmoke => {
            let fill = smoke_fill(night, storm);
            made.light.ambient = LinearRgba::rgb(fill, fill, fill);
            // A gale tears a plume thin; more puffs keep it a plume.
            made.rate = SMOKE_RATE * (1.0 + storm.clamp(0.0, 1.0));
            (300.0, 320.0)
        }
        EffectKind::Spray => {
            // Spray is lit by the sky as smoke is, so under a storm's
            // cloud or at dusk it is no darker than the water it rose from.
            let fill = 0.8 * smoke_fill(night, storm);
            made.light.ambient = LinearRgba::rgb(fill, fill, fill);
            (60.0, 70.0)
        }
        EffectKind::Motes | EffectKind::GrowMotes => {
            // A large room holds fewer a cubic metre: one emitter's ring is
            // at most `MAX_EMITTER_CAPACITY` slots.
            #[expect(clippy::cast_precision_loss, reason = "a few thousand slots")]
            let most = (MAX_EMITTER_CAPACITY - 2) as f32
                / (1.1 * made.lifetime[1] + 2.0 * AshlarClock::STEP_SECONDS);
            made.rate = (made.rate * look.motes.max(0.0)).min(most);
            (30.0, 40.0)
        }
        EffectKind::CandleFlame => {
            if night < 0.5 {
                rate = 0.0;
            }
            (20.0, 25.0)
        }
        _ => (40.0, 50.0),
    };
    AshlarEmitter::new(made, effect.seed)
        .with_rate(rate)
        .with_distances(draw, sim)
}

/// Whether the air is drawn: `--air off` turns it off for an A/B.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirOn(pub bool);

impl Default for AirOn {
    fn default() -> Self {
        Self(true)
    }
}

/// One effect's emitter, a child of its building's root, or of nothing for
/// one placed by hand.
#[derive(Component, Clone, Debug)]
pub struct AirEffect {
    /// The root it hangs under.
    pub root: Option<Entity>,
    /// What it is, in the root's frame.
    pub effect: Effect,
    /// The room it is in.
    pub room: Option<Room>,
}

/// On a building root whose effects are hung: its rooms' motes, by room id,
/// which [`place_motes`] hangs when the camera is in or sees the room.
#[derive(Component, Clone, Debug, Default)]
pub struct RoomMotes(pub Vec<(String, Effect)>);

/// On a mote emitter: the room it fills.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MotesIn {
    /// The root.
    pub root: Entity,
    /// The room's id.
    pub room: String,
}

/// On the keep's smoke, hung by hand.
#[derive(Component, Clone, Copy, Debug)]
pub struct KeepSmoke;

/// The emitter's transform for `effect`, in its root's frame.
fn placed(effect: &Effect) -> Transform {
    let yaw = effect.aim.x.atan2(effect.aim.z);
    Transform::from_translation(effect.at).with_rotation(Quat::from_rotation_y(yaw))
}

/// Registers the effects, the motes and the haze.
pub fn plugin(app: &mut App) {
    app.init_resource::<AirOn>().add_systems(
        PostUpdate,
        (hang_effects, place_motes, drive_effects, drive_haze, rain)
            .chain()
            .after(rank_lights)
            .after(adapt_exposure),
    );
}

/// The storm's rain: one emitter that follows the camera.
#[derive(Component, Clone, Copy, Debug)]
pub struct Rain;

/// The box the rain is born in, in the camera's own level frame: how high
/// over the eye, how far ahead of it its middle is, and half its width and
/// half its depth, metres. It stands ahead of the camera and starts two
/// metres from the lens, so the particles are spent where they are seen and
/// none falls fat across the lens.
pub const RAIN_BOX: [f32; 4] = [6.0, 7.5, 6.5, 5.5];

/// Rain in the full storm: thin cool streaks falling at about nine metres a
/// second and leaning with the wind, lit a little by the lamps they pass.
#[must_use]
pub fn rain_effect() -> AshlarEffect {
    AshlarEffect {
        rate: 3200.0,
        lifetime: [0.95, 1.1],
        prewarm: 1.2,
        shape: SpawnShape::Box {
            half: Vec3::new(RAIN_BOX[2], 0.6, RAIN_BOX[3]),
        },
        direction: Vec3::NEG_Y,
        spread: 0.03,
        speed: [8.5, 10.0],
        acceleration: Vec3::ZERO,
        // A drop keeps its fall: a strong drag eased it to the wind and it
        // never reached the ground.
        drag: 0.25,
        wind: 1.0,
        turbulence: [0.0, 1.0],
        // A streak is eight times as long as it is wide: 11 cm of fall, and
        // its soft edge leaves a core a few millimetres across.
        size: [0.014, 0.014],
        size_jitter: 0.3,
        colour: [
            colour([0.55, 0.68, 0.9], 1.0, 0.45),
            colour([0.55, 0.68, 0.9], 1.0, 0.45),
        ],
        emissive: 0.0,
        fade: [0.05, 0.1],
        sprite: ParticleSprite::Streak,
        blend: ParticleBlend::Alpha,
        light: ParticleLight {
            // A little of a lamp's light, so a streak under one is never
            // brighter than the lamp's pool on the ground; the sky's cool
            // fill otherwise.
            sun: 0.6,
            lamps: 0.18,
            ambient: LinearRgba::rgb(12.0, 16.0, 24.0),
        },
        soft: 0.0,
        bounds: RAIN_BOX[2] + RAIN_BOX[3] + 2.0,
        ..AshlarEffect::DEFAULT
    }
}

/// Keep the rain over the camera and as heavy as the storm: none in the
/// station, none while the camera is in a room, a third of it on the
/// handheld tier, and none with the air off.
#[allow(clippy::too_many_arguments, reason = "a Bevy system's inputs")]
pub fn rain(
    mut commands: Commands,
    (air, quality): (Res<AirOn>, Option<Res<SurfaceQuality>>),
    weather: Option<Res<Weather>>,
    place: Option<Res<Place>>,
    indoors: Option<Res<crate::lights::Indoors>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    mut rains: Query<(&mut AshlarEmitter, &mut Transform), With<Rain>>,
) {
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let eye = camera.translation();
    // The way the camera looks, on the level.
    let ahead = Vec3::new(camera.forward().x, 0.0, camera.forward().z).normalize_or(Vec3::NEG_Z);
    let level = weather.map_or(0.0, |weather| weather.level.clamp(0.0, 1.0));
    let handheld = quality.is_some_and(|quality| *quality == SurfaceQuality::HANDHELD);
    let sheltered = indoors.is_some_and(|indoors| indoors.0);
    let rate = if !air.0 || sheltered || place.as_deref() == Some(&Place::Station) {
        0.0
    } else if handheld {
        level / 3.0
    } else {
        level
    };
    // In 16ths, as the surfaces' wetness is written.
    let rate = (rate * 16.0).round() / 16.0;
    let over = Transform::from_translation(eye + ahead * RAIN_BOX[1] + Vec3::Y * RAIN_BOX[0])
        .looking_to(ahead, Vec3::Y);
    if let Some((mut emitter, mut at)) = rains.iter_mut().next() {
        *at = over;
        if (emitter.rate - rate).abs() > 1e-4 {
            emitter.rate = rate;
        }
    } else if rate > 0.0 {
        commands.spawn((
            Name::new("rain"),
            Rain,
            AshlarEmitter::new(rain_effect(), seed_of("rain", 0))
                .with_rate(rate)
                .with_distances(40.0, 60.0),
            over,
            Visibility::Inherited,
        ));
    }
}

/// The night factor and storm level now in `place`, noon and dry without a
/// clock or weather.
fn hour_and_storm(
    day: Option<&DayCycle>,
    weather: Option<&Weather>,
    place: Option<&Place>,
) -> (f32, f32) {
    (
        night_at(
            place.copied().unwrap_or_default(),
            day.map_or(12.0, |day| day.hour),
        ),
        weather.map_or(0.0, |weather| weather.level.clamp(0.0, 1.0)),
    )
}

/// Hang the effects of every root that has spawned: smoke under any root,
/// fires and candles under near ones, and the rooms' motes kept on the root
/// for [`place_motes`]. A root whose spaces change loses its old effects
/// first; one whose cooked file has not loaded is tried again next frame.
/// With the air off, every effect goes.
#[allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "a Bevy query names what it reads"
)]
pub fn hang_effects(
    mut commands: Commands,
    air: Res<AirOn>,
    looks: Option<Res<Looks>>,
    buildings: Option<Res<Assets<BakedBuildingAsset>>>,
    roots: Query<
        (
            Entity,
            Option<Ref<AshlarSpaces>>,
            Option<&AshlarBuilding>,
            Option<&RoomFurniture>,
            Option<&Children>,
            Has<EffectsHung>,
            Has<AshlarSpawnBeyond>,
        ),
        Or<(With<AshlarBuilding>, With<RoomFurniture>)>,
    >,
    effects_now: Query<Entity, With<AirEffect>>,
    keep: Query<(), With<KeepSmoke>>,
    hung: Query<Entity, With<EffectsHung>>,
    place: Option<Res<Place>>,
) {
    if !air.0 {
        for entity in &effects_now {
            commands.entity(entity).despawn();
        }
        for root in &hung {
            commands.entity(root).remove::<(EffectsHung, RoomMotes)>();
        }
        return;
    }
    let look = looks.map_or(AirLook::SOFT, |looks| looks.look().air);
    // The keep's smoke is the settlement's.
    let city = place.as_deref() == Some(&Place::Metropolis);
    let settlement = place.is_none_or(|place| *place == Place::Settlement);
    if settlement && keep.is_empty() {
        let effect = Effect {
            kind: EffectKind::ChimneySmoke,
            room: None,
            at: Vec3::from_array(KEEP_CHIMNEY),
            aim: Vec3::Z,
            extent: Vec3::new(0.5, 0.0, 0.5),
            seed: seed_of("keep:chimney", 0),
        };
        commands.spawn((
            Name::new("keep smoke"),
            KeepSmoke,
            AirEffect {
                root: None,
                effect,
                room: None,
            },
            emitter(&effect, &look, 0.0, 0.0),
            placed(&effect),
        ));
    }
    let empty = AshlarSpaces::default();
    for (root, spaces, building, furniture, children, done, far) in &roots {
        if done && !spaces.as_ref().is_some_and(Ref::is_changed) {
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
            if effects_now.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        let spaces: &AshlarSpaces = spaces.as_deref().unwrap_or(&empty);
        // A city block's rooms are the ones a walker reaches.
        let walked = city.then(|| crate::city::walked(spaces));
        let spaces = walked.as_ref().unwrap_or(spaces);
        let mut motes = Vec::new();
        for effect in effects(instances, spaces) {
            let room = effect.room.map(|index| spaces.rooms[index].clone());
            match effect.kind {
                EffectKind::Motes | EffectKind::GrowMotes => {
                    if !far && let Some(room) = room {
                        motes.push((room.id, effect));
                    }
                    continue;
                }
                EffectKind::ChimneySmoke => {}
                _ if far => continue,
                _ => {}
            }
            commands.spawn((
                Name::new(format!("{:?}", effect.kind)),
                AirEffect {
                    root: Some(root),
                    effect,
                    room,
                },
                emitter(&effect, &look, 0.0, 0.0),
                placed(&effect),
                ChildOf(root),
            ));
        }
        commands
            .entity(root)
            .insert((EffectsHung, RoomMotes(motes)));
    }
}

/// On a building root whose effects are hung.
#[derive(Component, Clone, Copy, Debug)]
pub struct EffectsHung;

/// The most rooms motes fill at once.
pub const MOTE_ROOMS: usize = 2;

/// Keep motes in the camera's room and the nearest room it sees in the same
/// house, and in no other: none while it is outdoors, or in a look with no
/// motes.
#[allow(clippy::too_many_arguments, reason = "a Bevy system's inputs")]
pub fn place_motes(
    mut commands: Commands,
    air: Res<AirOn>,
    looks: Option<Res<Looks>>,
    sight: Option<Res<RoomSight>>,
    cameras: Query<&GlobalTransform, With<SliceCamera>>,
    roots: Query<(&GlobalTransform, &RoomMotes, Option<&AshlarSpaces>)>,
    motes: Query<(Entity, &MotesIn)>,
) {
    let look = looks.map_or(AirLook::SOFT, |looks| looks.look().air);
    let mut wanted: Vec<(Entity, String, Effect, Option<Room>)> = Vec::new();
    if air.0
        && look.motes > 0.0
        && let Some(sight) = sight.as_deref()
        && let Some((root, here, floor)) = &sight.within
        && let Ok((placed_at, rooms, spaces)) = roots.get(*root)
    {
        let room_named = |id: &str| {
            spaces.and_then(|spaces| spaces.rooms.iter().find(|room| room.id == id).cloned())
        };
        if let Some((id, effect)) = rooms.0.iter().find(|(id, _)| id == here) {
            wanted.push((*root, id.clone(), *effect, room_named(id)));
        }
        let eye = cameras
            .iter()
            .next()
            .map_or(Vec3::ZERO, GlobalTransform::translation);
        let mut seen: Vec<(f32, &String, &Effect)> = rooms
            .0
            .iter()
            .filter(|(id, _)| {
                id != here
                    && sight.seen.get(root).is_some_and(|seen| seen.contains(id))
                    && room_named(id)
                        .is_some_and(|room| (room.pose.translation.y - floor).abs() <= 1.0)
            })
            .map(|(id, effect)| {
                (
                    placed_at.transform_point(effect.at).distance(eye),
                    id,
                    effect,
                )
            })
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)));
        for (_, id, effect) in seen {
            if wanted.len() >= MOTE_ROOMS {
                break;
            }
            wanted.push((*root, id.clone(), *effect, room_named(id)));
        }
    }
    let mut have: HashMap<(Entity, String), Entity> = HashMap::new();
    for (entity, held) in &motes {
        let keep = wanted
            .iter()
            .any(|(root, id, ..)| *root == held.root && *id == held.room);
        if keep {
            have.insert((held.root, held.room.clone()), entity);
        } else {
            commands.entity(entity).despawn();
        }
    }
    for (root, id, effect, room) in wanted {
        if have.contains_key(&(root, id.clone())) {
            continue;
        }
        commands.spawn((
            Name::new(format!("motes {id}")),
            MotesIn { root, room: id },
            AirEffect {
                root: Some(root),
                effect,
                room,
            },
            emitter(&effect, &look, 0.0, 0.0),
            placed(&effect),
            ChildOf(root),
        ));
    }
}

/// The fill a fall's spray takes under a roof, cd/m²: a station room's
/// bounce. Out of doors the sky fills it; under the arboretum's dome there
/// is no sky's fill, and at the sky's it stood as a white cloud over the
/// pool.
pub const ROOFED_SPRAY_FILL: f32 = 6.0;
/// How much of the lamps' light a fall's spray takes under a roof: the grow
/// lamp over the arboretum's pool lit it as the sun lights a fall at noon.
pub const ROOFED_SPRAY_LAMPS: f32 = 0.8;

/// `emitter`, a fall's spray, under a roof: the fill a room has and not
/// the sky's, and most of the lamps' light.
pub fn under_roof(emitter: &mut AshlarEmitter) {
    let fill = ROOFED_SPRAY_FILL;
    emitter.effect.light.ambient = LinearRgba::rgb(fill, fill, fill);
    emitter.effect.light.lamps = ROOFED_SPRAY_LAMPS;
    emitter.rate = 1.0;
}

/// Each effect's emitter for the look, the hour and the storm, and hidden
/// in a room the portals hide.
#[allow(clippy::type_complexity, reason = "a Bevy query")]
pub fn drive_effects(
    looks: Option<Res<Looks>>,
    day: Option<Res<DayCycle>>,
    weather: Option<Res<Weather>>,
    sight: Option<Res<RoomSight>>,
    mut effects: Query<(&AirEffect, &mut AshlarEmitter, &mut Visibility)>,
    place: Option<Res<Place>>,
) {
    let look = looks.map_or(AirLook::SOFT, |looks| looks.look().air);
    let (dark, storm) = hour_and_storm(day.as_deref(), weather.as_deref(), place.as_deref());
    // In 32nds, so a turning day does not rewrite the emitters every frame.
    let dark = (dark * 32.0).round() / 32.0;
    let storm = (storm * 32.0).round() / 32.0;
    let roofed = place.as_deref() == Some(&Place::Station);
    for (air, mut emitting, mut visibility) in &mut effects {
        let mut wanted = emitter(&air.effect, &look, dark, storm);
        if roofed && air.effect.kind == EffectKind::Spray {
            under_roof(&mut wanted);
        }
        if *emitting != wanted {
            *emitting = wanted;
        }
        let hidden = match (air.root, &air.room, sight.as_deref()) {
            (Some(owner), Some(place), Some(sight)) => sight.hides(owner, place),
            _ => false,
        };
        visibility.set_if_neq(if hidden {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

/// The box of a house's rooms in its own frame, centre and half-size: every
/// room's box, and [`HAZE_WALL`] more each way. `None` for a house with no
/// room.
#[must_use]
pub fn house_box(spaces: &AshlarSpaces) -> Option<(Vec3, Vec3)> {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for room in &spaces.rooms {
        for corner in 0..8_u8 {
            let pick = |bit: u8, axis: usize| {
                if corner & bit == 0 {
                    0.0
                } else {
                    room.size[axis]
                }
            };
            let at = room
                .pose
                .transform_point(bevy::math::DVec3::new(pick(1, 0), pick(2, 1), pick(4, 2)))
                .as_vec3();
            low = low.min(at);
            high = high.max(at);
        }
    }
    (low.x <= high.x).then(|| {
        (
            (low + high) * 0.5,
            (high - low) * 0.5 + Vec3::splat(HAZE_WALL),
        )
    })
}

/// How far `point`, in a box's own frame, is from the box of `half` about
/// `centre`; 0 inside it.
fn outside(point: Vec3, centre: Vec3, half: Vec3) -> f32 {
    ((point - centre).abs() - half).max(Vec3::ZERO).length()
}

/// The camera's haze for the look, the hour and the storm, and the box it
/// is in: the rooms of the house the camera stands in, or of the house
/// nearest it within [`HAZE_HOUSE_RANGE`]. Where no house is that near the
/// haze is the street's, round the camera, and every look's street has none.
/// With the air off, or on the handheld tier (`SurfaceQuality::HANDHELD`),
/// the camera has none.
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a Bevy system's inputs"
)]
pub fn drive_haze(
    mut commands: Commands,
    (air, quality): (Res<AirOn>, Option<Res<SurfaceQuality>>),
    looks: Option<Res<Looks>>,
    day: Option<Res<DayCycle>>,
    weather: Option<Res<Weather>>,
    sight: Option<Res<RoomSight>>,
    roots: Query<(Entity, &GlobalTransform, &AshlarSpaces)>,
    mut cameras: Query<
        (
            Entity,
            &GlobalTransform,
            Option<&mut AshlarHaze>,
            Option<&mut AshlarHazeBox>,
        ),
        With<SliceCamera>,
    >,
    place: Option<Res<Place>>,
    indoors: Option<Res<crate::lights::Indoors>>,
) {
    let handheld = quality.is_some_and(|quality| *quality == SurfaceQuality::HANDHELD);
    if !air.0 || handheld {
        for (camera, _, haze, _) in &mut cameras {
            if haze.is_some() {
                commands
                    .entity(camera)
                    .remove::<(AshlarHaze, AshlarHazeBox)>();
            }
        }
        return;
    }
    let look = looks.map_or(AirLook::SOFT, |looks| looks.look().air);
    let (dark, storm) = hour_and_storm(day.as_deref(), weather.as_deref(), place.as_deref());
    let within = sight
        .as_deref()
        .and_then(|sight| sight.within.as_ref())
        .map(|(root, ..)| *root);
    for (camera, at, haze, placed) in &mut cameras {
        let eye = at.translation();
        // The house the camera is in, else the nearest in range.
        let house = roots
            .iter()
            .filter_map(|(root, pose, spaces)| {
                let (centre, half) = house_box(spaces)?;
                let gap = outside(pose.affine().inverse().transform_point3(eye), centre, half);
                let gap = if within == Some(root) { -1.0 } else { gap };
                (gap <= HAZE_HOUSE_RANGE).then(|| {
                    let frame = pose.compute_transform();
                    let filled = Transform {
                        translation: frame.transform_point(centre),
                        rotation: frame.rotation,
                        scale: half * 2.0,
                    };
                    (gap, root, filled)
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, _, filled)| AshlarHazeBox(filled));
        // Outside the station's hull is vacuum: no haze.
        let outside = indoors.as_deref().is_some_and(|indoors| !indoors.0);
        // A city block's box is its towers and the streets between them, so
        // the nearest "house" would fill the whole canyon with a room's haze,
        // and a street lamp's two million lumens in it paint the frame one
        // colour. The metropolis has no haze.
        let city = place.as_deref() == Some(&Place::Metropolis);
        let house = house.filter(|_| !city);
        let wanted = if city || (place.as_deref() == Some(&Place::Station) && outside) {
            AshlarHaze::OFF
        } else if place.as_deref() == Some(&Place::Station) {
            station_haze(&look)
        } else {
            haze_for(&look, dark, storm, if house.is_some() { 1.0 } else { 0.0 })
        };
        match haze {
            Some(mut haze) => {
                if *haze != wanted {
                    *haze = wanted;
                }
            }
            None => {
                commands.entity(camera).insert(wanted);
            }
        }
        match (house, placed) {
            (Some(house), Some(mut placed)) => {
                if *placed != house {
                    *placed = house;
                }
            }
            (Some(house), None) => {
                commands.entity(camera).insert(house);
            }
            (None, Some(_)) => {
                commands.entity(camera).remove::<AshlarHazeBox>();
            }
            (None, None) => {}
        }
    }
}
