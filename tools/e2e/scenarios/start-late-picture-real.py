"""A Direct3D 12 game whose window stays empty for long at its first start is not taken for one that never draws, which is noticed."""
import pathlib

OPENS_WINDOWS = True
ENGINES = ("real",)


def scenario(t):
    t.set_up()
    # It prepares its pictures itself; then macOS does that for it, while the game only waits.
    a_late_picture(t, works=100, waits=0)
    a_late_picture(t, works=0, waits=45)
    no_picture_at_all(t)
    t.nothing_left_of_jobs()


def a_late_picture(t, works, waits):
    what = f"{works} s of work and {waits} s of waiting"
    program = t.install(t.fixtures.slow_direct3d12(works, waits))
    t.equal(t.entry(program)["class"], "game", "class")
    before = t.bottle(program)
    t.ocx("open", program["id"], limit=t.patience)
    t.wait_for("its window", lambda: t.sessions(program)[-1]["window_seen"], t.patience)

    def drew():
        t.equal(len(t.sessions(program)), 1, f"sessions during {what}")
        return "fx-slow-d3d12: ready" in pathlib.Path(t.sessions(program)[0]["log"]).read_text(errors="replace")

    t.check(not drew(), "it drew at once, so this shows nothing")
    t.wait_for(f"its first picture after {what}", drew, works + waits + t.patience)
    t.stays("it runs on", lambda: drew() and t.sessions(program)[0]["outcome"] == "running", 40)
    t.check(not t.sessions(program)[0]["start"].get("no_picture"), "the person was asked whether it shows something")
    t.equal((t.bottle(program), t.problem(program)), (before, None), "bottle.toml and the problem in the library")
    t.ocx("stop", program["id"])


def no_picture_at_all(t):
    """The same game when it only waits: after a minute it is ended and something else is tried."""
    program = t.install(t.fixtures.slow_direct3d12(0, 600))
    t.ocx("open", program["id"], limit=t.patience)
    t.wait_for("the next attempt", lambda: len(t.sessions(program)) > 1, 120 + t.patience)
    failure = t.sessions(program)[0]["start"].get("failure")
    t.equal(failure and failure["cause"]["type"], "shows-nothing", "what the first attempt ended with")
    t.ocx("stop", program["id"])
