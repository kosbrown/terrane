// Terrane shared WGSL: common bindings of every kernel (owner GP0).
// Binding layout of `GpuCtx::dispatch_rows` (all in group 0):
//   binding 0: TerraneStrip uniform, written by the runtime for each row strip;
//   binding 1: the kernel's own uniform block (the `uniforms` bytes), if it has one;
//   binding 2 + i: binds[i] (storage buffers, at most 8, array<f32> or array<u32>).
// Workgroups are 8 x 8; the runtime dispatches ceil(grid.x / 8) x ceil(rows / 8) per strip.

struct TerraneStrip {
    // Width and height of the whole dispatch grid in pixels.
    grid: vec2<u32>,
    // First row of this strip.
    row0: u32,
    // Rows in this strip.
    rows: u32,
};

@group(0) @binding(0) var<uniform> terrane_strip: TerraneStrip;

const TERRANE_WG: u32 = 8u;

// True for invocations inside this strip of the grid.
fn terrane_in_strip(gid: vec3<u32>) -> bool {
    return gid.x < terrane_strip.grid.x && gid.y < terrane_strip.rows;
}

// The grid pixel of an invocation.
fn terrane_pixel(gid: vec3<u32>) -> vec2<u32> {
    return vec2<u32>(gid.x, gid.y + terrane_strip.row0);
}

// Index of channel c of pixel p in an interleaved buffer of width w.
fn terrane_index(p: vec2<u32>, w: u32, channels: u32, c: u32) -> u32 {
    return (p.y * w + p.x) * channels + c;
}
