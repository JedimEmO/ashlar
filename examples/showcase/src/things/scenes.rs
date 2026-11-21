//! The populate gallery's scenes: a kitchen, a yard, a guard room and a hab cabin, each full
//! of the reference things a place of its kind holds.
//!
//! Each scene is a room or a lot cut open on two sides, furnished and dressed by hand the way
//! a game dresses a building it wrote itself: catalogue pieces and families placed with
//! `by_hand`, arrangements put on their sockets with `on_surface`, and what those hold
//! filled by `dress_contents`. Every thing is merged. `staged` gives a scene's placements
//! before they are applied, for the tests that hold them out of the walls and each other.
//!
//! - `things-kitchen`: a range with a kettle, a hearth set, a dresser of ware, a shelf of
//!   crocks, a rail of utensils, onions and herbs, a worktable with a board, a loaf and a
//!   cheese, sacks, a churn, a cupboard open, a stool, a broom and a bucket.
//! - `things-yard`: a 14 by 10 m lot on a 1:6 slope, a fence style along each side with a gate
//!   in it, and a yard's things on the ground.
//! - `things-keep`: a guard room with weapon racks, shields, torches, a brazier, a long table
//!   and its forms, barrels, sacks, a chain and a banner.
//! - `things-hab`: a hab cabin with every sci-fi family and a railing along its deck's edge.

#![allow(
    clippy::similar_names,
    reason = "a scene's root and its room are both named for what they are"
)]

use ashlar::furnish::{Catalogue, FurnishRoom, RoomKind};
use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Building, Element, Geometry, Instance, Part, Pose, Room, SocketSurface, ThingMeta, UvMode,
    ValidationError,
};
use ashlar_things::{
    Arrangement, ContentRule, Disposition, Dressing, GateKind, Kit, Opening, Placement, RunSpec,
    Source, SplitMix64, SurfaceRequest, ThingId, ThingRequest, Value, apply, arrange, build_run,
    by_hand, check, dress_contents, footprint_corners, lay_run, on_surface,
};

use crate::household::Household;
use crate::things::gallery::posed;
use crate::things::rules::{self, merged_detail};
use crate::things::{Style, bindings, kit, styles};

/// A scene before its things are applied: the building with its furniture, every placement,
/// the rooms they stand in and the kit that makes them.
pub struct Staged {
    /// The scene's shell and furniture, materials bound.
    pub building: Building,
    /// Every thing placed, in the building's frame.
    pub placements: Vec<Placement>,
    /// The scene's rooms, in the building's frame; none for the yard.
    pub rooms: Vec<FurnishRoom>,
    /// What makes the things.
    pub kit: Kit,
}

/// The scenes [`staged`] knows, by name.
pub const NAMES: [&str; 4] = ["things-kitchen", "things-yard", "things-keep", "things-hab"];

/// A scene staged, by name.
///
/// # Errors
///
/// An unknown name at `scenes[{name}]`, or what the scene refuses.
pub fn staged(name: &str) -> Result<Staged, ValidationError> {
    match name {
        "things-kitchen" => kitchen(),
        "things-yard" => yard(),
        "things-keep" => keep(),
        "things-hab" => hab(),
        _ => Err(ValidationError {
            path: format!("scenes[{name}]"),
            reason: "no such populate scene".into(),
        }),
    }
}

/// The kitchen corner.
///
/// # Errors
///
/// What a family, a placement or the building refuses.
pub fn things_kitchen() -> Result<Building, ValidationError> {
    finish(kitchen()?)
}

/// The yard on its slope.
///
/// # Errors
///
/// What a family, a run, a placement or the building refuses.
pub fn things_yard() -> Result<Building, ValidationError> {
    finish(yard()?)
}

/// The guard room.
///
/// # Errors
///
/// What a family, a placement or the building refuses.
pub fn things_keep() -> Result<Building, ValidationError> {
    finish(keep()?)
}

/// The hab cabin.
///
/// # Errors
///
/// What a family, a run, a placement or the building refuses.
pub fn things_hab() -> Result<Building, ValidationError> {
    finish(hab()?)
}

/// Check a staged scene's placements, ask each for its merged detail and merge them all.
fn finish(staged: Staged) -> Result<Building, ValidationError> {
    let Staged {
        building,
        mut placements,
        rooms,
        kit,
    } = staged;
    check(&placements, &kit, &building, &[])?;
    merged_detail(&mut placements, &kit, &|_, _| true);
    let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
    Ok(apply(building, &placements, &kit, &rooms, "things", &merged)?.building)
}

/// A turn about `+Y`, degrees.
fn turn(degrees: f64) -> DQuat {
    DQuat::from_rotation_y(degrees.to_radians())
}

/// A room's frame in the scene: drawn with its walls at its back (`z = 0`) and its left
/// (`x = 0`) and turned a quarter, so the gallery's cameras, which stand off the model's front
/// right, look in at its open sides.
fn root(width: f64) -> Pose {
    Pose::at([0.0, 0.0, width]).rotated(turn(90.0))
}

/// A room of `size` `[x, z]` and `height`, walled at its back and left: its shell part, the
/// room the culler sees, and the furnishing room the steps read.
fn shell(
    id: &str,
    size: [f64; 2],
    height: f64,
    slots: [&str; 2],
    kind: RoomKind,
    root: Pose,
) -> Result<(Part, Room, FurnishRoom), ValidationError> {
    let [w, d] = size;
    let wall = 0.2;
    let cube = crate::things::cube;
    let shell = Part::builder(format!("{id}:shell"))
        .element(
            Element::new(
                "floor",
                cube([-0.25, -0.1, -0.25], [w + 0.25, 0.0, d + 0.25]),
                slots[0],
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new(
                "back",
                cube([-wall, 0.0, -wall], [w, height, 0.0]),
                slots[1],
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new("left", cube([-wall, 0.0, 0.0], [0.0, height, d]), slots[1])
                .uv(UvMode::Box),
        )
        .build()?;
    let room = Room::new(id, [w, height, d]).placed(root);
    let plan = |x: f64, z: f64| {
        let p = root.transform_point(DVec3::new(x, 0.0, z));
        [p.x, p.z]
    };
    let furnish = FurnishRoom {
        id: id.into(),
        kind,
        group: None,
        ring: vec![plan(0.0, 0.0), plan(w, 0.0), plan(w, d), plan(0.0, d)],
        floor: 0.0,
        height,
        openings: Vec::new(),
    };
    Ok((shell, room, furnish))
}

/// What a scene is put together from as it is written.
struct Stage {
    root: Pose,
    room: Option<String>,
    rooms: Vec<FurnishRoom>,
    parts: Vec<(Part, String, Pose)>,
    placements: Vec<Placement>,
    seed: u64,
}

impl Stage {
    fn new(root: Pose, room: Option<&str>) -> Self {
        Self {
            root,
            room: room.map(str::to_owned),
            rooms: Vec::new(),
            parts: Vec::new(),
            placements: Vec::new(),
            seed: 1,
        }
    }

    /// A piece of furniture, an instance named `id` at `pose` in the room's frame.
    fn piece(&mut self, part: Part, id: &str, pose: Pose) {
        let part = Part {
            id: format!("scene:{id}"),
            ..posed(&part)
        };
        self.parts
            .push((part, id.to_owned(), self.root.compose(pose)));
    }

    /// A thing by hand: `family` asked for `request`, at `pose` in the room's frame.
    fn thing(&mut self, id: &str, family: &str, request: ThingRequest, pose: Pose) {
        self.placements.push(by_hand(
            id,
            family,
            request,
            self.root.compose(pose),
            self.room.as_deref(),
        ));
    }

    /// A thing by hand with its seed counted on, so no two things share one.
    fn put(&mut self, id: &str, family: &str, pose: Pose) {
        self.seed += 1;
        let request = ThingRequest::seeded(self.seed);
        self.thing(id, family, request, pose);
    }

    /// An arrangement on a surface the scene names, `frame` in the room's frame: what a rule
    /// would put on a strip of floor or wall, placed by hand.
    fn arranged(
        &mut self,
        kit: &Kit,
        id: &str,
        arrangement: &Arrangement,
        frame: Pose,
        surface: &SocketSurface,
    ) -> Result<(), ValidationError> {
        self.seed += 1;
        let mut rng = SplitMix64::new(self.seed);
        for item in arrange(arrangement, surface, kit, 0.5, &mut rng)? {
            let Some(family) = kit.get(&item.role) else {
                continue;
            };
            self.placements.push(Placement {
                id: ThingId::new(format!("{id}#{}", item.index)),
                family: family.id().to_owned(),
                request: item.request,
                look: item.look,
                pose: self.root.compose(frame.compose(item.pose)),
                room: self.room.clone(),
                host: None,
                socket: None,
                source: Source::Hand,
            });
        }
        Ok(())
    }

    /// The building: `shell` and every piece, the room, materials bound.
    fn building(
        &self,
        id: &str,
        shell: Part,
        room: Option<Room>,
        palette: &[(&str, &str)],
    ) -> Result<Building, ValidationError> {
        let mut builder = Building::builder(id)
            .instance(Instance::new("shell", &shell.id).placed(self.root))
            .part(shell);
        if let Some(room) = room {
            builder = builder.room(room);
        }
        for (part, instance, pose) in &self.parts {
            builder = builder
                .instance(Instance::new(instance, &part.id).placed(*pose))
                .part(part.clone());
        }
        for (slot, key) in bindings().into_iter().chain(palette.iter().copied()) {
            builder = builder.material(slot, key);
        }
        builder.build()
    }
}

/// A request with these params set.
fn asked(seed: u64, params: &[(&str, Value)]) -> ThingRequest {
    params
        .iter()
        .fold(ThingRequest::seeded(seed), |request, (name, value)| {
            request.with_param(*name, value.clone())
        })
}

/// A request with these params and states set.
fn asked_in(seed: u64, params: &[(&str, Value)], states: &[(&str, &str)]) -> ThingRequest {
    states
        .iter()
        .fold(asked(seed, params), |request, (name, value)| {
            request.with_state(*name, *value)
        })
}

/// An arrangement of `role` alone, one of `count`, things scattered `spacing` apart.
fn scatter(roles: &[(&str, f64)], count: [u32; 2], spacing: f64) -> Arrangement {
    Arrangement::Scatter {
        roles: roles.iter().map(|(r, w)| ((*r).to_owned(), *w)).collect(),
        count,
        spacing,
    }
}

/// The populate rules' content rules for an ordinary household, the scene's own after them.
fn contents(extra: Vec<ContentRule>) -> Vec<ContentRule> {
    let household = ashlar_things::Household::new("baker", 0.6, 0.6, 7);
    let mut out = rules::content_rules(Style::Village, &household);
    out.extend(extra);
    out
}

/// Fill what the stage placed by the content rules, each socket at full chance.
fn fill_contents(
    stage: &mut Stage,
    kit: &Kit,
    rules: &[ContentRule],
) -> Result<(), ValidationError> {
    let dressing = Dressing {
        density: 1.0,
        tidiness: 0.6,
        seed: 17,
    };
    let more = dress_contents(&stage.placements, rules, kit, &dressing)?;
    stage.placements.extend(more);
    stage.placements =
        crate::parametric::uncrowded(std::mem::take(&mut stage.placements), &stage.rooms, kit);
    Ok(())
}

/// The village palette a room scene binds beside the things' bindings.
const ROOM_PALETTE: [(&str, &str); 9] = [
    ("floor", "library:paving-slabs"),
    ("plaster", "showcase:interior-plaster"),
    ("timber_frame", "showcase:furniture-oak"),
    ("metal", "showcase:forged-iron"),
    ("ceramic", "showcase:earthenware"),
    ("linen", "showcase:linen"),
    ("stone_plinth", "library:ashlar-blocks"),
    ("embers", "showcase:coals"),
    ("lamp", "showcase:lamp-glow"),
];

/// The kitchen corner, 5 by 4 m.
#[allow(
    clippy::too_many_lines,
    reason = "one room's furniture and things, in order"
)]
fn kitchen() -> Result<Staged, ValidationError> {
    let (w, d, h) = (5.0, 4.0, 2.6);
    let root = root(w);
    let (shell, room, furnish) = shell(
        "kitchen",
        [w, d],
        h,
        ["floor", "plaster"],
        RoomKind::Kitchen,
        root,
    )?;
    let kit = kit(Style::Village);
    let catalogue = |item: &str| Household.part(item, &format!("kitchen:{item}"), &furnish);
    let mut stage = Stage::new(root, Some("kitchen"));
    stage.rooms = vec![furnish.clone()];
    let left = turn(90.0);
    // Along the back wall: the churn in the corner, the range, the hearth set, the dresser.
    stage.piece(catalogue("range")?, "range", Pose::at([1.6, 0.0, 0.0]));
    stage.piece(catalogue("dresser")?, "dresser", Pose::at([4.05, 0.0, 0.0]));
    stage.put("churn", "village:butter-churn", Pose::at([0.45, 0.0, 0.04]));
    stage.put(
        "fire-irons",
        "village:fire-irons",
        Pose::at([2.52, 0.0, 0.05]),
    );
    stage.put(
        "log-basket",
        "village:log-basket",
        Pose::at([2.98, 0.0, 0.03]).rotated(turn(-4.0)),
    );
    // On the back wall over the hearth set: the rail of utensils.
    stage.put(
        "utensils",
        "village:utensil-rail",
        Pose::at([2.85, 1.32, 0.0]),
    );
    // Along the left wall: the worktable, the cupboard open, and onions and herbs over the
    // corner; the shelf of crocks over the worktable.
    stage.piece(
        catalogue("worktable")?,
        "worktable",
        Pose::at([0.0, 0.0, 1.85]).rotated(left),
    );
    stage.thing(
        "cupboard",
        "village:cupboard",
        asked_in(5, &[("width", Value::Float(0.92))], &[("doors", "open")]),
        Pose::at([0.0, 0.0, 3.25]).rotated(left),
    );
    stage.put(
        "shelf",
        "village:shelf",
        Pose::at([0.0, 1.52, 1.85]).rotated(left),
    );
    for (k, z) in [0.62, 0.80].into_iter().enumerate() {
        stage.put(
            &format!("onions-{k}"),
            "village:onion-string",
            Pose::at([0.0, 1.16, z]).rotated(left),
        );
    }
    stage.put(
        "herbs-0",
        "village:herb-bundle",
        Pose::at([0.0, 1.45, 0.98]).rotated(left),
    );
    stage.put(
        "herbs-1",
        "village:herb-bundle",
        Pose::at([0.0, 1.47, 1.10]).rotated(left),
    );
    // On the floor: a stool at the worktable, a bucket by it, sacks and a broom on the open
    // side's corner.
    stage.put(
        "stool",
        "village:stool",
        Pose::at([1.05, 0.0, 1.55]).rotated(turn(20.0)),
    );
    stage.put("bucket", "village:bucket", Pose::at([0.95, 0.0, 2.55]));
    // Flour sacks: two stood against the open side's corner and one lying in front.
    for (k, (x, z, yaw)) in [(4.55, 0.65, -70.0), (4.6, 1.3, -95.0)]
        .into_iter()
        .enumerate()
    {
        stage.put(
            &format!("sack-{k}"),
            "village:sack",
            Pose::at([x, 0.0, z]).rotated(turn(yaw)),
        );
    }
    stage.thing(
        "sack-2",
        "village:sack",
        asked_in(9, &[], &[("rest", "flat")]),
        Pose::at([3.9, 0.0, 1.9]).rotated(turn(-120.0)),
    );
    // A broom tipped back against the left wall by the cupboard.
    stage.arranged(
        &kit,
        "broom",
        &Arrangement::Lean {
            roles: vec![("broom".into(), 1.0)],
            count: [1, 1],
            angle: [0.2, 0.25],
            gap: [0.02, 0.04],
        },
        Pose::at([0.15, 0.0, 3.8]).rotated(left),
        &SocketSurface::new([0.3, 0.3]).clear(2.2),
    )?;
    let building = stage.building("showcase:things-kitchen", shell, Some(room), &ROOM_PALETTE)?;
    // The range's kettle, the worktable's board and what is under it, the dresser's ware.
    let village = rules::surface_rules(
        Style::Village,
        &ashlar_things::Household::new("baker", 0.6, 0.6, 7),
    );
    let rule = |id: &str| {
        village
            .iter()
            .find(|rule| rule.id == id)
            .map(|rule| rule.arrangement.clone())
            .expect("a reference rule")
    };
    // A board, a loaf and a cheese spread on the worktable, as a baker leaves it.
    stage.placements.extend(on_surface(
        &building,
        &SurfaceRequest {
            id: "bread".into(),
            host: "worktable".into(),
            socket: "top".into(),
            arrangement: scatter(
                &[("board", 1.0), ("loaf", 1.0), ("cheese", 1.0)],
                [3, 3],
                0.3,
            ),
            tidiness: 0.6,
            seed: 4,
        },
        &kit,
    )?);
    for (id, host, socket, from, seed) in [
        ("kettle", "range", "top", "range-kettle", 3),
        ("under", "worktable", "under", "worktable-under", 9),
        ("ware", "dresser", "shelf-0", "dresser-ware", 5),
        ("counter", "dresser", "counter", "dresser-counter", 8),
        ("cups", "dresser", "shelf-1", "dresser-cups", 6),
    ] {
        stage.placements.extend(on_surface(
            &building,
            &SurfaceRequest {
                id: id.into(),
                host: host.into(),
                socket: socket.into(),
                arrangement: rule(from),
                tidiness: 0.6,
                seed,
            },
            &kit,
        )?);
    }
    fill_contents(&mut stage, &kit, &contents(Vec::new()))?;
    Ok(Staged {
        building,
        placements: stage.placements,
        rooms: vec![furnish],
        kit,
    })
}

/// The yard's slope: 1 in 6, rising along `+Z`.
const SLOPE: f64 = 1.0 / 6.0;

/// The yard's ground at `(x, z)`, its own frame.
fn ground(x: f64, z: f64) -> f64 {
    let _ = x;
    z * SLOPE
}

/// A pose on the yard's ground: the thing's footprint corners read off the slope, and its base
/// 2 cm under the lowest, so nothing stands on air and the uphill side is sunk into the turf.
fn on_ground(kit: &Kit, family: &str, request: &ThingRequest, at: [f64; 2], yaw: f64) -> Pose {
    let footprint = kit.get(family).map_or([0.0; 3], |f| f.footprint(request));
    let level = Pose::at([at[0], 0.0, at[1]]).rotated(turn(yaw));
    let low = footprint_corners(footprint, level)
        .iter()
        .map(|c| ground(c.x, c.z))
        .fold(f64::INFINITY, f64::min);
    Pose::at([at[0], low - 0.02, at[1]]).rotated(turn(yaw))
}

/// A box of ground or wall whose bottom follows the slope `under` under it, top flat at
/// `top` or on the slope `over` it: a hull of its eight corners.
fn sloped(x: [f64; 2], z: [f64; 2], under: f64, top: Option<f64>, over: f64) -> Geometry {
    let mut points = Vec::new();
    for &xi in &x {
        for &zi in &z {
            points.push([xi, ground(xi, zi) - under, zi]);
            points.push([xi, top.unwrap_or(ground(xi, zi) + over), zi]);
        }
    }
    Geometry::hull(points)
}

/// The yard, 14 by 10 m on its slope.
#[allow(
    clippy::too_many_lines,
    reason = "one lot's fences and things, in order"
)]
fn yard() -> Result<Staged, ValidationError> {
    let (w, d) = (14.0, 10.0);
    let root = root(w);
    let kit = kit(Style::Village);
    let mut stage = Stage::new(root, None);
    let barn = [0.6, 6.5];
    let shell = Part::builder("yard:ground")
        .element(
            Element::new(
                "turf",
                sloped([-0.5, w + 0.5], [-0.5, d + 0.6], 0.4, None, 0.0),
                "turf",
            )
            .uv(UvMode::Box),
        )
        .element(
            Element::new(
                "barn",
                sloped(barn, [9.55, 10.1], 0.3, Some(ground(0.0, 10.1) + 2.4), 0.0),
                "wall_stone",
            )
            .uv(UvMode::Box),
        )
        .build()?;
    // A fence style along each side, each with a gate in its middle.
    let fences: [(&str, Vec<[f64; 2]>, f64, f64); 4] = [
        ("village:wattle", vec![[0.4, 0.3], [13.6, 0.3]], 6.6, 1.1),
        (
            "village:post-and-rail",
            vec![[13.7, 0.6], [13.7, 9.4]],
            4.4,
            1.2,
        ),
        (
            "village:drystone",
            vec![[13.4, 9.75], [6.8, 9.75]],
            3.3,
            1.2,
        ),
        ("village:picket", vec![[0.3, 9.3], [0.3, 0.6]], 4.35, 1.0),
    ];
    let all = styles();
    for (k, (style, path, at, width)) in fences.into_iter().enumerate() {
        let style = all
            .iter()
            .find(|s| s.id() == style)
            .unwrap_or_else(|| panic!("the run style {style}"));
        let spec = RunSpec {
            id: format!("yard-{k}"),
            path,
            closed: false,
            bay: [1.6, 2.4],
            openings: vec![Opening {
                id: format!("{k}"),
                at,
                width,
                gate: Some(GateKind::Single {
                    hinge_at_start: k % 2 == 0,
                }),
            }],
            seed: 40 + k as u64,
        };
        let run = lay_run(&spec, &ground)?;
        let part = build_run(&spec, &run, style.as_ref())?;
        let id = format!("fence-{k}");
        stage.parts.push((part.clone(), id, root));
    }
    let put = |stage: &mut Stage, id: &str, family: &str, request: ThingRequest, at, yaw| {
        let pose = on_ground(&kit, family, &request, at, yaw);
        stage.thing(id, family, request, pose);
    };
    put(
        &mut stage,
        "well",
        "village:well",
        ThingRequest::seeded(2),
        [3.2, 3.4],
        0.0,
    );
    put(
        &mut stage,
        "woodpile",
        "village:woodpile",
        ThingRequest::seeded(3),
        [3.6, 9.53],
        180.0,
    );
    put(
        &mut stage,
        "bench",
        "village:bench",
        asked(4, &[("length", Value::Float(1.4))]),
        [1.35, 9.53],
        180.0,
    );
    put(
        &mut stage,
        "chopping-block",
        "village:chopping-block",
        ThingRequest::seeded(5),
        [5.9, 7.7],
        25.0,
    );
    put(
        &mut stage,
        "handcart",
        "village:handcart",
        asked_in(6, &[], &[("rest", "tipped")]),
        [8.8, 5.6],
        30.0,
    );
    put(
        &mut stage,
        "hive-0",
        "village:beehive",
        ThingRequest::seeded(7),
        [12.3, 2.0],
        10.0,
    );
    put(
        &mut stage,
        "hive-1",
        "village:beehive",
        ThingRequest::seeded(8),
        [12.6, 3.2],
        -15.0,
    );
    put(
        &mut stage,
        "garden-bed",
        "village:garden-bed",
        asked(
            9,
            &[("length", Value::Float(2.4)), ("width", Value::Float(1.0))],
        ),
        [9.6, 1.2],
        0.0,
    );
    put(
        &mut stage,
        "scarecrow",
        "village:scarecrow",
        ThingRequest::seeded(10),
        [9.6, 2.7],
        0.0,
    );
    put(
        &mut stage,
        "washing-line",
        "village:washing-line",
        asked(11, &[("span", Value::Float(4.2))]),
        [3.4, 6.4],
        0.0,
    );
    put(
        &mut stage,
        "lamp-post",
        "village:lamp-post",
        ThingRequest::seeded(12),
        [8.2, 0.55],
        0.0,
    );
    put(
        &mut stage,
        "signpost",
        "village:signpost",
        ThingRequest::seeded(13),
        [5.6, 0.6],
        0.0,
    );
    put(
        &mut stage,
        "notice-board",
        "village:notice-board",
        ThingRequest::seeded(14),
        [0.55, 6.6],
        90.0,
    );
    for (k, (x, z)) in [(7.0, 1.0), (6.6, 1.7), (6.0, 2.3), (5.3, 2.8)]
        .into_iter()
        .enumerate()
    {
        put(
            &mut stage,
            &format!("stepping-{k}"),
            "village:stepping-stone",
            ThingRequest::seeded(20 + k as u64),
            [x, z],
            f64::from(u32::try_from(k).unwrap_or(0)) * 23.0,
        );
    }
    // The tool rack on the barn wall, its tools hung on it below.
    stage.thing(
        "tool-rack",
        "village:tool-rack",
        ThingRequest::seeded(15),
        Pose::at([5.6, ground(0.0, 9.55) + 1.05, 9.55]).rotated(turn(180.0)),
    );
    // Three bales against the drystone wall, two and one on them.
    let bales = Pose::at([11.4, ground(0.0, 9.0) - 0.02, 9.45]).rotated(turn(180.0));
    stage.arranged(
        &kit,
        "bales",
        &Arrangement::Pile {
            roles: vec![("bale".into(), 1.0)],
            count: [3, 3],
            layers: 2,
            support: 0.6,
            gap: [0.02, 0.05],
        },
        bales.compose(Pose::at([0.0, 0.0, 0.5])),
        &SocketSurface::new([2.2, 1.0]),
    )?;
    let building = stage.building(
        "showcase:things-yard",
        shell,
        None,
        &[
            ("turf", "library:grass"),
            ("wall_stone", "library:ashlar-blocks"),
        ],
    )?;
    fill_contents(&mut stage, &kit, &contents(Vec::new()))?;
    Ok(Staged {
        building,
        placements: stage.placements,
        rooms: Vec::new(),
        kit,
    })
}

/// The guard room, 6 by 5 m.
#[allow(
    clippy::too_many_lines,
    reason = "one room's furniture and things, in order"
)]
fn keep() -> Result<Staged, ValidationError> {
    let (w, d, h) = (6.0, 5.0, 3.0);
    let root = root(w);
    let (shell, room, furnish) = shell(
        "guard",
        [w, d],
        h,
        ["flags", "keep_wall"],
        RoomKind::Hall,
        root,
    )?;
    let kit = kit(Style::Village);
    let mut stage = Stage::new(root, Some("guard"));
    stage.rooms = vec![furnish.clone()];
    let left = turn(90.0);
    // The back wall: two weapon racks, a torch between them and the room's end, the banner
    // over two barrels in the corner.
    for (k, x) in [0.75, 2.05].into_iter().enumerate() {
        stage.put(
            &format!("rack-{k}"),
            "keep:weapon-rack",
            Pose::at([x, 0.0, 0.0]),
        );
    }
    stage.put("torch-0", "keep:torch-sconce", Pose::at([3.1, 1.55, 0.0]));
    stage.thing(
        "banner",
        "village:wall-hanging",
        asked_in(
            4,
            &[("width", Value::Float(1.1)), ("drop", Value::Float(1.1))],
            &[("cloth", "banner")],
        ),
        Pose::at([4.85, 1.45, 0.0]),
    );
    stage.thing(
        "barrel-0",
        "village:barrel",
        asked(5, &[("size", Value::Choice("barrel".into()))]),
        Pose::at([4.45, 0.0, 0.03]),
    );
    stage.thing(
        "barrel-1",
        "village:barrel",
        asked(6, &[("size", Value::Choice("keg".into()))]),
        Pose::at([5.4, 0.0, 0.05]),
    );
    // The left wall: two shields and a torch, a chain hung from a staple, sacks at its foot.
    stage.put(
        "shield-0",
        "keep:shield",
        Pose::at([0.0, 1.25, 1.3]).rotated(left),
    );
    stage.put(
        "shield-1",
        "keep:shield",
        Pose::at([0.0, 1.25, 2.1]).rotated(left),
    );
    stage.put(
        "torch-1",
        "keep:torch-sconce",
        Pose::at([0.0, 1.55, 2.9]).rotated(left),
    );
    stage.put(
        "chain",
        "keep:chain",
        Pose::at([0.0, 1.9, 3.7]).rotated(left),
    );
    stage.arranged(
        &kit,
        "sacks",
        &Arrangement::Pile {
            roles: vec![("sack".into(), 1.0)],
            count: [3, 4],
            layers: 2,
            support: 0.6,
            gap: [0.02, 0.05],
        },
        Pose::at([0.35, 0.0, 4.2]).rotated(left),
        &SocketSurface::new([1.4, 0.7]),
    )?;
    // The long table and its forms, the brazier on the open side.
    stage.thing(
        "table",
        "village:trestle",
        asked(
            8,
            &[("length", Value::Float(2.6)), ("width", Value::Float(0.75))],
        ),
        Pose::at([3.1, 0.0, 2.15]),
    );
    for (k, (z, yaw)) in [(1.85, 180.0), (3.25, 0.0)].into_iter().enumerate() {
        stage.thing(
            &format!("form-{k}"),
            "village:bench",
            asked(9 + k as u64, &[("length", Value::Float(1.8))]),
            Pose::at([3.1, 0.0, z]).rotated(turn(yaw)),
        );
    }
    stage.put("brazier", "keep:brazier", Pose::at([5.0, 0.0, 3.7]));
    let building = stage.building(
        "showcase:things-keep",
        shell,
        Some(room),
        &[
            ("flags", "library:paving-slabs"),
            ("keep_wall", "library:ashlar-blocks"),
        ],
    )?;
    // Tankards, bowls and a jug down the table.
    let table = ContentRule {
        id: "table-ware".into(),
        kind: "trestle".into(),
        socket: "top".into(),
        rooms: Vec::new(),
        arrangement: scatter(
            &[("tankard", 3.0), ("bowl", 2.0), ("jug", 1.0)],
            [6, 9],
            0.22,
        ),
        chance: 1.0,
    };
    fill_contents(&mut stage, &kit, &contents(vec![table]))?;
    Ok(Staged {
        building,
        placements: stage.placements,
        rooms: vec![furnish],
        kit,
    })
}

/// The hab cabin, 6 by 4.4 m, its deck's open edge railed.
#[allow(
    clippy::too_many_lines,
    reason = "one cabin's furniture and things, in order"
)]
fn hab() -> Result<Staged, ValidationError> {
    let (w, d, h) = (6.0, 4.4, 2.6);
    let root = root(w);
    let (shell, room, furnish) = shell(
        "cabin",
        [w, d],
        h,
        ["deck", "spine"],
        RoomKind::Living,
        root,
    )?;
    let kit = kit(Style::Scifi);
    let mut stage = Stage::new(root, Some("cabin"));
    stage.rooms = vec![furnish.clone()];
    let left = turn(90.0);
    // The back wall: the bunk, the console with its slate, the lockers, the wall panel.
    stage.thing(
        "bunk",
        "scifi:bunk",
        asked_in(
            1,
            &[("shell", Value::Choice("pod".into()))],
            &[("curtain", "open")],
        ),
        Pose::at([1.05, 0.0, 0.0]),
    );
    stage.put("console", "scifi:console", Pose::at([2.85, 0.0, 0.0]));
    stage.thing(
        "lockers",
        "scifi:locker",
        asked_in(3, &[("bays", Value::Int(3))], &[("doors", "one-open")]),
        Pose::at([4.6, 0.0, 0.0]),
    );
    stage.put("terminal", "scifi:terminal", Pose::at([1.05, 1.5, 0.0]));
    // The left wall: the service panel, the cargo rack, the hydro tray under the window line.
    stage.put(
        "panel",
        "scifi:wall-panel",
        Pose::at([0.0, 0.6, 1.4]).rotated(left),
    );
    stage.put(
        "rack",
        "scifi:cargo-rack",
        Pose::at([0.0, 0.0, 3.25]).rotated(left),
    );
    // The open deck: the generator, the hydro tray, two floor lights down the aisle, a crate
    // and a cargo case.
    stage.put(
        "generator",
        "scifi:generator",
        Pose::at([4.9, 0.0, 2.6]).rotated(turn(-90.0)),
    );
    stage.put(
        "hydro",
        "scifi:hydro-tray",
        Pose::at([2.4, 0.0, 3.4]).rotated(turn(180.0)),
    );
    for (k, x) in [2.0, 3.6].into_iter().enumerate() {
        stage.put(
            &format!("floor-light-{k}"),
            "scifi:floor-light",
            Pose::at([x, 0.0, 1.45]),
        );
    }
    stage.put(
        "crate",
        "scifi:crate",
        Pose::at([3.3, 0.0, 2.2]).rotated(turn(12.0)),
    );
    stage.thing(
        "case",
        "scifi:cargo-case",
        asked_in(6, &[("width", Value::Float(0.8))], &[("lid", "fixed")]),
        Pose::at([1.45, 0.0, 1.75]).rotated(turn(-20.0)),
    );
    // The railing along the deck's open edge, with a gate to the aisle.
    let railing = styles()
        .into_iter()
        .find(|s| s.id() == "scifi:railing")
        .expect("the sci-fi railing");
    let spec = RunSpec {
        id: "deck-edge".into(),
        path: vec![[0.2, d - 0.08], [w - 0.2, d - 0.08]],
        closed: false,
        bay: [1.2, 1.8],
        openings: vec![Opening {
            id: "0".into(),
            at: 1.6,
            width: 0.9,
            gate: Some(GateKind::Single {
                hinge_at_start: true,
            }),
        }],
        seed: 9,
    };
    let run = lay_run(&spec, &|_, _| 0.0)?;
    stage.parts.push((
        build_run(&spec, &run, railing.as_ref())?,
        "railing".into(),
        root,
    ));
    let mut palette: Vec<(&str, &str)> = crate::scifi::PALETTE.to_vec();
    palette.retain(|(slot, _)| *slot != "light");
    palette.push(("light", "library:emissive-strip"));
    let building = stage.building("showcase:things-hab", shell, Some(room), &palette)?;
    // What the cabin's things hold: a slate and a mug on the console, cases and crates on the
    // rack's shelves, stores in the lockers.
    let content = |id: &str, kind: &str, socket: &str, arrangement| ContentRule {
        id: id.into(),
        kind: kind.into(),
        socket: socket.into(),
        rooms: Vec::new(),
        arrangement,
        chance: 1.0,
    };
    let rules = vec![
        content(
            "console-kit",
            "console",
            "top",
            scatter(&[("book", 2.0), ("cup", 1.0)], [2, 3], 0.25),
        ),
        content(
            "rack-cases",
            "rack",
            "shelf-",
            Arrangement::Fill {
                roles: vec![("chest".into(), 1.0), ("crate".into(), 1.0)],
                count: [1, 3],
                heap: false,
            },
        ),
        content(
            "locker-stores",
            "locker",
            "shelf-",
            scatter(&[("shelf-item", 3.0), ("cup", 1.0)], [2, 5], 0.1),
        ),
    ];
    fill_contents(&mut stage, &kit, &rules)?;
    Ok(Staged {
        building,
        placements: stage.placements,
        rooms: vec![furnish],
        kit,
    })
}
