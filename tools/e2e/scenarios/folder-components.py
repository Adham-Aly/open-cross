"""A downloaded folder with a program and Microsoft's installers: one question, then the same result in every shape, no extra card, no internet."""
import hashlib
import pathlib
import shutil
import struct
import subprocess
import zipfile
import zlib

from fixtures import Fixture

OPENS_WINDOWS = True


def scenario(t):
    t.set_up()
    t.environment["OPENCROSS_OFFLINE"] = "1"  # so everything has to come from the folder
    results = {}
    for shape in (folder, zipped, as_7z, as_rar, one_level_deeper, the_exe_alone):
        results[shape.__name__] = add(t, shape)
        for what, value in results["folder"].items():
            t.equal(results[shape.__name__][what], value, f"{shape.__name__}: {what}, compared with the whole folder")
    for shape in (installers_beside_the_folder, with_an_installed_program):
        add(t, shape)
    only_the_installers(t)
    t.nothing_left_of_jobs()


def add(t, shape):
    """Adds it, starts it and removes it. Returns what a person gets."""
    path = shape(t, t.mac / shape.__name__)
    known = {program["id"] for program in t.programs()}
    flags = []
    if path.suffix != ".exe":
        # Every program is offered, the right one is suggested, and one click is enough.
        rows = t.asked(path)
        t.equal(rows[0]["name"], "Cave.exe", f"{shape.__name__}: the first of {[row['name'] for row in rows]}")
        t.equal([row["name"] for row in rows if row["is_best"]], ["Cave.exe"], f"{shape.__name__}: suggested")
        t.equal([row["name"] for row in rows if row["is_likely"]], ["Cave.exe"], f"{shape.__name__}: likely")
        names = sorted(row["name"] for row in rows)
        wanted = ["Cave.exe", "UnityCrashHandler64.exe", "a.exe", "b.exe"] + ["setup.exe"] * ((path / "setup.exe").exists())
        t.equal(names, sorted(wanted), f"{shape.__name__}: every program is there")
        t.equal({each["id"] for each in t.programs()}, known, "cards after a question without an answer")
        flags = ["--choose", "Cave.exe"]
    program = t.install(Fixture(path), *flags)
    new = [each["name"] for each in t.programs() if each["id"] not in known]
    t.equal(len(new), 1, f"{shape.__name__}: cards {new}")
    target = t.entry(program)["target"]["path"]
    t.check(target.endswith("\\Cave.exe"), f"{shape.__name__}: {target} was chosen")
    t.check(t.mac_path(program, r"C:\windows\system32\mfc140u.dll").exists(), f"{shape.__name__}: the component is missing")
    t.check(not t.mac_path(program, r"C:\windows\syswow64\mfc140u.dll").exists(), f"{shape.__name__}: one ran that nobody needs")
    additions = [(each["kind"], each["by"], each["name"]) for each in t.ocx("additions", program["id"])]
    t.equal([each[:2] for each in additions], [("component", "automatic")], "additions")
    t.equal(t.ocx("needs", program["id"]), [], "what it still lacks")
    root = t.mac_path(program, target).parent
    found = {
        "files": {str(file.relative_to(root)): digest(file) for file in sorted(root.rglob("*")) if file.is_file()},
        "place": target, "name": program["name"], "icon": digest(program["icon_path"]), "additions": additions,
        "hidden programs": [each["name"] for each in t.bottle(program)["program"] if not each["shown"]],
    }
    t.ocx("open", program["id"], limit=t.patience)
    t.ocx("wait", program["id"], "--until", "window")
    t.equal(len(t.sessions(program)), 1, "starts")
    t.ocx("stop", program["id"])
    t.ocx("remove", program["id"], limit=t.patience)
    return found


def digest(file):
    return hashlib.sha256(pathlib.Path(file).read_bytes()).hexdigest()


def content(t, folder, tools="Zusätzliches"):
    """The person's download. The folder with the installers may have any name, and so may they."""
    (folder / "data").mkdir(parents=True)
    shutil.move(t.fixtures.needs_mfc().path, folder / "Cave.exe")
    shutil.move(t.fixtures.crash().path, folder / "UnityCrashHandler64.exe")
    (folder / "data/level.txt").write_text("level")
    installers(t, folder / tools)
    return folder


def installers(t, folder):
    folder.mkdir(parents=True)
    shutil.move(t.fixtures.visual_c("x64"), folder / "a.exe")
    shutil.move(t.fixtures.visual_c("x86"), folder / "b.exe")
    return folder


def folder(t, place):
    return content(t, place / "Cave")


def zipped(t, place):
    source = content(t, place / "Cave")
    archive = place / "Cave.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as file:
        for path in sorted(source.rglob("*")):
            file.write(path, path.relative_to(place))
    return archive


def as_7z(t, place):
    content(t, place / "Cave")
    subprocess.run(["/usr/bin/tar", "-C", place, "--format", "7zip", "-cf", place / "Cave.7z", "Cave"], check=True, timeout=60)
    return place / "Cave.7z"


def as_rar(t, place):
    """Written here, without compression, because macOS has nothing that makes one."""
    source = content(t, place / "Cave")

    def block(kind, flags, rest, data=b""):
        size = 7 + len(rest)
        body = struct.pack("<BHH", kind, flags, size) + rest
        return struct.pack("<H", zlib.crc32(body) & 0xFFFF) + body + data

    def entry(path):
        name = str(path.relative_to(place)).replace("/", "\\")
        data = path.read_bytes()
        plain = name.encode("ascii", "replace")
        # A name with other letters stands behind the plain one: here as UTF-16 with one flag byte for every four letters.
        wide = b""
        if plain.decode() != name:
            units = name.encode("utf-16-le")
            letters = [units[at:at + 2] for at in range(0, len(units), 2)]
            groups = [letters[at:at + 4] for at in range(0, len(letters), 4)]
            wide = b"\0\0" + b"".join(bytes([0b10101010]) + b"".join(group) for group in groups)
        full = plain + wide
        head = struct.pack("<IIBIIBBHI", len(data), len(data), 2, zlib.crc32(data), 0x5B990000, 29, 0x30, len(full), 0x20)
        return block(0x74, 0x8000 | (0x200 if wide else 0), head + full, data)

    archive = place / "Cave.rar"
    files = [entry(path) for path in sorted(source.rglob("*")) if path.is_file()]
    archive.write_bytes(b"".join([b"Rar!\x1a\x07\0", block(0x73, 0, bytes(6)), *files, block(0x7B, 0x4000, b"")]))
    return archive


def one_level_deeper(t, place):
    content(t, place / "Cave/Cave v1.0")
    return place / "Cave"


def the_exe_alone(t, place):
    return content(t, place / "Cave") / "Cave.exe"


def installers_beside_the_folder(t, place):
    source = content(t, place / "Cave/Game")
    (source / "Zusätzliches").rename(place / "Cave/Tools")
    return source / "Cave.exe"


def with_an_installed_program(t, place):
    """Its own setup file lies there too. The program is there already, so it is the one."""
    source = content(t, place / "Cave")
    (source / "Cave.pak").write_text("what only an installed one has")
    shutil.move(t.fixtures.setup("nsis", name="Cave").path, source / "setup.exe")
    return source


def only_the_installers(t):
    """No program of its own. The offer says so and names the program that needs one of them."""
    tools = installers(t, t.mac / "Only Tools")
    needs = t.install(t.fixtures.needs_mfc())
    t.install(t.fixtures.hello())
    offer = t.ocx("inspect", tools)
    t.equal((offer["components_only"], offer["needed_by"]), (True, [needs["id"]]), "the offer")
    t.ocx_fails("components-only", "install", tools, "--wait")
    known = len(t.programs())
    t.ocx("install", tools, "--bottle", needs["bottle"], "--wait", limit=t.patience)
    t.equal(len(t.programs()), known, "cards")
    t.equal(t.ocx("needs", needs["id"]), [], "what it still lacks")
