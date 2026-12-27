"""Opening a program that is open starts nothing new; one that was just closed opens again."""
OPENS_WINDOWS = True
TAKES_FRONT = True  # the real engine's window comes forward, away from what the user is doing: it needs --in-front


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.hello())
    t.open(program)
    session = t.sessions(program)[0]
    before = t.engine_processes()

    for again in (lambda: t.ocx("open", program["id"]), lambda: t.open_from_finder(program)):
        again()
        t.stays("one session of the program", lambda: len(t.sessions(program)) == 1)
        t.equal(t.engine_processes().keys() - before.keys(), set(), "new engine processes")
        t.check(session["main_pid"] in t.engine_processes(), "the first process is gone")
    t.ocx("stop", program["id"])

    # The engine stays for a few seconds after a program has ended. Opening it in that time must work.
    short = t.install(t.fixtures.hello(closes_after=5))
    for count in (1, 2):
        t.open(short)
        t.equal(len(t.sessions(short)), count, "sessions")
        session = t.wait_ended(short)
        t.equal((session["outcome"], session["owns_session"]), ("ended", True), f"session {count}")
