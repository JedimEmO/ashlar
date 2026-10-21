//! Anti-tiling: a baked material that does not show its repeat.
//!
//! A baked texture set repeats every tile, two to four metres for most wall
//! graphs, and a long facade shows the same stain fifty times in a row. A
//! [`MaterialDefinition`](ashlar::MaterialDefinition) that sets
//! [`anti_tiling`](ashlar::MaterialDefinition::anti_tiling) is drawn instead as
//! an [`AntiTilingMaterial`]: Bevy's [`StandardMaterial`] with the base colour,
//! normal and ORM maps moved onto an extension whose fragment reads them
//! through a random lattice, and a slow world-space variation over the albedo.
//! A definition without it is a plain `StandardMaterial` exactly as before, so
//! nothing changes for a library that does not ask.
//!
//! # How it reads
//!
//! **Stochastic.** The surface, in texture repeats, is cut into a triangular
//! lattice of [`AntiTiling::cells_per_repeat`](ashlar::AntiTiling) cells a
//! repeat (Heitz and Neyret's layout). Each lattice vertex reads the maps at
//! an offset of its own, a hash of the vertex, and optionally turned by a
//! random quarter turn; a fragment blends the three reads of the triangle it
//! lies in by its barycentric weights, cubed so the blend zones stay narrow.
//! The colour is renormalised about the map's mean, its last mip, so the blend
//! keeps the contrast three averaged reads would lose (Quilez's
//! variance-preserving average). A turned read turns its normal back.
//!
//! **Macro variation.** Two octaves of value noise in world space, at
//! [`AntiTiling::macro_metres`](ashlar::AntiTiling) and a third of it,
//! multiply the albedo by up to `1 +- macro_strength`, and the roughness the
//! other way by half that, so a whole facade is not one flat tone. It is
//! anchored to the render world: a game that moves its origin moves the
//! pattern with it.
//!
//! Both are the terrain's in the game this was written for, ported onto a
//! standard material.
//!
//! # What it costs, and what it keeps
//!
//! Nine texture reads a fragment where a standard material makes three, plus
//! one of the last mip, and the hashes. A definition that turns `stochastic`
//! off keeps three reads and pays for the macro variation alone.
//!
//! Everything else is the standard material's: constants, `uv_transform`, the
//! emissive map and its exposure, alpha, double-sidedness, fog, lights and
//! shadows received. The **prepass** draws the same reads, so a mask cuts out
//! the same texels in the depth, normal and shadow passes, and a normal
//! prepass writes the same bent normal; an opaque surface's depth and shadow
//! passes have no fragment stage at all, as a standard material's do not.
//! The material is always **forward**: its maps are not where Bevy's deferred
//! prepass would look for them, so a deferred camera draws it in its forward
//! pass beside the deferred geometry. The normal map is read as three
//! channels, which is what the content step writes; a two-channel map (BC5 or
//! RG) is not rebuilt from its red and green as Bevy's own read would.
//!
//! # Where it lives in a game
//!
//! The material is not in `Assets<StandardMaterial>`. A piece that wears one
//! carries a [`MeshMaterial3d`] of [`AntiTilingMaterial`], and its standard
//! half is [`ExtendedMaterial::base`]: a system that dims emissive materials
//! at dawn, say, queries `Assets<AntiTilingMaterial>` beside
//! `Assets<StandardMaterial>` and edits `base`. [`MaterialHandle`](crate::MaterialHandle)
//! is the handle the building and prop paths hand back for either.

use bevy::{
    asset::uuid::Uuid,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::{Shader, ShaderRef},
};

/// The id the anti-tiling shader is registered under: a random constant, like
/// the impostor's, so it collides with nothing else.
const ANTI_TILING_SHADER: Uuid = Uuid::from_u128(0x3b8e_f2a4_71c9_4d05_9e6b_c1a2_5f70_d4e3);

/// A weak handle to the shader. The plugin's insert owns the asset.
fn shader_handle() -> Handle<Shader> {
    Handle::Uuid(ANTI_TILING_SHADER, std::marker::PhantomData)
}

/// The shader's text, both passes in one module.
pub const WGSL: &str = include_str!("anti_tiling.wgsl");

/// How much of the macro variation's albedo strength goes to roughness, the
/// other way: a patch darker by a tenth is rougher by a twentieth, which reads
/// as grime rather than as a second pattern.
const ROUGHNESS_SHARE: f32 = 0.5;

/// The uniform block the shader reads, as three `vec4` rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct AntiTilingUniform {
    /// One where reads go through the lattice, one where they may turn, the
    /// lattice cells a repeat, and one where the normal map's green is in the
    /// bake's convention and is flipped to OpenGL's.
    pub lattice: Vec4,
    /// The macro variation's wavelength in metres, its albedo strength and its
    /// roughness strength; the fourth is unused.
    pub variation: Vec4,
    /// One for each of the base colour, normal and ORM maps that is bound, and
    /// one where the occlusion is the ORM map's red.
    pub maps: Vec4,
}

/// The anti-tiling half of an [`AntiTilingMaterial`]: the three maps the
/// fragment reads through the lattice, and how.
///
/// Bindless where the adapter has binding arrays, so every anti-tiled
/// material of a slab shares one bind group and Bevy batches across them;
/// without them (the browser) Bevy falls back to one bind group each and the
/// same shader reads plain bindings. The numbers sit clear of
/// `StandardMaterial`'s: its bindings run to 30 and its index table is bound
/// at 0 and its data array at 10, so these start at 50 and the table is at
/// 100 with the data array at 101.
#[derive(Asset, AsBindGroup, Clone, Debug, TypePath)]
#[data(50, AntiTilingUniform, binding_array(101))]
#[bindless(index_table(range(50..57), binding(100)))]
pub struct AntiTilingExtension {
    /// The settings; see [`AntiTilingUniform`].
    pub uniform: AntiTilingUniform,
    /// The sRGB base colour map, with its own sampler.
    #[texture(51)]
    #[sampler(52)]
    pub base_color: Option<Handle<Image>>,
    /// The linear tangent-space normal map.
    #[texture(53)]
    #[sampler(54)]
    pub normal: Option<Handle<Image>>,
    /// The linear occlusion, roughness and metallic map.
    #[texture(55)]
    #[sampler(56)]
    pub orm: Option<Handle<Image>>,
}

impl From<&AntiTilingExtension> for AntiTilingUniform {
    fn from(extension: &AntiTilingExtension) -> Self {
        extension.uniform
    }
}

/// A standard material whose maps are read without showing their repeat. See
/// the [module documentation](self).
pub type AntiTilingMaterial = ExtendedMaterial<StandardMaterial, AntiTilingExtension>;

impl MaterialExtension for AntiTilingExtension {
    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_handle().into()
    }
}

/// `material` drawn with `settings`: its base colour, normal and ORM maps
/// moved onto the extension, and everything else left on the base.
///
/// The occlusion map moves with the ORM map when the two are the same image,
/// which is what [`create_material`](crate::create_material) makes of a
/// packed map; a separate occlusion map stays on the base and is read plainly.
/// Quarter turns are only taken where the repeat is square, because a turned
/// read of an oblong tile is a stretched one. The base is made forward; see
/// the module documentation.
pub fn anti_tile(
    mut material: StandardMaterial,
    settings: &ashlar::AntiTiling,
) -> AntiTilingMaterial {
    let base_color = material.base_color_texture.take();
    let normal = material.normal_map_texture.take();
    let orm = material.metallic_roughness_texture.take();
    let packed = orm.is_some() && material.occlusion_texture == orm;
    if packed {
        material.occlusion_texture = None;
    }
    let scale = material.uv_transform.matrix2;
    let square = scale.x_axis.y.abs() < 1e-6
        && scale.y_axis.x.abs() < 1e-6
        && (scale.x_axis.x - scale.y_axis.y).abs() <= 1e-6 * scale.x_axis.x.abs();
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let uniform = AntiTilingUniform {
        lattice: Vec4::new(
            flag(settings.stochastic),
            flag(settings.stochastic && settings.rotate && square),
            settings.cells_per_repeat,
            flag(material.flip_normal_map_y),
        ),
        variation: Vec4::new(
            settings.macro_metres,
            settings.macro_strength,
            settings.macro_strength * ROUGHNESS_SHARE,
            0.0,
        ),
        maps: Vec4::new(
            flag(base_color.is_some()),
            flag(normal.is_some()),
            flag(orm.is_some()),
            flag(packed),
        ),
    };
    material.opaque_render_method = bevy::material::OpaqueRendererMethod::Forward;
    AntiTilingMaterial {
        base: material,
        extension: AntiTilingExtension {
            uniform,
            base_color,
            normal,
            orm,
        },
    }
}

/// Teaches an app to draw [`AntiTilingMaterial`]: the material plugin and the
/// shader.
///
/// [`AshlarPlugin`](crate::baked::AshlarPlugin) adds it. A game that uploads
/// buildings itself through [`drawables`](crate::drawables) adds this one.
/// Adding it twice, in either order, is harmless: it is not a unique plugin,
/// and the material plugin under it is added once.
pub struct AntiTilingPlugin;

impl Plugin for AntiTilingPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MaterialPlugin<AntiTilingMaterial>>() {
            app.add_plugins(MaterialPlugin::<AntiTilingMaterial>::default());
        }
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shader is inserted in `finish`, for the impostor's reason:
    /// `Assets<Shader>` is another plugin's, and an app without it has no
    /// renderer to need one.
    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        shaders
            .insert(
                shader_handle().id(),
                Shader::from_wgsl(WGSL, "ashlar/anti_tiling.wgsl"),
            )
            .unwrap_or_else(|error| panic!("registering the anti-tiling shader: {error}"));
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "flags and settings carried into the uniform as exactly the numbers written"
)]
mod tests {
    use super::*;

    fn textured() -> StandardMaterial {
        let map = |index: u128| {
            Some(Handle::<Image>::Uuid(
                Uuid::from_u128(index),
                std::marker::PhantomData,
            ))
        };
        let orm = map(3);
        StandardMaterial {
            base_color_texture: map(1),
            normal_map_texture: map(2),
            metallic_roughness_texture: orm.clone(),
            occlusion_texture: orm,
            emissive_texture: map(4),
            flip_normal_map_y: true,
            uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(0.5)),
            ..default()
        }
    }

    #[test]
    fn the_three_maps_move_to_the_extension_and_the_rest_stays() {
        let material = anti_tile(textured(), &ashlar::AntiTiling::default());
        let base = &material.base;
        assert!(base.base_color_texture.is_none());
        assert!(base.normal_map_texture.is_none());
        assert!(base.metallic_roughness_texture.is_none());
        assert!(base.occlusion_texture.is_none(), "packed with the ORM map");
        assert!(base.emissive_texture.is_some(), "emissive is read plainly");
        let extension = &material.extension;
        assert!(extension.base_color.is_some() && extension.normal.is_some());
        assert!(extension.orm.is_some());
        assert_eq!(extension.uniform.maps, Vec4::ONE);
        // Stochastic, no turns by default, two cells, green flipped.
        assert_eq!(extension.uniform.lattice, Vec4::new(1.0, 0.0, 2.0, 1.0));
        assert_eq!(
            extension.uniform.variation,
            Vec4::new(24.0, 0.12, 0.06, 0.0)
        );
    }

    #[test]
    fn a_separate_occlusion_map_stays_and_turns_need_a_square_repeat() {
        let separate = StandardMaterial {
            occlusion_texture: Some(Handle::Uuid(Uuid::from_u128(9), std::marker::PhantomData)),
            ..textured()
        };
        let turning = ashlar::AntiTiling {
            rotate: true,
            ..ashlar::AntiTiling::default()
        };
        let material = anti_tile(separate, &turning);
        assert!(material.base.occlusion_texture.is_some());
        assert_eq!(material.extension.uniform.maps.w, 0.0);
        assert_eq!(material.extension.uniform.lattice.y, 1.0, "square: turns");

        let oblong = StandardMaterial {
            uv_transform: bevy::math::Affine2::from_scale(Vec2::new(0.5, 0.25)),
            ..textured()
        };
        let material = anti_tile(oblong, &turning);
        assert_eq!(material.extension.uniform.lattice.y, 0.0, "oblong: none");
    }

    #[test]
    fn a_plain_material_binds_no_maps() {
        let material = anti_tile(
            StandardMaterial::default(),
            &ashlar::AntiTiling::macro_only(),
        );
        assert_eq!(material.extension.uniform.maps, Vec4::ZERO);
        assert_eq!(material.extension.uniform.lattice.x, 0.0);
    }

    #[test]
    fn the_shader_has_both_passes_and_the_bindings_the_extension_declares() {
        assert!(WGSL.contains("#ifdef PREPASS_PIPELINE"));
        assert_eq!(WGSL.matches("@fragment").count(), 3);
        // The plain bindings the extension declares, then the bindless table
        // and its data array.
        for binding in (50..=56).chain(100..=101) {
            assert!(
                WGSL.contains(&format!("@binding({binding})")),
                "binding {binding}"
            );
        }
        assert!(WGSL.contains("#ifdef BINDLESS"));
    }

    #[test]
    fn the_plugin_builds_headless_and_registers_the_shader() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .add_plugins((AntiTilingPlugin, AntiTilingPlugin));
        app.finish();
        app.cleanup();
        assert!(
            app.world()
                .resource::<Assets<Shader>>()
                .contains(shader_handle().id())
        );
        let material = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(anti_tile(textured(), &ashlar::AntiTiling::default()));
        app.update();
        assert!(
            app.world()
                .resource::<Assets<AntiTilingMaterial>>()
                .contains(&material)
        );
    }
}
