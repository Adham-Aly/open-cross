"""Brogue, which saves beside its own file: its saves survive a newer version and Undo, and come back from a copy after Delete."""
import zipfile

import _real as real
import _saves as saves

OPENS_WINDOWS = True
ENGINES = ("real",)

TITLE = "Brogue"
IN_GAME = "until:20,33,261a7f"  # the bar that shows its health
OLD, NEW = "BrogueCE-1.15.1-windows-x86_64.zip", "BrogueCE-v1.16-windows-x86_64.zip"


def scenario(t):
    t.set_up()
    program = real.install(t, OLD)
    real.no_links(t, program)
    visible(t, program)
    real.open_it(t, program)
    real.play(t, program, TITLE, "wait:3000", "key:n", IN_GAME, "wait:1000", *["key:z"] * 5, "key:shift+s", "wait:1000", "key:y", "wait:1000")
    real.play(t, program, TITLE, "key:enter")
    t.wait_for("the saved game", lambda: saved(t, program))
    leave(t, program)

    # It opens saves of its own version only, so it is added again as that, from a folder this time.
    with zipfile.ZipFile(real.file(OLD)) as archive:
        archive.extractall(t.mac)
    again = t.mac / "BrogueCE-windows"
    saves.round_trip(t, program, real.file(NEW), again, lambda p: saved(t, p), lambda p: go_on(t, p))


def go_on(t, program):
    visible(t, program)
    real.open_it(t, program)
    real.play(t, program, TITLE, "wait:3000", "key:p", "wait:1000", "key:l", "wait:1000", "key:a", IN_GAME)
    real.picture(t, program, TITLE, "brogue-continued")
    leave(t, program)


def leave(t, program):
    if real.is_running(t, program):
        real.stop(t, program)


def saved(t, program):
    return saves.digests(saves.own_folder(t, program), "Saved *.broguesave")


def visible(t, program):
    """It draws with Direct3D 9 unless told otherwise, and `picture:` sees OpenGL."""
    real.run(t, program, "reg", "add", r"HKCU\Environment", "/v", "SDL_RENDER_DRIVER", "/d", "opengl", "/f")
