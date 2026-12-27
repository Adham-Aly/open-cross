"""Removing all data: it says by name what goes, programs end, nothing of ours is left, a killed one is finished, and files stay unless told."""
import shutil
import time

import cleanup
from _library import Copy, files

OPENS_WINDOWS = True
LIMIT = 3600

KILLS = 8
SAVE = r"C:\users\user\AppData\LocalLow\Maker\Game\save.dat"
LETTER = r"C:\users\user\Documents\letter.txt"
# What macOS keeps for an app. A copy for development, like this one, has no business there.
ACCOUNT = {
    "Library/Caches/local.opencross.app/x": "theirs",
    "Library/HTTPStorages/local.opencross.app/x": "theirs",
    "Library/Preferences/local.opencross.app.plist": "theirs",
    "Library/Logs/DiagnosticReports/OpenCross-2026-12-26-111353.ips": '{}\n{"coalitionName": "local.opencross.app"}',
}


def scenario(t):
    account = t.mac / "Account"
    for name, text in ACCOUNT.items():
        write(account / name, text)
    t.environment.update(HOME=str(account), CFFIXED_USER_HOME=str(account))
    t.set_up()
    program = fill(t)
    theirs = [t.launchers / "Read me.txt", t.support / "My notes.txt", t.support / "bottles/Copy/a.txt"]
    for file in theirs:
        write(file, "mine")
    copy, mac = Copy(t), files(t.mac)

    t.open(program)
    servers = [cleanup.server_folder(tree) for tree in cleanup.trees(t.support)]
    view = t.ocx("remove-everything", "--show")
    what_it_says(t, view, program, theirs)
    stays = t.ocx("remove-everything", limit=t.patience)
    t.equal(paths(stays), paths(view["stays"]), "what stays")
    gone(t, theirs)
    t.equal([str(server) for server in servers if server.exists()], [], "folders of the engine's sessions")
    t.equal(kept(t), {"letter.txt": ["Dear reader"], "save.dat": ["level 3"]}, "files of the person")

    # A new start is a first one. What was kept is found again, and goes when the person wants that.
    if t.fake:
        t.ocx("setup")
    else:
        t.set_up()
    t.equal(t.programs(), [], "programs after a new start")
    program = t.install(t.fixtures.setup("nsis"))
    for place, text in ((LETTER, "Dear reader"), (SAVE, "level 3")):
        t.equal(t.mac_path(program, place).read_text(), text, f"{place} after installing again")
    t.open_from_finder(program)
    t.ocx("wait", program["id"], "--until", "window")
    t.ocx("remove-everything", "--files", limit=t.patience)
    gone(t, theirs)
    t.check(not t.files.exists(), "the folder for files is still there")

    of_an_early_build(t, copy, theirs)
    for flags in ((), ("--files",)):
        killed(t, copy, theirs, flags)
    t.equal(files(t.mac), mac, "the person's own folders, and what macOS keeps for the account")


def fill(t):
    """Two programs. Returns the first."""
    program = t.install(t.fixtures.setup("nsis"))
    t.install(t.fixtures.setup("inno", name="Fx Second"))
    write(t.mac_path(program, LETTER), "Dear reader")
    write(t.mac_path(program, SAVE), "level 3")
    return t.program(program["id"])


def what_it_says(t, view, program, theirs):
    named = lambda kind, items: sorted(name for item in view[items] if item["kind"] == kind for name in item["names"])
    names = sorted(each["name"] for each in t.programs())
    t.equal(named("program", "goes"), names, "programs that go")
    t.check(named("files", "with_files") == names, f"files that go with them: {view['with_files']}")
    t.equal([item["count"] for item in view["goes"] if item["kind"] == "launchers"], [2], "Mac apps that go")
    t.equal(view["running"], [program["bottle_name"]], "what runs")
    t.equal(paths(view["stays"]), sorted(str(outermost(t, file).resolve()) for file in theirs), "what stays")
    outside = [item for item in view["goes"] + view["stays"] if item["kind"] in ("caches", "crash-reports", "shared-caches")]
    t.equal(outside, [], "what macOS keeps for the account")


def of_an_early_build(t, copy, theirs):
    """The first test builds noted less: nobody knows whose the shader caches are, when an install was ready, and whose the
    folder of Steam is, which therefore stays. A program that they deleted has left its folders."""
    copy.put_back()
    (t.support / "shader-caches").unlink(missing_ok=True)
    for receipt in (t.support / "bottles").glob("*/receipts/*.toml"):
        lines = receipt.read_text().splitlines(keepends=True)
        receipt.write_text("".join(line for line in lines if not line.startswith(("ready", "first_ready"))))
    steam = t.files / "Games/Steam/Steam"
    write(steam / "steam.exe", "steam")
    write(steam / "steamapps/common/Half/half.exe", "half")
    for folder in ("Documents", "Downloads", "Saved Games"):
        write(t.files / "Files/Old" / folder / "a.txt", "old")
    t.equal(len(t.programs()), 2, "programs")

    view = t.ocx("remove-everything", "--show")
    t.check(not any(item["kind"] == "steam-games" for item in view["with_files"]), "a folder of Steam that nobody knows goes")
    t.equal(paths(item for item in view["stays"] if item["kind"] == "steam-folder"), [str(steam.resolve())], "Steam's folders")
    left = [item["names"] for item in view["with_files"] if item["kind"] == "left-files"]
    t.equal(left, [["Old"]], "folders of programs that were deleted")
    t.ocx("remove-everything", "--files", limit=t.patience)
    left = sorted(str(path.relative_to(steam)) for path in t.files.rglob("*") if path.is_file())
    t.equal(left, ["steam.exe", "steamapps/common/Half/half.exe"], "files")
    shutil.rmtree(t.files)
    gone(t, theirs)


def killed(t, copy, theirs, flags):
    """Killed at any moment, it has not begun and everything is as before, or the next start finishes it."""
    copy.put_back()
    began = time.monotonic()
    t.ocx("remove-everything", *flags, limit=t.patience)
    usual = time.monotonic() - began
    saved = {"letter.txt": ["Dear reader"], "save.dat": ["level 3"]}
    for number in range(KILLS):
        copy.put_back()
        call = t.start("remove-everything", *flags)
        time.sleep(usual * number / KILLS)
        call.kill()
        programs = t.programs()
        t.check(len(programs) in (0, 2), f"half of the library is left: {programs}")
        if programs:
            for program in programs:
                t.check(t.mac_path(program, r"C:\windows").is_dir(), f"the tree of {program['name']} is gone")
            t.equal(everywhere(t), saved, "files of the person when nothing was removed")
            t.equal(unfinished(t), [], "copies that nobody needs")
            t.ocx("remove-everything", *flags, limit=t.patience)
        else:
            # The start that has finished it left an empty library.
            t.equal([path.name for path in (t.support / "bottles").glob("*")], ["Copy"], "bottles")
            t.ocx("remove-everything", limit=t.patience)
        gone(t, theirs)
        t.equal(kept(t), {} if flags else saved, "files of the person")


# ---- what is there ----


def gone(t, theirs):
    """Nothing is left in our folders but the person's files and what was never ours, and nothing comes back."""
    t.nothing_runs()
    left = lambda: sorted(name for name in files(t.home) if name.startswith(("support/", "launchers/")))
    t.stays("our data is gone", lambda: left() == sorted(str(file.relative_to(t.home)) for file in theirs), 5)
    t.check(not (t.support / "engines").exists(), "the engine is still there")
    t.equal(unfinished(t), [], "what was never finished")


def unfinished(t):
    return sorted(path.name for path in (t.files / "Files").glob(".*") if path.name != ".DS_Store")


def kept(t):
    """{name: contents} of the letters and saves in the folder for files."""
    return texts(t.files.rglob("*"))


def everywhere(t):
    """The same with those inside of the bottles. A file that a link leads to counts once."""
    found = {path.resolve() for top in (t.files, t.support / "bottles") for path in top.rglob("*")}
    return texts(sorted(found))


def texts(found):
    all = {}
    for path in found:
        if path.name in ("letter.txt", "save.dat") and path.is_file():
            all.setdefault(path.name, []).append(path.read_text())
    return dict(sorted(all.items()))


def outermost(t, file):
    """The part of its path that is not ours: files in a folder of the person's are not named one by one."""
    places = (t.launchers, t.support, t.support / "bottles")
    return next(path for path in (file, *file.parents) if path.parent in places)


def paths(items):
    return sorted(item["path"] for item in items)


def write(file, text):
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(text)
