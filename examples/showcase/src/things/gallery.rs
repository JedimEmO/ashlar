//! The things gallery's content: for every reference family, the buildings its stills are
//! taken of and where the camera stands for each.
//!
//! The preview's `--things` mode renders these. A sheet is one building and the stills taken
//! of it: the default thing turned round at arm's length and once under a raking light,
//! twelve seeds on a grid, each state side by side, and the levels of its class side by side,
//! shaded and in wireframe. A thing's joints are posed where they start, so a chest made
//! open is drawn open. [`ladders`] gives the preview what its manifest counts.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use ashlar::{Building, Instance, LodPolicy, Part, Pose, ValidationError};
use ashlar_things::{Family, ThingRequest};

use super::{bindings, families};

/// One picture of a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Still {
    /// What the file is called after its sheet's name: `turn-0`, `seeds`.
    pub name: String,
    /// Radians about `+Y`; zero looks at the thing's back, `PI` at its front.
    pub yaw: f32,
    /// Radians above the horizon.
    pub pitch: f32,
    /// Metres from what the sheet frames.
    pub distance: f32,
    /// Light the key from ten degrees above the main face, across it.
    pub raking: bool,
    /// Draw the triangles' edges.
    pub wireframe: bool,
}

/// One building and the stills taken of it.
#[derive(Clone, Debug)]
pub struct Sheet {
    /// The family's id with `:` as `-`: the start of every file name.
    pub name: String,
    /// What the sheet shows, for the index.
    pub title: String,
    /// The family's id.
    pub family: String,
    /// The things, bound to the showcase's materials.
    pub building: Building,
    /// The pictures.
    pub stills: Vec<Still>,
}

/// What the manifest counts for one family: its class's levels, and the default thing and
/// the twelve seeds, each as a building of one thing at level 0.
#[derive(Clone, Debug)]
pub struct Ladder {
    /// The family's id.
    pub family: String,
    /// The class's levels.
    pub levels: Vec<LodPolicy>,
    /// The thing at seed 0, defaults otherwise.
    pub default: Building,
    /// Seeds 0 to 11.
    pub seeds: Vec<(u64, Building)>,
}

/// The seeds a seed sheet shows.
pub const SEEDS: u64 = 12;

/// A family's id as a file name.
#[must_use]
pub fn file_name(family: &str) -> String {
    family.replace(':', "-")
}

/// A part with its joints posed where they start and then removed, so a mesher that draws
/// no joints draws the thing as it would stand when spawned.
#[must_use]
pub fn posed(part: &Part) -> Part {
    let mut part = part.clone();
    for element in &mut part.elements {
        let Some(joint) = element
            .joint
            .as_ref()
            .and_then(|id| part.joints.iter().find(|joint| &joint.id == id))
        else {
            continue;
        };
        let moved = joint.pose_at(joint.initial).compose(joint.frame.inverse());
        let pose = moved.compose(element.geometry.pose);
        element.geometry = element.geometry.clone().placed(pose);
        element.joint = None;
        element.standalone = false;
    }
    part.joints.clear();
    part
}

/// A building of `things`, each a part placed at its pose, bound to the showcase's
/// materials.
///
/// # Errors
///
/// What the building refuses.
pub fn building(id: &str, things: Vec<(Part, Pose)>) -> Result<Building, ValidationError> {
    let mut builder = Building::builder(id);
    let mut slots = std::collections::BTreeSet::new();
    for (k, (part, pose)) in things.into_iter().enumerate() {
        slots.extend(part.slots().into_iter().map(str::to_owned));
        builder = builder
            .instance(Instance::new(format!("thing-{k}"), &part.id).placed(pose))
            .part(part);
    }
    for (slot, key) in bindings() {
        if slots.contains(slot) {
            builder = builder.material(slot, key);
        }
    }
    builder.build()
}

/// `part` renamed.
fn renamed(part: &Part, id: String) -> Part {
    Part { id, ..part.clone() }
}

/// The requests a family's state sheet shows, labelled: each value of each state it
/// declares with a fixed list, the others at their defaults, and a few the family names
/// beyond those (a chest made open, a book open wide).
fn state_requests(family: &dyn Family) -> Vec<ThingRequest> {
    let mut requests = Vec::new();
    for spec in family.states() {
        for value in spec.values {
            requests.push(ThingRequest::seeded(0).with_state(spec.name, *value));
        }
    }
    match family.id() {
        "village:chest" | "scifi:cargo-case" => {
            requests.push(ThingRequest::seeded(0).with_state("open", "1.2"));
        }
        "village:book" => {
            requests.push(
                ThingRequest::seeded(0)
                    .with_state("state", "open")
                    .with_state("opened", "1.0"),
            );
        }
        "scifi:hand-tool" => {
            // Every one of them, laid flat as it lies by the work it is taken up for.
            for tool in super::scifi_tools::HAND_TOOLS {
                requests.push(
                    ThingRequest::seeded(0)
                        .with_param("tool", ashlar_things::Value::Choice((*tool).into()))
                        .with_state("rest", "flat"),
                );
            }
        }
        _ => {}
    }
    if requests.is_empty() {
        // A family with no states shows its range instead: small, middling and large.
        for size in [0.0, 0.5, 1.0] {
            requests.push(
                ThingRequest::seeded(0).with_param("size", ashlar_things::Value::Float(size)),
            );
        }
    }
    if family.id() == "scifi:bunk" {
        for curtain in ["open", "drawn"] {
            requests.push(
                ThingRequest::seeded(1)
                    .with_param("shell", ashlar_things::Value::Choice("pod".into()))
                    .with_state("curtain", curtain),
            );
        }
    }
    requests.dedup();
    requests
}

/// A row of things side by side along `x`, `gap` apart, centred on the origin.
fn row(things: Vec<(Part, [f64; 3])>, gap: f64) -> Vec<(Part, Pose)> {
    #[allow(clippy::cast_precision_loss, reason = "a handful of things")]
    let gaps = gap * (things.len().saturating_sub(1)) as f64;
    let total: f64 = things.iter().map(|(_, f)| f[0]).sum::<f64>() + gaps;
    let mut x = -total * 0.5;
    things
        .into_iter()
        .map(|(part, footprint)| {
            let pose = Pose::at([x + footprint[0] * 0.5, 0.0, -footprint[2] * 0.5]);
            x += footprint[0] + gap;
            (part, pose)
        })
        .collect()
}

/// How far to stand to see `extent` metres across whole.
fn fit(extent: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "metres")]
    let metres = (extent * 1.25).max(0.6) as f32;
    metres
}

/// Every family's sheets.
///
/// # Errors
///
/// What a family or a building refuses.
pub fn sheets() -> Result<Vec<Sheet>, ValidationError> {
    sheets_of(&[])
}

/// The sheets of the families whose file name holds, or is held by, one of `only`
/// (`bed`, `village-book-turn`); every family's when `only` is empty.
///
/// # Errors
///
/// What a family or a building refuses.
#[allow(clippy::too_many_lines, reason = "four sheets of one family in order")]
pub fn sheets_of(only: &[String]) -> Result<Vec<Sheet>, ValidationError> {
    let mut sheets = Vec::new();
    for family in families() {
        let id = family.id().to_owned();
        let name = file_name(&id);
        if !only.is_empty()
            && !only
                .iter()
                .any(|piece| name.contains(piece.as_str()) || piece.contains(name.as_str()))
        {
            continue;
        }
        let request = ThingRequest::seeded(0);
        let thing = family.make(&request)?;
        let footprint = family.footprint(&request);
        let centre = Pose::at([0.0, 0.0, -footprint[2] * 0.5]);
        let radius =
            (footprint[0].powi(2) + footprint[1].powi(2) + footprint[2].powi(2)).sqrt() * 0.5;
        #[allow(clippy::cast_possible_truncation, reason = "metres")]
        let near = (radius * 2.8).max(0.4) as f32;
        let mut stills: Vec<Still> = (0..4)
            .map(|k| {
                #[allow(clippy::cast_precision_loss, reason = "four turns")]
                let turn = k as f32 * FRAC_PI_2;
                Still {
                    name: format!("turn-{}", k * 90),
                    yaw: PI + turn,
                    pitch: 0.35,
                    distance: near,
                    raking: false,
                    wireframe: false,
                }
            })
            .collect();
        stills.push(Still {
            name: "turn-raking".into(),
            yaw: PI - 0.5,
            pitch: 0.3,
            distance: near * 0.8,
            raking: true,
            wireframe: false,
        });
        sheets.push(Sheet {
            name: name.clone(),
            title: format!("{id}: the default at arm's length"),
            family: id.clone(),
            building: building(
                &format!("things:{name}:turn"),
                vec![(renamed(&posed(&thing.part), format!("{name}-turn")), centre)],
            )?,
            stills,
        });

        // A thing carried in the hand, each one close, laid flat as it lies by its work.
        if id == "scifi:hand-tool" {
            for tool in super::scifi_tools::HAND_TOOLS {
                let request = ThingRequest::seeded(0)
                    .with_param("tool", ashlar_things::Value::Choice((*tool).into()))
                    .with_state("rest", "flat");
                let thing = family.make(&request)?;
                let footprint = family.footprint(&request);
                #[allow(clippy::cast_possible_truncation, reason = "metres")]
                let near = (footprint[0].hypot(footprint[2]) * 1.3).max(0.3) as f32;
                sheets.push(Sheet {
                    name: format!("{name}-{tool}"),
                    title: format!("{id}: the {tool}, flat"),
                    family: id.clone(),
                    building: building(
                        &format!("things:{name}-{tool}:flat"),
                        vec![(
                            renamed(&posed(&thing.part), format!("{name}-{tool}")),
                            Pose::at([0.0, 0.0, -footprint[2] * 0.5]),
                        )],
                    )?,
                    stills: [
                        ("front", PI - 0.6, 0.7, false),
                        ("raking", PI + 0.5, 0.35, true),
                    ]
                    .into_iter()
                    .map(|(still, yaw, pitch, raking)| Still {
                        name: still.into(),
                        yaw,
                        pitch,
                        distance: near,
                        raking,
                        wireframe: false,
                    })
                    .collect(),
                });
            }
        }

        // Twelve seeds on a four by three grid.
        let made: Vec<(Part, [f64; 3])> = (0..SEEDS)
            .map(|seed| {
                let request = ThingRequest::seeded(seed);
                let thing = family.make(&request)?;
                Ok((
                    renamed(&posed(&thing.part), format!("{name}-seed-{seed}")),
                    family.footprint(&request),
                ))
            })
            .collect::<Result<_, ValidationError>>()?;
        let cell_x = made.iter().map(|(_, f)| f[0]).fold(0.0, f64::max) * 1.3 + 0.02;
        let cell_z = made.iter().map(|(_, f)| f[2]).fold(0.0, f64::max) * 1.3 + 0.02;
        let placed: Vec<(Part, Pose)> = made
            .into_iter()
            .zip(0_u32..)
            .map(|((part, footprint), k)| {
                let (column, line) = (f64::from(k % 4), f64::from(k / 4));
                let pose = Pose::at([
                    (column - 1.5) * cell_x,
                    0.0,
                    (line - 1.0) * cell_z - footprint[2] * 0.5,
                ]);
                (part, pose)
            })
            .collect();
        sheets.push(Sheet {
            name: name.clone(),
            title: format!("{id}: twelve seeds"),
            family: id.clone(),
            building: building(&format!("things:{name}:seeds"), placed)?,
            stills: vec![Still {
                name: "seeds".into(),
                yaw: PI - 0.35,
                pitch: 0.6,
                distance: fit((cell_x * 4.0).hypot(cell_z * 3.0)),
                raking: false,
                wireframe: false,
            }],
        });

        // Each state side by side.
        let states: Vec<(Part, [f64; 3])> = state_requests(family.as_ref())
            .into_iter()
            .enumerate()
            .map(|(k, request)| {
                let thing = family.make(&request)?;
                Ok((
                    renamed(&posed(&thing.part), format!("{name}-state-{k}")),
                    family.footprint(&request),
                ))
            })
            .collect::<Result<_, ValidationError>>()?;
        let width: f64 = states.iter().map(|(_, f)| f[0] + 0.1).sum();
        let deep = states.iter().map(|(_, f)| f[2]).fold(0.0, f64::max);
        sheets.push(Sheet {
            name: name.clone(),
            title: format!("{id}: each state"),
            family: id.clone(),
            building: building(&format!("things:{name}:states"), row(states, 0.1))?,
            stills: vec![Still {
                name: "states".into(),
                yaw: PI - 0.3,
                pitch: 0.45,
                distance: fit(width.max(deep)),
                raking: false,
                wireframe: false,
            }],
        });

        // The class's levels side by side.
        let (levels, _) = family.class().ladder();
        let single = building(
            &format!("things:{name}:single"),
            vec![(posed(&thing.part), Pose::default())],
        )?;
        let mut lods = Vec::new();
        for (k, level) in levels.iter().enumerate() {
            let Some(simplified) = single.simplified(level)? else {
                continue;
            };
            let part = simplified.recipe().parts[0].clone();
            lods.push((renamed(&part, format!("{name}-level-{k}")), footprint));
        }
        let width: f64 = lods.iter().map(|(_, f)| f[0] + 0.1).sum();
        sheets.push(Sheet {
            name: name.clone(),
            title: format!("{id}: levels 0, 1 and 2, shaded and in wireframe"),
            family: id.clone(),
            building: building(&format!("things:{name}:lods"), row(lods, 0.1))?,
            stills: [false, true]
                .into_iter()
                .map(|wireframe| Still {
                    name: if wireframe { "lods-wire" } else { "lods" }.into(),
                    yaw: PI - 0.4,
                    pitch: 0.35,
                    distance: fit(width.max(footprint[1])),
                    raking: false,
                    wireframe,
                })
                .collect(),
        });
    }
    Ok(sheets)
}

/// What the manifest counts, for every family.
///
/// # Errors
///
/// What a family or a building refuses.
pub fn ladders() -> Result<Vec<Ladder>, ValidationError> {
    families()
        .into_iter()
        .map(|family: Arc<dyn Family>| {
            let one = |seed: u64| -> Result<Building, ValidationError> {
                let thing = family.make(&ThingRequest::seeded(seed))?;
                building(
                    &format!("things:{}:{seed}", file_name(family.id())),
                    vec![(posed(&thing.part), Pose::default())],
                )
            };
            Ok(Ladder {
                family: family.id().to_owned(),
                levels: family.class().ladder().0,
                default: one(0)?,
                seeds: (0..SEEDS)
                    .map(|seed| Ok((seed, one(seed)?)))
                    .collect::<Result<_, ValidationError>>()?,
            })
        })
        .collect()
}

/// The village things in a room: a bedroom-study 5 by 4 m, walled on its back and left and
/// open on the other two, holding a made double bed, a slept-in single, an oak chest with its
/// lid open and two books in it, a bookcase whose shelves are dressed by the reference
/// `shelf-books` rule, a desk with an open book on it, and a table laid for six. Every thing
/// is merged into the building, as a house that does not move them would have it.
///
/// # Errors
///
/// What a family, a placement or the building refuses.
#[allow(
    clippy::too_many_lines,
    reason = "a room, its furniture and its dressing in one place"
)]
pub fn village_scene() -> Result<Building, ValidationError> {
    use ashlar::furnish::{Catalogue, FurnishRoom, RoomKind};
    use ashlar::glam::DQuat;
    use ashlar::{Element, Room, ThingMeta};
    use ashlar_things::{
        Disposition, Placement, SurfaceRequest, Value, apply, by_hand, on_surface,
    };

    use crate::household::Household;

    let room = FurnishRoom {
        id: "things".into(),
        kind: RoomKind::Study,
        group: None,
        ring: vec![[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]],
        floor: 0.0,
        height: 2.6,
        openings: Vec::new(),
    };
    let wall = 0.15;
    let shell = Part::builder("things:room")
        .element(
            Element::new(
                "floor",
                super::cube([-0.2, -0.1, -0.2], [5.2, 0.0, 4.2]),
                "floor",
            )
            .uv(ashlar::UvMode::Box),
        )
        .element(
            Element::new(
                "back",
                super::cube([-wall, 0.0, -wall], [5.0, 2.6, 0.0]),
                "plaster",
            )
            .uv(ashlar::UvMode::Box),
        )
        .element(
            Element::new(
                "left",
                super::cube([-wall, 0.0, 0.0], [0.0, 2.6, 4.0]),
                "plaster",
            )
            .uv(ashlar::UvMode::Box),
        )
        .build()?;
    let household = |item: &str| Household.part(item, &format!("things:{item}"), &room);
    let bed = super::bed::Bed::new();
    let double = bed.make(
        &ThingRequest::seeded(3)
            .with_param("width", Value::Float(1.52))
            .with_param("frame", Value::Choice("posted".into()))
            .with_state("bedding", "made"),
    )?;
    let single = bed.make(
        &ThingRequest::seeded(8)
            .with_param("width", Value::Float(0.95))
            .with_param("frame", Value::Choice("panel".into()))
            .with_state("bedding", "slept-in"),
    )?;
    let chest = super::chest::Chest::new().make(
        &ThingRequest::seeded(2)
            .with_param("width", Value::Float(0.96))
            .with_param("depth", Value::Float(0.54))
            .with_param("height", Value::Float(0.52))
            .with_param("iron", Value::Choice("bound".into()))
            .with_param("lid", Value::Choice("flat".into()))
            .with_param("handles", Value::Bool(true))
            .with_param("feet", Value::Bool(false))
            .with_state("open", "1.25"),
    )?;
    let turn = |degrees: f64| DQuat::from_rotation_y(degrees.to_radians());
    // The room is drawn with its walls at its back and left and turned a quarter, so the
    // gallery's cameras, which stand off the model's front right, look in at the open sides.
    let root = Pose::at([0.0, 0.0, 5.0]).rotated(turn(90.0));
    let mut builder = Building::builder("showcase:things-village")
        .room(Room::new("things", [5.0, 2.6, 4.0]).placed(root))
        .part(shell)
        .instance(Instance::new("room", "things:room").placed(root));
    let furniture = [
        (double.part, "double-bed", Pose::at([1.06, 0.0, 0.0])),
        (single.part, "single-bed", Pose::at([2.6, 0.0, 0.0])),
        (chest.part, "chest", Pose::at([1.06, 0.0, 2.18])),
        (
            household("bookshelf")?,
            "bookshelf",
            Pose::at([0.0, 0.0, 3.2]).rotated(turn(90.0)),
        ),
        (household("desk")?, "desk", Pose::at([4.15, 0.0, 0.0])),
        (household("table-set")?, "table", Pose::at([3.7, 0.0, 2.2])),
    ];
    for (part, id, pose) in furniture {
        let part = Part {
            id: format!("things:{id}"),
            ..posed(&part)
        };
        builder = builder
            .instance(Instance::new(id, &part.id).placed(root.compose(pose)))
            .part(part);
    }
    let mut palette: Vec<(&str, &str)> = bindings();
    palette.extend([
        ("floor", "library:wood-floor"),
        ("timber_frame", "showcase:furniture-oak"),
        ("plaster", "showcase:interior-plaster"),
        ("metal", "showcase:forged-iron"),
        ("ceramic", "showcase:earthenware"),
        ("linen", "showcase:linen"),
    ]);
    for (slot, key) in &palette {
        builder = builder.material(*slot, *key);
    }
    let building = builder.build()?;
    // Dress it as a game would a building it wrote by hand: an arrangement on a socket.
    let kit = super::kit(super::Style::Village);
    let rules = super::rules(super::Style::Village);
    let arrangement = |id: &str| {
        rules
            .iter()
            .find(|rule| rule.id == id)
            .map(|rule| rule.arrangement.clone())
            .expect("a reference rule")
    };
    let mut placements: Vec<Placement> = Vec::new();
    let mut ask = |id: &str,
                   host: &str,
                   socket: &str,
                   rule: &str,
                   seed: u64|
     -> Result<(), ValidationError> {
        placements.extend(on_surface(
            &building,
            &SurfaceRequest {
                id: id.into(),
                host: host.into(),
                socket: socket.into(),
                arrangement: arrangement(rule),
                tidiness: 0.55,
                seed,
            },
            &kit,
        )?);
        Ok(())
    };
    for k in 0..4 {
        ask(
            "books",
            "bookshelf",
            &format!("shelf-{k}"),
            "shelf-books",
            11 + k,
        )?;
    }
    ask("journal", "desk", "top", "desk-book", 3)?;
    ask("settings", "table", "top", "table-settings", 5)?;
    // Two books lying in the chest, by hand on its floor.
    let inside = root.compose(Pose::at([1.06, 0.0, 2.18]));
    for (k, (x, yaw)) in [(-0.2, 0.1), (0.2, -0.12)].into_iter().enumerate() {
        let request = ThingRequest::seeded(40 + k as u64).with_state("rest", "flat");
        placements.push(by_hand(
            &format!("chest/inside/books#{k}"),
            "village:book",
            request,
            inside.compose(Pose::at([x, 0.018 + 0.001, 0.12]).rotated(DQuat::from_rotation_y(yaw))),
            None,
        ));
    }
    let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
    Ok(apply(building, &placements, &kit, &[], "things", &merged)?.building)
}

/// The sci-fi things in a cabin, 5 by 4 m, walled on its back and left: a sleep pod with its
/// curtain drawn, an open bunk slept in, two cargo cases (one open, one locked with a stack of
/// slates on its fixed lid), the kit's console with a slate on it, and its shelving with
/// rows of cartridges arranged on its two free shelves. Every thing merged.
///
/// # Errors
///
/// What a family, a placement or the building refuses.
#[allow(
    clippy::too_many_lines,
    reason = "a cabin, its furniture and its dressing in one place"
)]
pub fn scifi_scene() -> Result<Building, ValidationError> {
    use ashlar::glam::DQuat;
    use ashlar::{Element, Room, ThingMeta};
    use ashlar_things::{
        Arrangement, Disposition, Placement, SurfaceRequest, Value, apply, by_hand, on_surface,
    };

    let wall = 0.15;
    let shell = Part::builder("things:cabin")
        .element(
            Element::new(
                "floor",
                super::cube([-0.2, -0.1, -0.2], [5.2, 0.0, 4.2]),
                "deck",
            )
            .uv(ashlar::UvMode::Box),
        )
        .element(
            Element::new(
                "back",
                super::cube([-wall, 0.0, -wall], [5.0, 2.6, 0.0]),
                "spine",
            )
            .uv(ashlar::UvMode::Box),
        )
        .element(
            Element::new(
                "left",
                super::cube([-wall, 0.0, 0.0], [0.0, 2.6, 4.0]),
                "spine",
            )
            .uv(ashlar::UvMode::Box),
        )
        .build()?;
    let bunk = super::bed::Bunk::new();
    let pod = bunk.make(
        &ThingRequest::seeded(1)
            .with_param("shell", Value::Choice("pod".into()))
            .with_param("drawers", Value::Int(2))
            .with_state("curtain", "drawn"),
    )?;
    let open_bunk = bunk.make(
        &ThingRequest::seeded(4)
            .with_param("shell", Value::Choice("open".into()))
            .with_param("drawers", Value::Int(1))
            .with_state("bedding", "slept-in"),
    )?;
    let case = super::chest::CargoCase::new();
    let open_case = case.make(
        &ThingRequest::seeded(2)
            .with_param("width", Value::Float(0.9))
            .with_state("open", "1.3")
            .with_state("status", "unlocked"),
    )?;
    let locked_case = case.make(
        &ThingRequest::seeded(5)
            .with_param("width", Value::Float(0.7))
            .with_param("height", Value::Float(0.4))
            .with_state("lid", "fixed"),
    )?;
    let turn = |degrees: f64| DQuat::from_rotation_y(degrees.to_radians());
    let furniture = [
        (pod.part, "pod", Pose::at([1.1, 0.0, 0.0])),
        (
            open_bunk.part,
            "bunk",
            Pose::at([0.0, 0.0, 2.6]).rotated(turn(90.0)),
        ),
        (open_case.part, "case-open", Pose::at([3.0, 0.0, 1.2])),
        (
            locked_case.part,
            "case-locked",
            Pose::at([4.3, 0.0, 1.0]).rotated(turn(-20.0)),
        ),
        (
            crate::scifi::furniture::console()?,
            "console",
            Pose::at([3.9, 0.0, 0.4]),
        ),
        (
            crate::scifi::furniture::shelving()?,
            "shelving",
            Pose::at([3.5, 0.0, 3.7]),
        ),
    ];
    let root = Pose::at([0.0, 0.0, 5.0]).rotated(turn(90.0));
    let mut builder = Building::builder("showcase:things-scifi")
        .room(Room::new("cabin", [5.0, 2.6, 4.0]).placed(root))
        .part(shell)
        .instance(Instance::new("cabin", "things:cabin").placed(root));
    for (part, id, pose) in furniture {
        let part = Part {
            id: format!("things:{id}"),
            ..posed(&part)
        };
        builder = builder
            .instance(Instance::new(id, &part.id).placed(root.compose(pose)))
            .part(part);
    }
    for (slot, key) in bindings()
        .into_iter()
        .chain(crate::scifi::PALETTE.iter().copied())
    {
        builder = builder.material(slot, key);
    }
    let building = builder.build()?;
    let kit = super::kit(super::Style::Scifi);
    let mut placements: Vec<Placement> = Vec::new();
    for (k, shelf) in ["shelf-2", "shelf-3"].into_iter().enumerate() {
        placements.extend(on_surface(
            &building,
            &SurfaceRequest {
                id: "cartridges".into(),
                host: "shelving".into(),
                socket: shelf.into(),
                arrangement: Arrangement::Row {
                    role: "shelf-item".into(),
                    fill: [0.6, 0.9],
                    gap: [0.001, 0.006],
                    lean: 0.4,
                    lying: 0.15,
                },
                tidiness: 0.5,
                seed: 21 + k as u64,
            },
            &kit,
        )?);
    }
    placements.extend(on_surface(
        &building,
        &SurfaceRequest {
            id: "slates".into(),
            host: "case-locked".into(),
            socket: "lid-top".into(),
            arrangement: Arrangement::Stack {
                role: "book".into(),
                count: [2, 3],
                skew: 0.3,
            },
            tidiness: 0.4,
            seed: 9,
        },
        &kit,
    )?);
    // A slate by hand on the console's desk, in front of its screen, the desk 0.82 m up and
    // its front toward -Z.
    placements.push(by_hand(
        "console/desk/slate",
        "scifi:slate",
        ThingRequest::seeded(3).with_state("screen", "on"),
        root.compose(Pose::at([3.9 + 0.25, 0.82, 0.4 + 0.12]).rotated(turn(160.0))),
        Some("cabin"),
    ));
    let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
    Ok(apply(building, &placements, &kit, &[], "things", &merged)?.building)
}
