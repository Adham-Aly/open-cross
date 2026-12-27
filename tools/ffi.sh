#!/bin/bash
# tools/ffi.sh   Build oc-ffi, write the Swift bindings and Brand.swift, and publish what Swift's development builds and tests need.
# It takes its own slot: do not run it through tools/slot.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-ffi}"
cd "$root"

programs=(opencross-helper opencross-launcher oc-fake-wine)    # what the core in the Swift tests works with
tools/slot.sh cargo cargo build --locked -p oc-ffi -p oc-bindgen -p oc-ffi-testing "${programs[@]/#/-p}"
built="$CARGO_TARGET_DIR/debug"
/usr/bin/python3 tools/macos_check.py built "$built/libopencross_ffi_testing.a"
new=$(mktemp -d "$root/.build/ffi.XXXXXX")
trap 'rm -rf "$new"' EXIT

library="$built/libopencross_ffi.dylib"
"$built/oc-bindgen" --swift-sources "$library" "$new"
"$built/oc-bindgen" --headers "$library" "$new"
"$built/oc-bindgen" --modulemap --module-name opencrossFFI --modulemap-filename module.modulemap "$library" "$new"

brand() { sed -n "s/^$1 *= *\"\(.*\)\".*/\1/p" brand.toml; }
cat > "$new/Brand.swift" <<SWIFT
// Generated from brand.toml by tools/ffi.sh. Do not edit.

enum Brand {
    static let name = "$(brand name)"
    static let bundleID = "$(brand bundle_id)"
    static let supportFolder = "$(brand support_folder)"
    static let filesFolder = "$(brand files_folder)"
    static let launchersFolder = "$(brand launchers_folder)"
    static let version = "$(brand version)"
}
SWIFT

# An unchanged file keeps its time, so that Swift does not build it again. A rename never shows half a file.
publish() {
  mkdir -p "$(dirname "$2")"
  cmp -s "$1" "$2" || { cp "$1" "$2.new" && mv "$2.new" "$2" && echo "ffi: updated ${2#"$root/"}"; }
}
publish "$new/opencross.swift" "$root/app/Sources/CoreBindings/opencross.swift"
publish "$new/opencrossFFI.h" "$root/app/Sources/opencrossFFI/include/opencrossFFI.h"
publish "$new/module.modulemap" "$root/app/Sources/opencrossFFI/include/module.modulemap"
publish "$new/Brand.swift" "$root/app/Sources/OpenCrossKit/Support/Brand.swift"
# Alone in its folder: beside the .dylib, the linker would take that one.
# It is oc-ffi with the functions for tests added. tools/bundle.sh builds the app with a library of its own, without them.
publish "$built/libopencross_ffi_testing.a" "$root/.build/shared/debug/libopencross_ffi.a"
for program in "${programs[@]}"; do publish "$built/$program" "$root/.build/shared/programs/$program"; done
