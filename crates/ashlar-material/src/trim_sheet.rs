//! Horizontal architectural trim-sheet composition and standard trim graphs.
//!
//! A trim sheet packs several horizontal architectural moldings, cornices,
//! friezes, sills and baseboards into one tileable `[0, 1)^2` PBR texture set
//! so swept profiles (`ashlar::sweep::Sweep`) and panel faces mapped with
//! `ashlar::UvMode::TrimBand { v_min, v_max, u_scale }` share one material
//! bind group and one draw batch across an entire building.

use std::collections::BTreeMap;

use crate::{
    BlendMode, Channel, GraphError, Material, MaterialGraph, MaterialGraphLibrary, MathOp,
    ParamValue, PbrOutput, SurfaceOutput,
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
    /// Return `(v_min, v_max)` inset by one texel on each edge at `resolution`
    /// so mipmapped bilinear filtering never bleeds into adjacent trim bands.
    #[must_use]
    pub fn uv_bounds_inset(&self, resolution: u32) -> (f64, f64) {
        let pad = 1.0 / f64::from(resolution.max(64));
        let span = self.v_max - self.v_min;
        if span <= pad * 4.0 {
            (self.v_min, self.v_max)
        } else {
            (self.v_min + pad, self.v_max - pad)
        }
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
    /// Tileable trim-sheet material graph ready to insert into a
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

/// Builder that composes multiple horizontal [`TrimBandSpec`]s into one
/// tileable PBR [`Material`] with carved seam bevels and horizon AO.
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
                let mut sg = Subgraph {
                    graph: band.graph.clone(),
                    params: band.params.clone(),
                    inputs: BTreeMap::new(),
                    output: out,
                };
                let _ = &mut sg;
                Transform::new(sg)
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

            // Carve a crisp bevel groove along the band seam so moldings cast
            // real normal & horizon-AO relief.
            if band.groove_depth > 0.0 {
                let dist_id = format!("b{idx}_sdist");
                let lip_id = format!("b{idx}_slip");
                builder = builder
                    .node(
                        &dist_id,
                        Math::unary(MathOp::Abs, Math::new(MathOp::Sub, "v_coord", v_min as f32)),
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

        builder = builder
            .node(
                "sheet_ao",
                Blend::new(
                    BlendMode::Multiply,
                    &acc_occ,
                    OcclusionFromHeight::new(&acc_height)
                        .radius(0.016)
                        .strength(0.85),
                ),
            )
            .output(
                PbrOutput::new()
                    .base_color(&acc_color)
                    .roughness(&acc_rough)
                    .metallic(&acc_metal)
                    .occlusion("sheet_ao")
                    .height(&acc_height)
                    .normal_strength(self.normal_strength),
            );

        Ok(CompiledTrimSheet {
            graph: builder.into_graph(),
            bands: regions,
        })
    }
}

/// Build a standalone, self-contained 5-band classical architectural limestone
/// trim sheet (`"trim:architectural"`) with carved `plinth`, `sill`, `dentil`,
/// `frieze` (fluted), and stepped `cornice` bands.
///
/// Requires zero external subgraphs and returns both the ready-to-bake
/// [`Material`] and the [`TrimBandRegion`] lookup table for
/// `ashlar::UvMode::TrimBand`.
///
/// # Errors
///
/// Returns [`GraphError`] only if internal graph validation fails.
#[expect(
    clippy::too_many_lines,
    reason = "constructs the complete self-contained 5-band architectural limestone material graph"
)]
pub fn architectural_trim_sheet() -> Result<CompiledTrimSheet, GraphError> {
    let mut bands = BTreeMap::new();
    for (name, v_min, v_max) in [
        ("plinth", 0.0, 0.25),
        ("sill", 0.25, 0.4375),
        ("dentil", 0.4375, 0.5625),
        ("frieze", 0.5625, 0.8125),
        ("cornice", 0.8125, 1.0),
    ] {
        bands.insert(
            name.to_owned(),
            TrimBandRegion {
                name: name.to_owned(),
                v_min,
                v_max,
            },
        );
    }

    let graph = MaterialGraph::builder("trim:architectural")
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("stone_macro", Noise::value().period(8))
        .node("stone_fine", Noise::value().period(64))
        .node(
            "stone_grain",
            Blend::new(BlendMode::Add, "stone_macro", "stone_fine").opacity(0.35),
        )
        // Plinth [0.00 .. 0.25]: bevelled ashlar base course with vertical joints every 1/4 repeat.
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
        // Sill [0.25 .. 0.4375]: projected drip molding profile in v.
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
        // Dentil [0.4375 .. 0.5625]: 16 carved rectangular dentil blocks across u.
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
        // Frieze [0.5625 .. 0.8125]: subtle horizontal stone flutes + bronze inlay strip.
        .node(
            "frieze_flute",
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
        // Cornice [0.8125 .. 1.00]: three stepped classical fascia & ogee moldings.
        .node(
            "cornice_local",
            Levels::new("v").in_range(0.8125, 1.0).out_range(0.0, 1.0),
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
        // Stack bands vertically by v thresholds.
        .node("m_sill", Math::new(MathOp::Step, "v", 0.25))
        .node("m_dentil", Math::new(MathOp::Step, "v", 0.4375))
        .node("m_frieze", Math::new(MathOp::Step, "v", 0.5625))
        .node("m_cornice", Math::new(MathOp::Step, "v", 0.8125))
        .node(
            "h_1",
            Blend::new(BlendMode::Normal, "plinth_h", "sill_h").opacity("m_sill"),
        )
        .node(
            "h_2",
            Blend::new(BlendMode::Normal, "h_1", "dentil_h").opacity("m_dentil"),
        )
        .node(
            "h_3",
            Blend::new(BlendMode::Normal, "h_2", "frieze_flute").opacity("m_frieze"),
        )
        .node(
            "h_4",
            Blend::new(BlendMode::Normal, "h_3", "cornice_h").opacity("m_cornice"),
        )
        .node(
            "height",
            Levels::new(Blend::new(BlendMode::Add, "h_4", "stone_fine").opacity(0.06))
                .in_range(0.0, 1.06)
                .out_range(0.05, 0.98),
        )
        .node(
            "peaks",
            Curvature::peaks("height").radius(0.008).strength(3.0),
        )
        .node(
            "cavity",
            Curvature::cavity("height").radius(0.010).strength(3.0),
        )
        .node(
            "stone_col",
            Colorize::new("stone_grain")
                .gradient([(0.0, [0.52, 0.49, 0.43]), (1.0, [0.71, 0.67, 0.60])]),
        )
        .node(
            "worn_col",
            Blend::new(
                BlendMode::Screen,
                Blend::new(
                    BlendMode::Multiply,
                    "stone_col",
                    Levels::new("cavity")
                        .in_range(0.0, 1.0)
                        .out_range(1.0, 0.62),
                ),
                Levels::new("peaks").in_range(0.0, 1.0).out_range(0.0, 0.22),
            ),
        )
        .node(
            "ao",
            OcclusionFromHeight::new("height")
                .radius(0.018)
                .strength(0.9),
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MaterialGraphLibrary,
        bake::{BakeRequest, bake},
        stdlib,
    };

    #[test]
    fn architectural_trim_sheet_builds_tiles_and_bakes() {
        let sheet = architectural_trim_sheet().expect("valid architectural trim sheet");
        let built = sheet.graph.clone().build().expect("builds standalone");
        assert!(built.warnings().is_empty());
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
            threads: None,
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
        assert!(built.warnings().is_empty());

        let textures = bake(&BakeRequest {
            graph: &composed.graph,
            library: &lib,
            params: &BTreeMap::new(),
            resolution: 512,
            mips: false,
            threads: None,
        })
        .expect("composed trim sheet bakes against stdlib");
        assert_eq!(textures.resolution, 512);
        lib.insert(composed.graph);
        assert!(lib.check().is_ok());
    }
}
