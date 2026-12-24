// Display modes, overlays, draped reference image and the Flat 2D pass (plan 2.7). Owner: V2.
//
// Composed after terrain.wgsl into one module (src/modes.rs): uses its bindings (group 0) and
// functions (height_from, albedo_at, light_map, level_px, ...). Group 1 holds the V2 resources.
// The Topographic mode's shading is in topographic.wgsl (composed after this file).
// Colours: `v2_tone` maps linear radiance to display-linear values (the terrain's tone curve);
// `v2_out` encodes sRGB when the target is not an sRGB format.

struct Features {
    // Projection of points, lines and the mesh proxy (local coordinates): the terrain's in 3D,
    // the top-down map projection in Flat 2D.
    view_proj: mat4x4<f32>,
    // x = display mode, y = flags (see FLAG_*), z = major contour every n lines, w = unused
    mode: vec4<u32>,
    // x = ramp min height, y = ramp max height, z = slope ramp max (degrees), w = contour interval (m)
    heights: vec4<f32>,
    // rgb display-linear contour colour, a = opacity
    contour: vec4<f32>,
    // rgb display-linear mask colour, a = opacity
    mask_color: vec4<f32>,
    // local min xy, size xy of the mask, reference and water images
    mask_rect: vec4<f32>,
    ref_rect: vec4<f32>,
    water_rect: vec4<f32>,
    // x = reference opacity
    ref_params: vec4<f32>,
    // x, y = water texels; z, w unused
    water_size: vec4<u32>,
    // rgb absorption (1/m), w = smallest shown depth (m)
    water_absorb: vec4<f32>,
    // rgb scattering colour, w = ripple slope strength
    water_scatter: vec4<f32>,
    // x = ripple wavelength (m), y = time (s), z = sun glint strength, w = unused
    water_ripple: vec4<f32>,
    // Flat 2D: x, y = view centre (local), z = metres per pixel, w = tiling period scale (unused)
    flat_view: vec4<f32>,
    // x, y = image size (px), z, w = terrain extent (local metres, the tiling period)
    flat_size: vec4<f32>,
    // Flat 2D clear colour (display-linear rgb), a unused
    clear: vec4<f32>,
    // Mesh proxy albedo (linear rgb), a = opacity
    mesh_color: vec4<f32>,
    // x = 1 in Flat 2D (points, lines and the mesh are drawn flat, without depth), y, z, w unused
    misc: vec4<f32>,
    // Colours and height levels of the Topographic mode (topographic.wgsl)
    topo: Topographic,
};

@group(1) @binding(0) var<uniform> fx: Features;
@group(1) @binding(1) var mask_map: texture_2d<f32>;
@group(1) @binding(2) var ref_map: texture_2d<f32>;
@group(1) @binding(3) var water_map: texture_2d<f32>;

const FLAG_MASK: u32 = 1u;
const FLAG_CONTOURS: u32 = 2u;
const FLAG_REFERENCE: u32 = 4u;
const FLAG_WATER: u32 = 8u;
const FLAG_TILING: u32 = 16u;
const FLAG_TILE_BORDERS: u32 = 32u;
// Topographic: a viewed water depth is tinted in the map's water blue.
const FLAG_WATER_TINT: u32 = 64u;

const MODE_LIT: u32 = 0u;
const MODE_ALBEDO: u32 = 1u;
const MODE_HEIGHT: u32 = 2u;
const MODE_SLOPE: u32 = 3u;
const MODE_AO: u32 = 4u;
const MODE_SHADOW: u32 = 5u;
const MODE_NORMAL: u32 = 6u;
const MODE_WIRE: u32 = 7u;
const MODE_TOPOGRAPHIC: u32 = 8u;

fn v2_flag(bit: u32) -> bool {
    return (fx.mode.y & bit) != 0u;
}

fn v2_tone(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(1.0) - exp(-max(c, vec3<f32>(0.0)) * g.output.x);
}

fn v2_encode(x: vec3<f32>) -> vec3<f32> {
    if (g.output.y > 0.5) {
        let c = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
        let lo = c * 12.92;
        let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
        return select(hi, lo, c <= vec3<f32>(0.0031308));
    }
    return x;
}

// sRGB-encoded value to linear (for values meant as display values, e.g. the normal colours).
fn v2_linear(x: vec3<f32>) -> vec3<f32> {
    let c = clamp(x, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// Five-stop ramp (display-linear), t in 0 ... 1: deep blue, teal, green, ochre, near white.
fn v2_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0) * 4.0;
    let i = min(u32(floor(x)), 3u);
    let f = x - f32(i);
    var c0 = vec3<f32>(0.02, 0.05, 0.25);
    var c1 = vec3<f32>(0.02, 0.30, 0.35);
    switch i {
        case 0u: {
            c0 = vec3<f32>(0.02, 0.05, 0.25);
            c1 = vec3<f32>(0.02, 0.30, 0.35);
        }
        case 1u: {
            c0 = vec3<f32>(0.02, 0.30, 0.35);
            c1 = vec3<f32>(0.18, 0.45, 0.08);
        }
        case 2u: {
            c0 = vec3<f32>(0.18, 0.45, 0.08);
            c1 = vec3<f32>(0.62, 0.42, 0.10);
        }
        default: {
            c0 = vec3<f32>(0.62, 0.42, 0.10);
            c1 = vec3<f32>(0.92, 0.90, 0.86);
        }
    }
    return mix(c0, c1, f);
}

// Slope ramp (display-linear): flat green, 30 degrees yellow, 45 orange, steep dark red.
fn v2_slope_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    if (x < 0.5) {
        return mix(vec3<f32>(0.10, 0.40, 0.12), vec3<f32>(0.80, 0.70, 0.08), x * 2.0);
    }
    if (x < 0.75) {
        return mix(vec3<f32>(0.80, 0.70, 0.08), vec3<f32>(0.85, 0.30, 0.04), (x - 0.5) * 4.0);
    }
    return mix(vec3<f32>(0.85, 0.30, 0.04), vec3<f32>(0.35, 0.03, 0.03), (x - 0.75) * 4.0);
}

fn v2_rect_uv(rect: vec4<f32>, pos: vec2<f32>) -> vec2<f32> {
    return (pos - rect.xy) / max(rect.zw, vec2<f32>(1e-6));
}

fn v2_inside(uv: vec2<f32>) -> bool {
    return all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
}

// Casing of the contour lines: extra half width (pixels), display-linear colour and opacity.
const CONTOUR_CASING_PX: f32 = 0.9;
const CONTOUR_CASING_RGB: vec3<f32> = vec3<f32>(0.85, 0.85, 0.82);
const CONTOUR_CASING_OPACITY: f32 = 0.55;

// Distance (in pixels) to the nearest contour line of `h`, given its screen derivative.
fn v2_contour_px(h: f32, dh: f32, interval: f32) -> f32 {
    let t = h / interval;
    let d = abs(fract(t + 0.5) - 0.5) * interval;
    return d / max(dh, 1e-6);
}

// Opacity of an anti-aliased line of half width `width` pixels at `d_px` pixels from its centre.
fn v2_line_alpha(d_px: f32, width: f32) -> f32 {
    return 1.0 - smoothstep(width, width + 1.0, d_px);
}

// Height change across one pixel (`dxy` = fwidth of the ground position) from the terrain two
// page levels above the pixel's level `pixel_level`, that is over the 4 x 4 pixels around it.
// Each axis adds the height changes on both sides of the centre, so a small hill or hollow
// counts as steep ground (a central difference would see it as flat). fwidth of the height
// changes from one 2 x 2 pixel block to the next on rough ground; this does not.
fn v2_dh_coarse(xy: vec2<f32>, pixel_level: f32, dxy: vec2<f32>) -> f32 {
    let l = u32(clamp(floor(pixel_level) + 2.0, g.levels.x, g.levels.y));
    let d = level_px(l);
    let h0 = height_from(l, xy);
    let gx = abs(height_from(l, xy + vec2<f32>(d, 0.0)) - h0) + abs(h0 - height_from(l, xy - vec2<f32>(d, 0.0)));
    let gy = abs(height_from(l, xy + vec2<f32>(0.0, d)) - h0) + abs(h0 - height_from(l, xy - vec2<f32>(0.0, d)));
    return length(dxy) * length(vec2<f32>(gx, gy)) / (2.0 * d);
}

// Overlays on a display-linear colour: draped reference image, mask, contours. `dh` = fwidth of
// the height, `dxy` = fwidth of the ground position (both computed by the caller in uniform
// control flow), `pixel_level` = the fractional page level of the pixel's size.
fn v2_overlays(c_in: vec3<f32>, pos: vec3<f32>, dh: f32, dxy: vec2<f32>, pixel_level: f32) -> vec3<f32> {
    var c = c_in;
    if (v2_flag(FLAG_REFERENCE)) {
        let uv = v2_rect_uv(fx.ref_rect, pos.xy);
        if (v2_inside(uv)) {
            // Image rows are top (north) first.
            let r = textureSampleLevel(ref_map, lin, vec2<f32>(uv.x, 1.0 - uv.y), 0.0);
            c = mix(c, r.rgb, clamp(r.a * fx.ref_params.x, 0.0, 1.0));
        }
    }
    if (v2_flag(FLAG_MASK)) {
        let uv = v2_rect_uv(fx.mask_rect, pos.xy);
        if (v2_inside(uv)) {
            let m = textureSampleLevel(mask_map, lin, uv, 0.0).x;
            c = mix(c, fx.mask_color.rgb, clamp(m * fx.mask_color.a, 0.0, 1.0));
        }
    }
    if (v2_flag(FLAG_CONTOURS) && fx.heights.w > 0.0) {
        let interval = fx.heights.w;
        var width = 0.6;
        let major = f32(max(fx.mode.z, 1u)) * interval;
        if (fx.mode.z > 0u && v2_contour_px(pos.z, dh, major) < 1.0) {
            width = 1.1;
        }
        let d = v2_contour_px(pos.z, dh, interval);
        let a = v2_line_alpha(d, width);
        // No lines where they would crowd (closer than about 3 pixels) or where the ground is
        // flat at a contour height (the line would fill the whole flat).
        var fade = smoothstep(2.0, 4.0, interval / max(dh, 1e-6));
        fade = fade * smoothstep(0.001, 0.004, dh / interval);
        // A light casing on both sides of the dark line: the line stays readable on a dark
        // colour drape (shaded rock) as on a light one. Only where the lines have room for it
        // (about 7 pixels apart or more), also by the slope around the pixel: on rough ground
        // fwidth of the height changes from block to block, and a casing there would show as
        // light specks.
        let dh_c = v2_dh_coarse(pos.xy, pixel_level, dxy);
        let room = interval / max(max(dh, dh_c), 1e-6);
        let r = dh / max(dh_c, 1e-6);
        let even = smoothstep(0.4, 0.7, r) * (1.0 - smoothstep(1.5, 2.5, r));
        let casing = v2_line_alpha(d, width + CONTOUR_CASING_PX) * fade * smoothstep(6.0, 9.0, room) * even;
        c = mix(c, CONTOUR_CASING_RGB, casing * CONTOUR_CASING_OPACITY * fx.contour.a);
        c = mix(c, fx.contour.rgb, a * fade * fx.contour.a);
    }
    return c;
}

// The terrain's final colour: display mode, overlays, encoding. `col` is the lit linear colour
// (after aerial perspective and fog), `albedo` the surface colour, `pixel_level` the fractional
// page level of the pixel's size (the normal's level is its floor).
fn v2_finish(pos: vec3<f32>, n: vec3<f32>, pixel_level: f32, albedo: vec3<f32>, ao: f32, lit: f32, col: vec3<f32>, level: u32, cell: vec2<f32>) -> vec4<f32> {
    // Derivatives first, in uniform control flow.
    let dh = fwidth(pos.z);
    let dxy = fwidth(pos.xy);
    let dcell = fwidth(cell);
    let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
    let relief = 0.55 + 0.45 * ndl;
    var c = v2_tone(col);
    switch fx.mode.x {
        case 1u: {
            c = albedo;
        }
        case 2u: {
            let span = max(fx.heights.y - fx.heights.x, 1e-3);
            c = v2_ramp((pos.z - fx.heights.x) / span) * relief;
        }
        case 3u: {
            let deg = degrees(acos(clamp(n.z, -1.0, 1.0)));
            c = v2_slope_ramp(deg / max(fx.heights.z, 1.0)) * relief;
        }
        case 4u: {
            c = vec3<f32>(ao);
        }
        case 5u: {
            c = vec3<f32>(mix(0.08, 1.0, lit * ndl));
        }
        case 6u: {
            c = v2_linear(n * 0.5 + vec3<f32>(0.5));
        }
        case 7u: {
            let t = f32(level % 6u) / 6.0;
            let tint = vec3<f32>(0.5 + 0.5 * cos(6.283 * t), 0.5 + 0.5 * cos(6.283 * (t + 0.33)), 0.5 + 0.5 * cos(6.283 * (t + 0.67)));
            c = mix(v2_tone(col), tint * relief, 0.45);
            // Grid lines of the node's cells, faded where cells are smaller than 5 pixels.
            let fc = abs(fract(cell + vec2<f32>(0.5)) - vec2<f32>(0.5)) / max(dcell, vec2<f32>(1e-6));
            let dense = smoothstep(3.0, 6.0, 1.0 / max(max(dcell.x, dcell.y), 1e-6));
            let w = (1.0 - smoothstep(0.4, 1.2, min(fc.x, fc.y))) * dense;
            c = mix(c, vec3<f32>(0.9), w * 0.6);
            // Node borders always.
            let fb = min(min(cell.x, 64.0 - cell.x) / max(dcell.x, 1e-6), min(cell.y, 64.0 - cell.y) / max(dcell.y, 1e-6));
            c = mix(c, vec3<f32>(0.02), (1.0 - smoothstep(0.5, 1.5, fb)) * 0.85);
        }
        case 8u: {
            c = v2_topographic(pos, n, pixel_level, ao);
        }
        default: {}
    }
    c = v2_overlays(c, pos, dh, dxy, pixel_level);
    return vec4<f32>(v2_encode(c), 1.0);
}

// ---- Flat 2D: a top-down map, north up, with an optional tiling preview ----

struct FlatOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_flat(@builtin(vertex_index) i: u32) -> FlatOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: FlatOut;
    out.clip = vec4<f32>(p * 2.0 - vec2<f32>(1.0), 0.0, 1.0);
    return out;
}

@fragment
fn fs_flat(in: FlatOut) -> @location(0) vec4<f32> {
    let mpp = fx.flat_view.z;
    let half = 0.5 * fx.flat_size.xy;
    var xy = fx.flat_view.xy + vec2<f32>(in.clip.x - half.x, half.y - in.clip.y) * mpp;
    let ext = fx.flat_size.zw;
    var inside = all(xy >= vec2<f32>(0.0)) && all(xy < ext);
    var border = false;
    if (v2_flag(FLAG_TILING)) {
        let k = floor(xy / ext);
        let w = xy - k * ext;
        let dist = min(min(w.x, ext.x - w.x), min(w.y, ext.y - w.y));
        border = v2_flag(FLAG_TILE_BORDERS) && dist < mpp;
        xy = w;
        inside = true;
    }
    // Page level of the map's pixel size, normal from that level.
    let pixel_level = log2(max(mpp, 1e-12)) + g.levels.w;
    let nl = u32(clamp(floor(pixel_level), g.levels.x, g.levels.y));
    let d = level_px(nl);
    let h = height_from(nl, xy);
    let hx0 = height_from(nl, xy - vec2<f32>(d, 0.0));
    let hx1 = height_from(nl, xy + vec2<f32>(d, 0.0));
    let hy0 = height_from(nl, xy - vec2<f32>(0.0, d));
    let hy1 = height_from(nl, xy + vec2<f32>(0.0, d));
    let n = normalize(vec3<f32>(-(hx1 - hx0) / (2.0 * d), -(hy1 - hy0) / (2.0 * d), 1.0));
    let dh = fwidth(h);
    let dxy = fwidth(xy);
    var ao = 1.0;
    if (g.flags.x != 0u) {
        ao = light_map(ao_map, g.ao_rect, xy);
    }
    var lit = 1.0;
    if (g.flags.y != 0u) {
        lit = light_map(lit_map, g.lit_rect, xy);
    }
    let albedo = albedo_at(nl, xy);
    let ndl = max(dot(n, g.sun_dir.xyz), 0.0);
    let up = 0.5 + 0.5 * n.z;
    let ambient = (g.sky_irr.xyz * up * g.output.z + g.ground_irr.xyz * (1.0 - up)) * ao;
    let col = albedo / PI * (g.sun_irr.xyz * ndl * lit + ambient);
    var c = v2_tone(col);
    // The map look of Flat 2D (DisplaySettings::map_look).
    if (fx.mode.x == MODE_TOPOGRAPHIC) {
        c = v2_topographic(vec3<f32>(xy, h), n, pixel_level, ao);
    }
    c = v2_overlays(c, vec3<f32>(xy, h), dh, dxy, pixel_level);
    if (border) {
        c = mix(c, vec3<f32>(0.9, 0.2, 0.6), 0.7);
    }
    c = select(fx.clear.rgb, c, inside);
    return vec4<f32>(v2_encode(c), 1.0);
}
