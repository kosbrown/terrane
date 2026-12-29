#!/usr/bin/env bash
# Terrane: every file of a GitHub release, in one folder.
#
#   packaging/release.sh <version> <out dir>
#
# <version> is the tag without its "v": 1.1.0, or 1.1.0-rc.1 for a pre-release.
# .github/workflows/release.yml runs this when a tag is pushed; it also runs by hand.
#
# 1. Writes the version into the source files with packaging/set-version.sh. The tag decides the
#    version of the packages, also when the files still have another one.
#    THIS CAN CHANGE THE CHECKOUT: run it in a clean clone, not in your working copy.
# 2. Runs `cargo xtask package` and packaging/appimage.sh. appimagetool must be on PATH or named
#    by $APPIMAGETOOL.
# 3. Puts these into <out dir>, each with a .sha256 file next to it:
#      terrane-<version>-linux-x86_64.tar.gz
#      Terrane-<version>-x86_64.AppImage
#      terrane_live_link-<version>.zip
#
# TERRANE_RELEASE_NO_BUILD=1 packages the programs that are already in <target dir>/release.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 <version> <out dir>" >&2; exit 2; }
version=$1
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
semver='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$'
if ! [[ $version =~ $semver ]]; then
    echo "release: '$version' is not a version such as 1.1.0 or 1.1.0-rc.1" >&2
    exit 2
fi
mkdir -p "$2"
out=$(cd "$2" && pwd)
if [ -n "$(ls -A "$out")" ]; then
    echo "release: $out is not empty" >&2
    exit 2
fi
cd "$root"

# 1. The version.
packaging/set-version.sh "$version"
# The licence list of the package reads the source of every crate in Cargo.lock without a network
# (xtask/src/package/third_party.rs), also of crates that this build does not compile.
cargo fetch --locked

# 2. The packages.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
args=(--out "$work/package")
[ -z "${TERRANE_RELEASE_NO_BUILD:-}" ] || args+=(--no-build)
cargo xtask package "${args[@]}"
name="terrane-$version-linux-x86_64"
packaging/appimage.sh "$work/package/$name.tar.gz" "$work/appimage"

# 3. The release files.
cp "$work/package/$name.tar.gz" \
    "$work/package/$name/share/terrane/blender/terrane_live_link-$version.zip" \
    "$work/appimage/Terrane-$version-x86_64.AppImage" "$out/"
cd "$out"
for file in *; do
    sha256sum "$file" > "$file.sha256"
done
echo "release: files in $out"
ls -l "$out"
