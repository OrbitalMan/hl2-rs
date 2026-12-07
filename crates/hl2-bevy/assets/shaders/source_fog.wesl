// World and 3D-skybox pixel fog (`common_ps_fxc.h` `CalcPixelFogFactor` / `BlendPixelFog`).
// Uses Bevy's per-camera `DistanceFog` uniform (`vb::fog`), strictly gated behind
// `@if(DISTANCE_FOG)` so cameras without `DistanceFog` (like `ViewmodelCamera`) never bind it.
import bevy_pbr::render::{
    mesh_view_bindings as vb,
    view_transformations::position_world_to_view,
};

@if(DISTANCE_FOG)
fn fog_factor(world_pos: vec3<f32>) -> f32 {
    let max_density = vb::fog.base_color.a;
    let start = vb::fog.be.x;
    let end = vb::fog.be.y;
    if max_density <= 0.0 || end <= start + 1e-4 {
        return 0.0;
    }
    var dist: f32;
    if vb::fog.directional_light_exponent > 0.5 {
        dist = length(world_pos - vb::view.world_position);
    } else {
        dist = max(-position_world_to_view(world_pos).z, 0.0);
    }
    let f = min(max_density, clamp((dist - start) / (end - start), 0.0, 1.0));
    return f * f;
}

@if(!DISTANCE_FOG)
fn fog_factor(world_pos: vec3<f32>) -> f32 {
    return 0.0;
}

/// Blends an unexposed linear RGB color toward linear fog color.
@if(DISTANCE_FOG)
fn apply_fog(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return mix(rgb, vb::fog.base_color.rgb, fog_factor(world_pos));
}

@if(!DISTANCE_FOG)
fn apply_fog(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return rgb;
}

/// Blends an already-exposed linear RGB color toward `fog.rgb * view.exposure`.
@if(DISTANCE_FOG)
fn apply_fog_exposed(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return mix(rgb, vb::fog.base_color.rgb * vb::view.exposure, fog_factor(world_pos));
}

@if(!DISTANCE_FOG)
fn apply_fog_exposed(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return rgb;
}

/// Attenuates additive surfaces toward black as fog thickens so they do not glow through fog.
@if(DISTANCE_FOG)
fn apply_fog_additive(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return rgb * (1.0 - fog_factor(world_pos));
}

@if(!DISTANCE_FOG)
fn apply_fog_additive(rgb: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return rgb;
}

/// Blends `DecalModulate` outputs toward neutral so fogged mod2x decals do not darken geometry.
@if(DISTANCE_FOG)
fn apply_fog_modulate(rgb: vec3<f32>, neutral: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return mix(rgb, neutral, fog_factor(world_pos));
}

@if(!DISTANCE_FOG)
fn apply_fog_modulate(rgb: vec3<f32>, neutral: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    return rgb;
}
