// Cloth: a soft sheen at grazing angles from the fibres standing off the weave.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct ClothUniform {
    // x = sheen strength (0..1), yzw = unused
    params: vec4<f32>,
    // xyz = the light that has gone round the room the person stands in, as the walls
    // round them receive it, in linear cd/m²: on the diffuse albedo, under the same
    // occlusion. Zero adds nothing. w = unused.
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> cloth: ClothUniform;

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);

    var lit = apply_pbr_lighting(pbr_input);
    lit = vec4<f32>(
        lit.rgb + max(cloth.indoor.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
            * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure,
        lit.a,
    );

    // The sheen is as bright as the light on the cloth, which is recovered from the
    // lit colour. A fold in shadow therefore has no sheen, and no light is singled out.
    let base = pbr_input.material.base_color.rgb;
    let irradiance = min(lit.rgb / max(base, vec3<f32>(0.03)), vec3<f32>(6.0));
    let ndv = clamp(dot(normalize(pbr_input.N), normalize(pbr_input.V)), 0.0, 1.0);
    let grazing = pow(1.0 - ndv, 3.0);
    let fibre = mix(vec3<f32>(dot(base, vec3<f32>(0.33))), base, 0.6) + vec3<f32>(0.03);
    lit = vec4<f32>(lit.rgb + irradiance * fibre * grazing * cloth.params.x * 0.5, lit.a);

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
