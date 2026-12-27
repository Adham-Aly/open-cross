#!/bin/bash
# tools/release/make.sh   Make everything for the release of the version in brand.toml, in dist/release/. Nothing is published.
# Before: the notes of the version in tools/release/notes/<version>.md. The app shows them, and so does the page of the release.
set -euo pipefail
[ $# = 0 ] || { sed -n '2,3s/^# //p' "$0" >&2; exit 64; }
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-release}"
cd "$root"
fail() { echo "release: $*" >&2; exit 1; }
brand() { sed -n "s/^$1 *= *\"\(.*\)\".*/\1/p" brand.toml; }

name=$(brand name) version=$(brand version)
notes="tools/release/notes/$version.md"
[ -s "$notes" ] || fail "$notes is missing: say what is new"
[ "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)" = "$version" ] || fail "Cargo.toml has another version than brand.toml"

out=dist/release
rm -rf "${out:?}"
OC_DIST=$out tools/bundle.sh
built=$(/usr/bin/plutil -extract CFBundleVersion raw "$out/$name.app/Contents/Info.plist")
[ "$built" = "$version" ] || fail "the app says $built"
cp "$notes" "$out/notes.md"
(cd "$out" && shasum -a 256 "$name.zip" >SHA256SUMS && shasum -c SHA256SUMS)
echo "ready in $out, for the release v$version: $name.zip and SHA256SUMS to upload, notes.md as its text."
echo "It has to be the latest release, with $name.zip under exactly this name: that is what the app looks for."
