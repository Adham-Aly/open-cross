#!/usr/bin/python3
"""acknowledgements.py <output> <package>...   List the software inside the app, with its licence texts.

Reads `cargo metadata` of the workspace in the current folder and follows what the named packages link, and the Swift
packages of the build that tools/env.sh names. Run it after the Swift build, which downloads their licence texts.
"""
import json
import os
import re
import subprocess
import sys
from pathlib import Path

LICENCE_FILE = re.compile(r"(licen[cs]e|copying|notice|copyright|unlicense)", re.IGNORECASE)
LINE = "=" * 78


def linked_packages(names):
    """Every package of others that ends up in the binaries of `names`: no build or test tools."""
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "aarch64-apple-darwin"],
            check=True, stdout=subprocess.PIPE,
        ).stdout
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    todo = [identifier for identifier, package in packages.items() if package["name"] in names]
    if len(todo) != len(names):
        sys.exit(f"acknowledgements: not all of these packages exist: {' '.join(names)}")
    seen = set()
    while todo:
        identifier = todo.pop()
        if identifier in seen:
            continue
        seen.add(identifier)
        for dependency in nodes[identifier]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                todo.append(dependency["pkg"])
    third_party = Path(metadata["workspace_root"], "third_party")
    found = (packages[identifier] for identifier in seen)
    others = [p for p in found if p["source"] or third_party in Path(p["manifest_path"]).parents]
    return sorted(others, key=lambda package: (package["name"], package["version"]))


def licence_files(package):
    folder = Path(package["manifest_path"]).parent
    named = [folder / package["license_file"]] if package["license_file"] else []
    found = sorted(path for path in folder.iterdir() if path.is_file() and LICENCE_FILE.match(path.name))
    return list(dict.fromkeys(path.resolve() for path in named + found if path.suffix not in (".rs", ".html")))


def standard_texts():
    """Texts for packages that name their licence but come without its text. Rust's documentation has most of them."""
    command = ["rustc", "--print", "sysroot"]
    sysroot = Path(subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout.strip())
    folders = [sysroot / "share/doc/rust/licenses", Path(__file__).parent / "licences"]
    return {path.stem: path for folder in folders for path in sorted(folder.glob("*.txt"))}


def texts_of(package, standard):
    files = licence_files(package)
    if not files:
        files = [standard[name] for name in re.split(r"[^\w.+-]+", package["license"] or "") if name in standard]
    if not files:
        sys.exit(f"acknowledgements: no licence text for {package['name']} ({package['license']}): add it to tools/bundle/licences")
    return files


def swift_packages():
    """The finished frameworks that app/Package.swift names, as (title, licence, address, files)."""
    manifest = Path("app/Package.swift").read_text(encoding="utf-8")
    parts = []
    for name, address, version in re.findall(r'name: "(\w+)", url: "(https://[^"]+)/releases/download/([^/"]+)/', manifest):
        folder = Path(".build/swift", os.environ["OC_WP"], "artifacts/app", name)
        files = sorted(p for p in folder.glob("*") if p.is_file() and LICENCE_FILE.match(p.name))
        if not files:
            sys.exit(f"acknowledgements: no licence text for {name} in {folder}: build the interface first")
        parts.append((f"{name} {version}", "MIT and others", address, files))
    if len(parts) != manifest.count(".binaryTarget("):
        sys.exit("acknowledgements: app/Package.swift names a framework in a form that is not known here")
    return parts


def compiler_parts(standard):
    """What the two compilers put into our programs, as (title, licence, address, files)."""
    mingw = Path(".tools/llvm-mingw")
    return [
        (
            "Rust standard library, copyright The Rust Project Contributors", "MIT OR Apache-2.0",
            "https://github.com/rust-lang/rust", [standard["MIT"], standard["Apache-2.0"]],
        ),
        (
            "mingw-w64 runtime and LLVM compiler-rt, in the Windows helper program", "ZPL-2.1 and others; Apache-2.0 WITH LLVM-exception",
            "https://github.com/mstorsjo/llvm-mingw",
            [mingw / "x86_64-w64-mingw32/share/mingw32/COPYING.MinGW-w64-runtime.txt", mingw / "LICENSE.TXT"],
        ),
    ]


def downloads():
    """What the app fetches while it is used, unchanged from its publisher. None of it is inside the app."""
    runtimes = Path("crates/oc-help/data/runtimes.toml").read_text(encoding="utf-8")
    names = dict.fromkeys(re.findall(r'^name = "(.+)"$', runtimes, re.MULTILINE))
    dotnet = [name for name in names if name.startswith(".NET")]
    others = [name for name in names if name not in dotnet]
    if not dotnet or not others:
        sys.exit("acknowledgements: found no Microsoft components in oc-help")
    return [
        "Not inside this app: it downloads the following from the publishers, unchanged, when they are needed.",
        "",
        "Windows engine: Mach9, by Alexander Theißen",
        "    Zlib for its own code. It contains, each under its own licence:",
        "    Wine, DXMT, vkd3d-proton, GStreamer, FFmpeg, GLib (LGPL 2.1 or later), FEX (MIT),",
        "    Mesa's KosmicKrisp (MIT and others), GnuTLS, GMP, Nettle and other libraries (LGPL, GPL and others),",
        "    and on macOS 27 Mullion (LGPL 2.1) and Wine Mono",
        "    https://github.com/athei/mach9",
        "    On macOS 27 all licence texts are in the engine's folder share/licenses (Settings, Engine Licenses), and",
        "    SOURCES.md there names the source code of the LGPL and GPL parts. The engine for macOS 26 brings only a few of",
        "    these texts; what it was built from is at https://github.com/athei/mach9/tree/v0.4.0",
        "Wine Mono 11.3.0, for .NET Framework programs",
        "    MIT, LGPL, Ms-PL and others; one library GPL with an exception",
        "    https://github.com/wine-mono/wine-mono",
        "Wine Gecko 2.47.4, for web pages inside Windows programs",
        "    MPL-2.0 and others",
        "    https://dl.winehq.org/wine/wine-gecko/2.47.4/",
        "Microsoft components: " + ", ".join(others),
        "    Microsoft's own terms, which each download contains",
        "    https://www.microsoft.com/download",
        "Microsoft " + ", ".join(dotnet),
        "    MIT; some files under Microsoft's own terms",
        "    https://dotnet.microsoft.com",
        "Steam, only when you add it",
        "    Valve's own terms, which Steam shows",
        "    https://store.steampowered.com/about/",
    ]


def main():
    output, names = sys.argv[1], sys.argv[2:]
    standard = standard_texts()
    parts = [
        (f"{p['name']} {p['version']}", p["license"] or "see its text", p["repository"] or "", texts_of(p, standard))
        for p in linked_packages(names)
    ] + swift_packages() + compiler_parts(standard)

    texts = {}  # the same text, however it is wrapped -> (text, who uses it)
    lines = [
        "OpenCross would not exist without two projects of others:",
        "",
        "Wine, by the Wine project authors, runs the Windows programs. https://www.winehq.org",
        "Mach9, by Alexander Theißen, is the build of Wine for Apple silicon that OpenCross uses. https://github.com/athei/mach9",
        "",
        "OpenCross belongs to neither of them.",
        "",
        LINE,
        Path("LICENSE").read_text(encoding="utf-8").strip(),
        "",
        LINE,
        "This app contains the software listed here. The licence texts follow the list. The source code of each part is at its",
        "address; packages under MPL-2.0 are used unchanged.",
        "",
    ]
    for title, licence, address, files in parts:
        lines.append(f"{title}\n    {licence}\n    {address}".rstrip())
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").strip()
            texts.setdefault(" ".join(text.split()), (text, []))[1].append(title)
    lines += ["", LINE, *downloads()]
    for text, users in texts.values():
        lines += ["", LINE, "Used by: " + ", ".join(users), "", text]
    Path(output).write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
