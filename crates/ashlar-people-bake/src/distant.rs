//! Cooking a person for further off: the pieces their mid and far levels are merged from.
//!
//! Past street detail a person is one mesh in one material, coloured at its vertices, so
//! they are one draw and one skin. That mesh cannot be cooked whole, because what is
//! drawn changes with what they wear. So each file holds pieces: the body's skin a
//! region at a time, the head's skin the same, the face's parts and each cut of the hair,
//! and each garment. The game merges the pieces their outfit shows.
//!
//! A piece is the parts it stands for with their vertices welded where they meet, so a
//! seam of the maps is no edge to the simplifier, cut down by `meshopt`'s simplifier
//! within an error in metres, and coloured at each vertex it keeps with what its maps
//! show there, blurred to the size a vertex stands for at that level. Every vertex it
//! keeps is one of the vertices it had, so it keeps its joints, their weights and its
//! normal. A part that hung from a bone is put in the skeleton's bind pose and skinned to
//! that bone. Vertices are welded only where their skinning agrees, so a collar on one
//! bone does not tear from a sleeve on another.
//!
//! The skin's pieces meet along the borders of the regions, and those vertices do not
//! move, so the pieces of a person meet without a crack whichever of them are drawn. Each
//! keeps the normal it had in the whole skin, so neighbouring pieces shade as one surface.
//! The open borders of every piece are held too: a hem does not draw back from what it
//! covers.

use std::collections::HashMap;

use ashlar_people::{
    BodyRegion, BodyRegionMask,
    cooked::{
        CookedAlpha, CookedAttach, CookedDistant, CookedDrawn, CookedImage, CookedMesh, CookedPart,
        MapEncoding, Shown, part_names,
    },
};
use glam::{Affine2, Mat4, Quat, Vec2, Vec3};

use crate::near_only;

/// How far one level past street detail is cut down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DistantLevel {
    /// The share of a piece's triangles the simplifier aims for. It stops short of it
    /// where going further would move the surface more than `error`.
    pub ratio: f32,
    /// How far the surface may move, metres.
    pub error: f32,
    /// How wide a patch of the maps a vertex's colour is the mean of, metres.
    pub blur: f32,
    /// Whether a small piece standing apart from the rest may go altogether.
    pub prune: bool,
}

/// The levels past street detail, nearest first: the mid level, from about ten metres
/// at 800 pixels high, and the far one, from about twenty-five.
pub const DISTANT_LEVELS: [DistantLevel; 2] = [
    DistantLevel {
        ratio: 0.06,
        error: 0.004,
        blur: 0.012,
        prune: false,
    },
    DistantLevel {
        ratio: 0.015,
        error: 0.014,
        blur: 0.04,
        prune: true,
    },
];

/// Whether a part has a piece further off. What [`near_only`] stops drawing short of
/// street detail's end has none: the lashes, the brows, the mouth's inside. Nor have the
/// hair's cards, which are drawn as they are to the end of the mid level over a shell
/// that is. A belt's band, a buckle and a lace have one: cut down, they are a few
/// triangles, and a belt is a stripe across a person seen from anywhere.
#[must_use]
pub fn drawn_far(part: &CookedPart) -> bool {
    !part.name.contains(part_names::CARDS)
        && near_only(&part.name).is_none_or(|reach| reach >= 20.0)
}

/// One vertex as the simplifier sees it, in the skeleton's bind pose.
#[derive(Clone, Copy, Debug)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
    color: Vec3,
    joints: [u16; 4],
    weights: [f32; 4],
}

/// Colours `pieces` of the hair as the cards over it read from afar.
///
/// Near, the hair is its cards over a shell on the scalp; further off only the shell is
/// drawn, and its map is the scalp's under the hair, lighter than the hair. So the hair's
/// pieces are taken to the mean colour of the cards in `drawn`, the cards' map weighed by
/// how much of each texel is hair, a channel at a time and by at most a factor of three.
pub fn hair_as_cards(pieces: &mut [CookedDistant], drawn: &CookedDrawn) {
    let Some(cards) = drawn
        .parts
        .iter()
        .find(|part| part.name == part_names::HAIR_CARDS)
    else {
        return;
    };
    let material = &drawn.materials[cards.material as usize].base;
    let Some(map) = material
        .base_color_texture
        .and_then(|index| drawn.images.get(index as usize))
        .filter(|map| map.encoding == MapEncoding::Rgba8)
    else {
        return;
    };
    let Some(mean) = card_color(map) else {
        return;
    };
    let base = Vec3::new(
        material.base_color[0],
        material.base_color[1],
        material.base_color[2],
    );
    let cards_col = mean * base;
    for piece in pieces
        .iter_mut()
        .filter(|piece| matches!(piece.shown, Shown::Hair(_)))
    {
        let Some(first) = piece.levels.first() else {
            continue;
        };
        let count = first.colors.len().max(1) as f32;
        let shell = first
            .colors
            .iter()
            .fold(Vec3::ZERO, |sum, c| sum + Vec3::new(c[0], c[1], c[2]))
            / count;
        let ratio = (cards_col / shell.max(Vec3::splat(1e-3)))
            .clamp(Vec3::splat(1.0 / 3.0), Vec3::splat(3.0));
        for mesh in &mut piece.levels {
            for color in &mut mesh.colors {
                color[0] *= ratio.x;
                color[1] *= ratio.y;
                color[2] *= ratio.z;
            }
        }
    }
}

/// The pieces of every part of `drawn` that `keep` takes and that is drawn far, but the
/// skin, each skinned to the joints whose inverse bind poses are `inverse_bindposes`.
/// Parts shown alike are one piece.
///
/// With `stand_off`, for clothes, each piece stands off what is under it by half the error
/// its level allows: cut down, a garment's surface moves that far either way, and where it
/// moves in, the skin under it shows through.
#[must_use]
pub fn part_pieces(
    drawn: &CookedDrawn,
    inverse_bindposes: &[[f32; 16]],
    keep: impl Fn(&CookedPart) -> bool,
    stand_off: bool,
) -> Vec<CookedDistant> {
    pieces_of(
        drawn,
        inverse_bindposes,
        |part| keep(part) && drawn_far(part) && !matches!(part.shown, Shown::Uncovered(_)),
        stand_off,
    )
}

/// The pieces of the parts of a pack's own that are drawn far, its skin among them: a
/// piece of skin that something worn may cover is a piece far off too, shown as it is
/// near.
///
/// What a part is called says nothing here, since its file named it. A part has a piece
/// unless its material is blended: lashes and brows of single hairs are that, and a few
/// pixels at ten metres. Hair made elsewhere has no shell under its cards to stand for
/// it, so the cards themselves are cut down, in the one colour they come to from afar.
#[must_use]
pub fn whole_pieces(drawn: &CookedDrawn, inverse_bindposes: &[[f32; 16]]) -> Vec<CookedDistant> {
    let solid = |part: &CookedPart| {
        !matches!(
            drawn.materials[part.material as usize].base.alpha,
            CookedAlpha::Blend | CookedAlpha::Premultiplied
        )
    };
    pieces_of(drawn, inverse_bindposes, solid, false)
}

/// The colour hair made elsewhere comes to from afar: its cards' map weighed by how
/// much of each texel is hair, times the material's own colour. `None` for any other
/// material, or one whose map cannot be read.
fn mass_color(drawn: &CookedDrawn, part: &CookedPart) -> Option<Vec3> {
    let material = &drawn.materials[part.material as usize];
    if !material.hair_made_elsewhere() {
        return None;
    }
    let base = &material.base;
    let map = base
        .base_color_texture
        .and_then(|index| drawn.images.get(index as usize))?;
    Some(card_color(map)? * Vec3::new(base.base_color[0], base.base_color[1], base.base_color[2]))
}

/// The mean colour of a map of hair cards, each texel weighed by its alpha. Linear.
fn card_color(map: &CookedImage) -> Option<Vec3> {
    if map.encoding != MapEncoding::Rgba8 {
        return None;
    }
    let level = map.mip_levels.max(1).saturating_sub(1).min(4);
    let offset: usize = (0..level)
        .map(|below| {
            let (width, height) = map.level_size(below);
            map.encoding.level_bytes(width, height)
        })
        .sum();
    let (width, height) = map.level_size(level);
    let texels = map
        .data
        .get(offset..offset + map.encoding.level_bytes(width, height))?;
    let (mut sum, mut weight) = (Vec3::ZERO, 0.0);
    for texel in texels.as_chunks::<4>().0 {
        let alpha = f32::from(texel[3]) / 255.0;
        let rgb = Vec3::new(texel[0].into(), texel[1].into(), texel[2].into()) / 255.0;
        sum += rgb.map(srgb_to_linear) * alpha;
        weight += alpha;
    }
    (weight > 0.0).then(|| sum / weight)
}

fn pieces_of(
    drawn: &CookedDrawn,
    inverse_bindposes: &[[f32; 16]],
    keep: impl Fn(&CookedPart) -> bool,
    stand_off: bool,
) -> Vec<CookedDistant> {
    let mut pieces = Vec::new();
    for part in &drawn.parts {
        if !keep(part) {
            continue;
        }
        let vertices = vertices_of(drawn, part, inverse_bindposes);
        let mesh = &drawn.meshes[part.mesh as usize];
        let triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
        let mass = mass_color(drawn, part);
        let levels = DISTANT_LEVELS
            .iter()
            .map(|level| {
                let blurred = mass.map_or_else(
                    || blurred(drawn, part, level.blur),
                    |mass| vec![mass; vertices.len()],
                );
                let vertices: Vec<Vertex> = vertices
                    .iter()
                    .zip(&blurred)
                    .map(|(vertex, color)| Vertex {
                        color: *color,
                        ..*vertex
                    })
                    .collect();
                let mut mesh = simplified(&vertices, &triangles, &[], level)
                    .into_iter()
                    .next()
                    .map(|(_, mesh)| mesh)
                    .unwrap_or_default();
                if stand_off {
                    for (position, normal) in mesh.positions.iter_mut().zip(&mesh.normals) {
                        let moved = Vec3::from_array(*position)
                            + Vec3::from_array(*normal) * (level.error * 0.5);
                        *position = moved.to_array();
                    }
                }
                mesh
            })
            .collect();
        pieces.push(CookedDistant {
            shown: part.shown,
            skin: false,
            levels,
        });
    }
    grouped(pieces)
}

/// The pieces of a whole skin, one a region of `keep`: the part of `drawn` that carries
/// the face's shapes, whose triangles are each in the region `regions` names.
#[must_use]
pub fn skin_pieces(
    drawn: &CookedDrawn,
    inverse_bindposes: &[[f32; 16]],
    regions: &[BodyRegion],
    keep: BodyRegionMask,
) -> Vec<CookedDistant> {
    let Some(part) = drawn
        .parts
        .iter()
        .find(|part| part.role == ashlar_people::cooked::PartRole::Body)
    else {
        return Vec::new();
    };
    let mesh = &drawn.meshes[part.mesh as usize];
    if regions.len() * 3 != mesh.indices.len() {
        return Vec::new();
    }
    let vertices = vertices_of(drawn, part, inverse_bindposes);
    let triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let mut by_region: HashMap<BodyRegion, Vec<CookedMesh>> = HashMap::new();
    for level in &DISTANT_LEVELS {
        let blurred = blurred(drawn, part, level.blur);
        let vertices: Vec<Vertex> = vertices
            .iter()
            .zip(&blurred)
            .map(|(vertex, color)| Vertex {
                color: *color,
                ..*vertex
            })
            .collect();
        let cut = simplified(&vertices, &triangles, regions, level);
        for region in all_regions().filter(|region| keep.contains(*region)) {
            let mesh = cut
                .iter()
                .find(|(of, _)| *of == Some(region))
                .map(|(_, mesh)| mesh.clone())
                .unwrap_or_default();
            by_region.entry(region).or_default().push(mesh);
        }
    }
    let mut pieces: Vec<CookedDistant> = by_region
        .into_iter()
        .filter(|(_, levels)| levels.iter().any(|mesh| !mesh.indices.is_empty()))
        .map(|(region, levels)| CookedDistant {
            shown: Shown::Uncovered(region.bit()),
            skin: true,
            levels,
        })
        .collect();
    pieces.sort_by_key(|piece| match piece.shown {
        Shown::Uncovered(mask) => mask.0,
        _ => 0,
    });
    pieces
}

fn all_regions() -> impl Iterator<Item = BodyRegion> {
    (0..24).filter_map(BodyRegion::from_u8)
}

/// The pieces in `pieces` shown alike, each one piece.
fn grouped(pieces: Vec<CookedDistant>) -> Vec<CookedDistant> {
    let mut out: Vec<CookedDistant> = Vec::new();
    for piece in pieces {
        if let Some(held) = out
            .iter_mut()
            .find(|held| held.shown == piece.shown && held.skin == piece.skin)
        {
            for (mesh, more) in held.levels.iter_mut().zip(piece.levels) {
                append(mesh, &more);
            }
        } else {
            out.push(piece);
        }
    }
    out
}

/// Puts the vertices and triangles of `more` after those of `mesh`.
fn append(mesh: &mut CookedMesh, more: &CookedMesh) {
    let base = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
    mesh.positions.extend(&more.positions);
    mesh.normals.extend(&more.normals);
    mesh.colors.extend(&more.colors);
    mesh.joint_indices.extend(&more.joint_indices);
    mesh.joint_weights.extend(&more.joint_weights);
    mesh.indices
        .extend(more.indices.iter().map(|index| index + base));
}

/// The vertices of `part` in the skeleton's bind pose, with its joints, and no colour yet.
fn vertices_of(
    drawn: &CookedDrawn,
    part: &CookedPart,
    inverse_bindposes: &[[f32; 16]],
) -> Vec<Vertex> {
    let mesh = &drawn.meshes[part.mesh as usize];
    let (place, rigid) = match part.attach {
        CookedAttach::Skin => (Mat4::IDENTITY, None),
        CookedAttach::Bone {
            bone,
            translation,
            rotation,
            scale,
        } => {
            let bind = inverse_bindposes
                .get(usize::from(bone))
                .map_or(Mat4::IDENTITY, |pose| Mat4::from_cols_array(pose).inverse());
            let local = Mat4::from_scale_rotation_translation(
                Vec3::from_array(scale),
                Quat::from_array(rotation),
                Vec3::from_array(translation),
            );
            (bind * local, Some(bone))
        }
    };
    let turn = place.inverse().transpose();
    mesh.positions
        .iter()
        .enumerate()
        .map(|(index, position)| {
            let normal = mesh
                .normals
                .get(index)
                .map_or(Vec3::Y, |normal| Vec3::from_array(*normal));
            let (joints, weights) = match rigid {
                Some(bone) => ([bone, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
                None => (
                    mesh.joint_indices.get(index).copied().unwrap_or_default(),
                    mesh.joint_weights
                        .get(index)
                        .copied()
                        .unwrap_or([1.0, 0.0, 0.0, 0.0]),
                ),
            };
            Vertex {
                position: place.transform_point3(Vec3::from_array(*position)),
                normal: turn.transform_vector3(normal).normalize_or(Vec3::Y),
                color: Vec3::ONE,
                joints,
                weights,
            }
        })
        .collect()
}

/// The colour of each vertex of `part`: its material's base colour times its map there,
/// the map read at the level of its mips whose texels are about `blur` metres across on
/// the part, and times the vertex's own colour where it has one. Linear.
///
/// The one material past street detail has no occlusion map, and the sky lights a surface
/// in its folds as much as on them. So half of what the part's occlusion takes from the
/// light is taken from the colour instead: its map's red where it has one, and for hair,
/// which its shader darkens toward the scalp, half that darkening.
fn blurred(drawn: &CookedDrawn, part: &CookedPart, blur: f32) -> Vec<Vec3> {
    let mesh = &drawn.meshes[part.mesh as usize];
    let cooked = &drawn.materials[part.material as usize];
    let material = &cooked.base;
    let base = Vec3::new(
        material.base_color[0],
        material.base_color[1],
        material.base_color[2],
    );
    let has_uvs = mesh.uvs.len() == mesh.positions.len();
    let map_of = |texture: Option<u32>| {
        texture
            .and_then(|index| drawn.images.get(index as usize))
            .filter(|map| has_uvs && map.encoding == MapEncoding::Rgba8)
    };
    let map = map_of(material.base_color_texture);
    let occlusion = map_of(material.occlusion_texture);
    let hair = match cooked.kind {
        ashlar_people::cooked::MaterialKind::Hair { params, .. } => 1.0 - 0.5 * params[2],
        _ => 1.0,
    };
    let transform = Affine2::from_cols_array(&material.uv_transform);
    let level = map.map_or(0.0, |map| mip_for(mesh, map, transform, blur));
    let shade = level_of(occlusion, mesh, transform, blur);
    (0..mesh.positions.len())
        .map(|index| {
            let uv = has_uvs.then(|| transform.transform_point2(Vec2::from_array(mesh.uvs[index])));
            let texel = map
                .zip(uv)
                .map_or(Vec3::ONE, |(map, uv)| sample(map, uv, level));
            let ao = occlusion
                .zip(uv)
                .map_or(1.0, |(map, uv)| sample(map, uv, shade).x)
                * hair;
            let own = mesh
                .colors
                .get(index)
                .map_or(Vec3::ONE, |color| Vec3::new(color[0], color[1], color[2]));
            base * texel * own * (0.5 + 0.5 * ao)
        })
        .collect()
}

/// The level of `map`'s mips for `blur`, or the first when there is no map.
fn level_of(map: Option<&CookedImage>, mesh: &CookedMesh, transform: Affine2, blur: f32) -> f32 {
    map.map_or(0.0, |map| mip_for(mesh, map, transform, blur))
}

/// The level of `map`'s mips, with a fraction, whose texels are about `blur` metres
/// across on `mesh`.
fn mip_for(mesh: &CookedMesh, map: &CookedImage, transform: Affine2, blur: f32) -> f32 {
    let (mut world, mut uv) = (0.0_f32, 0.0_f32);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let p = triangle.map(|index| Vec3::from_array(mesh.positions[index as usize]));
        let t = triangle
            .map(|index| transform.transform_point2(Vec2::from_array(mesh.uvs[index as usize])));
        world += (p[1] - p[0]).cross(p[2] - p[0]).length() * 0.5;
        uv += ((t[1] - t[0]).perp_dot(t[2] - t[0])).abs() * 0.5;
    }
    if world <= 0.0 || uv <= 0.0 {
        return 0.0;
    }
    // Metres a texel of the first level is across.
    let texel = (world / uv).sqrt() / map.width.max(map.height) as f32;
    let top = map.mip_levels.max(1) as f32 - 1.0;
    (blur / texel.max(1e-6)).log2().clamp(0.0, top)
}

/// `map` at `uv`, filtered between texels and between its levels at `level`, linear.
fn sample(map: &CookedImage, uv: Vec2, level: f32) -> Vec3 {
    let below = level.floor();
    let between = level - below;
    let first = sample_level(map, uv, below as u32);
    if between <= 0.0 {
        return first;
    }
    first.lerp(sample_level(map, uv, below as u32 + 1), between)
}

fn sample_level(map: &CookedImage, uv: Vec2, level: u32) -> Vec3 {
    if map.encoding != MapEncoding::Rgba8 {
        return Vec3::ONE;
    }
    let level = level.min(map.mip_levels.max(1) - 1);
    let offset: usize = (0..level)
        .map(|below| {
            let (width, height) = map.level_size(below);
            map.encoding.level_bytes(width, height)
        })
        .sum();
    let (width, height) = map.level_size(level);
    let wrap = |value: f32, side: u32, repeat: bool| -> u32 {
        let side_i = i64::from(side);
        let texel = value.floor() as i64;
        if repeat {
            texel.rem_euclid(side_i) as u32
        } else {
            texel.clamp(0, side_i - 1) as u32
        }
    };
    let x = uv.x * width as f32 - 0.5;
    let y = uv.y * height as f32 - 0.5;
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let texel = |dx: f32, dy: f32| -> Vec3 {
        let tx = wrap(x + dx, width, map.repeat_u);
        let ty = wrap(y + dy, height, map.repeat_v);
        let at = offset + (ty as usize * width as usize + tx as usize) * 4;
        let Some(bytes) = map.data.get(at..at + 3) else {
            return Vec3::ONE;
        };
        let channel = |byte: u8| {
            let value = f32::from(byte) / 255.0;
            if map.srgb {
                srgb_to_linear(value)
            } else {
                value
            }
        };
        Vec3::new(channel(bytes[0]), channel(bytes[1]), channel(bytes[2]))
    };
    let top = texel(0.0, 0.0).lerp(texel(1.0, 0.0), fx);
    let bottom = texel(0.0, 1.0).lerp(texel(1.0, 1.0), fx);
    top.lerp(bottom, fy)
}

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// `triangles` over `vertices` cut down for `level`: one mesh, or one a region when each
/// triangle's region is in `regions`, with the region.
fn simplified(
    vertices: &[Vertex],
    triangles: &[[u32; 3]],
    regions: &[BodyRegion],
    level: &DistantLevel,
) -> Vec<(Option<BodyRegion>, CookedMesh)> {
    let (welded, of) = weld(vertices);
    // The regions each welded vertex is in; one in more than one is on a border.
    let mut in_regions = vec![0_u32; welded.len()];
    for (triangle, region) in triangles.iter().zip(regions) {
        for &vertex in triangle {
            in_regions[of[vertex as usize] as usize] |= region.bit().0;
        }
    }
    let locked: Vec<bool> = in_regions
        .iter()
        .map(|mask| mask.count_ones() > 1)
        .collect();
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    for triangle in triangles {
        let t = triangle.map(|vertex| of[vertex as usize]);
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            indices.extend(t);
        }
    }
    if indices.is_empty() {
        return Vec::new();
    }
    let positions: Vec<[f32; 3]> = welded.iter().map(|v| v.position.to_array()).collect();
    let colors: Vec<f32> = welded
        .iter()
        .flat_map(|vertex| {
            let c = vertex.color.max(Vec3::ZERO);
            [c.x.sqrt(), c.y.sqrt(), c.z.sqrt()]
        })
        .collect();
    let Ok(adapter) = meshopt::VertexDataAdapter::new(
        meshopt::typed_to_bytes(&positions),
        std::mem::size_of::<[f32; 3]>(),
        0,
    ) else {
        return Vec::new();
    };
    let mut options =
        meshopt::SimplifyOptions::LockBorder | meshopt::SimplifyOptions::ErrorAbsolute;
    if level.prune {
        options |= meshopt::SimplifyOptions::Prune;
    }
    let target = ((indices.len() / 3) as f32 * level.ratio).ceil() as usize * 3;
    let kept = meshopt::simplify_with_attributes_and_locks(
        &indices,
        &adapter,
        &colors,
        &[0.01; 3],
        std::mem::size_of::<[f32; 3]>(),
        &locked,
        target,
        level.error,
        options,
        None,
    );
    let mut out: Vec<(Option<BodyRegion>, CookedMesh, Vec<u32>)> = Vec::new();
    for triangle in kept.as_chunks::<3>().0 {
        let region = if regions.is_empty() {
            None
        } else {
            let both = triangle
                .iter()
                .fold(u32::MAX, |mask, vertex| mask & in_regions[*vertex as usize]);
            let any = triangle
                .iter()
                .fold(0, |mask, vertex| mask | in_regions[*vertex as usize]);
            let mask = if both == 0 { any } else { both };
            (mask != 0)
                .then(|| BodyRegion::from_u8(mask.trailing_zeros() as u8))
                .flatten()
        };
        let at = if let Some(at) = out.iter().position(|(of, ..)| *of == region) {
            at
        } else {
            out.push((region, CookedMesh::default(), vec![u32::MAX; welded.len()]));
            out.len() - 1
        };
        let (_, mesh, new_of) = &mut out[at];
        for &vertex in triangle {
            let slot = &mut new_of[vertex as usize];
            if *slot == u32::MAX {
                *slot = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
                let v = &welded[vertex as usize];
                mesh.positions.push(v.position.to_array());
                mesh.normals.push(v.normal.normalize_or(Vec3::Y).to_array());
                mesh.colors.push([v.color.x, v.color.y, v.color.z, 1.0]);
                mesh.joint_indices.push(v.joints);
                mesh.joint_weights.push(v.weights);
            }
            mesh.indices.push(*slot);
        }
    }
    out.into_iter()
        .map(|(region, mesh, _)| (region, mesh))
        .collect()
}

/// Primary (heaviest) bone index influencing a vertex.
fn primary_joint(joints: [u16; 4], weights: [f32; 4]) -> u16 {
    let mut best_i = 0;
    let mut best_w = weights[0];
    for (i, &w) in weights.iter().enumerate().skip(1) {
        if w > best_w {
            best_w = w;
            best_i = i;
        }
    }
    joints[best_i]
}

/// Check whether two vertices share compatible skinning weights so thin collars/sleeves on
/// different bones never weld together and tear during animation.
fn skin_compatible(a: &Vertex, b: &Vertex) -> bool {
    if a.joints == b.joints {
        let diff: f32 = (0..4).map(|i| (a.weights[i] - b.weights[i]).abs()).sum();
        return diff < 0.35;
    }
    primary_joint(a.joints, a.weights) == primary_joint(b.joints, b.weights)
}

/// Weld UV-seam duplicates that agree in position (0.05 mm), normal orientation (`dot > 0.25`),
/// and skinning weights.
fn weld(vertices: &[Vertex]) -> (Vec<Vertex>, Vec<u32>) {
    let key = |position: Vec3| (position * 20_000.0).round().as_ivec3().to_array();
    let mut buckets: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    let mut welded: Vec<Vertex> = Vec::new();
    let mut counts: Vec<f32> = Vec::new();
    let mut of = Vec::with_capacity(vertices.len());
    for vertex in vertices {
        let bucket = buckets.entry(key(vertex.position)).or_default();
        let found = bucket.iter().copied().find(|&at| {
            let held = &welded[at as usize];
            held.normal.normalize_or(Vec3::Y).dot(vertex.normal) > 0.25
                && skin_compatible(held, vertex)
        });
        let at = if let Some(at) = found {
            let held = &mut welded[at as usize];
            held.normal += vertex.normal;
            held.color += vertex.color;
            if held.joints == vertex.joints {
                for i in 0..4 {
                    held.weights[i] += vertex.weights[i];
                }
            }
            counts[at as usize] += 1.0;
            at
        } else {
            let at = u32::try_from(welded.len()).unwrap_or(u32::MAX);
            welded.push(*vertex);
            counts.push(1.0);
            bucket.push(at);
            at
        };
        of.push(at);
    }
    for (vertex, count) in welded.iter_mut().zip(counts) {
        vertex.color /= count;
        vertex.normal = vertex.normal.normalize_or(Vec3::Y);
        let wsum: f32 = vertex.weights.iter().sum();
        if wsum > 1e-6 {
            for w in &mut vertex.weights {
                *w /= wsum;
            }
        }
    }
    (welded, of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(columns: u32) -> (Vec<Vertex>, Vec<[u32; 3]>) {
        const ROWS: u32 = 10;
        let mut vertices = Vec::new();
        for x in 0..=columns {
            for y in 0..=ROWS {
                vertices.push(Vertex {
                    position: Vec3::new(x as f32 * 0.01, y as f32 * 0.01, 0.0),
                    normal: Vec3::Z,
                    color: Vec3::splat(0.5),
                    joints: [u16::try_from(x % 3).unwrap_or(0), 1, 0, 0],
                    weights: [0.75, 0.25, 0.0, 0.0],
                });
            }
        }
        let at = |x: u32, y: u32| x * (ROWS + 1) + y;
        let mut triangles = Vec::new();
        for x in 0..columns {
            for y in 0..ROWS {
                triangles.push([at(x, y), at(x + 1, y), at(x, y + 1)]);
                triangles.push([at(x, y + 1), at(x + 1, y), at(x + 1, y + 1)]);
            }
        }
        (vertices, triangles)
    }

    #[test]
    fn a_flat_sheet_is_cut_down_and_keeps_its_vertices_and_their_weights() {
        let (vertices, triangles) = sheet(40);
        let cut = simplified(&vertices, &triangles, &[], &DISTANT_LEVELS[1]);
        let mesh = &cut[0].1;
        assert!(
            mesh.indices.len() / 3 < triangles.len() / 4,
            "{} of {} triangles",
            mesh.indices.len() / 3,
            triangles.len()
        );
        for (position, (joints, weights)) in mesh
            .positions
            .iter()
            .zip(mesh.joint_indices.iter().zip(&mesh.joint_weights))
        {
            let was = vertices
                .iter()
                .find(|vertex| vertex.position.distance(Vec3::from_array(*position)) < 1e-7)
                .expect("every vertex kept is one the strip had");
            assert_eq!((was.joints, was.weights), (*joints, *weights));
        }
    }

    #[test]
    fn where_two_regions_meet_nothing_moves_and_each_keeps_its_own() {
        let (vertices, triangles) = sheet(40);
        let regions: Vec<BodyRegion> = (0..triangles.len())
            .map(|t| {
                if t < triangles.len() / 2 {
                    BodyRegion::Chest
                } else {
                    BodyRegion::Abdomen
                }
            })
            .collect();
        let cut = simplified(&vertices, &triangles, &regions, &DISTANT_LEVELS[1]);
        let found: Vec<Option<BodyRegion>> = cut.iter().map(|(region, _)| *region).collect();
        assert!(found.contains(&Some(BodyRegion::Chest)));
        assert!(found.contains(&Some(BodyRegion::Abdomen)));
        for (_, mesh) in &cut {
            for y in 0..=10 {
                assert!(
                    mesh.positions.iter().any(|p| (p[0] - 0.2).abs() < 1e-6
                        && (p[1] - y as f32 * 0.01).abs() < 1e-6),
                    "the border's vertex {y} is in each piece"
                );
            }
        }
    }

    #[test]
    fn a_seam_of_the_maps_is_welded_and_a_back_face_or_different_bone_is_not() {
        let front = Vertex {
            position: Vec3::ZERO,
            normal: Vec3::Z,
            color: Vec3::ONE,
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        };
        let seam = Vertex {
            color: Vec3::ZERO,
            ..front
        };
        let back = Vertex {
            normal: -Vec3::Z,
            ..front
        };
        let other_bone = Vertex {
            joints: [5, 0, 0, 0],
            ..front
        };
        let (welded, of) = weld(&[front, seam, back, other_bone]);
        assert_eq!(of, [0, 0, 1, 2]);
        assert_eq!(welded[0].color, Vec3::splat(0.5));
    }

    #[test]
    fn a_map_is_read_in_linear_light_and_blurred_by_its_mips() {
        let mut data = vec![
            0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255,
        ];
        data.extend([188, 188, 188, 255]);
        let map = CookedImage::inline(
            2,
            2,
            true,
            2,
            MapEncoding::Rgba8,
            data,
            false,
            false,
            true,
            1,
        );
        assert!(sample(&map, Vec2::new(0.25, 0.25), 0.0).x < 0.01);
        assert!((sample(&map, Vec2::new(0.75, 0.25), 0.0).x - 1.0).abs() < 1e-3);
        let grey = sample(&map, Vec2::new(0.25, 0.25), 1.0).x;
        assert!((grey - 0.5).abs() < 0.02, "{grey}");
    }
}
