// Terrane GPU kernel of `basic.blur` (owner GP4a). Joined after the shared COMMON.
//
// The separable Gaussian of `terrane_core::ops::blur` in two passes, with the CPU's tap table
// (`gauss_taps`, uploaded by the host as f32 bits) and the CPU's order of operations:
//
//   acc = w[0] * x[0]
//   for i in 1..=radius { acc += w[i] * (x[-i] + x[+i]) }
//
// Pass `horizontal` runs over the output columns and the output rows grown by `radius`; pass
// `vertical` runs over the output region. Source pixels outside the source field repeat the
// nearest edge pixel (clamped indices), exactly like the CPU.

struct BlurUniforms {
    // Width and height of the source field (one channel).
    src_w: u32,
    src_h: u32,
    // Width of the output region (and of the middle buffer).
    w: u32,
    // Taps on each side (`gauss_taps(sigma).radius`).
    radius: u32,
    // Source column of output column 0: out.x - src.x.
    off_x: i32,
    // Source row of middle row 0: out.y - src.y - radius.
    off_y: i32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(1) var<uniform> u: BlurUniforms;
@group(0) @binding(2) var<storage, read> taps: array<f32>;
@group(0) @binding(3) var<storage, read> src: array<f32>;
@group(0) @binding(4) var<storage, read_write> mid: array<f32>;
@group(0) @binding(5) var<storage, read_write> out_height: array<f32>;

// Source value of row `row` at column `x`, the column clamped to the field.
fn blur_src(row: u32, x: i32) -> f32 {
    let cx = u32(clamp(x, 0, i32(u.src_w) - 1));
    return src[row * u.src_w + cx];
}

// Horizontal pass: middle row p.y (output row p.y - radius), output column p.x.
@compute @workgroup_size(8, 8, 1)
fn horizontal(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let row = u32(clamp(u.off_y + i32(p.y), 0, i32(u.src_h) - 1));
    let cx = u.off_x + i32(p.x);
    var acc: f32 = taps[0] * blur_src(row, cx);
    for (var i: u32 = 1u; i <= u.radius; i = i + 1u) {
        let d = i32(i);
        acc = acc + taps[i] * (blur_src(row, cx - d) + blur_src(row, cx + d));
    }
    mid[p.y * u.w + p.x] = acc;
}

// Vertical pass over the middle rows: output pixel p.
@compute @workgroup_size(8, 8, 1)
fn vertical(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let c = p.y + u.radius;
    var acc: f32 = taps[0] * mid[c * u.w + p.x];
    for (var i: u32 = 1u; i <= u.radius; i = i + 1u) {
        acc = acc + taps[i] * (mid[(c - i) * u.w + p.x] + mid[(c + i) * u.w + p.x]);
    }
    out_height[p.y * u.w + p.x] = acc;
}
