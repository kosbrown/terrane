#!/usr/bin/env bash
# Terrane: test the tar.gz in a clean environment (package D1, definition of done).
#
#   packaging/test-clean.sh <terrane-...-linux-x86_64.tar.gz> [work dir]
#
# Checks, each printed as "PASS name" or "FAIL name (reason)":
#   extract        the archive unpacks into an empty folder and holds both programs
#   libs           ldd of both programs lists only glibc, X11/Wayland and Vulkan loader libraries
#   install        install.sh links the programs and writes the menu entry (HOME in the work dir)
#   cli-lavapipe   `terrane gpu info` and `terrane build` of a template, env -i, lavapipe ICD
#   cli-no-vulkan  the same with no Vulkan driver and no Vulkan loader at all (CPU path)
#   cli-chroot     `terrane build` in a chroot that holds only the package and the libraries
#                  ldd lists (a container with nothing else installed)
#   app-lavapipe   the app under Xvfb runs packaging/smoke-app.jsonl (opens a template,
#                  two screenshots), env -i, lavapipe
#   app-no-vulkan  the same with no Vulkan driver and no loader
# "No Vulkan" hides the ICD folders under an empty tmpfs and the loader library behind
# /dev/null in a private mount namespace (unshare -m); it and the chroot need root and are
# skipped otherwise ("SKIP name"). Every program runs under `env -i` with a minimal PATH and
# HOME in the work folder. Exit status: the number of failed checks.
set -uo pipefail

[ $# -ge 1 ] && [ $# -le 2 ] || { echo "usage: $0 <package .tar.gz> [work dir]" >&2; exit 2; }
archive=$(readlink -f "$1")
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=${2:-$(mktemp -d -t terrane-clean.XXXXXX)}
mkdir -p "$work"
work=$(cd "$work" && pwd)
. "$here/../tools/lavapipe-icd.sh"
lavapipe=$(lavapipe_icd_or_default)

# Template and size of the CLI build: small, so the check takes seconds.
TEMPLATE=dune-field.terrane
BUILD_RES=512
SCREEN="-screen 0 1920x1200x24"
MIN_PATH=/usr/bin:/bin
failures=0

pass() { echo "PASS $1"; }
fail() { echo "FAIL $1 ($2)"; failures=$((failures + 1)); }
skip() { echo "SKIP $1 ($2)"; }

# A clean environment: nothing of the caller's environment but what is named.
clean_env() {
    env -i PATH="$MIN_PATH" HOME="$work/home" LANG=C.UTF-8 LP_NUM_THREADS=2 "$@"
}

# Runs "$@" with no Vulkan ICD and no Vulkan loader visible (private mount namespace).
without_vulkan() {
    local hide='for d in /usr/share/vulkan/icd.d /etc/vulkan/icd.d /usr/local/share/vulkan/icd.d; do
            [ -d "$d" ] && mount -t tmpfs none "$d"; done
        for f in /usr/lib/x86_64-linux-gnu/libvulkan.so* /usr/lib64/libvulkan.so* /usr/lib/libvulkan.so*; do
            [ -e "$f" ] && mount --bind /dev/null "$f"; done
        exec "$@"'
    unshare -m --propagation private sh -c "$hide" sh "$@"
}

check_extract() {
    mkdir -p "$work/pkg" "$work/home"
    if [ -n "$(ls -A "$work/pkg")" ]; then fail extract "$work/pkg is not empty"; return; fi
    tar -xzf "$archive" -C "$work/pkg" || { fail extract "tar failed"; return; }
    pkg=$(find "$work/pkg" -mindepth 1 -maxdepth 1 -type d | head -n 1)
    if [ -x "$pkg/bin/terrane" ] && [ -x "$pkg/bin/terrane-app" ] && [ -f "$pkg/assets/templates/$TEMPLATE" ]; then
        pass extract
    else
        fail extract "bin/terrane, bin/terrane-app or the template is missing"
    fi
}

check_libs() {
    local allowed='^(linux-vdso|ld-linux[-a-z0-9_]*|libc|libm|libpthread|libdl|librt|libutil|libgcc_s|libX11|libX11-xcb|libXcursor|libXrandr|libXi|libXext|libXrender|libXfixes|libXau|libXdmcp|libxcb[-a-z0-9]*|libxkbcommon(-x11)?|libwayland-(client|cursor|egl)|libvulkan)\.so'
    local bad="" b
    for b in terrane terrane-app; do
        echo "  ldd $b:"; ldd "$pkg/bin/$b" | sed 's/^/    /'
        bad+=$(ldd "$pkg/bin/$b" | awk '{print $1}' | xargs -n1 basename | grep -Ev "$allowed")
        ldd "$pkg/bin/$b" | grep -q "not found" && bad+=" (not found)"
    done
    [ -z "$bad" ] && pass libs || fail libs "not allowed: $bad"
}

check_install() {
    local home="$work/install-home"
    mkdir -p "$home"
    env -i PATH="$MIN_PATH" HOME="$home" sh "$pkg/install.sh" >/dev/null || { fail install "install.sh failed"; return; }
    if [ -x "$home/.local/bin/terrane" ] && grep -q "Exec=\"$pkg/bin/terrane-app\"" "$home/.local/share/applications/terrane.desktop"; then
        env -i PATH="$MIN_PATH" HOME="$home" sh "$pkg/install.sh" --uninstall >/dev/null
        [ ! -e "$home/.local/bin/terrane" ] && pass install || fail install "--uninstall left the link"
    else
        fail install "links or menu entry missing"
    fi
}

# cli_build <name> <runner...>: gpu info and a small build of the template.
cli_build() {
    local name=$1; shift
    local out="$work/$name"
    mkdir -p "$out"
    "$@" "$pkg/bin/terrane" gpu info > "$out/gpu-info.txt" 2>&1
    echo "  $name: gpu info: $(grep -i -m1 'chosen\|no usable' "$out/gpu-info.txt")"
    if "$@" "$pkg/bin/terrane" build "$pkg/assets/templates/$TEMPLATE" --res "$BUILD_RES" \
            --out "$out/build" > "$out/build.log" 2>&1 \
            && [ -n "$(find "$out/build" -name '*.png' | head -n 1)" ]; then
        pass "$name"
    else
        fail "$name" "terrane build failed, see $out/build.log"
    fi
}

check_cli_chroot() {
    local root="$work/chroot" lib
    mkdir -p "$root/opt" "$root/tmp" "$root/proc"
    cp -a "$pkg" "$root/opt/terrane"
    for lib in $(ldd "$pkg/bin/terrane" | grep -o '/[^ ]*'); do
        mkdir -p "$root$(dirname "$lib")"
        cp -L "$lib" "$root$lib"
    done
    echo "  chroot holds $(find "$root" -type f | wc -l) files; libraries: $(find "$root/lib" "$root/lib64" "$root/usr" -name '*.so*' 2>/dev/null | xargs -n1 basename | tr '\n' ' ')"
    if unshare -m -p --fork --propagation private sh -c '
            mount -t proc proc "$1/proc" && exec chroot "$1" /opt/terrane/bin/terrane build \
                "/opt/terrane/assets/templates/$2" --res "$3" --out /tmp/build' \
            sh "$root" "$TEMPLATE" "$BUILD_RES" > "$work/cli-chroot.log" 2>&1 \
            && [ -n "$(find "$root/tmp/build" -name '*.png' | head -n 1)" ]; then
        pass cli-chroot
    else
        fail cli-chroot "see $work/cli-chroot.log"
    fi
}

# app_smoke <name> <runner...>: the smoke script under Xvfb; both screenshots must exist.
app_smoke() {
    local name=$1; shift
    local out="$work/$name"
    mkdir -p "$out"
    "$@" TERRANE_SCRIPT_OUT="$out" xvfb-run -a -s "$SCREEN" "$pkg/bin/terrane-app" \
        --window-size 1600x1000 --config-dir "$out/config" --script "$here/smoke-app.jsonl" \
        --exit-after-script > "$out/app.log" 2>&1
    local code=$?
    if [ $code -eq 0 ] && [ -f "$out/welcome.png" ] && [ -f "$out/dune_field.png" ]; then
        pass "$name"
    else
        fail "$name" "exit $code, see $out/app.log: $(grep -m1 -i 'error\|panick' "$out/app.log")"
    fi
}

check_extract
[ -n "${pkg:-}" ] || exit 1
check_libs
check_install
cli_build cli-lavapipe clean_env VK_ICD_FILENAMES="$lavapipe"
app_smoke app-lavapipe clean_env VK_ICD_FILENAMES="$lavapipe"
if [ "$(id -u)" -eq 0 ] && command -v unshare >/dev/null; then
    cli_build cli-no-vulkan without_vulkan env -i PATH="$MIN_PATH" HOME="$work/home" LANG=C.UTF-8 LP_NUM_THREADS=2
    check_cli_chroot
    app_smoke app-no-vulkan without_vulkan env -i PATH="$MIN_PATH" HOME="$work/home" LANG=C.UTF-8 LP_NUM_THREADS=2
else
    skip cli-no-vulkan "needs root for unshare -m"
    skip cli-chroot "needs root for chroot"
    skip app-no-vulkan "needs root for unshare -m"
fi
echo "test-clean: $failures failed; artefacts in $work"
exit "$failures"
