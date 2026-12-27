"""Programs that die at their start for want of a file: it is named, the person supplies it, and the program opens by itself."""
from fixtures import ABSENT, FOUND

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    for delayed in (False, True):
        a_missing_file(t, delayed)
    a_file_picked_before(t)
    a_debug_version(t)
    t.nothing_left_of_jobs()


def a_missing_file(t, delayed):
    """Named, supplied by the person, and then the program opens by itself. It is taken out again without a trace."""
    fixture = t.fixtures.missing_dll(delayed=delayed)
    says = FOUND[fixture.path.stem]
    program = t.install(fixture)
    before = t.bottle(program)
    needs = t.ocx("needs", program["id"])
    t.equal([(need["file"], need["delayed"]) for need in needs], [(ABSENT, delayed)], "what it lacks")

    if delayed:  # it has opened, and dies when it needs the file
        t.start("open", program["id"]).finish(t.patience)
        t.wait_ended(program)
    else:
        t.equal(t.ocx_fails("missing-file", "open", program["id"], limit=t.patience)["params"]["file"], ABSENT, "the missing file")
    t.equal(t.problem(program), "missing-file", "the problem in the library")
    t.equal(t.program(program["id"])["problem"]["missing"], [ABSENT], "the missing files in the library")
    t.equal(t.bottle(program), before, "bottle.toml")
    starts = len(t.sessions(program))
    t.check(starts <= 1, f"it was started {starts} times, although no setting can help")
    report = t.ocx("report", program["id"])
    t.check(ABSENT in report, "the report does not name the file")

    # Three that are not it: for other processors, another file, and one that the program has itself.
    wrong = t.ocx_fails("wrong-kind-of-file", "add", program["id"], t.fixtures.absent_dll("x86"))
    t.equal((wrong["params"]["is"], wrong["params"]["wants"]), ("x86", "x64"), "the two kinds")
    other = t.fixtures.absent_dll(file_name="other.dll")
    t.equal(t.ocx_fails("not-in-it", "add", program["id"], other)["params"]["file"], ABSENT, "what is still missing")
    t.equal(t.bottle(program), before, "bottle.toml after files that are not it")

    added = t.ocx("add", program["id"], t.fixtures.absent_dll(), limit=t.patience)["added"]
    t.wait_for("it to open by itself", lambda: len(t.sessions(program)) > starts, t.patience)
    session = t.wait_ended(program)
    t.check(session["outcome"] in ("ended", "no-window"), f"with the file it ended as {session}")
    t.check(says in t.logs(program), "the program did not use the added file")
    t.check(t.problem(program) != "missing-file", "the library still says that a file is missing")
    [addition] = t.ocx("additions", program["id"])
    t.equal((addition["id"], addition["name"], addition["by"]), (added[0], ABSENT, "person"), "the addition")
    t.equal(needs_of(t, program), [], "what it still lacks")

    t.ocx("additions", program["id"], "--remove", added[0], limit=t.patience)
    t.equal(t.ocx("additions", program["id"]), [], "additions")
    t.equal(needs_of(t, program), [ABSENT], "what it lacks without the file")
    t.ocx("remove", program["id"], limit=t.patience)


def a_file_picked_before(t):
    """The program is not added yet: the file goes with it, and it starts the first time."""
    fixture = t.fixtures.missing_dll()
    path = fixture.path
    t.equal(t.ocx("inspect", path)["missing"], [ABSENT], "what it lacks before it is added")
    t.equal(t.ocx_fails("wrong-kind-of-file", "inspect", path, "--with", t.fixtures.absent_dll("x86"))["params"]["wants"], "x64", "the kind")
    other = t.fixtures.absent_dll(file_name="other.dll")
    t.equal(t.ocx_fails("not-in-it", "inspect", path, "--with", other)["params"]["file"], ABSENT, "what is still missing")
    picked = t.fixtures.absent_dll()
    t.equal(t.ocx("inspect", path, "--with", picked.parent)["missing"], [], "what it lacks with the folder of the file")

    job = t.ocx("install", path, "--with", picked, limit=t.patience)
    program = t.program(job["added"][0])
    t.equal(needs_of(t, program), [], "what the added program lacks")
    t.start("open", program["id"]).finish(t.patience)
    session = t.wait_ended(program)
    t.check(session["outcome"] in ("ended", "no-window"), f"it ended as {session}")
    t.check(FOUND[path.stem] in t.logs(program), "the program did not use the file")
    t.check(picked.is_file() and not (path.parent / ABSENT).exists(), "the person's files have changed")
    t.ocx("remove", program["id"], limit=t.patience)


def a_debug_version(t):
    program = t.install(t.fixtures.debug_runtime())
    problem = t.ocx_fails("needs-debug-files", "open", program["id"], limit=t.patience)
    t.equal(problem["params"]["file"], "msvcp140d.dll", "the missing file")
    t.equal(t.bottle(program).get("runtimes"), None, "components: none has debug versions")


def needs_of(t, program):
    return [need["file"] for need in t.ocx("needs", program["id"])]
