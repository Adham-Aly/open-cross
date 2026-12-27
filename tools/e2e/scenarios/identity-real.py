"""macOS knows every process of the engine by the right name, however it was started: none is slowed down behind other windows."""
import os
import pwd
import re
import shutil
import subprocess
import time

from harness import engines

OPENS_WINDOWS = True
ENGINES = ("real",)

# macOS slows a program down about half a minute after its window was last in front ("App Nap"), unless the preference
# NSAppSleepDisabled of the engine's name forbids that. So a program that keeps its priority goes by that name.
BEHIND = 60
LOOKS = 10


def scenario(t):
    t.check(nap_is_off(), f"this account has not switched App Nap off for {engines.identity()}: open OpenCross once")
    t.set_up()
    program = t.install(t.fixtures.hello())
    folder = t.mac_path(program, "C:\\")
    for name in ("by-hand.exe", "child.exe"):
        shutil.copyfile(t.mac_path(program, t.entry(program)["target"]["path"]), folder / name)

    t.open(program)
    installer = t.fixtures.setup()  # its window waits for a click that never comes
    ways = {
        "`ocx run`": ("by-hand.exe", "run", program["id"], "--", r"C:\by-hand.exe"),
        "started by another program": (
            "child.exe", "run", program["id"], "--", "cmd.exe", "/c", "start", "/wait", "", r"C:\child.exe"),
        "one of Windows' tools": ("regedit.exe", "tool", program["id"], "registry"),
        "an installer": (installer.path.name, "install", installer.path),
    }
    pids = {"opened": running(t, "fx-hello.exe")}
    for way, (image, *words) in ways.items():
        call = t.show(t.home / "bin/ocx", "--background", *words)
        pids[way] = running(t, image)
        if words[0] != "install":
            call.kill()  # only one `ocx` can run at a time, and what it started goes on without it
    time.sleep(BEHIND)
    seen = {way: [] for way in pids}
    for _ in range(LOOKS):
        ended = [way for way, pid in pids.items() if pid not in t.engine_processes()]
        t.equal(ended, [], "ended before the look")
        for way, pid in pids.items():
            seen[way].append(priority(pid))
        time.sleep(1)
    for way, found in seen.items():
        print(f"  {way}: highest priority {min(found)} to {max(found)}")
    slow = [way for way, found in seen.items() if max(found) < NORMAL]
    t.equal(slow, [], f"slowed down after {BEHIND} seconds behind other windows")

    call.cancel()
    call.wait(60)
    t.ocx("stop", program["id"])


# What macOS gives a thread that nothing slows down. These programs have 46. Without the right name the one that was opened had 4
# after a minute, `ocx run` and the tool had 20, and the other two kept 46.
NORMAL = 31


def nap_is_off():
    """Reads the real preference of this account, which the app sets and no test changes."""
    environment = {"HOME": pwd.getpwuid(os.getuid()).pw_dir, "PATH": "/usr/bin:/bin"}
    said = subprocess.run(["/usr/bin/defaults", "read", engines.identity(), "NSAppSleepDisabled"],
                          capture_output=True, text=True, env=environment)
    return said.stdout.strip() == "1"


def running(t, image):
    return t.wait_for(f"{image} to run", lambda: find(t, image), 60)


def find(t, image):
    """The process of the engine that runs this Windows program."""
    for pid in t.engine_processes():
        said = subprocess.run(["/bin/ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True).stdout
        if re.search(rf"(^|[\\/]){re.escape(image)}\b", said, re.IGNORECASE) and "cmd.exe" not in said and "start.exe" not in said:
            return pid
    return None


def priority(pid):
    """The highest one that any of its threads has."""
    said = subprocess.run(["/bin/ps", "-M", "-p", str(pid)], capture_output=True, text=True).stdout
    return max((int(n) for n in re.findall(r"\s(\d+)[TRF]\s", said)), default=0)
