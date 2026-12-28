#!/bin/bash
# tools/e2e/app/walk.sh start <folder> [<programs>]   Run the interface on the real core and engine, unseen, with its data in <folder>.
#                                                     <programs>: helper, launcher and runner; by default those of dist/.
# tools/e2e/app/walk.sh start --fake [<place>]        The same on the fake engine, in a folder of its own. <place>: where to make it,
#                                                     such as a small disk to be filled.
# With OC_WALK_NEWER=<version> before it, the app finds this newer version of itself when it looks. It cannot be installed.
# tools/e2e/app/walk.sh '<command>'                   Hand it one command and print the answer. `help` lists them.
# tools/e2e/app/walk.sh stop
# Run tools/ffi.sh before. One at a time for each OC_WP.
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-walk}"
cd "$root"
mail="$root/.run/$OC_WP-walk"
options=(--package-path app --scratch-path ".build/swift/$OC_WP" --cache-path .cache/swift/cache
  --config-path .cache/swift/config --security-path .cache/swift/security)
usage() { sed -n '2,10s/^# //p' "$0" >&2; exit 64; }
runs() { [ -s "$mail/pid" ] && kill -0 "$(cat "$mail/pid")" 2>/dev/null; }
wait_for() {   # a file that the app writes
  while [ ! -e "$1" ]; do
    runs || { tail -n 20 "$mail/log" >&2; echo "walk: the app has ended" >&2; exit 1; }
    sleep 0.1
  done
}

[ $# -ge 1 ] || usage
if [ "$1" = start ]; then
  [ $# -ge 2 ] || usage
  ! runs || { echo "walk: it runs already" >&2; exit 1; }
  if [ "$2" != --fake ]; then
    mkdir -p "$2"
    OPENCROSS_HOME=$(cd "$2" && pwd -P)
    OC_WALK_PROGRAMS=${3:-$root/dist/OpenCross.app/Contents/Resources/bin}
    [ -x "$OC_WALK_PROGRAMS/opencross-helper" ] || { echo "walk: no programs in $OC_WALK_PROGRAMS" >&2; exit 1; }
    # The app runs in another folder.
    OC_WALK_PROGRAMS=$(cd "$OC_WALK_PROGRAMS" && pwd -P)
    export OPENCROSS_HOME OC_WALK_PROGRAMS
  fi
  tools/slot.sh swift swift build "${options[@]}" --build-tests >&2
  if [ "$2" = --fake ] && [ $# -ge 3 ]; then export TMPDIR="$(cd "$3" && pwd -P)/"; fi
  mkdir -p "$mail"
  rm -f "$mail/command" "$mail/answer" "$mail/ready" "$mail/pid" "$mail"/look-*.png
  OC_WALK="$mail" nohup swift test "${options[@]}" --skip-build --filter 'Walk/' >"$mail/log" 2>&1 </dev/null &
  echo $! >"$mail/pid"
  wait_for "$mail/ready"
  cat "$mail/ready"
  echo "started. Next: walk.sh look"
  exit
fi

runs || { echo "walk: it does not run. Begin with: walk.sh start <folder>" >&2; exit 1; }
rm -f "$mail/answer"
printf '%s\n' "$*" >"$mail/command.new"
mv "$mail/command.new" "$mail/command"
wait_for "$mail/answer"
cat "$mail/answer"
if [ "$1" = stop ]; then while runs; do sleep 0.1; done; fi
! grep -q '^FAILED' "$mail/answer"
