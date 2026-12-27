"""Installers that leave processes behind, hand over to a copy, or end with "Launch now"."""
import time

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()

    began = time.monotonic()
    t.install(t.fixtures.setup("nsis", child=4000))
    t.check(time.monotonic() - began >= 4, "the install did not wait for the installer's child")
    t.nothing_runs()

    program = t.install(t.fixtures.setup("nsis", handover=True))
    t.check(t.mac_path(program, t.entry(program)["target"]["path"]).is_file(), "what the copy installed is missing")
    t.nothing_left_of_jobs()
    t.nothing_runs()

    # The install is committed, and the program runs like one the user has opened.
    program = t.install(t.fixtures.setup("nsis", launch=True))
    t.nothing_left_of_jobs()
    t.ocx("wait", program["id"], "--until", "window")
    session = t.sessions(program)[-1]
    t.equal(session["tree"], t.bottle(program)["live_tree"], "tree of the program that was launched")
    t.equal(t.program(program["id"])["state"], "running", "state")
    t.ocx("stop", program["id"])
    t.equal(t.engine_processes(), {}, "engine processes after Stop")
