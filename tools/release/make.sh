#!/bin/bash
# tools/release/make.sh <key>   Make everything for the release of the version in brand.toml, in dist/release/. Nothing is published.
# <key>: the file with the private key that signs updates. It never belongs into this folder.
# Before: the notes of the version in tools/release/notes/<version>.md. The app shows them, and so does the page of the release.
set -euo pipefail
[ $# = 1 ] || { sed -n '2,4s/^# //p' "$0" >&2; exit 64; }
case "$1" in /*) key=$1 ;; *) key=$PWD/$1 ;; esac
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/tools/env.sh" "${OC_WP:-release}"
cd "$root"
fail() { echo "release: $*" >&2; exit 1; }
brand() { sed -n "s/^$1 *= *\"\(.*\)\".*/\1/p" brand.toml; }

name=$(brand name) version=$(brand version)
notes="tools/release/notes/$version.md"
[ -s "$notes" ] || fail "$notes is missing: say what is new"
[ "$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)" = "$version" ] || fail "Cargo.toml has another version than brand.toml"
[ -f "$key" ] || fail "there is no key at $key"
[ "$(stat -f %Lp "$key")" = 600 ] || fail "others may read $key: chmod 600 it"
public=$(swift tools/release/key.swift public "$key")
# An app with another key would refuse every update that comes after it.
[ "$public" = "$(brand update_key)" ] || fail "$key is not the key that brand.toml names"

out=dist/release
rm -rf "${out:?}"
OC_DIST=$out tools/bundle.sh
/usr/bin/python3 - "$out" "$name" "$version" "$(brand repository)" "$notes" "$key" ".build/swift/$OC_WP" <<'PYTHON'
import pathlib, sys
sys.path.insert(0, "tools/release")
sys.dont_write_bytecode = True
import feed
out, name, version, repository, notes, key, build = sys.argv[1:]
archive = pathlib.Path(out, f"{name}.zip")
if (found := feed.info_of(archive)["CFBundleVersion"]) != version:
    sys.exit(f"release: the app says {found}")
url = f"https://github.com/{repository}/releases/download/v{version}/{archive.name}"
signer = feed.Signer(feed.tool(build), key)
feed.write(pathlib.Path(out, "appcast.xml"), archive, url, pathlib.Path(notes).read_text(encoding="utf-8"), signer)
PYTHON
cp "$notes" "$out/notes.md"
(cd "$out" && shasum -a 256 "$name.zip" appcast.xml >SHA256SUMS && shasum -c SHA256SUMS)
echo "ready in $out, for the release v$version: $name.zip, appcast.xml and SHA256SUMS to upload, notes.md as its text."
echo "It has to be the latest release: the app looks for appcast.xml there."
