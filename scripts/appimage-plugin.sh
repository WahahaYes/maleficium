#!/bin/sh
# appimage-plugin.sh -- put linuxdeploy's AppImage plugin, pinned and checksum
# verified, where Tauri's AppImage bundling looks for it, and print its path.
# Tauri downloads the plugin from the moving `continuous` release only when its
# tool cache has none, and repack-appimage.sh runs the appimagetool inside it,
# so a copy placed here first fixes both to the release pinned below. package.sh
# runs it before `tauri build`. Linux x86_64. POSIX sh.
set -eu
TAG=1-alpha-20250213-1
SHA256=992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3
URL="https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/$TAG/linuxdeploy-plugin-appimage-x86_64.AppImage"

die() { echo "appimage-plugin: $1" >&2; exit 1; }
[ "$(uname -s) $(uname -m)" = "Linux x86_64" ] || die "Linux x86_64 only"
# Tauri's tool cache: the platform cache dir (XDG_CACHE_HOME, else ~/.cache) + tauri.
case "${XDG_CACHE_HOME:-}" in
    (/*) TOOLS="$XDG_CACHE_HOME/tauri" ;;
    (*) TOOLS="$HOME/.cache/tauri" ;;
esac
PLUGIN="$TOOLS/linuxdeploy-plugin-appimage.AppImage"
sha() { sha256sum "$1" 2>/dev/null | cut -d' ' -f1; }

if [ "$(sha "$PLUGIN")" != "$SHA256" ]; then
    echo "appimage-plugin: fetching linuxdeploy-plugin-appimage $TAG" >&2
    mkdir -p "$TOOLS"
    tmp=$(mktemp "$TOOLS/.plugin-XXXXXX")
    trap 'rm -f "$tmp"' EXIT
    curl -fsSL --retry 3 -o "$tmp" "$URL" || die "cannot download $URL"
    [ "$(sha "$tmp")" = "$SHA256" ] || die "checksum mismatch for $URL"
    chmod 755 "$tmp"
    mv "$tmp" "$PLUGIN"
fi
printf '%s\n' "$PLUGIN"
