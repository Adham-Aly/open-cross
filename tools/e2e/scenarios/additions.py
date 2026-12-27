"""Adding to a program that is there: files, a folder, a zip and a newer build. Saves, settings and earlier additions stay, and Undo works."""
import shutil
import zipfile

from fixtures import ABSENT, Fixture

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    first = build(t, "1")
    program = t.install(Fixture(first))
    t.stays("the program is installed", lambda: t.programs(), 2)

    # A mod: what is new goes in, what the program has stays.
    mod = t.mac / "Better Sky"
    (mod / "data").mkdir(parents=True)
    (mod / "data/sky.txt").write_text("blue")
    (mod / "data/level.txt").write_text("somebody else's level")
    shutil.copy(t.fixtures.absent_dll(), mod)
    result = t.ocx("add", program["id"], mod, limit=t.patience)
    t.equal(result["sorted"], "adding", "what became of it")
    t.equal((read(t, program, "data/sky.txt"), read(t, program, "data/level.txt")), ("blue", "level 1"), "files")
    [addition] = t.ocx("additions", program["id"])
    t.equal((addition["name"], addition["files"], addition["by"]), ("Better Sky", 2, "person"), "the addition")
    t.equal([name.rsplit("\\", 1)[-1] for name in addition["kept"]], ["level.txt"], "what stayed as it was")
    t.equal([program["id"] for program in t.programs()], [program["id"]], "programs: nothing new has a card")
    trees = t.trees(program)
    again = t.ocx("add", program["id"], mod / ABSENT, limit=t.patience)
    t.equal((again["added"], again["message"]["code"]), ([], "nothing-new"), "a file of it once more")
    (t.mac / "Levels/data").mkdir(parents=True)
    (t.mac / "Levels/data/level.txt").write_text("somebody else's level")
    own = t.ocx("add", program["id"], t.mac / "Levels", "--as", "files", limit=t.patience)
    t.equal((own["added"], own["message"]["code"]), ([], "kept-its-own"), "a file that the program has its own of")
    t.equal(t.trees(program), trees, "trees after that")

    # The person plays. Then comes a newer build, as a zip with a folder in it.
    write(t, program, "options.ini", "volume=3")
    write(t, program, "save.dat", "level 9")
    second = t.mac / "Cave 2.zip"
    pack(build(t, "2"), second)
    result = t.ocx("add", program["id"], second, limit=t.patience)
    t.equal(result["sorted"], "updating", "what it was taken for")
    check(t, program, {"data/level.txt": "level 2", "options.ini": "volume=3", "save.dat": "level 9", "data/sky.txt": "blue"})
    [_, newer] = t.ocx("additions", program["id"])
    t.equal((newer["kind"], [name.rsplit("\\", 1)[-1] for name in newer["kept"]]), ("build", ["options.ini"]), "the newer build")
    t.equal(t.entry(program)["id"], program["id"], "the program")

    # Back to the first build, with what was saved since.
    write(t, program, "save.dat", "level 10")
    t.ocx("undo", program["id"], limit=t.patience)
    check(t, program, {"data/level.txt": "level 1", "options.ini": "volume=3", "save.dat": "level 10", "data/sky.txt": "blue"})

    # The mod goes, and nothing else.
    t.ocx("additions", program["id"], "--remove", addition["id"], limit=t.patience)
    check(t, program, {"data/level.txt": "level 1", "options.ini": "volume=3", "save.dat": "level 10", "data/sky.txt": None, ABSENT: None})
    t.equal(t.ocx("additions", program["id"]), [], "additions")
    t.ocx("undo", program["id"], limit=t.patience)
    check(t, program, {"data/sky.txt": "blue", "save.dat": "level 10"})
    t.equal([each["id"] for each in t.ocx("additions", program["id"])], [addition["id"]], "additions after Undo")

    # A copy has its own.
    known = {program["id"] for program in t.programs()}
    t.ocx("duplicate", program["id"], limit=t.patience)
    copy = next(each for each in t.programs() if each["id"] not in known)
    t.ocx("additions", copy["id"], "--remove", t.ocx("additions", copy["id"])[0]["id"], limit=t.patience)
    check(t, copy, {"data/sky.txt": None})
    check(t, program, {"data/sky.txt": "blue"})

    an_installer(t, program)
    while_it_runs(t)
    t.nothing_left_of_jobs()


def while_it_runs(t):
    """Nobody has to stop a program to hear that a file is of no use to it."""
    program = t.install(t.fixtures.hello())
    damaged = t.mac / "Sky.zip"
    damaged.write_bytes(b"PK\x03\x04 and nothing more")
    library = t.fixtures.absent_dll()
    t.open(program)
    t.ocx_fails("archive-unreadable", "add", program["id"], damaged, limit=t.patience)
    t.ocx_fails("bottle-busy", "add", program["id"], library, limit=t.patience)
    t.equal(t.program(program["id"])["state"], "running", "the program")
    t.ocx("stop", program["id"])
    t.ocx("add", program["id"], library, limit=t.patience)


def an_installer(t, program):
    """As before, it runs in the bottle of the program."""
    setup = t.fixtures.setup("nsis", name="Fx Extra").path
    result = t.ocx("add", program["id"], setup, limit=t.patience)
    t.equal(result["sorted"], "installing", "what it was taken for")
    t.equal(t.program(result["programs"][0])["bottle"], program["bottle"], "bottle")


def build(t, version):
    folder = t.mac / version / "Cave"
    (folder / "data").mkdir(parents=True)
    shutil.move(t.fixtures.hello().path, folder / "Cave.exe")
    (folder / "data/level.txt").write_text(f"level {version}")
    (folder / "options.ini").write_text("volume=9")
    return folder


def pack(folder, archive):
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as file:
        for path in sorted(folder.rglob("*")):
            file.write(path, path.relative_to(folder.parent))


def place(t, program, name):
    return t.mac_path(program, t.entry(program)["target"]["path"]).parent / name


def read(t, program, name):
    path = place(t, program, name)
    return path.read_text() if path.exists() else None


def write(t, program, name, text):
    """As the program does it. Within the same second it would be the installer's."""
    t.stays("the last change is over", lambda: True, 2)
    place(t, program, name).write_text(text)


def check(t, program, files):
    t.equal({name: read(t, program, name) for name in files}, files, "files of the program")
