"""Opening documents: refused when the program cannot see them, as a copy, and in a running program."""
OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.hello())
    letter = t.mac / "Lettre d'été.txt"
    letter.write_text("bonjour")

    t.ocx_fails("no-access", "open", program["id"], "--file", letter)
    t.equal(t.sessions(program), [], "sessions after a refused file")
    t.ocx_fails("not-found", "open", program["id"], "--file", t.mac / "missing.txt")

    t.open(program, "--file", letter, "--copy")
    documents = t.files / "Files" / t.bottle(program)["files_folder"] / "Documents"
    copy = documents / letter.name
    t.equal(copy.read_text(), "bonjour", "the copy")
    opened(t, program, rf"C:\users\user\Documents\{letter.name}")

    # The copy may have been changed since: a second one gets another name.
    copy.write_text("changed")
    t.ocx("open", program["id"], "--file", letter, "--copy")
    t.wait_for("the second document's session", lambda: len(t.sessions(program)) == 2)
    t.equal(copy.read_text(), "changed", "the first copy")
    second = documents / f"{letter.stem} 2.txt"
    t.equal(second.read_text(), "bonjour", "the second copy")
    opened(t, program, rf"C:\users\user\Documents\{second.name}")
    t.equal(sorted(s["owns_session"] for s in t.sessions(program)), [False, True], "who owns the session")

    # What the program can see is opened where it is.
    t.ocx("open", program["id"], "--file", copy)
    t.wait_for("the third session", lambda: len(t.sessions(program)) == 3)
    t.equal(len(list(documents.glob("Lettre*"))), 2, "documents")
    t.ocx("stop", program["id"])
    t.equal(t.engine_processes(), {}, "engine processes after Stop")


def opened(t, program, windows_path):
    t.wait_for(f"{windows_path} in the log", lambda: t.was_given(program, windows_path))
    if not t.fake:
        t.wait_for("the program to open the file", lambda: f"fx-hello: opened {windows_path}" in t.logs(program))
