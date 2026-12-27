#!/bin/bash
# tools/bundle.sh [--debug]   Build the app into dist/, signed ad hoc, and the .zip for another Mac.
# It takes its own slots: do not run it through tools/slot.sh. OC_DIST=<folder in the workspace> puts them there instead.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-bundle}"
cd "$root"

config=release
case "${1:-}" in
  "") ;;
  --debug) config=debug ;;
  *) sed -n '2,3s/^# //p' "$0" >&2; exit 64 ;;
esac
step() { echo "== $*"; }
fail() { echo "bundle: $*" >&2; exit 1; }

name=$(sed -n 's/^name *= *"\(.*\)".*/\1/p' brand.toml)
bundle_id=$(sed -n 's/^bundle_id *= *"\(.*\)".*/\1/p' brand.toml)
case "$name" in "" | .* | */*) fail "brand.toml has no usable name" ;; esac

programs=(opencross-helper opencross-launcher)
lib=".build/bundle/$config"            # holds the static library and nothing else, or Swift would link the dynamic one
mkdir -p "$lib"                        # also makes .build, which a fresh copy does not have
work=$(mktemp -d "$root/.build/bundle.XXXXXX")
# Running an app registers it with macOS. Opening the app by its bundle ID must find the installed copy, none from here.
launch_services=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework
forget() { "$launch_services/Support/lsregister" -u "$1" >/dev/null 2>&1 || true; }   # fails for one that is not registered
trap 'forget "$work/another folder/$name.app"; rm -rf "$work"' EXIT
app="$work/$name.app"
bin="$app/Contents/Resources/bin"
mkdir -p "$app/Contents/MacOS" "$bin"

step "Rust, $config"
cargo_options=(--locked -p oc-ffi)
for program in "${programs[@]}"; do cargo_options+=(-p "$program"); done
parts=$(cargo tree "${cargo_options[@]}" --edges normal --prefix none)
case "$parts" in *oc-testkit* | *oc-ffi-testing*) fail "the tests' own code would become part of the app" ;; esac
[ "$config" = debug ] || cargo_options+=(--release)
# Panic messages would otherwise carry the folders of this Mac. These flags take the place of those in tools/env.sh, so the one
# from there is repeated.
remap="--remap-path-prefix=$root=."$'\x1f'"--remap-path-prefix=$RUSTUP_HOME=rustup"
remap+=$'\x1f'$RUSTFLAGS
CARGO_ENCODED_RUSTFLAGS="$remap" CFLAGS="-ffile-prefix-map=$root=." \
  tools/slot.sh cargo cargo build "${cargo_options[@]}"
/usr/bin/python3 tools/macos_check.py built "$CARGO_TARGET_DIR/$config/libopencross_ffi.a"
cp "$CARGO_TARGET_DIR/$config/libopencross_ffi.a" "$lib/"
for program in "${programs[@]}"; do cp "$CARGO_TARGET_DIR/$config/$program" "$bin/"; done

step "Windows runner"
win/build.sh runner
cp .build/win/oc-runner.exe "$bin/"

step "Swift, $config"
swift_options=(--package-path app --scratch-path ".build/swift/$OC_WP" --cache-path .cache/swift/cache
  --config-path .cache/swift/config --security-path .cache/swift/security -c "$config" --product OpenCross)
export OC_RUST_LIB_DIR="$root/$lib"
built="$(swift build "${swift_options[@]}" --show-bin-path)/OpenCross"
rm -f "$built"                         # Swift does not notice a new Rust library, only a missing program
tools/slot.sh swift swift build "${swift_options[@]}"
cp "$built" "$app/Contents/MacOS/$name"
# What installs updates. Its helpers for sandboxed apps and what only a compiler reads stay out, and as in the app, all is in English.
sparkle="$app/Contents/Frameworks/Sparkle.framework"
mkdir -p "$app/Contents/Frameworks"
ditto "$(dirname "$built")/Sparkle.framework" "$sparkle"
rm -rf "$sparkle/"{Headers,PrivateHeaders,Modules,XPCServices}
rm -rf "$sparkle/Versions/B/"{Headers,PrivateHeaders,Modules,XPCServices,_CodeSignature}
find "$sparkle/Versions/B/Resources" -name '*.lproj' ! -name Base.lproj ! -name en.lproj -prune -exec rm -rf {} +
sparkle_programs=("$sparkle/Versions/B/"{Sparkle,Autoupdate,Updater.app/Contents/MacOS/Updater})
# Not with `ditto --arch`: macOS 27.0 ignores it without a word.
for file in "${sparkle_programs[@]}"; do lipo "$file" -thin arm64 -output "$file"; done

step "Contents"
/usr/bin/python3 tools/bundle/info_plist.py app/Resources/Info.plist brand.toml "$app/Contents/Info.plist"
cp app/Resources/AppIcon.icns "$app/Contents/Resources/"
/usr/bin/python3 tools/bundle/acknowledgements.py "$app/Contents/Resources/Acknowledgements.txt" oc-ffi "${programs[@]}"

step "Signature"
main="$app/Contents/MacOS/$name"
codesign --remove-signature "$main"     # it would no longer fit after the next steps
otool -l "$main" | awk '/LC_RPATH/ { found = 1 } found && $1 == "path" { print $2; found = 0 }' | while read -r path; do
  install_name_tool -delete_rpath "$path" "$main"   # they lead to folders of this Mac
done
install_name_tool -add_rpath @executable_path/../Frameworks "$main"
[ "$config" = debug ] || strip -rSTx "$main" "$bin/opencross-helper" "$bin/opencross-launcher"
xattr -cr "$app"
for program in "${programs[@]}"; do
  codesign -f -s - -o runtime -i "$bundle_id.${program#opencross-}" "$bin/$program"
done
for part in Autoupdate Updater.app; do codesign -f -s - -o runtime "$sparkle/Versions/B/$part"; done
codesign -f -s - -o runtime "$sparkle"
codesign -f -s - -o runtime --entitlements app/Resources/App.entitlements "$app"

step "Checks"
for file in "$main" "$bin/opencross-helper" "$bin/opencross-launcher" "${sparkle_programs[@]}"; do
  [ "$(lipo -archs "$file")" = arm64 ] || fail "$file is not built for Apple silicon"
  known='/usr/lib/|/System/Library/'
  case "$file" in "$main" | */Sparkle) known+='|@rpath/Sparkle\.framework/' ;; esac
  if otool -L "$file" | tail -n +2 | grep -vE "^[[:space:]]+($known)"; then
    fail "$file needs the libraries above, which other Macs do not have"
  fi
done
/usr/bin/python3 tools/macos_check.py built "$main" "$bin/opencross-helper" "$bin/opencross-launcher"
[ "$config" = debug ] || ! grep -rlF -e "$root" -e "$RUSTUP_HOME" "$app" || fail "the files above name folders of this Mac"

ditto -c -k --keepParent "$app" "$work/$name.zip"
# What the other Mac gets: unpacked in some folder, without any access to this one.
copy="$work/another folder"
ditto -x -k "$work/$name.zip" "$copy"
codesign --verify --deep --strict "$copy/$name.app"
away=(sandbox-exec -D "ROOT=$root" -D "COPY=$copy" -p '(version 1) (allow default)
  (deny file-read* (subpath (param "ROOT"))) (allow file-read* file-write* (subpath (param "COPY")))
  (allow file-read-metadata)' env -i HOME="$copy" CFFIXED_USER_HOME="$copy" TMPDIR="$copy/" OPENCROSS_HOME="$copy/home")
(cd / && "${away[@]}" "$copy/$name.app/Contents/Resources/bin/opencross-helper" --version)
(cd / && "${away[@]}" "$copy/$name.app/Contents/MacOS/$name" --demo library --snapshot "$copy/library.png")
[ -s "$copy/library.png" ] || fail "the app does not start from another folder"
# As inside a generated Mac app, with a helper that only prints what it is asked to do.
stub="$copy/stub.app/Contents"
mkdir -p "$stub/MacOS" "$stub/Resources"
cp "$copy/$name.app/Contents/Resources/bin/opencross-launcher" "$stub/MacOS/launcher"
id=00000000-0000-0000-0000-000000000001
printf 'schema = 1\nhelper = "/bin/echo"\nbottle = "%s"\nprogram = "%s"\nstub_version = "1"\n' $id $id >"$stub/Resources/launcher.toml"
said=$(cd / && "${away[@]}" "$stub/MacOS/launcher" --file "/a b")
case "$said" in "launch --bottle $id --program $id "*" --file /a b") ;; *) fail "the launcher asked for: $said" ;; esac

dist=${OC_DIST:-dist}
mkdir -p "$dist"
forget "$root/$dist/$name.app"
rm -rf "${dist:?}/$name.app" "${dist:?}/$name.zip"
mv "$app" "$work/$name.zip" "$dist/"
forget "$root/$dist/$name.app"
echo "ready: $dist/$name.app and $dist/$name.zip"
