"""Games that crash with the usual graphics: others are tried without a question, what helps is kept, and nothing is left when nothing helps."""
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    works_with_none(t)
    works_with_other_graphics(t)
    from_its_own_mac_app(t)
    t.nothing_left_of_jobs()


def works_with_other_graphics(t):
    """It crashes with the usual ones. The person presses Open once and gets a window."""
    program = t.install(t.fixtures.crash_on("dxmt"))
    before = t.entry(program)["settings"]
    t.ocx("open", program["id"], limit=t.patience)
    t.ocx("wait", program["id"], "--until", "window")
    outcomes = [session["outcome"] for session in t.sessions(program)]
    t.check(outcomes[:-1] and outcomes[-1] == "running", f"sessions: {outcomes}")
    t.equal(t.problem(program), None, "the problem in the library")

    # What helped is kept only when the program has really run with it.
    t.equal(t.entry(program)["settings"], before, "settings while nobody knows yet")
    t.wait_for("the remedy to be kept", lambda: t.entry(program)["settings"] != before, 180)
    t.equal(t.entry(program)["fixed_by_itself"], True, "who has changed them")
    t.ocx("stop", program["id"])
    starts = len(t.sessions(program))
    t.open(program)
    t.equal(len(t.sessions(program)), starts + 1, "sessions: the second time it starts at once")
    t.ocx("stop", program["id"])


def from_its_own_mac_app(t):
    """Opened in Finder while OpenCross is closed. The second start is a Mac app of its own again, so it has its Dock icon."""
    program = t.install(t.fixtures.crash_on("dxmt"))
    t.open_from_finder(program)
    t.wait_for("the second start", lambda: len(t.sessions(program)) == 2 and t.sessions(program)[-1]["window_seen"], t.patience)
    first, second = t.sessions(program)
    t.equal((first["outcome"], second["outcome"]), ("crashed", "running"), "outcomes")
    t.equal(first["start"]["opening"], second["start"]["opening"], "the opening")
    t.ocx("stop", program["id"])
    t.stays("nothing opens it again", lambda: len(t.sessions(program)) == 2, 5)


def works_with_none(t):
    """Two more attempts at most, and then everything is as it was, with one message."""
    program = t.install(t.fixtures.crash_on("all"))
    before, rules = t.bottle(program), (t.bottle_folder(program) / "rules.txt").read_text()
    # It may take Wine's debugger longer to end than the command waits.
    t.start("open", program["id"]).finish(t.patience)
    t.wait_for("the last attempt to fail", lambda: t.program(program["id"])["state"] == "idle" and t.problem(program), t.patience)
    t.check(len(t.sessions(program)) <= 3, f"it was started {len(t.sessions(program))} times")
    t.equal(t.bottle(program), before, "bottle.toml")
    t.equal((t.bottle_folder(program) / "rules.txt").read_text(), rules, "rules")
    t.equal(t.problem(program), "did-not-start", "the problem in the library")
    starts = len(t.sessions(program))
    t.stays("nothing starts it again", lambda: len(t.sessions(program)) == starts, 5)
    t.check("c0000005" in t.ocx("report", program["id"]).lower(), "the report does not name the exception")

    # The person tries what is left. Each fix is taken back when it has not helped, and the end is said.
    tried = []
    while t.program(program["id"])["can_fix"]:
        fix = t.ocx("fix", program["id"])["id"]
        t.check(fix not in tried, f"{fix} is offered twice")
        t.ocx("fix", program["id"], "--apply", fix)
        t.check(t.bottle(program) != before, f"{fix} changes nothing")
        tried.append(fix)
        starts = len(t.sessions(program))
        t.start("open", program["id"]).finish(t.patience)
        # Its end is written a moment after the program is gone, and the next look at the library takes the fix back.
        has_end = lambda: len(t.sessions(program)) > starts and t.sessions(program)[-1].get("ended")
        ended = lambda: has_end() and t.program(program["id"])["state"] == "idle"
        t.wait_for(f"the start with {fix} to fail", ended, t.patience)
        t.equal((t.bottle(program), (t.bottle_folder(program) / "rules.txt").read_text()), (before, rules), f"the settings after {fix}")
    t.check(tried, "nothing was left to try")
    t.equal(t.problem(program), "no-fix-helped", "the problem after the last one")
