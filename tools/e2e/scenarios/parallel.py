"""Three installs at once: two run side by side, the third waits, and all three arrive."""
OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    setups = [t.fixtures.setup("nsis", slow=4).path for _ in range(3)]
    call = t.start("install", *setups, "--wait")

    most = 0
    while call.process.poll() is None:
        most = max(most, sum(job.get("state") == "installing" for job in t.jobs()))
        t.pause()
    jobs = call.succeed(t.patience)
    t.equal(most, 2, "installs side by side")

    t.equal([len(job["added"]) for job in jobs], [1, 1, 1], "programs each job added")
    programs = t.programs()
    t.equal(len({p["bottle"] for p in programs}), 3, "bottles")
    t.equal(len({t.bottle(p)["files_folder"].lower() for p in programs}), 3, "files folders")
    t.equal(len({p["launcher_path"] for p in programs}), 3, "launchers")
    t.nothing_left_of_jobs()
