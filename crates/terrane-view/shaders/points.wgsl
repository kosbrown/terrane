// Point discs (plan 2.7): instanced screen-space discs, one instance per kept point. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). Decimation happens on the CPU
// (src/points.rs): the instance buffer is ordered by a stable per-point rank and the renderer
// draws a prefix of it, so the drawn subset does not depend on the camera.

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
};

// x, y local position; z = height (absolute) or offset above the terrain; w = radius in pixels.
// mode.x = packed sRGB RGBA8 colour, mode.y = 1 for an absolute height, 0 draped.
@vertex
fn vs_point(@builtin(vertex_index) vi: u32, @location(0) p: vec4<f32>, @location(1) mode: vec4<u32>) -> PointOut {
    // Triangle strip of four corners.
    let corners = array<vec2<f32>, 4>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, 1.0)
    );
    let corner = corners[vi % 4u];
    var z = p.z;
    if (mode.y == 0u) {
        z = height_lod(p.xy, lod_value(p.xy)) + p.z;
    }
    let w = scene_point(p.xy, z);
    // The disc sits at the point; its depth is taken a radius closer to the camera so the
    // terrain does not cut it (never in front of the near plane).
    let c0 = fx.view_proj * vec4<f32>(w, 1.0);
    var depth = c0.z / c0.w;
    if (fx.misc.x < 0.5) {
        let c1 = fx.view_proj * vec4<f32>(w - g.forward.xyz * pixel_size(w) * (p.w + 1.0), 1.0);
        depth = max(c1.z / c1.w, 0.0);
    }
    let clip = vec4<f32>(c0.xy + corner * p.w * 2.0 * g.screen.xy * c0.w, depth * c0.w, c0.w);
    var out: PointOut;
    out.clip = clip;
    out.corner = corner;
    out.color = vec4<f32>(v2_linear(unpack4x8unorm(mode.x).rgb), 1.0);
    return out;
}

@fragment
fn fs_point(in: PointOut) -> @location(0) vec4<f32> {
    let r = length(in.corner);
    if (r > 1.0) {
        discard;
    }
    // A darker rim separates neighbouring discs and shows them on any ground.
    let rim = select(1.0, 0.45, r > 0.72);
    return vec4<f32>(v2_encode(in.color.rgb * rim), 1.0);
}
