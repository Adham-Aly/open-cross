"""Which processes of a round there are, and killing some of them at a chosen moment."""
import ctypes
import dataclasses
import os
import pathlib
import signal
import time

import cleanup
import tomlfile

_system = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)


def program_of(pid):
    """Path of the program a process runs, empty when it is gone."""
    buffer = ctypes.create_string_buffer(4096)
    length = _system.proc_pidpath(pid, buffer, len(buffer))
    return os.fsdecode(buffer.raw[:length]) if length > 0 else ""


def arguments(pid):
    """What a process was started with. Only asked about processes of this run."""
    names = (ctypes.c_int * 3)(1, 49, pid)  # CTL_KERN, KERN_PROCARGS2
    size = ctypes.c_size_t(1 << 20)
    buffer = ctypes.create_string_buffer(size.value)
    if _system.sysctl(names, 3, buffer, ctypes.byref(size), None, 0) != 0 or size.value < 4:
        return []
    count = int.from_bytes(buffer.raw[:4], "little")
    _, _, rest = buffer.raw[4 : size.value].partition(b"\0")
    return [os.fsdecode(word) for word in rest.lstrip(b"\0").split(b"\0")[:count]]


def role(program, words):
    """The part a process plays, or None when it has just ended or is a tool of the system."""
    name = pathlib.Path(program).name
    if name in ("ocx", "launcher"):
        return name
    if name == "opencross-helper":
        return "watcher" if words[1:2] == ["watch"] else "helper"
    if name == "wineserver":
        return "server"
    if not words:
        return None
    image = words[0].lower()
    if image.endswith("oc-runner.exe"):
        return "runner"
    if image.startswith("c:\\windows\\"):
        return "service"
    return "program"


@dataclasses.dataclass
class Victim:
    pid: int
    program: str
    role: str

    def kill(self):
        """Only if it is still the process that was seen."""
        if program_of(self.pid) != self.program:
            return False
        try:
            os.kill(self.pid, signal.SIGKILL)
        except ProcessLookupError:
            return False
        return True


def alive(home, spared=()):
    """Everything that runs from this round's folder, except the spared process IDs."""
    found = []
    for pid, program in cleanup.processes(home).items():
        if pid not in spared and (part := role(program, arguments(pid))):
            found.append(Victim(pid, program, part))
    return found


@dataclasses.dataclass
class Attack:
    """When to strike, and whom. All of it follows from the seed; the exact moment depends on how busy the Mac is."""

    moment: str
    """`time`: after a share of the usual duration. `state`: once the job is in a state. `hunt`: once the first role runs."""
    share: float
    state: str
    delay: float
    roles: list
    """Whom to kill, the most wanted first. Those that do not run are passed over."""
    count: int

    @classmethod
    def drawn(cls, random, operation):
        roles = list(operation.roles if operation.has_processes() else ("ocx",))
        random.shuffle(roles)
        # Most processes live only for a part of the operation, so waiting for one is the surest way to meet it.
        moments = ["time", "hunt", "hunt"] + ["state"] * bool(operation.states)
        return cls(
            moment=random.choice(moments),
            share=random.uniform(0, operation.reach),
            state=random.choice(operation.states or ("",)),
            delay=random.choice((0, random.uniform(0, 0.03), random.uniform(0, 0.4), random.uniform(0, 1.5))),
            roles=roles,
            count=random.choice((1, 1, 2)),
        )

    def __str__(self):
        when = {
            "time": f"after {self.share:.0%} of the usual time",
            "state": f"{self.delay * 1000:.0f} ms after the job was {self.state}",
            "hunt": f"{self.delay * 1000:.0f} ms after {self.roles[0]} was seen",
        }[self.moment]
        return f"{when}, {self.count} of {' '.join(self.roles)}"

    def strike(self, t, call, usual, spared):
        """Waits for the moment and kills. Returns what was killed and what the round looked like then."""
        began = time.monotonic()
        limit = max(usual * 1.5, 1) + 5
        if self.moment == "time":
            time.sleep(self.share * usual)
        else:
            come = self._job_is_there if self.moment == "state" else self._first_role_is_there
            while not come(t, spared) and time.monotonic() < began + limit:
                if call.process.poll() is not None and self.moment == "state":
                    break
            time.sleep(self.delay)
        there = alive(t.home, spared)
        wanted = [v for name in self.roles for v in there if v.role == name]
        # Two of a kind are one role: the second victim is somebody else.
        chosen = list({v.role: v for v in reversed(wanted)}.values())[::-1]
        chosen.sort(key=lambda v: self.roles.index(v.role))
        states = " ".join(state_of_jobs(t)) or "no job"
        killed = [v for v in chosen[: self.count] if v.kill()]
        return killed, f"{(time.monotonic() - began) * 1000:.0f} ms, {states}, alive: {' '.join(sorted(v.role for v in there)) or 'nothing'}"

    def _job_is_there(self, t, _):
        return self.state in state_of_jobs(t)

    def _first_role_is_there(self, t, spared):
        return any(v.role == self.roles[0] for v in alive(t.home, spared))


def state_of_jobs(t):
    states = []
    for file in (t.support / "jobs").glob("[!.]*.toml"):
        try:
            states.append(tomlfile.load(file)["state"])
        except (OSError, ValueError, KeyError):
            continue
    return states
