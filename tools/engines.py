#!/usr/bin/python3
"""Asks the app's table of engines (crates/oc-engine/data/engines.toml) for the tools and tests.

tools/engines.py version              The engine that this Mac gets, such as 0.9.0-rc.1. $OPENCROSS_TEST_MAC answers for the Mac, as
                                      in the app's debug builds
tools/engines.py versions             All of them, the newest first
tools/engines.py mac <version>        For $OPENCROSS_TEST_MAC: a Mac that gets this engine
tools/engines.py signed <version>     The app in the engine's folder that carries the signature
tools/engines.py files <version>      What a setup downloads, a line for each: archive, mono or gecko; name; SHA-256; address
"""
import os
import pathlib
import platform
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools/e2e/lib"))
import tomlfile  # noqa: E402

TEST_MAC = "OPENCROSS_TEST_MAC"
PREFIX = "mach9-"


def table():
    """The entries by version, the newest first."""
    entries = tomlfile.load(ROOT / "crates/oc-engine/data/engines.toml")["engine"]
    return {entry["id"][len(PREFIX):]: entry for entry in entries}


def identity():
    """The bundle ID by which macOS knows every program of the engine."""
    code = (ROOT / "crates/oc-engine/src/releases.rs").read_text(encoding="utf-8")
    return re.search(r'pub const IDENTITY: &str = "(.+?)";', code)[1]


def _numbers(version):
    return [int(number) for number in version.split(".")]


def _runs(entry, macos):
    before = entry["macos"].get("before")
    return _numbers(entry["macos"]["from"]) <= _numbers(macos) and not (before and _numbers(before) <= _numbers(macos))


def macos():
    """The version of macOS that the app finds: this Mac's, or the one a test has given."""
    given = os.environ.get(TEST_MAC, "").split()
    return given[0] if given else platform.mac_ver()[0]


def this_macs():
    """The same choice as the app's (`oc_engine::engine_id`)."""
    for version, entry in table().items():
        if _runs(entry, macos()):
            return version
    sys.exit(f"engines: none runs on macOS {macos()}")


def mac_for(version):
    return f"{table()[version]['macos']['from']} arm64 yes"


def files(version):
    entry = table()[version]
    found = [(kind, entry[kind]) for kind in ("archive", "mono") if kind in entry]
    found += [("gecko", entry["gecko"][kind]) for kind in ("x86", "x64")]
    return "\n".join("\t".join((kind, d["file_name"], d["sha256"], d["url"])) for kind, d in found)


def choices():
    """For `--engine` of the tests: the stand-in, the engine that this Mac gets, or one of the table."""
    return ("fake", "real", *table())


def choose(engine):
    """Makes everything that is started from here take this one of the choices. Returns `fake` or `real`."""
    if engine not in table():
        return engine
    os.environ[TEST_MAC] = mac_for(engine)
    return "real"


def main(words):
    if words == ["version"]:
        return this_macs()
    if words == ["versions"]:
        return "\n".join(table())
    asked = {"mac": mac_for, "signed": lambda version: table()[version]["signed"], "files": files}
    if len(words) != 2 or words[0] not in asked:
        sys.exit(__doc__)
    if words[1] not in table():
        sys.exit(f"engines: {words[1]} is not one of {', '.join(table())}")
    return asked[words[0]](words[1])


if __name__ == "__main__":
    print(main(sys.argv[1:]))
