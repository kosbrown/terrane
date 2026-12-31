// Globe view (docs/dev/globe/design.md): the terrain wrapped onto the outside of a sphere.
// Composed after terrain.wgsl and the V2 shaders into one module (src/modes.rs).
//
// The terrain rectangle is an equirectangular planet map: local x in [0, W] runs over longitude
// -180 ... +180, local y in [0, H] over latitude -90 ... +90, the radius is R = W / 2 pi, and a
// height h sits at (R + h k) u(lon, lat) with the relief k (src/globe.rs is the CPU twin). The
// globe frame has its origin at the globe centre. Everything here runs only when globe_on():
// the flat view keeps its own code paths (terrain.wgsl), so its pixels do not change.
//
// Seam and poles: in the Globe view the mesh reaches the pixel edges (x = 0 and x = W are the
// date line, y = 0 and y = H the poles). Heights within half a level pixel of the date line
// blend the last and the first column, the same at x = 0 and x = W; heights within half a level
// pixel of a pole blend towards the pole height (the mean of the pole row), and every vertex of
// a pole row sits on the one pole point. So the surface has no crack and no hole.

// The east slope is divided by cos(latitude), clamped to this value (about 0.6 degrees from the
// pole): a guard against a division by zero only.
const GLOBE_COS_LAT_MIN: f32 = 0.01;
// Ambient light kept on the night side: the dark side still shows its shape.
const GLOBE_NIGHT_AMBIENT: f32 = 0.06;
// Sun elevations (sine) over which the ambient light fades from day to night.
const GLOBE_TWILIGHT: vec2<f32> = vec2<f32>(-0.1, 0.2);

// The shading frame of the current fragment: set by globe_begin_shading (Globe view only).
var<private> globe_shading: bool = false;
var<private> globe_sun: vec3<f32>;
var<private> globe_frame_m: mat3x3<f32>;

fn globe_on() -> bool {
    return g.globe.w > 0.5;
}

// The sun the shading reads: in the world frame (flat view), in the local frame of the shaded
// point (Globe view, after globe_begin_shading).
fn shade_sun() -> vec3<f32> {
    if (globe_shading) {
        return globe_sun;
    }
    return g.sun_dir.xyz;
}

fn globe_lon_lat(xy: vec2<f32>) -> vec2<f32> {
    let t = fract(xy.x / g.globe_map.x);
    let s = clamp(xy.y / g.globe_map.y, 0.0, 1.0);
    return vec2<f32>(2.0 * PI * t - PI, PI * s - 0.5 * PI);
}

fn globe_unit_of(ll: vec2<f32>) -> vec3<f32> {
    let c = cos(ll.y);
    return vec3<f32>(c * cos(ll.x), c * sin(ll.x), sin(ll.y));
}

// The unit vector of map point xy; exactly the pole on the first and the last row.
fn globe_unit(xy: vec2<f32>) -> vec3<f32> {
    if (xy.y <= 0.0) {
        return vec3<f32>(0.0, 0.0, -1.0);
    }
    if (xy.y >= g.globe_map.y) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return globe_unit_of(globe_lon_lat(xy));
}

// The globe position of height h at map point xy. The pole rows are the pole points, at the
// pole heights, so every vertex of a pole row is the same point.
fn globe_point(xy: vec2<f32>, h: f32) -> vec3<f32> {
    var hh = h;
    if (xy.y <= 0.0) {
        hh = g.globe_map.z;
    }
    if (xy.y >= g.globe_map.y) {
        hh = g.globe_map.w;
    }
    return globe_unit(xy) * (g.globe.x + hh * g.globe.y);
}

// The position of a drawn point: on the globe in the Globe view, else the map position.
fn scene_point(xy: vec2<f32>, z: f32) -> vec3<f32> {
    if (globe_on()) {
        return globe_point(xy, z);
    }
    return vec3<f32>(xy, z);
}

// Grid vertex k of level l on the pixel edges: the mesh reaches the date line and the poles.
// A vertex at or past the last edge takes W (H) exactly, so the date line is x = W bit for bit.
fn globe_mesh_pos(k: vec2<u32>, l: u32) -> vec2<f32> {
    let fine = k << vec2<u32>(l);
    let size = vec2<u32>(u32(g.terrain.y), u32(g.terrain.z));
    let p = vec2<f32>(fine) * g.terrain.x;
    return select(p, g.globe_map.xy, fine >= size);
}

fn globe_lod_value(xy: vec2<f32>) -> f32 {
    return log2(max(pixel_size(globe_point(xy, g.lod.w)), 1e-12)) + g.lod.z;
}

// The height of a map row across the date line: within half a level pixel of the line, a
// blend of the last and the first column (the same value at x = 0 and at x = W). An x past
// the date line (the normal reads one level pixel to each side) wraps round to the other side.
fn globe_row_height(l: u32, x_in: f32, y: f32) -> f32 {
    let half = 0.5 * level_px(l);
    let w = g.globe_map.x;
    var x = x_in;
    if (x < 0.0 || x > w) {
        x = x - w * floor(x / w);
    }
    if (x >= half && x <= w - half) {
        return height_from(l, vec2<f32>(x, y));
    }
    var d = x - (w - half);
    if (x < half) {
        d = x + half;
    }
    let f = clamp(d / (2.0 * half), 0.0, 1.0);
    return mix(height_from(l, vec2<f32>(w - half, y)), height_from(l, vec2<f32>(half, y)), f);
}

// The colour of the Globe view at map point xy: across the date line, within half a level
// pixel of it, a blend of the last and the first column, as globe_row_height does for the
// height. The colour pages clamp at the map edge, so without the blend the colour steps there.
fn globe_albedo_at(l: u32, xy: vec2<f32>) -> vec3<f32> {
    let half = 0.5 * level_px(l);
    let w = g.globe_map.x;
    if (xy.x >= half && xy.x <= w - half) {
        return albedo_at(l, xy);
    }
    var d = xy.x - (w - half);
    if (xy.x < half) {
        d = xy.x + half;
    }
    let f = clamp(d / (2.0 * half), 0.0, 1.0);
    return mix(albedo_at(l, vec2<f32>(w - half, xy.y)), albedo_at(l, vec2<f32>(half, xy.y)), f);
}

// The colour the surface shades with: wrapped on the globe, plain in the flat view.
fn surface_albedo(l: u32, xy: vec2<f32>) -> vec3<f32> {
    if (globe_on()) {
        return globe_albedo_at(l, xy);
    }
    return albedo_at(l, xy);
}

// height_from of the Globe view: wrapped at the date line, blended to the pole heights.
fn globe_height_from(l: u32, xy: vec2<f32>) -> f32 {
    let b = 0.5 * level_px(l);
    let h = g.globe_map.y;
    if (xy.y < b) {
        return mix(g.globe_map.z, globe_row_height(l, xy.x, b), max(xy.y, 0.0) / b);
    }
    if (xy.y > h - b) {
        return mix(g.globe_map.w, globe_row_height(l, xy.x, h - b), max(h - xy.y, 0.0) / b);
    }
    return globe_row_height(l, xy.x, xy.y);
}

// The height the surface functions read: wrapped on the globe, plain in the flat view.
fn surface_height(l: u32, xy: vec2<f32>) -> f32 {
    if (globe_on()) {
        return globe_height_from(l, xy);
    }
    return height_from(l, xy);
}

// Starts the shading of a globe fragment at map point xy: the local frame (east, north, up),
// the sun in that frame (read by shade_sun), and the normal in that frame from the map slope
// (dh/dx, dh/dy) of the shown heights. One map metre east is cos(latitude) metres on the sphere.
fn globe_begin_shading(xy: vec2<f32>, slope: vec2<f32>) -> vec3<f32> {
    let ll = globe_lon_lat(xy);
    let east = vec3<f32>(-sin(ll.x), cos(ll.x), 0.0);
    let north = vec3<f32>(-sin(ll.y) * cos(ll.x), -sin(ll.y) * sin(ll.x), cos(ll.y));
    let up = globe_unit_of(ll);
    globe_frame_m = mat3x3<f32>(east, north, up);
    globe_sun = globe_to_local(g.sun_dir.xyz);
    globe_shading = true;
    let k = g.globe.y;
    return normalize(vec3<f32>(-k * slope.x / max(cos(ll.y), GLOBE_COS_LAT_MIN), -k * slope.y, 1.0));
}

// A world (globe frame) direction in the local frame of the shaded point.
fn globe_to_local(v: vec3<f32>) -> vec3<f32> {
    return transpose(globe_frame_m) * v;
}

// Altitude of a globe position above the sea shell.
fn globe_altitude(p: vec3<f32>) -> f32 {
    return max(length(p) - (g.globe.x + g.globe.z * g.globe.y), 0.0);
}

// The share of the ambient light at the shaded point: full by day, GLOBE_NIGHT_AMBIENT at night.
fn globe_night_light() -> f32 {
    return mix(GLOBE_NIGHT_AMBIENT, 1.0, smoothstep(GLOBE_TWILIGHT.x, GLOBE_TWILIGHT.y, globe_sun.z));
}

// ---- Outline anti-aliasing: the edge of the globe against the background ----
//
// A pixel at the outline is partly globe, partly background. Without multisampling (the
// software adapter) each pixel was all one or all the other, so the outline was a staircase.
// The coverage of a fragment is how far its view ray, past the fragment, dips under the outer
// surface (the ground, or the sea where the sea is drawn), measured radially in pixels: a ray
// that grazes the surface at the outline dips by 0, a ray d pixels inside a smooth outline dips
// by about d over a smooth surface. Over a slope the dip is steeper than the screen distance:
// the radial dip times the up component of the surface normal (cos of the slope) is the
// distance from the ray to the surface across the view. Sampling the ray (and not taking the sphere of the fragment's own radius) keeps
// the coverage right on mountains at the outline: a ray that runs on into a higher slope behind
// the fragment dips deep. The terrain and the sea shell multiply their alpha by the coverage;
// the background is behind every fragment the coverage makes see-through.

// Width of the coverage ramp inside the outline (render pixels).
const GLOBE_EDGE_PX: f32 = 1.5;
// Samples along the view ray past the fragment, up to where it leaves the highest ground; they
// are spaced in a geometric series (each a factor sqrt 2 further), as a ray d pixels inside
// the outline of a slope dips deepest after a length that grows with the square root of d and
// of the slope's curvature radius: from a hill at the outline to the whole globe.
const GLOBE_EDGE_STEPS: i32 = 16;

// The map point of the unit vector u (the inverse of globe_unit).
fn globe_xy_of(u: vec3<f32>) -> vec2<f32> {
    let lon = atan2(u.y, u.x);
    let lat = asin(clamp(u.z, -1.0, 1.0));
    return vec2<f32>((lon + PI) / (2.0 * PI) * g.globe_map.x, (lat / PI + 0.5) * g.globe_map.y);
}

// Whether the sea shell is drawn (globe.w is 2 then, 1 without the sea).
fn globe_sea_drawn() -> bool {
    return g.globe.w > 1.5;
}

// The radius of the outer surface (ground, or sea where it is drawn and higher) under the
// direction of p, from the heights of level l.
fn globe_outer_r(l: u32, p: vec3<f32>) -> f32 {
    var h = globe_height_from(l, globe_xy_of(normalize(p)));
    if (globe_sea_drawn()) {
        h = max(h, g.globe.z);
    }
    return g.globe.x + h * g.globe.y;
}

// The coverage (0 to 1) of the fragment at `world` (heights of level l, `up` the up component
// of its surface normal in the local frame): 1 more than GLOBE_EDGE_PX pixels inside the
// outline, falling to 0 at the outline.
fn globe_edge_coverage(world: vec3<f32>, l: u32, up: f32) -> f32 {
    var view = g.forward.xyz;
    if (g.eye.w > 0.5) {
        view = normalize(world - g.eye.xyz);
    }
    let ramp = pixel_size(world) * GLOBE_EDGE_PX;
    let along = dot(world, view);
    let miss2 = max(dot(world, world) - along * along, 0.0);
    var low = g.screen.z;
    var high = g.screen.w;
    if (globe_sea_drawn()) {
        low = max(low, g.globe.z);
        high = max(high, g.globe.z);
    }
    // The ray passes more than the ramp below the lowest surface: well inside the outline.
    let deep = g.globe.x + low * g.globe.y - ramp;
    if (deep > 0.0 && miss2 < deep * deep) {
        return 1.0;
    }
    let high_r = g.globe.x + high * g.globe.y;
    let t_exit = max(-along + sqrt(max(high_r * high_r - miss2, 0.0)), 0.0);
    // The drawn mesh (a coarser level near the outline) and the heights of level l differ a
    // little: the dips are measured from the difference at the fragment itself.
    let base = globe_outer_r(l, world) - length(world);
    // The closest point to the centre first (the deepest dip over a smooth surface).
    let qc = world + view * max(-along, 0.0);
    var dip = globe_outer_r(l, qc) - length(qc) - base;
    for (var i = 1; i <= GLOBE_EDGE_STEPS; i = i + 1) {
        let q = world + view * (t_exit * exp2(0.5 * f32(i - GLOBE_EDGE_STEPS)));
        dip = max(dip, globe_outer_r(l, q) - length(q) - base);
    }
    return clamp(dip * clamp(up, 0.05, 1.0) / max(ramp, 1e-12), 0.0, 1.0);
}

// ---- The sea shell: the sea at R + sea k, one pass over the terrain nodes below the sea ----

struct GlobeSeaOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) xy: vec2<f32>,
};

@vertex
fn vs_globe_sea(@location(0) v: vec4<u32>, @location(1) node: vec4<u32>) -> GlobeSeaOut {
    let s = cdlod_surface(v, node);
    var out: GlobeSeaOut;
    out.xy = s.xy;
    out.clip = g.view_proj * vec4<f32>(globe_unit(s.xy) * (g.globe.x + g.globe.z * g.globe.y), 1.0);
    return out;
}

// The view path through the sea for the shell point `world` with the water depth `depth`:
// metres of water along the view ray down to the sea floor, taken as the sphere at the floor
// radius under the point (depth / cos(view angle) where the view is steep, longer and exact
// where it grazes). GLOBE_SEA_NO_FLOOR where the ray passes above the lowest ground of the
// map: near the outline of the globe it can then leave the shell with no ground behind, and the
// sea is drawn opaque there (the ray runs through the sea from one side of the shell to the
// other), also where it is too shallow to draw elsewhere. A view path clamped to 5 depths and
// a discarded shallow fragment let the background show through along the outline of the
// ground (look 2).
const GLOBE_SEA_NO_FLOOR: f32 = 1.0e30;

fn globe_sea_view_path(world: vec3<f32>, view: vec3<f32>, depth: f32) -> f32 {
    let d = max(depth, 0.0);
    let rs = length(world);
    let along = dot(world, view);
    let miss2 = rs * rs - along * along;
    let lowest_r = g.globe.x + min(g.screen.z, g.globe.z - d) * g.globe.y;
    if (miss2 >= lowest_r * lowest_r) {
        return GLOBE_SEA_NO_FLOOR;
    }
    let floor_r = g.globe.x + (g.globe.z - d) * g.globe.y;
    let disc = max(floor_r * floor_r - miss2, 0.0);
    // (rs^2 - floor_r^2) / (-along + sqrt(disc)) in globe units, divided by the relief: the
    // numerator is (rs - floor_r)(rs + floor_r) with rs - floor_r = d * relief.
    return d * (rs + floor_r) / max(-along + sqrt(disc), 1.0e-6 * rs);
}

// The sea: Beer-Lambert through the water column down to the ground, a Schlick Fresnel
// reflection of the sky light and a sun glint, all in the local frame; premultiplied alpha
// over the sea floor, as the flat water pass.
@fragment
fn fs_globe_sea(in: GlobeSeaOut) -> @location(0) vec4<f32> {
    let sea = g.globe.z;
    let world = globe_point(in.xy, sea);
    let pixel_level = log2(max(pixel_size(world), 1e-12)) + g.levels.w;
    let nl = u32(clamp(floor(pixel_level), g.levels.x, g.levels.y));
    let depth = sea - globe_height_from(nl, in.xy);
    var view = g.forward.xyz;
    if (g.eye.w > 0.5) {
        view = normalize(world - g.eye.xyz);
    }
    // Only the near side of the shell: its far side, seen from inside where no ground hides
    // it (between the ground and the shell outline), would lay a second sea over the first.
    if (dot(world, view) >= 0.0) {
        discard;
    }
    let view_path = globe_sea_view_path(world, view, depth);
    let open = view_path >= GLOBE_SEA_NO_FLOOR;
    if (depth <= max(fx.water_absorb.w, 0.0) && !open) {
        discard;
    }
    _ = globe_begin_shading(in.xy, vec2<f32>(0.0));
    let v = globe_to_local(view);
    let sun = shade_sun();
    let cos_v = clamp(-v.z, 0.02, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
    let path = depth + view_path;
    // The shell is the sea: salt water.
    let look = water_look(0.0);
    var trans = exp(-look.absorb * path);
    if (open) {
        trans = vec3<f32>(0.0);
    }
    let night = globe_night_light();
    let sky_light = g.sky_irr.xyz * g.output.z * night;
    let e = g.sun_irr.xyz * max(sun.z, 0.0) + sky_light;
    let body = look.scatter * e / PI * (vec3<f32>(1.0) - trans);
    let r = reflect(v, vec3<f32>(0.0, 0.0, 1.0));
    let glint = pow(max(dot(r, sun), 0.0), 400.0) * fx.water_ripple.z;
    let refl = sky_light / PI + g.sun_irr.xyz * glint;
    let col = body * (1.0 - fresnel) + refl * fresnel;
    let alpha = clamp(1.0 - (1.0 - fresnel) * (trans.x + trans.y + trans.z) / 3.0, 0.0, 1.0);
    // Premultiplied: the outline coverage scales colour and alpha.
    return vec4<f32>(v2_encode(v2_tone(col)), alpha) * globe_edge_coverage(world, nl, 1.0);
}
