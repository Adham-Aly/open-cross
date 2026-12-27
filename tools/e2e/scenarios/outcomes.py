"""How a program ended: normally, without a window, crashed, or stopped by the user."""
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()

    ended = run(t, t.fixtures.hello(closes_after=5), "ended", None)
    t.check(ended["window_seen"], "its window was not seen")
    run(t, t.fixtures.console(), "ended", None)
    run(t, t.fixtures.no_window(), "no-window", "no-window")
    run(t, t.fixtures.crash(), "crashed", "crashed")
    if t.fake:
        # Some catch their own crash, and this code is all that is left of it.
        run(t, t.fixtures.ends_with(255), "crashed", "crashed")
        run(t, t.fixtures.ends_with(1), "ended", None)

    # Stopped before it had a window: that is no fault of the program.
    program = t.install(t.fixtures.crash(after=600))
    t.ocx("open", program["id"])
    t.ocx("wait", program["id"], "--until", "running")
    t.ocx("stop", program["id"])
    t.equal(t.wait_ended(program)["outcome"], "stopped", "outcome")
    t.equal(t.program(program["id"])["problem"], None, "problem after Stop")
    t.nothing_runs()


def run(t, fixture, outcome, problem):
    program = t.install(fixture)
    t.ocx("open", program["id"])
    session = t.wait_ended(program)
    t.equal(session["outcome"], outcome, f"outcome of {fixture.path.name}")
    shown = t.program(program["id"])["problem"]
    t.equal(shown and shown["code"], problem, f"problem of {fixture.path.name}")
    t.nothing_runs()
    return session
