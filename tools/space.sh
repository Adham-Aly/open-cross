#!/bin/sh
# tools/space.sh   Show what the workspace uses. Fails when less than 15 GB of disk is free.
set -eu
need=15
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
for dir in .engine .tools .cache .build/cargo/* .build/swift/* .build/shared .build/win .run/* dist test-programs; do
  if [ -e "$dir" ]; then du -sh "$dir" 2>/dev/null || true; fi   # others may be deleting files right now
done
free=$(df -Pk "$root" | awk 'NR == 2 { print int($4 / 1048576) }')
echo "$free GB free"
if [ "$free" -lt "$need" ]; then
  echo "space: under $need GB free. Delete build folders and .run folders that are finished." >&2
  exit 1
fi
