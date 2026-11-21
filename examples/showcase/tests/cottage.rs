//! The timber-framed cottage: every element meshes to a closed solid within a
//! triangle budget, roof tiles are laid in metres along the eave whatever the
//! pitch, and the oak frame keeps its pattern down the levels of detail.
#![allow(
    clippy::cast_precision_loss,
    reason = "triangle counts printed and compared as reals"
)]
use std::collections::BTreeMap;

use ashlar::glam::DVec3;
use ashlar::{LodPolicy, TriangleMesh};
use ashlar_manifold::{ManifoldMesher, bake, mesh_building};
use ashlar_showcase::{Scene, building};

/// Unique triangles the whole cottage may carry at full detail, interiors,
/// furniture and the things its rooms are dressed with included.
const BUDGET: usize = 110_000;
/// Triangles the far level of detail may carry, beyond 250 m: the shell,
/// roof and chimney, and the posts, plates, braces and infill panels that
/// keep the frame's pattern. About 15 % over what it carries.
const FAR_BUDGET: usize = 4_200;

/// Every undirected edge of an unwelded mesh appears exactly twice, in
/// opposite directions, once its end points are quantised to a micrometre, as
/// the things' own tests quantise them.
fn closed(mesh: &TriangleMesh) -> bool {
    let mut mesh = mesh.clone();
    mesh.unweld();
    let key = |p: DVec3| {
        #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
        let q = |v: f64| (v * 1e6).round() as i64;
        [q(p.x), q(p.y), q(p.z)]
    };
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
    for corners in mesh.corners() {
        let points = corners.map(|index| key(mesh.positions[index]));
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (from, to) = (points[a], points[b]);
            if from == to {
                continue;
            }
            if from < to {
                *edges.entry((from, to)).or_default() += 1;
            } else {
                *edges.entry((to, from)).or_default() -= 1;
            }
        }
    }
    edges.values().all(|count| *count == 0)
}

#[test]
fn the_cottage_meshes_to_closed_elements_within_its_budget() {
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let meshed = mesh_building(&cottage, &ManifoldMesher::default()).expect("the cottage meshes");

    let mut unique = 0;
    let mut by_part: Vec<(usize, String)> = Vec::new();
    for (part, elements) in &meshed.parts {
        // An element split into an outer and a cut batch, each open, is judged whole.
        let mut whole: BTreeMap<&str, TriangleMesh> = BTreeMap::new();
        for element in elements {
            let count = element.mesh.triangle_count();
            let mesh = whole.entry(element.id.as_str()).or_default();
            mesh.append(&element.mesh)
                .expect("meshes of one element join");
            unique += count;
            by_part.push((count, format!("{part}/{}", element.id)));
        }
        for (id, mesh) in whole {
            assert!(closed(&mesh), "{part}/{id} is not a closed solid");
        }
    }
    for group in &meshed.groups {
        for batch in &group.batches {
            unique += batch.mesh.triangle_count();
        }
    }
    by_part.sort_unstable_by(|a, b| b.cmp(a));
    println!("cottage unique triangles: {unique}");
    for (count, part) in by_part.iter().take(16) {
        println!("  {count:>6} {part}");
    }
    assert!(unique < BUDGET, "{unique} triangles, budget {BUDGET}");
}

#[test]
fn roof_tiles_run_along_the_eave_in_metres() {
    // A slope is authored flat and placed pitched, so box UVs on its top face
    // are metres along the eave (U) and up the slope (V), not a plan view
    // stretched by the pitch.
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let meshed = mesh_building(&cottage, &ManifoldMesher::default()).expect("the cottage meshes");
    let tiles = meshed.parts["cottage:roof-slope"]
        .iter()
        .find(|element| element.id == "tiles")
        .expect("the slope has tiles");
    let mesh = &tiles.mesh;
    let empty = [f64::INFINITY, f64::NEG_INFINITY];
    let (mut u_span, mut v_span, mut x_span, mut z_span) = (empty, empty, empty, empty);
    let widen = |span: &mut [f64; 2], value: f64| *span = [span[0].min(value), span[1].max(value)];
    for corners in mesh.corners() {
        if corners.iter().all(|&i| mesh.normals[i].y > 0.99) {
            for i in corners {
                let [along, up] = mesh.uvs[i];
                widen(&mut u_span, along);
                widen(&mut v_span, up);
                let position = mesh.positions[i];
                widen(&mut x_span, position.x);
                widen(&mut z_span, position.z);
            }
        }
    }
    let length = |span: [f64; 2]| span[1] - span[0];
    assert!(length(u_span) > 0.0, "the slope has a top face");
    assert!(
        (length(u_span) - length(x_span)).abs() < 1e-6,
        "U {u_span:?} over X {x_span:?}"
    );
    assert!(
        (length(v_span) - length(z_span)).abs() < 1e-6,
        "V {v_span:?} over Z {z_span:?}"
    );
    // The slope is longer than the eave-to-ridge plan run: the pitch is in it.
    assert!(
        length(v_span) > 4.0 / 42f64.to_radians().cos(),
        "V {v_span:?}"
    );
}

#[test]
fn the_oak_frame_keeps_its_pattern_and_sheds_its_studs_far_off() {
    // Posts, plates, the bressummer and braces stand at every level, so the
    // cottage still reads as timber-framed beyond 250 m. Studs and rails
    // stand through level 1, where one is still a few pixels wide, and go at
    // level 2, where one is under a pixel, which keeps the far level cheap.
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let baked = bake(&cottage, &LodPolicy::ladder(), &ManifoldMesher::default())
        .expect("the cottage bakes down the ladder");
    let triangles = baked.triangles();
    println!("cottage triangles by level: {triangles:?}");
    assert!(
        triangles[0] > triangles[1] && triangles[1] > triangles[2],
        "{triangles:?}"
    );
    let has = |index: usize, part: &str, element: &str| {
        baked.levels[index]
            .parts
            .get(part)
            .is_some_and(|elements| elements.iter().any(|mesh| mesh.id == element))
    };
    for (index, level) in baked.levels.iter().enumerate() {
        let mut by_element: Vec<(usize, String)> = level
            .parts
            .iter()
            .flat_map(|(part, elements)| {
                elements
                    .iter()
                    .map(move |mesh| (mesh.mesh.triangle_count(), format!("{part}/{}", mesh.id)))
            })
            .collect();
        by_element.sort_unstable_by(|a, b| b.cmp(a));
        println!("level {index}:");
        for (count, element) in by_element.iter().take(14) {
            println!("  {count:>6} {element}");
        }
        for part in [
            "cottage:framing-0",
            "cottage:framing-1",
            "cottage:framing-2",
        ] {
            for element in ["oak_posts", "oak_beams", "infill"] {
                assert!(
                    has(index, part, element),
                    "level {index} lost {part}/{element}"
                );
            }
        }
        // The stack merges into the roof group, as the one brick batch.
        assert!(
            level
                .groups
                .iter()
                .flat_map(|group| &group.batches)
                .any(|batch| batch.binding.material == "library:brick"),
            "level {index} lost the chimney shaft"
        );
    }
    assert!(
        triangles[2] < FAR_BUDGET,
        "the far level carries {} triangles, budget {FAR_BUDGET}",
        triangles[2]
    );
    for (part, element) in [
        ("cottage:framing-0", "oak_studs"),
        ("cottage:framing-1", "oak_studs"),
        ("cottage:framing-2", "oak_studs"),
        ("cottage:framing-0", "oak_rails"),
        ("cottage:framing-1", "oak_rails"),
    ] {
        assert!(has(1, part, element), "level 1 lost {part}/{element}");
        assert!(!has(2, part, element), "level 2 kept {part}/{element}");
    }
}

#[test]
fn the_dressing_fights_nothing_for_depth() {
    // The frame, infill, joinery, roof, porch and chimney put no visible face
    // on a plane another material's face shares, against each other or
    // against the floorplan's walls. Pairs inside the floorplan's own output
    // (`wall_*`, `floor_*`, `ceil_*`, `slab_apron_*`) are its business.
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let meshed = mesh_building(&cottage, &ManifoldMesher::default()).expect("the cottage meshes");
    let generated = |label: &str| {
        ["wall_", "floor_", "ceil_", "slab_apron_"]
            .iter()
            .any(|prefix| label.starts_with(&format!("instances[{prefix}")))
    };
    let fights: Vec<_> = meshed
        .coplanar_overlaps()
        .into_iter()
        .filter(|overlap| !overlap.covered && !overlap.same_binding())
        .filter(|overlap| !(generated(&overlap.first) && generated(&overlap.second)))
        .collect();
    for overlap in &fights {
        println!(
            "{} ({}) / {} ({}): {:.4} m^2 at {:?} facing {:?}",
            overlap.first,
            overlap.first_binding.material,
            overlap.second,
            overlap.second_binding.material,
            overlap.area,
            overlap.point,
            overlap.normal
        );
    }
    assert!(
        fights.is_empty(),
        "{} visible coplanar fights",
        fights.len()
    );
}

/// The gradient of U across a triangle: the direction it grows fastest, in
/// metres of U per metre. `None` for a degenerate triangle.
fn u_gradient(points: [DVec3; 3], us: [f64; 3]) -> Option<DVec3> {
    let (e1, e2) = (points[1] - points[0], points[2] - points[0]);
    let (d1, d2) = (us[1] - us[0], us[2] - us[0]);
    let (g11, g12, g22) = (e1.dot(e1), e1.dot(e2), e2.dot(e2));
    let det = g11 * g22 - g12 * g12;
    if det.abs() < 1e-14 {
        return None;
    }
    Some(e1 * ((d1 * g22 - d2 * g12) / det) + e2 * ((d2 * g11 - d1 * g12) / det))
}

/// The world axis a unit normal lies along, if it is within a degree of one.
fn axis_of(normal: DVec3) -> Option<usize> {
    let a = normal.abs();
    let i = a.max_position();
    (a[i] > 1f64.to_radians().cos()).then_some(i)
}

const STRAIGHT_OAK: [&str; 11] = [
    "oak_posts",
    "oak_studs",
    "oak_rails",
    "oak_beams",
    "post_left",
    "post_right",
    "plates",
    "king_post",
    "casement_frames",
    "rafter_feet",
    "bargeboards",
];

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one walk over the frame's triangles, straight members and braces"
)]
fn the_oak_grain_runs_along_every_member() {
    // Every straight oak member is swept along its axis and mapped
    // intrinsically, so on each long face U grows along the member at a metre
    // a metre, whichever way the member stands. A face is told by its normal
    // lying on a world axis, and the member's axis by the face triangle's
    // long extent; cut ends and short pieces are skipped by size, and a
    // triangle across a mitre by its U running diagonally.
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let meshed = mesh_building(&cottage, &ManifoldMesher::default()).expect("the cottage meshes");
    let tolerance = 5f64.to_radians().cos();
    let mut checked: BTreeMap<String, usize> = BTreeMap::new();
    // U less the height along each post, so each post's grain origin, and
    // which post it was found on.
    let mut origins: Vec<(f64, String, DVec3)> = Vec::new();
    for (part, elements) in &meshed.parts {
        for element in elements {
            let straight = STRAIGHT_OAK.contains(&element.id.as_str());
            let brace = element.id.starts_with("oak_braces");
            if !straight && !brace {
                continue;
            }
            let mesh = &element.mesh;
            for corners in mesh.corners() {
                let p = corners.map(|i| mesh.positions[i]);
                let u = corners.map(|i| mesh.uvs[i][0]);
                let Some(normal) = (p[1] - p[0]).cross(p[2] - p[0]).try_normalize() else {
                    continue;
                };
                let Some(axis) = axis_of(normal) else {
                    continue;
                };
                let [a, b] = [(axis + 1) % 3, (axis + 2) % 3];
                let extent = |k: usize| {
                    let values = p.map(|q| q[k]);
                    values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                        - values.iter().copied().fold(f64::INFINITY, f64::min)
                };
                let (ea, eb) = (extent(a), extent(b));
                let Some(gradient) = u_gradient(p, u) else {
                    continue;
                };
                let label = format!("{part}/{}", element.id);
                if straight {
                    let (long, short) = if ea > eb { (a, eb) } else { (b, ea) };
                    if ea.max(eb) < 0.3 || ea.max(eb) < short * 2.0 {
                        continue;
                    }
                    let along = gradient.normalize()[long].abs();
                    // A closed sweep's top face turns a corner on a mitre,
                    // and a triangle across the mitre takes U from both runs.
                    if (0.5..0.87).contains(&along) {
                        continue;
                    }
                    assert!(
                        along > tolerance,
                        "{label}: U runs {gradient:?} on a face along axis {long} at {:?}",
                        p[0]
                    );
                    if long == 1 && element.id.contains("post") {
                        let origin = u[0] - p[0].y * gradient.y.signum();
                        origins.push((origin, part.clone(), (p[0] + p[1] + p[2]) / 3.0));
                    }
                } else {
                    // A brace's face: wide in both directions of its plane.
                    if ea < 0.1 || eb < 0.1 {
                        continue;
                    }
                    let rise = gradient.normalize().y.abs().asin().to_degrees();
                    assert!(
                        (15.0..75.0).contains(&rise),
                        "{label}: U rises {rise} degrees across a brace at {:?}",
                        p[0]
                    );
                }
                // Within 2 %: a mitred sweep's U is the spine's arc length,
                // so a face standing off the spine is a few centimetres
                // longer than the U it carries.
                assert!(
                    (gradient.length() - 1.0).abs() < 0.02,
                    "{label}: U grows {} a metre at {p:?}",
                    gradient.length()
                );
                *checked.entry(label).or_default() += 1;
            }
        }
    }
    println!("triangles checked: {checked:#?}");
    for element in [
        "cottage:framing-0/oak_posts",
        "cottage:framing-0/oak_studs",
        "cottage:framing-0/oak_rails",
        "cottage:framing-0/oak_beams",
        "cottage:framing-1/oak_braces_up",
        "cottage:framing-1/oak_braces_down",
        "cottage:framing-2/oak_braces_up",
        "cottage:framing-2/oak_posts",
        "cottage:porch/post_left",
        "cottage:porch/plates",
        "cottage:windows-0/casement_frames",
        "cottage:roof-slope/rafter_feet",
        "cottage:roof-slope/bargeboards",
    ] {
        assert!(
            checked.get(element).is_some_and(|count| *count >= 4),
            "{element} was not checked: {checked:?}"
        );
    }
    // Each post is cut from its own stretch of the timber: no two share where
    // their grain starts.
    let mut by_origin: BTreeMap<i64, Vec<(String, DVec3)>> = BTreeMap::new();
    for (origin, part, at) in origins {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "millimetres of a few metres"
        )]
        let key = (origin * 1000.0).round() as i64;
        by_origin.entry(key).or_default().push((part, at));
    }
    assert!(by_origin.len() > 8, "{by_origin:?}");
    for (origin, faces) in &by_origin {
        let (part, at) = &faces[0];
        for (other_part, other) in faces {
            let apart = (other.x - at.x).hypot(other.z - at.z);
            assert!(
                other_part == part && apart < 0.35,
                "{part} at {at:?} and {other_part} at {other:?} share a grain origin at {origin} mm"
            );
        }
    }
}

/// The cottage's play rows find what they name: each chest by its instance id with its body
/// `chest_body` and its lid on the hinge `lid`, each bookcase by its id with its `carcass`,
/// the bed and the table.
#[test]
fn the_cottage_keeps_its_named_instances() {
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    let mut missing = Vec::new();
    for (instance, element, joint) in [
        ("hall_chest", "chest_body", Some("lid")),
        ("pantry_chest", "chest_body", Some("lid")),
        ("chamber_chest", "chest_body", Some("lid")),
        ("parlour_shelf", "carcass", None),
        ("landing_shelf", "carcass", None),
        ("garret_shelf", "carcass", None),
        ("chamber_bed", "bedframe", None),
        ("hall_table", "woodwork", None),
        ("parlour_hearth", "masonry", None),
    ] {
        let Some(found) = cottage.instance(instance) else {
            missing.push(format!("no instance {instance}"));
            continue;
        };
        let part = cottage.part(&found.part).expect("an instance's part");
        if !part.elements.iter().any(|e| e.id == element) {
            missing.push(format!(
                "{instance} has no {element}: {:?}",
                part.elements
                    .iter()
                    .map(|e| e.id.as_str())
                    .collect::<Vec<_>>()
            ));
        }
        if let Some(joint) = joint
            && !part.joints.iter().any(|j| j.id == joint)
        {
            missing.push(format!("{instance} has no joint {joint}"));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
