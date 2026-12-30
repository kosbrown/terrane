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
    // x = render pixels per screen pixel (the render scale: 0.5 in software mode)
    screen: vec4<f32>,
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
// Widths of the lines in screen pixels: plain contours, major contours, the coastline. Lines are
// drawn by their pixel coverage, so a line thinner than a render pixel (software mode renders
// at half scale) draws fainter instead of wider.
const TOPO_CONTOUR_WIDTH: f32 = 1.4;
const TOPO_INDEX_WIDTH: f32 = 2.4;
const TOPO_COAST_WIDTH: f32 = 2.0;
// Line spacing in screen pixels over which lines fade out as they crowd (plain, major): major
// lines stay longer, they carry the shape of steep ground.
const TOPO_CONTOUR_CROWD_PX: vec2<f32> = vec2<f32>(3.0, 6.0);
const TOPO_INDEX_CROWD_PX: vec2<f32> = vec2<f32>(3.0, 6.0);
// Height change per pixel, as a share of the interval, below which lines fade out: on flat
// ground at a contour height the line would fill the whole flat (as the Contour overlay).
const TOPO_FLAT_SLOPE: vec2<f32> = vec2<f32>(0.001, 0.004);
// Contours and tints follow the height this many page levels coarser than the pixel (8 x the
// pixel size): generalised lines as on a printed map, without the speckles of fine relief.
const TOPO_GENERALISE_LEVELS: f32 = 3.0;

// The Topographic colour of the terrain at `pos` with normal `n` and sky visibility `ao`;
// `pixel_level` is the fractional page level of the pixel's size. Called in uniform control
// flow (it takes a derivative).
fn v2_topographic(pos: vec3<f32>, n: vec3<f32>, pixel_level: f32, ao: f32) -> vec3<f32> {
    let h = topo_generalised_height(pos.xy, pixel_level);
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
    if (v2_flag(FLAG_WATER_TINT) && water_depth(pos) > fx.water_absorb.w) {
        c = fx.topo.water.rgb;
        // Water that says it is salt has the colours of the map's sea.
        if (water_has_kinds() && water_sample(pos.xy).fresh < 0.5) {
            let depth = clamp(water_depth(pos) / lv.w, 0.0, 1.0);
            c = mix(fx.topo.sea_shallow.rgb, fx.topo.sea_deep.rgb, depth);
        }
        land = false;
    }
    if (land) {
        let shade = 1.0 + TOPO_RELIEF * min(topo_hillshade(n) - 1.0, TOPO_HIGHLIGHT);
        c = c * max(shade, 0.0) * mix(1.0, ao, TOPO_AO);
    }
    return topo_contours(c, h, dh);
}

// The height the map's lines and tints follow at `xy`: TOPO_GENERALISE_LEVELS page levels above
// the pixel's, as the mean of four samples half a texel apart (a tent filter: smooth enough
// that the lines' screen derivative does not jump at texel edges). The level is fractional and
// blends two page levels (height_lod), so lines do not jump where the pixel size crosses a
// level in perspective or while zooming.
fn topo_generalised_height(xy: vec2<f32>, pixel_level: f32) -> f32 {
    let level = clamp(pixel_level + TOPO_GENERALISE_LEVELS, g.levels.x, g.levels.y);
    let o = 0.5 * g.terrain.x * exp2(level);
    return 0.25 * (height_lod(xy + vec2<f32>(-o, -o), level) + height_lod(xy + vec2<f32>(o, -o), level)
        + height_lod(xy + vec2<f32>(-o, o), level) + height_lod(xy + vec2<f32>(o, o), level));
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
    let a = normalize(shade_sun().xy + vec2<f32>(1e-9, 0.0));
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

// Opacity of a contour line every `step` metres, `width` screen pixels wide, at height `h`
// (`dh`: screen derivative of the height), faded where the lines crowd within `crowd_px`
// screen pixels.
fn topo_line(h: f32, dh: f32, step: f32, width: f32, crowd_px: vec2<f32>) -> f32 {
    let scale = fx.topo.screen.x;
    let spacing_px = step / max(dh, 1e-6);
    let crowd = smoothstep(crowd_px.x * scale, crowd_px.y * scale, spacing_px);
    return topo_coverage(v2_contour_px(h, dh, step), width * scale) * crowd;
}

// Share of a pixel covered by a line `width_px` wide whose centre is `d_px` away (a one-pixel
// box filter): 1 inside a wide line, at most `width_px` for a line thinner than a pixel.
fn topo_coverage(d_px: f32, width_px: f32) -> f32 {
    let half = 0.5 * width_px;
    return clamp(min(d_px + 0.5, half) - max(d_px - 0.5, -half), 0.0, 1.0);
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
    let coast = topo_coverage(abs(h - lv.x) / max(dh, 1e-6), TOPO_COAST_WIDTH * fx.topo.screen.x);
    return mix(c, fx.topo.coast.rgb, coast * not_flat);
}
