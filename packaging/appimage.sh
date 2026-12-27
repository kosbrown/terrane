#!/usr/bin/env bash
# Terrane: AppImage from the tar.gz package (package D1; best effort, the tar.gz is the
# guaranteed package, plan decision 12).
#
#   packaging/appimage.sh <terrane-...-linux-x86_64.tar.gz | package folder> [out dir]
#
# Builds an AppDir (AppRun, menu entry, icon, usr/bin, usr/assets, licences) and, when
# `appimagetool` is on PATH or named by $APPIMAGETOOL, turns it into
# <out dir>/Terrane-<version>-<arch>.AppImage. Without appimagetool it stops after the AppDir
# and says so (exit 3). appimagetool needs FUSE to run itself; without FUSE set
# APPIMAGE_EXTRACT_AND_RUN=1. appimagetool downloads the AppImage runtime (the part that starts
# the image) unless $APPIMAGE_RUNTIME names a runtime file.
#
# The AppImage starts the app. To run the command-line tool from it, give `terrane` as the
# first argument (`./Terrane-....AppImage terrane eval ...`) or start it through a link named
# `terrane`.
set -euo pipefail

usage() { echo "usage: $0 <package .tar.gz or folder> [out dir]" >&2; exit 2; }
[ $# -ge 1 ] && [ $# -le 2 ] || usage
input=$1
out=$(mkdir -p "${2:-.}" && cd "${2:-.}" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# 1. The package folder.
if [ -d "$input" ]; then
    pkg=$(cd "$input" && pwd)
else
    tar -xzf "$input" -C "$work"
    pkg=$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'terrane-*' | head -n 1)
fi
[ -x "$pkg/bin/terrane-app" ] || { echo "appimage: $input holds no Terrane package" >&2; exit 2; }
name=$(basename "$pkg")                      # terrane-<version>-linux-<arch>
version=${name#terrane-}; version=${version%-linux-*}
arch=${name##*-linux-}

# 2. The AppDir.
appdir="$out/Terrane.AppDir"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share"
cp -a "$pkg/bin/terrane" "$pkg/bin/terrane-app" "$appdir/usr/bin/"
cp -a "$pkg/assets" "$appdir/usr/assets"
cp -a "$pkg/share/." "$appdir/usr/share/"
cp -a "$pkg/licenses" "$pkg/LICENSE" "$pkg/THIRD-PARTY.md" "$pkg/README.md" "$appdir/usr/share/"
cp "$pkg/share/applications/terrane.desktop" "$appdir/terrane.desktop"
cp "$pkg/share/icons/hicolor/scalable/apps/terrane.svg" "$appdir/terrane.svg"
ln -sf terrane.svg "$appdir/.DirIcon"
cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
# Terrane AppRun: the app by default; the command-line tool when the first argument is
# `terrane` or the AppImage is started through a link named `terrane`.
here=$(dirname "$(readlink -f "$0")")
export TERRANE_ASSETS="$here/usr/assets"
if [ "${1:-}" = "terrane" ]; then
    shift
    exec "$here/usr/bin/terrane" "$@"
fi
case "$(basename "${ARGV0:-$0}")" in
    terrane) exec "$here/usr/bin/terrane" "$@" ;;
esac
exec "$here/usr/bin/terrane-app" "$@"
EOF
chmod 755 "$appdir/AppRun"
echo "appimage: AppDir ready: $appdir"

# 3. The AppImage.
tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
if [ -z "$tool" ]; then
    echo "appimage: appimagetool not found (set APPIMAGETOOL or put it on PATH); stopped after the AppDir" >&2
    exit 3
fi
image="$out/Terrane-$version-$arch.AppImage"
args=(--no-appstream)
[ -z "${APPIMAGE_RUNTIME:-}" ] || args+=(--runtime-file "$APPIMAGE_RUNTIME")
ARCH=$arch "$tool" "${args[@]}" "$appdir" "$image"
echo "appimage: $image"
