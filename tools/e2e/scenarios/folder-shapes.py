"""Folders of installed games and programs, dropped: one question with every program in it, the right one suggested, everything copied."""
import _games

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()
    maker = _games.Maker(t.mac / "from a PC", t.home / "compiler", t.fake)
    right, asked = 0, 0
    for name, shape in _games.shapes(maker).items():
        folder = maker.game(shape.folder, shape.files)
        offer = t.ocx("inspect", folder)
        t.equal((offer["title"], offer["action"]), (shape.title, "open"), f"{name}: the offer")
        programs = {folder / path for path, content in shape.files.items() if isinstance(content, _games.Exe)}
        flags = []
        if len(programs) > 1:
            rows = t.asked(folder)
            missing = {str(path) for path in programs} - {row["path"] for row in rows}
            t.equal(missing, set(), f"{name}: programs that are not in the question")
            suggested = [row["path"] for row in rows if row["is_best"]]
            asked += 1
            right += suggested == [str(folder / shape.picks)]
            print(f"{name}: suggested {[path[len(str(folder)) + 1:] for path in suggested]}, right is {shape.picks}")
            flags = ["--choose", folder / shape.picks]
        job = t.ocx("install", folder, *flags, "--wait", limit=t.patience)
        program = _games.check(t, name, shape, job)
        everything_is_there(t, name, folder, program, shape)
        t.check((folder / shape.picks).is_file(), f"{name}: the person's own folder has changed")
    print(f"the suggestion was right for {right} of {asked} folders")
    t.equal(right, asked, "folders with the right suggestion")
    t.nothing_left_of_jobs()


def everything_is_there(t, name, folder, program, shape):
    """Nothing of the folder is left out, set-up files neither. A folder that only wraps another one is no part of it."""
    root = folder
    while len(inside := [path for path in root.iterdir()]) == 1 and inside[0].is_dir():
        root = inside[0]
    wanted = {str(path.relative_to(root)) for path in root.rglob("*") if path.is_file()}
    start = (folder / shape.picks).relative_to(root)
    there = t.mac_path(program, t.entry(program)["target"]["path"]).parents[len(start.parts) - 1]
    t.equal(there.parent, t.mac_path(program, r"C:\Programs"), f"{name}: the place")
    t.equal({str(path.relative_to(there)) for path in there.rglob("*") if path.is_file()}, wanted, f"{name}: the files")
