"""Games in archives of other kinds than zip: added like a zip, also with odd names and in parts; one that was cut off, lacks a
part or needs a password leaves nothing."""
import subprocess
from pathlib import Path

import _games

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac, t.home / "compiler", t.fake)
    shapes = _games.shapes(maker)
    for name in ("unity, mono", "odd letters", "java"):
        folder = maker.game(shapes[name].folder, shapes[name].files)
        archive = pack(t, folder, f"{name.split(',')[0]}-win.7z")
        t.equal(t.ocx("inspect", archive)["action"], "open", f"what is offered for {archive.name}")
        _games.check(t, name, shapes[name], add(t, archive, shapes[name]))

    # One in another, as some sites give them out.
    shape = shapes["electron"]
    outer = t.mac / "outer"
    outer.mkdir()
    pack(t, maker.game(shape.folder, shape.files), "outer/notes.7z")
    _games.check(t, "one in another", shape, add(t, pack(t, outer, "outer.7z"), shape))

    # In parts. Whichever is taken stands for all of them.
    whole = pack(t, folder, "whole.7z").read_bytes()
    size = len(whole) // 3 + 1
    parts = [t.mac / f"parts.7z.{number:03}" for number in (1, 2, 3)]
    for number, part in enumerate(parts):
        part.write_bytes(whole[number * size:][:size])
    _games.check(t, "in parts", shapes["java"], add(t, parts[1], shapes["java"]))

    # The last part is missing, a download was cut off, and one needs a password, which only the app can ask for.
    parts[2].unlink()
    broken = t.mac / "broken.7z"
    broken.write_bytes(whole[:-100])
    samples = Path(__file__).parents[3] / "crates/oc-archive/tests/files"
    before = t.ocx("list")
    t.ocx_fails("archive-part-missing", "install", parts[0], "--wait")
    t.equal(t.ocx_fails("archive-unreadable", "install", broken, "--wait")["params"]["file"], "broken.7z", "which one is damaged")
    t.ocx_fails("archive-locked", "install", samples / "locked-names.7z", "--wait")
    t.equal(t.ocx("list"), before, "the library after a fault")
    t.nothing_left_of_jobs()


def add(t, archive, shape):
    """Several programs in it are a question, which is answered like the best guess."""
    return t.ocx("install", archive, "--choose", Path(shape.picks).name, "--wait", limit=t.patience)


def pack(t, folder, name):
    archive = t.mac / name
    command = ["/usr/bin/bsdtar", "--format", "7zip", "-cf", archive, "-C", folder.parent, folder.name]
    subprocess.run(command, check=True, env={"LC_ALL": "en_US.UTF-8"}, timeout=60)
    return archive
