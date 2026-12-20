// Water pass (plan 2.7): a second CDLOD pass over the nodes that hold water. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). The surface is the terrain
// height plus the water depth (R32Float, bilinear by hand). Shading: Beer-Lambert transmittance
// through the water column, Schlick Fresnel reflection of the sky, procedural ripples and a sun
// glint. Output is premultiplied alpha over the terrain: the column's in-scattered light and the
// reflection are added, the terrain behind is scaled by the mean transmittance.

fn water_depth(pos: vec2<f32>) -> f32 {
    let size = vec2<i32>(fx.water_size.xy);
    let t = (pos - fx.water_rect.xy) / max(fx.water_rect.zw, vec2<f32>(1e-6)) * vec2<f32>(size) - vec2<f32>(0.5);
    let i0 = floor(t);
    let f = t - i0;
    let i = vec2<i32>(i0);
    let lim = size - vec2<i32>(1);
    let a = textureLoad(water_map, clamp(i, vec2<i32>(0), lim), 0).x;
    let b = textureLoad(water_map, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), lim), 0).x;
    let c = textureLoad(water_map, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), lim), 0).x;
    let d = textureLoad(water_map, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), lim), 0).x;
    let v = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
    // No water outside the image.
    let uv = (pos - fx.water_rect.xy) / max(fx.water_rect.zw, vec2<f32>(1e-6));
    return select(0.0, max(v, 0.0), v2_inside(uv));
}

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
};

@vertex
fn vs_water(@location(0) v: vec4<u32>, @location(1) node: vec4<u32>) -> WaterOut {
    // Skirt vertices stay on the surface (no skirt for water).
    let s = cdlod_surface(v, node);
    let z = s.z + water_depth(s.xy);
    var out: WaterOut;
    out.pos = vec3<f32>(s.xy, z);
    out.clip = g.view_proj * vec4<f32>(s.xy, z, 1.0);
    return out;
}

// Slope (dz/dx, dz/dy) of four directional sine ripples of wavelength `l`.
fn ripple_slope(p: vec2<f32>, l: f32, t: f32) -> vec2<f32> {
    var s = vec2<f32>(0.0);
    let dirs = array<vec2<f32>, 4>(
        vec2<f32>(0.80, 0.60),
        vec2<f32>(-0.45, 0.89),
        vec2<f32>(0.97, -0.26),
        vec2<f32>(-0.71, -0.70)
    );
    let scales = array<f32, 4>(1.0, 0.63, 0.41, 0.27);
    for (var i = 0u; i < 4u; i = i + 1u) {
        let li = l * scales[i];
        let k = 6.2831853 / li;
        let w = sqrt(9.81 * k);
        let ph = k * dot(dirs[i], p) - w * t + f32(i) * 1.7;
        // Amplitude proportional to the wavelength: the same slope for every component.
        s = s + dirs[i] * cos(ph) * 0.25;
    }
    return s;
}

@fragment
fn fs_water(in: WaterOut) -> @location(0) vec4<f32> {
    let pos = in.pos;
    let depth = water_depth(pos.xy);
    if (depth < fx.water_absorb.w) {
        discard;
    }
    var view: vec3<f32>;
    var dist: f32;
    if (g.eye.w > 0.5) {
        let v = pos - g.eye.xyz;
        dist = length(v);
        view = v / max(dist, 1e-6);
    } else {
        view = g.forward.xyz;
        dist = max(dot(pos - g.eye.xyz, view) - g.forward.w, 0.0);
    }
    // Ripples fade out where a wavelength covers fewer than about four pixels.
    let ps = pixel_size(pos);
    let l = max(fx.water_ripple.x, 1e-3);
    let fade = clamp((l / max(ps, 1e-6) - 4.0) / 8.0, 0.0, 1.0);
    let sl = ripple_slope(pos.xy, l, fx.water_ripple.y) * fx.water_scatter.w * fade;
    let n = normalize(vec3<f32>(-sl.x, -sl.y, 1.0));
    let cos_v = clamp(dot(-view, n), 0.02, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
    // Beer-Lambert: down to the bottom and back up.
    let path = depth * (1.0 + 1.0 / max(cos_v, 0.2));
    let trans = exp(-fx.water_absorb.xyz * path);
    let up = 0.5 + 0.5 * n.z;
    let e = g.sun_irr.xyz * max(g.sun_dir.z, 0.0) + g.sky_irr.xyz * up * g.output.z;
    let body = fx.water_scatter.xyz * e / PI * (vec3<f32>(1.0) - trans);
    var r = reflect(view, n);
    r.z = abs(r.z);
    let glint = pow(max(dot(r, g.sun_dir.xyz), 0.0), 400.0) * fx.water_ripple.z;
    let refl = sky(r) * g.output.z + g.sun_irr.xyz * glint;
    var col = body * (1.0 - fresnel) + refl * fresnel;
    // The terrain's aerial perspective, so water and shore fade alike.
    let cam = pos - view * dist;
    if (g.fog.w > 0.0) {
        let a = aerial(cam.z, view, dist * g.fog.w);
        col = col * a.t + a.inscatter;
    }
    let alpha = clamp(1.0 - (1.0 - fresnel) * (trans.x + trans.y + trans.z) / 3.0, 0.0, 1.0);
    // Premultiplied: `col` is already the added light (in-scattering and reflection).
    return vec4<f32>(v2_encode(v2_tone(col)), alpha);
}
