"""OpenCross dies during an install. The next start puts everything back and stops what still runs."""
OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    hanging = t.fixtures.setup("nsis", hang=True)

    die_while_installing(t, hanging.path)
    t.equal(t.programs(), [], "programs")
    t.equal(list((t.support / "bottles").iterdir()), [], "bottles")
    recovered(t)

    program = t.install(t.fixtures.setup("nsis"))
    before = t.bottle(program)
    die_while_installing(t, hanging.path, "--bottle", program["bottle"])
    t.equal([p["id"] for p in t.programs()], [program["id"]], "programs")
    t.equal(t.bottle(program), before, "bottle.toml")
    t.equal(t.trees(program), [before["live_tree"]], "trees")
    recovered(t)

    # The same file can be offered again.
    t.install(t.fixtures.setup("nsis", name="Fx Second"), "--bottle", program["bottle"])
    t.equal(len(t.programs()), 2, "programs")


def die_while_installing(t, *words):
    call = t.start("install", *words, "--wait")
    t.wait_until_installing()
    call.kill()
    t.check(t.engine_processes(), "the installer ended together with OpenCross; this tests nothing")


def recovered(t):
    t.equal(t.engine_processes(), {}, "engine processes")
    t.nothing_left_of_jobs()
