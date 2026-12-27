"""Stop while a game is on its way: its helper asks macOS for Steam, which starts the game. Neither may appear later."""
import pathlib
import time

import cleanup
from _library import MANIFEST

OPENS_WINDOWS = True
ENGINES = ("fake",)


def scenario(t):
    t.set_up()
    steam = t.program(t.ocx("add-steam", "--file", t.fixtures.steam().path)["added"][0])
    apps = t.files / "Games/Steam/Steam/steamapps"
    (apps / "common/Half").mkdir(parents=True)
    (apps / "libraryfolders.vdf").write_text('"libraryfolders"\n{\n"0"\n{\n"path" "G:\\\\Steam"\n}\n}\n')
    (apps / "appmanifest_70.acf").write_text(MANIFEST)
    game = next(program for program in t.programs() if program["steam_app"] == 70)

    def from_opencross(wait):
        # OpenCross is gone at that moment, and the one that stops the game knows nothing of its start.
        opening = t.start("open", game["id"])
        t.wait_for("the game's Mac app", lambda: started(t))
        time.sleep(wait)
        opening.kill()

    def from_finder(wait):
        # Without the last word Steam would come to the front.
        opening = t.show("/usr/bin/open", "-g", "-n", game["launcher_path"], "--args", "--behind")
        t.equal(opening.wait(30), 0, "exit code of `open`")
        time.sleep(wait)

    for click in (from_opencross, from_finder):
        for wait in (0, 0.1, 0.2, 0.4):
            for asked in (game, steam):
                click(wait)
                t.ocx("stop", asked["id"])
                t.equal(t.engine_processes(), {}, f"engine processes after Stop, {wait} s after the click")
                t.nothing_runs()
                outcomes = {session["outcome"] for session in t.sessions(steam)}
                t.check(outcomes <= {"stopped"}, f"outcomes: {outcomes}")
                t.equal(t.problems(game) + t.problems(steam), [], "problems")

    t.ocx("open", game["id"])
    t.ocx("wait", steam["id"], "--until", "window")
    t.check("-applaunch" in t.logs(steam), "Steam was not told which game to start")
    t.ocx("stop", game["id"])
    t.nothing_runs()


def started(t):
    names = {pathlib.Path(program).name for program in cleanup.processes(t.home).values()}
    return names & {"launcher", "opencross-helper"}
