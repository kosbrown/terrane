#!/usr/bin/env bash
# UI tests of the app shell (plan 2.8, 9; owner A0).
#
#   tools/ui-test.sh [--tier a|b|all] [--out DIR] [--release]
#
# Tier A (no X server): the unit and kittest tests of terrane-app-core and terrane-app (the
# kittest host has its own lavapipe device).
# Tier B (xvfb-run): the real window on lavapipe/llvmpipe.
#   1. window: --screenshot and --dump-ui; the dump must hold the Main-screen labels, every
#      pane, AccessKit labels, and a viewport image;
#   2. offscreen (kittest host): the same dump; its viewport image must have the same size and
#      checksum as the window's (the same offscreen texture in both hosts);
#   3. after a simulated loss of the window's device the program starts again with the work, exit 0;
#   4. without any Vulkan driver the window starts on GL and compute is off (CPU);
#   5. the software frame time of the 150k-triangle scene at 800 x 500 (printed, not gated).
# Exit code 0 when every check passes. Artefacts go to --out (default: a temporary folder).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tier=all
out=""
profile=dev
while [ $# -gt 0 ]; do
    case "$1" in
        --tier) tier="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --release) profile=release; shift ;;
        -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
        *) echo "ui-test: unknown argument $1" >&2; exit 2 ;;
    esac
done
[ -n "$out" ] || out="$(mktemp -d -t terrane-ui-test.XXXXXX)"
mkdir -p "$out"
fail=0
check() { # name, command...
    local name="$1"; shift
    if "$@"; then echo "ui-test: ok   $name"; else echo "ui-test: FAIL $name" >&2; fail=1; fi
}

cargo_flags=(-p terrane-app --features trial-nodes)
[ "$profile" = release ] && cargo_flags+=(--release)

if [ "$tier" = a ] || [ "$tier" = all ]; then
    check "tier A: terrane-app-core tests" \
        "$root/tools/agent-env.sh" A0 headless -- cargo test -p terrane-app-core --lib -- core:: ctx:: panel:: file_browser::
    check "tier A: terrane-app tests (kittest host, own lavapipe device)" \
        "$root/tools/agent-env.sh" A0 app -- cargo test "${cargo_flags[@]}"
fi

if [ "$tier" = b ] || [ "$tier" = all ]; then
    "$root/tools/agent-env.sh" A0 app -- cargo build "${cargo_flags[@]}"
    bin="$root/target-app/$( [ "$profile" = release ] && echo release || echo debug )/terrane-app"
    . "$root/tools/lavapipe-icd.sh"
    export VK_ICD_FILENAMES="${VK_ICD_FILENAMES:-$(lavapipe_icd_or_default)}"
    export LP_NUM_THREADS="${LP_NUM_THREADS:-2}"
    xvfb=(xvfb-run -a -s "-screen 0 1920x1200x24 -noreset")

    check "window: screenshot and UI dump" \
        "${xvfb[@]}" "$bin" --screenshot "$out/window.png" --dump-ui "$out/window.json"
    check "offscreen: screenshot and UI dump" \
        "$bin" --offscreen --screenshot "$out/offscreen.png" --dump-ui "$out/offscreen.json"
    check "dumps: labels, panes, AccessKit, same viewport texture in both hosts" \
        python3 -I - "$out/window.json" "$out/offscreen.json" "$out/window.png" "$out/offscreen.png" <<'EOF'
import json, os, sys
w, o = (json.load(open(p)) for p in sys.argv[1:3])
ok = True
def need(cond, msg):
    global ok
    if not cond:
        print("  missing:", msg); ok = False
for name, d in (("window", w), ("offscreen", o)):
    labels = {h["label"] for h in d["hit"]}
    for l in ["File", "Edit", "View", "Graph", "Terrain", "Build", "Window", "Help", "Node",
              "Navigate", "Move", "Path", "Paint", "Region", "Stack", "Nodes", "Templates", "Colors"]:
        need(l in labels, f"{name}: label {l}")
    panes = {h.get("pane") for h in d["hit"] if h["role"] == "pane"}
    for p in ["menubar", "toolbar", "sidebar", "viewport", "editor", "inspector", "statusbar"]:
        need(p in panes, f"{name}: pane {p}")
    ak = {n["label"] for n in d["accesskit"]}
    need(len(ak) >= 10 and "Build" in ak, f"{name}: AccessKit labels ({len(ak)})")
    need("checksum" in d.get("viewport", {}), f"{name}: viewport image {d.get('viewport')}")
need(w["host"]["kind"] == "Window" and o["host"]["kind"] == "Kittest", "host kinds")
need(w["viewport"].get("size") == o["viewport"].get("size"), f"viewport sizes {w['viewport']} {o['viewport']}")
need(w["viewport"].get("checksum") == o["viewport"].get("checksum"), "viewport checksums differ")
for p in sys.argv[3:]:
    need(os.path.getsize(p) > 10000, f"screenshot {p}")
print("  window renderer:", w["renderer"], "| viewport:", w["viewport"])
sys.exit(0 if ok else 1)
EOF

    rm -rf "$out/state"
    check "device loss in the window: Terrane starts again, no crash" \
        env XDG_STATE_HOME="$out/state" "${xvfb[@]}" "$bin" --simulate-device-loss 2:paint --frames 6 \
            --screenshot "$out/lost.png" --dump-ui "$out/lost.json"
    check "dump after the restart" python3 -I - "$out/lost.json" "$out/state" <<'EOF'
import json, os, sys
d = json.load(open(sys.argv[1]))
toasts = [h["label"] for h in d["hit"] if h["role"] == "toast"]
crash = os.path.exists(os.path.join(sys.argv[2], "terrane/logs/crash.log"))
ok = d["device_lost"] is None and "checksum" in d["viewport"] and not crash \
    and "The graphics card was reset. Terrane started again with your work." in toasts
print("  toasts:", toasts, "| crash file:", crash)
sys.exit(0 if ok else 1)
EOF

    check "no Vulkan driver: window on GL, compute off" \
        env VK_ICD_FILENAMES=/nonexistent.json VK_DRIVER_FILES=/nonexistent.json \
            "${xvfb[@]}" "$bin" --dump-ui "$out/novk.json"
    check "no-Vulkan dump" python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
print("  renderer:", d["renderer"], "| compute:", d["compute"])
sys.exit(0 if d["compute"] == "CPU" and "checksum" in d["viewport"] else 1)' "$out/novk.json"

    echo "ui-test: software frame time (150k triangles, 800 x 500, $profile build):"
    echo -n "  window:    "; "${xvfb[@]}" "$bin" --measure-frame-time 2>/dev/null || fail=1
    echo -n "  offscreen: "; "$bin" --offscreen --measure-frame-time 2>/dev/null || fail=1
fi

echo "ui-test: artefacts in $out"
exit $fail
