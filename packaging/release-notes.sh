#!/usr/bin/env bash
# Terrane: the text of one version in CHANGELOG.md, for the GitHub release.
#
#   packaging/release-notes.sh <version>
#
# Prints what is under "## <version>" up to the next "## " line. Exit 1 when CHANGELOG.md has no
# such section or the section is empty.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <version>" >&2; exit 2; }
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
awk -v version="$1" '
    /^## / { inside = ($2 == version || $2 == "[" version "]"); next }
    inside && (text || NF) { print; text = 1 }
    END { exit !text }
' "$root/CHANGELOG.md"
