"""The programs of an earlier version and of the later one that replaces it, for scenarios that open a library with both.

The earlier version is the one with the given tag. As long as nothing was released there is no tag: then the programs of today are
the earlier ones, and the later ones are built from the same source with a higher version number.
"""
import contextlib
import os
import pathlib
import re
import shutil
import subprocess
import sys

import cleanup

ROOT = cleanup.ROOT
KEPT = ROOT / ".build/earlier"
VERSION = re.compile(r'^version = "(.+?)"', re.MULTILINE)
SOURCE = ("Cargo.toml", "Cargo.lock", "brand.toml", "crates", "bins", "third_party", "tools", "win")


def versions(programs):
    """The folders with the programs of the earlier version and of the later one, after `lay_out`."""
    return programs / "earlier", programs / "later"


def why_not(tag, engine):
    """Why a scenario that begins with this version cannot run here, or None. `engine`: the one that this Mac gets."""
    commit = _commit(tag)
    if not commit:
        if tag == f"v{_version()}":
            return None
        return f"begins with {tag}, and this copy of the project does not have its tag: git fetch --tags"
    known = _git("show", f"{commit}:crates/oc-engine/data/engines.toml")
    if f'id = "mach9-{engine}"' not in known.splitlines():
        return f"begins with {tag}, which does not know the engine {engine}"
    return None


@contextlib.contextmanager
def built(tag, names):
    """The programs of the version that is not the working copy. To be used before that is built: both builds share one folder,
    so that what they have in common is there once, and the one that comes last is what is found there afterwards."""
    if commit := _commit(tag):
        yield _of_commit(commit, names)
        return
    done = pathlib.Path(os.environ["TMPDIR"]) / f"later-{os.getpid()}"
    try:
        _with_a_higher_number(done, names)
        yield done
    finally:
        shutil.rmtree(done, ignore_errors=True)


def lay_out(tag, other, programs):
    """Adds both versions to `programs`, which holds those of the working copy. `other`: what `built` gave."""
    earlier, later = versions(programs)
    if _commit(tag):
        earlier.symlink_to(other)
        later.symlink_to(programs)
    else:
        earlier.symlink_to(programs)
        later.symlink_to(other)
        (other / "windows").symlink_to(programs / "windows")


def _with_a_higher_number(done, names):
    major, minor, patch = _version().split(".")
    print("building the programs once more with a higher version number", flush=True)
    files = _git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *SOURCE).split("\0")
    with _source("later") as source:
        for name in files:
            if name and os.path.lexists(ROOT / name):  # Git also names files that were deleted since the last commit
                (source / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(ROOT / name, source / name, follow_symlinks=False)
        for name in ("Cargo.toml", "brand.toml"):
            file = source / name
            file.write_text(VERSION.sub(f'version = "{major}.{minor}.{int(patch) + 1}"', file.read_text(), count=1))
        # Not --locked: Cargo.lock names the version as well.
        _build(source, done, names, "--offline")


def _of_commit(commit, names):
    """Built once for all runs. The source comes out of Git; the working copy is not touched."""
    kept = KEPT / commit
    with _source(commit) as source:
        if kept.exists():
            return kept
        print(f"building the programs of {commit}, once for all runs", flush=True)
        archive = source.with_suffix(".tar")
        try:
            _git("archive", "--output", archive, commit)
            _run(["/usr/bin/tar", "-xf", archive, "-C", source])
        finally:
            archive.unlink(missing_ok=True)
        new = KEPT / f".{commit}"
        shutil.rmtree(new, ignore_errors=True)
        _build(source, new, names, "--locked")
        _run([source / "win/build.sh", "runner"], env={**os.environ, "OC_LLVM_MINGW": str(ROOT / ".tools/llvm-mingw")})
        (new / "windows").mkdir()
        shutil.copy2(source / ".build/win/oc-runner.exe", new / "windows")
        new.rename(kept)
    return kept


@contextlib.contextmanager
def _source(name):
    """An empty folder for the source, always the same one, so that Cargo knows again what it has built. For one run at a time."""
    source = pathlib.Path(os.environ["TMPDIR"]) / f"source-{name}"
    with cleanup.locked(ROOT / ".build/earlier.lock"):
        shutil.rmtree(source, ignore_errors=True)
        source.mkdir(parents=True)
        try:
            yield source
        finally:
            shutil.rmtree(source)


def _build(source, to, names, *flags):
    packages = [word for name in names for word in ("-p", name)]
    _run([ROOT / "tools/slot.sh", "cargo", "cargo", "build", "--quiet", *flags, *packages], cwd=source)
    to.mkdir(parents=True)
    for name in names:
        shutil.copy2(pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "debug" / name, to)


def _version():
    return VERSION.search((ROOT / "Cargo.toml").read_text())[1]


def _commit(tag):
    question = ["/usr/bin/git", "-C", ROOT, "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}^{{commit}}"]
    return subprocess.run(question, capture_output=True, text=True).stdout.strip()


def _git(*words):
    return _run(["/usr/bin/git", "-C", ROOT, *words])


def _run(command, **options):
    done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **options)
    if done.returncode:
        sys.exit(f"{done.stdout}\ne2e: `{' '.join(map(str, command))}` failed")
    return done.stdout
