// Water pass (plan 2.7): a second CDLOD pass over the nodes that hold water. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). The water image holds the
// surface height (ground plus depth, drawn units, R32Float, bilinear by hand) with a water flag
// in the lowest mantissa bit of each texel (src/water.rs `WaterMap`). Vertices take the surface
// height, so a sea or a lake is flat at every LOD; the fragment's depth is the surface minus the
// terrain height that the terrain pass samples at the pixel, so the true terrain cuts the coast.
// Shading: Beer-Lambert transmittance through the water column, Schlick Fresnel reflection of
// the sky, procedural ripples and a sun glint. Output is premultiplied alpha over the terrain:
// the column's in-scattered light and the reflection are added, the terrain behind is scaled
// by the mean transmittance.

// The lowest mantissa bit of a texel: water may be drawn there (water.rs `WATER_FLAG`).
const WATER_FLAG: u32 = 1u;

struct WaterSurface {
    // Bilinear surface height (drawn units).
    z: f32,
    // One of the four texels allows water, and the point is inside the image.
    open: bool,
};

fn water_surface(pos: vec2<f32>) -> WaterSurface {
    let size = vec2<i32>(fx.water_size.xy);
    let uv = (pos - fx.water_rect.xy) / max(fx.water_rect.zw, vec2<f32>(1e-6));
    let t = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let i0 = floor(t);
    let f = t - i0;
    let i = vec2<i32>(i0);
    let lim = size - vec2<i32>(1);
    let a = bitcast<u32>(textureLoad(water_map, clamp(i, vec2<i32>(0), lim), 0).x);
    let b = bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), lim), 0).x);
    let c = bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), lim), 0).x);
    let d = bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), lim), 0).x);
    let open = ((a | b | c | d) & WATER_FLAG) != 0u && v2_inside(uv);
    let level = vec4<f32>(
        bitcast<f32>(a & ~WATER_FLAG),
        bitcast<f32>(b & ~WATER_FLAG),
        bitcast<f32>(c & ~WATER_FLAG),
        bitcast<f32>(d & ~WATER_FLAG)
    );
    return WaterSurface(mix(mix(level.x, level.y, f.x), mix(level.z, level.w, f.x), f.y), open);
}

// Water depth above the ground point `ground` (drawn units; 0 where no water is allowed).
fn water_depth(ground: vec3<f32>) -> f32 {
    let w = water_surface(ground.xy);
    return select(0.0, max(w.z - ground.z, 0.0), w.open);
}

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
};

@vertex
fn vs_water(@location(0) v: vec4<u32>, @location(1) node: vec4<u32>) -> WaterOut {
    let xy = cdlod_surface(v, node).xy;
    let z = water_surface(xy).z;
    var out: WaterOut;
    out.pos = vec3<f32>(xy, z);
    out.clip = g.view_proj * vec4<f32>(xy, z, 1.0);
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

// Test probe (FLAG_WATER_PROBE): 24 bits of the f32 height `z` as RGB, opaque, so the
// premultiplied blend keeps them: bits 31 ... 8, or bits 23 ... 0 with FLAG_WATER_PROBE_LOW
// (water.rs `probe_height` joins the two renders).
fn water_probe(z: f32) -> vec4<f32> {
    let bits = bitcast<u32>(z) << select(0u, 8u, v2_flag(FLAG_WATER_PROBE_LOW));
    let rgb = vec3<u32>(bits >> 24u, (bits >> 16u) & 255u, (bits >> 8u) & 255u);
    return vec4<f32>(vec3<f32>(rgb) / 255.0, 1.0);
}

@fragment
fn fs_water(in: WaterOut) -> @location(0) vec4<f32> {
    let pos = in.pos;
    // The terrain height the terrain pass samples here, not the coarse mesh height: the true
    // terrain cuts the coast.
    let ground = height_lod(pos.xy, lod_value(pos.xy));
    let depth = water_depth(vec3<f32>(pos.xy, ground));
    if (depth < fx.water_absorb.w) {
        discard;
    }
    if (v2_flag(FLAG_WATER_PROBE)) {
        return water_probe(pos.z);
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
