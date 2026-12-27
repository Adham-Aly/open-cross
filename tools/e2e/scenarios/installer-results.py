"""Every kind of exit code, with and without a new program."""
OPENS_WINDOWS = False


def scenario(t):
    t.set_up()

    # A program appeared: it is kept, whatever the installer says.
    for code in (0, 1641, 3010, 1638, 5):
        program = t.install(t.fixtures.setup("nsis", exit=code))
        t.equal(t.receipt(program)["exit_code"], code, "exit code in the receipt")
        t.nothing_left_of_jobs()
        t.ocx("remove", program["id"])

    # Nothing appeared: everything is put back.
    for code, expected in ((1602, "installer-cancelled"), (1223, "installer-cancelled"), (5, "installer-failed"),
                           (-1, "installer-failed"), (0, "nothing-installed")):
        setup = t.fixtures.setup("nsis", nothing=True, exit=code)
        t.ocx_fails(expected, "install", setup.path, "--wait", limit=t.patience)
        nothing_changed(t)

    # In a bottle that has the program already, success with nothing new is an update.
    program = t.install(t.fixtures.setup("nsis"))
    before = t.bottle(program)
    t.ocx("install", t.fixtures.setup("nsis", version="2.0").path, "--bottle", program["bottle"], "--wait", limit=t.patience)
    after = t.bottle(program)
    t.equal(after["previous_tree"], before["live_tree"], "previous tree after an update")
    t.equal([p["id"] for p in after["program"]], [p["id"] for p in before["program"]], "programs after an update")

    # A failure leaves that bottle as it was.
    broken = t.fixtures.setup("nsis", nothing=True, exit=5)
    t.ocx_fails("installer-failed", "install", broken.path, "--bottle", program["bottle"], "--wait", limit=t.patience)
    t.equal(t.bottle(program), after, "bottle.toml after a failed install")
    t.equal(t.trees(program), [after["previous_tree"], after["live_tree"]], "trees after a failed install")
    t.nothing_left_of_jobs()

    if not t.fake:
        job = t.ocx("install", t.fixtures.setup("nsis", driver=True).path, "--wait", limit=t.patience)
        t.equal((job["message"] or {}).get("code"), "needs-driver", "note about the driver")
        t.check(job["added"], "the program that came with the driver is missing")


def nothing_changed(t):
    t.equal(t.programs(), [], "programs")
    bottles = t.support / "bottles"
    t.equal(sorted(path.name for path in bottles.iterdir()) if bottles.exists() else [], [], "bottles")
    t.nothing_left_of_jobs()
    t.nothing_runs()
