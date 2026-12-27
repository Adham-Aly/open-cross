"""A folder or zip that only holds an installer: it is run, also deep inside and with its data in a second file."""
import shutil
import zipfile

OPENS_WINDOWS = False


def scenario(t):
    t.set_up()

    # As GOG gives them out.
    folder = t.mac / "Cool Game"
    folder.mkdir()
    place(t, folder / "setup_cool_game_1.2.exe", name="Cool Game")
    (folder / "setup_cool_game_1.2-1.bin").write_bytes(b"x" * 1000)
    install(t, folder, "Cool Game")

    inner = t.mac / "download/Other Game 2.0/Other Game"
    inner.mkdir(parents=True)
    (t.mac / "download/readme.txt").write_text("x")
    place(t, inner / "setup.exe", name="Other Game")
    install(t, t.mac / "download", "Other Game")

    archive = t.mac / "third.zip"
    place(t, inner / "setup.exe", name="Third Game")
    with zipfile.ZipFile(archive, "w") as file:
        for path in sorted((t.mac / "download").rglob("*")):
            file.write(path, path.relative_to(t.mac))
    install(t, archive, "Third Game", action="open")  # what is in a zip shows only when it is added
    t.nothing_left_of_jobs()


def place(t, path, **options):
    setup = t.fixtures.setup("inno", **options).path
    shutil.copy(setup, path)
    if setup.with_suffix(".args").exists():
        shutil.copy(setup.with_suffix(".args"), path.with_suffix(".args"))


def install(t, path, name, action="install"):
    t.equal(t.ocx("inspect", path)["action"], action, f"what is offered for {path.name}")
    program = t.program(t.ocx("install", path, "--wait", limit=t.patience)["added"][0])
    t.equal(program["name"], name, "name")
    target = t.entry(program)["target"]["path"]
    t.check(target.startswith("C:\\Program Files"), f"it was not installed: {target}")
