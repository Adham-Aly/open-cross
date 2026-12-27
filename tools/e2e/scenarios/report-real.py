"""Copy Report on the real engine: it holds what somebody who helps needs, and nothing private."""
import getpass
import platform

from _probes import Probes, change, run, without_windows
from harness import engines

OPENS_WINDOWS = False
ENGINES = ("real",)

SECRET = "hunter2"


def scenario(t):
    t.set_up()
    probes = Probes(t)
    missing = without_windows(t, t.install(probes.needing("x86", "fxabsent.dll")))
    crashing = without_windows(t, t.install(t.fixtures.crash()))
    folder = t.mac / "Secret plans"
    folder.mkdir()
    for program in (missing, crashing):
        report = t.ocx("report", program["id"])
        t.check("Outcome: not started yet" in report and "There is no log." in report, f"before the first start:\n{report}")
        change(t, program, "graphics=compatible", "language=de_DE", "fast_sync=false", f"env=API_KEY={SECRET}")
        t.ocx("folder", program["id"], "add", folder)
    change(t, missing, f"arguments=--password {SECRET}")
    t.ocx("fix", missing["id"], "--apply", "old-program-mode")

    run(t, missing)
    report = t.ocx("report", missing["id"])
    for part in (
        "Starts: C:\\Programs\\needs-fxabsent\\needs-fxabsent-x86.exe\n", "Kind: app, x86\n", "Engine: mach9-", "Fixes tried: 1\n  old-program-mode, by the user: crashed after ",
        "Graphics: compatible, chosen by the user\n", "Settings: safer timing, language de_DE, "
        "environment variables: 1, arguments: 2, shared folders: 1\n",
        "Outcome: crashed after ", "Failure: fxabsent.dll is missing, which needs-fxabsent-x86.exe asks for\n",
        f"macOS: {engines.macos()} (", "dxgi = wined3d", "force_nx = false",
        'Library fxabsent.dll (which is needed by L"C:\\\\Programs\\\\needs-fxabsent\\\\needs-fxabsent-x86.exe") not found',
    ):
        t.check(part in report, f"{part!r} is not in the report:\n{report}")
    nothing_private(t, report)

    run(t, crashing)
    report = t.ocx("report", crashing["id"])
    for part in ("Outcome: crashed after ", "Kind: app, x64\n", "wine: Unhandled page fault on ", "Unhandled exception: "):
        t.check(part in report, f"{part!r} is not in the report:\n{report}")
    nothing_private(t, report)


def nothing_private(t, report):
    names = (SECRET, "API_KEY", "password", "Secret plans", "/Users/", getpass.getuser(), platform.node().partition(".")[0])
    for name in names:
        if name.lower() in ("mac", "localhost"):  # what a Mac without a network calls itself tells nobody anything
            continue
        t.check(name.lower() not in report.lower(), f"{name!r} is in the report:\n{report}")
