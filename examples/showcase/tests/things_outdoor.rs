//! The yard, the street and the fences: what the generic family tests cannot see. Fences rake
//! with their ground up to their style's grade and step past it, gates swing clear of their
//! posts, a picket bay keeps its pitch and a drystone bay its ground; the well's crank turns a
//! whole turn about its drum, a tipped handcart rests on its wheels and grips, a woodpile
//! shows its end grain, washing hangs from its line and every hand tool from its hook.

#![allow(
    clippy::many_single_char_names,
    reason = "a face is read in x, y, its cells in i, j, its footprint in w, h, d, as the drawings name them"
)]

use std::f64::consts::TAU;

use ashlar::{Building, GeometryMesher, LodPolicy, MeshedBuilding, Part, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_showcase::things::{self, gallery};
use ashlar_things::{
    Family, GateKind, Opening, RunSpec, RunStyle, ThingRequest, Value, build_run, lay_run,
};
use glam::DVec3;

/// A building of one part at the origin, bound to the showcase's materials.
fn alone(part: Part) -> Building {
    gallery::building("test:outdoor", vec![(part, Pose::default())]).expect("the building builds")
}

/// What `building` draws at `level`, meshed.
fn drawn(building: &Building, level: &LodPolicy) -> MeshedBuilding {
    let simplified = building
        .simplified(level)
        .expect("the level simplifies")
        .expect("something is drawn");
    mesh_building(&simplified, &ManifoldMesher::default()).expect("the level meshes")
}

/// The vertices of every element whose id `keep` takes, in part space.
fn vertices(meshed: &MeshedBuilding, keep: impl Fn(&str) -> bool) -> Vec<DVec3> {
    meshed
        .parts
        .values()
        .flatten()
        .filter(|element| keep(&element.id))
        .flat_map(|element| element.mesh.positions.iter().copied())
        .collect()
}

/// The triangles `building` draws at `level`.
fn triangles(building: &Building, level: &LodPolicy) -> usize {
    match building.simplified(level).expect("the level simplifies") {
        Some(simplified) => mesh_building(&simplified, &ManifoldMesher::default())
            .expect("the level meshes")
            .pieces()
            .map(|piece| piece.mesh.triangle_count())
            .sum(),
        None => 0,
    }
}

/// A family by id.
fn family(id: &str) -> std::sync::Arc<dyn Family> {
    things::families()
        .into_iter()
        .find(|family| family.id() == id)
        .unwrap_or_else(|| panic!("{id} is registered"))
}

/// A run style by id.
fn style(id: &str) -> std::sync::Arc<dyn RunStyle> {
    things::styles()
        .into_iter()
        .find(|style| style.id() == id)
        .unwrap_or_else(|| panic!("{id} is registered"))
}

/// A straight run of one bay along +X over `height`, `length` long, built in `style`.
fn one_bay(
    style: &dyn RunStyle,
    length: f64,
    height: &dyn Fn(f64, f64) -> f64,
) -> (Building, ashlar_things::Run) {
    let spec = RunSpec {
        id: "test".into(),
        path: vec![[0.0, 0.0], [length, 0.0]],
        closed: false,
        bay: [length - 0.05, length + 0.05],
        openings: Vec::new(),
        seed: 7,
    };
    let run = lay_run(&spec, height).expect("the run lays");
    assert_eq!(run.bays.len(), 1, "one bay");
    let part = build_run(&spec, &run, style).expect("the run builds");
    (alone(part), run)
}

/// The fence's own element in its first bay: the weave, the rails, the pickets, the body.
fn fence_of(style: &str) -> &'static str {
    match style {
        "village:wattle" => "bay-0-weave",
        "village:post-and-rail" => "bay-0-rails",
        "village:picket" => "bay-0-pickets",
        _ => "bay-0-body",
    }
}

/// The top of a bay's fence every 10 cm along it, from 25 cm in: the highest vertex within
/// 12 cm, and the lowest of the bay's whole level-0 geometry there.
fn profile(building: &Building, length: f64, fence: &str) -> Vec<(f64, f64, f64)> {
    let meshed = &drawn(building, &LodPolicy::ladder()[0]);
    let points = vertices(meshed, |id| id == fence);
    // A wall's head or a rail's top, long faces with few vertices, is read by rays down onto
    // it alone.
    let mut body = building.recipe().parts[0].clone();
    body.elements.retain(|e| e.id == fence);
    let body = drawn(&alone(body), &LodPolicy::ladder()[0]);
    let all = vertices(meshed, |id| id.starts_with("bay-0-"));
    let mut out = Vec::new();
    let mut s = 0.25;
    while s <= length - 0.25 + 1e-9 {
        let near = |p: &&DVec3| (p.x - s).abs() <= 0.12;
        let top = if fence.ends_with("-body") || fence.ends_with("-rails") {
            body.pick_ray(DVec3::new(s, 10.0, 0.0), DVec3::NEG_Y)
                .map_or(f64::NAN, |hit| hit.point.y)
        } else {
            points
                .iter()
                .filter(near)
                .map(|p| p.y)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let foot = all
            .iter()
            .filter(|p| (p.x - s).abs() <= 0.15)
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);
        out.push((s, top, foot));
        s += 0.1;
    }
    out
}

/// Share of neighbouring samples whose tops are level within 5 mm.
fn level_share(profile: &[(f64, f64, f64)]) -> f64 {
    let pairs = profile.windows(2).count().max(1);
    let level = profile
        .windows(2)
        .filter(|w| (w[1].1 - w[0].1).abs() < 0.005)
        .count();
    #[allow(clippy::cast_precision_loss, reason = "a few dozen samples")]
    let share = level as f64 / pairs as f64;
    share
}

#[test]
fn every_style_rakes_up_to_its_grade_and_steps_past_it() {
    let length = 2.2;
    for style in things::styles() {
        if style.id().starts_with("scifi:") {
            continue;
        }
        let max = style.max_grade();
        // Raked: the top rises with the ground and is nowhere level.
        let grade = max * 0.8;
        let (building, _) = one_bay(style.as_ref(), length, &|x, _| grade * x);
        let raked = profile(&building, length, fence_of(style.id()));
        if std::env::var("DEBUG_PROFILE").is_ok() {
            println!("{} {raked:?}", style.id());
        }
        let (first, last) = (raked[0], raked[raked.len() - 1]);
        let slope = (last.1 - first.1) / (last.0 - first.0);
        assert!(
            (slope - grade).abs() <= grade * 0.35,
            "{}: a bay at {grade:.3} rakes at {slope:.3}",
            style.id()
        );
        assert!(
            level_share(&raked) < 0.25,
            "{}: a raked bay is level in {:.0} % of its samples",
            style.id(),
            level_share(&raked) * 100.0
        );
        // Past its grade: level steps, and nothing stands more than a step over its ground.
        if style.id() == "village:post-and-rail" {
            // A rail is one straight member between two posts; there is nothing to step.
            continue;
        }
        let grade = max * 1.8;
        let (building, _) = one_bay(style.as_ref(), length, &|x, _| grade * x);
        let stepped = profile(&building, length, fence_of(style.id()));
        assert!(
            level_share(&stepped) >= 0.4,
            "{}: a bay at {grade:.3} is level in only {:.0} % of its samples",
            style.id(),
            level_share(&stepped) * 100.0
        );
        for (s, _, foot) in &stepped {
            assert!(
                *foot <= grade * s + 0.2,
                "{}: at {s:.2} the bay's foot {foot:.3} floats over the ground {:.3}",
                style.id(),
                grade * s
            );
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one case per style and slope, in one table"
)]
fn every_style_makes_a_gate_that_swings_clear_of_its_posts() {
    for style in things::styles() {
        if style.id().starts_with("scifi:") {
            continue;
        }
        for (kind, width) in [
            (
                GateKind::Single {
                    hinge_at_start: true,
                },
                1.2,
            ),
            (
                GateKind::Single {
                    hinge_at_start: false,
                },
                1.0,
            ),
            (GateKind::Double, 2.6),
        ] {
            let spec = RunSpec {
                id: "test".into(),
                path: vec![[0.0, 0.0], [8.0, 0.0]],
                closed: false,
                bay: [1.8, 2.6],
                openings: vec![Opening {
                    id: "0".into(),
                    at: 4.0,
                    width,
                    gate: Some(kind),
                }],
                seed: 3,
            };
            let run = lay_run(&spec, &|_, _| 0.0).expect("the run lays");
            let part = build_run(&spec, &run, style.as_ref()).expect("the run builds");
            let joints = part.joints.clone();
            assert!(
                !joints.is_empty(),
                "{} {kind:?}: a gate has a hinge",
                style.id()
            );
            let elements = part.elements.clone();
            let meshed = drawn(&alone(part), &LodPolicy::ladder()[0]);
            // Every post's box, shrunk by 3 mm.
            let posts: Vec<[DVec3; 2]> = meshed
                .parts
                .values()
                .flatten()
                .filter(|element| {
                    element.id.starts_with("post-") && !element.mesh.positions.is_empty()
                })
                .map(|element| {
                    let lo = element
                        .mesh
                        .positions
                        .iter()
                        .copied()
                        .fold(DVec3::INFINITY, DVec3::min);
                    let hi = element
                        .mesh
                        .positions
                        .iter()
                        .copied()
                        .fold(DVec3::NEG_INFINITY, DVec3::max);
                    [lo + DVec3::splat(0.003), hi - DVec3::splat(0.003)]
                })
                .collect();
            for joint in &joints {
                assert!(
                    joint.id.starts_with("gate-0"),
                    "{}: the hinge is {}",
                    style.id(),
                    joint.id
                );
                let [low, high] = match joint.kind {
                    ashlar::JointKind::Hinge { limits, .. } => limits,
                    ref other => panic!("{}: a gate turns on a hinge, not {other:?}", style.id()),
                };
                assert!(
                    low <= -1.5 && high >= 1.5,
                    "{}: the gate opens a quarter turn either way",
                    style.id()
                );
                let leaf: Vec<DVec3> = meshed
                    .parts
                    .values()
                    .flatten()
                    .filter(|element| {
                        elements.iter().any(|e| {
                            e.id == element.id && e.joint.as_deref() == Some(joint.id.as_str())
                        })
                    })
                    .flat_map(|element| element.mesh.positions.iter().copied())
                    .collect();
                assert!(!leaf.is_empty(), "{}: the gate has a leaf", style.id());
                for k in 0..=8 {
                    let angle = low + (high - low) * f64::from(k) / 8.0;
                    let motion = joint.pose_at(angle).compose(joint.frame.inverse());
                    let inside = leaf.iter().map(|p| motion.transform_point(*p)).find(|p| {
                        posts
                            .iter()
                            .any(|[lo, hi]| p.cmpge(*lo).all() && p.cmple(*hi).all())
                    });
                    assert!(
                        inside.is_none(),
                        "{} {kind:?}: at {angle:.2} rad the leaf passes into a post at {:?}",
                        style.id(),
                        inside
                    );
                }
            }
        }
    }
}

/// Where a ray from `origin` along `direction` first meets `mesh`, in metres, if it does.
fn ray_hit(mesh: &ashlar::TriangleMesh, origin: DVec3, direction: DVec3) -> Option<f64> {
    mesh.triangles()
        .filter_map(|[a, b, c]| {
            let (e1, e2) = (b - a, c - a);
            let p = direction.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-12 {
                return None;
            }
            let s = origin - a;
            let u = s.dot(p) / det;
            let q = s.cross(e1);
            let v = direction.dot(q) / det;
            let t = e2.dot(q) / det;
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t >= 0.0).then_some(t)
        })
        .reduce(f64::min)
}

#[test]
fn every_style_stops_a_walker_between_its_posts() {
    // A run across the axes, so a box round a bay would stand off its line, over level,
    // raked and stepped ground.
    let (dx, dz) = (5.0, 3.0);
    let length = f64::hypot(dx, dz);
    let (along, left) = (
        DVec3::new(dx, 0.0, dz) / length,
        DVec3::new(-dz, 0.0, dx) / length,
    );
    let kernel = ManifoldMesher::default();
    for style in things::styles() {
        if style.id().starts_with("scifi:") {
            continue;
        }
        for grade in [0.0, style.max_grade() * 0.8, style.max_grade() * 1.8] {
            let ground = move |x: f64, z: f64| grade * (x * dx + z * dz) / length;
            let spec = RunSpec {
                id: "test".into(),
                path: vec![[0.0, 0.0], [dx, dz]],
                closed: false,
                bay: [1.8, 2.6],
                openings: Vec::new(),
                seed: 5,
            };
            let run = lay_run(&spec, &ground).expect("the run lays");
            let part = build_run(&spec, &run, style.as_ref()).expect("the run builds");
            let meshed = mesh_building(&alone(part), &kernel).expect("the run meshes");
            let colliders = meshed.colliders();
            for bay in &run.bays {
                let prefix = format!("bay-{}-", bay.index);
                let hulls: Vec<ashlar::TriangleMesh> = colliders
                    .iter()
                    .filter(|c| c.element.starts_with(&prefix))
                    .map(|c| {
                        let points = c.solid.vertices.iter().map(DVec3::to_array);
                        kernel
                            .mesh(&ashlar::Geometry::hull(points))
                            .expect("the proxy meshes")
                    })
                    .collect();
                let tag = format!("{} at {grade:.3}, bay {}", style.id(), bay.index);
                assert!(!hulls.is_empty(), "{tag}: the bay has no collider");
                // The proxy keeps to the fence's line.
                for c in colliders.iter().filter(|c| c.element.starts_with(&prefix)) {
                    for p in &c.solid.vertices {
                        let off = (*p - bay.from).dot(left).abs();
                        assert!(
                            off < 0.35,
                            "{tag}: {} reaches {off:.2} m off the line",
                            c.element
                        );
                    }
                }
                // A walker's hips and waist, aimed square at the bay's middle and a quarter
                // along it, from 0.6 m off either side.
                for t in [0.25, 0.5, 0.75] {
                    let m = bay.from + along * (bay.length * t);
                    let floor = ground(m.x, m.z);
                    for h in [0.45, 0.7] {
                        for side in [1.0, -1.0] {
                            let origin = DVec3::new(m.x, floor + h, m.z) + left * (0.6 * side);
                            let hit = hulls
                                .iter()
                                .filter_map(|hull| ray_hit(hull, origin, -left * side))
                                .reduce(f64::min);
                            assert!(
                                hit.is_some_and(|d| d < 1.2),
                                "{tag}: a walker {h} m up passes through at {t} of the bay ({hit:?})"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn every_gate_leaf_keeps_its_foot_over_the_ground_it_swings_across() {
    // Ground rising and falling along the opening, across it, and both at once; the leaf's
    // lowest point is held over the ground under it, shut, open and between.
    let grounds = [
        (1.0 / 6.0, 0.0),
        (-1.0 / 6.0, 0.0),
        (0.0, 0.12),
        (0.1, -0.1),
        (0.0, 0.0),
    ];
    for style in things::styles() {
        if style.id().starts_with("scifi:") {
            continue;
        }
        for (rise, cross) in grounds {
            let plane = move |x: f64, z: f64| rise * x + cross * z;
            for (kind, width) in [
                (
                    GateKind::Single {
                        hinge_at_start: true,
                    },
                    1.2,
                ),
                (
                    GateKind::Single {
                        hinge_at_start: false,
                    },
                    1.0,
                ),
                (GateKind::Double, 2.8),
            ] {
                let spec = RunSpec {
                    id: "test".into(),
                    path: vec![[0.0, 0.0], [8.0, 0.0]],
                    closed: false,
                    bay: [1.8, 2.6],
                    openings: vec![Opening {
                        id: "0".into(),
                        at: 4.0,
                        width,
                        gate: Some(kind),
                    }],
                    seed: 3,
                };
                let run = lay_run(&spec, &plane).expect("the run lays");
                let part = build_run(&spec, &run, style.as_ref()).expect("the run builds");
                let joints = part.joints.clone();
                let elements = part.elements.clone();
                let meshed = drawn(&alone(part), &LodPolicy::ladder()[0]);
                for joint in &joints {
                    let ashlar::JointKind::Hinge {
                        limits: [low, high],
                        ..
                    } = joint.kind
                    else {
                        panic!("{}: a gate turns on a hinge", style.id());
                    };
                    let leaf: Vec<DVec3> = meshed
                        .parts
                        .values()
                        .flatten()
                        .filter(|element| {
                            elements.iter().any(|e| {
                                e.id == element.id && e.joint.as_deref() == Some(joint.id.as_str())
                            })
                        })
                        .flat_map(|element| element.mesh.positions.iter().copied())
                        .collect();
                    for k in 0..=8 {
                        let angle = low + (high - low) * f64::from(k) / 8.0;
                        let motion = joint.pose_at(angle).compose(joint.frame.inverse());
                        let gap = leaf
                            .iter()
                            .map(|p| motion.transform_point(*p))
                            .map(|p| p.y - plane(p.x, p.z))
                            .fold(f64::INFINITY, f64::min);
                        assert!(
                            (0.0..=0.1).contains(&gap),
                            "{} {kind:?} {} on ({rise:.3}, {cross:.3}): at {angle:.2} rad the leaf's \
                             lowest point is {gap:.3} m over the ground",
                            style.id(),
                            joint.id
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_picket_bay_keeps_its_pitch() {
    let picket = style("village:picket");
    for length in [1.8, 2.0, 2.2] {
        let (building, _) = one_bay(picket.as_ref(), length, &|_, _| 0.0);
        let meshed = drawn(&building, &LodPolicy::ladder()[0]);
        let mut xs: Vec<f64> = vertices(&meshed, |id| id == "bay-0-pickets")
            .iter()
            .map(|p| p.x)
            .collect();
        xs.sort_by(f64::total_cmp);
        // Pickets are told apart by the 4 cm gaps between them: within one, no two vertices
        // are more than its half-width apart.
        let mut runs: Vec<[f64; 2]> = Vec::new();
        for x in xs {
            match runs.last_mut() {
                Some(run) if x - run[1] < 0.037 => run[1] = x,
                _ => runs.push([x, x]),
            }
        }
        assert!(runs.len() >= 14, "{length}: {} pickets", runs.len());
        let centres: Vec<f64> = runs.iter().map(|[a, b]| (a + b) * 0.5).collect();
        for run in &runs {
            assert!(
                (run[1] - run[0] - 0.07).abs() < 0.002,
                "{length}: a picket {:.4} wide",
                run[1] - run[0]
            );
        }
        let pitches: Vec<f64> = centres.windows(2).map(|w| w[1] - w[0]).collect();
        for pitch in &pitches {
            assert!(
                (pitch - 0.11).abs() <= 0.008,
                "{length}: a pitch of {pitch:.4}"
            );
            assert!(
                (pitch - pitches[0]).abs() < 0.001,
                "{length}: pitches {pitches:?}"
            );
        }
    }
}

#[test]
fn a_drystone_bay_follows_its_ground_within_two_centimetres() {
    let drystone = style("village:drystone");
    let ground = |x: f64, _: f64| 0.07 * (x * 3.0).sin() + 0.04 * x;
    let length = 2.4;
    let (building, run) = one_bay(drystone.as_ref(), length, &ground);
    let bay = &run.bays[0];
    assert!(
        bay.grade.abs() <= drystone.max_grade(),
        "the test bay rakes"
    );
    let meshed = drawn(&building, &LodPolicy::ladder()[0]);
    let body = vertices(&meshed, |id| id == "bay-0-body");
    let n = bay.ground.len();
    let mut heights = Vec::new();
    for (k, g) in bay.ground.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a few samples")]
        let x = length * k as f64 / (n - 1) as f64;
        let near: Vec<&DVec3> = body.iter().filter(|p| (p.x - x).abs() <= 0.003).collect();
        assert!(!near.is_empty(), "the body has a section at {x:.2}");
        let top = near.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        let foot = near.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        assert!(
            foot <= g - 0.05,
            "at {x:.2} the wall's foot {foot:.3} is not sunk under {g:.3}"
        );
        heights.push(top - g);
    }
    let mean =
        heights.iter().sum::<f64>() / f64::from(u32::try_from(heights.len()).expect("a few"));
    assert!(
        (mean - 1.05).abs() <= 0.02,
        "the wall stands {mean:.3} over its ground"
    );
    for h in &heights {
        assert!(
            (h - mean).abs() <= 0.02,
            "the head strays from the ground: {heights:?}"
        );
    }
}

#[test]
fn the_well_crank_turns_a_full_turn_about_the_drum() {
    let well = family("village:well");
    let thing = well.make(&ThingRequest::seeded(0)).expect("the well");
    let crank = thing
        .part
        .joints
        .iter()
        .find(|j| j.id == "crank")
        .expect("a crank")
        .clone();
    let ashlar::JointKind::Hinge { axis, limits } = crank.kind else {
        panic!("the crank is a hinge");
    };
    assert_eq!(
        axis,
        ashlar::Axis::X,
        "the crank turns about the drum's axis"
    );
    assert!(
        limits[0] <= 0.0 && limits[1] - limits[0] >= TAU - 1e-9,
        "a whole turn: {limits:?}"
    );
    let on_crank: Vec<String> = thing
        .part
        .elements
        .iter()
        .filter(|e| e.joint.as_deref() == Some("crank"))
        .map(|e| e.id.clone())
        .collect();
    assert!(
        on_crank.iter().any(|id| id == "drum") && on_crank.iter().any(|id| id == "crank-grip"),
        "{on_crank:?}"
    );
    let meshed = drawn(&alone(thing.part.clone()), &well.class().ladder().0[0]);
    let drum = vertices(&meshed, |id| id == "drum");
    let lo = drum.iter().copied().fold(DVec3::INFINITY, DVec3::min);
    let hi = drum.iter().copied().fold(DVec3::NEG_INFINITY, DVec3::max);
    let centre = (lo + hi) * 0.5;
    let pivot = crank.frame.translation;
    assert!(
        (centre.y - pivot.y).abs() < 0.002 && (centre.z - pivot.z).abs() < 0.002,
        "the hinge {pivot:?} is on the drum's axis {centre:?}"
    );
    let posts = vertices(&meshed, |id| id == "posts");
    let post_x = posts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
    let grip = vertices(&meshed, |id| id == "crank-grip" || id == "crank-iron");
    for k in 0..16 {
        let angle = TAU * f64::from(k) / 16.0;
        let motion = crank.pose_at(angle).compose(crank.frame.inverse());
        for p in &grip {
            let q = motion.transform_point(*p);
            let (r0, r1) = (
                (p.y - pivot.y).hypot(p.z - pivot.z),
                (q.y - pivot.y).hypot(q.z - pivot.z),
            );
            assert!((r0 - r1).abs() < 1e-6, "the crank turns about the drum");
            assert!(
                q.x > post_x - 0.002 || r1 < 0.03,
                "at {angle:.2} the crank passes into the post: {q:?}"
            );
        }
    }
}

#[test]
fn a_handcart_tipped_rests_on_its_wheels_and_shaft_tips() {
    let cart = family("village:handcart");
    for seed in 0..3 {
        let request = ThingRequest::seeded(seed).with_state("rest", "tipped");
        let thing = cart.make(&request).expect("the cart");
        let meshed = drawn(&alone(thing.part), &cart.class().ladder().0[0]);
        let low = |id: &str| {
            vertices(&meshed, |e| e == id)
                .iter()
                .map(|p| p.y)
                .fold(f64::INFINITY, f64::min)
        };
        for id in ["tyres", "grips"] {
            assert!(
                low(id).abs() <= 0.004,
                "{seed}: the {id} stand {:.4} off the ground",
                low(id)
            );
        }
        for id in [
            "bed",
            "leg",
            "cart-iron",
            "hubs",
            "spokes",
            "wheel-0",
            "wheel-1",
        ] {
            assert!(
                low(id) >= 0.005,
                "{seed}: the {id} comes down to {:.4}",
                low(id)
            );
        }
        let level = cart
            .make(&ThingRequest::seeded(seed))
            .expect("the cart level");
        let meshed = drawn(&alone(level.part), &cart.class().ladder().0[0]);
        let leg = vertices(&meshed, |e| e == "leg")
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            leg.abs() <= 0.004,
            "{seed}: standing, the cart rests on its leg ({leg:.4})"
        );
    }
}

#[test]
fn a_woodpile_fills_its_box_with_logs_end_out() {
    let pile = family("village:woodpile");
    for seed in 0..3 {
        let request = ThingRequest::seeded(seed)
            .with_param("length", Value::Float(2.0))
            .with_param("height", Value::Float(1.0))
            .with_param("depth", Value::Float(0.5));
        let [w, h, d] = pile.footprint(&request);
        let thing = pile.make(&request).expect("the pile");
        let meshed = drawn(&alone(thing.part), &pile.class().ladder().0[0]);
        // Rays from the front over the face, inside the end stakes and the bearers: how many
        // meet a log's end, and in which ninth of the face.
        let (mut rays, mut grain) = (0, 0);
        let mut cells = [[false; 3]; 3];
        let (x0, x1, y0, y1) = (-w * 0.5 + 0.15, w * 0.5 - 0.15, 0.15, h - 0.15);
        let mut x = x0;
        while x < x1 {
            let mut y = y0;
            while y < y1 {
                rays += 1;
                if let Some(hit) = meshed.pick_ray(DVec3::new(x, y, d + 1.0), DVec3::NEG_Z)
                    && hit.picked.element == "logs"
                    && hit.normal.z > 0.9
                    && hit.picked.slot == "end_grain"
                {
                    grain += 1;
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "a ninth"
                    )]
                    let (i, j) = (
                        (((x - x0) / (x1 - x0)) * 3.0) as usize,
                        (((y - y0) / (y1 - y0)) * 3.0) as usize,
                    );
                    cells[j.min(2)][i.min(2)] = true;
                }
                y += 0.05;
            }
            x += 0.05;
        }
        assert!(
            cells.iter().flatten().all(|c| *c),
            "{seed}: a ninth of the face shows no log's end: {cells:?}"
        );
        let share = f64::from(grain) / f64::from(rays);
        assert!(
            share >= 0.5,
            "{seed}: only {:.0} % of the face is end grain",
            share * 100.0
        );
    }
}

#[test]
fn a_washing_lines_pieces_hang_from_its_line() {
    let line = family("village:washing-line");
    let mut hung = 0;
    for seed in 0..6 {
        let request = ThingRequest::seeded(seed);
        let thing = line.make(&request).expect("the line");
        let meshed = drawn(&alone(thing.part.clone()), &line.class().ladder().0[0]);
        // The line's own catenary, as its sweep was drawn along.
        let rope = thing
            .part
            .elements
            .iter()
            .find(|e| e.id == "line")
            .expect("a line");
        let ashlar::Shape::Sweep {
            spine_3d: Some(spine),
            ..
        } = &rope.geometry.shape
        else {
            panic!("the line is a sweep along a spine");
        };
        let curve = spine.evaluate("line").expect("the line evaluates");
        let height = |x: f64| {
            curve
                .windows(2)
                .find(|w| (w[0][0]..=w[1][0]).contains(&x))
                .map(|w| w[0][1] + (w[1][1] - w[0][1]) * (x - w[0][0]) / (w[1][0] - w[0][0]))
                .expect("the line spans its pieces")
        };
        for element in thing
            .part
            .elements
            .iter()
            .filter(|e| e.id.starts_with("piece-"))
        {
            assert!(element.joint.is_some(), "{seed}: {} swings", element.id);
            let piece = vertices(&meshed, |id| id == element.id);
            let x0 = piece.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let x1 = piece.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            for share in [0.1, 0.9] {
                let x = x0 + (x1 - x0) * share;
                let top = piece
                    .iter()
                    .filter(|p| (p.x - x).abs() < 0.035)
                    .map(|p| p.y)
                    .fold(f64::NEG_INFINITY, f64::max);
                let centre = height(x);
                assert!(
                    top <= centre + 0.012 && top >= centre - 0.015,
                    "{seed}: {} at its peg {x:.2} tops at {top:.4}, the line at {centre:.4}",
                    element.id
                );
            }
            hung += 1;
        }
    }
    assert!(hung >= 6, "only {hung} pieces were hung");
}

#[test]
fn every_hand_tool_hangs_from_its_hook() {
    let tool = family("village:hand-tool");
    for name in [
        "axe", "hatchet", "saw", "sickle", "hammer", "spade", "fork", "rake",
    ] {
        for seed in 0..2 {
            let request = ThingRequest::seeded(seed)
                .with_param("tool", Value::Choice(name.into()))
                .with_state("rest", "hung");
            let hook = DVec3::from_array(
                tool.hook(&request)
                    .unwrap_or_else(|| panic!("{name} has a hook")),
            );
            let [_, up, _] = tool.footprint(&request);
            assert!(
                hook.y >= up - 0.07,
                "{name}: its hook {hook:?} is not at its top {up:.3}"
            );
            let thing = tool.make(&request).expect("the tool");
            let meshed = drawn(&alone(thing.part), &tool.class().ladder().0[0]);
            // The peg goes through: a line through the hook along +Z meets nothing.
            let through = meshed.pick_ray(hook - DVec3::Z, DVec3::Z);
            assert!(
                through.is_none(),
                "{name}: the hook {hook:?} is not in an opening; it meets {:?}",
                through.map(|hit| hit.picked.element)
            );
            // And something is just over it to hang from.
            let over = meshed
                .pick_ray(DVec3::new(hook.x, up + 0.5, hook.z), DVec3::NEG_Y)
                .unwrap_or_else(|| panic!("{name}: nothing over its hook"));
            assert!(
                over.point.y > hook.y && over.point.y <= hook.y + 0.04,
                "{name}: it hangs from {:.4}, its hook at {:.4}",
                over.point.y,
                hook.y
            );
        }
    }
}

/// Each style's cost a bay at each level of the default ladder, posts included, over a
/// straight run of six bays; the design's ceilings beside them.
#[test]
fn every_style_keeps_its_bay_within_the_table() {
    let ceilings = [
        ("village:wattle", [900, 120, 24]),
        ("village:post-and-rail", [400, 60, 16]),
        ("village:picket", [1100, 80, 24]),
        ("village:drystone", [945, 84, 17]),
    ];
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    for (id, ceiling) in ceilings {
        let style = style(id);
        let spec = RunSpec {
            id: "cost".into(),
            // Closed, so there are as many posts as bays.
            path: vec![[0.0, 0.0], [6.3, 0.0], [6.3, 4.2], [0.0, 4.2]],
            closed: true,
            bay: [1.9, 2.4],
            openings: Vec::new(),
            seed: 11,
        };
        let run = lay_run(&spec, &|x, _| 0.05 * x).expect("the run lays");
        let bays = run.bays.len();
        let building = alone(build_run(&spec, &run, style.as_ref()).expect("the run builds"));
        let levels = LodPolicy::ladder();
        let counts: Vec<usize> = levels
            .iter()
            .map(|level| triangles(&building, level) / bays)
            .collect();
        if std::env::var("DEBUG_COST").is_ok() {
            for level in &levels {
                let meshed = drawn(&building, level);
                for element in meshed.parts.values().flatten() {
                    println!(
                        "{id} {:?} {} {}",
                        level.min_feature,
                        element.id,
                        element.mesh.triangle_count()
                    );
                }
            }
        }
        lines.push(format!(
            "{id}: {counts:?} a bay of {:.2} m",
            21.0 / f64::from(u32::try_from(bays).expect("a few"))
        ));
        for (k, (count, most)) in counts.iter().zip(ceiling).enumerate() {
            if *count > most {
                problems.push(format!(
                    "{id}: {count} triangles a bay at level {k}, over {most}"
                ));
            }
        }
    }
    println!("{}", lines.join("\n"));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
