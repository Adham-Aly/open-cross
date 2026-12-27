#!/bin/sh
# tools/slot.sh <kind> <command...>   Run a command while holding one of a few machine-wide slots.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd); kind=$1; shift
case "$kind" in cargo) n=4 ;; swift) n=2 ;; engine) n=6 ;; screen) n=6 ;; *) echo "slot: unknown kind $kind" >&2; exit 64 ;; esac
# Always engine first, then screen: the other order can wait for ever.
[ "$kind" != engine ] || [ -z "${OC_HOLDS_SCREEN:-}" ] || { echo "slot: take the engine slot first, then the screen slot" >&2; exit 64; }
[ "$kind" != screen ] || export OC_HOLDS_SCREEN=1
# Builds give way to whatever the user of this Mac is doing.
case "$kind" in cargo|swift) set -- /usr/bin/nice -n 10 "$@" ;; esac
dir="$root/.build/slots"; mkdir -p "$dir"
while :; do
  i=1
  while [ "$i" -le "$n" ]; do
    rc=0; /usr/bin/lockf -k -s -t 0 "$dir/$kind.$i" "$@" || rc=$?
    # lockf exits 75 when the slot is taken. A command that itself exits 75 is retried, so ours never do.
    [ "$rc" -eq 75 ] || exit "$rc"
    i=$((i + 1))
  done
  sleep 1
done
