"""Daggerfall Unity, made with Unity: a new character, saving, going on; its saves survive another
build and Undo, and come back from a copy after Delete."""
import zipfile

import _real as real
import _saves as saves

OPENS_WINDOWS = True
ENGINES = ("real",)

TITLE = "Daggerfall Unity"
ZIP = "dfu_windows_64bit-v1.1.1.zip"
CHOICE = ("--choose", "DaggerfallUnity.exe")  # a crash handler lies beside it, so it asks
OWN = r"C:\users\user\AppData\LocalLow\Daggerfall Workshop\Daggerfall Unity"
# Without these it starts in full screen, in front of whoever uses this Mac, and asks for the folder. It adds the others itself.
SETTINGS = rf"""[Video]
ResolutionWidth = 1024
ResolutionHeight = 640
Fullscreen = False
[Daggerfall]
MyDaggerfallPath = {real.DOCUMENTS}\Daggerfall
"""

BROWN, STONE = "976e45", "575757"
START = ("button:480,558,0d400d", "key:escape")  # "Play", then a film
MENU = ("until:965,85,fcfc9c", "wait:1000")
IN_GAME = ("until:1012,600,866741", "wait:1500")  # the compass


def scenario(t):
    t.set_up()
    program, _ = with_character(t)
    # There is no version after this one, so another build is made of it.
    newer = t.mac / "DaggerfallUnity"
    with zipfile.ZipFile(real.file(ZIP)) as archive:
        archive.extractall(newer)
    with open(newer / "DaggerfallUnity.exe", "ab") as file:
        file.write(b"another build")
    saves.round_trip(t, program, newer, real.file(ZIP), lambda p: saved(t, p), lambda p: go_on(t, p), CHOICE)


def saved(t, program):
    return saves.digests(t.mac_path(program, OWN) / "Saves")


def go_on(t, program):
    """Opens it and loads the saved game."""
    real.open_it(t, program)
    load = ("click:467,170", "until:474,575,003300", "wait:1000", "click:474,549")
    real.play(t, program, TITLE, *START, *MENU, *load, *IN_GAME)
    real.picture(t, program, TITLE, "daggerfall-continued")
    real.close(t, program, TITLE)
    real.quits(t, program)


def with_character(t):
    """Installs it, makes a character, saves in the first dungeon and quits. Returns the program and the folder of what it saves."""
    program = real.install(t, ZIP, flags=CHOICE)
    real.check_entry(t, program, TITLE, "DaggerfallUnity.exe")
    real.no_links(t, program)
    with zipfile.ZipFile(real.file("DaggerfallGameFiles.zip")) as archive:
        archive.extractall(real.documents(t, program) / "Daggerfall")
    own = t.mac_path(program, OWN)
    own.mkdir(parents=True)
    (own / "settings.ini").write_text(SETTINGS)

    real.open_it(t, program)
    real.play(t, program, TITLE, *START, *MENU)
    real.play(t, program, TITLE, *new_character())
    real.play(t, program, TITLE, *into_the_game(), "look:300,0", "wait:500", "key:f9")
    t.wait_for("the saved game", lambda: (own / "Saves/SAVE0/SaveInfo.txt").exists())
    real.picture(t, program, TITLE, "daggerfall")
    real.check_running(t, program, TITLE)
    real.close(t, program, TITLE)
    real.quits(t, program)
    return program, own


def new_character():
    ok = ("wait:700", "click:905,584")
    who = ("click:467,341", "until:512,320,304820", "wait:700", "click:297,175", f"until:512,200,{BROWN}", "wait:700", "key:y",
           "until:512,200,301808", "wait:700", "click:616,338", f"until:512,200,{STONE}", "wait:700", "click:512,290",
           "until:512,200,c49a69", "wait:700", "double:512,240", "until:400,405,848484", "wait:700", "click:408,405",
           "until:512,320,7f6a02", "wait:700", "click:512,240", f"until:512,320,{BROWN}", "wait:700", "click:512,500",
           "until:905,584,e2dc00", "wait:700", "type:Wayrest", "key:enter", "until:965,85,4e4e4e", *ok)
    # How many points there are to give is up to chance. More clicks than points do no harm.
    points = (f"until:120,90,{STONE}", "wait:700", *["click:166,86"] * 20, *ok, "until:512,320,848484", "wait:700",
              *["click:749,112"] * 8, *["click:749,270"] * 8, *["click:749,426"] * 8, *ok)
    return (*who, *points, f"until:512,200,{BROWN}", *ok, f"until:120,90,{STONE}", *ok)


def into_the_game():
    films = ("wait:3000", "key:escape") * 3
    return (*films, f"until:512,200,{BROWN}", "wait:1500", "click:512,300", "until:408,370,c5c5c5", "wait:700", "click:616,370", *IN_GAME)
