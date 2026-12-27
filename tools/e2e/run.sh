#!/bin/sh
# tools/e2e/run.sh <name>... | --all [--engine fake|real|<version>] [--keep] [--bin-dir <folder>] [--in-front]
# tools/e2e/run.sh --programs | --list
# Runs scenarios from tools/e2e/scenarios/, and with --programs the real programs of tools/e2e/programs/.
# It builds what they need and takes the slots they need. A scenario that comes before what the user is doing is refused on the
# real engine without --in-front.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-e2e}"
cd "$root"
PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 exec /usr/bin/python3 tools/e2e/lib/run.py "$@"
