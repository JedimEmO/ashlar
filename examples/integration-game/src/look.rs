//! The look: what the camera and the room lights do to the picture.
//!
//! A [`Look`] is the tonemapper, the colour grade, the bloom by day and by
//! night, the film's grain and vignette, how thick the mist is, how much the
//! sky lights the world, the light that has bounced round a room, the room
//! lights' own [`LampLook`], and the [`AirLook`]: the haze the sun's beams
//! and the shadowed lamps' cones show in, and the motes in them. The slice
//! carries four, in the order `F4` steps through them:
//!
//! - `plain`: the slice's old camera and lamp colours, with the faults fixed.
//! - `soft`, the default: warm lamps in pools, rooms that fall off into
//!   brown corners, a halo round what is bright, mist down the street, haze
//!   in the houses and a trace of grain.
//! - `heavy`: `soft` pushed further on `AgX`: darker rooms and a thicker
//!   haze by night, with the street's colour kept by day.
//! - `paint`: `soft`'s light and colour, laid on in oil paint by
//!   [`AshlarOilPaint`] over the lit frame, with no depth of field. The
//!   world and its materials are the same; only the camera paints it.
//!
//! Each look also carries a [`LensLook`]: the camera's temporal resolve and
//! depth of field, how soft the sun's and the lamps' shadows are, and the
//! fringe and the bloom's stretch. On the handheld tier the lens is off and
//! FXAA smooths the edges instead.
//!
//! Every look draws the same world. What a surface looks like is content and
//! lives in `integration-content`; a look only changes how the camera sees it
//! and how the lamps shine.
//!
//! The material uniforms are rewritten whenever [`AshlarInteriorLight`]
//! changes, so the indoor light is written in 32nds of the night and of the
//! storm and at most four times a second, as the weather is.
use ashlar_bevy::{
    environment::AshlarSoftShadow,
    film::{AshlarDepthOfField, AshlarLens},
    paint::{AshlarOilPaint, AshlarOutline, AshlarPaintMode, AshlarTiltShift},
    prelude::{
        AshlarAtmosphere, AshlarFilm, AshlarInteriorLight, AshlarWetness, AtmosphereCamera,
        AtmosphereKeyLight, SurfaceQuality,
    },
};
use bevy::{
    anti_alias::fxaa::Fxaa,
    core_pipeline::tonemapping::Tonemapping,
    post_process::bloom::Bloom,
    prelude::*,
    render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection},
};

use crate::{
    LensParts, SliceCamera,
    air::AirLook,
    lights::{LampLook, Lamps, SoftLamps, StationDark, night_at},
    place::Place,
    sky::{self, DayCycle, Weather},
    tier::Tier,
};

/// A blackbody's colour at 4000 K, linear RGB with its brightest channel 1.
pub const K4000: [f32; 3] = [1.0, 0.632, 0.370];
/// At 2700 K.
pub const K2700: [f32; 3] = [1.0, 0.397, 0.095];

/// How far the exposure opens indoors by night in `soft` and in `heavy`,
/// stops: more than their lamps' own [`LampLook::open_ev`] says.
pub const NIGHT_OPEN_EV: [f32; 2] = [1.6, 1.3];

/// One named look: everything the camera and the room lights do to the
/// picture.
#[derive(Clone)]
pub struct Look {
    /// `"plain"`, `"soft"`, `"heavy"` or `"paint"`.
    pub name: &'static str,
    /// The camera's tonemapper.
    pub tonemapping: Tonemapping,
    /// The camera's colour grade.
    pub grade: ColorGrading,
    /// Bloom by day and by night; `None` for none.
    pub bloom: [Option<Bloom>; 2],
    /// Grain and vignette.
    pub film: AshlarFilm,
    /// What the mist's density is multiplied by, by day, by night and in a
    /// full storm.
    pub haze: [f32; 3],
    /// What the sky's environment light is multiplied by. The slice has no
    /// fill light, so this is all the sky gives a face the sun misses.
    pub ibl_gain: f32,
    /// The outdoor `GlobalAmbientLight` at full day, cd/m², and its colour.
    pub ambient: (f32, [f32; 3]),
    /// The indoor bounce by day and by night, cd/m², and its colour.
    pub bounce: [(f32, [f32; 3]); 2],
    /// `AshlarInteriorLight::mapped_room_light` by day and by night.
    pub mapped_room_light: [f32; 2],
    /// How the room lights shine, and how far the exposure opens indoors.
    pub lamps: LampLook,
    /// The haze the light shows in and the dust in it; see [`crate::air`].
    /// Fire and smoke are the world, the same in every look.
    pub air: AirLook,
    /// What the look does with the lens and the shadows.
    pub lens: LensLook,
    /// The paint the camera lays over the frame; none in the photographic looks.
    pub paint: PaintLook,
}

/// The painted frame's passes a look turns on: oil paint, an outline and
/// tilt shift, each off when `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintLook {
    /// The oil-paint filter.
    pub oil: Option<AshlarOilPaint>,
    /// The sketchy outline.
    pub outline: Option<AshlarOutline>,
    /// Tilt shift.
    pub tilt_shift: Option<AshlarTiltShift>,
}

impl PaintLook {
    /// No paint: the frame as the camera takes it.
    pub const NONE: Self = Self {
        oil: None,
        outline: None,
        tilt_shift: None,
    };
}

/// What a look does with the lens and the shadows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensLook {
    /// The camera's lens.
    pub lens: AshlarLens,
    /// The sun's penumbra as a multiple of `SUN_PENUMBRA`; 0 is hard.
    pub sun_softness: f32,
    /// A shadowed spot's radius for its penumbra, metres; `None` is hard.
    pub lamp_radius: Option<f32>,
    /// `Bloom::scale.x`; 1 is round.
    pub bloom_stretch: f32,
}

impl LensLook {
    /// The temporal resolve, the real sun's penumbra, hard lamps and no depth
    /// of field: the baseline of colour and lamps, without the flicker.
    pub const PLAIN: Self = Self {
        lens: AshlarLens::TEMPORAL,
        sun_softness: 1.0,
        lamp_radius: None,
        bloom_stretch: 1.0,
    };

    /// A gentle depth of field, the sun a little softer than the real one,
    /// and lamps with a shade's penumbra.
    pub const SOFT: Self = Self {
        lens: AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006)),
        sun_softness: 1.6,
        lamp_radius: Some(0.06),
        bloom_stretch: 1.0,
    };

    /// `soft` pushed: more blur, softer shadows and a bloom stretched
    /// sideways.
    pub const HEAVY: Self = Self {
        lens: AshlarLens::TEMPORAL.with_depth_of_field(AshlarDepthOfField::new(0.005, 0.012)),
        sun_softness: 2.2,
        lamp_radius: Some(0.09),
        bloom_stretch: 1.25,
    };
}

impl std::fmt::Debug for Look {
    // `ColorGrading` and `Bloom` do not all print, so the look prints what
    // tells one from another.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Look")
            .field("name", &self.name)
            .field("tonemapping", &self.tonemapping)
            .field(
                "bloom",
                &self
                    .bloom
                    .each_ref()
                    .map(|b| b.as_ref().map(|b| b.intensity)),
            )
            .field("film", &self.film)
            .field("haze", &self.haze)
            .field("ibl_gain", &self.ibl_gain)
            .field("ambient", &self.ambient)
            .field("bounce", &self.bounce)
            .finish_non_exhaustive()
    }
}

/// Bloom at `intensity`, otherwise Bevy's `NATURAL`.
fn bloom(intensity: f32) -> Bloom {
    Bloom {
        intensity,
        ..Bloom::NATURAL
    }
}

/// A colour grade from its global values and its three sections' `lift`,
/// `contrast`, `gain` and saturations.
#[allow(
    clippy::too_many_arguments,
    reason = "the grade's numbers, in one place"
)]
fn grade(
    temperature: f32,
    tint: f32,
    post_saturation: f32,
    exposure: f32,
    lift: f32,
    contrast: f32,
    gain: f32,
    saturation: [f32; 3],
) -> ColorGrading {
    let section = ColorGradingSection::default();
    ColorGrading {
        global: ColorGradingGlobal {
            exposure,
            temperature,
            tint,
            post_saturation,
            ..ColorGradingGlobal::default()
        },
        shadows: ColorGradingSection {
            lift,
            saturation: saturation[0],
            ..section
        },
        midtones: ColorGradingSection {
            contrast,
            saturation: saturation[1],
            ..section
        },
        highlights: ColorGradingSection {
            gain,
            saturation: saturation[2],
            ..section
        },
    }
}

impl Look {
    /// The slice's old tone and lamps, with every fault fixed: `AcesFitted`,
    /// no grade, no film, bloom only by night, the haze as the sky makes it.
    #[must_use]
    pub fn plain() -> Self {
        Self {
            name: "plain",
            tonemapping: Tonemapping::AcesFitted,
            grade: ColorGrading::default(),
            bloom: [None, Some(Bloom::NATURAL)],
            film: AshlarFilm::OFF,
            haze: [1.0, 1.0, 1.0],
            ibl_gain: 1.45,
            ambient: (70.0, [1.0; 3]),
            bounce: [(0.0, [1.0; 3]), (0.0, [1.0; 3])],
            mapped_room_light: [0.2, 1.0],
            lamps: LampLook::PLAIN,
            air: AirLook::PLAIN,
            lens: LensLook::PLAIN,
            paint: PaintLook::NONE,
        }
    }

    /// The default: `TonyMcMapface`, a slight warm grade with the black lifted
    /// out of the deepest shadow, a soft halo by day, grain, a vignette, and
    /// haze that takes the far end of the village.
    #[must_use]
    pub fn soft() -> Self {
        Self {
            name: "soft",
            tonemapping: Tonemapping::TonyMcMapface,
            // Bevy's temperature moves only the white point's x, which takes a
            // blue sky to lilac; the tint moves y with it, along the line from
            // daylight to lamplight, so the warming reads as amber.
            grade: grade(
                0.018,
                -0.013,
                0.92,
                0.0,
                0.002,
                0.95,
                0.97,
                [0.92, 0.92, 0.94],
            ),
            bloom: [Some(bloom(0.08)), Some(bloom(0.16))],
            film: AshlarFilm::new(0.022, 1.5, 0.18, 0.55).with_fringe(0.0016),
            haze: [2.2, 1.5, 1.6],
            ibl_gain: 1.35,
            ambient: (60.0, [1.0, 0.96, 0.90]),
            bounce: [(32.0, K4000), (40.0, K2700)],
            mapped_room_light: [0.2, 1.0],
            // A room by night is its lamp and the bounce alone, and at 1 EV
            // open it read black past the lamp's pool; 1.6 lets the walls and
            // the ceiling be made out.
            lamps: LampLook {
                open_ev: [LampLook::SOFT.open_ev[0], NIGHT_OPEN_EV[0]],
                ..LampLook::SOFT
            },
            air: AirLook::SOFT,
            lens: LensLook::SOFT,
            paint: PaintLook::NONE,
        }
    }

    /// `soft` pushed further on `AgX`: darker rooms, a thicker haze by night
    /// and in a storm, more grain, a stronger vignette and a fringe someone
    /// can see at the corners.
    ///
    /// By day outdoors it keeps its colour and contrast. `AgX` greys a bright
    /// scene, so the grade gives back what the old one took away; its
    /// saturation is one number for shadows, midtones and highlights, because
    /// sections that differ draw the edge between them as a hard oval round a
    /// lamp's haze. The day's mist is thinner than `soft`'s; at 3.2 times the
    /// sky's it turned the far view to fog.
    #[must_use]
    pub fn heavy() -> Self {
        Self {
            name: "heavy",
            tonemapping: Tonemapping::AgX,
            grade: grade(
                0.025,
                -0.02,
                0.95,
                -0.15,
                0.004,
                0.97,
                0.96,
                [0.96, 0.96, 0.96],
            ),
            bloom: [Some(bloom(0.14)), Some(bloom(0.24))],
            film: AshlarFilm::new(0.030, 1.5, 0.30, 0.45).with_fringe(0.004),
            haze: [1.6, 2.0, 2.0],
            ibl_gain: 1.20,
            ambient: (50.0, [1.0, 0.93, 0.84]),
            bounce: [(24.0, K4000), (26.0, K2700)],
            mapped_room_light: [0.15, 1.0],
            lamps: LampLook {
                open_ev: [LampLook::HEAVY.open_ev[0], NIGHT_OPEN_EV[1]],
                ..LampLook::HEAVY
            },
            air: AirLook::HEAVY,
            lens: LensLook::HEAVY,
            paint: PaintLook::NONE,
        }
    }

    /// `soft`'s light, colour, lamps and air, painted: the oil-paint filter
    /// over the lit frame, no depth of field for it to smear, and less grain,
    /// since the paint leaves little for grain to sit on.
    #[must_use]
    pub fn paint() -> Self {
        let soft = Self::soft();
        Self {
            name: "paint",
            // The filter averages away the small darks and lights that give a
            // photograph its contrast, so the grade gives some back.
            grade: grade(0.018, -0.013, 1.0, 0.0, 0.0, 1.06, 1.0, [0.96, 1.0, 0.96]),
            bloom: [Some(bloom(0.12)), Some(bloom(0.2))],
            film: AshlarFilm::new(0.012, 1.5, 0.18, 0.55).with_fringe(0.0),
            lens: LensLook {
                lens: AshlarLens::TEMPORAL,
                ..LensLook::SOFT
            },
            paint: PaintLook {
                // The owner's radius of 8 on the anisotropic filter, with
                // sharper strokes than theirs, at every distance. On faces,
                // which the people's skin and eyes mark in the prepass, it
                // keeps half its radius, so eyes stay eyes and the face is
                // still painted.
                oil: Some(
                    AshlarOilPaint {
                        sharpness: 300.0,
                        ..AshlarOilPaint::BROAD
                    }
                    .with_mode(AshlarPaintMode::Anisotropic)
                    .with_face(0.5),
                ),
                // A faint line round what stands in front of something else,
                // from the depth, and almost none from the colour.
                outline: Some(AshlarOutline {
                    threshold: 0.4,
                    depth: 1.0,
                    depth_step: 0.05,
                    normal: 0.0,
                    ..AshlarOutline::SUBTLE.with_intensity(0.35)
                }),
                tilt_shift: None,
            },
            ..soft
        }
    }

    /// The bloom for a night factor of `night`: the night's from half way.
    #[must_use]
    pub fn bloom_at(&self, night: f32) -> Option<&Bloom> {
        self.bloom[usize::from(night >= 0.5)].as_ref()
    }

    /// The outdoor ambient's brightness with the sun at `sun_elevation`:
    /// a tenth of it at night and all of it once the sun is 17° up.
    #[must_use]
    pub fn ambient_at(&self, sun_elevation: f32) -> f32 {
        let daylight = ((sun_elevation + 0.1) / 0.4).clamp(0.0, 1.0);
        self.ambient.0 * (0.1 + 0.9 * daylight * daylight)
    }

    /// The indoor light at a night factor of `night` and `storm` of the way
    /// into a storm. The bounce blends from the day's to the night's, and a
    /// storm takes up to half the day's; far windows glow only by night.
    #[must_use]
    pub fn interior_at(&self, night: f32, storm: f32) -> AshlarInteriorLight {
        let n = night.clamp(0.0, 1.0);
        let [(day, day_colour), (dark, dark_colour)] = self.bounce;
        let day = day * (1.0 - 0.5 * storm.clamp(0.0, 1.0));
        AshlarInteriorLight {
            bounce: std::array::from_fn(|k| mix(day * day_colour[k], dark * dark_colour[k], n)),
            window_glow: n,
            mapped_room_light: mix(self.mapped_room_light[0], self.mapped_room_light[1], n),
        }
    }
}

fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What a storm `level` of the way in leaves of the sun: all of it until
/// 0.15, an eighth of it from 0.85. With the clouds' own cut that is about a
/// twentieth of a clear sun in the full storm.
#[must_use]
pub fn storm_key(level: f32) -> f32 {
    mix(1.0, 0.12, smoothstep(0.15, 0.85, level))
}

/// The storm level from which the sun casts no shadow: the key is about a
/// twentieth of a clear sun there, and the shadows going cannot be seen.
pub const STORM_SHADOWLESS: f32 = 0.8;

/// How much a storm `level` of the way in widens the sun's penumbra: 1 until
/// 0.15, 6 at [`STORM_SHADOWLESS`]. The cloud spreads the sun before it hides
/// it, so the shadow softens and then goes.
#[must_use]
pub fn storm_softness(level: f32) -> f32 {
    1.0 + 5.0 * smoothstep(0.15, STORM_SHADOWLESS, level)
}

/// The lens and the film the camera wears in `look`: the look's, with the
/// parts this run leaves out taken away, and on the handheld tier no lens and
/// no soft shadows.
#[must_use]
pub fn lens_for(look: &Look, parts: LensParts, handheld: bool) -> (LensLook, AshlarFilm) {
    let (mut lens, film) = parts.mask(&look.lens, look.film);
    if handheld {
        lens.lens = AshlarLens::OFF;
        lens.sun_softness = 0.0;
        lens.lamp_radius = None;
    }
    (lens, film)
}

/// Whether the app draws the handheld tier.
fn is_handheld(quality: Option<&SurfaceQuality>) -> bool {
    quality.is_some_and(|quality| *quality == SurfaceQuality::HANDHELD)
}

/// What the mist is multiplied by, from a look's `haze` gains, at a night
/// factor of `night` and `storm` of the way into a storm.
#[must_use]
pub fn haze_gain(haze: [f32; 3], night: f32, storm: f32) -> f32 {
    mix(
        mix(haze[0], haze[1], night.clamp(0.0, 1.0)),
        haze[2],
        storm.clamp(0.0, 1.0),
    )
}

/// The looks `F4` steps through, and which is on.
#[derive(Resource, Clone, Debug)]
pub struct Looks {
    /// Every look, in the order `F4` steps.
    pub all: Vec<Look>,
    /// The index of the one on.
    pub current: usize,
}

impl Default for Looks {
    /// `plain`, `soft`, `heavy` and `paint`, with `soft` on.
    fn default() -> Self {
        Self {
            all: vec![Look::plain(), Look::soft(), Look::heavy(), Look::paint()],
            current: 1,
        }
    }
}

impl Looks {
    /// The next look, wrapping.
    pub fn step(&mut self) {
        self.current = (self.current + 1) % self.all.len().max(1);
    }

    /// Turn on the look called `name`; false if there is none.
    pub fn select(&mut self, name: &str) -> bool {
        let Some(index) = self.all.iter().position(|look| look.name == name) else {
            return false;
        };
        self.current = index;
        true
    }

    /// The look on.
    ///
    /// # Panics
    ///
    /// The list is empty.
    #[must_use]
    pub fn look(&self) -> &Look {
        &self.all[self.current]
    }

    /// The names of every look, in order.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        self.all.iter().map(|look| look.name).collect()
    }
}

/// What a camera was last dressed in: the look, whether it was night, the
/// parts of the lens the run draws and the tier.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dressed {
    /// The index of the look.
    pub look: usize,
    /// Whether the night's bloom is on.
    pub night: bool,
    /// The parts of the lens drawn.
    pub parts: LensParts,
    /// Whether the app draws the handheld tier.
    pub handheld: bool,
    /// What the frame may cost.
    pub tier: Tier,
}

/// Registers the looks, `F4`, and the systems that write the look to the
/// camera, the sky and the rooms.
pub fn plugin(app: &mut App) {
    let looks = Looks::default();
    app.insert_resource(Lamps(looks.look().lamps))
        .insert_resource(looks)
        .init_resource::<AshlarInteriorLight>()
        .add_systems(
            Update,
            (
                keys,
                (
                    dress_camera,
                    light_sky.run_if(|place: Option<Res<Place>>| {
                        place.is_none_or(|place| *place == Place::Settlement)
                    }),
                    light_rooms,
                ),
            )
                .chain()
                .after(sky::write_atmosphere),
        );
}

fn keys(keys: Option<Res<ButtonInput<KeyCode>>>, mut looks: ResMut<Looks>) {
    if keys.is_some_and(|keys| keys.just_pressed(KeyCode::F4)) {
        looks.step();
        info!("look: {}", looks.look().name);
    }
}

/// The hour and the storm level, noon and dry without a clock or weather.
fn hour_and_storm(day: Option<&DayCycle>, weather: Option<&Weather>) -> (f32, f32) {
    (
        day.map_or(12.0, |d| d.hour),
        weather.map_or(0.0, |w| w.level),
    )
}

/// Put the look's tonemapper, grade, film, bloom and lens on the camera when
/// the look changes or night falls: the temporal resolve without FXAA, or
/// FXAA without it.
fn dress_camera(
    mut commands: Commands,
    looks: Res<Looks>,
    day: Option<Res<DayCycle>>,
    parts: Option<Res<LensParts>>,
    quality: Option<Res<SurfaceQuality>>,
    cameras: Query<(Entity, Option<&Dressed>), With<SliceCamera>>,
    (place, tier): (Option<Res<Place>>, Option<Res<Tier>>),
) {
    let (hour, _) = hour_and_storm(day.as_deref(), None);
    let place = place.map_or(Place::Settlement, |place| *place);
    let n = night_at(place, hour);
    let parts = parts.map_or(LensParts::ALL, |parts| *parts);
    let wanted = Dressed {
        look: looks.current,
        night: n >= 0.5,
        parts,
        handheld: is_handheld(quality.as_deref()),
        tier: tier.map_or_else(Tier::default, |tier| *tier),
    };
    let look = looks.look();
    let (lens, film) = lens_for(look, parts, wanted.handheld);
    for (camera, dressed) in &cameras {
        if dressed == Some(&wanted) {
            continue;
        }
        let mut camera = commands.entity(camera);
        camera.insert((
            look.tonemapping,
            look.grade.clone(),
            film,
            wanted,
            lens.lens,
        ));
        let paint = wanted.tier.paint(look.paint);
        match paint.oil {
            Some(oil) => camera.insert(oil),
            None => camera.remove::<AshlarOilPaint>(),
        };
        match paint.outline {
            Some(outline) => camera.insert(outline),
            None => camera.remove::<AshlarOutline>(),
        };
        match paint.tilt_shift {
            Some(tilt) => camera.insert(tilt),
            None => camera.remove::<AshlarTiltShift>(),
        };
        if lens.lens.temporal {
            camera.remove::<Fxaa>();
        } else {
            camera.insert(Fxaa::default());
        }
        match look.bloom_at(n) {
            Some(bloom) => camera.insert(Bloom {
                scale: Vec2::new(lens.bloom_stretch, 1.0),
                // A place's night may ask for more: a city's lamps and signs
                // are its light, and they halo.
                intensity: bloom.intensity * if n >= 0.5 { place.night_bloom() } else { 1.0 },
                ..bloom.clone()
            }),
            None => camera.remove::<Bloom>(),
        };
    }
}

/// The sun through the storm, its shadow and how soft it is, the sky's light
/// times the look's gain, and the outdoor ambient.
///
/// The sun's shadow is soft only under a temporal lens, whose resolve
/// averages the soft shadow's rotated taps; without one they are noise. The
/// size is written again only when it moves by more than 2 %.
#[allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn light_sky(
    mut commands: Commands,
    looks: Res<Looks>,
    (parts, quality, canyon): (
        Option<Res<LensParts>>,
        Option<Res<SurfaceQuality>>,
        Option<Res<crate::city::SkyShare>>,
    ),
    weather: Option<Res<Weather>>,
    atmosphere: Option<Res<AshlarAtmosphere>>,
    wetness: Option<Res<AshlarWetness>>,
    mut keys: Query<(
        Entity,
        &mut AtmosphereKeyLight,
        &mut DirectionalLight,
        Option<&AshlarSoftShadow>,
    )>,
    mut cameras: Query<&mut AtmosphereCamera, With<SliceCamera>>,
    ambient: Option<ResMut<GlobalAmbientLight>>,
) {
    let Some(atmosphere) = atmosphere else {
        return;
    };
    let look = looks.look();
    let wet = wetness.map(|w| *w);
    let (_, level) = hour_and_storm(None, weather.as_deref());
    // Between a city's towers the night keeps a share of the sky's light.
    let canyon = canyon.map_or(1.0, |share| share.at(atmosphere.sun_elevation));
    let key = atmosphere.key_illuminance(wet) * storm_key(level) * canyon;
    let shadows = level < STORM_SHADOWLESS;
    let parts = parts.map_or(LensParts::ALL, |parts| *parts);
    let (lens, _) = lens_for(look, parts, is_handheld(quality.as_deref()));
    let softness = if lens.lens.temporal && lens.sun_softness > 0.0 && shadows {
        lens.sun_softness * storm_softness(level)
    } else {
        0.0
    };
    for (entity, mut config, mut light, soft) in &mut keys {
        match (softness > 0.0, soft) {
            (true, Some(soft))
                if (soft.size / AshlarSoftShadow::sun(softness).size - 1.0).abs() <= 0.02 => {}
            (true, _) => {
                commands
                    .entity(entity)
                    .insert(AshlarSoftShadow::sun(softness));
            }
            (false, Some(_)) => {
                commands.entity(entity).remove::<AshlarSoftShadow>();
            }
            (false, None) => {}
        }
        if config
            .fixed_illuminance
            .is_none_or(|lux| (lux - key).abs() > 0.5)
        {
            config.fixed_illuminance = Some(key);
        }
        if light.shadow_maps_enabled != shadows {
            light.shadow_maps_enabled = shadows;
        }
    }
    let ibl = atmosphere.environment_illuminance(wet) * look.ibl_gain * canyon;
    for mut camera in &mut cameras {
        if camera
            .fixed_ibl_intensity
            .is_none_or(|lux| (lux - ibl).abs() > 0.5)
        {
            camera.fixed_ibl_intensity = Some(ibl);
        }
    }
    if let Some(mut light) = ambient {
        let brightness = look.ambient_at(atmosphere.sun_elevation) * canyon;
        let [r, g, b] = look.ambient.1;
        let colour = Color::linear_rgb(r, g, b);
        if (light.brightness - brightness).abs() > 0.05 || light.color != colour {
            light.brightness = brightness;
            light.color = colour;
        }
    }
}

/// The colour of a station room's bounce on the day shift and the night
/// shift: the strips' cool white, then their amber.
///
/// The station does not keep the settlement's bounce, which stands in for
/// daylight off a sunlit floor and filled its rooms evenly. A look's
/// [`LampLook::station_bounce`](crate::lights::LampLook::station_bounce) is
/// all a station room gets past its fixtures' pools.
pub const STATION_BOUNCE_TINT: [[f32; 3]; 2] = [[0.86, 0.93, 1.0], [1.0, 0.66, 0.36]];

/// The colour of a station room's bounce with its section's power off: the
/// emergency guides' red off the walls.
pub const STATION_DARK_TINT: [f32; 3] = [1.0, 0.32, 0.26];

/// The 32nds the indoor light is written in.
pub const ROOM_STEPS: f32 = 32.0;

/// When the indoor light was last written, and for what.
#[derive(Default)]
struct RoomWrite {
    /// The look, the night and storm in 32nds, and whether the camera's
    /// station section has no power.
    key: Option<(usize, u8, u8, bool)>,
    /// Seconds since.
    since: f32,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a factor in 0..=1 times 32"
)]
fn steps(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * ROOM_STEPS).round() as u8
}

/// The indoor bounce and the far windows' glow, in 32nds of the night and
/// the storm and at most four times a second, and the look's lamps.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn light_rooms(
    time: Res<Time>,
    looks: Res<Looks>,
    (parts, quality): (Option<Res<LensParts>>, Option<Res<SurfaceQuality>>),
    day: Option<Res<DayCycle>>,
    weather: Option<Res<Weather>>,
    mut interior: ResMut<AshlarInteriorLight>,
    mut lamps: ResMut<Lamps>,
    soft: Option<ResMut<SoftLamps>>,
    mut written: Local<RoomWrite>,
    (place, dark): (Option<Res<Place>>, Option<Res<StationDark>>),
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    let look = looks.look();
    lamps.set_if_neq(Lamps(look.lamps));
    if let Some(mut soft) = soft {
        let parts = parts.map_or(LensParts::ALL, |parts| *parts);
        let (lens, _) = lens_for(look, parts, is_handheld(quality.as_deref()));
        let radius = lens.lamp_radius.filter(|_| lens.lens.temporal);
        soft.set_if_neq(SoftLamps(radius));
    }
    let (hour, level) = hour_and_storm(day.as_deref(), weather.as_deref());
    written.since += time.delta_secs();
    let dark = place == Place::Station && dark.is_some_and(|dark| dark.0);
    let key = (
        looks.current,
        steps(night_at(place, hour)),
        steps(level),
        dark,
    );
    let new_look = written.key.is_none_or(|(old, ..)| old != looks.current);
    if written.key == Some(key) || (!new_look && written.since < sky::SHORTEST_WRITE) {
        return;
    }
    written.key = Some(key);
    written.since = 0.0;
    let mut light = look.interior_at(f32::from(key.1) / ROOM_STEPS, f32::from(key.2) / ROOM_STEPS);
    if place == Place::Station {
        let n = f32::from(key.1) / ROOM_STEPS;
        let [day, night] = look.lamps.station_bounce;
        let amount = mix(day, night, n);
        light.bounce = std::array::from_fn(|k| {
            amount * mix(STATION_BOUNCE_TINT[0][k], STATION_BOUNCE_TINT[1][k], n)
        });
        if dark {
            let amount = look.lamps.station_dark_bounce;
            light.bounce = STATION_DARK_TINT.map(|lane| amount * lane);
        }
    }
    interior.set_if_neq(light);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storm_leaves_an_eighth_of_the_sun_and_a_dry_day_all_of_it() {
        assert!((storm_key(0.0) - 1.0).abs() < 1e-6);
        assert!((storm_key(0.15) - 1.0).abs() < 1e-6);
        assert!((storm_key(1.0) - 0.12).abs() < 1e-6);
        assert!(storm_key(0.5) < 0.7 && storm_key(0.5) > 0.4);
    }

    #[test]
    fn the_bounce_is_off_in_plain_and_warmer_by_night_in_soft() {
        let plain = Look::plain().interior_at(0.0, 0.0);
        assert_eq!(plain.bounce, [0.0; 3]);
        let soft = Look::soft();
        let day = soft.interior_at(0.0, 0.0);
        let storm = soft.interior_at(0.0, 1.0);
        let full = soft.bounce[0].0;
        assert!(full > 0.0);
        assert!((day.bounce[0] - full).abs() < 1e-4);
        assert!((storm.bounce[0] - 0.5 * full).abs() < 1e-4, "{storm:?}");
        let dark = soft.interior_at(1.0, 0.0);
        assert!(dark.bounce[2] / dark.bounce[0] < day.bounce[2] / day.bounce[0]);
    }
}
