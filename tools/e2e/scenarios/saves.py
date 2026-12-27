"""What was reached with a program, wherever it saves: still there after an update and after Undo, and gone only when the program is deleted."""
from _library import REGISTRY

OPENS_WINDOWS = False

# Where games and programs save, besides the folders that lead out of the bottle.
PLACES = {
    "a Unity game": r"C:\users\user\AppData\LocalLow\Maker\Game\save.dat",
    "an Unreal game": r"C:\users\user\AppData\Local\Game\Saved\slot1.sav",
    "most others": r"C:\users\user\AppData\Roaming\Game\state.dat",
    "somebody at a desk": r"C:\users\user\Desktop\note.txt",
    "a game for all users": r"C:\ProgramData\Maker\Game\profile.dat",
    "an old game": "{own folder}\\score.dat",
}
OUTSIDE = {"a film": r"C:\users\user\Videos\film.mp4", "a letter": r"C:\users\user\Documents\letter.txt"}


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.setup("nsis", name="Fx Game", version="1.0"))
    # A second counts as part of the install.
    t.stays("the program is installed", lambda: t.programs(), 2)
    save(t, program, "first level")

    # An update keeps it, and going back does not lose what was reached with the newer one.
    t.install(t.fixtures.setup("nsis", name="Fx Game", version="2.0"), "--bottle", program["bottle"])
    check(t, program, "first level")
    t.stays("the update is installed", lambda: t.programs(), 2)
    save(t, program, "second level")
    t.ocx("undo", program["id"])
    check(t, program, "second level")

    # Another program never sees it. Deleting that one changes nothing here.
    other = t.install(t.fixtures.direct3d9())
    t.check(not t.mac_path(other, PLACES["most others"]).exists(), "another program got the saves")
    t.ocx("remove", other["id"], limit=t.patience)
    check(t, program, "second level")

    # Deleted and added again, it begins anew.
    files = t.files / "Files" / t.bottle(program)["files_folder"]
    t.ocx("remove", program["id"], limit=t.patience)
    t.equal(t.programs(), [], "programs after Delete")
    t.check(not files.exists(), "the files are still there")
    again = t.install(t.fixtures.setup("nsis", name="Fx Game", version="1.0"))
    for who, place in places(t, again).items():
        t.check(not t.mac_path(again, place).exists(), f"{who}: the save is still there")


def places(t, program):
    own_folder = t.entry(program)["target"]["path"].rsplit("\\", 1)[0]
    return {who: place.replace("{own folder}", own_folder) for who, place in (PLACES | OUTSIDE).items()}


def save(t, program, text):
    """Each file by a Windows program on the real engine, and the registry by one on both."""
    for place in places(t, program).values():
        folder, name = place.rsplit("\\", 1)
        path = t.mac_path(program, place)
        path.parent.mkdir(parents=True, exist_ok=True)
        if t.fake:
            path.write_text(text)
        else:
            t.ocx("run", program["id"], "--", "cmd", "/c", f"cd /d {folder}&& echo {text}> {name}", limit=t.patience)
        t.equal(path.read_text().strip(), text, path)
    t.ocx("run", program["id"], "--", "reg", "add", REGISTRY, "/v", "Reached", "/d", text, "/f", limit=t.patience)


def check(t, program, text):
    for who, place in places(t, program).items():
        t.equal(t.mac_path(program, place).read_text().strip(), text, f"what {who} has saved")
    said = t.ocx("run", program["id"], "--", "reg", "query", REGISTRY, "/v", "Reached", limit=t.patience)
    t.check(text in said, f"the registry says {said}")
