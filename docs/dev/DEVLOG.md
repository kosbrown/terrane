# Terrane devlog

This file is the development log of Terrane. It records what the team built, when, and why. The newest milestone is first. Inside each milestone, the newest entry is first. Each merged pull request adds an entry. All dates and times are UTC.

The file `devlog.md` in the repository root is a different file. A git hook writes it automatically on each commit. This file is the edited log. It links each entry to its commits, pull requests and documents.

## At a glance

| Milestone | Dates (UTC) | Status | PRs | Report |
|---|---|---|---|---|
| [M5: End phase, climate pack and GPU second set](#m5-end-phase-climate-pack-and-gpu-second-set) | 2026-12-24 10:45 to 2026-12-25 14:10 | Merged | [#22](https://github.com/kosbrown/terrane/pull/22) | [docs/dev/m5-report.md](m5-report.md) |
| [M4: Proof and delivery](#m4-proof-and-delivery) | 2026-12-23 09:52 to 2026-12-24 10:45 | Merged | [#9](https://github.com/kosbrown/terrane/pull/9), [#10](https://github.com/kosbrown/terrane/pull/10), [#11](https://github.com/kosbrown/terrane/pull/11), [#12](https://github.com/kosbrown/terrane/pull/12), [#13](https://github.com/kosbrown/terrane/pull/13), [#14](https://github.com/kosbrown/terrane/pull/14), [#15](https://github.com/kosbrown/terrane/pull/15), [#16](https://github.com/kosbrown/terrane/pull/16), [#17](https://github.com/kosbrown/terrane/pull/17), [#18](https://github.com/kosbrown/terrane/pull/18) | [docs/dev/m4-report.md](m4-report.md) |
| [M3: Build, render, polish](#m3-build-render-polish) | 2026-12-22 07:55 to 2026-12-23 09:52 | Merged | [#6](https://github.com/kosbrown/terrane/pull/6), [#7](https://github.com/kosbrown/terrane/pull/7), [#8](https://github.com/kosbrown/terrane/pull/8) | [docs/dev/m3-report.md](m3-report.md) |
| [M2.5: Refinements](#m2-and-m25-node-packs-and-refinements) | 2026-12-20 12:16 to 2026-12-22 05:46 | Merged | [#5](https://github.com/kosbrown/terrane/pull/5) | [docs/dev/m25-report.md](m25-report.md) |
| [M2: Node packs](#m2-and-m25-node-packs-and-refinements) | 2026-12-19 05:46 to 2026-12-20 04:28 | Merged | [#4](https://github.com/kosbrown/terrane/pull/4) | [docs/dev/m2-report.md](m2-report.md) |
| [M1: App shell](#m1-app-shell) | 2026-12-19 00:33 to 2026-12-19 05:30 | Merged | [#3](https://github.com/kosbrown/terrane/pull/3) | [docs/dev/m1-report.md](m1-report.md) |
| [M0: Foundation](#m0-foundation) | 2026-12-17 21:41 to 2026-12-19 05:24 | Merged | [#1](https://github.com/kosbrown/terrane/pull/1), [#2](https://github.com/kosbrown/terrane/pull/2) | [docs/dev/m0-report.md](m0-report.md) |

Pull requests #6 and #8 are plan updates. They mark one milestone as merged and the next milestone as active.

## Decisions

This section lists the decisions and requests of the product owner. It does not list the work of the agents. The owner set the product type first: a native Linux app in Rust and wgpu, with a plan before the build. The owner then approved names, started each milestone, and told the team when to stop and when to merge. The owner set the merge rule: changes go to main only through merged pull requests. Near the end of M4, the owner made the repository public, kept the proprietary licence, signed off the R1 visual review, and asked for a colour 3D view, a grey base mesh, no skirts, a tutorial, heightmap import and a generate button. Rows with a commit ref have the time of that commit. Other rows have the time of the owner's message in the work session; git cannot confirm these times.

| Date (UTC) | Decision | Effect |
|---|---|---|
| 2026-12-25 | **M5 names approved.** The owner approved the four proposed M5 name rows (Climate node labels, Climate template, Hydraulic Erosion droplet options, Live link to Blender) with the word "approved". | The names gate for M5 was closed; the strict names check passes, and M5 merges by PR #22. Refs: [docs/names.md](../names.md), [docs/dev/m5-report.md](m5-report.md) |
| 2026-12-24, before 17:25 | **No access to nickmcd.me.** The owner declined to allow the host nickmcd.me. | HL23 is built from the method as generally published and our own design. Refs: [docs/dev/handoff/HL23.md](handoff/HL23.md) |
| 2026-12-24, after 10:45 | **Start M5.** The owner asked for M5 (End phase: climate pack and GPU second set) after the M4 merge. | The eleven M5 packages started on claude/m5-build. The real-GPU benchmark of M4 met the gate for GP7. Refs: [docs/dev/m4/gpu-real/report.md](m4/gpu-real/report.md) |
| 2026-12-23 21:39 | **Devlog must be complete.** The owner asked that the devlog records all work. | This started the full devlog update. Refs: [devlog.md](../../devlog.md) |
| 2026-12-23 19:34 | **All M4 names and grey base mesh approved.** The owner approved all M4 names, including names that the running work still adds. The owner asked for a grey base mesh. | Uncoloured terrain is now neutral grey, not brown. Refs: [docs/dev/m4/names-approval.md](m4/names-approval.md), [docs/dev/m4/grey-base](m4/grey-base), [PR #11](https://github.com/kosbrown/terrane/pull/11) |
| 2026-12-23 19:34 | **Visual and golden changes approved.** The owner approved the visual changes and the name changes of the running M4 work. This covers the colour drape, the skirt removal, the grey base, the tutorial and the generate button. | Each changed golden image can be re-blessed, with before and after images in docs/dev/m4/. Refs: [docs/dev/m4/names-approval.md](m4/names-approval.md) |
| 2026-12-23 19:32 | **Quicker: progressive merges.** The owner asked for more speed. The owner then allowed progressive merges: each finished work package merges when the build compiles. | M4 reached main in parts. Refs: [PR #10](https://github.com/kosbrown/terrane/pull/10), [PR #11](https://github.com/kosbrown/terrane/pull/11), [PR #12](https://github.com/kosbrown/terrane/pull/12) |
| 2026-12-23 19:22 | **Generate button when no heightmap is imported.** The owner asked for a button that generates a heightmap when the user imports none. | A new user can start without an external file. Refs: [docs/dev/m4/names-approval.md](m4/names-approval.md) |
| 2026-12-23 18:23 | **Remove the skirts under the mesh.** The owner asked to remove the crossing shapes under the surface mesh. These shapes are the CDLOD skirts. | This removed the skirt walls from the viewport. Refs: `docs/dev/m4/skirts` |
| 2026-12-23 18:12 | **Guided tutorial and heightmap import.** The owner asked for a guided step-by-step tutorial in the app. The owner asked for heightmap import, with nodes to adjust the imported surface. | This added the guide and import work to M4. Refs: [docs/dev/m4/guide-and-import-design.md](m4/guide-and-import-design.md) |
| 2026-12-23 17:09 | **Colour 3D view with toggleable layers.** The owner asked for a full 3D view with colour for a template output. The owner asked for layers that can be turned on and off side by side. | This added viewport layers and the colour drape in the lit view. Refs: [PR #10](https://github.com/kosbrown/terrane/pull/10), [docs/dev/m4/viewport-layers-design.md](m4/viewport-layers-design.md) |
| 2026-12-23 16:43 | **Repository public, licence stays proprietary.** The owner made the repository public. The owner told the team to keep the licence. | The code is visible, but all rights stay reserved. Refs: [LICENSE](../../LICENSE) |
| 2026-12-23 16:16 | **Merge M4 work to main now.** The owner asked what a merge means. Then the owner told the team to merge all code into main through a pull request at once. | The first M4 part reached main before M4 was complete. Refs: [PR #9](https://github.com/kosbrown/terrane/pull/9) |
| 2026-12-23 14:02 | **R1 visual review signed off as is.** The owner signed off all nine review sheets as they are. There is no tuning round. The owner told the team to fix the two Build tab bugs in M4. | The R1 gate closed without changes. Refs: [docs/review/result.md](../review/result.md), [docs/dev/m4/build-tab-fix.png](m4/build-tab-fix.png) |
| 2026-12-23 12:19 | **Test on a real GPU.** The owner asked to test the app on the owner's own GPU. The owner ran the GPU tests locally and gave the results to the team. The owner then asked for a test of the app window. | The team fixed the findings from the real-GPU test in M4. Refs: [PR #9](https://github.com/kosbrown/terrane/pull/9) |
| 2026-12-23 09:47 | **Merge M3, start M4, new viewport golden.** The owner told the team to merge M3 and start M4. The owner chose the new viewport preset image, without box walls, as the reference. The team recorded a standing rule: do not start M5 unless the owner asks. | M3 reached main and M4 started. Refs: [PR #7](https://github.com/kosbrown/terrane/pull/7), [PR #8](https://github.com/kosbrown/terrane/pull/8) |
| 2026-12-23 07:47 | **M3 names approved.** The owner approved the proposed M3 names. | The names gate for M3 was closed. Refs: `8ced94e` |
| 2026-12-22 10:43 | **M3 time limit and more agents.** The owner told the team to use more agents and more tokens, and gave M3 12 hours. | The owner wanted more speed. M3 took longer than 12 hours. Refs: [docs/dev/m3-report.md](m3-report.md) |
| 2026-12-22 07:49 | **Continue with M3.** The owner told the team to start M3 after M2.5, the plan, the README and the devlog are updated. | This started M3. Refs: [PR #6](https://github.com/kosbrown/terrane/pull/6) |
| 2026-12-22 06:27 | **Merge rule: main changes only by pull request.** The owner told the team to merge only. Changes reach main only through merged pull requests, with no direct pushes. The owner said to leave two earlier direct commits on main as they are. | This became a standing rule for all later work. Refs: [PR #5](https://github.com/kosbrown/terrane/pull/5), [PR #6](https://github.com/kosbrown/terrane/pull/6) |
| 2026-12-21 20:06 | **M2.5 names approved.** The owner approved all M2.5 names. | The names gate for M2.5 was closed. Refs: [docs/dev/m25/names-for-approval.md](m25/names-for-approval.md) |
| 2026-12-21 07:25 | **Stop after the clean-code task.** The owner told the team to stop after the clean-code task to save tokens for the week. | Work paused until the owner gave the next order. Refs: [docs/dev/m25-report.md](m25-report.md) |
| 2026-12-20 23:03 | **Landform colours and a Topographic view.** The owner asked to fix the landform class colours. The owner named the topographic look as a favourite and chose a new viewport mode for it. | This added the Topographic display mode in M2.5. Refs: [PR #5](https://github.com/kosbrown/terrane/pull/5) |
| 2026-12-20 12:35 | **Clean, easy-to-read code.** The owner asked for clean code that is easy to read. The owner told the team to stop when M2.5 is done. | Clean-code rules went into the agent rules, and a clean-code pass ran after the M2.5 build. Refs: [docs/dev/agents.md](agents.md) |
| 2026-12-20 11:54 | **All 47 review ideas approved.** The owner approved all 47 review ideas: R2 to R14, L1 to L31, N1, A1 and A2. The owner denied none. The owner also asked to mark the built milestones in the plan. | These ideas became new packages in M2.5, M3, M4 and M5. Refs: [PLAN.md](../PLAN.md), [plan.json](../plan.json) |
| 2026-12-19 13:59 | **Terrain on a plane, not in a box.** The owner asked to render the terrain as a surface shaped by the heightmap, not as a 3D box. | This removed the box walls from the viewport. Refs: [PR #4](https://github.com/kosbrown/terrane/pull/4) |
| 2026-12-19 13:51 | **Pause after M2 for the review ideas.** The owner told the team to stop development after M2 is merged. The team must then read the review, use only the ideas that the owner approves, and change the plan. | This created the M2.5 refinement milestone. Refs: [PR #4](https://github.com/kosbrown/terrane/pull/4) |
| 2026-12-19 13:46 | **Clean-room review of an open-source terrain tool.** The owner asked the team to examine an open-source node-based terrain tool for ideas. The owner said the team must not break licence rules. | This started the clean-room review. No code or docs text from that tool is used. Refs: [docs/review/](../review/) |
| 2026-12-19 05:30 | **Merge M0 and M1, start M2.** The owner asked to merge pull request 2 when done. Then the owner told the team to merge and start M2. | M0 and M1 reached main. Refs: [PR #2](https://github.com/kosbrown/terrane/pull/2), [PR #3](https://github.com/kosbrown/terrane/pull/3) |
| 2026-12-18 21:21 | **README description and first merge.** The owner asked for a project description in the README. The owner asked to open a pull request, copy the README to main, and merge. | This made the first merge to main. Refs: [PR #1](https://github.com/kosbrown/terrane/pull/1) |
| 2026-12-18 21:12 | **Devlog on events only.** The owner changed the devlog refresh to events only. The devlog updates when something happens. | This stopped timed updates of the devlog. Refs: [devlog.md](../../devlog.md) |
| 2026-12-18 21:05 | **Complete M0, then continue with M1.** The owner told the team to complete M0 after the foundation, and then to continue with M1. Later the owner told the team to continue M1 through usage limits. | This set the milestone order without a stop between M0 and M1. Refs: [docs/dev/m0-report.md](m0-report.md) |
| 2026-12-18 17:01 | **First name list approved.** The owner approved all names in docs/names.md. | The node packs can only start after the names gate. Refs: [docs/names.md](../names.md) |
| 2026-12-18 13:50 | **Start the foundation and keep a devlog.** The owner told the team to start coding the foundation only. The owner asked for a devlog.md that records when each part is built. | This started the M0 build and the devlog. Refs: `bb920f4`, `332c096` |
| 2026-12-18 12:48 | **GPU and multithread support in the plan.** The owner added GPU support and multithread support to the plan while the project was still in planning. | This added the GPU compute and thread packages. Refs: `376c624` |
| 2026-12-18 12:13 | **Tempestarium export in the end phase.** The owner asked for weather simulation in the end phase, or at least an export that Tempestarium can import. | This added the X1 export and the M5 climate pack to the plan. Refs: `d6d7436` |
| 2026-12-18 12:08 | **Heightmap import and export, SVG and WebP.** The owner asked for heightmap import from other sources and for export. The owner added SVG and WebP image support to the plan. | Users must be able to bring their own heightmaps into the app. Refs: `21d6bef` |
| 2026-12-18 12:00 | **Flat modern dark UI.** The owner asked for a mockup of the full app. The owner chose a modern flat UI style and told the team to update the plan theme. | This set the visual style of the app shell. Refs: `c350d90` |
| 2026-12-18 07:46 | **Plan accepted as HTML with diagrams and a Markdown copy.** The owner accepted an HTML plan with diagrams. The owner asked for a PLAN.md copy. The owner asked for a camera that can move to any angle, with a top-down isometric view. Plan recommendations 1 to 15 became the default because the owner gave no other answer. This includes an all-rights-reserved licence. | The plan became the source for all milestones. Refs: `9960f6f`, [PLAN.md](../PLAN.md), [plan.json](../plan.json) |
| 2026-12-17 | **Native Linux app, plan first.** The owner asked for a native desktop app, not a browser app. The owner chose Rust with wgpu and Linux as the platform. The owner set two phases: plan the program first, then build it. | This set the stack and the order of all later work. Refs: `d044896` |

### Standing rules and open points

- Do not start M5 unless the owner asks (standing rule). The owner asked for M5 (End phase) to start after M4.
- M5 is merged by PR #22 (2026-12-25). The owner approved the four M5 name rows on 2026-12-25. The owner still decides the licence of the Blender add-on.
- M4 is closed (2026-12-24). PR #18 merged the closing commits to main (995faad, 10:43 UTC).

### Problems with the decision process

- The proxy blocked the change of the repository to public. The owner made the change and the team confirmed it.
- The real-GPU folder was not available to the cloud session. The owner ran the GPU tests locally and gave the results, and the team fixed the four findings.

## M5: End phase, climate pack and GPU second set

**Status:** Merged (PR #22, 2026-12-25). **Dates:** 2026-12-24 10:45 to 2026-12-25 14:10 (UTC).

M5 started after PR #18 closed M4, at the user's request. The goal of M5 is the end phase of the plan: a native port of the user's Tempestarium weather model with a climate pack, the second set of GPU kernels, and six approved ideas of the Hesiod review (HL23, HL26, HL27, HL29, HL30, HL31). All 11 packages (N21a, N21b, N21c, GP7, GP8, HL23, HL26, HL27, HL29, HL30, HL31) were built on claude/m5-build. The app and the CLI now register 101 nodes in 21 packs. Verifier agents then checked M5 by lens (conformance, determinism, climate, GPU, security, app) and fixed twelve faults. The final check ran on 7a6b543: 3787 passed, 1 failed, 55 ignored (cargo xtask ci --all, quick tier, with the parts that a disk clean-up cut run again); the failure is the GPU test stream_mask_gpu, open for GP7 with E1. The UI suite passes in tiers A and B (97 of 98 runs at once; render_sheet tier B passed alone after a timeout under load). The user must approve four proposed name rows before the merge.

### Open items at the end of the milestone

- Names: the owner approved the four M5 rows on 2026-12-25 (Climate node labels, Climate template, Hydraulic Erosion droplet options, Live link to Blender). The user still decides the licence of the Blender add-on.
- GPU: the six new kernels pass rule 12 on lavapipe only; the user runs `terrane gpu bench` on the real cards (docs/perf/gpu/m5-kernels.md).
- HL30: the Water Flow figures and speed numbers date from before the friction fix (fe858d1) and must be made again.
- N21c: the Climate node does not use the ocean yet.
- Blender: the steps with the Blender window (install from zip, N panel, live change) are for the user.
- GPU test `stream_mask_gpu` fails since GP7: below the erosion's S, the upstream nodes of a Global node with a GPU kernel do not run on the GPU (the bit-equality still holds at 2048 px). Owner GP7 with E1.
- Other known issues and their owners: section 13 of the M5 report.

### Entries

#### 2026-12-25 14:10 — M5 final check: CI, UI suite, package, report, plan and devlog

- **What:** The final check of M5. A disk clean-up cut the full CI run and a machine restart stopped the first final agent; this check ran every cut part again. Fixed: the Water Flow example picture (fdc8fe9), the settings_performance UI script for the longer GPU self-test list (b4920e9), the card_preview goldens for the 3 px wider inspector (f625415) and the range_histogram snapshots for the wider value field (7a6b543), each after a look at before and after. Found and left open: the GPU test stream_mask_gpu. The release package passed the clean-environment test (8 of 8) and the examples smoke rendered 101 of 101. The UI suite passes in tiers A and B (97 of 98 runs at once; render_sheet tier B passed alone after a timeout under load). The M5 report (Markdown, HTML and a standalone HTML file), the plan (PLAN.md and plan.json: M5 and its 11 packages built, not merged), the README status and feature rows, and this devlog section were written.
- **Why:** The report records the proof of M5, the names to approve and the open items with owners, before the M5 pull request.
- **Refs:** `fdc8fe9`, `b4920e9`, `f625415`, `7a6b543`, [docs/dev/m5-report.md](m5-report.md), [docs/PLAN.md](../PLAN.md), [README.md](../../README.md)

#### 2026-12-25 09:37 — Verify, security: live-link add-on checks the connection file

- **What:** The Blender add-on refuses a connection file that another user owns or can change, and turns a socket path that is not text, a token that is not printable ASCII and ports in non-ASCII digits into a LinkError (before, TypeError or UnicodeEncodeError escaped the add-on's timer).
- **Why:** Another user must not send the add-on to a server of theirs.
- **Refs:** `b8f4c9e`, [docs/dev/handoff/HL31.md](handoff/HL31.md)

#### 2026-12-25 02:35 — Verify, app: inspector width, captions, Road Network column, template goldens

- **What:** Slider value fields with a unit (" mm", " %") made the inspector grow past the window edge (Climate Full rain, Terrain Resynthesis Source Size); the width estimate now takes the wider of both fonts. Output captions broke words ("Temperatu re"); a caption is now at least as wide as its widest word. Road Network showed a second, always-zero width column. The `new_template` goldens of the Templates tab were re-blessed for the 14th template, Island with climate.
- **Why:** The app verifier ran the M5 nodes in the real app and found the layout faults.
- **Refs:** `d8e7a25`, `8675ef7`, `1f5e78f`, `ac05a06`, [docs/dev/m5/new-template-golden-before-after.png](m5/new-template-golden-before-after.png)

#### 2026-12-25 01:44 — Verify, determinism: 1, 2, 4 and 7 threads and tiles of the M5 nodes; world field at the edge

- **What:** A new test file runs Hydraulic Erosion with Discharge and momentum, Rock Layers per block, Terrain Resynthesis and Water Flow at 1, 2, 4 and 7 threads and in aligned and offset 3 x 3 tiles: same bits. The verifier found that a wide Pull footprint past the world edge read clamped values in tiled mode (Rock Layers, up to 0.61 m along the world edges); the world field now covers every substituted region. Water Flow now solves at its own S 256 by default (it ran at the preview S and did not finish in 20 minutes).
- **Why:** Rule 2 asks for the same bits at every thread count; the M5 nodes had tests at 1 and 4 threads only.
- **Refs:** `aac1460`, `a84d53b`, `2a234ef`, [docs/dev/m5/verify-det-world-field-edge-before.png](m5/verify-det-world-field-edge-before.png)

#### 2026-12-25 01:34 — Verify, conformance and climate: Water Flow friction, Climate rule 6, small worlds, xtask lists

- **What:** The Water Flow friction grew with the time step, so thin sheet flow on coarse grids was up to 27 times too slow; the friction is now implicit, with a structural rule-4 test (stream coverage 43 % before, 99.8 % after). The rule-6 child timeout of the harness can now be raised (`TERRANE_RULE6_TIMEOUT_S`); Climate passes rule 6 with the file-write check. On worlds much smaller than 200 km the climate slope terms ran away; the nodes now run the model at a map width of at least 200 km. Two new comparison cases against the JavaScript model agree within 2e-4. The xtask lists now include the two climate crates.
- **Why:** The conformance and climate verifiers checked every rule and the physics of the new nodes.
- **Refs:** `fe858d1`, `9df7b6f`, `13b2a6d`, `11776a0`, `b0e57e1`, `b460f5a`

#### 2026-12-25 01:21 — Verify, security and GPU: live-link hardening, bench thread count

- **What:** The live-link hello line now has one deadline for the whole line; the connection file never follows a planted symbolic link; the add-on refuses a bad port. `terrane gpu bench` now gives the GPU host work the same thread count as the CPU timing (before, a GP7 or GP8 kernel could look up to cores/(cores-1) faster).
- **Why:** The security verifier attacked the local socket; the GPU verifier checked that the calibration compares like with like.
- **Refs:** `0822d9f`, `d98aecc`, `5086359`, [docs/perf/gpu/m5-kernels.md](../perf/gpu/m5-kernels.md)

#### 2026-12-24 23:34 — GP7: GPU kernels of the erosion tile phase, snow and sand

- **What:** Hydraulic Erosion and Cut Deepen run their Jacobi loops (incision, relaxation) on the GPU through a new additive offload hook (node contract row 17); the droplets stay on the CPU. Snow Cover and Wind Sand mirror the tile phase. Rule 12 passes on lavapipe in the quick and the full tier; the drainage outputs are bit-equal; the stream overlap is 0.995 or more.
- **Why:** Plan 2.10: the second GPU set, after the user's real-GPU benchmark showed that the heavy iterative kernels pay off.
- **Refs:** `b64c1ad`, `8228330`, [docs/dev/handoff/GP7.md](handoff/GP7.md)

#### 2026-12-24 21:28 — HL31: Live link to Blender

- **What:** File > Live link to Blender... exports the viewed height and colour to a watched folder (atomic files, manifest last) or serves them on a local socket (127.0.0.1 or a Unix socket, mode 0600) with a per-session token. Non-local addresses and wrong tokens are refused. A Blender add-on (`tools/blender-addon/`) loads the frames; it was checked in Blender 5.3.1 as a Python module.
- **Why:** Review idea L31, approved on 2026-12-20, with local connections only.
- **Refs:** `e492054`, [docs/dev/handoff/HL31.md](handoff/HL31.md)

#### 2026-12-24 20:17 — HL26: Terrain Resynthesis node; GP8: GPU light bake and sun shadow

- **What:** Terrain Resynthesis (form3d) expands or reshuffles a terrain from its own patches (image quilting with a minimum-error cut and Smooth Joins, shared kernel `ops::quilt`). GP8 adds the GPU Sun Shadow (per-sample march over a max pyramid) and Light Bake (sky with bent normal, sun march, bounces); both pass rule 12 and rule 3b on lavapipe within 4/255.
- **Why:** Review idea L26 and plan 2.10 (GP8).
- **Refs:** `d1292ea`, `cd27935`, [docs/dev/handoff/HL26.md](handoff/HL26.md), [docs/dev/handoff/GP8.md](handoff/GP8.md)

#### 2026-12-24 19:21 — N21b: Climate conformance; N21c: re-check

- **What:** The Climate conformance (about 500 model years) runs as four ignored tests, one per group of rules. N21c re-ran its tests at the current head.
- **Why:** One process could not run all rules of Climate in reasonable time.
- **Refs:** `f061f6d`, `807fa85`

#### 2026-12-24 17:25 — HL23: Droplets with discharge and momentum maps; Island with climate

- **What:** Hydraulic Erosion gets the option Droplet flow (Independent, the default with the old bits; Discharge and momentum) and River rounds (1-5). Droplets leave water and direction in persistent maps that later rounds read, so beds widen downstream. The template Island with climate got a mountain island with a ragged coast.
- **Why:** Review idea L23. nickmcd.me was not reachable (the user did not allow the host), so the step is built from the method as generally published.
- **Refs:** `8a4bf40`, `56eaa38`, `9a4a69e`, [docs/dev/handoff/HL23.md](handoff/HL23.md)

#### 2026-12-24 14:25 — N21c: ocean currents, sea temperature and tides; HL30: Water Flow node

- **What:** The ocean part of the Tempestarium model is ported as an option of the climate kernel (tides, tidal mixing, deep currents, drift, surge, lakes, sea temperature transport); its fixed fields have the same bits as the JavaScript model on four worlds. Water Flow (water) is a shallow-water node with virtual pipes; it keeps the volume to 1e-16 relative and follows Ritter's dam break.
- **Why:** Plan 5.1 (N21c) and review idea L30.
- **Refs:** `42dfdab`, `68dd181`, `3aa7ac5`, [docs/dev/handoff/N21c.md](handoff/N21c.md), [docs/dev/handoff/HL30.md](handoff/HL30.md)

#### 2026-12-24 13:16 — N21b: Climate and Weather State nodes

- **What:** New pack `climate`: Climate runs one model year and gives seasonal or yearly rain, snow, temperature, wind, humidity, cloud, rain and snowfall masks and a colour map; Weather State gives one moment. A fixed climate grid is sampled by a cubic B-spline per world pixel, so tiles have no seams. New template Island with climate.
- **Why:** Plan 5.1: the climate drives other nodes (Hydraulic Erosion, Snow Cover, Ice Flow, habitat).
- **Refs:** `8efd566`, `cdbf09b`, [docs/dev/handoff/N21b.md](handoff/N21b.md), [docs/nodes/climate.md](../nodes/climate.md)

#### 2026-12-24 12:00 — HL29: Road Network node; HL27: Strata per block

- **What:** Road Network (route) grows roads between towns in gravity order and reuses roads within a detour limit (A* with a reuse cost). Rock Layers gets the option Per block: Voronoi blocks with their own strata offset and tilt; the default keeps its bits.
- **Why:** Review ideas L29 and L27.
- **Refs:** `1f8acc3`, `9a2b55b`, [docs/dev/handoff/HL29.md](handoff/HL29.md), [docs/dev/handoff/HL27.md](handoff/HL27.md)

#### 2026-12-24 11:19 — N21a: climate kernel, port of the Tempestarium model

- **What:** New crate `terrane-climate`: a headless Rust port of the user's Tempestarium weather model (grid 100-400, 30-minute steps, ERA5 tables, one model year with four seasonal means). It agrees with the JavaScript model within 2.8e-4 on four worlds and gives the same bits at 1, 2, 4 and 7 threads.
- **Why:** Plan 5.1: the weather runs inside Terrane. The user asked for M5 after the M4 merge.
- **Refs:** `56ddb48`, [docs/dev/handoff/N21a.md](handoff/N21a.md)

### Problems and fixes

- Water Flow friction grew with the time step (sheet flow up to 27 times too slow on coarse grids); implicit friction (fe858d1).
- Water Flow ran at the preview S and did not finish in 20 minutes; its own S 256 by default (2a234ef).
- Climate on worlds much smaller than 200 km ran away (yearly means up to 33.6 degC); model width at least 200 km (b0e57e1).
- Tiled builds read clamped values past the world edge for wide Pull footprints (Rock Layers, 0.61 m); world field covers every substituted region (a84d53b).
- The Climate rule-6 child needs about 6 minutes, longer than the fixed 300 s timeout; `TERRANE_RULE6_TIMEOUT_S` (13b2a6d, 11776a0).
- The GPU bench timed the host work with one more thread than the CPU; same thread count (5086359).
- Live link: a slow hello held the accept thread; the connection file could follow a planted link; a bad port crashed the add-on (0822d9f, d98aecc).
- Inspector grew past the window with unit sliders; captions broke words; a second width column in Road Network (d8e7a25, 8675ef7, 1f5e78f).
- Two proposed name rows had no target in the names test (8228330); the Templates-tab goldens missed the 14th template (ac05a06).
- Uncommitted work of other agents (ops/quilt.rs, erosion) failed workspace clippy for a time during the build; packages checked with `--no-deps` until it was committed.
- The disk fell below 12 GB for a time; the N21b screenshots and the HL30 figure rebuild were not made then.
- A disk clean-up deleted target/debug/deps during the full CI run (45 test binaries could not execute, a rule-6 child could not start); all cut parts were run again.
- The verify fix d8e7a25 changed the slider width but not the range_histogram snapshots; re-blessed (7a6b543).
- GP7 made the GPU test stream_mask_gpu fail (the noise of the HR8 graph no longer runs on the GPU at 256 px); open.
- Timing bounds (rules 5 and 11) failed under load in four packs; they pass alone.

## M4: Proof and delivery

**Status:** Merged. **Dates:** 2026-12-23 09:52 to 2026-12-24 10:45 (UTC).

M4 started after PR #8 marked M3 as merged and M4 as active. The goal of M4 is proof and delivery: templates, exports, measured costs, scale and UI verification, a visual review, a Linux package and an explainer. All 10 planned packages (D3, X1, HL25, Q1b, Q2, Q3, HL24, R1, D1, D2) were built on claude/m4-build and merged to main in PR #9. The first test on real GPUs (GTX 1060 and a Radeon iGPU) passed and gave 4 findings, which the team fixed. During M4 the user asked for side features: Build tab fixes, a fix for templates that opened flat, viewport layers with a colour drape, a neutral grey base mesh, the removal of CDLOD skirts, a contour casing, Import heightmap with Refine chips, a guided tutorial and a Generate heightmap button. PRs #10 to #17 merged these features, their review fixes and the M4 report. PR #18 merged the closing check, the names fix and the closing docs. The closing check on 2026-12-24 gave 3523 passed tests, 0 failed, 46 ignored, and the three 8K UI scripts passed in both tiers. M5 starts next, at the user's request.

### Open items at the end of the milestone

- Q1b: the 8K budget check failed (Mountain Range killed at 11.66 GiB); re-run the perf scripts and the gate baseline on a quiet machine; life.plant_cover cost not applied.
- Memory goes above the budget for real graphs (light 16K 10.7 GiB, full builds 1.5-2.2x budget).
- No complete 256K build was run; the heavy chains are not proved at 4096 and above.
- No GPU build from the Build tab and no viewport check on a real GPU yet; the package is not tested on a real desktop.
- Template cards show an icon, not the thumbnail; two identical "Build cancelled" toasts after a cancel (region_build).
- Other known issues and their owners: section 13 of the M4 report.

### Entries

#### 2026-12-24 10:45 — M4 closing: CI green, 8K scripts pass, plan and README say M4 Done

- **What:** The closing check ran on the committed HEAD after the last review fixes. `cargo xtask ci --all` (quick tier, HEAD acbdac2): 3523 passed, 0 failed, 46 ignored; all 16 steps ok; 96 examples rendered, 0 failed. The three 8K UI scripts (viewport_8k, viewport_edit_cancel, region_build) pass in tiers A and B (6 of 6 runs); the peak memory of the app was 2.61 GB or less. One fault was found and fixed: two *proposed* name rows had no target in the names test (acbdac2). Then the docs were closed: every M4 name row is approved, PLAN.md, plan.json and plan.html show M4 as built and merged with each package's state note, the README has the M4 status and a table of the side features, and the M4 report has a closing-check section.
- **Why:** The M4 report left the full CI rerun and the 8K scripts open, because uncommitted work and a stale Xvfb lock blocked them. M5 starts next, at the user's request.
- **Refs:** `acbdac2`, [docs/dev/m4-report.md](m4-report.md) section 16, [docs/PLAN.md](../PLAN.md), [README.md](../../README.md)

#### 2026-12-24 10:43 — Merge: M4 Done, closing checks, names, plan (PR #18)

- **What:** PR #18 ("M4 Done: closing checks, names, plan") merges the M4 closing work into main (merge 995faad, head fe2b2d6). It has four commits: the names test fix (acbdac2: the last two M4 fix rows get an option target and the status approved), the closing docs (56aea04: plan, README, M4 report and devlog say M4 Done), a devlog update (aec483b) and the status report (fe2b2d6). The final CI run on acbdac2 (quick tier, 9408 s) passed all 16 steps: 211 test binaries, 3523 passed, 0 failed, 46 ignored; examples smoke 96 nodes, 0 failed; names --strict ok; fmt clean. A verifier found no defects.
- **Why:** This PR closes M4. M5 started on claude/m5-build after this merge, at the user's request.
- **Refs:** [PR #18](https://github.com/kosbrown/terrane/pull/18), `995faad`, `acbdac2`, `56aea04`, [docs/dev/m4-report.md](m4-report.md)

#### 2026-12-24 04:55 — Merge: Generate heightmap review fixes (PR #17)

- **What:** PR #17 merges the review fixes of Generate heightmap. Save as heightmap writes a sidecar file (`<file>.png.json`: min, max, pixel size), so a re-import keeps the world size and the height range. Replace acts only on an Import node without a usable image, and a toast names the removed Mask or Color wires. Mountains reach the snow line, Island shows its sea and Dunes are sand coloured. Lesson 2 of the tutorial accepts a generated heightmap as its import step.
- **Why:** The user asked for a button that makes a heightmap when no image is imported. The feature landed in PR #13; the review found these faults.
- **Refs:** [PR #17](https://github.com/kosbrown/terrane/pull/17), `312b0a6`, `c3a33ad`, [docs/dev/m4/guide/generate-heightmap.md](m4/guide/generate-heightmap.md)

#### 2026-12-24 04:20 — Merge: tutorial and Import heightmap proof (PR #16)

- **What:** PR #16 merges the proof of the guided tutorial, Import heightmap and Refine: a proof sheet (`docs/dev/m4/guide/overview.png`), a 65 s video of lesson 2 (`lesson2.mp4`) and the README text. The UI scripts import_heightmap and tutorial_lesson1 to tutorial_lesson3 pass in tiers A and B (8 of 8 runs).
- **Why:** The user must be able to see the new features work before the M4 close.
- **Refs:** [PR #16](https://github.com/kosbrown/terrane/pull/16), `4ec9f01`, `f2b1b90`, [docs/dev/m4/guide/README.md](m4/guide/README.md)

#### 2026-12-24 03:46 — Merge: M4 report and tutorial review fixes (PR #15)

- **What:** PR #15 merges the M4 report (Markdown, HTML and a standalone HTML file) and the review fixes of the tutorial. The final check of the report: CI 3489 passed, 9 failed, 46 ignored (6 timing bounds under load that pass alone, 3 from work in progress); UI scripts 96 of 96 runs in tiers A and B; package checks 8 of 8. The three 8K scripts did not run, because a stale Xvfb process held the big-evaluation lock.
- **Why:** The report records the proof of M4 and its open items with owners.
- **Refs:** [PR #15](https://github.com/kosbrown/terrane/pull/15), `ee1a3aa`, `802a1dc`, `a81c05c`, [docs/dev/m4-report.md](m4-report.md)

#### 2026-12-24 03:11 — Merge: contour casing, guided tutorial, final fixes (PR #14)

- **What:** PR #14 merges the contour casing: a light casing on both sides of the dark contour line, so contours read on dark rock, forest and shade. It shows only when the view is zoomed in. The review removed a 5-tap height gate (contour pass about 28 ms against 36 ms on the software renderer) and added the golden `contour_casing_top_near`. Also merged: the guided tutorial (three lessons, `a575a88`), the fixed package smoke script and demo scenes, and the approved tutorial and Generate heightmap name rows.
- **Why:** A dark contour line was hard to read on the dark colours of the drape (viewport layers review).
- **Refs:** [PR #14](https://github.com/kosbrown/terrane/pull/14), `8af027c`, `3808c24`, `d917b9c`, `a575a88`, [docs/dev/m4/contour-casing/README.md](m4/contour-casing/README.md)

#### 2026-12-24 00:11 — Merge: no skirt walls, devlog, M4 final checks (PR #13)

- **What:** PR #13 merges the skirt removal: the CDLOD mesh no longer hangs skirt walls under node seams and the world border. The shader keeps the mesh closed (forced morph at the neighbours, bit-equal shared edges). More than 1,000 random GPU views found no crack. The viewport goldens were re-blessed after a before/after review. Also merged: this devlog, the six approved M4 name rows, README and feature-status fixes, Import heightmap with Refine (`fe3c2c0`), Generate heightmap (`400f795`) and the Tempestarium layout of the Output node (`ffd53f0`).
- **Why:** The user asked to remove the "cross support" under the surface mesh.
- **Refs:** [PR #13](https://github.com/kosbrown/terrane/pull/13), `4cbf9c4`, `1c1d752`, `d0861a0`, `400f795`, [docs/dev/m4/skirts/](m4/skirts/)

#### 2026-12-23 21:29 — In progress: gap round 2 (names approvals) and uncommitted side features

- **What:** Gap round 2 set the M4 names rows to approved (Tempestarium, explainer, USD, Linux package, Examples command) and added tests that check each row. One batch staged a patch against an older HEAD and set the D1 row back to proposed; e151574 restored it. These commits are not yet merged. Still in the working tree only: CDLOD skirt removal (before/after images in docs/dev/m4/skirts, uncommitted), the Generate heightmap button, and the guided tutorial.
- **Why:** The names procedure requires approved rows before merge. The skirt and Generate heightmap work was requested by the user and is not done.
- **Refs:** `78ce809`, `3ab69cc`, `e151574`, `89e45fe`, `9fffab7`, `0ecbc8e`, [docs/dev/handoff/M4-gaps-r2-b4.md](handoff/M4-gaps-r2-b4.md)

#### 2026-12-23 21:15 — In progress: Import heightmap, Refine chips and guided tutorial

- **What:** Design: guide-and-import-design.md. Committed (not yet merged): File > Import heightmap... (Ctrl+Shift+I), a Welcome button and file drops open the in-app browser. On an empty document a starter document is made (Import, Palette Map, two Outputs); else an Import node is added and wired in one undo step. Script action file.import_path. Inspector: Import settings and Refine chips that insert Blur, Surface Style, Hydraulic Erosion, Thermal Erosion and Palette Map in a fixed order, one undo step each. 6d61a4f fixed the rustfmt of five files of fe3c2c0, with no code change. The guided tutorial (non-modal step engine, three JSON lessons) is in the working tree only and is not committed.
- **Why:** The user asked for a way to import a heightmap, refine it, and learn the app with a guide.
- **Refs:** `e42aebb`, `fe3c2c0`, `6d61a4f`, [docs/dev/m4/guide-and-import-design.md](m4/guide-and-import-design.md), [docs/dev/handoff/M4-guide-import.md](handoff/M4-guide-import.md)

#### 2026-12-23 21:11 — Merge: M4 part 3 and viewport layers proof (PR #11, PR #12)

- **What:** PR #11 merges the neutral grey base mesh and the viewport layers review fixes. PR #12 merges the viewport layers proof sheet and README.
- **Why:** Deliver the reviewed fixes to main.
- **Refs:** [PR #11](https://github.com/kosbrown/terrane/pull/11), `7119b95`, [PR #12](https://github.com/kosbrown/terrane/pull/12), `4bd9884`

#### 2026-12-23 20:33 — Neutral grey base mesh, and a golden re-bless incident

- **What:** Terrain with no colour is now drawn in neutral grey (NEUTRAL_BASE_ALBEDO = [0.3; 3]) instead of brown-tan. It is the same grey as the Light Bake and Camera View, so the viewport and a CPU render agree. GLB and USD keep their own greys. Incident: the first commit (8ba1532) blessed the goldens from the shared working tree, so they also held the uncommitted CDLOD skirt work and chip-row changes, and its message claimed a tint-only change, which was false. Fix (1651a12): all goldens were blessed again from clean git worktrees; before against after is now a pure tint. The terrane-view crate goldens were re-blessed too. 78dcb43 added the chip row of 8a4edac. The new_template viewport golden was also re-blessed after the colour drape (b3c4be4).
- **Why:** The user asked for a neutral grey base. The incident showed that goldens must never be blessed from a shared dirty tree.
- **Refs:** `8ba1532`, `1651a12`, `78dcb43`, `b3c4be4`, `166c5b4`, [docs/dev/handoff/M4-gaps-r1-b1.md](handoff/M4-gaps-r1-b1.md)

#### 2026-12-23 20:04 — Merge: M4 part 2 (PR #10)

- **What:** PR #10 merges the template open fix, the viewport layers (colour on the 3D view) and the verification fixes into main.
- **Why:** Deliver the user-requested fixes and features early.
- **Refs:** [PR #10](https://github.com/kosbrown/terrane/pull/10), `1eb6714`

#### 2026-12-23 19:34 — User approves all M4 names and visual changes

- **What:** The user approved all new M4 names and the visual changes of the running work. docs/dev/m4/names-approval.md records the decision and the procedure: each proposed M4 row becomes approved before its merge, and cargo xtask names --strict must pass. The approval covers goldens that change for the colour drape, skirt removal, grey base mesh, guided tutorial and Generate heightmap. Each re-bless still needs before/after images in docs/dev/m4/.
- **Why:** Plan rule: new names and golden changes need user approval.
- **Refs:** `fb4436d`, `0e9f6ed`, [docs/dev/m4/names-approval.md](m4/names-approval.md)

#### 2026-12-23 17:17 — Viewport layers: colour drape and layer toggles

- **What:** Design first (viewport-layers-design.md). Engine: a plan can have several roots; Engine::evaluate_with_companions evaluates the target and its colour in one run. This is an evaluator change only, not a node-contract change; target bits stay the same. UI: seven layers (Shape, Color, Light, Water, Points and curves, Mask overlay, Contour overlay), a Layers chip with a pop-over, a View tab section, View menu items and Alt+1 to Alt+7. A template now opens as a coloured 3D view. Old albedo, mask and contour views load as Lit with that layer. Review fixes made the colour read the target's step through a crop, so the cost with Color on went from Canyon +100 % to -2.4 %, Island and Coast +0.5 %, Glacial Valley +18.3 %. A No color for this height label was added. A proof sheet and README document the feature.
- **Why:** The user asked for colour on the 3D view and for layer toggles.
- **Refs:** `68dbb99`, `f86b68b`, `8772ba9`, `8a4edac`, `93005d2`, `8cdacc0`, [docs/dev/m4/viewport-layers-design.md](m4/viewport-layers-design.md), [docs/dev/handoff/M4-viewport-layers-engine.md](handoff/M4-viewport-layers-engine.md)

#### 2026-12-23 16:58 — Templates opened flat (Dune Field): fixed

- **What:** Every template has a height and a colour Output. The colour Output was the last sink, so the preview opened on its Height port, which has no wire. The viewport showed a flat zero field and read Height 0 to 1 m. default_target now prefers an output sink whose primary input is wired. The viewport probe gets height_range; build_tab_fresh.jsonl waits for the dunes (230 to 347 m).
- **Why:** The user saw that Dune Field and the other templates opened flat.
- **Refs:** `fc80e7e`

#### 2026-12-23 16:16 — Merge: M4 Proof and delivery, first part (PR #9)

- **What:** PR #9 merges all 10 M4 packages, the real-GPU report and fixes, the Build tab fix and the first check rounds into main. The rest of the checks, the final CI and the M4 report stay on claude/m4-build.
- **Why:** The user asked to merge the M4 work into main at this point.
- **Refs:** [PR #9](https://github.com/kosbrown/terrane/pull/9), `f2aa12e`

#### 2026-12-23 15:56 — M4 verification rounds: numbers, docs, exports, release, cross-pack

- **What:** Verifier agents checked the M4 work. Numbers: the README memory range, the GPU bench duration (marked as estimate), the memory ratio (0.64x-5.2x, not 1.5x-4x) and the Rock Layers cost were corrected; new check_numbers.py checks them. Exports: Tempestarium uses the longer side of a tall world, refuses non-finite inputs; USD replaces @ in the texture name. Release: projects now find files next to them from any working folder (the Imported Heightmap template failed before); install.sh writes a valid menu entry for any folder name; README CLI examples work; THIRD-PARTY.md matches again. Cross-pack: region builds now plan refine levels of the build resolution; the names test knows every M4 row; unused CliError::NotYet removed.
- **Why:** Each package must be checked by an agent that did not build it before the M4 report.
- **Refs:** `5ac4b75`, `97b877a`, `f0b2c5e`, `32a22a7`, `83a6c95`, `da85acf`, `a7a6311`, `b18d1dd`, `7378a96`, `de83fbc`, `aa271ce`, `a1a9a83`, `b5dfd05`

#### 2026-12-23 15:16 — D1 and D2: Linux package, README, licence, explainer and demo video

- **What:** cargo xtask package builds a reproducible tar.gz with both programs, assets, a desktop entry, an icon, install.sh, THIRD-PARTY.md and crate licences. A library check allows only system libraries. The LICENSE is proprietary, all rights reserved. D2 adds cargo xtask video, which records a silent, captioned demo of about 100 s from the real app (Dune Field, six scenes), and an HTML explainer.
- **Why:** M4 delivers the app to users in a form they can install and understand.
- **Refs:** `262ed30`, `bfaf2a5`, [docs/dev/handoff/D1.md](handoff/D1.md), [docs/dev/handoff/D2.md](handoff/D2.md)

#### 2026-12-23 14:53 — Q2: scale verification

- **What:** tools/scale runs and checks big builds (Python, no Rust). Results in docs/verification.md: light 16K, 32K and 64K, erosion 16K and 32K, 256K blocks and a 256K tile row are all complete. The seam gate passes and tiled output is bit-equal to direct output in every window. Resume is bit-equal. GPU 8K on lavapipe: 0 fallbacks, max 0.61 mm from CPU. Every full build used 1.5-2.2x its 4 GiB budget, but stayed bounded.
- **Why:** M4 must prove that large worlds build without seams and give the same result as a direct build. No complete 256K build was run.
- **Refs:** `c115e49`, [docs/dev/handoff/Q2.md](handoff/Q2.md)

#### 2026-12-23 14:23 — Build tab bugs fixed: output names and memory budget

- **What:** Each Output toggle on the Build tab now shows the base name of its files (height, colour), or terrain for an Output with no Name. Outputs that share a name get a number (terrain (2)), and a caption warns that they can write over each other. The memory budget showed 0.00 GiB on fresh settings; it now shows Auto (N GiB). SliderField gets start_text. New UI script tests/ui/build_tab_fresh.jsonl.
- **Why:** Review question 15 found that the Build tab showed node titles and a wrong budget.
- **Refs:** `61da930`, `7aea23c`, [docs/dev/m4/build-tab-fix.png](m4/build-tab-fix.png)

#### 2026-12-23 14:02 — R1: visual review sheets, signed off by the user

- **What:** docs/review/src/sheets.py makes 9 contact sheets (landforms, surface styles, erosion scales, palettes, biomes, templates, UI in dark and light) with the release CLI. docs/review/request.md asks 17 questions. A standalone review page holds the sheets inline. The user signed off the review as is.
- **Why:** Plan decision 11: the user reviews the visuals once, after Q3.
- **Refs:** `c76dc47`, `b2bdbb1`, `c1c012d`, [docs/dev/handoff/R1.md](handoff/R1.md)

#### 2026-12-23 13:39 — Real-GPU findings fixed: lavapipe path, zero GPU time, policy tests

- **What:** Finding 1: seven places used the Debian lavapipe ICD name; Fedora and Bazzite use lvp_icd.x86_64.json. New tools/lavapipe-icd.sh finds both names. Finding 2: the benchmark stored a GPU time of 0 ns/px (Blur, 2048 px, GTX 1060), because Terrane subtracts a transfer estimate from the job time and uses no timestamp queries. Now a value below the floor is measured again (3 tries); else the whole job time is used and marked. Stored calibrations with such a value are refused. REPORT_VERSION goes from 1 to 2. Finding 3: two policy tests that need a software adapter now skip with a message on hardware. Finding 4: the docs say to run cargo fetch first. Two review-fix commits followed.
- **Why:** The user's report found these issues. A zero GPU time could make Auto after benchmark pick the wrong device.
- **Refs:** `c389a15`, `0c5d63e`, `a391fec`, `8a47a0b`

#### 2026-12-23 13:24 — HL24: example graph per node, rendered into the docs

- **What:** 96 example projects in assets/examples, one per node type, made by assets/examples/src/examples.py. New command terrane examples render writes a picture per node into docs/nodes/examples. Every node page has an example block. A CI smoke step renders all examples at 128 px. Tests check registry coverage, doc links and same bytes twice.
- **Why:** Review item L24: each node needs a small working example in its docs.
- **Refs:** `224a04c`, [docs/dev/handoff/HL24.md](handoff/HL24.md)

#### 2026-12-23 13:12 — First real-GPU test report (GTX 1060 and Radeon iGPU)

- **What:** The user ran the GPU tests on real hardware. Self-test: 4 of 4 kernels pass on both GPUs. Parity on the GTX 1060: 69 passed. lavapipe suite: 198 passed. CPU and GPU results match within 8.4e-7 of the range. Speed-ups at 4096 px (GTX 1060 / iGPU): Occlusion 5.31x / 2.32x, Noise 2.17x / 0.80x, Thermal Erosion 1.68x / 1.56x, Blur 0.73x / 0.33x. No dispatch came near the 100 ms limit. Later (b93661b) these measured numbers replaced the estimates in plan 2.10, the README and docs/perf/final.
- **Why:** M3 was tested only on lavapipe. This was the first proof on real GPUs.
- **Refs:** `abfe96e`, `b93661b`, [docs/dev/m4/gpu-real/report.md](m4/gpu-real/report.md)

#### 2026-12-23 12:37 — Q3: end-to-end UI suite and plane-look golden re-bless

- **What:** Six UI scripts run real templates: new template, edit and undo, save and reopen, paint, path and route, build and export. tools/ui-golden.sh runs the suite N times and writes review sheets for each changed golden. The suite passed 3 times in a row in tiers A and B. The 44 viewport_presets_golden images were re-blessed for the plane look without box side walls; the user approved this. A first tier B failure came from a double-click while the Welcome sheet still moved; a wait fixed it.
- **Why:** M4 needs proof that the main user flows work in the real app.
- **Refs:** `e69263c`, `9f2367b`, [docs/dev/handoff/Q3.md](handoff/Q3.md)

#### 2026-12-23 11:35 — HL25: USD scene export

- **What:** New Output layout USD scene. The build writes one .usda text stage from the OpenUSD specification, with no USD library. It holds one Mesh per tile (HL10 adaptive mesh), a UsdPreviewSurface material with the colour texture, Points and BasisCurves. Units are metres, Z or Y up. Tests parse the file back, compare it with the GLB exporter and run usdcat when it is installed.
- **Why:** Users need to move a terrain with its points and curves into other 3D tools.
- **Refs:** `e513db2`, [docs/dev/handoff/HL25.md](handoff/HL25.md)

#### 2026-12-23 10:49 — D3: twelve templates and the feature status file

- **What:** assets/templates holds 12 template documents (plus Blank). Each template has frames, a note on every node, a height and a colour Output and a CLI-rendered thumbnail. The templates are written from assets/templates/src/templates.py through the graph spec (HL16). docs/features.toml has one entry per coverage row (112 rows) with proof and evidence. A UI script tests the templates.
- **Why:** M4 must ship ready-to-use starting points and a file that shows which features have proof.
- **Refs:** `ca1a4ee`, `ec40fab`, [docs/dev/handoff/D3.md](handoff/D3.md)

#### 2026-12-23 10:36 — X1: Tempestarium export

- **What:** New command terrane export tempestarium. It writes a 1000 x 1000 8-bit heightmap with an exact area filter, and a settings text and JSON file with exact and clamped values. It gives five warnings and runs on the CPU only. A Rust reader of the Tempestarium normalisation proves the land fraction and the peak within one grey level. The Output node preset (layout Tempestarium) came later, in a gap round (ffd53f0, not yet merged).
- **Why:** Plan section 5.1 asks for an export to Tempestarium with an Output preset and a CLI command.
- **Refs:** `794572b`, `ffd53f0`, [docs/dev/handoff/X1.md](handoff/X1.md), [docs/dev/handoff/M4-gaps-r1-b2.md](handoff/M4-gaps-r1-b2.md)

#### 2026-12-23 10:12 — Q1b: 25 % speed regression gate and measured node costs

- **What:** terrane-bench gets a gate (gate.rs): it compares the median of current/baseline ns/px over thread counts and exits 1 on a regression of more than 25 %. New flags: --gate, --milestone, --slow. The ns_per_px costs of 50 node types in 47 pack files were rewritten from measurements. This is metadata only: impl_version did not change and results stay bit-equal. docs/perf/final holds the measured estimates, raw runs and the scripts. Result: after the update, measured/estimate is 0.34-3.0 (median 0.83); before, light, dunes and canyon were 1.7x-6.4x too low. The gate passes an unchanged kernel (0.62x) and fails a kernel made 2x slower (1.79x).
- **Why:** The plan needs build-time estimates from measurements, not from guesses. All numbers were taken under load from other agents (load 3-15) and are marked so. The 8K budget check failed: Mountain Range at 8192 px was OOM-killed at 11.66 GiB.
- **Refs:** `e019d86`, `33975ea`, `0c29223`, [docs/dev/handoff/Q1b.md](handoff/Q1b.md)

#### 2026-12-23 09:52 — M4 starts: plan update after the M3 merge

- **What:** PR #8 marks M3 as built and merged and M4 as active. The plan, the README and the M3 report banner were updated. The M4 work starts on branch claude/m4-build from merge commit 057e734.
- **Why:** This sets the boundary between M3 and M4.
- **Refs:** [PR #8](https://github.com/kosbrown/terrane/pull/8), `057e734`, `1ec1ada`, `deba3c5`

### Problems and fixes

- lavapipe ICD path hard-coded to the Debian name failed on Fedora/Bazzite; fixed by tools/lavapipe-icd.sh (c389a15).
- GPU benchmark stored a zero GPU time (no timestamp queries); fixed by a floor, re-measure and whole-job fallback, REPORT_VERSION 2 (0c5d63e).
- Templates opened flat (Height 0 to 1 m) because the preview chose the colour Output's unwired height port; fixed in default_target (fc80e7e).
- Build tab showed node titles and a 0.00 GiB budget; fixed (61da930, 7aea23c).
- Imported Heightmap template failed outside its folder (relative paths read from the working folder); fixed by Project::resolve_files_next_to (da85acf).
- Region builds planned no refine levels; fixed (de83fbc).
- Grey base goldens blessed from a shared dirty tree picked up uncommitted skirt geometry and a false commit message; re-blessed from clean worktrees (1651a12, 78dcb43).
- Colour companion doubled Canyon preview cost; fixed by reading the target step through a crop (8a4edac, 93005d2).
- A gap batch staged a stale patch that reverted the D1 names row to proposed; restored (e151574).
- new_template viewport golden was out of date after the colour drape; re-blessed (b3c4be4).

## M3: Build, render, polish

**Status:** Merged. **Dates:** 2026-12-22 07:55 to 2026-12-23 09:52 (UTC).

M3 had the goal "Build, render, polish". It added 32 packages: the build pipeline (B2, B3, B4, A9), light and rendering (L2, N20), GPU work (GP5, GP6), shell polish (A11) and the clean-room review ideas HL1-HL22 and HL28. The app and the CLI now register 96 nodes in 20 packs; the new pack is render. A project can now be built to files from the CLI and from the Build tab: plan, estimate, tiled evaluation in blocks, journal and resume, and export to images, tile sets, splat maps, normal maps and meshes. Two verifier rounds and two gap rounds followed. The final check gave 3212 passed tests (4 load-dependent failures), 34 of 34 full-tier conformance tests and 4 of 4 rule-12 GPU tests. The user approved the 7 new name rows, PR #7 merged M3, and PR #8 updated the plan to make M4 active.

### Entries

#### 2026-12-23 09:52 — Plan update: M3 merged, M4 active (PR #8)

- **What:** PLAN.md, plan.json and plan.html mark M3 as built and merged (PR #7, merge 9c0c74f) and make M4 active. Each M3 package gets its deviations and known issues in its statusNote. The report banner and the README say M3 is merged.
- **Why:** The plan is the source of truth for the active milestone.
- **Refs:** `1ec1ada`, `058e85a`, `db2b224`, `057e734`, [PR #8](https://github.com/kosbrown/terrane/pull/8)

#### 2026-12-23 09:47 — M3 merged to main (PR #7)

- **What:** PR #7 "M3: Build, render, polish" merges claude/m3-build into main with merge commit 9c0c74f. The branch had 74 commits on top of the M2.5 plan merge.
- **Why:** All 32 packages were done, the names were approved and the lead accepted the open items of report section 10.
- **Refs:** `9c0c74f`, [PR #7](https://github.com/kosbrown/terrane/pull/7)

#### 2026-12-23 08:16 — M3 report, screenshots, gallery and devlog

- **What:** The M3 report gives results per package, measured speeds and builds, the HIG checklist (11 of 11 rows pass), 8 screenshots and a gallery of 35 images. A self-contained HTML copy with inline images was added. Devlog events for M3 were recorded.
- **Why:** Each milestone closes with a report that the lead reads before the merge.
- **Refs:** `60f3a22`, `cee5237`, `257dbf9`, `97b556b`, [docs/dev/m3-report.md](m3-report.md), [docs/dev/m3/](m3/)

#### 2026-12-23 07:56 — Measured builds: estimate is too low in time and memory

- **What:** Release CLI, 4 threads, CPU. Canyon chain with 5 Outputs at 1024 px: 13.1 s (estimate 1.2 s), 0.83 GB RSS. Same at 4096 px with a 4 GiB budget: 639 s (estimate 45.7 s), 8.71 GB RSS. Noise and Landform at 16384 px with a 2 GiB budget: 66 s (estimate 27.8 s), 3.74 GB RSS. Tiled builds equal direct builds; 16 sampled tiles of the 16K tile set equal the single PNG. The time estimate is 2x to 25x too low, memory goes 2.8x above the budget, and the disk estimate is safe. The real alpine chain does not build at 4096 on this 15 GB machine.
- **Why:** Declared ns_per_px values are far below measured cost, halo consumers evaluate their upstream again, and node prepare memory is not charged to the budget. These are open items for B2, E4 and the node owners.
- **Refs:** `60f3a22`, [docs/dev/m3-report.md](m3-report.md), [docs/dev/handoff/M3-verify-build.md](handoff/M3-verify-build.md)

#### 2026-12-23 07:26 — Final check: CI, conformance, rule 12, UI scripts; one test race fixed

- **What:** cargo xtask ci --all (quick tier): 3212 passed, 4 failed, 44 ignored, 11820 s (666 more tests than M2.5). Three failures are timing bounds (cancel latency, speed) under a load of 5-9; they pass when run again. One failure was a race in the habitat Add row test (rows from the node-time display moved the table between frames); the test now waits for the app to be idle. Full-tier conformance: 34 of 34 tests in 7 packs (8269 s). Rule 12 on lavapipe: 16 of 16 parity tests (noise worst difference 7.5e-8 of the scale; horizon scan bit-equal). UI scripts: 62 of 64 runs pass after one rerun; viewport_presets_golden still fails (known since M2.5).
- **Why:** The definition of done of M3 requires the full test record before the merge.
- **Refs:** `da7fa19`, `60f3a22`, [docs/dev/m3-report.md](m3-report.md)

#### 2026-12-23 03:01 — Names gate HG2: 7 proposed rows approved by the user

- **What:** The M3 packages added 7 name rows with status proposed (GLB mesh, build profile settings, Variants, node menu items, preset menu, card preview modes, render node options). The agents did not approve them themselves. The table docs/dev/m3/names-for-approval.md went to the user. The user approved all 7 rows on 2026-12-23. The strict names check (11 of 11) passes after the approval.
- **Why:** Gate HG2 is the user's decision. Option ids such as glb and orbit are stored in project files and cannot change after the merge.
- **Refs:** `c4fdcac`, `b4b5609`, `35df02a`, `8ced94e`, [docs/dev/m3/names-for-approval.md](m3/names-for-approval.md)

#### 2026-12-23 00:20 — Gap rounds 1 and 2: HIG rows, GPU bench flake, Render sheet, card goldens

- **What:** Name targets were added for the new proposed option rows, and open_fixture runs in the sidebar crate again. The gpu bench always reports the longest dispatch (the tracker now starts at zero before the self-test; this fixed a flaky gpu_cli test). Output thumbnails and the viewport selection get context menus, and New Window is tested as a second process (HIG rows 4 and 7). Terrain > Render... opens a new Render sheet instead of a 'Not available yet' toast. card_preview.jsonl checks the graph editor pane against per-tier dark and light goldens.
- **Why:** The verifier rounds left gaps against the definition of done of A11, GP6, N20 and HL19.
- **Refs:** `9d40326`, `0cbde11`, `b40c417`, `56fb442`, `02f04ea`, `19f89be`, `366400c`, [docs/dev/handoff/M3-gaps-r1-b2.md](handoff/M3-gaps-r1-b2.md), [docs/dev/handoff/M3-gaps-r2-b4.md](handoff/M3-gaps-r2-b4.md)

#### 2026-12-22 21:34 — Fixture re-blessed for the new Output parameters

- **What:** tests/fixtures/m2/N01.terrane gets the five new default Output parameters of HL1 and HL10. Every golden of that test stays bit-equal under TERRANE_BLESS=1. No impl_version was raised in M3: every changed node keeps its old results with default settings, and the tests check this bit for bit.
- **Why:** The new Output parameters changed the saved form of the fixture, not its results.
- **Refs:** `582d596`

#### 2026-12-22 20:39 — Render fix and golden re-bless: no seam at the nadir

- **What:** Rays that miss the terrain below the horizon now fade towards the horizon radiance averaged over 64 azimuths. Before, wide views showed a hard vertical seam at the nadir. The golden camera_scene_beauty was re-blessed after review: max change 3.7e-4 of the range 0.21, only in the below-horizon band. The relative neighbour step at the nadir goes from 0.59 to below 0.03.
- **Why:** A fov-120 render of the landforms scene showed the seam. Note: the M3 report says no golden was re-blessed with a changed image; this commit is a small exception.
- **Refs:** `dc76ec5`

#### 2026-12-22 20:38 — Resume experiment reverted: halo-layer difference is not from the request window

- **What:** A change made a resume request the whole block, not only the missing tiles. Measurement after the change showed that a resume after a kill inside a block still differed from an uninterrupted build in the halo layers of the canyon chain, with and without the change. The change was reverted 24 minutes later.
- **Why:** The cause is the history of the engine cache, not the request window. The extra recompute gave no measured gain. The issue stays open for the engine owner (E4).
- **Refs:** `43a8056`, `ab38296`

#### 2026-12-22 20:19 — Verifier round: app fixes

- **What:** A cancelled build can be resumed from the Build tab, and the profile pop-ups stay in step. Undo back to the saved state now clears the unsaved mark: the document compares a content fingerprint, not only edit counters (HIG item 1). The graph frames all nodes whenever the document is replaced, also when the same file opens again after New. region_build waits for the resumed child to exit before it checks Resume.
- **Why:** The A11 handoff showed HIG item 1 failing, and UI scripts showed a stale graph view in tier A.
- **Refs:** `aa99328`, `596ccd6`, `30e668a`, `8281914`, `82108e6`

#### 2026-12-22 19:01 — Verifier round: contract and cross-pack fixes

- **What:** Node notes now survive the graph spec. Pass-through nodes no longer get an Output-adjust group. The stochastic flow walks now read the cancel flag before every source block (before, they ignored cancel for tens of seconds at 4K). One reader of saved build profiles replaces several. CostModel::gpu_ns, added by B2 to frozen part A of the GPU contract without a change-log entry, is now recorded as an additive entry. The graph context menu is split.
- **Why:** Cross-pack and contract checks found rule-5 (cancel) and contract-log gaps that the package agents had missed.
- **Refs:** `1edc0c4`, `f15d09f`, `013b124`, `6185fc4`, `3ba2071`, `4e3ad81`, `29e0530`

#### 2026-12-22 18:04 — Verifier round: build fixes

- **What:** The build refused every Output node with the Tiles layout; the tile-set writer is now wired in, and colour TIFF is written as RGBA8. Output names with '/' or '..' wrote outside the output folder; they are now refused at plan time, with every unwritable output. The disk preflight never refused for a relative output folder that did not exist yet; this is fixed. New CLI tests cover tile sets and refused names. The OBJ disk estimate is now text-based.
- **Why:** The verifier found that real projects could not use the Tiles layout and that a bad name could write files outside the output folder.
- **Refs:** `927e50f`, `79cec0e`, `dce54bc`, [docs/dev/handoff/M3-verify-build.md](handoff/M3-verify-build.md)

#### 2026-12-22 16:31 — Shell polish: Settings, Help, Issues popover, HIG pass (A11)

- **What:** A11 adds the Settings window (Appearance, Performance with GPU adapter, self-test and benchmark, Shortcuts), Help > Node reference and About, the Issues popover, an accessibility label audit and a pass over docs/dev/hig-checklist.md.
- **Why:** The shell must meet the HIG checklist before the release milestones. Two rows (4 and 7) stayed partly open and were closed in gap round 1.
- **Refs:** `dac8969`, [docs/dev/handoff/A11.md](handoff/A11.md)

#### 2026-12-22 13:55 — Export layouts: splat maps, normal maps, adaptive GLB mesh, seed variants, graph spec (HL1, HL10, HL15, HL16)

- **What:** Output gets the layouts Splat RGBA (Unity, Unreal, Godot; weights add up to exactly 255, 65535 or 1) and Normal map (OpenGL or DirectX). HL10 adds an Adaptive mesh layout written as GLB or OBJ, with Max Error and Max Triangles budgets and no cracks between mesh tiles (173,230 triangles at 1024 px with Max Error 1 m). HL15 adds seed variants in one build (--variants N). HL16 adds terrane spec from, validate and make, a compact text form of a graph (docs/dev/graph-spec.md).
- **Why:** Users need game-engine ready files and a way to script graphs. The fixture project tests/fixtures/m2/N01.terrane later gets the five new default Output parameters.
- **Refs:** `7fc75a4`, `c429c56`, `8c148c0`, `b3b919f`, `da7dccd`

#### 2026-12-22 13:05 — Build tab in the app and a build child process (A9)

- **What:** The inspector gets a Build tab: profile editor, area map (whole terrain or a drawn region), resolution and tiling read-out, live plan, progress, tile grid, cancel and resume. The build runs in a child process. The app and the child share one memory budget.
- **Why:** Plan 5 "Build tab": the user must start and watch a build from the app, and the app must stay responsive while it runs.
- **Refs:** `730d5fc`

#### 2026-12-22 11:19 — New nodes and noise kinds (HL3, HL7, HL8, HL9, HL14, HL20, HL21, HL22)

- **What:** New nodes: Point Stamp, Coastline Shaper, Branching Gullies, Switch, Wire Point, Send, Receive, Seamless Tile, Gradient Blend and Cliff Boost. Noise gets the new kinds Dendritic, Gabor, Phasor and Wavelet. ops::laplace gets a Poisson right-hand side for Gradient Blend. Hidden links of Send and Receive count in the cycle check.
- **Why:** Ideas of the clean-room review. Each method comes from the cited papers or is Terrane's own design. For HL7 the licence of the reference shader stays unclear, so the node uses the paper only (docs/research/hl7-licence.md).
- **Refs:** `52dc7c1`, `2a4a98f`, `a94d2fa`, `8a951ad`, `1580791`, `d6010bd`, `361e0c9`, `49198a3`

#### 2026-12-22 10:42 — New erosion, flow and fill methods (HL4, HL5, HL6, HL17)

- **What:** Hydraulic Erosion gets an Uplift input for mountain growth (HL4) and an option for random receivers per iteration (HL5, about +75 % solve time). ops::flow::stochastic adds a Stochastic flow accumulation to Water Bodies and Drainage Metrics (HL6); its source blocks grow with the grid. ops::talus_fill adds a talus-limited fill by fast marching (HL17). Each new option is off by default.
- **Why:** These are ideas L4, L5, L6 and L17 of the clean-room review. A licence check came first for HL6 (geotransport is MIT; only its LICENSE file was read), recorded in docs/research/hl6-licence.md.
- **Refs:** `96648a8`, `15c4f63`, `8f2ec89`, `7f77b7e`, `92837d8`

#### 2026-12-22 09:56 — GPU horizon scan kernel and GPU tools; GPU contract part B frozen (GP5, GP6)

- **What:** GP5 adds the GPU kernel of the horizon scan (Occlusion), the first far-field kernel. It is bit-equal to the CPU on lavapipe (within 1.2e-7 in the handoff). GP6 adds terrane gpu info, selftest and bench, and the user GPU benchmark in tools/gpu-bench/. Part B (kernel side) of docs/gpu-contract.md is now frozen. Measured on lavapipe: about 2100 ns/px (Preview) and 7500 ns/px (Final); CPU 1100 and 4500 ns/px.
- **Why:** The first far-field kernel fixes the kernel side of the GPU contract. The benchmark lets a user with a real GPU send speed figures, because this machine has no GPU.
- **Refs:** `f1d852e`, `2ac9592`, [docs/perf/gpu/README.md](../perf/gpu/README.md)

#### 2026-12-22 09:33 — Node contract: three additive changes; editor polish ideas (HL11, HL12, HL13, HL18, HL2, HL19, HL28)

- **What:** Per-node time shows on cards, in the Node tab and in the Outline (HL11). A histogram shows behind range sliders (HL12). Replace node, Copy and Paste parameters and node notes come in (HL13). An Output-adjust group (pointwise levels, invert, clamp) sits on the first height output (HL18). Per-node presets with built-in Noise presets (HL2). Card previews: Grey, Color ramp, Hillshade, Histogram, Slope and elevation (HL19). A sweep test makes every node type by a drag from a port (HL28). The frozen node contract gets three additive rows through its change log: row 14 hidden links, row 15 the Output-adjust group, row 16 the node note.
- **Why:** Editor ideas of the clean-room review. The contract changes are additive, so every old result and cache key stays bit-equal.
- **Refs:** `321eb9f`, `b0d0c2c`, `4afd3ae`, `845cdc5`, `8c12a04`, `0d60ec2`, `4ded36b`, `4120cb4`, `6bd3555`, [docs/node-contract.md](../node-contract.md)

#### 2026-12-22 08:58 — Light bake, camera render and the new render pack (L2, N20)

- **What:** L2 adds terrane-light: a texture-space light bake (sun with soft shadow, sky through ambient occlusion and bent normals, one or two bounces) and a CPU ray-marching camera render (perspective and orthographic, 1/4/16 samples, haze, fog with light shafts, water, passes, tone mapping). N20 adds the pack render with the nodes Light Bake and Camera View, and the CLI commands terrane render and terrane palette extract.
- **Why:** M3 must give the user rendered pictures of the terrain. The node count goes from 84 in 19 packs to 96 in 20 packs.
- **Refs:** `08b9cea`, `e7e4896`, [docs/nodes/render.md](../nodes/render.md)

#### 2026-12-22 08:29 — Build pipeline: tiled export, planner, driver, journal and CLI (B3, B2, B4)

- **What:** B3 adds io::tiles_out: tile sets with naming presets and shared edges, PNG 8/16, RGBA PNG, WebP, OpenEXR, TIFF and BigTIFF, RAW r16/r32. B2 adds terrane_core::build: seven build profiles, the plan (blocks of at most 4096 px, halo, context, refine levels, backend), the time, memory and disk estimate, the driver with memory budget and cancel, the journal with resume, and the export of every Output node. B4 adds the CLI commands terrane build, plan, bench, convert and cache with --resume, --progress json and GPU flags.
- **Why:** Plan 2.4, 2.5, 2.9 and 2.10 require that a project can be built to files at large sizes, with a safe disk preflight and a resume after a stop.
- **Refs:** `fc382d5`, `901845a`, `116367b`, `c5a0c53`, [docs/dev/handoff/B2.md](handoff/B2.md)

#### 2026-12-22 07:55 — M3 becomes the active milestone (PR #6)

- **What:** The plan update marks M2.5 as built and merged and makes M3 active. The branch claude/m3-build starts from main at this merge.
- **Why:** M2.5 was merged by PR #5. M3 adds the build pipeline, rendering and the HL ideas of the clean-room review (plan section 11, change of 2026-12-20).
- **Refs:** `5d39d8a`, [PR #6](https://github.com/kosbrown/terrane/pull/6)

### Problems and fixes

- Tiles layout refused by every build, colour TIFF missing, names with '/' or '..' wrote outside the output folder, and disk preflight skipped for relative folders: fixed in 927e50f.
- Stochastic flow walks ignored cancel for tens of seconds at 4K: fixed in 013b124.
- CostModel::gpu_ns was added to frozen GPU contract part A without a change-log entry: recorded in 3ba2071.
- Undo back to the saved state kept the unsaved mark (HIG item 1): fixed with a content fingerprint in 30e668a.
- Graph view stayed stale when the same file opened again after New: fixed in 82108e6.
- Seam at the nadir in wide camera renders: fixed in dc76ec5, golden camera_scene_beauty re-blessed (max change 3.7e-4 of the range).
- Resume after a kill inside a block differed from an uninterrupted build: whole-block request tried in 43a8056 and reverted in ab38296 because it did not help; root cause is the engine cache history (still open).
- Flaky gpu bench test with an empty longest dispatch: tracker seeded at zero in b40c417.
- Race in the habitat Add row inspector test against the node-time row: fixed in da7fa19.
- Terrain > Render... showed 'Not available yet': Render sheet added in 02f04ea.

### Open items at the end of the milestone

- The real alpine chain does not build at 4096 px and above on the 15 GB machine; peak RSS goes above the memory budget because node prepare memory and the store RAM cache are not charged (B2, E4).
- The build time estimate is 2x to 25x too low; declared ns_per_px values must be measured again (B2, node owners).
- A resumed canyon build is not bit-equal in world-border tiles of layers below a Halo node (engine cache history); Step Terraces differs tiled against direct near the world border by up to 3.0 m (E4, N06, B2).
- GPU items need a real GPU: speed of the horizon kernel, a GPU build from the app, the stream-mask CPU/GPU comparison, the GP6 calibration path.
- OpenEXR and WebP single files are encoded whole in memory (a 16K colour EXR needs about 12 GiB) (B3).
- Sky light in the light bake is weak (about 3 % of direct) and vertical cliffs show stretched texels (L2).
- viewport_presets_golden still fails in tiers A and B (old goldens with box side walls, known since M2.5).
- Rule 5 and rule 11 tests fail under heavy machine load (Noise octave fade, Mask Regions); they pass alone (E1).
- The licence of the HL7 reference shader stays unconfirmed; the node uses the paper only.

## M2 and M2.5: Node packs and refinements

**Status:** Merged. **Dates:** 2026-12-19 05:46 to 2026-12-22 07:55 (UTC).

M2 added the real node packs. The app and the CLI now register 74 nodes in 19 packs. M2 also added the first three GPU kernels, the viewport renderer features, the viewport tools and the colour library. Verify and gap rounds found and fixed memory, cancel and erosion defects before the final check. M2 merged as PR #4 on 2026-12-20. M2.5 then built the approved ideas of a clean-room review: 10 new nodes (84 in total), new options, two app fixes and a name gate. A clean-code pass followed with no result change. The user approved the new names, and M2.5 merged as PR #5 on 2026-12-22.

### Entries

#### 2026-12-22 05:46 — Merge M2.5 (PR #5) and plan update (PR #6)

- **What:** PR #5 merged at 05:46 UTC as 5dcad3b. README and the M2.5 report header now say built and merged. PR #6 merged at 07:55 UTC as 5d39d8a: the plan marks M2.5 as merged and M3 as active.
- **Why:** Closes M2.5 and starts M3 (builds and export).
- **Refs:** `5dcad3b`, [PR #5](https://github.com/kosbrown/terrane/pull/5), `1af03f1`, `b9c366b`, `79b4719`, `5d39d8a`, [PR #6](https://github.com/kosbrown/terrane/pull/6)

#### 2026-12-21 20:16 — Gate HG2 open: user approved the M2.5 names

- **What:** All 47 rows of the HG2 table changed from proposed to approved. The strict names check passes 10 of 10.
- **Why:** Type ids are stored in project files and cannot change after the merge, so the user approves them first.
- **Refs:** `81beac1`, [docs/dev/m25/names-for-approval.md](m25/names-for-approval.md)

#### 2026-12-21 06:10 — Clean-code pass with no result change

- **What:** Six read-only agents found 211 items in six areas. Area agents then made 76 refactor commits: functions over 120 lines fell from 71 to 25, functions over 60 lines from 261 to 221. The longest function fell from 423 to 234 lines. An adversarial review found 12 items, and one commit fixed all of them. No golden was blessed and no impl_version was raised. Report: docs/dev/cleanup-report.md.
- **Why:** User request: make sure the code is clean and easy to read. Hard rule: a refactor never changes results.
- **Refs:** `a720522`, `d5f4f4e`, `32f960e`, [docs/dev/cleanup-report.md](cleanup-report.md)

#### 2026-12-21 05:55 — M2.5 final check

- **What:** cargo xtask ci --all: 2546 passed, 0 failed, 30 ignored, 7959 s (274 more than M2). Full-tier conformance of the six changed packs: 30 of 30 pass (5489 s). Rule 12 of the noise kernel on lavapipe: 3 of 3 pass, worst difference 6.1e-4 m on 4096 m. Two incidents: the disk was full when CI started (agent cleaned stale build files, then ran CI again from the start); one Noise octave-fade test missed the 100 ms cancel bound (190 ms) at a machine load of about 11 on 4 cores, and passed 3 times alone. No code defect was found. Report: docs/dev/m25-report.md.
- **Why:** Exit check of M2.5 before the name gate and the merge.
- **Refs:** `bddd828`, `1674db5`, [docs/dev/m25-report.md](m25-report.md)

#### 2026-12-21 02:14 — M2.5 gap rounds: tests and new goldens

- **What:** The strict names check now sees class and bracketed option names. A test shows the Curvature impl_version 2 change. A test checks that the erosion stream mask is bit-equal for CPU and forced GPU (lavapipe). The Move tool moves the Water Bodies flood point. The status bar shows the graph notice. New goldens: Noise kinds, Exact edge and Octave fade, Coastal Fetch, Water Bodies flood options and hillshades.
- **Why:** Gap fixers closed definition-of-done items that the build and verify rounds left open.
- **Refs:** `f5aa899`, `79ac24e`, `03eb896`, `d2578ce`, `cf4b3e5`, `6214308`, `edb5b20`, `020f661`

#### 2026-12-20 23:27 — Class colours and Topographic display mode

- **What:** Class outputs of Landform Classes and Map Clusters now show one fixed colour per class. Inspector thumbnails use the default display of each data map. A new Topographic display mode shows soft height tints, brown contours (every fifth line darker), a light hillshade and pale blue below sea level. Flat 2D gets a Map look option. The colours are shared with Map Sheet in terrane_color::topographic; Map Sheet output does not change. A review round fixed contour breaks at level seams and line widths in software mode. All older renderer goldens still match.
- **Why:** User requests during the M2.5 check. Class maps showed as grey relief.
- **Refs:** `d60f61b`, `a19dbd0`, `fc57f5a`

#### 2026-12-20 21:21 — M2.5 verify rounds: Curvature stencil, cancel checks, CI no-fail-fast

- **What:** Curvature and Feature Select now sample at sigma/8 above 16 px of smoothing (bowl error 33 % to 1.3 %); results below that are bit-identical. Curvature goes to impl_version 2. Path Roughen Meander checks cancel after each bend. App fixes: dropdowns open on click, captions not covered, fixture cards no longer overlap. A cross-pack check compared all M2 fixture outputs with the M2 merge build: only the Water Bodies flow changed, as HR8 intends. CI test steps now run with --no-fail-fast.
- **Why:** At fine pixels the f32 rounding of the blur made salt-and-pepper masks. A load-dependent speed failure in one crate stopped CI before 30 other crates ran their tests.
- **Refs:** `b65b2c0`, `f0a94e4`, `6e9beca`, `6efb782`, `d5cb506`, `524781e`

#### 2026-12-20 19:42 — HR8: adaptive MFD exponent; impl_version raises and re-blessed goldens

- **What:** ops::flow gets MfdExponent (Fixed, Adaptive). Water Bodies, Pigment Transport and Drainage Metrics get the parameter Flow spread, with Adaptive as default. Water Bodies and Pigment Transport go from impl_version 1 to 2; Drainage Metrics starts at 2. The team re-blessed the Drainage Metrics wetness goldens after a check that Fixed is bit-equal to the old goldens. MFD accumulate at 1024 px: 119 ms Adaptive against 118 ms Fixed (4 threads).
- **Why:** The adaptive exponent gives a better flow spread. Fixed keeps the old result for old projects.
- **Refs:** `1d9f800`

#### 2026-12-20 13:21 — HR2-HR14: ten new nodes and new options

- **What:** New nodes: Frequency Bands, Mask Morphology, Mask Regions, Coastal Fetch, Landform Classes, Terrain Metrics, Drainage Metrics, Map Clusters, Feature Select, Path Roughen (84 nodes in total). New options: hillslope creep, bedrock and outlets in Hydraulic Erosion; flood tools in Water Bodies (new kernel ops::laplace); Noise kinds Damped ridged, Damped turbulence, Exponential and Exact edge; opt-in octave fade; Curvature scales; five new Landform kinds. The team blessed goldens before the Curvature and Water Bodies options changed them. Measured: octave fade 193 to 41 ns/px (16 octaves); Coastal Fetch 4894 ns/px on 1 thread; Hydraulic Erosion with creep about 22 s against 16 s.
- **Why:** These packages build the approved review ideas R2-R14. Defaults keep the old bits, so Noise, Hydraulic Erosion and Landform keep their impl_version.
- **Refs:** `d43fac9`, `ce9865b`, `3f2fbaf`, `00a49c2`, `d146027`, `7a26876`, `44abe6f`, `412adf9`, `53622b0`, `45ffd5c`, `4a753f5`, `dc1c41c`, `be316d4`, `59d1b07`

#### 2026-12-20 12:57 — HA1 and HA2: water with the height view, readable frame all

- **What:** HA1: with View > Water on, the height view of Water Bodies or River Channel also shows its water. The engine runs the node once per rung and returns both outputs. The View tab names the source. HA2: Frame all never zooms below 50 %, where titles are drawn. A larger graph centres on the viewed node, and the status bar shows a notice. Ctrl +/-/0 zoom the canvas.
- **Why:** These close two known issues of the M2 report: water showed only when water_depth itself was viewed, and frame all zoomed to 28-41 % where titles were hidden.
- **Refs:** `ee28c95`, `4dbcdf8`

#### 2026-12-20 12:16 — Plan: new milestone M2.5, name gate and clean-code rules

- **What:** The plan now records the status of each work package and has a new milestone M2.5 (HG2, HR2-HR14, HA1, HA2), plus later packages HL1-HL31 for M3-M5. The user approved all review ideas on 2026-12-20. HG2 added proposed names to docs/names.md and a strict check (TERRANE_NAMES_STRICT=1) that fails while a used name is only proposed. The agent rules got a section on clean, readable code (user request).
- **Why:** The user paused after M2 to choose ideas from the review and to adjust the plan before M3.
- **Refs:** `9402293`, `47934e2`, `92e1f4d`, `107c0a7`

#### 2026-12-20 04:27 — River Channel seam fix; merge M2 (PR #4)

- **What:** River Channel now blends the floodplain level and width over all near axis segments (soft minimum, new helper SegmentGrid::within in ops::sdf). River Channel goes to impl_version 2. A clean-room research note on an external terrain tool was added (ideas only, no code or text). PR #4 merged at 04:28 UTC as 47b611b.
- **Why:** The values came from the single nearest segment and jumped on the inner side of bends. This made dark blocky marks along the floodplain edge.
- **Refs:** `3144204`, `e3e774b`, `47b611b`, [PR #4](https://github.com/kosbrown/terrane/pull/4)

#### 2026-12-20 02:05 — M2 final check

- **What:** cargo xtask ci --all: 2272 passed, 0 failed, 17 ignored, 7006 s (807 more tests than at M1 exit). Full-tier conformance: 19 of 19 packs and 74 of 74 nodes pass rules 1-11 (7009 s). Rule 12 on lavapipe: 3 of 3 kernels pass. The check found one stale test: the CLI test expected 32 trial nodes, but the CLI also registers the real packs. The doc tests failed once because a concurrent build removed files in the shared target directory; a second run passed. Report: docs/dev/m2-report.md.
- **Why:** Exit check of M2 before the merge.
- **Refs:** `8788327`, `fc371bc`, [docs/dev/m2-report.md](m2-report.md)

#### 2026-12-19 21:29 — M2 gap rounds: contract row 13, cost model install, erosion cancel

- **What:** Surface Style Expand now replaces its node and rewires it, through an additive node contract row 13 (ActionCtx::target). The app and the CLI now install the measured cost model from a stored calibration. The viewport shows standard outputs with their default display. Rock presets show in the Nodes tab. Erosion nodes now check the cancel flag between their long steps; a new test cancels each erosion node at 20 points.
- **Why:** Gap fixers closed items that the verify rounds left open. Rule 5 (return within 100 ms after cancel) of Cut Deepen failed under load: one step without a cancel check took up to 185 ms.
- **Refs:** `e8659e9`, `b8776b6`, `c8ef91a`, `7146143`

#### 2026-12-19 17:50 — M2 verify round: contract fixes and contract probe

- **What:** An input region larger than the memory budget now fails its step with NodeError::OutOfBudget. Before, the allocation stopped the whole process. Deposit Smooth now limits its pyramid margin to 4096 px (it was 4.3 GB at the far corner of a 256K grid). Results below the limit do not change; Deposit Smooth and Surface Style go to impl_version 2. tests/names.rs checks each label, type id and option name against docs/names.md. tests/contract_probe.rs runs each node in another world (negative coordinates, other seed, other sea level) and checks determinism and direct-against-tiled equality. The probe is an ignored long test.
- **Why:** Nodes that read a fixed distance in metres at a very fine pixel size planned regions of several GB.
- **Refs:** `d399c71`, `5d475dd`, `0615796`

#### 2026-12-19 16:10 — M2 verify round: terrain fixes (memory and erosion)

- **What:** Import with Edge = Cut now continues the image into the margin outside the world (Import impl_version 2). Before, Hydraulic Erosion eroded the cliff in the margin and lowered each world border by 300-450 m. The droplet passes of Hydraulic Erosion, Debris Settle and Rill Lines now run band by band with bit-identical sums: peak memory at 2048 px fell from 3.45 GB to 1.41 GB, and a 4096 px request no longer gets killed above 6.7 GB. The Hydraulic Erosion flow mask now uses linear upsampling, because the cubic B-spline flattened one-pixel channels (stream cells kept at 4x S: 19 % to 71 %). Hydraulic Erosion and Cut Deepen go to impl_version 2. The verifier also added chain fixtures and a chain render harness.
- **Why:** Long chains at high resolution showed wrong borders, OOM kills and lost streams.
- **Refs:** `d7949b0`, `c98925c`, `b82cc34`, `21f88e6`

#### 2026-12-19 15:33 — M2 verify round: app fixes

- **What:** The app verifier fixed five defects: pack categories now match without regard to case; the inspector fits in the window with the real packs; a new table row starts from the column defaults; the app runs the GPU kernel self-test; a cached result keeps its node's warnings.
- **Why:** The real packs showed app defects that the trial nodes did not show.
- **Refs:** `c64878a`, `85211fc`, `15d89e2`, `f15aa3e`, `eb74bf0`

#### 2026-12-19 14:08 — A10 colour library and A8 viewport tools

- **What:** A10: the Colors tab shows 2,534 built-in palettes and the user's palettes, with search, tag chips, Palettes/Gradients/Swatches views, Find Similar, a Palette Editor, New from Image, and drag to nodes. A8: Move gizmo, Path tool with terrain snap, Paint tool with ray-cast strokes, Region tool, reference overlay and Variations sheet. Each gesture is one undo step. UI scripts color_library, spline_edit, paint_mask and transform_gizmo pass in tiers A and B.
- **Why:** The packs need real editing tools and a real colour source in the app.
- **Refs:** `a7d0176`, `f3fa3a7`

#### 2026-12-19 14:07 — Viewport: terrain as a surface without box side walls; goldens re-blessed

- **What:** The outer skirt of the CDLOD mesh now stays on the surface (on_terrain_edge in terrain.wgsl). Interior skirts do not change, so no cracks show. The team re-blessed the viewport goldens of terrane-view (v1, v2) and the 22 camera goldens of terrane-app. The only change is the outer edge.
- **Why:** User request. The terrain looked like a box with side walls.
- **Refs:** `d30437f`

#### 2026-12-19 09:40 — GP3, GP4a, GP4b: first GPU kernels; node contract row 12

- **What:** GP3 ports Noise to WGSL with fixed-point steps. GP4a adds a blur kernel that is bit-equal to the CPU on lavapipe. GP4b runs the Thermal Erosion tile phase on the GPU with exact mass. All three pass rule 12 (GPU against CPU) on lavapipe: noise worst difference 9.8e-4 m on a 4096 m scale, blur 0, thermal 2.4e-4 m. GP4b added an additive row 12 to the node contract (SimState::field, EvalCtx::global_field). GP4b also fixed unbounded weathering in the CPU erosion kernel: Thermal Erosion and Talus Apron go to impl_version 2.
- **Why:** The CPU result is the bit-exact reference for every GPU kernel. GPU contract part B stays DRAFT until GP5 (Occlusion) merges in M3. No GPU speed claim is made, because lavapipe runs on the same CPU cores.
- **Refs:** `e48be7e`, `65406f1`, `9f6e8de`

#### 2026-12-19 06:52 — V2: viewport renderer features

- **What:** The viewport got a water pass (Beer-Lambert, Fresnel, ripples), point discs with stable decimation and 2M/200k limits, mask and contour overlays, display modes (LOD wireframe, Flat 2D with tiling preview), gizmo lines, a mesh proxy and a draped reference image. 19 new lavapipe goldens.
- **Why:** The packs make water, points, paths and masks. The viewport must show them. The gap round on 2026-12-19 wired V2 into the app (View tab).
- **Refs:** `21a0b2b`, `c8ef91a`

#### 2026-12-19 06:14 — N01-N19: 19 node packs, 74 nodes

- **What:** Agents built the 19 packs between 06:14 and 15:17: basic, landform, path, route, paint, surface, rock, compose, import, form3d, erosion, water, aeolian, ice, life, datamaps, color, weather and carto. Each node has help text, a help line for each parameter, and a user page in docs/nodes/<pack>.md. Pack life took three commits: the second commit added conformance fixes (primary pairs for the plant nodes, a density test, cancel checks in Mask Split). Pack ice was first on the cut list, but the team delivered it in the reduced v1 form (shallow ice on a 256-512 grid; Halfar test within 0.06 %).
- **Why:** M2 replaces the trial pack with real nodes. The packs use only the frozen node contract. The trial pack stays for tests behind the trial-nodes feature.
- **Refs:** `6dc145b`, `4099349`, `4f467d2`, `1bdfde3`

#### 2026-12-19 05:46 — GP2: GPU self-test, calibration and measured cost model

- **What:** Each attached GPU kernel runs a self-test against its CPU node on a 256 px probe. The app keeps the result per adapter, driver and kernel version. A calibration step measures rates, fixed cost, ns/px and strip height. A MeasuredCost model is now behind CostModel. A kernel with a wrong constant fails the self-test and the app does not use it.
- **Why:** The engine must choose CPU or GPU from measured data, not from a guess. Lavapipe is a software driver, so the team never reports it as a speed measurement.
- **Refs:** `bbaf592`

### Problems and fixes

- Import Cut dropped to Low in the margin outside the world; Hydraulic Erosion then lowered each world border by 300-450 m. Fix: Cut reads the nearest border point, Import impl_version 2 (d7949b0).
- Droplet passes kept contribution lists for the whole region (about 0.8 KB/px); 4096 px requests were OOM-killed above 6.7 GB. Fix: band-by-band passes, bit-identical, peak 1.41 GB at 2048 px (c98925c).
- Hydraulic Erosion flow mask lost one-pixel streams above S because of cubic B-spline upsampling. Fix: linear upsampling, impl_version 2 for Hydraulic Erosion and Cut Deepen (b82cc34).
- Large input regions aborted the process on allocation. Fix: NodeError::OutOfBudget (d399c71); Deposit Smooth margin capped at 4096 px, impl_version 2 (5d475dd).
- Unbounded weathering in the CPU erosion kernel. Fix in GP4b: Thermal Erosion and Talus Apron impl_version 2 (9f6e8de).
- Flaky rule 5 (cancel within 100 ms) in erosion nodes under load. Fix: cancel checks between long steps (7146143). A load-dependent rule 5 miss (190 ms) of Noise octave fade remained a known issue in the M2.5 final check.
- River Channel dark blocky marks on the inner side of bends. Fix: soft minimum over near segments, impl_version 2 (3144204).
- Curvature and Feature Select masks were salt-and-pepper noise at fine pixels with wide smoothing. Fix: sigma/8 stencil above 16 px, Curvature impl_version 2 (b65b2c0).
- CI stopped at the first failing test binary and left 30 crates untested. Fix: --no-fail-fast (d5cb506).
- Agent environment: a concurrent build removed files in the shared target directory during M2 doc tests (rerun passed); the disk was full at the start of the M2.5 CI run (stale build files deleted, CI rerun) (fc371bc, bddd828).

### Open items at the end of the milestone

- GPU contract part B stays DRAFT until GP5 (Occlusion kernel) merges in M3.
- Only lavapipe tested the GPU kernels; a self-test on a real GPU is still needed.
- Memory: tiled 4608 px evaluations of the alpine chain peak at 6-12 GB (Water Bodies, Coastal Fetch, Mask Regions, Palette).
- Hydraulic Erosion with sim_res 0 solves at S 4096 even for a 1024 px request; creep roughly triples the cost.
- Engine coarse path upsamples with unclamped Catmull-Rom, so masks overshoot 0..1.
- Straight 45-degree and axis-parallel lines on filled flats in flow and erosion results.
- Rule 5 cancel-latency tests are sensitive to machine load.
- tests/ui/viewport_presets_golden.jsonl fails in tiers A and B: old goldens still have box side walls.
- The M2.5 report header says merge date 2026-12-21, but PR #5 merged at 2026-12-22 05:46 UTC. The plan update 79b4719 changed the report name in plan.json from docs/dev/m2.5-report.md to docs/dev/m25-report.md.
- The lead must still review the golden hillshades of the new M2.5 tests and accept the documented deviations (HR7 fade range, HR13 Curvature impl_version 2, HR6 Scale parameter, HA2 Ctrl - behaviour).

## M1: App shell

**Status:** Merged. **Dates:** 2026-12-19 00:33 to 2026-12-19 05:30 (UTC).

M1 built the app shell on top of the M0 foundation. The app opens a document, edits it with undo, evaluates it in the background and shows it in a 3D viewport. The work added the UI kit, the app core with automation, five panels, the wgpu terrain renderer, the light kernels and the robustness part of the GPU runtime. Three verify rounds and two gaps rounds found and fixed defects in the viewport, the threads and the app. The final check ran cargo xtask ci --all with 1465 tests passed, 0 failed, and 28 of 28 UI script runs passed. The node contract and GPU contract part A did not change. PR #3 merged the branch on 2026-12-19.

### Entries

#### 2026-12-19 05:30 — Merge of PR #3: M1 app shell

- **What:** PR #3 merged branch claude/terrane-app-shell into the main line with merge commit 6d5d571. It came after PR #2 (Close M0, merge commit e4dd54b).
- **Why:** M1 was complete and green.
- **Refs:** [PR #3](https://github.com/kosbrown/terrane/pull/3), `6d5d571`, [PR #2](https://github.com/kosbrown/terrane/pull/2), `e4dd54b`

#### 2026-12-19 05:26 — M1 report: final test results

- **What:** cargo xtask ci --all (quick tier, all 44 crates): 1465 passed, 0 failed, 0 ignored, 806 s. That is 564 more tests than the M0 exit check (901). UI scripts: 28 of 28 runs ok (14 scripts in tiers A and B). App tests with trial nodes: 54 passed, including 22 camera goldens. The node contract and GPU contract part A stayed frozen. Additive API: PreviewEvent::Tile, ViewRenderer::set_terrain_page_texels, Engine::with_pool / pool_for.
- **Why:** The report records the exit state of M1 and the known issues for later milestones.
- **Refs:** `025141e`, [docs/dev/m1-report.md](m1-report.md), [docs/dev/m1/m1-final-main.png](m1/m1-final-main.png)

#### 2026-12-19 05:20 — Final check: node library list shrank every frame

- **What:** The node library list measured the room for the help card from the side panel's min_rect, which fills the panel's height. The list lost a few points per frame until it showed about one row. It is now measured from the cursor. Test the_library_list_keeps_its_height_over_many_frames (24 rows before and after 300 frames; it was 24, then 2).
- **Why:** The first main-window screenshot of the final check showed the defect.
- **Refs:** `c06f750`, [docs/dev/m1-report.md](m1-report.md)

#### 2026-12-19 04:45 — Gaps round 2: prefs at start-up, preview generations, fresh prefs per script

- **What:** Appearance prefs (theme, UI scale, Reduce motion, Increase contrast) apply from the first frame. A new resolution cap started a new PreviewSession whose generations counted from 1 again, so the viewport stayed busy after an edit during an 8K fill. EngineBridge now offsets each session's generations so they only grow. The UI harness gives every script run its own XDG folders.
- **Why:** Generations that go back break the viewport's ordering of results. Shared prefs made script runs depend on each other.
- **Refs:** `f9fdae0`, `c7d2277`, `e4d4e7b`, [docs/dev/handoff/M1-gaps-r2-b1.md](handoff/M1-gaps-r2-b1.md)

#### 2026-12-19 04:22 — Gaps round 1: splash, inspector View tab, command-line options, viewport goldens

- **What:** A start-up splash shows before the Welcome sheet. The inspector got its View tab. New options: --template, --fixtures, --config-dir, --preview-res, --log-json. The script language got a golden condition (at most 1 % of pixels may differ by more than 12; TERRANE_BLESS=1 writes the golden). viewport_presets_golden checks 22 camera goldens per tier on lavapipe.
- **Why:** Goldens catch changes in the viewport image that unit tests cannot see.
- **Refs:** `7f7006b`, `bf93aa0`, `86ac515`, [docs/dev/handoff/M1-gaps-r1-b2.md](handoff/M1-gaps-r1-b2.md)

#### 2026-12-19 04:05 — Gaps round 1: tooltips, disabled shortcuts, robust tests, software budget

- **What:** Tooltips show after 600 ms. A shortcut of a disabled action does nothing. GP1b robustness tests hold one lock, so they pass under the parallel cargo test. The software viewport now takes its triangle budget from A0's measurement of the 150k-triangle scene (once per adapter and process). TERRANE_SOFTWARE_FRAME_MS pins the frame time; the UI harness pins 35 ms so screenshots do not depend on machine speed.
- **Why:** These items were in the plan but not yet done or not yet connected.
- **Refs:** `eb2118c`, `ae70a39`, `8686bd6`, `c24a7e5`, [docs/dev/handoff/M1-gaps-r1-b1.md](handoff/M1-gaps-r1-b1.md)

#### 2026-12-19 03:46 — Verify viewport: UI-thread work bounded when a rung arrives

- **What:** Measured on lavapipe with a 4096 rung: applying the scene took 212 ms on the UI thread and each frame's page uploads took 200-250 ms. Pages are now cut in the prepare job and uploaded as texels through the new additive ViewRenderer::set_terrain_page_texels. Height and colour pages share a per-frame texel budget. After the fix: apply 0.2 ms, uploads 13-45 ms per frame. Perspective Frame and the presets now fill the view.
- **Why:** Large rungs froze the UI. The thread rules say the UI thread must stay responsive.
- **Refs:** `d40fc38`, `2e8bf9a`

#### 2026-12-19 03:33 — Verify app and look: input, save and visual fixes

- **What:** Escape that ends text editing no longer clears the selection. Ctrl+digit no longer also turns the camera. Ctrl+A in a text field selects the text, not all nodes. A failed Save As no longer renames the document. The offscreen host draws a box for a missing glyph; before, CJK or emoji text aborted the app. Look fixes: key caps, status bar hints, template card names, compass needle, light-theme captions, and a document opens on terrain, not on a path sink. An end-to-end UI script of the first-use flow was added.
- **Why:** The verify round tested the app as a user and found these defects.
- **Refs:** `a7eae38`, `ea9cf72`, `e333efc`, `bccdabc`, `20b2d1c`, `c4e0dcf`, `40c8ed4`, [docs/dev/handoff/M1-verify-app.md](handoff/M1-verify-app.md)

#### 2026-12-19 03:32 — Verify threads-gpu: app threads follow the plan

- **What:** terrane-app now starts the rayon global pool (1 thread, terrane-global) first. --threads, TERRANE_THREADS and --compute were ignored before; now the engine bridge uses them. Viewport jobs run on the engine's own pool, not on a second terrane-eval pool. The compute chip now shows CPU when GPU compute is not in use. A bridge preview determinism test was added.
- **Why:** The verify round found extra thread pools and command-line options that did nothing.
- **Refs:** `d889b53`, `d10b7ab`, `83f1e7b`, [docs/dev/handoff/M1-verify-threads-gpu.md](handoff/M1-verify-threads-gpu.md)

#### 2026-12-19 03:30 — Verify viewport: soft-shadow penumbra and stuck tiled fills

- **What:** The sun sweep interpolated the two shadow heights, so most of the penumbra came out nearly black (0.06 where 0.32 is correct). It now uses the elevation of the dominant occluders. In the render bridge, an edit during a tiled fill left the viewport busy forever ('Tiles 0 of 4'). A newer request now ends the fill. Stale light maps from the seed terrain are dropped with a scene serial. A cancelled preview no longer leaves a node in Computing. A UI script for an edit during the 8K fill was added.
- **Why:** The verify round found wrong shadows and a viewport that stayed busy after an edit.
- **Refs:** `dc9a2db`, `622afbf`, `6e2ad8d`, `f6c7d03`, [docs/dev/handoff/M1-verify-viewport.md](handoff/M1-verify-viewport.md)

#### 2026-12-19 02:40 — A3 to A7: graph, stack, inspector, sidebar and viewport panels

- **What:** A3 graph panel: node cards, wires, ports in data-kind colours, zoom 25-200 %, box select, snap, quick add, frames, delete with auto-bridge. A4 stack panel: column cards, drag reorder with a type check, bypass, side-input chips. A5 inspector: one widget per ParamKind, output thumbnails, Node / Build / View tabs. A6 sidebar, toolbar, status bar and Welcome sheet. A7 viewport panel and render bridge: camera control, 10 presets, compass, picking, and terrain pages built in jobs. A7 added PreviewEvent::Tile to terrane-core (additive).
- **Why:** These panels complete the Main mockup layout. They show the trial pack nodes until the real packs arrive in M2.
- **Refs:** `b79cdcf`, `0857c27`, `49ff945`, `893a6de`, `68231c3`

#### 2026-12-19 01:53 — Q1a-light: light kernel baseline

- **What:** terrane-bench times 9 terrane-light kernels at 1, 2 and 4 threads. The baseline in docs/perf/m0 was recorded again with these rows. Example numbers (dev profile, shared machine): max pyramid 1024^2 5.8 ms at 1 thread and 2.6 ms at 4 threads; sun sweep 1024^2 101 ms and 26 ms; horizon Preview 512^2 485 ms and 133 ms.
- **Why:** Later changes to the light kernels need a reference for speed.
- **Refs:** `881deb7`, [docs/perf/m0/baseline.md](../perf/m0/baseline.md), [docs/dev/handoff/L1.md](handoff/L1.md)

#### 2026-12-19 01:42 — A1 and A2: state, undo, engine bridge and automation

- **What:** A1 added AppState, actions, edits, the undo history, the keymap, menus, the command palette and the engine bridge. Panels change the document only through edits. The UI thread never waits for evaluation. A2 added the script runner: --script file.jsonl with steps such as action, click, drag, key, type, wait, screenshot, dump_ui and assert. A failed step writes failure.png and failure.json and exits 1.
- **Why:** Undo needs one path for all changes. Scripts let agents test the real UI.
- **Refs:** `8c99093`, `360a1f2`, [docs/dev/handoff/A1.md](handoff/A1.md), [docs/dev/handoff/A2.md](handoff/A2.md)

#### 2026-12-19 01:37 — GP1b: GPU runtime robustness part

- **What:** terrane-gpu got a size-class buffer pool with LRU inside the GPU budget, RAM charging of staging pools, a Vulkan heap query, a watchdog that bounds every wait, one device re-creation after a loss (switch-off on the second loss) and device-level fault injection. Tests are in tests/robust.rs on lavapipe.
- **Why:** The app must survive GPU faults and device loss without a hang.
- **Refs:** `ab2b509`, [docs/dev/handoff/GP1b.md](handoff/GP1b.md)

#### 2026-12-19 01:14 — A0: app hosts and the Panel trait

- **What:** AppCore::ui with the Panel, AppCtx and GpuHandles types and a three-column shell. Two hosts share one offscreen viewport texture: the eframe window (tier B) and the kittest host (--offscreen, tier A). Also added: screenshot, dump-ui, AccessKit capture, an in-app file browser, a compute executor on its own device, autosave and a banner on device loss. A0 measured a 150k-triangle scene at 800x500 on software Vulkan: median 32-37 ms per frame, so 150k triangles is the software budget.
- **Why:** One AppCore in two hosts lets the same UI scripts run offscreen and in a real window.
- **Refs:** `f2c29e2`, [docs/dev/handoff/A0.md](handoff/A0.md)

#### 2026-12-19 01:02 — V1: viewport renderer core

- **What:** New crate terrane-view. It renders CDLOD terrain with an instanced 65x65 grid, morphing and skirts. Pages are R32Float array textures with 2-texel gutters. Lighting uses sun, hemisphere, light maps, sky table and height fog. The orbit camera has orthographic (Isometric is the default) and perspective projection. Software mode has caps (no MSAA, 30 fps cap). Goldens and a page-boundary test run on lavapipe. Measured on lavapipe: 139,264 triangles at 800x500 took a median of 62 ms per frame.
- **Why:** The app needs a 3D view that also works without a hardware GPU.
- **Refs:** `1b442f7`, [docs/dev/handoff/V1.md](handoff/V1.md)

#### 2026-12-19 00:45 — K1 and K2: UI kit base and editors

- **What:** New crate terrane-ui-kit. It has dark and light tokens, the theme, bundled fonts, Lucide icons, a hit registry and 16 base widgets. K2 added 6 editors: colour well, curve, gradient, dial, layer list and table.
- **Why:** All panels use one widget set, so the app has one look.
- **Refs:** `a609aaf`, `79a9287`, [docs/dev/handoff/K1.md](handoff/K1.md)

#### 2026-12-19 00:33 — L1: light kernels

- **What:** New crate terrane-light. It contains a max pyramid, a horizon scan (half resolution, depth-aware blur, coarse far field), a two-limb sun sweep with soft shadows, the sun position, a sky table with closed-form aerial perspective, and CPU picking. Tiled results equal the direct result bit for bit at the same context resolution.
- **Why:** The viewport needs AO, shadow and sky data before real terrain nodes exist.
- **Refs:** `86b5552`, [docs/dev/handoff/L1.md](handoff/L1.md)

### Problems and fixes

- Soft-shadow penumbra nearly black (0.06 instead of 0.32) because the sun sweep interpolated shadow heights; fixed with the dominant-occluder elevation (dc9a2db).
- Viewport stuck busy ('Tiles 0 of 4') after an edit during a tiled fill; stale light maps kept; fixed in the render bridge (622afbf, 6e2ad8d).
- UI thread froze 200-250 ms per frame on 4096 rungs; page cutting moved to jobs and uploads put under a texel budget (d40fc38).
- Preview generations restarted at 1 on a new PreviewSession, so the viewport ignored new results; EngineBridge offsets generations (c7d2277).
- Offscreen host panicked on CJK or emoji text (kittest MissingGlyphPolicy::Panic); now draws a box (20b2d1c).
- A failed Save As renamed the document (bccdabc).
- --threads, TERRANE_THREADS and --compute were ignored and a second eval pool was created (d889b53).
- Node library list shrank every frame to one row; found in the final check (c06f750).

### Open items at the end of the milestone

- App WgpuExecutor has no set_ram_budget, set_lost_callback or evaluation pool (A0 with GP2).
- Light maps are converted to R8 on the UI thread: 38-57 ms per sun change at a 4096 rung (V1 / A7).
- No crack test of CDLOD without skirts (V1).
- Viewport and UI-script goldens are lavapipe images; hardware needs its own (A7).
- cargo xtask ci does not run the UI scripts or the trial-nodes app tests (E0a).
- Real device loss on hardware not tested (A0, GP1b).
- No CJK or emoji font; such text draws as boxes (K1).

## M0: Foundation

**Status:** Merged. **Dates:** 2026-12-17 21:41 to 2026-12-19 05:24 (UTC).

M0 built the foundation of Terrane: the Rust workspace, the terrane-core engine, the thread model, the GPU hook and runtime core, IO, the tile store, the test kits and a CLI skeleton. The contract trial (trial pack with 32 nodes and 2 GPU kernels) froze the node contract and part A of the GPU contract. Five verify rounds (threads, engine, gpu, io, gaps) found and fixed bugs before the first merge (PR #1). The M0 close added a ThreadSanitizer step, a faster noise row path, parallel resample and pyramid, and CLI mask-set EXR output (PR #2). The exit check ran 901 tests with 0 failures in the release full tier, and TSan gave 0 reports over 587 tests. M0 has no real terrain nodes, no app UI and no viewport; these come in M1 and M2.

### Entries

#### 2026-12-19 05:24 — Merge of PR #2: Close M0

- **What:** PR #2 (Close M0: ThreadSanitizer, faster noise, parallel resampling, CLI mask sets) is merged. M1 work starts after it.
- **Refs:** [PR #2](https://github.com/kosbrown/terrane/pull/2), `e4dd54b`

#### 2026-12-19 00:11 — M0 complete: exit check

- **What:** Exit check at 0066887: cargo xtask ci --full (release, full tier) 901 passed, 0 failed, 0 ignored, 1373 s. cargo xtask ci --tsan: 0 TSan reports, 0 suppressed, over 587 tests (step 214 s, whole command 1625 s). No fix commit was necessary.
- **Refs:** `e477c0e`, `ff1ee8f`, [docs/dev/m0-report.md](m0-report.md), [docs/dev/m0-report.html](m0-report.html)

#### 2026-12-18 22:58 to 23:06 — M0 close: CLI mask-set EXR and PNG clip warning

- **What:** eval --node Masks writes one multi-channel f32 EXR with one channel per key (before: exit 1). The channel list follows EXR file order. Clipped PNG heights now give a warning with the pixel count and a clipped field in the JSON.
- **Refs:** `6203d11`, `6fe087a`, [docs/dev/handoff/M0-close-cli-limits.md](handoff/M0-close-cli-limits.md)

#### 2026-12-18 22:36 to 23:14 — M0 close: noise row path and parallel resample, bit-identical

- **What:** The noise row path (render_many, eval_many, cellular2_many, Warp::apply_many) cuts fBm 8 octaves value noise from 182 to 38 ns/px at 1 thread (12.0 ns/px at 4 threads). Resample and pyramid run through ops::par; for example area down 2 goes from 9.34 to 3.65 ns/px at 4 threads. Both changes are bit-identical, proved with checksums from the old code. Verifiers corrected the docs: noise speed depends on pixel size, and the resample scaling comments now give the real numbers.
- **Why:** The Q1a baseline showed noise above the 100 ns/px target and single-threaded resampling. No golden, tolerance or frozen contract changed.
- **Refs:** `f91ea7c`, `42bee2c`, `a663f74`, `0066887`, [docs/dev/handoff/M0-close-noise-speed.md](handoff/M0-close-noise-speed.md)

#### 2026-12-18 21:49 to 22:15 — M0 close: ThreadSanitizer step

- **What:** cargo xtask ci --tsan runs the tests on nightly with -Zbuild-std in its own target/tsan/ folder and counts reports. The step reports and does not gate. The loom models and only_named_threads_exist are left out under TSan.
- **Refs:** `b674a52`, `d9f0a42`, [docs/dev/handoff/M0-close-tsan.md](handoff/M0-close-tsan.md)

#### 2026-12-18 20:58 to 21:22 — Foundation report, README and merge of PR #1

- **What:** docs/dev/m0-report.md records the first check at 8a0783e: cargo xtask ci --all, 879 passed, 0 failed, 457 s. The README gets the project description, status, architecture and build steps. PR #1 (Terrane plan, M0 foundation and README) is merged.
- **Refs:** `1f68405`, `3dcb06b`, `18a4cde`, [PR #1](https://github.com/kosbrown/terrane/pull/1), `1cc5373`, [docs/dev/m0-report.md](m0-report.md)

#### 2026-12-18 19:35 to 20:37 — Gaps round: CLI GPU kernels, sandboxed rule 6, pack registration, one pool per process

- **What:** Trial GPU kernels run through the CLI. Rule 6 runs evaluations again in a sandboxed child process and fails on any file written outside ctx; CI requires this check. Packs register into the Registry with check_pack tests. xtask ci exports TERRANE_TIER and TERRANE_GPU_KERNELS. The CLI keeps one evaluation pool, one executor and one GPU lane per process (Engine::with_pool, additive change log row 10), and IO goes through terrane-io threads.
- **Why:** These closed the gaps between the plan and the code that the verify rounds found.
- **Refs:** `9e155d1`, `12f83f8`, `1d712ba`, `105e333`, `e502a29`, `8a0783e`

#### 2026-12-18 18:39 to 19:02 — Verify rounds: GPU and IO

- **What:** GPU: new forced faults on lavapipe (bad shader, buffer over limits, NaN output, simulated device loss) all end in the CPU result with one notice. Rule 12 asserts that every GPU job ran on the GPU lane thread. IO: reader fuzz tests; raw size calculations saturate instead of overflow; the store manifest bounds origin, extent and tiles per level; refcount underflow is fixed; atomic temp files have unique names; project worlds are validated on load; tfield and tpaint check the zstd frame size before decompression.
- **Why:** Readers must never panic on bad files, and a GPU fault must never change the result or hang.
- **Refs:** `da4383b`, `fb713b0`, `e3b8937`, `c4498e8`, `d6122e9`

#### 2026-12-18 18:21 — Incident: flaky only_named_threads_exist test

- **What:** The test failed 2 to 3 times in 100 runs. A new thread carries its creator's name until its start code renames it, and a rayon pool returns before all its threads start. The test now waits up to 5 s until every new thread has its own name.
- **Refs:** `9a0dec7`, `fec0be9`

#### 2026-12-18 17:46 to 18:21 — Verify rounds: threads and engine

- **What:** Thread-count determinism tests run at 1, 2, 3, 4 and 7 threads. IO job results and the pending count change together. Job start is non-blocking. The no-direct-rayon clippy rule has no gaps. Engine fixes: DeltaOf input keeps its margin (tiles mismatched by 0.43 m and 0.77 m before); WorldInfo::grid_region gave 50 rows for 49 px; mask blend is exact at t=0 and t=1; a panic in planner-time node code now fails the step with NodeError::Panic; non-finite Region and Paths params are errors.
- **Why:** Independent reviewers looked for bugs before the first merge.
- **Refs:** `206babb`, `be3e46f`, `217dc88`, `bf5592b`, `5a0a521`, `3d541c0`, `de952c6`, `68b1b7c`

#### 2026-12-18 17:35 — E9: CLI skeleton

- **What:** The terrane CLI has a clap command tree with every subcommand. Stubs name their owner package. eval (PNG/EXR/SVG/CSV/PLY plus hillshade, node actions), info and nodes work. Tests include a golden PNG, 1 vs 4 thread equality, a lavapipe strict run and a wgpu-free build.
- **Refs:** `6c43ec3`, [docs/dev/handoff/E9.md](handoff/E9.md)

#### 2026-12-18 17:18 — Q1a: kernel benchmarks and the first baseline

- **What:** tools/bench (terrane-bench) times 27 terrane-core kernels at 1, 2 and 4 threads and writes docs/perf/m0/baseline.json and baseline.md. Example numbers: fBm 8 octaves value noise 194 ns/px at 1 thread, 49.0 ns/px at 4 threads (3.97x); Gaussian blur sigma 16 14.8 to 4.79 ns/px; priority-flood is sequential (0.86x).
- **Why:** The noise kernels were above the 100 ns/px target, and resample and pyramid were single-threaded. The M0 close fixed both.
- **Refs:** `2e4bf80`, [docs/perf/m0/baseline.md](../perf/m0/baseline.md)

#### 2026-12-18 17:04 — E1b: contract trial and freeze of the node contract

- **What:** The trial pack (10 trial nodes, 22 fixture nodes) passes conformance in both tiers, at 1/2/4/7 threads, direct and tiled. Two trial GPU kernels pass rule 12 on lavapipe. Accepted contract change requests are applied: framework names, fx.mask in check, run_cancellable and cancel_handle, ConformanceCfg far_field/structural, Resource non_exhaustive. The node contract is FROZEN with a change log. GPU contract part A is frozen; part B stays DRAFT.
- **Why:** Real packs (M2) need a stable contract. After the freeze only additive changes through the integrator are allowed.
- **Refs:** `9fca84e`, [docs/node-contract.md](../node-contract.md), [docs/gpu-contract.md](../gpu-contract.md), [docs/dev/handoff/E1b.md](handoff/E1b.md)

#### 2026-12-18 16:47 to 17:02 — Gate G1: product and module names approved

- **What:** docs/names.md lists the names for approval, using only plan names. The user approved all rows without changes. tools/names/deny.txt starts empty.
- **Why:** Names must be original and approved before they are frozen into crates, files and the UI.
- **Refs:** `358e22e`, `97eab0f`, `2e39a4f`, `e9a62c4`, [docs/dev/handoff/G1.md](handoff/G1.md)

#### 2026-12-18 15:31 to 16:45 — Kernels, test kits, project files and IO

- **What:** E2 adds filters, geometry, SDF and the volume rule. E3 adds fixed-point world-space noise and scatter. E7 adds terrane-testkit with conformance rules 1-11, tiers, goldens and seam metrics. E6 adds .terrane project files, resources and the analytic paint-stroke model. GP1c adds terrane-testkit-gpu with rule 12 (GPU parity) and a fault-injecting executor; it catches four broken sample kernels and fixes eval/tiled.rs to drop stale GPU entries after a failed GPU attempt. E4 adds priority-flood, Rho8 and MFD flow. E5 adds PNG, TIFF, EXR, WebP, raw, mesh, point and SVG IO with atomic writes.
- **Refs:** `e9139c0`, `bf72556`, `dfb0939`, `56ccdba`, `f678ddb`, `0f1edb2`, `3875593`

#### 2026-12-18 14:50 to 15:34 — Scheduler, evaluator, tile store, GPU runtime and tiled mode

- **What:** MT1b adds the job scheduler with memory reservation and cancel. E1 adds the evaluator: depth-first planning with blake3 keys, the sequential reference executor, LRU budget, framework mask blend, Global prepare with refine levels, chain fusion, GPU attempt and re-plan, and the preview session. B1 adds the .ttl tile store with five codecs. GP1a adds the WgpuExecutor on Vulkan (adapter ranking, error scopes, memory budget, row-strip dispatch with cancel). E1d adds the parallel plan executor. E1c adds tiled mode above 4096 px with 2048 px tiles.
- **Why:** The sequential executor is the bit-exact reference. The parallel and tiled paths must give the same result.
- **Refs:** `248253a`, `2438e31`, `18653bf`, `338e0fd`, `105d5da`, `030c750`

#### 2026-12-18 14:03 to 14:28 — E8 colour library, E0b types and contract draft, MT1a thread pools, GP0 GPU hook

- **What:** terrane-color adds Oklab maths, gradients, palettes and k-means. E0b adds the data model (Region, Field, MaskSet, Params, NodeSpec, Node trait, Registry, Ctx), ops::hash test vectors, resample and pyramid, and docs/node-contract.md as a draft with thread rules. MT1a adds ops::par with fixed 32-row bands and the EvalPool. GP0 adds wgpu-free GPU types (ComputePolicy, GpuKernel, GpuExecutor, GpuRegistry, GpuTol), the cost model, shared WGSL checked against ops::hash, CPU fallback and docs/gpu-contract.md.
- **Why:** Fixed 32-row bands make results independent of the thread count. The GPU hook has no wgpu dependency, so core, packs and the CLI stay headless.
- **Refs:** `107cf79`, `83f1549`, `8a8f725`, `814682e`

#### 2026-12-18 13:53 — Devlog file and generator; later event-driven through a post-commit hook

- **What:** devlog.md and its generator are added. Later the 2-minute refresh loop is replaced by a git post-commit hook (tools/devlog/install-hook.sh). Commits that change only devlog.md are not events. Each milestone gets its own status table, and the file is written atomically.
- **Why:** A polling loop made noise commits. The hook updates the devlog only when real work lands.
- **Refs:** `332c096`, `0d8d3e9`

#### 2026-12-18 13:50 — E0a: workspace, CI and name deny-list

- **What:** All crates of plan 2.1 compile as stubs with full module lists. The commit adds profiles, lints, clippy determinism rules, tools/agent-env.sh with shared targets and locks, cargo xtask ci (quick, full, tsan) and the name deny-list. Spike programs and their results are recorded.
- **Why:** Many agents build in parallel. Shared targets, locks and one CI command keep the builds consistent.
- **Refs:** `bb920f4`, [docs/dev/handoff/E0a.md](handoff/E0a.md)

#### 2026-12-18 12:00 to 12:48 — Plan extensions: theme, WebP/SVG, Tempestarium export, GPU compute and threads

- **What:** The plan gets the flat dark theme of the approved mockup, WebP and SVG image support, the Tempestarium export (v1) with the end-phase climate pack (M5), and new sections 2.9 (thread model) and 2.10 (GPU compute through wgpu) with 15 new work packages.
- **Why:** These decisions set the scope before code starts. Explicit threads and GPU compute change the engine design, so they must be in the plan first.
- **Refs:** `c350d90`, `21d6bef`, `d6d7436`, `ced9d53`, `376c624`

#### 2026-12-18 07:46 — Build plan for the Terrane native terrain app

- **What:** PLAN.md, plan.json and plan.html are added. They hold diagrams, the node catalog, the coverage table and the viewport camera specification.
- **Why:** The plan gives all agents one source for work packages, milestones and decisions.
- **Refs:** `9960f6f`

#### 2026-12-17 21:41 — Initial commit

- **What:** The repository starts with an empty initial commit.
- **Refs:** `d044896`

### Problems and fixes

- Flaky test only_named_threads_exist (2-3 failures in 100 runs): rayon threads carry the creator's name until renamed; the test now waits up to 5 s (9a0dec7).
- DeltaOf tile mismatch of 0.43 m and 0.77 m between direct and tiled runs: upsample keeps the input margin and the engine plans on delta_margin_region (5a0a521).
- WorldInfo::grid_region gave 50 rows for 49 px across; rounding fixed (5a0a521).
- A panic in planner-time node code (halo_m, align_px, input_regions) unwound through Engine::evaluate; now the step fails with NodeError::Panic, and huge halos fail with a Contract error (3d541c0).
- IO hardening from fuzz tests: raw size overflow, store manifest bounds, refcount underflow, non-unique atomic temp files, zstd frame size not checked before decompression (e3b8937, d6122e9).
- Stale GPU entries of earlier windows stayed after a failed GPU attempt in tiled mode; fixed in eval/tiled.rs (f678ddb).

### Open items at the end of the milestone

- No hardware GPU in M0: all GPU work ran on lavapipe; GPU speed not measured (owners GP2, GP6).
- GPU contract part B (kernel side) still DRAFT until GP4b and GP5.
- Noise one-position path still 179-316 ns/px; some simplex/warp cases above 100 ns/px on the row path.
- Resample scaling at 4 threads only 1.4-2.6x (owner Q2, M4).
- TSan does not cover loom models or lavapipe GPU tests; no scheduled --tsan job (owner I0).
- CLI mask sets f32 EXR only; PNG heights still clip by default (owners B3, X1).

## How to add an entry

1. Write the entry under its milestone, above the newest entry.
2. Start the entry with the UTC date and time, then a short title.
3. Write what changed in one to three short sentences. Then write why it changed.
4. Add the refs: the commit hash in backticks, the pull request as a full link, and documents as relative links.
5. Add a line to the at-a-glance table when a pull request merges. Update the HTML copy (DEVLOG.html) in the same change.
