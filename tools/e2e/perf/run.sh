#!/bin/sh
# tools/e2e/perf/run.sh [--quick] [--keep] [--others <cores>] [--bin-dir <folder>] [<part>...]
#
# Measures what running a Windows program costs, against the same program made for the Mac, and prints tables.
#   processor   7-Zip's own benchmark, one thread and all of them
#   small       arithmetic, starting programs, files
#   opening     from "open" to the window (PuTTY)
#   graphics    Unigine Valley, 1920x1080, medium, for three graphics interfaces
# Without a part it does all of them, in about an hour. --quick takes one short run of each, to try the scripts.
# --keep leaves the folder with its installed programs; tools/clean-run.sh deletes it. --bin-dir takes ocx,
# opencross-helper, opencross-launcher, oc-fake-wine and oc-runner.exe from a folder instead of building them.
#
# It is not one of the tests: nothing passes or fails here. It needs
#   - a Mac that is left alone, awake and on mains power. While other work needs more cores than --others allows,
#     1.5 without it, the script waits, and it repeats a run that was disturbed. The tables say how much there was;
#   - the engine and the Windows compiler (tools/bootstrap.sh --engine) and the files that test-programs/LIST.md describes;
#   - the network, once, for the source of 7-Zip, from which the Mac's own 7-Zip is built;
#   - for `graphics`: the preference NSAppSleepDisabled of app.mach9.loader, which the app sets for its user. Without it
#     macOS slows Valley down after some seconds, because its window stays behind the others.
set -eu
root=$(cd "$(dirname "$0")/../../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-perf}"
cd "$root"

bin_dir= options=
while [ $# -gt 0 ]; do
  case "$1" in
    --quick | --keep) options="$options $1" ;;
    --others) options="$options $1 $2"; shift ;;
    --bin-dir) bin_dir=$(cd "$2" && pwd); shift ;;
    processor | small | opening | graphics) options="$options $1" ;;
    *) sed -n '2,/^set/s/^# \{0,1\}//p' "$0" >&2; exit 64 ;;
  esac
  shift
done

work="$root/.build/perf"; mkdir -p "$work" "$root/.cache/perf"
if [ -z "$bin_dir" ]; then
  tools/slot.sh cargo cargo build --quiet --release --locked -p ocx -p opencross-helper -p opencross-launcher \
    -p oc-fake-wine
  win/build.sh runner
  bin_dir="$work/bin"; mkdir -p "$bin_dir"
  built="$CARGO_TARGET_DIR/release"
  cp "$built/ocx" "$built/opencross-helper" "$built/opencross-launcher" "$built/oc-fake-wine" "$bin_dir/"
  cp .build/win/oc-runner.exe "$bin_dir/"
fi

# The Mac's 7-Zip, from the publisher's source of the version in test-programs/.
source="$root/.cache/perf/7z2606-src.tar.xz"
[ -f "$source" ] || {
  curl -q -fsSL -o "$source.part" https://github.com/ip7z/7zip/releases/download/26.06/7z2606-src.tar.xz
  mv "$source.part" "$source"
}
echo "a4e374c8f864f51df48c2cfd0e1413ec3b2ea030deae852d6a655402ebb61ac4  $source" | shasum -a 256 -c - >/dev/null
if [ ! -x "$work/7zz" ]; then
  rm -rf "$work/7zip"; mkdir "$work/7zip"
  tar -xf "$source" -C "$work/7zip"
  folder="$work/7zip/CPP/7zip/Bundles/Alone2"
  tools/slot.sh cargo make -C "$folder" -j 6 -f ../../cmpl_mac_arm64.mak > "$work/7zip.log" 2>&1
  mv "$folder/b/m_arm64/7zz" "$work/7zz"
fi

# The same small program for the Mac and for Windows, by the same compiler.
sdk=$(xcrun --show-sdk-path)
clang="$OC_LLVM_MINGW/bin" code=tools/e2e/perf/work.c options_c="-O2 -Wall -Wextra -Werror"
"$clang/clang" --target=arm64-apple-macos27.0 -isysroot "$sdk" $options_c -c "$code" -o "$work/work.o"
xcrun clang "$work/work.o" -o "$work/work"
"$clang/aarch64-w64-mingw32-clang" $options_c "$code" -o "$work/work-arm64.exe"
"$clang/x86_64-w64-mingw32-clang" $options_c "$code" -o "$work/work-x64.exe"
"$clang/i686-w64-mingw32-clang" $options_c -march=pentium4 -mfpmath=sse "$code" -o "$work/work-x86.exe"
# As 32-bit programs were made until about 2012: arithmetic in the old x87 unit.
"$clang/i686-w64-mingw32-clang" $options_c -march=pentium4 -mno-sse "$code" -o "$work/work-x87.exe"

PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 exec tools/slot.sh engine tools/slot.sh screen \
  /usr/bin/python3 tools/e2e/perf/measure.py "$work" "$bin_dir" $options
