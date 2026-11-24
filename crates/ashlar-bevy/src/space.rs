//! The sky of a place in space: stars over the whole sphere, a galactic band,
//! a sun and, optionally, a planet, drawn on a dome at the far plane, and the
//! environment light that sky gives.
//!
//! [`AshlarSpace`] says what the sky holds, in the world's frame and in
//! cd/m². [`space_dome_bundle`] spawns the dome that draws it and
//! [`space_environment_light`] the camera's light from it; nothing draws until
//! a game spawns the dome, so a scene with the atmosphere's sky is unchanged.
//! The plugin, which `AshlarPlugin` adds, writes the resource into every dome
//! whenever it changes.
//!
//! The shader takes no texture and no time. Stars in vacuum do not twinkle,
//! and a still must draw the same on every run. A star's spot is never smaller
//! than most of a pixel, so the temporal resolve's jitter does not make it
//! blink. The dome is drawn as the atmosphere's is, `space.wesl` keeping a
//! byte-equal copy of `sky.wesl`'s vertex and prepass stages, so a temporal
//! filter takes the stars' history from where they were.
//!
//! The environment light is evaluated on the CPU at 64 texels a face: the
//! planet's disc lit by the sun, its rim, the sun itself as three by three
//! texels holding its whole radiance, and a faint starlight floor. The stars
//! are left out; they light nothing a camera could see.

use bevy::{
    asset::{Assets, RenderAssetUsages, uuid::Uuid},
    camera::visibility::NoFrustumCulling,
    light::{GeneratedEnvironmentMapLight, NotShadowCaster, NotShadowReceiver},
    mesh::{Mesh, Mesh3d, MeshVertexBufferLayoutRef},
    pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin, MeshMaterial3d},
    prelude::*,
    render::render_resource::{
        AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderType,
        SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor,
        TextureViewDimension,
    },
    shader::{Shader, ShaderRef},
};

/// Fixed UUID under which `space.wesl` is registered.
const SPACE_SHADER_UUID: Uuid = Uuid::from_u128(0x3b1e_7c55_9a02_4f6d_b8e4_06d2_51a9_c7f3);

/// Weak handle to the embedded `space.wesl` shader.
#[must_use]
pub fn space_shader_handle() -> Handle<Shader> {
    Handle::Uuid(SPACE_SHADER_UUID, std::marker::PhantomData)
}

/// Embedded WGSL source for [`AshlarSpaceSkyMaterial`].
pub const SPACE_WESL: &str = include_str!("space.wesl");

/// Edge resolution of each face of [`space_environment_cubemap`], in texels.
pub const SPACE_CUBEMAP_SIDE: u32 = 64;

/// The illuminance starlight gives, lux, the floor of
/// [`AshlarSpace::environment_illuminance`] and of every texel of
/// [`space_environment_cubemap`].
pub const STARLIGHT: f32 = 0.01;

/// The space a camera sees: a sun, stars, a galactic band and, optionally, a
/// planet. Directions are unit vectors in the world frame, towards the thing.
/// Luminances are cd/m², multiplied by the view's exposure as Bevy's emissive
/// is.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct AshlarSpace {
    /// Unit direction towards the sun.
    pub sun: Vec3,
    /// The sun's angular radius, radians.
    pub sun_radius: f32,
    /// The sun's disc, cd/m².
    pub sun_luminance: f32,
    /// The sun's linear tint.
    pub sun_tint: [f32; 3],
    /// The share of star cells that hold a star, `0..=1`.
    pub stars: f32,
    /// The brightest star, cd/m²; the rest fall off on a heavy tail.
    pub star_luminance: f32,
    /// The galactic band's strength, `0..=1`.
    pub galaxy: f32,
    /// Unit normal of the band's great circle.
    pub galaxy_pole: Vec3,
    /// The planet, if one is in the sky.
    pub planet: Option<AshlarPlanet>,
    /// Which stars, which dust and which coastlines.
    pub seed: u32,
}

/// A planet in an [`AshlarSpace`]: a sphere lit by the sun, with oceans,
/// land, ice caps, clouds, the lights of its night side and the rim of its
/// atmosphere.
#[derive(Clone, Debug, PartialEq)]
pub struct AshlarPlanet {
    /// Unit direction to its centre.
    pub centre: Vec3,
    /// Its angular radius, radians, in `(0, 1.45]`.
    pub radius: f32,
    /// Its day side at albedo 1, cd/m².
    pub luminance: f32,
    /// The oceans' albedo.
    pub ocean: [f32; 3],
    /// The land's albedo.
    pub land: [f32; 3],
    /// The ice caps' albedo.
    pub ice: [f32; 3],
    /// The share of the surface that is land, `0..=1`.
    pub land_share: f32,
    /// Cloud cover, `0..=1`.
    pub clouds: f32,
    /// The atmosphere's colour at the rim, linear.
    pub atmosphere: [f32; 3],
    /// How bright the night side's cities are, `0..=1`.
    pub night_lights: f32,
    /// The spin axis, a unit vector.
    pub pole: Vec3,
    /// How far it has turned about the pole, radians.
    pub turn: f32,
}

impl Default for AshlarSpace {
    /// A sun from the south-west and above, a sparse field of stars and a
    /// faint band, and no planet.
    fn default() -> Self {
        Self {
            sun: Vec3::new(-0.35, 0.86, -0.37).normalize(),
            sun_radius: 0.0047,
            sun_luminance: 1.0e5,
            sun_tint: [1.0, 0.97, 0.92],
            stars: 0.35,
            star_luminance: 400.0,
            galaxy: 0.4,
            galaxy_pole: Vec3::new(0.3, 0.2, 0.93).normalize(),
            planet: None,
            seed: 0,
        }
    }
}

impl Default for AshlarPlanet {
    /// An earth-like world filling a fair part of the sky below the horizon
    /// to the north.
    fn default() -> Self {
        Self {
            centre: Vec3::new(0.0, -0.45, 0.89).normalize(),
            radius: 0.48,
            luminance: 140.0,
            ocean: [0.02, 0.06, 0.14],
            land: [0.20, 0.17, 0.11],
            ice: [0.85, 0.88, 0.92],
            land_share: 0.35,
            clouds: 0.5,
            atmosphere: [0.30, 0.55, 1.0],
            night_lights: 0.3,
            pole: Vec3::Y,
            turn: 0.0,
        }
    }
}

/// Whether `v` is a unit vector, to a rounding.
fn unit(v: Vec3) -> bool {
    v.is_finite() && (v.length() - 1.0).abs() <= 1e-3
}

/// `Err` naming `field` unless `ok`.
fn need(ok: bool, field: &str, what: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("{field} {what}"))
    }
}

/// Whether every channel of `colour` is finite and not negative.
fn colour(colour: [f32; 3]) -> bool {
    colour.iter().all(|c| c.is_finite() && *c >= 0.0)
}

/// Whether `x` lies in `0..=1`.
fn share(x: f32) -> bool {
    (0.0..=1.0).contains(&x)
}

impl AshlarPlanet {
    /// Unit directions, ranges and finite numbers; the first that fails, by
    /// field name.
    ///
    /// # Errors
    /// The first field out of range, as `planet.<field> ...`.
    pub fn check(&self) -> Result<(), String> {
        need(unit(self.centre), "planet.centre", "is not a unit vector")?;
        need(
            self.radius > 0.0 && self.radius <= 1.45,
            "planet.radius",
            &format!("must lie in (0, 1.45], not {}", self.radius),
        )?;
        need(
            self.luminance.is_finite() && self.luminance >= 0.0,
            "planet.luminance",
            "must be finite and not negative",
        )?;
        for (field, value) in [
            ("planet.ocean", self.ocean),
            ("planet.land", self.land),
            ("planet.ice", self.ice),
            ("planet.atmosphere", self.atmosphere),
        ] {
            need(colour(value), field, "must be finite and not negative")?;
        }
        for (field, value) in [
            ("planet.land_share", self.land_share),
            ("planet.clouds", self.clouds),
            ("planet.night_lights", self.night_lights),
        ] {
            need(
                share(value),
                field,
                &format!("must lie in 0..=1, not {value}"),
            )?;
        }
        need(unit(self.pole), "planet.pole", "is not a unit vector")?;
        need(self.turn.is_finite(), "planet.turn", "must be finite")
    }

    /// The solid angle of its disc, steradians.
    #[must_use]
    pub fn solid_angle(&self) -> f32 {
        std::f32::consts::TAU * (1.0 - self.radius.cos())
    }

    /// The share of its disc the sun lights, seen from where the sky is
    /// seen: one at full, a half at quarter, none at new.
    #[must_use]
    pub fn lit_share(&self, sun: Vec3) -> f32 {
        let phase = sun
            .normalize_or_zero()
            .dot(-self.centre.normalize_or_zero());
        f32::midpoint(1.0, phase).clamp(0.0, 1.0)
    }
}

impl AshlarSpace {
    /// Unit directions, ranges and finite numbers; the first that fails, by
    /// field name.
    ///
    /// # Errors
    /// The first field out of range, as `<field> ...`.
    pub fn check(&self) -> Result<(), String> {
        need(unit(self.sun), "sun", "is not a unit vector")?;
        need(
            self.sun_radius > 0.0 && self.sun_radius <= 0.2,
            "sun_radius",
            &format!("must lie in (0, 0.2], not {}", self.sun_radius),
        )?;
        need(
            self.sun_luminance.is_finite() && self.sun_luminance >= 0.0,
            "sun_luminance",
            "must be finite and not negative",
        )?;
        need(
            colour(self.sun_tint),
            "sun_tint",
            "must be finite and not negative",
        )?;
        need(
            share(self.stars),
            "stars",
            &format!("must lie in 0..=1, not {}", self.stars),
        )?;
        need(
            self.star_luminance.is_finite() && self.star_luminance >= 0.0,
            "star_luminance",
            "must be finite and not negative",
        )?;
        need(
            share(self.galaxy),
            "galaxy",
            &format!("must lie in 0..=1, not {}", self.galaxy),
        )?;
        need(
            unit(self.galaxy_pole),
            "galaxy_pole",
            "is not a unit vector",
        )?;
        self.planet.as_ref().map_or(Ok(()), AshlarPlanet::check)
    }

    /// Illuminance in lux the environment light carries: the planet's lit
    /// share times its luminance times its solid angle, plus a starlight
    /// floor of [`STARLIGHT`].
    #[must_use]
    pub fn environment_illuminance(&self) -> f32 {
        STARLIGHT
            + self.planet.as_ref().map_or(0.0, |planet| {
                planet.lit_share(self.sun) * planet.luminance * planet.solid_angle()
            })
    }
}

/// Ten `vec4` rows; the layout is documented in `space.wesl`.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct AshlarSpaceUniform {
    /// `xyz` the sun's direction, `w` its angular radius.
    pub sun: Vec4,
    /// `xyz` the sun's tint, `w` its luminance.
    pub sun_tint: Vec4,
    /// The stars' share, the brightest star, the band's strength, and the
    /// seed's bits.
    pub stars: Vec4,
    /// `xyz` the band's pole, `w` 1 with a planet and 0 without.
    pub galaxy: Vec4,
    /// `xyz` the planet's direction, `w` its angular radius.
    pub planet_a: Vec4,
    /// `xyz` ocean, `w` luminance.
    pub planet_b: Vec4,
    /// `xyz` land, `w` land's share.
    pub planet_c: Vec4,
    /// `xyz` ice, `w` clouds.
    pub planet_d: Vec4,
    /// `xyz` the atmosphere, `w` night lights.
    pub planet_e: Vec4,
    /// `xyz` the pole, `w` the turn.
    pub planet_f: Vec4,
}

impl AshlarSpaceUniform {
    /// The rows `space` is drawn with.
    #[must_use]
    pub fn from_space(space: &AshlarSpace) -> Self {
        let rgb = |c: [f32; 3], w: f32| Vec4::new(c[0], c[1], c[2], w);
        let mut uniform = Self {
            sun: space.sun.extend(space.sun_radius),
            sun_tint: rgb(space.sun_tint, space.sun_luminance),
            stars: Vec4::new(
                space.stars,
                space.star_luminance,
                space.galaxy,
                f32::from_bits(space.seed),
            ),
            galaxy: space.galaxy_pole.extend(0.0),
            ..Self::default()
        };
        if let Some(planet) = &space.planet {
            uniform.galaxy.w = 1.0;
            uniform.planet_a = planet.centre.extend(planet.radius);
            uniform.planet_b = rgb(planet.ocean, planet.luminance);
            uniform.planet_c = rgb(planet.land, planet.land_share);
            uniform.planet_d = rgb(planet.ice, planet.clouds);
            uniform.planet_e = rgb(planet.atmosphere, planet.night_lights);
            uniform.planet_f = planet.pole.extend(planet.turn);
        }
        uniform
    }

    /// The space these rows draw: [`AshlarSpaceUniform::from_space`] undone.
    #[must_use]
    pub fn to_space(&self) -> AshlarSpace {
        let rgb = |v: Vec4| [v.x, v.y, v.z];
        AshlarSpace {
            sun: self.sun.truncate(),
            sun_radius: self.sun.w,
            sun_luminance: self.sun_tint.w,
            sun_tint: rgb(self.sun_tint),
            stars: self.stars.x,
            star_luminance: self.stars.y,
            galaxy: self.stars.z,
            galaxy_pole: self.galaxy.truncate(),
            planet: (self.galaxy.w > 0.5).then(|| AshlarPlanet {
                centre: self.planet_a.truncate(),
                radius: self.planet_a.w,
                luminance: self.planet_b.w,
                ocean: rgb(self.planet_b),
                land: rgb(self.planet_c),
                ice: rgb(self.planet_d),
                land_share: self.planet_c.w,
                clouds: self.planet_d.w,
                atmosphere: rgb(self.planet_e),
                night_lights: self.planet_e.w,
                pole: self.planet_f.truncate(),
                turn: self.planet_f.w,
            }),
            seed: self.stars.w.to_bits(),
        }
    }
}

/// The space sky's material, backed by `space.wesl`: one uniform, no texture
/// and no sampler.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
pub struct AshlarSpaceSkyMaterial {
    /// What the sky holds.
    #[uniform(0)]
    pub uniform: AshlarSpaceUniform,
}

impl AshlarSpaceSkyMaterial {
    /// The material that draws `space`.
    #[must_use]
    pub fn from_space(space: &AshlarSpace) -> Self {
        Self {
            uniform: AshlarSpaceUniform::from_space(space),
        }
    }
}

impl Material for AshlarSpaceSkyMaterial {
    fn vertex_shader() -> ShaderRef {
        space_shader_handle().into()
    }

    fn fragment_shader() -> ShaderRef {
        space_shader_handle().into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }

    fn enable_prepass() -> bool {
        // For the motion vectors alone, as the atmosphere's dome: no depth.
        true
    }

    fn prepass_vertex_shader() -> ShaderRef {
        space_shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        space_shader_handle().into()
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Both faces, and no depth written in any pass, the prepass included;
        // the same as the atmosphere's dome.
        descriptor.primitive.cull_mode = None;
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            depth_stencil.depth_write_enabled = Some(false);
            depth_stencil.depth_compare = Some(CompareFunction::GreaterEqual);
        }
        Ok(())
    }
}

/// Marker on the space dome entity.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarSpaceDome;

/// A 500 m sphere drawn at the far plane, as `sky_dome_bundle` is:
/// `NoFrustumCulling`, `NotShadowCaster`, `NotShadowReceiver`.
#[must_use]
pub fn space_dome_bundle(
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<AshlarSpaceSkyMaterial>,
    space: &AshlarSpace,
) -> impl Bundle {
    let sphere = meshes.add(Sphere::new(500.0).mesh().uv(48, 24));
    let material = materials.add(AshlarSpaceSkyMaterial::from_space(space));
    (
        Name::new("ashlar:space_dome"),
        AshlarSpaceDome,
        Mesh3d(sphere),
        MeshMaterial3d(material),
        Transform::default(),
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
    )
}

/// Outward direction for cubemap `face` (`+X, -X, +Y, -Y, +Z, -Z`) at face
/// coordinates `(u, v)` in `[-1, 1]`: the layout of the atmosphere's cubemap,
/// which is Bevy's.
fn cube_direction(face: u32, u: f32, v: f32) -> Vec3 {
    let raw = match face {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    };
    raw.normalize_or_zero()
}

/// The face and the face coordinates `(u, v)` in `[-1, 1]` of `dir`;
/// [`cube_direction`] undone.
fn cube_face(dir: Vec3) -> (u32, f32, f32) {
    let a = dir.abs();
    if a.x >= a.y && a.x >= a.z {
        if dir.x > 0.0 {
            (0, -dir.z / a.x, -dir.y / a.x)
        } else {
            (1, dir.z / a.x, -dir.y / a.x)
        }
    } else if a.y >= a.z {
        if dir.y > 0.0 {
            (2, dir.x / a.y, dir.z / a.y)
        } else {
            (3, dir.x / a.y, -dir.z / a.y)
        }
    } else if dir.z > 0.0 {
        (4, dir.x / a.z, -dir.y / a.z)
    } else {
        (5, -dir.x / a.z, -dir.y / a.z)
    }
}

/// The texel centre's face coordinate of texel `index` along a face.
#[expect(
    clippy::cast_precision_loss,
    reason = "64-texel cubemap coordinates fit exactly in f32"
)]
fn texel_coordinate(index: u32) -> f32 {
    ((index as f32) + 0.5) / (SPACE_CUBEMAP_SIDE as f32) * 2.0 - 1.0
}

/// The solid angle of the texel at face coordinates `(u, v)`, steradians.
#[expect(
    clippy::cast_precision_loss,
    reason = "64-texel cubemap coordinates fit exactly in f32"
)]
fn texel_solid_angle(u: f32, v: f32) -> f32 {
    let step = 2.0 / SPACE_CUBEMAP_SIDE as f32;
    step * step / (1.0 + u * u + v * v).powf(1.5)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The planet's radiance along `dir`, its surface averaged as a 64-texel
/// face sees it: no coastlines and no clouds, their shares instead. `None`
/// off the disc.
fn planet_radiance(space: &AshlarSpace, planet: &AshlarPlanet, dir: Vec3) -> Option<Vec3> {
    let centre = planet.centre.normalize_or_zero();
    let distance = 1.0 / planet.radius.clamp(1e-3, 1.45).sin();
    let b = dir.dot(centre) * distance;
    let k = b * b - distance * distance + 1.0;
    if b <= 0.0 || k < 0.0 {
        return None;
    }
    let n = (dir * (b - k.sqrt()) - centre * distance).normalize_or_zero();
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| Vec3::from_array(a).lerp(Vec3::from_array(b), t);
    let latitude = n
        .dot(planet.pole.normalize_or_zero())
        .clamp(-1.0, 1.0)
        .asin();
    let ice = smoothstep(1.17, 1.25, latitude.abs());
    let surface = mix(planet.ocean, planet.land, planet.land_share)
        .lerp(Vec3::from_array(planet.ice), ice)
        .lerp(Vec3::new(0.88, 0.90, 0.93), planet.clouds * 0.6);
    let ndl = n.dot(space.sun.normalize_or_zero());
    let lit = smoothstep(-0.05, 0.15, ndl);
    let rim = (1.0 - n.dot(-dir).clamp(0.0, 1.0)).powi(4);
    Some(
        surface * planet.luminance * lit * (0.25 + 0.75 * ndl.clamp(0.0, 1.0))
            + Vec3::from_array(planet.atmosphere) * rim * (0.15 + lit) * planet.luminance * 0.6,
    )
}

/// 64 × 64 × 6 `Rgba16Float`, the same layout as `sky_environment_cubemap`,
/// evaluated on the CPU: the planet's disc (its lit share and its rim), the
/// sun (3 × 3 texels holding its whole radiance), and no stars. The same
/// bytes for the same space.
///
/// A texel holds radiance over [`AshlarSpace::environment_illuminance`], so
/// a light at that intensity gives back cd/m².
#[must_use]
pub fn space_environment_cubemap(space: &AshlarSpace) -> Image {
    let side = SPACE_CUBEMAP_SIDE;
    let scale = 1.0 / space.environment_illuminance().max(1e-6);
    let floor = Vec3::splat(STARLIGHT / std::f32::consts::PI);
    let mut radiance = Vec::with_capacity((side * side * 6) as usize);
    for face in 0..6 {
        for row in 0..side {
            for col in 0..side {
                let dir = cube_direction(face, texel_coordinate(col), texel_coordinate(row));
                let planet = space
                    .planet
                    .as_ref()
                    .and_then(|planet| planet_radiance(space, planet, dir));
                radiance.push(planet.unwrap_or(floor).max(floor));
            }
        }
    }
    add_sun(space, &mut radiance);
    let mut data = Vec::with_capacity(radiance.len() * 8);
    for texel in radiance {
        for channel in [texel.x * scale, texel.y * scale, texel.z * scale, 1.0] {
            let bits = half::f16::from_f32(channel.clamp(0.0, 65_504.0)).to_bits();
            data.extend_from_slice(&bits.to_le_bytes());
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..Default::default()
    });
    image
}

/// The sun's whole radiance, its disc's luminance times its solid angle,
/// spread over the three by three texels round its direction on its face.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    reason = "texel indices on a 64-texel face"
)]
fn add_sun(space: &AshlarSpace, radiance: &mut [Vec3]) {
    let side = SPACE_CUBEMAP_SIDE as i32;
    let (face, u, v) = cube_face(space.sun.normalize_or_zero());
    let at = |x: f32| ((f32::midpoint(x, 1.0) * side as f32) as i32).clamp(0, side - 1);
    let (col, row) = (at(u), at(v));
    let texels: Vec<(usize, f32)> = (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (col + dx, row + dy)))
        .filter(|&(c, r)| (0..side).contains(&c) && (0..side).contains(&r))
        .map(|(c, r)| {
            let index = (face as i32 * side * side + r * side + c) as usize;
            let angle = texel_solid_angle(texel_coordinate(c as u32), texel_coordinate(r as u32));
            (index, angle)
        })
        .collect();
    let covered: f32 = texels.iter().map(|(_, angle)| angle).sum();
    let disc = std::f32::consts::PI * space.sun_radius * space.sun_radius;
    let each = Vec3::from_array(space.sun_tint) * space.sun_luminance * disc / covered.max(1e-9);
    for (index, _) in texels {
        radiance[index] += each;
    }
}

/// Upload [`space_environment_cubemap`] as a `GeneratedEnvironmentMapLight`
/// at `intensity` (by default [`AshlarSpace::environment_illuminance`]). The
/// handheld tier passes the same cubemap to
/// `browser::prefiltered_environment_light`.
#[must_use]
pub fn space_environment_light(
    images: &mut Assets<Image>,
    space: &AshlarSpace,
    intensity: Option<f32>,
) -> GeneratedEnvironmentMapLight {
    GeneratedEnvironmentMapLight {
        environment_map: images.add(space_environment_cubemap(space)),
        intensity: intensity.unwrap_or_else(|| space.environment_illuminance()),
        ..default()
    }
}

/// Write the [`AshlarSpace`] resource into every space dome's material
/// whenever it changes.
pub fn sync_space_dome(
    space: Option<Res<AshlarSpace>>,
    domes: Query<&MeshMaterial3d<AshlarSpaceSkyMaterial>, With<AshlarSpaceDome>>,
    mut materials: ResMut<Assets<AshlarSpaceSkyMaterial>>,
) {
    let Some(space) = space else {
        return;
    };
    if !space.is_changed() {
        return;
    }
    let uniform = AshlarSpaceUniform::from_space(&space);
    for dome in &domes {
        if let Some(mut material) = materials.get_mut(&dome.0)
            && material.uniform != uniform
        {
            material.uniform = uniform;
        }
    }
}

/// Registers [`AshlarSpaceSkyMaterial`], `space.wesl` and
/// [`sync_space_dome`]. `AshlarPlugin` adds it.
#[derive(Default)]
pub struct AshlarSpacePlugin;

impl Plugin for AshlarSpacePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MaterialPlugin<AshlarSpaceSkyMaterial>>() {
            app.add_plugins(MaterialPlugin::<AshlarSpaceSkyMaterial>::default());
        }
        app.add_systems(Update, sync_space_dome);
    }

    fn is_unique(&self) -> bool {
        false
    }

    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        shaders
            .insert(
                space_shader_handle().id(),
                Shader::from_wesl(SPACE_WESL, "ashlar/space.wesl"),
            )
            .unwrap_or_else(|error| panic!("registering ashlar space shader: {error}"));
    }
}
