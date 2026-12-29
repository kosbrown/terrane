# Terrane devlog

What was built and when. This file is generated from the git history by `tools/devlog/devlog.py`. A git post-commit hook runs it after every commit (event-driven; install with `tools/devlog/install-hook.sh`). Times are UTC.

## Milestone M0: foundation

22 of 22 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| E0a | Workspace, module lists, spikes, CI and deny-list | Built | 2026-12-18 13:50 |
| E0b | Types and contract draft | Built | 2026-12-18 14:11 |
| MT1a | Parallel helpers (ops::par) and thread pools | Built | 2026-12-18 14:21 |
| MT1b | Job scheduler | Built | 2026-12-18 14:50 |
| GP0 | GPU hook: types, backend choice, fallback and shared WGSL | Built | 2026-12-18 14:28 |
| GP1a | GPU runtime, core part | Built | 2026-12-18 15:17 |
| G1 | Name approval gate | Built | 2026-12-18 16:47 |
| E1 | Evaluator (direct mode) | Built | 2026-12-18 15:01 |
| E1d | Parallel plan executor and backend integration | Built | 2026-12-18 15:19 |
| B1 | Tile store | Built | 2026-12-18 15:04 |
| E1c | Tiled request mode | Built | 2026-12-18 15:34 |
| E2 | Ops: filters, geometry and the volume rule | Built | 2026-12-18 15:31 |
| E3 | Noise and scatter | Built | 2026-12-18 15:50 |
| E4 | Flow kernels | Built | 2026-12-18 16:22 |
| E5 | IO: images, raw, meshes, points | Built | 2026-12-18 16:45 |
| E6 | Project file, resources and paint model | Built | 2026-12-18 16:07 |
| E7 | Testkit | Built | 2026-12-18 15:56 |
| GP1c | GPU conformance crate (rule 12) | Built | 2026-12-18 16:13 |
| E8 | Colour library crate | Built | 2026-12-18 14:03 |
| E1b | Contract trial, fixtures and freeze | Built | 2026-12-18 17:04 |
| E9 | CLI skeleton | Built | 2026-12-18 17:35 |
| Q1a | Kernel benchmarks and first baseline | Built | 2026-12-18 17:18 |

## Milestone M1: app shell

13 of 13 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| K1 | UI kit base | Built | 2026-12-19 00:45 |
| K2 | UI kit editors | Built | 2026-12-19 01:21 |
| A0 | App hosts and panel trait | Built | 2026-12-19 01:14 |
| A1 | State, actions, undo and engine bridge | Built | 2026-12-19 01:42 |
| A2 | Automation | Built | 2026-12-19 02:05 |
| A3 | Graph panel | Built | 2026-12-19 02:40 |
| A4 | Stack panel | Built | 2026-12-19 03:21 |
| A5 | Inspector panel | Built | 2026-12-19 03:04 |
| A6 | Sidebar, toolbar, status bar, welcome | Built | 2026-12-19 03:06 |
| L1 | Light kernels | Built | 2026-12-19 00:33 |
| V1 | Viewport renderer core | Built | 2026-12-19 01:02 |
| A7 | Viewport panel and render bridge | Built | 2026-12-19 02:41 |
| GP1b | GPU runtime, robustness part | Built | 2026-12-19 01:37 |

## Milestone M2: node packs

26 of 26 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| N01 | Pack basic | Built | 2026-12-19 06:14 |
| N02 | Pack landform | Built | 2026-12-19 06:29 |
| N03 | Pack path | Built | 2026-12-19 07:33 |
| N04 | Pack route | Built | 2026-12-19 11:07 |
| N05 | Pack paint | Built | 2026-12-19 10:10 |
| N06 | Pack surface | Built | 2026-12-19 09:17 |
| N07 | Pack rock | Built | 2026-12-19 10:59 |
| N08 | Pack compose | Built | 2026-12-19 09:46 |
| N09 | Pack import | Built | 2026-12-19 10:37 |
| N10 | Pack form3d | Built | 2026-12-19 12:12 |
| N11 | Pack erosion | Built | 2026-12-19 07:40 |
| N12 | Pack water | Built | 2026-12-19 09:27 |
| N13 | Pack aeolian | Built | 2026-12-19 11:38 |
| N14 | Pack ice | Built | 2026-12-19 15:17 |
| N15 | Pack life | Built | 2026-12-19 11:56 |
| N16 | Pack datamaps | Built | 2026-12-19 08:08 |
| N17 | Pack color | Built | 2026-12-19 08:17 |
| N18 | Pack weather | Built | 2026-12-19 13:40 |
| N19 | Pack carto | Built | 2026-12-19 13:44 |
| V2 | Viewport renderer features | Built | 2026-12-19 06:52 |
| A8 | Viewport tools | Built | 2026-12-19 14:22 |
| A10 | Colour library panel | Built | 2026-12-19 14:08 |
| GP2 | GPU self-test, calibration and measured cost model | Built | 2026-12-19 05:46 |
| GP3 | GPU kernel: noise | Built | 2026-12-19 09:40 |
| GP4a | GPU kernel: blur | Built | 2026-12-19 09:46 |
| GP4b | GPU kernel: thermal erosion tile phase | Built | 2026-12-19 10:24 |

## Milestone M3: builds

32 of 32 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| B2 | Build planner, driver and export of Output nodes | Built | 2026-12-22 09:02 |
| B3 | Tiled export | Built | 2026-12-22 08:29 |
| B4 | CLI build commands | Built | 2026-12-22 11:30 |
| A9 | Build panel | Built | 2026-12-22 13:05 |
| L2 | Bake and camera render kernels | Built | 2026-12-22 08:58 |
| N20 | Pack render and CLI render/palette | Built | 2026-12-22 13:25 |
| A11 | Shell polish, HIG checklist and accessibility pass | Built | 2026-12-22 16:34 |
| GP5 | GPU kernel: horizon scan (Occlusion) | Built | 2026-12-22 09:56 |
| GP6 | CLI gpu commands and the user's GPU benchmark | Built | 2026-12-22 14:51 |
| HL1 | Splat map and normal map export | Built | 2026-12-22 14:07 |
| HL2 | Per-node presets | Built | 2026-12-22 17:49 |
| HL3 | Coastline Shaper node | Built | 2026-12-22 11:58 |
| HL4 | Uplift-driven mountain growth in Hydraulic Erosion | Built | 2026-12-22 10:42 |
| HL5 | Random receivers per iteration in the stream-power solve | Built | 2026-12-22 15:42 |
| HL6 | Stochastic flow accumulation | Built | 2026-12-22 13:47 |
| HL7 | Branching Gullies node (procedural erosion filter) | Built | 2026-12-22 12:11 |
| HL8 | Dendritic Noise kind | Built | 2026-12-22 13:14 |
| HL9 | Point Stamp node | Built | 2026-12-22 11:19 |
| HL10 | Adaptive mesh and GLB export | Built | 2026-12-22 15:22 |
| HL11 | Per-node time in the UI | Built | 2026-12-22 09:33 |
| HL12 | Histogram behind range sliders | Built | 2026-12-22 16:56 |
| HL13 | Replace node, copy and paste all parameters, node notes | Built | 2026-12-22 17:06 |
| HL14 | Switch, Wire Point, Send and Receive nodes | Built | 2026-12-22 11:39 |
| HL15 | Seed variants in one build | Built | 2026-12-22 15:40 |
| HL16 | Compact graph spec for scripts | Built | 2026-12-22 16:09 |
| HL17 | Talus-limited fill operation (eikonal) | Built | 2026-12-22 11:41 |
| HL18 | Output-adjust block (pointwise only) | Built | 2026-12-22 13:55 |
| HL19 | Previews on node cards | Built | 2026-12-22 17:49 |
| HL20 | Seamless Tile node | Built | 2026-12-22 15:15 |
| HL21 | Gradient Blend and Cliff Boost nodes | Built | 2026-12-22 16:31 |
| HL22 | More noise kinds, second set | Built | 2026-12-22 16:35 |
| HL28 | Drag-to-create registry sweep test | Built | 2026-12-22 17:54 |

## Milestone M4: delivery

10 of 10 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| Q1b | Measured estimates | Built | 2026-12-23 10:12 |
| Q2 | Scale verification | Built | 2026-12-23 14:53 |
| D3 | Templates and feature status file | Built | 2026-12-23 10:49 |
| Q3 | End-to-end UI suite | Built | 2026-12-23 11:27 |
| R1 | Human visual review gate | Built | 2026-12-23 13:30 |
| D1 | Packaging and README | Built | 2026-12-23 15:16 |
| D2 | HTML explainer and demo video | Built | 2026-12-23 15:38 |
| X1 | Tempestarium export | Built | 2026-12-23 10:36 |
| HL24 | Example graph per node, rendered into the docs | Built | 2026-12-23 13:24 |
| HL25 | USD scene export | Built | 2026-12-23 11:35 |

## Milestone M5: end phase

11 of 11 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| N21a | Climate kernel (port of the Tempestarium model) | Built | 2026-12-24 11:19 |
| N21b | Pack climate (Climate and Weather State nodes) | Built | 2026-12-24 13:16 |
| N21c | Climate: ocean currents and tides (optional) | Built | 2026-12-24 14:25 |
| GP7 | GPU kernels, second set (erosion tile phase, snow, sand) | Built | 2026-12-24 23:34 |
| GP8 | GPU light bake and sun shadow | Built | 2026-12-24 19:52 |
| HL23 | Droplets with discharge and momentum maps | Built | 2026-12-24 17:25 |
| HL26 | Terrain Resynthesis node (quilting) | Built | 2026-12-24 20:17 |
| HL27 | Strata per block in Rock Layers | Built | 2026-12-24 11:29 |
| HL29 | Road Network node | Built | 2026-12-24 12:00 |
| HL30 | Water Flow node (shallow water, virtual pipes) | Built | 2026-12-24 14:02 |
| HL31 | Live link to Blender | Built | 2026-12-24 21:28 |

## Log


### 2026-12-29

- **10:30** `d69f5bd` Approved words of 1.1.4: debug line, Mask Split notice, Assist route (5 files)
- **10:26** `226d93b` Merge the last corrections of the debug mode for 1.1.4 (3 files)
- **10:26** `e685b94` Debug window: the whole error with the name of the node (5 files)
  - Last errors shows the text with the names of the user; the log and the report keep the clean text. The window is higher, so the first errors are in view, and in a small main window the buttons stay on the screen.
- **10:13** `8d10436` Copy details: without private names, as the report (7 files)
  - The text goes into a problem report. The pop-up and the properties keep the full names. Only the values are cleaned, not the row labels: a project with the name "Why" must not remove the label.
- **10:02** `de73ec8` Merge the corrections of the debug mode for 1.1.4 (2 files)
- **10:02** `fc974af` Merge narrow worlds and the notice of a stretched image for 1.1.4 (8 files)
  - The button of the notice is now in AppState::run_fix, beside the other fixes.
- **09:44** `b4405f5` Debug: local time, a first line in the report, no count of misses (12 files)
  - The window shows the time of the computer and the report UTC. The report says first that a private name can remain. The line Misses is gone: nothing counts them. Tests press Show log folder with a program in place of the file manager. The docs say that an abort leaves no crash file. libc was in the lock file already; app-core uses it for the local time.
- **09:40** `ee1c616` UI script and changelog for narrow worlds and stretched images (2 files)
- **09:40** `7fde761` Import: a notice when the world stretches the image, with Fit inside world (its words wait for approval) (9 files)
- **09:40** `6e43abe` Very narrow worlds show in the 3D view: a preview keeps two pixels on the short side (7 files)
- **09:38** `f757206` Merge the last test change of the 1.1.3 repairs (1 files)
- **09:38** `a7b1785` Merge the import range and the depth choice of Rill Lines for 1.1.4 (1 files)
- **09:38** `ffeee5e` Rill Lines: choose the depth by pixel or in metres (4 files)
  - By pixel is the old rule and the default, so old projects keep their bits.
- **09:38** `ea8ad78` Import: Bicubic stays in the range of the image (6 files)
  - Bicubic went past both sides of a hard edge. The value is now cut to the lowest and highest value of the image. A build with a Bicubic import gets a new key.
- **09:24** `fbd538a` Merge the repairs of climate, plants, masks and roads for 1.1.4 (1 files)
- **09:24** `fe55984` Merge dragged wires, failure on the card and debug mode for 1.1.4 (0 files)
- **09:24** `e25363b` Merge main (cb7a708, version 1.1.3) into claude/v114-graph (0 files)
- **09:23** `69777a0` Debug mode: the switch, the Debug window and the report (33 files)
  - Help > Debug mode, --debug and TERRANE_DEBUG=1 show frame time, slowest nodes, cache, memory, GPU and the last errors, and write the log file. Copy report and Save report make one text without personal data. Errors come from the failure record of the node card and stay after the repair. FrameTimer moves to the UI kit; the graph crate exports it again.
- **10:14** `cb7a708` Merge pull request #44 from kosbrown/claude/release-fetch (0 files)
  - Release build: load every crate before the licence list
- **09:03** `3c2c1cb` Release build: load every crate before the licence list (2 files)
  - With the version already right in Cargo.toml, set-version.sh changes nothing and no longer loads all crates, so the offline licence list failed on the tag v1.1.3. The check of a pull request now builds the same version as the tag, so that it takes the same way.
- **08:51** `43fb12e` Debug: the log file, the removal of personal data and the crash record (15 files)
  - The sink writes clean JSON lines from one thread and drops lines instead of waiting. Names, folders, files, e-mails and addresses are removed before a line leaves the caller. A panic that ends the app writes crash.log, also without debug mode; a panic that is caught does not.
- **09:50** `49cbbc2` Merge pull request #43 from kosbrown/claude/v1.1.3 (0 files)
  - Version 1.1.3: tutorials, filters, missing nodes, combine and image size
- **08:50** `5fd296f` Merge the corrected end-to-end script (0 files)
- **08:49** `d13801e` UI script verify_app_e2e: Shift replaces the wire, as a plain drop combines now (1 files)
- **08:44** `15b8ca8` Merge claude/v1.1.3 (6135b0c) into claude/v114-graph (10 files)
  - The marks of a held wire use the new rules of the second wire. The pop-up "Why it failed" uses the Escape rule: one press closes it and keeps the selection.
- **08:42** `68dfc5e` Test of the freed memory: no unwrap in a helper (1 files)
- **08:39** `5c611e8` Build: a Mask Split with a wrong Key is refused before the start (F5) (5 files)
- **08:39** `f116bba` UI script of the road: Assist route makes the wire itself (1 files)
- **08:39** `9a26345` Climate: the comment of the climb gives its reason only (1 files)
- **08:39** `797e8f7` Merge the final head of 1.1.3 (3 files)
- **08:37** `004c876` Merge the new pictures of the Settings window (0 files)
- **08:37** `ae26620` Settings goldens: the window has the section Graph with Add missing nodes now (4 files)
- **08:25** `890798c` UI script: only move the pointer to the reason (1 files)
- **08:21** `b062d22` Graph: a failed node says why on its card (15 files)
  - The info line and the picture give the reason in simple words. A click, the card menu or the action opens "Why it failed" beside the card, with the fix and Copy details. The reason goes when the node is repaired.
- **08:21** `30ad9dd` Failures: one source for the properties and the node card (10 files)
  - A failure of a card picture has the same texts as one of the main preview. The action graph.failure asks for the reasons of the selected node. An old failure goes also when there is nothing to show.
- **08:17** `6135b0c` Merge two test corrections (0 files)
- **08:17** `1176b87` Test of the memory setting: allow unwrap in its helpers, as in the other test files (1 files)
- **08:16** `4f6846a` CHANGELOG: the memory of a large build, as measured (1 files)
- **08:14** `774101c` Assist route: the test node has an output, so the registry takes it (1 files)
- **08:08** `d57b2e1` Assist route: the new Path node gets its wire (F7) (3 files)
- **08:08** `49350c8` Mask Split: a half-typed Key gives a notice, not an error (F5) (2 files)
- **08:08** `791d8bb` Plant Cover: an enlarged canopy height stays at 0 or above (F2) (6 files)
  - New rule Upsample::SmoothFromZero, for outputs that cannot be negative. Only the canopy height uses it. A build that enlarges such an output gets a new key.
- **07:56** `445f0bd` Climate: new pictures of the examples and templates with the corrected rain (4 files)
- **07:55** `74d1340` Merge claude/v1.1.3 (413b211) into claude/v113-faults (0 files)
- **07:53** `537935e` Climate: the air goes around high mountains, so they get a believable amount of rain (14 files)
  - All air above a mountain counted as lifted from the sea level to the ground, so a mountain of 2,500 m on the equator got 18,400 mm in a year and one of 5,000 m got 42,600 mm. Now the air climbs only as far as its wind can lift it in stable air (wind speed / 0.0106 per second), and follows the slope of that lower mountain: 4,200 and 5,400 mm. In one step it cannot rise by more than the ground that 
- **07:53** `b97ac44` A build counts the copies of a block, and gives smaller freed blocks back (2 files)
- **07:51** `9ec080e` Graph: a dragged wire shows where it fits (9 files)
  - A ring marks each port that takes the wire, also a wired input whose two sources come together, and the folded row for folded ports. Ports and cards that do not take the wire are weak.
- **07:51** `dbc1c92` Wiring: where a held wire fits, from the rules of the drop (4 files)
  - The choice of a drop (free, combine, take the place, replace) is one function now. The plan of the drop and the new map of all ports use it, so they cannot differ. The map walks the graph one time for each drag.
- **07:51** `200aa85` UI script of the 3D picture lesson: the inspector scrolls to Haze by itself (1 files)
- **07:49** `b7a374d` Version 1.1.3, and the rule of the version numbers (6 files)
- **07:49** `cf83f35` Merge the approved words (1 files)
- **07:49** `86d598f` Merge the last repairs of combine and missing nodes (4 files)
  - # Conflicts: #	CHANGELOG.md #	docs/names.md
- **07:49** `e297067` Merge claude/v113-faults into the 1.1.3 state (1 files)
- **07:49** `201a042` One press of Escape closes the window or the menu and keeps the selection (13 files)
- **07:46** `bc33ca5` Merge claude/v113-pages (cdb367a) into claude/v113-faults (0 files)
- **07:37** `cdb367a` Texts: the approved words, and three sentences about Amplitude and the Output name (4 files)
- **07:35** `de39185` UI scripts: scroll to the tour in the longer window, and close the Node guide with its button (2 files)
- **07:35** `b29e42c` Map lessons: the inspector scrolls to the setting, not to the output with the same name (3 files)
- **07:33** `cb9c704` Merge claude/v113-pages (3fe6f0c) into claude/v113-faults (3 files)
- **07:33** `c6d2730` CHANGELOG: a build stays in its memory budget (1 files)
- **07:33** `c76189f` Build estimate: the peak counts the results that the engine keeps (2 files)
- **07:33** `ec7f981` A build gives freed memory back and keeps its engine in the budget (5 files)
- **07:05** `5678d70` Repairs after the review of the second wire, missing nodes and tile names (15 files)
  - - Without its Base, a layer that the user set stays a layer with its settings. A mode that the app does not write for this input counts as a setting of the user too. - A mask on Layer Masks goes to the highest layer without a mask, by a drop as by a button, and that layer covers its area fully when the user did not set it. - The message for a new node without a place for its line has all buttons o
- **06:55** `3fe6f0c` Maps: "Use it again" finds the layer after another layer is deleted (2 files)
  - The clean-up of a deleted layer moves the layers above it down. A mask now comes back to its own layer, and no wire comes back to a layer that is gone.
- **06:37** `5612f70` Combine Masks: its page and its step in the tour (waits for the owner's approval) (8 files)
- **06:36** `f193bd9` Merge the combine node (a58a5b7) into claude/v113-pages (27 files)
- **06:35** `e1289b6` Guide page: no try button for a setting that the node hides (4 files)
- **06:16** `4741363` Merge the image size (8e72939) into claude/v113-pages (10 files)
- **06:16** `7659fc3` Combine: a second wire on an input keeps both sources (72 files)
  - A drop on an input that has a wire adds the node that combines the two: Layer Stack for ground, Color Layers for colors, Combine Masks (new node) for masks, Field Math for depths. Each input says its rule in the new field InputSpec::combine. A third wire is one more layer; the same ground once more, or a later step of the same chain, replaces as before. - Text at the pointer, the bar "Combine | Re
- **05:19** `8e72939` CHANGELOG: limits and the estimate (1 files)
- **05:19** `8f6fbfa` Image size: a typed number is never lost, and every size is one that the world can have (13 files)
- **05:19** `4ea5f9e` Build estimate: real pixels, not a square of the longer side (4 files)
- **05:19** `1448c0c` Previews of very long worlds: a small simulation grid (3 files)
- **05:01** `2c77710` CHANGELOG: the limit of the world (1 files)
- **05:01** `f340a14` A world past its limits is refused with a message; tests of the limits of the image size (7 files)
- **05:01** `0742c2e` Card previews of very long worlds use fewer pixels (2 files)
- **05:01** `ea3f759` Tutorial: the inspector scrolls one time to the control of a step (13 files)
- **04:46** `25c85e5` Merge claude/v113-pages: a try value shows the output that it changes (1 files)
- **04:46** `a710442` Map lessons: repairs after an independent review (18 files)
  - - A render step ends when the file is there, not when the render starts; a failed render or another action of the node does not end it. - 'Try without it' follows a layer that the user moved, keeps the wires that the user made, and makes no wire to a node of another type. - A new node of the same type takes the key of a deleted one. - A node that is viewed already can be viewed again. - Tutorials 
- **04:38** `f26657c` Tour: a try value shows the output that it changes (6 files)
- **04:38** `44b39fd` Docs: why the template script moves some Output cards (1 files)
- **04:31** `a995247` Merge claude/v113-pages into claude/v113-library (22 files)
  - The Node guide has the filters and the shared page, the card shows the map parts in a lesson and the page in the tour, and After and Before follow the setting Add missing nodes.
- **04:21** `462d2a1` Lesson Color and render: the last step comes after the render (waits for the owner's approval) (1 files)
- **04:21** `d739050` 3D lesson: open the Render window again for each picture (waits for the owner's approval) (2 files)
  - The Render window closes when a render starts, and a step starts only when the picture is ready. The texts of steps 4, 5, 8, 9 and 14 say this now.
- **04:18** `538c03b` Test of the lessons in the app: the four map lessons are in the list (1 files)
- **04:15** `0f9e3e8` UI script of lesson 4: wait for the end of the scroll (1 files)
- **04:07** `d9cd9d4` Image size: comments (3 files)
- **04:07** `bcda15a` UI script of lesson 4: scroll to Amplitude, which the image size row moves down (1 files)
- **04:03** `1d2a7d0` Image size: exact places for the two fields (1 files)
- **03:58** `050ed67` Image size: both fields stand in one row, and the UI script waits for the files (3 files)
- **03:53** `c3378b6` Tests: Before and After differ, and a try changes the view of its step (1 files)
- **03:53** `bba6ee1` Tour: keep the lesson until the tour opens, a second copy, a broken copy, focus and Before/After (4 files)
- **03:49** `bc9c9dc` Image size: the CLI test reads the plan as JSON (1 files)
- **03:48** `1fe8ee6` UI scripts of the four map lessons (8 files)
  - Three run by mouse and the weather map by keyboard only. The script of lesson 3 gives Render more time, because a step now waits for its picture.
- **03:48** `ea84e7f` Image size: no log10 in core, and History::new without a limit (2 files)
- **03:46** `90dff2b` Image size: fix the imports of the app-core test (1 files)
- **03:40** `b529446` docs: image size (3 files)
- **03:40** `890e9c4` terrane build and plan use the image size of the project (2 files)
- **03:40** `dfd30bb` Image size in Landform, Noise, the World section and the Build tab (15 files)
- **03:40** `cb6e5ef` Core: the image size of a project, and smaller previews for very long worlds (8 files)
- **03:40** `b40e75f` Droplet nodes: no notice when only another node reads them on large pixels (8 files)
- **03:40** `83a8b43` Planner: the choice between two equal regions does not depend on the walk (1 files)
- **03:40** `8310c9f` Templates: the height of a card counts the mask input once (1 files)
- **03:40** `ff08aad` README: the package has assets/tour (1 files)
- **03:40** `90477e7` Build: a refine level does not change the key of a build (2 files)
- **03:28** `af45ed4` Merge claude/v1.1.3 into claude/v113-faults (4 files)
- **03:22** `3fa13b0` Tests: a try value is never a hidden setting; the missing line with the tour and the Node guide (4 files)
- **03:22** `73f5950` Output page: each Output needs its own name (waits for approval) (1 files)
- **03:20** `b616cdf` Join: the corrected faults (18 files)
- **03:20** `ce369e8` Join: parts 1, 2 and 3 of 1.1.3 with the node pages and the tour (9 files)
- **03:19** `e7f6947` Docs: map templates and map lessons Claude-Session: https://claude.ai/code/session_019N2bYGhVeeXkrPm6NVPBEh (4 files)
- **03:19** `bdaa5f8` Lessons by keyboard: focus in the Tutorials window and in the lesson card (5 files)
  - The first lesson has the focus when the window opens, and Up and Down move one lesson (they moved two). A template card with the focus scrolls into view. A part of the lesson card scrolls to its header when it opens.
- **03:09** `3fb877f` README: the tour of all nodes (1 files)
- **03:09** `02b4e03` Tour: a try shows the result, also when Before is on (2 files)
  - A pinned view stops the wait for the lines of a Path.
- **03:06** `9dbad13` Docs: node pages and the tour of all nodes (3 files)
- **03:06** `5faed8a` UI scripts: tour of all nodes; the Node guide with its longer pages (2 files)
- **03:06** `f92a430` Guide pages: Landform Classes and Map Clusters show colors, not gray levels (1 files)
- **03:06** `e5d3bd1` Tour: plain heights, lines on a ground, and places for Go closer (9 files)
  - A height took the color of any later node, so the change did not show. A Path showed a message in place of its lines. The places for Go closer were mirrored from north to south.
- **02:50** `64d01b9` Missing nodes: the line under the card, Ask, Always and Never (46 files)
  - A selected node that needs other nodes says so under its card, with a button that adds and connects them. The pointer on the button shows the new cards and wires. Two equal sources are a choice. A file, a path, strokes or towns get their own button. Without a place for the line, the message has the button. Settings > Appearance > Graph chooses Ask, Always or Never. The card menu has the command to
- **02:37** `58560ef` Lesson card: the nodes of the map and the nodes it does not need (9 files)
  - Optional nodes can be taken out and used again, one undo step each. The graph shows Optional and Other choice above the cards. The Node guide shows the part of a node in each type of map. The Tutorials window has a group Maps.
- **02:37** `5bde6f7` Four map templates, and lessons that find a node by its key (27 files)
  - A template can store which node is which (document setting guide.graph). Lesson steps use this key for targets and conditions, and can check the bypass of a node. A step waits while its picture is being calculated.
- **02:18** `f7a69ec` Map lessons: the texts of the steps, the reasons and the node notes (6 files)
  - Only data, so that the texts can change in one place. The owner reads them now; they are not approved yet. After a change of a note, run assets/templates/src/templates.py make.
- **02:18** `6ad274f` Camera View: the size of the inputs follows the size of the picture (7 files)
  - A picture with no side over 1,280 px reads the terrain at 1,024 px. Measured with the graph of the 3D lesson at 1,280 x 720 px, simulation 1,024 px, 4 cores: 25 s and 1.4 GB, before 118 s and 6.3 GB. A larger picture reads 2,048 px as before. A node can now give the input size of an action for its settings (Node::action_inputs_res).
- **02:08** `8903343` The package has the tour; terrane nodes lists the mask input and hidden settings (2 files)
- **02:06** `f2bac20` Lesson "Build a terrain from scratch": the color Output gets its own Name (3 files)
  - Two Outputs with the default Name write the same file, and the build refuses that now. The new sentence "Set Name to color." waits for approval.
- **02:06** `2fb6a96` Tour project with its corrections, and its tests (10 files)
  - Each of the 103 nodes has a note, runs, and changes with each try value. A step shows the output that has its effect: the map of Climate, the water of Water Bodies. Four nodes with small shapes have a near view.
- **01:41** `4f75455` Merge claude/v1.1.3 into claude/v113-library; Ready uses the planner (8 files)
  - "Ready in this graph" asks the planner for missing nodes: a node is ready when the plan adds no node and leaves no choice to the user. As in an add, the first wire comes from the selected node. The list of nodes that need one input comes from the key needs_one of the chains table.
- **01:20** `8f6446c` Planner: a node that many wires leave is planned once (1 files)
  - The planner walked into a node again for each way through the graph, and only dropped the double step after the walk. A late node of the tour project (103 nodes) needed 566,332 walks and 8 s before anything ran; it now needs 376 walks and 8 ms. The plan is the same: a one-time comparison of 1,542 plans of the tour, the templates and the examples found no difference, and a test compares both ways o
- **01:20** `3d125a2` Node list: clippy, comments and the design note of the guide list (4 files)
- **01:15** `660b8f7` Node list: eight function groups and filters (18 files)
  - The Nodes tab, the Node guide, quick-add and the stack now use one search with filter words. The Nodes tab and the guide have a Filter button with a popover and chips. After and Before add a node with its wire, in one undo step. The action library.filter sets the filters from words.
- **01:13** `79d8696` Climate: the notice for a small world uses the approved words (1 files)
- **01:09** `591356f` docs: correct the help texts and node pages that said the wrong thing (waits for the words) (47 files)
- **01:07** `de789f7` Notices for settings and wires without effect (their texts wait for approval: N2 to N5) (6 files)
- **01:05** `9cd54d9` Refuse a build in which two Outputs write the same file (its text waits for approval: N1) (9 files)
- **01:12** `b9e1cab` tests: correct lint faults in the Output notice test (1 files)
- **01:05** `c5d2099` Missing nodes: table keys, planner and the command Add missing nodes (15 files)
  - The chains table says what a node needs: usual sources, nodes that need one wire, types that are never added, start values and content that only the user can give. The planner in app-core uses the nodes of the graph first, then adds as few nodes as possible, and leaves an input open when two sources are equal. The command puts the plan into one undo step. Tests: each type after each type, random g
- **01:02** `93e1c4f` Hide settings that have no effect because of another setting (7 files)
- **01:02** `7e1eed7` Masks stay between 0 and 1 when they are enlarged, with a mark in the build key (5 files)
- **00:52** `4fc39aa` Build: color TIFF is a color file, no color as RAW, no mesh from color or mask, notice for an Output without a wire (5 files)
- **00:47** `c3129ed` Guide page widget for the Node guide and the tour; the tour in the lesson card (16 files)
  - The page has Try and Use default, and closed parts. The Tutorials window has the tour with its chapters and a search. The project of the tour follows.
- **00:37** `5aa2e8e` guide: node catalog, and one search and filter rule for all node lists (5 files)
- **00:35** `3c5f498` Guide pages: approved texts, their parser, and the order of the tour (26 files)
  - Each node section in docs/nodes has a guide-page block. The page of the Node guide in the panels follows in the next commit.
- **00:33** `9924cb5` Repairs before v1.1.3: empty layer slots keep their number, and safer first wires (45 files)
  - An input that takes many wires now hands the slot numbers to the node (contract row 18), so a removed mask in Color Layers does not move the masks after it. Layer Stack, Switch and the splat maps of Output follow the same rule. An added Output writes the input with the wire. Water Tint does not take a height as Water Depth, and the mask of a blend comes from the node in B. A build of points only i
- **00:22** `4f625e5` Snapshot of part 1 (repairs) as a base for parallel work, tests still running (45 files)

### 2026-12-28

- **20:03** `09c4e8a` Version of a build from the source: 1.1.2, and a test that keeps it right (8 files)
  - The release pipeline wrote the version of the tag into the packages only, so a program built from the source said 1.0.0 and offered an update that it had. packaging/set-version.sh writes all the places; release.sh uses it. A test in xtask compares them with the newest version of CHANGELOG.md.
- **19:57** `b709bda` Merge pull request #41 from kosbrown/claude/next-nodes (0 files)
  - Suggestions under the selected node
- **18:52** `4d1c835` Menu keys: follow F6, and skip a canvas that is not drawn (7 files)
  - The pane chosen with F6 gets Shift+F10 and the Menu key until the pointer moves. A canvas that is hidden, maximized away or behind the Stack tab does not take the keys. The notes say that "Connect from:" can also add a missing source. verify_app_e2e frames the graph before its drag, because a new card now moves the view.
- **18:13** `8351d32` Suggestions: menu keys, wheel, free ports and clearer dotted wires (11 files)
  - The Menu key and Shift+F10 go to the canvas that is in use, also with the pointer on a chip or in another pane, and never open the menu of an old target. The wheel and the middle button move the graph from the suggestions too. The area keeps clear of the ports of other cards and allows for rounding at the edge of the view. Dotted wires have a contrast of 3:1 in both themes. A Library preset comes 
- **17:24** `3a1bc23` Suggestions under the selected node: buttons, dotted wires and menu entries (17 files)
  - The area under the card has the groups Connect from, Add next, Connect to, or Open Build tab. Dotted wires show the suggested connections. The card menu has the same entries, also from the keyboard, where it opens at the card. A new node comes into view with its suggestions. A lesson shows only Add next.
- **16:36** `3224ccc` Suggestions for a node: rules in the wiring module, defaults in the chains table (6 files)
  - Wiring::suggestions gives the groups Connect from, Add next, Connect to and Open Build tab for a node; connect_to and connect_from give them for one port. The chains table has a default next step for each kind of data, so that every node type has one. No user interface yet.
- **07:38** `edf0135` Merge pull request #40 from kosbrown/claude/release-1.1.2 (0 files)
  - Release notes for 1.1.2
- **06:37** `d948e3d` Release notes for 1.1.2; 1.1.1 lists only what it contains (1 files)
- **01:44** `a157e9d` Merge pull request #39 from kosbrown/claude/sea-level-profile (0 files)
  - Side view with a line to drag for the sea level
- **00:01** `676a70f` Side view with a line to drag under the Sea level field (10 files)
- **00:36** `a3f6695` Merge pull request #38 from kosbrown/claude/release-1.1.1 (0 files)
  - Release notes for 1.1.1
- **00:36** `991d9c1` Merge pull request #37 from kosbrown/claude/failure-reason (0 files)
  - Say why a node failed, and how to fix it
- **00:36** `7aaaf7d` Merge pull request #36 from kosbrown/claude/connect-inputs (0 files)
  - A new node connects its inputs

### 2026-12-27

- **21:31** `6f61eba` Changelog: version 1.1.1 (1 files)
  - Also adds the entry of 1.0.1 and the Tidy layout change.
- **21:31** `1859e30` Merge claude/connect-inputs into claude/failure-reason (6 files)
- **21:31** `1b8a80f` Merge main into claude/connect-inputs (8 files)
- **22:24** `35e48ef` Merge pull request #35 from kosbrown/claude/about-update (0 files)
  - About Terrane: a Check for updates button
- **21:24** `7b7eb42` Failure reason: no blocked node without a cause, one issue for one node (2 files)
  - A blocked node whose wires or settings changed is stale, as a node that failed itself is. A node that fails in more than one preview rung gives one issue, that of the last rung, and none when a later rung has a result.
- **21:24** `6ad3f2a` About Terrane: a Check for updates button (6 files)
  - It stands under the version and runs the same check as the item of the Help menu.
- **21:05** `caaff98` Changelog: which source and which inputs a new node uses (1 files)
- **21:05** `0a121a7` UI script autowire: Light Bake after Palette Map, Hydraulic Erosion after a mask (1 files)
- **20:07** `4106f09` Quick-add sweep: check the first wire of a selected node and the open required inputs (1 files)
- **20:06** `004183f` Wiring rules: the later of two near sources, and no control from a selected node (2 files)
- **19:41** `8ae4a64` UI script: reach the section Why it failed with the keyboard (1 files)
- **18:13** `2bf7bb7` UI script autowire: the full text of the message (1 files)
- **18:13** `6baa9f2` Graph: a node added with Tab does not cover the selected card (2 files)
- **19:04** `ca8b505` Merge pull request #33 from kosbrown/claude/native-dialogs (0 files)
  - Use the file dialogs of the desktop
- **18:03** `66fd654` Merge main into claude/native-dialogs; all file dialog words approved (11 files)
- **19:00** `b294dbc` Merge pull request #34 from kosbrown/claude/update-check (0 files)
  - Update check: offer a newer version at start
- **17:56** `bfda28e` Names: the update check reasons are approved (1 files)
- **17:48** `eefea7a` Docs: why a node failed (3 files)
- **17:48** `054f22c` Say why a node failed: what, where, when, why and how to fix (12 files)
  - One text builder (failure.rs) for the inspector banner, the section Why it failed, the Issues rows and the copied details. A blocked node names the first node that failed. One cause gives one issue. No node stays in Computing after a failed preview.
- **17:47** `ff56b99` Core: keep the typed failure of each node in EvalReport (9 files)
  - EvalReport.failures holds the first NodeError and the step region of each failed node, in the reference, parallel and tiled evaluation. A graph issue names the error the node gives; a Receive without a Send has one issue.
- **17:02** `091913a` Docs and UI script: the update offer by keyboard, the failure reasons (3 files)
  - The script checks that Enter does not reach the new offer, then goes to its buttons with Shift+Tab. The failure reasons are proposed names.
- **17:02** `053d557` App: safer update offer, no second download, fewer failure reasons (6 files)
  - Space or Enter cannot start an update that appears while the user works. The browser opens on a thread of its own, so it does not hold up saving, Quit or Restart. The old program uses an update that is already there, links in a prefix that is not on PATH are found and changed, and there are 6 failure reasons in place of 23; the exact cause goes to the log. A release without the needed files opens 
- **17:02** `7b90971` Kit: the keyboard focus never moves to another toast (2 files)
  - A new toast never takes the focus, and its buttons have ids of their own, so the focus does not pass to a button of another toast. Shift+Tab reaches the buttons.
- **16:59** `bbfcbfc` Docs: a new node connects its inputs (6 files)
- **16:58** `8569982` UI script: a new node connects its inputs (1 files)
- **16:58** `beb46d1` A new node connects all its inputs that have one clear source (15 files)
- **16:58** `1b4ec74` Wiring rules: one ranking of the sources for an input (3 files)
- **16:45** `7057dfe` Merge pull request #32 from kosbrown/claude/tidy-wires (0 files)
  - Tidy layout: wires go around the node cards
- **15:06** `1b90b60` Release check also for dependency changes; file dialog words approved (2 files)
  - A pull request that changes Cargo.lock now builds and tests the packages, because a new dependency can change the libraries that the programs need.
- **15:05** `7d389d9` Merge main into claude/native-dialogs (2 files)
- **15:01** `2484890` Graph performance test: long wires around cards while a card moves (1 files)
  - 300 tidied nodes with 555 wires, about half of which skip columns, need about 1000 lanes. The test measures the still view and a card that moves on every frame, under the same 3 ms budget in a release build. Before the last change the moving card took 26 ms; now it takes 2.6 ms when the machine has free cores.
- **14:56** `ff1fb1f` Reference overlay: Browse... opens the file dialog (6 files)
  - The card had only a typed path. The dialog starts at the present picture, then at the document. The texts are those of New from Image.
- **14:55** `2c97225` File dialogs: talk to the desktop portal directly (19 files)
  - rfd reports a dialog that the desktop could not show as a cancel, and it cannot close a dialog. The app now asks the portal itself through zbus, which it has already: - response code 2, a file that is not local and a portal that stops lead to the browser of the app, with a log line; - a cancel in the app closes the dialog, or keeps it from opening; - a failure after a cancel counts for the next qu
- **14:47** `eafa316` Graph: a wire finds the way past a card beside its port, and dragging stays fast (6 files)
  - Where a card beside a port overlapped the next card, the router passed both at the height of the port or gave up and drew a plain curve under a card. Now a search over the edges of the cards finds a way to the right if there is one, with less space from the cards when there is no other. While a card moves, only the routes that the change can reach are made again, the layouts of the cards stay, and
- **14:18** `64c5f8a` Docs: update check in README, CHANGELOG and names (3 files)
  - What is sent, how to turn it off, and what Update does. The failure reasons are proposed names.
- **14:18** `92c0d20` UI scripts: the update offer, Later, Skip and the Settings switch (9 files)
  - The releases come from a fixture folder, never from GitHub. The Settings goldens are recorded again for the new row (the dark ones also get the present dark theme tokens). run.sh makes --out absolute: with a relative folder the app used the prefs of the home folder.
- **14:18** `f18459b` App: update check at start and in the Help menu (20 files)
  - The app asks GitHub for the newest release at most once a day and offers it: Update, What is new, Later, Skip this version. Update downloads the package, checks its SHA-256, installs it next to the present one (or replaces the AppImage) and offers Restart, which goes through the save question. Other installs open the release page. HTTPS goes through the curl command, so the app links no TLS librar
- **14:18** `69f50c2` Kit: toasts with several buttons (4 files)
  - A toast can have more than one button (the first is the primary one), its text can change while it is shown, and panels get the toast events of each pass.
- **13:25** `ab17f16` Docs: the file dialogs of the desktop (8 files)
  - The new texts are in docs/names.md as proposed.
- **13:25** `23633db` Build tab: Choose folder... for the output folder (3 files)
  - The chosen folder goes in front of the last part of the output template, so each project and profile keeps its own folder.
- **13:25** `036c9e6` New from Image: Browse... uses the shared file question (3 files)
  - The sheet had a file browser of its own. It now asks like every other place, so it gets the file dialog of the desktop too.
- **13:25** `072973a` Use the file dialogs of the desktop (16 files)
  - Every open, import, save, export and folder choice asks the desktop portal through rfd, on its own thread and over the app window. The app shows a small waiting sheet with Cancel and goes on drawing. Without a portal the browser of the app takes over, in the same question. Scripts, --offscreen, recordings and TERRANE_FILE_DIALOGS=builtin always use the browser of the app. The package copies the se
- **13:18** `375c259` UI tests: card preview goldens with wires around the cards (5 files)
  - The old goldens of card_preview.jsonl showed three wires under cards after Tidy layout. The new ones show them around the cards; nothing else in the pictures changed. graph_tidy_wires.jsonl waits a second before its double-click, which the first slow frames of the real window (tier B) can miss.
- **12:40** `2987ec5` UI script: Tidy layout leaves no wire under a card (1 files)
  - graph_tidy_wires.jsonl opens Island with climate, tidies with Ctrl+L, moves a card, and undoes and redoes both steps. After each step the count of wires under cards is 0.
- **12:40** `3c27611` Graph: find the cards beside a wire by their x position (1 files)
  - The router looked at every card for every wire. The cards are now sorted by x, so a wire looks only at the cards between its ports. With 301 nodes and a card that moves on every frame, the canvas takes 1.9 to 2.0 ms per frame in a release build (it was 2.8 ms; the budget is 3 ms).
- **12:27** `fb0b791` Graph: wires go around the cards they are not attached to (11 files)
  - After Tidy layout a wire that skips a column went under the cards of that column, because a wire was one curve from port to port whatever lay between, and Tidy knew only the nodes. route.rs finds the path of each wire: curves between the columns and level lanes past the cards, 8 pt clear of every card and its note line and 8 pt from the lanes of other output ports. A curve stays in the box between
- **13:14** `37e81d3` Merge pull request #31 from kosbrown/claude/release-pipeline (0 files)
  - Release pipeline: a version tag makes the GitHub release
- **12:05** `499c2c9` Release pipeline: a version tag builds, tests and publishes the release (5 files)
  - GitHub Actions makes the tar.gz, the AppImage and the Blender add-on zip with their checksums, tests the packages and attaches them to the GitHub release. The tag sets the version of the build.

### 2026-12-26

- **22:00** `a825519` Merge pull request #30 from kosbrown/claude/ui-harness-cli (0 files)
  - UI harness: find the terrane command without TERRANE_CLI
- **20:48** `9847886` UI harness: find the terrane command without TERRANE_CLI (1 files)
  - Scripts that build (e2e_build_export, region_build, variants_build, the tutorial lessons) need the terrane command. The app looks for TERRANE_CLI, else a terrane next to terrane-app, and target-app/ has none. So a plain run.sh run failed these scripts with "The terrane command was not found". run.sh now does what tools/ui-golden.sh does: TERRANE_CLI when it is set, else target/release/terrane, bui
- **19:22** `a1fbcc0` Merge pull request #29 from kosbrown/claude/release-1.0.0 (0 files)
  - Release 1.0.0
- **18:19** `be7335c` Changelog 1.0.0: no AppImage file in this release (1 files)
  - The build machine has no appimagetool, so only the AppDir was made. Fact fix of the approved text.
- **18:19** `2bf6da3` README: package size of 1.0.0 (1 files)
- **16:08** `7bc400c` Globe view test: run it only with the trial nodes (1 files)
  - The script tests/ui/globe_view.jsonl ends on tests/fixtures/trial-landscape.terrane, which uses the trial nodes. Without the feature trial-nodes (as in `cargo xtask ci`), the app does not know these nodes, so `graph.view_node` is refused and the test fails. The UI suite builds the app with the feature and runs the same script, so the coverage stays.
- **15:31** `bd998e9` Release 1.0.0: changelog and names row approved by the owner (2 files)
  - The 1.0.0 section is the text the owner approved ("Approve all 5"), with the globe view, workspace layout and map styles in it and the known issues of the layout and the globe. The names row "Blender add-on in the package (new)" is approved.
- **15:30** `ec36b3d` Merge origin/main (globe view #28) into the release branch (3 files)
- **12:02** `c06fd50` Merge pull request #28 from kosbrown/claude/globe-view (0 files)
  - Viewport: Globe view
- **10:22** `7a96a91` Globe view docs: toolbar button, and the real name of the hashes file (2 files)
  - The Globe item is a button in the viewport toolbar after the layout merge (it was a header chip). The flat view hashes are in crates/terrane-view/tests/golden/flat-hashes.txt.
- **10:22** `442a2d8` Globe view test: the outline keeps its size, and the disc has no holes (1 files)
  - the_outline_is_smooth_without_multisampling also checks that the outline radius matches the sea sphere (within 1.5 px, round within 3 px) without relief, that no background shows inside the disc, and that every pixel stays opaque. A shrunken globe or a halo now fails.
- **10:19** `1f26a56` Merge origin/main (PR #27, map styles) into the Globe view (5 files)
  - Conflicts: dispatch.rs is_enabled keeps the globe arms (view.globe, tools on the globe) and the map style arms (file.export, file.export_color_image, map style actions); names.md keeps the globe row and the map styles rows; devlog.md from main, generated again.
- **09:42** `d2bc03c` Globe view: smooth outline without multisampling (9 files)
  - The software adapter draws without MSAA, so the globe outline against the background was a staircase. Each Globe fragment now gets an analytic coverage: how far its view ray, past the fragment, dips under the outer surface (ground, or the sea where it is drawn), in pixels. The Globe terrain pass (its own pipeline, alpha blended) and the sea shell blend with it. The flat and 3D views keep their pip
- **08:55** `8c23873` UI scripts: layers.jsonl expects the wired layers (since the inspector shows them) (1 files)
  - Since the inspector shows the wired layers, the script expected the old empty list. The app is correct; the script was out of date.
- **08:55** `a8f0554` Merge origin/main (workspace layout #26, map styles #27) into the release branch (4 files)
- **09:53** `98a76b1` Merge pull request #27 from kosbrown/claude/map-styles (0 files)
  - Map styles: natural export look, old map and inverse greyscale
- **08:23** `2e67ae9` Merge origin/main into the Globe view: workspace layout and M5 (10 files)
  - Conflicts resolved: - viewport toolbar: the Globe item and its 2:1 hint move into the new strip, after Sun; Ortho / Persp of the strip follow the Globe camera when the globe is shown. - camera gizmo: on the globe no flat view is current and north is up (gizmo_with). - View tab: the Sun section is the shared sun_ui; the "Not in the Globe view." caption under Shadows moves into it, so the Sun menu s
- **08:15** `32965c3` Globe view: names approved (2 files)
  - The owner approved the Globe view names on 2026-12-25.
- **07:57** `1264fcf` Merge origin/main (PR #26, workspace layout) into the map styles branch (8 files)
  - lib.rs keeps both modules (layout, map_style); devlog.md is regenerated.
- **08:56** `609c783` Merge pull request #26 from kosbrown/claude/workspace-layout (0 files)
  - Workspace layout: viewport first, node library, properties panel and work theme
- **07:23** `7dc98d9` Merge origin/main into claude/workspace-layout (4 files)
  - Brings in the GPU cache-hit count of PR #25 and the import fix of PR #24. sidebar_ui.rs keeps both new tests; devlog.md is generated again.
- **07:22** `6a1cf4a` Merge origin/main (PR #25, GPU cache hits) into the map styles branch (2 files)
  - devlog.md is regenerated.
- **07:22** `e16cce8` Names: map style guide tips, menu help texts and graph notes (approved) (1 files)
- **07:22** `d012d5d` Names: workspace layout words approved by the owner (2 files)
  - Rows "Workspace layout help texts", "Workspace layout cards and graph header" and "Workspace layout library and properties" change from proposed to approved. The layout README lists the deviations that the owner accepted.
- **05:51** `f6c132f` Workspace layout review: toolbar buttons take a click on the full 44 pt bar (3 files)
  - Spec section 6 gives each toolbar button a hit area of the full bar height (44 pt). The buttons took a click only on their 26 pt frame. Two bands above and below each enabled button now also take the click. The bands are not focus stops, not AccessKit nodes and not HitRegistry targets, so the Tab order and the scripts do not change. New test: a_toolbar_button_takes_a_click_on_the_full_height_of_th
- **05:35** `f53c4db` Workspace layout: proof and README (5 files)
  - docs/dev/layout holds the before and after sheet (main screen dark and light at 1600 x 1000, 1280 x 800, graph, library, properties), a 21 s video of the layout and its script, and a README: what changed, how to use it, the shortcuts, the known limits and the test results. README.md links it in a new section "Workspace layout".
- **05:25** `853a471` Properties: "Last run" takes its own line when the narrow panel has no room beside the tags (2 files)
  - At 1280 x 800 the properties panel is 280 pt wide. A renamed node has three tags (type, category, compute), and "Last run" with its time overlapped the compute tag. The header now measures the room left beside the tags and puts "Last run" on the next line when it does not fit. At 320 pt it stays on the line of the tags, as before.
- **04:11** `21ddb50` UI scripts: layout_panels checks the saved sizes after a restart; open_fixture also runs at 1280 x 800 (4 files)
  - run.sh reads two new header lines: "# also-at: WxH" runs a script once more at that window size, and "# restart-with: FILE" runs a second half in a new app process with the same prefs. layout_panels.jsonl now also drags the graph splitter and hides the properties panel; layout_panels.restart.jsonl checks that the sizes come back. open_fixture.jsonl runs at 1280 x 800 too (layout spec risk 5); its 
- **03:57** `266648c` Workspace layout G4 review: stale "?" button wording in comments and the Guide 2 notes (4 files)
  - The two "?" Node guide buttons are now the links "Open in Node Guide". Update the doc comments and the Guide 2 README line that still named "?".
- **03:57** `4f02629` Workspace layout G4 review: test that F1 in the library wins over the selected graph node (1 files)
  - F1 is a global key, so the keymap also asks for the Node guide of the selected graph node in the same frame. The new test pins the order of the two requests: the library's request comes last, so the guide shows the highlighted library node.
- **03:29** `579e6ae` Names: library and properties words of the workspace layout (proposed) (2 files)
- **03:29** `05d68f0` Properties: header block with tags, help and Open in Node Guide, Card preview toggle, Changed marker, folded group values (5 files)
- **03:29** `3974184` Library: filter pills, 28 pt rows with pack or In graph, Open in Node Guide link (F1) (3 files)
- **03:29** `14f1619` Kit: Link control (accent text, 24 pt target, AccessKit role link) (1 files)
- **02:48** `6d9a32b` Workspace layout G3 review: lesson 2 script for the new card size (1 files)
  - tutorial_lesson2.jsonl failed in tiers A and B at step 9: it asserted that the Palette Map card is out of the graph view. With the 168 pt cards and Frame All that also fits the frames, part of the card is now in view at the right edge, so the tutorial finds its target. The step still asks the user to press F, and the script still presses F and waits for the target. The assert now checks only the s
- **02:27** `b5b9586` Workspace layout G3 review: tier B goldens of card_preview and new_template (4 files)
  - The G3 work re-blessed only the tier A editor goldens. Tier B of card_preview.jsonl and new_template.jsonl failed on the old card layout (33 % and 10 % of the pixels differ). The new goldens show the intended layout change: the picture on top, folded optional ports, the footer and the graph header with the count, the zoom and the icon buttons. The tier B viewport_top.png differed by noise only and
- **01:42** `9a56503` Release 1.0.0: changelog draft (1 files)
  - CHANGELOG.md with the section "1.0.0 - unreleased (draft: the owner approves the text)": highlights, fixes after the M5 build, the package, system needs, known issues and the licence. Map styles, Globe view and the workspace layout are marked "(merges before the release)".
- **01:42** `f665075` Release 1.0.0: a document written by 0.1.0 still opens and builds the same (1 files)
  - New test terrane-cli/tests/old_documents.rs. The fixture tests/fixtures/m2/N01.terrane keeps the generator line of 0.1.0. The test checks that `terrane info` knows every node type, and that `terrane eval` of its Output gives the same PNG bytes as the same document with the generator line of this version.
- **01:42** `46ceb23` Package: ship the Blender add-on (6 files)
  - `cargo xtask package` puts the Blender add-on into the package as share/terrane/blender/terrane_live_link-<version>.zip: the folder terrane_live_link/ with its Python files and its LICENSE (GPL-3.0-or-later), the form that Blender's Install from Disk reads. The licence text also goes to licenses/blender-addon/LICENSE. The zip is reproducible: entries sorted by name, stored, the time of the last co
- **01:25** `01f3fe9` UI goldens: card_preview and new_template editor for the new card layout (4 files)
  - The cards have the picture on top, folded optional ports and a footer; the graph header has the count, the zoom and the icon buttons. Looked at before and after: the change is the intended layout change.
- **01:25** `b3d1384` Graph: reveal added nodes, ellipsis for long titles, Frame All includes frames (4 files)
  - A node added from the library, the Nodes tab or graph.insert goes below the lowest card with room for a card with a preview, and the graph pans to it when it is out of view. A long card title and a long category word end in an ellipsis; the time in the footer is drawn first and keeps its place. Frame All also fits the frames, so their title bars stay in view. The legend on the canvas sits on a pla
- **01:25** `2b8d145` Graph: cards keep their ports in place when they open; script drags reach folded ports (8 files)
  - An open card keeps the ports it showed folded at the same place and adds the hidden ports below them. The tutorial names all the ports a step needs (its target and both ends of the wires it waits for), so folded cards show them. A script drag to a port of a folded card first moves the wire over the card, waits until the card opens, then aims again at the port. Lesson 4 drops the Layer Stack at an 
- **01:21** `df62878` Blender add-on: GPL-3.0-or-later licence (14 files)
  - The owner chose this licence on 2026-12-25 ("Add-on under GPL"). Blender's Python interface is GPL, so a distributed add-on is expected to be GPL-compatible. Only tools/blender-addon changes licence; the Terrane app and the rest of the repository stay proprietary. - tools/blender-addon/LICENSE: the GNU GPL version 3 text, unchanged. - Every Python file of the add-on starts with the SPDX line GPL-3
- **01:19** `440a936` Release 1.0.0: version number (120 files)
  - - [workspace.package] version 1.0.0 (every Terrane crate), Cargo.lock and the lock of tools/bench follow. - The 101 examples and 13 templates in assets/ carry the generator line "terrane-core 1.0.0". The loader ignores this line; nothing else changes. - The test fixtures under tests/fixtures keep "terrane-core 0.1.0": they are documents written by 0.1.0 and must still open. - README: the package f
- **02:18** `0fd49e0` Merge pull request #25 from kosbrown/claude/fix-gpu-upstream-routing (0 files)
  - Eval: count GPU work taken from the cache (stream_mask_gpu passes again)
- **01:16** `18d9dd8` M5 report HTML and plan.json: stream_mask_gpu is fixed (match the Markdown) (3 files)
  - The HTML copies of the M5 report and plan.json (planMarkdown and the M5 and GP7 notes) still said that stream_mask_gpu fails; planMarkdown no longer matched docs/PLAN.md.
- **00:18** `44ab8f6` Eval: count GPU work taken from the cache (gpu_cache_hits) instead of clearing it (8 files)
  - The cache clear after the kernel self-test (7f5db76) made the request run the S-level steps a second time: the HR8 GPU eval at 256 px went from 24-26 s to 48-50 s, only to make a job counter honest. Reverted. The eval report now counts gpu_cache_hits: cache hits of steps planned on the GPU (the backend is part of the cache key), so their value is a result a GPU kernel made. Counted in the sequenti

### 2026-12-25

- **22:48** `6e2037c` Names: card and graph header words of the workspace layout (proposed) (2 files)
- **22:48** `4b21351` Graph: new card layout, graph header and mini map (16 files)
  - Cards (L5): 168 pt wide, the preview picture under the 24 pt header (fills the width, cut at top and bottom, a mode tag for non-colour outputs), 18 pt port rows, then a folded row "+3 inputs, +2 outputs" for the ports a folded card does not show (wired ports, required inputs and the first output stay). A click on the folded row opens the card; a wire held over a card opens it too. The footer has t
- **22:48** `a23153e` Cards: preview on for new nodes, off above 40 nodes (5 files)
  - A node added by quick add, Add next, the Start here card, graph.insert or a connect step gets its card preview in the same undo step (hillshade for a height output, grey for a mask or a value; none for Convert adapters and path or points nodes). Above 40 nodes the preview stays off and the graph shows a status notice. The tutorial card names the port of its step, so a folded card can show it.
- **22:44** `554dc38` M5 report: the cost of clearing the cache after the kernel self-test (1 files)
- **21:59** `7f5db76` CLI: the kernel self-test leaves no steps in the cache (stream_mask_gpu passes again) (4 files)
  - The GPU test stream_mask_gpu failed since GP7 with "the noise did not run on the GPU" (gpu_jobs 0). The engine's GPU routing is correct (plan rule 30: the inputs of prepare run on the CPU, tile-phase inputs on the GPU). The cause was the CLI's interim kernel self-test: since GP7 Hydraulic Erosion has a kernel, so it is self-tested at 128 px. Below the S of a Global node the levels run at S whateve
- **21:12** `92008c1` Workspace layout G2 review: lessons name the viewport toolbar (5 files)
  - The view header with its loose chips is gone: Layers is now in the viewport toolbar. Four lessons still said "Click Layers in the view header." They now say "Click Layers in the viewport toolbar." (the approved word of spec section 11). The lesson tests pass.
- **21:11** `e3bfc23` Workspace layout G2 review: a cut toolbar label shows its whole text on hover (1 files)
  - In a narrow viewport the viewed node ("Viewing: ...") is cut with an ellipsis. Sighted users could not read the rest of it: the item had no hover text. An item whose text is cut now shows its whole label as its hover text, as icon-only items do. A test hovers the cut item in a 480 pt strip and finds the hover text.
- **21:09** `7d1c357` Workspace layout G2 review: the camera gizmo stays dark in the light theme (1 files)
  - Spec section 3 says the gizmo is always dark, and the approved light mock-up shows a dark gizmo. The gizmo took the theme tokens, so it was light in the light theme. It now takes the dark set with the accent preset and Increase contrast of the theme. The direction letters use #C9CCD3 (spec section 3: 9.45:1 or more over any sky). A test checks the tokens for both themes, every accent and Increase 
- **21:07** `ec21344` Merge origin/main into the map styles branch (13 files)
  - Brings in M5 (PR #22), the sea fix, Generate heightmap kinds, guide lessons 4 and 5 (PRs #19 to #21), the tiled world edge test (PR #23) and the save fix (PR #24). Conflicts: action ids, the File menu and the panel of an action keep both sides (Export color image and Live link to Blender); names.md keeps both option tables; carto.md and render.md keep main's guide tips and add tips for Value Lines
- **21:06** `5b1d7fe` Map styles: the owner approved the names (2 files)
  - The owner approved all map styles names on 2026-12-25 ("Approve both"). The status of each row in docs/names.md changes from proposed to approved.
- **22:05** `e98046b` Merge pull request #24 from kosbrown/claude/fix-save-target-document (0 files)
  - App: a finished save changes only the document it saved
- **20:53** `e7cc2dc` Layout L4: re-bless the viewport pane goldens (54 files)
  - The viewport pane goldens now show the toolbar strip and the round camera gizmo in place of the chips and the 3 x 4 compass. A pixel comparison with the old goldens shows no change outside the strip and the gizmo: the terrain images are the same. Goldens: viewport_presets (24 per tier), viewport_topographic (2 per tier), water_view (2 per tier) and new_template viewport_top, tiers A and B.
- **20:33** `9cb2384` Layout L4: viewport toolbar strip, round camera gizmo, progress line (5 files)
  - The loose viewport chips become one 40 pt toolbar strip at the top of the viewport (inset 8 pt, the viewport_bar fill): the viewed or pinned node, a separator, the display mode menu button ("Lit": it opens the Display mode menu with the nine modes), Layers, the "No color for this height" warning, Sun (the Sun section of the View tab), the computing and tiles badges; on the right Ortho / Persp, Fra
- **20:17** `acbdf5b` Save fix review: test an import read while another document opens (1 files)
  - The change of "Add to this document" to "Ask" when another document opens during the read had no test. The new tier-A test starts an import into the open document, replaces the document while the file is read, and checks that the sheet asks and nothing is added. It fails without the check in import_flow.rs.
- **19:57** `5ddc69e` Fix save completion renaming a newly opened file (5 files)
  - A file job now applies its result only to the document it started for (the document generation of AppState::replace_document). - Save: when another document was opened or made before the write finished, that document keeps its own name, path and dirty state, and the autosave is not discarded for it. The file still goes to the recent files; errors are still reported. Before, the next Save wrote the
- **19:21** `87a1904` Workspace layout G1 review: properties panel growth stops at its limit (2 files)
  - The properties panel grew each frame while its content did not fit, and asked for a new frame each time. Content wider than 440 pt, or a window where the narrow-window rules keep the panel small, made the app repaint without end. The growth now stops at the largest width and when a wider panel cannot show. A test checks both cases.
- **19:21** `4389795` Workspace layout G1 review: menu bar takes the window colour (1 files)
  - Spec section 3 gives the window token to the menu bar and the status bar, and the panel token to the toolbar. The menu bar used the panel colour, so it did not match the approved renders. A test checks the bar colours in both themes.
- **19:58** `384c133` Merge pull request #23 from kosbrown/claude/fix-tiled-world-edge (0 files)
  - Engine: tiled builds match one-tile builds at the world border
- **18:57** `a2969ce` Layout L2: re-bless the pane goldens and add the layout_panels script (67 files)
  - The viewport is now 1024 x 544 pt, the graph 1024 x 360 pt and the node library 256 pt wide at 1600 x 1000, so the pane goldens of card_preview, new_template, water_view, viewport_presets and viewport_topographic (tiers A and B) change size; the content is the same. The new script checks the default sizes, the rail, hide and show, maximize and restore, an edge drag and Reset layout through the /ui
- **18:41** `1f5ebb9` Names: workspace layout words (approved) and its help texts (proposed) (2 files)
- **18:40** `6dff737` Layout L2 and L3: panel sizes, rail, splitter, maximize, saved layout (12 files)
  - L2: the menu bar is 28 pt, the toolbar 44 pt and the status bar 24 pt. The node library is 256 pt wide (240 pt in a window narrower than 1440 pt), 200 to 360 pt; the properties panel is 320 pt (280 pt), 280 to 440 pt. The graph takes 40 % of the centre height (on the 8 pt grid), at least 160 pt, and the viewport keeps at least 480 x 240 pt. The library and properties edges and the splitter above t
- **18:40** `f293f9d` Layout L1: rustfmt of the viewport bar contrast test (1 files)
- **18:39** `9f670dd` Tiled world edge: test that a Halo node after a context node matches one tile at the world border (1 files)
  - The map styles verify found tiled builds that differed from one-tile builds in a band of up to 6 px along the world edge (Inverse grey colour: 67 px; Value Lines on the Water Bodies water type: 31 and 46 px; Grow 40 m on Water Bodies sea: 56 px; Slope on the Water Bodies height: 3,227 px). That CLI was built from a branch without a84d53b. With a84d53b (the Pull world field is grown to every footpr
- **17:07** `4cf2cc2` Layout L1: dark work theme tokens and the viewport bar token (15 files)
  - The dark set gets the work theme of the approved layout: deeper neutrals with a small blue shift (hue 215), lighter secondary text. Accent, status, kind and category colours do not change. New token viewport_bar (window colour at 88 % dark, card at 92 % light) for the bars over the 3D view, with a contrast test over the darkest and lightest sky. theme.css follows the tokens. The five dark ui-kit s
- **17:58** `d134057` Merge pull request #22 from kosbrown/claude/m5-build (0 files)
  - M5: End phase, climate pack and GPU second set
- **16:26** `40b21e8` M5 merge review: the app lesson test expects the 5 lessons of main (1 files)
  - PR #21 added the lessons from-scratch and how-nodes-work, but the terrane-app test every_tutorial_lesson_is_valid_in_the_app still expected 3 lessons, so it failed on main and on this branch.
- **16:25** `ecd919f` M5 merge review: plan.json takes main's PLAN.md water changes (1 files)
  - The merge kept the PLAN.md text of PR #19 (flat water at one level, set_water with WaterInput) but planMarkdown in plan.json still had the old text. planMarkdown is now identical to PLAN.md again.
- **15:56** `14bab39` Globe view: proof and README (4 files)
  - docs/dev/globe/before-after.png: the flat view and the Globe view of the same planet map (Sphere Noise, 8192 x 4096 m), both poles close with 4x relief, the date line in the centre and a square terrain. docs/dev/globe/globe.mp4: one turn round the planet, 12 s, 300 frames rendered with the software adapter (H.264, yuv420p). README.md: how to use the Globe view, what it shows, its limits, the propo
- **15:45** `b2524aa` Globe view verify: globe_controls checks that Auto off keeps the relief (1 files)
  - After Auto off the relief must stay at the Auto value of the Planet template (about 0.12), not jump to 1.
- **15:15** `dfa375c` Globe view verify: Auto off keeps the relief on screen (2 files)
  - The Relief slider showed x1.0 with Auto on, and switching Auto off set the relief to 1.0: on the Planet template that is about 19 times the Auto relief (0.054), so the globe turned into a lumpy shape at once. The viewport now gives the relief in use to the View tab (LayersInfo.globe_relief); the slider shows it with Auto on and starts from it when Auto is switched off. New kittest auto_off_keeps_t
- **15:15** `86db097` Globe view verify: the Globe chip is readable in the light theme (1 files)
  - An accent chip of the viewport header (Globe when on, Pinned) was filled with the translucent selection tint. Over the dark viewport image the light theme's accent text then had almost no contrast: Globe could not be read (seen in the light screenshot of globe_controls.jsonl). Chips now have an opaque fill: the card colour, with the accent tint on it for an accent chip. New test chip_text_is_reada
- **15:06** `49f3f99` Globe view verify: UI script of the controls; globe_view waits for the save (2 files)
  - New script tests/ui/globe_controls.jsonl (tier A and B): View > Globe, the Globe chip off and on, scroll and Frame (the framed globe height comes back), the View tab with Auto off and the Relief slider enabled, the dark and the light theme, Alt+G back to the flat view. globe_view.jsonl failed 1 run in 3 in tier A: the save runs on a worker and the document was not dirty, so the wait for /doc/dirty
- **14:52** `5da3a56` M5: rustfmt of the explainer status count (1 files)
- **14:52** `9f783fe` M5 merge: Node guide pages for the climate pack and the M5 nodes (5 files)
  - The Node guide of main (PR #21) reads the tips of each node from docs/nodes/<pack>.md and checks that every registered node has a section with good tips and an example. The M5 nodes had no tips and the climate page was not in the list. Add climate.md to the guide pages (21 pages, 21 packs in the search) and tips for Climate, Weather State, Terrain Resynthesis, Road Network and Water Flow.
- **14:35** `bc20a89` Globe view verify: the View tab scrolls, so the Globe section is in reach (1 files)
  - The inspector puts only the Node tab in a scroll area. The View tab got taller with the Globe section (its last section), and in a 1600 x 1000 window the Globe switch, Auto and Relief were below the window: a click or the wheel could not reach them (found with the new UI script globe_controls.jsonl). shared_view_tab_ui_with now puts the tab in a vertical scroll area, as the Node tab. New kittest t
- **14:30** `a6a9d27` Merge origin/main (PRs #19 to #21) into the M5 branch (15 files)
  - Main adds the sea fix (#19), the Generate heightmap kinds (#20) and the guide lessons 4 and 5 with graph hints and the Node guide (#21). Conflicts resolved by keeping both sides: crates/terrane-nodes/tests/names.rs (the M5 OPTION_TARGETS and the Guide 2 and Generate heightmap kinds targets), docs/names.md (the four approved M5 rows and the approved Guide 2 node guide row), docs/nodes/form3d.md, ro
- **14:28** `70590a2` M5: the owner approved the names (11 files)
  - The owner approved the four M5 name rows on 2026-12-25 ("approved"): Climate node labels, Climate template, Hydraulic Erosion droplet options, Live link to Blender. docs/names.md: the rows read approved. README, PLAN.md, plan.json (planMarkdown in sync; milestone M5 done, PR #22; M5 packages done), features.toml (the eight M5 rows are proved), the M5 report (Markdown, HTML, standalone HTML) and DE
- **14:26** `a05181b` Map styles: proof sheet and README (2 files)
  - docs/dev/map-styles/overview.png: the Natural, Old map and Inverse grey looks on the demo archipelago (2000 px exports), a close-up of the Natural coast, rivers and lakes, the Map style buttons and the Export color image sheet (Terrane output only). README.md: what was added, how to use it, the proposed names, the look measures (Natural and Inverse grey MATCH on every measure of map_stats.py), the
- **14:09** `19d022d` M5 final: M5 report, plan and devlog (25 files)
  - M5 report (Markdown, HTML, standalone HTML) with the final CI numbers (3787 passed, 1 failed: GPU test stream_mask_gpu, open for GP7 with E1; 55 ignored), the UI suite in tiers A and B, the package and clean-environment test, the climate comparison, GPU parity, the four proposed name rows and the open items. PLAN.md and plan.json: M5 and its 11 packages built, not merged; what is next. DEVLOG: M5 
- **12:42** `813c820` Map styles verify: test that undo and redo of each style keep the height chain and that re-apply leaves one style (1 files)
  - Applies Natural, Old map and Inverse grey in turn on a generated Island: every node upstream of the height Output is unchanged, undo restores the graph, redo gives the styled graph and settings again, and after the three applies there is one style frame, one colour Output and one Water Bodies node.
- **11:59** `28c064d` Map styles match 3: darker lakes with a bright shore, the larger rivers from the flow, trees as separate bumps in clumps (4 files)
  - Natural: lakes in one blue (18,98,150) with a thin bright band inside the shore; the larger rivers (flow from 0.2) drawn before the sea floor; tree dots capped at a largest size with a dark edge and a lighter crown, woods noise at 1.5 % of the width; dense vegetation #8c9042. flow_rivers_from takes the flow limit (Old map and Inverse grey keep theirs). All map_stats.py measures pass at 2000 px on 
- **11:57** `972de7d` Globe view verify: the Relief slider is named, registered and full size (1 files)
  - The Relief slider of the View tab was a plain egui slider 20 points high: under the 24-point minimum target, without a name for AccessKit (the Relief label was not linked to it) and not in the HitRegistry, so UI scripts and probes could not find it. It is now 26 points high (dense control height), labelled by Relief and registered as a slider. New kittest the_globe_section_draws_in_both_themes (da
- **11:40** `f8b41fb` Globe view look 3: no colour or shading step at the date line (5 files)
  - The close look at the date line showed a step of one pixel in the shading (about 10 times the step of the next columns) and, with flat relief, in the colour. The normal reads the height one level pixel to each side; past the date line globe_row_height clamped to the edge column in place of the other side, so the slope on the two sides of the line was not the same. It now wraps an x outside [0, W] 
- **11:27** `3afae41` Globe view look 2: no background through shallow sea at the edge of the globe (8 files)
  - With a large relief the background showed through in short lines along the outline of the ground near the edge of the globe (9 pixels in the 4x relief view of the look planet, 28 at double size). There the view ray passes the coast, where the water is shallower than the drawn minimum depth, and then leaves the sea shell with no ground behind: the shallow fragment was discarded and the ground was n
- **11:05** `7a6b543` M5 final: fix range_histogram snapshots for the wider value field (3 files)
  - d8e7a25 adds 2 points of slack to the value field, so the field is 1 px wider and the track 1 px shorter; the snapshot test failed in both themes (418 and 423 pixels). No other change. Before and after: docs/dev/m5/range-histogram-snapshot-before-after.webp.
- **11:04** `10ccdc5` Globe view look 1: the sea shell is drawn on its near side only (3 files)
  - The sea shell pipeline has no face culling, so between the outline of the sea floor and the outline of the shell (nothing hides the far side there) the far side of the shell was drawn too: a second, darker sea over the first, a dark ring at the edge of the globe with a step where the floor ends and a bump where far nodes were culled. fs_globe_sea now discards the far side (view direction away from
- **10:31** `6a72cf2` Map styles match 2: darker coast edge and dark open-sea patches, more dry ground and rock, finer water grain and narrower glow in Inverse grey (2 files)
  - Natural: a dark band of the sea along the coast (Value Lines on the sea side, on the floor colour only), large dark patches on the open sea after the Water Tint (a large noise times a Band Select on the water depth from 0.3 of the sea depth of the world), a lighter sea floor, rock from 53 degrees with softer land classes, more dry ground (threshold 0.6, opacity 0.45) and ambient 0.035. Inverse gre
- **09:37** `b8f4c9e` M5 verify security: live-link add-on checks the connection file's owner, mode, socket path and token (2 files)
  - A connection file that another user owns or can change is refused, so another user cannot send the add-on to a server of theirs. A Unix socket path that is not text, and a token that is not printable ASCII, raised TypeError or UnicodeEncodeError, which escaped LinkError and the add-on's timer; they are now LinkErrors. Ports in non-ASCII digits are refused.
- **09:31** `a31fe5e` Merge origin/main (Generate heightmap kinds, guide 2) into the Globe view (6 files)
  - # Conflicts: #	crates/terrane-app-core/src/menus.rs #	crates/terrane-nodes/tests/names.rs #	docs/names.md
- **10:17** `0ddfcbc` Merge pull request #21 from kosbrown/claude/guide-from-scratch (0 files)
  - Guide: build a terrain from scratch, Node Guide, suggestions
- **09:05** `63c0ffa` Globe view: UI script and app test (2 files)
  - tests/ui/globe_view.jsonl (tier A): the Planet / Material Tile template, Alt+G, no hint for the 2:1 map, drag and wheel, both poles, save and open again (the globe and its camera stay), the hint on a square terrain, Alt+G back to the flat view with the flat camera kept. crates/terrane-app/tests/globe_view.rs runs it with terrane-app --offscreen and checks the screenshots.
- **09:05** `160b7d2` Globe view: camera caption, gesture hints and compass on the globe (5 files)
  - In the Globe view the camera caption names the point under the view centre ("Camera: globe, longitude 30° E, latitude 20.0° N"), the Navigate hints say "Drag to turn the globe · Scroll to zoom · Double-click to go to a point" and the compass selects no flat preset, with north up. New texts are added to the proposed Globe view row of docs/names.md.
- **08:43** `0ae4530` Map styles match 1: fix empty mask slots and the grain range of the style buttons, finer demo relief (6 files)
  - The engine gives Color Layers the sources of layer_masks in slot order without the empty slots, so the Old map and Inverse grey buttons gave one flat colour (the masks of the upper layers moved down; the top layer covered the map). StyleChain::fill_mask_gaps puts one Constant node (mask 1) in each empty slot under a used one; recipe() calls it. The grain ramp of the Natural button had the default 
- **08:36** `170d9c2` Merge origin/main (Generate heightmap kinds) into the guide (4 files)
- **09:35** `89b0a0f` Merge pull request #20 from kosbrown/claude/gen-kinds (0 files)
  - Generate heightmap: six new kinds
- **08:30** `f625415` M5 final: fix card_preview goldens for the 3 px wider inspector (4 files)
  - The inspector of Palette Map is 3 px wider after the M5 inspector width fixes (d8e7a25, 8675ef7), so the graph editor is 1053 px, not 1056 px, and the size check of the four editor goldens failed in tiers A and B. The pixels of the editor are the same (0.27 to 0.31 % differ, rule 1 %). Blessed again; the script passes in both tiers.
- **07:56** `2a55586` Guide 2: the owner approved the names; lessons row lists the end of the Output warning (1 files)
- **07:56** `622ffb9` Merge remote-tracking branch 'origin/main' into claude/gen-kinds (0 files)
- **07:56** `5794e9c` Gen kinds: the owner approved the names (1 files)
- **07:54** `ae6648a` Globe view: only Navigate on the globe, panel tests (3 files)
  - The tools Move, Rotate, Scale, Path, Paint and Region are disabled while the Globe view is shown (they edit in flat world metres). Panel tests: the hint for a terrain that is not 2:1, Flat 2D keeps the globe off and says why, the Globe view ends other tools, drag, wheel and double-click move the globe camera and not the flat camera.
- **07:54** `3555ba3` Globe view: the sea shell is the Water layer (2 files)
  - The sea shell of the Globe view is drawn only with the Water layer on, as the flat water. New GPU test the_sea_shell_is_the_water_layer: Water off draws no sea node; over the sea the centre pixel changes and is blue, over land it does not change.
- **07:54** `cb948b8` Globe view: flat render hashes after the sea fix (1 files)
  - The sea fix (main 929d842) changed the flat renders water_iso and water_persp. Their hashes are recorded on a clean checkout of origin/main with the hash test of 8d1272b; every other flat hash is the same on main. With these hashes the merged Globe view branch renders every flat golden bit for bit as main does.
- **07:23** `b4920e9` M5 final: fix settings_performance for the longer GPU self-test list (1 files)
  - The six M5 GPU kernels make the self-test list of Settings > Performance longer, so Run self-test and Run benchmark are below the visible part of the window (the script failed in tiers A and B). The script now scrolls to the end of the page to check the two buttons and back. Passes in both tiers.
- **07:07** `77461cc` Merge origin/main (flat sea and lake surfaces) into the Globe view (5 files)
- **07:07** `c114ecc` Globe view: render bridge (1 files)
  - The render bridge draws the Globe view when the frame asks for it (render_globe with the panel's globe camera and relief), reports the radius, relief, 2:1 check and node count to the panel, picks a point on the globe for the double-click focus and splits draped lines into 1 degree pieces so they follow the curved surface.
- **07:07** `a5774ec` Globe view: viewport panel, View menu and Alt+G (11 files)
  - The viewport panel gets the Globe view: ViewOptions.globe and globe_relief (saved in viewport.view), a globe camera (viewport.globe_camera; drag turns the globe, the wheel changes the altitude, double-click focus, Frame, presets 0-9), the Globe header chip, the hint chip "Best with a 2:1 planet map", the Globe section of the View tab (Globe, Auto, Relief), the probe /panels/viewport/globe. View > 
- **06:48** `0e3a15f` Map styles natural: keep the Value Lines rows of 47effc2 in the shared names and example files (3 files)
  - f3b6965 was staged from the tree before 47effc2 landed, so it dropped the lane STYLES rows (Value Lines example, names test target, names.md rows and section) from assets/examples/src/examples.py, crates/terrane-nodes/tests/names.rs and docs/names.md. This puts them back; the three files are now 47effc2 plus the lane NATURAL rows.
- **06:47** `f3b6965` Map styles natural: Relief Shade node, Natural recipe, demo archipelago and colour export test (16 files)
  - Part A of docs/dev/map-styles/design.md (owner's request: a final exported colour image like the first reference picture). - New node render.relief_shade (Relief Shade): a cheap map hillshade multiplied into any colour (Horn gradient in metres, one or three lights, Strength, Ambient, Highlight, an optional Occlusion input, Shadow Color). Halo 1 px, maskable, fmath only, through check_pack with the
- **06:25** `47effc2` Map styles styles: Value Lines node, Old map and Inverse grey recipes (11 files)
  - Parts B and C of docs/dev/map-styles/design.md. New node carto.value_lines (Value Lines): a line mask, either iso-lines of the Value input (contours, depth lines) or lines at set distances from the edge of a mask (coastline, soft edge, ripple lines; Side Both, Outside, Inside; First, Interval, Count up to 16, Width, Softness, Fade; Edge Level for a value without a mask). Sizes in px of a 1024 px m
- **06:12** `6f083fb` Map styles ui: style buttons, export color image, planner and stub recipes (21 files)
  - Part D of docs/dev/map-styles/design.md. One click on Natural, Old map or Inverse grey (inspector Map style section under Refine, on a colour Output and on the style's nodes; Terrain menu; command palette; terrain.map_style_* actions) replaces the colour of the colour Output as one undo step (Apply map style). The planner (map_style/mod.rs) finds the height end, reuses or adds Water Bodies on a br
- **05:53** `c09ee73` Guide 2: proof sheet, lesson 4 video, explainer (4 files)
- **03:59** `fdc8fe9` M5 final: fix the stale Water Flow example picture (1 files)
  - The picture of the HL24 example dated from before the implicit friction fix (fe858d1). Rendered again with terrane examples render --only water.water_flow (256 px, S 256, CPU, 61.4 s under load); streams and ponds now carry more water.
- **02:35** `ac05a06` M5 verify app: new_template goldens list the fourteenth template (5 files)
  - Island with climate (N21b) adds a tile to the Templates tab ('14 of 14 available'), so templates_light failed in tiers A and B (2.4 % of pixels). The Templates-tab goldens are re-blessed after looking at them (the editor and viewport goldens are unchanged), the caption says fourteen, and the script asserts the Island with climate tile.
- **01:48** `8675ef7` M5 verify app: output captions do not break a word in the middle (2 files)
  - Climate's 'Temperature' and Weather State's 'Precipitation' are wider than the 56 px thumbnail, so their captions read 'Temperatu re'. A caption is now at least as wide as its widest word, and the inspector gives every output cell of a node the width of its longest caption word (nodes with short labels keep 60 px cells).
- **01:48** `d8e7a25` M5 verify app: slider value fields with ' mm' or ' %' no longer widen the inspector (1 files)
  - The value field width was measured all in the monospace font, but the drag value draws its unit in the button font and adds about 1.3 points. Climate (Full rain 2000 mm) and Terrain Resynthesis (100.0 %) made the inspector grow every frame past the window edge (real_packs test: pane ends at x 1606 and 1601). The estimate now takes the wider of both measures plus 2 points; the unit test uses the ap
- **01:44** `aac1460` M5 verify determinism: 1, 2, 4 and 7 threads and tiled builds of the M5 nodes (5 files)
  - New test crates/terrane-nodes/tests/m5_determinism.rs: Hydraulic Erosion with Discharge and momentum at the most river rounds, Rock Layers per block (all outputs), Terrain Resynthesis with and without Smooth Joins, and Water Flow give the same bits at 1, 2, 4 and 7 threads, and 3 x 3 tiles (aligned and offset regions) give the bits of the whole. The ignored test tiled_builds_at_2048 makes 2048 px 
- **01:44** `a84d53b` M5 verify determinism: world field covers footprints past the world edge (2 files)
  - In tiled mode a wide Pull footprint reads its input from a world field. The field held only the world, so a footprint that reached past the world edge got clamped values, while the direct request evaluates the input there. Rock Layers (keep scale on the LOD path) at a forced-tiled 2048 build differed from direct at 2.4M pixels, up to 0.61 m, in a band along the world edges (docs/dev/m5/verify-det-
- **01:44** `2a234ef` M5 verify app: Water Flow solves at S 256 by default (2 files)
  - The documented default S of 256 was never used: the engine takes S from the build or preview setting when sim_res is 0, so the example ran at S 512 in the app preview and did not finish in 20 minutes (S 1024 in a Draft 1K build). Water Flow's own sim_res param now defaults to 256; 0 still follows the build setting. A test checks S 256 in a preview and in builds at 1024 and 4096.
- **01:43** `5d692ec` Guide 2 review: the Noise to Wind Sand chain says to use low hills (1 files)
  - Desert walk-through: with the default Noise amplitude (1500 m) Wind Sand only roughens the slopes; with 100 m it makes clear dunes (the Dune Field template uses 80 m). The why text of the chain, shown in the port tooltip and the Node guide, now says: "Wind Sand makes dunes on low hills, so set the Amplitude of Noise to about 100 m."
- **01:43** `aacbeac` Guide 2 review: lesson spotlights on the port to drag from, the kinds list text (4 files)
  - Lesson 4 steps natural-colors and water-depth pointed at the input of the new node (Flow of Palette Map, Water depth of Water Tint), but the card says "Drag from Flow of Hydraulic Erosion": in a long chain the source was out of view and the spotlight did not show where to start. The target and Look for are now the output to drag from. Lesson 5 step kinds: the legend shows the main kinds only, so "
- **01:39** `883b0f5` Gen kinds: proof sheet and README (2 files)
  - overview.png: the new sheet in the app and three seeds of each new kind as hillshaded CPU previews with label and caption. README.md: what each kind makes, how to use it, the proposed names and the tests.
- **01:39** `4916289` Gen kinds verify: a kind whose nodes are not installed is greyed in the sheet (2 files)
  - The kind grid offered every kind even when a node of its chain was missing; Generate then failed. The tile is now disabled (greyed, not pickable); kittest with a registry without Sphere Noise.
- **01:39** `a1826d6` Gen kinds verify: New seed moves the seed's outline turn on the new kinds; tests of the replace, Refine, save, scale and join paths (3 files)
  - New seed on Continent, Archipelago and Atoll set only the node seeds, so the outline kept the first seed's turn (and Continent's range its side): '<Kind>, seed <n>' was not the terrain the sheet makes for seed n. reseed now also moves such values to the new seed's, unless the user changed them; the five M4 kinds keep New seed of M4. New tests: every new kind replaces an Import node without a file 
- **01:34** `11776a0` M5 verify conformance: Climate rule 6 passes with the file-write check (1 files)
- **01:21** `0822d9f` M5 verify security: live-link hello deadline and connection-file link check (2 files)
  - The hello line now has one deadline for the whole line, so a client that sends one byte at a time cannot hold the accept thread. The connection file's temporary file is created new and never follows a prepared symbolic link. New tests for oversize and binary hellos, mapped and link-local addresses and the computer's own network address.
- **01:15** `1f5e78f` M5 verify app: Road Network shows no second width column (1 files)
  - Drawn towns declared a per-knot attribute 'width' that the node never reads (the town size is the knot's own Width). The inspector showed it as an extra, always-zero 'width' column next to Width. A test checks the param has no per-knot attribute.
- **01:05** `b0e57e1` M5 verify climate: 200 km model width for small worlds, ERA5 attribution in help and docs (6 files)
  - On worlds much smaller than 200 km the slope terms of the Tempestarium port ran away on steep terrain (yearly means of 23.6 degC on the default 16.4 km world, 33.6 degC at 2 km). The nodes now run the model at a map width of at least 200 km, the Tempestarium minimum; larger worlds keep their bits. Regression test a_small_rough_world_keeps_a_plausible_climate. The ERA5 attribution is now in the nod
- **00:56** `9df7b6f` M5 verify conformance: Water Flow docs name the implicit friction (2 files)
  - Handoff note: the measured numbers and figures before the friction fix are stale.
- **00:55** `b460f5a` M5 verify conformance: xtask checks the climate crates (1 files)
  - terrane-climate and terrane-nodes-climate were missing from must_be_wgpu_free and from the clippy.toml copy check (reported by N21a, N21b and N21c).
- **00:55** `13b2a6d` M5 verify conformance: rule-6 child timeout can be raised by TERRANE_RULE6_TIMEOUT_S (3 files)
  - The Climate node's rule-6 child replays about 33 model years (about 6 min), longer than the fixed CHILD_TIMEOUT of 300 s, so the file-write part of rule 6 could not finish (N21b unmet item). The default stays 300 s.
- **00:54** `fe858d1` M5 verify conformance: Water Flow friction is implicit, with a structural rule-4 test (1 files)
  - The friction step divided by 1 + dt g n^2 |u*| / h^(4/3) with the predicted velocity u*, which already holds dt g S. So the friction grew with the time step: on a coarse grid (steps of about 20 s) thin sheet flow was up to 27 times slower than Manning's velocity, and the deepest stream at S 64 was 0.06 m against 0.28 m at S 128. The step now solves v (1 + a |v|) = u* (Manning's velocity in the ste
- **00:37** `5086359` M5 verify gpu: bench host work and CPU timing use the same thread count (2 files)
  - terrane gpu bench gave the GPU kernels' host work (GpuCtx::cpu) a pool of all cores, while GP2's calibration timed the CPU node with the app's Auto count (cores - 1). For the GP7 and GP8 kernels most of the job is host work (droplets, level set-up, coarse sweep), so a kernel looked up to cores/(cores-1) faster than in the app and Auto after benchmark could choose it. The bench pool now uses Calibr
- **00:36** `d98aecc` M5 verify security: live-link add-on refuses a bad port in the connection file (2 files)
  - A port out of range or not all digits made socket.connect raise OverflowError, which escaped LinkError and broke the add-on's timer. local_tcp_address now checks the port; the tests add mapped, unspecified, link-local and bad-port addresses.
- **00:06** `e5d7f3a` Guide 2 review: the Output warning says which Write to click (1 files)
  - Desert walk-through: Noise, Wind Sand, Palette Map, then the chip Add next: Output on Palette Map. The chip wires Color into the new Output, but Write stays Height, so the inspector shows "Output writes Height but nothing is connected there." and a beginner does not know the fix. When another input of the Output has a wire, the warning now ends "Below Write in the inspector, click Color." (the wor

### 2026-12-24

- **23:50** `8228330` M5 verify conformance: name rows of HL23 and HL31 get their targets (1 files)
  - The names test proposed_option_rows_have_a_target failed: the proposed rows 'Hydraulic Erosion droplet options (new)' and 'Live link to Blender (new)' had no OPTION_TARGETS entry.
- **23:47** `b3a1d6d` Guide 2 review: the Node guide list uses the headings of the Nodes tab (1 files)
  - The Node guide grouped its list by pack id (AEOLIAN, BASIC, DATAMAPS, FORM3D) and its page caption read "basic · basic · basic.noise". A new user sees other words than in the Nodes tab, where the same nodes are under Landform, Erosion, Water, Wind and snow and so on. The list now groups the found nodes with the sidebar's library::groups (same headings, same order), and the caption is "<heading> · 
- **23:43** `cb511f2` Guide 2 review: the Add next chips never cover another card (2 files)
  - In lesson 5 step 7 (Use a mask) the Slope card dropped below the Landform had its chip row over the Thermal Erosion card, on the spotlighted Area input: a drag to Area would have hit the chip Add next: Thermal Erosion and added a second Thermal Erosion. chip_anchor now takes the width of the row (chip_row_width) and the screen rects of the other cards: a place under or above the card where the row
- **23:34** `b64c1ad` M5 GP7: GPU kernels of the erosion tile phase, snow and sand (23 files)
  - Hydraulic Erosion and Cut Deepen run their Jacobi loops (incision, relaxation) on the GPU through a new additive tile-phase offload hook (node contract row 17); droplets stay on the CPU. Snow Cover and Wind Sand mirror the tile phase (B-spline copy, layered relaxation, slip faces, ripples). Rule 12 passes on lavapipe (quick and full tier); drainage outputs bit-equal; stream overlap 0.995+; volume 
- **23:33** `0ac9cbd` Guide 2 verify: wire and view steps pass when the work is already done (3 files)
  - A step that waits for a wire (edge_added) or a view (node_viewed) needs a change after the step starts. A user who makes the next wire early (both Layer Stack wires in step 8), or views a node before the step asks, then waits on a step that can never pass, and Do it for me only adds a second wire. Every wire step of lessons 4 and 5 now has a skip_if with the same wires (and values), and so do View
- **23:28** `60720e7` Guide 2 review: Wind Sand in the common chains (1 files)
  - Building a desert with the graph hints only, no hint led to Wind Sand: no Add next chip, no Connect to: line and no In a chain line named it, so dunes were found only by search or the Dune Field template. New chains: Noise Height to Wind Sand Height ("Wind Sand moves sand over the hills and makes dunes."), Wind Sand Height to Palette Map Value and to Output Height (the chain of the Dune Field temp
- **23:27** `54ce896` Guide 2 review: new cards and lesson targets come into view, a held wire pans the graph (6 files)
  - From the beginner walk through lesson 4 in the app (tier B). A wire dropped to the right of a card put the new card half under the inspector, with its Height output out of reach; the next step's drag then hit the inspector instead. Quick-add now pans the view so the head of the new card (title and first port rows) is in view; only the head, so a tall card near the bottom does not push the cards ab
- **22:36** `96d63c8` Guide 2 lessons: lesson 4 uses Layer Stack (many wires into one input) (16 files)
  - Lesson 4 (from-scratch) now combines Landform and Noise with a Layer Stack instead of Field Math: step 7 adds a Layer Stack, steps 8 and 9 drag both Height outputs into the one Layers input (one input can take many wires; each wire is one more layer), step 10 views the stack and names the blend mode of each layer (Add is the default). Later steps take Height from the Layer Stack. Still 24 steps, 1
- **22:22** `7ef0a81` Gen kinds look 1: Uniform cross-fade join, mountains and steady land share on the map kinds (4 files)
  - Uniform's Best cut left streaks and smears in the border band; it is now a cross-fade. World map and Equirectangular had no mountains (Remap raw top at the full height) and a land share that moved with the seed (Equirectangular 25 to 49 %); they now have a raw top, a smaller period and recalibrated coasts. New tests for each defect and an ignored dump test for the look rounds.
- **21:28** `e492054` M5 HL31: Live link to Blender (25 files)
  - Watched-folder export (temp file and rename, manifest last), a local socket on 127.0.0.1 or a Unix socket with a per-session token (non-local addresses and wrong tokens refused), File > Live link to Blender..., and the Blender add-on in tools/blender-addon with its manual check.
- **21:10** `17f9b5f` Gen kinds: names, guide, README and UI scripts (6 files)
  - docs/names.md: new row "Generate heightmap kinds (new)", proposed (owner approval): the six labels and ids (World map has the id world; the label is not World, which the app uses for the world settings), their captions, the node notes, the aspect note and the probe keys tiles and aspect_note; and the change of the approved Kind control to a grid of tiles. names.rs lists the row as app labels (no n
- **20:56** `3221b3b` Gen kinds: kind grid in the Generate heightmap sheet (2 files)
  - Eleven kinds do not fit a segmented control: the Kind row is a grid of kit Thumbnails in four columns, in GenKind::ALL order (Tab reaches each tile, Space or a click picks it, the selected one has the accent border, the description is the hover text and stays the caption under the grid). The tile pictures are each kind's chain on its default world, made once per app session on a worker, one at a t
- **20:56** `6a10a97` Gen kinds: six new kinds in the generator core (5 files)
  - Owner request: "add to the heightmap generator the next types: uniform, continent, archipelago, atoll, world, equirectangular" (design docs/dev/gen-kinds/design.md). GenKind gets Uniform, Continent, Archipelago, Atoll, World (label World map) and Equirectangular after Island; the five M4 kinds keep their places, ids, chains and values (old_kinds_are_bit_equal_to_m4 passes). Every chain uses existi
- **20:19** `19d1841` Guide 2 lessons: checked in the app, text and spotlight fixes (4 files)
  - From walking both lessons in the app (tiers A and B, light and dark). Lesson 4: Sea and Write are segmented controls, so the steps say "click Custom level" and "click Color" and the spotlight is on Custom level; the sea step asks for about 300 m (the 3D view does not show Water Bodies yet); one instruction per sentence in the Noise, Field Math and Natural mode steps; the Palette Map step tells how
- **20:17** `d1292ea` M5 HL26: Terrain Resynthesis node (quilting) (13 files)
  - New shared kernel terrane_core::ops::quilt (Efros and Freeman 2001 image quilting with minimum-error cut; Smooth Joins: per-band harmonic membranes per patch and per strip, two-band joins) and the Global node form3d.terrain_resynthesis (Guerin et al. 2016): layout at S, copy of the fine source at every level and tile. Stable hashed pick, no continuation of a neighbour's source, correction pyramid 
- **19:52** `cd27935` M5 GP8: GPU light bake and sun shadow (9 files)
  - Sun Shadow as a per-sample march toward the sun over the max pyramid with the coarse seed; Light Bake (sky with bent normal on the GP5 horizon kernel, sun march, one or two bounces) with combined the exact sum of the passes. Rule 12 (full tier) and rule 3b pass on lavapipe within 4/255; wall shadow within 1 px.
- **19:51** `807fa85` M5 N21c: handoff note re-check (1 files)
  - Tests, clippy and rustfmt re-run at the current head; all pass.
- **20:24** `929d842` Merge: Viewport: flat sea and lake surfaces (#19) (0 files)
  - Viewport: flat sea and lake surfaces
- **19:21** `f061f6d` M5 N21b: Climate conformance in four groups of rules (2 files)
  - The Climate conformance (about 500 model years) runs as four ignored tests, one per group of rules, so each fits in one process and they can run side by side. All rules pass except the file part of rule 6, which needs longer than the fixed 300 s child timeout of the harness (handoff note). Handoff note: results, template, known issues.
- **18:57** `31124c8` Guide 2 lessons: Build a terrain from scratch and How nodes work (13 files)
  - Parts A and B of docs/dev/guide2/design.md. Two new lessons in Help > Tutorials: from-scratch (24 steps, about 15 min: File > New, Landform, Noise, Field Math, Hydraulic Erosion, Thermal Erosion, Water Bodies, Palette Map, Water Tint, two Outputs, the Water layer, save and build) and how-nodes-work (12 steps, about 10 min on Mountain Range: ports, kinds, viewing, one output to many inputs, masks, 
- **18:47** `56eaa38` M5 HL23: handoff note test results (1 files)
  - Conformance results at the most river rounds and for the default node.
- **17:25** `8a4bf40` M5 HL23: Droplets with discharge and momentum maps (13 files)
  - Hydraulic Erosion option Droplet flow (Independent default, old bits kept; Discharge and momentum): persistent discharge and momentum maps over batched Jacobi rounds, seeded by the solve's flow; river rounds capped at 5 by the 512 px halo bound; fixture, golden with measured bed width, docs, handoff.
- **17:15** `8ead1de` Guide 2 guide: Node guide window, node pages, ? buttons and tips for every node (39 files)
  - Part D of docs/dev/guide2/design.md. Help > Node guide (was Node reference; action ids and pane unchanged) lists every registered node by pack, with the search of today, and shows one page per node: what it does, the nodes it comes after and goes before (from assets/guide/chains.json, each a link to that node's page with the ports and the reason), the tips of its docs page, its inputs and outputs 
- **17:06** `8e30914` Guide 2 graph: Start here card, port tooltips, Add next chips, chains first on a wire drop (9 files)
  - New module hints.rs (Guide 2 design part C): the Start here card on an empty graph (Add Landform, Add Noise, Start the lesson; 44 pt buttons, AccessKit names, popover in the HitRegistry); port tooltips with the kind sentence, Optional / Takes one wire / Takes many wires, and Connect to: / Connect from: from the common chains table; Add next chips under a selected card whose first output has no wir
- **16:59** `9a4a69e` M5 N21b: Island with climate, a mountain island with a ragged coast (5 files)
  - The landform of the template gets irregularity, warp and detail at the scale of a 200 km world (the old round isle read as a flat disc). New thumbnail; full render in docs/dev/m5.
- **16:38** `708711d` Viewport water verify: a low sea over a deep floor is one level, less job memory (3 files)
  - The test for sloping water compared the surfaces of two wet neighbours to a few f32 steps of the surface. The depth of a sea (level minus ground, in f32) has the f32 step of the depth, so a sea a few metres above zero over a floor some hundred metres deep had texels of sloping water, drawn at the mesh height plus the depth: the old bumps. The step is now that of the larger of the surface and the d
- **14:25** `42dfdab` M5 N21c: ocean currents, sea temperature and tides (18 files)
  - Port of the ocean part of the Tempestarium model as an option of the climate kernel: tide solver (M2, K1; S2, N2, O1 by ratios), tidal range, form factor, tidal mixing, deep currents, wind drift on an open-ocean ring, longshore current, storm surge, lakes (set-up, seiche), sea temperature transport, seasonal ocean means. Without the ocean the N21a bits stay. Agrees with the JS model on four cases 
- **14:22** `b5bfb87` Viewport water verify: rivers stand on the terrain again far from the camera (7 files)
  - The flat-water fix drew all water at its surface height and cut it with the sampled terrain. Far from the camera the mesh and the sampled terrain are averages over a valley, higher than a narrow river on its floor, so the river did not show (far view: 23 water pixels instead of 186). A wet texel whose surface differs from a wet neighbour is now sloping water: it holds its depth, a second flag bit 
- **14:04** `3aa7ac5` M5 HL30: handoff note test counts (1 files)
- **14:02** `68dd181` M5 HL30: Water Flow node (virtual pipes) (10 files)
  - New node water.water_flow: time-stepped shallow water at S with virtual pipes on a staggered grid (Mei et al. 2007, Bates et al. 2010 face depth, Stelling and Duinmeijer 2003 advection, Manning friction), rain, infiltration, sea and open edges. Volume kept to 1e-16 relative, dam break against Ritter, same bits at 1-7 threads, conformance quick and full tier pass. Docs, example, handoff note and fi
- **13:26** `cdbf09b` M5 N21b: handoff note, conformance status (1 files)
  - Record that the Climate conformance run did not finish.
- **13:16** `2f3d4ca` Docs: sea-flat proof (before and after sheet, numbers) (20 files)
  - docs/dev/m4/sea-flat/: before-after.png (oblique views at exaggeration 1 and 3, coast close-ups, error maps, measured surface error), the single images, the golden comparisons and a README with the cause, the fix and the numbers.
- **13:16** `4cc33af` Viewport goldens: re-bless water_persp and water_iso (flat water) (2 files)
  - Only coast pixels change (728 and 778 pixels): the coast is now cut by the true terrain. Compared before and after in docs/dev/m4/sea-flat/golden-v2_water_*.png.
- **13:16** `9b5768b` Viewport: draw flat water bodies at one level (sea and lakes) (10 files)
  - The water image holds the surface height (ground plus depth, computed on the CPU at the depth's pixels) instead of the depth. Vertices take the surface height, so a sea or a flooded lake is flat at every LOD. A downsampled texel takes the mean surface of its wet pixels; dry texels take the surface of the nearest wet texel. The fragment depth is the surface minus the sampled terrain height, so the 
- **13:16** `8efd566` M5 N21b: Climate and Weather State nodes (31 files)
  - New pack climate (crate terrane-nodes-climate): Climate (one model year of the N21a kernel, seasonal or yearly rain, snow, temperature, wind, humidity, clouds, rain and snowfall masks, a colour map) and Weather State (one moment after two model days). Global with a fixed climate grid sampled by a cubic B-spline per world pixel, seam-free and thread-free. Height pass-through, 200 km notice, docs pa
- **13:02** `717d14e` Guide 2 graph: graph hints pref and Help menu switch, common chains table (11 files)
  - Adds the pref ui.graph_hints (on by default, also for an old prefs file), the Help > Graph hints check item (action help.graph_hints), the common chains table assets/guide/chains.json with its reader terrane_app_core::guide::chains and the registry test, and the proposed names row "Guide 2 graph hints (new)".
- **12:53** `5dedc37` Globe view: renderer (18 files)
  - ViewRenderer::render_globe wraps the terrain onto a sphere (equirectangular planet map, R = W / 2 pi, relief Auto or manual): a CDLOD mesh domain for the globe (pixel-edge footprint, patch bounds, horizon culling, neighbours across the date line), globe.wgsl for the mapping, the seam and pole blend and the local-frame shading, a sea shell pass, a sun that follows the view and a globe camera with p
- **12:33** `24fb456` Gen kinds: golden test of the five M4 kinds (1 files)
  - old_kinds_are_bit_equal_to_m4 hashes the starter document (graph, world, settings) and the 48 px CPU height of Hills, Mountains, Ridged range, Dunes and Island at seeds 1 and 22465. The hashes were recorded on the unchanged code of main 995faad.
- **12:30** `8d1272b` Globe view: flat render hashes (4 files)
  - Every golden render of the flat view is also checked bit for bit against a BLAKE3 hash (tests/golden/flat-hashes.txt) when the golden driver matches, so the Globe view work can show that the flat view does not change. TERRANE_BLESS_HASHES=1 records the hashes.
- **12:25** `cd0822a` Map styles: reference analysis and design (3 files)
  - Numbers of the owner's two reference pictures (natural colour map, inverse greyscale map; the pictures stay outside the repository), the design of the Natural, Old Map and Inverse Grey looks, the quick style buttons and colour image export, the lane split and the Match-phase measures, and tools/map-styles/map_stats.py that measures a finished map picture.
- **12:11** `41f882e` Globe view: design (1 files)
- **12:11** `cd0c786` Guide 2: design (1 files)
- **12:09** `9d77a4e` Gen kinds: design (1 files)
- **12:00** `1f8acc3` M5 HL29: Road Network node (11 files)
  - New node route.road_network (Vector, context height): grows roads between towns in gravity order, skips links within the detour limit, A* with road reuse (Molinero and Hernando 2020; Galin et al. 2010, 2011). Example graph, docs, images, handoff.
- **11:29** `9a2b55b` M5 HL27: Strata per block in Rock Layers (5 files)
  - Rock Layers gets the option Per block: Voronoi blocks with their own hashed strata offset and tilt, hardness blended across block edges. Default bit-equal (hash test); volume and rule 4 tests in both modes; docs and image.
- **11:19** `56ddb48` M5 N21a: climate kernel, port of the Tempestarium model (37 files)
  - New crate terrane-climate: headless Rust port of the Tempestarium weather model (grid 100-400, 30-min steps, ERA5 tables by latitude, one-year run with four seasonal means). Seasonal means match the JS model within 2.8e-4 on 4 cases; same bits for 1, 2, 4 and 7 threads.
- **10:49** `9d4b754` Docs: status report verify fixes (2 files)
- **10:46** `c6860ad` Docs: status report, M4 closed (2 files)
- **10:45** `2081c84` Docs: M4 closing PR #18 in plan, README and devlog (6 files)
- **11:43** `995faad` Merge M4 Done: closing checks, names, plan (#18) (0 files)
  - M4 Done: closing checks, names, plan
- **10:42** `fe2b2d6` Docs: status report 2026-12-24 (7 files)
- **10:39** `56aea04` M4 finish: names approved, plan and README M4 Done, report and devlog closing (9 files)
  - Names: every M4 row of docs/names.md is approved (acbdac2 set the last two); cargo xtask names --strict and the strict names test (12 passed) pass. PLAN.md, plan.json (planMarkdown in sync) and plan.html: M4 built and merged by PRs #9 to #17, report docs/dev/m4-report.md, each M4 package done with its state note (partials: Q1b 8K budget check failed, Q2 no complete 256K build, X1 Output preset cam
- **07:55** `acbdac2` M4 finish: fix proposed name rows without a target (2 files)
  - The names test proposed_option_rows_have_a_target failed: the rows "Tutorial review fixes (new)" and "Generate heightmap, review fixes (new)" were proposed and had no entry in OPTION_TARGETS. Add both rows as app labels. Set their status to approved: the user's approval of the M4 fix rounds covers them (docs/dev/m4/names-approval.md).
- **05:55** `312b0a6` Merge M4 part 8: Generate heightmap review fixes (#17) (0 files)
  - M4 part 8: Generate heightmap review fixes
- **04:51** `c3a33ad` M4 guide: Generate heightmap, review fixes (29 files)
  - High severity first: - Save as heightmap round trip: the PNG gets a world sidecar (<file>.png.json: min, max, px_m) that probe_file reads, so a saved heightmap imports again with the same world, Low and High for any world size and shape (pixel 8 m, doubled until the long edge fits 4096 px; within one pixel when the depth is not whole pixels). - Replace an Import node: only an Import node, only one
- **05:20** `4ec9f01` Merge M4 part 7: tutorial and Import heightmap proof (#16) (0 files)
  - M4 part 7: tutorial and Import heightmap proof sheet and video
- **04:19** `f2b1b90` M4 guide: final proof sheet, lesson 2 video and README (3 files)
  - overview.png: Help > Tutorials, the Welcome card, three tutorial steps with the spotlight, the Import heightmap sheet, the Refine chips and the result of lesson 2 (real app, 1280 x 800). lesson2.mp4: lesson 2 from Help > Tutorials to the build (65 s, H.264). README.md: start a tutorial, import and refine a heightmap, lessons, names that wait for approval, known limits (ASD-STE100). import_heightma
- **04:46** `ee1a3aa` Merge M4 part 6: M4 report, tutorial review fixes (#15) (0 files)
  - M4 part 6: M4 report, tutorial review fixes
- **03:45** `802a1dc` M4 final: M4 report (9 files)
  - docs/dev/m4-report.md, the HTML version (theme tokens, light and dark, inline SVG diagram) and the standalone version, with the final screenshots in docs/dev/m4/final/. CI quick tier, UI scripts in tiers A and B, the package and its clean start test, the explainer, names, R1 and the open items with owners.
- **03:34** `a81c05c` M4 guide: review fixes (28 files)
  - Tutorial engine and card: - "Change a value" steps no longer pass by themselves after an automatic advance: the facts carry the params of every step of the lesson, and the engine takes a new baseline when the watched params differ. - Back goes to the nearest earlier step whose skip_if does not hold. - A place saved by another lesson version starts the lesson again. - Resume uses the template of th
- **04:11** `8af027c` Merge M4 part 5: contour casing, guided tutorial, M4 final fixes (#14) (0 files)
  - M4 part 5: contour casing, guided tutorial, M4 final fixes
- **03:07** `d917b9c` M4 viewport layers: contour casing, review fixes (14 files)
  - Review finding (important): v2_dh_coarse read the height 5 times for each fragment (5 page-table reads, 20 texel loads, more for pages that are not resident). Review finding (medium): on Island and Coast, zoomed out, the casing made a dotted light rim along the shoreline and on the shelf contours under the sea. overlay.wgsl: v2_dh_coarse and the ratio gate are removed. A new gate by zoom replaces 
- **02:07** `8291f06` M4 final: approve the M4 tutorial and generate name rows (1 files)
  - Tutorials, Tutorial card, Tutorial lessons, Tutorial entry points, Add Camera View, Generate heightmap command, Generated heightmap, Import empty state: covered by the user's approval of 2026-12-23 of the M4 rows that the running work still adds (docs/dev/m4/names-approval.md). Status cells only.
- **01:53** `3808c24` M4 viewport layers: contour casing on the coloured drape (10 files)
  - Review finding (low): a dark contour line is hard to read on a dark colour drape. overlay.wgsl v2_overlays now draws a light casing on both sides of the line (half width + 0.9 px, colour 0.85/0.85/0.82, opacity 0.55, the values of the handoff patch). The dark line and its crowd fade do not change. The casing has its own fade: it shows only where the lines are about 7 px apart or more, by fwidth of
- **01:23** `3246ad0` M4 final: fix the package smoke script and the demo scenes after the tutorial (2 files)
  - a575a88 renamed the tips offer button from 'Skip tips' to 'Not now'; packaging/smoke-app.jsonl and docs/media/scenes/demo.jsonl still waited for the old label, so packaging/test-clean.sh failed app-lavapipe and app-no-vulkan. Now 9 of 9 checks pass.
- **00:46** `cf25a98` M4 final: fix rustfmt of five guide and tutorial files (5 files)
  - cargo fmt --check failed after a575a88 and 400f795. rustfmt only; no code change.
- **00:46** `a575a88` M4 guide: guided tutorial with 3 lessons (43 files)
  - Part C of docs/dev/m4/guide-and-import-design.md: a step-by-step tutorial inside the app (user request: "a guided step by step tutorial within the app"). - terrane-app-core::tutorial: lesson files with validation (counts, ASD-STE100 limits, node types, parameters, templates, layers, display modes, actions, button arguments), conditions checked against the state at the start of each step, the step 
- **01:11** `4cbf9c4` Merge M4 part 4: skirt removal, devlog, M4 final checks (#13) (0 files)
  - M4 part 4: no skirt walls under the terrain mesh, devlog, M4 final checks

### 2026-12-23

- **23:56** `d0861a0` M4: skirt removal, review fixes (42 files)
  - Fixes for the three review findings on 1c1d752. - Culling boxes (cdlod.rs, pages.rs). Without the skirt margin, a box could be lower or higher than the drawn surface: the shader blends page levels floor(D) and floor(D) + 1, and a coarser texel at the node edge also takes in terrain outside the node. NodeRanges now also keeps a subtree range per block (the block and every finer block under it; a co
- **23:07** `400f795` M4 guide: Generate heightmap when none is imported (33 files)
  - User request: "if heightmap not imported, have a button to generate one". - Generate heightmap: on the Welcome sheet next to Import heightmap, as an extra button of the Import heightmap browser (additive BrowserOutcome::Alternative), in the File menu (file.generate), and in the inspector's new empty state of an Import node without a usable file (with Choose file...). - Its sheet: Kind (Hills, Moun
- **22:15** `1c1d752` M4: no skirt walls under the terrain mesh (98 files)
  - The CDLOD mesh hung a skirt under every node edge. From below and from a low camera at the world edge these skirts showed as a cross grid of walls under the terrain and a strip along the world border. - cdlod.rs: no skirts. A node draws the 65 x 65 grid only (NODE_TRIANGLES = GRID_TRIANGLES); node boxes end at the lowest height. - terrain.wgsl: the mesh stays watertight without skirts. The morph i
- **22:02** `2a04ea5` M4 final: approve the six recorded M4 name rows (1 files)
  - Viewport layers, Viewport layer actions, Viewport layers review fixes, Import heightmap command, Import settings, Refine chips: approved by the user on 2026-12-23 (docs/dev/m4/names-approval.md). Status cells only; other uncommitted edits of names.md stay in the working tree.
- **22:01** `80ac100` M4 final: README feature counts after the Tempestarium row (1 files)
  - 99 proved, 3 v1 rows not proved; the Tempestarium layout of the Output node exists since the M4 gap round.
- **22:01** `bd8a318` M4 final: fix the Tempestarium row of the feature status (1 files)
  - The row still said the Output preset was not built; gap round 1 (M4-gaps-r1-b2) added it. Now proved, with the core, CLI and pack tests as evidence.
- **21:51** `33ccff0` M4 docs: devlog for M0 to M4 (2 files)
- **21:41** `6d61a4f` M4 final: fix rustfmt of the Import heightmap files (5 files)
  - cargo fmt --check failed on five committed files of fe3c2c0 (M4 guide). rustfmt only; no code change.
- **21:29** `0ecbc8e` M4 gaps: approve the Examples command names row (HL24) (3 files)
  - The user approved all M4 names (docs/dev/m4/names-approval.md); the HL24 row is now approved. A test in the examples command checks the row status and its listed names.
- **21:26** `89e45fe` M4 gaps: note on the restored Linux package row (1 files)
- **21:26** `e151574` M4 gaps: restore the approved Linux package names row (1 files)
  - The previous commit staged a patch made against an older HEAD and set the D1 row back to proposed; this restores it (approved in 3ab69cc).
- **21:26** `9fffab7` M4 gaps: approve the Tempestarium and explainer name rows (3 files)
  - Apply the recorded user approval (docs/dev/m4/names-approval.md) to the X1 and D2 rows of docs/names.md; test recorded_m4_approvals_are_applied; strict names check passes.
- **21:26** `3ab69cc` M4 gaps: approve the Linux package names row (D1) (3 files)
  - The user approved all M4 names (docs/dev/m4/names-approval.md); the Linux package row in docs/names.md is now approved, with an xtask test that checks the row and its status.
- **21:25** `b53d52d` M4 gaps: leave another batch's names test uncommitted (1 files)
  - The previous commit picked up an uncommitted test of another batch (recorded_m4_approvals_are_applied) from the shared working tree; take it out of the index again. The working tree keeps it for its owner to commit with its names.md rows.
- **21:25** `78ce809` M4 gaps: approve HL25 USD names row; name targets for the Import rows (3 files)
  - Set Output USD scene options (new) to approved per docs/dev/m4/names-approval.md; add OPTION_TARGETS entries for Import heightmap command, Import settings and Refine chips so the names test passes.
- **21:18** `ffd53f0` M4 gaps: Tempestarium layout of the Output node (13 files)
  - X1 gap: the Output preset of plan 5.1 was missing. Layout 'Tempestarium' of basic.output writes tempestarium-height.png and the two settings files in a build, from a CPU-only evaluation of Height on the whole world at 2000 px; the warnings become Build notices. The sea level / latitude lookup, evaluation region and file writer moved to terrane_core::build::export_tempestarium and the CLI command u
- **21:15** `fe3c2c0` M4 guide: Import heightmap command and Refine chips (30 files)
  - Part A and B of docs/dev/m4/guide-and-import-design.md. - File > Import heightmap... (Ctrl+Shift+I), the Welcome button and file drops open the in-app browser "Import heightmap" and read the file's facts on the IO pool (terrane-pack-import::probe). On an empty document (or by choice in the ask sheet) a starter document is made: Import, Palette Map and two Outputs in frames, world size and height r
- **22:12** `4bd9884` Merge M4 viewport layers: proof sheet and README (#12) (0 files)
  - M4 viewport layers: proof sheet and README
- **21:11** `8cdacc0` M4 viewport layers: proof sheet and README (2 files)
  - overview.png: three templates in colour and 3D, each layer switched, the Layers pop-over (tier B, lavapipe). README: use, golden changes, names, preview time, test results, limits.
- **22:11** `7119b95` Merge M4 part 3: neutral grey base mesh, viewport layers review fixes (#11) (0 files)
  - M4 part 3: neutral grey base mesh, viewport layers review fixes
- **21:09** `78dcb43` M4: neutral grey base mesh, review fixes (chip row of 8a4edac) (48 files)
  - 8a4edac (viewport layers review fixes) was committed while 1651a12 was being made; it adds the "No color for this height" chip, which the UI goldens of 1651a12 (blessed from clean 8ba1532) did not show. The viewport_presets_golden and water_view goldens, tiers A and B, are re-blessed from a clean worktree of 1651a12. Against 1651a12's goldens only rows 0-39 (the chip row) change; every other pixel
- **21:01** `1651a12` M4: neutral grey base mesh, review fixes (86 files)
  - The goldens of 8ba1532 were blessed from the shared working tree, so the UI goldens also held another workflow's uncommitted work: the CDLOD skirt change in cdlod.rs/terrain.wgsl (smooth front silhouette, rows about 370-392, up to 136 in topographic_isometric) and uncommitted viewport panel changes in the chip row (rows 10-33, up to 122). Its message claimed a change by the tint only, which was fa
- **20:49** `93005d2` M4 viewport layers: review fixes, cost table after the crop (1 files)
  - Canyon -2.4 %, Island and Coast +0.5 %, Glacial Valley +18.3 % with Color on.
- **20:47** `8a4edac` M4 viewport layers: review fixes (14 files)
  - - One evaluation per rung, also with a Halo colour node: a companion that asks for a node of the target on another region of the same grid reads the target's step, cropped or mirrored out to the region (AdaptMode::MirrorExtend). The target plan and its bits do not change. Canyon: Color on +100 % -> about 0 %; Island and Coast +11 %; Glacial Valley +18 % (the colour nodes' own work). New test: ever
- **20:44** `166c5b4` M4 gaps: note the re-check after the grey base mesh (1 files)
  - new_template passes twice in a row in both tiers with the tree that holds 8ba1532.
- **20:40** `b3c4be4` M4 gaps: re-bless the new_template viewport golden after the colour drape (3 files)
  - The Q3 golden predated 8772ba9 (colour drape and Layers chip). Re-blessed tier A and B viewport_top.png after looking at the review sheets; editor goldens stay (within tolerance). Suite passes twice in a row in both tiers.
- **20:33** `8ba1532` M4: neutral grey base mesh (98 files)
  - Terrain without colour (no colour Output paired with the height, or the Color layer off; Lit, Albedo, Flat 2D) is drawn in a neutral grey instead of the brown-tan [0.30, 0.27, 0.22]. One constant, terrane_view::renderer::NEUTRAL_BASE_ALBEDO = [0.3; 3], is the default of ViewSettings::albedo, which every viewport path reads (GPU, software mode, kittest/offscreen host). It is terrane_light::bake::DE
- **20:14** `b93661b` M4 gaps: real GPU speed-ups replace the 2.10 estimates (Q1b) (5 files)
  - Plan 2.10 table, README and docs/perf/final now quote the measured 4096 px speed-ups of the user's gpu bench report (GTX 1060 / AMD iGPU); check_numbers.py checks all three against docs/dev/m4/gpu-real/report.md.
- **21:04** `1eb6714` Merge M4 part 2 (#10) (0 files)
  - M4 part 2: template open fix, colour on the 3D view, verification fixes
- **19:34** `0e9f6ed` M4: the user approved the visual changes and the new names (1 files)
- **19:34** `fb4436d` M4: the user approved all new M4 names (1 files)
- **18:59** `b5dfd05` M4 verify crosspack: remove the unused CliError::NotYet (1 files)
  - X1 replaced the last stub; the variant was only built by a test (dead code, rule 3.1).
- **18:59** `a1a9a83` M4 verify crosspack: feature status of HL25 and X1 (2 files)
  - features.toml still said 'Packages not merged yet' for HL25 and X1, so the README and the explainer showed USD export as not proved. HL25 is proved by its tests; X1 lists its CLI tests but stays not proved (Output preset not built). README counts updated (98 proved, 4 v1 rows not proved).
- **18:59** `aa271ce` M4 verify crosspack: names test knows every M4 proposed row (2 files)
  - proposed_option_rows_have_a_target failed: the M4 rows (X1, HL24, HL25, D1, viewport layers) had no OPTION_TARGETS entry. Added them (new Target::Tools for command-line commands, flags and files). D2's xtask explainer/video flags and files had no names row; added one as proposed.
- **18:59** `de83fbc` M4 verify crosspack: region builds plan the refine levels of the build resolution (2 files)
  - merge_plan compared S with the size of the build region, so a region build (Q2's 256K sparse blocks) planned no refine levels and no refine bytes while the engine still ran them. Refine levels now compare S with the build resolution across the world; refine bytes are scaled to the region's share of the world (whole-world builds unchanged). Test: region_builds_plan_the_refine_levels_of_the_build_re
- **18:32** `8772ba9` M4 viewport layers: colour drape and layer toggles (19 files)
  - The viewport gets seven independent layers (Shape, Color, Light, Water, Points and curves, Mask overlay, Contour overlay): a Layers header chip with a pop-over, a Layers section in the View tab, View menu items and Alt+1 ... Alt+7 over the viewport. A template opens as a coloured 3D view: the colour Output is draped on the lit height. The display mode menu has 9 modes; old albedo, mask_overlay and
- **18:22** `e42aebb` M4: Import heightmap, Refine and guided tutorial design (1 files)
  - Design only (docs/dev/m4/guide-and-import-design.md): File > Import heightmap... (Ctrl+Shift+I, in-app file browser, file.import_path for scripts, new/add sheet, starter document, Import settings), Refine chips on the Import node with a fixed chain order, and a non-modal tutorial step engine with three JSON lessons, names to propose, probes, tests and the split between the Import and Tutorial agen
- **17:48** `f86b68b` M4 viewport layers: the preview carries the colour with the height (11 files)
  - Engine half of docs/dev/m4/viewport-layers-design.md. terrane-core: a plan can have several roots (Plan::roots); Engine::evaluate_with_companions evaluates the target and further outputs of other nodes in one run (shared steps once, one cancel, a failing companion never fails the target); PreviewRequest/PreviewEvent::Rung carry companions on direct rungs. Evaluator only: no node-contract change, t
- **17:17** `7378a96` M4 verify release: THIRD-PARTY.md matches the package again (1 files)
  - Cargo.lock gained toml_writer (M4 D2); cargo xtask package regenerates the file, so every package run left the committed copy out of date (326 vs 327 crates).
- **17:17** `68dbb99` M4: viewport layers design (colour drape and layer toggles) (1 files)
  - Design only: pairing of the viewed height with its colour in one evaluation per rung, the Layers pop-over (Shape, Color, Light, Water, Points and curves, Mask overlay, Contour overlay), how it relates to DisplayMode, defaults for templates, names and the test plan.
- **16:58** `fc80e7e` M4: open a template on its height Output, not the colour Output's unwired height (3 files)
  - Every template has a height and a colour Output; the colour one is the last sink, so the default preview target was its Height port, which has no wire: the viewport showed a flat zero field and read "Height 0 to 1 m" (Dune Field, Canyon and the rest) until a node was viewed. default_target now prefers an output-tagged sink whose shown output has its primary input wired, then any output-tagged sink
- **16:49** `b18d1dd` M4 verify release: README CLI examples work as written (1 files)
  - terrane export tempestarium --node Output fails on every template (no node is labelled Output; each has more than one Output node). The example now names the node by id, and a note says what --node takes. The AppImage was run (APPIMAGE_EXTRACT_AND_RUN=1); the not-proved list said it was not.
- **16:49** `a7a6311` M4 verify release: install.sh writes a valid menu entry for any folder name (2 files)
  - install.sh put the package path into a sed replacement: a folder with '|' failed (empty terrane.desktop left behind, exit 1) and '&' wrote a wrong path. The path is now quoted by the Desktop Entry Exec rules and inserted with awk; test in xtask (folder with & | " $ ` % and a backslash); desktop-file-validate passes.
- **16:49** `da85acf` M4 verify release: projects find files kept next to them from any working folder (5 files)
  - The shipped Imported Heightmap template failed with 'node 6 is blocked by node 0' when terrane build/eval ran outside assets/templates, and when the app opened it with File > Open or from Recent files: relative file parameters were read from the working folder. New additive Project::resolve_files_next_to (the rule the template loader and terrane examples already used); the CLI loaders and the app'
- **16:19** `06ce2ed` M4 verify exports: handoff notes of X1 and HL25 (2 files)
  - What the export verification found and fixed, and the test that covers it.
- **16:18** `83a6c95` M4 verify exports: Tempestarium width of a tall world, non-finite inputs refused, USD texture name with @ (5 files)
  - Tempestarium (X1): the width to type is the longer side of the world (the image is the square around a non-square world; a tall world typed half its width). Non-finite --sea-level/--latitude are refused instead of writing NaN values. USD scene (HL25): the colour texture file name replaces @ like the asset path, so the reference names the written file. New tests/verify_exports.rs: an independent Te
- **16:16** `32a22a7` M4 verify docs: explainer known limits use the measured Q1b figures (1 files)
  - The explainer still quoted the M3 estimate error (2 to 25 times too low) and said the Mountain Range runs out of memory at 4,096 px. Q1b measured 0.34-3.0x after the cost update, a 1.5-4x low peak-memory estimate, and a finished 4K Mountain Range build at 8.8 GiB (OOM at 8K). New test known_limits_carry_the_measured_m4_figures.
- **17:16** `f2aa12e` Merge M4: Proof and delivery, first part (#9) (0 files)
  - M4: Proof and delivery (10 packages, real-GPU fixes, Build tab fix)
- **15:57** `f0b2c5e` M4 verify numbers: mark the GPU benchmark duration as an estimate (1 files)
  - README gave 5-15 minutes for terrane gpu bench without a measurement; the real-GPU report records no duration.
- **15:57** `97b877a` M4 verify numbers: README memory range includes the 16K light peak (1 files)
  - The Requirements row gave 0.79-8.82 GiB as the measured peaks, but the light graph at 16K peaked at 10.71 GiB (docs/perf/final/raw/builds/light-16384px-tile2048-4t.json).
- **15:56** `5ac4b75` M4 verify numbers: perf memory ratio, Rock Layers cost, stale not-proved notes (5 files)
  - docs/perf/final: measured / planned peak memory at 4K-16K is 0.64x-5.2x, not 1.5x-4x; Rock Layers cost is 5000, not 5100. New scripts/check_numbers.py checks the build table, the estimate-error summary, the memory ratio and the named cost corrections against raw/ and node-costs.json (exit 1 on a mismatch). verification.md: load range 3-15 (light 16K ran at 3.1); the 1024 seam-sensitivity numbers h
- **15:38** `bfaf2a5` M4 D2: HTML explainer and demo video (18 files)
  - cargo xtask video records six captioned scenes from the real app under Xvfb (one take, 96.9 s, mp4 + webm + stills); cargo xtask explainer writes one self-contained HTML page (3 inline SVG diagrams, status and size tables, light/dark screenshots, embedded video). Playwright check in docs/explainer/check.cjs.
- **15:16** `262ed30` M4 D1: Linux package, README, licence (16 files)
  - cargo xtask package: release build, ldd/glibc check, staged folder with share data, menu entry, install.sh and licence files, reproducible tar.gz + sha256; --third-party writes THIRD-PARTY.md. packaging/: desktop file, icon, install.sh, best-effort AppImage script, clean-environment test (env -i with lavapipe, no Vulkan at all, chroot with only glibc) and its app smoke script. README rewritten for
- **14:53** `c115e49` M4 Q2: scale verification (17 files)
  - tools/scale: campaign scripts (lock, RSS/disk watchdog, seam metric with control lines and self-test, tiled-vs-direct windows, precision, resume). Runs: light 16K/32K/64K(u16), erosion 16K/32K, sparse 256K blocks (light, erosion with refine levels), one 256K tile row, 8K GPU on lavapipe strict. docs/verification.md states what was and was not proved.
- **14:42** `7aea23c` M4: Build tab fix, review fixes (4 files)
  - An Output node with no Name writes files under the build's default base name "terrain" (OutputSettings::name_or_default), so its toggle on the Build tab now reads "terrain" too, not the node title "Output". Outputs that share a base name (two unnamed outputs, a duplicated "height" node) get a number from the second one on ("terrain", "terrain (2)"), skipping numbers another output uses as its Name
- **14:23** `61da930` M4: Build tab names its outputs and shows the real memory budget (8 files)
  - Review question 15 (docs/review/request.md). Each Output toggle on the Build tab now reads the base name of its files (the Output node's Name parameter: "height" and "colour" in the templates), falling back to the node's title only when it has no name; the AccessKit label follows the toggle's text. The memory budget showed 0.00 GiB on fresh settings because built-in profiles leave the budget at Au
- **14:22** `8a47a0b` M4 GPU findings: review fixes (bench) (4 files)
  - Calibration: the GPU work time (job wall time minus fixed cost and transfer estimate) is valid only when it is larger than the spread of the timed runs and not below MIN_GPU_NS_PER_PX, now 4e-4 ns/px (10 TB/s at 4 B/px). The old floor caught only zeros; a small positive value from the same bad subtraction passed. When no try is valid: the work time plus the spread (new timer noise_bound, report ma
- **14:03** `a391fec` M4 GPU findings: review fixes (icd) (3 files)
  - xtask ci finds the lavapipe ICD under its Debian name (lvp_icd.json) and its Fedora name (lvp_icd.<arch>.json), with the same search as tools/lavapipe-icd.sh (TERRANE_ICD_DIRS, /usr/share/vulkan/icd.d, /etc/vulkan/icd.d). New unit test. The report Finding 1 now says what changed (runner.rs error message, lavapipe-icd.sh) and that tools/scale/verify.py still hard-codes the Debian path. The GPU READ
- **14:02** `c1c012d` M4 R1: the user signed off the visual review as is (1 files)
- **13:56** `b2bdbb1` M4 R1: standalone review page (sheets inline) (1 files)
- **13:46** `0c5d63e` M4 GPU findings: zero GPU timer guard and hardware-safe policy tests (4 files)
  - Finding 2: the calibration takes the fixed cost and the transfer estimate out of the GPU job wall time. When the estimate is larger than the job, the work time was clamped to 0 ns/px (GTX 1060, Blur at 2048 px). Terrane uses no timestamp queries: this subtraction is the source of the zero. Now a GPU time below MIN_GPU_NS_PER_PX (1e-4 ns/px) is measured again (3 tries); if it stays low, the GPU tim
- **13:39** `c389a15` M4 GPU findings: lavapipe ICD found under Fedora and Debian names (10 files)
  - Shell scripts source tools/lavapipe-icd.sh, which finds lvp_icd.json (Debian) or lvp_icd.<arch>.json (Fedora, Bazzite) in /usr/share/vulkan/icd.d and /etc/vulkan/icd.d. The runner error names both files. The placement test and the docs say: run cargo fetch first. xtask/src/ci.rs is not changed here (another workflow has edits in it).
- **13:30** `c76dc47` M4 R1: Visual review sheets and request (24 files)
  - Contact sheets (landform kinds, surface styles, erosion at three world sizes, curated palettes, Natural mode palettes, Plant Cover biomes, templates, app screens light and dark) made by docs/review/src/sheets.py and tests/ui/review_ui.jsonl; docs/review/request.md with 17 questions; result.md awaits the user.
- **13:24** `224a04c` M4 HL24: Example graph per node, rendered into the docs (226 files)
  - 96 example projects (assets/examples, one per node type, made by assets/examples/src/examples.py), terrane examples render (picture per node into docs/nodes/examples), example blocks in every docs/nodes page, CI smoke step that renders all examples at 128 px, tests (registry coverage, docs links, same bytes twice).
- **13:12** `abfe96e` M4: first real-GPU test report (GTX 1060, Radeon iGPU) (1 files)
  - User-run on Bazzite: self-test 4/4 on both GPUs, rule 12 parity 69/69 on the GTX 1060, lavapipe suite 198 passed, full benchmark on both cards.
- **12:37** `e69263c` M4 Q3: End-to-end UI suite (20 files)
  - Six scripts on the real packs and templates (new from template, edit and undo/redo, save and reopen, paint, path and route, build and export from the Build tab), light and dark goldens of new_template with the Mesa version, tools/ui-golden.sh (repeat, bless with review sheets, TERRANE_CLI). The suite passed 3 passes in a row in tiers A and B. verify_app_e2e waits for idle before the slider drag (M
- **12:21** `0c29223` M4 Q1b: measured estimates in docs/perf/final (93 files)
  - devbox.json and README.md: builds of five reference graphs (1K-16K) with estimate before/after, node costs, kernel thread scaling, 64K/256K projections (estimates), 8K budget check (failed: OOM at 11.66 GiB), regression gate check. Last cost corrections after the chain benches (5 specs). PLAN 2.5 256K hours and aeolian doc marked as estimates.
- **12:06** `33975ea` M4 Q1b: measured node costs (ns_per_px) in 46 node specs (46 files)
  - Declared NodeCost::ns_per_px replaced by the measured effective cost on the 4-core dev box where it differed by more than 1.5x (docs/perf/final/node-costs.json). Metadata only: impl_version unchanged, results bit-equal.
- **11:35** `e513db2` M4 HL25: USD scene export (14 files)
  - Output layout USD scene: a .usda text stage written from the OpenUSD specification with the HL10 adaptive mesh (one Mesh per tile, normals, st), a UsdPreviewSurface material with the colour texture, the wired points (ids, widths, scale, yaw, class) and curves (BasisCurves per Curves slot), metres, Z or Y up, root translated to the world origin. Driver evaluates the points and curve sources once; t
- **11:27** `9f2367b` M4 Q3: re-bless viewport_presets_golden (plane look, user approved) (33 files)
  - The 44 goldens (tiers A and B) now show the plane look without box side walls, approved by the user on 2026-12-23. Looked at every new image; side-by-side old vs new with the changed pixels in docs/dev/m4/viewport-presets-before-after.png. The script passes in tiers A and B.
- **11:21** `ec40fab` M4 D3: UI script for the templates (2 files)
  - tests/ui/templates_open.jsonl opens three templates from the Welcome sheet and the Templates tab and checks that the preview has no issues (tiers A and B pass). Handoff note: what was looked at.
- **10:49** `ca1a4ee` M4 D3: Templates and feature status file (43 files)
  - Twelve template documents in assets/templates (plus Blank) with frames, node notes, Output nodes and CLI-rendered thumbnails, written from assets/templates/src/templates.py through the graph spec. docs/features.toml: one entry per coverage row with proof and evidence. The template loader resolves files next to a template. Test crates/terrane-nodes/tests/templates.rs.
- **10:36** `794572b` M4 X1: Tempestarium export (7 files)
  - terrane export tempestarium: 1000 x 1000 8-bit heightmap (area filter, coast kept on the typed sea level), settings text and JSON with exact values and clamping, five warnings, CPU only. Rust reader of Tempestarium's normalisation and sea test proves land fraction and peak within one grey level. Names row proposed.
- **10:12** `e019d86` M4 Q1b: 25 % regression gate in terrane-bench (3 files)
  - gate.rs: median over thread counts of current/baseline ns/px; --gate, --milestone, --slow (artificial slow-down test hook).
- **10:52** `057e734` Merge plan update: M3 merged, M4 active (#8) (0 files)
  - Plan update: M3 merged, M4 active
- **09:51** `db2b224` README: M3 built and merged; next is M4 (1 files)
  - Status line, milestone table and a short table of what M3 adds: build pipeline, exports, render pack, new nodes, app polish, GPU.
- **09:51** `058e85a` M3 report: banner says built and merged (PR #7) (3 files)
  - m3-report.md, m3-report.html and the regenerated m3-report-standalone.html.
- **09:51** `1ec1ada` Plan: M3 is built and merged; M4 is active (3 files)
  - PLAN.md, plan.json and plan.html: M3 merged by PR #7 (merge 9c0c74f, 2026-12-23), report docs/dev/m3-report.md. All 32 M3 packages are done, each with its deviations and known issues in its statusNote (from the handoff notes and section 10 of the report). The user approved the 7 proposed M3 name rows on 2026-12-23. Numbers: 96 nodes in 20 packs; cargo xtask ci --all 3212 passed, 4 failed (pass whe
- **10:47** `9c0c74f` Merge M3: Build, render, polish (#7) (0 files)
  - M3: Build, render, polish
- **08:16** `cee5237` M3 report: self-contained HTML copy with inline images (1 files)
  - m3-report.html links its images by relative path, so a copy opened alone shows no gallery. The standalone copy embeds all 43 images as WebP data URIs (2.6 MB); checked in Chromium: 43 of 43 images load, no external requests.
- **07:56** `60f3a22` M3 final: M3 report (45 files)
  - docs/dev/m3-report.md and the self-contained m3-report.html (theme tokens, light and dark, inline SVG of packages, crates, features and the build pipeline): packages with papers and licence checks, measured 1024/4096/16384 builds against the estimate, CI quick tier of every crate (3212 passed, 4 failed and rerun or fixed, 44 ignored), full-tier conformance of 7 changed packs (34 of 34), rule 12 of
- **07:49** `8ced94e` M3: user approved the proposed name rows (2 files)
  - All 7 proposed rows in docs/names.md (A9, HL15, HL10, HL13, HL2, HL19, N20) are now approved; the strict names check passes (11 of 11).
- **07:26** `da7fa19` M3 final: fix the habitat Add row test racing the node-time row (1 files)
  - The CI run failed add_row_in_the_habitat_table_starts_from_the_column_defaults once under load: the test clicked "Add row" after four frames, and the node-time row (HL11) and other rows that appear when the preview has run can move the table down between the frame that placed the button and the click. The test now waits for the app to be idle (settle) before the click. Passes 8 of 8 runs, also in 
- **04:22** `366400c` M3 gaps: card preview goldens (HL19) (7 files)
  - tests/ui/card_preview.jsonl checks the graph editor pane against per-tier dark and light goldens; handoff M3-gaps-r2-b4 records the name rows of HL15 and HL19 that still need user approval.
- **04:15** `19f89be` M3 gaps: Render sheet UI script and handoff note (round 2, batch 1) (2 files)
  - tests/ui/render_sheet.jsonl renders through the sheet over the N20 fixture; the note also records that the GLB mesh label (HL10) waits for the user's approval.
- **04:06** `02f04ea` M3 gaps: Render sheet for Terrain > Render... (7 files)
  - The action opened a 'Not available yet' toast. The shell now has a Render sheet: it lists the Camera View nodes, edits Samples, Passes and Format, picks the output folder (project folder by default) and runs the camera's Render action. Routed in dispatch::owner_panel; unit and integration tests (renders a picture).
- **04:00** `35df02a` M3 gaps: names rows for the render node options (N20) (4 files)
  - Proposed row for the option labels of Light Bake and Camera View, listed for user approval; names test checks every render option label has a row. HL13 rows still await the user's approval.
- **03:41** `b4b5609` M3 gaps: record names awaiting user approval (A9, HL2) (1 files)
  - Both gaps need the user to approve proposed names in docs/names.md; no code change.
- **03:22** `56fb442` M3 gaps: context menus for outputs and the viewport selection, New Window re-run (8 files)
  - HIG checklist rows 4 and 7 (A11): output thumbnails get View and Pin preview; the viewport menu adds the selection's commands and opens from the keyboard when the viewport is the focused pane; New Window reaps its child and is tested as a second process; UI script hig_context_menus.jsonl.
- **03:15** `b40c417` M3 gaps: gpu bench always reports the longest dispatch (3 files)
  - Seed the dispatch tracker at zero before the self-test so a self-test dispatch that is the longest no longer leaves longest_dispatch empty (flaky gpu_cli test).
- **03:01** `c4fdcac` M3 gaps: names table for user approval (HL10, A9, HL15, HL13, HL2, HL19) (2 files)
  - The names are in use; only the user can approve them. No code change.
- **00:56** `0cbde11` M3 verify crosspack: open_fixture runs in the sidebar crate again (2 files)
  - 596ccd6 made tests/ui/open_fixture.jsonl wait for the Settings panel (A11) after a click on the compute chip. The sidebar crate runs that script on its own tier-A core (terrane-panel-sidebar tests/sidebar_ui.rs), which has no Settings panel (terrane-panel-shell depends on the sidebar), so the test failed at line 63. The Settings > Performance check moves to verify_app_e2e.jsonl (full app only); op
- **00:20** `9d40326` M3 verify crosspack: name targets for the new proposed option rows (1 files)
  - HL10 (Output formats (new)), HL13/HL19 (Node menu items (new)) and HL2 (Preset menu (new)) added proposed option rows to docs/names.md without a target in terrane-nodes tests/names.rs, so proposed_option_rows_have_a_target failed. Output formats target the Output node; the menu rows are app commands (Target::App).

### 2026-12-22

- **21:51** `82108e6` M3 verify app: Frame the graph whenever the document is replaced (3 files)
  - The graph panel noticed a new document only by its path and name, so the same file opened again right after New (send_receive.jsonl in tier A) kept the old view, while saving under a new name or renaming reframed it. AppState now counts document replacements (document_generation) and the graph frames all nodes when it changes. Test: graph_panel the_same_document_opened_again_is_framed_and_a_rename
- **21:34** `582d596` M3 verify contract: re-bless the N01 fixture project for the new Output params (1 files)
  - HL1 and HL10 added splat, normal and mesh fields to ExportSettings, so ExportSettings::to_params writes five more keys and terrane-pack-basic's fixture test (built project equals the stored file) failed on HEAD. The file gains the five default values only; every golden of the test stayed bit-equal under TERRANE_BLESS=1 (no golden file changed).
- **21:24** `dce54bc` M3 verify build: OBJ disk estimate as text, partial-block resume test, handoff (3 files)
  - The grid-mesh disk estimate counted binary-PLY bytes (46 per vertex) for OBJ too; OBJ text measured 133, so the preflight under-counted OBJ outputs about 3x. A test resumes a journal cut inside a block. docs/dev/handoff/M3-verify-build.md lists what was checked, fixed and left to the owners (resume not bit-equal on halo layers via Step Terraces near the world border, time estimates 2-25x low, RSS 
- **21:02** `ab38296` M3 verify build: revert the whole-block resume request (1 files)
  - This reverts commit 43a8056. Measured afterwards: a resume after a kill inside a block still differs from the uninterrupted build in the halo layers of the canyon chain, with and without the change, so the request window was not the cause (the results depend on the engine cache's history; see the verify-build findings). The extra recompute is not worth keeping without a measured gain.
- **20:55** `8281914` M3 verify app: region_build waits for the resumed child to exit before checking Resume (1 files)
  - In tier A the cancelled outcome arrives a frame before the exit, so the final Resume check raced.
- **20:51** `79cec0e` M3 verify build: CLI tests for tile sets and refused names; spec make reports each problem once (2 files)
  - End-to-end: an Output node with the Tiles layout (16-bit PNG, 33 px tiles with shared edges) builds a tile set equal to the single file with shared borders; an Output name with '../' exits 1 before the build and writes nothing. terrane spec make printed every problem of a refused spec twice (report, then refused, which reports again).
- **20:39** `dc76ec5` M3 verify render: smooth background below the horizon (no seam at the nadir) (2 files)
  - Rays that miss the terrain below the horizon read the sky table's horizon row in their azimuth, so wide or steep views showed a fan of azimuths meeting at the nadir with a hard vertical seam (fov 120 render of verify-terrain-landforms). Below the horizon the background now fades by cos^2(depression) towards the horizon radiance averaged over 64 azimuths: continuous at the horizon, smooth at the na
- **20:38** `43a8056` M3 verify build: a resume requests the whole block, as the uninterrupted build did (1 files)
  - run_block asked only for the union of the missing tiles of a block. A node's result can depend on the request's tile set (materialised tiles cut to their readers, the Pull world-field fallback, the volume rule's coarse grid), so a resume after a kill inside a block gave other bits than an uninterrupted build. The request now always covers the block; only the missing tiles are written. Test: a jour
- **20:38** `4e3ad81` M3 verify crosspack: split the graph context menu (1 files)
  - Canvas::context_menu had grown to 170 lines as HL13 (replace, notes, copy and paste parameters) and HL19 (card previews) each added items (clean-code rule 3.1). Split into menu_state (MenuState), fill_menu and node_menu (the items), run_menu_item (the dispatch) and run_frame_item (frame items). Same items, labels, order and actions. clippy -D warnings and the terrane-panel-graph tests pass; no UI 
- **20:30** `30e668a` M3 verify app: Undo back to the saved state clears the unsaved mark (4 files)
  - HIG item 1 failed (A11 handoff): the title dot and the discard sheet stayed after every edit was undone, because dirtiness compared edit counters. Document now also compares a content fingerprint (the undo fingerprint without the viewport's camera and view settings, which it stores without an edit) with the state last loaded or saved; a recovered autosave stays unsaved. Unit tests in document.rs; 
- **20:19** `596ccd6` M3 verify app: Update open_fixture and verify_app_e2e to the M3 library and Settings (2 files)
  - Search 'trial blur' and 'trial noise' (basic nodes now rank first for 'blur' and 'noise'); 'colour' matches more than two nodes; the compute chip opens Settings > Performance instead of a 'Not available yet' toast.
- **20:19** `aa99328` M3 verify app: Resume a cancelled build from the Build tab; keep the profile pop-ups in step (6 files)
  - Plan 5 lists resume for the Build area, but the tab only said tiles were kept while Build removed the journal. A cancelled or stopped build now offers Resume (terrane build --resume into the same folder; skipped tiles in the probe). A built-in profile picked in the tab also shows in the toolbar, and a saved profile missing from the next document falls back to the toolbar's profile instead of silen
- **20:12** `3ba2071` M3 verify crosspack: record CostModel::gpu_ns in the GPU contract (1 files)
  - B2 added the default method CostModel::gpu_ns (gpu/cost.rs) to frozen part A of docs/gpu-contract.md without a change-log entry. A6 now lists it, and the change log has the additive entry.
- **20:05** `29e0530` M3 verify crosspack: CLI stub test names the remaining stub (1 files)
  - tests/cli.rs info_and_exit_codes still expected 'terrane gpu info' to be a stub naming GP6; GP6 built the command in M3, so the CI step 'test CLI binary (tests/cli.rs)' failed (exit 0, expected 1). The check now uses 'export tempestarium' (X1, still a stub).
- **19:54** `6185fc4` M3 verify crosspack: one reader of saved build profiles (3 files)
  - B4 (CLI) and A9 (Build tab) each defined the setting key build_profiles and each parsed the saved profiles (clean-code rule 3.1: duplication across crates that must agree). terrane_core::build::profile now holds PROFILES_SETTING and saved_profiles (profiles plus a message per skipped entry); the CLI logs the messages, the Build tab ignores them as before. Test: build::profile::tests::saved_profile
- **19:24** `013b124` M3 verify contract: stochastic flow walks honour cancel (4 files)
  - The random walks of the HL6 stochastic flow accumulation (Water Bodies flow map, Drainage Metrics upslope area) never read the cancel flag; at simulation resolutions of 4K they run for tens of seconds. walk_blocks now reads the flag before every source block (plan 2.9: once per chunk) and ends with Cancelled; Accumulation::run and the two nodes pass the prepare cancel handle. Test: a_set_cancel_fl
- **19:09** `f15d09f` M3 verify crosspack: no Output-adjust group on pass-through nodes (4 files)
  - HL18 x HL14: Send, Receive and Wire Point offered the Adjust group, but evaluation skips these nodes (graph::links), so the group changed the node's own view and never the nodes after it. They now set output_adjust: false (a group left in a file has no effect anywhere); change log row 15 of the node contract names them. Test: terrane-pack-basic tests/pass_through_adjust.rs (both cases fail before 
- **19:05** `927e50f` M3 verify build: write the Tiles layout and colour TIFF, refuse names with folders, preflight for relative output folders (4 files)
  - The build refused every Output node with the Tiles layout although B3's tile-set writer exists; it is now wired in (StoreSource from the scratch store, pool and IO threads of the build), with a reassembly test. Colour TIFF (offered by the node) is written as RGBA8. An Output name or naming pattern with '/' or '..' wrote files outside the output folder and then failed at the manifest; it is refused
- **19:01** `1edc0c4` M3 verify crosspack: node notes survive the graph spec (2 files)
  - HL16's spec predates HL13's NodeDoc::note: a project turned into a spec and back lost every note silently, and same_graph did not compare notes. The spec gets an indented line note "text" (JSON string, read before the = test so a note may hold =), same_graph compares notes, docs/dev/graph-spec.md lists the line. Test: project::spec::tests::a_node_note_survives_the_spec.
- **18:04** `b39177d` M3 verify crosspack: rustfmt of two committed files (2 files)
  - cargo fmt --check failed on crates/terrane-core/src/ops/laplace.rs (a test) and crates/terrane-nodes/tests/output_adjust.rs; formatting only.
- **17:54** `6bd3555` M3 HL28: Drag-to-create registry sweep test (5 files)
  - Sweep over every port of every node type: quick-add offers exactly the nodes that fit the wire without a Convert node, sorted, and auto-connect follows one fixed rank rule; planted wrong offers and wires fail the checks. UI script quick_add_drop.jsonl (tiers A and B) and handoff note.
- **17:49** `4120cb4` M3 HL19: Previews on node cards (12 files)
  - Card preview check item and five modes (Grey, Color ramp, Hillshade, Histogram, Slope and elevation with the hypsometric curve) in the card menu, stored as the document setting graph.card_previews. Pictures of 128 px come from a background job at the 256 px rung (cache hits on the viewed path), cancelled on each edit; cards with a preview are taller everywhere their rectangle is used. Tests, 60-ca
- **17:49** `4ded36b` M3 HL2: Per-node presets (14 files)
  - Presets menu on the inspector's Node tab: built-in and user presets (*.tpreset.json), apply as one undo step with a notice for skipped parameters, Save as preset, Delete preset, Show folder. Three built-in Noise presets. UI script node_presets (tiers A and B). Fix: the Output node's Layout uses a drop-down (five segments overflowed the inspector).
- **17:06** `845cdc5` M3 HL13: Replace node, copy and paste all parameters, node notes (14 files)
  - Replace with... changes a node's type in one undo step and keeps every link that still fits; Copy/Paste parameters between nodes of one type (another type is refused with a message); NodeDoc::note with a serde default, written only when set, so old files save unchanged. UI script steps in graph_edit_undo.jsonl pass in tiers A and B.
- **16:59** `4afd3ae` M3 HL12: UI script, fixture and handoff (4 files)
  - tests/ui/range_histogram.jsonl passes in tier A and B; threads.md lists the terrane-histogram thread.
- **16:56** `b0d0c2c` M3 HL12: Histogram behind range sliders (13 files)
  - Remap, Clamp and Band Select draw the histogram of their input heights above their Low and High sliders. The histogram is made on a background thread from the preview at the viewed rung and hidden when no preview passes through the node. New kit widget range_histogram; inspector module input_histogram.
- **16:35** `49198a3` M3 HL22: Gabor, Phasor and Wavelet noise kinds (9 files)
  - Three CPU-only kinds of basic.noise: sparse Gabor convolution (Lagae et al. 2009), phasor stripes (Tricard et al. 2019) and wavelet noise (Cook and DeRose 2005), with new parameters Direction, Anisotropy and Bandwidth. Spectrum tests for the band limits; old kinds and goldens unchanged; GPU kernel declines the new kinds. Fixture tests/fixtures/m3/HL22.terrane, docs and handoff.
- **16:34** `dac8969` M3 A11: Settings, help windows, Issues popover and HIG pass (25 files)
  - Settings (Appearance, Performance with threads, compute, GPU adapter, budget, self-test and benchmark, Shortcuts), node reference and About windows, Issues popover from the status bar, four UI scripts with light and dark goldens, HIG checklist in the handoff note.
- **16:31** `361e0c9` M3 HL21: Gradient Blend and Cliff Boost nodes (7 files)
  - Poisson image editing (Perez, Gangnet and Blake 2003) solved at S with ops::laplace, which gains solve_poisson (right-hand side, pure Neumann case, difference-form residual) and divergence; solve keeps its bits. Gradient Blend joins two terrains by a mask with no step at the seam; Cliff Boost multiplies slopes above a threshold by a gain and rebuilds the terrain. Fixture tests/fixtures/m3/HL21.ter
- **16:09** `da7dccd` M3 HL16: Compact graph spec for scripts (7 files)
  - terrane spec from|validate|make: a line-based text form of a project graph (nodes, parameters, links), validated against the registry with line-numbered problems, made into a project with a tidy layout. Every fixture project round-trips to an equal graph. Docs: docs/dev/graph-spec.md.
- **15:42** `15c4f63` M3 HL5: Random receivers per iteration in the stream-power solve (6 files)
  - Hydraulic Erosion option Routing: Single receiver (default, old bits) or Random per iteration (Schott et al. 2023): every iteration but the last of a level draws one lower receiver per cell with MFD weights, hashed on world cell, level and iteration; finer levels choose inside the inherited corridor. Tests: MFD mean on a cone, shorter straight runs, threads, tiles (rule 3b), fixture tests/fixtures
- **15:40** `b3b919f` M3 HL15: Seed variants in one build (11 files)
  - terrane build --variants N [--vary NODE]: one folder per variant with outputs, manifest and a project copy with the variant's seeds (hash of seed and index); a top manifest; resume skips finished variants. Build tab: Variants field and variant progress; UI script variants_build.jsonl.
- **15:31** `8c148c0` M3 HL10: handoff, measured triangle counts (2 files)
  - Canyon chain at 1024 and 4096 with the shared budget; stand-in counts at 1024-4096.
- **15:22** `c429c56` M3 HL10: Adaptive mesh and GLB export (11 files)
  - Output layout Adaptive mesh (greedy insertion after Garland and Heckbert 1995, Delaunay, exact integer predicates, deterministic ties), tiles that share border vertices exactly, triangle budget shared over tiles in two passes, GLB writer (gltf crate) and OBJ with normals, UVs and an optional colour texture. Format GLB mesh (proposed name).
- **15:15** `d6010bd` M3 HL20: Seamless Tile node (6 files)
  - compose.seamless_tile (Global): makes any field tile in x and y by blending it with copies moved by half the world; Cross-fade or Best cut (minimum-error closed cut, Efros and Freeman 2001) found in prepare at S. Harness runs per mode, unit tests, docs, fixture, handoff note.
- **14:51** `2ac9592` M3 GP6: CLI gpu commands and the user's GPU benchmark (12 files)
  - terrane gpu info (adapters, chosen adapter, limits, heaps, features, budget, stored state), gpu selftest (fresh GP2 self-test, stored), gpu bench (self-test, per-kernel calibration at 1K/2K/4K, transfers, longest dispatch, tiled build on both backends, thread scaling; terrane-gpu-report.json/.md; calibration and benchmark mark stored only on hardware adapters). User guide docs/perf/gpu/README.md, 
- **14:17** `7f77b7e` M3 HL6: source blocks grow with the grid (4 files)
  - The default stochastic source block is side/256 px (at least 4), so large simulation grids keep about 262 000 walks: Water Bodies at S 4506 went from 370 s to well under 100 s. Handoff with measured speeds and the images looked at.
- **14:16** `0d60ec2` M3 HL18: UI script waits for the undo preview; handoff results (2 files)
- **14:07** `7fc75a4` M3 HL1: Splat map and normal map export (9 files)
  - Output layouts Splat RGBA (Unity/Unreal/Godot file sets, largest-remainder quantisation summing to 255/65535, float sums within 1e-6, JSON sidecar) and Normal map (central differences, strength, OpenGL/DirectX green, 8/16-bit) in build/export_splat.rs; variadic Layers input on basic.output; linear PNGs without colour-space chunks; build wiring in export/plan/driver.
- **13:55** `8c12a04` M3 HL18: Output-adjust group (pointwise only) (23 files)
  - Optional framework group fx.adjust.* (invert, gain, gamma, remap, clamp, mix with input) applied by the evaluator to a node's first height output after eval and before the mask blend; part of the cache key only when set, so default results and keys stay bit-equal. Additive contract change (NodeSpec::output_adjust, change log row 15); off on the nine volume-rule nodes. Collapsed Adjust section in t
- **13:47** `8f2ec89` M3 HL6: Stochastic flow accumulation (11 files)
  - ops::flow::stochastic: MFD-weighted random walks from world-aligned source blocks, fixed-point atomic sums (same bits for any thread count and tiling), mean equal to MFD accumulation. Licence check of erosiv/geotransport (MIT) and paper venue recorded first. Flow accumulation option (Routed default, Stochastic) in Water Bodies and Drainage Metrics; bench row; fixture; handoff.
- **13:25** `e7e4896` M3 N20: Pack render (Light Bake, Camera View), terrane render and palette extract (17 files)
  - Light Bake bakes direct, sky and bounce light with the terrane-light kernels (far field, rule 3b at 4/255); Camera View passes height and colour through and its Render action writes all passes as 16-bit PNG and EXR. terrane render runs a camera from the CLI; terrane palette extract writes .tpal.json files. Fixture tests/fixtures/m3/N20.terrane, docs/nodes/render.md, handoff note.
- **13:14** `1580791` M3 HL8: Dendritic Noise kind (7 files)
  - New Noise kind Dendritic (after Gaillard et al. 2019, Dendry): branching valleys or ridges from a multi-level network of downhill links and attachments to coarser links; pointwise, tiles bit-equal, CPU only (GPU kernel declines it). New Bool parameter Ridges. Old kinds keep their bits.
- **13:05** `730d5fc` M3 A9: Build tab and build child runner (19 files)
  - Inspector Build tab: profile editor (threads, compute, low priority, on GPU failure), area map for a region, estimates from terrane plan, notices with per-node backends, child runner with thread/compute/GPU/budget split, tile grid, cancel via SIGINT, log, open folder. App previews with one thread while a child builds. Panel::tick hook, CLI start event carries region_px. UI script tests/ui/region_b
- **12:11** `8a951ad` M3 HL7: Branching Gullies node (10 files)
  - Multi-octave procedural erosion filter in the rock pack: phasor-noise gully stripes (Tricard et al. 2019) oriented along the accumulated gradient, so finer gullies branch off coarser ones. Licence check of the reference shader recorded first (unclear, so paper only). Conformance quick and full, goldens, docs, fixture.
- **11:58** `a94d2fa` M3 HL3: Coastline Shaper node (6 files)
  - New node water.coastline_shaper: Shore profile (Dean 1977 equilibrium shoreface, shelf blend, berm, cut-only scarp that sets cliffs back, after Bruun 1954) and Smooth shore, from the banded signed distance to the waterline; exposure input widens beaches; outputs height, shoreline, beach. Conformance quick and full tier, Dean within 1 %, cliff scarp test, tile test, docs, fixture tests/fixtures/m3/
- **11:41** `92837d8` M3 HL17: Talus-limited fill operation (eikonal) (5 files)
  - ops::talus_fill: fast marching (Sethian 1996) with fixed tie-breaks, reach cap, upward/downward growth; tests for the cone error, cap, threads; bench row in benches/ops.rs.
- **11:39** `2a4a98f` M3 HL14: Switch, Wire Point, Send and Receive nodes (17 files)
  - Four pass-through nodes in the basic pack. Send/Receive link by channel name; the graph treats the link as a real edge (loops refused on connect, channel change and Send removal) and the evaluation snapshot skips pass-through nodes, so cache keys equal a direct wire. Switch plans only the picked input. Graph panel draws the channel and a dashed link; fixture, UI script, handoff.
- **11:30** `c5a0c53` M3 B4: CLI build, plan, bench, convert and cache (11 files)
  - terrane build (profiles, overrides, resume, force, memory budget, JSON progress, SIGINT cancel, exit codes 0/1/2/3, Auto-after-benchmark rule), plan (tiles, bytes, scratch, seconds, backends, threads, uncalibrated GPU label), bench (per node on CPU and GPU), convert (formats and tile sets through B3 writers), cache info/clear. End-to-end tests in tests/build_cli.rs; signal-hook added for safe sign
- **11:19** `52dc7c1` M3 HL9: Point Stamp node (6 files)
  - New node compose.point_stamp: stamps a crater, cone, dome, island or a wired shape at points, along a path or at its own Poisson scatter; Max (order independent) or Add (fixed order). Harness runs, docs, fixture project and handoff note.
- **10:42** `96648a8` M3 HL4: Uplift-driven mountain growth in Hydraulic Erosion (8 files)
  - Optional Uplift mask input with Uplift rate (m/yr) and Duration (years) in Hydraulic Erosion: every solve step raises the land by U dt before the implicit stream-power step (Braun and Willett 2013), outlets stay the base level. Without the input results are bit-equal. Steady slope-area test, thread and default-bits tests, HL4 fixture and golden, docs and handoff note.
- **10:39** `116367b` M3 B2: handoff, real-chain build tests (3 files)
  - Kill/resume, cancel latency, size and tiled-vs-direct measurements on the m2 chains; prepare counter in the build report; handoff note.
- **09:56** `f1d852e` M3 GP5: GPU kernel horizon scan (Occlusion) (8 files)
  - WGSL horizon scan for datamaps.occlusion: host-built max pyramids and tables from terrane-light, far field from ctx.coarse, dispatch by row band and azimuth, half resolution with depth-aware upsampling. Rule 12 full tier and rule 3b on the GPU path pass on lavapipe (bit-equal to the CPU there). GPU contract part B frozen.
- **09:33** `321eb9f` M3 HL11: Per-node time in the UI (8 files)
  - Engine bridge keeps per node the compute time of the last computing preview rung, its resolution and run/error counts. Node cards show a time badge (Node time), the inspector a Last run row, the Outline a stable Sort by time. UI script tests/ui/node_time.jsonl passes in tiers A and B.
- **09:02** `901845a` M3 B2: Build planner, driver, journal, estimate and export (10 files)
  - Profiles, plan (tiles, blocks, node classes, halos, materialisation, backends, estimate), journal with resume, driver with cancel and GPU failure rules, export of Output nodes. Real-chain tests in terrane-nodes/tests/build.rs.
- **08:59** `d01dc4c` M3 L2: rustfmt of the review test (1 files)
  - Formatting only.
- **08:58** `08b9cea` M3 L2: Bake and camera render kernels (7 files)
  - Texture-space Light Bake (direct, sky with bent normal, one or two horizon-gathered bounces, half-resolution bounce), CPU camera ray-marcher (max-pyramid picks, water with Fresnel and absorption, aerial perspective, height fog with optional light-shaft march, 1/4/16 samples), pass buffers, tone map with dither. Tiles bit-equal to the direct bake; golden test scene.
- **08:29** `fc382d5` M3 B3: Tiled export (2 files)
  - Tile sets (any tile size, shared edge, rows from the south, naming templates and presets), single files up to the format caps (PNG streamed by bands, TIFF/BigTIFF and raw r16/r32 written at file offsets in any order, EXR and WebP whole), manifest entries with blake3 and tile placement. Encoding in the evaluation pool, writes on the IO threads. Tests: reassembled tiles equal the single file for 13 
- **08:55** `5d39d8a` Merge plan update: M2.5 merged, M3 active (#6) (0 files)
  - Plan: M2.5 is built and merged; M3 is active
- **07:54** `b9c366b` M2.5 report: header says built and merged (1 files)
- **07:54** `79b4719` Plan: M2.5 is built and merged; M3 is active (4 files)
  - PLAN.md, plan.json and plan.html: M2.5 merged by PR #5 (merge 5dcad3b, 2026-12-21), report docs/dev/m25-report.md. All 16 M2.5 packages are done, each with its deviations in its statusNote. Gate HG2 approved on 2026-12-21; decision 17 answered. Numbers after the clean-code work: 2571 passed, 0 failed, 30 ignored; full-tier conformance 30 of 30 in 6 packs; rule 12 3 of 3. M3 is active; M4 and M5 st
- **06:16** `1af03f1` README: M2.5 is built and merged (1 files)
- **06:46** `5dcad3b` Merge M2.5 Refinements (#5) (0 files)
  - M2.5 Refinements: review ideas, app fixes, Topographic mode, clean code

### 2026-12-21

- **20:16** `81beac1` Names: the user approved all HG2 names (gate HG2 open) (3 files)
  - All 47 rows of the HG2 table change from proposed to approved; the user's reply was "Approve all names". The names test requires a registered node only for approved rows of the Nodes by pack tables; HG2 rows may name nodes of later packages. Strict check TERRANE_NAMES_STRICT=1: 10 of 10 pass.
- **15:47** `32f960e` Clean code: cleanup report (2 files)
  - Report of the clean-code work (1674db54..d5f4f4e): method, before and after numbers per area, review findings, CI and UI test results, skipped items and open items with owners. The HTML is self-contained (no external requests).
- **13:32** `d5f4f4e` Clean code: review fixes (13 files)
  - Fixes from the review of the clean-code refactor. No result changes. - distance::halo_px doc says truly how it differs from node::halo_px. - blur: own TAP_RADIUS_EPS (1e-9) for the Gaussian tap radius, not PX_RATIO_EPS. - color: VARIATION_L_STEP is VARIATION_L_MAX, with a correct doc. - xtask ci: module doc wrapped at 100 columns. - app-core dispatch: each action group lists its variants once; dis
- **10:55** `1575fe8` Clean code (packs-b): Color Layers on_region and named steps (1 files)
- **10:55** `fe57488` Clean code (packs-b): Grid::of and named slip-face and ripple constants (3 files)
- **10:45** `e0372b4` Clean code (packs-b): split Volume Displace eval into its three stages (1 files)
  - eval calls moved_vertices, rasterize_mesh and fill_uncovered_and_overhang. The overhang scale (a quarter of the amplitude) and the vertex chunk rows are named. Height, overhang and stats are bit-equal for noise and pattern sources.
- **10:44** `1803661` Clean code (packs-b): split the Import image branch (1 files)
  - eval_image calls prepare_height_channel, a HeightMap for the Levels mapping, SourceUv (the one world-to-source map used by both loops), sample_height_and_mask and sample_color. Height, mask, colour and warnings are bit-equal for PNG, WebP and SVG sources with every level, edge and filter mode tried.
- **10:44** `6703f66` Clean code (packs-b): split Sketch Height render into its three steps (1 files)
  - The band closure calls add_bake_offset, apply_strokes (with stroke_segments_in_band and stroke_pixel_span) and naturalize_band; naturalize_target names the 0/1 weight target. Same stroke order and f32 maths; output bit-equal for every profile, with and without naturalize.
- **10:44** `afddec0` Clean code (packs-b): Gully Carve per-pixel steps (1 files)
  - The band loop now reads height and slope and calls direction_bins (blend edges named BIN_BLEND), meander_offset and gully_at; the nesting drops from seven levels to four. Candidate and pattern are bit-equal to the old code.
- **10:42** `3667e90` Clean code (packs-b): Surface Style recipes as one fn per style (2 files)
  - The style is a Style enum read once (a lookup parallel to STYLES); each recipe is its own function and the defaults, common settings and seeds are applied in normalize_stages. The recipe numbers stay as they are (the table in the module docs). Fine Detail keeps its kind as an FbmMode in place of a bool. Stage params are equal to the old ones for every style.
- **10:36** `a303ef7` Clean code (packs-b): route assist window and step cost, Route Grade notes (2 files)
  - The A* search uses a Window (margin share named), step_cost and trace_back; the cancel interval is CANCEL_EVERY_STEPS. Route Grade eval uses road_notes, road_stats and one RASTER_OUTPUTS table in place of two parallel arrays. Paths are equal to the old search.
- **10:36** `a0a3a1d` Clean code (packs-b): split the route profile solve (1 files)
  - solve calls pin_grade_floors, target_profile, smoothing_lambda and close_loop; the grade margin is GRADE_MARGIN. Profiles and conflicts are bit-equal.
- **10:36** `be2521d` Clean code (packs-b): Detail Transfer high_pass helper (1 files)
  - The four copies of 'field minus its blur' are one high_pass function, and the statistics branch is amplitude_modulated. Same calls in the same order; output bit-equal.
- **10:36** `6d9b321` Clean code (packs-b): Ice Flow crevasse helpers and constants (1 files)
  - crevasse_cut replaces the two copies of the cut expression; ice_and_crevasses holds the per-pixel loop. The crevasse fade, value band, largest share and chunk rows are named; the stale too_many_arguments allow on solve is gone. The pixel centre stays inline: Region::pixel_center rounds differently. Outputs are bit-equal.
- **10:36** `b9bae5d` Clean code (packs-b): split the shallow ice time loop (1 files)
  - run keeps its work arrays in a Scratch struct and calls choose_time_step, outflow_limit and update_thickness (with limited_rate). The end tolerance and the dt_max floor are named. Band order of the lost and added sums is unchanged; results are bit-equal in both step modes.
- **10:36** `9dba675` Clean code (packs-b): split the ice carve epoch into named steps (1 files)
  - The epoch loop calls plug_flow, trough_near, cut_depth and moraine_weight. The hardness gain, the ice cover threshold, the speed cap, the edge reach, the pressure fade start, the cover and thickness guards and the moraine ring width and weight are named constants. Results are bit-equal (Ice Carve prepare and tile outputs checked against the old code).
- **10:24** `34747f1` Clean code (tools): split the eval summary into named steps (1 files)
  - run_eval calls add_mask_summary, add_field_summary and write_hillshade. The JSON is unchanged (keys are sorted by serde_json's map).
- **10:14** `cac0583` Clean code (tools): cross-reference the two hillshades, name the PNG step (3 files)
  - The CLI and testkit hillshades each say why the other exists and why they stay apart. The GPU tolerance tests name the 16-bit PNG step PNG16_STEP.
- **10:14** `3ba2e46` Clean code (tools): split the tsan step into named steps (1 files)
  - run calls print_exclusions, prepare_report_dir and run_package. The --tsan --dry-run output is unchanged.
- **10:14** `1521b9a` Clean code (tools): one idea per golden bless test (1 files)
  - bless_flow_for_fields becomes seven tests (missing, bless then match, tolerance, region or unit mismatch, rebless, corrupt file, no temporary files) with a shared blessed_golden helper. Test code only.
- **10:12** `58f6af3` Clean code (tools): eval self-test, raster write and action in named steps (1 files)
  - selftest_kernels calls strict_gpu_opts, compare_kernel_outputs (early returns instead of a break chain) and record. write_data and the Image action result share write_raster. run_action calls resolve_action and action_backend. Messages, files and JSON are unchanged.
- **10:12** `5d1cc99` Clean code (tools): split the info text form by mode (1 files)
  - to_text picks build_text or project_text. The label column width is LABEL_WIDTH, and the nodes, issues and warning headers use the same line helper instead of hand-padded strings. The text is byte-equal.
- **10:08** `2984e1d` Clean code (packs-b): Map Sheet SVG writer, pixel painter and label grid (3 files)
  - export_svg uses an SvgWriter with one method per part (header, grid, contour groups, water and coast, labels, furniture) and one simplified_contours helper. render builds a Painter once and calls one method per step of the module doc. The grid, index, coast and font ratios shared by the raster and SVG sheets are named in sheet.rs; the SVG depth contours use topo::DEPTH_CONTOUR_ALPHA. label_in_cell
- **10:08** `05b10cc` Clean code (packs-b): split contour trace into march, incidence and stitch (1 files)
  - trace now calls march_cells (marching squares per row band), an Incidence table with one shared run lookup for other and degree, and stitch_chains (open chains first, then loops). Output is the same (checked point for point against the old trace).
- **10:02** `c4fb099` Clean code (packs-b): split pattern sample into one fn per kind (1 files)
  - Pattern::sample is now the wrap plus a dispatch to masonry, planks, rings, cells, hex, stripes, studs and weave. The hash salts and the shape numbers (ring and stud radius, ring centre jitter, cell point range, grain, ring and weave levels) are named constants. Kind::from_id is a lookup in a table parallel to KINDS. Results are bit-equal (checked against the old sample over all kinds).
- **10:01** `50a858b` Clean code (tools): split the bench kernel lists and main into named steps (2 files)
  - Kernel::new with bytes, estimate and note setters replaces the 10-field literals. kernels() concatenates blur, noise, flow, codec, store, resample and par kernels in the same order; light_kernels() concatenates pyramid, horizon, sun and picking kernels. real_main calls build_inputs, time_kernel (quietest_run, time_once), cost_inputs and write_report. The cost inputs are a CostInput struct, to_mark
- **09:55** `fd29a9e` Clean code (tools): split the CI run into named steps (3 files)
  - run() is now a short list of steps: check_fmt, check_names, check_clippy_copies, check_one_wgpu, check_wgpu_free, select_crates, lint_and_test_groups, feature_steps (trial GPU kernels, CLI binary), run_tsan and print_summary. git and cargo_out share command_stdout; names::report prints the deny-list hits for both callers. The agent-env defaults are named constants, Kind::target_dir_name builds the
- **09:52** `de72b27` Clean code (tools): conformance harness steps, names and rule table (1 files)
  - run_at splits into replay_in_child, make_rig, Rig::finish_in_child and run_rules. Rig::build wires fixtures through fixture_source and connect_source, with named salt constants. Rule 8 names its absolute floor and the height pair; rule 9 splits the primary check from the JSON round-trip. Rig.s is now Rig.setup. The rule 2 row lists the 2, 3 and 7 thread runs of the full tier.
- **09:52** `9511a5d` Clean code (tools): split the rule-6 child run into named steps (1 files)
  - run_child now calls SandboxDirs::prepare, child_command, wait_with_timeout and read_outcome. The poll interval and the stderr tail length are named. Messages are unchanged.
- **09:47** `ca1cfc9` Clean code (tools): name the palette generator tuning constants (1 files)
  - The variation, jitter and rock-mix numbers get named constants. generate splits into role_colors and assemble_palette; the id format is one helper; the range message uses the count constants. All 2,400 palettes are bit-equal.
- **09:47** `2f882e3` Clean code (tools): split kmeans_oklab into named steps (1 files)
  - Seeding, assignment, update with empty-cluster reseed and weights become their own functions. The limit 64 is MAX_CLUSTERS. Results are bit-equal (checked by a hash of all clusters before and after).
- **09:43** `3683f53` Clean code (packs-a): split Output problems into three checks (1 files)
  - problems() calls name_problems, format_problems and naming_problems; the messages keep their order. The Output tests pass.
- **09:43** `48df702` Clean code (packs-a): Noise id lookups and warp constants (1 files)
  - NoiseKind::from_id and CellValue::from_id replace the inline id matches; warp_of builds the warp settings, and WARP_LACUNARITY and WARP_ROUGHNESS name its numbers. The basic goldens and conformance tests pass bit-equal.
- **09:40** `cb33068` Clean code (packs-a): split densify into named steps (1 files)
  - knots_finite, segment_pieces, piece_length and knot_arcs leave densify; the two copies of the piece length sum are one function. The path goldens and the common.rs tests pass bit-equal.
- **09:40** `bd9da53` Clean code (packs-a): one segment-set and halving helper for Roughen (1 files)
  - segment_set and first_free_halving replace the copied segment-set build and the copied 'try, halve, else fall back' loops of the fractal and meander modes, with the same factors and add_seg order. VARIATION_SPAN names the 0.8 of the bend lengths and amplitudes, and smooth01 gets a doc. The path goldens and the no-self-crossing tests pass bit-equal.
- **09:40** `131fa34` Clean code (packs-a): split the droplet trace into named steps (1 files)
  - bilinear, footprint (brush or corners, once for the deposit, the cut and the final drop), deposit_step and erode_step leave trace; a Pos struct carries the droplet position. SPEED_GAIN and LOOSE_TAKE_SHARE are named. The f32 sums keep their order: the droplet tests, the erosion goldens and the thread-equality tests pass bit-equal.
- **09:40** `6ae7675` Clean code (packs-a): split the stream-power solve and Hydraulic Erosion prepare (6 files)
  - stream::solve_ext becomes a short driver: Solver::run_level, level_inputs, erode_iteration, level_start, level_soil, route_step, stream_power_step, deposition_step (deposit_at, donor_cap), clamp_lake_area and paste_finest, with the progress, cancel and totals in a Run struct. relax_with_floor (common.rs) and creep_with_floor replace the four None/Some floor dispatches; talus::Grid::of and CreepGri
- **09:24** `6d1bd33` Clean code (packs-a): split the pigment routing into named steps (1 files)
  - route_pigment_with becomes a driver over pickup_settle_shares, transport, settle_lakes and blend_shares, with the same f64 accumulation order. The deposit settle boost, the cancel stride and the chunk size are named. The weather fixture and the mass-conservation tests pass bit-equal.
- **09:24** `ea27ebd` Clean code (packs-a): name the Plants climate numbers (1 files)
  - The flatness slopes of the wetness estimate, the near-water gain, the wetness mid-point, metres per kilometre and degrees per radian are named. The per-pixel climate moves into Climate::at and the cover factor into Weights::habitat, with the same f32 expressions. The life goldens and tests pass bit-equal.
- **09:24** `9905906` Clean code (packs-a): Rock Scatter presets as named values (1 files)
  - RockPreset::TALUS and RockPreset::CHANNEL replace the six 'if channel' literal pairs of FragmentOp::rock, with the unit and the reason of each field. Same values, so the life goldens and tests pass bit-equal.
- **08:45** `8ec74ad` Clean code (packs-a): one small function per landform character (1 files)
  - character dispatches to one method per kind on a Pixel struct (peak, range, cone, tableland, gorge, impact, rolling, isle, scarp, spire, badlands, plate_field, basalt_columns, scaled_by_detail for Basin, Dome and Custom). The Range foot, spur start, cone crater and isle shelf shares are named; the other per-kind gains stay literals as visual tuning. The f32 expressions are copied unchanged, so the
- **08:45** `c45dbe1` Clean code (packs-a): split the Landform renderer and eval into named steps (1 files)
  - Renderer::rows becomes a driver over one method per step of the module doc (frame_positions, apply_warp, apply_twist, apply_meander, signed_distances, apply_irregularity, blend_weights, character_noises, combine_row), with row_of for the base and profile-mask rows. The noise plans move into NoisePlans::new, the DetailMode to FbmMode match becomes a From impl, and the block loop moves into render_b
- **08:40** `d8d9576` Clean code (packs-a): split the constrained flood into named steps (1 files)
  - fine_water becomes a driver over BlockCover, bodies_in_cover, clamp_levels, BlockFlood (wet, block, flood_window), quick_body and paste_blocks. unkey is the named inverse of key, and neighbours4 holds the 4-neighbour loop of the spill search and the window flood, in the same east, south, west, north order (with tests). Results are bit-equal: the water goldens and the tile-invariance tests pass.
- **08:40** `48bed75` Clean code (packs-a): split River Channel prepare and meander migrate (2 files)
  - River: centrelines, Valley::of (axis, long profile, floor half-width), the elevation curve, bend_of and segment_grids leave prepare_impl; super_smooth is gone (moving_average), the bend smoothing calls meander::smooth3, and the bounds margin, line samples, Chaikin rounds, floor spread, smoothing passes, hardness resistance and progress stride are named. The pixel loop uses par_pixels. Meander: the
- **08:40** `e115625` Clean code (packs-a): split Water Bodies prepare into named steps (2 files)
  - prepare_impl becomes a driver over carve_shape_lakes, body_table, outlet_on_dam, interior_seeds, candidates, stream_lines, dam_overflows and flow_map; grow_box replaces the two copied box updates. The chunk size, the routing base resolution, the dam test, the Chaikin rounds, the overflow trace limit and the smallest stream threshold get named constants. The preview branch of eval reads a table of 
- **08:31** `6ed3fbc` Clean code (view-gpu): one idea per point decimation test (1 files)
  - The software point limit, the stable subset under camera moves and the whole-pixel pan are three tests; many_points_scene() holds the shared set-up. The assertions are unchanged.
- **08:27** `5a46268` Clean code (view-gpu): split the RGBA8 readback and map the terrane-view modules (2 files)
  - read_rgba8 is ChannelOrder::of, copy_to_staging, map_blocking and unpad_rows, with one readback_err. lib.rs lists the modules. Same bytes: every golden matches with difference 0.
- **08:27** `5db446c` Clean code (view-gpu): name the rule-12 fixture salts and split the strict fault check (2 files)
  - parity.rs: first_port() replaces three copies of the first-output lookup, SALT_PER_INPUT and MASK_SOURCE_SALT name the fixture salts, strict_fault_fails() is its own step. terrane-gpu lib.rs gets a module map. Same graphs, same salts.
- **08:24** `0b7f9e0` Clean code (view-gpu): name the camera, LOD bias and point radius constants (3 files)
  - FRAME_MARGIN, DEPTH_SLACK, FAR_SLACK, NEAR_SLACK, MIN_NEAR_FAR_RATIO, MIN_NEAR_M and DEFAULT_ASPECT in the camera; BIAS_STEP_LEVELS and MAX_EXTRA_BIAS_LEVELS in the CDLOD selection; DEFAULT_POINT_RADIUS_PX and POINT_RADIUS_RANGE_PX for points. Same values.
- **08:24** `583153e` Clean code (view-gpu): split the renderer constructor and the feature prepare step (2 files)
  - ViewRenderer::new puts named parts together: terrain_bind_group_layout, sky_bind_group_layout, pipeline_layout, shader_module, terrain_pipeline, sky_pipeline, grid_buffers, instance_buffer, uniform_buffer, Placeholders, sky_table_texture and sky_bind_group. MSAA_SAMPLES, GRID_VERTEX_BYTES, NODE_INSTANCE_BYTES and INITIAL_INSTANCE_CAP name the bare numbers. modes::Features is now FeaturePasses (fie
- **08:22** `a5826f1` Clean code (view-gpu): one shared harness for the viewport render tests (3 files)
  - tests/common/mod.rs holds the device, the scene helpers, render, iso, diff, the manifest text and check_golden with a GoldenSet (V1: tests/golden, V2: tests/golden/v2 and TERRANE_V2_SHOTS). render.rs and features.rs keep only their own helpers. Every golden matches with difference 0.
- **08:20** `42a9ea6` Clean code (view-gpu): GPU kernels share helpers, name the noise header and split thermal steps (14 files)
  - One invalid() helper in terrane-gpu-kernels and one runner::serial_device() for the parity tests. noise: CellValue enum, parse_kind, parse_basis, parse_cell_value, warp_settings, WARP_LACUNARITY and WARP_ROUGHNESS, named header word offsets (the H_* of the WGSL). thermal: validate_window, window_offset, run_flags and State::from_ctx. The layers test is split into one test per configuration plus th
- **08:15** `f88ba79` Clean code (view-gpu): split the GPU self-test probe and the calibration into named steps (2 files)
  - run_gpu returns a ProbeRunError (Gpu or NotRun) instead of a nested Result. probe is precheck, probe_backends, run_gpu and compare_outputs; KernelResult::new builds every result. calibrate is measure_transfers, time_kernel and kernel_cost, with named time units (NS_PER_S, NS_PER_MS, MIN_TRANSFER_NS). Same decisions, the same detail texts.
- **08:13** `e7baff1` Clean code (view-gpu): split the horizon scan, sun sweep and picker into named steps (5 files)
  - horizon_scan becomes coarse_factor, Scanner::new, scan_raw, blur_raw and upsample, with named raw channels (RAW_AO, RAW_VALID, RAW_HEIGHT, RAW_BENT), one write_open_sky, one rotation_index, and named constants for the blur taps, the depth sigma and the tolerances. Scanner::sample picks fine_bilinear, fine_pyramid, coarse_pyramid or coarse_bilinear. sun_sweep: lattice_bounds, HeightSampler, LimbWin
- **08:00** `0caf24d` Clean code (core): split the banded EDT into column pass and lower envelope (1 files)
  - column_distances() is the column pass; LowerEnvelope holds the parabola envelope of one row with named fields (apex_x, apex_height, boundary_x for the paper's v, f, z) and builds and samples it. Same arithmetic.
- **07:49** `fa5058c` Clean code (core): one pixel-ratio tolerance, Region::union, split engine error test (11 files)
  - - PX_RATIO_EPS (region.rs) names the 1e-9 float-noise tolerance of pixel sizes and ratios at all nine sites; whole_ratio() replaces the copied whole-ratio check in blur::low_pass_lod and flow::inherit. - distance::halo_px says why it differs from node::halo_px (kept apart). - Region::union replaces the planner's private union(). - The engine test error_and_blocked_states becomes six tests, one ide
- **07:30** `9164b2b` Clean code (core): split the evaluator's long functions into named steps (7 files)
  - - Engine::run_step: run_resample_step, run_bypass_step, StepBackend::new, bind_inputs, bind_context, run_prepare, try_gpu, apply_mask_blend; RunCtx carries opts, cancel and snapshot (no too_many_arguments). - Engine::run_outputs: run_ready_step, hold_value, cancel_rest, release_consumed_inputs, slot_outputs. - The pull pass and the target error mapping are one shared helper for the reference and t
- **07:30** `7d273d8` Clean code (core): split the stale register_all test (1 files)
  - The packs are no longer stubs. One test checks that the registry has no problems, one (feature trial-nodes) that it holds every trial node.
- **07:30** `da60203` Clean code (core): name chunk sizes and limits in the ops kernels (5 files)
  - MASK_CHUNK (streams), PASS_CHUNK (scatter), MAX_EVEN_ODD_BANDS (sdf), UNREACHED (flats), and the MFD contour lengths CONTOUR_CARDINAL and CONTOUR_DIAGONAL plus MAX_REFINE_FACTOR (routing). Same values.
- **07:01** `dba058a` Clean code (app): split the Nodes tab ui into steps (1 files)
  - Finding A25. The NodesTab ui is split into search_keys, search_field, rows_ui, section_rows, drag_row_to_graph and footer_ui. The order of painting and of side effects is unchanged.
- **06:55** `99cf66b` Clean code (app): split the colour picker body into its parts (1 files)
  - picker_ui calls lc_plane, hue_strip, numeric_sliders and hex_row, in the same order, then stores the state (finding A27).
- **06:53** `acb9292` Clean code (app): split RenderBridge::apply_done per job kind (1 files)
  - apply_prepared, apply_colors, apply_light, apply_tile, apply_overlay and apply_reference take the long arms out of the 163-line match. Same field updates in the same order (finding A10, the apply_done part; the file is not split into a directory module).
- **06:51** `e76202a` Clean code (app): the outline carries a status tone, not a word match (1 files)
  - OutlineItem gets tone: Option<Status>, set once from the NodeState by state_tone; tone_color maps it with Tokens::status_color. The colour of every state stays the same; the word is only for display (finding A20).
- **06:51** `fb394fd` Clean code (app): name MIN_CHROME_ZOOM in the graph canvas (1 files)
  - The three z.max(0.5) of the card chrome use one named constant (finding A24, constant part only).
- **06:51** `96a500a` Clean code (app): name the toast width and margin; extract toast_card (1 files)
  - TOAST_WIDTH_PT (340) and TOAST_MARGIN_X_PT (12) replace the literals; the content width 316 is computed from them. toast_card takes the card out of a 12-level closure (finding A35).
- **06:51** `b806c4b` Clean code (app): prepare_scene and show_rung are test helpers (1 files)
  - Only tests call them, so they are cfg(test) instead of allow(dead_code). The docs of prepare_scene_for and show_rung_of now carry the description (finding A30).
- **06:32** `23c2649` Clean code (app): split the viewport ui into its frame phases (1 files)
  - ui now reads as a list of calls: sync_view_state, update_backend, frame_first_terrain, handle_forwarded, handle_preset_keys, navigate, render_image, the tools, header_chips_ui, compass_ui, the captions, options_bar_ui, context_menu_ui and finish_frame. FrameInfo carries the rectangle, sizes, clock, animation length and bounds of the frame, and act() replaces the six-argument handle_action calls. S
- **06:28** `63fcc07` Clean code (app): split StackPanel::row_ui into painting and widget steps (1 files)
  - paint_row_frame, paint_grip_and_category, bypass_or_base, status_dot, paint_status_tag, layout_side_chips (SideChip), paint_hidden_count, paint_title, side_chip_widgets, bypass_widget, row_gestures and row_context_menu (RowAt). The layout numbers 12, 28, 76 and 10 become ROW_GRIP_X, ROW_CATEGORY_X, BYPASS_WIDE_W and CHIP_PAD. Same painting and widget order (finding A3).
- **06:26** `67e2470` Clean code (app): split CurveEditor::ui into steps (1 files)
  - knot_interactions (returns KnotEdits), add_knot_on_click, paint_plot, register_knots and selected_knot_row. eval_curve already names its method (monotone cubic). Same order of edits and painting (finding A7).
- **06:26** `97de2d9` Clean code (app): split GradientEditor::ui into steps (1 files)
  - EditorFrame holds the bar, marker row, track and tear-off line of one frame, with allocate, marker_responses, drop_target, paint and register_hits. marker_interactions returns MarkerEdits; apply_marker_edits and stop_row_ui do the rest. Same order of edits and painting (finding A6).
- **06:23** `109b594` Clean code (app): split LayerList::show into steps; one paint_grip (3 files)
  - reserve_rows, row_keys (returns a RowKey), row_menu, paint_row_background, row_controls and footer_ui take the parts out of show; the nesting goes from 8 to 4 levels. controls::paint_grip paints the six-dot grip of the layer list and the stack rows; each caller keeps its own spacing and radius (findings A5, A18).
- **06:20** `949d05b` Clean code (app): split the script runner and parser into one function per kind (2 files)
  - Runner::begin_step routes to begin_action, begin_click, begin_drag, begin_scroll and begin_wait; key_events builds the events of a chord. target_or_retry replaces the resolve_or_retry closure and its three copies of the retry arm (and the 'let _ = e' binding). eval routes to eval_target, eval_golden and eval_pixel. parse_step uses parse_click, parse_drag, parse_key, parse_scroll and parse_caption;
- **06:12** `0a8d40c` Clean code (app): module doc lines for six panel test modules (6 files)
  - Finding A39.
- **06:12** `cf91158` Clean code (app): split Toolbar::ui into its groups (1 files)
  - left_group, tool_buttons, preview_res_menu, pin_button, right_group, build_controls, profile_menu and overflow_menu with one function per overflow item. The nesting goes from 12 levels to 4 (finding A11).
- **06:12** `436e472` Clean code (app): split dispatch by action group (2 files)
  - dispatch routes to file_action, edit_action, view_action, graph_action and window_action. spawn_new_window, recover_from and set_preview_res are named helpers. gesture_tx and edit_selected_nodes replace two duplicated blocks each. PREVIEW_RES_RANGE names the 256..8192 range in dispatch and prefs (findings A2, A13, A15).
- **06:12** `3bcdb2e` Clean code (app): split the inspector single_ui into its sections (1 files)
  - header_ui, resolution_ui, banner_ui, mask_inputs_ui (with paint_mask_button and mask_strength_row) and actions_ui replace the '// ----' sections. banner_ui reuses label_of_node instead of a copy (finding A8).
- **06:12** `73ec679` Clean code (app): split the inspector widget_ui into one function per parameter kind (1 files)
  - widget_ui is now a short dispatcher; Float, Int, Enum, Seed, Angle, Curve1D, FilePath, Region, Paint, PaletteRef and Table each get a function. The Transform2D and Transform3D arms share transform_rows. The magic numbers 1e15, 72, 104 and 80 become named constants with a reason. buffered_text says how it differs from the ui-kit one. Same widgets, labels and order (findings A1, A12, A16, A34).
- **06:10** `a720522` Clean code (core): one panic_message and guarded_result helper (5 files)
  - Four copies of the panic payload text helper become one in error.rs, and the catch_unwind-to-NodeError::Panic pattern becomes guarded_result.
- **05:56** `1674db5` M2.5 report: class colours fix and Topographic display mode; devlog (3 files)
- **05:55** `bddd828` M2.5 final: M2.5 report (45 files)
  - Final check of M2.5: cargo xtask ci --all (2546 passed after one rerun of a load-dependent cancel test, 0 failed, 30 ignored), full-tier conformance of basic, datamaps, erosion, water, path, landform (30 of 30), rule 12 of the noise kernel (3 of 3). Report in Markdown and self-contained HTML, five app screenshots and a gallery of 38 images of the new nodes, kinds and options.
- **03:23** `feee610` M2.5 gaps: handoff note of gap fixer round 2 batch 2 (1 files)
- **03:21** `020f661` M2.5 gaps: Water Bodies golden hillshades and goldens of From point, Below level, Smooth over mask (12 files)
  - Hillshade of the default golden's water surface; water_surface and water_depth goldens with hillshades for the three new flood options.
- **03:20** `b5e6f1c` M2.5 gaps: handoff note of gap fixer round 2 batch 1 (1 files)
- **03:18** `1cf0fe5` M2.5 gaps: draft M2.5 report closes the M2 known issues fixed by HA1 and HA2 (3 files)
  - docs/dev/m25-report.md is a draft (the lead completes it at the merge) with the section that closes the two M2 known issues; HA1 and HA2 handoffs point to it; HA2 deviation (notice not in the status bar) marked closed.
- **03:16** `edb5b20` M2.5 gaps: goldens of Coastal Fetch (17 files)
  - far_field.rs coastal_fetch_goldens: 256 px goldens (tgf, hillshade, false colour) of the HR5 archipelago and of fetch and exposure without wind and with a west wind.
- **03:15** `cf4b3e5` M2.5 gaps: the status bar shows the graph's 'larger than the view' notice (5 files)
  - New StatusNotices in terrane-app-core (panel messages for the status bar, live one pass after posting). The graph panel posts LARGER_NOTICE there instead of drawing it in the canvas; the status bar shows live notices in the warning colour, registers them as labels and in the statusbar probe. Tests: app-core unit test, graph_panel, sidebar_ui the_status_bar_says_when_the_graph_is_larger_than_the_vi
- **03:14** `6214308` M2.5 gaps: goldens of the new Noise kinds, Exact edge and Octave Fade (17 files)
  - tests/noise_goldens.rs: Damped ridged, Damped turbulence, Exponential, Exact edge (HR12) and the fade on fBm/Ridged at 256 px and fBm at 64 px (HR7), each with a hillshade.
- **03:13** `c7a8557` M2.5 gaps: rule 4 of Mask Morphology runs through check_pack (5 % RMS bound) (3 files)
  - Thresholded edges move by half a pixel between resolutions; measured 3.7 % on the harness pattern. New test rule_4_runs_through_check_pack; the structural test stays.
- **02:25** `ca96229` M2.5 gaps: handoff note of gap fixer round 1 batch 1 (1 files)
  - What was fixed (names test for approved M2.5 options, HR8 CPU/GPU stream mask test, Move tool for the flood point) and what needs the user or the lead (approvals, golden reviews, M2.5 report text for HA1/HA2).
- **02:24** `d2578ce` M2.5 gaps: the Move tool moves the flood point of Water Bodies (5 files)
  - HR10 scope: the flood point is a Vec2 in world metres moved with the Move tool. The viewport lists world-point Vec2 parameters (WORLD_POINTS: water.water_bodies flood_point); find_target offers one while it is shown (Flood = From point), Xf::Point moves it (no turn or scale). Tests: kittest drag of the X axis and the centre, one undo step each; unit tests of Xf::Point and of the list. Dev-dependen
- **02:22** `2b8f42f` M2.5 gaps: water_view UI script asserts golden screenshots; gap handoff r1-b2 (6 files)
  - Goldens for Water off/on in tiers A and B, looked at; both tiers pass without bless.
- **02:21** `03eb896` M2.5 gaps: test that the erosion stream mask is bit-equal for CPU and forced GPU (1 files)
  - HR8 DoD: the noise -> Hydraulic Erosion graph of tests/fixtures/m25/HR8.terrane is evaluated with --compute cpu and --compute gpu --gpu-allow-software (lavapipe); the erosion flow output (f32 EXR, 256 px) must match bit for bit and the noise must have run on the GPU. Skips only with TERRANE_GPU_TESTS=skip.
- **02:15** `2c472f5` M2.5 gaps: names test checks approved M2.5 option rows against the nodes (1 files)
  - HR14/HG2: once an M2.5 option row of the proposed table is approved in place, every name must be an option, output, action or class label of its node(s). The test also runs on a copy with all M2.5 rows approved (all names are used today) and reports a planted misspelt name.
- **02:14** `79ac24e` M2.5 gaps: Curvature impl_version 2 is tested, HR13 handoff no longer says it stays 1 (2 files)
  - b65b2c0 changed results for sigma above 16 px; the new test shows the node output differs from the one-pixel stencil there and is bit-identical below.
- **02:14** `f5aa899` M2.5 gaps: strict names check sees Landform Classes classes and bracketed option names (1 files)
  - The proposed-option parser cut every cell at the first ' (' so Top-hat (bright)/(dark) were never checked; names are now split outside brackets and only remark brackets are dropped. used_labels also collects the class labels of datamaps.landform_classes (CLASSES). Strict run now lists 64 names (was 52).
- **01:22** `d5cb506` M2.5 verify crosspack: CI test steps run with --no-fail-fast (1 files)
  - The quick tier over all crates stopped at the first failing test binary: a load-dependent rule-11 speed failure in terrane-pack-basic left the tests of the 30 headless crates after it (landform, path, water, weather, panels, ...) unrun. The test steps now pass --no-fail-fast; test test_steps_run_every_crate_after_a_failure.
- **00:49** `fc57f5a` Viewport: Topographic mode review fixes (19 files)
  - - Map lines and tints follow a height blended between two page levels (fractional pixel level through height_lod), so contours no longer break or jump at level seams in perspective. - Line widths and crowd thresholds in screen pixels (the uniform carries the render scale), lines drawn by pixel coverage: in software mode the plain contours show as thin lines at the whole-terrain framing instead of 
- **00:17** `a19dbd0` Viewport: Topographic display mode (24 files)
  - A new display mode after Height ramp: soft hypsometric tints (the Map Sheet's topographic colours, now shared in terrane_color::topographic), brown contours with darker major lines, a soft hillshade and the sea below the world sea level in pale blue. Flat 2D gets a Map look option with the same shading. Renderer and UI goldens for the new look; existing goldens unchanged.
- **00:00** `6efb782` M2.5 verify crosspack: Water Bodies docs, Flow spread also changes the flow mask (1 files)
  - Compared every output of the M2 fixtures (tests/fixtures/m2/N*.terrane, 128 px) between the M2 merge build and HEAD: only Water Bodies flow and its mask set (key flow) differ, as HR8 intends. The page said Flow spread changes only the flow output.

### 2026-12-20

- **23:30** `ed39429` M2.5 verify contract: rule 12 of the noise kernel over the ported kinds (1 files)
  - With the HR12 kinds in the option list, random parameter sets 1 and 3 drew Exponential, which the kernel declines, so rule 12 checked only sets 0 and 2. New test rule_12_with_the_ported_kinds_runs_every_set_on_the_gpu runs rule 12 on the node with the CPU-only kind and cell value options removed (same type id and version), asserts no set is declined for its kind, and that set 1 now runs on the GPU
- **23:27** `d60f61b` Class maps show one fixed colour per class; inspector thumbnails use the default display (5 files)
  - Landform Classes and Map Clusters (output "class") were drawn as grey values in the viewport and the inspector. The datamaps display now has a categorical mode: class id n takes colour n of CLASS_COLORS (crests warm, valleys cool), id 0 and non-finite values a dark no-class grey. The inspector thumbnails now use the same default display as the viewport (the app passes display_rgba), so the data ma
- **23:25** `66aece6` M2.5 verify contract: the no-f64 noise source check covers damped.rs and exponential.rs (1 files)
  - The HR12 noise files were not in noise::value::tests::no_f64_in_noise_sources (the plan's no-f64 rule for noise/). They pass; the list now includes them so a later f64 is caught.
- **23:21** `524781e` M2.5 verify contract: Noise test wrappers declare the documented cost of the slow kinds (1 files)
  - new_kinds_pass_conformance failed rule 11 (101-102 ns per pixel against the 100 ns guideline) for Cellular Exact edge (94 ns on a quiet machine) and Damped turbulence (82-98 ns) whenever anything else ran. The wrappers of those two settings now set max_ns_per_px to 2x the guideline, as plan 2.3 rule 11 asks for documented slower settings; test slow_kinds_declare_their_documented_cost.
- **22:32** `a1a5a47` M2.5 verify app: handoff note (1 files)
  - What the app verifier checked, the six fixes with their tests, and what is reported as not fixed.
- **22:26** `15fd33c` M2.5 verify app: Creep slider shows and reaches the useful values (2 files)
  - Hydraulic Erosion's Creep slider ran 0 to 1 with two decimals, so the HR4 fixture's 0.003 showed as 0.00 and the slider could not set the useful 0.002-0.01 band. Soft range is now 0 to 0.05 in 0.0005 steps; hard range and default unchanged, typed values up to 100 still work. Test: creep_slider_covers_the_useful_values.
- **22:26** `3f7e2ef` M2.5 verify terrain: fixtures and handoff (7 files)
  - Realistic M2.5 chains used to verify the terrain lens, and the handoff note with the findings.
- **22:16** `b65b2c0` M2.5 verify terrain: curvature samples wide-smoothed ground sigma/8 apart (3 files)
  - At fine pixels (3.5 m) with 150 m smoothing, the f32 rounding of the blur dominated 1-px second differences, so Feature Select Valley/Soil and rock and multi-scale Curvature masks were salt-and-pepper noise. The stencil is now sigma/8 above 16 px of sigma (bowl error 33% -> 1.3%). It is bit-identical below that. impl_version 2, and the halo grows by the stencil.
- **22:14** `9538761` M2.5 verify app: HR4, HR8 and HR9 fixture cards no longer overlap (4 files)
  - Hydraulic Erosion cards (about 210 px tall) were 160 px apart in HR4 and HR9, and the Water Bodies cards of HR8 150 px apart, so the fixtures opened in the app with cards on top of each other. Positions only; the HR4 and HR9 builders in the erosion tests carry the same positions (creep_fixture_and_golden and bedrock_fixture_and_goldens pass: the files equal the built graphs, goldens unchanged).
- **22:04** `5fe1d8d` M2.5 verify app: HR10 fixture cards no longer overlap (1 files)
  - The five Water Bodies cards (about 300 px tall) were 200 px apart and Smooth Area / Smooth Area Mask 150 px apart, so opening tests/fixtures/m25/HR10.terrane in the app showed cards on top of each other. Only node positions change (a column 330 px apart); evaluation and goldens are untouched.
- **21:57** `7a2de0c` M2.5 verify app: Feature Select Seam without Height B says why (2 files)
  - Switching Feature Select to Seam with only Height wired gave a black mask and no word in the app (Issues 0). The node now warns 'Seam compares Height with Height B: connect Height B, or the mask stays empty.' Results are unchanged. Test feature_select::tests::seam_without_b_gives_a_notice; pack conformance passes.
- **21:42** `f0a94e4` M2.5 verify terrain: Path Roughen meander checks cancel after every bend (1 files)
  - With an amplitude far above the wavelength (amplitude 1000 m, wavelength 10 m, both inside the hard ranges) one bend takes up to tens of ms and the old check every 256 bends gave about 1.5 s cancel latency on a 14 km line (rule 5: 100 ms). Test meander_with_tiny_bends_cancels_quickly.
- **21:36** `2c7cae3` M2.5 verify app: two-line output captions are not covered (1 files)
  - Thumbnail captions wrap at the 56 px image width (Drainage Metrics 'Wetness index' and 'Valley width', Water Bodies 'Water surface'), but the widget reserved one 16 px line, so the eye button below covered the second line. The widget now reserves the caption's whole height. Test thumbnail::tests::a_two_line_caption_gets_its_whole_height.
- **21:21** `6e9beca` M2.5 verify app: parameter dropdowns open on click (2 files)
  - Every Enum parameter in the inspector (Mask Morphology Operation, Mask Regions and Feature Select Mode, Landform Kind, Noise Kind, ...) is a PopupMenu with the row's context menu on the same response. egui's Popup::context_menu uses the same default popup id and closes it on every primary click, so the list never opened. The pointer context menu now has its own id. Test widgets::dropdown_with_a_co
- **20:53** `ce61a8e` README: M2.5 status and what M2.5 adds (1 files)
- **20:53** `b7b8cbd` README: M2.5 status and what M2.5 adds (1 files)
- **20:12** `a085fc1` M2.5 HR8: handoff note (1 files)
  - Handoff note of HR8: API, verification, bench, deviations.
- **19:42** `1d9f800` M2.5 HR8: Adaptive MFD exponent in ops::flow (12 files)
  - ops::flow::routing gets MfdExponent (Fixed, Adaptive after Qin et al. 2007) and mfd_with; mfd keeps its bits. Water Bodies, Pigment Transport and Drainage Metrics get the parameter Flow spread (Adaptive default, Fixed = old result) and impl_version 2. Drainage Metrics wetness goldens re-blessed (Fixed was checked bit-equal against the old goldens first). Bench row mfd_adaptive_accumulate; fixture 
- **18:21** `4dbcdf8` M2.5 HA2: Graph frame all keeps node titles readable (6 files)
  - Frame all never zooms below the title zoom (50 %). A larger graph is shown around the viewed node with a notice; Ctrl +/-/0 over the graph zoom the canvas. Card titles are registered in the HitRegistry. Tests for 5/20/60-node graphs, UI script steps on N12 and chain-alpine (tiers A and B).
- **18:10** `dc1c41c` M2.5 HR14: New Landform kinds (17 files)
  - Cirque (Evans and Cox 1974 proportions), Valley Head, Badlands, Plate Field and Basalt Columns as additive Landform kinds; seam-free cell lattices (jittered plates, hex columns), goldens for the new kinds (old goldens unchanged), Cirque slope and column count tests, contact sheet of all 18 kinds, fixture project and docs.
- **17:58** `45ffd5c` M2.5 HR9: Bedrock floor and painted outlet mask in Hydraulic Erosion (11 files)
  - Hydraulic Erosion gets bedrock_mode (None, Input, From elevation and slope), the optional inputs bedrock and outlets, and the soil parameters of the automatic bedrock. No step cuts below min(bedrock, input); painted outlets join the priority-flood outlets. Defaults keep the old bits (impl_version 2, old goldens unchanged). Tests, fixture tests/fixtures/m25/HR9.terrane, goldens hydraulic_bedrock an
- **17:38** `7a26876` M2.5 HR11: Path Roughen node (fractal and meander) (14 files)
  - New Vector node path.path_roughen: Fractal (midpoint displacement, Fournier, Fussell and Carpenter 1982) and Meander (hashed half-sine bends). Hash keyed on arc length, ends fixed, knot values interpolated, self-crossing pieces halved up to 4 times. Fixture tests/fixtures/m25/HR11.terrane with goldens, docs/nodes/path.md, handoff.
- **17:17** `4a753f5` M2.5 HR10: Flood tools in Water Bodies (8 files)
  - Water Bodies gets the flood parameter: Fill basins (default, same bits), From point (the priority-flood lake under a world point), Below level (pointwise, or joined to the edge as a fine-flooded body) and Smooth over mask (Laplace surface over a new optional flood_mask input). New terrane_core::ops::laplace: multigrid Laplace solve with fixed cells, thread-count invariant. Tests, per-option confor
- **16:07** `59d1b07` M2.5 HR10: Water Bodies goldens before the flood options (7 files)
  - Bit-exact goldens of the default Water Bodies outputs (two basins, sea, a lake shape), blessed with the code before the flood parameter.
- **16:04** `d146027` M2.5 HR13: Feature Select node and multi-scale curvature (24 files)
  - New datamaps.feature_select (Valley, Blob, Facing slope, Seam, Soil and rock; Lindeberg 1998, Koenderink and van Doorn 1992) and a scales parameter for Curvature (default 1 keeps the old bits, checked against the earlier goldens). Tests, goldens, HR13 fixture, docs and handoff note.
- **15:56** `412adf9` M2.5 HR7: Noise octave fade by pixel size (opt-in) (8 files)
  - New Noise parameter octave_fade (default off, old results bit-equal, impl_version stays 1): octaves below 2 pixels of the request fade out (smoothstep(1, 2, period in px)), those of 1 pixel or less are skipped, and the faded part of ridged and billow terms is replaced by the term's mean (clamping, Norton, Rockwood and Skolmoski 1982). FbmPlan gains bias, with_octave_weights and faded. The GPU nois
- **15:45** `be316d4` M2.5 HR13: Curvature goldens before the scales parameter (5 files)
  - Bit-exact goldens of Curvature (default, plan/convex) on the testkit Ridges terrain, blessed with the unchanged HR6 code, so the one-scale result can be checked after HR13.
- **15:41** `00a49c2` M2.5 HR6: Landform classes and terrain metrics (30 files)
  - Four datamaps nodes: Landform Classes (geomorphons, Jasiewicz and Stepinski 2013, with pre-smoothing), Terrain Metrics (position index, ruggedness index, rugosity at an exact radius), Drainage Metrics (Global: wetness index from MFD accumulation at S, valley width) and Map Clusters (Global: k-means++ with hashed seeds at S, nearest centre per pixel). Analytic tests, class agreement test for rule 4
- **15:19** `44abe6f` M2.5 HR12: More noise kinds, first set (9 files)
  - Noise kinds Damped ridged, Damped turbulence (derivative damping, de Carpentier and Bidarra 2009), Exponential (exponential gradient sizes, Parberry 2015) and the cellular value Exact edge (exact Voronoi edge distance). CPU only: the GPU kernel declines them. Old kinds keep their bits; conformance rules 1-11 pass in both tiers; docs, fixture project and handoff note.
- **14:59** `3f2fbaf` M2.5 HR5: Coastal Fetch data map (7 files)
  - New node datamaps.coastal_fetch: effective fetch (Shore Protection Manual 1984) from rays walked over a world-aligned land pyramid, interleaved 4x4 ray rotation with a masked 5x5 average, shore band from the nearest water cell, far field through the coarse context field as in Occlusion. Outputs fetch (m) and exposure. Analytic tests, far-field tile test, fixture project tests/fixtures/m25/HR5.terr
- **14:16** `065a5ad` M2.5 HR4: handoff note, full-tier results (1 files)
- **14:02** `ce9865b` M2.5 HR3: Mask Morphology and Mask Regions nodes (19 files)
  - Mask Morphology (Halo): grow, shrink, open, close and both top-hats by a disc (Serra 1982) on the exact EDT of ops::distance, with a feather. Mask Regions (Global): remove small areas, keep largest areas, Zhang-Suen 1984 skeleton with staircase removal and side-branch pruning, centre distance; decided at S, edges from the full-resolution mask. Goldens, CLI fixture tests/fixtures/m25/HR3.terrane, d
- **13:46** `53622b0` M2.5 HR4: Nonlinear hillslope creep in Hydraulic Erosion (10 files)
  - New creep kernel (Roering, Kirchner and Dietrich 1999; Roering et al. 2001): explicit flux-form steps of q = K S / (1 - (S/Sc)^2) between the channels in every solve iteration, outlets take the export. Hydraulic Erosion gains creep (m^2/yr, default 0 = off, bit-equal to before) and critical_slope (35 deg). Analytic, volume, thread and rule 3b tests; fixture tests/fixtures/m25/HR4.terrane and golde
- **13:21** `d43fac9` M2.5 HR2: Frequency Bands node (band equalizer) (16 files)
  - New node basic.frequency_bands (Pull): an undecimated, world-anchored Laplacian pyramid (Burt and Adelson 1983) with up to 8 weighted bands, optional mask, outputs height and removed. Exact Gaussians up to 48 px, coarse LOD levels above. Goldens of three presets, spectral test, 4096 px whole vs 2048 px tiles, conformance quick and full, CLI fixture tests/fixtures/m25/HR2.terrane, docs page section
- **12:57** `ee28c95` M2.5 HA1: Water shows with the height view (View > Water) (10 files)
  - With View > Water on, viewing the height of a node that has a water_depth output (or a mask set) asks for it in the same preview request; the engine runs the node once per rung and returns both outputs, the render bridge draws the water on the height. View tab names the source; probe backend/water_nodes. Tests: core preview, engine bridge, render bridge GPU, view tab, UI script water_view (tiers A
- **12:36** `107c0a7` Agents: clean, readable code rules (user request) (1 files)
- **12:32** `92e1f4d` M2.5 HG2: Names for the new nodes (name gate) (4 files)
  - Names test accepts proposed rows; strict check TERRANE_NAMES_STRICT=1 fails while a used node or option is only proposed (planted-row test). Approval table docs/dev/m25/names-for-approval.md. No name marked approved.
- **12:26** `47934e2` Research: approval checklist of the Hesiod ideas (all approved 2026-12-20); devlog (2 files)
- **12:26** `81b7d59` Plan check: coverage rows, M2.5 and M3 crate order, HL6 option names (4 files)
  - - plan.html: add the 7 'Added by the user' coverage rows that the page never showed, with a filter button; counts now equal plan.json (112 features: 66 from the list and 46 approved ideas; 66 in v1, 36 reduced, 10 later). - HR8 now depends on HR13 too: both work in the datamaps crate, and HR8 re-blesses the datamaps goldens. - M3: HL10 after HL1 (both change the Output node), HL20 after HL9 and HL
- **12:22** `7ea9a2b` Plan page: build progress, milestone M2.5 and later ideas (1 files)
  - Hero: the build phase runs; M0, M1 and M2 are built and merged, M2.5 is in progress, M3 to M5 are planned. New Build progress strip with one card per milestone (status chip, merged PR, report link). Status table: In progress chip for M2.5 and links to the HTML reports. New panel 'Ideas from the Hesiod review' (approved 2026-12-20, ID mapping, clean-room rule, link to research/hesiod-review.html). 
- **12:16** `9402293` Plan: M0-M2 built, new milestone M2.5 and later ideas from the Hesiod review (5 files)
  - Status of every work package (done with PR and merge, standing, planned) and a milestones list in plan.json; status block, Status column and a change-log section in PLAN.md; status section and package states in plan.html. New milestone M2.5 (HG2, HR2-HR14, HA1, HA2) and HL1-HL31 in M3-M5 from the approved ideas of 2026-12-20, with the review-to-package ID mapping, the clean-room rule and the L6/L7
- **05:28** `47b611b` Merge pull request #4: M2 node packs (0 files)
  - M2: node packs (74 nodes in 19 packs), viewport V2/A8, colour library, first GPU kernels
- **04:27** `e3e774b` Research: clean-room review of Hesiod (ideas only, no code or text taken) (2 files)
- **04:27** `3144204` River Channel: blend floodplain level and width over near axis segments (4 files)
  - The floodplain level, the valley-floor half-width and the distance came from the single nearest axis segment. On the inner side of a bend the nearest segment jumps, so the values jumped and left dark blocky marks along the floodplain edge. A soft minimum over every segment nearly as close as the nearest one makes them continuous. New helper SegmentGrid::within in ops::sdf. River Channel impl_versi
- **03:58** `fc371bc` M2 final: M2 report (26 files)
  - Report (md and self-contained html), final screenshots of the app under Xvfb, and a gallery of one image per pack from the CLI. CI quick tier 2272 passed after one test fix; full-tier conformance 19 of 19 packs; rule 12 full tier 3 of 3 kernels.
- **02:05** `8788327` M2 final: fix CLI nodes test count (trial nodes plus the real packs) (1 files)
  - The CLI registers the 19 real packs since N01; the test still expected only the 32 trial nodes.

### 2026-12-19

- **23:58** `e91656e` M2 gaps: handoff note round 2 batch 1 (erosion cancel latency) (1 files)
- **23:50** `7146143` M2 gaps: erosion cancel checks between the long steps (cut_deepen flaky rule 5) (6 files)
  - Cut Deepen's tile phase made four B-spline copies of the simulation state without a cancel check (about 15 ms on one loaded thread); Hydraulic Erosion's droplet detail ran a whole round (185 ms under load) without one. Under CPU load rule 5 (100 ms after the cancel) could fail. onto_smooth is now banded through ops::par with a cancel check per band (same bits), droplets check the request's flag pe
- **21:42** `54627aa` M2 gaps: handoff note of round 1, batch 2 (1 files)
- **21:42** `b8776b6` M2 gaps: install the measured cost model in the app and the CLI (8 files)
  - calibrate::install loads the stored calibration (measured model, strip rows, bench report) or keeps the static rule; ComputeHandles carries the cost model; WgpuExecutor reports bench_report. Tests on lavapipe (policy) and in the app (a stored calibration turns the Auto plan to the CPU).
- **21:42** `781ed90` M2 gaps: the viewport shows standard outputs with their default display (3 files)
  - datamaps display_rgba (gradient or direction hue), re-exported by terrane-nodes as data_display; the render bridge colours a flat output by its port's default display. Tests in the pack and the app (lavapipe image differs from grey).
- **21:34** `e8659e9` M2 gaps: Surface Style Expand replaces its node and rewires it (7 files)
  - Additive contract change (row 13): ActionCtx::target with node() and graph(), MemBackend::with_action_target. The app and the CLI give the action its node and graph; Expand returns expand_replacement then. Tests in core, the surface pack and app-core (real action through start, applied and undone).
- **21:30** `f6c9285` M2 gaps: handoff note of round 1, batch 1 (1 files)
  - V2 wiring, N07 rock presets in the Nodes tab, N01 keyboard_only script.
- **21:30** `c8ef91a` M2 gaps: V2 renderer features in the app (5 files)
  - The viewport can now use the V2 renderer: the Mask overlay, Contour overlay and Flat 2D modes are available (Flat 2D with a Tiling preview box and straight-down picking); View > Water, Grid and Reference overlay are enabled. The render bridge maps them onto terrane-view and draws viewed outputs on the height terrain on screen: points as discs (set_prepared_points), paths as draped lines and the gr
- **21:29** `bf04b8d` M2 gaps: rock presets in the Nodes tab (6 files)
  - The sidebar library gets node presets (NodePreset, NodePresets in the extensions, preset search, plan_preset: one undo step, chain placed right of the selection and wired from it). The Nodes tab lists them under Presets, finds them by search and inserts them with Enter or a double-click; a help card names the nodes a preset adds. terrane-app installs the three rock presets of N07 (Sandstone-like, 
- **21:29** `aa7dff1` M2 gaps: keyboard_only script searches the trial nodes by full name (1 files)
  - With pack basic registered, the sidebar search for 'blur' picks basic.blur first (and 'place' can pick other packs' nodes). The A6 script now types 'trial blur' and 'trial place', which name the trial nodes it builds the chain from. Tier A and tier B pass.
- **19:17** `29e4277` M2 verify contract: handoff note (1 files)
- **18:10** `21f88e6` M2 verify terrain: chain fixtures and the chain render harness (5 files)
  - Four realistic chains as fixture projects under tests/fixtures/m2/ (alpine range with erosion, river, water, snow and colour; dune field; canyon with rock layers, terraces and gullies; imported heightmap with erosion and water). crates/terrane-nodes/tests/m2_chains.rs loads, checks and evaluates every listed output at 64 px; an ignored test renders them (direct or forced tiled) for visual review.
- **17:57** `b40c1f2` M2 verify contract: the contract probe is an ignored (long) test (1 files)
- **17:57** `0615796` M2 verify contract: registry against the approved names, node docs, and a contract probe in another world (4 files)
  - tests/names.rs: every registered label and type id is a row of docs/names.md, every approved row of a registered pack is registered, the approved option names (Landform kinds, Surface Style styles, Thermal Erosion modes, Map Sheet styles, Palette Map mode, rock presets, node actions) are used, and every node, parameter and action has help text. tests/contract_probe.rs: every node, in a smaller wor
- **17:50** `5d475dd` M2 verify contract: Deposit Smooth bounds its working area (2 files)
  - At fine pixel sizes the pyramid margin grew as about seven radii in request pixels (4.3 GB working area for the default radius at the far corner of a 256K grid of a 5 km world; GBs per tile for a radius of kilometres at a 4K build). Levels::new now drops pyramid levels until the margin is at most MAX_MARGIN_PX (4096). Results below the bound are unchanged (goldens equal); impl_version 2 for Deposi
- **17:50** `d399c71` M2 verify contract: an input region beyond the memory budget fails its step instead of aborting (1 files)
  - A Pull node that reads a fixed distance in metres at a very fine pixel size (Variant's detail shift, Deposit Smooth's radius at a 256K grid) planned input regions of several GB; the allocation aborted the whole process. The planner now fails such a step with NodeError::OutOfBudget when the region's one-channel field alone exceeds the budget limit. Test: an_input_region_beyond_the_budget_fails_the_
- **17:23** `b82cc34` M2 verify terrain: Hydraulic Erosion flow mask keeps the streams above S (2 files)
  - The tile phase upsampled ln(area) with a cubic B-spline, which does not pass through the samples and flattened the one-pixel channel peaks: in the import chain at 4096 px (S = 2048) the 99th percentile of the flow mask fell from 1.0 to 0.41 and the mask covered 0.08 % of the world against 1.5 % at S. The flow mask now uses the linear upsampling. impl_version 2 for Hydraulic Erosion and Cut Deepen.
- **16:54** `c98925c` M2 verify terrain: droplet passes keep one band of contribution lists in memory (1 files)
  - The droplet passes of Hydraulic Erosion (tile phase above S), Debris Settle and Rill Lines held the contribution lists of every block of the region, and of both passes at once: about 0.8 KB per pixel. A 4096 px request with S = 2048 peaked above 6.7 GB and was killed by the OOM killer (2048 px with S = 1024: 3.45 GB). The passes now run band by band (4 block rows), in the same block order, so the 
- **16:10** `d7949b0` M2 verify terrain: Import Cut continues the image into the margin outside the world (3 files)
  - With Edge = Cut, an imported heightmap dropped to Low in the 5 % margin that Global nodes read around the world. Hydraulic Erosion then eroded that cliff into the terrain and lowered every world border by 300-450 m (chain-import fixture at 1024 px). Cut now reads the nearest world-border point outside the world; inside the world nothing changes. impl_version 2. Test: cut_image_continues_into_the_m
- **15:57** `d374f82` M2 verify app: handoff note (1 files)
  - Findings of the app verifier with the real packs: four fixes with tests, the rest reported.
- **15:53** `eb74bf0` M2 verify app: a cached result keeps its node's warnings (1 files)
  - Run-time warnings (ctx.warn) reached the Issues list and the inspector banner only from a node that ran: when the same result came from the cache, the warning was gone (an Output with nothing connected lost "Output writes Height but nothing is connected there." as soon as it was viewed again; also Import's "No file chosen" notice). The bridge now keeps each node's warnings with a signature of what
- **15:46** `f15aa3e` M2 verify gpu: app runs the kernel self-test (5 files)
  - The app never self-tested the GPU kernels, so every node stayed on the CPU (SelfTestPending) even with --gpu-allow-software. open_compute now loads the stored results and probes the missing kernels on a background thread terrane-gpu-selftest when the executor may be used. Test: Noise, Blur and Thermal Erosion pass on lavapipe and then plan on the GPU; a second start reuses the store.
- **15:44** `15d89e2` M2 verify app: a new table row starts from the column defaults (4 files)
  - Add row in a Table parameter filled the new row with the widget's zeros (or the column minimum): a new Habitat Layers species got best temperature 0 °C, range 0.1 °C and weight 0, so it never grew. New rows now take each column's declared default. Tests: model::tests::tables_map_to_cells_and_back, tests/real_packs.rs add_row_in_the_habitat_table_starts_from_the_column_defaults.
- **15:39** `85211fc` M2 verify app: inspector fits in the window with the real packs (5 files)
  - With the real packs the inspector ran past the window's right edge and its left part was cut off: (1) the outputs row did not wrap (egui's horizontal_wrapped does not wrap child verticals), so Layer Stack (9 outputs), Hydraulic Erosion, River Channel, Water Bodies, Plant Cover and Mask Split (19) pushed the content up to 900 px wide; the row now ends by hand when a cell does not fit. (2) Habitat L
- **15:33** `c64878a` M2 verify app: pack categories match without regard to case (2 files)
  - The weather pack's category is "Weather" (also "Compose", "Import"): the library listed Mineral Staining and Pigment Transport in a separate grey "Weather" group instead of "Wind and snow", and the graph cards had no category colour. The library's and the graph's category mapping now lower-case the string first. Tests in library::tests and model::tests.
- **15:17** `1bdfde3` M2 N14: Pack ice (15 files)
  - Ice Flow (shallow ice solver, n=3 with sliding, local time steps, crevasses), Ice Carve (epochs of flow and erosion; V valleys become U troughs), Pack Ice (hashed Voronoi floes, denser near the shore). Halfar test within 0.06 %, conformance, fixture, docs, benches.
- **14:22** `f3fa3a7` M2 A8: Viewport tools (13 files)
  - Move gizmo (Transform 2D/3D), Path tool with knot attributes and terrain snap, Paint tool with ray-cast strokes and stroke overlay, Region tool, reference overlay, Variations sheet. Each gesture is one undo step. Scripts spline_edit, paint_mask, transform_gizmo pass in tier A and B.
- **14:08** `a7d0176` M2 A10: Colour library panel (17 files)
  - Colors tab of the sidebar: search, tag chips, Palettes/Gradients/Swatches views over a virtualised grid of the 2,534 built-in and the user's palettes, Find Similar, hex-list copy and paste, palette context menu, drag to nodes and Palette/Gradient settings, Palette Editor and New from Image sheets, user palettes kept in the document (undo) and under XDG_DATA_HOME. UI script tests/ui/color_library.j
- **14:07** `d30437f` Viewport: show the terrain as a surface, without box side walls (39 files)
  - Skirts hide cracks between CDLOD nodes of different levels. On the outer edge of the terrain there is no neighbour, so the skirt now stays on the surface (on_terrain_edge in terrain.wgsl) and the terrain shows as a heightmap-shaped surface instead of a box with side walls. Interior skirts are unchanged, so no cracks appear. The viewport goldens of terrane-view (v1, v2) and terrane-app (22 camera g
- **13:44** `63bfa67` M2 N19: Pack carto (15 files)
  - Map Sheet (carto.map_sheet) with five styles, multi-direction hillshade, tile-safe raster contours, labels on index contours from the context field, water and sea, grid, scale bar, north arrow; Export SVG action (marching squares, stitched, simplified). Fixture tests/fixtures/m2/N19.terrane, docs/nodes/carto.md, handoff note.
- **13:40** `9ada978` M2 N18: Pack weather (14 files)
  - Pigment Transport (exact colour-mass routing with MFD, lake spreading, joint bilateral upsampling) and Mineral Staining (Lagrangian streak lines, presets, salt rings and crust in closed basins). Conformance, node tests, fixture, speed test, benches, docs and handoff.
- **13:21** `4f467d2` M2 N15: Pack life (1 files)
  - Handoff: full conformance run passes.
- **12:52** `4099349` M2 N15: Pack life (4 files)
  - Conformance fixes: primary pairs for the plant nodes, Plant Cover density coherence test, cancel checks in Mask Split.
- **12:12** `0aa5102` M2 N10: Pack form3d (16 files)
  - Volume Displace (2.7D mesh displacement along smoothed normals by 3D noise or a triplanar pattern, max-z rasterisation, overhang mask), Pattern (8 tileable material patterns, exact repeat), Sphere Noise (equirectangular planet map, seamless wrap), Variant (warped layout, reseeded detail; Pull). Conformance quick and full tier, engine tests, fixture tests/fixtures/m2/N10.terrane, bench, docs/nodes/
- **11:56** `d6c208e` M2 N15: Pack life (15 files)
  - Fragment Scatter, Rock Scatter, Plant Cover, Habitat Layers, Mask Collector, Mask Split; tile-independent points and stamps, docs, fixture, tests.
- **11:38** `488c983` M2 N13: Pack aeolian (15 files)
  - Wind Sand (Werner slab model on a wind-aligned grid, exact sand volume, tile-phase avalanche and ripples) and Snow Cover (altitude/slope/concavity deposit, run-out, layered relaxation, degree-day melt with aspect, volume-preserving softness). Conformance, node tests, fixture, docs and handoff.
- **11:07** `bfe32e8` M2 N04: Pack route (12 files)
  - Route Grade (route.route_grade): road profile solve (Whittaker smoother + grade limiter, pins), cut and fill with banks and ditch, surface/shoulder/cut/fill masks, solved route_out; action Assist route (A* on 16 neighbours, simplified knots). Docs, bench, fixture tests/fixtures/m2/N04.terrane, handoff.
- **10:59** `19348e7` M2 N07: Pack rock (22 files)
  - Rock Masses (faceted convex bodies on a jittered grid, anchors from a declared coarse region, smooth-max join) and Gully Carve (noise stretched along the low-passed gradient, two angle samples, ops::volume with mask); three rock presets for Rock Layers / Rock Joints by type id; docs, conformance, volume, tile-split, coherence, preset, golden and fixture tests; bench; fixture tests/fixtures/m2/N07.
- **10:37** `249d250` M2 N09: Pack import (19 files)
  - Import node (import.import): image branch (PNG, TIFF, EXR, JPEG, WebP, SVG raster, r16/r32) with channel, levels, fit, transform, edge, filter and an interval-safe deband for 8-bit files; mesh branch (OBJ, glTF/GLB, STL) with up axis, 3D transform and top/bottom/thickness max-z rasterisation; action Make paths from SVG. Conformance with real PNG, WebP, SVG and OBJ files in both tiers, DoD tests, f
- **10:24** `9f6e8de` M2 GP4b: GPU kernel thermal tile phase (13 files)
  - Thermal Erosion tile phase on the GPU (two-layer integer Jacobi in WGSL, exact mass, all modes and masks, batches with checkpoints); rule 12 passes on lavapipe in both tiers. Additive node contract row 12 (SimState::field, EvalCtx::global_field). Fixes: unbounded weathering in the erosion CPU kernel (Thermal Erosion and Talus Apron impl_version 2), rule 12 and the GP2 self-test for Global kernels 
- **10:10** `680d7d2` M2 N05: Pack paint (43 files)
  - Paint Mask (tag paint-mask, feather, invert, action Flatten strokes as a ResourceEdit) and Sketch Height (Raise/Ridge/Carve/Flatten strokes on an optional height, Smooth/Sharp/Round profiles, naturalize ridged fBm) on the core stroke model. Conformance with empty and painted layers, cache invalidation by stroke revision, goldens per stroke op, flatten exact at the bake resolution, fixture project 
- **09:46** `497d69a` M2 N08: Pack compose (15 files)
  - Layer Stack (8 blend modes, per-layer transform, z, edge, masks, coverage_0..7), Placement (any field, Transform2D, z scale/offset, edge modes, filters) and Detail Transfer (twice high-passed modulated detail, volume kept in Add mode). Shared xform module declares exact source regions; tests run the harness on 45-degree placements and turned layer stacks; fixture project tests/fixtures/m2/N08.terr
- **09:46** `65406f1` M2 GP4a: GPU kernel blur (4 files)
  - Separable Gaussian in WGSL with the gauss_taps table and the CPU's summation order, two passes, edge clamp. Rule 12 passes on lavapipe (bit-equal to the CPU), E2 impulse test on the GPU path, 4096 tiled noise+blur GPU vs CPU written to tile stores.
- **09:40** `e48be7e` M2 GP3: GPU kernel noise (5 files)
  - WGSL port of basic.noise (value, gradient, simplex; fBm, ridged, billow; cellular F1/F2/edge; warp) on E3's fixed-point steps in u32 words, attached via terrane_gpu_kernels::attach. Rule 12 passes on lavapipe in both tiers at GpuTol::SMOOTH; far corner, GPU tiles vs whole, 4096 in 2048 tiles and stale-kernel tests. lib.rs attach_runs test updated for a non-stub kernel.
- **09:27** `25a60ae` M2 N12: Pack water (14 files)
  - River Channel (Howard-Knutson meander migration with soft belt and neck cutoffs, valley-axis floodplain levels, halo 0) and Water Bodies (priority-flood lake table, sea, dam overflow, streams, lake shapes, constrained local flood in the tile phase). Docs, handoff, fixture project, DoD tests.
- **09:17** `8a78f06` M2 N06: Pack surface (31 files)
  - Rock Layers, Rock Joints, Fine Detail, Deposit Smooth, Step Terraces and Surface Style (six styles, Expand action), all on ops::volume with their own mask input. Volume, conservation, Expand-equality, coherence tests; six goldens; fixture project N06.terrane; docs and handoff.
- **08:17** `44bf475` M2 N17: Pack color (19 files)
  - Palette Map (1024-entry Oklab LUT within 1/1024 of Gradient::sample, auto range from ctx.coarse, Natural mode, Make palette), Lookup Map, Color Layers (16 layers, 10 blend modes), Photo Gradient (k-means++/quantiles, Make palette, Make lookup), Water Tint (Beer-Lambert presets, turbidity, shore band). Conformance quick and full tier pass; fixture tests/fixtures/m2/N17.terrane; docs/nodes/color.md.
- **08:08** `4d79382` M2 N16: Pack datamaps (21 files)
  - Slope, Curvature, Occlusion, Sun Shadow (Use viewport sun), Sun Exposure, Soil Cover, Direction Hue and default display gradients. Far-field nodes use a halo plus the coarse context; additive ctx cancel_handle (contract row 11). Fixture, far-field accuracy test, speed table, docs.
- **07:40** `c026f7f` M2 N11: Pack erosion (20 files)
  - Six erosion nodes (Hydraulic Erosion, Thermal Erosion, Talus Apron, Debris Settle, Cut Deepen, Rill Lines) with stream power and deposition on hierarchical routing, the two-layer integer thermal kernel, guided incision and batched two-pass droplets; conformance per node, volume, mass, thread and stream-overlap tests, the 16x golden, benches, docs page and fixture project.
- **07:33** `d2ec627` M2 N03: pack path (34 files)
  - Path, Path Resample, Path Offset, Region Mask, Distance Field, Profile Sweep, Contour Surface (Laplace by cascadic multigrid in prepare, curves re-imposed per tile) and Flatten Area. Fixture project tests/fixtures/m2/N03.terrane with goldens, bench, docs page docs/nodes/path.md, handoff note.
- **06:52** `21a0b2b` M2 V2: Viewport renderer features (34 files)
  - Water pass (second CDLOD pass, Beer-Lambert, Fresnel, ripples), point discs with stable rank-prefix decimation and the 2M/200k limits, mask and contour overlays, display modes incl. LOD wireframe and Flat 2D with tiling preview, gizmo lines, mesh proxy, draped reference image. 19 lavapipe goldens; handoff docs/dev/handoff/V2.md.
- **06:29** `ec077a7` M2 N02: pack landform (41 files)
  - Landform (13 kinds, footprints, profiles, warp/twist/asymmetry, blend modes, conform low-pass on a declared LOD region) and Plane. Conformance per kind and on the conform path, goldens and hillshades per kind, bench, docs page with measured ns per pixel, fixture project tests/fixtures/m2/N02.terrane.
- **06:14** `6dc145b` M2 N01: pack basic (42 files)
  - Noise (fBm, ridged, billow, cellular, warp on the E3 kernels), Constant, Field Math, Mask Blend, Remap, Clamp, Invert, Band Select, Convert (tag convert), Blur (ops::blur Gaussian), Output (tag output, ExportSettings round trip). check_pack passes in the quick and full tiers; goldens and the fixture project tests/fixtures/m2/N01.terrane; docs/nodes/basic.md; CLI test registry_and_features updated 
- **05:46** `bbaf592` M2 GP2: GPU self-test, calibration and measured cost model (8 files)
  - Self-test of every attached kernel on the device against the CPU node (256 px probe), stored per adapter, driver and kernel version under XDG_CACHE_HOME/terrane/gpu; background run; calibration (rates, fixed cost, ns/px, strip height); MeasuredCost behind CostModel. Tested on lavapipe; no speed measurement.
- **06:30** `6d5d571` Merge pull request #3: M1 app shell (0 files)
  - M1: app shell (UI kit, panels, viewport, light kernels, GPU robustness)
- **05:26** `025141e` M1 final: M1 report (6 files)
  - docs/dev/m1-report.md and m1-report.html (self-contained, architecture SVG, package table, test numbers, screenshots in docs/dev/m1/). CI --all quick tier: 1465 passed, 0 failed, 0 ignored, 806 s; UI scripts 28/28 (tiers A and B); terrane-app with trial-nodes 54/54.
- **06:24** `e4dd54b` Merge pull request #2: Close M0 (0 files)
  - Close M0: ThreadSanitizer, faster noise, parallel resampling, CLI mask sets
- **05:20** `c06f750` M1 final: fix the node library list shrinking every frame (2 files)
  - The list left room for the help card measured from the side panel's min_rect, which fills the panel's height, so the list lost a few points per frame until it showed about one row. Measured from the cursor now. Test the_library_list_keeps_its_height_over_many_frames (24 rows before and after 300 frames; was 24 then 2). A6 file, small edit.
- **04:57** `f14e400` M1 gaps: handoff note round 2 batch 1 (1 files)
- **04:56** `e4d4e7b` M1 gaps: UI harness gives every script run its own XDG folders (fresh prefs) (2 files)
  - run.sh exported one XDG_CONFIG_HOME for all scripts and tiers, so coach_marks_done, favourites and recents leaked from one run into the next. Each run now gets OUT/<script>/<tier>/xdg-*. --self-test runs the new fresh_prefs.jsonl twice per tier and checks that the prefs stay in the run's own folder.
- **04:46** `c7d2277` M1 gaps: preview generations keep growing across preview sessions (viewport edit during an 8K fill) (1 files)
  - A new resolution cap starts a new PreviewSession whose generations count from 1 again; the viewport compares (generation, res) and took the edit's rungs as older than the 8K fill it cancelled, so it stayed busy. EngineBridge now offsets each session's generations so the ones it hands out only grow. Test: engine_bridge::tests::generations_keep_growing_across_sessions.
- **04:45** `f9fdae0` M1 gaps: appearance prefs (theme, UI scale, Reduce motion, Increase contrast) apply at start-up (4 files)
  - The core copies prefs.ui into the theme from the first frame on; --theme/--ui-scale go into the run's prefs so the keys step from what is shown.
- **04:26** `95ae229` M1 gaps: handoff note round 1 batch 1 (1 files)
- **04:25** `86ac515` M1 gaps: UI scripts compare the viewport with goldens (camera presets, free angle, both projections) (53 files)
  - A2's script language gets a golden condition ({"assert": {"golden": "x.png", "pane": "viewport"}}, also usable in wait until): the frame or a pane's part is compared with a PNG (at most 1% of the pixels may differ by more than 12), TERRANE_BLESS=1 writes the golden, a mismatch keeps <name>.actual.png. tests/ui/viewport_presets_golden.jsonl sets each camera preset and a dragged free angle in both p
- **04:23** `a26c5b9` M1 gaps: handoff note r1 b2 (1 files)
- **04:22** `bf93aa0` M1 gaps: inspector View tab, --template/--fixtures/--config-dir/--preview-res/--log-json, splash at start (11 files)
  - The inspector's View tab edits the viewport's shared ViewState (view_tab::shared_view_tab_ui, installed by panels::install_tabs). The five automation flags that were parsed but ignored now work (startup.rs, log.rs, record::app_state); the app reads and writes its prefs (config dir) for the first time. Tests: unit tests plus tests/app_startup.rs on the binary.
- **04:22** `7f7006b` M1 gaps: start-up splash before the Welcome sheet (5 files)
  - Plan 4: plain splash (name, load steps, progress line), then the Welcome sheet. New terrane-panel-sidebar::splash::Splash (in Extensions, put in by the app); the overlay host draws it and holds the Welcome sheet back until it closes; Welcome::skip_start for --template. Never drawn with a minimum time of 0 (automation).
- **04:10** `c24a7e5` M1 gaps: the software viewport's triangle budget comes from A0's measurement (2 files)
  - render_bridge::install now builds the bridge with bridge_for: on a software adapter it times A0's 150k-triangle scene (8 frames at 800x500, once per adapter and process) and passes the frame time to Caps, so the budget is Caps::software_budget(measured) instead of the 150k starting value. TERRANE_SOFTWARE_FRAME_MS pins the frame time (or 'off'); the UI script harness pins 35 ms so screenshots do n
- **04:07** `8686bd6` M1 gaps: GP1b robustness tests pass under the parallel cargo test (1 files)
  - Every test in tests/robust.rs holds one lock (poison-tolerant) and the shared executor is reset (faults, watchdog limit, pool cap) before use, so the file no longer needs --test-threads=1.
- **04:06** `ae70a39` M1 gaps: a shortcut of a disabled action does nothing (1 files)
  - AppCore queues a key's action only when dispatch::is_enabled allows it, like the greyed-out menu item (Ctrl+. with no build no longer toasts 'Cancel build: Not available yet.'). Test: core::tests::a_shortcut_of_a_disabled_action_does_nothing.
- **04:05** `eb2118c` M1 gaps: tooltips after 600 ms (2 files)
  - The theme's tooltip delay was 0.5 s; plan 4 says 600 ms. New token metrics::TOOLTIP_DELAY; theme test checks it for both themes.
- **03:50** `9a1350a` M1 verify app: handoff note (1 files)
- **03:49** `e333efc` M1 verify app: Ctrl+A in a text field selects its text, not every node (1 files)
  - The keymap treats chords with Ctrl as global, so Ctrl+A in the inspector's Document name (or any text field) also ran edit.select_all: every node got selected, the inspector switched to its multi-node view, the field disappeared and the typed text was lost. Ctrl+A is now left to the text field like copy, cut and paste. Test: keymap::tests::single_letters_never_act_in_a_text_field_and_tab_only_in_t
- **03:49** `7757ac2` M1 verify viewport: handoff note (1 files)
- **03:48** `20b2d1c` M1 verify app: the offscreen host draws a box for a missing glyph instead of panicking (1 files)
  - egui_kittest sets MissingGlyphPolicy::Panic for its snapshot tests, and the --offscreen host inherited it: typing, pasting or opening any text with a CJK character or an emoji (a node search, a document or file name) aborted the app with 'No glyph for ...'. The window host already drew a box. The kittest host now uses Tofu like the window. Test: kittest_host::tests::text_without_a_glyph_draws_a_bo
- **03:48** `2e8bf9a` M1 verify viewport: perspective Frame and preset fill the view (4 files)
  - CameraState::frame placed a perspective camera at the bounding-sphere distance, which left the default world on about 55 % of the view width (A7 known issue 'the perspective framing is far'). It now takes the smallest distance that keeps all eight box corners inside the 5 % margin. Ortho framing unchanged. Test perspective_frame_fills_the_view (3 boxes, 4 angles, 3 fields of view: inside the margi
- **03:46** `d40fc38` M1 verify viewport: bounded UI-thread work when a rung arrives (3 files)
  - Measured on lavapipe with a 4096 rung (software caps, 2048-px pages): applying the prepared scene took 212 ms on the UI thread (every height page cut there), each frame's 4 page uploads 200-250 ms (copied twice more through a Field), and a display-mode change put all colour pages up in one frame (122 ms). Pages are now cut in the prepare job, uploaded as texels through the new additive ViewRendere
- **03:46** `40c8ed4` M1 verify app: end-to-end UI script of the first-use flow (1 files)
  - tests/ui/verify_app_e2e.jsonl: Blank template, library inserts, a wire dragged in the graph, an inspector slider with undo and redo, Save dialog, save, reopen, Stack view, library search. Passes in tiers A and B (tests/ui/_harness/run.sh).
- **03:44** `6d967ac` M1 verify app: script clicks wait for a new dialog to be enabled (2 files)
  - egui lays out a new modal once invisible, and its buttons register as disabled in that pass. A click right after 'wait until <label>' (Save dialog: Ctrl+S, wait for the name field, click Cancel) failed with '"Cancel" is disabled' in both tiers. A disabled target is now retried for the same TARGET_RETRY_FRAMES as a missing one before the step fails. Test: automation::runner::tests::a_click_waits_fo
- **03:42** `bccdabc` M1 verify app: a failed Save As no longer renames the document (1 files)
  - save_to gave the document the new file's name before the write, and kept it when the write failed: Save As to an unwritable folder left the window titled with the new name while the path and dirty state were the old ones. The file is still written with the new name; the open document takes it only once the save succeeded. Test: dispatch::tests::a_failed_save_as_keeps_the_name_and_path.
- **03:42** `d9009bc` M1 verify threads-gpu: handoff note (1 files)
  - Findings, fixes, what holds and what is reported as not fixed.
- **03:41** `f6c7d03` M1 verify viewport: UI script for an edit during the 8K fill (1 files)
  - tests/ui/viewport_edit_cancel.jsonl: the 8K rung fills tile by tile, the user orbits, lowers the preview and edits the noise; the viewport must end idle on the 1024 rung without an error. Passes in tier A and tier B (xvfb-run, lavapipe).
- **03:41** `7cb7584` M1 verify app: keep the keys_active doc comment on its function (1 files)
- **03:41** `ea9cf72` M1 verify app: Ctrl+digit no longer also turns the viewport camera (1 files)
  - The viewport's number-key presets checked the frame's modifier state. A Ctrl+2 tap whose Ctrl press and release land in one frame (any script key step; a quick tap on a slow software frame) read as a plain 2: switching to the Stack view also animated the camera to a preset. The keys are now judged by the modifiers of the key event. Test: tests::a_quick_ctrl_digit_does_not_turn_the_camera.
- **03:40** `6e2ad8d` M1 verify viewport: a cancelled preview request leaves no node Computing (1 files)
  - request_preview marked only Done/Cached nodes outside the new target's upstream as Stale, and cancel() changed no state, so nodes of a replaced or cancelled request showed 'Computing' on their cards forever (seen after an edit during the 8K fill). Both now become Stale. Test: a_cancelled_request_leaves_no_node_computing.
- **03:40** `83f1e7b` M1 verify threads-gpu: bridge preview determinism test (1 files)
  - The engine bridge's preview of trial-landscape at 512 is bit-equal for 1 and 3 threads and equal to an evaluation with the options of terrane eval (checked once by hand against the CLI binary's EXR). No defect found; the test guards it.
- **03:38** `c2f36e2` M1 verify look: viewport captions readable in the light theme (1 files)
  - The camera and terrain captions were drawn in the theme's secondary text straight on the 3D image: in the light theme #5C5C61 on the dark sky and terrain was nearly invisible. Captions now sit on a 96 % panel-colour plate (radius 4); test checks 4.5:1 over black, white and sky in both themes.
- **03:38** `9ff77c2` M1 verify app: slider value field with a unit no longer overflows its column (1 files)
  - SliderField sized the track for a 64 px value field, but a value with a unit ("200.0 m", any metre parameter of the inspector) lays out about 75 px wide. The row overflowed by ~11 px every frame, so the inspector side panel grew to its 420 px maximum and spilled 11 px past the right edge of the window. The field now measures its text and the track gives way. Test: slider_field::tests::a_long_value
- **03:36** `c4e0dcf` M1 verify look: a document opens on terrain, not on a path sink (1 files)
  - default_target took the last sink in dependency order, so the landscape fixture opened viewing its Path node: the viewport showed only the sky and 'Paths are drawn by a later viewport version'. Sinks tagged output still win; then the last sink with a height output; then the last sink. Test adds a later path sink.
- **03:34** `d10b7ab` M1 verify threads-gpu: compute chip shows CPU when the GPU is not in use (2 files)
  - The status bar's compute chip said 'GPU <adapter>' whenever a usable adapter existed, also with the setting CPU only or after GPU compute was switched off for the session (two device losses). EngineBridge::gpu_in_use and statusbar::shown_compute; tests in both.
- **03:34** `622afbf` M1 verify viewport: cancel on edit ends a tiled fill; stale light maps dropped (1 files)
  - Render bridge: (1) an edit's rung arriving while a tiled rung filled left the fill busy forever ('Tiles 0 of 4', viewport busy); a newer request now ends the fill and a late lower rung of the same request no longer stops it. (2) A prepared scene compared its layout with the previous scene instead of the renderer's, so after a fill the new rung's pages were never resident (0 of 16). (3) Light and c
- **03:33** `6431132` M1 verify look: register the M1 panels in the app (2 files)
  - The binary still showed A0's look-alikes ('Nodes: Not available yet', 'Graph: Not available yet'): requests A3-A6 were not applied. panels::all() puts the graph, stack, inspector, toolbar, sidebar, status bar and Welcome inbox in place of the shell panels; render_bridge::panels() builds on it. Also read_back of the render bridge is test-only (it was a dead-code warning in the binary).
- **03:33** `d56debd` M1 verify look: compass north needle no longer crosses the Top label (1 files)
  - The needle started 9 px from the Top cell's centre and ran through the 'Top' text for the default isometric view. needle() now starts where the ray leaves the label box; test sweeps 360 directions.
- **03:33** `9ec3a73` M1 verify look: template card names are not cut off (1 files)
  - In the sidebar Templates tab 'Imported Heightmap' and 'Layered Construction' wrapped to a second line that was clipped by the 18 px name area. Cards now keep a two-line name area (sidebar card 96 x 106, the Welcome card keeps its size); test lays out every approved template name at both card widths.
- **03:33** `d461529` M1 verify look: status bar key hints read keys first (1 files)
  - In the status bar's right-to-left layout key_hint drew 'tidy L + Ctrl' instead of 'Ctrl + L tidy' (mockup: key caps, then the meaning). key_hint now reverses its pieces in a right-to-left layout; test reads the painted order in both directions.
- **03:33** `bb9be09` M1 verify look: primary button key cap is white on the fill (1 files)
  - Button laid out its label and key cap galleys with fixed colours, so the painter's colour argument was ignored: the Build button's 'Ctrl B' key cap stayed secondary grey on #2F6FD0 (about 1.6:1) and plain buttons did not brighten on hover. Galleys now use the placeholder colour; test checks the painted colours in dark and light.
- **03:33** `660303e` M1 verify app: rustfmt of the Escape test (1 files)
- **03:33** `a7eae38` M1 verify app: Escape that ends text editing no longer clears the selection (1 files)
  - egui drops a text field's focus on Escape before the panels run, so the keymap saw 'not typing' and also ran edit.escape: pressing Escape in the node library search (or graph quick-add) cleared the graph selection. The keymap now also counts the field that had focus at the end of the last frame. Test: core::tests::escape_that_ends_text_editing_keeps_the_selection.
- **03:32** `d889b53` M1 verify threads-gpu: app threads follow the plan (5 files)
  - terrane-app: init the rayon global pool (1 thread, terrane-global) first in main; --threads/TERRANE_THREADS become the engine bridge's overrides and --compute its compute setting (both were ignored). EngineBridge::eval_pool: the viewport's jobs run on the engine's own pool (solo pool during a build) instead of a second terrane-eval pool made on the bare engine. Tests: tests/app_threads.rs (thread 
- **03:30** `dc9a2db` M1 verify viewport: soft-shadow penumbra follows the visible part of the sun disc (1 files)
  - The two-limb sweep interpolated the two shadow heights (du / (du - dl)). The upper limb's running maximum is usually the ground just up-sun, so most of the penumbra came out nearly black (0.06 where 0.32 is right, 2-degree disc behind a 100 m wall). The partial case now uses the elevation of the limbs' dominant occluders; seeded samples keep the old interpolation. New test: penumbra_follows_the_vi
- **03:21** `0857c27` M1 A4: Stack panel (16 files)
  - Stack detection from primary ports, stack cards with rows, side-input chips, add, reorder, delete and bypass as graph transactions, row context menu, keys; stack_reorder script passes headless and undo restores the graph.
- **03:06** `893a6de` M1 A6: Sidebar, toolbar, status bar, welcome (23 files)
  - Sidebar host with tab registry (Nodes library with search, favourites, recents, help card; Templates; Colors placeholder; Outline), toolbar with labels and overflow, status bar with compute chip and pane keys, Welcome sheet, coach marks, file drop. Scripts keyboard_only and open_fixture pass headless; request A6 asks I0 to register the panels in the app.
- **03:04** `49ff945` M1 A5: Inspector panel (18 files)
  - Node tab generated from ParamSpec (a widget per ParamKind, groups, visible_when, reset, copy/paste), header with backend tag and reason tooltip, resolution and preview simulation pop-ups, error banner with fixes, action buttons, output thumbnails, Paint button for mask inputs, multi-selection, document properties. Headless tests for every trial node, every param kind, every action result kind; scr
- **02:41** `68231c3` M1 A7: Viewport panel and render bridge (43 files)
  - Viewport panel behind ViewportBackend (camera, presets, compass, display modes, View popover, options bar frame, context menu, pinning chips) and the render bridge on terrane-view (paged terrain from preview rungs, 8K rung filled tile by tile, async light maps, half-scale while interacting). Additive PreviewEvent::Tile and EngineBridge::take_tiles; goldens and UI scripts.
- **02:40** `b79cdcf` M1 A3: Graph panel (21 files)
  - Graph canvas panel: node cards, typed ports and wires, gestures, quick-add, insert on wire, auto-bridge, automatic Convert insertion by tag with adapter chip, frames, tidy layout, culling and level of detail, status badges, context menus, JSON clipboard, script probes. Loop refusal, undo-able edits, 300-node release perf gate (about 1 ms). Script tests/ui/graph_edit_undo.jsonl passes headless; app
- **02:05** `360a1f2` M1 A2: Automation (18 files)
  - JSON Lines script runner (all step kinds, HitRegistry targets, conditions, state snapshot, panel probes), virtual clock, frame recording to a folder or pipe, failure artefacts; driven by the kittest host (tier A) and the window (tier B). Harness tests/ui/_harness/run.sh, tools/ui-video.sh, sample scripts on fixtures.
- **01:53** `881deb7` M1 Q1a-light: light kernel baseline (8 files)
  - terrane-bench times 9 terrane-light kernels (max pyramid, horizon scan Final/Preview/Draft, sun sweep direct/tile/coarse, sky table, picking) at 1, 2 and 4 threads; baseline re-recorded with them replacing the not-yet-built rows; L1 criterion bench at 1, 2, 4 threads.
- **01:42** `8c99093` M1 A1: State, actions, undo and engine bridge (19 files)
  - AppState, Action/Edit enums, dispatcher, keymap, menus, command palette, transactions with inverses and coalescing, prefs, autosave and recovery, engine bridge with preview session and thread/compute settings, node actions applied as one undo step.
- **01:37** `ab2b509` M1 GP1b: GPU runtime, robustness part (10 files)
  - Size-class buffer pool with LRU inside the GPU budget (allocations only), RAM charging of staging and host-memory pools, Vulkan heap query into the capability record, watchdog bounding every wait, one device re-creation after a loss and switch-off on the second, device-level fault injection; tests on lavapipe in tests/robust.rs. Hooks in GP1a's executor.rs/device.rs and a 4-line update of the M0 f
- **01:21** `79a9287` M1 K2: UI kit editors (12 files)
  - Colour well with Oklch popover, gradient editor with drop target, curve editor, angle dial, reorderable layer list and table editor in terrane-ui-kit; kittest interaction tests and snapshots in both themes.
- **01:14** `f2c29e2` M1 A0: App hosts and panel trait (13 files)
  - AppCore::ui, Panel/AppCtx/GpuHandles, three-column shell, eframe and kittest hosts sharing one offscreen viewport texture, screenshot and dump-ui, AccessKit capture, in-app file browser, compute executor on its own device (software-gated), device-lost autosave and banner, 150k-triangle frame-time measurement, tools/ui-test.sh.
- **01:02** `1b442f7` M1 V1: Viewport renderer core (18 files)
  - CDLOD with instanced 65x65 grid, morphing, forced transition edges and skirts; R32Float array-texture pages with 2-texel gutters and CPU-built page levels; manual bilinear; per-pixel normals; sun + hemisphere with light maps, sky table, closed-form aerial perspective and height fog; orbit camera with orthographic (Isometric default) and perspective projection, projected-pixel-size LOD and parallel
- **00:45** `a609aaf` M1 K1: UI kit base (123 files)
  - Dark and light theme tokens matching docs/mockup/theme.css, bundled Inter, JetBrains Mono and Lucide icons with licences, HitRegistry, Match System detection with gsettings and Dark fallback, 16 base widgets with labels, focus rings and keyboard control, kit gallery, kittest snapshots and HIG checklist.
- **00:33** `86b5552` M1 L1: Light kernels (8 files)
  - Max pyramid, horizon scan (half res, 4x4 rotation, depth-aware blur, coarse far field), two-limb sun sweep with sun-aligned grid and coarse seeding, sun position, sky table and closed-form aerial perspective, CPU picking, criterion benches. Tiles equal the direct result at the same context resolution bit for bit.
- **00:11** `e477c0e` M0 close: M0 complete (3 files)
  - Exit check at 0066887: cargo xtask ci --full 901 passed, 0 failed (1373 s); cargo xtask ci --tsan 0 reports over 587 tests. m0-report marks M0 complete, lists only the open items with owners and the close changes; new m0-report.html.

### 2026-12-18

- **23:14** `0066887` M0 close: verify parallel-resample: honest docs and test comment (4 files)
  - Checked a663f74: checksums reproduced against d9f0a42 sources, all core/testkit/trial tests, clippy, rustfmt, bench re-run. Test doc no longer claims a tile-store case; memory-bandwidth cause marked as unconfirmed; verifier re-run numbers and the bench --out overwrite hazard recorded.
- **23:13** `42bee2c` M0 close: verify noise-speed: speed docs depend on pixel size (2 files)
  - Bits, tests, thread rules, clippy and fmt verified for f91ea7c. The row path meets 100 ns/px/core only when octaves span several pixels (bench: base period 128 px); at 8-32 m pixels 8-octave sums take 93-166 ns/px. Written into noise::fbm docs (rule 11); verifier note added.
- **23:06** `6fe087a` M0 close: verify cli-limits: mask-set channel list in EXR file order (2 files)
  - OpenEXR sorts channels by name; maskset_channels and the JSON channels list now use that order (differed for multi-channel maps). Doc fixes (RLE not ZIP; colour clamps uncounted). Verification notes in the handoff.
- **22:58** `6203d11` M0 close: CLI mask-set EXR and PNG clip warning (7 files)
  - terrane eval writes a Masks output as one multi-channel f32 OpenEXR (one channel per key, plan 5 Formats); clipped 16-bit PNG values give a stderr warning with the count and 'clipped' in the JSON; --help documents --norm. Unit and binary tests; m0-report 7.6 closed.
- **22:42** `f91ea7c` M0 close: noise speed (row path, bit-identical) (11 files)
  - Adds FbmPlan::eval_many, render_many, cellular2_many and Warp::apply_many: corner hashes once per lattice cell (key, column and row parts of the hash precomputed), y axis reused along a row, branch-free float passes over chunks of 64 that LLVM vectorises, simplex skew in i64 below 2^29. 8-octave fBm 38-75 ns/px on one thread (was 182-245), cellular 58 (239), warp 66 (306); all under 100 ns/px/core
- **22:36** `a663f74` M0 close: parallel resample and pyramid through ops::par (8 files)
  - ops::resample (both passes), ops::pyramid::downsample and residual_transfer run in fixed 32-row bands through ops::par. Bits unchanged: new kernel_threads test resample_and_pyramid checks 1/2/3/4/7 threads and checksums taken from the single-threaded code. Bench kernels pyramid_build4 and residual_transfer_4x; before/after rows appended to docs/perf/m0 baseline.
- **22:15** `d9f0a42` M0 close: tsan note and docs (3 files)
  - Handoff note M0-close-tsan.md (0 reports, 0 suppressed over 577 tests; run time), agents.md section 4 documents target/tsan and the step, m0-report item 7 closed.
- **21:49** `b674a52` M0 close: ThreadSanitizer step of cargo xtask ci --tsan (4 files)
  - rustup run nightly cargo test -Zbuild-std --target x86_64-unknown-linux-gnu with -Zsanitizer=thread in target/tsan on the terrane-core tests (sched_loom left out, only_named_threads_exist skipped, reasons printed) and the terrane-gpu unit tests. Reports go to target/tsan/reports; the step ends with 'tsan: N report(s), M suppressed' and never gates. Suppression file tools/tsan/suppressions.txt (no 
- **22:22** `1cc5373` Merge pull request #1: Terrane plan, M0 foundation and README (0 files)
  - Terrane plan, M0 foundation and README
- **21:20** `dcb20dd` README: project description (1 files)
  - Copy of README.md from claude/terrane-foundation (pull request #1), so the front page describes Terrane now. Links into docs/ work after #1 is merged.
- **21:17** `18a4cde` README: project description, status, architecture and build steps (1 files)
  - Describes Terrane, its planned features, the milestone status (M0 built), a crate dependency diagram (Mermaid), build and run commands, the repository layout and the licence. Every claim was checked against the code, the plan and the M0 report.
- **21:13** `0d8d3e9` Devlog: event-driven updates through a post-commit hook (2 files)
  - The 2-minute refresh loop is replaced by a git post-commit hook (tools/devlog/install-hook.sh). Commits that change only devlog.md are not events. Each started milestone gets its own status table. The file is written atomically.
- **20:59** `3dcb06b` M0: G1 approval traced to the user; devlog up to date (3 files)
- **20:58** `4ac055b` M0 final: report lists export as a stub (1 files)
- **20:58** `abb5469` M0 final: report disk figure (1 files)
- **20:58** `1f68405` M0 final: foundation report (1 files)
  - docs/dev/m0-report.md: crates, types, commands, test results of the final check (cargo xtask ci --all: 879 passed; full-tier GPU parity on lavapipe), baseline numbers, frozen contracts, stubs, known issues.
- **20:37** `8a0783e` M0 gaps: CLI keeps one evaluation pool, executor and GPU lane per process; gx.cpu in the pool; IO through terrane-io threads (7 files)
  - Engine::with_pool/pool_for (additive, change log row 10). Setup owns the pool (EvalPool::for_plan), IoThreads and one ParallelExecutor; the GPU executor gets the same pool (ExecutorOptions::eval_pool). Projects load with Project::load_on; rasters, SVG and hillshade go through export_job (encode in the pool, write on an IO thread); points stream on an IO thread. Tests: probe kernel records gx.cpu t
- **20:29** `e502a29` M0 gaps: packs register into the Registry with check_pack tests; rule 6 file-write check asserted and required in CI (29 files)
  - Every pack stub takes &mut Registry and has a check_pack test (plan 2.3); terrane_nodes::register_all(&mut Registry) registers the trial pack under its feature and the CLI uses it (I0 change). Rule 6 fails a skipped file-write check with TERRANE_RULE6_FILES=require, which xtask ci sets; the trial conformance test asserts the check ran on every node.
- **19:56** `105e333` M0 gaps: xtask ci exports TERRANE_TIER (full tier with --full) and TERRANE_GPU_KERNELS (changed kernels, quick tier) (4 files)
  - Every cargo step of xtask ci gets TERRANE_TIER, so --full runs the full conformance tier and rule 12 in the full tier (stale kernels fail). In the quick tier the GPU steps get TERRANE_GPU_KERNELS with the type ids declared in the changed kernel files (terrane-gpu-kernels/src/<kernel>.rs, packs/<pack>/src/gpu.rs); any other GPU-path change, --all and --full leave it unset. The trial rule-12 test ex
- **19:45** `1d712ba` M0 gaps: interim kernel self-test in the CLI uses terrane-core only (6 files)
  - terrane-testkit-gpu must not be a normal dependency (GP1c placement test). cmd::eval::selftest_kernels compares each reached kernel's outputs with the CPU at 128 px (strict, fresh session) and stores Passed/Failed on the executor through Setup::selftest until GP2.
- **19:42** `12f83f8` M0 gaps: rule 6 checks file writes outside ctx in a sandboxed child process (6 files)
  - The rule-6 evaluations run once more in a child process (the same test binary, --exact <test>) whose cwd, TMPDIR, HOME and XDG_* point into a fresh temporary directory; new, changed or removed files there fail rule 6. The child replays the parent's earlier reports of the thread so multi-check tests behave the same. New broken sample node sample.file_leak is caught by rule 6 only.
- **19:35** `9e155d1` M0 gaps: trial GPU kernels run through the CLI, attach(&mut GpuRegistry), CLI binary tests in CI (21 files)
  - Trial kernels move to terrane_pack_trial::gpu (attach_gpu); the CLI attaches them plus terrane_gpu_kernels::attach(&mut GpuRegistry) and runs an interim parity self-test until GP2. GPU tests assert gpu_jobs > 0, compare with GpuTol and fail without an adapter unless TERRANE_GPU_TESTS=skip. xtask ci runs clippy and tests/cli.rs with trial-nodes.
- **19:02** `d6122e9` M0 verify io: tfield and tpaint check the zstd frame size before decompressing (3 files)
  - A few corrupt header bytes could claim up to 2^30 values (4 GiB) and decompress allocated the whole output before failing. The stated frame content size must now equal the size the header implies.
- **19:00** `c4498e8` M0 verify io: project worlds are validated on load; CLI stdout errors and failed nodes are reported (5 files)
  - WorldInfo::validate (finite rectangle within +-1e8 m, at least 1 mm wide and high, finite height range lo <= hi, finite sea level); Project::from_value refuses a bad world as Corrupt. Before, a world of 1e308 m made trial nodes overflow i64 and one of 1e-300 m made scatter overflow. The CLI writes results through emit(), so a full disk or closed stdout is exit 1, not a panic (exit 101). eval print
- **18:58** `e3b8937` M0 verify io: reader fuzz tests; raw size overflow, store manifest bounds, refcount underflow, unique atomic temp files (7 files)
  - decode_raw and RawSidecar::file_bytes saturate instead of overflowing on huge sizes. StoreManifest::validate bounds origin and extent (MAX_WORLD_PX), tiles per level (MAX_TILES_PER_LEVEL) and the top-level pixel size; tiles_covering sizes its Vec in usize. add_refs(k, 0) no longer stores a zero count that release() underflowed. write_file_atomic uses a unique temporary name per call (concurrent wr
- **18:42** `fb713b0` M0 verify gpu: rule 12 asserts every GPU job ran on the GPU lane thread (1 files)
  - The faulty executor recorded each job's thread, but nothing checked it. Plan 2.10: GpuKernel::eval runs on the lane; pool threads never block on the device.
- **18:39** `da4383b` M0 verify gpu: forced GPU faults on lavapipe, trial GPU kernels in CI, gpu_jobs in eval summary (5 files)
  - New crates/terrane-gpu/tests/faults.rs: bad shader, buffer over the limits, NaN output and a simulated device loss (device.destroy) on the real device, through run_node: CPU bits, one notice, kernel off, second loss turns the session off, strict mode returns the GpuError, no hang. xtask ci: the trial pack's gpu_kernels test (feature gpu-tests) was never run or linted by CI; it now runs in target-g
- **18:21** `fec0be9` M0 verify threads: threads.md lists the thread-count tests (1 files)
- **18:21** `9a0dec7` M0 verify threads: fix the flaky only_named_threads_exist test (1 files)
  - A new thread carries its creator's name until its start code renames it, and a rayon pool returns before all its threads have started, so the thread list sometimes showed one thread with the test's name (2 to 3 failures in 100 runs). The test now waits up to 5 s until every new thread has its own name; 200 runs, no failure.
- **18:19** `68b1b7c` M0 verify engine: cargo test --workspace green (placement check enforced in CI only) (2 files)
  - terrane-testkit-gpu's placement test failed under a plain cargo test --workspace, which builds every crate in one target dir by nature. It is now enforced when TERRANE_CHECK_PLACEMENT=1 (set by cargo xtask ci for the gpu kind) or under the gpu agent env, and reports the location otherwise.
- **18:10** `de952c6` M0 verify engine: non-finite Region and Paths params are errors (2 files)
  - The contract says non-finite numbers are errors in Params::normalize; Region and Paths values passed NaN and infinity through.
- **18:08** `332e4c8` M0 verify engine: rustfmt, GPU strip test robust under parallel tests (3 files)
  - no_dispatch_covers_more_than_one_strip counted dispatches of the shared executor and failed (8 != 5) when other tests of the file ran at the same time under plain cargo test --workspace; it now checks the exact split through the strip ids and the dispatch count as a lower bound.
- **18:07** `39edfbb` M0 verify threads: CLI eval also compared at 7 threads (1 files)
  - same_png_for_one_and_four_threads now checks every output of the landscape fixture (paths and points too) at 7 threads, more threads than cores.
- **18:00** `bf5592b` M0 verify threads: close gaps in the no-direct-rayon clippy rule (6 files)
  - Adds ThreadPool::{spawn, scope, join, broadcast, current_num_threads, ...}, ThreadPoolBuilder::build(_global), par_bridge, par_extend, from_par_iter, par_drain and the r/split chunk methods to the disallowed list of the three restricted clippy.toml copies (checked with a probe: each now warns). cargo xtask ci now also fails when the copies differ. rustfmt of the new tests.
- **17:59** `217dc88` M0 verify threads: non-blocking job start, run-return cancel latency in the stress test (3 files)
  - EvalPool::spawn (additive, MT1b's request) lets the scheduler queue pool jobs without install, so the coordinator never waits for a free pool thread. The stress test now also asserts that a cancelled run returns within 100 ms (worst measured 3.2 ms).
- **17:58** `3d541c0` M0 verify engine: planner-time node code is guarded (4 files)
  - A panic in halo_m/align_px/input_regions unwound through Engine::evaluate; now the node's step fails with NodeError::Panic. Infinite halos and input regions above 2^22 px a side fail with Contract instead of a huge allocation. topo_order: an edge from a missing node is not a loop. Field::get_clamped on an empty field returns 0 instead of panicking. Contract change log row 9.
- **17:48** `5a0a521` M0 verify engine: DeltaOf tile invariance, grid_region rounding, mask blend ends (6 files)
  - upsample keeps the DeltaOf input's margin and the engine plans that input on ops::resample::delta_margin_region (Halo fallback, overrides, refine levels); tests that failed before (0.43 m and 0.77 m tile mismatch). WorldInfo::grid_region gave 50 rows for 49 px across. Mask blend exact at t=0/1 for non-finite values, NaN mask = 0. Noise range test over every basis. Contract change log row 8.
- **17:47** `be3e46f` M0 verify threads: IO job results and the pending count change together (1 files)
  - IoTicket::wait could return before the IO thread lowered the pending count (the flaky io_job_panic_is_reported_not_fatal). The result is now published and the count lowered under the count's lock, so wait() implies not pending and wait_idle() implies every result is in its ticket. 300 reruns of the io tests: no failure.
- **17:46** `206babb` M0 verify threads: thread-count determinism tests at 1, 2, 3, 4 and 7 threads (6 files)
  - Every parallel kernel of terrane-core (kernel_threads.rs) and every trial node through the job scheduler and the tiled mode (trial tests/threads.rs) give equal bits at 1, 2, 3, 4 and 7 threads. Rule 2's full tier now adds 3 threads (the app's Auto here).
- **17:35** `6c43ec3` M0 E9: CLI skeleton (10 files)
  - clap command tree with every subcommand (stubs name their owner), global evaluation flags, thread plan and GPU executor set-up; eval (PNG/EXR/SVG/CSV/PLY plus hillshade, node actions), info and nodes (registry as JSON). Golden PNG test, 1 vs 4 thread equality, lavapipe strict run, wgpu-free --no-default-features build.
- **17:19** `e9a62c4` M0 G1: handoff note (1 files)
  - Handoff for the name gate: list, deny-list check, and an open question on whether the approval was given by the user.
- **17:18** `2e4bf80` M0 Q1a: Kernel benchmarks and first baseline (8 files)
  - tools/bench (terrane-bench) times 27 terrane-core kernels at 1, 2 and 4 threads with a foreign-CPU check, writes docs/perf/m0/baseline.json and baseline.md (table against plan 2.9 estimates, ns/px targets, cost formula inputs). Light kernels are rows marked not yet built.
- **17:04** `9fca84e` M0 E1b: Contract trial, fixtures and freeze (38 files)
  - Trial pack (10 trial nodes, 22 fixture nodes) through conformance in both tiers, at 1/2/4/7 threads, direct and tiled; two trial GPU kernels through rule 12 on lavapipe (feature gpu-tests); fixture documents in tests/fixtures; accepted contract change requests applied (framework names, fx.mask in check, run_cancellable + cancel_handle, ConformanceCfg far_field/structural, Resource non_exhaustive);
- **17:02** `2e39a4f` M0 G1: names approved by the user (1 files)
  - All rows of docs/names.md change from proposed to approved (user decision of 2026-12-18, no changes). tools/names/deny.txt starts empty.
- **16:48** `97eab0f` M0 G1: names list uses only plan names (1 files)
- **16:47** `358e22e` M0 G1: names list for approval (1 files)
  - docs/names.md lists every node label and type id, pack, template, tool and option name of plan sections 3, 4 and 5.1, all with status proposed, for the user's approval.
- **16:45** `3875593` M0 E5: IO: images, raw, meshes, points (12 files)
  - Readers for PNG 8/16, TIFF 8/16/32f, EXR, JPEG, WebP (lossless and lossy), raw r16/r32 with JSON sidecar, SVG as raster (resvg) and as geometry; writers for PNG16/8/RGBA8 (row streaming, ordered dither), TIFF u8/u16/f32 (BigTIFF), EXR f32/f16, lossless WebP, SVG paths in world units; OBJ/glTF/GLB/STL mesh readers; grid OBJ and binary PLY mesh writer with skirt, UVs and water mask; streamed CSV and
- **16:22** `0f1edb2` M0 E4: Flow kernels (6 files)
  - Labelled priority-flood with lake/spill table (no epsilon), integer flat resolution, D8 / hashed Rho8 / MFD routing, hierarchical routing inheriting parent receivers, stack and Kahn orders, accumulation, stream polylines with discharge and Strahler order, criterion benches.
- **16:13** `f678ddb` M0 GP1c: GPU conformance crate (rule 12) (9 files)
  - terrane-testkit-gpu: shared device runner, FaultyExecutor (faults at any job and point, per-job records), rule 12 checks (stale, ran on GPU, CPU parity, tiled vs whole, second run, far corner, cancel, painted mask + GPU chain, faults, fault at tile 5 of 16), check_gpu_kernels. Four broken sample kernels are caught. Fix in eval/tiled.rs: drop GPU entries of earlier windows after a failed GPU attemp
- **16:07** `56ccdba` M0 E6: project file, resources and paint model (5 files)
  - The .terrane JSON format with name.assets, migrations (v0 draft to v1), unknown nodes, params and keys kept on load and save, placeholders for unknown types. ResourceStore with revisions, blake3 hashes, content-named asset files and saves on the IO threads. Paint model: analytic strokes, seven ops, bounding-box index, tile- and thread-invariant compositing, sparse f32 bake (Flatten strokes) and th
- **15:56** `dfb0939` M0 E7: Testkit (12 files)
  - Conformance harness for rules 1-11 of plan 2.3 (3a and 3b separate) through the real evaluator with fixture source nodes, tiers and sizes from ConformanceCfg, check_pack, reported 3b accuracy, stream-overlap and seam metrics, goldens with TERRANE_BLESS, hillshade and false-colour PNG writers. Broken sample nodes caught by each rule. Fix in eval/engine.rs: Halo fallback covers the Catmull-Rom margi
- **15:50** `b27bfdf` M0 E3: handoff note test count (1 files)
- **15:50** `bf72556` M0 E3: noise and scatter (9 files)
  - Fixed-point (no f64) world-space noise: value, gradient and simplex 2D/3D with derivatives, cellular F1/F2 with id, fBm (standard, ridged, billow, damped), domain warp; hash-grid priority Poisson scatter (3 passes, halo 5r); bench; handoff note.
- **15:34** `030c750` M0 E1c: Tiled request mode (2 files)
  - Requests above 4096 answered in aligned 2048 tiles: materialisation rule with a reference-counted tile cache, world-field fallback for wide Pull footprints, tile-ready callback in row-major order, 16-bit float colour storage, tile units as windows of the shared scheduler, GPU-fault restart with one backend per node.
- **15:31** `e9139c0` M0 E2: ops: filters, geometry and the volume rule (10 files)
  - Separable Gaussian with one documented tap table and the exact/LOD low-pass; Horn gradient, slope, normals and Zevenbergen-Thorne curvature; banded exact EDT; polyline distance with a segment grid and even-odd fill; monotone cubic curve table; smooth min/max; triangle z-buffer rasteriser with a layer counter; the masked volume-preserving rule (ops::volume). Analytic and whole-equals-tiled tests, c
- **15:19** `105d5da` M0 E1d: parallel plan executor and backend integration (4 files)
  - eval/exec.rs runs E1's plans as job graphs on the evaluation pool (same bits as the reference executor at every thread count), GPU steps on the GPU lane with re-plan and discard of GPU entries after a failed attempt, a memory gate with headroom, tiled batches, one backend snapshot per preview ladder, and run_jobs for light-map and bake jobs. engine.rs: visibility of run_step, Slot, StepFail and po
- **15:17** `338e0fd` M0 GP1a: GPU runtime, core part (8 files)
  - WgpuExecutor and its GpuCtx on wgpu (Vulkan only): adapter ranking and override, capability record (JSON), own device with error scopes, GPU memory budget with waiting, row-strip dispatch with a checkpoint and cancel check per strip, crop pass and MAP_READ readback, pipeline cache by blake3 of the WGSL. Tested on lavapipe (16 device tests, 25 unit tests).
- **15:04** `18653bf` M0 B1: Tile store (5 files)
  - Tile file format (.ttl, 32-byte header) with byte-shuffled F32Zstd, U16Zstd, U8Zstd, F16Lz4 and F32Lz4 codecs; TileStore with manifest, atomic writes (newest wins), RAM LRU with byte cap, disk cap, reference counts, async writes on the IO threads with a tile-window ticket, read_region with stitching and resampling; tiled pyramid builder; codec and store bench.
- **15:01** `2438e31` M0 E1: evaluator (direct mode) (11 files)
  - Pure depth-first planning with blake3 keys (backend tag included), the sequential reference executor with pull pass, pins and consumer counts, budget with LRU eviction and shrink, bypass, framework mask blend, override world fields, Halo fallback, Global prepare at S with stable layout and refine levels (ratio 4), resample adapter, chain fusion, GPU attempt and re-plan, status and timings, cancel,
- **14:50** `248253a` M0 MT1b: job scheduler (4 files)
  - eval/sched.rs: job graph with ready counters, T run tokens, byte reservations (Reserve trait, ByteBudget), consumer reference counts, depth-first ready order, tile window with IO tickets, GPU lane, cancel flag and a nesting counter. loom models of the primitives, a 200-graph stress test with cancels under a 60 s watchdog, the oversized-reservation and 2 GB wide-graph tests, and the handoff note.
- **14:28** `814682e` M0 GP0: GPU hook types, backend choice, fallback and shared WGSL (14 files)
  - core::gpu types and traits without wgpu (policy, tolerances, kernel spec, GpuKernel/GpuCtx/GpuExecutor, caps, handles, errors, GpuSetup), GpuRegistry with the stale-kernel check, CostModel/CostTable with the static min_px rule, shared WGSL (hash, two-word cell arithmetic, common bindings) checked with naga and an IR interpreter against ops::hash test vectors; eval/backend.rs with the static backen
- **14:21** `8a8f725` M0 MT1a: parallel helpers (ops::par) and thread pools (9 files)
  - ops::par with fixed 32-row bands, ordered reductions, world-aligned blocks, chunks, join and a stable parallel sort; eval/threads.rs with ThreadPlan (setting, --threads, TERRANE_THREADS, cores), named evaluation pool with 8 MB stacks, 1-thread global and solo preview pools, two counted IO threads, nice +5 in the app and low-priority mode. Determinism tests at 1, 2, 4 and 7 threads, thread-name and
- **14:11** `83f1549` M0 E0b: types and contract draft (23 files)
  - Data model, params, NodeSpec, Node trait, contexts over dyn CtxBackend with MemBackend, Registry, graph document and patches, variation::propose, ops::hash (32-bit words, test vectors), fmath, resample, pyramid and residual transfer; docs/node-contract.md as a draft with the thread rules.
- **14:03** `107cf79` M0 E8: colour library crate (16 files)
  - Oklab/Oklch/sRGB maths and gamut clip, Gradient with 1024 LUT, Palette and .tpal.json, Library with search and 8-sample similarity, k-means++ and quantile extraction, 24x10x10 procedural generator (2,400 palettes), 134 curated palettes, contact sheet example and PNG.
- **13:53** `332c096` Add devlog.md and its generator (2 files)
  - devlog.md lists what was built and when, generated from the git history by tools/devlog/devlog.py.
- **13:50** `bb920f4` M0 E0a: workspace, module lists, spikes, CI and deny-list (371 files)
  - All crates of plan 2.1 as compiling stubs with full module lists, benches and dev-dependencies; profiles, lints and clippy determinism rules; tools/agent-env.sh with shared app/gpu targets and locks; cargo xtask ci (quick, full, tsan) and the name deny-list; spike programs and results in docs/dev/agents.md; handoff notes README and E0a note.
- **12:48** `376c624` Add GPU compute and explicit multithreading to the plan (3 files)
  - New sections 2.9 (thread model) and 2.10 (GPU compute through wgpu), 15 new work packages, changed packages, coverage rows, risks and decisions.
- **12:13** `ced9d53` Fix file ownership of the Tempestarium export package (1 files)
- **12:13** `d6d7436` Add Tempestarium export and the end-phase climate pack to the plan (3 files)
  - v1: export preset and CLI command that write the heightmap and settings Tempestarium reads. End phase M5: port of the Tempestarium weather model as a Climate node whose outputs drive erosion, snow, plants and sand.
- **12:08** `21d6bef` Add WebP and SVG image support to the plan (3 files)
  - Import: WebP raster, SVG raster and SVG geometry as paths. Export: lossless WebP for colour maps and masks, SVG for contours and paths.
- **12:00** `c350d90` Set the app theme to the flat dark look of the approved mockup (6 files)
  - Update the theme section of the plan (PLAN.md, plan.json, plan.html) and add the mockup stylesheet and screenshots as the reference for the UI kit.
- **07:46** `9960f6f` Add build plan for the Terrane native terrain app (3 files)
  - Plan documents for phase 1: PLAN.md, plan.json and plan.html with diagrams, node catalog, coverage table and viewport camera specification.

### 2026-12-17

- **22:41** `d044896` Initial commit (1 files)
