//! The showcase's own graphs: the four compiled surfaces over the default
//! library. The library's graphs are tested where they live, in
//! `ashlar-material`; what is pinned here is what the showcase adds.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]
use std::collections::BTreeMap;

use ashlar_material::{
    Material, Period,
    bake::BakeRequest,
    ir::{Filter, Target},
    partition::{MAX_BOUND_TEXTURES, OutputSource, partition},
};
use ashlar_showcase::{library, materials};

const THREADS: Option<std::num::NonZeroUsize> = std::num::NonZeroUsize::new(4);

/// Every parameter the graph declares, live.
fn everything(material: &Material) -> Target {
    Target::Shader {
        live: material
            .graph()
            .params
            .iter()
            .map(|param| param.name.clone())
            .collect(),
    }
}

/// Nothing live at all.
fn nothing() -> Target {
    Target::Shader { live: Vec::new() }
}

#[test]
fn every_showcase_graph_validates_tiles_and_is_compiled() {
    let graphs = materials::graphs();
    graphs.check().expect("the showcase's graphs build");
    let built = graphs.build_all().expect("the showcase's graphs build");
    let own: Vec<&String> = built
        .keys()
        .filter(|key| key.starts_with("showcase:"))
        .collect();
    assert_eq!(own.len(), materials::compiled().len());
    for key in own {
        assert!(materials::compiled().contains(&key.as_str()), "{key}");
        let material = &built[key];
        assert!(
            matches!(material.period(), Period::Tiled { .. }),
            "{key} does not tile"
        );
        assert!(
            material.warnings().is_empty(),
            "{key}: {:?}",
            material.warnings()
        );
        let lattice = material.finest_lattice();
        assert!(lattice[0] <= 512 && lattice[1] <= 512, "{key}: {lattice:?}");
    }
    // A light strip is forty-five millimetres of flat acrylic, so it binds no
    // height; the wet concrete is the library's cast panel and keeps its relief.
    assert!(built["showcase:strip"].output_port("height").is_none());
    assert!(
        built["showcase:concrete-wet"]
            .output_port("height")
            .is_some()
    );
}

#[test]
fn every_definition_names_a_graph_the_library_holds() {
    let graphs = materials::graphs();
    for (key, definition) in library::materials().materials {
        if let Some(graph) = definition.surface.graph() {
            assert!(graphs.get(graph).is_some(), "{key} names {graph}");
        }
    }
}

/// The tableware's glaze crazes in cells of millimetres, not centimetres: the glazed-ceramic
/// graph lays sixteen Voronoi cells across its tile, so a tile over 0.16 m makes cells over
/// a centimetre, and a cup eight centimetres across reads as crazy paving.
#[test]
fn the_earthenware_glaze_crazes_finer_than_a_centimetre() {
    let library = library::materials();
    let earthenware = &library.materials["showcase:earthenware"];
    let cell = earthenware.tile_metres[0] / 16.0;
    assert!(cell < 0.01, "a crazing cell {cell} m across");
    assert_eq!(earthenware.tile_metres[0], earthenware.tile_metres[1]);
}

/// The one graph the showcase ships that asks the world a question, and what it
/// costs to ask it.
///
/// Three claims, and each is a different half of why `showcase:brick-weathered`
/// is in [`materials::compiled`]. It **cannot**
/// be baked, because a bake refuses a world-space input by path rather than
/// folding it to zero. It **does** partition, at the resolution the adapter
/// compiles a `Surface::Shader` at by default, inside the eight bound images one
/// Bevy material extension declares. And its live `wet` survives the split: the
/// whole reason `weathering:moisture` is the compound to reach for when the
/// weather moves is that every filter in it is pointwise, so nothing the live
/// value reaches has to become a plane and `frozen` stays empty.
///
/// The counts are asserted as bounds rather than as equalities. An exact op
/// count is a golden hash without the value of one — it fails on any
/// improvement to the lowering — while "it fits in the bind group" and "nothing
/// froze" are the properties a wall actually depends on. The measured numbers of
/// the day are in the graph's own doc comment, which is where a reader wanting
/// them will look.
#[test]
fn the_weathered_brick_refuses_a_bake_partitions_and_freezes_nothing() {
    let graphs = materials::graphs();
    let key = "showcase:brick-weathered";
    let material = graphs.build(key).expect("the weathered brick builds");

    // A world normal is not a field over UV, and the bake says so at the node.
    let refusal = ashlar_material::bake::bake(&BakeRequest {
        graph: graphs.get(key).expect("the showcase ships its graphs"),
        library: &graphs,
        params: &BTreeMap::new(),
        resolution: 512,
        mips: false,
        threads: THREADS,
    })
    .expect_err("a world mask cannot be baked");
    let refusal = refusal.to_string();
    assert!(
        refusal.contains("nodes[upward]") && refusal.contains("world normal"),
        "the refusal should name the WorldMask node: {refusal}"
    );

    let split =
        ashlar_material::partition::partition(&material, &Target::shader_for(&material), 512)
            .expect("the weathered brick partitions");
    let report = split.report();
    assert!(
        !split.is_static(),
        "a graph with a live parameter and a world mask is not static: {report}"
    );
    assert_eq!(split.live(), ["wet"], "{report}");
    assert!(
        report.frozen.is_empty(),
        "moisture is pointwise throughout, so a live `wet` freezes nothing: {report}"
    );
    assert_eq!(report.params, 1, "one uniform: {report}");
    assert!(
        split.images() <= 8,
        "one Bevy material extension declares eight texture and sampler pairs: {report}"
    );
    // The height is the brick's own and so is a bound plane, which is what
    // leaves the derived normal static — and a static normal map is what carries
    // the footprint coherence a compiled roughness widens with.
    assert_eq!(report.taps, 0, "{report}");
    assert!(
        report.widens,
        "the roughness should widen with distance the way the baked brick's does: {report}"
    );
    assert!(
        matches!(material.period(), Period::Tiled { .. }) && material.warnings().is_empty(),
        "{key} does not tile cleanly: {:?}",
        material.warnings()
    );
}

#[test]
fn the_light_strip_is_a_pulse_over_bound_textures_whatever_is_live() {
    // The one shipped graph that cannot be baked, and the reason a fragment is
    // worth compiling at all. Its parameter is the pulse *rate*, which is a
    // decision about what the light is rather than something that moves, so it
    // folds; what is left runtime is the clock and the handful of instructions
    // between it and the emissive slot, over a diffuser that is entirely
    // static. That is true whether or not the rate is live, which is the point:
    // nothing about `Time` is a parameter, so nothing a parameter does can
    // remove it.
    let library = materials::graphs();
    let material = &library.build_all().unwrap()["showcase:strip"];
    for target in [nothing(), everything(material)] {
        let split = partition(material, &target, 512).unwrap();
        let report = split.report();
        assert_ne!(
            report.verdict, "no live inputs: bake this",
            "a clock is a live input: {report}"
        );
        // The emissive is the only slot the clock reaches; everything else the
        // graph binds is a texture read.
        assert!(
            split
                .output("emissive")
                .is_some_and(OutputSource::is_runtime),
            "{report}"
        );
        for port in ["base_color", "roughness"] {
            assert!(
                split
                    .output(port)
                    .is_some_and(|source| !source.is_runtime()),
                "{port} moved into the fragment: {report}"
            );
        }
        // A sine, a multiply into radians, a scale, an add and a multiply into
        // the bound emissive, plus the clock itself. Small enough to write down
        // is the claim; the exact number is the emitter's business.
        assert!(report.ops > 0 && report.ops <= 16, "{report}");
        assert!(report.textures <= 4, "{report}");
        // No height, so no derived normal and no plane for one.
        assert!(split.output("normal").is_none(), "{report}");
        assert!(report.taps == 0, "{report}");
    }
}

#[test]
fn the_wet_concrete_gates_its_wetness_on_the_world_and_cannot_be_baked() {
    // Another graph a texture cannot hold. It instances `library:formed-concrete` — and multiplies its live `wetness` by two world
    // masks: which way the face points, and how high it stands. So the same
    // material is wet on a coping and dry on the wall under it, which was a
    // slot somebody bound by hand until now.
    let library = materials::graphs();
    let material = &library.build_all().unwrap()["showcase:concrete-wet"];

    // A bake refuses it, by node path, and says what to do instead.
    let error = ashlar_material::ir::lower(material, Target::Bake)
        .expect_err("a world-space graph is not a texture");
    assert!(error.path.starts_with("nodes["), "{error}");
    assert!(error.reason.contains("Shader surface"), "{error}");

    let split = partition(material, &nothing(), 512).unwrap();
    let report = split.report();
    assert_eq!(split.live(), ["wetness"], "{report}");
    assert!(split.frozen().is_empty(), "{report}");
    // The two slots water changes are computed; the three it does not are
    // texture reads straight into their PBR slots, exactly as they were when
    // the wetness was ungated.
    for port in ["base_color", "roughness"] {
        assert!(
            split.output(port).is_some_and(OutputSource::is_runtime),
            "{port} is what the water changes: {report}"
        );
    }
    for port in ["occlusion", "height", "normal"] {
        assert!(
            matches!(split.output(port), Some(OutputSource::Texture(_))),
            "{port} moved into the fragment: {report}"
        );
    }
    // The relief survives the indirection: the normal is a bound map derived
    // from the height the subgraph handed up, not a flat mesh normal.
    assert!(
        split
            .textures()
            .iter()
            .any(|texture| matches!(texture.filter, Filter::Normal { .. })),
        "the wet concrete lost the normal its dry twin has"
    );
    assert!(report.textures <= MAX_BOUND_TEXTURES, "{report}");
    // Twenty-five instructions where the ungated wetness was eleven: the two
    // masks are a lane, a ramp and their edges each, and the gate is one more
    // multiply into the uniform. Everything above them — four noises, the pore
    // mask, the panel joint, the sRGB decode and a horizon march — is still on
    // the static side, in the seven bound textures.
    assert!(report.ops > 0 && report.ops <= 32, "{report}");
}

/// One extra of a library graph, as a float the interpreter answers at any UV.
fn probe(key: &str, extra: &str) -> impl Fn([f32; 2]) -> f32 {
    use ashlar_material::{
        MaterialGraph, PbrOutput, SurfaceOutput,
        interp::{Inputs, Interpreter},
        ir::lower,
        nodes::Subgraph,
    };
    let library = materials::graphs();
    let graph = MaterialGraph::builder("test:unit-probe")
        .node(
            "field",
            Subgraph::new(key).output(SurfaceOutput::Extra(extra.into())),
        )
        .output(PbrOutput::new().roughness("field"))
        .build_in(&library)
        .unwrap();
    let ir = lower(&graph, Target::Bake).unwrap();
    move |uv| {
        let root = ir.root("roughness").unwrap();
        Interpreter::new(&ir)
            .eval_float(uv, &Inputs::default(), root)
            .unwrap()
    }
}

/// One extra of a library graph, baked at 512 and read at the nearest texel:
/// what [`probe`] answers for a graph whose extra reads a neighbourhood.
fn baked(key: &str, extra: &str) -> impl Fn([f32; 2]) -> f32 {
    use ashlar_material::{
        MaterialGraph, PbrOutput, SurfaceOutput, bake::rasterise, nodes::Subgraph,
    };
    const RESOLUTION: u16 = 512;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a coordinate wrapped into 0..1, times the resolution, is a texel index"
    )]
    fn texel(t: f32) -> usize {
        let scaled = (t.rem_euclid(1.0) * f32::from(RESOLUTION)).floor();
        usize::from(scaled as u16).min(usize::from(RESOLUTION) - 1)
    }
    let library = materials::graphs();
    let graph = MaterialGraph::builder("test:unit-probe")
        .node(
            "field",
            Subgraph::new(key).output(SurfaceOutput::Extra(extra.into())),
        )
        .output(PbrOutput::new().roughness("field"))
        .into_graph();
    let plane = rasterise(&BakeRequest {
        graph: &graph,
        library: &library,
        params: &BTreeMap::new(),
        resolution: u32::from(RESOLUTION),
        mips: false,
        threads: std::num::NonZeroUsize::new(3),
    })
    .unwrap()
    .0
    .roughness;
    move |[u, v]: [f32; 2]| plane[texel(v) * usize::from(RESOLUTION) + texel(u)]
}

/// How many units a line across the whole repeat crosses, counted as changes
/// of the unit's identity, averaged over a few lines. The first coordinate is
/// along `u`, the second along `v`.
fn units_per_repeat(field: &impl Fn([f32; 2]) -> f32) -> [f32; 2] {
    const SAMPLES: u16 = 512;
    let lines = [0.11_f32, 0.37, 0.62, 0.89];
    let count = |along_u: bool| {
        let mut total = 0.0;
        for &across in &lines {
            let at = |i: u16| {
                let t = f32::from(i) / f32::from(SAMPLES);
                field(if along_u { [t, across] } else { [across, t] })
            };
            let changes = (0..SAMPLES)
                .filter(|&i| (at(i) - at((i + 1) % SAMPLES)).abs() > 1e-4)
                .count();
            total += f32::from(u16::try_from(changes).unwrap());
        }
        total / 4.0
    };
    [count(true), count(false)]
}

/// The unit materials are laid at the size of the thing they draw.
///
/// What is measured is the material as a wall wears it: the definition's own
/// repeat in metres, divided by how many units a line across one repeat
/// crosses in the graph. The ranges are the real ones: ashlar courses of 0.2
/// to 0.35 m and blocks under 0.8 m; bricks in courses of 65 to 95 mm (a
/// brick and its joint) and 0.1 to 0.3 m long on average; plain clay or
/// barrel tiles 0.15 to 0.25 m wide in 0.2 to 0.3 m courses; pantiles 0.2
/// to 0.3 m wide with 0.25 to 0.4 m showing; slates 0.15 to
/// 0.3 m; paving and cladding slabs 0.3 to 0.7 m; and cobbles or setts
/// 0.1 to 0.3 m.
#[test]
fn unit_materials_are_laid_at_real_size() {
    use std::fmt::Write as _;
    let definitions = library::materials();
    // (definition, graph whose units are counted, the unit's identity,
    // (min, max) metres along u, (min, max) metres along v)
    let cases: [(&str, &str, &str, (f32, f32), (f32, f32)); 8] = [
        (
            "library:ashlar-blocks",
            "library:ashlar-blocks",
            "unit_id",
            (0.35, 0.8),
            (0.2, 0.35),
        ),
        (
            "showcase:gothic-ashlar",
            "library:ashlar-blocks",
            "unit_id",
            (0.35, 0.9),
            (0.2, 0.4),
        ),
        (
            "library:stone-cladding",
            "library:stone-cladding",
            "unit_id",
            (0.3, 0.7),
            (0.25, 0.7),
        ),
        (
            "library:paving-slabs",
            "library:paving-slabs",
            "unit_id",
            (0.3, 0.7),
            (0.3, 0.7),
        ),
        (
            "library:clay-roof-tiles",
            "layouts:lapped-courses",
            "unit_id",
            (0.15, 0.25),
            (0.2, 0.3),
        ),
        (
            "library:pantiles",
            "library:pantiles",
            "unit_id",
            (0.2, 0.3),
            (0.25, 0.4),
        ),
        (
            "library:brick",
            "library:brick",
            "brick_id",
            (0.1, 0.3),
            (0.065, 0.095),
        ),
        (
            "library:soi-cobblestone",
            "library:soi-cobblestone",
            "stone_id",
            (0.1, 0.3),
            (0.1, 0.3),
        ),
    ];
    let mut report = String::new();
    let mut wrong = Vec::new();
    for (key, graph, extra, along_u, along_v) in cases {
        let [tile_u, tile_v] = definitions.materials[key].tile_metres;
        let [units_u, units_v] = units_per_repeat(&baked(graph, extra));
        let size = [tile_u / units_u, tile_v / units_v];
        writeln!(
            report,
            "{key}: {:.3} x {:.3} m ({units_u} x {units_v} over {tile_u} x {tile_v} m)",
            size[0], size[1]
        )
        .unwrap();
        if !(along_u.0..=along_u.1).contains(&size[0])
            || !(along_v.0..=along_v.1).contains(&size[1])
        {
            wrong.push(key);
        }
    }
    // Slates overlap, so a line crosses each one twice and an identity count
    // says nothing; the graph splats eight to a repeat each way.
    for key in ["library:roof-scales", "showcase:roof-scales"] {
        let slate = definitions.materials[key]
            .tile_metres
            .map(|tile| tile / 8.0);
        writeln!(report, "{key}: {:.3} x {:.3} m (8 x 8)", slate[0], slate[1]).unwrap();
        if !slate.iter().all(|size| (0.15..=0.3).contains(size)) {
            wrong.push(key);
        }
    }
    println!("{report}");
    assert!(wrong.is_empty(), "not at real size: {wrong:?}\n{report}");
}

/// The coursed ashlar's moved joints still close at both seams: every line is
/// moved by a hash of its index wrapped into the repeat, so the line one
/// repeat away moves with it.
#[test]
fn the_coursed_ashlar_closes_at_both_seams() {
    for extra in ["unit_id", "mask", "joint_depth"] {
        let field = probe("library:ashlar-blocks", extra);
        for along in [0.03, 0.17, 0.43, 0.61, 0.79, 0.97] {
            for (a, b) in [([0.0, along], [1.0, along]), ([along, 0.0], [along, 1.0])] {
                assert!(
                    (field(a) - field(b)).abs() < 1e-4,
                    "{extra} differs across the seam at {a:?} and {b:?}"
                );
            }
        }
    }
}

/// The coursed ashlar's moved head joints still break bond: every perpend
/// laps the ones in the courses above and below by at least 0.1 m, a fifth of
/// a block, so no joint runs straight through two courses, and every block is
/// 0.35 to 0.65 m long. Read along the middle of each nominal course, which
/// the bed joints' moves never leave, at 2 mm a sample.
#[test]
fn the_coursed_ashlar_laps_every_head_joint() {
    const ROWS: u16 = 8;
    const SAMPLES: u16 = 1000;
    let field = probe("library:ashlar-blocks", "unit_id");
    let tile = library::materials().materials["library:ashlar-blocks"].tile_metres[0];
    let metres = |i: u16| f32::from(i) / f32::from(SAMPLES) * tile;
    // Where the identity changes along each course, in metres from the seam.
    let joints: Vec<Vec<f32>> = (0..ROWS)
        .map(|row| {
            let v = (f32::from(row) + 0.5) / f32::from(ROWS);
            let at = |i: u16| field([f32::from(i % SAMPLES) / f32::from(SAMPLES), v]);
            (0..SAMPLES)
                .filter(|&i| (at(i) - at(i + 1)).abs() > 1e-4)
                .map(|i| metres(i) + 0.5 * tile / f32::from(SAMPLES))
                .collect()
        })
        .collect();
    let wrapped = |a: f32, b: f32| {
        let d = (a - b).rem_euclid(tile);
        d.min(tile - d)
    };
    let mut report = Vec::new();
    for (row, course) in joints.iter().enumerate() {
        assert_eq!(course.len(), 4, "course {row} lays {} blocks", course.len());
        let above = &joints[(row + 1) % joints.len()];
        for &joint in course {
            let lap = above
                .iter()
                .map(|&other| wrapped(joint, other))
                .fold(f32::INFINITY, f32::min);
            if lap < 0.1 {
                report.push(format!(
                    "course {row}: joint at {joint:.3} m laps by {lap:.3} m"
                ));
            }
        }
        for (k, &joint) in course.iter().enumerate() {
            let next = course[(k + 1) % course.len()];
            let length = (next - joint).rem_euclid(tile);
            if !(0.35 - 0.005..=0.65 + 0.005).contains(&length) {
                report.push(format!(
                    "course {row}: block at {joint:.3} m is {length:.3} m long"
                ));
            }
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n"));
}
