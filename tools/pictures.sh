#!/bin/bash
# tools/pictures.sh <folder>   Draw the pictures of README.md there, light and dark, at the size of a Retina display.
# The app draws them itself, off the screen, from demo states that hold nothing but invented programs.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
[ $# -eq 1 ] || { sed -n '2,3s/^# //p' "$0" >&2; exit 64; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
. "$root/tools/env.sh" "${OC_WP:-pictures}"
cd "$root"
options=(--package-path app --scratch-path ".build/swift/$OC_WP" --cache-path .cache/swift/cache
  --config-path .cache/swift/config --security-path .cache/swift/security)
tools/slot.sh swift swift build "${options[@]}" >&2
app="$(swift build "${options[@]}" --show-bin-path)/OpenCross"
while read -r name size; do
  for look in light dark; do
    "$app" --demo "picture-$name" --appearance "$look" --size "$size" --framed --snapshot "$out/$name-$look.png" </dev/null
  done
done <<'END'
library 1060x536
add 860x560
details 1060x716
mod 1060x592
steam 1060x536
END
ls "$out"
