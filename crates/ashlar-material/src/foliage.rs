//! Alpha-cutout botanical foliage sprig and bough graphs (`foliage:*`).
//!
//! Unlike continuous wall or ground materials in [`crate::stdlib`], a tree or
//! shrub canopy card maps `[0, 1]^2` UV to one complete self-contained woody
//! twig bearing overlapping pointed leaves or evergreen needle fans, surrounded
//! by zero opacity (`opacity == 0`) along every border so card silhouettes show
//! individual leaves and needles rather than rectangular polygons.
//!
//! Delivered as `Surface::Graph` (or exported `Surface::Files` with ADR 0007
//! coverage-preserving mip chains and opacity-weighted colour filtering) paired
//! with `Alpha::Mask`, `double_sided: true`, and `diffuse_transmission`.

use ashlar_surface::{
    Alpha, AntiTiling, Bake, MaterialDefinition, MaterialLibrary, ParamValue, SmartProfile, Surface,
};

use crate::{
    BlendMode, Channel, Input, MaterialGraph, MaterialGraphBuilder, MaterialGraphLibrary, MathOp,
    Param, PbrOutput,
    nodes::{Blend, Clamp, Colorize, Decompose, Levels, Math, Mix, Noise, OcclusionFromHeight, Uv},
};

fn m(op: MathOp, a: impl Into<Input>, b: impl Into<Input>) -> Math {
    Math::new(op, a, b)
}

/// Append a tapered woody stem segment `(x0, y0) -> (x1, y1)` over warped card
/// coordinates `("wu", "wv")`, updating `"twig_mask"` and `"twig_height"`.
fn add_twig(
    g: MaterialGraphBuilder,
    idx: usize,
    start: [f32; 2],
    end: [f32; 2],
    radii: [f32; 2],
) -> MaterialGraphBuilder {
    use MathOp::{Add, Max, Mul, Sqrt, Sub};
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let len_sq = (dx * dx + dy * dy).max(1e-6);
    let inv_len_sq = 1.0 / len_sq;

    let t_id = format!("tw{idx}_t");
    let proj_u = format!("tw{idx}_px");
    let proj_v = format!("tw{idx}_py");
    let dist_id = format!("tw{idx}_d");
    let rad_id = format!("tw{idx}_r");
    let mask_id = format!("tw{idx}_m");
    let h_id = format!("tw{idx}_h");
    let next_m = format!("tw{idx}_acc_m");
    let next_h = format!("tw{idx}_acc_h");

    let g = g
        .node(
            &t_id,
            Clamp::new(m(
                Mul,
                m(
                    Add,
                    m(Mul, m(Sub, "wu", start[0]), dx),
                    m(Mul, m(Sub, "wv", start[1]), dy),
                ),
                inv_len_sq,
            ))
            .range(0.0, 1.0),
        )
        .node(&proj_u, m(Sub, "wu", m(Add, start[0], m(Mul, &t_id, dx))))
        .node(&proj_v, m(Sub, "wv", m(Add, start[1], m(Mul, &t_id, dy))))
        .node(
            &dist_id,
            Math::unary(
                Sqrt,
                m(Add, m(Mul, &proj_u, &proj_u), m(Mul, &proj_v, &proj_v)),
            ),
        )
        .node(&rad_id, Mix::new(radii[0], radii[1], &t_id))
        .node(
            &mask_id,
            Levels::new(m(Sub, &rad_id, &dist_id))
                .in_range(0.0, 0.004)
                .out_range(0.0, 1.0),
        )
        .node(
            &h_id,
            m(
                Mul,
                &mask_id,
                Levels::new(m(Sub, &rad_id, &dist_id))
                    .in_range(0.0, radii[0].max(0.004))
                    .gamma(0.65)
                    .out_range(0.28, 0.56),
            ),
        );

    if idx == 0 {
        g.node("twig_m0", Levels::new(&mask_id))
            .node("twig_h0", Levels::new(&h_id))
    } else {
        let prev_m = if idx == 1 {
            "twig_m0".to_owned()
        } else {
            format!("tw{}_acc_m", idx - 1)
        };
        let prev_h = if idx == 1 {
            "twig_h0".to_owned()
        } else {
            format!("tw{}_acc_h", idx - 1)
        };
        g.node(&next_m, m(Max, prev_m, &mask_id))
            .node(&next_h, m(Max, prev_h, &h_id))
    }
}

struct LeafSpec {
    base: [f32; 2],
    angle_deg: f32,
    length: f32,
    half_width: f32,
    tone: f32,
    layer_lift: f32,
}

/// Append one pointed, serrated, herringbone-veined botanical leaf onto the
/// broadleaf sprig graph.
#[expect(
    clippy::too_many_lines,
    reason = "single botanical leaf SDF + serrated margin + herringbone vein subgraph"
)]
fn add_leaf(g: MaterialGraphBuilder, idx: usize, spec: &LeafSpec) -> MaterialGraphBuilder {
    use MathOp::{Abs, Add, Fract, Max, Mul, Sin, Sub};
    let rad = spec.angle_deg.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let inv_len = 1.0 / spec.length.max(1e-4);

    let off_u = format!("lf{idx}_dx");
    let off_v = format!("lf{idx}_dy");
    let along_id = format!("lf{idx}_al");
    let across_id = format!("lf{idx}_ac");
    let t_id = format!("lf{idx}_t");
    let prof_id = format!("lf{idx}_pr");
    let lobe_id = format!("lf{idx}_lb");
    let reach_id = format!("lf{idx}_rc");
    let margin_id = format!("lf{idx}_mg");
    let mask_id = format!("lf{idx}_mk");
    let vein_id = format!("lf{idx}_vn");
    let h_id = format!("lf{idx}_h");

    let g = g
        .node(&off_u, m(Sub, "wu", spec.base[0]))
        .node(&off_v, m(Sub, "wv", spec.base[1]))
        .node(
            &along_id,
            m(Add, m(Mul, &off_u, cos_a), m(Mul, &off_v, sin_a)),
        )
        .node(
            &across_id,
            Math::unary(Abs, m(Sub, m(Mul, &off_v, cos_a), m(Mul, &off_u, sin_a))),
        )
        .node(
            &t_id,
            Clamp::new(m(Mul, &along_id, inv_len)).range(0.0, 1.0),
        )
        // Ovate-acuminate leaf silhouette: widest around t = 0.36, tapering to a sharp tip at t = 1.
        .node(
            &prof_id,
            Math::unary(Sin, m(Mul, Levels::new(&t_id).gamma(0.68), 0.5)),
        )
        // Subtle oak/beech margin lobes (5 lobes along leaf length).
        .node(
            &lobe_id,
            m(
                Add,
                1.0,
                m(
                    Mul,
                    0.11,
                    Math::unary(Sin, m(Add, m(Mul, &t_id, 4.5), spec.tone)),
                ),
            ),
        )
        .node(
            &reach_id,
            m(Mul, spec.half_width, m(Mul, &prof_id, &lobe_id)),
        )
        // Zero outside t in (0.002, 0.998) so stem/apex caps never bleed into an infinite strip.
        .node(
            &margin_id,
            m(
                Sub,
                &reach_id,
                m(
                    Add,
                    &across_id,
                    m(
                        Mul,
                        0.25,
                        m(
                            Add,
                            Levels::new(&along_id)
                                .in_range(-0.006, 0.0)
                                .out_range(1.0, 0.0),
                            Levels::new(&along_id)
                                .in_range(spec.length, spec.length + 0.006)
                                .out_range(0.0, 1.0),
                        ),
                    ),
                ),
            ),
        )
        .node(
            &mask_id,
            Levels::new(&margin_id)
                .in_range(0.0, 0.007)
                .out_range(0.0, 1.0),
        )
        // Midrib + angled herringbone secondary veins for crisp per-leaf normal & colour detail.
        .node(
            &vein_id,
            m(
                Max,
                Levels::new(&across_id)
                    .in_range(0.0, spec.half_width * 0.14)
                    .out_range(1.0, 0.0),
                m(
                    Mul,
                    0.55,
                    Levels::new(Math::unary(
                        Abs,
                        m(
                            Sub,
                            Math::unary(Fract, m(Sub, m(Mul, &t_id, 6.0), m(Mul, &across_id, 9.5))),
                            0.5,
                        ),
                    ))
                    .in_range(0.0, 0.11)
                    .out_range(1.0, 0.0),
                ),
            ),
        )
        .node(
            &h_id,
            m(
                Mul,
                &mask_id,
                m(
                    Sub,
                    m(
                        Add,
                        spec.layer_lift,
                        Levels::new(&margin_id)
                            .in_range(0.0, spec.half_width.max(0.02))
                            .gamma(0.55)
                            .out_range(0.0, 0.24),
                    ),
                    m(Mul, &vein_id, 0.055),
                ),
            ),
        );

    let next_m = format!("lf{idx}_acc_m");
    let next_h = format!("lf{idx}_acc_h");
    let next_t = format!("lf{idx}_acc_t");
    let next_v = format!("lf{idx}_acc_v");

    let leaf_shade = m(
        Add,
        spec.tone,
        m(Add, m(Mul, &t_id, 0.22), m(Mul, &vein_id, 0.14)),
    );

    if idx == 0 {
        g.node(&next_m, Levels::new(&mask_id))
            .node(&next_h, Levels::new(&h_id))
            .node(&next_t, leaf_shade)
            .node(&next_v, Levels::new(&vein_id))
    } else {
        let pm = format!("lf{}_acc_m", idx - 1);
        let ph = format!("lf{}_acc_h", idx - 1);
        let pt = format!("lf{}_acc_t", idx - 1);
        let pv = format!("lf{}_acc_v", idx - 1);
        g.node(&next_m, m(Max, &pm, &mask_id))
            .node(&next_h, Mix::new(&ph, &h_id, &mask_id))
            .node(&next_t, Mix::new(&pt, leaf_shade, &mask_id))
            .node(&next_v, Mix::new(&pv, &vein_id, &mask_id))
    }
}

/// Self-contained alpha-cutout deciduous branchlet (`"foliage:broadleaf-sprig"`)
/// carrying a forked woody shoot and 15 overlapping veined leaves inside `[0, 1]^2`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "assembles the complete multi-leaf botanical sprig card graph"
)]
pub fn broadleaf_sprig() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let mut g = MaterialGraph::builder("foliage:broadleaf-sprig")
        .param(Param::color("foliage", [0.130, 0.227, 0.070]))
        .param(Param::float("autumn", 0.08).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), Channel::G))
        .node("wave_u", Noise::perlin().period(8).octaves(2).seed(1601))
        .node("wave_v", Noise::perlin().period(8).octaves(2).seed(1607))
        .node("cell_tex", Noise::value().period(128).octaves(2).seed(1613))
        .node("wu", m(Add, "raw_u", m(Mul, m(Sub, "wave_u", 0.5), 0.022)))
        .node("wv", m(Add, "raw_v", m(Mul, m(Sub, "wave_v", 0.5), 0.022)));

    // 5 tapered woody twig segments (main rachis + 4 alternating side shoots).
    let twigs = [
        ([0.50, 0.04], [0.50, 0.74], [0.014, 0.005]),
        ([0.50, 0.17], [0.27, 0.35], [0.010, 0.004]),
        ([0.50, 0.21], [0.73, 0.39], [0.010, 0.004]),
        ([0.50, 0.43], [0.29, 0.60], [0.009, 0.004]),
        ([0.50, 0.47], [0.71, 0.63], [0.009, 0.004]),
    ];
    for (idx, (s, e, r)) in twigs.iter().enumerate() {
        g = add_twig(g, idx, *s, *e, *r);
    }
    let last_twig_m = format!("tw{}_acc_m", twigs.len() - 1);
    let last_twig_h = format!("tw{}_acc_h", twigs.len() - 1);

    // 15 overlapping leaves radiating naturally from the side shoots and apex.
    let leaves = [
        // Lower-left sub-branch cluster
        LeafSpec {
            base: [0.40, 0.24],
            angle_deg: 158.0,
            length: 0.24,
            half_width: 0.088,
            tone: 0.18,
            layer_lift: 0.34,
        },
        LeafSpec {
            base: [0.33, 0.30],
            angle_deg: 126.0,
            length: 0.25,
            half_width: 0.092,
            tone: 0.36,
            layer_lift: 0.40,
        },
        LeafSpec {
            base: [0.27, 0.34],
            angle_deg: 98.0,
            length: 0.23,
            half_width: 0.084,
            tone: 0.54,
            layer_lift: 0.46,
        },
        // Lower-right sub-branch cluster
        LeafSpec {
            base: [0.60, 0.27],
            angle_deg: 22.0,
            length: 0.24,
            half_width: 0.088,
            tone: 0.24,
            layer_lift: 0.36,
        },
        LeafSpec {
            base: [0.67, 0.33],
            angle_deg: 52.0,
            length: 0.25,
            half_width: 0.092,
            tone: 0.44,
            layer_lift: 0.42,
        },
        LeafSpec {
            base: [0.72, 0.38],
            angle_deg: 80.0,
            length: 0.23,
            half_width: 0.084,
            tone: 0.62,
            layer_lift: 0.48,
        },
        // Mid-stem filler leaves hiding interior gaps while keeping airy edges
        LeafSpec {
            base: [0.48, 0.34],
            angle_deg: 122.0,
            length: 0.24,
            half_width: 0.090,
            tone: 0.30,
            layer_lift: 0.50,
        },
        LeafSpec {
            base: [0.52, 0.37],
            angle_deg: 58.0,
            length: 0.24,
            half_width: 0.090,
            tone: 0.48,
            layer_lift: 0.52,
        },
        // Upper-left sub-branch cluster
        LeafSpec {
            base: [0.38, 0.52],
            angle_deg: 142.0,
            length: 0.24,
            half_width: 0.086,
            tone: 0.40,
            layer_lift: 0.55,
        },
        LeafSpec {
            base: [0.30, 0.58],
            angle_deg: 108.0,
            length: 0.25,
            half_width: 0.090,
            tone: 0.68,
            layer_lift: 0.60,
        },
        // Upper-right sub-branch cluster
        LeafSpec {
            base: [0.62, 0.55],
            angle_deg: 38.0,
            length: 0.24,
            half_width: 0.086,
            tone: 0.46,
            layer_lift: 0.56,
        },
        LeafSpec {
            base: [0.70, 0.61],
            angle_deg: 72.0,
            length: 0.25,
            half_width: 0.090,
            tone: 0.72,
            layer_lift: 0.62,
        },
        // Terminal crown triad at the shoot tip
        LeafSpec {
            base: [0.49, 0.66],
            angle_deg: 116.0,
            length: 0.24,
            half_width: 0.086,
            tone: 0.64,
            layer_lift: 0.66,
        },
        LeafSpec {
            base: [0.51, 0.66],
            angle_deg: 64.0,
            length: 0.24,
            half_width: 0.086,
            tone: 0.74,
            layer_lift: 0.68,
        },
        LeafSpec {
            base: [0.50, 0.71],
            angle_deg: 90.0,
            length: 0.22,
            half_width: 0.082,
            tone: 0.82,
            layer_lift: 0.72,
        },
    ];
    for (idx, spec) in leaves.iter().enumerate() {
        g = add_leaf(g, idx, spec);
    }
    let last_lf_m = format!("lf{}_acc_m", leaves.len() - 1);
    let last_lf_h = format!("lf{}_acc_h", leaves.len() - 1);
    let last_lf_t = format!("lf{}_acc_t", leaves.len() - 1);
    let last_lf_v = format!("lf{}_acc_v", leaves.len() - 1);

    // Safe perimeter vignette so 100% of the outer 3% border has exact 0.0 opacity.
    g.node(
        "border_safe",
        m(
            Mul,
            m(
                Mul,
                Levels::new("raw_u").in_range(0.02, 0.05),
                Levels::new("raw_u")
                    .in_range(0.95, 0.98)
                    .out_range(1.0, 0.0),
            ),
            m(
                Mul,
                Levels::new("raw_v").in_range(0.015, 0.04),
                Levels::new("raw_v")
                    .in_range(0.96, 0.985)
                    .out_range(1.0, 0.0),
            ),
        ),
    )
    .node(
        "opacity",
        Clamp::new(m(Mul, m(Max, &last_twig_m, &last_lf_m), "border_safe")).range(0.0, 1.0),
    )
    .node(
        "height",
        Clamp::new(Mix::new(
            m(Max, 0.08, &last_twig_h),
            m(Add, &last_lf_h, m(Mul, "cell_tex", 0.03)),
            &last_lf_m,
        ))
        .range(0.04, 0.96),
    )
    .node(
        "leaf_palette",
        Blend::new(
            BlendMode::Multiply,
            Colorize::new(
                Clamp::new(m(
                    Add,
                    &last_lf_t,
                    m(
                        Add,
                        m(Mul, "cell_tex", 0.14),
                        m(Mul, Input::param("autumn"), 0.25),
                    ),
                ))
                .range(0.0, 1.0),
            )
            .gradient([
                (0.0, [0.42, 0.50, 0.34]),
                (0.45, [0.85, 0.94, 0.72]),
                (0.82, [1.18, 1.24, 0.86]),
                (1.0, [1.45, 1.22, 0.62]),
            ]),
            Input::param("foliage"),
        ),
    )
    .node(
        "veined_leaf",
        Mix::new("leaf_palette", [0.18, 0.28, 0.07], m(Mul, &last_lf_v, 0.32)),
    )
    // Fill transparent background with leaf colour too as defence-in-depth against edge bleed.
    .node(
        "base_color",
        Mix::new(
            Mix::new("veined_leaf", [0.13, 0.088, 0.052], &last_twig_m),
            "veined_leaf",
            &last_lf_m,
        ),
    )
    .node(
        "roughness",
        Mix::new(
            0.84,
            Levels::new("cell_tex").out_range(0.44, 0.64),
            &last_lf_m,
        ),
    )
    .node("phys_h", m(Mul, "height", 0.026))
    .node("ao", OcclusionFromHeight::new("phys_h").radius(0.016))
    .tile_metres([1.0, 1.0])
    .output(
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0)
            .occlusion("ao")
            .height("height")
            .normal_strength(0.026)
            .opacity("opacity"),
    )
    .into_graph()
}

struct PlumeSpec {
    start: [f32; 2],
    end: [f32; 2],
    half_width: f32,
    needle_freq: f32,
    tone: f32,
    lift: f32,
}

#[expect(
    clippy::too_many_lines,
    reason = "single evergreen needle-plume SDF + fascicle relief subgraph"
)]
fn add_needle_plume(g: MaterialGraphBuilder, idx: usize, spec: &PlumeSpec) -> MaterialGraphBuilder {
    use MathOp::{Abs, Add, Fract, Max, Mul, Sin, Sub};
    let dx = spec.end[0] - spec.start[0];
    let dy = spec.end[1] - spec.start[1];
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    let ux = dx / len;
    let uy = dy / len;

    let rel_u = format!("pl{idx}_rx");
    let rel_v = format!("pl{idx}_ry");
    let along_id = format!("pl{idx}_al");
    let across_id = format!("pl{idx}_ac");
    let t_id = format!("pl{idx}_t");
    let env_id = format!("pl{idx}_env");
    let ph_id = format!("pl{idx}_ph");
    let ndl_id = format!("pl{idx}_nd");
    let rch_id = format!("pl{idx}_rc");
    let m_id = format!("pl{idx}_mk");
    let h_id = format!("pl{idx}_h");
    let tip_id = format!("pl{idx}_tp");

    let g = g
        .node(&rel_u, m(Sub, "wu", spec.start[0]))
        .node(&rel_v, m(Sub, "wv", spec.start[1]))
        .node(&along_id, m(Add, m(Mul, &rel_u, ux), m(Mul, &rel_v, uy)))
        .node(
            &across_id,
            Math::unary(Abs, m(Sub, m(Mul, &rel_v, ux), m(Mul, &rel_u, uy))),
        )
        .node(
            &t_id,
            Clamp::new(m(Mul, &along_id, 1.0 / len)).range(0.0, 1.0),
        )
        // Feathery plume envelope, full in the middle and tapering toward shoot base & apex.
        .node(
            &env_id,
            m(
                Mul,
                spec.half_width,
                Math::unary(Sin, m(Mul, Levels::new(&t_id).gamma(0.62), 0.5)),
            ),
        )
        // Forward-swept conifer needle fascicles along `along - 0.68 * |across|`.
        .node(
            &ph_id,
            Math::unary(
                Fract,
                m(
                    Add,
                    m(
                        Mul,
                        m(Sub, &along_id, m(Mul, &across_id, 0.68)),
                        spec.needle_freq,
                    ),
                    m(Mul, "needle_jit", 0.32),
                ),
            ),
        )
        .node(
            &ndl_id,
            Invert::new(m(Mul, Math::unary(Abs, m(Sub, &ph_id, 0.5)), 2.0)),
        )
        // Individual needles extend past the inner core (`0.38..1.05 * env`) so needle tips cut out crisply!
        .node(
            &rch_id,
            m(
                Mul,
                &env_id,
                m(
                    Add,
                    0.34,
                    m(
                        Mul,
                        0.72,
                        m(
                            Mul,
                            Levels::new(&ndl_id).gamma(0.75),
                            m(Add, 0.72, m(Mul, "needle_jit", 0.35)),
                        ),
                    ),
                ),
            ),
        )
        .node(
            &m_id,
            m(
                Mul,
                Levels::new(m(Sub, &rch_id, &across_id))
                    .in_range(0.0, 0.0045)
                    .out_range(0.0, 1.0),
                m(
                    Mul,
                    Levels::new(&along_id).in_range(-0.005, 0.005),
                    Levels::new(&along_id)
                        .in_range(len - 0.004, len + 0.006)
                        .out_range(1.0, 0.0),
                ),
            ),
        )
        .node(
            &h_id,
            m(
                Mul,
                &m_id,
                m(
                    Add,
                    spec.lift,
                    m(
                        Add,
                        m(Mul, &ndl_id, 0.18),
                        Levels::new(m(Sub, &env_id, &across_id))
                            .in_range(0.0, spec.half_width.max(0.02))
                            .out_range(0.0, 0.14),
                    ),
                ),
            ),
        )
        .node(
            &tip_id,
            Clamp::new(m(
                Add,
                spec.tone,
                m(
                    Add,
                    m(Mul, &t_id, 0.35),
                    Levels::new(&across_id)
                        .in_range(0.0, spec.half_width.max(0.02))
                        .out_range(0.0, 0.35),
                ),
            ))
            .range(0.0, 1.0),
        );

    let next_m = format!("pl{idx}_acc_m");
    let next_h = format!("pl{idx}_acc_h");
    let next_t = format!("pl{idx}_acc_t");

    if idx == 0 {
        g.node(&next_m, Levels::new(&m_id))
            .node(&next_h, Levels::new(&h_id))
            .node(&next_t, Levels::new(&tip_id))
    } else {
        let pm = format!("pl{}_acc_m", idx - 1);
        let ph = format!("pl{}_acc_h", idx - 1);
        let pt = format!("pl{}_acc_t", idx - 1);
        g.node(&next_m, m(Max, &pm, &m_id))
            .node(&next_h, Mix::new(&ph, &h_id, &m_id))
            .node(&next_t, Mix::new(&pt, &tip_id, &m_id))
    }
}

use crate::nodes::Invert;

/// Self-contained alpha-cutout evergreen conifer bough (`"foliage:pine-bough"`)
/// with a resinous woody stem and 7 feathery pine/spruce needle sprays.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "assembles the complete evergreen conifer bough card graph"
)]
pub fn pine_bough() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let mut g = MaterialGraph::builder("foliage:pine-bough")
        .param(Param::color("needles", [0.080, 0.147, 0.062]))
        .param(Param::float("snow", 0.0).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), Channel::G))
        .node("wave_u", Noise::perlin().period(8).octaves(2).seed(1701))
        .node("wave_v", Noise::perlin().period(8).octaves(2).seed(1709))
        .node(
            "needle_jit",
            Noise::value().period(64).octaves(2).seed(1721),
        )
        .node("wu", m(Add, "raw_u", m(Mul, m(Sub, "wave_u", 0.5), 0.016)))
        .node("wv", m(Add, "raw_v", m(Mul, m(Sub, "wave_v", 0.5), 0.016)));

    // Central woody shoot + 6 angled side branchlets.
    let twigs = [
        ([0.50, 0.04], [0.50, 0.88], [0.015, 0.005]),
        ([0.50, 0.14], [0.17, 0.44], [0.010, 0.004]),
        ([0.50, 0.16], [0.83, 0.46], [0.010, 0.004]),
        ([0.50, 0.36], [0.21, 0.66], [0.009, 0.004]),
        ([0.50, 0.38], [0.79, 0.68], [0.009, 0.004]),
        ([0.50, 0.58], [0.30, 0.83], [0.008, 0.003]),
        ([0.50, 0.60], [0.70, 0.84], [0.008, 0.003]),
    ];
    for (idx, (s, e, r)) in twigs.iter().enumerate() {
        g = add_twig(g, idx, *s, *e, *r);
    }
    let last_twig_m = format!("tw{}_acc_m", twigs.len() - 1);
    let last_twig_h = format!("tw{}_acc_h", twigs.len() - 1);

    let plumes = [
        PlumeSpec {
            start: [0.50, 0.06],
            end: [0.22, 0.31],
            half_width: 0.090,
            needle_freq: 62.0,
            tone: 0.08,
            lift: 0.30,
        },
        PlumeSpec {
            start: [0.50, 0.07],
            end: [0.78, 0.32],
            half_width: 0.090,
            needle_freq: 62.0,
            tone: 0.10,
            lift: 0.32,
        },
        PlumeSpec {
            start: [0.50, 0.14],
            end: [0.14, 0.48],
            half_width: 0.100,
            needle_freq: 66.0,
            tone: 0.14,
            lift: 0.36,
        },
        PlumeSpec {
            start: [0.50, 0.16],
            end: [0.86, 0.50],
            half_width: 0.100,
            needle_freq: 66.0,
            tone: 0.18,
            lift: 0.38,
        },
        PlumeSpec {
            start: [0.50, 0.35],
            end: [0.18, 0.70],
            half_width: 0.096,
            needle_freq: 70.0,
            tone: 0.24,
            lift: 0.44,
        },
        PlumeSpec {
            start: [0.50, 0.37],
            end: [0.82, 0.72],
            half_width: 0.096,
            needle_freq: 70.0,
            tone: 0.28,
            lift: 0.46,
        },
        PlumeSpec {
            start: [0.50, 0.56],
            end: [0.27, 0.86],
            half_width: 0.090,
            needle_freq: 72.0,
            tone: 0.34,
            lift: 0.54,
        },
        PlumeSpec {
            start: [0.50, 0.58],
            end: [0.73, 0.87],
            half_width: 0.090,
            needle_freq: 72.0,
            tone: 0.38,
            lift: 0.56,
        },
        PlumeSpec {
            start: [0.50, 0.08],
            end: [0.50, 0.94],
            half_width: 0.106,
            needle_freq: 70.0,
            tone: 0.30,
            lift: 0.62,
        },
    ];
    for (idx, spec) in plumes.iter().enumerate() {
        g = add_needle_plume(g, idx, spec);
    }
    let last_pl_m = format!("pl{}_acc_m", plumes.len() - 1);
    let last_pl_h = format!("pl{}_acc_h", plumes.len() - 1);
    let last_pl_t = format!("pl{}_acc_t", plumes.len() - 1);

    g.node(
        "border_safe",
        m(
            Mul,
            m(
                Mul,
                Levels::new("raw_u").in_range(0.02, 0.05),
                Levels::new("raw_u")
                    .in_range(0.95, 0.98)
                    .out_range(1.0, 0.0),
            ),
            m(
                Mul,
                Levels::new("raw_v").in_range(0.015, 0.04),
                Levels::new("raw_v")
                    .in_range(0.955, 0.985)
                    .out_range(1.0, 0.0),
            ),
        ),
    )
    .node(
        "opacity",
        Clamp::new(m(Mul, m(Max, &last_twig_m, &last_pl_m), "border_safe")).range(0.0, 1.0),
    )
    .node(
        "snow_mask",
        m(
            Mul,
            Levels::new(m(Add, &last_pl_h, m(Mul, m(Sub, "wave_u", 0.5), 0.16)))
                .in_range(0.42, 0.56)
                .out_range(0.0, 1.0),
            Input::param("snow"),
        ),
    )
    .node(
        "height",
        Clamp::new(m(
            Add,
            Mix::new(m(Max, 0.08, &last_twig_h), &last_pl_h, &last_pl_m),
            m(Mul, "snow_mask", 0.12),
        ))
        .range(0.04, 0.96),
    )
    .node(
        "needle_color",
        Blend::new(
            BlendMode::Multiply,
            Colorize::new(&last_pl_t).gradient([
                (0.0, [0.36, 0.44, 0.38]),
                (0.50, [0.85, 0.94, 0.80]),
                (0.88, [1.22, 1.32, 0.92]),
                (1.0, [1.46, 1.54, 0.98]),
            ]),
            Input::param("needles"),
        ),
    )
    .node(
        "frosted_needle",
        Mix::new("needle_color", [0.46, 0.49, 0.54], "snow_mask"),
    )
    .node(
        "base_color",
        Mix::new(
            Mix::new("frosted_needle", [0.12, 0.075, 0.042], &last_twig_m),
            "frosted_needle",
            &last_pl_m,
        ),
    )
    .node(
        "roughness",
        Mix::new(
            0.86,
            Mix::new(remap_const("needle_jit", 0.48, 0.68), 0.42, "snow_mask"),
            &last_pl_m,
        ),
    )
    .node("phys_h", m(Mul, "height", 0.028))
    .node("ao", OcclusionFromHeight::new("phys_h").radius(0.015))
    .tile_metres([1.0, 1.0])
    .output(
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0)
            .occlusion("ao")
            .height("height")
            .normal_strength(0.028)
            .opacity("opacity"),
    )
    .into_graph()
}

/// Self-contained alpha-cutout woodland fern frond (`"foliage:fern-frond"`)
/// with a central green/brown rachis and 19 serrated pinnate leaflets tapering
/// gracefully to an acuminate frond tip inside `[0, 1]^2`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "assembles the complete pinnate woodland fern frond card graph"
)]
pub fn fern_frond() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let mut g = MaterialGraph::builder("foliage:fern-frond")
        .param(Param::color("fern", [0.150, 0.280, 0.085]))
        .param(Param::float("autumn", 0.06).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), Channel::G))
        .node("wave_u", Noise::perlin().period(8).octaves(2).seed(1741))
        .node("wave_v", Noise::perlin().period(8).octaves(2).seed(1747))
        .node("cell_tex", Noise::value().period(128).octaves(2).seed(1753))
        .node("wu", m(Add, "raw_u", m(Mul, m(Sub, "wave_u", 0.5), 0.014)))
        .node("wv", m(Add, "raw_v", m(Mul, m(Sub, "wave_v", 0.5), 0.014)));

    // Tapering central fern rachis from base `v = 0.04` to frond tip `v = 0.90`.
    g = add_twig(g, 0, [0.50, 0.04], [0.50, 0.90], [0.012, 0.003]);

    // 9 ascending pairs of pinnate leaflets + 1 pointed terminal pinna (19 total).
    let mut pinnae = Vec::with_capacity(19);
    for pair in 0..9_u32 {
        #[expect(clippy::cast_precision_loss, reason = "small 0..9 pinna index")]
        let pf = pair as f32 / 8.0;
        let v_base_l = 0.11 + 0.71 * pf;
        let v_base_r = 0.125 + 0.71 * pf;
        // Triangular-lanceolate fern envelope: widest near pair 1..2, tapering cleanly to apex!
        let env = (1.0 - 0.72 * pf.powf(1.15)) * (0.86 + 0.22 * (pf * 2.2).sin().max(0.0));
        let len = (0.37 * env).clamp(0.09, 0.37);
        let hw = (0.048 * (0.65 + 0.35 * env)).clamp(0.024, 0.052);
        let fwd_tilt = 22.0 + 26.0 * pf;
        pinnae.push(LeafSpec {
            base: [0.495, v_base_l],
            angle_deg: 180.0 - fwd_tilt,
            length: len,
            half_width: hw,
            tone: 0.16 + 0.54 * pf,
            layer_lift: 0.34 + 0.28 * pf,
        });
        pinnae.push(LeafSpec {
            base: [0.505, v_base_r],
            angle_deg: fwd_tilt,
            length: len,
            half_width: hw,
            tone: 0.20 + 0.54 * pf,
            layer_lift: 0.36 + 0.28 * pf,
        });
    }
    pinnae.push(LeafSpec {
        base: [0.50, 0.80],
        angle_deg: 90.0,
        length: 0.15,
        half_width: 0.036,
        tone: 0.80,
        layer_lift: 0.66,
    });

    for (idx, spec) in pinnae.iter().enumerate() {
        g = add_leaf(g, idx, spec);
    }
    let last_lf_m = format!("lf{}_acc_m", pinnae.len() - 1);
    let last_lf_h = format!("lf{}_acc_h", pinnae.len() - 1);
    let last_lf_t = format!("lf{}_acc_t", pinnae.len() - 1);
    let last_lf_v = format!("lf{}_acc_v", pinnae.len() - 1);

    g.node(
        "border_safe",
        m(
            Mul,
            m(
                Mul,
                Levels::new("raw_u").in_range(0.02, 0.05),
                Levels::new("raw_u")
                    .in_range(0.95, 0.98)
                    .out_range(1.0, 0.0),
            ),
            m(
                Mul,
                Levels::new("raw_v").in_range(0.015, 0.04),
                Levels::new("raw_v")
                    .in_range(0.955, 0.985)
                    .out_range(1.0, 0.0),
            ),
        ),
    )
    .node(
        "opacity",
        Clamp::new(m(Mul, m(Max, "twig_m0", &last_lf_m), "border_safe")).range(0.0, 1.0),
    )
    .node(
        "height",
        Clamp::new(Mix::new(
            m(Max, 0.08, "twig_h0"),
            m(Add, &last_lf_h, m(Mul, "cell_tex", 0.025)),
            &last_lf_m,
        ))
        .range(0.04, 0.96),
    )
    .node(
        "frond_palette",
        Blend::new(
            BlendMode::Multiply,
            Colorize::new(
                Clamp::new(m(
                    Add,
                    &last_lf_t,
                    m(
                        Add,
                        m(Mul, "cell_tex", 0.12),
                        m(Mul, Input::param("autumn"), 0.28),
                    ),
                ))
                .range(0.0, 1.0),
            )
            .gradient([
                (0.0, [0.44, 0.54, 0.34]),
                (0.50, [0.88, 0.98, 0.72]),
                (0.86, [1.24, 1.32, 0.84]),
                (1.0, [1.46, 1.24, 0.64]),
            ]),
            Input::param("fern"),
        ),
    )
    .node(
        "veined_frond",
        Mix::new(
            "frond_palette",
            [0.16, 0.28, 0.06],
            m(Mul, &last_lf_v, 0.28),
        ),
    )
    .node(
        "base_color",
        Mix::new(
            Mix::new("veined_frond", [0.10, 0.13, 0.045], "twig_m0"),
            "veined_frond",
            &last_lf_m,
        ),
    )
    .node(
        "roughness",
        Mix::new(
            0.78,
            Levels::new("cell_tex").out_range(0.42, 0.62),
            &last_lf_m,
        ),
    )
    .node("phys_h", m(Mul, "height", 0.024))
    .node("ao", OcclusionFromHeight::new("phys_h").radius(0.015))
    .tile_metres([1.0, 1.0])
    .output(
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0)
            .occlusion("ao")
            .height("height")
            .normal_strength(0.024)
            .opacity("opacity"),
    )
    .into_graph()
}

fn remap_const(input: impl Into<Input>, lo: f32, hi: f32) -> Levels {
    Levels::new(input).out_range(lo, hi)
}

/// Self-contained alpha-cutout shoreline reed & sedge blade cluster (`"foliage:reed-blades"`)
/// with 9 slender arching parallel-veined blades fanning upward inside `[0, 1]^2`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "assembles the complete shoreline reed and sedge blade cluster card graph"
)]
pub fn reed_blades() -> MaterialGraph {
    use MathOp::{Add, Max, Mul, Sub};
    let mut g = MaterialGraph::builder("foliage:reed-blades")
        .param(Param::color("reed", [0.150, 0.229, 0.070]))
        .param(Param::float("dryness", 0.34).range(0.0, 1.0))
        .node("raw_u", Decompose::new(Uv::new(), Channel::R))
        .node("raw_v", Decompose::new(Uv::new(), Channel::G))
        .node("sway_n", Noise::perlin().period(8).octaves(2).seed(2111))
        .node(
            "fiber_tex",
            Noise::value().period(128).octaves(2).seed(2129),
        )
        .node(
            "wu",
            m(
                Add,
                "raw_u",
                m(Mul, m(Sub, "sway_n", 0.5), m(Mul, "raw_v", 0.055)),
            ),
        )
        .node("wv", m(Add, "raw_v", 0.0));

    // 9 slender sword-shaped reed blades fanning from a tight basal sheath.
    let blades = [
        LeafSpec {
            base: [0.34, 0.04],
            angle_deg: 108.0,
            length: 0.76,
            half_width: 0.036,
            tone: 0.22,
            layer_lift: 0.24,
        },
        LeafSpec {
            base: [0.66, 0.04],
            angle_deg: 72.0,
            length: 0.78,
            half_width: 0.036,
            tone: 0.26,
            layer_lift: 0.26,
        },
        LeafSpec {
            base: [0.40, 0.03],
            angle_deg: 101.0,
            length: 0.86,
            half_width: 0.040,
            tone: 0.42,
            layer_lift: 0.38,
        },
        LeafSpec {
            base: [0.60, 0.03],
            angle_deg: 79.0,
            length: 0.85,
            half_width: 0.040,
            tone: 0.46,
            layer_lift: 0.40,
        },
        LeafSpec {
            base: [0.45, 0.03],
            angle_deg: 95.0,
            length: 0.90,
            half_width: 0.042,
            tone: 0.62,
            layer_lift: 0.54,
        },
        LeafSpec {
            base: [0.55, 0.03],
            angle_deg: 85.0,
            length: 0.91,
            half_width: 0.042,
            tone: 0.66,
            layer_lift: 0.56,
        },
        LeafSpec {
            base: [0.50, 0.03],
            angle_deg: 90.0,
            length: 0.92,
            half_width: 0.044,
            tone: 0.82,
            layer_lift: 0.70,
        },
        LeafSpec {
            base: [0.38, 0.06],
            angle_deg: 115.0,
            length: 0.62,
            half_width: 0.034,
            tone: 0.34,
            layer_lift: 0.32,
        },
        LeafSpec {
            base: [0.62, 0.06],
            angle_deg: 65.0,
            length: 0.64,
            half_width: 0.034,
            tone: 0.38,
            layer_lift: 0.34,
        },
    ];
    for (idx, spec) in blades.iter().enumerate() {
        g = add_leaf(g, idx, spec);
    }
    let last_m = format!("lf{}_acc_m", blades.len() - 1);
    let last_h = format!("lf{}_acc_h", blades.len() - 1);
    let last_t = format!("lf{}_acc_t", blades.len() - 1);
    let last_v = format!("lf{}_acc_v", blades.len() - 1);

    g.node(
        "border_safe",
        m(
            Mul,
            m(
                Mul,
                Levels::new("raw_u").in_range(0.02, 0.05),
                Levels::new("raw_u")
                    .in_range(0.95, 0.98)
                    .out_range(1.0, 0.0),
            ),
            m(
                Mul,
                Levels::new("raw_v").in_range(0.015, 0.04),
                Levels::new("raw_v")
                    .in_range(0.955, 0.985)
                    .out_range(1.0, 0.0),
            ),
        ),
    )
    .node(
        "opacity",
        Clamp::new(m(Mul, &last_m, "border_safe")).range(0.0, 1.0),
    )
    .node(
        "height",
        Clamp::new(m(Max, 0.06, m(Add, &last_h, m(Mul, "fiber_tex", 0.03)))).range(0.04, 0.96),
    )
    .node(
        "tip_dry",
        Clamp::new(m(
            Mul,
            Levels::new("raw_v").in_range(0.52, 0.94),
            Input::param("dryness"),
        ))
        .range(0.0, 1.0),
    )
    .node(
        "reed_green",
        Blend::new(
            BlendMode::Multiply,
            Colorize::new(Clamp::new(m(Add, &last_t, m(Mul, "fiber_tex", 0.14))).range(0.0, 1.0))
                .gradient([
                    (0.0, [0.46, 0.54, 0.36]),
                    (0.55, [0.92, 1.00, 0.76]),
                    (1.0, [1.22, 1.28, 0.88]),
                ]),
            Input::param("reed"),
        ),
    )
    .node(
        "reed_tinted",
        Mix::new("reed_green", [0.28, 0.22, 0.085], "tip_dry"),
    )
    .node(
        "base_color",
        Mix::new("reed_tinted", [0.18, 0.26, 0.08], m(Mul, &last_v, 0.25)),
    )
    .node(
        "roughness",
        Mix::new(
            0.76,
            Levels::new("fiber_tex").out_range(0.46, 0.68),
            &last_m,
        ),
    )
    .node("phys_h", m(Mul, "height", 0.022))
    .node("ao", OcclusionFromHeight::new("phys_h").radius(0.015))
    .tile_metres([1.0, 1.0])
    .output(
        PbrOutput::new()
            .base_color("base_color")
            .roughness("roughness")
            .metallic(0.0)
            .occlusion("ao")
            .height("height")
            .normal_strength(0.022)
            .opacity("opacity"),
    )
    .into_graph()
}

/// One strip of grass blade a column (`"foliage:grass-blade"`), opaque: `v`
/// runs from the ground at 0 to the tip at 1, and the tint drifts along `u`.
///
/// A tuft of [`ashlar_organic`](https://docs.rs/ashlar-organic)'s grass gives
/// each blade a narrow strip of `u`, so the blades of a tuft differ a little,
/// and a renderer that slides a tuft's `u` by its seed gives each tuft its own
/// tint. The blade is its own geometry, so the graph has no opacity.
#[must_use]
pub fn grass_blade() -> MaterialGraph {
    use MathOp::Mul;
    MaterialGraph::builder("foliage:grass-blade")
        .param(Param::color("root", [0.020, 0.032, 0.006]))
        .param(Param::color("tip", [0.160, 0.210, 0.028]))
        .param(Param::float("dryness", 0.12).range(0.0, 1.0))
        .node("raw_v", Decompose::new(Uv::new(), Channel::G))
        .node("drift", Noise::value().period(4).octaves(1).seed(3301))
        .node("streak", Noise::value().period(64).octaves(2).seed(3319))
        .node(
            "green",
            Mix::new(
                Input::param("root"),
                Input::param("tip"),
                Levels::new("raw_v").in_range(0.05, 0.9),
            ),
        )
        .node(
            "tinted",
            Blend::new(
                BlendMode::Multiply,
                "green",
                Colorize::new(Levels::new("drift").in_range(0.22, 0.78)).gradient([
                    (0.0, [0.66, 0.84, 0.76]),
                    (0.5, [1.00, 1.00, 1.00]),
                    (1.0, [1.34, 1.14, 0.70]),
                ]),
            ),
        )
        .node(
            "dry",
            Clamp::new(m(
                Mul,
                m(
                    Mul,
                    Levels::new("raw_v").in_range(0.35, 1.0),
                    Levels::new("streak").in_range(0.2, 0.8).out_range(0.5, 1.5),
                ),
                Input::param("dryness"),
            ))
            .range(0.0, 1.0),
        )
        .node("base_color", Mix::new("tinted", [0.42, 0.34, 0.14], "dry"))
        .node("roughness", Levels::new("streak").out_range(0.52, 0.70))
        .tile_metres([1.0, 1.0])
        .output(
            PbrOutput::new()
                .base_color("base_color")
                .roughness("roughness")
                .metallic(0.0),
        )
        .into_graph()
}

/// The graph of the grass blades, [`grass_blade`], as a library.
///
/// It is not in [`graphs`], so a library made from that list bakes what it
/// did before grass. Insert it beside [`grass_materials`].
#[must_use]
pub fn grass_graphs() -> MaterialGraphLibrary {
    let mut library = MaterialGraphLibrary::default();
    library.insert(grass_blade());
    library
}

/// Definitions for grass blades: `foliage:grass-blade`, a meadow green, and
/// `foliage:dry-grass-blade`, the same blade gone to straw from the middle up.
///
/// Both are opaque and one-sided, because a tuft's blades are real geometry
/// with a sheet facing each way. Both pass a third of the light that reaches
/// them, so a blade against the sun glows. The colours are set by eye against
/// the library's turf and not measured from a sample.
#[must_use]
pub fn grass_materials() -> MaterialLibrary {
    let blade = |params: &[(&str, ParamValue)]| MaterialDefinition {
        base_color: [1.0, 1.0, 1.0],
        roughness: 1.0,
        metallic: 1.0,
        tile_metres: [1.0, 1.0],
        diffuse_transmission: 0.3,
        anti_tiling: Some(AntiTiling::macro_only()),
        smart: Some(SmartProfile {
            edge_wear: 0.0,
            cavity_grime: 0.0,
            moss: 0.0,
            rising_damp: 0.0,
            tint_variation: 0.18,
            micro_detail: 0.0,
        }),
        surface: Surface::Graph(Bake {
            graph: "foliage:grass-blade".into(),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            resolution: 256,
        }),
        ..MaterialDefinition::default()
    };
    let materials = [
        ("foliage:grass-blade", blade(&[])),
        (
            "foliage:dry-grass-blade",
            blade(&[
                ("root", ParamValue::Color([0.034, 0.042, 0.012])),
                ("tip", ParamValue::Color([0.250, 0.250, 0.070])),
                ("dryness", ParamValue::Float(0.75)),
            ]),
        ),
    ];
    MaterialLibrary {
        materials: materials
            .into_iter()
            .map(|(key, definition)| (key.to_owned(), definition))
            .collect(),
    }
}

/// All alpha-cutout botanical foliage graphs (`foliage:broadleaf-sprig`,
/// `foliage:pine-bough`, `foliage:fern-frond`, `foliage:reed-blades`).
#[must_use]
pub fn graphs() -> MaterialGraphLibrary {
    let mut library = MaterialGraphLibrary::default();
    library.insert(broadleaf_sprig());
    library.insert(pine_bough());
    library.insert(fern_frond());
    library.insert(reed_blades());
    library
}

/// Ready-to-render `MaterialDefinition`s for alpha-masked deciduous, autumn,
/// Mediterranean, conifer, snow-laden, and woodland fern bough cards.
///
/// Bevy reads a leaf's `base_color` as everything the leaf scatters and
/// splits it by `diffuse_transmission`: `1 - dt` of it is reflected and `dt`
/// transmitted. So each card's albedo is its reflectance plus its
/// transmittance, and `dt` is the transmitted share. The targets, as mean
/// linear sRGB over the opaque texels (reflectance; the transmittance follows
/// from the share), are read off typical published ranges for leaf optics
/// (as summarised in Jacquemoud and Ustin, *Leaf Optical Properties*, 2019)
/// and the foliage patch of a colour checker chart, linear about
/// (0.095, 0.150, 0.056). They were not measured for this library: each
/// card is held to a plausible value inside the range, not to a sample.
///
/// | Card | Reflectance | `dt` | Range it is read from |
/// |---|---|---|---|
/// | broadleaf | 0.09, 0.15, 0.038 | 0.40 | fresh broadleaves, 0.10-0.15 at 550 nm and 0.03-0.05 in the blue, transmitting about as much again |
/// | shrub | 0.08, 0.148, 0.031 | 0.38 | the broadleaf darker and yellower in the red and blue: a thicker evergreen leaf |
/// | birch | 0.10, 0.17, 0.04 | 0.45 | a thin, light-green leaf at the top of the broadleaf range |
/// | olive | 0.09, 0.12, 0.075 | 0.30 | a grey-green upper face with the silvered underside showing |
/// | autumn gold | 0.31, 0.18, 0.015 | 0.45 | yellow senescent leaves, 0.25-0.30 at 550 nm and 0.35-0.45 at 650 nm, with the blue absorbed by carotenoids |
/// | autumn amber | 0.22, 0.05, 0.012 | 0.42 | red-orange senescent leaves, high in the red and dark below 600 nm |
/// | pine | 0.052, 0.105, 0.036 | 0.25 | conifer needles, 0.07-0.10 at 550 nm, too thick to pass much |
/// | snowy pine | 0.24, 0.27, 0.275 | 0.24 | the pine needles with about a quarter of the card under snow, which reflects about 0.85 |
/// | cypress | 0.036, 0.072, 0.03 | 0.20 | the darkest conifer foliage |
/// | fern, reeds | 0.085, 0.16, 0.035 and 0.095, 0.15, 0.038 | 0.45, 0.40 | thin fronds and blades |
///
/// None of the masonry weathering in [`SmartProfile`] is drawn on a leaf:
/// cavity grime keyed on the crown's vertex occlusion would darken the inside
/// of a crown a second time over the occlusion the lighting already applies.
/// No card carries a subsurface profile, because the renderer draws no wrap
/// scatter on a surface that transmits.
#[must_use]
pub fn materials() -> MaterialLibrary {
    let card_def = |graph: &str,
                    transmission: f32,
                    tint: [f32; 3],
                    params: &[(&str, ParamValue)]| MaterialDefinition {
        base_color: tint,
        roughness: 1.0,
        metallic: 1.0,
        tile_metres: [1.0, 1.0],
        alpha: Alpha::Mask { cutoff: 0.42 },
        double_sided: true,
        diffuse_transmission: transmission,
        anti_tiling: Some(AntiTiling::macro_only()),
        smart: Some(SmartProfile {
            edge_wear: 0.0,
            cavity_grime: 0.0,
            moss: 0.0,
            rising_damp: 0.0,
            tint_variation: 0.18,
            micro_detail: 0.0,
        }),
        surface: Surface::Graph(Bake {
            graph: graph.into(),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            resolution: 512,
        }),
        ..MaterialDefinition::default()
    };
    let white = [1.0, 1.0, 1.0];
    let broadleaf = |foliage: [f32; 3], autumn: f32| {
        [
            ("foliage", ParamValue::Color(foliage)),
            ("autumn", ParamValue::Float(autumn)),
        ]
    };
    let conifer = |needles: [f32; 3], snow: f32| {
        [
            ("needles", ParamValue::Color(needles)),
            ("snow", ParamValue::Float(snow)),
        ]
    };
    let sprig = "foliage:broadleaf-sprig";
    let bough = "foliage:pine-bough";
    let cards = [
        ("foliage:broadleaf-sprig", card_def(sprig, 0.40, white, &[])),
        (
            "foliage:shrub-sprig",
            card_def(sprig, 0.38, [0.88, 0.96, 0.80], &[]),
        ),
        (
            "foliage:birch-sprig",
            card_def(sprig, 0.45, white, &broadleaf([0.150, 0.281, 0.095], 0.16)),
        ),
        (
            "foliage:autumn-gold",
            card_def(sprig, 0.45, white, &broadleaf([0.480, 0.285, 0.035], 0.88)),
        ),
        (
            "foliage:autumn-amber",
            card_def(sprig, 0.42, white, &broadleaf([0.309, 0.065, 0.028], 0.96)),
        ),
        (
            "foliage:olive-sprig",
            card_def(sprig, 0.30, white, &broadleaf([0.113, 0.152, 0.141], 0.0)),
        ),
        ("foliage:pine-bough", card_def(bough, 0.25, white, &[])),
        (
            "foliage:cypress-bough",
            card_def(bough, 0.20, white, &conifer([0.052, 0.095, 0.048], 0.0)),
        ),
        (
            "foliage:snowy-pine-bough",
            card_def(bough, 0.24, white, &conifer([0.064, 0.122, 0.057], 0.76)),
        ),
        (
            "foliage:fern-frond",
            card_def("foliage:fern-frond", 0.45, white, &[]),
        ),
        (
            "foliage:reed-blades",
            card_def("foliage:reed-blades", 0.40, white, &[]),
        ),
    ];
    MaterialLibrary {
        materials: cards
            .into_iter()
            .map(|(key, definition)| (key.to_owned(), definition))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bake::{BakeRequest, rasterise};
    use crate::mips::coverage;
    use std::num::NonZeroUsize;

    #[test]
    fn foliage_sprigs_bake_cleanly_with_transparent_borders_and_rich_interior_coverage() {
        let lib = graphs();
        for (key, min_cov, max_cov) in [
            ("foliage:broadleaf-sprig", 0.22_f32, 0.72_f32),
            ("foliage:pine-bough", 0.20_f32, 0.72_f32),
            ("foliage:fern-frond", 0.16_f32, 0.68_f32),
            ("foliage:reed-blades", 0.14_f32, 0.68_f32),
        ] {
            let graph = lib.get(key).expect("registered");
            let built = graph.clone().build().expect("validates");
            assert!(built.warnings().is_empty(), "{key}: {:?}", built.warnings());
            let (planes, _) = rasterise(&BakeRequest {
                graph,
                library: &lib,
                params: &std::collections::BTreeMap::new(),
                resolution: 256,
                mips: false,
                threads: NonZeroUsize::new(4),
            })
            .expect("rasterises");
            let opacity = planes.opacity.as_deref().expect("cutout opacity bound");
            let cov = coverage(opacity);
            assert!(
                (min_cov..=max_cov).contains(&cov),
                "{key} coverage {cov:.3} outside {min_cov}..={max_cov}"
            );
            // The perimeter texels are fully transparent, so no card edge ever shows.
            for i in 0..256_usize {
                assert!(
                    opacity[i] <= f32::EPSILON,
                    "{key} bottom border leaked at x={i}"
                );
                assert!(
                    opacity[255 * 256 + i] <= f32::EPSILON,
                    "{key} top border leaked at x={i}"
                );
                assert!(
                    opacity[i * 256] <= f32::EPSILON,
                    "{key} left border leaked at y={i}"
                );
                assert!(
                    opacity[i * 256 + 255] <= f32::EPSILON,
                    "{key} right border leaked at y={i}"
                );
            }
        }
        let defs = materials();
        for (k, def) in &defs.materials {
            def.check(k).expect("foliage definition validates");
        }
    }
}
