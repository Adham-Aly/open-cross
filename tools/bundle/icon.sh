#!/bin/sh
# tools/bundle/icon.sh [folder]   Draw app/Resources/AppIcon.icns again. The PNG files stay in the folder, if one is given.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
iconset="${1:-$tmp}/AppIcon.iconset"
swiftc -swift-version 6 -warnings-as-errors "$root/app/Resources/AppIcon.swift" -o "$tmp/draw"
"$tmp/draw" "$iconset"
iconutil -c icns "$iconset" -o "$root/app/Resources/AppIcon.icns"
