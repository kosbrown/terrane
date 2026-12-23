#!/usr/bin/env bash
# Smoke test of `terrane gpu info | selftest | bench` on the software adapter (GP6).
#
#   tools/gpu-bench/smoke.sh [--bin PATH] [--out DIR] [--full]
#
# Runs the three commands on lavapipe (VK_ICD_FILENAMES is set to it when unset) with
# --gpu-allow-software and a private GPU store, then checks:
#   1. info, selftest and bench exit 0;
#   2. the report parses as JSON, names the adapter type (Software) and says in its first
#      field and in the first line of the Markdown file that it is not a speed measurement;
#   3. the store holds no benchmark mark and no calibration (software is never stored);
#   4. without any Vulkan driver, info exits 0 with a clear message and bench exits 1.
# --full runs the whole benchmark (1K, 2K and 4K; slow on lavapipe) instead of --quick.
# The numbers of a software adapter are not a speed measurement: real ones come from the user's
# machine (docs/perf/gpu/README.md). Exit code 0 when every check passes.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
bin="$root/target-gpu/debug/terrane"
out=""
quick=--quick
while [ $# -gt 0 ]; do
    case "$1" in
        --bin) bin="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --full) quick=""; shift ;;
        -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
        *) echo "gpu-bench smoke: unknown argument $1" >&2; exit 2 ;;
    esac
done
[ -x "$bin" ] || { echo "gpu-bench smoke: no binary at $bin (build terrane-cli with the gpu feature)" >&2; exit 2; }
[ -n "$out" ] || out="$(mktemp -d)"
mkdir -p "$out"
. "$root/tools/lavapipe-icd.sh"
export VK_ICD_FILENAMES="${VK_ICD_FILENAMES:-$(lavapipe_icd_or_default)}"
export TERRANE_GPU_STORE="$out/store"
export LP_NUM_THREADS="${LP_NUM_THREADS:-2}"
fail=0
check() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fail=1; fi; }

code=0; "$bin" gpu info --gpu-allow-software > "$out/info.txt" || code=$?
check "info exits 0" "[ $code -eq 0 ]"
check "info names the chosen adapter" "grep -q '^chosen        #' '$out/info.txt'"
code=0; "$bin" gpu selftest --gpu-allow-software > "$out/selftest.txt" || code=$?
check "selftest exits 0" "[ $code -eq 0 ]"
code=0; "$bin" gpu bench --gpu-allow-software $quick --out "$out/report" > "$out/bench.txt" || code=$?
check "bench exits 0" "[ $code -eq 0 ]"
json="$out/report/terrane-gpu-report.json"
md="$out/report/terrane-gpu-report.md"
check "report parses as JSON and names the adapter type" \
    "python3 -I -c 'import json,sys; r=json.load(open(sys.argv[1])); assert r[\"adapter\"][\"kind\"]==\"Software\"; assert not r[\"speed_measurement\"]; assert r[\"notice\"].startswith(\"Software adapter: these numbers are not a speed measurement\")' '$json'"
check "Markdown first line says: not a speed measurement" \
    "head -n 1 '$md' | grep -q '^Software adapter: these numbers are not a speed measurement'"
check "no benchmark mark and no calibration stored" \
    "python3 -I -c 'import json,sys,glob; rs=[json.load(open(f)) for f in glob.glob(sys.argv[1]+\"/*.json\")]; assert rs and all(r.get(\"bench_report\") is None and r.get(\"calibration\") is None for r in rs)' '$out/store'"

no_icd=/nonexistent/terrane-no-icd.json
code=0; VK_ICD_FILENAMES=$no_icd "$bin" gpu info > "$out/info-none.txt" || code=$?
check "info without a driver exits 0" "[ $code -eq 0 ]"
check "info without a driver prints a message" "grep -q 'No usable GPU' '$out/info-none.txt'"
code=0; VK_ICD_FILENAMES=$no_icd "$bin" gpu bench --out "$out/none" 2> "$out/bench-none.txt" || code=$?
check "bench without a driver exits 1" "[ $code -eq 1 ]"

echo "artefacts: $out"
exit $fail
