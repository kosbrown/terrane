# Release of 1.2.7: what is ready, and what to remove

## 1. Ready

| Part | State |
|---|---|
| Version number | 1.2.7 in `Cargo.toml`, `Cargo.lock`, the Blender add-on and the file names in `README.md` (`packaging/set-version.sh 1.2.7` changes nothing more) |
| Metainfo | The repository has no metainfo file. `packaging/terrane.desktop` has no version number |
| Changelog | `CHANGELOG.md`, section 1.2.7, with places by hand |
| Words | `approve.md`: approved on 2026-12-31, with its last part, "New after the approval" (N1 to N27) |
| Node pages | `docs/nodes/resources.md` (new), `route.md`, `water.md`, `color.md`, `life.md`, `basic.md` |
| Tour | 111 nodes in 14 chapters. New chapter: Resources and settlements, with all four nodes |
| Lessons | 13: nine basic, four about maps |

## 2. Example pictures

New or changed since 1.1.7, in `docs/nodes/examples`:

| Picture | State |
|---|---|
| `resources.mineral_deposits.png` | new |
| `resources.natural_ways.png` | new |
| `resources.resource_map.png` | new |
| `resources.settlements.png` | new, with the last look of the places |
| `trade_routes.png` (page Road Network) | new. Make it again if the tuning changes the places |
| `color.water_tint.png` | changed: new water colors |

Pictures of the templates, in `assets/templates`: new are `first-village.png` and `volcano-island.png`.
Changed are `imported-heightmap.png`, `island-and-coast.png`, `island-with-climate.png` and
`river-valley.png` (new water colors).

## 3. Removed before the release

The 76 pictures (.webp) of `p3-step2/`, `p3-step3/` and `trial/` are removed. Git keeps them in its history
(last in commit `e24dfcab`). The three later pictures `trial/p4-boat-*.webp` are removed too.
`README.md` takes its picture of the years from gh-pages. The new picture was `village-years.webp` in
this folder (last in commit `6d20dde2`): put it on gh-pages as `readme/village-years.webp`.

**Keep the three .tspec files in `trial/`:** three tests of `terrane-nodes` read them (`water_trial.rs`,
`resource_map_trial.rs`, `settlements_trial.rs`). The scripts, the .txt files and the pages stay too: the
comments in the source files name the pages.

## 4. On the day of the release

1. `CHANGELOG.md`: the date in place of "unreleased".
2. `README.md`: the roadmap line "in work" becomes "out now".
