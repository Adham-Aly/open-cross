"""Programs that only take their time, or crash when somebody has used them, are left alone."""

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    a_slow_start(t)
    a_crash_later_changes_nothing(t)
    t.nothing_left_of_jobs()


def a_slow_start(t):
    """It shows nothing for longer than a minute, but works. Nobody ends it, and nothing is changed."""
    program = t.install(t.fixtures.slow_start(80))
    before = t.bottle(program)
    t.ocx("open", program["id"], limit=t.patience)
    t.wait_for("its window", lambda: t.sessions(program)[-1]["window_seen"], 80 + t.patience)
    t.equal(len(t.sessions(program)), 1, "sessions")
    t.equal(t.bottle(program), before, "bottle.toml")
    t.equal(t.problem(program), None, "the problem in the library")
    t.ocx("stop", program["id"])


def a_crash_later_changes_nothing(t):
    """Once somebody has used the program, it is never opened again by itself, and no setting is changed."""
    program = t.install(t.fixtures.missing_dll(delayed=True, after=40))
    before = t.bottle(program)
    t.open(program)
    t.equal(t.wait_ended(program, 40 + t.patience)["outcome"], "crashed", "outcome")
    t.stays("nothing opens it again", lambda: len(t.sessions(program)) == 1, 5)
    t.equal(t.bottle(program), before, "bottle.toml")
