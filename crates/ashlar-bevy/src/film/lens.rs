//! The camera's lens: Bevy's temporal resolve, depth of field and metering,
//! switched by one component.
//!
//! A look writes [`AshlarLens`] and the plugin keeps the camera's Bevy
//! components in step with it. What a camera had before the lens is
//! remembered when the lens first changes it and put back when the lens lets
//! go, so a game's own shadow filter, multisampling, depth of field or
//! metering survive a lens that came and went.

use bevy::{
    anti_alias::{fxaa::Fxaa, smaa::Smaa, taa::TemporalAntiAliasing},
    camera::{Hdr, Projection},
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass},
    ecs::query::QueryData,
    light::ShadowFilteringMethod,
    post_process::{
        auto_exposure::{AutoExposure, AutoExposureCompensationCurve, AutoExposurePlugin},
        dof::{DepthOfField, DepthOfFieldMode, calculate_focal_length},
    },
    prelude::*,
    render::camera::{MipBias, TemporalJitter},
    transform::TransformSystems,
};

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    focus::{AshlarFocus, FARTHEST_FOCUS, eased},
    metering::{AshlarMetering, MeteringMask},
};

/// What a camera's lens does besides the film. Written by a look; the plugin
/// turns it into Bevy's components, and takes away only what it put there.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(AshlarFocus)]
pub struct AshlarLens {
    /// Bevy's TAA (`TemporalAntiAliasing`, so `DepthPrepass`,
    /// `MotionVectorPrepass`, `TemporalJitter`), `Msaa::Off`,
    /// `MipBias(0.0)` and `ShadowFilteringMethod::Temporal`. A game's own
    /// shadow filter is put back when it goes. The history is reset when
    /// this turns on; a change to the rest of the lens keeps it, and a game
    /// that cuts to a new shot resets it itself.
    pub temporal: bool,
    /// Bevy's `DepthOfField` in Gaussian mode, or none.
    pub depth_of_field: AshlarDepthOfField,
    /// Bevy's `AutoExposure`, bounded, or none.
    pub metering: Option<AshlarMetering>,
}

impl AshlarLens {
    /// Nothing: the frame as it was before the lens.
    pub const OFF: Self = Self {
        temporal: false,
        depth_of_field: AshlarDepthOfField::OFF,
        metering: None,
    };

    /// The temporal resolve alone.
    pub const TEMPORAL: Self = Self {
        temporal: true,
        ..Self::OFF
    };

    /// The same lens with `depth_of_field`.
    #[must_use]
    pub const fn with_depth_of_field(self, depth_of_field: AshlarDepthOfField) -> Self {
        Self {
            depth_of_field,
            ..self
        }
    }

    /// The same lens with `metering`.
    #[must_use]
    pub const fn with_metering(self, metering: AshlarMetering) -> Self {
        Self {
            metering: Some(metering),
            ..self
        }
    }
}

/// Depth of field, sized as a share of the frame's height so it looks the
/// same at any resolution and field of view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AshlarDepthOfField {
    /// The blur's diameter at an infinite distance while focused at 2 m, as a
    /// share of the frame's height. Zero is off.
    pub far_blur: f32,
    /// The largest blur, as a share of the frame's height.
    pub most: f32,
}

/// The focus `far_blur` is measured at, metres.
const REFERENCE_FOCUS: f32 = 2.0;

impl AshlarDepthOfField {
    /// No depth of field.
    pub const OFF: Self = Self {
        far_blur: 0.0,
        most: 0.0,
    };

    /// A blur of `far_blur` of the frame's height at infinity while focused
    /// at 2 m, and never more than `most` of it.
    #[must_use]
    pub const fn new(far_blur: f32, most: f32) -> Self {
        Self { far_blur, most }
    }

    /// Whether this draws no blur at all.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.far_blur <= 0.0 || self.most <= 0.0
    }

    /// Bevy's `aperture_f_stops` for this blur with a vertical field of view
    /// of `fov` radians and a sensor `sensor_height` metres tall:
    /// `N = f² / (sensor × far_blur × (2 − f))`, `f = calculate_focal_length(sensor, fov)`.
    ///
    /// Bevy's circle of confusion is `f² / (sensor × N) × |d − F| / (d × (F − f))`
    /// of the frame's height, which at an infinite `d` and `F` of 2 m is
    /// `far_blur` with this `N`.
    #[must_use]
    pub fn aperture_f_stops(&self, fov: f32, sensor_height: f32) -> f32 {
        let f = calculate_focal_length(sensor_height, fov);
        f * f / (sensor_height * self.far_blur * (REFERENCE_FOCUS - f))
    }

    /// Bevy's component for this blur focused at `focal_distance`, on a
    /// camera with a vertical field of view of `fov` and a viewport
    /// `height` pixels tall, `None` when the height is not known yet.
    fn bevy(self, focal_distance: f32, fov: f32, height: Option<u32>, sensor: f32) -> DepthOfField {
        let defaults = DepthOfField::default();
        #[expect(clippy::cast_precision_loss, reason = "a viewport's height in pixels")]
        let most = height.map_or(defaults.max_circle_of_confusion_diameter, |height| {
            self.most * height as f32
        });
        DepthOfField {
            mode: DepthOfFieldMode::Gaussian,
            focal_distance,
            sensor_height: sensor,
            aperture_f_stops: self.aperture_f_stops(fov, sensor),
            max_circle_of_confusion_diameter: most,
            max_depth: FARTHEST_FOCUS,
        }
    }
}

/// While on a camera, focus and metering jump to their targets each frame:
/// a still, a cut, a teleport.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarLensSettle;

/// What the lens changed on a camera and what was there before, so it can
/// take away only its own.
#[derive(Component, Clone, Default)]
struct LensTook {
    /// Set while the temporal resolve is on.
    temporal: Option<TemporalTook>,
    /// Set while the lens's depth of field is on.
    depth_of_field: Option<DepthOfFieldTook>,
    /// Set while the lens meters.
    metering: Option<MeteringTook>,
    /// The lens these were last made for.
    applied: Option<AshlarLens>,
}

impl LensTook {
    fn is_empty(&self) -> bool {
        self.temporal.is_none() && self.depth_of_field.is_none() && self.metering.is_none()
    }
}

/// The camera as it was before the temporal resolve.
#[derive(Clone, Copy, Debug)]
struct TemporalTook {
    filter: Option<ShadowFilteringMethod>,
    msaa: Option<Msaa>,
    mip_bias: Option<f32>,
    jitter: bool,
    depth: bool,
    motion: bool,
}

/// The camera's depth of field before the lens's, if it had one.
#[derive(Clone, Copy)]
struct DepthOfFieldTook {
    own: Option<DepthOfField>,
}

/// The camera's metering before the lens's, and the lens's curve.
#[derive(Clone)]
struct MeteringTook {
    hdr: bool,
    exposure: Option<AutoExposure>,
    metering: AshlarMetering,
    curve: Handle<AutoExposureCompensationCurve>,
}

/// The eased focal distance, `None` until the lens has focused.
#[derive(Component, Clone, Copy, Debug, Default)]
struct LensFocus(Option<f32>);

/// The parts of a camera the lens reads before it changes them.
#[derive(QueryData)]
struct CameraParts {
    entity: Entity,
    took: Option<&'static LensTook>,
    filter: Option<&'static ShadowFilteringMethod>,
    msaa: Option<&'static Msaa>,
    mip_bias: Option<&'static MipBias>,
    jitter: Has<TemporalJitter>,
    depth: Has<DepthPrepass>,
    motion: Has<MotionVectorPrepass>,
    fxaa: Has<Fxaa>,
    smaa: Has<Smaa>,
    depth_of_field: Option<&'static DepthOfField>,
    exposure: Option<&'static AutoExposure>,
    hdr: Has<Hdr>,
    settle: Has<AshlarLensSettle>,
    focus: Option<&'static AshlarFocus>,
    has_focus: Has<LensFocus>,
    projection: Option<&'static Projection>,
    camera: Option<&'static Camera>,
}

/// Marks the lens's systems as added, so the plugin can be added twice.
#[derive(Resource, Default)]
struct LensRegistered;

/// Adds Bevy's auto exposure, the mask, and the lens's systems, once.
pub(super) fn build(app: &mut App) {
    if app.world().contains_resource::<LensRegistered>() {
        return;
    }
    app.init_resource::<LensRegistered>()
        .init_resource::<MeteringMask>();
    // Bevy's plugin makes an asset type, so it wants the asset server; an
    // app with none has no renderer to meter for.
    if app.world().contains_resource::<AssetServer>()
        && !app.is_plugin_added::<AutoExposurePlugin>()
    {
        app.add_plugins(AutoExposurePlugin);
    }
    app.add_systems(
        PostUpdate,
        (sync_lens, follow_focus, settle_metering)
            .chain()
            .after(TransformSystems::Propagate),
    );
}

/// Puts each changed lens's Bevy components on its camera, and takes the
/// lens's away from a camera that lost its lens.
fn sync_lens(
    mut commands: Commands,
    lenses: Query<(Ref<AshlarLens>, CameraParts)>,
    bare: Query<CameraParts, Without<AshlarLens>>,
    mut removed: RemovedComponents<AshlarLens>,
    mut curves: Option<ResMut<Assets<AutoExposureCompensationCurve>>>,
    mask: Option<Res<MeteringMask>>,
) {
    let mask = mask.map(|mask| mask.0.clone()).unwrap_or_default();
    for (lens, parts) in &lenses {
        if lens.is_changed() {
            apply(&mut commands, &lens, &parts, curves.as_deref_mut(), &mask);
        }
    }
    for entity in removed.read() {
        if let Ok(parts) = bare.get(entity) {
            apply(&mut commands, &AshlarLens::OFF, &parts, None, &mask);
        }
    }
}

/// Makes `parts`'s camera draw `lens`.
fn apply(
    commands: &mut Commands,
    lens: &AshlarLens,
    parts: &CameraPartsItem,
    curves: Option<&mut Assets<AutoExposureCompensationCurve>>,
    mask: &Handle<Image>,
) {
    // A lens written again with the same value is not a change: a look that
    // writes its lens every frame must not reset the history every frame.
    if parts.took.is_some_and(|took| took.applied == Some(*lens)) {
        return;
    }
    let mut took = parts.took.cloned().unwrap_or_default();
    let Ok(mut camera) = commands.get_entity(parts.entity) else {
        return;
    };
    apply_temporal(&mut camera, lens, parts, &mut took);
    apply_depth_of_field(&mut camera, lens, parts, &mut took);
    apply_metering(&mut camera, lens, parts, &mut took, curves, mask);
    if !parts.has_focus {
        camera.insert(LensFocus::default());
    }
    if took.is_empty() {
        camera.remove::<LensTook>();
    } else {
        took.applied = Some(*lens);
        camera.insert(took);
    }
}

/// The temporal resolve on or off.
fn apply_temporal(
    camera: &mut EntityCommands,
    lens: &AshlarLens,
    parts: &CameraPartsItem,
    took: &mut LensTook,
) {
    if lens.temporal {
        // The history is reset only when the resolve comes on. A change to
        // the rest of the lens keeps it: a game that eases its depth of field
        // as the player aims writes the lens every frame of the ease.
        if took.temporal.is_none() {
            took.temporal = Some(TemporalTook {
                filter: parts.filter.copied(),
                msaa: parts.msaa.copied(),
                mip_bias: parts.mip_bias.map(|bias| bias.0),
                jitter: parts.jitter,
                depth: parts.depth,
                motion: parts.motion,
            });
            camera.insert((
                TemporalAntiAliasing { reset: true },
                MipBias(0.0),
                Msaa::Off,
                ShadowFilteringMethod::Temporal,
            ));
        }
        if parts.fxaa || parts.smaa {
            warn_once(
                &WARNED_ANTI_ALIAS,
                "a camera with a temporal AshlarLens also has FXAA or SMAA; the game should take \
                 it off, since the temporal resolve already smooths the edges",
            );
        }
    } else if let Some(before) = took.temporal.take() {
        camera.remove::<TemporalAntiAliasing>();
        if !before.jitter {
            camera.remove::<TemporalJitter>();
        }
        if !before.motion {
            camera.remove::<MotionVectorPrepass>();
        }
        if !before.depth {
            camera.remove::<DepthPrepass>();
        }
        match before.mip_bias {
            Some(bias) => camera.insert(MipBias(bias)),
            None => camera.remove::<MipBias>(),
        };
        if let Some(msaa) = before.msaa {
            camera.insert(msaa);
        }
        match before.filter {
            Some(filter) => camera.insert(filter),
            None => camera.remove::<ShadowFilteringMethod>(),
        };
    }
}

/// Depth of field on, resized, or off.
fn apply_depth_of_field(
    camera: &mut EntityCommands,
    lens: &AshlarLens,
    parts: &CameraPartsItem,
    took: &mut LensTook,
) {
    if lens.depth_of_field.is_off() {
        if let Some(before) = took.depth_of_field.take() {
            match before.own {
                Some(own) => camera.insert(own),
                None => camera.remove::<DepthOfField>(),
            };
        }
    } else {
        if took.depth_of_field.is_none() {
            took.depth_of_field = Some(DepthOfFieldTook {
                own: parts.depth_of_field.copied(),
            });
        }
        let focal = parts.focus.copied().unwrap_or_default().target().0;
        let sensor = parts.depth_of_field.map_or_else(
            || DepthOfField::default().sensor_height,
            |own| own.sensor_height,
        );
        camera.insert(lens.depth_of_field.bevy(
            focal,
            fov_of(parts.projection),
            height_of(parts.camera),
            sensor,
        ));
    }
}

/// Metering on, with a new curve if it changed, or off.
fn apply_metering(
    camera: &mut EntityCommands,
    lens: &AshlarLens,
    parts: &CameraPartsItem,
    took: &mut LensTook,
    curves: Option<&mut Assets<AutoExposureCompensationCurve>>,
    mask: &Handle<Image>,
) {
    match (lens.metering, curves) {
        (Some(metering), Some(curves)) => {
            let curve = match &took.metering {
                Some(before) if before.metering == metering => Some(before.curve.clone()),
                _ => match metering.curve() {
                    Ok(curve) => Some(curves.add(curve)),
                    Err(error) => {
                        warn_once(
                            &WARNED_CURVE,
                            &format!("an AshlarMetering's curve was refused by Bevy: {error}"),
                        );
                        None
                    }
                },
            };
            if let Some(curve) = curve {
                let (hdr, exposure) = took.metering.as_ref().map_or_else(
                    || (parts.hdr, parts.exposure.cloned()),
                    |before| (before.hdr, before.exposure.clone()),
                );
                camera.insert(metering.auto_exposure(curve.clone(), mask.clone(), parts.settle));
                took.metering = Some(MeteringTook {
                    hdr,
                    exposure,
                    metering,
                    curve,
                });
            }
        }
        (Some(_), None) => {
            warn_once(
                &WARNED_ASSETS,
                "an AshlarLens meters in an app with no asset server; it is left unmetered",
            );
        }
        (None, _) => {
            if let Some(before) = took.metering.take() {
                match before.exposure {
                    Some(own) => camera.insert(own),
                    None => camera.remove::<AutoExposure>(),
                };
                if !before.hdr {
                    camera.remove::<Hdr>();
                }
            }
        }
    }
}

static WARNED_ANTI_ALIAS: AtomicBool = AtomicBool::new(false);
static WARNED_CURVE: AtomicBool = AtomicBool::new(false);
static WARNED_ASSETS: AtomicBool = AtomicBool::new(false);

/// Logs `message` the first time `flag` is passed, and never again.
fn warn_once(flag: &AtomicBool, message: &str) {
    if !flag.swap(true, Ordering::Relaxed) {
        tracing::warn!("{message}");
    }
}

/// A perspective camera's vertical field of view, or Bevy's default.
fn fov_of(projection: Option<&Projection>) -> f32 {
    match projection {
        Some(Projection::Perspective(perspective)) => perspective.fov,
        _ => PerspectiveProjection::default().fov,
    }
}

/// A camera's viewport height in pixels, once its target is known.
fn height_of(camera: Option<&Camera>) -> Option<u32> {
    camera
        .and_then(Camera::physical_viewport_size)
        .map(|size| size.y)
        .filter(|height| *height > 0)
}

/// Whether two of Bevy's depths of field draw the same, to a millimetre of
/// focus.
fn same_depth_of_field(a: &DepthOfField, b: &DepthOfField) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0);
    a.mode == b.mode
        && (a.focal_distance - b.focal_distance).abs() < 1e-3
        && close(a.aperture_f_stops, b.aperture_f_stops)
        && close(
            a.max_circle_of_confusion_diameter,
            b.max_circle_of_confusion_diameter,
        )
        && a.max_depth.to_bits() == b.max_depth.to_bits()
        && a.sensor_height.to_bits() == b.sensor_height.to_bits()
}

/// Eases each lens's focus toward its target and writes Bevy's depth of field
/// when it moves by a millimetre or more.
fn follow_focus(
    time: Res<Time>,
    mut cameras: Query<(
        &AshlarLens,
        &AshlarFocus,
        &mut LensFocus,
        Option<&mut DepthOfField>,
        Option<&Projection>,
        &Camera,
        Has<AshlarLensSettle>,
    )>,
) {
    let seconds = time.delta_secs();
    for (lens, focus, mut state, depth_of_field, projection, camera, settle) in &mut cameras {
        if lens.depth_of_field.is_off() {
            if state.0.is_some() {
                state.0 = None;
            }
            continue;
        }
        let focal = eased(state.0, focus, seconds, settle);
        state.0 = Some(focal);
        let Some(mut depth_of_field) = depth_of_field else {
            continue;
        };
        let wanted = lens.depth_of_field.bevy(
            focal,
            fov_of(projection),
            height_of(Some(camera)),
            depth_of_field.sensor_height,
        );
        if !same_depth_of_field(&depth_of_field, &wanted) {
            *depth_of_field = wanted;
        }
    }
}

/// Gives a metering camera its look's speeds, or Bevy's at once while it
/// settles.
fn settle_metering(
    mut cameras: Query<(
        &AshlarLens,
        &LensTook,
        &mut AutoExposure,
        Has<AshlarLensSettle>,
    )>,
) {
    for (lens, took, mut exposure, settle) in &mut cameras {
        let (Some(metering), Some(_)) = (lens.metering, took.metering.as_ref()) else {
            continue;
        };
        let (brighten, darken, distance) = metering.speeds(settle);
        if exposure.speed_brighten.to_bits() != brighten.to_bits()
            || exposure.speed_darken.to_bits() != darken.to_bits()
            || exposure.exponential_transition_distance.to_bits() != distance.to_bits()
        {
            exposure.speed_brighten = brighten;
            exposure.speed_darken = darken;
            exposure.exponential_transition_distance = distance;
        }
    }
}
