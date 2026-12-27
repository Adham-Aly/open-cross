#!/bin/bash
# The sandbox of crates/oc-sandbox with the real engine: what programs need works, what they must not reach is refused.
#
#   tools/slot.sh engine tools/e2e/probe/sandbox/run.sh [--engine <folder>] [--host <name>] [--windows] [--keep]
#
# --engine     an engine folder with `wine` and a finished `template` (the one in .run/shared for this Mac)
# --host       a server with HTTPS for the network checks (example.com)
# --windows    also Direct3D in windows, behind the other apps: tools/slot.sh engine tools/slot.sh screen ...
# --keep       leave the bottles in $OPENCROSS_HOME/sandbox
#
# Opens no other window. Needs tools/env.sh first. Prints one line for each check; fails when one is bad.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
shared_engine=$root/.run/shared/support/engines/mach9-$("$root/tools/engines.py" version) host=example.com windows=false keep=false
while [ $# -gt 0 ]; do
  case "$1" in
    --engine) shared_engine=$2; shift 2 ;;
    --host) host=$2; shift 2 ;;
    --windows) windows=true; shift ;;
    --keep) keep=true; shift ;;
    *) sed -n '2,12s/^# \{0,1\}//p' "$0" >&2; exit 64 ;;
  esac
done

work=$OPENCROSS_HOME/sandbox
probe=$CARGO_TARGET_DIR/debug/oc-sandbox-probe
support="$work/Süpport 'q' 🎮"
engine=$support/engines/mach9
wine=$engine/wine/bin
long=$(printf 'l%.0s' {1..200})
given="$work/given \"$long"
shared="$work/shared, ü é 日本 [x]"
hidden="$work/hidden.txt"
all_output=$work/output.txt
volume= image=$work/disk.sparseimage
bad=0

case "$work" in "$root"/.run/?*/sandbox) ;; *) echo "OPENCROSS_HOME must be inside .run/" >&2; exit 64 ;; esac

# say <ok|BAD> <name> [what]
say() { printf '%-3s %s%s\n' "$1" "$2" "${3:+: $3}"; [ "$1" = ok ] || bad=$((bad + 1)); }
expect() { if [ "$2" = "$3" ]; then say ok "$1"; else say BAD "$1" "got '$2', not '$3'"; fi; }

# use <bottle folder> [more options for the probe]: the bottle of the next commands
use() {
  bottle=$1 tree=$1/trees/1; shift
  options=(--engine "$engine" --tree "$tree" --rules "$bottle/rules.txt" --helper "$support/bin/opencross-helper"
    --requests "$bottle/requests" "$@")
}

# inside <program> [values]: one sandboxed Mac process of the bottle, in the environment that the app gives a program
inside() {
  local home=$tree/drive_c/opencross/home
  (cd "$tree/drive_c" && exec env -i PATH=/usr/bin:/bin LANG=en_US.UTF-8 USER=user LOGNAME=user HOME="$home" \
    CFFIXED_USER_HOME="$home" TMPDIR="$home/tmp/" WINEPREFIX="$tree" WINEMSYNC=1 WINEDEBUG=fixme-all \
    WINE_COMPATDB_FILE="$bottle/rules.txt" OPENCROSS_REQUESTS="$bottle/requests" \
    /usr/bin/perl -e 'alarm shift; exec @ARGV or die "exec: $!"' "${seconds:-120}" \
    "$probe" "${options[@]}" -- exec "$@" </dev/null 2>&1) | tee -a "$all_output"
}
run() { inside "$wine/wine" "$@"; }

# checks <what> <arguments of inside.exe>: for 32-bit and 64-bit programs
checks() {
  local what=$1 arch output; shift
  for arch in x86 x64; do
    output=$(run "C:\\opencross\\inside-$arch.exe" "$@" | tr -d '\r' | grep -E '^(ok|BAD) ' || true)
    [ -n "$output" ] || output="BAD nothing was printed: see $all_output"
    echo "-- $what, $arch"; echo "$output"
    bad=$((bad + $(grep -c '^BAD' <<<"$output" || true)))
  done
}

new_bottle() { # <folder> <tree to clone>
  mkdir -p "$1/requests" "$1/trees"
  echo 'exe=*;dll_overrides=mshtml=default;dll_overrides=winemenubuilder.exe=d;env=FEX_X87REDUCEDPRECISION=' >"$1/rules.txt"
  cp -cRp "$2" "$1/trees/1" 2>/dev/null || cp -Rp "$2" "$1/trees/1"
  mkdir -p "$1/trees/1/drive_c/opencross/home/tmp"
}

stop() { # <bottle folder>
  [ -d "$1/trees/1" ] || return 0
  env -i WINEPREFIX="$1/trees/1" "$wine/wineserver" -k 2>/dev/null || true
  env -i WINEPREFIX="$1/trees/1" "$wine/wineserver" -w 2>/dev/null || true
}

finish() {
  local status=$?
  stop "$support/bottles/new"; stop "$support/bottles/one"; stop "$support/bottles/two"
  if [ -n "$volume" ]; then stop "$volume/bottle"; hdiutil detach -quiet "$volume" || hdiutil detach -quiet -force "$volume"; fi
  $keep || rm -rf "$work"
  return "$status"
}

rm -rf "$work"
mkdir -p "$support/bin" "$support/engines" "$given" "$shared"
cp -cRp "$shared_engine" "$engine"
trap finish EXIT
echo hidden >"$hidden"
echo text >"$given/file.txt"
"$root/win/build.sh"
cp "$root/.build/win/x64/fx-hello.msi" "$given/"
for arch in x86:i686 x64:x86_64; do
  "$OC_LLVM_MINGW/bin/${arch#*:}-w64-mingw32-clang" -O1 -Wall -Werror -municode -o "$work/inside-${arch%:*}.exe" "$here/inside.c" \
    -lws2_32 -lwinhttp -lwinmm -lole32 -luuid -lgdi32 -luser32 -lshell32 -ld3d11 -ld3d9 -ldinput8 -ldxguid -lxinput
done
(cd "$root" && cargo build --quiet --locked -p oc-sandbox -p opencross-helper)
cp "$CARGO_TARGET_DIR/debug/opencross-helper" "$support/bin/"

echo "-- a new tree"
one=$support/bottles/one two=$support/bottles/two
mkdir "$work/empty"
new_bottle "$support/bottles/new" "$work/empty"
use "$support/bottles/new"
run wineboot -i >/dev/null
expect "the engine makes one" "$(ls -d "$tree/system.reg" "$tree/drive_c/windows/syswow64/cmd.exe" | wc -l | tr -d ' ')" 2
stop "$support/bottles/new"

new_bottle "$one" "$engine/template"
use "$one" --ro "$given" --rw "$shared"
ln -sfh "$(cd "$engine"/wine/share/wine/mono/wine-mono-* && pwd -P)" "$tree/drive_c/windows/mono/mono-2.0"
run reg add 'HKCU\Software\Wine\WineDbg' /v ShowCrashDialog /t REG_DWORD /d 0 /f >/dev/null
run reg add 'HKCU\Software\Wine\WineBrowser' /v Browsers /d "\"$support/bin/opencross-helper\" open-url" /f >/dev/null
stop "$one"
cp "$work"/inside-*.exe "$tree/drive_c/opencross/"
new_bottle "$two" "$tree"
ln -s "$shared" "$tree/dosdevices/m:"
ln -s "$given" "$tree/dosdevices/n:"

caches=$(cd "$(getconf DARWIN_USER_CACHE_DIR)" && pwd -P)
checks "files" files "$hidden" "$support/bin/opencross-helper.txt" "$two/trees/1/system.reg"
checks "a shared folder" shared M: rw
checks "a read-only folder" shared N: ro
checks "sound, controllers, desktop, Direct3D" media "$caches/app.mach9"
checks "network" net "$host"
checks "threads" threads
expect "the hidden file is unchanged" "$(cat "$hidden")" hidden
expect "the read-only file is unchanged" "$(cat "$given/file.txt")" text

echo "-- installing from the read-only folder"
run msiexec /i 'N:\fx-hello.msi' /quiet >/dev/null || true
expect "an .msi installs its program" "$(find "$tree/drive_c/Program Files"* -name 'fx-hello.exe' | wc -l | tr -d ' ')" 1

echo "-- .NET"
cp "$here/../features/net.cs" "$tree/drive_c/opencross/"
run 'C:\windows\mono\mono-2.0\lib\mono\4.5\csc.exe' '/out:C:\opencross\net.exe' 'C:\opencross\net.cs' >/dev/null || true
case "$(run 'C:\opencross\net.exe' || true)" in *"runtime 4."*) say ok "a program is compiled and runs" ;; *) say BAD "a program is compiled and runs" "see $all_output" ;; esac
case "$(run cmd /c dir 'Y:\' || true)" in *.ttc*) say ok "the fonts of macOS are on Y:" ;; *) say BAD "the fonts of macOS are on Y:" "see $all_output" ;; esac

if $windows; then
  echo "-- Direct3D in windows"
  for arch in x86 x64; do
    for version in 9 11; do
      cp "$root/.build/win/$arch/fx-d3d$version.exe" "$tree/drive_c/opencross/"
      output=$(run "C:\\opencross\\fx-d3d$version.exe" | tr -d '\r' || true)
      case "$output" in *60/60*) say ok "Direct3D $version, $arch" ;; *) say BAD "Direct3D $version, $arch" "$output" ;; esac
    done
  done
fi

echo "-- addresses"
address='https://example.com/a?b=ü&c=%20d'
run 'C:\opencross\inside-x64.exe' link "$address" | grep -E '^(ok|BAD) ' || say BAD "link" "nothing was printed"
for _ in {1..50}; do compgen -G "$one/requests/*.txt" >/dev/null && break; sleep 0.1; done
found=$(cat "$one"/requests/*.txt 2>/dev/null || true)
case "$found" in https://example.com/a\?b=*) say ok "our helper wrote the request" ;; *) say BAD "our helper wrote the request" "'$found'" ;; esac

echo "-- our helper, started by a program"
helper=$support/bin/opencross-helper
sed -e "s|TREE|$two/trees/1|g; s|BOTTLE|$two|g; s|ENGINE|$engine|g; s|HELPER|$helper|g" >"$tree/plan.json" <<'JSON'
{"program":"ENGINE/wine/bin/wine","args":["cmd","/c","echo escaped"],"env":{"WINEPREFIX":"TREE"},"cwd":"TREE/drive_c",
 "sandbox":{"engine":"ENGINE","tree":"TREE","rules":"BOTTLE/rules.txt","helper":"HELPER","requests":"BOTTLE/requests",
 "read_only":[],"read_write":["/Users"],"launcher":null}}
JSON
output=$(inside "$helper" run --plan "$tree/plan.json" || true)
case "$output" in *escaped*) say BAD "run stays in the sandbox" "$output" ;; *) say ok "run stays in the sandbox" ;; esac
if output=$(inside "$helper" launch --bottle 0b6f6d0e-52b1-4c0f-9d0e-7a3f1f0a9c11 --program 5d1c7a52-0d0a-4a53-8d6f-2f7f3f0b6b1e)
then say BAD "launch fails" "$output"; else say ok "launch fails"; fi
expect "launch leaves nothing" "$(ls "$support")" $'bin\nbottles\nengines'
seconds=5 inside "$helper" watch --bottle 0b6f6d0e-52b1-4c0f-9d0e-7a3f1f0a9c11 --tree 1 --main 1 --main-start 1 \
  --log "$work/planted.log" --ready-fd 1 >/dev/null || true
if [ -e "$work/planted.log" ]; then say BAD "watch writes no log outside"; else say ok "watch writes no log outside"; fi

echo "-- two bottles and two starts in one of them"
run 'C:\opencross\inside-x64.exe' wait 60 >/dev/null & sleep 5
trace=$(run 'C:\opencross\inside-x86.exe' crash | tr -d '\r' || true)
case "$trace" in *"Unhandled exception"*Backtrace*) say ok "a crash in the second start leaves a trace" ;; *) say BAD "a crash in the second start leaves a trace" "see $all_output" ;; esac
checks "the second start" threads
use "$two"
output=$(run 'C:\windows\system32\taskkill.exe' /f /im inside-x64.exe | tr -d '\r' || true)
case "$output" in *"was forcibly terminated"*) say BAD "another bottle's program is not ended" ;; *) say ok "another bottle's program is not ended" ;; esac
checks "the second bottle beside the first" files "$one/trees/1/system.reg"
use "$one" --ro "$given" --rw "$shared"
output=$(run 'C:\windows\system32\taskkill.exe' /f /im inside-x64.exe | tr -d '\r' || true)
case "$output" in *"was forcibly terminated"*) say ok "one start ends a program of the other" ;; *) say BAD "one start ends a program of the other" "$output" ;; esac
stop "$one"; stop "$two"; wait

echo "-- another disk"
hdiutil create -quiet -size 4g -type SPARSE -fs APFS -volname "OC Test ü $$" "$image"
hdiutil attach -quiet -nobrowse "$image"
volume="/Volumes/OC Test ü $$"
mkdir "$volume/folder"
new_bottle "$volume/bottle" "$one/trees/1"
use "$volume/bottle" --rw "$shared"
checks "a bottle on another disk" files "$volume/folder" "$hidden"
stop "$volume/bottle"
use "$two" --rw "$volume/folder" --rw "$volume"
ln -s "$volume/folder" "$tree/dosdevices/v:"
ln -s "$volume" "$tree/dosdevices/w:"
checks "a shared folder on another disk" shared V: rw
checks "a whole disk" shared W: rw
stop "$two"
hdiutil detach -quiet "$volume"
use "$two" --rw "$volume/folder" --rw "$volume" --rw "$shared"
ln -s "$shared" "$tree/dosdevices/m:"
checks "another folder, after the disk is gone" shared M: rw
stop "$two"
volume=

[ "$bad" -eq 0 ] || { echo "$bad bad"; exit 1; }
echo "all good"
