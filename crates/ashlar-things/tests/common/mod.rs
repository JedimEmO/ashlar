//! A test kit of box families, a catalogue of boxes with sockets, and the village houses
//! furnished from it, shared by the crate's tests. No kernel.
#![allow(
    dead_code,
    reason = "each test file uses its own share of the fixtures"
)]

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, PI};

use ashlar::furnish::{
    Catalogue, FurnishRoom, Furnished, FurnitureItem, LAMP_DROP, Mount, RoomKind,
};
use ashlar::glam::DQuat;
use ashlar::layout::{HouseSize, furnish_rooms, generate, rooms_of, seeded_house, with_furniture};
use ashlar::{
    Axis, Building, Element, Geometry, Joint, Part, Pose, Socket, SocketSurface, ThingMeta,
    ValidationError, ZoneId,
};
use ashlar_things::{
    Arrangement, DressRule, FLAT, Family, Kit, ParamSpec, REST, SettingItem, StateSpec, Thing,
    ThingClass, ThingRequest, UPRIGHT,
};

/// A family of boxes: sizes drawn from the seed within ranges.
pub struct BoxFamily {
    pub id: &'static str,
    pub kind: &'static str,
    pub class: ThingClass,
    /// `[across, up, deep]` ranges.
    pub size: [[f64; 2]; 3],
    /// Whether it declares how it rests, as a book does.
    pub rests: bool,
    /// Whether it has a lid on a hinge.
    pub lid: bool,
    pub variants: u32,
    pub states: Vec<StateSpec>,
}

const BOOK_STATES: &[StateSpec] = &[
    StateSpec {
        name: REST,
        values: &[UPRIGHT, FLAT],
        default: FLAT,
    },
    StateSpec {
        name: "state",
        values: &["closed", "open"],
        default: "closed",
    },
];

impl BoxFamily {
    fn plain(id: &'static str, kind: &'static str, class: ThingClass, size: [[f64; 2]; 3]) -> Self {
        Self {
            id,
            kind,
            class,
            size,
            rests: false,
            lid: false,
            variants: 4,
            states: Vec::new(),
        }
    }
}

impl Family for BoxFamily {
    fn id(&self) -> &str {
        self.id
    }
    fn kind(&self) -> &str {
        self.kind
    }
    fn class(&self) -> &ThingClass {
        &self.class
    }
    fn params(&self) -> &[ParamSpec] {
        &[]
    }
    fn states(&self) -> &[StateSpec] {
        &self.states
    }
    fn variants(&self) -> u32 {
        self.variants
    }
    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let mut rng = request.stream("size");
        let [a, u, d] = self.size.map(|[lo, hi]| rng.range(lo, hi));
        if !self.rests {
            return [a, u, d];
        }
        // A book: `a` thick, `u` tall, `d` wide.
        let open = request.state_of(&self.states, "state") == "open";
        match (request.state_of(&self.states, REST), open) {
            (_, true) => [d * 2.0, a * 0.5, u],
            (UPRIGHT, false) => [a, u, d],
            _ => [u, a, d],
        }
    }
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let [a, u, d] = self.footprint(request);
        let body = Geometry::cuboid([a, u, d]).placed(Pose::at([-a * 0.5, 0.0, 0.0]));
        let mut part = Part::builder(self.id);
        if self.lid {
            let lid = u * 0.2;
            part = part
                .element(Element::new(
                    "body",
                    Geometry::cuboid([a, u - lid, d]).placed(Pose::at([-a * 0.5, 0.0, 0.0])),
                    "box",
                ))
                .element(
                    Element::new(
                        "lid",
                        Geometry::cuboid([a, lid, d]).placed(Pose::at([-a * 0.5, u - lid, 0.0])),
                        "box",
                    )
                    .on_joint("lid"),
                )
                .joint(Joint::hinge(
                    "lid",
                    Pose::at([0.0, u - lid, 0.0]),
                    Axis::X,
                    [0.0, 1.9],
                ))
                .socket(Socket::surface(
                    "inside",
                    Pose::at([0.0, 0.02, d * 0.5]),
                    SocketSurface::new([a - 0.04, d - 0.04])
                        .clear(u - lid - 0.04)
                        .holding(["any"]),
                ));
        } else {
            part = part.element(Element::new("body", body, "box"));
        }
        Ok(Thing {
            part: part.build()?,
            meta: ThingMeta {
                tags: vec!["test".into()],
                bounds: [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                state: request.state.clone(),
                ..ThingMeta::default()
            },
        })
    }
}

pub fn book() -> BoxFamily {
    BoxFamily {
        rests: true,
        variants: 8,
        states: BOOK_STATES.to_vec(),
        ..BoxFamily::plain(
            "test:book",
            "book",
            ThingClass::small(),
            [[0.015, 0.06], [0.17, 0.30], [0.12, 0.20]],
        )
    }
}

pub fn chest() -> BoxFamily {
    BoxFamily {
        lid: true,
        ..BoxFamily::plain(
            "test:chest",
            "chest",
            ThingClass::furniture(),
            [[0.6, 1.0], [0.4, 0.6], [0.4, 0.6]],
        )
    }
}

/// Books, tableware, cutlery and a chest, as boxes.
pub fn kit() -> Kit {
    let small = ThingClass::small;
    Kit::new()
        .with(book())
        .with(BoxFamily::plain(
            "test:cup",
            "cup",
            small(),
            [[0.07, 0.09], [0.08, 0.11], [0.07, 0.09]],
        ))
        .with(BoxFamily::plain(
            "test:plate",
            "plate",
            small(),
            [[0.22, 0.26], [0.02, 0.03], [0.22, 0.26]],
        ))
        .with(BoxFamily::plain(
            "test:bowl",
            "bowl",
            small(),
            [[0.14, 0.18], [0.06, 0.08], [0.14, 0.18]],
        ))
        .with(BoxFamily::plain(
            "test:jug",
            "jug",
            small(),
            [[0.14, 0.18], [0.2, 0.26], [0.12, 0.15]],
        ))
        .with(BoxFamily::plain(
            "test:knife",
            "knife",
            ThingClass::tiny(),
            [[0.02, 0.025], [0.01, 0.015], [0.19, 0.22]],
        ))
        .with(chest())
        .role("book", "test:book")
        .role("fork", "test:knife")
        .role("spoon", "test:knife")
        .role("knife", "test:knife")
        .role("cup", "test:cup")
        .role("plate", "test:plate")
        .role("bowl", "test:bowl")
        .role("jug", "test:jug")
}

/// The reference rules over the box catalogue.
pub fn rules() -> Vec<DressRule> {
    use RoomKind::{Bedroom, Hall, Kitchen, Living, Store, Study};
    let item = |role: &str, at: [f64; 2]| SettingItem {
        role: role.into(),
        at,
        turn: 0.0,
    };
    vec![
        DressRule {
            id: "shelf-books".into(),
            host: "bookshelf".into(),
            socket: "shelf-".into(),
            rooms: Vec::new(),
            arrangement: Arrangement::Row {
                role: "book".into(),
                fill: [0.6, 0.95],
                gap: [0.0, 0.004],
                lean: 0.5,
                lying: 0.15,
            },
            chance: 1.0,
        },
        DressRule {
            id: "table-settings".into(),
            host: "table-set".into(),
            socket: "top".into(),
            rooms: vec![Kitchen, Living],
            arrangement: Arrangement::Settings {
                seat: "seat".into(),
                setting: vec![
                    item("plate", [0.0, 0.2]),
                    item("cup", [-0.2, 0.33]),
                    item("knife", [-0.16, 0.2]),
                    item("fork", [0.16, 0.2]),
                ],
                centre: vec!["jug".into(), "bowl".into()],
            },
            chance: 1.0,
        },
        DressRule {
            id: "desk-book".into(),
            host: "desk".into(),
            socket: "top".into(),
            rooms: vec![Study],
            arrangement: Arrangement::Single {
                role: "book".into(),
                state: BTreeMap::from([("state".to_owned(), "open".to_owned())]),
                turn: 0.2,
            },
            chance: 1.0,
        },
        DressRule {
            id: "desk-stack".into(),
            host: "desk".into(),
            socket: "top".into(),
            rooms: vec![Study],
            arrangement: Arrangement::Stack {
                role: "book".into(),
                count: [1, 4],
                skew: 0.3,
            },
            chance: 0.7,
        },
        DressRule {
            id: "chest-top".into(),
            host: "chest".into(),
            socket: "lid-top".into(),
            rooms: vec![Hall, Bedroom, Store],
            arrangement: Arrangement::Stack {
                role: "book".into(),
                count: [1, 3],
                skew: 0.4,
            },
            chance: 0.5,
        },
    ]
}

/// The household's items as boxes with the sockets the rules name.
pub struct Boxes(Vec<FurnitureItem>);

fn item(id: &str, size: [f64; 3], mount: Mount, kinds: &[RoomKind]) -> FurnitureItem {
    FurnitureItem {
        kinds: kinds.to_vec(),
        ..FurnitureItem::new(id, size, mount)
    }
}

impl Boxes {
    pub fn new() -> Self {
        use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Store, Study};
        let mut items = vec![
            FurnitureItem {
                required: true,
                count: [1, 1],
                ..FurnitureItem::new("pendant", [0.40, 0.70, 0.40], Mount::Ceiling)
            },
            FurnitureItem {
                clearance: 0.5,
                ..item(
                    "chest",
                    [0.96, 0.49, 0.54],
                    Mount::Wall,
                    &[Hall, Bedroom, Store],
                )
            },
            FurnitureItem {
                count: [0, 2],
                tall: true,
                clearance: 0.6,
                ..item(
                    "bookshelf",
                    [1.42, 2.04, 0.38],
                    Mount::Wall,
                    &[Living, Study],
                )
            },
            FurnitureItem {
                min_area: 11.0,
                clearance: 0.3,
                weight: 2.0,
                ..item(
                    "table-set",
                    [1.92, 0.78, 1.60],
                    Mount::Centre,
                    &[Kitchen, Living],
                )
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                min_area: 12.0,
                to_ceiling: true,
                clearance: 0.4,
                ..item("hearth", [1.72, 2.68, 0.70], Mount::Wall, &[Living])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                to_ceiling: true,
                clearance: 0.4,
                ..item("range", [1.40, 2.68, 0.67], Mount::Wall, &[Kitchen])
            },
            FurnitureItem {
                clearance: 0.4,
                ..item("worktable", [1.20, 0.95, 0.70], Mount::Wall, &[Kitchen])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.6,
                ..item("bed", [1.52, 1.06, 2.06], Mount::Wall, &[Bedroom])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.3,
                ..item("washstand", [0.80, 0.85, 0.50], Mount::Wall, &[Bath])
            },
            FurnitureItem {
                required: true,
                count: [1, 3],
                weight: 2.0,
                ..item("crates", [0.80, 0.70, 0.60], Mount::Wall, &[Store])
            },
            FurnitureItem {
                required: true,
                count: [1, 1],
                clearance: 0.3,
                ..item("desk", [1.10, 0.76, 0.60], Mount::Wall, &[Study])
            },
        ];
        for host in ["chest", "desk"] {
            items.push(FurnitureItem {
                weight: 1.5,
                ..FurnitureItem::new(
                    format!("candle-on-{host}"),
                    [0.12, 0.30, 0.12],
                    Mount::OnTop(host.into()),
                )
            });
        }
        Self(items)
    }
}

/// A seat socket at `[x, z]` on a table `top` high, +Z pointing into the table.
fn seat(n: u32, at: [f64; 2], top: f64, yaw: f64) -> Socket {
    Socket::new(
        format!("seat-{n}"),
        Pose::at([at[0], top, at[1]]).rotated(DQuat::from_rotation_y(yaw)),
    )
}

impl Catalogue for Boxes {
    fn items(&self) -> &[FurnitureItem] {
        &self.0
    }

    fn part(&self, item: &str, part_id: &str, room: &FurnishRoom) -> Result<Part, ValidationError> {
        let found = self
            .0
            .iter()
            .find(|i| i.id == item)
            .expect("the item is ours");
        let [w, mut h, d] = found.size;
        if found.to_ceiling {
            h = room.height - 0.025;
        }
        let geometry = if found.mount == Mount::Ceiling {
            Geometry::cuboid([w, h, d]).placed(Pose::at([-w * 0.5, LAMP_DROP - h, -d * 0.5]))
        } else {
            Geometry::cuboid([w, h, d]).placed(Pose::at([-w * 0.5, 0.0, 0.0]))
        };
        let mut part = Part::builder(part_id).element(
            Element::new("body", geometry, "furniture")
                .zone(ZoneId::Room(room.id.clone()))
                .interior(),
        );
        let top = |inset: f64| {
            Socket::surface(
                "top",
                Pose::at([0.0, h, d * 0.5]),
                SocketSurface::new([w - inset, d - inset]),
            )
        };
        match item {
            "bookshelf" => {
                for k in 0..4 {
                    part = part.socket(Socket::surface(
                        format!("shelf-{k}"),
                        Pose::at([0.0, 0.1 + 0.48 * f64::from(k), d * 0.5]),
                        SocketSurface::new([w - 0.06, d - 0.04])
                            .clear(0.40)
                            .holding(["book"]),
                    ));
                }
            }
            "table-set" => {
                part = part
                    .socket(top(0.1))
                    .socket(seat(0, [0.0, d], h, PI))
                    .socket(seat(1, [0.0, 0.0], h, 0.0))
                    .socket(seat(2, [-w * 0.5, d * 0.5], h, FRAC_PI_2))
                    .socket(seat(3, [w * 0.5, d * 0.5], h, -FRAC_PI_2));
            }
            "chest" => {
                part = part.socket(Socket::surface(
                    "lid-top",
                    Pose::at([0.0, h, d * 0.5]),
                    SocketSurface::new([w - 0.08, d - 0.08]),
                ));
            }
            "desk" | "worktable" => part = part.socket(top(0.04)),
            "bed" => {
                part = part.socket(Socket::surface(
                    "mattress",
                    Pose::at([0.0, h, d * 0.5]),
                    SocketSurface::new([w - 0.2, d - 0.4]).holding(["book"]),
                ));
            }
            _ => {}
        }
        part.build()
    }
}

/// A village house of `size` at `seed`, furnished from the boxes, its slots bound.
pub struct House {
    pub rooms: Vec<FurnishRoom>,
    pub furnished: Furnished,
    pub building: Building,
}

pub fn house(size: HouseSize, seed: u64) -> House {
    let mut spec = seeded_house(size, seed);
    spec.materials
        .insert("furniture".into(), "library:wood-floor".into());
    spec.materials
        .insert("box".into(), "library:wood-floor".into());
    let generated = generate(&spec).expect("generates");
    let rooms = rooms_of(&generated);
    let furnished = furnish_rooms(&rooms, &Boxes::new(), "f:", seed).expect("furnishes");
    let building =
        with_furniture(generated.building.clone(), &furnished).expect("the furniture joins");
    House {
        rooms,
        furnished,
        building,
    }
}

/// A few houses of every size.
pub fn houses() -> Vec<(String, House)> {
    let mut out = Vec::new();
    for size in HouseSize::ALL {
        for seed in [1, 7, 21] {
            out.push((format!("{size:?} seed {seed}"), house(size, seed)));
        }
    }
    out
}

/// The states a populate prop rests in.
const PROP_STATES: &[StateSpec] = &[StateSpec {
    name: REST,
    values: &[UPRIGHT, FLAT, ashlar_things::LEANING, ashlar_things::HUNG],
    default: UPRIGHT,
}];

/// A box prop for the populate machinery: sizes drawn from the seed, lying on its side when
/// asked `rest = flat`, a hook at the middle of its top when `hooked`, and the sockets
/// `sockets` makes from its size.
pub struct Prop {
    pub id: &'static str,
    pub kind: &'static str,
    pub class: ThingClass,
    pub size: [[f64; 2]; 3],
    pub hooked: bool,
    pub sockets: fn([f64; 3]) -> Vec<Socket>,
}

impl Prop {
    pub fn new(id: &'static str, kind: &'static str, size: [[f64; 2]; 3]) -> Self {
        Self {
            id,
            kind,
            class: ThingClass::small(),
            size,
            hooked: false,
            sockets: |_| Vec::new(),
        }
    }
}

impl Family for Prop {
    fn id(&self) -> &str {
        self.id
    }
    fn kind(&self) -> &str {
        self.kind
    }
    fn class(&self) -> &ThingClass {
        &self.class
    }
    fn params(&self) -> &[ParamSpec] {
        &PROP_PARAMS
    }
    fn states(&self) -> &[StateSpec] {
        PROP_STATES
    }
    fn variants(&self) -> u32 {
        4
    }
    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let mut rng = request.stream("size");
        let [a, u, d] = self.size.map(|[lo, hi]| rng.range(lo, hi));
        let scale = request
            .params
            .get("scale")
            .and_then(ashlar_things::Value::float)
            .unwrap_or(1.0);
        let [a, u, d] = [a * scale, u * scale, d * scale];
        if request.state_of(PROP_STATES, REST) == FLAT {
            [u, a, d]
        } else {
            [a, u, d]
        }
    }
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        request.resolve(&PROP_PARAMS, self.id)?;
        let [a, u, d] = self.footprint(request);
        let mut part = Part::builder(self.id).element(Element::new(
            "body",
            Geometry::cuboid([a, u, d]).placed(Pose::at([-a * 0.5, 0.0, 0.0])),
            "box",
        ));
        for socket in (self.sockets)([a, u, d]) {
            part = part.socket(socket);
        }
        Ok(Thing {
            part: part.build()?,
            meta: ThingMeta {
                bounds: [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                state: request.state.clone(),
                ..ThingMeta::default()
            },
        })
    }
    fn hook(&self, request: &ThingRequest) -> Option<[f64; 3]> {
        let [_, u, d] = self.footprint(request);
        self.hooked.then_some([0.0, u, d * 0.5])
    }
}

/// The one param a prop reads: a scale on its size, so role params can be seen to arrive.
static PROP_PARAMS: [ParamSpec; 1] = [ParamSpec {
    name: "scale",
    range: ashlar_things::ParamRange::Float([0.5, 2.0]),
    doc: "scales the drawn size",
}];

/// The box kit with the populate props: sacks and crates to pile, brooms to lean, cloaks to
/// hang, a peg rail with four pegs, a basket and a shelf to fill, loaves to fill them with.
pub fn populate_kit() -> Kit {
    kit()
        .with(Prop::new(
            "test:sack",
            "sack",
            [[0.40, 0.55], [0.30, 0.36], [0.55, 0.80]],
        ))
        .with(Prop::new(
            "test:crate",
            "crate",
            [[0.50, 0.70], [0.35, 0.50], [0.40, 0.55]],
        ))
        .with(Prop::new(
            "test:broom",
            "broom",
            [[0.20, 0.26], [1.20, 1.40], [0.06, 0.10]],
        ))
        .with(Prop {
            hooked: true,
            ..Prop::new(
                "test:cloak",
                "cloak",
                [[0.40, 0.50], [0.80, 1.00], [0.06, 0.12]],
            )
        })
        .with(Prop::new(
            "test:loaf",
            "loaf",
            [[0.16, 0.22], [0.08, 0.11], [0.16, 0.22]],
        ))
        .with(Prop {
            sockets: |[a, _, d]| {
                (0..4)
                    .map(|k| {
                        Socket::new(
                            format!("peg-{k}"),
                            Pose::at([-a * 0.375 + a * 0.25 * f64::from(k), 0.12, d]),
                        )
                    })
                    .collect()
            },
            ..Prop::new(
                "test:peg-rail",
                "peg-rail",
                [[0.9, 1.1], [0.14, 0.16], [0.06, 0.08]],
            )
        })
        .with(Prop {
            sockets: |[a, u, d]| {
                vec![Socket::surface(
                    "inside",
                    Pose::at([0.0, 0.02, d * 0.5]),
                    SocketSurface::new([a - 0.04, d - 0.04]).clear(u - 0.03),
                )]
            },
            ..Prop::new(
                "test:basket",
                "basket",
                [[0.40, 0.50], [0.20, 0.26], [0.32, 0.40]],
            )
        })
        .with(Prop {
            sockets: |[a, u, d]| {
                vec![Socket::surface(
                    "top-0",
                    Pose::at([0.0, u, d * 0.5]),
                    SocketSurface::new([a - 0.02, d - 0.02]).clear(0.5),
                )]
            },
            ..Prop::new(
                "test:shelf",
                "shelf",
                [[0.9, 1.2], [0.03, 0.04], [0.5, 0.55]],
            )
        })
        .with(Prop {
            class: ThingClass::furniture(),
            ..Prop::new(
                "test:screen",
                "screen",
                [[1.0, 1.0], [1.8, 1.8], [0.1, 0.1]],
            )
        })
        .role("sack", "test:sack")
        .role("crate", "test:crate")
        .role("broom", "test:broom")
        .role("cloak", "test:cloak")
        .role("loaf", "test:loaf")
        .role("peg-rail", "test:peg-rail")
        .role("basket", "test:basket")
        .role("shelf", "test:shelf")
}
