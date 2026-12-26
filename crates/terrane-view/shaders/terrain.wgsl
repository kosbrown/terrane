// Terrain pass of the viewport (plan 2.7). Owner: V1. V2 composes this file with
// overlay.wgsl, water.wgsl, points.wgsl and lines.wgsl into one module (src/modes.rs).
//
// CDLOD: one shared 65 x 65 grid drawn instanced; per instance the node's level, position and
// edge flags (see src/cdlod.rs). There are no skirts: the forced morph on transition edges makes
// the mesh watertight, so nothing hangs below the surface. Heights are R32Float array-texture
// pages read with textureLoad and a bilinear interpolation written here (R32Float is not
// filterable without an optional feature). Positions are relative to the terrain origin (x east,
// y north), z is the absolute height in metres.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz eye (virtual in orthographic projection), w = 1 perspective, 0 orthographic
    eye: vec4<f32>,
    // xyz forward, w = near (view depth)
    forward: vec4<f32>,
    // x = a, y = b of pixel size = max(depth, near) * a + b; z = LOD offset; w = z_ref
    lod: vec4<f32>,
    // x = level-0 pixel size, y = level-0 width, z = height (pixels), w = page size (texels)
    terrain: vec4<f32>,
    // x = min level, y = max level, z = gutter, w = normal LOD offset (log2(1 / px))
    levels: vec4<f32>,
    // page table row of each level (16 levels, 4 per vec4)
    level_rows: array<vec4<u32>, 4>,
    sun_dir: vec4<f32>,
    sun_irr: vec4<f32>,
    sky_irr: vec4<f32>,
    ground_irr: vec4<f32>,
    // rgb default albedo, w unused
    albedo: vec4<f32>,
    // rgb Rayleigh scattering at sea level (1/m), w = Rayleigh scale height
    atmo_r: vec4<f32>,
    // x = Mie scattering, y = Mie extinction, z = Mie scale height, w = Mie g
    atmo_m: vec4<f32>,
    // x = height fog density (1/m), y = fog height falloff (1/m), z = fog base height, w = aerial strength
    fog: vec4<f32>,
    // x = exposure, y = 1 to encode sRGB in the shader, z = sky irradiance boost for the ambient, w = sun disc
    output: vec4<f32>,
    // light map rectangles (local min xy, size xy)
    ao_rect: vec4<f32>,
    lit_rect: vec4<f32>,
    // x = has ao, y = has lit, z = has colour pages, w = debug LOD tint
    flags: vec4<u32>,
    // x, y = 1 / image size; z, w = the lowest and the highest terrain height (m) in the Globe
    // view, else 0
    screen: vec4<f32>,
    // Globe view (globe.wgsl): x = sphere radius R (m), y = relief k, z = sea height (m),
    // w = 1 in the Globe view (2 with the sea shell drawn), 0 in the flat view
    globe: vec4<f32>,
    // x = map width W (m), y = map height H (m), z = south pole height, w = north pole height
    globe_map: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var heights: texture_2d_array<f32>;
@group(0) @binding(2) var page_table: texture_2d<i32>;
@group(0) @binding(3) var colors: texture_2d_array<f32>;
@group(0) @binding(4) var lin: sampler;
@group(0) @binding(5) var ao_map: texture_2d<f32>;
@group(0) @binding(6) var lit_map: texture_2d<f32>;
@group(0) @binding(7) var sky_table: texture_2d<f32>;

const GRID: u32 = 64u;
const PI: f32 = 3.14159265;

fn level_row(l: u32) -> u32 {
    return g.level_rows[l / 4u][l % 4u];
}

fn level_size(l: u32) -> vec2<u32> {
    let s = 1u << l;
    let w = u32(g.terrain.y);
    let h = u32(g.terrain.z);
    return vec2<u32>((w + s - 1u) >> l, (h + s - 1u) >> l);
}

// Page-table entry (x = height layer, y = colour layer, -1 = missing) of the page of level l
// that holds level pixel coordinate c (continuous, pixel centres at i + 0.5).
fn page_of(l: u32, c: vec2<f32>) -> vec2<i32> {
    let p = g.terrain.w;
    let n = (level_size(l) + vec2<u32>(u32(p) - 1u)) / u32(p);
    let pg = clamp(vec2<i32>(floor(c / p)), vec2<i32>(0), vec2<i32>(n) - vec2<i32>(1));
    return vec2<i32>(pg);
}

fn table(l: u32, pg: vec2<i32>) -> vec2<i32> {
    let t = textureLoad(page_table, vec2<i32>(pg.x, pg.y + i32(level_row(l))), 0);
    return t.xy;
}

fn level_px(l: u32) -> f32 {
    return g.terrain.x * f32(1u << l);
}

// Bilinear height of level l at local position pos, from a resident page. ok = false if the page
// is not resident.
struct Sample {
    h: f32,
    ok: bool,
};

fn height_at_level(l: u32, pos: vec2<f32>) -> Sample {
    let c = pos / level_px(l);
    let pg = page_of(l, c);
    let layer = table(l, pg).x;
    if (layer < 0) {
        return Sample(0.0, false);
    }
    let p = g.terrain.w;
    let gut = g.levels.z;
    let t = c - vec2<f32>(0.5) - vec2<f32>(pg) * p + vec2<f32>(gut);
    let i0 = floor(t);
    let f = t - i0;
    let i = vec2<i32>(i0);
    let lim = vec2<i32>(i32(p + 2.0 * gut) - 1);
    let a = textureLoad(heights, clamp(i, vec2<i32>(0), lim), layer, 0).x;
    let b = textureLoad(heights, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), lim), layer, 0).x;
    let cc = textureLoad(heights, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), lim), layer, 0).x;
    let d = textureLoad(heights, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), lim), layer, 0).x;
    return Sample(mix(mix(a, b, f.x), mix(cc, d, f.x), f.y), true);
}

// Height of the finest resident level at or above l.
fn height_from(l: u32, pos: vec2<f32>) -> f32 {
    let maxl = u32(g.levels.y);
    var k = l;
    loop {
        let s = height_at_level(k, pos);
        if (s.ok || k >= maxl) {
            return select(g.lod.w, s.h, s.ok);
        }
        k = k + 1u;
    }
    return g.lod.w;
}

// Height as a function of position only: trilinear between page levels floor(d), floor(d) + 1.
fn height_lod(pos: vec2<f32>, d: f32) -> f32 {
    let dl = clamp(d, g.levels.x, g.levels.y);
    let l0 = u32(floor(dl));
    let l1 = min(l0 + 1u, u32(g.levels.y));
    let f = dl - floor(dl);
    let h0 = surface_height(l0, pos);
    if (f <= 0.0 || l1 == l0) {
        return h0;
    }
    return mix(h0, surface_height(l1, pos), f);
}

fn pixel_size(p: vec3<f32>) -> f32 {
    let depth = dot(p - g.eye.xyz, g.forward.xyz);
    return max(depth, g.forward.w) * g.lod.x + g.lod.y;
}

fn lod_value(xy: vec2<f32>) -> f32 {
    if (globe_on()) {
        return globe_lod_value(xy);
    }
    return log2(max(pixel_size(vec3<f32>(xy, g.lod.w)), 1e-12)) + g.lod.z;
}

fn mesh_pos(k: vec2<u32>, l: u32) -> vec2<f32> {
    if (globe_on()) {
        return globe_mesh_pos(k, l);
    }
    let px = g.terrain.x;
    let fine = vec2<f32>(k << vec2<u32>(l));
    let hi = vec2<f32>(g.terrain.y - 0.5, g.terrain.z - 0.5) * px;
    return clamp((fine + vec2<f32>(0.5)) * px, vec2<f32>(0.5 * px), hi);
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) pos: vec3<f32>,
    @location(1) @interpolate(flat) level: u32,
    // Grid coordinates of the vertex in its node (0 ... 64; the LOD wireframe of V2).
    @location(2) cell: vec2<f32>,
};

// Morphed surface position (local xy, height z) of grid vertex v of node `node` (shared by the
// terrain pass and V2's water pass).
fn cdlod_surface(v: vec4<u32>, node: vec4<u32>) -> vec3<f32> {
    let l = node.x;
    let k = vec2<u32>(node.y * GRID + v.x, node.z * GRID + v.y);
    let p_l = mesh_pos(k, l);
    // Odd vertices move onto the next coarser grid. The morph comes from the LOD value at the
    // coarse vertex, so the four vertices of a 2 x 2 block move by the same amount and no
    // triangle collapses onto three distinct points (a T-junction that shows as a pinhole).
    let p_c = mesh_pos(k & vec2<u32>(~1u), l);
    var m = clamp(lod_value(p_c) - f32(l), 0.0, 1.0);
    let flags = node.w;
    // Forced morph on transition edges: 1 towards a coarser neighbour, 0 towards a finer one.
    let on_w = v.x == 0u;
    let on_e = v.x == GRID;
    let on_s = v.y == 0u;
    let on_n = v.y == GRID;
    // Towards a finer neighbour, the inner part of the row next to the edge does not morph
    // either: else it collapses onto the edge, and the odd edge vertices (which stay) make thin
    // vertical triangles along the edge.
    let inner_col = v.x > 0u && v.x < GRID;
    let inner_row = v.y > 0u && v.y < GRID;
    let near_w = on_w || (v.x == 1u && inner_row);
    let near_e = on_e || (v.x == GRID - 1u && inner_row);
    let near_s = on_s || (v.y == 1u && inner_col);
    let near_n = on_n || (v.y == GRID - 1u && inner_col);
    if ((near_w && (flags & 16u) != 0u) || (near_e && (flags & 32u) != 0u) || (near_s && (flags & 64u) != 0u) || (near_n && (flags & 128u) != 0u)) {
        m = 0.0;
    }
    if ((on_w && (flags & 1u) != 0u) || (on_e && (flags & 2u) != 0u) || (on_s && (flags & 4u) != 0u) || (on_n && (flags & 8u) != 0u)) {
        m = 1.0;
    }
    // A full morph takes p_c exactly (not through mix, which can round): then the vertex is
    // bit-equal to the vertex of the coarser neighbour.
    let xy = select(mix(p_l, p_c, m), p_c, m >= 1.0);
    return vec3<f32>(xy, height_lod(xy, lod_value(xy)));
}

@vertex
fn vs_main(@location(0) v: vec4<u32>, @location(1) node: vec4<u32>) -> VsOut {
    let s = cdlod_surface(v, node);
    var out: VsOut;
    out.pos = s;
    out.clip = g.view_proj * vec4<f32>(scene_point(s.xy, s.z), 1.0);
    out.level = node.x;
    out.cell = vec2<f32>(v.xy);
    return out;
}

// ---- shading ----

fn rayleigh_phase(mu: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + mu * mu);
}

fn hg_phase(mu: f32, gg: f32) -> f32 {
    let d = max(1.0 + gg * gg - 2.0 * gg * mu, 1e-6);
    return (1.0 - gg * gg) / (4.0 * PI * d * sqrt(d));
}

// Optical depth integral of an exponential layer of scale height hs from altitude h0 along a
// segment of length d with sine of elevation sb (closed form; terrane-light sky.rs).
fn layer_integral(h0: f32, sb: f32, d: f32, hs: f32) -> f32 {
    let base = exp(-max(h0, 0.0) / hs);
    let k = d * sb / hs;
    if (abs(k) < 1e-4) {
        return base * d * (1.0 - 0.5 * k);
    }
    return base * hs * (1.0 - exp(-k)) / sb;
}

struct Aerial {
    t: vec3<f32>,
    inscatter: vec3<f32>,
};

fn aerial(cam_alt: f32, view: vec3<f32>, d: f32) -> Aerial {
    let ir = layer_integral(cam_alt, view.z, d, g.atmo_r.w);
    let im = layer_integral(cam_alt, view.z, d, g.atmo_m.z);
    let mu = dot(view, shade_sun());
    let pr = rayleigh_phase(mu);
    let pm = hg_phase(mu, g.atmo_m.w);
    let tau = g.atmo_r.xyz * ir + vec3<f32>(g.atmo_m.y * im);
    let t = exp(-tau);
    let scat = (g.atmo_r.xyz * pr * ir + vec3<f32>(g.atmo_m.x * pm * im)) / max(tau, vec3<f32>(1e-9));
    return Aerial(t, g.sun_irr.xyz * scat * (vec3<f32>(1.0) - t));
}

// Sky table look-up for a unit view direction (bilinear by hand; RGBA32F is not filterable).
fn sky(view: vec3<f32>) -> vec3<f32> {
    let horiz = length(view.xy);
    let beta = atan2(max(view.z, 0.0), horiz);
    let s = normalize(g.sun_dir.xy + vec2<f32>(1e-9, 0.0));
    var gamma = 0.0;
    if (horiz > 1e-6) {
        let c = clamp(dot(view.xy / horiz, s), -1.0, 1.0);
        gamma = acos(c);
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
    let x = vec3<f32>(1.0) - exp(-c * g.output.x);
    if (g.output.y > 0.5) {
        // Encode sRGB for a non-sRGB target.
        let lo = x * 12.92;
        let hi = 1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
        return select(hi, lo, x <= vec3<f32>(0.0031308));
    }
    return x;
}

fn light_map(t: texture_2d<f32>, rect: vec4<f32>, pos: vec2<f32>) -> f32 {
    let uv = (pos - rect.xy) / rect.zw;
    // y up in the world, row 0 = south = texture row 0.
    return textureSampleLevel(t, lin, uv, 0.0).x;
}

fn albedo_at(l: u32, pos: vec2<f32>) -> vec3<f32> {
    if (g.flags.z == 0u) {
        return g.albedo.xyz;
    }
    let maxl = u32(g.levels.y);
    var k = l;
    loop {
        let c = pos / level_px(k);
        let pg = page_of(k, c);
        let layer = table(k, pg).y;
        if (layer >= 0) {
            let p = g.terrain.w;
            let tex = p + 2.0 * g.levels.z;
            let uv = (c - vec2<f32>(pg) * p + vec2<f32>(g.levels.z)) / tex;
            return textureSampleLevel(colors, lin, uv, layer, 0.0).xyz;
        }
        if (k >= maxl) {
            return g.albedo.xyz;
        }
        k = k + 1u;
    }
    return g.albedo.xyz;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) top: bool) -> @location(0) vec4<f32> {
    let pos = in.pos;
    // The drawn position: pos in the flat view, the point on the sphere in the Globe view,
    // which shades in the local frame of the point (globe.wgsl).
    let world = scene_point(pos.xy, pos.z);
    let ps = pixel_size(world);
    let pixel_level = log2(max(ps, 1e-12)) + g.levels.w;
    let nl = u32(clamp(floor(pixel_level), g.levels.x, g.levels.y));
    // Per-pixel normal from the page level matching the projected pixel size.
    let d = level_px(nl);
    let hx0 = surface_height(nl, pos.xy - vec2<f32>(d, 0.0));
    let hx1 = surface_height(nl, pos.xy + vec2<f32>(d, 0.0));
    let hy0 = surface_height(nl, pos.xy - vec2<f32>(0.0, d));
    let hy1 = surface_height(nl, pos.xy + vec2<f32>(0.0, d));
    var n = normalize(vec3<f32>(-(hx1 - hx0) / (2.0 * d), -(hy1 - hy0) / (2.0 * d), 1.0));
    if (globe_on()) {
        n = globe_begin_shading(pos.xy, vec2<f32>(hx1 - hx0, hy1 - hy0) / (2.0 * d));
    }

    var ao = 1.0;
    if (g.flags.x != 0u) {
        ao = light_map(ao_map, g.ao_rect, pos.xy);
    }
    var lit = 1.0;
    if (g.flags.y != 0u) {
        lit = light_map(lit_map, g.lit_rect, pos.xy);
    }
    // The grid is counter-clockwise seen from above, so a back face is the underside of the
    // surface (the camera is below it, or looks in at the outer edge of the terrain). The lit
    // colour of the underside is plain: a flat face that looks down, without relief, shadow or
    // occlusion. The display modes (v2_finish) show the data of the surface (n, ao, lit) on
    // both sides.
    var shade_n = n;
    var shade_ao = ao;
    var shade_lit = lit;
    if (!top) {
        shade_n = vec3<f32>(0.0, 0.0, -1.0);
        shade_ao = 1.0;
        shade_lit = 1.0;
    }
    var albedo = surface_albedo(nl, pos.xy);
    if (g.flags.w != 0u) {
        // Debug tint per CDLOD level.
        let t = f32(in.level % 6u) / 6.0;
        albedo = mix(albedo, vec3<f32>(0.5 + 0.5 * cos(6.283 * t), 0.5 + 0.5 * cos(6.283 * (t + 0.33)), 0.5 + 0.5 * cos(6.283 * (t + 0.67))), 0.6);
    }
    let ndl = max(dot(shade_n, shade_sun()), 0.0);
    let direct = g.sun_irr.xyz * ndl * shade_lit;
    let up = 0.5 + 0.5 * shade_n.z;
    var ambient = (g.sky_irr.xyz * up * g.output.z + g.ground_irr.xyz * (1.0 - up)) * shade_ao;
    if (globe_on()) {
        ambient = ambient * globe_night_light();
    }
    var col = albedo / PI * (direct + ambient);

    // Aerial perspective along the view ray (closed form) and exponential height fog.
    var view: vec3<f32>;
    var dist: f32;
    if (g.eye.w > 0.5) {
        let v = world - g.eye.xyz;
        dist = length(v);
        view = v / max(dist, 1e-6);
    } else {
        // Orthographic: the eye is virtual; the haze grows from the near plane (the front of
        // the scene).
        view = g.forward.xyz;
        dist = max(dot(world - g.eye.xyz, view) - g.forward.w, 0.0);
    }
    let cam = world - view * dist;
    if (g.fog.w > 0.0) {
        var cam_alt = cam.z;
        var air_view = view;
        if (globe_on()) {
            cam_alt = globe_altitude(cam);
            air_view = globe_to_local(view);
        }
        let a = aerial(cam_alt, air_view, dist * g.fog.w);
        col = col * a.t + a.inscatter;
    }
    if (g.fog.x > 0.0) {
        let f = g.fog.y;
        let dz = pos.z - cam.z;
        var amount = g.fog.x * dist * exp(-f * (cam.z - g.fog.z));
        if (abs(f * dz) > 1e-4) {
            amount = amount * (1.0 - exp(-f * dz)) / (f * dz);
        }
        let fog_col = sky(vec3<f32>(view.xy, 0.0)) * g.output.z;
        col = mix(col, fog_col, 1.0 - exp(-max(amount, 0.0)));
    }
    // Display modes, overlays and the draped reference image (V2, shaders/overlay.wgsl).
    var out = v2_finish(pos, n, pixel_level, albedo, ao, lit, col, in.level, in.cell);
    if (globe_on()) {
        // The Globe view blends the outline over the background (globe.wgsl).
        out.a = globe_edge_coverage(world, in.level, n.z);
    }
    return out;
}
