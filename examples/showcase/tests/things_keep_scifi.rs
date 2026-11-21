//! The fire, keep and sci-fi families, held to what each says it is beyond the generic
//! checks every family meets: a lantern lights by its panes alone, a chain hangs on its
//! catenary, the generator's rotor spins on a rotor, a wall panel's conduits bend at their
//! radius, a candle's wick tops out where the fixtures put its flame, the railing rakes and
//! steps by its grade and hangs its gate, and the hab pod keeps its furniture where it stood
//! within its triangles.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "fixtures built in the test"
)]

use ashlar::{JointKind, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::things::{self, armoury, gallery, hearth, scifi_devices};
use ashlar_showcase::{Scene, building, scifi};
use ashlar_things::{Family, ThingRequest, Value};
use glam::DVec3;

fn family(id: &str) -> std::sync::Arc<dyn Family> {
    things::families()
        .into_iter()
        .find(|family| family.id() == id)
        .unwrap_or_else(|| panic!("no family {id}"))
}

/// Every vertex an element of a thing draws at level 0, by element id.
fn vertices(family: &dyn Family, request: &ThingRequest, element: &str) -> Vec<DVec3> {
    let thing = family.make(request).unwrap();
    let alone = gallery::building("test:thing", vec![(thing.part, Pose::default())]).unwrap();
    // The thing stands at the identity, so its part's meshes are in its own frame.
    let meshed = mesh_building(&alone, &ManifoldMesher::default()).unwrap();
    meshed
        .parts
        .values()
        .flatten()
        .filter(|meshed| meshed.id == element)
        .flat_map(|meshed| meshed.mesh.positions.clone())
        .collect()
}

#[test]
fn a_lanterns_lit_and_unlit_states_differ_only_in_the_panes_slot() {
    let lantern = family("village:lantern");
    for form in ["square", "round"] {
        for detail in ["full", "merged"] {
            for seed in 0..3 {
                let at = |lit: &str| {
                    ThingRequest::seeded(seed)
                        .with_param("form", Value::Choice(form.into()))
                        .with_param("detail", Value::Choice(detail.into()))
                        .with_state("lit", lit)
                };
                let (unlit, lit) = (
                    lantern.make(&at("0")).unwrap(),
                    lantern.make(&at("1")).unwrap(),
                );
                let what = format!("{form} {detail} {seed}");
                assert_eq!(unlit.part.elements.len(), lit.part.elements.len(), "{what}");
                let mut panes = 0;
                for (a, b) in unlit.part.elements.iter().zip(&lit.part.elements) {
                    assert_eq!(a.id, b.id, "{what}");
                    assert_eq!(
                        ron::to_string(&a.geometry).unwrap(),
                        ron::to_string(&b.geometry).unwrap(),
                        "{what}: {} moves when lit",
                        a.id
                    );
                    if a.material_slot == b.material_slot {
                        continue;
                    }
                    assert_eq!(
                        (a.material_slot.as_str(), b.material_slot.as_str()),
                        ("horn", "lamp"),
                        "{what}: {}",
                        a.id
                    );
                    panes += 1;
                }
                assert!(panes >= 1, "{what}: nothing lights");
                assert_eq!(unlit.part.joints, lit.part.joints, "{what}");
                assert_eq!(unlit.part.sockets, lit.part.sockets, "{what}");
            }
        }
    }
}

/// How far `p` is from the polyline through `points`.
fn off_polyline(p: DVec3, points: &[[f64; 3]]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let (a, b) = (DVec3::from_array(pair[0]), DVec3::from_array(pair[1]));
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn a_chains_links_follow_its_catenary() {
    let chain = family("keep:chain");
    for (span, sag) in [(0.6, 0.1), (0.8, 0.18), (1.0, 0.25)] {
        let request = ThingRequest::seeded(1)
            .with_param("span", Value::Float(span))
            .with_param("sag", Value::Float(sag));
        let path = armoury::chain_path(span, sag).evaluate("test").unwrap();
        let links = vertices(chain.as_ref(), &request, "links");
        assert!(links.len() > 100, "{span} {sag}: {} vertices", links.len());
        // A link's wire lies within half its width and its wire's radius of the centre line.
        let reach = 0.016 + 0.006 + 0.004;
        let worst = links
            .iter()
            .map(|p| off_polyline(*p, &path))
            .fold(0.0, f64::max);
        assert!(
            worst <= reach,
            "{span} {sag}: a link {worst:.4} m off the catenary"
        );
        // And the links run the whole span, sagging as far as it does.
        let (first, last) = (
            DVec3::from_array(path[0]),
            DVec3::from_array(path[path.len() - 1]),
        );
        for end in [first, last] {
            let near = links
                .iter()
                .map(|p| p.distance(end))
                .fold(f64::INFINITY, f64::min);
            assert!(
                near < 0.04,
                "{span} {sag}: the links stop {near:.3} m short of an end"
            );
        }
        let lowest = links.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!(
            (first.y - sag - lowest).abs() < 0.03,
            "{span} {sag}: lowest at {lowest:.3}"
        );
    }
}

#[test]
fn the_generators_rotor_is_on_a_rotor_joint() {
    let generator = family("scifi:generator");
    for detail in ["full", "merged"] {
        let request = ThingRequest::seeded(0).with_param("detail", Value::Choice(detail.into()));
        let thing = generator.make(&request).unwrap();
        let [_, _, d] = generator.footprint(&request);
        let joint = thing
            .part
            .joints
            .iter()
            .find(|joint| joint.id == scifi_devices::ROTOR)
            .expect("a rotor joint");
        assert!(
            matches!(joint.kind, JointKind::Rotor { axis: ashlar::Axis::Y, speed } if speed > 0.0),
            "{:?}",
            joint.kind
        );
        assert!(
            joint
                .frame
                .translation
                .abs_diff_eq(DVec3::new(0.0, 0.0, d * 0.5), 1e-9),
            "the rotor turns about the housing's axis: {:?}",
            joint.frame.translation
        );
        let on: Vec<&str> = thing
            .part
            .elements
            .iter()
            .filter(|element| element.joint.as_deref() == Some(scifi_devices::ROTOR))
            .map(|element| element.id.as_str())
            .collect();
        assert_eq!(on, ["rotor"], "{detail}");
    }
}

/// The radius of the circle through three points, infinite when they are in line.
fn circumradius(a: DVec3, b: DVec3, c: DVec3) -> f64 {
    let (ab, bc, ca) = (a.distance(b), b.distance(c), c.distance(a));
    let area2 = (b - a).cross(c - a).length();
    if area2 < 1e-12 {
        f64::INFINITY
    } else {
        ab * bc * ca / (2.0 * area2)
    }
}

#[test]
fn a_wall_panels_conduits_bend_at_their_radius() {
    for seed in 0..8 {
        let request = ThingRequest::seeded(seed).with_param("width", Value::Float(1.4));
        let spines = scifi_devices::panel_conduits(&request).unwrap();
        assert!(spines.len() >= 3, "seed {seed}: {} conduits", spines.len());
        let mut bends = 0;
        for spine in &spines {
            let points: Vec<DVec3> = spine
                .evaluate("test")
                .unwrap()
                .into_iter()
                .map(DVec3::from_array)
                .collect();
            // Three points a short equal chord apart lie on an arc: a bend.
            for triple in points.windows(3) {
                let (a, b, c) = (triple[0], triple[1], triple[2]);
                let (ab, bc) = (a.distance(b), b.distance(c));
                if ab > 0.03 || (ab - bc).abs() > 1e-9 {
                    continue;
                }
                let radius = circumradius(a, b, c);
                assert!(
                    (radius - scifi_devices::CONDUIT_BEND).abs() < 1e-6,
                    "seed {seed}: a bend of radius {radius:.5}"
                );
                bends += 1;
            }
        }
        assert!(bends >= 4, "seed {seed}: only {bends} bend points");
    }
}

#[test]
fn the_candlesticks_wick_tops_out_under_the_candle_flame() {
    // The template's `fixtures::CANDLE_FLAME` stands 15 mm over the wick.
    let flame = [0.0, 0.283, 0.06];
    let wick = hearth::WICK_TOP;
    assert!(((flame[1] - wick[1]) - 0.015).abs() < 1e-12 && (flame[2] - wick[2]).abs() < 1e-12);
    let candlestick = family("village:candlestick");
    for seed in 0..6 {
        let points = vertices(candlestick.as_ref(), &ThingRequest::seeded(seed), "wick");
        let top = points.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(
            (top - wick[1]).abs() < 5e-4,
            "seed {seed}: the wick tops out at {top:.4}"
        );
        for p in &points {
            assert!(
                p.x.abs() < 0.002 && (p.z - wick[2]).abs() < 0.002,
                "seed {seed}: {p:?}"
            );
        }
    }
}

/// The pod's furniture as the kit placed it before the families, in the pod's axis frame:
/// the instance, its place, and the part it now is.
const POD_KEPT: [(&str, [f64; 3], &str); 3] = [
    ("hab-pod-f0", [-1.35, -1.0, 1.05], "scifi:bunk"),
    ("hab-pod-f2", [1.6, -1.0, -1.1], "scifi:console"),
    ("hab-pod-f3", [-1.65, -1.0, -1.1], "scifi:pod-lockers"),
];

#[test]
fn the_pod_keeps_its_bunk_console_and_lockers_where_they_stood() {
    let pod = scifi::piece("hab-pod").unwrap();
    let recipe = pod.recipe();
    // The pod's axis stands 2.5 m over the ground it is placed on.
    let axis = DVec3::new(0.0, 2.5, 0.0);
    for (id, at, part) in POD_KEPT {
        let instance = recipe
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .unwrap_or_else(|| panic!("no {id}"));
        assert_eq!(instance.part, part, "{id}");
        assert!(
            instance
                .pose
                .translation
                .abs_diff_eq(axis + DVec3::from_array(at), 1e-9),
            "{id} moved to {:?}",
            instance.pose.translation
        );
    }
    // They are the families' things: the console carries its two screens and its conduit,
    // the lockers their hinged doors with one standing open, the bunk its quilted foam.
    let part = |id: &str| recipe.parts.iter().find(|part| part.id == id).unwrap();
    let console = part("scifi:console");
    for element in ["screen-0-screen", "screen-1-screen", "conduit"] {
        assert!(
            console.elements.iter().any(|e| e.id == element),
            "the console has no {element}"
        );
    }
    let lockers = part("scifi:pod-lockers");
    assert_eq!(lockers.joints.len(), 3);
    assert_eq!(
        lockers
            .joints
            .iter()
            .filter(|joint| joint.initial > 1.0)
            .count(),
        1
    );
    assert!(
        part("scifi:bunk")
            .elements
            .iter()
            .any(|e| e.material_slot == "foam")
    );
    for kept in [
        "scifi:service-panel",
        "scifi:wall-terminal",
        "scifi:floor-light",
        "scifi:pod-slate",
    ] {
        assert!(
            recipe
                .instances
                .iter()
                .any(|instance| instance.part == kept),
            "no {kept} in the pod"
        );
    }
}

#[test]
fn the_pod_is_within_sixty_thousand_triangles() {
    let pod = scifi::piece("hab-pod").unwrap();
    let meshed = mesh_building(&pod, &ManifoldMesher::default()).unwrap();
    let unique: usize = meshed
        .parts
        .values()
        .flatten()
        .map(|element| element.mesh.triangle_count())
        .sum();
    println!("the hab pod: {unique} unique level-0 triangles");
    assert!(unique <= 60_000, "{unique}");
    // And the colony of pods stays inside the kit scenes' ceiling.
    let colony = building(Scene::ScifiColony).unwrap();
    let meshed = mesh_building(&colony, &ManifoldMesher::default()).unwrap();
    let unique: usize = meshed
        .parts
        .values()
        .flatten()
        .map(|e| e.mesh.triangle_count())
        .sum();
    assert!(unique < 400_000, "the colony: {unique}");
}

/// A deck edge 9 m long with a corner, rising 1:40 along its first leg and 1:5 along its
/// second, with a gate 1.2 m wide in the first.
fn deck_edge() -> (ashlar_things::RunSpec, ashlar_things::Run) {
    use ashlar_things::{GateKind, Opening, RunSpec, lay_run};
    let spec = RunSpec {
        id: "deck".into(),
        path: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 3.0]],
        closed: false,
        bay: [1.2, 2.0],
        openings: vec![Opening {
            id: "0".into(),
            at: 3.0,
            width: 1.2,
            gate: Some(GateKind::Single {
                hinge_at_start: true,
            }),
        }],
        seed: 7,
    };
    let ground = |x: f64, z: f64| x * 0.025 + z * 0.2;
    let run = lay_run(&spec, &ground).unwrap();
    (spec, run)
}

#[test]
fn the_railing_rakes_a_gentle_deck_steps_a_steep_one_and_hangs_its_gate() {
    use ashlar_things::build_run;
    let railing = things::styles()
        .into_iter()
        .find(|style| style.id() == "scifi:railing")
        .expect("the railing is registered");
    let (spec, run) = deck_edge();
    let part = build_run(&spec, &run, railing.as_ref()).unwrap();
    assert_eq!(
        part.joints
            .iter()
            .map(|joint| joint.id.as_str())
            .collect::<Vec<_>>(),
        ["gate-0"]
    );
    assert!(
        part.elements
            .iter()
            .filter(|e| e.id.starts_with("gate-0-leaf"))
            .any(|e| e.joint.as_deref() == Some("gate-0")),
        "the leaf swings on the gate's hinge"
    );
    // Every bay's top rail: raked along the gentle leg, level along the steep one.
    for bay in &run.bays {
        let rails = part
            .elements
            .iter()
            .find(|e| e.id == format!("bay-{}-rails", bay.index))
            .expect("a bay's rails");
        let [lo, hi] = rails.geometry.bounds().unwrap();
        let rise = hi.y - lo.y;
        if bay.grade.abs() <= railing.max_grade() {
            let expected = (bay.to.y - bay.from.y).abs();
            assert!(
                rise > expected + 0.4,
                "bay {}: its rails do not rake",
                bay.index
            );
        } else {
            assert!(
                rise < 0.6,
                "bay {} at grade {:.2}: its rails rise {rise:.3}, so they rake past the style's grade",
                bay.index,
                bay.grade
            );
        }
    }
    assert!(
        run.bays
            .iter()
            .any(|bay| bay.grade.abs() > railing.max_grade()),
        "a steep leg"
    );
    // It meshes closed, as one part in a building.
    let built = ashlar::Building::builder("test:railing")
        .instance(ashlar::Instance::new("railing", &part.id))
        .part(part)
        .material("steel", "showcase:case-metal")
        .material("anodised", "showcase:case-metal")
        .material("status_green", "showcase:status-green")
        .build()
        .unwrap();
    let meshed = mesh_building(&built, &ManifoldMesher::default()).unwrap();
    assert!(meshed.pieces().count() > 10);
}
