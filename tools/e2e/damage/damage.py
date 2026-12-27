"""Accidents of every kind, and whether OpenCross puts itself right afterwards. run.sh explains the command line."""
import argparse
import contextlib
import functools
import os
import pathlib
import random
import secrets
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "lib"))

import cleanup
from harness import ROOT, Failure, Scenario, engines
from run import built_programs

import by_hand
import checks
import victims
from full_disk import Filling, small_disk
from operations import DONE, OPERATIONS, UNDONE, Undo
from world import QuietFixtures, World, processes_of_bottle

ROUND_LIMIT = {"fake": 600, "real": 1500}  # seconds
RESTART_LIMIT = 180


class Round:
    """One operation, one accident, the next start, and all checks."""

    def __init__(self, world, number, seed, only):
        self.world, self.t, self.number = world, world.t, number
        self.random = random.Random(f"{seed}/{number}")
        kinds = [
            kind for name, kind in OPERATIONS.items()
            if self.t.engine in kind.engines and (name == only or not only and not kind.only_by_name)
        ]
        self.kind = self.random.choices(kinds, [kind.weight for kind in kinds])[0]
        self.said = []
        self.hit = False
        """Did the accident really happen?"""

    def say(self, text):
        self.said.append(text)

    def run(self):
        """Kills something, if there is anything to kill at that moment."""
        self._prepare()
        attack = victims.Attack.drawn(self.random, self.operation)
        with_bystander = self.random.random() < 0.3 and self.kind.bystander
        self.from_finder = self.random.random() < 0.3
        pause = self.random.choice((0, 0, self.random.uniform(0, 1)))
        usual = self._usual_duration()
        attack.delay = min(attack.delay, usual / 2)
        spared = self.world.open_bystander() if with_bystander else set()
        self._begin(spared)
        self.say(f"{self._title()}: {attack}")
        call = self.operation.start()
        killed, view = attack.strike(self.t, call, usual, spared)
        self.hit = bool(killed)
        self.say(f"killed {' and '.join(v.role for v in killed) or 'nothing'}; {view}")
        answer = self._end_of(call, killed)
        time.sleep(pause)
        self.check_everything(spared, answer)

    def run_with_full_disk(self, disk):
        """Fills the disk. The first start afterwards still finds it full, the next one does not."""
        self._prepare()
        filling = Filling(self.random, self.operation)
        self.from_finder = False
        usual = self._usual_duration()
        self._begin(set())
        self.say(f"{self._title()}: {filling}")
        call = self.operation.start()
        try:
            filling.strike(disk, usual)
            self.hit = True
            answer = self._end_of(call, [])
            code, said = self.t.start("list").finish(RESTART_LIMIT)
            self.say(f"a start with the full disk ended with {code} {said.get('code', '')}")
        finally:
            disk.empty()
        self.check_everything(set(), answer)

    def _prepare(self):
        self.world.fresh()
        self.operation = self.kind(self.t, self.world, self.random)

    def _begin(self, spared):
        self.spared = spared
        self.operation.prepare()
        self.before = checks.bottles(self.t)

    def _title(self):
        operation = self.operation
        details = [f"{name}={value}" for name, value in vars(operation).items() if name in ("name", "files_too", "chosen")]
        details += ["the program runs"] * operation.running + ["another program runs"] * bool(self.spared)
        return " ".join([type(operation).__name__.lower(), *details])

    def _usual_duration(self):
        """How long the operation takes when nothing happens. The first time it is measured, with all checks."""
        key = (self.kind, self.operation.running)
        if key not in self.world.usual:
            self._begin(set())
            began = time.monotonic()
            answer = self.operation.start().finish(self.t.patience)
            self.world.usual[key] = time.monotonic() - began
            self.t.equal(answer[0], 0, f"exit code of an undisturbed {self._title()}, which said {answer[1]}")
            self.check_everything(set(), answer)
            self.world.fresh()
            self.said.clear()
        return self.world.usual[key]

    def _end_of(self, call, killed):
        """Exit code and answer of the command, or None when it was killed itself."""
        if any(v.role == "ocx" for v in killed):
            call.process.wait()
            return None
        answer = call.finish(self.t.patience + 60)
        why = f", {answer[1]['code']}: {answer[1]['detail']}" if answer[0] else ""
        self.say(f"the command ended with {answer[0]}{why}")
        return answer

    # ---- afterwards ----

    def check_everything(self, spared, answer):
        t, operation = self.t, self.operation
        checks.age_leftovers(t)
        began = time.monotonic()
        library = t.ocx("list", limit=RESTART_LIMIT)
        if (took := time.monotonic() - began) > 15:
            self.say(f"the next start took {took:.0f} s")
        outcome = self._judge(answer)
        self._look(outcome, spared, library)
        self._use(spared)
        if outcome == UNDONE and (call := operation.again()):
            call.succeed(t.patience)
            t.equal(operation.outcome(self.before, checks.bottles(t)), DONE, "doing it again")
            outcome = DONE
        self._look(outcome, spared, t.ocx("list"))

    def _judge(self, answer):
        outcome = self.operation.outcome(self.before, checks.bottles(self.t))
        self.say(f"afterwards: {outcome or 'as before'}")
        if answer and outcome:
            self.t.check(outcome in self.operation.after(answer), f"{outcome} after the command said {answer}")
        return outcome

    def _look(self, outcome, spared, listed):
        """`listed`: what the start just before has answered. The one after it must have nothing left to do."""
        t, world, operation = self.t, self.world, self.operation
        running = checks.running_bottles(listed)
        others = checks.strangers(t, spared) if operation.bottle not in running else {}
        if others:
            # macOS may open the program only now, long after `ocx` had asked for it and died.
            running = checks.running_bottles(t.ocx("list"))
            others = {} if operation.bottle in running else others
        t.equal(others, {}, "processes that nothing in the library explains")
        checks.second_start_changes_nothing(t, running)

        library = checks.in_order(t, operation.kept_files(outcome))
        operation.look(outcome, self.before)
        checks.belongings_kept(t, world, library, isinstance(operation, Undo))
        if spared:
            alive = {v.pid for v in victims.alive(t.home)}
            t.check(spared <= alive, f"processes of the other program are gone: {spared - alive}")

    def _use(self, spared):
        """Every program opens and stops."""
        t = self.t
        for program in t.programs():
            if spared and program["bottle"] == self.world.other["bottle"]:
                continue
            if program["state"] != "idle" or processes_of_bottle(t, program["bottle"]):
                t.ocx("stop", program["id"], limit=90)
            self.world.open_and_stop(program, self.from_finder)


# ---- many rounds ----


class Report:
    def __init__(self):
        self.failed, self.rounds, self.hits, self.in_a_row = [], 0, 0, 0

    def add(self, name, said, seconds, problem, hit):
        self.rounds += 1
        self.hits += hit
        self.in_a_row = 0 if problem else self.in_a_row + hit
        print(f"{'FAILED' if problem else 'passed'} {name} in {seconds:.0f} s: {'; '.join(said)}")
        if problem:
            self.failed.append(name)

    def end(self):
        print(f"{self.rounds} rounds, {self.hits} with an accident, {len(self.failed)} failed, the last {self.in_a_row} in a row without a loss")
        if self.failed:
            print(f"failed: {', '.join(self.failed)}")
        return 1 if self.failed else 0


@contextlib.contextmanager
def time_limit(seconds):
    def too_long(*_):
        raise Failure(f"the round took more than {seconds} seconds")

    signal.signal(signal.SIGALRM, too_long)
    signal.alarm(seconds)
    try:
        yield
    finally:
        signal.alarm(0)


def attempt(world, name, this, work, report, options):
    """Does the work of one round and reports it, whatever happens. `this`: a Round or a Case."""
    t, began, problem = world.t, time.monotonic(), None
    try:
        with time_limit(ROUND_LIMIT[t.engine]):
            work()
    except (Failure, OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as error:
        problem = error
    report.add(name, this.said, time.monotonic() - began, problem, this.hit)
    if problem:
        kind = "" if isinstance(problem, Failure) else f"{type(problem).__name__}: "
        print(f"  {kind}{problem}\n{t.diagnosis()}")
        if options.keep and t.home.exists():
            cleanup.stop(t.home)
            kept = options.folder / f"kept-{name.replace('/', '-').replace(' ', '-')}-{report.rounds}"
            # A copy, because the small disk will be gone.
            subprocess.run(["/bin/cp", "-cRp", t.home, kept], check=True, timeout=300)
            print(f"  kept: {kept}")
    world.clear()


def rounds(world, options, report, disk):
    numbers = [options.round] * options.times if options.round is not None else range(1, 10 * options.rounds)
    for number in numbers:
        if options.round is None and report.hits >= options.rounds:
            break
        this = Round(world, number, options.seed, options.only)
        work = functools.partial(this.run_with_full_disk, disk) if disk else this.run
        attempt(world, f"{options.seed}/{number}", this, work, report, options)


class Case:
    """One thing done by hand."""

    hit = True

    def __init__(self, world, run):
        self.world, self._run, self.said = world, run, []

    def run(self):
        self.world.fresh()
        self._run(self.world, self.said.append)


def cases(world, options, report):
    for name, run in by_hand.CASES.items():
        if name.startswith(options.only or ""):
            this = Case(world, run)
            attempt(world, name, this, this.run, report, options)


@contextlib.contextmanager
def engine_slot(needed):
    """Holds a slot of tools/slot.sh as long as a small command inside it waits for its input."""
    if not needed:
        yield
        return
    holder = subprocess.Popen(
        [ROOT / "tools/slot.sh", "engine", "/bin/sh", "-c", "echo held; exec cat"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    )
    holder.stdout.readline()
    try:
        yield
    finally:
        holder.stdin.close()
        holder.wait()


def main():
    parser = argparse.ArgumentParser(prog="tools/e2e/damage/run.sh")
    parser.add_argument("--rounds", type=int, default=20)
    parser.add_argument("--seed", default=secrets.token_hex(3))
    parser.add_argument("--round", type=int, help="only this one of the seed's rounds")
    parser.add_argument("--times", type=int, default=1, help="how often to repeat it; the exact moment differs each time")
    parser.add_argument("--only", help="one operation, or the cases by hand whose names begin like this")
    parser.add_argument("--engine", choices=engines.choices(), default="fake", help="real: the one that this Mac gets")
    parser.add_argument("--full-disk", action="store_true", help="fill a small disk instead of killing something")
    parser.add_argument("--by-hand", action="store_true", help="files deleted, damaged or locked by hand, each case once")
    parser.add_argument("--keep", action="store_true", help="keep the folders of failed rounds; tools/clean-run.sh deletes them")
    parser.add_argument("--bin-dir", type=pathlib.Path)
    options = parser.parse_args()
    options.engine = engines.choose(options.engine)
    if options.only and not options.by_hand and options.only not in OPERATIONS:
        parser.error(f"--only takes one of: {' '.join(OPERATIONS)}")

    def interrupted(number, _):
        raise KeyboardInterrupt(signal.Signals(number).name)

    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, interrupted)
    options.folder = folder = cleanup.checked(cleanup.RUN / os.environ["OC_WP"] / f"damage-{os.getpid()}")
    print(f"seed {options.seed}")
    report = Report()
    with built_programs(options) as programs, engine_slot(options.engine == "real"):
        disk = small_disk(folder / "disk") if options.full_disk else contextlib.nullcontext()
        with disk as disk:
            home = (disk.folder if disk else folder) / "home"
            t = Scenario(home, options.engine, programs, opens_windows=True)
            # What commands print must not depend on the disk that is filled.
            (folder / "calls").mkdir()
            (home / "calls").symlink_to(folder / "calls")
            t.fixtures = QuietFixtures(programs / "windows", home / "downloads", t.fake)
            try:
                world = World(t, random.Random(options.seed))
                cases(world, options, report) if options.by_hand else rounds(world, options, report, disk)
            finally:
                for left in (home, home.with_name("home-base")):
                    cleanup.clean(left)
    shutil.rmtree(folder / "calls")
    if not any(folder.iterdir()):
        folder.rmdir()
    return report.end()


if __name__ == "__main__":
    sys.exit(main())
