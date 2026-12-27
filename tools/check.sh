#!/bin/bash
# tools/check.sh -p <crate>...   Format, code rules, clippy and tests of these crates only.
# tools/check.sh --swift         Swift build, tests, a picture and an accessibility check of every demo state.
# tools/check.sh --all           All of it for the whole workspace, and every scenario on the fake engine.
# It takes its own slots: do not run it through tools/slot.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-check}"
cd "$root"

usage() { sed -n '2,5s/^# //p' "$0" >&2; exit 64; }
step() { echo "== $*"; }
cargo_slot() { tools/slot.sh cargo cargo "$@"; }
code_rules() { step "code rules"; PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 tools/code_rules.py "$@"; }

check_crates() {
  local names=() folders=() name folder
  for name in "$@"; do
    folder=$(ls -d "crates/$name" "bins/$name" "third_party/$name" 2>/dev/null) || true
    [ -n "$folder" ] || { echo "check: there is no crate $name" >&2; exit 64; }
    names+=(-p "$name") folders+=("$folder")
  done
  step format; cargo fmt "${names[@]}" --check
  code_rules "${folders[@]}"
  # A crate this one uses may be in the middle of somebody's work: its warnings are its owner's.
  step clippy; cargo_slot clippy --locked "${names[@]}" --all-targets --no-deps -- -D warnings
  step tests; cargo_slot test --locked "${names[@]}"
}

check_scripts() {
  step scripts
  local file
  while IFS= read -r file; do bash -n "$file"; done < <(find tools win -name '*.sh')
  while IFS= read -r file; do
    /usr/bin/python3 -c 'import sys; compile(open(sys.argv[1]).read(), sys.argv[1], "exec")' "$file"
  done < <(find tools -name '*.py')
  /usr/bin/python3 tools/macos_check_test.py
}

check_workspace() {
  check_scripts
  step format; cargo fmt --all --check
  code_rules crates bins app
  step clippy; cargo_slot clippy --locked --workspace --all-targets -- -D warnings
  step tests; cargo_slot test --locked --workspace
}

check_swift() {
  local options=(--package-path app --scratch-path ".build/swift/$OC_WP" --cache-path .cache/swift/cache
    --config-path .cache/swift/config --security-path .cache/swift/security -Xswiftc -warnings-as-errors)
  local pictures=".build/snapshots/$OC_WP" log="${TMPDIR}swift-tests.log" app states state look
  code_rules app
  step "swift build"; tools/slot.sh swift swift build "${options[@]}" --build-tests
  step "swift tests"; tools/slot.sh swift swift test "${options[@]}" --skip-build 2>&1 | tee "$log"
  # When something stops the main run loop, the tests end early and still report success. This line comes at the end.
  grep -q "Test run with" "$log" || { echo "check: the Swift tests ended before the last one" >&2; exit 1; }
  app="$(swift build "${options[@]}" --show-bin-path)/OpenCross"
  step "oldest macOS"; /usr/bin/python3 tools/macos_check.py built "$app"
  step "demo states"
  # The app names its states when it is asked for one it does not have.
  states=$({ "$app" --demo "" 2>&1 || true; } | sed -n 's/^ *states: //p')
  [ -n "$states" ] || { echo "check: the app names no demo states" >&2; exit 1; }
  mkdir -p "$pictures"
  for state in $states; do
    for look in light dark; do
      "$app" --demo "$state" --appearance "$look" --snapshot "$pictures/$state-$look.png"
      [ -s "$pictures/$state-$look.png" ] || { echo "check: no picture of $state, $look" >&2; exit 1; }
    done
    "$app" --demo "$state" --accessibility >"$pictures/$state.txt" ||
      { cat "$pictures/$state.txt" >&2; echo "check: accessibility of $state" >&2; exit 1; }
  done
  echo "Look at the pictures in $root/$pictures"
}

crates=() swift=false all=false
while [ $# -gt 0 ]; do
  case "$1" in
    -p) [ $# -ge 2 ] || usage; crates+=("$2"); shift 2 ;;
    --swift) swift=true; shift ;;
    --all) all=true; shift ;;
    *) usage ;;
  esac
done

if $all; then
  check_workspace
  step "Swift bindings"; tools/ffi.sh
  check_swift
  step "end to end, fake engine"; tools/e2e/run.sh --all --engine fake
else
  if [ ${#crates[@]} -gt 0 ]; then check_crates "${crates[@]}"; elif ! $swift; then usage; fi
  if $swift; then check_swift; fi
fi
echo "all checks passed"
