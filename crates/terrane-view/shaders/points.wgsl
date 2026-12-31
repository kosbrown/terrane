// Point discs (plan 2.7): instanced screen-space discs, one instance per kept point. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). Decimation happens on the CPU
// (src/points.rs): the instance buffer is ordered by a stable per-point rank and the renderer
// draws a prefix of it, so the drawn subset does not depend on the camera.

// Places that lie close together on the screen get smaller: a disc of a village is at most a third
// of the distance between neighbours wide. The smallest places become dots of 1 or 2 pixels, and
// large ones stay larger. `distance_px` is the distance between neighbours in pixels.
fn place_radius(radius: f32, distance_px: f32) -> f32 {
    let village = 3.0;
    let share = min(distance_px / (3.0 * 2.0 * village), 1.0);
    return max(radius * share, 0.5 * radius - 0.5);
}

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
};

// x, y local position; z = height (absolute) or offset above the terrain; w = radius in pixels.
// mode.x = packed sRGB RGBA8 colour, mode.y = 1 for an absolute height, 0 draped, mode.z = the
// mean distance between neighbours in metres (f32 bits), 0 for a fixed size.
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
    var radius = p.w;
    let spacing = bitcast<f32>(mode.z);
    if (spacing > 0.0) {
        radius = place_radius(p.w, spacing / pixel_size(w));
    }
    // The disc sits at the point; its depth is taken a radius closer to the camera so the
    // terrain does not cut it (never in front of the near plane).
    let c0 = fx.view_proj * vec4<f32>(w, 1.0);
    var depth = c0.z / c0.w;
    if (fx.misc.x < 0.5) {
        let c1 = fx.view_proj * vec4<f32>(w - g.forward.xyz * pixel_size(w) * (radius + 1.0), 1.0);
        depth = max(c1.z / c1.w, 0.0);
    }
    let clip = vec4<f32>(c0.xy + corner * radius * 2.0 * g.screen.xy * c0.w, depth * c0.w, c0.w);
    var out: PointOut;
    out.clip = clip;
    // a dot of 1 or 2 pixels is a square: a circle could miss every pixel centre
    out.corner = corner * select(1.0, 0.5, radius < 1.25);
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
