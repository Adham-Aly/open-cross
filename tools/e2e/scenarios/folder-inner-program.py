"""The .exe inside a game's folder, dropped: its whole folder comes along, but not a room full of other things."""
import shutil

import _games
from _games import GREY, RED, Exe

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac / "from a PC", t.home / "compiler", t.fake)
    for name, shape in _games.shapes(maker).items():
        folder = maker.game(shape.folder, shape.files)
        job = t.ocx("install", folder / shape.picks, "--wait", limit=t.patience)
        _games.check(t, name, shape, job)

    # The program lies loose among installers and archives. Its library and its data come along, nothing else.
    game = Exe("Loose Game", icon=RED, engine="engine.dll")
    library = maker.library("engine.dll")
    room = maker.game("Installers", {
        "loose.exe": game, "engine.dll": library, "loose.pak": "x", "holiday.jpg": "x",
        "backup.iso": "x", "disc.iso": "x", "office.dmg": "x", "Doom/Doom.exe": Exe("Doom", icon=GREY),
    })
    shutil.copy(t.fixtures.setup("nsis").path, room / "other-setup.exe")
    offer = t.ocx("inspect", room / "loose.exe")
    t.equal(offer["copies_folder"], None, "the folder that is copied")
    program = t.program(t.ocx("install", room / "loose.exe", "--wait", limit=t.patience)["added"][0])
    there = sorted(path.name for path in _games.folder_of(t, program).iterdir())
    t.equal(there, ["engine.dll", "loose.exe", "loose.pak"], "files that came along")
    t.nothing_left_of_jobs()
