#!/bin/sh
# Terrane: install for the current user (package D1).
#
# Links the programs `terrane` and `terrane-app` into $PREFIX/bin and adds the menu entry and
# icon under $PREFIX/share. Nothing is copied out of this folder: keep it where it is (the app
# reads its templates from the `assets` folder next to `bin`).
#
#   ./install.sh               install into ~/.local (PREFIX=/some/prefix to change it)
#   ./install.sh --uninstall   remove what install.sh added
set -eu

here=$(cd "$(dirname "$0")" && pwd)
prefix=${PREFIX:-${HOME:?HOME is not set}/.local}
apps="$prefix/share/applications"
icons="$prefix/share/icons/hicolor/scalable/apps"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$prefix/bin/terrane" "$prefix/bin/terrane-app" "$apps/terrane.desktop" "$icons/terrane.svg"
    echo "Terrane: removed the links, the menu entry and the icon from $prefix"
    exit 0
fi
if [ $# -gt 0 ]; then
    echo "usage: $0 [--uninstall]" >&2
    exit 2
fi

mkdir -p "$prefix/bin" "$apps" "$icons"
ln -sf "$here/bin/terrane" "$prefix/bin/terrane"
ln -sf "$here/bin/terrane-app" "$prefix/bin/terrane-app"
# The menu entry names the program by its absolute path, so it works without $PREFIX/bin on PATH.
# The path is quoted for the Exec key (Desktop Entry spec, "The Exec key"): `"`, `` ` ``, `$`
# and `\` get a backslash, then every backslash is doubled (string escapes) and `%` becomes
# `%%`. awk reads it from the environment, so no character of the path is special to a tool.
exec_path=$(printf '%s\n' "$here/bin/terrane-app" |
    sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
TERRANE_EXEC="\"$exec_path\"" awk '
    /^Exec=terrane-app/ { print "Exec=" ENVIRON["TERRANE_EXEC"] substr($0, 17); next }
    { print }' "$here/share/applications/terrane.desktop" > "$apps/terrane.desktop"
cp "$here/share/icons/hicolor/scalable/apps/terrane.svg" "$icons/terrane.svg"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$apps" || true

# The app's update finds its links through this list, also when $PREFIX/bin is not on PATH. A
# folder that this user cannot write to gets no list; the app does not update that one itself.
list="$here/.install-prefixes"
full=$(cd "$prefix" && pwd)
if [ -w "$here" ] && ! grep -qxF -e "$full" "$list" 2>/dev/null; then
    printf '%s\n' "$full" >> "$list" || true
fi

echo "Terrane: installed into $prefix"
case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "Note: $prefix/bin is not on your PATH; add it to run 'terrane' from a terminal." ;;
esac
