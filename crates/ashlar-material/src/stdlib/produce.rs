//! Food: a loaf's crust, a cheese's rind, an onion's skin, a bunch of dried
//! herbs and a fresh leaf.

use super::surfaces::{finish, m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MathOp, Param, PbrOutput, WeaveOutput, WeavePattern,
    nodes::{
        Clamp, Decompose, Invert, Levels, Math, Mix, Noise, Uv, Voronoi, VoronoiOutput, Weave,
    },
};

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// One where `kind` is `k`, falling to zero a whole step either side.
fn is(k: f32) -> Clamp {
    Clamp::new(m(
        MathOp::Sub,
        1.0,
        Math::unary(MathOp::Abs, m(MathOp::Sub, p("kind"), k)),
    ))
}

/// The repeat of [`produce`], metres.
const PRODUCE_TILE: f32 = 0.2;

/// The surfaces of food a kitchen keeps (`library:produce`).
///
/// `kind` picks one, a whole number:
///
/// - 0, crust: a baked loaf's golden brown, darker on the blistered crowns
///   and paler where the crust has split, with `dust` the share of it under
///   flour;
/// - 1, rind: a hard cheese's natural rind, ochre and mottled, pitted with
///   the cloth it was bound in and spotted with pale bloom;
/// - 2, onion skin: dry, papery and copper, veined along `V` from pole to
///   pole and flaking paler in places, with a little gloss;
/// - 3, dried herb: crumpled small leaves in a dull olive with brown among
///   them;
/// - 4, fresh leaf: a waxy green with a lighter net of veins.
///
/// `color` tints whichever kind is drawn; white leaves it as it is. A
/// fifth of a metre is one repeat, so a loaf or a cheese wears about one.
///
/// Extras: `dust` (the flour mask on a crust).
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn produce() -> MaterialGraph {
    use MathOp::{Add, Mul, Sin, Step, Sub};
    let blisters = Voronoi::new().period(32).jitter(0.9).seed(1601);
    let splits = Voronoi::new().period(4).jitter(0.85).seed(1603);
    let leaflets = Voronoi::new().period(32).jitter(0.8).seed(1605);
    let veins = Voronoi::new().period(8).jitter(0.9).seed(1607);
    let cloth = Weave::new()
        .x(64)
        .y(64)
        .pattern(WeavePattern::Plain)
        .width(0.8)
        .seed(1609);
    let g = MaterialGraph::builder("library:produce")
        .param(Param::float("kind", 0.0).range(0.0, 4.0))
        .param(Param::color("color", [1.0, 1.0, 1.0]))
        .param(Param::float("dust", 0.3).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("crust_k", is(0.0))
        .node("rind_k", is(1.0))
        .node("onion_k", is(2.0))
        .node("herb_k", is(3.0))
        .node("leaf_k", is(4.0))
        .node("mottle", Noise::perlin().period(8).octaves(3).seed(1611))
        .node("fine", Noise::perlin().period(64).octaves(2).seed(1613))
        // Crust.
        .node("blister_d", blisters.output(VoronoiOutput::Distance))
        .node("blister", Invert::new(ramp("blister_d", 0.0, 0.5)))
        .node("split_edge", splits.output(VoronoiOutput::Edge))
        // A few splits where the crust tore in the oven, open only where a
        // coarse gate lets them.
        .node(
            "split",
            m(
                Mul,
                Invert::new(ramp("split_edge", 0.01, 0.05)),
                ramp(Noise::perlin().period(4).octaves(2).seed(1621), 0.55, 0.65),
            ),
        )
        .node(
            "dust",
            // Flour lies in the hollows between blisters and in broad
            // patches; at a `dust` of one most of the crust is under it.
            m(
                Mul,
                Clamp::new(m(
                    MathOp::Div,
                    m(
                        Sub,
                        m(
                            Add,
                            m(Mul, "mottle", 0.7),
                            m(Mul, Invert::new("blister"), 0.3),
                        ),
                        m(Sub, 0.95, m(Mul, p("dust"), 0.6)),
                    ),
                    0.15,
                )),
                m(Step, p("dust"), 0.001),
            ),
        )
        .node(
            "crust_color",
            Mix::new(
                Mix::new(
                    Mix::new(
                        m(
                            Mul,
                            Input::color([0.34, 0.17, 0.055]),
                            remap("mottle", 0.8, 1.15),
                        ),
                        Input::color([0.16, 0.07, 0.025]),
                        m(Mul, ramp("blister", 0.2, 0.9), 0.4),
                    ),
                    Input::color([0.62, 0.44, 0.22]),
                    m(Mul, "split", 0.8),
                ),
                m(
                    Mul,
                    Input::color([0.74, 0.72, 0.67]),
                    remap("fine", 0.92, 1.05),
                ),
                m(Mul, "dust", 0.85),
            ),
        )
        .node(
            "crust_h",
            m(
                Sub,
                m(
                    Add,
                    m(Add, 0.45, m(Mul, "blister", 0.12)),
                    m(Mul, "mottle", 0.2),
                ),
                m(Mul, "split", 0.25),
            ),
        )
        .node(
            "crust_rough",
            Mix::new(0.7, 0.92, m(Add, m(Mul, "dust", 0.8), m(Mul, "split", 0.3))),
        )
        // Rind.
        .node("weave", cloth.output(WeaveOutput::Height))
        .node(
            "bloom_d",
            Voronoi::new()
                .period(64)
                .jitter(0.9)
                .seed(1615)
                .output(VoronoiOutput::Distance),
        )
        .node(
            "bloom_id",
            Voronoi::new()
                .period(64)
                .jitter(0.9)
                .seed(1615)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "bloom",
            m(
                Mul,
                m(Step, 0.3, "bloom_id"),
                Invert::new(ramp("bloom_d", 0.15, 0.35)),
            ),
        )
        .node(
            "rind_color",
            Mix::new(
                m(
                    Mul,
                    Input::color([0.46, 0.28, 0.07]),
                    m(Mul, remap("mottle", 0.7, 1.2), remap("weave", 0.9, 1.04)),
                ),
                Input::color([0.62, 0.58, 0.48]),
                m(Mul, "bloom", 0.75),
            ),
        )
        .node(
            "rind_h",
            m(
                Add,
                m(Add, 0.45, m(Mul, "weave", 0.2)),
                m(Mul, "mottle", 0.15),
            ),
        )
        .node("rind_rough", Mix::new(0.62, 0.85, "bloom"))
        // Onion skin: veins from pole to pole, which on a revolve are lines
        // along `V`, repeating across `U`.
        .node(
            "vein_line",
            m(Add, 0.5, m(Mul, Math::unary(Sin, m(Mul, "u", 48.0)), 0.5)),
        )
        .node(
            "skin_streak",
            Noise::perlin().periods(128, 4).octaves(2).seed(1617),
        )
        .node(
            "flake",
            ramp(
                Noise::perlin().periods(8, 4).octaves(3).seed(1619),
                0.6,
                0.7,
            ),
        )
        .node(
            "onion_color",
            Mix::new(
                m(
                    Mul,
                    Input::color([0.44, 0.14, 0.035]),
                    m(
                        Mul,
                        remap("skin_streak", 0.75, 1.2),
                        Mix::new(1.0, 0.72, ramp("vein_line", 0.85, 1.0)),
                    ),
                ),
                Input::color([0.62, 0.40, 0.20]),
                m(Mul, "flake", 0.7),
            ),
        )
        .node(
            "onion_h",
            m(
                Add,
                m(Add, 0.5, m(Mul, "vein_line", 0.08)),
                m(Add, m(Mul, "skin_streak", 0.1), m(Mul, "flake", 0.08)),
            ),
        )
        .node("onion_rough", Mix::new(0.42, 0.6, "flake"))
        // Dried herb.
        .node("leaflet_edge", leaflets.output(VoronoiOutput::Edge))
        .node("leaflet_id", leaflets.output(VoronoiOutput::Cell))
        .node(
            "herb_color",
            m(
                Mul,
                Mix::new(
                    Input::color([0.085, 0.095, 0.035]),
                    Input::color([0.13, 0.085, 0.035]),
                    ramp("leaflet_id", 0.6, 0.75),
                ),
                m(
                    Mul,
                    Mix::new(0.4, 1.0, ramp("leaflet_edge", 0.0, 0.08)),
                    remap("fine", 0.8, 1.2),
                ),
            ),
        )
        .node(
            "herb_h",
            m(
                Add,
                m(Mul, ramp("leaflet_edge", 0.0, 0.25), 0.4),
                m(Add, 0.2, m(Mul, "fine", 0.3)),
            ),
        )
        // Fresh leaf.
        .node("vein_edge", veins.output(VoronoiOutput::Edge))
        .node("vein", Invert::new(ramp("vein_edge", 0.005, 0.03)))
        .node(
            "leaf_color",
            Mix::new(
                m(
                    Mul,
                    Input::color([0.035, 0.12, 0.018]),
                    remap("mottle", 0.85, 1.15),
                ),
                Input::color([0.10, 0.22, 0.05]),
                m(Mul, "vein", 0.8),
            ),
        )
        .node(
            "leaf_h",
            m(
                Add,
                m(Add, 0.5, m(Mul, "vein", 0.12)),
                m(Mul, "mottle", 0.1),
            ),
        )
        .node(
            "food",
            m(
                Add,
                m(
                    Add,
                    m(Mul, "crust_color", "crust_k"),
                    m(Mul, "rind_color", "rind_k"),
                ),
                m(
                    Add,
                    m(Mul, "onion_color", "onion_k"),
                    m(
                        Add,
                        m(Mul, "herb_color", "herb_k"),
                        m(Mul, "leaf_color", "leaf_k"),
                    ),
                ),
            ),
        )
        .node("albedo", m(Mul, "food", p("color")))
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(
                    Add,
                    m(Mul, "crust_rough", "crust_k"),
                    m(Mul, "rind_rough", "rind_k"),
                ),
                m(
                    Add,
                    m(Mul, "onion_rough", "onion_k"),
                    m(
                        Add,
                        m(Mul, 0.88, "herb_k"),
                        m(Mul, Mix::new(0.48, 0.58, "vein"), "leaf_k"),
                    ),
                ),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(
                    Add,
                    m(Mul, "crust_h", "crust_k"),
                    m(Mul, "rind_h", "rind_k"),
                ),
                m(
                    Add,
                    m(Mul, "onion_h", "onion_k"),
                    m(Add, m(Mul, "herb_h", "herb_k"), m(Mul, "leaf_h", "leaf_k")),
                ),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("dust", "dust"),
        PRODUCE_TILE,
        0.002,
    )
}
