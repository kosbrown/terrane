#!/usr/bin/env bash
# Terrane: writes the version into the source files.
#
#   packaging/set-version.sh <version>
#
# <version> is 1.1.0, or 1.1.0-rc.1 for a pre-release. Changes Cargo.toml, Cargo.lock, the
# Blender add-on and the file names in README.md.
#
# Run it in the change that adds the "## <version>" section to CHANGELOG.md: a program built from
# the source shows this number and compares it with the newest release. A test in xtask fails when
# the files and CHANGELOG.md do not agree. packaging/release.sh runs it with the version of the tag.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <version>" >&2; exit 2; }
version=$1
semver='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$'
if ! [[ $version =~ $semver ]]; then
    echo "set-version: '$version' is not a version such as 1.1.0 or 1.1.0-rc.1" >&2
    exit 2
fi
cd "$(dirname "${BASH_SOURCE[0]}")/.."

old=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[ -n "$old" ] || { echo "set-version: no version in [workspace.package] of Cargo.toml" >&2; exit 1; }
if [ "$old" != "$version" ]; then
    echo "set-version: $old -> $version"
    sed -i "/^\[workspace\.package\]/,/^\[/s/^version = \".*\"$/version = \"$version\"/" Cargo.toml
    sed -i -E "s/(terrane-|Terrane-|terrane_live_link-)${old//./\\.}(-linux|-x86_64|\.zip)/\1$version\2/g" README.md
    # Updates the workspace members in Cargo.lock and leaves every dependency as it is.
    cargo metadata --format-version 1 >/dev/null
fi
numbers=${version%%-*}
addon=tools/blender-addon/terrane_live_link/__init__.py
sed -i -E "s/^( *\"version\": )\([0-9, ]+\),$/\1(${numbers//./, }),/" "$addon"
grep -qF "\"version\": (${numbers//./, })," "$addon" \
    || { echo "set-version: cannot set the version in $addon" >&2; exit 1; }
