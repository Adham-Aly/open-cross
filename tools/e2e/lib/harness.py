"""What a scenario works with: its own OpenCross folder, `ocx`, and questions about files and processes."""
import contextlib
import hashlib
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import time
import uuid

import cleanup
import tomlfile
from fixtures import Fixtures

ROOT = cleanup.ROOT
sys.path.append(str(ROOT / "tools"))
import engines  # noqa: E402

REAL_ENGINE = cleanup.RUN / "shared"  # one prepared engine for everybody, only ever cloned
PROGRAMS = ("ocx", "opencross-helper", "opencross-launcher", "oc-fake-wine")


class Failure(Exception):
    """The scenario did not go as it should. The text is for the person who reads the result."""


def _load_all(folder):
    """The TOML files of a folder, without those that are deleted while it is read."""
    found = []
    for file in folder.glob("*.toml"):
        with contextlib.suppress(FileNotFoundError):
            found.append(tomlfile.load(file))
    return found


def _template_code():
    """Changes with everything in the app that has a part in making a template."""
    folder, code = ROOT / "crates/oc-engine", hashlib.sha256()
    for file in sorted([*folder.glob("src/*.rs"), *folder.glob("data/*")]):
        code.update(file.name.encode() + b"\0" + file.read_bytes())
    return code.hexdigest()


# What macOS blocks in the threads that the app's core works in. Whatever such a thread starts inherits that, down to the
# engine, and `ocx` has none of it by itself. So every command begins as if the app had started it.
BLOCKED_IN_THE_APP = {1, 2, 3, 6, 14, 15, 16, *range(18, 27), *range(28, 32)}


def _as_from_the_app():
    signal.pthread_sigmask(signal.SIG_BLOCK, BLOCKED_IN_THE_APP)


class Call:
    """A running command."""

    def __init__(self, scenario, command):
        command = [str(word) for word in command]
        self.text = " ".join([pathlib.Path(command[0]).name, *command[1:]])
        self._folder = scenario.home / "calls" / uuid.uuid4().hex
        self._folder.mkdir(parents=True)
        # Files, not pipes: a program started on the way may keep them open for longer than the command lives.
        with open(self._folder / "out", "wb") as out, open(self._folder / "err", "wb") as err:
            self.process = subprocess.Popen(
                command, stdin=subprocess.DEVNULL, stdout=out, stderr=err, cwd=scenario.home,
                env=scenario.environment, preexec_fn=_as_from_the_app,
            )
        scenario.last_call = self

    def output(self):
        return (self._folder / "out").read_text(errors="replace") + (self._folder / "err").read_text(errors="replace")

    def wait(self, limit):
        """Waits for the end and returns the exit code."""
        try:
            return self.process.wait(limit)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
            raise Failure(f"`{self.text}` did not end within {limit} seconds") from None

    def finish(self, limit):
        """Waits for the end of an `ocx` command. Returns the exit code and what it said."""
        code = self.wait(limit)
        try:
            return code, json.loads((self._folder / "out").read_bytes())
        except ValueError:
            raise Failure(f"`{self.text}` ended with {code} and did not print JSON") from None

    def succeed(self, limit=60):
        code, answer = self.finish(limit)
        if code != 0:
            raise Failure(f"`{self.text}` failed with {answer}")
        return answer

    def fail(self, expected, limit=60):
        """Waits for the end, which has to be a failure with this code; None accepts every code."""
        code, answer = self.finish(limit)
        if code != 1 or not isinstance(answer, dict) or answer.get("code") != (expected or answer.get("code")):
            raise Failure(f"`{self.text}` should have failed with {expected or 'any code'}. It ended with {code}: {answer}")
        return answer

    def cancel(self):
        self.process.send_signal(signal.SIGINT)

    def kill(self):
        self.process.kill()
        self.process.wait()


class Scenario:
    def __init__(self, home, engine, programs, opens_windows):
        self.home, self.engine, self.fake = home, engine, engine == "fake"
        self.support, self.files, self.launchers = home / "support", home / "files", home / "launchers"
        self.mac = home / "mac"  # stands for the user's own folders
        self.release = engines.table()[engines.this_macs()]  # what the app's table says about the engine
        self.last_call = None
        self._opens_windows = opens_windows
        self.environment = {**os.environ, "OPENCROSS_HOME": str(home)}
        self.fixtures = Fixtures(programs / "windows", home / "downloads", self.fake)
        # Installing and copying take longer on the real engine.
        self.patience = 60 if self.fake else 300
        self.mac.mkdir(parents=True)
        self.bin_dir = programs
        self.use_version(programs)

    def use_version(self, programs):
        """Puts `ocx` and the others into place, over those of another version, as when a person replaces the app."""
        # ocx finds the other programs beside itself, as the app does.
        folder = self.home / "bin"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir()
        sources = [programs / name for name in PROGRAMS] + [programs / "windows/oc-runner.exe"]
        subprocess.run(["/bin/cp", "-cp", *sources, folder], check=True)

    def pretend_macos_of(self, version):
        """From now on the app finds itself on a Mac that gets this engine."""
        self.environment[engines.TEST_MAC] = engines.mac_for(version)

    # ---- commands ----

    def show(self, *command):
        """Starts a command that may bring something to the screen. Nothing else in the scenarios does."""
        self.check(self._opens_windows, "this scenario opens windows, so it has to say OPENS_WINDOWS = True")
        return Call(self, command)

    def start(self, *words):
        """Starts `ocx`."""
        # In the background: the user's own app has to stay in front of what a scenario opens.
        command = [self.home / "bin/ocx", "--background", *words]
        if words[0] in ("open", "tool") or "--show" in words or self.fixtures.windowed.intersection(words):
            return self.show(*command)
        return Call(self, command)

    def ocx(self, *words, limit=60):
        return self.start(*words).succeed(limit)

    def ocx_fails(self, code, *words, limit=60):
        return self.start(*words).fail(code, limit)

    # ---- the way to a program ----

    def set_up(self, from_nothing=False):
        """Gets the engine ready. The real one is prepared once and then cloned, unless asked otherwise."""
        if self.fake:
            folder = self.home / "fake-engine"
            subprocess.run([self.home / "bin/oc-fake-wine", "--make-engine", folder], check=True, timeout=60)
            self.environment["OPENCROSS_FAKE_ENGINE"] = str(folder)
            # What Microsoft's installers bring cannot be used without the real engine.
            self.environment["OPENCROSS_OFFLINE"] = "1"
        elif not from_nothing:
            self.bring_engine(engines.this_macs())
        self.ocx("setup", limit=600)

    def bring_engine(self, version):
        """Clones a real engine into place. Each is prepared once, and its template anew when the code that makes it has changed:
        a person who gets the app has no older one."""
        name = f"{engines.PREFIX}{version}"
        prepared = REAL_ENGINE / "support/engines" / name
        # Two runs may start at the same time; the first one prepares it for both.
        with cleanup.locked(ROOT / ".build/e2e-engine.lock"):
            made_with, now = REAL_ENGINE / f"{name}.made-with", _template_code()
            if not made_with.exists() or made_with.read_text() != now:
                (prepared / "ready").unlink(missing_ok=True)
            if not (prepared / "ready").exists():
                environment = {
                    **self.environment, "OPENCROSS_HOME": str(REAL_ENGINE), engines.TEST_MAC: engines.mac_for(version),
                }
                REAL_ENGINE.mkdir(parents=True, exist_ok=True)
                print("preparing the real engine, once for all scenarios")
                subprocess.run([self.home / "bin/ocx", "setup"], env=environment, check=True, timeout=900,
                               stdout=subprocess.DEVNULL)
                made_with.write_text(now)
            (self.support / "engines").mkdir(parents=True, exist_ok=True)
            subprocess.run(["/bin/cp", "-cRp", prepared, self.support / "engines"], check=True, timeout=300)

    def asked(self, path, *flags):
        """What the job asks about this file before it goes on: the rows from which the person picks a program. The job is
        cancelled then."""
        error = self.ocx_fails("nothing-installed", "install", path, *flags, limit=self.patience)
        self.check("rows" in error["params"], f"there was no question about {path.name}: {error}")
        return json.loads(error["params"]["rows"])

    def install(self, fixture, *flags):
        """Adds a file to the library and returns its first program. When the job asks which one it is, that is the suggested one."""
        if "--choose" not in flags:
            flags += ("--choose", "suggested")
        job = self.ocx("install", fixture.path, *flags, "--wait", limit=self.patience)
        self.check(job["added"], f"the job for {fixture.path.name} added no program: {job}")
        program = self.program(job["added"][0])
        if fixture.arguments:
            self.ocx("set", program["id"], f"arguments={fixture.arguments}")
        return program

    def open(self, program, *flags):
        """Opens it and waits for its window."""
        self.ocx("open", program["id"], *flags)
        self.ocx("wait", program["id"], "--until", "window")

    def open_from_finder(self, program):
        """The way that does not go through OpenCross."""
        # -g leaves the user's own app in front. Not -j: Wine shows a hidden app again, and that activates it.
        self.equal(self.show("/usr/bin/open", "-g", "-n", program["launcher_path"]).wait(30), 0, "exit code of `open`")

    def wait_ended(self, program, limit=60):
        """Waits for the end and returns the newest session."""
        self.ocx("wait", program["id"], "--until", "ended", "--limit", limit, limit=limit + 10)
        session = self.sessions(program)[-1]
        self.check(session.get("ended"), f"the session has no end: {session}")
        return session

    # ---- what is there ----

    def problem(self, program):
        """The code of what the library says about it, or None."""
        problem = self.ocx("problem", program["id"])
        return problem and problem["code"]

    def programs(self):
        return [program for program in self.ocx("list")["programs"] if program["shown"]]

    def program(self, wanted):
        found = [program for program in self.ocx("list")["programs"] if program["id"] == wanted]
        self.check(found, f"program {wanted} is not in the library")
        return found[0]

    def bottle_folder(self, program):
        return self.support / "bottles" / program["bottle"]

    def bottle(self, program):
        return tomlfile.load(self.bottle_folder(program) / "bottle.toml")

    def entry(self, program):
        """The program's part of bottle.toml."""
        return next(entry for entry in self.bottle(program)["program"] if entry["id"] == program["id"])

    def receipt(self, program):
        return tomlfile.load(self.bottle_folder(program) / "receipts" / f"{program['id']}.toml")

    def trees(self, program):
        return sorted(int(path.name) for path in (self.bottle_folder(program) / "trees").iterdir())

    def tree(self, program):
        """Folder of the live tree."""
        return self.bottle_folder(program) / "trees" / str(self.bottle(program)["live_tree"])

    def mac_path(self, program, windows):
        """Where a file on `C:` is, ignoring case like Windows. It need not exist."""
        path = self.tree(program) / "drive_c"
        for name in windows.split("\\")[1:]:
            same = [found for found in path.iterdir() if found.name.lower() == name.lower()] if path.is_dir() else []
            path = same[0] if same else path / name
        return path

    def sessions(self, program):
        """Sessions of this program, oldest first."""
        found = _load_all(self.bottle_folder(program) / "sessions")
        found = [session for session in found if session.get("program") == program["id"]]
        return sorted(found, key=lambda session: (session["started"], session["main_pid"]))

    def logs(self, program):
        """The logs of all its sessions."""
        paths = [pathlib.Path(session["log"]) for session in self.sessions(program)]
        return "\n".join(path.read_text(errors="replace") for path in paths if path.exists())

    def was_given(self, program, windows_path):
        """Was it started with this file? The header of the log names the arguments, with `\\` for each backslash."""
        return windows_path.replace("\\", "\\\\") in self.logs(program)

    def problems(self, program):
        """Why the helper could not start it."""
        return [problem for problem in _load_all(self.support / "problems") if problem["program"] == program["id"]]

    def jobs(self):
        return _load_all(self.support / "jobs")

    def engine_processes(self):
        """Those of the engine itself, and of the copies that have the name and the icon of a program."""
        engines, bottles = f"{self.support}/engines/", f"{self.support}/bottles/"
        return {
            pid: path for pid, path in cleanup.processes(self.home).items()
            if path.startswith(engines) or path.startswith(bottles) and "/faces/" in path
        }

    # ---- expectations ----

    def check(self, condition, message):
        if not condition:
            raise Failure(message)

    def equal(self, actual, expected, what):
        self.check(actual == expected, f"{what}: expected {expected!r}, found {actual!r}")

    def wait_for(self, what, condition, limit=30):
        """Waits until the condition holds and returns what it gave."""
        end = time.monotonic() + limit
        while not (result := condition()):
            self.check(time.monotonic() < end, f"waited {limit} seconds for {what}")
            self.pause()
        return result

    def stays(self, what, condition, seconds=3):
        """For what must not happen: the condition has to hold all that time."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.check(condition(), f"no longer true: {what}")
            self.pause()

    def pause(self):
        """Between two looks at the same thing."""
        time.sleep(0.05)

    def wait_until_installing(self):
        """Waits until an installer really runs."""
        self.wait_for("a job to be installing", lambda: [job for job in self.jobs() if job["state"] == "installing"], 60)
        self.wait_for("the installer's processes", self.engine_processes, 60)
        self.stays("the installer runs", self.engine_processes, 1)

    def nothing_left_of_jobs(self):
        self.equal(self.jobs(), [], "job files")
        work = self.support / "work"
        self.equal(sorted(path.name for path in work.iterdir()) if work.exists() else [], [], "work folder")

    def nothing_runs(self, limit=20):
        """An idle session of the engine ends by itself after a few seconds."""
        self.wait_for("every process to end", lambda: not cleanup.processes(self.home), limit)

    # ---- for the report ----

    def diagnosis(self):
        """What helps to understand a failure: the last command and the ends of the logs."""
        parts = []
        if self.last_call:
            parts.append((f"last command: {self.last_call.text}", self.last_call.output()))
        logs = [path for path in (self.support / "logs").rglob("*.log") if path.is_file()]
        for path in sorted(logs, key=lambda path: path.stat().st_mtime)[-4:]:
            parts.append((str(path.relative_to(self.home)), path.read_text(errors="replace")))
        with contextlib.suppress(OSError, RuntimeError):
            parts.append(("processes", "\n".join(f"{pid} {path}" for pid, path in cleanup.processes(self.home).items())))
        return "\n".join(f"---- {title}\n{_shortened(text)}" for title, text in parts if text.strip())


def _shortened(text):
    """Start and end of a text, without the engine's long account of its settings."""
    lines = [line[:300] for line in text.splitlines() if not line.startswith("compatdb:")]
    return "\n".join(lines if len(lines) <= 45 else [*lines[:15], "...", *lines[-30:]])
