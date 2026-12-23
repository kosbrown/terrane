#!/usr/bin/env bash
# Terrane agent environment (E0a; plan 2.1 "Rules for parallel agents").
#
# Two ways to use it:
#   source tools/agent-env.sh <package> [headless|app|gpu]      # sets the environment in this shell
#   tools/agent-env.sh <package> [headless|app|gpu] -- <cmd...>  # runs one command in that environment
#
# Kinds of target directory:
#   headless  crates without wgpu (core, color, testkit, light, packs, nodes, ui-kit, app-core,
#             panels, cli --no-default-features, xtask). Default.
#             TERRANE_TARGET_MODE=shared (default): one shared target/ for all agents in this
#             checkout (cargo's own build lock serialises builds).
#             TERRANE_TARGET_MODE=per-package: target-agents/<package>/ (plan 2.1: own target per
#             agent; at most 8 exist at once; delete it when the package is merged).
#   app       target-app/: terrane-view, terrane-app and anything with eframe/kittest.
#             Taken by one agent at a time through the lock file target-app.lock.
#   gpu       target-gpu/: -p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu and the
#             full CLI build (feature gpu). Lock file target-gpu.lock.
#
# Exported: CARGO_TARGET_DIR, CARGO_BUILD_JOBS (TERRANE_JOBS, default 3), TERRANE_PACKAGE,
# TERRANE_TARGET_KIND, TERRANE_LOCK (app/gpu only), LP_NUM_THREADS=2, and for app/gpu, when no
# VK_ICD_FILENAMES is set and lavapipe is installed, VK_ICD_FILENAMES=<lavapipe icd>
# (tools/lavapipe-icd.sh finds it under its Debian or Fedora name).
# Defined when sourced: tcargo (cargo under the lock of the target kind).
# The lock wait is TERRANE_LOCK_WAIT seconds (default 3600); 0 means fail at once.

# lavapipe_icd: the lavapipe ICD file under its Debian or Fedora name.
. "$(dirname "${BASH_SOURCE[0]}")/lavapipe-icd.sh"

_terrane_usage() {
    echo "usage: source tools/agent-env.sh <package> [headless|app|gpu]" >&2
    echo "       tools/agent-env.sh <package> [headless|app|gpu] -- <command...>" >&2
}

_terrane_setup() {
    local pkg="$1" kind="${2:-headless}"
    if [ -z "$pkg" ]; then _terrane_usage; return 2; fi
    case "$pkg" in *[!A-Za-z0-9_.-]*) echo "agent-env: bad package id '$pkg'" >&2; return 2;; esac
    local here root
    here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    root="$(cd "$here/.." && pwd)"
    export TERRANE_ROOT="$root"
    export TERRANE_PACKAGE="$pkg"
    export TERRANE_TARGET_KIND="$kind"
    export CARGO_BUILD_JOBS="${TERRANE_JOBS:-3}"
    export LP_NUM_THREADS="${LP_NUM_THREADS:-2}"
    unset TERRANE_LOCK
    case "$kind" in
        headless)
            if [ "${TERRANE_TARGET_MODE:-shared}" = "per-package" ]; then
                local n
                n=$(find "$root/target-agents" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | grep -vc "/$pkg\$" || true)
                if [ ! -d "$root/target-agents/$pkg" ] && [ "${n:-0}" -ge 8 ]; then
                    echo "agent-env: 8 agent targets exist already (plan 2.1 limit); delete merged ones first" >&2
                    return 3
                fi
                export CARGO_TARGET_DIR="$root/target-agents/$pkg"
            else
                export CARGO_TARGET_DIR="$root/target"
            fi
            ;;
        app|gpu)
            export CARGO_TARGET_DIR="$root/target-$kind"
            export TERRANE_LOCK="$root/target-$kind.lock"
            local icd
            if [ -z "${VK_ICD_FILENAMES:-}" ] && icd="$(lavapipe_icd)"; then
                export VK_ICD_FILENAMES="$icd"
            fi
            ;;
        *) echo "agent-env: unknown kind '$kind' (headless|app|gpu)" >&2; return 2;;
    esac
    return 0
}

# cargo under the lock of the current target kind (no lock for headless).
tcargo() {
    if [ -n "${TERRANE_LOCK:-}" ]; then
        flock -w "${TERRANE_LOCK_WAIT:-3600}" "$TERRANE_LOCK" cargo "$@"
    else
        cargo "$@"
    fi
}

if [ "${BASH_SOURCE[0]}" != "$0" ]; then
    # sourced
    _terrane_setup "$@" || return $?
    echo "agent-env: package=$TERRANE_PACKAGE kind=$TERRANE_TARGET_KIND CARGO_TARGET_DIR=$CARGO_TARGET_DIR jobs=$CARGO_BUILD_JOBS${TERRANE_LOCK:+ lock=$TERRANE_LOCK}" >&2
else
    # executed: <package> [kind] -- <cmd...>
    set -u
    pkg="${1:-}"; shift || true
    kind=headless
    if [ $# -gt 0 ] && [ "$1" != "--" ]; then kind="$1"; shift; fi
    if [ $# -gt 0 ] && [ "$1" = "--" ]; then shift; fi
    if [ $# -eq 0 ]; then _terrane_usage; exit 2; fi
    _terrane_setup "$pkg" "$kind" || exit $?
    if [ -n "${TERRANE_LOCK:-}" ]; then
        exec flock -w "${TERRANE_LOCK_WAIT:-3600}" "$TERRANE_LOCK" "$@"
    else
        exec "$@"
    fi
fi
