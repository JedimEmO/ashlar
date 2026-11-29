//! `PainterlyMaterial`: the game's own look, one Bevy material for buildings and people.

use bevy::{
    asset::embedded_asset,
    math::Affine2,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};

/// The main pass's fragment stage.
const SHADER: &str = "embedded://painterly/painterly.wesl";
/// The prepass and shadow pass fragment stage, which cuts masked surfaces out.
const PREPASS: &str = "embedded://painterly/painterly_prepass.wesl";

/// Registers the material and its two shaders.
pub struct PainterlyPlugin;

impl Plugin for PainterlyPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "painterly.wesl");
        embedded_asset!(app, "painterly_prepass.wesl");
        app.add_plugins(MaterialPlugin::<PainterlyMaterial>::default());
    }
}

/// The uniform block. Keep in step with `Painterly` in both shaders.
#[derive(Clone, Copy, Debug, ShaderType)]
pub struct PainterlyUniform {
    /// Linear base colour and alpha.
    pub base_color: Vec4,
    /// Stroke width in metres, stroke contrast, rim strength, saturation.
    pub style: Vec4,
    /// The UV transform's 2x2 part, column by column.
    pub uv_matrix: Vec4,
    /// The UV transform's offset, the alpha cut-off (0 for none), and 1 when alpha blends.
    pub offset: Vec4,
    /// The mip bias the albedo map is read at, 1 for hair tips that fade or 2 for glass,
    /// the band softness,
    /// and 1 where the frame pass may draw creases.
    pub paint: Vec4,
}

/// How strokes are laid on a surface.
#[derive(Clone, Copy, Debug)]
pub struct Brush {
    /// The width of a stroke, in metres.
    pub width: f32,
    /// How far a stroke lifts or darkens the albedo, 0 to 1.
    pub contrast: f32,
    /// The rim light's strength.
    pub rim: f32,
    /// The saturation, 1 for the albedo's own.
    pub saturation: f32,
    /// How many mip levels coarser the albedo map is read, to soften its own detail.
    pub blur: f32,
    /// How wide the step between two bands of light is, as a share of the light.
    pub softness: f32,
    /// Whether the frame pass may draw a line where the surface creases;
    /// silhouettes are drawn either way.
    pub creases: bool,
}

impl Brush {
    /// Broad strokes for walls and roofs.
    pub const BUILDING: Self = Self {
        width: 0.05,
        contrast: 0.05,
        rim: 0.2,
        saturation: 1.35,
        blur: 3.5,
        softness: 0.035,
        creases: true,
    };
    /// Long grass strokes for the ground, with no rim.
    pub const GROUND: Self = Self {
        width: 0.1,
        contrast: 0.2,
        rim: 0.0,
        saturation: 1.05,
        blur: 0.0,
        softness: 0.035,
        creases: true,
    };
    /// Finer strokes for a person.
    pub const PERSON: Self = Self {
        width: 0.02,
        contrast: 0.05,
        rim: 0.3,
        saturation: 1.25,
        blur: 0.5,
        softness: 0.035,
        creases: true,
    };
    /// Skin: the same strokes, wider steps between the bands, so a face is not cut in pieces.
    pub const SKIN: Self = Self {
        contrast: 0.03,
        saturation: 1.08,
        softness: 0.16,
        creases: false,
        ..Self::PERSON
    };
}

/// Banded diffuse light, brush strokes on the albedo, lifted saturation and a soft rim.
///
/// Fragment only: Bevy's default vertex stage draws it, so it draws cooked
/// buildings unpacked to Bevy's attributes and skinned, morphed people alike.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(PainterlyKey)]
pub struct PainterlyMaterial {
    /// The values the shaders read.
    #[uniform(0)]
    pub uniform: PainterlyUniform,
    /// The albedo map; Bevy binds white when there is none.
    #[texture(1)]
    #[sampler(2)]
    pub base_color_texture: Option<Handle<Image>>,
    /// Bevy's alpha mode.
    pub alpha_mode: AlphaMode,
    /// Whether back faces are drawn, lit from their own side.
    pub double_sided: bool,
}

/// What tells two pipelines of this material apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PainterlyKey {
    double_sided: bool,
}

impl From<&PainterlyMaterial> for PainterlyKey {
    fn from(material: &PainterlyMaterial) -> Self {
        Self {
            double_sided: material.double_sided,
        }
    }
}

impl PainterlyMaterial {
    /// The look laid over what a [`StandardMaterial`] says: its colour, its
    /// albedo map and UV transform, its alpha and its sides.
    pub fn from_standard(standard: &StandardMaterial, brush: Brush) -> Self {
        Self::new(
            standard.base_color.to_linear().to_f32_array().into(),
            standard.base_color_texture.clone(),
            standard.uv_transform,
            standard.alpha_mode,
            standard.double_sided,
            brush,
        )
    }

    /// A material from its parts. `base_color` is linear.
    pub fn new(
        base_color: Vec4,
        base_color_texture: Option<Handle<Image>>,
        uv_transform: Affine2,
        alpha_mode: AlphaMode,
        double_sided: bool,
        brush: Brush,
    ) -> Self {
        let cutoff = match alpha_mode {
            AlphaMode::Mask(cutoff) => cutoff.max(1.0e-3),
            AlphaMode::AlphaToCoverage => 0.5,
            _ => 0.0,
        };
        let blends = matches!(
            alpha_mode,
            AlphaMode::Blend | AlphaMode::Premultiplied | AlphaMode::Add | AlphaMode::Multiply
        );
        let m = uv_transform.matrix2;
        let t = uv_transform.translation;
        Self {
            uniform: PainterlyUniform {
                base_color,
                style: Vec4::new(brush.width, brush.contrast, brush.rim, brush.saturation),
                uv_matrix: Vec4::new(m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y),
                offset: Vec4::new(t.x, t.y, cutoff, if blends { 1.0 } else { 0.0 }),
                paint: Vec4::new(
                    brush.blur,
                    0.0,
                    brush.softness,
                    if brush.creases { 1.0 } else { 0.0 },
                ),
            },
            base_color_texture,
            // A coverage cut is drawn as a mask: the shader cuts at one half.
            alpha_mode: match alpha_mode {
                AlphaMode::AlphaToCoverage => AlphaMode::Mask(0.5),
                other => other,
            },
            double_sided,
        }
    }
}

impl PainterlyMaterial {
    /// Draws the surface as a flat pane of glass with one pale stroke across it.
    #[must_use]
    pub fn glass(mut self) -> Self {
        self.uniform.paint.y = 2.0;
        self
    }

    /// Thins a masked hair card toward its tip, as the people's own hair does
    /// for a card with soft edges.
    #[must_use]
    pub fn with_fading_tips(mut self) -> Self {
        self.uniform.paint.y = 1.0;
        self
    }
}

impl Material for PainterlyMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        PREPASS.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if key.bind_group_data.double_sided {
            descriptor.primitive.cull_mode = None;
        }
        Ok(())
    }
}
