#!/bin/bash
# tools/bootstrap.sh            Prepare a fresh copy of the workspace: checks the tools of this Mac and fetches the Windows
#                               compiler. After that the app can be built, and all tests on the stand-in for the engine run.
# tools/bootstrap.sh --engine [<version>|all]
#                               Also fetches the engine for this Mac, the one named or all, which only the tests on the real
#                               engine need. The app downloads its own. `tools/engines.py versions` lists them.
# Safe to run again; it only adds what is missing.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-bootstrap}"
cd "$root"

downloads=.engine/downloads             # the engine's; ocx sets it up from there
compiler=.tools/llvm-mingw
compiler_archive=llvm-mingw-20261117-ucrt-macos-universal.tar.xz

engines=
case "$*" in
  "") ;;
  --engine) engines=$(tools/engines.py version) ;;
  "--engine all") engines=$(tools/engines.py versions) ;;
  "--engine "*) engines=$2; tools/engines.py signed "$2" >/dev/null ;;
  *) sed -n '2,8s/^# //p' "$0" >&2; exit 64 ;;
esac
fail() { echo "bootstrap: $*" >&2; exit 1; }

# at_least 6.3 6.4.2: is the second version the same or newer?
at_least() { [ "$(printf '%s\n%s\n' "$1" "$2" | sort -t. -k1,1n -k2,2n -k3,3n | head -1)" = "$1" ]; }

check_tools() {
  local macos rust sdk swift tool
  [ "$(uname -m)" = arm64 ] || fail "a Mac with Apple silicon is needed"
  macos=$(sw_vers -productVersion)
  at_least "$MACOSX_DEPLOYMENT_TARGET" "$macos" || fail "macOS $MACOSX_DEPLOYMENT_TARGET or later is needed, this is $macos"
  for tool in cargo rustc rustfmt cargo-clippy swift codesign curl make; do
    command -v "$tool" >/dev/null || fail "$tool is missing"
  done
  rust=$(rustc --version | awk '{ print $2 }')
  at_least 1.98.0 "$rust" || fail "Rust 1.98 or later is needed, this is $rust"
  swift=$(swift --version 2>/dev/null | sed -n 's/.*Apple Swift version \([0-9.]*\).*/\1/p')
  [ -n "$swift" ] || fail "swift does not answer"
  at_least 6.3 "$swift" || fail "Swift 6.3 or later is needed, this is $swift"
  # The files we build say which SDK made them, and tools/macos_check.py accepts only this one. Xcode has the same number, and
  # Xcode 27.2 itself opens from macOS 26.6 on.
  sdk=$(xcrun --sdk macosx --show-sdk-version 2>/dev/null) || fail "Xcode does not answer. Open it once and accept its licence"
  [ "$sdk" = "$OC_MACOS_SDK" ] || fail "Xcode $OC_MACOS_SDK is needed for its macOS SDK, this one has the SDK $sdk"
  /usr/bin/python3 -c 'import sys; sys.exit(sys.version_info < (3, 9))' || fail "/usr/bin/python3 3.9 or later is needed"
  echo "tools: macOS $macos, SDK $sdk, Rust $rust, Swift $swift"
}

matches() { [ "$(shasum -a 256 "$1" | awk '{ print $1 }')" = "$2" ]; }

# get <folder> <file name> <sha256> <address>: anonymous, resumable; a file appears under its name only when its hash is right.
get() {
  local folder=$1 name=$2 sha256=$3 address=$4 file="$1/$2"
  if [ -e "$file" ]; then
    matches "$file" "$sha256" || fail "$file does not have the expected hash. Look at it, move it away, then run this again."
    echo "verified: $name"
    return
  fi
  mkdir -p "$folder"
  echo "downloading: $name"
  if [ ! -e "$file.part" ] || ! matches "$file.part" "$sha256"; then
    curl -q --fail --location --no-progress-meter --retry 3 --continue-at - --output "$file.part" "$address" ||
      fail "$name could not be downloaded from $address. What is there already is kept."
  fi
  if ! matches "$file.part" "$sha256"; then
    rm -f "$file.part"
    fail "$name from $address does not have the expected hash. It was not used."
  fi
  mv "$file.part" "$file"
  echo "downloaded: $name"
}

# unpack <archive> <folder inside the archive> <destination>: the destination appears complete or not at all.
unpack() {
  local parent work
  parent=$(dirname "$3")
  mkdir -p "$parent"
  work=$(mktemp -d "$parent/.unpack.XXXXXX")
  if ! tar -xf "$1" -C "$work" || ! mv "$work/$2" "$3"; then
    rm -rf "$work"
    fail "$1 could not be unpacked"
  fi
  rm -rf "$work"
}

prepare_compiler() {
  if [ ! -e "$compiler" ]; then
    get .tools "$compiler_archive" 98d340bbb8d46b09ad6886ffba88bd9d5415e131c316de48e6bd7647377446aa \
      "https://github.com/mstorsjo/llvm-mingw/releases/download/20261117/$compiler_archive"
    unpack ".tools/$compiler_archive" "${compiler_archive%.tar.xz}" "$compiler"
    rm -f ".tools/$compiler_archive"
  fi
  "$compiler/bin/x86_64-w64-mingw32-clang" --version >/dev/null || fail "$compiler does not work. Delete it, then run this again."
  echo "ready: Windows compiler"
}

prepare_engine() {
  local engine=.engine/$1 files kind name sha256 address
  files=$(tools/engines.py files "$1")
  while IFS=$'\t' read -r kind name sha256 address; do
    get "$downloads" "$name" "$sha256" "$address"
  done <<< "$files"
  if [ ! -e "$engine/wine" ]; then
    rm -rf "$engine/wine.new"
    while IFS=$'\t' read -r kind name _; do
      case $kind in
        archive) unpack "$downloads/$name" wine "$engine/wine.new" ;;
        mono) mkdir -p "$engine/wine.new/share/wine/mono"; tar -xf "$downloads/$name" -C "$engine/wine.new/share/wine/mono" ||
          fail "$name could not be unpacked. Delete $engine/wine.new, then run this again." ;;
      esac
    done <<< "$files"
    mv "$engine/wine.new" "$engine/wine"
    echo "unpacked: engine $1"
  fi
  codesign --verify --deep --strict "$engine/wine/$(tools/engines.py signed "$1")" ||
    fail "the engine's signature is broken. Move $engine away, then run this again."
  echo "ready: engine $1"
}

check_tools
prepare_compiler
for version in $engines; do prepare_engine "$version"; done
tools/space.sh
