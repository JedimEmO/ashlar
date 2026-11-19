//! Ivy grown over the showcase's buildings conforms to them: it keeps out of
//! every opening and room, keeps its stand-off from every face, is never
//! inside the building, and still grows. One test per building, so they can
//! run apart.
use ashlar::MeshedBuilding;
use ashlar::prop::Prop;
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_organic::ivy::{LEAF_CLEARANCE, grow_stems};
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};
use ashlar_showcase::{Scene, building, ivy, keep};
use glam::DVec3;

/// The six axis directions the inside test casts along.
const AXES: [DVec3; 6] = [
    DVec3::X,
    DVec3::NEG_X,
    DVec3::Y,
    DVec3::NEG_Y,
    DVec3::Z,
    DVec3::NEG_Z,
];

/// Whether `point` is inside the host: the first face met along at least five
/// of the six axis rays is a back face. One ray may leave through a gap in an
/// open surface, or glance off a seam, so five is the vote.
fn inside(host: &IvyHost, point: DVec3) -> bool {
    AXES.iter()
        .filter(|&&dir| {
            host.hit(point, dir, 30.0)
                .is_some_and(|(_, normal)| normal.dot(dir) > 0.0)
        })
        .count()
        >= 5
}

/// Mesh `building`, grow the spec `spec_for` makes from its host over it,
/// hold the ivy to every rule of the conformance tests, and return it.
fn conforms(
    what: &str,
    building: &ashlar::Building,
    spec_for: impl FnOnce(&IvyHost) -> IvySpec,
    more_keep_outs_than: Option<usize>,
) -> Prop {
    let meshed: MeshedBuilding =
        mesh_building(building, &ManifoldMesher::default()).expect("the building meshes");
    let host = IvyHost::from_meshed(&meshed);
    let spec = spec_for(&host);

    let declared = meshed.portals().len() + meshed.building.rooms().len();
    let keep_outs = host.keep_out().len();
    assert!(
        keep_outs >= declared,
        "{what}: {keep_outs} keep-outs for {declared} portals and rooms"
    );
    if let Some(least) = more_keep_outs_than {
        assert!(keep_outs > least, "{what}: only {keep_outs} keep-outs");
    }

    let started = std::time::Instant::now();
    let stems = grow_stems(&spec, &host).expect("the ivy grows");
    let ivy: Prop = grow_ivy(&spec, &host).expect("the ivy cooks");
    let elapsed = started.elapsed();
    let top = stems
        .stems
        .iter()
        .flat_map(|stem| &stem.nodes)
        .map(|node| node.surface.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let stats = &stems.stats;
    println!(
        "{what}: {} roots, {} keep-outs, {:.2} stem m in {} stems, top {:.2} m above the lowest root; \
         stopped by keep-out {}, height {}, miss {}, blocked {}, budget {}; \
         triangles {:?}; grow and cook {:.2?}",
        spec.roots.len(),
        keep_outs,
        stats.stem_metres,
        stems.stems.len(),
        top - stems.lowest_root,
        stats.stopped_by_keep_out,
        stats.stopped_by_height,
        stats.stopped_by_miss,
        stats.stopped_by_blocked,
        stats.stopped_by_budget,
        ivy.triangles(),
        elapsed,
    );

    let mut failures = Vec::new();
    for (level_index, level) in ivy.levels.iter().enumerate() {
        for piece in &level.pieces {
            let leaves = piece.material == spec.leaf_material;
            let least = if leaves {
                LEAF_CLEARANCE - 0.001
            } else {
                0.004
            };
            for &v in &piece.mesh.positions {
                let kind = if leaves { "leaf" } else { "stem" };
                if host.keep_out().iter().any(|keep| keep.contains(v)) {
                    failures.push(format!(
                        "level {level_index}: {kind} vertex {v:?} in a keep-out"
                    ));
                }
                let clearance = host.clearance(v, 0.02);
                if clearance < least {
                    failures.push(format!(
                        "level {level_index}: {kind} vertex {v:?} {clearance:.4} m from the host"
                    ));
                }
                if inside(&host, v) {
                    failures.push(format!(
                        "level {level_index}: {kind} vertex {v:?} inside the host"
                    ));
                }
            }
        }
    }
    let shown: Vec<&String> = failures.iter().take(12).collect();
    assert!(
        failures.is_empty(),
        "{what}: {} failures, the first {shown:#?}",
        failures.len()
    );

    assert!(
        stats.stem_metres >= 0.5 * spec.max_stem_metres,
        "{what}: grew {:.2} of {} stem metres",
        stats.stem_metres,
        spec.max_stem_metres
    );
    assert!(
        top - stems.lowest_root >= 3.0,
        "{what}: the top is {:.2} m above the lowest root",
        top - stems.lowest_root
    );
    ivy
}

/// Ivy for a building with no roots of its own: three roots along its front,
/// 24 stem metres.
fn front_ivy(host: &IvyHost) -> IvySpec {
    let mut spec = IvySpec::climbing("test:ivy", 7, ivy::front_roots(host, 3));
    spec.max_stem_metres = 24.0;
    spec
}

#[test]
fn ivy_conforms_to_the_stone_keep() {
    let carved = keep::carved().expect("the carved keep builds");
    let ivy = conforms("stone keep", &carved, |_| ivy::keep_ivy_spec(), Some(5));
    // The coarse levels coarsen on a real building too, not only on a flat
    // wall: a stem that zig-zags in an inner corner keeps nearly every node.
    let tris = ivy.triangles();
    assert!(tris[1] * 2 <= tris[0], "level 1 {tris:?}");
    assert!(tris[2] * 100 <= tris[0] * 15, "level 2 {tris:?}");
}

/// The keep carries ivy over more of it than its first three roots gave: at
/// least 70 stem metres from at least six roots, still conforming.
#[test]
fn the_keep_carries_more_ivy() {
    let spec = ivy::keep_ivy_spec();
    assert!(spec.roots.len() >= 6, "{} roots", spec.roots.len());
    let carved = keep::carved().expect("the carved keep builds");
    let meshed = mesh_building(&carved, &ManifoldMesher::default()).expect("the keep meshes");
    let stems = grow_stems(&spec, &IvyHost::from_meshed(&meshed)).expect("the ivy grows");
    assert!(
        stems.stats.stem_metres >= 70.0,
        "the keep's ivy grows {:.1} stem metres",
        stems.stats.stem_metres
    );
}

#[test]
fn ivy_conforms_to_the_timber_cottage() {
    let cottage = building(Scene::TimberCottage).expect("the cottage builds");
    conforms("timber cottage", &cottage, front_ivy, None);
}

#[test]
fn ivy_conforms_to_the_villa() {
    let villa = building(Scene::Villa).expect("the villa builds");
    conforms("villa", &villa, front_ivy, None);
}

#[test]
fn ivy_conforms_to_the_stone_bridge() {
    let bridge = building(Scene::StoneBridge).expect("the bridge builds");
    conforms("stone bridge", &bridge, front_ivy, None);
}
