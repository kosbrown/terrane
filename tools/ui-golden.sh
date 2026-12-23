#!/usr/bin/env bash
# End-to-end UI suite and its goldens (Q3; plan 9 "UI tier A / tier B").
#
#   tools/ui-golden.sh [--tier a|b|both] [--repeat N] [--bless] [--release] [--out DIR] [SCRIPT.jsonl...]
#
# Runs the scripts through tests/ui/_harness/run.sh (tier A offscreen on lavapipe, tier B the
# window under xvfb-run) N times in a row (default 3) and passes only when every pass passes.
# Without scripts it runs the end-to-end suite: tests/ui/new_template.jsonl and
# tests/ui/e2e_*.jsonl (new from template, edit and undo/redo, save and reopen, paint, path and
# route, build and export from the Build tab).
#
# A failed golden leaves <name>.actual.png next to the run's artefacts; this tool then writes
# <name>.review.png (golden | actual | changed pixels in red) beside it, to LOOK at.
#
# --bless runs one pass with TERRANE_BLESS=1 (golden conditions write their goldens), records the
# Mesa and LLVM versions the goldens were made with in tests/ui/golden/MESA.txt, and writes a
# review sheet for every golden that differs from git HEAD (old | new | changed pixels) to
# OUT/bless-review/. Look at every sheet before committing the goldens.
#
# The Build tab needs the terrane command: TERRANE_CLI, else target/release/terrane, else it is
# built once (headless, release). Artefacts go to --out (default: a temporary folder).
# Exit 0 when every pass passes.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tier=both
repeat=3
bless=0
release=()
out=""
scripts=()
while [ $# -gt 0 ]; do
    case "$1" in
        --tier) tier="$2"; shift 2 ;;
        --repeat) repeat="$2"; shift 2 ;;
        --bless) bless=1; shift ;;
        --release) release=(--release); shift ;;
        --out) out="$2"; shift 2 ;;
        -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
        -*) echo "ui-golden: unknown argument $1" >&2; exit 2 ;;
        *) scripts+=("$1"); shift ;;
    esac
done
case "$repeat" in ''|*[!0-9]*|0) echo "ui-golden: --repeat needs a whole number of 1 or more" >&2; exit 2 ;; esac
[ -n "$out" ] || out="$(mktemp -d -t terrane-ui-golden.XXXXXX)"
mkdir -p "$out"
if [ ${#scripts[@]} -eq 0 ]; then
    scripts=("$root/tests/ui/new_template.jsonl")
    while IFS= read -r f; do scripts+=("$f"); done < <(find "$root/tests/ui" -maxdepth 1 -name 'e2e_*.jsonl' | sort)
fi
export TERRANE_PACKAGE="${TERRANE_PACKAGE:-Q3}"

# terrane_cli: the path of the terrane command for the Build tab (built when there is none).
terrane_cli() {
    if [ -n "${TERRANE_CLI:-}" ]; then echo "$TERRANE_CLI"; return; fi
    local cli="$root/target/release/terrane"
    if [ ! -x "$cli" ]; then
        "$root/tools/agent-env.sh" "$TERRANE_PACKAGE" headless -- \
            cargo build --release -p terrane-cli --no-default-features >&2
    fi
    echo "$cli"
}

# mesa_version: the Mesa and LLVM packages the software renderer comes from.
mesa_version() {
    dpkg-query -W -f '${Package} ${Version}\n' mesa-vulkan-drivers libgl1-mesa-dri 'libllvm*' 2>/dev/null |
        grep -v '^libllvm.* $' || echo "unknown (no dpkg)"
}

# review_sheet OLD NEW SHEET: OLD | NEW | the pixels that differ (red), labelled.
review_sheet() {
    local old="$1" new="$2" sheet="$3" diff
    diff="$(mktemp --suffix .png)"
    compare -metric AE -fuzz 5% "$old" "$new" -highlight-color red -lowlight-color white "$diff" 2>/dev/null || true
    montage -label "golden / before" "$old" -label "actual / after" "$new" -label "changed pixels" "$diff" \
        -geometry +6+6 -tile 3x -background white -pointsize 14 "$sheet"
    rm -f "$diff"
}

# review_failures DIR: a review sheet for every failed golden of a pass (from the run logs).
review_failures() {
    local log golden actual
    while IFS= read -r log; do
        sed -n 's/.*differ from \(.*\.png\) by more than.*image: \(.*\.actual\.png\)).*/\1|\2/p' "$log" |
            while IFS='|' read -r golden actual; do
                [ -f "$golden" ] && [ -f "$actual" ] || continue
                review_sheet "$golden" "$actual" "${actual%.actual.png}.review.png"
                echo "ui-golden: review ${actual%.actual.png}.review.png" >&2
            done
    done < <(find "$1" -name log.txt)
}

# review_blessed DIR: a review sheet for every golden that differs from git HEAD.
review_blessed() {
    local dir="$1" f old sheet
    mkdir -p "$dir"
    while IFS= read -r f; do
        sheet="$dir/$(echo "$f" | tr / _)"
        if git -C "$root" cat-file -e "HEAD:$f" 2>/dev/null; then
            old="$sheet.old.png"
            git -C "$root" show "HEAD:$f" >"$old"
            review_sheet "$old" "$root/$f" "$sheet"
            rm -f "$old"
        else # a new golden: nothing to compare with, look at it alone
            cp "$root/$f" "$sheet"
        fi
    done < <(git -C "$root" status --porcelain --untracked-files=all -- tests/ui/golden | sed -n 's/^.. \(.*\.png\)$/\1/p')
    echo "ui-golden: look at every sheet in $dir before committing the goldens"
}

TERRANE_CLI="$(terrane_cli)"
export TERRANE_CLI
fail=0
if [ "$bless" = 1 ]; then
    TERRANE_BLESS=1 "$root/tests/ui/_harness/run.sh" --tier "$tier" --out "$out/bless" "${release[@]}" "${scripts[@]}" || fail=1
    { echo "# Software renderer the UI goldens were recorded with (tools/ui-golden.sh --bless)."; mesa_version; } \
        >"$root/tests/ui/golden/MESA.txt"
    review_blessed "$out/bless-review"
    exit "$fail"
fi

for pass in $(seq 1 "$repeat"); do
    echo "ui-golden: pass $pass of $repeat"
    if ! "$root/tests/ui/_harness/run.sh" --tier "$tier" --out "$out/pass-$pass" "${release[@]}" "${scripts[@]}"; then
        review_failures "$out/pass-$pass"
        echo "ui-golden: pass $pass failed; artefacts in $out/pass-$pass" >&2
        fail=1
        break
    fi
done
[ "$fail" = 0 ] && echo "ui-golden: $repeat passes in a row passed; artefacts in $out"
exit "$fail"
