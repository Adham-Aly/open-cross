"""Steam's client, started through its Mac app, behind the user's own app. Says what appears and when. Never signs in.

    . tools/env.sh <id>
    tools/slot.sh engine tools/slot.sh screen /usr/bin/python3 tools/e2e/programs/steam.py <home> <seconds>

<home> is a folder below .run/ in which `ocx add-steam` has been done and whose bin/ holds ocx and the others. Steam updates
itself at its first start, which can take many minutes. This waits until the sign-in window is there, at most <seconds>,
then lists Steam's windows and processes, stops it and checks that nothing is left. It ends with 0 only when all that held.
"""
import collections
import json
import os
import pathlib
import re
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "lib"))
import cleanup
import tomlfile

SIGN_IN = "Sign in to Steam"
HANDS = cleanup.ROOT / ".build/win/programs/hands.exe"
SETTLING = 15  # seconds in which the web views may still crash
LEAVING = 10  # seconds


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    home, limit = cleanup.checked(sys.argv[1]), int(sys.argv[2])
    environment = {**os.environ, "OPENCROSS_HOME": str(home)}

    def ocx(*words):
        done = subprocess.run([home / "bin/ocx", "--background", *words], env=environment, capture_output=True, text=True)
        answer = json.loads(done.stdout)
        if done.returncode:
            sys.exit(f"ocx {' '.join(words)}: {answer}")
        return answer

    steam = next(p for p in ocx("list")["programs"] if p["is_steam"] and not p["steam_app"])
    bottle = home / "support/bottles" / steam["bottle"]
    # "Steam", or "Steam 2" when a folder of that name was there.
    client = pathlib.Path(ocx("before-remove", steam["id"])["games"]["path"])
    subprocess.run(["/bin/cp", "-c", HANDS, pathlib.Path(ocx("c-drive", steam["id"])) / "hands.exe"], check=True)

    def session():
        return tomlfile.load(max((bottle / "sessions").glob("*.toml"), key=lambda f: f.stat().st_mtime))

    def windows():
        lines = ocx("run", steam["id"], "--", r"C:\hands.exe", "windows").splitlines()
        return [line.strip() for line in lines if line.startswith("[")]

    began = time.monotonic()

    def say(what):
        print(f"{time.monotonic() - began:6.1f} s  {what}", flush=True)

    (bottle / "links").write_text("never")  # its question would be on the user's screen
    ocx("open", steam["id"])
    signed_in_window, last_step, seen, shown = False, "", False, []
    try:
        while time.monotonic() - began < limit and not signed_in_window:
            now = session()
            if now["window_seen"] and not seen:
                seen = True
                say("the first window")
            if now.get("ended"):
                say(f"Steam has ended: {now['outcome']}")
                break
            step = last_line(client / "logs/bootstrap_log.txt")
            if step.split("(")[0] != last_step.split("(")[0]:
                last_step = step
                say(step)
            # The web views come only after the update.
            if (client / "logs/webhelper.txt").exists() or (client / "logs/cef_log.txt").exists():
                found = windows()
                if found != shown:
                    shown = found
                    say(f"windows: {found}")
                signed_in_window = any(SIGN_IN in window for window in found)
            time.sleep(2)
        if signed_in_window:
            time.sleep(SETTLING)
            say(f"windows later: {windows()}")
        say(f"processes: {dict(collections.Counter(names(cleanup.processes(home))))}")
    finally:
        stop = time.monotonic()
        ocx("stop", steam["id"])
        say(f"stopped within {time.monotonic() - stop:.1f} s")
        # The watcher still writes down how it ended.
        while (left := cleanup.processes(home)) and time.monotonic() - stop < LEAVING:
            time.sleep(0.2)
        say(f"processes left: {names(left)}")
    return 0 if signed_in_window and not left else 1


def names(processes):
    """Windows programs call themselves by their Windows path."""
    if not processes:
        return []
    asked = ["/bin/ps", "-o", "comm=", "-p", ",".join(map(str, processes))]
    lines = subprocess.run(asked, capture_output=True, text=True).stdout.splitlines()
    return [re.split(r"[\\/]", line.strip())[-1] for line in lines]


def last_line(path):
    lines = path.read_text(errors="replace").strip().splitlines() if path.exists() else []
    return lines[-1][:160] if lines else ""


if __name__ == "__main__":
    sys.exit(main())
