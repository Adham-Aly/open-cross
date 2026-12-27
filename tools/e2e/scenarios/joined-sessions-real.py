"""Programs that join a session which somebody else began. The engine's server opens the libraries of all of them, and it is in
the sandbox of whoever came first: an installer, a tool of the app, or another program."""
import cleanup

OPENS_WINDOWS = True
ENGINES = ("real",)
REFUSED = "wine: failed to load"


def scenario(t):
    t.set_up()
    first = t.install(t.fixtures.hello())
    # Not another "Fx Hello": that would be a newer version of the first.
    second = t.install(t.fixtures.slow_start(1), "--bottle", first["bottle"])
    t.check(second["bottle"] == first["bottle"] and second["id"] != first["id"], f"not two in one bottle: {second}")

    # A command without a program of its own, like the app's work on a bottle.
    command = t.start("run", first["id"], "--", r"C:\windows\system32\ping.exe", "-n", "600", "127.0.0.1")
    t.wait_for("the command to run", t.engine_processes, 60)
    joins(t, first, owns_session=False)
    command.kill()
    t.ocx("stop", first["id"])
    t.nothing_runs()

    joins(t, first, owns_session=True)
    joins(t, second, owns_session=False)
    t.ocx("stop", first["id"])
    t.nothing_runs()


def joins(t, program, owns_session):
    earlier = len(t.sessions(program))
    t.open_from_finder(program)
    # Not with ocx: it would have to wait for the command, which holds the app's lock.
    seen = lambda: [s for s in t.sessions(program)[earlier:] if s["window_seen"] or s.get("ended")]
    [session] = t.wait_for("its window or its end", seen, 90)
    t.equal(session["owns_session"], owns_session, "owns_session")
    t.check(REFUSED not in t.logs(program), f"the engine could not start it: {t.logs(program)[-500:]}")
    # Through the folder with its name, or this scenario shows nothing.
    face = t.bottle_folder(program) / "faces" / program["id"]
    t.check((face / "Contents/MacOS/wine").is_symlink(), "it has no folder with its name")
    running = cleanup.processes(t.home).values()
    if t.release["signed"] == "wine.app":
        t.check(any(f"{face}/others/" in path for path in running), f"it was not started with its own name: {running}")
    else:
        # The app of the older engine cannot be copied. Its processes are the engine's own, which every session may read.
        t.check(not (face / "others").exists(), "there is a copy of the engine that nobody uses")
