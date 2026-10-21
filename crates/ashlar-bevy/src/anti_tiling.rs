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
//! **Height gradient.** Opt-in, off by default. A wall is darker, and a little
//! warmer, in the first metre or two above the ground (splash, dirt, damp) and
//! lighter toward its cornice, the cheapest cue that a facade was painted by
//! hand. The height is measured from the *building's* base, not the piece's
//! origin, because a piece sits at its element's placement, a storey up or at
//! the centre of a merged group: `tag_bases` writes the base's world height
//! into each piece's [`MeshTag`] (the bits of an `f32`, `0` meaning untagged,
//! which the shader reads as the piece's own origin). It is a few ALU in the
//! fragment and no read; the dials are
//! [`AntiTilingUniform::gradient`] and [`AntiTilingUniform::warm`], set by the
//! game from its look data.
//!
//! The macro variation and the repeat-breaking are the terrain's in the game
//! this was written for, ported onto a standard material.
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
//! channels; one whose blue reads exactly zero is a two-channel map (BC5, which
//! is what the content step writes for a block-compressed bake), and its z is
//! rebuilt from the red and green as Bevy's own read does.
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
    camera::primitives::Aabb,
    mesh::{Mesh3d, MeshTag},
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

/// The uniform block the shader reads, as four `vec4` rows.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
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
    /// A colour for the shade in `xyz`: a linear multiplier on the indirect
    /// diffuse, one (the default) leaving it alone. A game that tints its
    /// shade writes it from the material's owner each time the tint moves;
    /// the shader multiplies the occlusion by it, one multiply, no read.
    pub shade: Vec4,
    /// The vertical gradient, painted from a building's base (see
    /// [`BUILDING_BASE`](crate::anti_tiling) and the module documentation):
    /// `x` the metres of ground grime at the foot, `y` how much darker the
    /// foot is than the wall (0 to 1), `z` the metres above the grime over
    /// which the wall lifts toward the cornice, `w` how much lighter the
    /// cornice is (0 to 1). Zero in `y` and `w` (the default) draws no gradient.
    pub gradient: Vec4,
    /// The colour lean of the grime in `xyz`, a multiplier on the albedo at
    /// the foot (a warm brown is above one in red, under one in blue); one
    /// leans nothing. `w` is unused.
    pub warm: Vec4,
}

impl Default for AntiTilingUniform {
    fn default() -> Self {
        Self {
            lattice: Vec4::ZERO,
            variation: Vec4::ZERO,
            maps: Vec4::ZERO,
            shade: Vec4::ONE,
            gradient: Vec4::new(1.5, 0.0, 6.0, 0.0),
            warm: Vec4::ONE,
        }
    }
}

/// The anti-tiling half of an [`AntiTilingMaterial`]: the three maps the
/// fragment reads through the lattice, and how.
#[derive(Asset, AsBindGroup, Clone, Debug, TypePath)]
pub struct AntiTilingExtension {
    /// The settings; see [`AntiTilingUniform`].
    #[uniform(100)]
    pub uniform: AntiTilingUniform,
    /// The sRGB base colour map, with its own sampler.
    #[texture(101)]
    #[sampler(102)]
    pub base_color: Option<Handle<Image>>,
    /// The linear tangent-space normal map.
    #[texture(103)]
    #[sampler(104)]
    pub normal: Option<Handle<Image>>,
    /// The linear occlusion, roughness and metallic map.
    #[texture(105)]
    #[sampler(106)]
    pub orm: Option<Handle<Image>>,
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
        shade: Vec4::ONE,
        gradient: AntiTilingUniform::default().gradient,
        warm: Vec4::ONE,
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

/// The tag of a piece that wears no gradient: the shader reads it as one
/// everywhere. See [`NoHeightGradient`].
pub const NO_GRADIENT_TAG: u32 = u32::MAX;

/// On a building or prop root whose pieces are not measured from its own
/// height, so `tag_bases` leaves them without a gradient: a merged far-field
/// mesh in world heights (a city's skyline) has no single base, and a gradient
/// measured from the root's would be wrong all over it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NoHeightGradient;

/// The `MeshTag` that says a piece's building stands at world height `y`: the
/// float's bits, with `-0.0` for exactly zero so a tag is never `0`, which
/// the shader reads as untagged.
#[must_use]
pub fn base_tag(y: f32) -> u32 {
    if y == 0.0 {
        (-0.0f32).to_bits()
    } else {
        y.to_bits()
    }
}

/// Marks a root whose base has been measured from every piece's bounds, so
/// [`tag_bases`] only looks at it again when it moves.
#[derive(Component)]
struct BaseMeasured;

/// The lowest world height of a box under a transform: the centre's height
/// less the most the box's half extents can reach down through the
/// transform's rows.
fn lowest_y(global: &GlobalTransform, aabb: &Aabb) -> f32 {
    let affine = global.affine();
    let m = affine.matrix3;
    let centre = affine.transform_point3a(aabb.center).y;
    let reach = m.x_axis.y.abs() * aabb.half_extents.x
        + m.y_axis.y.abs() * aabb.half_extents.y
        + m.z_axis.y.abs() * aabb.half_extents.z;
    centre - reach
}

/// Tags the pieces of each spawned building and prop with the world height of
/// its base, for the shader's gradient, and only those that draw an
/// [`AntiTilingMaterial`]: a prop that moves every frame and has no use for the
/// gradient (a held weapon) is left alone.
///
/// The base is the lowest point of any piece's bounds, not the root's own
/// height: a baked building's frame is not always its ground (a terraced
/// block's pieces can stand tens of metres over its root), and a piece's own
/// origin is its element's placement, a storey up or the middle of a merged
/// group. A root is measured once its pieces all carry bounds (a cooked file
/// records them, an old one has them computed a frame later), and again when
/// it moves.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn tag_bases(
    mut commands: Commands,
    roots: Query<
        (
            Entity,
            Ref<GlobalTransform>,
            Ref<Children>,
            Has<NoHeightGradient>,
            Has<BaseMeasured>,
        ),
        (
            Or<(
                With<crate::baked::AshlarBuilding>,
                With<crate::prop::AshlarProp>,
            )>,
            With<crate::baked::AshlarSpawned>,
        ),
    >,
    meshes: Query<(&GlobalTransform, Option<&Aabb>), With<Mesh3d>>,
    pieces: Query<Option<&MeshTag>, With<MeshMaterial3d<AntiTilingMaterial>>>,
) {
    for (root, global, children, flat, measured) in &roots {
        if measured && !global.is_changed() && !children.is_changed() {
            continue;
        }
        let mut all_bounded = true;
        let mut lowest: Option<f32> = None;
        for child in children.iter() {
            if let Ok((at, aabb)) = meshes.get(child) {
                let y = if let Some(aabb) = aabb {
                    lowest_y(at, aabb)
                } else {
                    all_bounded = false;
                    at.translation().y
                };
                lowest = Some(lowest.map_or(y, |low| low.min(y)));
            }
        }
        let base = lowest.unwrap_or_else(|| global.translation().y);
        let tag = if flat {
            NO_GRADIENT_TAG
        } else {
            base_tag(base)
        };
        for child in children.iter() {
            if let Ok(have) = pieces.get(child)
                && have.is_none_or(|t| t.0 != tag)
            {
                commands.entity(child).insert(MeshTag(tag));
            }
        }
        if all_bounded && !measured {
            commands.entity(root).insert(BaseMeasured);
        }
    }
}

/// Marks that the base-tagging system is installed, so adding the plugin
/// twice does not run it twice.
#[derive(Resource)]
struct BaseTagging;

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
        if !app.world().contains_resource::<BaseTagging>() {
            app.insert_resource(BaseTagging).add_systems(
                PostUpdate,
                tag_bases.after(bevy::transform::TransformSystems::Propagate),
            );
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
        for binding in 100..=106 {
            assert!(
                WGSL.contains(&format!("@binding({binding})")),
                "binding {binding}"
            );
        }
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
