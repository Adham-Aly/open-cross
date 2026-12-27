"""A game that fills the screen by itself gets a title bar, nothing is held down that nobody holds, and Stage Manager has an icon."""
import pathlib
import re
import subprocess

from _probes import Probes, run

OPENS_WINDOWS = True
ENGINES = ("real",)
TITLE_BAR = 0x00C00000
STARTS = 40  # seconds that a program may need until its window is there


def scenario(t):
    t.set_up()
    probes = Probes(t)
    counts_as_it_asked(t, probes)
    fills_the_screen(t, probes)
    keeps_a_key(t, probes)
    has_its_icon(t)
    t.nothing_left_of_jobs()


def counts_as_it_asked(t, probes):
    """Otherwise a game takes no direction at all for Down, although no key and no controller says so."""
    for name in ("numbers-x64", "numbers-x86"):
        said = re.search(r"numbers: (\d+) wrong.*", run(t, probes.install(name)).text)
        t.check(said, f"{name} did not come to its end")
        print(f"  {name}: {said[0]}")
        t.equal(said[1], "0", f"kinds of arithmetic that {name} asked for and did not get")


def fills_the_screen(t, probes):
    """It does not know Alt+Enter, so it is given a window. A person who looks at another app meanwhile finds one too."""
    program = probes.install("input-x64", "45", "behind", "cover", windows=True)
    t.equal(t.entry(program)["class"], "game", "class")
    t.open(program)
    styles = lambda: [int(s, 16) & TITLE_BAR for s in re.findall(r" style ([0-9a-f]{8})", log(t, program))]
    t.wait_for("the game to fill the screen", lambda: 0 in styles(), STARTS)
    t.wait_for("its title bar", lambda: styles()[-1] == TITLE_BAR, STARTS)
    t.wait_ended(program)
    said = log(t, program)
    t.check("message DOWN: Alt" in said, "it was not asked the usual way first")
    t.equal(styles()[-1], TITLE_BAR, "title bar at the end")
    held = [line for line in said.splitlines() if line.endswith("HELD")]
    t.equal((held, re.findall(r"input: (\d+) held", said)), ([], ["0"]), "what is held although nobody touches anything")


def keeps_a_key(t, probes):
    """macOS never tells the release of a key to an app that is no longer in front."""
    program = probes.install("input-x64", "60", "behind", "hold", windows=True)
    t.open(program)
    down = lambda: re.findall(r"GetAsyncKeyState: Down (DOWN|up)", log(t, program))
    t.wait_for("the key to be held", lambda: down() == ["DOWN"], STARTS)
    t.stays("the engine never lets go of it", lambda: down() == ["DOWN"], 3)
    # The watcher sends it when it sees that another app came to the front. Here nothing may come to the front.
    runner = t.mac_path(program, r"C:\opencross\oc-runner.exe")
    runner.write_bytes((t.support / "bin/oc-runner.exe").read_bytes())
    t.ocx("run", program["id"], "--", r"C:\opencross\oc-runner.exe", "--let-go")
    t.wait_for("the key to be let go", lambda: down() == ["DOWN", "up"], 10)
    t.ocx("stop", program["id"])


def has_its_icon(t):
    """Stage Manager shows the icon of the app that macOS takes the program for. That is a folder of ours, or the engine's app."""
    program = t.install(t.fixtures.hello())
    t.open(program)
    pid = str(t.sessions(program)[-1]["main_pid"])
    said = subprocess.run(["/usr/bin/lsappinfo", "info", "-only", "bundlepath", pid], capture_output=True, text=True, check=True)
    app = pathlib.Path(re.search(r'="(.+)"', said.stdout)[1])
    print(f"  macOS takes it for {app.relative_to(t.support)}")
    marks = subprocess.run(["/usr/bin/xattr", "-px", "com.apple.FinderInfo", app], capture_output=True, text=True).stdout.split()
    t.check((app / "Icon\r").exists() and marks[8:9] == ["04"], f"{app} has no icon of its own")
    t.ocx("stop", program["id"])


def log(t, program):
    return pathlib.Path(t.sessions(program)[-1]["log"]).read_text(errors="replace")
