#!/bin/bash
# tools/release/test.sh <OpenCross.app> [--newer <OpenCross.app>] [--only <case>]... [--keep]
# Updates the app, made by tools/bundle.sh, from a feed on this Mac: that it is offered, that it waits for open programs, that
# everything a person has is as before, and that a damaged or wrongly signed update is refused. Takes some minutes and opens some
# small windows behind the others. After a release: --only published, whether an older copy gets it from GitHub.
# OC_SPARKLE: the folder with Sparkle's tools, by default that of the last tools/bundle.sh.
set -euo pipefail
real_home=$HOME                        # tools/env.sh gives us another one; macOS keeps what apps leave in this
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-release}"
export OC_REAL_HOME=$real_home PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
# One at a time: all test copies have the same identifier, so macOS gives them the same preferences and the same installer.
exec /usr/bin/lockf -k "$root/.build/slots/update-test" "$root/tools/slot.sh" engine "$root/tools/slot.sh" screen /usr/bin/python3 "$root/tools/release/test.py" \
  --build "${OC_SPARKLE:-$root/.build/swift/bundle}" "$@"
