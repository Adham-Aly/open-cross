"""Copies of games from Steam: most simply open, with a quiet word. Only one that cannot start without Steam leads there."""
import json
import shutil

import _games
from _games import RED, Exe

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac, t.home / "compiler", t.fake)
    valves = maker.library("steam_api64.dll", "Valve Corporation")

    def game(title, files, wrapped=False):
        return maker.game(title, {f"{title.replace(' ', '')}.exe": Exe(title, icon=RED, wrapped=wrapped), "data.pak": "x", **files})

    copy = game("Far Shore", {"steam_api64.dll": valves, "steam_appid.txt": "12345\r\n"})
    archive = shutil.make_archive(t.mac / "Far Shore", "zip", t.mac, "Far Shore")
    deep = game("Deep", {"Deep_Data/Plugins/x86_64/steam_api64.dll": valves})
    for path in (copy, copy / "FarShore.exe", archive, deep):
        offer = t.ocx("inspect", path)
        t.equal((offer["action"], offer["steam"]), ("open", None), f"what is offered for {path}")
        t.check("Steam" in (offer["notice"] or ""), f"nothing says that {path} is from Steam: {offer}")

    wrapped = game("Locked Shore", {"steam_api64.dll": valves}, wrapped=True)
    for path in (wrapped, wrapped / "LockedShore.exe"):
        steam = t.ocx("inspect", path)["steam"]
        t.check(steam, f"nothing leads to Steam for {path}")
        t.equal(steam["step"], "add", "the way to it, without Steam")
        t.check("Steam" in steam["explanation"], f"it does not name Steam: {steam['explanation']}")

    note = json.dumps({"gameId": "1", "name": "Free", "playTasks": [{"isPrimary": True, "type": "FileTask", "path": "Free.exe"}]})
    for path in (game("Plain", {}), game("Free", {"steam_api64.dll": valves, "goggame-1.info": note})):
        offer = t.ocx("inspect", path)
        t.equal((offer["steam"], offer["notice"]), (None, None), f"what is said about {path.name}, which needs no shop")

    # "Try Anyway" adds it like any other.
    for path, name in ((copy, "Far Shore"), (wrapped, "Locked Shore")):
        program = t.program(t.ocx("install", path, "--choose", "suggested", "--wait", limit=t.patience)["added"][0])
        t.equal((program["name"], _games.icon_of(program)), (name, RED), "name and icon")
    t.nothing_left_of_jobs()
