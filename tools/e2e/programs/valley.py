"""Unigine Valley's renderer, behind the user's own app. Says what graphics it gets and how many frames it draws.

    . tools/env.sh <id>
    tools/slot.sh engine tools/slot.sh screen /usr/bin/python3 tools/e2e/programs/valley.py <home> <run>...

<home> is a folder below .run/ in which `ocx install test-programs/Unigine_Valley-1.0.exe` has been done and whose bin/ holds
ocx and the others. A run is <interface>-<width>x<height>[,<setting>=<value>...], for example
direct3d11-1280x720,graphics=compatible; the settings are those of `ocx set`. Every run lasts about three minutes.
At the end Valley saves a picture of itself, and a run counts only if that has the size asked for.

What the user opens is Valley's launcher, whose button needs a click. This starts the renderer as that button would, behind
the user's own app. macOS slows a program down that stays there, unless the preference NSAppSleepDisabled of
app.mach9.loader is set when it starts. Without it the numbers say that it draws, not how fast it is in front.
"""
import json
import os
import pathlib
import re
import struct
import subprocess
import sys

FOLDER = r"C:\Program Files (x86)\Unigine\Valley Benchmark 1.0\bin"
LOADING = {"direct3d11": 30, "direct3d9": 30, "opengl": 120}  # seconds; for OpenGL all shaders are built first
DRAWING = 180  # one flight of the camera
# What its data/launcher/js/browser.js puts together for "Medium", without anti-aliasing and sound, and a window that
# draws in its new size when valley-frames.c changes it.
ARGUMENTS = (
    "-project_name Valley -data_path ../ -engine_config ../data/valley_1.0.cfg -system_script valley/unigine.cpp"
    " -sound_app null -video_app {app} -video_multisample 0 -video_resizable 1 -video_fullscreen 0 -video_mode -1"
    " -video_width {width} -video_height {height} -extern_define ,RELEASE,LANGUAGE_EN,QUALITY_MEDIUM -extern_plugin ,GPUMonitor"
)
# Without high resolution, so that what is measured can be compared with earlier numbers.
USUAL = {
    "graphics": "automatic", "maths": "automatic", "hide_direct3d12": "false", "apple_opengl": "false",
    "old_program_mode": "false", "performance_overlay": "false", "fast_sync": "true", "high_resolution": "false",
}
TROUBLE = re.compile(r"warn:|err:(?!ntoskrnl)|fatal|Unhandled", re.IGNORECASE)
OWN_WORDS = re.compile(r"OpenGL (vendor|renderer|version)|Direct3D\w+ (desc|driver)|can't|fatal", re.IGNORECASE)


class Trouble(Exception):
    """Valley did not do what a measurement needs."""


class Valley:
    def __init__(self, home):
        self.home = pathlib.Path(home).resolve()
        self.environment = {**os.environ, "OPENCROSS_HOME": str(self.home)}
        self.id = next(p["id"] for p in self.ocx("list")["programs"] if "Valley" in p["name"])
        self.drive_c = pathlib.Path(self.ocx("c-drive", self.id))

    def ocx(self, *words):
        done = subprocess.run([self.home / "bin/ocx", "--background", *words], env=self.environment, capture_output=True,
                              text=True)
        answer = json.loads(done.stdout)
        if done.returncode:
            sys.exit(f"ocx {' '.join(words)}: {answer}")
        return answer

    def prepare(self):
        """The counter has to be a 32-bit program inside the bottle. No link may ask the user anything."""
        bottle = next(p["bottle"] for p in self.ocx("list")["programs"] if p["id"] == self.id)
        (self.home / "support/bottles" / bottle / "links").write_text("never")
        source = pathlib.Path(__file__).with_name("valley-frames.c")
        clang = pathlib.Path(os.environ["OC_LLVM_MINGW"]) / "bin/i686-w64-mingw32-clang"
        subprocess.run([clang, "-municode", "-O2", "-Wall", "-Wextra", "-Werror", "-o", self.drive_c / "valley-frames.exe",
                        source, "-luser32"], check=True)

    def run(self, text, drawing=DRAWING):
        """Returns, for each second after loading, the frames drawn and the longest wait for one in milliseconds."""
        first, *settings = text.split(",")
        app, size = first.split("-")
        width, height = size.split("x")
        wanted = {**USUAL, **dict(setting.split("=", 1) for setting in settings)}
        # A variable stays until it is set to nothing, and must not reach the next run.
        old = next(p["settings"]["environment"] for p in self.ocx("list")["programs"] if p["id"] == self.id)
        cleared = [f"env={variable.split('=')[0]}=" for variable in old]
        self.ocx("set", self.id, *cleared, *(f"{key}={value}" for key, value in wanted.items()))
        arguments = ARGUMENTS.format(app=app, width=width, height=height).split()
        before = self.pictures()
        try:
            said = self.ocx("run", self.id, "--", r"C:\valley-frames.exe", str(LOADING[app] + drawing), width,
                            height, FOLDER + r"\Valley.exe", *arguments)
        finally:
            self.ocx("stop", self.id)
        seconds = [tuple(map(int, pair)) for pair in re.findall(r"(\d+):(\d+) ", said)]
        if len(seconds) != LOADING[app] + drawing:
            print(said)
            raise Trouble(f"{text}: Valley did not draw to the end")
        measured = seconds[LOADING[app]:]
        rates = [frames for frames, _ in measured]
        print(f"{text}: {sum(rates) / len(rates):.0f} frames a second on average, {min(rates)} in the slowest of "
              f"{len(rates)}, longest wait for a frame {max(wait for _, wait in measured)} ms")
        print(f"    while loading: {[frames for frames, _ in seconds[:LOADING[app]]]}")
        print(f"    after it: {rates}")
        self.explain(said)
        drawn = [self.drawn_size(picture) for picture in self.pictures() if picture not in before]
        if drawn != [size]:
            raise Trouble(f"{text}: Valley should have saved one picture of {size}, and saved {drawn or 'none'}")
        return measured

    def explain(self, said):
        """What the engine and Valley say about the graphics it got."""
        told = [line for line in said.splitlines() if TROUBLE.search(line)]
        words = re.sub(r"<[^>]*>", "\n", (self.drive_c / "users/user/Valley/log.html").read_text(errors="replace"))
        told += [line for line in words.splitlines() if OWN_WORDS.search(line)]
        for line in dict.fromkeys(told):
            print(f"    {line[:220]}")
        if shaders := words.count('error in "core/shaders'):
            print(f"    {shaders} shaders failed")
        sys.stdout.flush()

    def pictures(self):
        """What Valley saved of itself, one for each run."""
        return sorted((self.drive_c / "users/user/Valley/screenshots").glob("*.png"))

    @staticmethod
    def drawn_size(picture):
        width, height = struct.unpack(">II", picture.read_bytes()[16:24])  # where every PNG has them
        return f"{width}x{height}"


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    valley = Valley(sys.argv[1])
    valley.prepare()
    for run in sys.argv[2:]:
        valley.run(run)


if __name__ == "__main__":
    main()
