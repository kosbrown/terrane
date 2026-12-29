# Guide 2: build a terrain from scratch (proof)

This folder shows the second guide. It answers this request: "add a tutorial or a tooltip that
shows how to build a terrain from scratch, which nodes to add, and how to connect them". The
text uses ASD-STE100 Simplified Technical English.

- `overview.png`: one sheet with the main screens, from the real app.
- `lesson4.mp4`: a screen video of lesson 4, from the empty document to the build (H.264,
  1280 x 800, 89 s). The app was recorded in tier A at 1600 x 1000.
- `how-nodes-work.html`: one page that explains how nodes work. Open it in a web browser. It
  has the graph of lesson 4, the kinds of data, the rules for wires, the common chains and a
  list of 8 steps. It shows in the light and the dark theme of the computer.
- `design.md`: the design.

![Overview](overview.png)

## What was added

1. **Lesson 4, "Build a terrain from scratch"** (24 steps, about 15 min). It starts with an
   empty document. It adds Landform, Noise and Layer Stack, then Hydraulic Erosion, Thermal
   Erosion and Water Bodies, then Palette Map, Water Tint and two Output nodes. Then it saves
   and builds the terrain. Each wire step tells the port to drag from and the port to drop on.
   An accent outline shows that port.
2. **Lesson 5, "How nodes work"** (12 steps, about 10 min). It uses the template Mountain
   Range. It shows inputs and outputs, kinds of data, masks, seeds, the viewed node and Output,
   the preview and the build, the cache and the help of a node.
3. **Graph hints.**
   - An empty graph shows the card "Start here", with Add Landform, Add Noise and Start the
     lesson.
   - Put the pointer on a port. The tooltip shows the kind of data and the line "Connect to:".
   - Select a node. The chips "Add next:" show below it. Click a chip to add the next node and
     its wire in one step. Press Ctrl+Z to remove them again.
   - Drag a wire to an empty place. The list of nodes shows the common chains first.
4. **Node guide.** One page for each node: what it does, the inputs, the outputs, the main
   settings, its place in a chain, and tips. A chain link opens the page of the other node.
   Open example opens a small project with the node.
5. **Common chains.** `assets/guide/chains.json` holds the chains that the hints and the Node
   guide show. A test checks each chain against the nodes.

## Open each part

- **Lessons:** Open the Help menu. Click Tutorials... Find the lesson. Click Start.
- **Do it for me:** Each step that adds a node or a wire has this button. Use it when you
  cannot drag a wire, for example with the keyboard only.
- **Graph hints:** Open the Help menu. Click Graph hints to turn the hints on or off.
- **Node guide:** Open the Help menu. Click Node guide. Or select a node and press F1. Or
  click "Open in Node Guide" in the Node tab of the inspector.
- **Explainer:** Open `how-nodes-work.html` in a web browser.

## Names that wait for approval

These rows of `docs/names.md` have the status *proposed*. The owner must approve them before
the merge:

- **Guide 2 graph hints (new):** Graph hints (Help menu item, its help "Show tips and
  suggestions on the graph."); card Start here, "Add a first node to make a shape.", "Or press
  Tab to find any node."; buttons Add Landform, Add Noise, Start the lesson; tooltip words
  "<port> input.", "<port> output.", "Optional.", "Takes one wire.", "Takes many wires.",
  "Takes Height and Mask wires too.", Connect to:, Connect from:; the eight kind sentences;
  chips Add next: and "Add next: <node>" (also the card menu Add next); the `why` sentences of
  `assets/guide/chains.json`.
- **Guide 2 lessons (new):** the lesson titles Build a terrain from scratch and How nodes work,
  their summaries, the 24 step titles of lesson 4 and the 12 step titles of lesson 5; the step
  button Do it for me; the hidden action `graph.connect_types` and its refusals; the condition
  kinds `edge_added` and `param_is`; the lesson target key `port`; the Welcome caption "Five
  lessons, about n min.".
- **Guide 2 node guide (new):** Node guide (was Node reference) and its help "What each node
  does and how to connect it."; "Find in the node guide"; the page headings What it does,
  Inputs, Outputs, Main settings, All settings, In a chain, Tips; "Comes after:", "Goes
  before:", "No common chain."; the port words; Open example and its hover text; "Node guide
  for <node>".

## Tests

Build the command-line tool first (the build steps of lesson 4 need it):

```sh
cargo build -p terrane-cli --no-default-features --features trial-nodes
```

UI scripts, tier A and tier B:

```sh
TERRANE_CLI=target/debug/terrane tests/ui/_harness/run.sh --tier both \
    tests/ui/tutorial_lesson4.jsonl tests/ui/tutorial_lesson5.jsonl \
    tests/ui/graph_hints.jsonl tests/ui/node_guide.jsonl
```

Kittests and unit tests:

```sh
cargo test -p terrane-app-core
cargo test -p terrane-panel-graph -p terrane-panel-shell -p terrane-panel-sidebar \
    -p terrane-panel-inspector
TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names
cargo xtask names --strict
cargo check -p terrane-app --features trial-nodes
```

Results on 2026-12-25:

| Check | Result |
|---|---|
| `tutorial_lesson4.jsonl`, tier A and tier B | passed |
| `tutorial_lesson5.jsonl`, tier A and tier B | passed |
| `graph_hints.jsonl`, tier A and tier B | passed |
| `node_guide.jsonl`, tier A and tier B | passed |
| `terrane-app-core` | 250 passed |
| `terrane-panel-graph` (with `graph_hints`, 9 tests) | all passed |
| `terrane-panel-shell` (with `node_guide`, 5 tests) | all passed |
| `terrane-panel-sidebar` (with `tutorial_ui`) | all passed |
| `terrane-panel-inspector` (with `node_guide_button`) | all passed |
| names test (strict) and `cargo xtask names --strict` | ok |
| `cargo check -p terrane-app --features trial-nodes` | ok |

## Known limits

- Three steps that teach on a view (View the layers, Read a mask, Viewed node and Output) do
  not go to the next step when that node is already viewed. Click Skip step, or view another
  node first.
- Lesson 4 has 24 steps. It can be split after step 13 if it is too long (`design.md`, H).
- `assets/templates/src/templates.py make` moves some Output cards of the templates down by 20:
  Output got the input "Curves" after most template files were made. Those files stay as they are.
