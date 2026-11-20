//! Film grain and a vignette: one full-screen pass on a camera that asks for it.
//!
//! A clean render of a lit room is sharper and quieter than anything a lens and
//! an emulsion make of it, and that reads as sterile before it reads as wrong.
//! [`AshlarFilm`] on a camera takes a little of that away: a fine grain that is
//! a share of each pixel's own value, and corners a little darker than the
//! middle. Bevy 0.19 has a vignette of its own and no grain; this pass does
//! both, so a camera that wants them pays for one pass and not two.
//!
//! The pass is Bevy's [`FullscreenMaterial`], drawn in the post-process set
//! before the tonemapper. On an HDR camera it reads the frame before it is
//! tonemapped; on a camera without `Hdr`, which tonemaps in the mesh shader, it
//! reads the tonemapped colour. Both effects multiply the colour, so the same
//! numbers look about the same either way. It binds one texture and one
//! uniform, which is within WebGPU's floor; `tests/webgpu_limits.rs` writes
//! it as WGSL.
//!
//! The grain is a hash of the pixel's cell and a frame number, with no noise
//! texture. With [`AshlarClock`] in the app, which `AshlarPlugin` adds, the
//! number is the clock's step, so a still that settles and holds the clock
//! draws the same grain on every run, however many frames it waited. Without
//! the clock it is Bevy's frame count, and a capture on a manual clock that
//! takes the same number of frames draws the same grain.
//! The number is stamped in the render world, so the component a game
//! wrote is the component it reads back.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) adds [`AshlarFilmPlugin`]. With
//! no camera carrying the component, nothing is drawn.

use bevy::{
    asset::uuid::Uuid,
    core_pipeline::{
        Core3dSystems,
        fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin},
        tonemapping::tonemapping,
    },
    diagnostic::FrameCount,
    ecs::{schedule::ScheduleConfigs, system::BoxedSystem},
    post_process::bloom::bloom,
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

/// Film grain and a vignette: one full-screen pass on any camera that carries
/// it, before tonemapping on an HDR camera and on the tonemapped colour on one
/// without. Zero in both does nothing but cost the pass.
///
/// The uniform is 32 bytes, a multiple of 16, as std140 lays a uniform block
/// out.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq, ShaderType, Default)]
pub struct AshlarFilm {
    /// Grain amplitude as a share of each pixel's luminance (0.02 is a trace).
    pub grain: f32,
    /// Grain cell size in pixels, 1.0 to 3.0.
    pub grain_size: f32,
    /// How much the corners darken: 0 none, 1 black.
    pub vignette: f32,
    /// Where the darkening starts, as a share of the half-diagonal (0.4 to 1.0).
    pub vignette_from: f32,
    /// The frame the grain is hashed with, `FrameCount % 1024`. Written in the
    /// render world each frame; zero in the component a game holds.
    frame: f32,
    pad_a: f32,
    pad_b: f32,
    pad_c: f32,
}

impl AshlarFilm {
    /// No grain and no vignette.
    pub const OFF: Self = Self::new(0.0, 1.0, 0.0, 1.0);

    /// A film of `grain` (a share of luminance) in cells `grain_size` pixels
    /// across, and a vignette that darkens the corners by `vignette`, starting
    /// `vignette_from` of the way from the centre to a corner.
    #[must_use]
    pub const fn new(grain: f32, grain_size: f32, vignette: f32, vignette_from: f32) -> Self {
        Self {
            grain,
            grain_size,
            vignette,
            vignette_from,
            frame: 0.0,
            pad_a: 0.0,
            pad_b: 0.0,
            pad_c: 0.0,
        }
    }
}

impl FullscreenMaterial for AshlarFilm {
    fn fragment_shader() -> ShaderRef {
        film_shader_handle().into()
    }

    /// After bloom and before the tonemapper. Bevy's default orders a
    /// full-screen material against the tonemapper only, and bloom is ordered
    /// against the tonemapper only, so the two were free to be encoded either
    /// way round. This pass reads the frame and writes it to the view's other
    /// texture; bloom adds its halo to the texture it read. When this pass's
    /// copy was submitted first, the halo went into the texture nothing reads
    /// again, and the frame was drawn with no bloom at all: about one frame
    /// in four, as a step of the whole picture.
    fn schedule_configs(system: ScheduleConfigs<BoxedSystem>) -> ScheduleConfigs<BoxedSystem> {
        system
            .in_set(Core3dSystems::PostProcess)
            .after(bloom)
            .before(tonemapping)
    }
}

/// Registers `FullscreenMaterialPlugin::<AshlarFilm>`, the shader, and the frame counter.
///
/// Adding it twice, or beside a game that added the material plugin itself,
/// is harmless.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarFilmPlugin;

impl Plugin for AshlarFilmPlugin {
    fn build(&self, app: &mut App) {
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
    /// no `Assets<Shader>` has no renderer to need one.
    fn finish(&self, app: &mut App) {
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
    fn off_is_zero_grain_and_zero_vignette() {
        assert_eq!(AshlarFilm::OFF.grain, 0.0);
        assert_eq!(AshlarFilm::OFF.vignette, 0.0);
        let film = AshlarFilm::new(0.02, 1.5, 0.2, 0.55);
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
