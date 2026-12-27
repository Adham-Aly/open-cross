#!/bin/sh
# Builds the Windows runner and the test programs into .build/win/. Needs llvm-mingw in .tools/, Python 3 and make.
#
# Usage: win/build.sh [make arguments]     for example: win/build.sh runner, win/build.sh clean
#
#   .build/win/oc-runner.exe                 the runner that goes into the app (64-bit x86)
#   .build/win/{x86,x64,arm64}/fx-*.exe      test programs, for each architecture they exist in
#   .build/win/x64/fx-hello.msi              an MSI package that installs fx-hello
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$root/.build/win"
# One build at a time: several people may need the programs at once.
exec /usr/bin/lockf -k "$root/.build/win/.lock" /usr/bin/make -C "$root/win" -j 4 --no-print-directory \
  LLVM_MINGW="${OC_LLVM_MINGW:-$root/.tools/llvm-mingw}" OUT="$root/.build/win" "$@"
