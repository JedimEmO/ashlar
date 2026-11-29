//! A cooked character shown by path, in place of the studio's own person:
//! `people-studio --body out/fox.body`, as `ashlar-people-packer cook-character` writes
//! one. It plays the clip `--body-clip` names, or its first, and loops it.
//!
//! The file is read as a game reads it, through the asset server, with the directory it is
//! in as an asset source of its own.

use std::path::Path;

use ashlar_people_bevy::{PersonAnimation, PersonBody, PersonClips, PersonSpawned};
use bevy::{asset::io::AssetSourceBuilder, prelude::*};

use crate::{ViewerState, capture::StudioCli};

/// The asset source the shown character's directory is read through.
const SOURCE: &str = "shown";

/// The character shown, by its file's name in [`SOURCE`], and the clip it plays.
#[derive(Resource, Clone, Debug)]
struct Shown {
    file: String,
    clip: Option<String>,
}

/// On the shown character.
#[derive(Component)]
struct ShownCharacter;

/// Makes the directory of `--body` an asset source. It must be called before the asset
/// plugin is added.
pub(crate) fn register(app: &mut App, cli: &StudioCli) {
    let Some(path) = &cli.body else {
        return;
    };
    // Absolute: Bevy reads a relative source from beside the executable, not from where
    // the studio was started.
    let directory = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let directory = directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_path_buf());
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    app.register_asset_source(
        SOURCE,
        AssetSourceBuilder::platform_default(&directory.to_string_lossy(), None),
    )
    .insert_resource(Shown {
        file,
        clip: cli.body_clip.clone(),
    });
}

/// Spawns the shown character, plays its clip and hides the studio's own person.
pub(crate) fn configure(app: &mut App) {
    app.add_systems(Startup, spawn_shown.run_if(resource_exists::<Shown>))
        .add_systems(
            Update,
            (play_shown, hide_studio_person).run_if(resource_exists::<Shown>),
        );
}

fn spawn_shown(mut commands: Commands, server: Res<AssetServer>, shown: Res<Shown>) {
    commands.spawn((
        Name::new("shown character"),
        ShownCharacter,
        PersonBody(server.load(format!("{SOURCE}://{}", shown.file))),
        Transform::IDENTITY,
        Visibility::default(),
    ));
}

fn play_shown(
    shown: Res<Shown>,
    mut people: Query<
        (&PersonClips, &mut PersonAnimation),
        (With<ShownCharacter>, Added<PersonSpawned>),
    >,
) {
    for (clips, mut animation) in &mut people {
        let clip = shown
            .clip
            .clone()
            .or_else(|| clips.0.clips().first().map(|clip| clip.name.clone()));
        animation.clip = clip;
        animation.playing = true;
    }
}

fn hide_studio_person(state: Res<ViewerState>, mut visibility: Query<&mut Visibility>) {
    if let Some(root) = state.current_root
        && let Ok(mut shown) = visibility.get_mut(root)
        && *shown != Visibility::Hidden
    {
        *shown = Visibility::Hidden;
    }
}
