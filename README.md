# Work notes for version 1.1.3
Never merge this branch. It is deleted after 1.1.3. Read a file with `git show origin/claude/v113-notes:<file>`, or add a worktree outside the checkout.

## Rules for each helper session
- The plan and its words are approved by the owner (words.json, plan.md section 12, plan-5-6.md, pages-approved.md). A NEW visible word is not: use none without approval; list it in your report with the exact text.
- Order of authority: plan-5-6.md for combine and image size, then plan.md.
- Work only on your branch, only in your area. Another session builds: the planner for missing nodes (app-core `wiring`), the line under the card, the combine node, the image size, terrane-panel-graph and terrane-panel-build. Do not change those.
- Small commits with explicit paths, never `git add -A`. Never commit target, target-app, target-gpu or lock files of tools. Push your branch often. No pull request, no merge, no tag, no push to main or to claude/v1.1.3. No model names in commits.
- docs/names.md, CHANGELOG.md and README.md: add only short rows at one place, because all branches meet there. Do not commit devlog.md changes that a tool makes.
- The repository is public: no e-mails, persons, host paths, or names of other terrain products. Clean room: never read code or docs of Hesiod, HighMap or soillib.
- Do not loosen a test. A changed golden needs a reason and a look at the picture. A time-limit test that fails under load: run it alone again.
- Code: pure rules in app-core or core without egui; panels only draw. Simple English comments that say why. Apple HIG: full keyboard use, visible focus, not by color alone, no extra dialog. One undo step for each action.
- Texts: short sentences, simple English.
## Machine
- New machine: `apt-get install -y mesa-vulkan-drivers vulkan-tools libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libgl1-mesa-dri libegl1 libxcursor1 libxi6 libxrandr2 xvfb xauth imagemagick`. The toolchain is pinned in rust-toolchain.toml.
- Build with CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0, one cargo command at a time, always `-p <crate>`; long ones in the background with a log. terrane-cli tests need `--features trial-nodes`.
- UI scripts: build `cargo build -p terrane-app --features trial-nodes` and the CLI, then `tests/ui/_harness/run.sh --tier a --out <absolute dir> <scripts>` (see tests/ui). Look at the pictures in dark and light.
- Do not run the full workspace test. Run the tests of the crates that you change, clippy with -D warnings, fmt, and `cargo xtask names`. The coordinator runs the full check.
## Report
At the end write REPORT.md text into your last chat message (not into the repository): commits, tests passed, failed, not run, deviations with reasons, new words, open points.
