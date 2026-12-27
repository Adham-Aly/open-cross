"""OpenTTD, which saves in Documents: its saves survive a newer version and Undo, and come back from a copy after Delete."""
import zipfile

import _real as real
import _saves as saves
import openttd

OPENS_WINDOWS = True
ENGINES = ("real",)

OLD = "openttd-15.3-windows-win64.zip"


def scenario(t):
    t.set_up()
    program = real.install(t, OLD)
    real.no_links(t, program)
    openttd.with_saved_game(t, program)
    with zipfile.ZipFile(real.file(openttd.ZIP)) as archive:
        archive.extractall(t.mac)
    folder = t.mac / openttd.ZIP.removesuffix(".zip")
    saves.round_trip(t, program, real.file(openttd.ZIP), folder, lambda p: saved(t, p), lambda p: openttd.go_on(t, p))


def saved(t, program):
    own = real.documents(t, program) / "OpenTTD"
    return {**saves.digests(own, "*.sav"), **saves.digests(own, "*.tar")}
