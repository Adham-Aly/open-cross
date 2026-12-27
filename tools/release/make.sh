#!/bin/bash
# tools/release/make.sh   Make everything for the release of the version in brand.toml, in dist/release/: the app is signed with
# the Developer ID in the keychain and checked by Apple, which takes some minutes. Nothing is published. --unsigned: without both.
# Before: the notes of the version in tools/release/notes/<version>.md. The app shows them, and so does the page of the release.
set -euo pipefail
unsigned=
case "$*" in
  "") ;;
  --unsigned) unsigned=1 ;;
  *) sed -n '2,4s/^# //p' "$0" >&2; exit 64 ;;
esac
export OC_REAL_HOME=${OC_REAL_HOME:-$HOME}      # tools/env.sh gives us another one; the keychain is in this
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-release}"
cd "$root"
fail() { echo "release: $*" >&2; exit 1; }
step() { echo "== $*"; }
brand() { sed -n "s/^$1 *= *\"\(.*\)\".*/\1/p" brand.toml; }
at_home() { env -u CFFIXED_USER_HOME HOME="$OC_REAL_HOME" "$@"; }

name=$(brand name) version=$(brand version)
notes="tools/release/notes/$version.md"
[ -s "$notes" ] || fail "$notes is missing: say what is new"
[ "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)" = "$version" ] || fail "Cargo.toml has another version than brand.toml"

# Before the build, which takes long.
help="tools/release/SIGNING.md says how to set it up. --unsigned makes a release without"
if [ -z "$unsigned" ]; then
  if [ -z "${OC_SIGN_AS:-}" ]; then
    OC_SIGN_AS=$(at_home security find-identity -v -p codesigning | sed -n 's/^ *[0-9]*) \([0-9A-F]*\) "Developer ID Application: .*/\1/p')
  fi
  case "$OC_SIGN_AS" in
    "") fail "the keychain has no valid Developer ID Application certificate with its key. $help" ;;
    *[!0-9A-F]*) fail "the keychain has several Developer ID Application certificates. Name one: OC_SIGN_AS=<its SHA-1>. $help" ;;
  esac
  export OC_SIGN_AS
  said=$(at_home xcrun notarytool history --keychain-profile "$name" 2>&1) || fail "Apple's notary does not accept the login \"$name\":
$(tail -n 3 <<<"$said")
$help"
else
  unset OC_SIGN_AS
fi

out=dist/release
app="$out/$name.app" zip="$out/$name.zip"
rm -rf "${out:?}"
OC_DIST=$out tools/bundle.sh
built=$(/usr/bin/plutil -extract CFBundleVersion raw "$app/Contents/Info.plist")
[ "$built" = "$version" ] || fail "the app says $built"

if [ -z "$unsigned" ]; then
  work=$(mktemp -d "${TMPDIR}notary.XXXXXX")
  trap 'rm -rf "$work"' EXIT
  # Until Apple has accepted the app, there is nothing here that could be published by mistake.
  mv "$zip" "$work/$name.zip"

  step "Apple's notary"
  answer="$work/answer.txt"
  at_home xcrun notarytool submit "$work/$name.zip" --keychain-profile "$name" --wait 2>&1 | tee "$answer" ||
    fail "the app could not be checked by Apple. If an ID is above, \`xcrun notarytool info <ID> --keychain-profile $name\` says how far it is"
  if ! grep -qE '^ *status: Accepted *$' "$answer"; then
    id=$(sed -n 's/^ *id: *//p' "$answer" | head -n 1)
    [ -z "$id" ] || at_home xcrun notarytool log "$id" --keychain-profile "$name" >&2 || true
    fail "Apple did not accept the app. The reasons are above"
  fi
  xcrun stapler staple "$app" || fail "Apple's ticket could not be attached to the app"
  ditto -c -k --keepParent "$app" "$zip"

  step "What people get"
  ditto -x -k "$zip" "$work/unpacked"
  copy="$work/unpacked/$name.app"
  codesign --verify --deep --strict --verbose=2 "$copy" || fail "the signature is broken"
  xcrun stapler validate "$copy" || fail "Apple's ticket is missing"
  said=$(spctl --assess --type execute --verbose=2 "$copy" 2>&1) || fail "macOS would not open the app: $said"
  echo "$said"
  grep -qx 'source=Notarized Developer ID' <<<"$said" || fail "macOS does not see that Apple has checked the app"
fi

cp "$notes" "$out/notes.md"
(cd "$out" && shasum -a 256 "$name.zip" >SHA256SUMS && shasum -c SHA256SUMS)
echo "ready in $out, for the release v$version: $name.zip and SHA256SUMS to upload, notes.md as its text."
echo "It has to be the latest release, with $name.zip under exactly this name: that is what the app looks for."
[ -z "$unsigned" ] || echo "It is NOT signed with a Developer ID: macOS refuses to open it until a person allows it in System Settings."
