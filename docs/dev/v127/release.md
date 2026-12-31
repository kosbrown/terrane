# Release of 1.2.7: what is ready, and what to remove

## 1. Ready

| Part | State |
|---|---|
| Version number | 1.2.7 in `Cargo.toml`, `Cargo.lock`, the Blender add-on and the file names in `README.md` (`packaging/set-version.sh 1.2.7` changes nothing more) |
| Metainfo | The repository has no metainfo file. `packaging/terrane.desktop` has no version number |
| Changelog | `CHANGELOG.md`, section 1.2.7, with places by hand |
| Words | `approve.md`: approved on 2026-12-31, but for the texts in its part "Texts that wait for your answer" |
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
| `resources.settlements.png` | new. Make it again if the tuning changes the places |
| `trade_routes.png` (page Road Network) | new. Make it again if the tuning changes the places |
| `color.water_tint.png` | changed: new water colors |

Pictures of the templates, in `assets/templates`: new are `first-village.png` and `volcano-island.png`.
Changed are `imported-heightmap.png`, `island-and-coast.png`, `island-with-climate.png` and
`river-valley.png` (new water colors).

## 3. Remove on the day of the release

`README.md` takes its picture of the years from gh-pages now, so no page outside `docs/dev/v127` needs these
files.

Remove these pictures:

- `docs/dev/v127/p3-step2/`: `curves`, `maps`, `values` (.webp)
- `docs/dev/v127/p3-step3/`: `curves`, `large`, `main-after`, `main-before`, `main-near`, `maps`,
  `my-places`, `values` (.webp)
- `docs/dev/v127/trial/`: all .webp files. These are the maps of the three trial worlds (`main-*`, `small-*`,
  `dry-*`) and the pictures of the packages (`p0-*` to `p6-*`)

This is about 10 MB. Git keeps the old files in its history.

**Keep the three .tspec files in `trial/`:** three tests of `terrane-nodes` read them (`water_trial.rs`,
`resource_map_trial.rs`, `settlements_trial.rs`). Keep the scripts and the .txt files until the owner has
approved the update: they make the pictures again. The source files name `words.md`, `PLAN.md`, `P4.md` and `P6.md` in
comments. Change these comments before you remove the pages.

## 4. On the day of the release

1. `CHANGELOG.md`: the date in place of "unreleased".
2. `README.md`: the roadmap line "in work" becomes "out now".
3. `docs/names.md`: "proposed" becomes "approved" for all rows that the owner approves.
