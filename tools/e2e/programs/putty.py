"""PuTTY: one program file and nothing else."""
import shutil

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)


def scenario(t):
    t.set_up()
    # Alone in a folder, as in Downloads. Next to other files the whole folder would be offered.
    path = t.mac / "putty.exe"
    shutil.copyfile(real.file("putty.exe"), path)
    program = t.install(real.fixture(path))
    path.unlink()  # the library has its own copy
    real.check_entry(t, program, "PuTTY suite", "putty.exe")
    shown = real.check_life(t, program, title="PuTTY Configuration")
    t.check("Host Name (or IP address)" in shown.replace("&", ""), f"its window is not filled in:\n{shown}")
