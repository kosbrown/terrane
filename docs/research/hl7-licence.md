# HL7 licence check: the reference shader of Branching Gullies

Date: 2026-12-22. Package: HL7 (M3). Done before any code was written (plan section 11, "Licence
condition of L6 and L7").

## What was checked

| Reference | What the plan said | Result of the check |
|---|---|---|
| Shadertoy `MtGcWh` ("Eroded Terrain Noise", Clay John) | "MIT is stated by a third-party list, but the label is empty; confirm the header" | **Not confirmed.** The page could not be opened from this machine (the host is outside the session's allowed network). A web search found only second-hand statements: a third-party port says that most of the code is under MIT ("Copyright 2020 Clay John"), but that the central erosion function is adapted from code shared under **CC BY-NC-SA 3.0** (non-commercial, share-alike). |
| Rune Skovbo Johansen's "Phacelle" erosion shader | MPL-2.0 | Not opened (plan: do not read it). The 2025/2026 articles were not needed either. |
| Tricard et al. 2019, "Procedural Phasor Noise", ACM TOG 38(4) (SIGGRAPH 2019) | the published paper | Used for the method (sum of Gabor-like kernels as complex phasors; the stripe profile is a function of the phasor's angle). |

## Decision

The licence of the reference shader is **not clear** (at best mixed MIT and CC BY-NC-SA 3.0, which
is not compatible with Terrane). So, as the plan prescribes for an unclear licence, HL7 is
implemented **from the paper and the plan's text description only**: no shader code was read,
copied or translated. The shader page and its ports were not opened.

The method of `rock.branching_gullies` is our own design on top of Tricard et al. 2019 and the plan's
one-line description ("per octave, gully stripes are stretched along the gradient accumulated so
far"); see the module documentation of `crates/packs/terrane-pack-rock/src/branching_gullies.rs`.

If someone later wants to compare against the shader, first confirm its header on
shadertoy.com; if the erosion function is under a non-commercial licence, do not open it.
