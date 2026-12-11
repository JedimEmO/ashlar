// The impostor's vertex stage of `ashlar_bevy::scatter`: one camera-facing
// quad for every plant of a tile past its species' last mesh level.
//
// The fragment stage is the impostor material's own (`impostor.wesl`), in the
// main pass and the prepass, and it is handed what that shader's vertex stage
// hands it: the quad's corner in the world, and the centre, the scale and the
// axes of the thing pictured. Here those are a plant's and not an entity's.
// The axes carry the plant's turn, and its lean where its layer follows the
// slope, so the fragment stage picks the frames that show the plant from where
// the camera stands, and a turned tree shows its turned side.
//
// The mesh uniform at group 2 is the tile's and holds one entry, as it is for
// a cooked piece, so the fragment stage is told to read index 0.
//
// A plant thins, ends and changes rung by `scatter_plant.wesl`, as a cooked
// piece does. A plant that is not this draw's has no size, and its quad no
// area.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import package::ashlar::impostor::{
    AshlarImpostorInstance, AshlarImpostorVarying, ashlar_impostor, ashlar_impostor_corner,
};
import package::ashlar::scatter_plant::{
    scatter_plant, scatter_presence, scatter_stand, scatter_tint_code,
};

struct ScatterImpostorVertex {
    // The quad's corner, (0, 0) at the top left.
    @location(1) uv: vec2<f32>,
    // The plant's place in the tile, metres.
    @location(11) at: vec3<f32>,
    // x: its turn about Y as a fraction of a full turn; y: its seed in 0..1.
    @location(12) turn_seed: vec2<f32>,
    @location(13) scale: f32,
    // xy: the ground's normal as two signed bytes; zw: the plant's rank in
    // its tile, as its high and its low seven bits.
    @location(14) ground: vec4<f32>,
}

@vertex
fn vertex(vertex: ScatterImpostorVertex) -> AshlarImpostorVarying {
    let world_from_tile = mesh_functions::get_world_from_local(0u);
    let plant = scatter_plant(vertex.at, vertex.turn_seed, vertex.scale, vertex.ground);
    let presence = scatter_presence(world_from_tile, plant);

    let tile = mat3x3<f32>(
        world_from_tile[0].xyz,
        world_from_tile[1].xyz,
        world_from_tile[2].xyz,
    );
    let axis_x = tile * scatter_stand(vec3<f32>(1.0, 0.0, 0.0), plant);
    let axis_y = tile * scatter_stand(vec3<f32>(0.0, 1.0, 0.0), plant);
    let axis_z = tile * scatter_stand(vec3<f32>(0.0, 0.0, 1.0), plant);
    let size = plant.scale * presence.size;
    let centre = (world_from_tile * vec4<f32>(
        plant.at + scatter_stand(ashlar_impostor.sphere.xyz * size, plant),
        1.0,
    )).xyz;
    let instance = AshlarImpostorInstance(
        centre,
        size * max(length(axis_x), max(length(axis_y), length(axis_z))),
        mat3x3<f32>(normalize(axis_x), normalize(axis_y), normalize(axis_z)),
    );
    let corner = vec2<f32>(vertex.uv.x * 2.0 - 1.0, 1.0 - vertex.uv.y * 2.0);
    let world = ashlar_impostor_corner(instance, corner);

    var out: AshlarImpostorVarying;
    out.clip = position_world_to_clip(world);
    out.world = vec4<f32>(world, 1.0);
    out.sphere = vec4<f32>(instance.centre, instance.scale);
    out.axis_x = instance.rotation[0];
    out.axis_y = instance.rotation[1];
    out.axis_z = instance.rotation[2];
    out.instance = 0u;
    // The plant's tint, as its mesh levels are given it.
    out.tint = scatter_tint_code(plant);
    @if(VISIBILITY_RANGE_DITHER) out.dither = presence.dither;
    // A tile's previous transform is its current one, and a billboard's turn
    // with the camera is not reported.
    @if(MOTION_VECTOR_PREPASS) out.previous = vec4<f32>(world, 1.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.unclipped = out.clip.z;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.clip.z = min(out.clip.z, 1.0);
    return out;
}
