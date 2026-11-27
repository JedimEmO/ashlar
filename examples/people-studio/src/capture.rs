//! Offscreen stills: `people-studio --capture out.png [--hero mira] [--camera portrait]`.
//!
//! The studio renders to an image instead of a window, saves it and exits, so a
//! look can be checked from a script or by an agent without a desktop session.

use bevy::{
    camera::RenderTarget,
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};

use crate::{
    AnimMode, CameraPreset, PendingUiActions, ViewerState,
    ui::{CreatorTab, HeroPreset, UiAction},
};

/// What one offscreen run renders.
#[derive(Resource)]
pub(crate) struct CaptureRequest {
    path: String,
    size: UVec2,
    hero: Option<HeroPreset>,
    camera: CameraPreset,
    tab: Option<CreatorTab>,
    hide_ui: bool,
    walk: bool,
    /// `--cast SEED:ROLE`: a person made by `ashlar-people-cast`.
    cast: Option<(u64, ashlar_people_cast::Role)>,
    yaw: Option<f32>,
    zoom: Option<f32>,
    /// Entity names to hide, for finding which mesh draws a stray fragment.
    hide: Vec<String>,
    settle_frames: u32,
    frame: u32,
    target: Option<Handle<Image>>,
}

impl CaptureRequest {
    /// Reads `--capture` and its options from the command line.
    pub(crate) fn from_args() -> Option<Self> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
        };
        let path = value("--capture")?.to_owned();
        let size = value("--size")
            .and_then(|s| s.split_once('x'))
            .and_then(|(w, h)| Some(UVec2::new(w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or(UVec2::new(1600, 900));
        Some(Self {
            path,
            size,
            hero: value("--hero").and_then(HeroPreset::from_name),
            camera: match value("--camera") {
                Some("portrait") => CameraPreset::Portrait,
                Some("bust") => CameraPreset::Bust,
                _ => CameraPreset::FullBody,
            },
            tab: value("--tab").and_then(|name| {
                CreatorTab::ALL
                    .into_iter()
                    .find(|tab| tab.label().eq_ignore_ascii_case(name))
            }),
            hide_ui: args.iter().any(|a| a == "--hide-ui"),
            walk: args.iter().any(|a| a == "--walk"),
            cast: value("--cast").and_then(|cast| {
                let (seed, role) = cast.split_once(':')?;
                let role = ashlar_people_cast::Role::ALL
                    .into_iter()
                    .chain(ashlar_people_cast::Role::CREW)
                    .find(|r| format!("{r:?}").eq_ignore_ascii_case(role))?;
                Some((seed.parse().ok()?, role))
            }),
            yaw: value("--yaw").and_then(|v| v.parse::<f32>().ok()),
            zoom: value("--zoom").and_then(|v| v.parse::<f32>().ok()),
            hide: value("--hide")
                .map(|names| names.split(',').map(str::to_owned).collect())
                .unwrap_or_default(),
            settle_frames: value("--frames").and_then(|v| v.parse().ok()).unwrap_or(40),
            frame: 0,
            target: None,
        })
    }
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
            if let Some((seed, role)) = request.cast {
                pending.0.push(UiAction::ApplyCast(seed, role));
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
