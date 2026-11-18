//! A street of generated buildings: one on each kind of lot the seeded generator draws, a
//! chamfered corner under a mansard and a two-storey L with a gable, and a courtyard block at
//! the end of it.
//!
//! Every building but the last comes out of [`ashlar::layout::generate`] from a seeded lot. Each
//! is placed with its street edge on the street line, doors facing the street: the lot's place
//! is chosen so that, composed with the building's [`frame`](ashlar::layout::GeneratedBuilding::frame),
//! the longest edge runs along `+X` with the building behind it. The courtyard block is written
//! by hand, a [`Floorplan`] ring of four rooms round a 10 by 8 m court under a hipped
//! [`FootprintRoof`] with a hole in it, because the solver does not cut holed lots yet.

use ashlar::footprint::Footprint;
use ashlar::glam::{DQuat, DVec3};
use ashlar::layout::{
    LayoutReport, LotSpec, RoomRequest, StairLink, StoreyProgram, generate, seeded_spec,
};
use ashlar::roof::{FootprintRoof, RoofSpec};
use ashlar::{
    Building, BuildingBuilder, DoorSpec, Floorplan, Instance, MergeGroup, Pose, RoomSpec,
    StoreyPlan, ValidationError, WindowSpec, ZoneId,
};

/// How far apart the lots stand along the street.
const SPACING: f64 = 30.0;

/// The palette every building of the street binds.
const PALETTE: [(&str, &str); 13] = [
    ("facade", "showcase:lime-wash"),
    ("reveal", "showcase:lime-wash"),
    ("plaster", "showcase:interior-plaster"),
    ("ceiling", "showcase:interior-plaster"),
    ("floor", "library:wood-floor"),
    ("stair", "library:wood-floor"),
    ("structure", "library:formed-concrete"),
    ("sill", "library:formed-concrete"),
    ("roof", "library:pantiles"),
    ("trim", "showcase:dark-metal"),
    ("metal", "showcase:dark-metal"),
    ("glass", "showcase:cottage-glass"),
    ("dressing", "library:dressed-stone"),
];

/// A mansard's tiles.
const MANSARD_ROOF: &str = "library:roof-scales";

/// One generated building of the street, as placed.
#[derive(Clone, Debug)]
pub struct Lot {
    /// The prefix of its instances, groups and rooms in the street.
    pub name: String,
    /// What it was generated from.
    pub spec: LotSpec,
    /// What the solver decided.
    pub report: LayoutReport,
    /// Building frame to street frame.
    pub place: Pose,
}

/// The street, and what a test needs to check it.
#[derive(Clone, Debug)]
pub struct Street {
    /// Every building in one recipe.
    pub building: Building,
    /// The generated buildings, in street order.
    pub lots: Vec<Lot>,
    /// Every generated building's stairs, placed in the street and renamed with their prefix.
    pub stairs: Vec<StairLink>,
}

/// `program` with `storeys` storeys: the ground as it is, and upper storeys copied from its
/// first upper one, or a default of two bedrooms and a bath.
fn with_storeys(mut spec: LotSpec, storeys: usize) -> LotSpec {
    let upper = spec
        .storeys
        .get(1)
        .cloned()
        .unwrap_or_else(|| StoreyProgram {
            rooms: [("bed-1", 1.6), ("bed-2", 1.2), ("bath", 0.6)]
                .into_iter()
                .map(|(id, weight)| RoomRequest {
                    id: id.into(),
                    weight,
                    entrance: false,
                })
                .collect(),
        });
    spec.storeys.truncate(1);
    while spec.storeys.len() < storeys {
        spec.storeys.push(upper.clone());
    }
    spec
}

/// The street's lot specs, in order: rectangle, L, T, U, chamfered corner, wedge, a chamfered
/// corner under a mansard, and a two-storey L with gables on both arms' ends.
pub fn specs() -> Vec<(String, LotSpec)> {
    let mut specs = vec![
        ("rectangle", with_storeys(seeded_spec(6), 2)),
        ("ell", with_storeys(seeded_spec(7), 3)),
        ("tee", with_storeys(seeded_spec(8), 2)),
        ("you", with_storeys(seeded_spec(9), 2)),
        ("corner", with_storeys(seeded_spec(10), 2)),
        ("wedge", with_storeys(seeded_spec(11), 1)),
        ("mansard", with_storeys(seeded_spec(16), 2)),
        ("gabled-ell", with_storeys(seeded_spec(13), 2)),
    ];
    // A mansard's slopes wear scales instead of pantiles; the solver gives every family but
    // the rectangle one in three, and seed 16 is a chamfered corner's.
    assert!(
        matches!(specs[6].1.roof, RoofSpec::Mansard { .. }),
        "seed 16 is a mansard"
    );
    // An L's two arm ends are its edges 1 and 4.
    let pitch = 40_f64.to_radians();
    specs[7].1.roof = RoofSpec::Gable {
        pitch,
        ends: vec![1, 4],
    };
    specs
        .into_iter()
        .map(|(name, mut spec)| {
            spec.id = format!("street:{name}");
            for (slot, key) in PALETTE {
                spec.materials.insert(slot.into(), key.into());
            }
            (name.to_owned(), spec)
        })
        .collect()
}

/// The pose putting a building's street edge on the street line at `x`: the edge along `+X`,
/// the building behind it on `+Z`.
fn street_place(footprint: &Footprint, x: f64) -> Pose {
    let edges = footprint.edges();
    let street = edges
        .iter()
        .fold(None::<&ashlar::FootprintEdge>, |best, e| match best {
            Some(b) if b.length() + 1e-9 >= e.length() => Some(b),
            _ => Some(e),
        })
        .expect("a footprint has edges");
    // The edge's yaw turns +X onto it, so its inverse turns it onto +X.
    let turn = DQuat::from_rotation_y(-street.yaw());
    let middle = street.a.midpoint(street.b);
    let at = turn * DVec3::new(middle.x, 0.0, middle.y);
    Pose::at([x - at.x, 0.0, -at.z]).rotated(turn)
}

/// A zone naming a room, renamed to the room's prefixed id.
fn prefixed_zone(zone: &ZoneId, name: &str) -> ZoneId {
    match zone {
        ZoneId::Room(room) => ZoneId::Room(format!("{name}/{room}")),
        ZoneId::Exterior => ZoneId::Exterior,
    }
}

/// Add `building`'s parts, instances, groups and rooms to `builder`, placed by `place` and
/// prefixed `{name}/`. Parts keep their ids, which are prefixed by the building's own id.
fn add(
    mut builder: BuildingBuilder,
    building: Building,
    name: &str,
    place: Pose,
    roof: Option<&str>,
) -> BuildingBuilder {
    let recipe = building.into_recipe();
    let placed = |pose: Pose| Pose {
        translation: place.transform_point(pose.translation),
        rotation: place.rotation * pose.rotation,
    };
    for mut part in recipe.parts {
        for element in &mut part.elements {
            element.zone = prefixed_zone(&element.zone, name);
            if let Some(faces) = &mut element.face_slots {
                for zone in faces.face_zones.values_mut() {
                    *zone = prefixed_zone(zone, name);
                }
            }
        }
        builder = builder.part(part);
    }
    for group in recipe.groups {
        let mut prefixed = MergeGroup::new(format!("{name}/{}", group.id));
        prefixed.storey = group.storey;
        builder = builder.group(prefixed);
    }
    for mut instance in recipe.instances {
        if let (Some(key), true) = (roof, instance.id == "roof") {
            instance = instance.material("roof", key);
        }
        instance.id = format!("{name}/{}", instance.id);
        instance.group = instance.group.map(|g| format!("{name}/{g}"));
        instance.pose = placed(instance.pose);
        builder = builder.instance(instance);
    }
    for mut room in recipe.rooms {
        room.id = format!("{name}/{}", room.id);
        room.group = room.group.map(|g| format!("{name}/{g}"));
        room.pose = placed(room.pose);
        builder = builder.room(room);
    }
    builder
}

/// The courtyard block: four rooms round a 10 by 8 m court in a 20 by 16 m block, a door from
/// the street and one between each pair of rooms, under a hipped roof whose eaves run round
/// the court as well as the street.
fn courtyard() -> Result<Building, ValidationError> {
    let south = [[0.0, 0.0], [20.0, 0.0], [15.0, 4.0], [5.0, 4.0]];
    let east = [[20.0, 0.0], [20.0, 16.0], [15.0, 12.0], [15.0, 4.0]];
    let north = [[20.0, 16.0], [0.0, 16.0], [5.0, 12.0], [15.0, 12.0]];
    let west = [[0.0, 16.0], [0.0, 0.0], [5.0, 4.0], [5.0, 12.0]];
    let middle = |a: [f64; 2], b: [f64; 2]| [a[0].midpoint(b[0]), a[1].midpoint(b[1])];
    let trapezoid = |id: &str, polygon: [[f64; 2]; 4]| {
        RoomSpec::polygon(id, polygon, "plaster", "floor", "ceiling")
    };
    let mut ground = StoreyPlan::new("g", 0, 0.0, 2.8)
        .room(trapezoid("south", south))
        .room(trapezoid("east", east))
        .room(trapezoid("north", north))
        .room(trapezoid("west", west))
        .door(DoorSpec::new("entrance", [10.0, 0.0]).size(1.2, 2.3))
        .door(DoorSpec::new("se", middle(south[1], south[2])).size(0.9, 2.1))
        .door(DoorSpec::new("ne", middle(east[1], east[2])).size(0.9, 2.1))
        .door(DoorSpec::new("nw", middle(north[1], north[2])).size(0.9, 2.1));
    for (id, at) in [
        ("street-w", [4.6, 0.0]),
        ("street-e", [15.4, 0.0]),
        ("court-s", [10.0, 4.0]),
        ("court-e", [15.0, 8.0]),
        ("court-n", [10.0, 12.0]),
        ("court-w", [5.0, 8.0]),
        ("east", [20.0, 8.0]),
        ("north", [10.0, 16.0]),
        ("west", [0.0, 8.0]),
    ] {
        ground = ground.window(WindowSpec::new(id, at).dimensions(1.2, 1.4, 0.9));
    }
    let mut plan = Floorplan::new("street:courtyard");
    for (slot, key) in PALETTE {
        plan = plan.material(slot, key);
    }
    // The roof stands on the walls' outer faces, 0.28 m outside the room line on the street
    // and on the court.
    let outline = Footprint::with_holes(
        [
            [-0.28, -0.28],
            [20.28, -0.28],
            [20.28, 16.28],
            [-0.28, 16.28],
        ],
        [vec![
            [5.28, 4.28],
            [14.72, 4.28],
            [14.72, 11.72],
            [5.28, 11.72],
        ]],
    )?;
    let roof = FootprintRoof::hip("street:courtyard:roof", outline, 35_f64.to_radians()).build()?;
    plan.storey(ground)
        .into_builder()?
        .group(MergeGroup::new("roof").storey(1))
        .part(roof)
        .instance(
            Instance::new("roof", "street:courtyard:roof")
                .placed(Pose::at([0.0, 2.8, 0.0]))
                .group("roof"),
        )
        .build()
}

/// The street and what was generated for it.
///
/// # Errors
///
/// Whatever a lot's generation or the courtyard block refuses.
pub fn street() -> Result<Street, ValidationError> {
    let mut builder = Building::builder("showcase:parametric-street").merged();
    for (slot, key) in PALETTE {
        builder = builder.material(slot, key);
    }
    let mut lots = Vec::new();
    let mut stairs = Vec::new();
    for (index, (name, spec)) in specs().into_iter().enumerate() {
        let generated = generate(&spec)?;
        // The lot's footprint in the building frame, whose longest edge is the street edge.
        let inverse = generated.frame.inverse();
        let local = Footprint::new(spec.footprint.outer().iter().map(|p| {
            let q = inverse.transform_point(DVec3::new(p.x, 0.0, p.y));
            [q.x, q.z]
        }))?;
        #[allow(clippy::cast_precision_loss, reason = "eight lots")]
        let place = street_place(&local, index as f64 * SPACING);
        let roof = matches!(spec.roof, RoofSpec::Mansard { .. }).then_some(MANSARD_ROOF);
        for link in &generated.report.stair_links {
            stairs.push(StairLink {
                instance: format!("{name}/{}", link.instance),
                lower: format!("{name}/{}", link.lower),
                upper: format!("{name}/{}", link.upper),
                foot: place.transform_point(link.foot),
                head: place.transform_point(link.head),
            });
        }
        builder = add(builder, generated.building, &name, place, roof);
        lots.push(Lot {
            name,
            spec,
            report: generated.report,
            place,
        });
    }
    #[allow(clippy::cast_precision_loss, reason = "eight lots")]
    let end = Pose::at([lots.len() as f64 * SPACING - 10.0, 0.0, 0.28]);
    builder = add(builder, courtyard()?, "courtyard", end, None);
    Ok(Street {
        building: builder.build()?,
        lots,
        stairs,
    })
}

/// The street as one building, for the preview.
///
/// # Errors
///
/// As [`street`].
pub fn building() -> Result<Building, ValidationError> {
    street().map(|street| street.building)
}
