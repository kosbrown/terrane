#!/usr/bin/env bash
# Terrane: every file of a GitHub release, in one folder.
#
#   packaging/release.sh <version> <out dir>
#
# <version> is the tag without its "v": 1.1.0, or 1.1.0-rc.1 for a pre-release.
# .github/workflows/release.yml runs this when a tag is pushed; it also runs by hand.
#
# 1. Writes the version into Cargo.toml, Cargo.lock, the Blender add-on and the file names in
#    README.md. The tag decides the version, so these files need no change before a tag.
#    THIS CHANGES THE CHECKOUT: run it in a clean clone, not in your working copy.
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
old=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[ -n "$old" ] || { echo "release: no version in [workspace.package] of Cargo.toml" >&2; exit 1; }
if [ "$old" != "$version" ]; then
    echo "release: Cargo.toml says $old; this build is $version"
    sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \".*\"$/version = \"$version\"/" Cargo.toml
    sed -i -E "s/(terrane-|Terrane-|terrane_live_link-)${old//./\\.}(-linux|-x86_64|\.zip)/\1$version\2/g" README.md
    # Updates the workspace members in Cargo.lock and leaves every dependency as it is.
    cargo metadata --format-version 1 >/dev/null
fi
numbers=${version%%-*}
addon=tools/blender-addon/terrane_live_link/__init__.py
sed -i -E "s/^( *\"version\": )\([0-9, ]+\),$/\1(${numbers//./, }),/" "$addon"
grep -qF "\"version\": (${numbers//./, })," "$addon" \
    || { echo "release: cannot set the version in $addon" >&2; exit 1; }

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
