"""What only a person in front of the screen can see: full screen, the Dock, the real mouse, coming to the front, Force Quit."""
import re
import sys

import _real as real
import daggerfall

OPENS_WINDOWS = True
TAKES_FRONT = True
NEEDS_PERSON = "who watches the screen and answers questions for about ten minutes"
ENGINES = ("real",)
LIMIT = 5400

TITLE = daggerfall.TITLE
FIRST_START = {"ResolutionWidth": 1920, "ResolutionHeight": 1080, "Fullscreen": True}  # what the game chooses by itself
START = f"""
The game now opens in front and fills the screen. If you want to get out: Command-Tab, or Force Quit (Option-Command-Esc).
In the game: "Play", press Esc in the film, "Load Saved Game", "Load". Then look around with the mouse, walk with W, and
come back to this window with Command-Tab. Leave the game open."""
FULL_SCREEN = (
    "Did it come to the front by itself?",
    "Did it fill the whole screen, without a menu bar, a Dock or a border?",
    "Was the picture sharp and in the right proportions?",
    "Did every click hit what was under the pointer?",
    "Did the view follow the mouse evenly, without jumps, as far around as you like?",
    "Did you hear its sound, without crackling?",
    "Did Command-Tab bring you back here at once, with the Mac's own resolution and pointer?",
)
DOCK = (
    f'Is there exactly one icon of the game in the Dock, with its own picture and the name "{TITLE}"?',
    "Click that icon: does the game come back, full screen, and does the mouse still work in it?",
)


def scenario(t):
    say("Everything is prepared in the background first. That takes some minutes and needs nothing from you.")
    t.set_up()
    program, own = daggerfall.with_character(t)
    settings = own / "settings.ini"
    text = settings.read_text()
    for key, value in FIRST_START.items():
        text, count = re.subn(rf"^{key} = .*$", f"{key} = {value}", text, flags=re.MULTILINE)
        t.equal(count, 1, f"lines with {key} in {settings.name}")
    settings.write_text(text)

    t.check(ask(t, "Ready? It opens the game in front of everything else."), "not wanted now; nothing was opened")
    say(START)
    double_click(t, program)
    t.ocx("wait", program["id"], "--until", "window", "--limit", str(real.WINDOW_WITHIN), limit=real.WINDOW_WITHIN + 30)
    noted = [question for question in (*FULL_SCREEN, *DOCK) if not ask(t, question)]

    say("Now hold Option, press the icon of the game in the Dock for a moment, and choose Force Quit.")
    if not ask(t, "Did the game vanish at once, with its icon?"):
        noted.append("Force Quit from the Dock")
    t.wait_for("every process of the game to end", lambda: not t.engine_processes(), 30)
    say(f"noted as: {t.wait_ended(program)['outcome']}")

    double_click(t, program)
    if not ask(t, "It opens once more. Does it start as before, in front? Then leave it with Exit."):
        noted.append("opening after Force Quit")
    real.quits(t, program)
    t.equal(noted, [], "what was not right")


def double_click(t, program):
    """As in the Finder: in front, unlike everything else in these tests."""
    t.equal(t.show("/usr/bin/open", program["launcher_path"]).wait(30), 0, "exit code of `open`")


def ask(t, question):
    """Waits for the answer of the person. Everything but a clear yes or no is asked again."""
    while True:
        print(f"\n{question} [y/n] ", end="", flush=True)
        answer = sys.stdin.readline()
        t.check(answer, "nobody answers: run it in a Terminal window")
        if answer.strip().lower() in ("y", "yes", "n", "no"):
            return answer.strip().lower().startswith("y")


def say(text):
    print(text, flush=True)
