//! Command-line options and offscreen still capture for `people-studio`.
//!
//! Example:
//! `people-studio --capture out.png --hero mira --camera portrait --hide-ui`
//! `people-studio --pack custom.bodypack --cast 7:worker`
//! `people-studio --body out/fox.body --body-clip walk --capture fox.png --hide-ui`

use std::path::PathBuf;

use bevy::{
    camera::RenderTarget,
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};
use clap::Parser;

use crate::{
    AnimMode, CameraPreset, PendingUiActions, ViewerState,
    motion::ClipOverride,
    ui::{CreatorTab, HeroPreset, UiAction},
};

/// Interactive Bevy 0.20 Character Creator Studio & offscreen capture tool.
#[derive(Parser, Resource, Clone, Debug)]
#[command(name = "people-studio", about = "Ashlar Character Creator Studio")]
pub(crate) struct StudioCli {
    /// Custom `.bodypack` (v2 or v3) path; defaults to `assets/people/canonical.bodypack`.
    #[arg(long)]
    pub(crate) pack: Option<PathBuf>,

    /// Optional RON or JSON `RoleTable` path for `--cast SEED:ROLE`.
    #[arg(long)]
    pub(crate) cast_table: Option<PathBuf>,

    /// RON or JSON `SpeciesTable` path; defaults to the template game's
    /// `examples/integration-content/species.ron`.
    #[arg(long)]
    pub(crate) species_table: Option<PathBuf>,

    /// Make the person one of the species table's, by key (e.g. `elf` or `orc`).
    #[arg(long)]
    pub(crate) species: Option<String>,

    /// Hold an expression, by its name ignoring case (e.g. `bigsmile`, `jawopensurprise`).
    #[arg(long)]
    pub(crate) expression: Option<String>,

    /// Dress the person in an outfit preset by its panel label (e.g. `traveler`,
    /// `paladin`), or `bare` for no clothes at all.
    #[arg(long)]
    pub(crate) outfit: Option<String>,

    /// Render an offscreen still to this PNG path and exit.
    #[arg(long)]
    pub(crate) capture: Option<PathBuf>,

    /// Offscreen capture resolution `WIDTHxHEIGHT` (default `1600x900`).
    #[arg(long, default_value = "1600x900")]
    pub(crate) size: String,

    /// Built-in studio look preset (warden, scholar, acolyte, june, mira, imani, sylvia, brawler, hoplite).
    #[arg(long)]
    pub(crate) hero: Option<String>,

    /// Camera framing preset (`portrait`, `bust`, `full`).
    #[arg(long, default_value = "full")]
    pub(crate) camera: String,

    /// Initially selected sidebar tab (`body`, `figure`, `face`, `look`, `gear`, `scene`).
    #[arg(long)]
    pub(crate) tab: Option<String>,

    /// Hide the sidebar UI.
    #[arg(long)]
    pub(crate) hide_ui: bool,

    /// Start in walking animation mode.
    #[arg(long)]
    pub(crate) walk: bool,

    /// Cast a person from the active `RoleTable` as `SEED:ROLE` (e.g. `7:farmer` or `5:officer`).
    #[arg(long)]
    pub(crate) cast: Option<String>,

    /// Override active animation clip by name (from `assets/people/motion`).
    #[arg(long)]
    pub(crate) clip: Option<String>,

    /// Hold the `--clip` override frozen at this timestamp (seconds).
    #[arg(long)]
    pub(crate) clip_time: Option<f32>,

    /// Orbit camera yaw override in degrees.
    #[arg(long)]
    pub(crate) yaw: Option<f32>,

    /// Orbit camera zoom factor override (>1 zooms in).
    #[arg(long)]
    pub(crate) zoom: Option<f32>,

    /// Comma-separated entity names to hide (useful for visual inspection).
    #[arg(long, value_delimiter = ',')]
    pub(crate) hide: Vec<String>,

    /// A cooked `.body` to show in place of the studio's own person, such as one
    /// `ashlar-people-packer cook-character` wrote from a glTF character.
    #[arg(long)]
    pub(crate) body: Option<PathBuf>,

    /// The clip the `--body` character plays; its first when not given.
    #[arg(long)]
    pub(crate) body_clip: Option<String>,

    /// Number of settle frames before capturing an offscreen still.
    #[arg(long, default_value_t = 40)]
    pub(crate) frames: u32,
}

impl StudioCli {
    /// Builds a [`ClipOverride`] when `--clip` was passed.
    pub(crate) fn clip_override(&self) -> Option<ClipOverride> {
        Some(ClipOverride {
            name: self.clip.clone()?,
            at: self.clip_time,
        })
    }

    /// Builds a [`CaptureRequest`] when `--capture` was passed.
    pub(crate) fn capture_request(&self) -> Option<CaptureRequest> {
        let path = self.capture.as_ref()?.to_string_lossy().into_owned();
        let size = self
            .size
            .split_once('x')
            .and_then(|(w, h)| Some(UVec2::new(w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or(UVec2::new(1600, 900));
        let camera = match self.camera.to_ascii_lowercase().as_str() {
            "portrait" => CameraPreset::Portrait,
            "bust" => CameraPreset::Bust,
            _ => CameraPreset::FullBody,
        };
        let tab = self.tab.as_deref().and_then(|name| {
            CreatorTab::ALL
                .into_iter()
                .find(|tab| tab.label().eq_ignore_ascii_case(name))
        });
        let cast = self.cast.as_deref().and_then(|cast| {
            let (seed, role) = cast.split_once(':')?;
            Some((seed.parse().ok()?, role.to_ascii_lowercase()))
        });
        let outfit = self.outfit.as_deref().and_then(|name| {
            if name.eq_ignore_ascii_case("bare") {
                Some(UiAction::Undress)
            } else {
                crate::ui::outfit_by_label(name).map(UiAction::ApplyOutfitPreset)
            }
        });
        Some(CaptureRequest {
            path,
            size,
            species: self.species.clone(),
            outfit,
            expression: self.expression.clone(),
            hero: self.hero.as_deref().and_then(HeroPreset::from_name),
            camera,
            tab,
            hide_ui: self.hide_ui,
            walk: self.walk,
            cast,
            yaw: self.yaw,
            zoom: self.zoom,
            hide: self.hide.clone(),
            settle_frames: self.frames,
            frame: 0,
            target: None,
        })
    }
}

/// What one offscreen run renders.
#[derive(Resource)]
pub(crate) struct CaptureRequest {
    path: String,
    size: UVec2,
    hero: Option<HeroPreset>,
    /// `--species KEY`, applied after the look.
    species: Option<String>,
    /// `--outfit NAME`, applied after the look.
    outfit: Option<UiAction>,
    /// `--expression NAME`.
    expression: Option<String>,
    camera: CameraPreset,
    tab: Option<CreatorTab>,
    hide_ui: bool,
    walk: bool,
    /// `--cast SEED:ROLE`: a person made from a data-driven [`ashlar_people_cast::RoleTable`].
    cast: Option<(u64, String)>,
    yaw: Option<f32>,
    zoom: Option<f32>,
    /// Entity names to hide, for finding which mesh draws a stray fragment.
    hide: Vec<String>,
    settle_frames: u32,
    frame: u32,
    target: Option<Handle<Image>>,
}

/// Points the studio camera at an image the size of the requested still.
pub(crate) fn retarget_camera(
    mut commands: Commands,
    mut request: ResMut<CaptureRequest>,
    mut images: ResMut<Assets<Image>>,
    cameras: Query<Entity, With<Camera3d>>,
) {
    let image = Image::new_target_texture(
        request.size.x,
        request.size.y,
        TextureFormat::Rgba8UnormSrgb,
        None,
    );
    let handle = images.add(image);
    for camera in &cameras {
        commands
            .entity(camera)
            .insert(RenderTarget::from(handle.clone()));
    }
    request.target = Some(handle);
}

/// Applies the requested look, waits for the cloth to settle, then saves and exits.
pub(crate) fn drive_capture(
    mut commands: Commands,
    mut request: ResMut<CaptureRequest>,
    mut state: ResMut<ViewerState>,
    mut pending: ResMut<PendingUiActions>,
    mut orbit: Query<&mut crate::OrbitCamera>,
    named: Query<(Entity, &Name)>,
) {
    request.frame += 1;
    match request.frame {
        2 => {
            if let Some(hero) = request.hero {
                pending.0.push(UiAction::ApplyHeroPreset(hero));
            }
            if let Some((seed, role)) = request.cast.clone() {
                pending.0.push(UiAction::ApplyCast(seed, role));
            }
            if let Some(species) = request.species.clone() {
                pending.0.push(UiAction::SetSpecies(species));
            }
            if let Some(outfit) = request.outfit.clone() {
                pending.0.push(outfit);
            }
            if let Some(wanted) = request.expression.clone() {
                let mut expression = state.expression;
                for _ in 0..8 {
                    if format!("{expression:?}").eq_ignore_ascii_case(&wanted) {
                        break;
                    }
                    pending.0.push(UiAction::CycleExpression);
                    expression = expression.next();
                }
            }
            if let Some(tab) = request.tab {
                pending.0.push(UiAction::SelectTab(tab));
            }
            if request.walk {
                state.anim_mode = AnimMode::Idle;
                pending.0.push(UiAction::CycleAnim);
            }
            state.show_ui = !request.hide_ui;
            let mut steps = 0;
            let mut preset = state.camera_preset;
            while preset != request.camera && steps < 3 {
                pending.0.push(UiAction::CycleCamera);
                preset = preset.next();
                steps += 1;
            }
        }
        4 => {
            for mut cam in &mut orbit {
                if let Some(yaw) = request.yaw {
                    cam.yaw = yaw.to_radians();
                }
                if let Some(zoom) = request.zoom {
                    cam.distance /= zoom;
                    cam.target.y += 0.012 * (zoom - 1.0);
                }
            }
        }
        12 => {
            for (entity, name) in &named {
                if request.hide.iter().any(|hidden| hidden == name.as_str()) {
                    commands.entity(entity).insert(Visibility::Hidden);
                }
            }
        }
        frame if frame == request.settle_frames => {
            let Some(target) = request.target.clone() else {
                return;
            };
            commands
                .spawn(Screenshot::image(target))
                .observe(save_to_disk(request.path.clone()))
                .observe(
                    |_: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>| {
                        exit.write(AppExit::Success);
                    },
                );
        }
        _ => {}
    }
}
