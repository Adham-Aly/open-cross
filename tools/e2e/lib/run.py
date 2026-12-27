"""Runs scenarios. tools/e2e/run.sh explains the command line."""
import argparse
import ast
import contextlib
import importlib.util
import os
import pathlib
import signal
import subprocess
import sys
import time

import cleanup
import earlier
from harness import PROGRAMS, ROOT, Failure, Scenario, engines

SCENARIOS = ROOT / "tools/e2e/scenarios"
REAL_PROGRAMS = ROOT / "tools/e2e/programs"  # the same with programs people use, which are big and slow
WINDOWS_PROGRAMS = ROOT / ".build/win"
LIMITS = {"fake": 300, "real": 1500}  # seconds for one scenario; LIMIT in its file replaces the second


class Description:
    """What a scenario file says about itself, read without running it."""

    NAMES = ("OPENS_WINDOWS", "ENGINES", "TAKES_FRONT", "NEEDS_PERSON", "LIMIT", "NEEDS_VERSION")

    def __init__(self, path):
        module = ast.parse(path.read_text(encoding="utf-8"))
        values = {
            node.targets[0].id: ast.literal_eval(node.value)
            for node in module.body
            if isinstance(node, ast.Assign)
            and isinstance(node.targets[0], ast.Name)
            and node.targets[0].id in self.NAMES
        }
        self.is_scenario = any(isinstance(node, ast.FunctionDef) and node.name == "scenario" for node in module.body)
        if not self.is_scenario:  # a tool that lies beside them
            return
        if "OPENS_WINDOWS" not in values:
            sys.exit(f"e2e: {path} has to say OPENS_WINDOWS = True or False")
        self.path, self.name = path, path.stem
        self.text = ast.get_docstring(module).splitlines()[0]
        self.opens_windows = values["OPENS_WINDOWS"]
        self.engines = values.get("ENGINES", ("fake", "real"))
        self.takes_front = values.get("TAKES_FRONT", False)
        self.needs_person = values.get("NEEDS_PERSON")
        self.needs_version = values.get("NEEDS_VERSION")
        """Tag of an earlier version whose programs it uses as well."""
        self.limits = {**LIMITS, "real": values.get("LIMIT", LIMITS["real"])}

    def only_by_name(self, engine):
        """Why it is not run together with the others, or None."""
        if self.needs_person:
            return f"needs a person, {self.needs_person}"
        if self.takes_front and engine == "real":
            return "takes the front, away from what the user is doing: --in-front"
        return None

    def why_not(self):
        """Why it cannot run here, not even by name, or None."""
        return self.needs_version and earlier.why_not(self.needs_version, engines.this_macs())

    def slots(self, engine):
        """Always in this order, so that two runs never wait for each other."""
        return ["engine"] * (engine == "real") + ["screen"] * self.opens_windows


def held_slots():
    """Slots that a tools/slot.sh around this run already holds."""
    held, pid = set(), os.getppid()
    while pid > 1:
        answer = subprocess.run(["/bin/ps", "-o", "ppid=,args=", "-p", str(pid)], capture_output=True, text=True)
        if not answer.stdout.strip():
            break
        parent, *words = answer.stdout.split()
        if words and words[0].endswith("lockf"):
            held |= {pathlib.Path(word).stem for word in words if word.startswith(str(ROOT / ".build/slots"))}
        pid = int(parent)
    return held


@contextlib.contextmanager
def built_programs(options):
    """Builds our programs and the Windows ones. Gives a folder with copies, so that nobody's next build disturbs this run."""
    commands = [["win/build.sh"]]
    if not options.bin_dir:
        packages = [word for name in PROGRAMS for word in ("-p", name)]
        commands.append(["tools/slot.sh", "cargo", "cargo", "build", "--quiet", "--locked", *packages])
        commands.append(["tools/slot.sh", "cargo", "cargo", "build", "--quiet", "--locked", "-p", "oc-inspect",
                         "--features", "samples", "--example", "sign"])
    for command in commands:
        done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if done.returncode:
            sys.exit(f"{done.stdout}\ne2e: `{' '.join(command)}` failed")
    source = options.bin_dir or pathlib.Path(os.environ["CARGO_TARGET_DIR"]) / "debug"
    copies = cleanup.checked(cleanup.RUN / os.environ["OC_WP"] / "e2e" / f"programs-{os.getpid()}")
    (copies / "windows").mkdir(parents=True)
    try:
        subprocess.run(["/bin/cp", "-cp", *(source / name for name in PROGRAMS), copies], check=True)
        subprocess.run(["/bin/cp", "-cp", source / "examples/sign", copies], check=True)
        windows = [WINDOWS_PROGRAMS / name for name in ("oc-runner.exe", "x86", "x64", "arm64")]
        subprocess.run(["/bin/cp", "-cRp", *windows, copies / "windows"], check=True)
        yield copies
    finally:
        cleanup.clean(copies)


def run_inside(description, options):
    """Runs one scenario in this process. Whatever happens, its processes and files are gone afterwards."""

    limit = description.limits[options.engine]

    def interrupted(number, _):
        raise Failure(f"stopped by {signal.Signals(number).name}")

    def too_long(*_):
        raise Failure(f"the scenario took more than {limit} seconds")

    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, interrupted)
    signal.signal(signal.SIGALRM, too_long)
    signal.alarm(limit)

    home = cleanup.checked(cleanup.RUN / os.environ["OC_WP"] / "e2e" / f"{description.name}-{os.getpid()}")
    began, problem = time.monotonic(), None
    scenario = None
    try:
        sys.path.insert(0, str(description.path.parent))  # for modules that scenarios share
        module_spec = importlib.util.spec_from_file_location("scenario", description.path)
        module = importlib.util.module_from_spec(module_spec)
        module_spec.loader.exec_module(module)
        scenario = Scenario(home, options.engine, options.bin_dir, description.opens_windows)
        module.scenario(scenario)
        scenario.nothing_runs()
    except Exception as error:  # a fault in the scenario itself must be reported and cleaned up as well
        problem = error
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP, signal.SIGALRM):
        signal.signal(number, signal.SIG_IGN)

    if problem:
        place = _place_in(problem, description.path)
        kind = "" if isinstance(problem, Failure) else f"{type(problem).__name__}: "
        print(f"FAILED {description.name} ({options.engine}), {place}: {kind}{problem}")
        if scenario:
            print(scenario.diagnosis())
    if options.keep:
        cleanup.stop(home)
        print(f"kept: {home}")
    else:
        cleanup.clean(home)
    if not problem:
        print(f"passed {description.name} ({options.engine}) in {time.monotonic() - began:.0f} s")
    return 1 if problem else 0


def _place_in(problem, path):
    place, trace = f"after the last line of {path.name}", problem.__traceback__
    while trace:
        if trace.tb_frame.f_code.co_filename == str(path):
            place = f"{path.name} line {trace.tb_lineno}"
        trace = trace.tb_next
    return place


def run_all(chosen, left_out, options):
    """Runs each scenario in its own process, holding the slots it needs."""
    signal.signal(signal.SIGINT, signal.default_int_handler)  # a shell's `&` may have turned it off
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    held = held_slots()
    for description in chosen:
        if "screen" in held and "engine" in description.slots(options.engine) and "engine" not in held:
            sys.exit("e2e: run this without tools/slot.sh screen: the engine slot has to be taken first")
    left_out = [(d, d.only_by_name(options.engine)) for d in left_out]
    left_out += [(d, why) for d in chosen if (why := d.why_not())]
    chosen = [d for d in chosen if not d.why_not()]
    tag = next((d.needs_version for d in chosen if d.needs_version), None)
    other_version = earlier.built(tag, PROGRAMS) if tag else contextlib.nullcontext()
    with other_version as other, built_programs(options) as programs:
        if tag:
            earlier.lay_out(tag, other, programs)
        failed = [description.name for description in chosen if not passes(description, options, programs, held)]
    for description, why in left_out:
        print(f"not run: {description.name} {why}")
    counts = f"{len(chosen) - len(failed)} passed, {len(failed)} failed, {len(left_out)} not run"
    print(f"{counts}. Failed: {' '.join(failed)}" if failed else counts)
    return 1 if failed else 0


def passes(description, options, programs, held):
    command = [sys.executable, __file__, description.name, "--inside", "--engine", options.engine]
    command += ["--bin-dir", str(programs)] + ["--keep"] * options.keep
    for slot in reversed(description.slots(options.engine)):
        if slot not in held:
            command = [str(ROOT / "tools/slot.sh"), slot, *command]
    child = subprocess.Popen(command, start_new_session=True)
    try:
        return child.wait() == 0
    except KeyboardInterrupt:
        os.killpg(child.pid, signal.SIGINT)
        # The scenario cleans up after itself. What holds its slots may end earlier than it does.
        with contextlib.suppress(ProcessLookupError):
            for _ in range(600):
                child.poll()
                os.killpg(child.pid, 0)
                time.sleep(0.1)
        raise


def main():
    parser = argparse.ArgumentParser(prog="tools/e2e/run.sh")
    parser.add_argument("names", nargs="*", metavar="name")
    parser.add_argument("--all", action="store_true", help="every scenario this engine can run, except those that only run by name")
    parser.add_argument("--programs", action="store_true", help="every real program, on the real engine, with the same exception")
    parser.add_argument("--list", action="store_true", help="names, and the slots each needs")
    parser.add_argument("--engine", choices=engines.choices(), default="fake", help="real: the one that this Mac gets")
    parser.add_argument("--keep", action="store_true", help="keep the scenario's folder; tools/clean-run.sh deletes it")
    parser.add_argument("--bin-dir", type=pathlib.Path, help="take ocx and the others from here instead of building them")
    parser.add_argument("--in-front", action="store_true",
                        help="allow named scenarios whose windows come before what the user is doing; ask the user first")
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    options = parser.parse_args()
    options.engine = engines.choose(options.engine)
    known = {
        path.stem: description
        for folder in (SCENARIOS, REAL_PROGRAMS)
        for path in sorted(folder.glob("[!_]*.py"))
        if (description := Description(path)).is_scenario
    }

    if options.list:
        for description in known.values():
            slots = [f"{engine}: {'+'.join(description.slots(engine)) or 'none'}" for engine in description.engines]
            alone = description.only_by_name("real")
            print(f"{description.name:20} {', '.join(slots):36} {description.text}{f' [{alone}]' if alone else ''}")
        return 0
    if [bool(options.names), options.all, options.programs].count(True) != 1:
        parser.error("name scenarios, or use --all, --programs or --list")
    if options.programs:
        options.engine = "real"
    if unknown := [name for name in options.names if name not in known]:
        parser.error(f"no such scenario: {' '.join(unknown)}")
    chosen, left_out = [known[name] for name in options.names], []
    if not chosen:
        for d in known.values():
            if (d.path.parent == REAL_PROGRAMS) == options.programs and options.engine in d.engines:
                (left_out if d.only_by_name(options.engine) else chosen).append(d)
    if not chosen:
        parser.error("there is nothing to run")
    if unfit := [d.name for d in chosen if options.engine not in d.engines]:
        parser.error(f"not for the {options.engine} engine: {' '.join(unfit)}")
    if options.inside:
        return run_inside(chosen[0], options)
    if front := [d.name for d in chosen if d.takes_front and options.engine == "real" and not options.in_front]:
        parser.error(f"windows come before what the user is doing; only with --in-front: {' '.join(front)}")
    return run_all(chosen, left_out, options)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
