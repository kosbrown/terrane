# HL6 licence check: the reference code of stochastic flow accumulation

Date: 2026-12-22. Package: HL6 (M3). Done before any code was written (plan section 11, "Licence
condition of L6 and L7").

## What was checked

| Reference | What the plan said | Result of the check |
|---|---|---|
| `erosiv/geotransport` (GitHub) | "MIT (confirm upstream)" | **MIT, confirmed.** Only the `LICENSE` file at the top of the default branch was fetched (`raw.githubusercontent.com/erosiv/geotransport/main/LICENSE`): "MIT License, Copyright (c) 2026 erosiv Studio GmbH". No source file of the repository was opened. |
| McDonald and Cordonnier, "Stochastic Geomorphological Transport for Terrain Erosion Simulation" | "venue to check" | **ACM Transactions on Graphics 45(4), article 78 (SIGGRAPH 2026), DOI 10.1145/3811336.** Found by a web search (the ACM DOI record, the erosiv.studio publication page and the SIGGRAPH 2026 programme). |
| The companion simulation library of the same authors (soillib) | not named by the plan | Reported by third-party notes as LGPL-3.0. Not opened, not used. |

## Decision

The licence of the reference kernel is MIT, so following it would be allowed with a notice in
`THIRD-PARTY.md`. The plan still prefers the paper, and HL6 needs only the idea, so **no code of
the reference was read**; `THIRD-PARTY.md` gets no new section (nothing was copied or followed).

The method of `ops::flow::stochastic` is our own design on the idea of the paper: particles
start on every cell, walk down the slope by random choices weighted like multiple-flow-direction
routing, and deposit their share of flux on every cell they pass; dividing by the number of
particles per cell is the analytic normalisation that turns the sum of the walks into the
steady-state discharge (its expected value is the MFD accumulation, a Neumann series). See the
module documentation of `crates/terrane-core/src/ops/flow/stochastic.rs`.
