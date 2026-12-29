# Node pages and the tour of all nodes

## The page of a node

The texts of a page are in `docs/nodes/<pack>.md`, in the section of the node, between
`<!-- guide-page -->` and `<!-- /guide-page -->`. Each line is one text with a key in front. The
list of the keys is at the top of `crates/terrane-app-core/src/guide/page_text.rs`. The tests
of `guide::pages` read all blocks. They name each unknown id, each missing text and each
sentence that is too long.

One widget draws the page: `guide_page.rs` in the sidebar crate. The Node guide and the card of
the tour use it. "Try" sets a value, and "Use default" takes it back. Each of them is one undo
step.

## The tour

| File | Content |
|---|---|
| `assets/tour/all-nodes.terrane` | The project: one example of each node type, with a note |
| `assets/tour/all-nodes.tour.json` | The order: 13 chapters, and the rules for the view |
| `crates/terrane-app-core/src/guide/tour.rs` | The order, the search, the place of the user |
| `crates/panels/terrane-panel-sidebar/src/tour_card.rs` | The card of a step |

The rules for the view:

- `show`: the output that the view shows. Without an entry it is the main output.
- `try_show`: the output that the view shows after a "Try" of the page, when that value does not
  change the output of `show`. "Use default" and a new visit of the step show `show` again.
- `ground`: the node whose height is below the lines of a Path. Without an entry it is the
  height that comes into the node.
- `closer`: the place for "Go closer": metres east, metres north, height, and how much ground
  the view shows. North is up: a row of a picture counts from the north edge.
- A height has no color from another node, because that color would hide the change.

## Add a node type

1. Write its `guide-page` block in the docs of its pack.
2. Add the node to `all-nodes.terrane`, in the frame of its chapter, and give it a note.
3. Add its type id to a chapter in `all-nodes.tour.json`.

These tests name what is missing:

```sh
cargo test -p terrane-app-core guide
cargo test -p terrane-app-core --test tour_project
cargo test -p terrane-app-core --test tour_project -- --ignored --nocapture
```

The last one runs each node at the size of the preview and prints what each "Try" changes.
