#!/bin/sh
# tools/e2e/damage/run.sh [--rounds N] [--seed S] [--engine fake|real|<version>] [--only OPERATION]   kills processes, N rounds
# tools/e2e/damage/run.sh --seed S --round K [--times T]   repeats one of these rounds
# tools/e2e/damage/run.sh --full-disk [--rounds N] [--seed S] [--round K]   the disk fills up at any moment
# tools/e2e/damage/run.sh --by-hand [--only CASE]   files deleted, damaged or locked by hand
# Every kind takes --bin-dir <folder with ocx and the others> and --keep.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-damage}"
cd "$root"
PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 exec /usr/bin/python3 tools/e2e/damage/damage.py "$@"
