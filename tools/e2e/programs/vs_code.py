"""VS Code: an installer that insists on x64 Windows, and an Electron program."""
import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 3600


def scenario(t):
    t.set_up()
    program = real.install(t, "VSCodeUserSetup-x64-1.151.1.exe", limit=1800)
    real.check_entry(t, program, "Visual Studio Code", "Code.exe", "inno", True)
    real.check_life(t, program, title="Visual Studio Code")
    path = real.documents(t, program) / "hello.py"
    path.write_text("print('hello')\n")
    real.open_it(t, program, "--file", path)
    real.wait_for_title(t, program, "hello.py")
    real.no_crash(t, program)
    real.stop(t, program)
