#!/bin/bash
# tools/e2e/app/measure.sh   Times and memory of the interface on the real core and the fake engine: the suite Speed of the
# Swift tests, built as the app is shipped. The core is a development build, so its own times are upper bounds.
# Nothing appears on the screen. Other work on the Mac spoils the numbers. Run tools/ffi.sh before. It takes its own slot.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-measure}"
cd "$root"

output=$(mktemp "$root/.build/measure.XXXXXX")
trap 'rm -f "$output"' EXIT
OC_MEASURE=1 tools/slot.sh swift swift test --package-path app --scratch-path ".build/swift/$OC_WP" \
  --cache-path .cache/swift/cache --config-path .cache/swift/config --security-path .cache/swift/security \
  -c release -Xswiftc -enable-testing --filter Speed >"$output" 2>&1 || { cat "$output" >&2; exit 1; }
grep -q 'Test run with' "$output" || { cat "$output" >&2; echo "measure: the tests ended early" >&2; exit 1; }
sed -n 's/^MEASURE //p' "$output"
