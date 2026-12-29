# Version numbers and releases

A version has three numbers, `x.y.z`, for example 1.1.3.

| Number | Goes up when | Example |
|---|---|---|
| `x` | The base program changes | 1.1.14 -> 2.1.14 |
| `y` | A bigger function comes | 1.1.14 -> 1.2.14 |
| `z` | A small update comes: a repair, a small addition, a change | 1.2.14 -> 1.2.15 |

**The last number never goes back to 0.** A bigger update raises `y` and keeps `z`. So the last
number counts all small updates of the program.

The update check compares the numbers from left to right, so this rule needs no change in it.

## How a release is made

1. In the pull request of the version, change the heading "Unreleased" of `CHANGELOG.md` to
   `## <version> - <date>`, and run `packaging/set-version.sh <version>`. A test in xtask fails
   when the files do not agree.
2. Merge the pull request, and run the full checks on `main`.
3. The owner makes the tag `v<version>` on `main`. The workflow `.github/workflows/release.yml`
   then builds the packages and makes the release, with the notes from `CHANGELOG.md`.
