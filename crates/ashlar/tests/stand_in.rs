//! Stand-ins: an element or an instance drawn only from a level outward, in
//! place of what it replaces, with the validation that keeps the two from
//! ever being drawn together or both missing.
#![allow(clippy::unwrap_used, reason = "fixtures built by hand")]

use ashlar::{
    Building, BuildingRecipe, Collision, Element, Geometry, Instance, LodPolicy, Part, Pose,
    StandIn, ValidationError,
};

/// The ids of the elements `part` draws at each level of the default ladder.
fn drawn(part: &Part) -> Vec<Vec<String>> {
    LodPolicy::ladder()
        .iter()
        .map(|policy| {
            part.simplified(policy)
                .map(|part| part.elements.into_iter().map(|e| e.id).collect())
                .unwrap_or_default()
        })
        .collect()
}

fn slab(id: &str) -> Element {
    Element::new(id, Geometry::cuboid([4.0, 3.0, 0.4]), "wall")
}

fn refused(part: Result<Part, ValidationError>) -> ValidationError {
    part.expect_err("the part should be refused")
}

#[test]
fn an_element_stand_in_takes_over_exactly_where_what_it_replaces_ends() {
    let part = Part::builder("test:bay")
        .element(slab("wall").far())
        .element(slab("door").lod_size(1.0))
        .element(
            slab("block")
                .stand_in(StandIn::from_size(1.0).replacing(["wall", "door"]))
                .far(),
        )
        .build()
        .unwrap();
    assert_eq!(
        drawn(&part),
        [vec!["wall", "door"], vec!["wall", "door"], vec!["block"]]
    );
    // At exactly its first size the stand-in is not drawn yet, and past it,
    // however little, it is.
    let at = |min_feature: f64| {
        part.simplified(&LodPolicy {
            min_feature,
            ..LodPolicy::default()
        })
        .unwrap()
        .elements
        .into_iter()
        .map(|e| e.id)
        .collect::<Vec<_>>()
    };
    assert_eq!(at(1.0), ["wall", "door"]);
    assert_eq!(at(1.0 + 1e-9), ["block"]);
    // A level is plain: the stand-in it draws carries no stand-in of its own.
    let level = part.simplified(&LodPolicy::ladder()[2]).unwrap();
    assert!(level.elements.iter().all(|e| e.stand_in.is_none()));
}

#[test]
fn a_stand_in_that_replaces_nothing_only_starts_later() {
    let part = Part::builder("test:door")
        .element(slab("wall").far())
        .element(
            Element::new("shut", Geometry::cuboid([1.0, 2.1, 0.05]), "door")
                .stand_in(StandIn::from_size(0.0))
                .lod_size(1.0),
        )
        .build()
        .unwrap();
    assert_eq!(
        drawn(&part),
        [vec!["wall"], vec!["wall", "shut"], vec!["wall"]]
    );
    assert_eq!(
        part.simplified(&LodPolicy::default())
            .unwrap()
            .elements
            .len(),
        1,
        "level zero never draws a stand-in"
    );
}

#[test]
fn a_chain_of_stand_ins_draws_one_link_at_each_level() {
    let part = Part::builder("test:chain")
        .element(slab("detail"))
        .element(
            slab("near")
                .stand_in(StandIn::from_size(0.0).replacing(["detail"]))
                .far(),
        )
        .element(
            slab("far")
                .stand_in(StandIn::from_size(1.0).replacing(["near"]))
                .far(),
        )
        .build()
        .unwrap();
    assert_eq!(drawn(&part), [vec!["detail"], vec!["near"], vec!["far"]]);
}

#[test]
fn element_stand_ins_are_validated_by_path() {
    let reason = |error: ValidationError| format!("{}: {}", error.path, error.reason);
    let one = |stand_in: Element| {
        Part::builder("test:p")
            .element(slab("wall"))
            .element(stand_in)
            .build()
    };
    for from in [f64::NAN, -0.5, f64::INFINITY] {
        let error = refused(one(slab("s").stand_in(StandIn::from_size(from))));
        assert!(
            error.path.ends_with("elements[s].stand_in.from"),
            "{}",
            reason(error)
        );
    }
    let error = refused(one(slab("s")
        .stand_in(StandIn::from_size(1.0).replacing(["gone"]))
        .far()));
    assert!(error.reason.contains("\"gone\""), "{}", reason(error));
    let error = refused(one(slab("s")
        .stand_in(StandIn::from_size(1.0).replacing(["s"]))
        .far()));
    assert!(error.reason.contains("itself"), "{}", reason(error));
    let error = refused(one(
        slab("s").stand_in(StandIn::from_size(1.0).replacing(["wall"]))
    ));
    assert!(
        error.reason.contains("far"),
        "a stand-in that replaces must last: {}",
        reason(error)
    );
    let error = refused(one(slab("s")
        .stand_in(StandIn::from_size(1.0))
        .collision(Collision::Bounds)));
    assert!(error.reason.contains("collision"), "{}", reason(error));
    let error = refused(one(Element::new(
        "s",
        Geometry::cuboid([4.0, 3.0, 0.4])
            .subtract(Geometry::cuboid([1.0, 2.0, 1.0]).portal("door")),
        "wall",
    )
    .stand_in(StandIn::from_size(1.0))));
    assert!(error.reason.contains("portal"), "{}", reason(error));
    let error = refused(one(slab("s")
        .stand_in(StandIn::from_size(1.0).replacing(["wall"]))
        .lod_size(2.0)));
    assert!(
        error.reason.contains("level-of-detail size"),
        "{}",
        reason(error)
    );
    let error = refused(one(slab("s")
        .stand_in(StandIn::from_size(1.0))
        .lod_size(1.0)));
    assert!(
        error.reason.contains("no level"),
        "an empty range: {}",
        reason(error)
    );

    let twice = Part::builder("test:p")
        .element(slab("wall"))
        .element(
            slab("a")
                .stand_in(StandIn::from_size(1.0).replacing(["wall"]))
                .far(),
        )
        .element(
            slab("b")
                .stand_in(StandIn::from_size(2.0).replacing(["wall"]))
                .far(),
        )
        .build();
    let error = refused(twice);
    assert!(error.reason.contains("twice"), "{}", reason(error));

    let backwards = Part::builder("test:p")
        .element(slab("wall"))
        .element(
            slab("a")
                .stand_in(StandIn::from_size(2.0).replacing(["wall"]))
                .far(),
        )
        .element(
            slab("b")
                .stand_in(StandIn::from_size(1.0).replacing(["a"]))
                .far(),
        )
        .build();
    let error = refused(backwards);
    assert!(
        error.path.ends_with("elements[b].stand_in.from"),
        "a stand-in replacing a coarser one: {}",
        reason(error)
    );
}

/// Three storeys and a shell that stands in for them from `from`.
fn tower(from: f64) -> ashlar::BuildingBuilder {
    let storey = Part::builder("test:storey")
        .element(
            Element::new("walls", Geometry::cuboid([8.0, 3.0, 8.0]), "wall")
                .collision(Collision::Bounds),
        )
        .build()
        .unwrap();
    let shell = Part::builder("test:shell")
        .element(Element::new("shell", Geometry::cuboid([8.0, 9.0, 8.0]), "wall").far())
        .build()
        .unwrap();
    let mut builder = Building::builder("test:tower")
        .part(storey)
        .part(shell)
        .material("wall", "test:plaster");
    for floor in 0..3 {
        builder = builder.instance(
            Instance::new(format!("floor-{floor}"), "test:storey").placed(Pose::at([
                0.0,
                3.0 * f64::from(floor),
                0.0,
            ])),
        );
    }
    builder.instance(
        Instance::new("shell", "test:shell")
            .placed(Pose::at([0.0, 0.0, 0.0]))
            .stand_in(StandIn::from_size(from).replacing(["floor-0", "floor-1", "floor-2"])),
    )
}

fn placed(building: &Building, policy: &LodPolicy) -> Vec<String> {
    building
        .simplified(policy)
        .unwrap()
        .map(|level| {
            level
                .recipe()
                .instances
                .iter()
                .map(|i| i.id.clone())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn an_instance_stand_in_replaces_whole_placements_from_its_level() {
    let building = tower(1.0).build().unwrap();
    let ladder = LodPolicy::ladder();
    let floors = ["floor-0", "floor-1", "floor-2"];
    assert_eq!(placed(&building, &LodPolicy::default()), floors);
    assert_eq!(placed(&building, &ladder[1]), floors);
    assert_eq!(placed(&building, &ladder[2]), ["shell"]);
    let far = building.simplified(&ladder[2]).unwrap().unwrap();
    assert!(far.recipe().instances.iter().all(|i| i.stand_in.is_none()));
    assert!(
        far.part("test:storey").is_none(),
        "nothing places the storey there"
    );
}

#[test]
fn instance_stand_ins_are_validated_by_path() {
    let reason = |error: ValidationError| format!("{}: {}", error.path, error.reason);
    // A placement of the storey that no stand-in replaces would be drawn by
    // the level that replaces the others, so the recipe is refused.
    let error = tower(1.0)
        .instance(Instance::new("annex", "test:storey").placed(Pose::at([20.0, 0.0, 0.0])))
        .build()
        .unwrap_err();
    assert!(
        error.path.ends_with("instances[annex].part"),
        "{}",
        reason(error)
    );

    let error = tower(f64::NAN).build().unwrap_err();
    assert!(
        error.path.ends_with("instances[shell].stand_in.from"),
        "{}",
        reason(error)
    );

    // The same part placed once as a stand-in and once as a plain placement.
    let error = tower(1.0)
        .instance(Instance::new("spare", "test:shell"))
        .build()
        .unwrap_err();
    assert!(
        error.path.ends_with("instances[spare].part"),
        "{}",
        reason(error)
    );

    let mut recipe = tower(1.0).build().unwrap().into_recipe();
    recipe
        .instances
        .iter_mut()
        .find(|i| i.id == "shell")
        .unwrap()
        .stand_in
        .as_mut()
        .unwrap()
        .replaces
        .push("floor-9".into());
    let error = recipe.build().unwrap_err();
    assert!(error.reason.contains("\"floor-9\""), "{}", reason(error));

    let mut recipe = tower(1.0).build().unwrap().into_recipe();
    for part in &mut recipe.parts {
        if part.id == "test:shell" {
            part.elements[0].far = false;
        }
    }
    let error = recipe.build().unwrap_err();
    assert!(error.reason.contains("far"), "{}", reason(error));

    let mut recipe = tower(1.0).build().unwrap().into_recipe();
    for part in &mut recipe.parts {
        if part.id == "test:shell" {
            part.elements[0].collision = Collision::Bounds;
        }
    }
    let error = recipe.build().unwrap_err();
    assert!(error.reason.contains("collision"), "{}", reason(error));
}

#[test]
fn stand_ins_round_trip_and_an_old_recipe_writes_none() {
    let building = tower(1.0).build().unwrap();
    let text = ron::to_string(building.recipe()).unwrap();
    assert!(text.contains("stand_in"), "{text}");
    let back: BuildingRecipe = ron::from_str(&text).unwrap();
    assert_eq!(back.build().unwrap(), building);

    let element = slab("s").stand_in(StandIn::from_size(0.5).replacing(["a", "b"]));
    let text = ron::to_string(&element).unwrap();
    let back: Element = ron::from_str(&text).unwrap();
    assert_eq!(back, element);

    let plain = ron::to_string(&slab("plain")).unwrap();
    assert!(
        !plain.contains("stand_in"),
        "an element drawn from level zero writes nothing"
    );
    let plain = ron::to_string(&Instance::new("i", "p")).unwrap();
    assert!(!plain.contains("stand_in"), "{plain}");
}

/// Three recipes that would leave a level with nothing where a stand-in
/// promised something, each refused at the stand-in's path.
#[test]
fn a_stand_in_that_would_leave_a_level_empty_is_refused() {
    let reason = |error: &ValidationError| format!("{}: {}", error.path, error.reason);
    // An interior stand-in: a level that drops the interior drops it too.
    let interior = Part::builder("test:p")
        .element(slab("wall").far())
        .element(
            slab("block")
                .interior()
                .stand_in(StandIn::from_size(1.0).replacing(["wall"]))
                .far(),
        )
        .build();
    let error = refused(interior);
    assert!(
        error.path.ends_with("elements[block].stand_in"),
        "{}",
        reason(&error)
    );

    // A chain whose inner link is not far: between the two starts the inner
    // link is thin and dropped, and the outer one is not drawn yet.
    let chain = Part::builder("test:p")
        .element(slab("detail").far())
        .element(
            Element::new("near", Geometry::cuboid([1.0, 1.0, 1.0]), "wall")
                .stand_in(StandIn::from_size(0.2).replacing(["detail"])),
        )
        .element(
            slab("far")
                .stand_in(StandIn::from_size(2.0).replacing(["near"]))
                .far(),
        )
        .build();
    let error = refused(chain);
    assert!(
        error.path.ends_with("elements[near].stand_in"),
        "{}",
        reason(&error)
    );

    // An instance stand-in whose part's only far element is interior, or
    // starts later than the instance does.
    let later = Part::builder("test:shell")
        .element(Element::new(
            "small",
            Geometry::cuboid([1.0, 1.0, 1.0]),
            "wall",
        ))
        .element(
            Element::new("big", Geometry::cuboid([8.0, 9.0, 8.0]), "wall")
                .stand_in(StandIn::from_size(5.0))
                .far(),
        )
        .build()
        .unwrap();
    let inside = Part::builder("test:shell")
        .element(
            Element::new("big", Geometry::cuboid([8.0, 9.0, 8.0]), "wall")
                .interior()
                .far(),
        )
        .build()
        .unwrap();
    for shell in [later, inside] {
        let mut recipe = tower(1.0).build().unwrap().into_recipe();
        for part in &mut recipe.parts {
            if part.id == "test:shell" {
                *part = shell.clone();
            }
        }
        let error = recipe.build().unwrap_err();
        assert!(
            error.path.ends_with("instances[shell].stand_in"),
            "{}",
            reason(&error)
        );
    }
}

/// A part element that starts no later than its instance stand-in is what the
/// instance draws from its first level, so the recipe stands.
#[test]
fn an_instance_stand_in_may_draw_an_element_stand_in_that_starts_with_it() {
    let mut recipe = tower(1.0).build().unwrap().into_recipe();
    for part in &mut recipe.parts {
        if part.id == "test:shell" {
            part.elements[0].stand_in = Some(StandIn::from_size(1.0));
        }
    }
    let building = recipe.build().unwrap();
    assert_eq!(placed(&building, &LodPolicy::ladder()[2]), ["shell"]);
}

/// A stand-in that casts for what it replaces: an instance's, which replaces
/// something, round-trips; an element's, or one that replaces nothing, is
/// refused.
#[test]
fn only_an_instance_stand_in_that_replaces_something_casts_for_it() {
    let mut recipe = tower(1.0).build().unwrap().into_recipe();
    let shell = recipe
        .instances
        .iter_mut()
        .find(|i| i.id == "shell")
        .unwrap();
    shell.stand_in = shell.stand_in.take().map(StandIn::casting_shadow);
    let building = recipe.clone().build().unwrap();
    let text = ron::to_string(building.recipe()).unwrap();
    assert!(text.contains("shadow:true"), "{text}");
    let back: BuildingRecipe = ron::from_str(&text).unwrap();
    assert_eq!(back.build().unwrap(), building);
    assert!(
        !ron::to_string(&StandIn::from_size(1.0))
            .unwrap()
            .contains("shadow"),
        "a stand-in that casts for nothing writes nothing"
    );

    let shell = recipe
        .instances
        .iter_mut()
        .find(|i| i.id == "shell")
        .unwrap();
    shell.stand_in.as_mut().unwrap().replaces.clear();
    let error = recipe.build().unwrap_err();
    assert!(
        error.path.ends_with("instances[shell].stand_in.shadow"),
        "{}: {}",
        error.path,
        error.reason
    );

    let error = Part::builder("test:p")
        .element(slab("wall").far())
        .element(
            slab("s")
                .stand_in(StandIn::from_size(1.0).replacing(["wall"]).casting_shadow())
                .far(),
        )
        .build()
        .unwrap_err();
    assert!(
        error.path.ends_with("elements[s].stand_in.shadow"),
        "{}: {}",
        error.path,
        error.reason
    );
}
