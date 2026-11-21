//! Interior furniture for the hand-authored buildings, and the tables they are dressed from.
//!
//! The stone hearth is the showcase's own, and the bookcase's carcass is what the household
//! catalogue turns into its bookcase. Everything else a hand-authored room holds comes from the
//! household catalogue ([`catalogue_piece`]) or a reference family ([`family_piece`]), stood
//! where the room's first furniture stood ([`chest_where`], [`bookcase_where`],
//! [`table_where`]). A room is dressed from a hand table: [`Hand`] for one thing,
//! [`HandHeap`] for a pile, a lean or a scatter, and [`hand_placements`] to place a table.
//!
//! Every element is tagged [`.interior()`](ashlar::Element::interior), assigned to its
//! enclosing [`ZoneId::Room`], and dimensionally offset so no two materials ever share a
//! coplanar face.

use ashlar::glam::DQuat;
use ashlar::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError, ZoneId};

/// Dressed-stone hearth & chimney breast with oak mantel, soot firebox and
/// glowing ember bed (`1.96 m` wide × `2.80 m` tall × `1.00 m` total depth).
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn hearth_fireplace(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let breast = Geometry::chamfered_cuboid([1.70, 2.80, 0.56], 0.018)
        .placed(Pose::at([-0.85, 0.0, 0.0]))
        .subtract(Geometry::cuboid([1.00, 0.86, 0.50]).placed(Pose::at([-0.50, 0.12, -0.06])));
    let apron =
        Geometry::chamfered_cuboid([1.92, 0.12, 0.96], 0.014).placed(Pose::at([-0.96, 0.0, -0.40]));

    let mantel = Geometry::chamfered_cuboid([1.98, 0.14, 0.68], 0.016)
        .placed(Pose::at([-0.99, 1.04, -0.14]));

    let soot_back = Geometry::cuboid([0.94, 0.80, 0.04]).placed(Pose::at([-0.47, 0.14, 0.38]));

    let embers =
        Geometry::chamfered_cuboid([0.68, 0.07, 0.24], 0.02).placed(Pose::at([-0.34, 0.125, 0.10]));

    let log_a = Geometry::cylinder(0.065, 0.62, 10).placed(
        Pose::at([-0.30, 0.21, 0.20])
            .rotated(DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2))
            .rotated(DQuat::from_rotation_y(0.18)),
    );
    let log_b = Geometry::cylinder(0.058, 0.56, 10).placed(
        Pose::at([0.26, 0.24, 0.24])
            .rotated(DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2))
            .rotated(DQuat::from_rotation_y(-0.26)),
    );

    Part::builder(id)
        .element(
            Element::new("masonry", breast.union(apron), "stone_plinth")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .zone(zone.clone())
                .interior()
                .standalone(),
        )
        .element(
            Element::new(
                "mantel_and_logs",
                mantel.union(log_a).union(log_b),
                "timber_frame",
            )
            .uv(UvMode::Box)
            .zone(zone.clone())
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "firebox_liner",
                soot_back.union(crate::household::coal_lumps(
                    [0.0, 0.195, 0.22],
                    [0.64, 0.20],
                )),
                "metal",
            )
            .uv(UvMode::Box)
            .zone(zone.clone())
            .interior()
            .standalone(),
        )
        .element(
            Element::new("ember_bed", embers, "coals")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        )
        .build()
}

/// Tall oak bookcase (`1.36 m × 2.04 m × 0.36 m`) stocked with bound volumes.
fn bookshelf(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let stile_l =
        Geometry::chamfered_cuboid([0.06, 2.00, 0.34], 0.006).placed(Pose::at([-0.68, 0.0, 0.0]));
    let stile_r =
        Geometry::chamfered_cuboid([0.06, 2.00, 0.34], 0.006).placed(Pose::at([0.62, 0.0, 0.0]));
    let crown = Geometry::chamfered_cuboid([1.42, 0.06, 0.38], 0.008)
        .placed(Pose::at([-0.71, 1.98, -0.02]));
    let back = Geometry::cuboid([1.32, 1.98, 0.03]).placed(Pose::at([-0.66, 0.01, 0.31]));

    let mut carcass = stile_l.union(stile_r).union(crown).union(back);
    let shelf_ys = [0.10_f64, 0.56, 1.02, 1.48];
    for sy in shelf_ys {
        let shelf = Geometry::chamfered_cuboid([1.26, 0.036, 0.31], 0.004)
            .placed(Pose::at([-0.63, sy, 0.01]));
        carcass = carcass.union(shelf);
    }

    let mut red_books: Option<Geometry> = None;
    let mut blue_books: Option<Geometry> = None;
    for (s_idx, &sy) in (0_u32..).zip(&shelf_ys) {
        let base_y = sy + 0.039;
        for b in 0..5_u32 {
            let bx = -0.56 + f64::from(b) * 0.22;
            let bh = 0.24 + 0.035 * f64::from((b + s_idx) % 3);
            let bw = 0.14;
            let is_red = (b + s_idx).is_multiple_of(2);
            let bz = if is_red { 0.058 } else { 0.072 };
            let vol = Geometry::chamfered_cuboid([bw, bh, 0.21], 0.004)
                .placed(Pose::at([bx, base_y, bz]));
            if is_red {
                red_books = Some(match red_books {
                    Some(acc) => acc.union(vol),
                    None => vol,
                });
            } else {
                blue_books = Some(match blue_books {
                    Some(acc) => acc.union(vol),
                    None => vol,
                });
            }
        }
    }

    let mut builder = Part::builder(id).element(
        Element::new("carcass", carcass, "timber_frame")
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .zone(zone.clone())
            .interior()
            .standalone(),
    );
    if let Some(rb) = red_books {
        builder = builder.element(
            Element::new("books_red", rb, "book_red")
                .uv(UvMode::Box)
                .zone(zone.clone())
                .interior()
                .standalone(),
        );
    }
    if let Some(bb) = blue_books {
        builder = builder.element(
            Element::new("books_blue", bb, "book_blue")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        );
    }
    builder.build()
}

/// The bookcase's carcass alone: stiles, crown, back and four shelves (`1.42 m × 2.04 m ×
/// 0.38 m`), its front toward `-Z`, with no books. The household stands its books on it by
/// rule.
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn bookshelf_carcass(id: &str, room: &str) -> Result<Part, ValidationError> {
    let mut part = bookshelf(id, room)?;
    part.elements.retain(|element| element.id == "carcass");
    Ok(part)
}

/// A household catalogue piece made for a room of a hand-authored building: [`Household`]'s
/// `item`, its elements interior and zoned to `room`, its frame the catalogue's (origin at the
/// middle of its footprint's back edge, front toward `+Z`).
///
/// [`Household`]: crate::household::Household
///
/// # Errors
///
/// What the catalogue refuses.
pub fn catalogue_piece(item: &str, id: &str, room: &str) -> Result<Part, ValidationError> {
    use ashlar::furnish::{Catalogue, FurnishRoom, RoomKind};
    let room = FurnishRoom {
        id: room.into(),
        kind: RoomKind::Living,
        group: None,
        ring: Vec::new(),
        floor: 0.0,
        height: 2.7,
        openings: Vec::new(),
    };
    crate::household::Household.part(item, id, &room)
}

/// Where a catalogue chest stands to take the place of a chest drawn centred and facing `-Z`
/// at `old`, as the hand-authored buildings' first chests were.
pub fn chest_where(old: Pose) -> Pose {
    old.compose(Pose::at([0.0, 0.0, 0.27]).rotated(DQuat::from_rotation_y(std::f64::consts::PI)))
}

/// Where a catalogue bookcase stands to take the place of one drawn with its back on
/// `z = 0.36` and facing `-Z` at `old`.
pub fn bookcase_where(old: Pose) -> Pose {
    old.compose(Pose::at([0.0, 0.0, 0.36]).rotated(DQuat::from_rotation_y(std::f64::consts::PI)))
}

/// Where the catalogue's table set stands to take the place of one drawn centred at `old`.
pub fn table_where(old: Pose) -> Pose {
    old.compose(Pose::at([0.0, 0.0, -0.80]))
}

/// A param a hand table sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Param {
    /// A number.
    Float(f64),
    /// A whole number.
    Int(i64),
    /// One of a family's named choices.
    Choice(&'static str),
    /// Yes or no.
    Bool(bool),
}

/// One thing a hand-authored building is dressed with: what a hand table lists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    /// Its id in the building.
    pub id: &'static str,
    /// The family that makes it.
    pub family: &'static str,
    /// The room it stands in; empty outdoors.
    pub room: &'static str,
    /// Where its origin stands, building frame.
    pub at: [f64; 3],
    /// Degrees about `+Y` its front is turned from `+Z`.
    pub yaw: f64,
    /// Its seed.
    pub seed: u64,
    /// Params set by name.
    pub params: &'static [(&'static str, Param)],
    /// States set by name.
    pub states: &'static [(&'static str, &'static str)],
    /// The placement and the socket it stands on, if it stands on another thing.
    pub on: Option<(&'static str, &'static str)>,
}

impl Hand {
    /// A thing at `at`, turned `yaw` degrees, seeded `seed`, with nothing else set.
    #[must_use]
    pub const fn new(
        id: &'static str,
        family: &'static str,
        room: &'static str,
        at: [f64; 3],
        yaw: f64,
        seed: u64,
    ) -> Self {
        Self {
            id,
            family,
            room,
            at,
            yaw,
            seed,
            params: &[],
            states: &[],
            on: None,
        }
    }

    /// The same, with `params` set.
    #[must_use]
    pub const fn params(self, params: &'static [(&'static str, Param)]) -> Self {
        Self { params, ..self }
    }

    /// The same, with `states` set.
    #[must_use]
    pub const fn states(self, states: &'static [(&'static str, &'static str)]) -> Self {
        Self { states, ..self }
    }

    /// The same, standing on `socket` of the placement `host`.
    #[must_use]
    pub const fn on(self, host: &'static str, socket: &'static str) -> Self {
        Self {
            on: Some((host, socket)),
            ..self
        }
    }

    /// What the family is asked for.
    #[must_use]
    pub fn request(&self) -> ashlar_things::ThingRequest {
        use ashlar_things::{ThingRequest, Value};
        let mut request = ThingRequest::seeded(self.seed);
        for (name, param) in self.params {
            let value = match *param {
                Param::Float(v) => Value::Float(v),
                Param::Int(v) => Value::Int(v),
                Param::Choice(v) => Value::Choice(v.into()),
                Param::Bool(v) => Value::Bool(v),
            };
            request = request.with_param(*name, value);
        }
        for (name, state) in self.states {
            request = request.with_state(*name, *state);
        }
        request
    }

    /// The placement.
    #[must_use]
    pub fn placement(&self) -> ashlar_things::Placement {
        let pose = Pose::at(self.at).rotated(DQuat::from_rotation_y(self.yaw.to_radians()));
        let room = (!self.room.is_empty()).then_some(self.room);
        let mut placement =
            ashlar_things::by_hand(self.id, self.family, self.request(), pose, room);
        if let Some((host, socket)) = self.on {
            placement.host = Some(host.into());
            placement.socket = Some(socket.into());
        }
        placement
    }
}

/// A pile, a lean or a scatter put down by hand: an arrangement on a strip of floor whose
/// middle is `at`, its back edge toward the wall `yaw` faces away from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandHeap {
    /// Names its things: `{id}#{k}`.
    pub id: &'static str,
    /// The room it stands in; empty outdoors.
    pub room: &'static str,
    /// The roles and their weights.
    pub roles: &'static [(&'static str, f64)],
    /// `[fewest, most]`.
    pub count: [u32; 2],
    /// How it lies: `pile` (two layers), `lean` or `scatter`.
    pub how: &'static str,
    /// The strip's middle, building frame.
    pub at: [f64; 3],
    /// Degrees about `+Y` the strip's `+Z` (into the room) is turned from `+Z`.
    pub yaw: f64,
    /// The strip's `[along, deep]`, metres.
    pub size: [f64; 2],
    /// Seeds the arrangement.
    pub seed: u64,
}

impl HandHeap {
    /// Its things, by the kit.
    ///
    /// # Errors
    ///
    /// What the arrangement refuses.
    pub fn placements(
        &self,
        kit: &ashlar_things::Kit,
    ) -> Result<Vec<ashlar_things::Placement>, ValidationError> {
        use ashlar_things::{Arrangement, Placement, Source, SplitMix64, ThingId, arrange};
        let roles: Vec<(String, f64)> = self
            .roles
            .iter()
            .map(|(role, weight)| ((*role).to_owned(), *weight))
            .collect();
        let arrangement = match self.how {
            "pile" => Arrangement::Pile {
                roles,
                count: self.count,
                layers: 2,
                // Two sacks under one are rarely of a height, and only the higher holds it.
                support: 0.4,
                gap: [0.02, 0.05],
            },
            "lean" => Arrangement::Lean {
                roles,
                count: self.count,
                angle: [0.15, 0.28],
                gap: [0.03, 0.08],
            },
            _ => Arrangement::Scatter {
                roles,
                count: self.count,
                spacing: 0.3,
            },
        };
        let frame = Pose::at(self.at).rotated(DQuat::from_rotation_y(self.yaw.to_radians()));
        let surface = ashlar::SocketSurface::new(self.size).clear(2.4);
        let mut rng = SplitMix64::new(self.seed);
        let mut out = Vec::new();
        for item in arrange(&arrangement, &surface, kit, 0.6, &mut rng)? {
            let Some(family) = kit.get(&item.role) else {
                continue;
            };
            out.push(Placement {
                id: ThingId::new(format!("{}#{}", self.id, item.index)),
                family: family.id().to_owned(),
                request: item.request,
                look: item.look,
                pose: frame.compose(item.pose),
                room: (!self.room.is_empty()).then(|| self.room.to_owned()),
                host: None,
                socket: None,
                source: Source::Hand,
            });
        }
        Ok(out)
    }
}

/// A reference family's thing made as a piece of furniture for a room of a hand-authored
/// building: its part renamed `id`, every element interior and zoned to `room`.
///
/// # Errors
///
/// What the family refuses.
pub fn family_piece(
    family: &str,
    request: &ashlar_things::ThingRequest,
    id: &str,
    room: &str,
) -> Result<Part, ValidationError> {
    let part = crate::household::family(family).make(request)?.part;
    crate::household::rebuilt(part, id, &ZoneId::Room(room.into()))
}

/// A hand table's placements, in order. A thing that stands `on` another stands on that one's
/// socket: on a surface with its footprint centred on the socket's origin and turned `yaw`
/// degrees about it, on a hook with its [`hook`](ashlar_things::Family::hook) point on the
/// hook. Its own `at` is not read.
#[must_use]
pub fn hand_placements(table: &[Hand], kit: &ashlar_things::Kit) -> Vec<ashlar_things::Placement> {
    let mut placements: Vec<ashlar_things::Placement> = Vec::new();
    for hand in table {
        let mut placement = hand.placement();
        if let Some((host, socket)) = hand.on
            && let Some(pose) = on_socket(&placements, kit, host, socket, &placement, hand.yaw)
        {
            placement.pose = pose;
        }
        placements.push(placement);
    }
    placements
}

/// Where `thing` stands on the socket `socket` of the placement `host`, already placed.
fn on_socket(
    placements: &[ashlar_things::Placement],
    kit: &ashlar_things::Kit,
    host: &str,
    socket: &str,
    thing: &ashlar_things::Placement,
    yaw: f64,
) -> Option<Pose> {
    let host = placements.iter().find(|p| p.id.as_str() == host)?;
    let family = kit.get(&host.family)?;
    let made = kit.get(&thing.family)?;
    if let Some((_, frame, _)) = family
        .surfaces(&host.request)
        .into_iter()
        .find(|(id, _, _)| id == socket)
    {
        let [_, _, depth] = made.footprint(&thing.request);
        let turn = DQuat::from_rotation_y(yaw.to_radians());
        let centred = Pose::default()
            .rotated(turn)
            .compose(Pose::at([0.0, 0.0, -depth * 0.5]));
        return Some(host.pose.compose(frame).compose(centred));
    }
    let hook = family
        .make(&host.request)
        .ok()?
        .part
        .sockets
        .into_iter()
        .find(|s| s.id == socket)?;
    let point = made.hook(&thing.request)?;
    Some(
        host.pose
            .compose(hook.pose)
            .compose(Pose::at([-point[0], -point[1], -point[2]])),
    )
}
