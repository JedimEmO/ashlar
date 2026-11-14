//! Horizontal architectural trim-sheet composition and standard trim graphs.
//!
//! A trim sheet packs several horizontal architectural moldings, cornices,
//! friezes, sills and baseboards into one PBR texture set, stacked as bands
//! in `v`, so swept profiles (`ashlar::sweep::Sweep`) and panel faces mapped
//! with `ashlar::UvMode::TrimBand { v_min, v_max, u_scale }` share one
//! material bind group and one draw batch across an entire building.
//!
//! A sheet tiles in `u` only. Along `v` it is a stack of unrelated bands, and
//! a mesh maps one band's strip rather than repeating the sheet, so nothing
//! about the sheet has to meet itself at the `v` seam. What does matter is
//! that a band is the same whichever band sits next to it: the filters that
//! read a neighbourhood (horizon occlusion, curvature) run over each band's
//! own height field, which continues past the band's edges as the band
//! itself, and the bands are stacked afterwards. A band's occlusion is then
//! the band's alone, and the bottom band does not darken under the top one
//! across the wrap. The normal map is still derived from the stacked height,
//! so the texel rows at a band edge carry the step to the next band; and a
//! mip level averages across bands like any atlas. Both are what
//! [`TrimBandRegion::uv_bounds_inset`] keeps a mesh clear of.

use std::collections::BTreeMap;

use crate::{
    BlendMode, Channel, GraphError, Input, Material, MaterialGraph, MaterialGraphBuilder,
    MaterialGraphLibrary, MathOp, Node, ParamValue, PbrOutput, SurfaceOutput,
    nodes::{
        Blend, Colorize, Curvature, Decompose, Levels, Math, Noise, OcclusionFromHeight, Subgraph,
        Transform, Uv,
    },
    require,
};

/// UV vertical bounds of one compiled band in a [`CompiledTrimSheet`].
#[derive(Clone, Debug, PartialEq)]
pub struct TrimBandRegion {
    /// Band identifier.
    pub name: String,
    /// Lower V coordinate in `[0.0, 1.0)`.
    pub v_min: f64,
    /// Upper V coordinate in `(0.0, 1.0]`.
    pub v_max: f64,
}

impl TrimBandRegion {
    /// Return `(v_min, v_max)` inset so that bilinear sampling of the full
    /// resolution level never reads a texel of a neighbouring band.
    ///
    /// The base level only: this is [`Self::uv_bounds_inset_to_level`] at
    /// level zero. A mip level averages texels from both sides of a band edge,
    /// so a mesh drawn far enough away to sample level `n` needs the inset
    /// that level asks for, or a sheet baked without mips.
    ///
    /// A band too narrow to keep anything once inset comes back as its own
    /// bounds, uninset, as it always has; [`Self::uv_bounds_inset_to_level`]
    /// is the one that says so.
    #[must_use]
    pub fn uv_bounds_inset(&self, resolution: u32) -> (f64, f64) {
        self.uv_bounds_inset_to_level(resolution, 0)
            .unwrap_or((self.v_min, self.v_max))
    }

    /// Return `(v_min, v_max)` inset so that bilinear sampling of every mip
    /// level up to and including `level` never reads a texel that holds
    /// anything of a neighbouring band, or `None` for a band too narrow to
    /// keep any of its strip once inset that far.
    ///
    /// A texel of level `n` covers `2^n` texels of the base level, and a
    /// bilinear read takes the two texels either side of the sample, so the
    /// read reaches one and a half of that level's texels past the sample.
    /// One more base texel covers the normal map, which is a central
    /// difference and so carries a band edge one texel into the band. The
    /// inset is that reach at `level`, in base texels at `resolution`.
    #[must_use]
    pub fn uv_bounds_inset_to_level(&self, resolution: u32, level: u32) -> Option<(f64, f64)> {
        let texel = 1.0 / f64::from(resolution.max(1));
        let reach = 1.5 * f64::from(1_u32 << level.min(16)) + 1.0;
        let pad = reach * texel;
        (self.v_max - self.v_min > 2.0 * pad).then_some((self.v_min + pad, self.v_max - pad))
    }
}

/// Authoring specification for one horizontal band in a [`TrimSheet`].
#[derive(Clone, Debug, PartialEq)]
pub struct TrimBandSpec {
    /// Band identifier (used to query [`CompiledTrimSheet::band`]).
    pub name: String,
    /// Source [`MaterialGraph`] key in the [`crate::MaterialGraphLibrary`].
    pub graph: String,
    /// Relative integer vertical height units (`>= 1`).
    pub units: u32,
    /// Integer horizontal repeats of `graph` across `[0, 1)` (`>= 1`).
    pub u_repeats: u32,
    /// Integer vertical scale multiplier of `graph` (`>= 1`).
    pub v_repeats: u32,
    /// Optional parameter overrides passed to `graph`.
    pub params: BTreeMap<String, ParamValue>,
    /// Depth in `[0.0, 0.5]` of the carved horizontal bevel joint along the
    /// band's lower edge (`0.0` disables the groove).
    pub groove_depth: f32,
    /// Whether `graph` binds a `Height` output (`true` by default). When
    /// `false`, the band uses a flat `0.5` height bed.
    pub has_height: bool,
}

impl TrimBandSpec {
    /// Create a horizontal trim band of `units` height units reading `graph`.
    #[must_use]
    pub fn new(name: impl Into<String>, graph: impl Into<String>, units: u32) -> Self {
        Self {
            name: name.into(),
            graph: graph.into(),
            units,
            u_repeats: 1,
            v_repeats: 1,
            params: BTreeMap::new(),
            groove_depth: 0.14,
            has_height: true,
        }
    }

    /// Set integer `(u_repeats, v_repeats)` tiling scales (`>= 1`).
    #[must_use]
    pub fn repeats(mut self, u_repeats: u32, v_repeats: u32) -> Self {
        self.u_repeats = u_repeats;
        self.v_repeats = v_repeats;
        self
    }

    /// Override a parameter on the instanced subgraph.
    #[must_use]
    pub fn param(mut self, key: impl Into<String>, value: ParamValue) -> Self {
        self.params.insert(key.into(), value);
        self
    }

    /// Set the carved bevel groove depth (`0.0..=0.5`) at the band seam.
    #[must_use]
    pub fn groove_depth(mut self, depth: f32) -> Self {
        self.groove_depth = depth;
        self
    }

    /// Declare whether the instanced subgraph exports a `Height` output.
    #[must_use]
    pub fn has_height(mut self, has_height: bool) -> Self {
        self.has_height = has_height;
        self
    }
}

/// Composed trim-sheet [`MaterialGraph`] together with its named UV band table.
#[derive(Clone, Debug)]
pub struct CompiledTrimSheet {
    /// Trim-sheet material graph, tiling in `u`, ready to insert into a
    /// [`MaterialGraphLibrary`] or pass to [`crate::bake::BakeRequest`].
    pub graph: MaterialGraph,
    /// Vertical UV regions keyed by band name.
    pub bands: BTreeMap<String, TrimBandRegion>,
}

impl CompiledTrimSheet {
    /// Look up the UV bounds of `name`.
    #[must_use]
    pub fn band(&self, name: &str) -> Option<&TrimBandRegion> {
        self.bands.get(name)
    }

    /// Validate this trim sheet against `library` (resolving any instanced
    /// subgraphs) and return the built [`Material`].
    ///
    /// # Errors
    ///
    /// Returns [`GraphError`] if any subgraph or port fails validation.
    pub fn validate(&self, library: &MaterialGraphLibrary) -> Result<Material, GraphError> {
        let mut temp = library.clone();
        temp.insert(self.graph.clone());
        temp.build(&self.graph.id)
    }
}

/// Builder that composes multiple horizontal [`TrimBandSpec`]s into one PBR
/// [`Material`] that tiles in `u`, with a carved bevel at each band's lower
/// edge and horizon occlusion taken over each band on its own.
#[derive(Clone, Debug)]
pub struct TrimSheet {
    id: String,
    bands: Vec<TrimBandSpec>,
    normal_strength: f32,
}

impl TrimSheet {
    /// Start a new trim sheet with graph content key `id`.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            bands: Vec::new(),
            normal_strength: 0.035,
        }
    }

    /// Append a horizontal band from bottom (`v = 0`) upward toward `v = 1`.
    #[must_use]
    pub fn band(mut self, spec: TrimBandSpec) -> Self {
        self.bands.push(spec);
        self
    }

    /// Set normal-from-height strength on the composed output.
    #[must_use]
    pub fn normal_strength(mut self, strength: f32) -> Self {
        self.normal_strength = strength;
        self
    }

    /// Validate and compile the trim sheet into a [`CompiledTrimSheet`].
    ///
    /// # Errors
    ///
    /// Returns [`GraphError`] if no bands were added, a band name is blank or
    /// duplicated, a repeat/unit count is zero, or the composed graph fails
    /// validation.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        reason = "band repeat counts and [0, 1] UV coordinates fit in f32; single band-stitching graph builder"
    )]
    pub fn build(self) -> Result<CompiledTrimSheet, GraphError> {
        crate::name(&self.id, "id")?;
        require(
            !self.bands.is_empty(),
            "bands",
            "a trim sheet requires at least one horizontal band",
        )?;
        let mut total_units = 0_u32;
        let mut seen = BTreeMap::new();
        for (idx, band) in self.bands.iter().enumerate() {
            let path = format!("bands[{idx}]");
            crate::name(&band.name, &format!("{path}.name"))?;
            crate::name(&band.graph, &format!("{path}.graph"))?;
            require(
                !seen.contains_key(&band.name),
                &format!("{path}.name"),
                "duplicate trim band name",
            )?;
            require(
                band.units >= 1,
                &format!("{path}.units"),
                "band units must be >= 1",
            )?;
            require(
                band.u_repeats >= 1 && band.v_repeats >= 1,
                &format!("{path}.repeats"),
                "band integer repeats must be >= 1",
            )?;
            require(
                band.groove_depth.is_finite() && (0.0..=0.5).contains(&band.groove_depth),
                &format!("{path}.groove_depth"),
                "groove_depth must be finite in 0..=0.5",
            )?;
            seen.insert(band.name.clone(), idx);
            total_units = total_units.saturating_add(band.units);
        }

        let mut builder =
            MaterialGraph::builder(&self.id).node("v_coord", Decompose::new(Uv::new(), Channel::G));

        let mut regions = BTreeMap::new();
        let mut cursor = 0_u32;

        let mut acc_color = String::new();
        let mut acc_rough = String::new();
        let mut acc_metal = String::new();
        let mut acc_occ = String::new();
        let mut acc_height = String::new();

        for (idx, band) in self.bands.iter().enumerate() {
            let v_min = f64::from(cursor) / f64::from(total_units);
            cursor += band.units;
            let v_max = f64::from(cursor) / f64::from(total_units);
            regions.insert(
                band.name.clone(),
                TrimBandRegion {
                    name: band.name.clone(),
                    v_min,
                    v_max,
                },
            );

            let v_shift = -(v_min as f32) * (band.v_repeats as f32);
            let make_sub = |out: SurfaceOutput| {
                Transform::new(Subgraph {
                    graph: band.graph.clone(),
                    params: band.params.clone(),
                    inputs: BTreeMap::new(),
                    output: out,
                })
                .scales(band.u_repeats as f32, band.v_repeats as f32)
                .translate(0.0, v_shift)
            };

            let c_id = format!("b{idx}_col");
            let r_id = format!("b{idx}_rgh");
            let m_id = format!("b{idx}_met");
            let o_id = format!("b{idx}_occ");
            let h_raw_id = format!("b{idx}_hraw");
            let h_id = format!("b{idx}_hgt");

            builder = builder
                .node(&c_id, make_sub(SurfaceOutput::BaseColor))
                .node(&r_id, make_sub(SurfaceOutput::Roughness))
                .node(&m_id, make_sub(SurfaceOutput::Metallic))
                .node(&o_id, make_sub(SurfaceOutput::Occlusion));

            if band.has_height {
                builder = builder.node(&h_raw_id, make_sub(SurfaceOutput::Height));
            } else {
                builder = builder.node(&h_raw_id, Math::new(MathOp::Add, 0.5, 0.0));
            }

            // Carve a bevel groove along the band's lower edge so a molding
            // casts normal and horizon-occlusion relief at its joint. The
            // distance to the edge is taken around the wrap, so the band's own
            // field has the whole trench at its edge, the half below the edge
            // included: that half is what this band's occlusion sees past its
            // edge, in place of whatever band sits there in the sheet.
            if band.groove_depth > 0.0 {
                let dist_id = format!("b{idx}_sdist");
                let lip_id = format!("b{idx}_slip");
                let along = Math::unary(
                    MathOp::Fract,
                    Math::new(MathOp::Sub, "v_coord", v_min as f32),
                );
                builder = builder
                    .node(
                        &dist_id,
                        Math::new(
                            MathOp::Sub,
                            0.5,
                            Math::unary(MathOp::Abs, Math::new(MathOp::Sub, along, 0.5)),
                        ),
                    )
                    .node(
                        &lip_id,
                        Levels::new(&dist_id)
                            .in_range(0.0, 0.008)
                            .out_range(1.0, 0.0),
                    )
                    .node(
                        &h_id,
                        Blend::new(
                            BlendMode::Subtract,
                            Levels::new(&h_raw_id)
                                .in_range(0.0, 1.0)
                                .out_range(band.groove_depth, 1.0),
                            &lip_id,
                        )
                        .opacity(band.groove_depth),
                    );
            } else {
                builder = builder.node(&h_id, Levels::new(&h_raw_id));
            }

            // Horizon occlusion over this band's own field, before the bands
            // are stacked, so no other band's relief reaches into this one:
            // not the band above or below, and not the top band across the
            // wrap into the bottom one.
            let band_occ = format!("b{idx}_ao");
            builder = builder.node(
                &band_occ,
                Blend::new(
                    BlendMode::Multiply,
                    &o_id,
                    OcclusionFromHeight::new(&h_id).radius(0.016).strength(0.85),
                ),
            );
            let o_id = band_occ;

            if idx == 0 {
                acc_color = c_id;
                acc_rough = r_id;
                acc_metal = m_id;
                acc_occ = o_id;
                acc_height = h_id;
            } else {
                let mask_id = format!("b{idx}_mask");
                let next_c = format!("b{idx}_mix_c");
                let next_r = format!("b{idx}_mix_r");
                let next_m = format!("b{idx}_mix_m");
                let next_o = format!("b{idx}_mix_o");
                let next_h = format!("b{idx}_mix_h");
                builder = builder
                    .node(&mask_id, Math::new(MathOp::Step, "v_coord", v_min as f32))
                    .node(
                        &next_c,
                        Blend::new(BlendMode::Normal, &acc_color, &c_id).opacity(&mask_id),
                    )
                    .node(
                        &next_r,
                        Blend::new(BlendMode::Normal, &acc_rough, &r_id).opacity(&mask_id),
                    )
                    .node(
                        &next_m,
                        Blend::new(BlendMode::Normal, &acc_metal, &m_id).opacity(&mask_id),
                    )
                    .node(
                        &next_o,
                        Blend::new(BlendMode::Normal, &acc_occ, &o_id).opacity(&mask_id),
                    )
                    .node(
                        &next_h,
                        Blend::new(BlendMode::Normal, &acc_height, &h_id).opacity(&mask_id),
                    );
                acc_color = next_c;
                acc_rough = next_r;
                acc_metal = next_m;
                acc_occ = next_o;
                acc_height = next_h;
            }
        }

        builder = builder.output(
            PbrOutput::new()
                .base_color(&acc_color)
                .roughness(&acc_rough)
                .metallic(&acc_metal)
                .occlusion(&acc_occ)
                .height(&acc_height)
                .normal_strength(self.normal_strength),
        );

        Ok(CompiledTrimSheet {
            graph: builder.into_graph(),
            bands: regions,
        })
    }
}

/// The architectural sheet's bands, bottom to top: name, `v_min`, `v_max`.
const ARCHITECTURAL_BANDS: [(&str, f64, f64); 5] = [
    ("plinth", 0.0, 0.25),
    ("sill", 0.25, 0.4375),
    ("dentil", 0.4375, 0.5625),
    ("frieze", 0.5625, 0.8125),
    ("cornice", 0.8125, 1.0),
];

/// Build a standalone, self-contained 5-band classical architectural limestone
/// trim sheet (`"trim:architectural"`) with carved `plinth`, `sill`, `dentil`,
/// `frieze` (fluted) and stepped `cornice` bands.
///
/// Requires no external subgraphs and returns both the graph and the
/// [`TrimBandRegion`] lookup table for `ashlar::UvMode::TrimBand`.
///
/// # Errors
///
/// Returns [`GraphError`] only if internal graph validation fails.
pub fn architectural_trim_sheet() -> Result<CompiledTrimSheet, GraphError> {
    let bands = ARCHITECTURAL_BANDS
        .iter()
        .map(|&(name, v_min, v_max)| {
            (
                name.to_owned(),
                TrimBandRegion {
                    name: name.to_owned(),
                    v_min,
                    v_max,
                },
            )
        })
        .collect();

    let mut builder = architectural_profiles(MaterialGraph::builder("trim:architectural"));
    for (name, _, _) in ARCHITECTURAL_BANDS {
        builder = limestone_band(builder, name);
    }
    let graph = builder
        // Stack the bands by `v`, each finished on its own.
        .node("m_sill", Math::new(MathOp::Step, "v", 0.25))
        .node("m_dentil", Math::new(MathOp::Step, "v", 0.4375))
        .node("m_frieze", Math::new(MathOp::Step, "v", 0.5625))
        .node("m_cornice", Math::new(MathOp::Step, "v", 0.8125))
        .node("height", stacked("height"))
        .node("worn_col", stacked("col"))
        .node("ao", stacked("ao"))
        .output(
            PbrOutput::new()
                .base_color("worn_col")
                .roughness(
                    Levels::new("stone_grain")
                        .in_range(0.0, 1.35)
                        .out_range(0.58, 0.86),
                )
                .metallic(0.0)
                .occlusion("ao")
                .height("height")
                .normal_strength(0.04),
        )
        .into_graph();
    let _ = graph.clone().build()?;

    Ok(CompiledTrimSheet { graph, bands })
}

/// The shared stone and every band's raw profile, `{band}_h`, before the
/// stone grain and the neighbourhood filters.
///
/// Each profile is a field over the whole sheet that is the band's own shape
/// inside the band and continues past its edges as the band would, never as a
/// step to some other band's: that continuation is what the band's own
/// occlusion and curvature see past its edge.
#[expect(
    clippy::too_many_lines,
    reason = "one profile per band of the architectural sheet, written out"
)]
fn architectural_profiles(builder: MaterialGraphBuilder) -> MaterialGraphBuilder {
    builder
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("stone_macro", Noise::value().period(8))
        .node("stone_fine", Noise::value().period(64))
        .node(
            "stone_grain",
            Blend::new(BlendMode::Add, "stone_macro", "stone_fine").opacity(0.35),
        )
        .node(
            "stone_col",
            Colorize::new("stone_grain")
                .gradient([(0.0, [0.52, 0.49, 0.43]), (1.0, [0.71, 0.67, 0.60])]),
        )
        // Plinth [0.00 .. 0.25]: bevelled ashlar base course with vertical
        // joints every quarter repeat. A function of `u` alone.
        .node(
            "plinth_joint_u",
            Math::unary(
                MathOp::Abs,
                Math::new(
                    MathOp::Sub,
                    Math::unary(MathOp::Fract, Math::new(MathOp::Mul, "u", 4.0)),
                    0.5,
                ),
            ),
        )
        .node(
            "plinth_h",
            Levels::new("plinth_joint_u")
                .in_range(0.46, 0.495)
                .out_range(0.66, 0.28),
        )
        // Sill [0.25 .. 0.4375]: projected drip molding profile in `v`, held
        // at its edge values past the band by the levels' clamp.
        .node(
            "sill_local",
            Levels::new("v").in_range(0.25, 0.4375).out_range(0.0, 1.0),
        )
        .node(
            "sill_h",
            Math::new(
                MathOp::Add,
                0.52,
                Math::new(
                    MathOp::Mul,
                    0.34,
                    Math::unary(MathOp::Sin, Math::new(MathOp::Mul, "sill_local", 0.5)),
                ),
            ),
        )
        // Dentil [0.4375 .. 0.5625]: 16 carved rectangular dentil blocks
        // across `u`.
        .node(
            "dentil_u",
            Math::unary(
                MathOp::Abs,
                Math::new(
                    MathOp::Sub,
                    Math::unary(MathOp::Fract, Math::new(MathOp::Mul, "u", 16.0)),
                    0.5,
                ),
            ),
        )
        .node(
            "dentil_h",
            Levels::new("dentil_u")
                .in_range(0.28, 0.34)
                .out_range(0.88, 0.24),
        )
        // Frieze [0.5625 .. 0.8125]: shallow horizontal stone flutes.
        .node(
            "frieze_h",
            Math::new(
                MathOp::Add,
                0.56,
                Math::new(
                    MathOp::Mul,
                    0.14,
                    Math::unary(MathOp::Cos, Math::new(MathOp::Mul, "v", 32.0)),
                ),
            ),
        )
        // Cornice [0.8125 .. 1.00]: four stepped fascias. Its top edge is the
        // `v` seam, so `v` is first unwrapped to run from half a sheet below
        // the band's middle to half a sheet above it: just past the top edge
        // the profile holds its top step rather than jumping back to the
        // bottom of the sheet.
        .node(
            "cornice_v",
            Math::new(
                MathOp::Add,
                Math::unary(MathOp::Fract, Math::new(MathOp::Sub, "v", 0.40625)),
                0.40625,
            ),
        )
        .node(
            "cornice_local",
            Levels::new("cornice_v")
                .in_range(0.8125, 1.0)
                .out_range(0.0, 1.0),
        )
        .node(
            "cornice_steps",
            Math::new(
                MathOp::Div,
                Math::unary(MathOp::Floor, Math::new(MathOp::Mul, "cornice_local", 4.0)),
                4.0,
            ),
        )
        .node(
            "cornice_h",
            Levels::new("cornice_steps")
                .in_range(0.0, 0.75)
                .out_range(0.48, 0.96),
        )
}

/// One band of the architectural sheet finished on its own: its height with
/// the stone grain in it (`{band}_height`), the colour its own curvature wears
/// into the stone (`{band}_col`) and its own horizon occlusion (`{band}_ao`).
///
/// Per band, before the bands are stacked, because these filters read a
/// neighbourhood: over the stacked height the top band's cornice would shade
/// the plinth across the wrap, and every band would wear the edge of the one
/// next to it.
fn limestone_band(builder: MaterialGraphBuilder, band: &str) -> MaterialGraphBuilder {
    let height = format!("{band}_height");
    let peaks = format!("{band}_peaks");
    let cavity = format!("{band}_cavity");
    builder
        .node(
            &height,
            Levels::new(
                Blend::new(BlendMode::Add, format!("{band}_h"), "stone_fine").opacity(0.06),
            )
            .in_range(0.0, 1.06)
            .out_range(0.05, 0.98),
        )
        .node(
            &peaks,
            Curvature::peaks(&height).radius(0.008).strength(3.0),
        )
        .node(
            &cavity,
            Curvature::cavity(&height).radius(0.010).strength(3.0),
        )
        .node(
            format!("{band}_col"),
            Blend::new(
                BlendMode::Screen,
                Blend::new(
                    BlendMode::Multiply,
                    "stone_col",
                    Levels::new(&cavity).in_range(0.0, 1.0).out_range(1.0, 0.62),
                ),
                Levels::new(&peaks).in_range(0.0, 1.0).out_range(0.0, 0.22),
            ),
        )
        .node(
            format!("{band}_ao"),
            OcclusionFromHeight::new(&height)
                .radius(0.018)
                .strength(0.9),
        )
}

/// One field of the architectural sheet, each band's in its own strip: the
/// plinth's at the bottom, each band above it laid over what is below by the
/// step at its lower edge.
fn stacked(field: &str) -> Blend {
    let over = |below: Input, band: &str, mask: &str| -> Input {
        Node::from(Blend::new(BlendMode::Normal, below, format!("{band}_{field}")).opacity(mask))
            .into()
    };
    let plinth = Input::from(format!("plinth_{field}"));
    let sill = over(plinth, "sill", "m_sill");
    let dentil = over(sill, "dentil", "m_dentil");
    let frieze = over(dentil, "frieze", "m_frieze");
    Blend::new(BlendMode::Normal, frieze, format!("cornice_{field}")).opacity("m_cornice")
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::*;
    use crate::{
        MaterialGraphLibrary,
        bake::{BakeRequest, bake},
        interp::{Inputs, Interpreter},
        ir::{Target, lower},
        planes::{BakeCache, rasterise_buffers},
        stdlib,
    };

    /// Threads every bake and rasterisation here divides its rows across:
    /// named and small, because the tests run beside one another.
    fn threads() -> Option<NonZeroUsize> {
        NonZeroUsize::new(2)
    }

    /// Resolution the per-band checks rasterise at.
    const RESOLUTION: u32 = 128;

    /// One port of a material at the texel centres of rows `rows`, every
    /// eighth column, after rasterising its planes.
    fn rows_of(material: &Material, port: &str, rows: std::ops::Range<u32>) -> Vec<[f32; 3]> {
        let ir = lower(material, Target::Bake).expect("lowers");
        let planes = rasterise_buffers(&ir, RESOLUTION, threads(), &mut BakeCache::new())
            .expect("rasterises");
        let root = ir.root(port).expect("a bound port");
        let inputs = Inputs {
            buffers: &planes,
            ..Inputs::default()
        };
        let texel = 1.0 / f64::from(RESOLUTION);
        let mut values = Vec::new();
        for y in rows {
            for x in (0..RESOLUTION).step_by(8) {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a texel centre of a 128 texel plane"
                )]
                let uv = [
                    ((f64::from(x) + 0.5) * texel) as f32,
                    ((f64::from(y) + 0.5) * texel) as f32,
                ];
                values.push(
                    Interpreter::new(&ir)
                        .eval(uv, &inputs, root)
                        .expect("evaluates"),
                );
            }
        }
        values
    }

    /// The largest difference between two reads of the same texels.
    fn worst(left: &[[f32; 3]], right: &[[f32; 3]]) -> f32 {
        left.iter()
            .zip(right)
            .flat_map(|(l, r)| l.iter().zip(r).map(|(a, b)| (a - b).abs()))
            .fold(0.0, f32::max)
    }

    #[test]
    fn architectural_trim_sheet_builds_and_bakes() {
        let sheet = architectural_trim_sheet().expect("valid architectural trim sheet");
        let built = sheet.graph.clone().build().expect("builds standalone");
        assert_eq!(built.warnings().len(), 0);
        assert_eq!(sheet.bands.len(), 5);
        let cornice = sheet.band("cornice").expect("cornice band");
        let (v0, v1) = cornice.uv_bounds_inset(512);
        assert!(v0 > cornice.v_min && v1 < cornice.v_max);

        let lib = MaterialGraphLibrary::default();
        let textures = bake(&BakeRequest {
            graph: &sheet.graph,
            library: &lib,
            params: &BTreeMap::new(),
            resolution: 256,
            mips: false,
            threads: threads(),
        })
        .expect("trim sheet bakes cleanly");
        assert_eq!(textures.resolution, 256);
        assert!(textures.height.is_some());
    }

    #[test]
    fn composed_trim_sheet_packs_stdlib_bands_and_bakes() {
        let mut lib = stdlib::graphs();
        let composed = TrimSheet::new("test:facade-trim")
            .band(TrimBandSpec::new("baseboard", "library:ashlar-blocks", 4))
            .band(TrimBandSpec::new("sill", "library:formed-concrete", 3))
            .band(TrimBandSpec::new("frieze", "library:painted-metal", 5))
            .band(TrimBandSpec::new("cornice", "library:stone-cladding", 4))
            .build()
            .expect("composed trim sheet builds");

        assert_eq!(composed.bands.len(), 4);
        let sill = composed.band("sill").expect("sill");
        assert!((sill.v_min - 0.25).abs() < 1e-6);
        assert!((sill.v_max - 0.4375).abs() < 1e-6);

        let built = composed.validate(&lib).expect("validates against stdlib");
        assert_eq!(built.warnings().len(), 0);

        let textures = bake(&BakeRequest {
            graph: &composed.graph,
            library: &lib,
            params: &BTreeMap::new(),
            resolution: 512,
            mips: false,
            threads: threads(),
        })
        .expect("composed trim sheet bakes against stdlib");
        assert_eq!(textures.resolution, 512);
        lib.insert(composed.graph);
        assert!(lib.check().is_ok());
    }

    /// A band is the same band whatever is stacked beside it: swapping the
    /// top band for another leaves every texel of the bottom one alone,
    /// including the rows that face the top band across the `v` wrap and
    /// the rows under the band above.
    #[test]
    fn a_composed_band_does_not_see_its_neighbours() {
        let lib = stdlib::graphs();
        let sheet = |top: &str| {
            TrimSheet::new("test:neighbours")
                .band(TrimBandSpec::new("base", "library:formed-concrete", 1))
                .band(TrimBandSpec::new("top", top, 1))
                .build()
                .expect("builds")
                .validate(&lib)
                .expect("validates")
        };
        let rough = sheet("library:ashlar-blocks");
        let smooth = sheet("library:painted-metal");
        // The bottom band's half of the sheet, all of it.
        let rows = 0..RESOLUTION / 2;
        for port in ["occlusion", "base_color", "height"] {
            let difference = worst(
                &rows_of(&rough, port, rows.clone()),
                &rows_of(&smooth, port, rows.clone()),
            );
            assert!(
                difference < 1e-6,
                "the bottom band's {port} moved by {difference} when the top band changed"
            );
        }
    }

    /// Each band of the architectural sheet is shaded as if it were the
    /// whole sheet: the plinth's occlusion and colour, read on the sheet, are
    /// the plinth's own, the rows across the wrap from the cornice included.
    #[test]
    fn an_architectural_band_is_shaded_as_if_alone() {
        let sheet = architectural_trim_sheet()
            .expect("builds")
            .graph
            .build()
            .expect("validates");
        for (band, v_min, v_max) in ARCHITECTURAL_BANDS {
            let alone = limestone_band(
                architectural_profiles(MaterialGraph::builder("test:alone")),
                band,
            )
            .output(
                PbrOutput::new()
                    .base_color(format!("{band}_col"))
                    .occlusion(format!("{band}_ao"))
                    .height(format!("{band}_height")),
            )
            .build()
            .expect("validates");
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "band bounds in 0..=1 of a 128 texel plane"
            )]
            let rows = (v_min * f64::from(RESOLUTION)).ceil() as u32
                ..(v_max * f64::from(RESOLUTION)).floor() as u32;
            for port in ["occlusion", "base_color"] {
                let difference = worst(
                    &rows_of(&sheet, port, rows.clone()),
                    &rows_of(&alone, port, rows.clone()),
                );
                assert!(
                    difference < 1e-5,
                    "the {band}'s {port} differs from the {band} alone by {difference}"
                );
            }
        }
    }

    #[test]
    fn a_band_inset_reaches_as_far_as_the_mip_level_it_is_sampled_at() {
        let band = TrimBandRegion {
            name: "band".to_owned(),
            v_min: 0.25,
            v_max: 0.5,
        };
        // One and a half texels of the level, and one more for the normal
        // map's central difference, in texels of a 256 texel base level.
        for (level, texels) in [(0, 2.5), (1, 4.0), (3, 13.0)] {
            let (low, high) = band
                .uv_bounds_inset_to_level(256, level)
                .expect("a quarter of the sheet keeps a strip");
            assert!(
                (low - (0.25 + texels / 256.0)).abs() < 1e-12,
                "level {level}"
            );
            assert!(
                (high - (0.5 - texels / 256.0)).abs() < 1e-12,
                "level {level}"
            );
        }
        assert_eq!(
            band.uv_bounds_inset(256),
            (0.25 + 2.5 / 256.0, 0.5 - 2.5 / 256.0)
        );
        // A strip a level's reach can cross is refused rather than handed back
        // as if it were clean.
        assert_eq!(band.uv_bounds_inset_to_level(256, 6), None);
        assert_eq!(band.uv_bounds_inset(4), (0.25, 0.5));
    }
}
