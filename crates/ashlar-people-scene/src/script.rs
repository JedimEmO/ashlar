//! A scene as it is written: roles, marks, a track of beats for each role and a track of
//! shots for the camera.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A staged scene, as written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Script {
    /// Who is in it.
    pub roles: Vec<Role>,
    /// Named places on the ground, world `[x, z]` (with optional `y`).
    #[serde(default)]
    pub marks: BTreeMap<String, Mark>,
    /// What each role does, by the role's name.
    #[serde(default)]
    pub tracks: BTreeMap<String, Vec<Beat>>,
    /// The camera's shots, one after another. With none the scene leaves the camera to the
    /// game.
    #[serde(default)]
    pub camera: Vec<Shot>,
    /// How beats are played.
    #[serde(default)]
    pub settings: Settings,
}

/// One part in a scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    /// What the tracks and the shots call them.
    pub name: String,
    /// Whether the scene plays without them.
    #[serde(default)]
    pub optional: bool,
    /// Entrance mark used if they start far away or unseen.
    #[serde(default)]
    pub enter: Option<String>,
    /// How far from their first mark somebody may stand and still walk there from where
    /// they are, metres.
    #[serde(default = "Role::default_within")]
    pub within: f32,
}

impl Role {
    const fn default_within() -> f32 {
        25.0
    }
}

/// A named place on the ground or an upper storey.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Where it is, world `[x, z]`.
    pub at: [f32; 2],
    /// Optional explicit vertical height `y` (metres) for multi-storey marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    /// The way somebody on it faces, in degrees about the vertical: 0 faces `+Z` and 90
    /// faces `+X`.
    #[serde(default)]
    pub facing: Option<f32>,
}

/// Something to face or look at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    /// A mark, at the height of a person's eyes.
    Mark(String),
    /// A role's eyes.
    Role(String),
    /// The camera. A role cannot turn to face it, only look at it.
    Camera,
}

/// How a walk finds its way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    /// In a straight line.
    #[default]
    Straight,
    /// By the way the game's [`Stage`](crate::Stage) finds.
    Found,
}

/// How long something lasts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Until {
    /// This many seconds.
    For(f32),
    /// Until the scene's clock reads this many seconds.
    At(f32),
    /// Until a role reaches a point of their track: the role's name and the point's.
    Reached(String, String),
}

/// A face, as weights of the head's shapes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Expression {
    /// A small smile.
    Smile,
    /// A wide smile.
    Grin,
    /// Brows down and the mouth pressed.
    Stern,
    /// Brows drawn up in the middle.
    Worried,
    /// Brows up and the eyes wide.
    Surprised,
    /// The corners of the mouth down.
    Sad,
    /// Shapes by name, each with its weight from 0 to 1.
    Shapes(Vec<(String, f32)>),
}

/// One thing a role does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Beat {
    /// Walks to a mark in the role's own walk, turning to the mark's facing if it has one.
    Walk {
        /// The mark.
        to: String,
        /// How the way there is found.
        #[serde(default)]
        way: Way,
        /// Another clip that travels to walk in, a run, in place of the role's walk.
        #[serde(default)]
        gait: Option<String>,
    },
    /// Puts the role at a mark at once, facing the mark's way if it has one: a cut.
    Place {
        /// The mark.
        at: String,
    },
    /// Turns where they stand to face something.
    Face(Target),
    /// Plays a clip, for so many seconds or once through.
    Play {
        /// The clip's name.
        clip: String,
        /// Seconds; once through when `None`.
        #[serde(default, rename = "for")]
        lasts: Option<f32>,
    },
    /// Says a line: talking clip (unless `concurrent`), mouth/viseme animation, optional
    /// audio hook, and a [`Cue::Line`](crate::Cue::Line).
    Say {
        /// What is said.
        line: String,
        /// Seconds it takes.
        #[serde(rename = "for")]
        lasts: f32,
        /// Another clip than [`Settings::talk`] to say it in.
        #[serde(default)]
        clip: Option<String>,
        /// Optional audio asset path or cue id for voiceover playback.
        #[serde(default)]
        audio: Option<String>,
        /// Optional authored viseme keyframes `(seconds_into_line, shape_name, weight)`.
        /// Falls back to procedural syllable mouth animation when empty.
        #[serde(default)]
        visemes: Vec<(f32, String, f32)>,
        /// When `true`, starts the line concurrently without blocking the track or forcing
        /// `Stand`, enabling walk-and-talk beats.
        #[serde(default)]
        concurrent: bool,
    },
    /// Interacts with a named prop or socket, emitting [`Cue::Interact`](crate::Cue::Interact).
    Interact {
        /// Prop / thing identifier in the world.
        prop: String,
        /// Optional target socket on the person or prop.
        #[serde(default)]
        socket: Option<String>,
        /// Optional clip played while interacting.
        #[serde(default)]
        clip: Option<String>,
        /// Seconds the interaction lasts (`None` = instant cue or clip duration).
        #[serde(default, rename = "for")]
        lasts: Option<f32>,
    },
    /// Presents a branching dialogue / player choice hook, emitting
    /// [`Cue::Choice`](crate::Cue::Choice).
    Choice {
        /// Choice point identifier.
        id: String,
        /// Prompt displayed to the player.
        prompt: String,
        /// Available choice labels.
        options: Vec<String>,
    },
    /// The clip the role stands in from now on while they wait or turn.
    Stand(String),
    /// Stands, in the clip they stand in, until something.
    Wait(Until),
    /// Turns the head to something, or back to the front.
    Look(Option<Target>),
    /// Puts on a face, or takes it off.
    Expression(Option<Expression>),
    /// Names this moment of the track, for other tracks and shots to wait for.
    Point(String),
    /// Sends the game a cue by name.
    Cue(String),
    /// Shows the role.
    Show,
    /// Hides the role.
    Hide,
}

/// Which side of a line between two people a camera stands on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// To the left.
    #[default]
    Left,
    /// To the right.
    Right,
}

/// Where a shot's camera stands and what it looks at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Frame {
    /// From a mark, so high, looking at something.
    Fixed {
        /// The mark it stands at.
        from: String,
        /// How high above the ground there, metres.
        #[serde(default = "Frame::default_lift")]
        lift: f32,
        /// What it looks at.
        look: Target,
    },
    /// A face filling the frame.
    CloseUp {
        /// Whose.
        on: String,
        /// Degrees round from straight in front (positive to their left).
        #[serde(default)]
        side: f32,
        /// Distance from their eyes, metres.
        #[serde(default = "Frame::default_close")]
        distance: f32,
    },
    /// Two people side on, both in the frame.
    TwoShot {
        /// One.
        a: String,
        /// The other.
        b: String,
        /// Which side of the line from `a` to `b` the camera is on.
        #[serde(default)]
        side: Side,
    },
    /// Over one person's shoulder onto the face of another.
    OverShoulder {
        /// Whose shoulder.
        of: String,
        /// Whose face.
        onto: String,
        /// Which shoulder.
        #[serde(default)]
        side: Side,
    },
}

impl Frame {
    const fn default_lift() -> f32 {
        1.6
    }

    const fn default_close() -> f32 {
        0.9
    }

    /// The roles the frame is set on.
    pub fn roles(&self) -> Vec<&str> {
        match self {
            Self::Fixed {
                look: Target::Role(role),
                ..
            } => vec![role.as_str()],
            Self::Fixed { .. } => Vec::new(),
            Self::CloseUp { on, .. } => vec![on.as_str()],
            Self::TwoShot { a, b, .. } => vec![a.as_str(), b.as_str()],
            Self::OverShoulder { of, onto, .. } => vec![of.as_str(), onto.as_str()],
        }
    }
}

/// How a camera moves during a shot, eased in and out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Move {
    /// It stays where the frame puts it.
    #[default]
    Still,
    /// It moves this many metres towards what it looks at.
    Push(f32),
    /// It turns this many degrees about the vertical, to the right.
    Pan(f32),
    /// It rises this many metres.
    Rise(f32),
}

/// One shot of the camera.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// Where the camera is and what it looks at.
    pub frame: Frame,
    /// Its vertical field of view, degrees.
    #[serde(default = "Shot::default_fov")]
    pub fov: f32,
    /// How long it lasts.
    pub lasts: Until,
    /// How it moves.
    #[serde(default, rename = "move")]
    pub motion: Move,
    /// Optional smooth transition duration (seconds) blending from the previous shot
    /// (`0.0` = hard cut).
    #[serde(default)]
    pub blend: f32,
}

impl Shot {
    const fn default_fov() -> f32 {
        40.0
    }
}

/// How the beats of a scene are played.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seconds over which one clip gives way to the next.
    pub fade: f32,
    /// Seconds over which a look moves from one thing to another.
    pub look_fade: f32,
    /// Seconds over which one face gives way to another.
    pub face_fade: f32,
    /// The clip a role stands in until a [`Beat::Stand`] says otherwise.
    pub stand: String,
    /// The clip a line is said in.
    pub talk: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fade: 0.45,
            look_fade: 0.5,
            face_fade: 0.4,
            stand: "idle".to_owned(),
            talk: "talk".to_owned(),
        }
    }
}

/// What is wrong with a script.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    /// A track, a shot or a wait names a role that is not in the script.
    #[error("no role is called `{0}`")]
    Role(String),
    /// A beat or a shot names a mark that is not in the script.
    #[error("no mark is called `{0}`")]
    Mark(String),
    /// A wait is for a point the role's track does not have.
    #[error("`{0}` has no point `{1}`")]
    Point(String, String),
    /// Two roles have one name.
    #[error("two roles are called `{0}`")]
    Twice(String),
    /// A field value is out of range, non-finite, empty, or structurally invalid.
    #[error("invalid script: {0}")]
    Invalid(String),
}

impl Script {
    /// Reads a script from RON, where optional values may be written without `Some`.
    pub fn from_ron(text: &str) -> Result<Self, ron::error::SpannedError> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(text)
    }

    /// Validates all roles, marks, targets, points, durations, camera parameters, and clips.
    #[allow(
        clippy::too_many_lines,
        reason = "comprehensive static validation of script structure and invariants"
    )]
    pub fn check(&self) -> Result<(), ScriptError> {
        let mut names = Vec::new();
        for role in &self.roles {
            if role.name.is_empty() {
                return Err(ScriptError::Invalid(
                    "role name must not be empty".to_owned(),
                ));
            }
            if names.contains(&role.name.as_str()) {
                return Err(ScriptError::Twice(role.name.clone()));
            }
            if !role.within.is_finite() || role.within < 0.0 {
                return Err(ScriptError::Invalid(format!(
                    "role `{}` has invalid within distance {}",
                    role.name, role.within
                )));
            }
            names.push(role.name.as_str());
            if let Some(enter) = &role.enter {
                self.mark(enter)?;
            }
        }
        let role = |name: &str| {
            if names.contains(&name) {
                Ok(())
            } else {
                Err(ScriptError::Role(name.to_owned()))
            }
        };
        let target = |target: &Target| match target {
            Target::Mark(mark) => self.mark(mark).map(|_| ()),
            Target::Role(name) => role(name),
            Target::Camera => Ok(()),
        };
        let until = |until: &Until| match until {
            Until::For(seconds) => {
                if !seconds.is_finite() || *seconds < 0.0 {
                    return Err(ScriptError::Invalid(format!(
                        "Until::For must be finite and non-negative, got {seconds}"
                    )));
                }
                Ok(())
            }
            Until::At(at) => {
                if !at.is_finite() || *at < 0.0 {
                    return Err(ScriptError::Invalid(format!(
                        "Until::At must be finite and non-negative, got {at}"
                    )));
                }
                Ok(())
            }
            Until::Reached(name, point) => {
                role(name)?;
                let has = self.tracks.get(name).is_some_and(|beats| {
                    beats
                        .iter()
                        .any(|beat| matches!(beat, Beat::Point(found) if found == point))
                });
                if has {
                    Ok(())
                } else {
                    Err(ScriptError::Point(name.clone(), point.clone()))
                }
            }
        };
        for (name, beats) in &self.tracks {
            role(name)?;
            let mut seen_points: BTreeSet<&str> = BTreeSet::new();
            for beat in beats {
                match beat {
                    Beat::Walk { to, .. } => {
                        self.mark(to)?;
                    }
                    Beat::Place { at } => {
                        self.mark(at)?;
                    }
                    Beat::Face(Target::Camera) => {
                        return Err(ScriptError::Invalid(format!(
                            "`{name}` cannot turn to face the camera (use Look(Some(Camera)))"
                        )));
                    }
                    Beat::Face(on) | Beat::Look(Some(on)) => target(on)?,
                    Beat::Wait(on) => until(on)?,
                    Beat::Play { clip, lasts } => {
                        if clip.is_empty() {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` has Play beat with empty clip name"
                            )));
                        }
                        if let Some(s) = lasts
                            && (!s.is_finite() || *s < 0.0)
                        {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Play(`{clip}`) duration must be finite and >= 0, got {s}"
                            )));
                        }
                    }
                    Beat::Say { lasts, .. } => {
                        if !lasts.is_finite() || *lasts <= 0.0 {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Say duration must be finite and > 0, got {lasts}"
                            )));
                        }
                    }
                    Beat::Interact { prop, lasts, .. } => {
                        if prop.is_empty() {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Interact prop must not be empty"
                            )));
                        }
                        if let Some(s) = lasts
                            && (!s.is_finite() || *s < 0.0)
                        {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Interact duration must be finite and >= 0, got {s}"
                            )));
                        }
                    }
                    Beat::Choice { id, options, .. } => {
                        if id.is_empty() || options.is_empty() {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Choice must have non-empty id and at least one option"
                            )));
                        }
                    }
                    Beat::Stand(clip) => {
                        if clip.is_empty() {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` Stand clip must not be empty"
                            )));
                        }
                    }
                    Beat::Point(pt) => {
                        if pt.is_empty() {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` has empty Point name"
                            )));
                        }
                        if !seen_points.insert(pt.as_str()) {
                            return Err(ScriptError::Invalid(format!(
                                "`{name}` defines duplicate Point `{pt}`"
                            )));
                        }
                    }
                    Beat::Look(None)
                    | Beat::Expression(_)
                    | Beat::Cue(_)
                    | Beat::Show
                    | Beat::Hide => {}
                }
            }
        }
        for (idx, shot) in self.camera.iter().enumerate() {
            if !shot.fov.is_finite() || shot.fov <= 0.0 || shot.fov >= 180.0 {
                return Err(ScriptError::Invalid(format!(
                    "shot {idx} has invalid fov {}",
                    shot.fov
                )));
            }
            if !shot.blend.is_finite() || shot.blend < 0.0 {
                return Err(ScriptError::Invalid(format!(
                    "shot {idx} has invalid blend duration {}",
                    shot.blend
                )));
            }
            match &shot.frame {
                Frame::Fixed {
                    from,
                    look: Target::Camera,
                    ..
                } => {
                    self.mark(from)?;
                    return Err(ScriptError::Invalid(format!(
                        "shot {idx} Frame::Fixed cannot look at Target::Camera"
                    )));
                }
                Frame::Fixed { from, look, .. } => {
                    self.mark(from)?;
                    target(look)?;
                }
                Frame::CloseUp { on, distance, .. } => {
                    role(on)?;
                    if !distance.is_finite() || *distance <= 0.0 {
                        return Err(ScriptError::Invalid(format!(
                            "shot {idx} CloseUp distance must be > 0, got {distance}"
                        )));
                    }
                }
                frame => {
                    for name in frame.roles() {
                        role(name)?;
                    }
                }
            }
            until(&shot.lasts)?;
        }
        Ok(())
    }

    /// The mark called `name`.
    pub fn mark(&self, name: &str) -> Result<&Mark, ScriptError> {
        self.marks
            .get(name)
            .ok_or_else(|| ScriptError::Mark(name.to_owned()))
    }

    /// The role called `name`.
    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.name == name)
    }
}
