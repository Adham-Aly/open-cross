"""An installer that hangs is cancelled: nothing of it stays, in a new bottle and in an existing one."""
OPENS_WINDOWS = True  # one start from Finder


def scenario(t):
    t.set_up()
    hanging = t.fixtures.setup("nsis", hang=True)

    cancel(t, t.start("install", hanging.path, "--wait"))
    t.equal(t.programs(), [], "programs")
    t.equal(list((t.support / "bottles").iterdir()), [], "bottles")

    program = t.install(t.fixtures.setup("nsis"))
    before = t.bottle(program)
    call = t.start("install", hanging.path, "--bottle", program["bottle"], "--wait")
    t.wait_until_installing()
    # Started from Finder meanwhile, the program says why it does not open.
    t.open_from_finder(program)
    problem = t.wait_for("the message that the program is being changed", lambda: t.problems(program))[0]
    t.equal(problem["code"], "bottle-changing", "problem")
    t.equal(t.sessions(program), [], "sessions")
    cancel(t, call)
    t.equal(t.bottle(program), before, "bottle.toml after cancelling")
    t.equal(t.trees(program), [before["live_tree"]], "trees after cancelling")


def cancel(t, call):
    t.wait_until_installing()
    call.cancel()
    call.fail("cancelled")
    t.nothing_runs()
    t.nothing_left_of_jobs()
