#!/usr/bin/env bash
# UI script harness (A2; plan 4 "Automation", plan 9 "UI tier A / tier B").
#
#   tests/ui/_harness/run.sh [--tier a|b|both] [--out DIR] [--release] [--self-test] [SCRIPT.jsonl...]
#
# Runs each JSON Lines script in
#   tier A: terrane-app --offscreen (kittest host with its own lavapipe device, no X server);
#   tier B: the real window under xvfb-run (llvmpipe/lavapipe).
# Scripts that build need the terrane command: TERRANE_CLI, else target/release/terrane (built
# once when it is missing).
# A script passes when the app's exit code equals the expected one: 0, or the number given on a
# line "# expect-exit: N" of the script. A script expected to fail must also leave failure.png
# (a PNG ImageMagick can read) and failure.json (the UI dump with the failure) behind.
# Each run gets TERRANE_UI_TIER=a|b (scripts name per-tier goldens with ${TERRANE_UI_TIER}); with
# TERRANE_BLESS=1 golden conditions write their goldens instead of comparing.
# Artefacts: OUT/<script>/<tier>/ (TERRANE_SCRIPT_OUT). Every run starts from fresh prefs,
# autosaves and recents: its own XDG_CONFIG_HOME, XDG_STATE_HOME and XDG_DATA_HOME under
# OUT/<script>/<tier>/xdg-*, so one script's first-run state (tutorial offer seen, favourites)
# never leaks into the next. Without scripts, every *.jsonl under tests/ui/ is run (this
# folder's samples included), except the second halves *.restart.jsonl.
#
# Two header lines change how a script runs:
#   # also-at: WxH            one more run of the script at that window size (tiers A and B), as
#                             "<script> @WxH", artefacts in OUT/<script>@WxH/<tier>/.
#   # restart-with: FILE      when the run passes, FILE (a path next to the script, named
#                             *.restart.jsonl) runs in a new app process with the same XDG
#                             folders, so it sees the prefs the first run saved (a restart).
#                             Artefacts in OUT/<script>/<tier>/restart/.
#
# --self-test additionally checks frame recording: --record-frames to a folder and to a FIFO,
# both encoded with ffmpeg, frame counts checked with ffprobe; and that two runs of
# fresh_prefs.jsonl in a row both see a first start.
#
# Exit 0 when every check passes.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
tier=both
out=""
profile=dev
self_test=0
scripts=()
while [ $# -gt 0 ]; do
    case "$1" in
        --tier) tier="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --release) profile=release; shift ;;
        --self-test) self_test=1; shift ;;
        -h|--help) sed -n '2,34p' "$0"; exit 0 ;;
        -*) echo "ui-harness: unknown argument $1" >&2; exit 2 ;;
        *) scripts+=("$1"); shift ;;
    esac
done
case "$tier" in a|b|both) ;; *) echo "ui-harness: --tier a, b or both" >&2; exit 2 ;; esac
[ -n "$out" ] || out="$(mktemp -d -t terrane-ui-scripts.XXXXXX)"
mkdir -p "$out"
# absolute: the app ignores a relative XDG folder and would use the prefs in the home folder
out="$(cd "$out" && pwd)"
if [ ${#scripts[@]} -eq 0 ]; then
    while IFS= read -r f; do scripts+=("$f"); done < <(find "$root/tests/ui" -name '*.jsonl' ! -name '*.restart.jsonl' | sort)
fi

cargo_flags=(-p terrane-app --features trial-nodes)
[ "$profile" = release ] && cargo_flags+=(--release)
"$root/tools/agent-env.sh" "${TERRANE_PACKAGE:-A2}" app -- cargo build "${cargo_flags[@]}" >&2
bin="$root/target-app/$( [ "$profile" = release ] && echo release || echo debug )/terrane-app"
# The Build tab starts the terrane command (scripts that build: e2e_build_export, region_build,
# variants_build, the tutorial lessons). The app looks for TERRANE_CLI, else a terrane next to
# terrane-app; target-app/ has none, so without TERRANE_CLI those scripts fail with "The terrane
# command was not found". Like tools/ui-golden.sh: TERRANE_CLI when set, else
# target/release/terrane, built once (headless, release) when it is missing.
if [ -z "${TERRANE_CLI:-}" ]; then
    TERRANE_CLI="$root/target/release/terrane"
    if [ ! -x "$TERRANE_CLI" ]; then
        "$root/tools/agent-env.sh" "${TERRANE_PACKAGE:-A2}" headless -- \
            cargo build --release -p terrane-cli --no-default-features >&2
    fi
fi
export TERRANE_CLI
echo "ui-harness: TERRANE_CLI=$TERRANE_CLI" >&2
. "$root/tools/lavapipe-icd.sh"
export VK_ICD_FILENAMES="${VK_ICD_FILENAMES:-$(lavapipe_icd_or_default)}"
export LP_NUM_THREADS="${LP_NUM_THREADS:-2}"
# the viewport's software triangle budget from a fixed frame time (A0's 32-37 ms on the reference
# machine) instead of a start-up measurement, so screenshots and goldens do not depend on speed
export TERRANE_SOFTWARE_FRAME_MS="${TERRANE_SOFTWARE_FRAME_MS:-35}"
# Help > Check for updates asks this folder, never GitHub (debug builds only; the check at start
# never runs under a script)
export TERRANE_UPDATE_SOURCE="$root/tests/fixtures/update"
# keep autosaves and prefs out of the user's folders (each run below gets its own; see fresh_xdg)
export XDG_STATE_HOME="$out/xdg-state" XDG_CONFIG_HOME="$out/xdg-config" XDG_DATA_HOME="$out/xdg-data"
# fresh_xdg DIR: the XDG folders of one run, empty (call in a function after `local -x` of the
# three variables, so they reach only that run).
fresh_xdg() {
    rm -rf "$1/xdg-state" "$1/xdg-config" "$1/xdg-data"
    XDG_STATE_HOME="$1/xdg-state" XDG_CONFIG_HOME="$1/xdg-config" XDG_DATA_HOME="$1/xdg-data"
}
xvfb=(xvfb-run -a -s "-screen 0 1920x1200x24")

fail=0
check() { # name, command...
    local name="$1"; shift
    if "$@"; then echo "ui-harness: ok   $name"; else echo "ui-harness: FAIL $name" >&2; fail=1; fi
}

# header S KEY: the value of the first line "# KEY: value" of script S (empty when none).
header() {
    sed -n "s/^#[[:space:]]*$2:[[:space:]]*\([^[:space:]]*\).*/\1/p" "$1" | head -n 1
}

# launch TIER SCRIPT DIR SIZE: one app process on the script; returns its exit code.
launch() {
    local t="$1" s="$2" dir="$3" size="$4"
    if [ "$t" = a ]; then
        TERRANE_UI_TIER=a TERRANE_SCRIPT_OUT="$dir" "$bin" --offscreen --window-size "$size" --script "$s" \
            --exit-after-script >"$dir/log.txt" 2>&1
    else
        TERRANE_UI_TIER=b TERRANE_SCRIPT_OUT="$dir" "${xvfb[@]}" "$bin" --window-size "$size" --script "$s" \
            --exit-after-script >"$dir/log.txt" 2>&1
    fi
}

# run_script TIER SCRIPT [SIZE]: run it (at SIZE, default 1600x1000) and compare the exit code
# with the expected one; then the restart half, if the script names one.
run_script() {
    local t="$1" s="$2" size="${3:-1600x1000}" name want got dir again
    name="$(basename "$s" .jsonl)"
    [ "$size" = 1600x1000 ] || name="$name@$size"
    want="$(sed -n 's/^#[[:space:]]*expect-exit:[[:space:]]*\([0-9]*\).*/\1/p' "$s" | head -n 1)"
    want="${want:-0}"
    dir="$out/$name/$t"
    rm -rf "$dir"; mkdir -p "$dir"
    local -x XDG_STATE_HOME XDG_CONFIG_HOME XDG_DATA_HOME
    fresh_xdg "$dir"
    set +e
    launch "$t" "$s" "$dir" "$size"
    got=$?
    set -e
    if [ "$got" != "$want" ]; then
        echo "ui-harness: $name (tier $t): exit $got, expected $want; log: $dir/log.txt" >&2
        tail -n 5 "$dir/log.txt" >&2
        return 1
    fi
    if [ "$want" != 0 ]; then
        [ -s "$dir/failure.png" ] || { echo "ui-harness: $name: no failure.png" >&2; return 1; }
        [ -s "$dir/failure.json" ] || { echo "ui-harness: $name: no failure.json" >&2; return 1; }
        if command -v identify >/dev/null; then identify "$dir/failure.png" >/dev/null || return 1; fi
        python3 - "$dir/failure.json" <<'PY' || return 1
import json, sys
d = json.load(open(sys.argv[1]))
f = d["script"]["failure"]
assert f["line"] > 0 and f["message"], f
assert len(d["hit"]) > 0, "UI dump without HitRegistry entries"
PY
    fi
    again="$(header "$s" restart-with)"
    if [ -n "$again" ]; then
        again="$(dirname "$s")/$again"
        [ -f "$again" ] || { echo "ui-harness: $name: no restart script $again" >&2; return 1; }
        mkdir -p "$dir/restart"
        set +e
        launch "$t" "$again" "$dir/restart" "$size"
        got=$?
        set -e
        if [ "$got" != 0 ]; then
            echo "ui-harness: $name (tier $t) after the restart: exit $got; log: $dir/restart/log.txt" >&2
            tail -n 5 "$dir/restart/log.txt" >&2
            return 1
        fi
    fi
}

for s in "${scripts[@]}"; do
    [ -f "$s" ] || { echo "ui-harness: no script $s" >&2; fail=1; continue; }
    n="$(basename "$s")"
    if [ "$tier" = a ] || [ "$tier" = both ]; then check "tier A: $n" run_script a "$s"; fi
    if [ "$tier" = b ] || [ "$tier" = both ]; then check "tier B: $n" run_script b "$s"; fi
    size="$(header "$s" also-at)"
    if [ -n "$size" ]; then
        if [ "$tier" = a ] || [ "$tier" = both ]; then check "tier A: $n @$size" run_script a "$s" "$size"; fi
        if [ "$tier" = b ] || [ "$tier" = both ]; then check "tier B: $n @$size" run_script b "$s" "$size"; fi
    fi
done

if [ "$self_test" = 1 ]; then
    sample="$root/tests/ui/_harness/sample_open_fixture.jsonl"
    rec_dir() { # tier: record into a folder, encode, count frames
        local t="$1" d="$out/record-$1"
        rm -rf "$d"; mkdir -p "$d"
        local -x XDG_STATE_HOME XDG_CONFIG_HOME XDG_DATA_HOME
        fresh_xdg "$d"
        if [ "$t" = a ]; then
            TERRANE_SCRIPT_OUT="$d/script" "$bin" --offscreen --script "$sample" --exit-after-script \
                --fixed-dt 0.04 --record-frames "$d/frames" >"$d/log.txt" 2>&1 || return 1
        else
            TERRANE_SCRIPT_OUT="$d/script" "${xvfb[@]}" "$bin" --window-size 1600x1000 --script "$sample" \
                --exit-after-script --fixed-dt 0.04 --record-frames "$d/frames" >"$d/log.txt" 2>&1 || return 1
        fi
        local n
        n="$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["frames"])' "$d/frames/recording.json")"
        [ "$n" -gt 10 ] || { echo "ui-harness: only $n frames recorded" >&2; return 1; }
        ffmpeg -hide_banner -loglevel error -y -framerate 25 -i "$d/frames/frame_%06d.png" \
            -c:v libx264 -pix_fmt yuv420p -vf "pad=ceil(iw/2)*2:ceil(ih/2)*2" "$d/video.mp4" || return 1
        local m
        m="$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames \
            -of csv=p=0 "$d/video.mp4")"
        echo "ui-harness: tier $t: $n frames recorded, $m frames in $d/video.mp4"
        [ "$m" = "$n" ]
    }
    rec_pipe() { # tier A into a FIFO read by ffmpeg
        local d="$out/record-pipe"
        rm -rf "$d"; mkdir -p "$d"
        local -x XDG_STATE_HOME XDG_CONFIG_HOME XDG_DATA_HOME
        fresh_xdg "$d"
        mkfifo "$d/frames.pipe"
        ffmpeg -hide_banner -loglevel error -y -f image2pipe -c:v png -framerate 25 -i "$d/frames.pipe" \
            -c:v libx264 -pix_fmt yuv420p "$d/video.mp4" &
        local ff=$!
        TERRANE_SCRIPT_OUT="$d/script" "$bin" --offscreen --script "$sample" --exit-after-script \
            --fixed-dt 0.04 --record-frames "$d/frames.pipe" >"$d/log.txt" 2>&1 || { kill "$ff" 2>/dev/null; return 1; }
        wait "$ff" || return 1
        local m
        m="$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames \
            -of csv=p=0 "$d/video.mp4")"
        echo "ui-harness: pipe: $m frames in $d/video.mp4"
        [ "$m" -gt 10 ]
    }
    fresh_twice() { # tier: fresh_prefs twice in a row; each run writes prefs in its own folder
        local t="$1" s="$root/tests/ui/_harness/fresh_prefs.jsonl" p
        run_script "$t" "$s" || return 1
        p="$out/fresh_prefs/$t/xdg-config/terrane/prefs.json"
        [ -s "$p" ] || { echo "ui-harness: the run wrote no $p" >&2; return 1; }
        grep -q '"offer_seen": *true' "$p" || { echo "ui-harness: $p: tutorial offer not answered" >&2; return 1; }
        [ ! -e "$out/xdg-config/terrane/prefs.json" ] || { echo "ui-harness: prefs in the shared folder" >&2; return 1; }
        run_script "$t" "$s"
    }
    if [ "$tier" = a ] || [ "$tier" = both ]; then
        check "tier A: every run starts with fresh prefs" fresh_twice a
        check "tier A: record to a folder, encode with ffmpeg" rec_dir a
        check "tier A: record to a pipe, encode with ffmpeg" rec_pipe
    fi
    if [ "$tier" = b ] || [ "$tier" = both ]; then
        check "tier B: every run starts with fresh prefs" fresh_twice b
        check "tier B: record to a folder, encode with ffmpeg" rec_dir b
    fi
fi

echo "ui-harness: artefacts in $out"
exit "$fail"
