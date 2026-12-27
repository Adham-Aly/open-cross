"""7-Zip: three installers of one program; archives keep every byte."""
import hashlib
import os
import zipfile

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 3000

NAME = "7-Zip File Manager"
INSTALLERS = (
    # file, buttons, family, silent, processor, folder
    ("7z2606-x64.msi", (), "msi", True, "x64", r"C:\Program Files\7-Zip"),
    ("7z2606-x64.exe", ("Install", "Close"), "seven-zip", False, "x64", r"C:\Program Files\7-Zip"),
    ("7z2606.exe", ("Install", "Close"), "seven-zip", False, "x86", r"C:\Program Files (x86)\7-Zip"),
)


def scenario(t):
    t.set_up()
    for file, press, family, silent, processor, folder in INSTALLERS:
        program = real.install(t, file, press)
        real.check_entry(t, program, NAME, "7zFM.exe", family, silent)
        entry = t.entry(program)
        t.equal((entry["arch"], entry["target"]["path"]), (processor, rf"{folder}\7zFM.exe"), "what was installed")
        real.check_life(t, program, title="7-Zip")
        round_trip(t, program, rf"{folder}\7z.exe")
        t.ocx("remove", program["id"])
        t.check(not t.bottle_folder(program).exists(), "the bottle is still there")


def round_trip(t, program, tool):
    folder = real.documents(t, program)
    (folder / "in").mkdir()
    contents = {"random.bin": os.urandom(3_000_000), "Grüße.txt": b"the same line again\r\n" * 100_000, "empty": b""}
    for name, content in contents.items():
        (folder / "in" / name).write_bytes(content)
    for kind in ("7z", "zip"):
        archive = rf"{real.DOCUMENTS}\made.{kind}"
        said = real.run(t, program, tool, "a", f"-t{kind}", archive, rf"{real.DOCUMENTS}\in\*")
        t.check("Everything is Ok" in said, f"packing said: {said}")
        said = real.run(t, program, tool, "x", "-y", rf"-o{real.DOCUMENTS}\out-{kind}", archive)
        t.check("Everything is Ok" in said, f"unpacking said: {said}")
        for name, content in contents.items():
            back = (folder / f"out-{kind}" / name).read_bytes()
            t.equal(hashlib.sha256(back).hexdigest(), hashlib.sha256(content).hexdigest(), f"{name} out of {kind}")
    # Another program's view of the same archive.
    with zipfile.ZipFile(folder / "made.zip") as archive:
        t.equal(archive.testzip(), None, "first damaged file in the zip")
