"""Takes the measurements for run.sh, which explains them, and prints the tables."""
import argparse
import os
import pathlib
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

TOOLS = pathlib.Path(__file__).resolve().parents[1]
sys.path[:0] = [str(TOOLS / "lib"), str(TOOLS / "programs")]

import _real as real  # noqa: E402
import cleanup  # noqa: E402
import valley  # noqa: E402
import watch  # noqa: E402
from harness import Scenario  # noqa: E402

PARTS = ("processor", "small", "opening", "graphics")
MAC, ARM64, X64, X86 = "Mac", "ARM64", "Intel 64-bit", "Intel 32-bit"
KINDS = (MAC, ARM64, X64, X86)
SEVEN_ZIP = {ARM64: "7z2606-arm64.exe", X64: "7z2606-x64.exe", X86: "7z2606.exe"}
WORK = {MAC: "work", ARM64: "work-arm64.exe", X64: "work-x64.exe", X86: "work-x86.exe"}
STEPS, ROUNDS, STARTS = 20_000_000, 500_000, 100
EXACT_IS_SLOWER = 100  # so many times fewer steps are taken with exact x87 arithmetic, or it would run for minutes
FILES = {
    "write-big": "Write 512 MB", "read-big": "Read 512 MB again", "read-pieces": "Read 100,000 pieces of 4 KB",
    "create-small": "Create 2,000 files of 4 KB", "open-small": "Open and read them", "delete-small": "Delete them",
}


class Table:
    """Rows of what was measured, columns for the kinds of program. Every value is the median of its runs."""

    def __init__(self, title, unit, more_is_better, kinds=KINDS):
        self.title, self.unit, self.more_is_better, self.kinds = title, unit, more_is_better, kinds
        self.rows = {}
        self.others = []
        self.repeated = 0

    def add(self, row, kind, value):
        self.rows.setdefault(row, {}).setdefault(kind, []).append(value)

    def show(self):
        print(f"\n{self.title} ({self.unit}; median, lowest to highest run, share of the Mac's own speed)")
        lines = [["", *self.kinds]]
        for name, row in self.rows.items():
            lines.append([name, *(self._cell(row, kind) for kind in self.kinds)])
        widths = [max(map(len, column)) for column in zip(*lines)]
        for line in lines:
            print("  " + "  ".join(text.ljust(width) for text, width in zip(line, widths)).rstrip())
        print(f"  Other work during the runs: {min(self.others):.1f} to {max(self.others):.1f} of {watch.CORES} cores, "
              f"median {statistics.median(self.others):.1f}; {self.repeated} disturbed runs were repeated.")

    def _cell(self, row, kind):
        if kind not in row:
            return "-"
        values, middle = row[kind], statistics.median(row[kind])
        text = f"{_short(middle)} ({_short(min(values))}-{_short(max(values))})"
        if kind == MAC or MAC not in row:
            return text
        mac = statistics.median(row[MAC])
        share = 100 * (middle / mac if self.more_is_better else mac / middle)
        return f"{text} {share:.{0 if share >= 10 else 1}f} %"


def _short(value):
    return f"{value:,.0f}" if value >= 100 else f"{value:.1f}"  # three figures are more than the runs agree on


class Bench:
    def __init__(self, home, programs, options):
        self.work, self.quick = options.work, options.quick
        self.t = Scenario(home, "real", programs, True)
        self.t.set_up()
        self.watch = watch.Watch(home, options.others)
        self.native = home / "native"  # beside the engine, so that Watch knows them as ours
        self.native.mkdir()
        for name in ("7zz", WORK[MAC]):
            shutil.copy(self.work / name, self.native)

    def quietly(self, table, action):
        """Does it while the Mac has little else to do, and again when it was disturbed. Returns what the action does.
        The fifth time counts in any case; the table then shows how much other work there was."""
        for left in reversed(range(5)):
            self.watch.wait_until_quiet()
            with self.watch.watching() as others:
                done = action()
            used = statistics.median(others)
            if used <= self.watch.allowed or not left:
                table.others.append(used)
                return done
            table.repeated += 1

    def rounds(self, count):
        return range(1 if self.quick else count)

    def bottle(self):
        """A bottle with our own small programs and all three 7-Zips."""
        done = self.t.ocx("install", self.work / WORK[X64], "--wait", limit=300)
        self.program = done["added"][0]
        self.folder = pathlib.Path(self.t.ocx("c-drive", self.program)) / "perf"
        self.folder.mkdir()
        for file in self.work.glob("work-*.exe"):
            shutil.copy(file, self.folder)
        for kind, name in SEVEN_ZIP.items():  # the installers are archives that 7-Zip can open
            self.mac(self.native / "7zz", "x", "-y", f"-o{self.folder / pathlib.Path(name).stem}", real.file(name))

    def windows(self, *command):
        return self.t.ocx("run", self.program, "--", *map(str, command), limit=1800)

    def mac(self, *command):
        return subprocess.run([str(word) for word in command], check=True, capture_output=True, text=True).stdout

    # ---- processor ----

    def seven_zip(self, kind, *options):
        if kind == MAC:
            return self.mac(self.native / "7zz", *options)
        return self.windows(rf"C:\perf\{pathlib.Path(SEVEN_ZIP[kind]).stem}\7z.exe", *options)

    def processor(self):
        """The same three sizes for every kind: a 32-bit program has no room for a larger one on all threads."""
        table = Table("7-Zip 26.06, its own benchmark", "million instructions a second", True)
        for _ in self.rounds(3):
            for threads in (1, os.cpu_count()):
                for kind in KINDS:
                    words = ("b", "1" if self.quick else "2", f"-mmt{threads}", "-md24")
                    said = self.quietly(table, lambda: self.seven_zip(kind, *words))
                    lines = {line[:3]: line.replace("|", " ").split() for line in said.splitlines()}
                    name = "1 thread" if threads == 1 else f"{threads} threads"
                    table.add(f"{name}, all", kind, float(lines["Tot"][-1]))
                    table.add(f"{name}, packing", kind, float(lines["Avr"][4]))
                    table.add(f"{name}, unpacking", kind, float(lines["Avr"][8]))
        table.show()

    # ---- small things ----

    def do(self, kind, *words):
        """Runs our own program and returns {name: milliseconds}."""
        program = self.native / WORK[MAC] if kind == MAC else rf"C:\perf\{WORK[kind]}"
        said = (self.mac if kind == MAC else self.windows)(program, *words)
        return {name: float(time) for name, time, _ in (line.split() for line in said.splitlines() if line.strip())}

    def work_with_files(self, kind):
        with tempfile.TemporaryDirectory(dir=self.folder) as place:
            return self.do(kind, "files", place if kind == MAC else rf"C:\perf\{pathlib.Path(place).name}")

    def small(self):
        sums = Table("Arithmetic", "milliseconds", False)
        old = Table("32-bit arithmetic in the old x87 unit, against SSE on the Mac", "milliseconds", False, (MAC, X86))
        starts = Table("A small program started and ended", "milliseconds each", False)
        files = Table("Files on C:, from macOS's memory where it has them", "milliseconds", False)
        for _ in self.rounds(5):
            for kind in KINDS:
                planets = self.quietly(sums, lambda: self.do(kind, "nbody", STEPS))["nbody"]
                sums.add("Double precision, one by one", kind, planets)
                turned = self.quietly(sums, lambda: self.do(kind, "vectors", ROUNDS))["vectors"]
                sums.add("Single precision, by fours", kind, turned)
                if kind == MAC:
                    old.add("Fast", MAC, planets)
                    old.add("Exact", MAC, planets)
                started = self.quietly(starts, lambda: self.do(kind, "starts", STARTS))["starts"]
                starts.add("In a running session", kind, started / STARTS)
                for name, taken in self.quietly(files, lambda: self.work_with_files(kind)).items():
                    files.add(FILES[name], kind, taken)
            for maths, fewer in (("fast", 1), ("exact", EXACT_IS_SLOWER)):
                self.t.ocx("set", self.program, f"maths={maths}")
                said = self.quietly(old, lambda: self.windows(r"C:\perf\work-x87.exe", "nbody", STEPS // fewer))
                old.add(maths.capitalize(), X86, float(said.split()[1]) * fewer)
            self.t.ocx("set", self.program, "maths=automatic")
        for table in (sums, old, starts, files):
            table.show()

    # ---- opening ----

    def opening(self):
        table = Table("Opening PuTTY, 64-bit", "seconds", False, ("with OpenCross",))
        for _ in self.rounds(5):
            for name, taken in self.quietly(table, self.open_putty).items():
                table.add(name, "with OpenCross", taken)
        table.show()

    def open_putty(self):
        began = time.monotonic()
        program = self.t.program(self.t.ocx("install", real.file("putty.exe"), "--wait", limit=300)["added"][0])
        taken = {"From the file to the tile, with a new bottle": time.monotonic() - began}
        (self.t.bottle_folder(program) / "links").write_text("never")
        for name in ("First time, until its window is there", "Second time, until its window is there"):
            began = time.monotonic()
            real.open_it(self.t, program)
            taken[name] = time.monotonic() - began
            real.stop(self.t, program)
        self.t.ocx("remove", program["id"])
        return taken

    # ---- graphics ----

    def graphics(self):
        print("\nUnigine Valley 1.0, medium, without anti-aliasing, in a window behind the others")
        self.t.ocx("install", real.file("Unigine_Valley-1.0.exe"), "--wait", limit=900)
        benchmark = valley.Valley(self.t.home)
        benchmark.prepare()
        table = Table("Valley", "frames a second, average of each run", True, ("with OpenCross",))
        for app, maths in (("direct3d11", "exact"), ("direct3d11", "fast"), ("direct3d9", "fast"), ("opengl", "fast")):
            run = f"{app}-1920x1080,maths={maths}"
            for _ in self.rounds(2 if (app, maths) in (("direct3d11", "fast"), ("direct3d9", "fast")) else 1):
                try:
                    seconds = self.quietly(table, lambda: benchmark.run(run, 10 if self.quick else valley.DRAWING))
                except valley.Trouble as problem:  # the other runs still count
                    print(f"  NOT MEASURED: {problem}")
                    break
                rates = [frames for frames, _ in seconds]
                table.add(f"{app}, {maths} arithmetic", "with OpenCross", statistics.mean(rates))
        table.show()
        pictures = self.work / "pictures"
        shutil.rmtree(pictures, ignore_errors=True)
        pictures.mkdir()
        for picture in benchmark.pictures():
            shutil.copy(picture, pictures)
        print(f"  Look at Valley's pictures of itself, one for each run, before you believe a number: {pictures}\n"
              "  A picture that stands still or is half black also has a frame rate.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("work", type=pathlib.Path)
    parser.add_argument("bin_dir", type=pathlib.Path)
    parser.add_argument("parts", nargs="*", metavar="part")
    parser.add_argument("--others", type=float, default=1.5)
    parser.add_argument("--quick", action="store_true")
    parser.add_argument("--keep", action="store_true")
    options = parser.parse_intermixed_args()
    parts = options.parts or PARTS

    home = cleanup.checked(cleanup.RUN / os.environ["OC_WP"] / "perf")
    cleanup.clean(home)
    programs = home / "programs"
    (programs / "windows").mkdir(parents=True)
    for file in options.bin_dir.iterdir():
        shutil.copy(file, programs / ("windows" if file.suffix == ".exe" else "."))
    try:
        bench = Bench(home, programs, options)
        if {"processor", "small"} & set(parts):
            bench.bottle()
        for part in PARTS:
            if part in parts:
                getattr(bench, part)()
        bench.t.nothing_runs()
    finally:
        cleanup.stop(home)
        if not options.keep:
            cleanup.clean(home)


if __name__ == "__main__":
    main()
