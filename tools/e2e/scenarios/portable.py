"""Programs without an installer: a lone file, a folder, a zip; and a zip that tries to escape."""
import shutil
import zipfile

from fixtures import Fixture

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()

    lone = t.fixtures.hello("x86", closes_after=5)
    offer = t.ocx("inspect", lone.path)
    t.equal((offer["title"], offer["action"]), ("Fx Hello", "open"), "offer")
    program = t.install(lone)
    lone.path.unlink()  # the library has its own copy
    t.equal(t.entry(program)["arch"], "x86", "architecture")
    run_once(t, program)

    folder = t.mac / "Fx Hello"
    make_program_folder(t, folder)
    offer = t.ocx("inspect", folder)
    t.equal(offer["action"], "open", "action for a folder")
    from_folder = t.install(Fixture(folder))
    check_folder(t, from_folder)
    t.check(folder.exists(), "the user's folder is gone")

    archive = t.mac / "Fx Hello 1.2.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as file:
        for path in sorted(folder.rglob("*")):
            file.write(path, path.relative_to(t.mac))
    shutil.rmtree(folder)
    check_folder(t, t.install(Fixture(archive)))
    t.nothing_left_of_jobs()

    hostile = t.mac / "hostile.zip"
    with zipfile.ZipFile(hostile, "w") as file:
        file.writestr("Program/program.exe", lone_bytes(t))
        file.writestr("../../../../escaped.txt", "no")
    known = len(t.programs())
    t.ocx_fails("unsafe-archive", "install", hostile, "--wait")
    t.equal(len(t.programs()), known, "programs after a hostile archive")
    t.equal(list(t.home.rglob("escaped.txt")), [], "files that left the archive")
    t.nothing_left_of_jobs()


def make_program_folder(t, folder):
    (folder / "data/levels").mkdir(parents=True)
    (folder / "data/levels/one.txt").write_text("level one")
    shutil.move(t.fixtures.hello(closes_after=5).path, folder / "fx-hello.exe")
    shutil.move(t.fixtures.no_window().path, folder / "uninstall.exe")


def check_folder(t, program):
    target = t.entry(program)["target"]["path"]
    t.check(target.lower().endswith("\\fx-hello.exe"), f"the wrong file was chosen: {target}")
    level = t.mac_path(program, target).parent / "data/levels/one.txt"
    t.check(level.is_file() and level.read_text() == "level one", f"{level} was not copied")
    t.ocx("set", program["id"], "arguments=--close-after 2000")
    run_once(t, program)


def run_once(t, program):
    t.open(program)
    t.equal(t.wait_ended(program)["outcome"], "ended", "outcome")
    t.nothing_runs()


def lone_bytes(t):
    return t.fixtures.hello().path.read_bytes()
