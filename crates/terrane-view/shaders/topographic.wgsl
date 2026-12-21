// Topographic display mode: a classic topographic map draped on the terrain. Owner: V2.
//
// Composed after terrain.wgsl and overlay.wgsl (src/modes.rs); the method and the colours are
// described in src/topographic.rs. Colours are display-linear (no tone curve: a map keeps its
// colours whatever the exposure).

struct Topographic {
    // Land tint over the paper, lowest land first (TOPO_LAND_STOPS entries spaced evenly)
    land: array<vec4<f32>, 16>,
    sea_shallow: vec4<f32>,
    sea_deep: vec4<f32>,
    // rgb plain contour colour, a = opacity
    contour: vec4<f32>,
    // rgb major (index) contour colour, a = opacity
    index: vec4<f32>,
    // rgb depth line colour (contours under the sea), a = opacity
    depth: vec4<f32>,
    coast: vec4<f32>,
    water: vec4<f32>,
    // x = sea level, y = lowest land height, z = land height span, w = depth span (metres)
    levels: vec4<f32>,
};

const TOPO_LAND_STOPS: u32 = 16u;
// Weight of the hillshade (the Map Sheet's is 1): soft, so the tints stay clear.
const TOPO_RELIEF: f32 = 0.6;
// Largest brightening of a lit slope by the hillshade: pale tints would wash out to white.
const TOPO_HIGHLIGHT: f32 = 0.12;
// Weight of the sky visibility (AO) on land: a hint of the valleys.
const TOPO_AO: f32 = 0.3;
// Cosine (= sine) of the hillshade lights' 45-degree elevation (Map Sheet).
const TOPO_LIGHT_ELEVATION_COS: f32 = 0.70710678;
// Cosine and sine of the 60 degrees between the hillshade lights (Map Sheet).
const TOPO_LIGHT_SPREAD_COS: f32 = 0.5;
const TOPO_LIGHT_SPREAD_SIN: f32 = 0.8660254;
// Half widths of the lines in pixels: plain contours, major contours, the coastline.
const TOPO_CONTOUR_WIDTH: f32 = 0.25;
const TOPO_INDEX_WIDTH: f32 = 0.45;
const TOPO_COAST_WIDTH: f32 = 0.5;
// Line spacing in pixels over which lines fade out as they crowd (plain, major): major lines
// stay longer, they carry the shape of steep ground.
const TOPO_CONTOUR_CROWD_PX: vec2<f32> = vec2<f32>(3.0, 6.0);
const TOPO_INDEX_CROWD_PX: vec2<f32> = vec2<f32>(2.5, 5.0);
// Height change per pixel, as a share of the interval, below which lines fade out: on flat
// ground at a contour height the line would fill the whole flat (as the Contour overlay).
const TOPO_FLAT_SLOPE: vec2<f32> = vec2<f32>(0.001, 0.004);
// Contours and tints follow the height this many page levels coarser than the normal's (8 x
// the pixel size): generalised lines as on a printed map, without the speckles of fine relief.
const TOPO_GENERALISE_LEVELS: u32 = 3u;

// The Topographic colour of the terrain at `pos` with normal `n` (from page level `nl`) and
// sky visibility `ao`. Called in uniform control flow (it takes a derivative).
fn v2_topographic(pos: vec3<f32>, n: vec3<f32>, nl: u32, ao: f32) -> vec3<f32> {
    let h = topo_generalised_height(pos.xy, nl);
    let dh = fwidth(h);
    let lv = fx.topo.levels;
    var c: vec3<f32>;
    var land = h >= lv.x;
    if (land) {
        c = topo_land_tint((h - lv.y) / lv.z);
    } else {
        let depth = clamp((lv.x - h) / lv.w, 0.0, 1.0);
        c = mix(fx.topo.sea_shallow.rgb, fx.topo.sea_deep.rgb, depth);
    }
    if (v2_flag(FLAG_WATER_TINT) && water_depth(pos.xy) > fx.water_absorb.w) {
        c = fx.topo.water.rgb;
        land = false;
    }
    if (land) {
        let shade = 1.0 + TOPO_RELIEF * min(topo_hillshade(n) - 1.0, TOPO_HIGHLIGHT);
        c = c * max(shade, 0.0) * mix(1.0, ao, TOPO_AO);
    }
    return topo_contours(c, h, dh);
}

// The height the map's lines and tints follow at `xy`: the page level TOPO_GENERALISE_LEVELS
// above `nl`, as the mean of four bilinear samples half a texel apart (a tent filter: smooth
// enough that the lines' screen derivative does not jump at texel edges).
fn topo_generalised_height(xy: vec2<f32>, nl: u32) -> f32 {
    let l = min(nl + TOPO_GENERALISE_LEVELS, u32(g.levels.y));
    let o = 0.5 * level_px(l);
    return 0.25 * (height_from(l, xy + vec2<f32>(-o, -o)) + height_from(l, xy + vec2<f32>(o, -o))
        + height_from(l, xy + vec2<f32>(-o, o)) + height_from(l, xy + vec2<f32>(o, o)));
}

// Land tint at t (0 = lowest land, 1 = top): linear between the table's entries.
fn topo_land_tint(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0) * f32(TOPO_LAND_STOPS - 1u);
    let i = min(u32(floor(x)), TOPO_LAND_STOPS - 2u);
    return mix(fx.topo.land[i].rgb, fx.topo.land[i + 1u].rgb, x - f32(i));
}

// The Map Sheet's soft hillshade: three lights 60 degrees apart around the sun's azimuth at
// 45 degrees elevation, weights 1/4, 1/2, 1/4, scaled so flat ground is 1.
fn topo_hillshade(n: vec3<f32>) -> f32 {
    let a = normalize(g.sun_dir.xy + vec2<f32>(1e-9, 0.0));
    let c = TOPO_LIGHT_SPREAD_COS;
    let s = TOPO_LIGHT_SPREAD_SIN;
    let left = vec2<f32>(a.x * c - a.y * s, a.x * s + a.y * c);
    let right = vec2<f32>(a.x * c + a.y * s, a.y * c - a.x * s);
    let e = TOPO_LIGHT_ELEVATION_COS;
    let lambert = 0.25 * max(dot(n, vec3<f32>(left * e, e)), 0.0)
        + 0.5 * max(dot(n, vec3<f32>(a * e, e)), 0.0)
        + 0.25 * max(dot(n, vec3<f32>(right * e, e)), 0.0);
    return lambert / e;
}

// Opacity of a contour line every `step` metres of half width `width` px at height `h` (`dh`:
// screen derivative of the height), faded where the lines crowd within `crowd_px`.
fn topo_line(h: f32, dh: f32, step: f32, width: f32, crowd_px: vec2<f32>) -> f32 {
    let spacing_px = step / max(dh, 1e-6);
    return v2_line_alpha(v2_contour_px(h, dh, step), width) * smoothstep(crowd_px.x, crowd_px.y, spacing_px);
}

// Plain contours every interval, major ones every fx.mode.z lines, depth lines under the sea,
// the coastline. No lines on flat ground at a contour height.
fn topo_contours(c_in: vec3<f32>, h: f32, dh: f32) -> vec3<f32> {
    var c = c_in;
    let interval = fx.heights.w;
    if (interval <= 0.0) {
        return c;
    }
    let lv = fx.topo.levels;
    let not_flat = smoothstep(TOPO_FLAT_SLOPE.x, TOPO_FLAT_SLOPE.y, dh / interval);
    let under = h < lv.x;
    let plain = select(fx.topo.contour, fx.topo.depth, under);
    let a = topo_line(h, dh, interval, TOPO_CONTOUR_WIDTH, TOPO_CONTOUR_CROWD_PX);
    c = mix(c, plain.rgb, a * not_flat * plain.a);
    let every = fx.mode.z;
    if (every > 0u) {
        let index = select(fx.topo.index, vec4<f32>(fx.topo.depth.rgb, 1.0), under);
        let am = topo_line(h, dh, f32(every) * interval, TOPO_INDEX_WIDTH, TOPO_INDEX_CROWD_PX);
        c = mix(c, index.rgb, am * not_flat * index.a);
    }
    let coast = v2_line_alpha(abs(h - lv.x) / max(dh, 1e-6), TOPO_COAST_WIDTH);
    return mix(c, fx.topo.coast.rgb, coast * not_flat);
}
