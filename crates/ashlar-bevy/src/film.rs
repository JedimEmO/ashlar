//! The camera's lens and film: grain, a vignette and a colour fringe in one
//! full-screen pass, and the lens that turns on Bevy's temporal resolve, depth
//! of field and metering.
//!
//! A clean render of a lit room is sharper and quieter than anything a lens and
//! an emulsion make of it, and that reads as sterile before it reads as wrong.
//! [`AshlarFilm`] on a camera takes a little of that away: a fine grain that is
//! a share of each pixel's own value, corners a little darker than the middle,
//! and red and blue parting a little toward the corners. Bevy 0.19 has a
//! vignette and a chromatic aberration of its own and no grain; this pass does
//! all three, so a camera that wants them pays for one pass and not two.
//!
//! The pass is Bevy's [`FullscreenMaterial`], drawn in the post-process set
//! after the tonemapper and after Bevy's FXAA, SMAA and sharpening. Bevy's
//! bloom, depth of field and auto exposure all run before the tonemapper, and
//! two of them are systems we cannot name, so a pass before the tonemapper
//! could only be ordered against them by luck. After the tonemapper it comes
//! after every one of them. The colour it reads is display-referred, 0 to 1,
//! whether or not the camera is `Hdr`. It binds one texture and one uniform,
//! which is within WebGPU's floor; `tests/webgpu_limits.rs` writes it as WGSL.
//!
//! [`AshlarLens`] is the rest of the lens. It is written by a look, and the
//! plugin turns it into Bevy's components: `TemporalAntiAliasing` with the
//! temporal shadow filter, `DepthOfField` in Gaussian mode focused by
//! [`AshlarFocus`], and `AutoExposure` bounded by [`AshlarMetering`] to a
//! fraction of a stop around the exposure the camera already has. It takes
//! away only what it put there.
//!
//! The grain is value noise, hashes of a lattice and a frame number blended
//! smoothly between them, with no noise texture, so it has no square cells. With [`AshlarClock`] in the app, which `AshlarPlugin` adds, the
//! number is the clock's step, so a still that settles and holds the clock
//! draws the same grain on every run, however many frames it waited. Without
//! the clock it is Bevy's frame count, and a capture on a manual clock that
//! takes the same number of frames draws the same grain.
//! The number is stamped in the render world, so the component a game
//! wrote is the component it reads back.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) adds [`AshlarFilmPlugin`]. With
//! no camera carrying the components, nothing is drawn.
//!
//! A camera with a temporal lens, gentle depth of field and metering, and a
//! film with a trace of grain and fringe:
//!
//! ```
//! use ashlar_bevy::film::{AshlarDepthOfField, AshlarFilm, AshlarLens, AshlarMetering};
//! use bevy::prelude::*;
//!
//! let metering = AshlarMetering {
//!     reference: -2.5,
//!     share: 0.5,
//!     darker: 1.0,
//!     brighter: 0.5,
//!     speed: [2.0, 1.0],
//! };
//! let camera = (
//!     Camera3d::default(),
//!     AshlarLens::TEMPORAL
//!         .with_depth_of_field(AshlarDepthOfField::new(0.0025, 0.006))
//!         .with_metering(metering),
//!     AshlarFilm::new(0.02, 1.5, 0.2, 0.55).with_fringe(0.0016),
//! );
//! # let _ = camera;
//! ```

mod focus;
mod lens;
mod metering;

pub use focus::{AshlarFocus, FARTHEST_FOCUS, FOCUS_SECONDS, HOLD_SECONDS, NEAREST_FOCUS};
pub use lens::{AshlarDepthOfField, AshlarLens, AshlarLensSettle};
pub use metering::AshlarMetering;

use bevy::{
    anti_alias::{contrast_adaptive_sharpening::cas, fxaa::fxaa, smaa::smaa},
    asset::uuid::Uuid,
    core_pipeline::{
        Core3dSystems,
        fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
        tonemapping::tonemapping,
    },
    diagnostic::FrameCount,
    ecs::{schedule::ScheduleConfigs, system::BoxedSystem},
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems, extract_component::ExtractComponent,
        render_resource::ShaderType,
    },
    shader::{Shader, ShaderRef},
};

use crate::clock::AshlarClock;

/// The id `film.wgsl` is registered under: a random constant, as the sky's is.
const FILM_SHADER: Uuid = Uuid::from_u128(0x5e1d_0c7a_92f3_4b68_a14e_7d3b_c8f2_0619);

/// A weak handle to the film shader. The plugin's insert owns the asset.
fn film_shader_handle() -> Handle<Shader> {
    Handle::Uuid(FILM_SHADER, std::marker::PhantomData)
}

/// The film pass's text.
pub const FILM_WGSL: &str = include_str!("film.wgsl");

/// How many frames the grain runs through before it repeats.
const FRAME_PERIOD: u32 = 1024;

/// Film grain, a vignette and a colour fringe: one full-screen pass on any
/// camera that carries it, on the tonemapped colour. Zero in all three does
/// nothing but cost the pass.
///
/// The uniform is 32 bytes, a multiple of 16, as std140 lays a uniform block
/// out.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq, ShaderType, Default)]
pub struct AshlarFilm {
    /// Grain amplitude as a share of each pixel's luminance (0.02 is a trace).
    pub grain: f32,
    /// How far apart the grain's lattice is, pixels, 1.0 to 3.0: about the
    /// size of one grain.
    pub grain_size: f32,
    /// How much the corners darken: 0 none, 1 black.
    pub vignette: f32,
    /// Where the darkening starts, as a share of the half-diagonal (0.4 to 1.0).
    pub vignette_from: f32,
    /// The frame the grain is hashed with, `FrameCount % 1024`. Written in the
    /// render world each frame; zero in the component a game holds.
    frame: f32,
    /// How far red and blue part at the frame's corners, as a share of the
    /// half-diagonal: 0.004 is 3 pixels at 1280×800. Zero inside half the
    /// half-diagonal, which holds the middle half of the frame, and growing
    /// with the square of the distance past it.
    pub fringe: f32,
    pad_b: f32,
    pad_c: f32,
}

impl AshlarFilm {
    /// No grain, no vignette and no fringe.
    pub const OFF: Self = Self::new(0.0, 1.0, 0.0, 1.0);

    /// A film of `grain` (a share of luminance) with grains about
    /// `grain_size` pixels across, and a vignette that darkens the corners by
    /// `vignette`, starting `vignette_from` of the way from the centre to a
    /// corner. No fringe.
    #[must_use]
    pub const fn new(grain: f32, grain_size: f32, vignette: f32, vignette_from: f32) -> Self {
        Self {
            grain,
            grain_size,
            vignette,
            vignette_from,
            frame: 0.0,
            fringe: 0.0,
            pad_b: 0.0,
            pad_c: 0.0,
        }
    }

    /// The same film with red and blue parting by `fringe` of the
    /// half-diagonal at the corners.
    #[must_use]
    pub const fn with_fringe(self, fringe: f32) -> Self {
        Self { fringe, ..self }
    }
}

impl FullscreenMaterial for AshlarFilm {
    fn fragment_shader() -> ShaderRef {
        film_shader_handle().into()
    }

    /// After the tonemapper, FXAA, SMAA and sharpening, in the post-process
    /// set, so after every pass that reads and writes the frame.
    ///
    /// Every post pass reads the view's current texture and writes the other.
    /// Two passes with no order between them are free to be encoded either way
    /// round, and the one encoded first has its work drawn over: the air pass
    /// lost bloom about one frame in four that way, when this pass sat beside
    /// it before the tonemapper. Bloom, depth of field, auto exposure and
    /// Bevy's effect stack are all ordered before the tonemapper, two of them
    /// through systems that are not public, so after the tonemapper is the one
    /// place this pass can be ordered against all of them.
    /// `tests/lens.rs` holds the order against every system in the set.
    fn schedule_configs(system: ScheduleConfigs<BoxedSystem>) -> ScheduleConfigs<BoxedSystem> {
        system
            .in_set(Core3dSystems::PostProcess)
            .after(tonemapping)
            .after(fxaa)
            .after(smaa)
            .after(cas)
    }
}

/// Registers the film pass and the lens: `FullscreenMaterialPlugin::<AshlarFilm>`,
/// the shader, the frame counter, Bevy's `AutoExposurePlugin` when nobody has
/// added it, the metering mask, and the systems that keep a camera's Bevy
/// components in step with its [`AshlarLens`] and [`AshlarFocus`].
///
/// Adding it twice, or beside a game that added the material plugin itself,
/// is harmless. A game that adds `AutoExposurePlugin` itself must add it before
/// this plugin, since Bevy refuses a second one.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarFilmPlugin;

impl Plugin for AshlarFilmPlugin {
    fn build(&self, app: &mut App) {
        lens::build(app);
        if app.is_plugin_added::<FullscreenMaterialPlugin<AshlarFilm>>() {
            return;
        }
        app.add_plugins(FullscreenMaterialPlugin::<AshlarFilm>::default());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(Render, stamp_film_frames.in_set(RenderSystems::Queue));
        }
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shader is inserted in `finish`, for the sky's reason: an app with
    /// no `Assets<Shader>` has no renderer to need one. The metering mask is
    /// made there too, once an `Assets<Image>` exists.
    fn finish(&self, app: &mut App) {
        metering::make_mask(app);
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        if shaders.contains(film_shader_handle().id()) {
            return;
        }
        shaders
            .insert(
                film_shader_handle().id(),
                Shader::from_wgsl(FILM_WGSL, "ashlar/film.wgsl"),
            )
            .unwrap_or_else(|error| panic!("registering the film shader: {error}"));
    }
}

/// The frame number the grain is hashed with, for `count` frames drawn.
#[expect(
    clippy::cast_precision_loss,
    reason = "a whole number below 1024, which f32 holds exactly"
)]
fn film_frame(count: u32) -> f32 {
    (count % FRAME_PERIOD) as f32
}

/// The number the grain is hashed with: the step of [`AshlarClock`] when the
/// render world has one, so a held still has the same grain on every run, and
/// the frame count when it has none.
fn grain_count(clock: Option<&AshlarClock>, count: Option<&FrameCount>) -> u32 {
    match clock {
        Some(clock) => u32::try_from(clock.steps() % u64::from(FRAME_PERIOD)).unwrap_or(0),
        None => count.map_or(0, |count| count.0),
    }
}

/// Stamps each extracted film with the frame it is drawn in, after the
/// extract and before its uniform is written.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn stamp_film_frames(
    clock: Option<Res<AshlarClock>>,
    count: Option<Res<FrameCount>>,
    mut films: Query<&mut AshlarFilm>,
) {
    let frame = film_frame(grain_count(clock.as_deref(), count.as_deref()));
    for mut film in &mut films {
        film.frame = frame;
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "fields carried as exactly the numbers written"
)]
mod tests {
    use super::*;

    #[test]
    fn off_is_zero_grain_zero_vignette_and_no_fringe() {
        assert_eq!(AshlarFilm::OFF.grain, 0.0);
        assert_eq!(AshlarFilm::OFF.vignette, 0.0);
        assert_eq!(AshlarFilm::OFF.fringe, 0.0);
        let film = AshlarFilm::new(0.02, 1.5, 0.2, 0.55);
        assert_eq!(film.fringe, 0.0, "a new film has no fringe");
        let fringed = film.with_fringe(0.0015);
        assert_eq!(fringed.fringe, 0.0015);
        assert_eq!(
            AshlarFilm {
                fringe: 0.0,
                ..fringed
            },
            film,
            "the fringe changes nothing else"
        );
        assert_eq!(
            (
                film.grain,
                film.grain_size,
                film.vignette,
                film.vignette_from
            ),
            (0.02, 1.5, 0.2, 0.55)
        );
        assert_eq!(film.frame, 0.0, "a game's component holds no frame");
    }

    #[test]
    fn the_uniform_is_32_bytes_and_the_shader_reads_it_in_the_same_order() {
        assert_eq!(AshlarFilm::min_size().get(), 32);
        let fields = [
            "grain: f32",
            "grain_size: f32",
            "vignette: f32",
            "vignette_from: f32",
            "frame: f32",
            "fringe: f32",
        ];
        let mut from = 0;
        for field in fields {
            let at = FILM_WGSL[from..]
                .find(field)
                .unwrap_or_else(|| panic!("film.wgsl has no `{field}` after the one before"));
            from += at + field.len();
        }
    }

    #[test]
    fn the_frame_wraps_at_its_period() {
        assert_eq!(film_frame(0), 0.0);
        assert_eq!(film_frame(1023), 1023.0);
        assert_eq!(film_frame(1024), 0.0);
        assert_eq!(film_frame(u32::MAX), 1023.0);
    }

    #[test]
    fn the_grain_follows_the_clock_when_there_is_one() {
        assert_eq!(grain_count(None, Some(&FrameCount(77))), 77);
        assert_eq!(grain_count(None, None), 0);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(50),
            ))
            .add_plugins(crate::clock::AshlarClockPlugin);
        app.world_mut().resource_mut::<AshlarClock>().settle(1030);
        app.update();
        let clock = *app.world().resource::<AshlarClock>();
        assert_eq!(clock.steps(), 1030);
        assert_eq!(
            grain_count(Some(&clock), Some(&FrameCount(77))),
            6,
            "the clock's step wins over the frame count, wrapped at the period"
        );
    }

    #[test]
    fn the_plugin_builds_headless_and_twice() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .add_plugins(AshlarFilmPlugin)
            .add_plugins(AshlarFilmPlugin);
        app.finish();
        app.cleanup();
        assert!(
            app.world()
                .resource::<Assets<Shader>>()
                .contains(film_shader_handle().id())
        );
        let camera = app
            .world_mut()
            .spawn(AshlarFilm::new(0.04, 2.0, 0.3, 0.45))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<AshlarFilm>(camera),
            Some(&AshlarFilm::new(0.04, 2.0, 0.3, 0.45)),
            "the main world's component is left as written"
        );
    }
}
