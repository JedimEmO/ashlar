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

use crate::household::Household;
use crate::things::{self, Style};
use ashlar::footprint::Footprint;
use ashlar::furnish::Furnished;
use ashlar::glam::{DQuat, DVec3};
use ashlar::layout::{
    GeneratedBuilding, HouseSize, LayoutReport, LotSpec, RoomRequest, StairLink, StoreyProgram,
    furnish_rooms, generate, rooms_of, seeded_house, seeded_spec, with_furniture,
};
use ashlar::roof::{FootprintRoof, RoofSpec};
use ashlar::{
    Building, BuildingBuilder, DoorSpec, Floorplan, Instance, MergeGroup, Pose, RoomSpec,
    StoreyPlan, ThingMeta, ValidationError, WindowSpec, ZoneId,
};
use ashlar_things::{Disposition, Dressed, Dressing, Placement, apply, check, dress};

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
                .map(|(id, weight)| RoomRequest::new(id, weight))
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
    // A merged thing's part is named by its room and variant, `thing:{room}:{digest}`, and
    // two houses with a room of one name dress it with one variant: the house's name keeps
    // the two apart, as its zones do.
    let thing_part = |id: &str| {
        id.strip_prefix("thing:")
            .map_or_else(|| id.to_owned(), |rest| format!("thing:{name}/{rest}"))
    };
    for mut part in recipe.parts {
        part.id = thing_part(&part.id);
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
        instance.part = thing_part(&instance.part);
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
                landing: place.transform_point(link.landing),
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

/// The four village houses, in the order `house-baker`, `house-stone`, `house-cottage` and
/// `house-brick`: a gabled farmhouse in lime-wash with green paint and shutters, an L-shaped
/// house in ashlar with an oxblood door, a cottage in ochre render with blue paint and
/// shutters, and a corner house in brick with a black door.
pub const VILLAGE: [(&str, HouseSize, u64); 4] = [
    ("house-baker", HouseSize::Farmhouse, 1),
    ("house-stone", HouseSize::LHouse, 5),
    ("house-cottage", HouseSize::Cottage, 2),
    ("house-brick", HouseSize::Corner, 6),
];

/// What a village house's slots are bound to: its facade, trim, door and shutter paint,
/// roof, the cloth of its rugs and curtains, and what every house shares.
fn village_palette(name: &str) -> Vec<(&'static str, &'static str)> {
    let (facade, trim, door, roof, cloth, curtain) = match name {
        "house-baker" => (
            "showcase:lime-wash",
            "showcase:paint-white",
            "showcase:paint-green",
            "library:clay-roof-tiles",
            "showcase:rug-madder",
            "showcase:linen",
        ),
        "house-stone" => (
            "library:ashlar-blocks",
            "showcase:dark-oak",
            "showcase:paint-oxblood",
            "showcase:clay-tiles-dark",
            "showcase:rug-indigo",
            "showcase:curtain-madder",
        ),
        "house-cottage" => (
            "showcase:render-ochre",
            "showcase:paint-white",
            "showcase:paint-blue",
            "library:clay-roof-tiles",
            "showcase:rug-indigo",
            "showcase:linen",
        ),
        _ => (
            "library:brick",
            "showcase:paint-white",
            "showcase:paint-black",
            "showcase:clay-tiles-dark",
            "showcase:rug-madder",
            "showcase:curtain-madder",
        ),
    };
    // Shutters wear the door's paint where the house has open shutters; the closed ones on a
    // blind bay of a house without them wear its trim, so a black door does not leave a
    // black hole in the wall.
    let shutter = if matches!(name, "house-baker" | "house-cottage") {
        door
    } else {
        trim
    };
    let mut palette = vec![
        ("facade", facade),
        ("reveal", facade),
        ("trim", trim),
        ("door", door),
        ("shutter", shutter),
        ("roof", roof),
        ("cloth", cloth),
        ("curtain", curtain),
        ("structure", "showcase:interior-plaster"),
        ("sill", "showcase:trim-stone"),
        ("dressing", "library:dressed-stone"),
        ("metal", "showcase:forged-iron"),
        ("stair", "library:wood-floor"),
        ("glass", "library:window-glass"),
        ("glass_far", "showcase:house-glass-far"),
        ("plaster", "showcase:interior-plaster"),
        ("floor", "library:wood-floor"),
        ("ceiling", "showcase:interior-plaster"),
        ("wall-lime", "showcase:interior-plaster"),
        ("wall-ochre", "showcase:plaster-ochre"),
        ("wall-sage", "showcase:plaster-sage"),
        ("wall-blue", "showcase:plaster-blue"),
        ("wall-rose", "showcase:plaster-rose"),
        ("floor-boards", "library:wood-floor"),
        ("floor-flags", "library:paving-slabs"),
        ("floor-tiles", "library:ceramic-tile"),
        ("ceiling-boards", "showcase:dark-oak"),
        ("trim-oak", "showcase:dark-oak"),
        ("trim-white", "showcase:paint-white"),
        ("timber_frame", "showcase:dark-oak"),
        ("linen", "showcase:linen"),
        ("ceramic", "showcase:earthenware"),
        ("shade", "showcase:lamp-shade"),
        ("lamp", "showcase:lamp-glow"),
        ("embers", "showcase:coals"),
        ("book_red", "showcase:book-red"),
        ("book_blue", "showcase:book-blue"),
        ("stone_plinth", "library:ashlar-blocks"),
    ];
    // The furniture's own oak and the things' materials; the trim keeps its dark oak, and
    // the house's iron its forged iron.
    for (slot, key) in things::BINDINGS {
        if !palette.iter().any(|(bound, _)| *bound == slot) {
            palette.push((slot, key));
        }
    }
    palette
}

/// One village house's lot: [`seeded_house`] with its palette bound, its id the house's
/// name, and shutters on the two houses whose paint is meant for them.
#[must_use]
pub fn village_spec(name: &str, size: HouseSize, seed: u64) -> LotSpec {
    let mut spec = seeded_house(size, seed);
    spec.id = name.into();
    for (slot, key) in village_palette(name) {
        spec.materials.insert(slot.into(), key.into());
    }
    if let Some(dress) = &mut spec.dress {
        dress.window.shutters = matches!(name, "house-baker" | "house-cottage");
    }
    spec
}

/// A village house generated and furnished from the household catalogue.
///
/// # Errors
///
/// Whatever generation or furnishing refuses.
pub fn furnished_house(
    spec: &LotSpec,
) -> Result<(GeneratedBuilding, Furnished, Building), ValidationError> {
    let generated = generate(spec)?;
    let furnished = furnish_rooms(
        &rooms_of(&generated),
        &Household,
        &format!("{}:furniture:", spec.id),
        spec.seed,
    )?;
    let building = with_furniture(generated.building.clone(), &furnished)?;
    Ok((generated, furnished, building))
}

/// A village house generated, furnished from the household catalogue and dressed by the
/// reference village rules, each placement merged or loose as `dispose` says, its loose
/// things' files under `dir`.
///
/// Returns the generated house, its furnishing, the placements as dressed (before
/// `dispose`) and what [`apply`] made of them: the building and the thing files.
///
/// # Errors
///
/// Whatever generation, furnishing, dressing, the placements' check or `apply` refuses.
pub fn dressed_house(
    spec: &LotSpec,
    dressing: &Dressing,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
    dir: &str,
) -> Result<(GeneratedBuilding, Furnished, Vec<Placement>, Dressed), ValidationError> {
    let (generated, furnished, building) = furnished_house(spec)?;
    let rooms = rooms_of(&generated);
    let kit = things::kit(Style::Village);
    let placements = dress(
        &rooms,
        &furnished,
        &things::rules(Style::Village),
        &kit,
        dressing,
    )?;
    check(&placements, &kit, &building, &furnished.rooms)?;
    let dressed = apply(building, &placements, &kit, &rooms, dir, dispose)?;
    Ok((generated, furnished, placements, dressed))
}

/// The showcase's own dressing of a village house: fairly full and fairly tidy, seeded by
/// the house.
#[must_use]
pub fn village_dressing(seed: u64) -> Dressing {
    Dressing {
        density: 0.8,
        tidiness: 0.55,
        seed,
    }
}

/// How far apart the village houses stand along the street.
const VILLAGE_SPACING: f64 = 16.0;

/// The four village houses in a row along `+X`, doors to the street on `-Z`, each furnished,
/// dressed with every thing merged, and wearing its own palette.
///
/// # Errors
///
/// Whatever generation, furnishing or dressing refuses.
pub fn village_houses() -> Result<Building, ValidationError> {
    let mut builder = Building::builder("showcase:village-houses").merged();
    for (k, (name, size, seed)) in VILLAGE.into_iter().enumerate() {
        let spec = village_spec(name, size, seed);
        let merged = |_: &Placement, _: &ThingMeta| Disposition::Merged;
        let (_, _, _, dressed) = dressed_house(&spec, &village_dressing(seed), &merged, "things")?;
        let building = dressed.building;
        if k == 0 {
            for (slot, key) in &spec.materials {
                builder = builder.material(slot, key);
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "four houses")]
        let place = Pose::at([k as f64 * VILLAGE_SPACING, 0.0, 0.0]);
        builder = add_with_palette(builder, building, name, place, &spec.materials);
    }
    builder.build()
}

/// [`add`], with every instance bound to the house's own palette.
fn add_with_palette(
    builder: BuildingBuilder,
    building: Building,
    name: &str,
    place: Pose,
    palette: &std::collections::BTreeMap<String, String>,
) -> BuildingBuilder {
    let mut recipe = building.into_recipe();
    let slots: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = recipe
        .parts
        .iter()
        .map(|part| {
            let mut slots = std::collections::BTreeSet::new();
            for element in &part.elements {
                slots.insert(element.material_slot.clone());
                slots.extend(element.cut_material_slot.clone());
                if let Some(faces) = &element.face_slots {
                    slots.extend(faces.declared_slots().map(str::to_owned));
                }
                for cutter in element.geometry.cutters() {
                    slots.extend(cutter.cut_slot.clone());
                }
                if let Some(fracture) = &element.fracture {
                    slots.insert(fracture.slot.clone());
                }
            }
            (part.id.clone(), slots)
        })
        .collect();
    for instance in &mut recipe.instances {
        for (slot, key) in palette {
            if slots[&instance.part].contains(slot) && !instance.materials.contains_key(slot) {
                *instance = instance.clone().material(slot, key);
            }
        }
    }
    let building = recipe.build().expect("a built house rebuilds");
    add(builder, building, name, place, None)
}
