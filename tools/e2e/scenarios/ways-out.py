"""Whatever goes wrong, it ends in a working program or in a choice: the wrong file, no internet, a full disk, what cannot work at all."""
import math
import shutil
import struct
import zlib

import cleanup
from fixtures import Fixture
from full_disk import small_disk
from harness import Scenario

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    the_wrong_main_program(t)
    what_cannot_work(t)
    if t.fake:  # the real engine would have to be cut off from everybody's internet
        no_internet(t)
        a_small_disk(t)
    a_full_disk(t)
    t.nothing_left_of_jobs()


def the_wrong_main_program(t):
    """The person takes the wrong one from the question, is told so, and changes it. Everything else stays."""
    folder = t.mac / "Cave"
    folder.mkdir()
    shutil.move(t.fixtures.hello().path, folder / "Cave.exe")
    shutil.move(t.fixtures.no_window().path, folder / "Helper.exe")
    program = t.install(Fixture(folder), "--choose", "Helper.exe")
    t.ocx("set", program["id"], "name=My Cave", "language=de_DE")
    said = t.ocx_fails("wrong-program", "open", program["id"], limit=t.patience)
    t.equal(said["params"]["file"], "Helper.exe", "the one that was wrong")
    t.equal(t.ocx("problem", program["id"])["actions"][0], "choose-program", "the first way out")

    files = t.ocx("main", program["id"])["files"]
    t.equal([(each["name"], each["is_best"]) for each in files], [("Cave.exe", True), ("Helper.exe", False)], "the choice")
    t.equal(t.ocx("main", program["id"], "--set", "Cave.exe")["now"].rsplit("/", 1)[-1], "Cave.exe", "the main program")
    t.open(program)
    t.equal(t.problem(program), None, "the problem in the library")
    t.equal((t.program(program["id"])["name"], t.entry(program)["target"]["path"].rsplit("\\", 1)[-1]), ("My Cave", "Cave.exe"), "the program")
    t.equal(t.bottle(program)["language"], "de_DE", "a setting of the person")
    t.ocx("stop", program["id"])


def what_cannot_work(t):
    """It is said before anything is copied."""
    known = len(t.programs())
    old = t.mac / "OLD.EXE"
    header = bytearray(1024)
    header[:2], header[0x3C:0x40] = b"MZ", struct.pack("<I", 0x80)
    header[0x80:0x82] = b"NE"
    old.write_bytes(header)
    t.ocx_fails("unsupported16-bit", "install", old)
    t.ocx_fails("not-a-windows-file", "install", text(t.mac / "notes.txt"))
    empty = t.mac / "Only Pictures"
    empty.mkdir()
    text(empty / "one.png")
    t.ocx_fails("not-a-windows-file", "install", empty)
    t.equal(len(t.programs()), known, "programs")


def no_internet(t):
    """The component cannot be had. The program is added all the same, and says what it lacks and what can be done."""
    program = t.install(t.fixtures.needs_mfc())
    t.equal([need["file"] for need in t.ocx("needs", program["id"])], ["mfc140u.dll"], "what it lacks")
    _, answer = t.start("open", program["id"]).finish(t.patience)
    t.equal((answer["code"], answer["params"]["component"]), ("needs-component", "Visual C++ 2022"), "what is said")
    t.equal(t.ocx("problem", program["id"])["actions"][:2], ["retry", "add-file"], "the first ways out")
    t.check(len(t.sessions(program)) <= 1, f"it was started {len(t.sessions(program))} times")

    # The person has the file.
    t.ocx("add", program["id"], t.fixtures.visual_c(), limit=t.patience)
    t.wait_for("it to open by itself", lambda: t.sessions(program)[-1]["window_seen"], t.patience)
    t.equal(t.problem(program), None, "the problem in the library")
    t.ocx("stop", program["id"])


def a_full_disk(t):
    """What does not fit is said before anything is written. A folder of the same disk would fit: its copy takes no room."""
    archive = t.mac / "Large Game.zip"
    large_zip(archive, "Large Game/Large.exe", t.fixtures.hello().path.read_bytes(), "Large Game/large.pak", 4 << 40)
    known = t.programs()
    error = t.ocx_fails("disk-full", "install", archive, limit=t.patience)
    t.check(error["params"]["need"] and error["params"]["free"], f"nobody says how much is needed: {error}")
    t.equal(t.programs(), known, "programs")


def a_small_disk(t):
    """The question names what is really needed, and the job refuses with the same figure before it writes anything. What lies
    on the disk of the library is cloned. From another disk everything is written."""
    small_program, spare = 310, 200  # MB
    with small_disk(t.home / "disk") as disk:
        here = Scenario(disk.folder / "home", t.engine, t.bin_dir, opens_windows=True)
        try:
            here.set_up()
            program = here.fixtures.hello(file_name="Small.exe").path
            large = [with_much_data(each, here.fixtures.hello().path.read_bytes(), spare) for each in (here.mac, t.mac)]

            def refuses(path, need):
                before = disk.free()
                asked = here.ocx("inspect", path)["needed_bytes"]
                t.equal(asked // 1_000_000, need, "MB in the question")
                error = here.ocx_fails("disk-full", "install", path)
                t.equal(error["params"]["need"], f"{math.ceil(asked / 1_000_000)}\u00a0MB", "in the refusal")
                t.check(before - disk.free() < 1_000_000, "something was written")
                t.equal(here.programs(), [], "programs")
                here.nothing_left_of_jobs()

            disk.fill(150_000_000)
            refuses(program, small_program)
            disk.fill((small_program + spare // 2) * 1_000_000)
            refuses(large[1], small_program + spare)
            before = disk.free()
            for path in (program, large[0]):
                asked = here.ocx("inspect", path)["needed_bytes"]
                t.check(asked < before, f"{asked:,} bytes for {path.name}, {before:,} are free")
                here.install(Fixture(path))
            t.check(before - disk.free() < 10_000_000, f"two clones took {before - disk.free():,} bytes")

            # What it lacks does not fit when it is opened. Nobody is sent to look at the internet.
            disk.empty()
            needy = here.install(here.fixtures.needs_mfc())
            disk.fill(small_program * 1_000_000)
            answer = here.ocx_fails("disk-full", "open", needy["id"], limit=t.patience)
            t.check(answer["params"]["need"] and answer["params"]["free"], f"nobody says how much is needed: {answer}")
            t.equal(answer["params"]["name"], "Visual C++ 2022", "what needs the room")
            problem = here.ocx("problem", needy["id"])
            t.equal((problem["code"], problem["actions"][:2]), ("disk-full", ["retry", "add-file"]), "what the library says")
            here.nothing_left_of_jobs()
        finally:
            cleanup.clean(here.home)


def with_much_data(place, program, size):
    """A game whose data takes no room here, because nobody has written it."""
    folder = place / "Large"
    folder.mkdir()
    (folder / "Large.exe").write_bytes(program)
    with open(folder / "large.pak", "wb") as file:
        file.truncate(size * 1_000_000)
    return folder


def large_zip(path, name, content, large, size):
    """With one file, and a second one of zeros that takes no room on the disk because nobody has written them."""
    directory = []
    with open(path, "wb") as file:
        for entry, data, length in ((name, content, len(content)), (large, b"", size)):
            entry, start = entry.encode(), file.tell()
            sizes = struct.pack("<HHQQ", 1, 16, length, length)  # they do not fit into the usual fields
            about = struct.pack("<HHHHHIIIHH", 45, 0, 0, 0, 0x21, zlib.crc32(data), 0xFFFFFFFF, 0xFFFFFFFF, len(entry), 20)
            file.write(b"PK\3\4" + about + entry + sizes + data)
            file.seek(length - len(data), 1)
            offset = struct.pack("<HHQQQ", 1, 24, length, length, start)
            directory.append(b"PK\1\2" + struct.pack("<H", 45) + about[:-2] + struct.pack("<HHHHII", 28, 0, 0, 0, 0, 0xFFFFFFFF) + entry + offset)
        start, directory = file.tell(), b"".join(directory)
        end = b"PK\6\6" + struct.pack("<QHHIIQQQQ", 44, 45, 45, 0, 0, 2, 2, len(directory), start)
        file.write(directory + end + b"PK\6\7" + struct.pack("<IQI", 0, start + len(directory), 1))
        file.write(b"PK\5\6" + struct.pack("<HHHHIIH", 0, 0, 2, 2, 0xFFFFFFFF, 0xFFFFFFFF, 0))


def text(path):
    path.write_text("x")
    return path
