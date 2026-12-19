// Sky pass of the viewport (plan 2.7). Owner: V1.
//
// One full-screen triangle. Each pixel looks up the 64 x 32 single-scattering sky table
// (terrane-light) for its view direction, adds the sun disc and tone-maps like the terrain pass.
// Orthographic views use the rays of a 45-degree perspective camera with the same orientation,
// so the backdrop is a gradient rather than one colour.

struct Sky {
    // columns of the camera basis: right, up, forward (xyz), w unused
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    // x = tan(fov / 2), y = aspect, z = exposure, w = 1 to encode sRGB in the shader
    proj: vec4<f32>,
    // xyz towards the sun, w = cos of the sun disc radius
    sun_dir: vec4<f32>,
    // rgb sun radiance of the disc, w = ground darkening below the horizon
    sun_disc: vec4<f32>,
    // rgb ground colour seen below the horizon
    ground: vec4<f32>,
};

@group(0) @binding(0) var<uniform> s: Sky;
@group(0) @binding(1) var sky_table: texture_2d<f32>;

const PI: f32 = 3.14159265;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    var o: VsOut;
    o.clip = vec4<f32>(x, y, 0.0, 1.0);
    o.ndc = vec2<f32>(x, y);
    return o;
}

fn table(view: vec3<f32>) -> vec3<f32> {
    let horiz = length(view.xy);
    let beta = atan2(max(view.z, 0.0), horiz);
    let sh = s.sun_dir.xy;
    var gamma = 0.0;
    if (horiz > 1e-6 && length(sh) > 1e-6) {
        gamma = acos(clamp(dot(view.xy / horiz, normalize(sh)), -1.0, 1.0));
    }
    let fi = gamma / PI * 63.0;
    let fj = clamp(beta / (0.5 * PI), 0.0, 1.0) * 31.0;
    let i0 = min(i32(floor(fi)), 62);
    let j0 = min(i32(floor(fj)), 30);
    let ti = fi - f32(i0);
    let tj = fj - f32(j0);
    let a = textureLoad(sky_table, vec2<i32>(i0, j0), 0).xyz;
    let b = textureLoad(sky_table, vec2<i32>(i0 + 1, j0), 0).xyz;
    let c = textureLoad(sky_table, vec2<i32>(i0, j0 + 1), 0).xyz;
    let d = textureLoad(sky_table, vec2<i32>(i0 + 1, j0 + 1), 0).xyz;
    return mix(mix(a, b, ti), mix(c, d, ti), tj);
}

fn tone(c: vec3<f32>) -> vec3<f32> {
    let x = vec3<f32>(1.0) - exp(-c * s.proj.z);
    if (s.proj.w > 0.5) {
        let lo = x * 12.92;
        let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
        return select(hi, lo, x <= vec3<f32>(0.0031308));
    }
    return x;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let t = s.proj.x;
    let v = normalize(s.forward.xyz + s.right.xyz * (in.ndc.x * t * s.proj.y) + s.up.xyz * (in.ndc.y * t));
    var c = table(v);
    if (v.z < 0.0) {
        // Below the horizon: fade to the ground colour.
        let k = clamp(-v.z * 8.0, 0.0, 1.0);
        c = mix(c, s.ground.xyz, k * s.sun_disc.w);
    } else if (dot(v, s.sun_dir.xyz) > s.sun_dir.w) {
        c = c + s.sun_disc.xyz;
    }
    return vec4<f32>(tone(c), 1.0);
}
