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

/// Unique triangles the whole cottage may carry at full detail, interiors
/// and furniture included: about a quarter over what it carries.
const BUDGET: usize = 40_000;
/// Triangles the far level of detail may carry, beyond 250 m: the shell,
/// roof and chimney, and the posts, plates, braces and infill panels that
/// keep the frame's pattern. About 15 % over what it carries.
const FAR_BUDGET: usize = 4_200;

/// Every undirected edge of an unwelded mesh appears exactly twice, in
/// opposite directions, once its end points are quantised.
fn closed(mesh: &TriangleMesh) -> bool {
    let mut mesh = mesh.clone();
    mesh.unweld();
    let key = |p: DVec3| {
        #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
        let q = |v: f64| (v * 1e5).round() as i64;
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
        for element in elements {
            let count = element.mesh.triangle_count();
            // A cut batch is half of a split element, and so open.
            if !element.is_cut {
                assert!(
                    closed(&element.mesh),
                    "{part}/{} is not a closed solid",
                    element.id
                );
            }
            unique += count;
            by_part.push((count, format!("{part}/{}", element.id)));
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
