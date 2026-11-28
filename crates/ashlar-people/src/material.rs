//! Material slot bindings unified with `ashlar-surface`.
//!
//! Each generated primitive declares a [`MaterialBinding`] (content key +
//! optional [`ashlar_surface::ParamValue`] overrides) alongside a lightweight
//! [`PbrFallback`] so standalone tools, glTF exports, and fallback viewers
//! always render sensible PBR values even without an external material library.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A typed parameter override for a procedural material graph — re-exported
/// directly from [`ashlar_surface::ParamValue`] so people and architectural
/// materials share one vocabulary.
pub use ashlar_surface::ParamValue as MaterialParam;

/// Binding of a mesh primitive to a named procedural material key and optional
/// parameter overrides (convertible directly to [`ashlar_surface::Binding`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialBinding {
    /// Content key in a material library (e.g. `"skin:human"`, `"cloth:linen"`).
    pub material: String,
    /// Per-instance graph parameter overrides (e.g. dye tint, wear, seed).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, MaterialParam>,
    /// Standalone PBR fallback values for viewers and glTF export.
    #[serde(default)]
    pub fallback: PbrFallback,
}

impl MaterialBinding {
    /// Create a binding with a material key and PBR fallback.
    pub fn new(material: impl Into<String>, fallback: PbrFallback) -> Self {
        Self {
            material: material.into(),
            params: BTreeMap::new(),
            fallback,
        }
    }

    /// Convert this binding's material key and graph parameter overrides into
    /// an [`ashlar_surface::Binding`].
    pub fn to_surface_binding(&self) -> ashlar_surface::Binding {
        let mut binding = ashlar_surface::Binding::new(self.material.clone());
        for (name, &value) in &self.params {
            binding.params.insert(name.clone(), value);
        }
        binding
    }

    /// Whether the vertical texture coordinate tiles on equipment. U tiles by default.
    pub fn repeats_v(&self) -> bool {
        self.params.get("repeat_v") == Some(&MaterialParam::Bool(true))
    }

    /// Whether the reverse face of an equipment primitive is visible.
    pub fn is_double_sided(&self) -> bool {
        self.params.get("double_sided") == Some(&MaterialParam::Bool(true))
    }

    /// Attach a per-instance parameter override.
    #[must_use]
    pub fn with_param(mut self, name: impl Into<String>, value: MaterialParam) -> Self {
        self.params.insert(name.into(), value);
        self
    }
}

/// Baseline PBR material properties used when no external material graph is
/// bound (and exported as base glTF 2.0 metallic-roughness factors).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PbrFallback {
    /// Linear RGBA base colour factor.
    pub base_color: [f32; 4],
    /// Metallic factor in `[0, 1]`.
    pub metallic: f32,
    /// Perceptual roughness factor in `[0, 1]`.
    pub roughness: f32,
    /// Index of refraction (e.g. `1.4` for skin, `1.336` for cornea).
    pub ior: f32,
    /// Optional clearcoat intensity (e.g. wet cornea or lacquered plate).
    pub clearcoat: f32,
    /// Optional clearcoat roughness.
    pub clearcoat_roughness: f32,
}

impl Default for PbrFallback {
    fn default() -> Self {
        Self {
            base_color: [0.75, 0.75, 0.75, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            ior: 1.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
        }
    }
}
