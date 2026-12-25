# GPU kernels of M5 (second set): what to run on your GPU

M5 adds six GPU kernels: the tile phase of four simulation nodes (GP7) and two light kernels
(GP8):

| Node | What runs on the GPU | What stays on the processor |
|---|---|---|
| Hydraulic Erosion (`erosion.hydraulic_erosion`) | guided incision and thermal relaxation of every refine level (Jacobi loops) | the simulation at S (`prepare`), the flow routing, the droplets and the outputs |
| Cut Deepen (`erosion.cut_deepen`) | the same loops | the same |
| Snow Cover (`aeolian.snow_cover`) | the B-spline copy of the snow onto the tile, the layered relaxation, the height and the snow mask | the simulation at S, the avalanche and melt maps |
| Wind Sand (`aeolian.wind_sand`) | the B-spline copy of the sand, the 16 avalanche steps, the slip faces and the ripples | the dune simulation at S, the shadow map |
| Sun Shadow (`datamaps.sun_shadow`) | the march of every sample toward the sun (lit fraction) | the coarse sweep of the context height, the direct light |
| Light Bake (`render.light_bake`) | sky visibility and bent normal, the sun march, the bounce gather | the coarse sweep, the normals, the light sums |

Each kernel is tested against the processor result on every self-test. A kernel that is slower
than the processor on your card stays on the processor after the benchmark ("Auto after
benchmark" setting). Thus nothing becomes slower when you run the benchmark.

## The command to run

Follow `docs/perf/gpu/README.md` (steps 1 to 3). The full benchmark times the new kernels with
all other kernels:

```sh
terrane gpu info
terrane gpu selftest
terrane gpu bench --out ~/terrane-gpu
```

Send back `~/terrane-gpu/terrane-gpu-report.json`. The new kernels have these rows in the
report (key `<node>@<kernel version>`): `erosion.hydraulic_erosion@1`, `erosion.cut_deepen@1`,
`aeolian.snow_cover@1`, `aeolian.wind_sand@1`, `datamaps.sun_shadow@1` and
`render.light_bake@1`.

A faster check (1024 px only, about 2 minutes):

```sh
terrane gpu bench --quick --out ~/terrane-gpu-quick
```

## What we expect

The Jacobi loops (one dispatch per step, simple 8-neighbour stencils) suit a GPU well. The
droplet step of Hydraulic Erosion stays on the processor and the data goes back to the
processor before it, so the gain of the two erosion kernels is limited by that step and by
the transfers. On a discrete GPU we expect a gain for Snow Cover and Wind Sand and a small gain
or none for the erosion kernels. The sun march of Sun Shadow reads up to 252 samples for each
pixel where the processor sweep does a few operations, so its gain is not certain (on lavapipe
it is 0.13x). Light Bake uses the horizon scan of Occlusion, which was 5.31x and 2.32x faster
on your two cards in M4. The benchmark decides per card.

The figures measured here are from lavapipe, a software driver on the same 4 processor cores.
They show only that the kernels work, not the GPU speed: see the handoff notes
`docs/dev/handoff/GP7.md` and `docs/dev/handoff/GP8.md`.
