//! Applying placements to a building: merged things as instances in their room's storey
//! group, instanced things on one shared file a variant, unique things on files of their own,
//! digests that hold across runs and files listed once.

mod common;

use std::collections::BTreeSet;

use ashlar::layout::HouseSize;
use ashlar::{
    Element, Geometry, GridBack, Part, Pose, Side, ThingLook, ThingMeta, ValidationError, ZoneId,
};
use ashlar_things::{
    ApplyOptions, Disposition, Dressed, Dressing, Exposure, Family, Kit, ParamSpec, Placement,
    StateSpec, Thing, ThingClass, ThingRequest, Twin, apply, apply_with, by_hand, dress,
};

/// A cloth laid flat: a 3 x 3 grid thickened by 2 mm, and a box beside it.
struct Cloth(ThingClass);

impl Family for Cloth {
    fn id(&self) -> &'static str {
        "test:cloth"
    }
    fn kind(&self) -> &'static str {
        "cloth"
    }
    fn class(&self) -> &ThingClass {
        &self.0
    }
    fn params(&self) -> &[ParamSpec] {
        &[]
    }
    fn states(&self) -> &[StateSpec] {
        &[]
    }
    fn variants(&self) -> u32 {
        1
    }
    fn footprint(&self, _: &ThingRequest) -> [f64; 3] {
        [0.4, 0.05, 0.4]
    }
    fn make(&self, _: &ThingRequest) -> Result<Thing, ValidationError> {
        let points = (0..3)
            .flat_map(|r| {
                (0..3).map(move |c| [-0.2 + 0.2 * f64::from(c), 0.002, 0.2 * f64::from(r)])
            })
            .collect();
        Ok(Thing {
            part: Part::builder("test:cloth")
                .element(Element::new(
                    "cloth",
                    Geometry::grid(points, 3, GridBack::Thickness(0.002)),
                    "box",
                ))
                .element(Element::new(
                    "weight",
                    Geometry::cuboid([0.05; 3]).placed(Pose::at([0.1, 0.0, 0.3])),
                    "box",
                ))
                .build()?,
            meta: ThingMeta {
                bounds: [[-0.2, 0.0, 0.0], [0.2, 0.05, 0.4]],
                ..ThingMeta::default()
            },
        })
    }
}

fn kit() -> Kit {
    common::kit().with(Cloth(ThingClass::small()))
}

fn placements(house: &common::House) -> Vec<Placement> {
    let dressing = Dressing {
        density: 0.8,
        tidiness: 0.55,
        seed: 6,
    };
    let mut placements = dress(
        &house.rooms,
        &house.furnished,
        &common::rules(),
        &kit(),
        &dressing,
    )
    .expect("dresses");
    let room = &house.rooms[0];
    let at = |dx: f64| {
        Pose::at([
            room.ring[0][0] + 1.0 + dx,
            room.floor,
            room.ring[0][1] + 1.0,
        ])
    };
    placements.push(by_hand(
        "hand/chest",
        "test:chest",
        ThingRequest::seeded(4),
        at(0.0),
        Some(&room.id),
    ));
    placements.push(by_hand(
        "hand/cloth",
        "test:cloth",
        ThingRequest::seeded(0),
        at(1.5),
        Some(&room.id),
    ));
    placements.push(by_hand(
        "hand/cloth-2",
        "test:cloth",
        ThingRequest::seeded(0),
        at(2.5),
        Some(&room.id),
    ));
    placements
}

fn applied(
    house: &common::House,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
) -> Dressed {
    apply(
        house.building.clone(),
        &placements(house),
        &kit(),
        &house.rooms,
        "world/things",
        dispose,
    )
    .expect("applies")
}

#[test]
fn merged_things_become_instances_in_their_rooms_group_with_zoned_interior_elements() {
    let house = common::house(HouseSize::ALL[1], 7);
    let placements = placements(&house);
    let dressed = applied(&house, &|_, _| Disposition::Merged);
    assert_eq!((dressed.merged, dressed.loose), (placements.len(), 0));
    assert!(dressed.files.is_empty() && dressed.building.things().is_empty());
    let mut parts = BTreeSet::new();
    let (mut jointed, mut cloth) = (0, 0);
    for placement in &placements {
        let instance = dressed
            .building
            .instance(placement.id.as_str())
            .unwrap_or_else(|| panic!("{} is not placed", placement.id));
        assert_eq!(instance.pose, placement.pose);
        let room = placement.room.as_deref().expect("in a room");
        let group = house
            .rooms
            .iter()
            .find(|r| r.id == room)
            .and_then(|r| r.group.clone());
        assert!(group.is_some());
        assert_eq!(instance.group, group, "{}", placement.id);
        assert!(
            instance.part.starts_with(&format!("thing:{room}:")),
            "{}",
            instance.part
        );
        parts.insert(instance.part.clone());
        let part = dressed.building.part(&instance.part).expect("its part");
        for element in &part.elements {
            assert_eq!(element.zone, ZoneId::Room(room.to_owned()));
            assert_eq!(element.side, Side::Interior);
            let own = element.joint.is_some() || element.id == "cloth";
            assert_eq!(element.standalone, own, "{}: {}", part.id, element.id);
            jointed += usize::from(element.joint.is_some());
            cloth += usize::from(element.id == "cloth");
        }
    }
    assert!(jointed > 0 && cloth > 0);
    // One part a request and room: the two cloths of one request share theirs, and so do
    // two rule-placed things of one variant in one room.
    let part_of = |id: &str| dressed.building.instance(id).expect("placed").part.clone();
    assert_eq!(part_of("hand/cloth"), part_of("hand/cloth-2"));
    let requests: BTreeSet<(Option<String>, String)> = placements
        .iter()
        .map(|p| (p.room.clone(), p.request.key(&p.family)))
        .collect();
    assert_eq!(parts.len(), requests.len());
    assert!(
        requests.len() < placements.len() - 1,
        "no two rule-placed things share a variant"
    );
}

#[test]
fn instanced_placements_of_one_variant_name_one_file_and_differ_only_in_look() {
    let house = common::house(HouseSize::ALL[0], 1);
    let room = house.rooms[0].id.clone();
    let book = |id: &str, seed: u64| {
        by_hand(
            id,
            "test:book",
            ThingRequest::seeded(seed),
            Pose::at([1.0, 1.0, 1.0]),
            Some(&room),
        )
    };
    // Eight variants: seeds 3, 11 and 19 fold to one; 4 is another.
    let placed = vec![
        book("a", 3),
        book("b", 11),
        book("c", 19),
        book("d", 4),
        book("e", 12),
    ];
    let instanced = apply(
        house.building.clone(),
        &placed,
        &kit(),
        &house.rooms,
        "world/things/",
        &|p, _| {
            if p.id.as_str() == "e" {
                Disposition::Unique
            } else {
                Disposition::Instanced
            }
        },
    )
    .expect("applies");
    let things = instanced.building.things();
    assert_eq!((instanced.merged, instanced.loose, things.len()), (0, 5, 5));
    assert_eq!(things[0].asset, things[1].asset);
    assert_eq!(things[1].asset, things[2].asset);
    assert_ne!(things[0].asset, things[3].asset);
    assert!(
        things[0].asset.starts_with("world/things/test-book/"),
        "{}",
        things[0].asset
    );
    assert!(things[0].asset.ends_with(".ashlar"));
    // The same file, told apart by the look alone.
    let looks: BTreeSet<String> = things[..3]
        .iter()
        .map(|t| format!("{:?}", t.look))
        .collect();
    assert_eq!(looks.len(), 3, "{looks:?}");
    for (thing, seed) in things.iter().zip([3_u8, 11, 19, 4]) {
        assert_eq!(thing.look.seed, seed & 7);
        assert!(
            thing
                .look
                .tint
                .iter()
                .all(|t| [0.95, 1.05, 1.15].contains(t))
        );
        assert_eq!(
            (thing.kind.as_str(), thing.class.as_str()),
            ("book", "small")
        );
        assert_eq!(thing.reach, 20.0);
        assert_eq!(thing.room.as_deref(), Some(room.as_str()));
    }
    // A unique one names its own file, of its own request, with the plain look.
    assert_eq!(things[4].look, ThingLook::default());
    let paths: BTreeSet<&str> = things.iter().map(|t| t.asset.as_str()).collect();
    assert_eq!(
        paths.len(),
        3,
        "variant 3, variant 4, and the unique seed 12"
    );
    // Files are listed once each, with the class's ladder and shadows.
    assert_eq!(instanced.files.len(), 3);
    let listed: BTreeSet<&str> = instanced.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(listed, paths);
    for file in &instanced.files {
        assert_eq!(file.ladder.len(), 3);
        assert_eq!(file.shadows, [false, false, false]);
        assert_eq!(file.meta.family, "test:book");
        assert_eq!(file.building.recipe().instances.len(), 1);
        assert_eq!(
            file.building.recipe().materials.len(),
            1,
            "the book's one slot"
        );
    }
}

#[test]
fn an_instanced_thing_is_drawn_at_the_size_it_was_arranged_with() {
    // Every rule-placed thing loose and instanced: the file each names holds the variant
    // drawn, and its bounds are the footprint the arrangement packed. A stack of books that
    // packed one size and drew another floats over the book below or sinks into it.
    let all = |_: &Placement, _: &ThingMeta| Disposition::Instanced;
    let mut checked = 0;
    for (size, seed) in [(HouseSize::ALL[1], 7), (HouseSize::ALL[2], 21)] {
        let house = common::house(size, seed);
        let placed: Vec<Placement> = placements(&house)
            .into_iter()
            .filter(|p| p.source != ashlar_things::Source::Hand)
            .collect();
        let dressed = apply(
            house.building.clone(),
            &placed,
            &kit(),
            &house.rooms,
            "t",
            &all,
        )
        .expect("applies");
        for placement in &placed {
            let thing = dressed
                .building
                .things()
                .iter()
                .find(|t| t.id == placement.id.as_str())
                .expect("loose");
            let file = dressed
                .files
                .iter()
                .find(|f| f.path == thing.asset)
                .expect("listed");
            let [a, u, d] = kit()
                .get(&placement.family)
                .expect("family")
                .footprint(&placement.request);
            let packed = [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]];
            for (axis, (drawn, arranged)) in file
                .meta
                .bounds
                .iter()
                .flatten()
                .zip(packed.iter().flatten())
                .enumerate()
            {
                assert!(
                    (drawn - arranged).abs() < 1e-9,
                    "{}: drawn {:?}, arranged {packed:?} (axis {axis})",
                    placement.id,
                    file.meta.bounds
                );
            }
            checked += 1;
        }
    }
    assert!(checked > 10, "only {checked} placements");
}

#[test]
fn the_digest_is_stable_across_runs() {
    let house = common::house(HouseSize::ALL[0], 1);
    let room = house.rooms[0].id.clone();
    let placed = vec![by_hand(
        "a",
        "test:book",
        ThingRequest::seeded(3),
        Pose::at([1.0, 1.0, 1.0]),
        Some(&room),
    )];
    let run = || {
        apply(
            house.building.clone(),
            &placed,
            &kit(),
            &house.rooms,
            "",
            &|_, _| Disposition::Unique,
        )
        .expect("applies")
    };
    let first = run();
    // FNV-1a 64 of `test:book|seed=3|wear=0.000000|params|state`, held here.
    assert_eq!(
        first.building.things()[0].asset,
        "test-book/4f97d0f95a400500.ashlar"
    );
    assert_eq!(first.building, run().building);

    // A whole dressing applies the same twice.
    let dispose = |p: &Placement, meta: &ThingMeta| match meta.kind.as_str() {
        "book" if p.socket.as_deref().is_some_and(|s| s.starts_with("shelf-")) => {
            Disposition::Merged
        }
        "book" | "cup" | "jug" => Disposition::Instanced,
        _ => Disposition::Merged,
    };
    let house = common::house(HouseSize::ALL[2], 21);
    let (a, b) = (applied(&house, &dispose), applied(&house, &dispose));
    assert_eq!(a.building, b.building);
    let paths = |d: &Dressed| d.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
    assert_eq!(paths(&a), paths(&b));
    assert!(a.merged > 0 && a.loose > 0);
}

#[test]
fn a_slot_the_building_does_not_bind_is_refused_by_path() {
    let house = common::house(HouseSize::ALL[0], 1);
    let mut recipe = house.building.clone().into_recipe();
    recipe.materials.remove("box");
    // The furniture wears `furniture`, so the building still builds without `box`.
    let building = recipe.build().expect("builds");
    let placed = vec![by_hand(
        "a",
        "test:cup",
        ThingRequest::seeded(1),
        Pose::default(),
        None,
    )];
    let error = apply(
        building,
        &placed,
        &kit(),
        &house.rooms,
        "things",
        &|_, _| Disposition::Instanced,
    )
    .expect_err("no binding for the cup's slot");
    assert_eq!(error.path, "things[a].materials[box]");
}

/// Two books of one request by hand in a room, `in` and `out`.
fn two_books(house: &common::House) -> Vec<Placement> {
    let room = house.rooms[0].id.clone();
    ["in", "out"]
        .into_iter()
        .map(|id| {
            by_hand(
                id,
                "test:book",
                ThingRequest::seeded(3),
                Pose::at([1.0, 1.0, 1.0]),
                Some(&room),
            )
        })
        .collect()
}

fn applied_with(
    house: &common::House,
    placements: &[Placement],
    exposure: &dyn Fn(&Placement) -> Exposure,
    twins: &dyn Fn(&Placement, &ThingMeta) -> Vec<Twin>,
    dispose: &dyn Fn(&Placement, &ThingMeta) -> Disposition,
) -> Result<Dressed, ValidationError> {
    apply_with(
        house.building.clone(),
        placements,
        &kit(),
        &house.rooms,
        &ApplyOptions {
            dir: "",
            exposure,
            twins,
        },
        dispose,
    )
}

#[test]
fn an_indoor_and_an_open_placement_of_one_variant_name_two_files() {
    let house = common::house(HouseSize::ALL[0], 1);
    let placed = two_books(&house);
    let exposure = |p: &Placement| {
        if p.id.as_str() == "in" {
            Exposure::indoors(0.04)
        } else {
            Exposure::OPEN
        }
    };
    let dressed = applied_with(&house, &placed, &exposure, &|_, _| Vec::new(), &|_, _| {
        Disposition::Instanced
    })
    .expect("applies");
    let things = dressed.building.things();
    assert_ne!(things[0].asset, things[1].asset);
    assert_eq!(dressed.files.len(), 2);
    // The indoor file sees 4 % of the sky on every element; the open one is as made.
    let sky = |file: &ashlar::ThingFile| {
        file.building.recipe().parts[0]
            .elements
            .iter()
            .map(|e| e.occlusion.map(|o| o.sky))
            .collect::<Vec<_>>()
    };
    assert!(sky(&dressed.files[0]).iter().all(|s| *s == Some(0.04)));
    assert!(sky(&dressed.files[1]).iter().all(Option::is_none));
    // Each placement the same twice names the same file.
    let again = applied_with(&house, &placed, &exposure, &|_, _| Vec::new(), &|_, _| {
        Disposition::Instanced
    })
    .expect("applies");
    assert_eq!(again.building, dressed.building);
}

#[test]
fn an_open_placement_keeps_applys_digest() {
    let house = common::house(HouseSize::ALL[0], 1);
    let placed = vec![two_books(&house).remove(1)];
    let dressed = applied_with(
        &house,
        &placed,
        &|_| Exposure::OPEN,
        &|_, _| Vec::new(),
        &|_, _| Disposition::Unique,
    )
    .expect("applies");
    // The digest `the_digest_is_stable_across_runs` holds for the same request.
    assert_eq!(
        dressed.building.things()[0].asset,
        "test-book/4f97d0f95a400500.ashlar"
    );
    let plain = apply(
        house.building.clone(),
        &placed,
        &kit(),
        &house.rooms,
        "",
        &|_, _| Disposition::Unique,
    )
    .expect("applies");
    assert_eq!(plain.building, dressed.building);
    assert_eq!(plain.files[0].path, dressed.files[0].path);
}

#[test]
fn a_twin_is_written_beside_its_file_at_the_suffix_path() {
    let house = common::house(HouseSize::ALL[0], 1);
    let placed = two_books(&house);
    let twins = |_: &Placement, meta: &ThingMeta| {
        if meta.kind == "book" {
            vec![Twin {
                suffix: "open".into(),
                state: std::collections::BTreeMap::from([("state".into(), "open".into())]),
                exposure: None,
            }]
        } else {
            Vec::new()
        }
    };
    let dressed = applied_with(&house, &placed, &|_| Exposure::OPEN, &twins, &|_, _| {
        Disposition::Instanced
    })
    .expect("applies");
    // One file for the variant both books share, then its twin, each once.
    let paths: Vec<&str> = dressed.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    let own = dressed.building.things()[0].asset.clone();
    assert_eq!(paths[0], own);
    assert_eq!(paths[1], own.replace(".ashlar", "@open.ashlar"));
    assert_eq!(
        dressed.files[1].meta.state.get("state").map(String::as_str),
        Some("open")
    );
    assert!(!dressed.files[0].meta.state.contains_key("state"));
    // The twin's thing is the request in its state: an open book is wider than it is tall.
    let [lo, hi] = dressed.files[1].meta.bounds;
    assert!(hi[0] - lo[0] > hi[1] - lo[1]);
}

#[test]
fn a_merged_thing_on_a_loose_host_is_refused() {
    let house = common::house(HouseSize::ALL[0], 1);
    let room = house.rooms[0].id.clone();
    let host = by_hand(
        "hand/chest",
        "test:chest",
        ThingRequest::seeded(4),
        Pose::at([1.0, 0.0, 1.0]),
        Some(&room),
    );
    let on = Placement {
        host: Some("hand/chest".into()),
        socket: Some("inside".into()),
        ..by_hand(
            "hand/chest/inside/cup#0",
            "test:cup",
            ThingRequest::seeded(1),
            Pose::at([1.0, 0.02, 1.2]),
            Some(&room),
        )
    };
    let placed = vec![host, on];
    let loose_host = |p: &Placement, _: &ThingMeta| {
        if p.host.is_some() {
            Disposition::Merged
        } else {
            Disposition::Unique
        }
    };
    let error = applied_with(
        &house,
        &placed,
        &|_| Exposure::OPEN,
        &|_, _| Vec::new(),
        &loose_host,
    )
    .expect_err("the cup would hang in the air once the chest is taken");
    assert_eq!(error.path, "things[hand/chest/inside/cup#0].host");
    // Merged on a merged host, or loose on a loose one, is fine.
    applied_with(
        &house,
        &placed,
        &|_| Exposure::OPEN,
        &|_, _| Vec::new(),
        &|_, _| Disposition::Merged,
    )
    .expect("both merged");
    applied_with(
        &house,
        &placed,
        &|_| Exposure::OPEN,
        &|_, _| Vec::new(),
        &|_, _| Disposition::Instanced,
    )
    .expect("both loose");
}

#[test]
fn an_exposure_class_is_cooked_into_the_files_ladder() {
    let house = common::house(HouseSize::ALL[0], 1);
    let placed = vec![two_books(&house).remove(1)];
    let outdoors = Exposure {
        sky: 1.0,
        class: Some(ThingClass::outdoor()),
    };
    let dressed = applied_with(
        &house,
        &placed,
        &|_| outdoors.clone(),
        &|_, _| Vec::new(),
        &|_, _| Disposition::Instanced,
    )
    .expect("applies");
    let file = &dressed.files[0];
    let (ladder, shadows) = ThingClass::outdoor().ladder();
    assert_eq!(file.ladder, ladder);
    assert_eq!(file.shadows, shadows);
    assert_eq!(file.shadows, [true, false, false]);
    assert_eq!(file.meta.class, "outdoor");
    let thing = &dressed.building.things()[0];
    assert_eq!((thing.class.as_str(), thing.reach), ("outdoor", 50.0));
    // A class is part of the digest even under the open sky.
    assert_ne!(thing.asset, "test-book/4f97d0f95a400500.ashlar");
}
