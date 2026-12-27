"""Games without an installer really start: with the library of their engine, their data, and the arguments somebody noted."""
import json

import _games
from _games import GREEN, GREY, RED, Exe

OPENS_WINDOWS = True

# As GOG's installers write it. Another one belongs to an extra.
NOTE = {"gameId": "1", "name": "Old Quest", "playTasks": [
    {"type": "FileTask", "path": "manual.pdf"},
    {"isPrimary": True, "type": "FileTask", "path": r"DOSBOX\DOSBox.exe", "workingDir": "DOSBOX",
     "arguments": r"-conf ..\quest.conf -noconsole"},
]}
EXTRA = {"gameId": "0", "name": "Soundtrack", "playTasks": []}


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac, t.home / "compiler", t.fake)
    shapes = _games.shapes(maker)
    for name in ("unity, mono", "unreal", "the game far inside", "odd letters"):
        folder = maker.game(shapes[name].folder, shapes[name].files)
        start(t, folder)
        if name == "unreal":  # also the game itself, without the small program at the top
            start(t, folder / "SkyRun/Binaries/Win64/SkyRun-Win64-Shipping.exe")
        if name == "the game far inside":
            start(t, folder / shapes[name].picks)

    # Its own program is of no use without what the batch file at the top gives it.
    folder = maker.game("Valley View 1.0", {
        "valley.bat": "@echo off\r\ncd %~dp0/bin\r\nstart browser.exe -config ../data/launcher.xml\r\n",
        "bin/browser.exe": Exe(arguments="-config ../data/launcher.xml", data=r"..\data\launcher.xml"),
        "bin/Valley.exe": Exe("Valley View", icon=GREY, arguments="-everything"), "data/launcher.xml": "x",
        "unins000.exe": Exe(icon=GREY), "icon.ico": _games.icon(GREEN),
    })
    # The stand-in of the engine cannot run batch files.
    program = install(t, folder) if t.fake else start(t, folder, is_heard=False)
    t.check(t.entry(program)["target"]["path"].endswith("valley.bat"), "the batch file was not chosen")
    t.equal((program["name"], _games.icon_of(program)), ("Valley View", GREEN), "name and icon")

    program = start(t, maker.game("oq", {
        "DOSBOX/DOSBox.exe": Exe("DOSBox", icon=RED, arguments=r"-conf ..\quest.conf -noconsole", data=r"..\quest.conf"),
        "quest.conf": "x", "goggame-1.info": json.dumps(NOTE), "goggame-0.info": json.dumps(EXTRA),
    }))
    t.equal(program["name"], "Old Quest", "name from the note of the shop")


def install(t, path):
    return t.program(t.ocx("install", path, "--choose", "suggested", "--wait", limit=t.patience)["added"][0])


def start(t, path, is_heard=True):
    """A game that misses something ends before it shows a window. What one says that `start` has started reaches no log."""
    program = install(t, path)
    t.open(program)
    t.equal(t.wait_ended(program)["outcome"], "ended", f"the end of {program['name']}")
    if is_heard and not t.fake:
        t.check("game: has everything" in t.logs(program), f"{program['name']} misses something:\n{t.logs(program)[-2000:]}")
    t.nothing_runs()
    return program
