// Water pass (plan 2.7): a second CDLOD pass over the nodes that hold water. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs). The water image (R32Float,
// bilinear by hand, src/water.rs `WaterMap`) holds per texel the surface height of standing
// water (a sea, a lake) or the depth of sloping water (a river), in drawn units, with two flags
// in the lowest mantissa bits. Standing water is drawn at its surface height, so a sea or a
// lake is flat at every LOD; its depth is the surface minus the terrain height that the terrain
// pass samples at the pixel, so the true terrain cuts the coast. Sloping water stands on the
// terrain: at the mesh height plus its depth, and its depth alone decides where it shows.
// Shading: Beer-Lambert transmittance through the water column, Schlick Fresnel reflection of
// the sky, procedural ripples and a sun glint. Output is premultiplied alpha over the terrain:
// the column's in-scattered light and the reflection are added, the terrain behind is scaled
// by the mean transmittance.

// Flags in the lowest mantissa bits of a texel (water.rs `WATER_FLAG`, `SLOPE_FLAG`): water may
// be drawn there; the value is the depth of sloping water. With kinds (fx.water_size.z) one more:
// the water is fresh, not salt.
const WATER_FLAG: u32 = 1u;
const SLOPE_FLAG: u32 = 2u;
const FRESH_FLAG: u32 = 4u;

// The four texels around a point, blended: the standing water and the sloping water apart.
struct WaterSample {
    // Bilinear surface height of the standing water texels (the sloping ones count 0).
    standing: f32,
    // Bilinear weight of the standing water texels.
    standing_w: f32,
    // Bilinear depth of the sloping water texels (the standing ones count 0).
    sloping: f32,
    // One of the four texels is sloping water.
    any_sloping: bool,
    // One of the four texels allows water, and the point is inside the image.
    open: bool,
    // Bilinear weight of the fresh water texels (an image with kinds only).
    fresh: f32,
};

// The water says which part is salt and which is fresh.
fn water_has_kinds() -> bool {
    return fx.water_size.z != 0u;
}

// The colour of the water: absorption per metre and scattering.
struct WaterLook {
    absorb: vec3<f32>,
    scatter: vec3<f32>,
};

// The look of water that is fresh with weight `fresh` (else salt); without kinds the plain look.
fn water_look(fresh: f32) -> WaterLook {
    if (!water_has_kinds()) {
        return WaterLook(fx.water_absorb.xyz, fx.water_scatter.xyz);
    }
    return WaterLook(
        mix(fx.water_salt_absorb.xyz, fx.water_fresh_absorb.xyz, fresh),
        mix(fx.water_salt_scatter.xyz, fx.water_fresh_scatter.xyz, fresh)
    );
}

fn bilerp(q: vec4<f32>, f: vec2<f32>) -> f32 {
    return mix(mix(q.x, q.y, f.x), mix(q.z, q.w, f.x), f.y);
}

fn water_sample(pos: vec2<f32>) -> WaterSample {
    let size = vec2<i32>(fx.water_size.xy);
    let uv = (pos - fx.water_rect.xy) / max(fx.water_rect.zw, vec2<f32>(1e-6));
    let t = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let i0 = floor(t);
    let f = t - i0;
    let i = vec2<i32>(i0);
    let lim = size - vec2<i32>(1);
    let bits = vec4<u32>(
        bitcast<u32>(textureLoad(water_map, clamp(i, vec2<i32>(0), lim), 0).x),
        bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), lim), 0).x),
        bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), lim), 0).x),
        bitcast<u32>(textureLoad(water_map, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), lim), 0).x)
    );
    let flags = WATER_FLAG | SLOPE_FLAG | select(0u, FRESH_FLAG, water_has_kinds());
    let v = bitcast<vec4<f32>>(bits & vec4<u32>(~flags));
    let slope = (bits & vec4<u32>(SLOPE_FLAG)) != vec4<u32>(0u);
    let zero = vec4<f32>(0.0);
    return WaterSample(
        bilerp(select(v, zero, slope), f),
        bilerp(select(vec4<f32>(1.0), zero, slope), f),
        bilerp(select(zero, v, slope), f),
        any(slope),
        any((bits & vec4<u32>(WATER_FLAG)) != vec4<u32>(0u)) && v2_inside(uv),
        bilerp(select(zero, vec4<f32>(1.0), (bits & vec4<u32>(FRESH_FLAG)) != vec4<u32>(0u)), f)
    );
}

// Water surface height over a point whose sloping water stands on the height `base`.
fn water_surface(s: WaterSample, base: f32) -> f32 {
    // An all-standing quad gives its level exactly (a sea is flat).
    if (!s.any_sloping) {
        return s.standing;
    }
    return s.standing + s.sloping + (1.0 - s.standing_w) * base;
}

// Water depth above the ground point `ground` (drawn units; 0 where no water is allowed).
fn water_depth(ground: vec3<f32>) -> f32 {
    let s = water_sample(ground.xy);
    let d = s.standing - s.standing_w * ground.z + s.sloping;
    return select(0.0, max(d, 0.0), s.open);
}

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
};

@vertex
fn vs_water(@location(0) v: vec4<u32>, @location(1) node: vec4<u32>) -> WaterOut {
    // Standing water at its level; sloping water on the mesh, as the terrain is drawn.
    let mesh = cdlod_surface(v, node);
    let xy = mesh.xy;
    let z = water_surface(water_sample(xy), mesh.z);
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
    // terrain cuts the coast of standing water.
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
    let look = water_look(water_sample(pos.xy).fresh);
    let trans = exp(-look.absorb * path);
    let up = 0.5 + 0.5 * n.z;
    let e = g.sun_irr.xyz * max(g.sun_dir.z, 0.0) + g.sky_irr.xyz * up * g.output.z;
    let body = look.scatter * e / PI * (vec3<f32>(1.0) - trans);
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
