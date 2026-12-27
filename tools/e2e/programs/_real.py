"""What the scripts for real programs share: the files of test-programs/, looking at Windows windows, and the checks that
hold for every program.

None of it uses the Mac's mouse, keyboard or screen: `hands.exe` looks and presses from inside the Windows session.
"""
import hashlib
import json
import os
import pathlib
import re
import subprocess
import time

from fixtures import Fixture
from harness import ROOT, Failure

FILES = ROOT / "test-programs"
HANDS = ROOT / ".build/win/programs/hands.exe"
EYE = HANDS.with_name("eye.dll")
PICTURES = ROOT / ".build/pictures"
DOCUMENTS = r"C:\users\user\Documents"
STAYS_OPEN = 20  # seconds
WINDOW_WITHIN = 90  # far more than a user should wait: this Mac may be busy. The time itself is printed.
CRASH_LINES = ("Unhandled exception", "wine: Unhandled", "Unimplemented function")
NOT_A_PROGRAM = re.compile(r"uninst|remove|readme|help|website|manual", re.IGNORECASE)


def file(name):
    """A file of test-programs/, when it is the one LIST.md describes."""
    path = FILES / name
    if not path.exists():
        raise Failure(f"{path} is missing; LIST.md there says where it comes from")
    row = next((line for line in (FILES / "LIST.md").read_text(encoding="utf-8").splitlines() if f"[{name}]" in line), "")
    digest = hashlib.sha256()
    with open(path, "rb") as opened:
        for part in iter(lambda: opened.read(1 << 20), b""):
            digest.update(part)
    if f"`{digest.hexdigest()}`" not in row:
        raise Failure(f"{name} is not the file LIST.md describes")
    return path


def install(t, name, press=(), flags=(), limit=900):
    """Installs a file of test-programs/ with one command. `press`: the buttons of an installer that has to be shown. When the job
    asks which program is the main one, that is the suggested one."""
    path = file(name)
    if "--choose" not in flags:
        flags = (*flags, "--choose", "suggested")
    began = time.monotonic()
    if press:
        t.fixtures.windowed.add(path)
    running = t.start("install", path, *flags, "--wait")
    if press:
        t.wait_until_installing()
        press_in_job(t, *press, limit=limit)
    done = running.succeed(limit)
    t.check(done["added"], f"{name} added no program: {done}")
    say(f"{name} installed in {time.monotonic() - began:.0f} s")
    t.nothing_left_of_jobs()
    return t.program(done["added"][0])


def check_entry(t, program, name, exe, family=None, silent=False):
    """The library shows the right program, with its icon and its Mac app, and nothing that is no program."""
    t.equal(program["name"], name, "name")
    path = t.entry(program)["target"]["path"]
    t.check(path.lower().endswith(f"\\{exe.lower()}"), f"the wrong file was chosen: {path}")
    t.check(program["icon_path"] and pathlib.Path(program["icon_path"]).stat().st_size, "there is no icon")
    launcher = program["launcher_path"]
    done = subprocess.run(["/usr/bin/codesign", "--verify", "--strict", launcher], capture_output=True, text=True)
    t.equal(done.returncode, 0, f"signature of {launcher}: {done.stderr}")
    mine = [p for p in t.ocx("list")["programs"] if p["bottle"] == program["bottle"]]
    t.equal([p["name"] for p in mine if p["shown"]], [name], "programs shown for this installer")
    wrong = [p["name"] for p in mine if NOT_A_PROGRAM.search(p["name"])]
    t.equal(wrong, [], "entries that are no programs")
    receipt = t.receipt(program)
    t.equal((receipt.get("family"), receipt["silent"]), (family, silent), "installer and whether it was silent")


def check_life(t, program, flags=(), title=None):
    """Opens, stays open, stops without a rest, and opens again. Returns what its windows showed the first time."""
    began = time.monotonic()
    open_it(t, program, *flags)
    say(f"{program['name']}: window after {time.monotonic() - began:.1f} s")
    shown = wait_for_title(t, program, title) if title else windows(t, program)
    t.stays("the program is open", lambda: is_running(t, program), STAYS_OPEN)
    no_crash(t, program)
    stop(t, program)
    open_it(t, program)
    t.check(is_running(t, program), "it did not stay open the second time")
    stop(t, program)
    return shown


def open_it(t, program, *flags):
    t.ocx("open", program["id"], *flags)
    session = t.ocx("wait", program["id"], "--until", "window", "--limit", str(WINDOW_WITHIN), limit=WINDOW_WITHIN + 30)
    t.check(session["window_seen"], f"no window was seen: {session}")


def is_running(t, program):
    """Read from the files, so that asking often costs little."""
    return any(not session.get("ended") for session in t.sessions(program))


def stop(t, program):
    t.ocx("stop", program["id"])
    t.equal(t.engine_processes(), {}, "engine processes after Stop")


def no_crash(t, program):
    found = [line for line in t.logs(program).splitlines() if any(sign in line for sign in CRASH_LINES)]
    t.equal(found, [], "crash lines in the log")


def documents(t, program):
    """The program's Documents folder on the Mac."""
    return pathlib.Path(program["files_path"]) / "Documents"


def run(t, program, *command, limit=300):
    """Runs a Windows command in the program's bottle and returns its output."""
    return t.show(t.home / "bin/ocx", "run", program["id"], "--", *command).succeed(limit)


# ---- windows ----


def windows(t, program):
    """What the visible windows say, one line for each window and control."""
    return _use_hands(t, program, "windows")


def wait_for_title(t, program, title, limit=60):
    """Waits until a window has this in its title and returns what the windows say."""
    end = time.monotonic() + limit
    while True:
        shown = windows(t, program)
        if any(title in line for line in shown.splitlines() if line.startswith("[")):
            return shown
        t.check(time.monotonic() < end, f"no window has {title!r} in its title:\n{shown}")
        time.sleep(1)


def close(t, program, title):
    """Closes the window the way its close button does."""
    _use_hands(t, program, "close", "30", title)


def _use_hands(t, program, *words, limit=300):
    said = run(t, program, _hands(t.tree(program)), *words, limit=limit)
    # `ocx run` itself succeeds whatever the Windows command ends with.
    t.check(not re.search(r"^Ended with code \d+\.$", said, re.MULTILINE), f"hands.exe {words[0]} did not get through:\n{said}")
    return said


def _hands(tree):
    """Puts hands.exe and the library it needs for `play` into the tree and returns its Windows path."""
    folder = pathlib.Path(__file__).parent
    _compile(HANDS, folder / "hands.c", folder / "eye.h", "-municode", "-luser32")
    _compile(EYE, folder / "eye.c", folder / "eye.h", "-shared", "-ldxguid", "-lole32", "-luuid")
    for made in (HANDS, EYE):
        path = tree / "drive_c/opencross" / made.name
        path.unlink(missing_ok=True)  # a game may have the old one open
        subprocess.run(["/bin/cp", "-c", made, path], check=True)
    return r"C:\opencross\hands.exe"


def _compile(made, source, header, *options):
    if made.exists() and made.stat().st_mtime >= max(source.stat().st_mtime, header.stat().st_mtime):
        return
    made.parent.mkdir(parents=True, exist_ok=True)
    compiler = pathlib.Path(os.environ["OC_LLVM_MINGW"]) / "bin/x86_64-w64-mingw32-clang"
    new = made.with_name(f"{os.getpid()}-{made.name}")
    subprocess.run([compiler, "-O2", "-Wall", "-Wextra", "-Werror", "-s", source, "-o", new, *options], check=True)
    new.rename(made)


# ---- games ----


def play(t, program, title, *steps, limit=120):
    """Plays in the window with this in its title; hands.c explains the steps. Returns what the steps say."""
    return _use_hands(t, program, "play", str(limit), title, *steps, limit=limit * 5)


def picture(t, program, title, name):
    """Keeps what the game draws as .build/pictures/<name>.png, for a person to look at."""
    play(t, program, title, "picture:")
    PICTURES.mkdir(parents=True, exist_ok=True)
    path = PICTURES / f"{name}.png"
    drawn = t.mac_path(program, r"C:\opencross\picture.bmp")
    subprocess.run(["/usr/bin/sips", "-s", "format", "png", drawn, "--out", path], check=True, capture_output=True)
    say(f"picture: {path}")


def check_running(t, program, title, seconds=10):
    """The game draws and plays sound. How fast is printed, not judged: behind other windows macOS slows it down."""
    said = play(t, program, title, f"frames:{seconds}", "sound:2")
    rates = [int(frames) for frames, _ in re.findall(r"(\d+):(\d+) ", said)]
    t.check(len(rates) == seconds and sum(rates), f"it does not draw: {said}")
    pieces = int(re.search(r"sound: (\d+) pieces", said)[1])
    t.check(pieces, "it hands no sound to the sound device")
    say(f"{program['name']}: {sum(rates) / seconds:.0f} frames a second, {min(rates)} in the slowest second")


def no_links(t, program):
    """Keeps the program's links from opening a browser on this Mac."""
    (t.bottle_folder(program) / "links").write_text("never")


def quits(t, program):
    """Waits until a program that was told to quit has ended in good order."""
    t.equal(t.wait_ended(program)["outcome"], "ended", "outcome after quitting in the game")
    no_crash(t, program)


def press_in_job(t, *buttons, limit=300):
    """Presses buttons of the installer that runs. `ocx run` is refused meanwhile, so this starts the engine as the app
    does, through the helper and in the sandbox of that bottle."""
    job = next(job for job in t.jobs() if job["state"] == "installing")
    bottle = t.support / "bottles" / job["bottle"]
    tree, helper = bottle / "trees" / str(job["to_tree"]), t.support / "bin/opencross-helper"
    engine = next((t.support / "engines").iterdir()) / "wine"
    home, rules, requests = tree / "drive_c/opencross/home", bottle / "rules.txt", bottle / "requests"
    environment = {
        "PATH": "/usr/bin:/bin", "LANG": "en_US.UTF-8", "USER": "user", "LOGNAME": "user", "HOME": home,
        "CFFIXED_USER_HOME": home, "TMPDIR": f"{home}/tmp/", "WINEPREFIX": tree, "WINEMSYNC": "1", "WINEDEBUG": "-all",
        "WINE_COMPATDB_FILE": rules, "OPENCROSS_REQUESTS": requests,
    }
    sandbox = {
        "engine": engine, "tree": tree, "rules": rules, "helper": helper, "requests": requests, "read_only": [],
        "read_write": [], "launcher": None,
    }
    plan = {"program": engine / "bin/wine", "args": [_hands(tree), "press", str(limit), *buttons], "env": environment, "cwd": tree / "drive_c",
            "sandbox": sandbox}
    path = t.support / "work/plan-hands.json"
    path.write_text(json.dumps(plan, default=str))
    try:
        call = t.show(helper, "run", "--plan", path)
        code = call.wait(limit + 60)
    finally:
        path.unlink()
    said = "\n".join(line for line in call.output().splitlines() if not line.startswith(("compatdb:", "msync:")))
    t.equal(code, 0, f"pressing the installer's buttons\n{said}\nresult")


def say(text):
    """For the report of the run."""
    print(f"  {text}", flush=True)


def fixture(path):
    return Fixture(path)
