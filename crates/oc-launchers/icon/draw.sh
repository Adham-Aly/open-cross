#!/bin/sh
# icon/draw.sh   Draw program.icns again.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d "$here/.draw.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
swiftc -swift-version 6 -warnings-as-errors "$here/draw.swift" -o "$tmp/draw"
"$tmp/draw" "$tmp/program.iconset"
iconutil -c icns "$tmp/program.iconset" -o "$here/program.icns"
