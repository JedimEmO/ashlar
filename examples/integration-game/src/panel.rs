//! The panel: what a stranger steers the demo with.
//!
//! Somebody who opens the page has never heard of `F4`. The panel is a small
//! box in the bottom right corner with four rows of buttons and two lines of
//! help:
//!
//! ```text
//! ashlar                          F1 hides
//! Place    hamlet  station  metropolis
//! Look     plain  soft  heavy  paint
//! Time     dawn  noon  dusk  night
//! Weather  clear  storm
//! W A S D move, Shift walks, Space jumps, E uses
//! Click looks around, Esc frees the mouse
//! ```
//!
//! The station adds a line that says how to get out of the airlock, when the
//! visit starts in it.
//!
//! The buttons do what the keys do. A look is [`Looks::select`], a time sets
//! [`DayCycle::hour`] and leaves the day running, and the weather is
//! [`Weather::storm`]. The row a place has no use for is left out: the
//! station has no weather.
//!
//! A place is another world with another sky, and the game builds one of them
//! when it starts. So a place's button starts the game again there: a browser
//! opens the page with `?place=` ([`crate::page`]), and a native run starts
//! its own program again with `--place` and ends. The look goes with it.
//!
//! The mouse looks around while it is captured, and then it cannot press a
//! button. `Esc` frees it, and a click on the panel does not capture it
//! again ([`over_panel`]). `F1` hides the panel and shows it.
//!
//! The panel is in a window only. `main.rs` adds it when the run is not
//! headless, so no still and no tour has it, and `--no-panel` and `?panel=0`
//! leave it out of a window too.
use bevy::{
    picking::{hover::Hovered, pointer::PointerButton},
    prelude::*,
};

use crate::{
    hud::LoadingScreen,
    look::Looks,
    place::Place,
    sky::{DayCycle, Weather},
};

/// Text.
const TEXT: Color = Color::srgb(0.93, 0.91, 0.86);
/// Text that matters less: the row names and the help.
const DIM: Color = Color::srgb(0.68, 0.66, 0.61);
/// The button that is on.
const ACCENT: Color = Color::srgb(0.86, 0.68, 0.36);
/// A place whose files are not there.
const ABSENT: Color = Color::srgb(0.42, 0.41, 0.39);
/// The panel's ground and its 1 px border.
const GROUND: Color = Color::srgba(0.06, 0.065, 0.07, 0.86);
const EDGE: Color = Color::srgba(0.36, 0.34, 0.30, 0.7);
/// A button's ground, at rest, under the pointer and on.
const BUTTON: Color = Color::srgba(1.0, 1.0, 1.0, 0.05);
const BUTTON_HOVER: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);
const BUTTON_ON: Color = Color::srgba(0.86, 0.68, 0.36, 0.20);

/// The text's size, pixels.
const SIZE: f32 = 13.0;

/// The hours the time buttons set, and the names on them.
pub const TIMES: [(&str, f32); 4] = [
    ("dawn", 6.5),
    ("noon", 12.0),
    ("dusk", 17.5),
    ("night", 23.0),
];

/// The time button that is on at `hour`: the one whose part of the day it
/// is. Dawn is 05:00 to 09:00, noon to 16:00, dusk to 19:30, and night the
/// rest.
#[must_use]
pub fn time_at(hour: f32) -> &'static str {
    match hour {
        h if (5.0..9.0).contains(&h) => "dawn",
        h if (9.0..16.0).contains(&h) => "noon",
        h if (16.0..19.5).contains(&h) => "dusk",
        _ => "night",
    }
}

/// What a button does.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum Press {
    /// Start the game again in this place.
    Place(Place),
    /// Turn on the look at this index of [`Looks::all`].
    Look(usize),
    /// Set the hour.
    Hour(f32),
    /// Bring the storm in, or send it away.
    Storm(bool),
    /// Hide the panel.
    Hide,
}

/// The panel's root. [`over_panel`] reads its [`Hovered`].
#[derive(Component)]
pub struct PanelRoot;

/// A button's label, to colour it when it is on.
#[derive(Component)]
struct ButtonLabel;

/// A place the panel asked for, for the system that leaves for it.
#[derive(Resource, Default)]
struct Leaving(Option<Place>);

/// Registers the panel. `main.rs` adds it to a run with a window.
pub fn plugin(app: &mut App) {
    app.init_resource::<Leaving>()
        .add_systems(Startup, spawn)
        .add_systems(Update, (keys, light, leave));
}

/// Whether the pointer is on the panel, so a click there presses a button
/// and does not capture the mouse.
#[must_use]
pub fn over_panel(panels: &Query<&Hovered, With<PanelRoot>>) -> bool {
    panels.iter().any(Hovered::get)
}

/// Whether `place` can be walked: its world's manifest is under the asset
/// root. A browser cannot look, so there it is every place the build was
/// told it has, `ASHLAR_PLACES` when it was compiled, a list with commas,
/// and every place when that is unset.
#[must_use]
pub fn cooked(place: Place) -> bool {
    if cfg!(target_arch = "wasm32") {
        option_env!("ASHLAR_PLACES").is_none_or(|list| {
            list.split(',')
                .any(|name| Place::parse(name) == Some(place))
        })
    } else {
        std::path::Path::new(crate::ASSETS)
            .join(place.manifest())
            .exists()
    }
}

/// The name on a place's button. The settlement is a hamlet to somebody who
/// has not read the code.
#[must_use]
pub fn place_label(place: Place) -> &'static str {
    match place {
        Place::Settlement => "hamlet",
        other => other.name(),
    }
}

fn label(text: &str, color: Color) -> impl Bundle {
    (
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(SIZE),
            ..default()
        },
        TextColor(color),
        Pickable::IGNORE,
    )
}

/// A row: its name, then its buttons.
fn row(panel: &mut ChildSpawnerCommands, name: &str, buttons: &[(&str, Press, bool)]) {
    panel
        .spawn(Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(4.0),
            ..default()
        })
        .with_children(|cells| {
            cells.spawn((
                label(name, DIM),
                Node {
                    width: Val::Px(62.0),
                    ..default()
                },
            ));
            for &(name, press, there) in buttons {
                let mut button = cells.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(7.0), Val::Px(3.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(BUTTON),
                ));
                button.with_child((label(name, if there { TEXT } else { ABSENT }), ButtonLabel));
                if there {
                    button.insert((press, Hovered::default())).observe(pressed);
                }
            }
        });
}

fn spawn(
    mut commands: Commands,
    place: Option<Res<Place>>,
    looks: Option<Res<Looks>>,
    arrive: Option<Res<crate::page::Arrive>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    let places: Vec<(&str, Press, bool)> = Place::ALL
        .iter()
        .map(|&place| (place_label(place), Press::Place(place), cooked(place)))
        .collect();
    let looks: Vec<(&str, Press, bool)> = looks
        .map(|looks| looks.names())
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, name)| (name, Press::Look(index), true))
        .collect();
    let times = TIMES.map(|(name, hour)| (name, Press::Hour(hour), true));
    commands
        .spawn((
            PanelRoot,
            Name::new("panel"),
            Hovered::default(),
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(12.0),
                bottom: Val::Px(12.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(GROUND),
            BorderColor::all(EDGE),
            // Over the play layer's HUD and under the loading screen.
            GlobalZIndex(5),
            // Until the place is in; the loading screen is all there is to see.
            Visibility::Hidden,
        ))
        .with_children(|panel| {
            panel
                .spawn(Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(24.0),
                    ..default()
                })
                .with_children(|top| {
                    top.spawn(label("ashlar", ACCENT));
                    top.spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(7.0), Val::Px(3.0)),
                            border_radius: BorderRadius::all(Val::Px(3.0)),
                            ..default()
                        },
                        BackgroundColor(BUTTON),
                        Press::Hide,
                        Hovered::default(),
                    ))
                    .observe(pressed)
                    .with_child((label("F1 hides", DIM), ButtonLabel));
                });
            row(panel, "Place", &places);
            row(panel, "Look", &looks);
            row(panel, "Time", &times);
            if place != Place::Station {
                row(
                    panel,
                    "Weather",
                    &[
                        ("clear", Press::Storm(false), true),
                        ("storm", Press::Storm(true), true),
                    ],
                );
            }
            panel.spawn((
                label("W A S D move, Shift walks, Space jumps, E uses", DIM),
                Node {
                    margin: UiRect::top(Val::Px(4.0)),
                    ..default()
                },
            ));
            panel.spawn(label("Click looks around, Esc frees the mouse", DIM));
            if place == Place::Station && arrive.is_none() {
                // The station starts shut in its collar, facing a door that
                // no key opens, unless the visit starts past it.
                panel.spawn(label("E on the airlock's panel lets you in", DIM));
            }
        });
}

/// A press on a button does what it says.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn pressed(
    press: On<PointerPress>,
    buttons: Query<&Press>,
    mut looks: Option<ResMut<Looks>>,
    mut day: ResMut<DayCycle>,
    mut weather: ResMut<Weather>,
    mut leaving: ResMut<Leaving>,
    place: Option<Res<Place>>,
    mut panels: Query<&mut Visibility, With<PanelRoot>>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok(&pressed) = buttons.get(press.entity) else {
        return;
    };
    match pressed {
        Press::Place(to) => {
            if place.is_none_or(|place| *place != to) {
                leaving.0 = Some(to);
            }
        }
        Press::Look(index) => {
            if let Some(looks) = looks.as_mut()
                && looks.current != index
                && index < looks.all.len()
            {
                looks.current = index;
            }
        }
        Press::Hour(hour) => day.hour = hour,
        Press::Storm(storm) => weather.storm = storm,
        Press::Hide => {
            for mut visibility in &mut panels {
                *visibility = Visibility::Hidden;
            }
        }
    }
}

/// `F1` hides the panel and shows it, and it first shows when the loading
/// screen has gone.
fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    loading: Query<(), With<LoadingScreen>>,
    mut shown: Local<bool>,
    mut panels: Query<&mut Visibility, With<PanelRoot>>,
) {
    if !loading.is_empty() {
        return;
    }
    let toggled = keys.is_some_and(|keys| keys.just_pressed(KeyCode::F1));
    for mut visibility in &mut panels {
        if !*shown {
            *visibility = Visibility::Inherited;
        } else if toggled {
            visibility.toggle_inherited_hidden();
        }
    }
    *shown = true;
}

/// Light the button under the pointer and the ones that are on.
fn light(
    looks: Option<Res<Looks>>,
    day: Res<DayCycle>,
    weather: Res<Weather>,
    place: Option<Res<Place>>,
    mut buttons: Query<(&Press, &Hovered, &mut BackgroundColor, &Children)>,
    mut labels: Query<&mut TextColor, With<ButtonLabel>>,
) {
    let place = place.map_or(Place::Settlement, |place| *place);
    let now = time_at(day.hour);
    for (press, hovered, mut ground, children) in &mut buttons {
        let on = match *press {
            Press::Place(to) => to == place,
            Press::Look(index) => looks.as_ref().is_some_and(|looks| looks.current == index),
            Press::Hour(hour) => time_at(hour) == now,
            Press::Storm(storm) => weather.storm == storm,
            Press::Hide => false,
        };
        let wanted = if on {
            BUTTON_ON
        } else if hovered.get() {
            BUTTON_HOVER
        } else {
            BUTTON
        };
        if ground.0 != wanted {
            ground.0 = wanted;
        }
        let text = match (on, *press) {
            (true, _) => ACCENT,
            (false, Press::Hide) => DIM,
            (false, _) => TEXT,
        };
        for &child in children {
            if let Ok(mut color) = labels.get_mut(child)
                && color.0 != text
            {
                color.0 = text;
            }
        }
    }
}

/// The arguments a native run starts again with: its own, with the place and
/// the look replaced by `place` and `look`.
#[must_use]
pub fn arguments_for(own: &[String], place: Place, look: &str) -> Vec<String> {
    let mut arguments = Vec::with_capacity(own.len() + 4);
    let mut own = own.iter();
    while let Some(argument) = own.next() {
        if argument == "--place" || argument == "--look" {
            own.next();
        } else {
            arguments.push(argument.clone());
        }
    }
    arguments.extend(["--place", place.name(), "--look", look].map(str::to_owned));
    arguments
}

/// Start the game again in the place a button asked for, in the look that is
/// on. A browser opens the page with the place in its query; a native run
/// starts its own program again and ends.
fn leave(
    mut leaving: ResMut<Leaving>,
    looks: Option<Res<Looks>>,
    #[cfg(not(target_arch = "wasm32"))] mut exit: MessageWriter<AppExit>,
) {
    let Some(place) = leaving.0.take() else {
        return;
    };
    let look = looks.map_or("soft", |looks| looks.look().name);
    #[cfg(target_arch = "wasm32")]
    {
        let search = format!("?place={}&look={look}", place.name());
        let gone =
            web_sys::window().is_some_and(|window| window.location().set_search(&search).is_ok());
        if !gone {
            warn!("could not open {search}");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let own: Vec<String> = std::env::args().skip(1).collect();
        let started = std::env::current_exe().and_then(|program| {
            std::process::Command::new(program)
                .args(arguments_for(&own, place, look))
                .spawn()
        });
        match started {
            Ok(_) => {
                exit.write(AppExit::Success);
            }
            Err(error) => warn!("could not start the game in the {}: {error}", place.name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_time_button_is_on_at_its_own_hour_and_one_is_on_at_every_hour() {
        for (name, hour) in TIMES {
            assert_eq!(time_at(hour), name);
        }
        for half_hour in 0_u8..48 {
            let name = time_at(f32::from(half_hour) * 0.5);
            assert!(TIMES.iter().any(|(time, _)| *time == name));
        }
    }

    #[test]
    fn a_native_run_starts_again_with_the_place_and_the_look_replaced() {
        let own = [
            "--handheld",
            "--place",
            "station",
            "--look",
            "plain",
            "--no-close-ups",
        ]
        .map(str::to_owned);
        assert_eq!(
            arguments_for(&own, Place::Settlement, "paint"),
            [
                "--handheld",
                "--no-close-ups",
                "--place",
                "settlement",
                "--look",
                "paint"
            ]
        );
        assert_eq!(
            arguments_for(&[], Place::Station, "soft"),
            ["--place", "station", "--look", "soft"]
        );
    }

    #[test]
    fn the_settlement_is_a_hamlet_on_its_button() {
        assert_eq!(place_label(Place::Settlement), "hamlet");
        assert_eq!(place_label(Place::Station), "station");
    }
}
