// Lines for gizmos and paths, and the mesh proxy (plan 2.7). Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). Lines are 1-pixel line lists in
// local coordinates; a vertex may be draped (z is then an offset above the terrain). Two pipelines
// draw them: the visible part at full strength, the part behind the terrain faint. The mesh proxy
// is a lit triangle mesh with flat normals from screen derivatives.

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

// p.xyz local position (z offset above the terrain when p.w = 1); color display-linear RGBA.
@vertex
fn vs_line(@location(0) p: vec4<f32>, @location(1) color: vec4<f32>) -> LineOut {
    var z = p.z;
    if (p.w > 0.5) {
        z = height_lod(p.xy, lod_value(p.xy)) + p.z;
    }
    let w = scene_point(p.xy, z);
    // Depth two pixels closer to the camera: lines on the ground are not cut by it (never in
    // front of the near plane).
    let c0 = fx.view_proj * vec4<f32>(w, 1.0);
    var depth = c0.z / c0.w;
    if (fx.misc.x < 0.5) {
        let c1 = fx.view_proj * vec4<f32>(w - g.forward.xyz * pixel_size(w) * 2.0, 1.0);
        depth = max(c1.z / c1.w, 0.0);
    }
    var out: LineOut;
    out.clip = vec4<f32>(c0.xy, depth * c0.w, c0.w);
    if (globe_on() && p.w <= 0.5) {
        // Tool gizmos are placed in flat world metres: not drawn on the globe (outside the
        // clip volume).
        out.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    out.color = color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(v2_encode(in.color.rgb), in.color.a);
}

@fragment
fn fs_line_hidden(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(v2_encode(in.color.rgb), in.color.a * 0.3);
}

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
};

@vertex
fn vs_mesh(@location(0) p: vec4<f32>) -> MeshOut {
    var out: MeshOut;
    out.pos = p.xyz;
    out.clip = fx.view_proj * vec4<f32>(p.xyz, 1.0);
    return out;
}

@fragment
fn fs_mesh(in: MeshOut) -> @location(0) vec4<f32> {
    var n = normalize(cross(dpdx(in.pos), dpdy(in.pos)));
    if (fx.misc.x > 0.5) {
        n = vec3<f32>(0.0, 0.0, 1.0);
    }
    // Face the viewer (either winding).
    if (dot(n, g.forward.xyz) > 0.0) {
        n = -n;
    }
    let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
    let up = 0.5 + 0.5 * n.z;
    let e = g.sun_irr.xyz * ndl + g.sky_irr.xyz * up * g.output.z + g.ground_irr.xyz * (1.0 - up);
    let c = v2_tone(fx.mesh_color.rgb / PI * e);
    return vec4<f32>(v2_encode(c), fx.mesh_color.a);
}
