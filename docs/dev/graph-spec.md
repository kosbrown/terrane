# The compact graph spec (`terrane spec`)

Owner: HL16. Code: `crates/terrane-core/src/project/spec.rs` (format, check, layout),
`crates/terrane-cli/src/cmd/spec.rs` (commands).

A graph spec is a short text form of a project's graph, made for scripts and for reading in a
diff: one line per node, one line per parameter, one line per link. `terrane nodes` prints the
registry (every type id, port and parameter) as JSON; the spec uses those ids.

## Commands

```text
terrane spec from <project.terrane> [--out FILE] [--positions]
terrane spec validate <file.tspec | ->
terrane spec make <file.tspec | -> --out <project.terrane> [--force]
```

- `from` writes the spec of a project (stdout, or `--out`). Parts a spec does not carry are
  listed on stderr (see "What a spec keeps"). `--positions` adds `at x y` to every node.
- `validate` checks the spec against the registry and prints each problem on stderr as
  `file:line: error|warning: message`, and one JSON object on stdout
  (`{"spec", "ok", "errors", "warnings", "problems": [{"line", "error", "msg"}]}`). Exit code 1
  if there is any error, else 0.
- `make` validates, then writes the project. Nodes without `at` are laid out in columns by
  depth: a node's column is one more than the deepest node feeding it, columns 260 units apart,
  nodes of a column 160 units apart and centred. An existing file is replaced only with
  `--force`. Without a `name` line the project is named after the output file.

`-` reads the spec from stdin.

## Format

```text
# Terrane graph spec (docs/dev/graph-spec.md)
terrane-spec 1
name "Valley"
world rect 0 0 16384 16384
world height 0 4096
world sea 0
world seed 0

mountains: basic.noise "Mountains"
  kind = ridged
  period = 5000.0
  amplitude = 1500.0
  seed = 7

tile_cut: compose.seamless_tile "Tile Cut"
  mode = best_cut
  border = 20.0

mountains.height -> tile_cut.height
```

| Line | Meaning |
|---|---|
| `terrane-spec 1` | Required first line: format and version. |
| `name "..."` | Project name (a JSON string). |
| `world rect X0 Y0 X1 Y1` | World rectangle in metres. Default 0 0 16384 16384. |
| `world height LO HI` | Height range in metres. Default 0 4096. |
| `world sea M` | Sea level in metres. Default 0. |
| `world seed N` | Document seed. Default 0. |
| `settings {...}` | Document settings, one JSON object on one line (written only when not empty). |
| `name: pack.type ["Label"]` | A node: its name in the spec, its type id, an optional label (JSON string). |
| `  id = value` | (indented) A parameter of the node above. |
| `  bypass` | (indented) The node is bypassed. |
| `  res N` | (indented) Per-node resolution override in pixels. |
| `  at X Y` | (indented) Position on the graph canvas. |
| `  note "text"` | (indented) The node's note (a JSON string; HL13). |
| `a.port -> b.port [slot N]` | A link from an output port to an input port. `slot` orders the wires of a variadic input (default 0). |

`#` starts a comment anywhere outside a quoted string. Blank lines are ignored. Node names use
letters, digits and `_` and do not start with a digit. Ports may contain dots (the mask input
of a maskable node is `fx.mask`): the node name ends at the first dot.

Only the parameters written are stored; the others take their defaults, as in the app.

### Values

| Kind | Written as |
|---|---|
| Float, Angle | `5000.0`, `45` |
| Int, Seed | `3`, `7` |
| Bool | `true`, `false` |
| Enum | the option id: `ridged` |
| Text, FilePath | a JSON string: `"cliffs.png"` (a plain word may go without quotes) |
| Vec2, Vec3, Color | a JSON array: `[0.5, 0.25, 1.0, 1.0]` (colours are linear RGBA) |
| Gradient, Curve1D, Transform2D/3D, Region, Paths, Paint, PaletteRef, List | the JSON of the value, as in the project file's `"v"` |

The kind comes from the registry. Where it is not known (a node type this program does not
have, or a stored value of another kind than the parameter's), the value names its kind:
`Angle(45.0)`, `Int(3)`, `Vec2([0.1,2.0])`. `terrane spec from` writes that form by itself where
needed. Floats are written so that they read back bit for bit.

## What a spec keeps

A project turned into a spec and back has an equal graph: the same nodes in the same order
(type, stored parameters, bypass, resolution override, label, note), the same links in the same order,
the same world, name and document settings. A test converts every fixture project under
`tests/fixtures/` this way (`cargo test -p terrane-cli --no-default-features --bin terrane spec`).

Not kept:

- Node ids: they are numbered 0, 1, 2 ... in spec order (the project's id order).
- Positions, unless `--positions` is given; `make` lays the graph out instead.
- Resources (painted strokes, imported files in `name.assets/`): a Paint parameter keeps its
  resource id, but the made project has no resources, so the paint is empty.
- Parts of a file this version does not understand (unknown keys, unreadable values); `from`
  warns about them.

Node names exist only in the spec. `from` derives them from the node's label, else its type's
label, else its type id: lower case, `_` between words, `n_` before a leading digit, `_2`, `_3`
... for repeats. So a spec written by `from`, made into a project and written again is the same
text.

## Checks of `validate`

Errors (the spec cannot be made):

- syntax: an unknown line, a missing first line, a node line without a type, an indented line
  without a node, a duplicate node name or parameter, a value that is not a number;
- an unknown node type;
- a parameter the node does not have (the message lists the node's parameters), or a value the
  parameter refuses (wrong kind, unknown option id, out of range);
- a link naming an unknown node, an output port the source node does not have or an input port
  the target node does not have (the message lists the ports), a second wire into the same input
  slot, a link that closes a loop.

Warnings (the project is made; the app shows the same issue on the node), from the app's graph
check: a required input not connected, several wires into a single input, a wire between kinds
that needs a Convert node.

Example:

```text
$ terrane spec validate valley.tspec
valley.tspec:21: error: node `tile_cut` (compose.seamless_tile) has no input port `heigth` (inputs: height, fx.mask)
{"errors":1,"ok":false,"problems":[{"error":true,"line":21,"msg":"..."}],"spec":"valley.tspec","warnings":0}
```
