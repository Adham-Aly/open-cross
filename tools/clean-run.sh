#!/bin/sh
# tools/clean-run.sh [package]   Stop what still runs from .run/<package>, unregister its launchers, delete that folder.
# Without a name it takes the package that tools/env.sh was sourced with.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
if [ $# -gt 1 ]; then sed -n '2,3s/^# //p' "$0" >&2; exit 64; fi
PYTHONDONTWRITEBYTECODE=1 exec /usr/bin/python3 "$root/tools/e2e/lib/cleanup.py" "${1-${OC_WP-}}"
