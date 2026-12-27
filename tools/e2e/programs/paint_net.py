"""paint.net: does not work on this engine; the app has to say so before and after, and leave nothing behind."""
import subprocess

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)

STARTS = 3
# Two faults of the newer engine's Direct2D, each on a thread of its own; the first one there ends the program. The older engine
# does not get that far.
CAUSES = {
    "no DXGI factory of version 7": "PaintDotNet.Dxgi.DXGI.CreateFactory7",
    "an effect is missing": "PaintDotNet.Direct2D1.D2D1Factory7.GetEffectProperties",
    "a custom effect breaks memory": "PaintDotNet.Direct2D1.GetDeviceFeatureSupportEffect",
}


def scenario(t):
    t.set_up()
    path = real.file("paint.net.5.2.1.install.x64.zip")
    warned(t, path)
    t.fixtures.windowed.add(path)
    running = t.start("install", path, "--wait")
    t.wait_until_installing()
    real.press_in_job(t, "OK")  # "This installer does not support the arm64 CPU architecture."
    running.fail("installer-failed", 300)
    t.equal(t.programs(), [], "programs after a refusal")
    t.nothing_left_of_jobs()

    # The publisher also offers the package alone. It installs, so the program itself has to be judged as well.
    package = package_of(t, path)
    warned(t, package)
    program = t.program(t.ocx("install", package, "--wait", limit=900)["added"][0])
    (t.bottle_folder(program) / "links").write_text("never")  # a crash report must not open the user's browser
    for _ in range(STARTS):
        t.ocx("open", program["id"])
        # If it stays open one day, this fails: then the warning has to go, and this script has to try the program.
        session = t.wait_ended(program, 120)
        t.equal(session["outcome"], "crashed", "outcome")
        log = open(session["log"], encoding="utf-8", errors="replace").read()
        found = [cause for cause, sign in CAUSES.items() if sign in log]
        t.check(found, "it ended for another reason than those we know")
        real.say(f"ended after {session['ended'] - session['started']} s: {', '.join(found)}")
    t.check(t.program(program["id"])["problem"], "the library says nothing of the crash")


def warned(t, path):
    notice = t.ocx("inspect", path)["notice"]
    t.check(notice and "Paint.NET" in str(notice), f"nothing warns of {path.name} beforehand: {notice}")


def package_of(t, path):
    """The .msi inside the installer, which is a 7-Zip archive behind a program."""
    folder = t.home / "unpacked"
    folder.mkdir()
    subprocess.run(["/usr/bin/tar", "-xf", path, "-C", folder], check=True)
    installer = next(folder.glob("*.exe")).read_bytes()
    archive = folder / "installer.7z"
    archive.write_bytes(installer[installer.index(b"7z\xbc\xaf\x27\x1c"):])
    subprocess.run(["/usr/bin/tar", "-xf", archive, "-C", folder, "x64/PaintDotNet_x64.msi"], check=True)
    return folder / "x64/PaintDotNet_x64.msi"
