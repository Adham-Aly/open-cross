"""OpenTTD: the zip, its folder, the .exe in it, the installer; gets its graphics, plays, saves, opens again and goes on."""
import zipfile

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)

TITLE = "OpenTTD"
ZIP, INSTALLER = "openttd-16.0-windows-win64.zip", "openttd-16.0-windows-win64.exe"
SIZE = "size:1142,770"  # that of its first window on this Mac; the places below belong to it
GREY, RED, ORANGE, GREEN = "848480", "e40000", "fcb030", "509c34"
MENU = f"until:625,183,{ORANGE}"
FILE_MENU = ("click:174,16", f"until:230,98,{GREY}", "wait:300")  # on a busy Mac it takes a while


def scenario(t):
    t.set_up()
    with zipfile.ZipFile(real.file(ZIP)) as archive:
        archive.extractall(t.mac)
    folder = t.mac / ZIP.removesuffix(".zip")
    for path in (folder, folder / "openttd.exe"):
        added = t.ocx("install", path, "--wait", limit=t.patience)["added"]
        t.equal(len(added), 1, f"programs added for {path.name}")
        real.check_entry(t, t.program(added[0]), "OpenTTD", "openttd.exe")
        t.ocx("remove", added[0])
    installed = real.install(t, INSTALLER)
    real.check_entry(t, installed, "OpenTTD", "openttd.exe", "nsis", True)
    t.ocx("remove", installed["id"])

    program = real.install(t, ZIP)
    real.check_entry(t, program, "OpenTTD", "openttd.exe")
    real.no_links(t, program)
    saved = with_saved_game(t, program)
    go_on(t, program)
    t.check(saved.exists(), "the saved game is gone")


def with_saved_game(t, program):
    """Starts it for the first time, plays, saves and quits. Returns the saved game."""
    own = real.documents(t, program) / "OpenTTD"
    real.open_it(t, program)
    download = (SIZE, f"until:390,390,{GREY}", "wait:500", "click:470,411")
    # A message that sounds are missing stands in front of the question about a survey: closed, and "No".
    questions = (f"until:380,350,{RED}", "wait:500", "click:368,328", f"until:365,440,{GREY}", "click:474,427", MENU)
    real.play(t, program, TITLE, *download, *questions, limit=240)
    t.check(list(own.glob("content_download/baseset/*.tar")), "it did not get its graphics")

    start = ("click:566,191", f"until:300,563,{GREEN}", "wait:500", "click:566,563")
    real.play(t, program, TITLE, *start, f"until:75,727,{GREY}", "wait:3000")
    real.picture(t, program, TITLE, "openttd")
    real.check_running(t, program, TITLE)
    save = (*FILE_MENU, "click:200,44", f"until:850,400,{GREY}", "wait:500", "key:enter")
    real.play(t, program, TITLE, *save)
    saved = t.wait_for("the saved game", lambda: list(own.glob("save/*.sav")))[0]
    leave(t, program)
    return saved


def go_on(t, program):
    """Opens it and loads the saved game from its own list."""
    real.open_it(t, program)
    load = (SIZE, MENU, "wait:500", "click:566,296", f"until:850,400,{GREY}", "wait:500", "click:310,293", "click:835,567")
    real.play(t, program, TITLE, *load, f"until:75,727,{GREY}")
    real.picture(t, program, TITLE, "openttd-continued")
    leave(t, program)


def leave(t, program):
    real.play(t, program, TITLE, *FILE_MENU, "click:176,112", f"until:395,410,{RED}", "wait:500", "click:637,394")
    real.quits(t, program)
