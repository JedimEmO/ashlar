// Depth, normal and motion prepass for skin and eyes: Bevy's standard prepass,
// `bevy_pbr::render::pbr_prepass`, as a standard material that is not bindless runs it,
// with one change. The normal's alpha is 2/3 and not 1, which marks the pixel as a
// person's face for a frame pass that reads the prepass, such as
// `ashlar_bevy::paint::AshlarOilPaint`. Nothing in Bevy reads that alpha.
//
// The normal prepass is `Rgb10a2Unorm`, so its alpha holds four values: 0, 1/3, 2/3
// and 1. Bevy's own prepass writes 1. Keep in step with `FACE_MARK` in
// `ashlar_bevy::paint`.

import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    render::{
        mesh_bindings::mesh,
        mesh_view_bindings::view,
        pbr_bindings,
        pbr_functions,
        pbr_prepass_functions,
        pbr_types,
    },
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// The mark of a face in the normal prepass's alpha.
const FACE_MARK: f32 = 2.0 / 3.0;

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    pbr_prepass_functions::prepass_sample_color_and_alpha_discard(in);

    var out: FragmentOutput;

@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;

@if(NORMAL_PREPASS) {
    let flags = pbr_bindings::material.flags;
    if (flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        let double_sided = (flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
        let is_logically_front =
            pbr_functions::winding_corrected_front_facing(mesh[in.instance_index].flags, is_front);
        var normal = pbr_functions::prepare_world_normal(
            in.world_normal,
            double_sided,
            is_logically_front,
        );

@if(VERTEX_UVS && VERTEX_TANGENTS && STANDARD_MATERIAL_NORMAL_MAP) {
@if(STANDARD_MATERIAL_NORMAL_MAP_UV_B)
        let uv = (pbr_bindings::material.uv_transform * vec3(in.uv_b, 1.0)).xy;
@else
        let uv = (pbr_bindings::material.uv_transform * vec3(in.uv, 1.0)).xy;
        let Nt = textureSampleBias(
            pbr_bindings::normal_map_texture,
            pbr_bindings::normal_map_sampler,
            uv,
            view.mip_bias,
        ).rgb;
        let TBN = pbr_functions::calculate_tbn_mikktspace(normal, in.world_tangent);
        normal = pbr_functions::apply_normal_mapping(
            flags,
            TBN,
            double_sided,
            is_logically_front,
            Nt,
        );
}

        out.normal = vec4(normal * 0.5 + vec3(0.5), FACE_MARK);
    } else {
        out.normal = vec4(in.world_normal * 0.5 + vec3(0.5), FACE_MARK);
    }
}

@if(MOTION_VECTOR_PREPASS)
    out.motion_vector =
        pbr_prepass_functions::calculate_motion_vector(in.world_position, in.previous_world_position);

    return out;
}
@else
@fragment
fn fragment(in: VertexOutput) {
    pbr_prepass_functions::prepass_sample_color_and_alpha_discard(in);
}
