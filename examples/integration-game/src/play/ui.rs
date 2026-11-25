//! The game's HUD: a crosshair, a label for what it is on, the clock, the
//! fatigue bar, the message lines, and the panels for a container, what you
//! carry and a book.
//!
//! It is Bevy UI with the default font and no image, in one style: dark
//! translucent panels, warm off-white text, an amber accent for key caps and
//! one warning colour. Every colour and size is a constant below. The layout
//! is drawn for 1280 × 800 and anchored to the edges and the centre, so it
//! holds at other sizes.
//!
//! The HUD holds no game state. Its systems run in [`PlaySet::Show`] and only
//! read the play layer's resources; a click on a panel row writes a
//! [`PanelAction`], which the play layer applies. The one thing it keeps is
//! [`Lines`], the message lines on screen, since how long a line has been up
//! is the HUD's business.
//!
//! The default font has ASCII and nothing else, so the HUD writes
//! "Day 1, 10:24" where a middle dot would go, and a count as `x3`.
//!
//! The debug line is not here; it is `hud.rs`'s, behind `F3`.
use std::fmt::Write;

use bevy::{
    picking::{hover::Hovered, pointer::PointerButton},
    prelude::*,
    ui::UiTargetCamera,
};

use super::{
    Act, Aimed, Containers, FATIGUE_MAX, Fatigue, Inventory, Panel, PanelAction, PanelKind,
    PlaySet, Resting, Say, Target, Thing, breaking::STRIKE_REACH, item, texts, things::humanize,
};
use crate::{
    SliceCamera,
    colliders::{MouseLook, Player},
    sky::{DayCycle, Weather},
};

/// Text.
pub const TEXT: Color = Color::srgb(0.93, 0.91, 0.86);
/// Text that matters less: hints, counts, the bar's name.
pub const DIM: Color = Color::srgb(0.68, 0.66, 0.61);
/// Key caps: `[E]`, `[Space]`, "eat".
pub const ACCENT: Color = Color::srgb(0.86, 0.68, 0.36);
/// A lock, and a bar running low.
pub const WARN: Color = Color::srgb(0.84, 0.42, 0.34);
/// A panel's ground.
pub const PANEL: Color = Color::srgba(0.06, 0.065, 0.07, 0.90);
/// A panel's 1 px border.
pub const EDGE: Color = Color::srgb(0.36, 0.34, 0.30);
/// The lighter ground behind the label, the clock, the bar and a message.
pub const PLATE: Color = Color::srgba(0.06, 0.065, 0.07, 0.88);
/// A plate's 1 px border.
pub const PLATE_EDGE: Color = Color::srgba(0.36, 0.34, 0.30, 0.7);
/// A row under the pointer.
pub const HOVER: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
/// The fatigue bar's empty part.
pub const BAR_BACK: Color = Color::srgba(0.0, 0.0, 0.0, 0.45);
/// The fatigue bar's full part.
pub const BAR_FILL: Color = Color::srgb(0.74, 0.66, 0.42);
/// The fatigue bar's full part below [`BAR_LOW_BELOW`].
pub const BAR_LOW: Color = WARN;
/// Fatigue under this draws the bar in [`BAR_LOW`].
pub const BAR_LOW_BELOW: f32 = 20.0;
/// The shadow under every HUD text.
pub const SHADOW: Color = Color::srgba(0.0, 0.0, 0.0, 0.85);
/// How far the shadow falls, pixels.
pub const SHADOW_OFFSET: f32 = 1.5;
/// The rest overlay's shade over the world.
pub const REST_SHADE: Color = Color::srgba(0.0, 0.0, 0.0, 0.35);

/// The target's name, pixels.
pub const NAME_SIZE: f32 = 17.0;
/// The target's hints.
pub const HINT_SIZE: f32 = 14.0;
/// A message line.
pub const MESSAGE_SIZE: f32 = 15.0;
/// The clock.
pub const CLOCK_SIZE: f32 = 15.0;
/// A panel's title.
pub const TITLE_SIZE: f32 = 19.0;
/// A panel's row, and a book's body.
pub const ROW_SIZE: f32 = 15.0;
/// A panel's footer, the weather under the clock, the bar's name. Nothing
/// on the HUD is smaller.
pub const FOOTER_SIZE: f32 = 13.0;

/// The crosshair's dot with nothing under it, pixels, and its opacity.
pub const DOT: (f32, f32) = (4.0, 0.55);
/// The dot over something that can be used.
pub const DOT_AIMED: (f32, f32) = (6.0, 0.90);
/// How far under the centre the target's label starts, pixels.
pub const LABEL_BELOW: f32 = 22.0;
/// How far over the centre the look hint ends, pixels.
pub const LOOK_HINT_ABOVE: f32 = 40.0;
/// The clock's distance from the top right corner.
pub const CLOCK_IN: f32 = 16.0;
/// The fatigue bar's distance from the bottom left corner.
pub const FATIGUE_IN: f32 = 24.0;
/// The fatigue bar, width and height.
pub const BAR: (f32, f32) = (180.0, 6.0);
/// How far over the bottom the message lines end.
pub const MESSAGES_ABOVE: f32 = 96.0;
/// A container's or the inventory's panel width.
pub const PANEL_WIDTH: f32 = 440.0;
/// The reading panel's width.
pub const READ_WIDTH: f32 = 480.0;
/// The most of the screen's height a panel takes, percent.
pub const PANEL_HEIGHT: f32 = 60.0;

/// Message lines on screen at once; a new one pushes the oldest off.
pub const SAY_LINES: usize = 3;
/// Seconds a message line stays.
pub const SAY_LIFE: f32 = 3.5;
/// Seconds of its life a line spends fading out.
pub const SAY_FADE: f32 = 0.6;

/// The gap between two hints on the label.
const HINT_GAP: &str = "   ";

/// A message line on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// What it says.
    pub text: String,
    /// Seconds it has been up.
    pub age: f32,
    /// Seconds it stays; infinite for a still's staged line.
    pub life: f32,
}

impl Line {
    /// A line that stays [`SAY_LIFE`] seconds.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            age: 0.0,
            life: SAY_LIFE,
        }
    }

    /// How opaque it is: whole until its last [`SAY_FADE`] seconds, then
    /// fading to nothing.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        ((self.life - self.age) / SAY_FADE).clamp(0.0, 1.0)
    }
}

/// The message lines on screen, oldest first.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Lines(pub Vec<Line>);

impl Lines {
    /// Add a line at the bottom, pushing the oldest off past [`SAY_LINES`].
    pub fn push(&mut self, line: Line) {
        self.0.push(line);
        let over = self.0.len().saturating_sub(SAY_LINES);
        self.0.drain(..over);
    }
}

/// The HUD's root, over the whole screen.
#[derive(Component)]
pub struct HudRoot;
/// The crosshair's dot.
#[derive(Component)]
pub struct Crosshair;
/// The target's label, both lines.
#[derive(Component)]
pub struct TargetLabel;
/// The label's first line, the target's name.
#[derive(Component)]
pub struct LabelName;
/// The label's second line, the keys and what they do.
#[derive(Component)]
pub struct LabelHints;
/// "Day 1, 10:24".
#[derive(Component)]
pub struct ClockLine;
/// The storm under the clock.
#[derive(Component)]
pub struct WeatherLine;
/// The full part of the fatigue bar.
#[derive(Component)]
pub struct FatigueFill;
/// The message line in this slot, from the top.
#[derive(Component)]
pub struct MessageLine(pub usize);
/// "Click to look around".
#[derive(Component)]
pub struct LookHint;
/// The shade and the clock while resting.
#[derive(Component)]
pub struct RestOverlay;
/// "Resting, 21:40".
#[derive(Component)]
pub struct RestClock;
/// The screen-wide frame that centres a panel.
#[derive(Component)]
pub struct PanelFrame;
/// The open panel itself, whose children are rebuilt when what it shows
/// changes.
#[derive(Component)]
pub struct PanelBox;
/// What a click on this row does.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RowAction(pub PanelAction);
/// The spans a text was last given, so they are rebuilt only on a change.
#[derive(Component, Default)]
pub struct Spans(String);

/// Registers the HUD: spawned once the camera is there, then shown every
/// frame from the play layer's resources.
pub fn plugin(app: &mut App) {
    app.init_resource::<Lines>()
        .add_systems(PostStartup, spawn)
        .add_systems(
            Update,
            (
                hear,
                show_target,
                show_clock,
                show_fatigue,
                show_lines,
                show_overlays,
                show_panel,
                light_rows,
            )
                .chain()
                .in_set(PlaySet::Show),
        );
}

/// A HUD text: the default font at `size` pixels, in `color`, with the
/// shadow every HUD text has.
fn label(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(value),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        TextShadow {
            offset: Vec2::splat(SHADOW_OFFSET),
            color: SHADOW,
        },
    )
}

/// A small dark plate behind a piece of the HUD, so it reads over a white
/// wall or a bright sky as well as over the night.
fn plate(node: Node) -> impl Bundle {
    (
        Node {
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..node
        },
        BackgroundColor(PLATE),
        BorderColor::all(PLATE_EDGE),
        Pickable::IGNORE,
    )
}

/// A node over the whole screen, laid out by `node`'s other fields.
fn screen(node: Node) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        top: Val::Px(0.0),
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..node
    }
}

/// The text of `line` cut into plain parts and key caps: `"[E] Open"` is
/// `[("[E]", true), (" Open", false)]`.
#[must_use]
pub fn caps(line: &str) -> Vec<(String, bool)> {
    let mut parts = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|at| open + at) else {
            break;
        };
        if open > 0 {
            parts.push((rest[..open].to_owned(), false));
        }
        parts.push((rest[open..=close].to_owned(), true));
        rest = &rest[close + 1..];
    }
    if !rest.is_empty() {
        parts.push((rest.to_owned(), false));
    }
    parts
}

/// `line`'s parts coloured: key caps in [`ACCENT`], the rest in `plain`.
fn coloured(line: &str, plain: Color) -> Vec<(String, Color)> {
    caps(line)
        .into_iter()
        .map(|(text, cap)| (text, if cap { ACCENT } else { plain }))
        .collect()
}

/// The label's first line and its colour: the name, "(empty)" after a
/// container known to hold nothing, in [`WARN`] for a lock.
#[must_use]
pub fn label_name(thing: &Thing) -> (String, Color) {
    let mut name = thing.name.clone();
    if thing.empty && !name.ends_with("(empty)") {
        name.push_str(" (empty)");
    }
    let color = if thing.act == Some(Act::Locked) {
        WARN
    } else {
        TEXT
    };
    (name, color)
}

/// The label's second line, in coloured parts: `[E] Open   [LMB] Strike`.
/// The strike is offered only within [`STRIKE_REACH`], which is shorter
/// than the reach `E` has; past it a click does nothing.
#[must_use]
pub fn label_hints(aimed: &Aimed) -> Vec<(String, Color)> {
    let thing = &aimed.thing;
    let mut lines: Vec<Vec<(String, Color)>> = Vec::new();
    let use_key = |verb: &str| coloured(&format!("[E] {verb}"), DIM);
    if let Some((verb, keyed)) = super::station::hint(thing) {
        lines.push(if keyed {
            use_key(verb)
        } else {
            vec![(verb.to_owned(), DIM)]
        });
    } else {
        lines.extend(act_hint(thing.act, use_key));
    }
    if thing.strike && aimed.distance <= STRIKE_REACH {
        lines.push(coloured("[LMB] Strike", DIM));
    }
    let mut parts = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            parts.push((HINT_GAP.to_owned(), DIM));
        }
        parts.extend(line);
    }
    parts
}

/// The hint lines for what `E` does, `use_key` making an `[E] verb` line.
fn act_hint(
    act: Option<Act>,
    use_key: impl Fn(&str) -> Vec<(String, Color)>,
) -> Vec<Vec<(String, Color)>> {
    match act {
        Some(Act::Open) => vec![use_key("Open")],
        Some(Act::Close) => vec![use_key("Close")],
        Some(Act::Locked) => vec![vec![("Locked".to_owned(), WARN)], use_key("Try")],
        Some(Act::Unlock) => vec![use_key("Unlock")],
        Some(Act::Search) => vec![use_key("Search")],
        Some(Act::Read(_)) => vec![use_key("Read")],
        Some(Act::Take(_)) => vec![use_key("Take")],
        Some(Act::Ask) => vec![use_key("Ask")],
        None => Vec::new(),
    }
}

/// "Day 2, 21:30": the day and the hour, to the minute it has reached.
#[must_use]
pub fn clock(day: &DayCycle) -> String {
    format!("Day {}, {}", day.day, time_of_day(day.hour))
}

/// "21:30".
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "minutes of a day"
)]
pub fn time_of_day(hour: f32) -> String {
    // A hair over, so 23 h 10 min written as a fraction reads 23:10.
    let minutes = ((hour.rem_euclid(24.0) * 60.0 + 1e-3).floor() as u32) % (24 * 60);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// What the storm is doing, or nothing when it is dry.
#[must_use]
pub fn weather_line(weather: &Weather) -> Option<&'static str> {
    if weather.level <= 0.0 {
        None
    } else if weather.level >= 1.0 {
        Some("storm")
    } else if weather.storm {
        Some("storm coming")
    } else {
        Some("storm passing")
    }
}

/// How an item reads in a row: "Tallow candle", "Keep's iron key".
#[must_use]
pub fn row_name(id: &str) -> String {
    let Some(item) = item(id) else {
        return humanize(id);
    };
    let name = ["a ", "an ", "the "]
        .iter()
        .find_map(|article| item.name.strip_prefix(article))
        .unwrap_or(item.name);
    let mut out = name.to_owned();
    if let Some(first) = out.get(..1) {
        out.replace_range(..1, &first.to_uppercase());
    }
    out
}

/// Spawn the HUD, aimed at the slice's camera so a headless image gets it
/// too. Hidden parts start hidden.
#[allow(
    clippy::too_many_lines,
    reason = "the HUD's whole tree, one piece after another"
)]
fn spawn(mut commands: Commands, cameras: Query<Entity, With<SliceCamera>>) {
    let mut root = commands.spawn((
        HudRoot,
        Name::new("hud"),
        screen(Node::default()),
        Pickable::IGNORE,
        GlobalZIndex(1),
    ));
    if let Some(camera) = cameras.iter().next() {
        root.insert(UiTargetCamera(camera));
    }
    root.with_children(|hud| {
        // The crosshair, dead centre.
        hud.spawn((
            screen(Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            }),
            Pickable::IGNORE,
        ))
        .with_child((
            Crosshair,
            Node {
                width: Val::Px(DOT.0),
                height: Val::Px(DOT.0),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(TEXT.with_alpha(DOT.1)),
            Pickable::IGNORE,
        ));
        // The target's label, under the centre.
        hud.spawn((
            TargetLabel,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                top: Val::Percent(50.0),
                margin: UiRect::top(Val::Px(LABEL_BELOW)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .with_children(|label_box| {
            label_box
                .spawn(plate(Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(3.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                    ..default()
                }))
                .with_children(|plate| {
                    plate.spawn((LabelName, label("", NAME_SIZE, TEXT)));
                    plate.spawn((LabelHints, Spans::default(), label("", HINT_SIZE, DIM)));
                });
        });
        // The clock, top right.
        hud.spawn(plate(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(CLOCK_IN),
            right: Val::Px(CLOCK_IN),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexEnd,
            row_gap: Val::Px(2.0),
            padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
            ..default()
        }))
        .with_children(|corner| {
            corner.spawn((ClockLine, label("", CLOCK_SIZE, TEXT)));
            corner.spawn((WeatherLine, label("", FOOTER_SIZE, DIM), Visibility::Hidden));
        });
        // Fatigue, bottom left.
        hud.spawn(plate(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(FATIGUE_IN),
            bottom: Val::Px(FATIGUE_IN),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(5.0),
            padding: UiRect::new(Val::Px(10.0), Val::Px(10.0), Val::Px(6.0), Val::Px(9.0)),
            ..default()
        }))
        .with_children(|corner| {
            corner.spawn(label("Fatigue", FOOTER_SIZE, DIM));
            corner
                .spawn((
                    Node {
                        // The border is drawn outside the bar's 180 × 6.
                        width: Val::Px(BAR.0 + 2.0),
                        height: Val::Px(BAR.1 + 2.0),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BAR_BACK),
                    BorderColor::all(PLATE_EDGE),
                ))
                .with_child((
                    FatigueFill,
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BAR_FILL),
                ));
        });
        // The message lines, the newest at the bottom.
        hud.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                bottom: Val::Px(MESSAGES_ABOVE),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(2.0),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|lines| {
            for slot in 0..SAY_LINES {
                lines.spawn((
                    MessageLine(slot),
                    label("", MESSAGE_SIZE, TEXT),
                    Node {
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(3.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(PLATE),
                ));
            }
        });
        // "Click to look around", over the centre.
        hud.spawn((
            LookHint,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                bottom: Val::Percent(50.0),
                margin: UiRect::bottom(Val::Px(LOOK_HINT_ABOVE)),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .with_child((
            Node {
                padding: UiRect::axes(Val::Px(14.0), Val::Px(7.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(PANEL),
            BorderColor::all(EDGE),
            children![label("Click to look around", MESSAGE_SIZE, TEXT)],
        ));
        // The rest overlay.
        hud.spawn((
            RestOverlay,
            screen(Node {
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.0),
                ..default()
            }),
            BackgroundColor(REST_SHADE),
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .with_child((
            plate(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(10.0)),
                ..default()
            }),
            children![
                (RestClock, label("", TITLE_SIZE, TEXT)),
                label("release Z to stop", FOOTER_SIZE, DIM),
            ],
        ));
        // The panel, centred.
        hud.spawn((
            PanelFrame,
            screen(Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            }),
            Visibility::Hidden,
            Pickable::IGNORE,
        ))
        .with_child((
            PanelBox,
            Node {
                width: Val::Px(PANEL_WIDTH),
                max_height: Val::Percent(PANEL_HEIGHT),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(20.0), Val::Px(16.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(PANEL),
            BorderColor::all(EDGE),
        ));
    });
}

/// Give a text root these spans, unless it already has them.
fn write_spans(
    commands: &mut Commands,
    entity: Entity,
    spans: &mut Spans,
    parts: &[(String, Color)],
    size: f32,
) {
    let mut key = String::new();
    for (text, color) in parts {
        let _ = write!(key, "{text}\u{1f}{:?}\u{1e}", color.to_srgba());
    }
    if spans.0 == key {
        return;
    }
    spans.0 = key;
    let mut root = commands.entity(entity);
    root.despawn_related::<Children>();
    root.with_children(|text| {
        for (part, color) in parts {
            text.spawn((
                TextSpan::new(part.clone()),
                TextFont {
                    font_size: FontSize::Px(size),
                    ..default()
                },
                TextColor(*color),
            ));
        }
    });
}

/// Whether the player is the one moving the view: not loading, not in a
/// capture. No player at all counts as controlled.
fn controlled(players: &Query<&Player>) -> bool {
    players.iter().next().is_none_or(|player| player.controlled)
}

/// Turn the `Say` messages into lines, and age the lines.
fn hear(time: Res<Time>, mut says: MessageReader<Say>, mut lines: ResMut<Lines>) {
    let dt = time.delta_secs();
    for line in &mut lines.0 {
        line.age += dt;
    }
    lines.0.retain(|line| line.age < line.life);
    for say in says.read() {
        lines.push(Line::new(say.0.clone()));
    }
}

/// The crosshair grows over something it can use; the label names it.
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
fn show_target(
    mut commands: Commands,
    target: Res<Target>,
    panel: Res<Panel>,
    resting: Res<Resting>,
    players: Query<&Player>,
    mut dots: Query<(&mut Node, &mut BackgroundColor, &mut Visibility), With<Crosshair>>,
    mut boxes: Query<&mut Visibility, (With<TargetLabel>, Without<Crosshair>)>,
    mut names: Query<(&mut Text, &mut TextColor), With<LabelName>>,
    mut hints: Query<(Entity, &mut Spans), With<LabelHints>>,
) {
    let busy = panel.0.is_some() || resting.0;
    let aimed = target.0.as_ref().filter(|_| !busy && controlled(&players));
    let (size, alpha) = if aimed.is_some() { DOT_AIMED } else { DOT };
    for (mut node, mut color, mut visibility) in &mut dots {
        if node.width != Val::Px(size) {
            node.width = Val::Px(size);
            node.height = Val::Px(size);
        }
        color.set_if_neq(BackgroundColor(TEXT.with_alpha(alpha)));
        visibility.set_if_neq(if busy {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
    for mut visibility in &mut boxes {
        visibility.set_if_neq(if aimed.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    let Some(aimed) = aimed else {
        return;
    };
    let (name, color) = label_name(&aimed.thing);
    for (mut text, mut text_color) in &mut names {
        if text.0 != name {
            text.0.clone_from(&name);
        }
        text_color.set_if_neq(TextColor(color));
    }
    let parts = label_hints(aimed);
    for (entity, mut spans) in &mut hints {
        write_spans(&mut commands, entity, &mut spans, &parts, HINT_SIZE);
    }
}

/// The day and the hour, and the storm under them.
#[allow(clippy::type_complexity, reason = "a Bevy query")]
fn show_clock(
    day: Res<DayCycle>,
    weather: Res<Weather>,
    mut clocks: Query<&mut Text, With<ClockLine>>,
    mut storms: Query<(&mut Text, &mut Visibility), (With<WeatherLine>, Without<ClockLine>)>,
) {
    let line = clock(&day);
    for mut text in &mut clocks {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
    let storm = weather_line(&weather);
    for (mut text, mut visibility) in &mut storms {
        if let Some(storm) = storm
            && text.0 != storm
        {
            storm.clone_into(&mut text.0);
        }
        visibility.set_if_neq(if storm.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// The bar's full part, in the warning colour when it runs low.
fn show_fatigue(
    fatigue: Res<Fatigue>,
    mut fills: Query<(&mut Node, &mut BackgroundColor), With<FatigueFill>>,
) {
    let width = Val::Percent((fatigue.value / FATIGUE_MAX).clamp(0.0, 1.0) * 100.0);
    let color = if fatigue.value < BAR_LOW_BELOW {
        BAR_LOW
    } else {
        BAR_FILL
    };
    for (mut node, mut fill) in &mut fills {
        if node.width != width {
            node.width = width;
        }
        fill.set_if_neq(BackgroundColor(color));
    }
}

/// The lines into their slots, the newest in the bottom one, each as opaque
/// as its age allows.
fn show_lines(
    lines: Res<Lines>,
    mut slots: Query<(
        &MessageLine,
        &mut Text,
        &mut TextColor,
        &mut TextShadow,
        &mut Node,
        &mut BackgroundColor,
    )>,
) {
    let empty = SAY_LINES.saturating_sub(lines.0.len());
    for (slot, mut text, mut color, mut shadow, mut node, mut ground) in &mut slots {
        let line = slot
            .0
            .checked_sub(empty)
            .and_then(|index| lines.0.get(index));
        let display = if line.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let Some(line) = line else {
            continue;
        };
        if text.0 != line.text {
            text.0.clone_from(&line.text);
        }
        let opacity = line.opacity();
        color.set_if_neq(TextColor(TEXT.with_alpha(opacity)));
        ground.set_if_neq(BackgroundColor(PLATE.with_alpha(PLATE.alpha() * opacity)));
        shadow.set_if_neq(TextShadow {
            offset: Vec2::splat(SHADOW_OFFSET),
            color: SHADOW.with_alpha(SHADOW.alpha() * opacity),
        });
    }
}

/// The look hint while the cursor is free, and the rest overlay while
/// resting.
#[allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a Bevy system's parameters are its inputs"
)]
fn show_overlays(
    look: Option<Res<MouseLook>>,
    panel: Res<Panel>,
    resting: Res<Resting>,
    day: Res<DayCycle>,
    players: Query<&Player>,
    mut hints: Query<&mut Visibility, With<LookHint>>,
    mut overlays: Query<&mut Visibility, (With<RestOverlay>, Without<LookHint>)>,
    mut clocks: Query<&mut Text, With<RestClock>>,
) {
    let captured = look.is_some_and(|look| look.captured);
    let free = !captured && controlled(&players) && panel.0.is_none() && !resting.0;
    let shown = |on: bool| {
        if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        }
    };
    for mut visibility in &mut hints {
        visibility.set_if_neq(shown(free));
    }
    for mut visibility in &mut overlays {
        visibility.set_if_neq(shown(resting.0));
    }
    if resting.0 {
        let line = format!("Resting, {}", time_of_day(day.hour));
        for mut text in &mut clocks {
            if text.0 != line {
                text.0.clone_from(&line);
            }
        }
    }
}

/// What the open panel shows, as a key that changes when it must be rebuilt.
fn panel_key(panel: &Panel, containers: &Containers, inventory: &Inventory) -> String {
    match &panel.0 {
        None => String::new(),
        Some(PanelKind::Container { state, name }) => {
            format!("c {state} {name} {:?}", containers.0.get(state))
        }
        Some(PanelKind::Inventory) => format!("i {:?}", inventory.0),
        Some(PanelKind::Read(id)) => format!("r {id}"),
    }
}

/// A row: its name on the left and whatever `right` spawns on the right.
fn row(
    rows: &mut ChildSpawnerCommands,
    action: Option<PanelAction>,
    name: &str,
    right: impl FnOnce(&mut ChildSpawnerCommands),
) {
    let mut entity = rows.spawn((
        Node {
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(Color::NONE),
    ));
    if let Some(action) = action {
        entity
            .insert((Hovered::default(), RowAction(action)))
            .observe(press_row);
    }
    entity.with_children(|cells| {
        cells.spawn(label(name, ROW_SIZE, TEXT));
        cells
            .spawn(Node {
                column_gap: Val::Px(14.0),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(right);
    });
}

/// A footer: key caps in the accent, the rest dim.
fn footer(panel: &mut ChildSpawnerCommands, line: &str) {
    let mut root = panel.spawn((
        label("", FOOTER_SIZE, DIM),
        Node {
            margin: UiRect::top(Val::Px(12.0)),
            ..default()
        },
    ));
    root.with_children(|text| {
        for (part, color) in coloured(line, DIM) {
            text.spawn((
                TextSpan::new(part),
                TextFont {
                    font_size: FontSize::Px(FOOTER_SIZE),
                    ..default()
                },
                TextColor(color),
            ));
        }
    });
}

/// The panel's title and the rule under it.
fn title(panel: &mut ChildSpawnerCommands, name: &str) {
    panel.spawn(label(name, TITLE_SIZE, TEXT));
    panel.spawn((
        Node {
            height: Val::Px(1.0),
            margin: UiRect::vertical(Val::Px(10.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(EDGE),
    ));
}

/// The rows' column, which shrinks and clips when a panel would be taller
/// than [`PANEL_HEIGHT`].
fn rows_node() -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(2.0),
        flex_shrink: 1.0,
        min_height: Val::Px(0.0),
        overflow: Overflow::clip_y(),
        ..default()
    }
}

/// Show the open panel, rebuilt whenever what it shows changes.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "a Bevy system's parameters are its inputs, and a panel is three panels"
)]
fn show_panel(
    mut commands: Commands,
    panel: Res<Panel>,
    containers: Res<Containers>,
    inventory: Res<Inventory>,
    mut frames: Query<&mut Visibility, With<PanelFrame>>,
    mut boxes: Query<(Entity, &mut Node), With<PanelBox>>,
    mut shown: Local<Option<String>>,
) {
    let key = panel_key(&panel, &containers, &inventory);
    if shown.as_deref() == Some(key.as_str()) {
        return;
    }
    *shown = Some(key);
    for mut visibility in &mut frames {
        visibility.set_if_neq(if panel.0.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    let Some(kind) = &panel.0 else {
        return;
    };
    for (entity, mut node) in &mut boxes {
        let width = Val::Px(if matches!(kind, PanelKind::Read(_)) {
            READ_WIDTH
        } else {
            PANEL_WIDTH
        });
        if node.width != width {
            node.width = width;
        }
        let mut panel_box = commands.entity(entity);
        panel_box.despawn_related::<Children>();
        panel_box.with_children(|body| match kind {
            PanelKind::Container { state, name } => {
                let stock = containers.0.get(state).cloned().unwrap_or_default();
                title(body, name);
                if stock.is_empty() {
                    body.spawn(label("Nothing inside.", ROW_SIZE, DIM));
                    footer(body, "[E] Close");
                    return;
                }
                body.spawn(rows_node()).with_children(|rows| {
                    for &(id, count) in &stock.0 {
                        row(rows, Some(PanelAction::Take(id)), &row_name(id), |right| {
                            right.spawn(label(format!("x{count}"), ROW_SIZE, DIM));
                        });
                    }
                    row(rows, Some(PanelAction::TakeAll), "Take all", |right| {
                        right.spawn(label("[Space]", ROW_SIZE, ACCENT));
                    });
                });
                footer(body, "Click to take   [Space] Take all   [E] Close");
            }
            PanelKind::Inventory => {
                title(body, "Carried");
                if inventory.0.is_empty() {
                    body.spawn(label("You carry nothing.", ROW_SIZE, DIM));
                    footer(body, "[Tab] Close");
                    return;
                }
                body.spawn(rows_node()).with_children(|rows| {
                    for &(id, count) in &inventory.0.0 {
                        let edible = item(id).is_some_and(|item| item.eat > 0.0);
                        let action = edible.then_some(PanelAction::Eat(id));
                        row(rows, action, &row_name(id), |right| {
                            right.spawn(label(format!("x{count}"), ROW_SIZE, DIM));
                            right.spawn((
                                label(
                                    if edible { "eat" } else { "-" },
                                    ROW_SIZE,
                                    if edible { ACCENT } else { DIM },
                                ),
                                Node {
                                    width: Val::Px(30.0),
                                    ..default()
                                },
                                TextLayout::new(Justify::Right, LineBreak::NoWrap),
                            ));
                        });
                    }
                });
                footer(body, "Click to eat   [Tab] Close");
            }
            PanelKind::Read(id) => {
                let (name, text) = texts::text(id).map_or_else(
                    || (humanize(id), ""),
                    |text| (text.title.to_owned(), text.body),
                );
                title(body, &name);
                // A text that shrinks with the panel measures to nothing,
                // so the body keeps its height and the panel grows to it;
                // the three texts fit inside `PANEL_HEIGHT` at 1280 × 800.
                body.spawn((
                    label(text, ROW_SIZE, TEXT),
                    Node {
                        flex_shrink: 0.0,
                        ..default()
                    },
                ));
                footer(body, "[E] Close");
            }
        });
    }
}

/// A press on a row writes its action.
fn press_row(
    press: On<PointerPress>,
    rows: Query<&RowAction>,
    mut actions: MessageWriter<PanelAction>,
) {
    if press.button != PointerButton::Primary {
        return;
    }
    if let Ok(action) = rows.get(press.entity) {
        actions.write(action.0.clone());
    }
}

/// A row under the pointer is lit.
fn light_rows(
    mut rows: Query<(&Hovered, &mut BackgroundColor), (With<RowAction>, Changed<Hovered>)>,
) {
    for (hovered, mut color) in &mut rows {
        color.0 = if hovered.get() { HOVER } else { Color::NONE };
    }
}
