"""Windows components on the real engine: found missing, installed from Microsoft's own files, not offered again, undone."""
import pathlib
import shutil

from _probes import Probes, microsofts_files, run, without_windows

OPENS_WINDOWS = False
ENGINES = ("real",)
LIMIT = 3600

IT_IS_THERE = "fx-missing-dll: the DLL is there"
# Component, one of its DLLs, the side-by-side assembly it is in, and the programs it is for.
COMPONENTS = (
    ("vc2022", "Visual C++ 2022", "mfc140u.dll", None, ("x64", "x86")),
    ("vc2013", "Visual C++ 2013", "mfc120u.dll", None, ("x86", "x64")),
    ("vc2012", "Visual C++ 2012", "mfc110u.dll", None, ("x64", "x86")),
    ("vc2010", "Visual C++ 2010", "mfc100u.dll", None, ("x86", "x64")),
    ("vc2008", "Visual C++ 2008", "mfc90u.dll", ("Microsoft.VC90.MFC", "9.0.21022.8"), ("x86", "x64")),
    ("vc2005", "Visual C++ 2005", "mfc80u.dll", ("Microsoft.VC80.MFC", "8.0.50727.762"), ("x86", "x64")),
    ("mfc42", "Visual C++ 6 (MFC)", "mfc42u.dll", None, ("x86",)),
    ("vb6", "Visual Basic 6", "msvbvm60.dll", None, ("x86",)),
)
# Its two packages, as they are in the archive.
VC2008 = (
    "8742bcbf24ef328a72d2a27b693cc7071e38d3bb4b9b44dec42aa3d2c8d61d92",
    "c5e273a4a16ab4d5471e91c7477719a2f45ddadb76c7f98a38fa5074a6838654",
)


def scenario(t):
    t.set_up()
    with microsofts_files(t):
        probes = Probes(t)
        by_itself(t, probes)
        for component in COMPONENTS:
            on_request(t, probes, *component)
        brought_by_an_installer(t, probes)  # with the packages that are in the archive by now
        instead_of_the_stand_in(t, probes)


def by_itself(t, probes):
    """A program that cannot start without a component gets it while it is added."""
    program = without_windows(t, t.install(probes.needing("x64", "mfc140u.dll")))
    t.equal(t.bottle(program)["runtimes"], {"vc2022": 1}, "components")
    run(t, program).has(t, IT_IS_THERE)
    offered_no_component(t, program)


def brought_by_an_installer(t, probes):
    """Many games install Microsoft's packages themselves. Visual C++ 2005 and 2008 put their files side by side in WinSxS."""
    program = without_windows(t, t.install(t.fixtures.no_window()))
    for package in t.support.glob("archive/*/vcredist_x??.exe"):
        if package.parent.name in VC2008:
            package = shutil.copy(package, t.mac_path(program, "C:\\"))
            t.ocx("run", program["id"], "--", f"C:\\{pathlib.Path(package).name}", "/q", limit=t.patience)
    for arch in ("x86", "x64"):
        other = t.install(probes.needing(arch, "mfc90u.dll", ("Microsoft.VC90.MFC", "9.0.21022.8")), "--bottle", program["bottle"])
        t.check("runtimes" not in t.bottle(other), "a component was added that is there already")
        run(t, other).has(t, IT_IS_THERE)
        offered_no_component(t, other)


def on_request(t, probes, component, name, dll, assembly, archs):
    """The DLL gets lost. The program is opened once and has the component; Undo takes it away, and Try a Fix brings it again."""
    fixture = probes.needing(archs[0], dll, assembly)
    beside = fixture.path.with_name(dll)
    beside.write_bytes(b"not a DLL")  # so it does not count as missing while the program is added
    program = without_windows(t, t.install(fixture))
    t.check("runtimes" not in t.bottle(program), "a component was added although nothing was missing")
    t.mac_path(program, t.entry(program)["target"]["path"]).with_name(dll).unlink()
    before = t.bottle(program)

    def has_it(when, tree):
        after = t.bottle(program)
        t.equal((after["runtimes"], after["live_tree"], after["previous_tree"]), ({component: tree}, tree, 1), when)
        t.nothing_left_of_jobs()

    run(t, program).has(t, IT_IS_THERE)
    has_it("after opening it once", 2)
    offered_no_component(t, program)

    t.ocx("undo", program["id"], limit=t.patience)
    undone = t.bottle(program)
    t.equal((undone.get("runtimes"), undone["live_tree"]), (None, before["live_tree"]), "after undoing the install")
    offer = t.ocx("fix", program["id"])
    t.equal(offer and offer["id"], "add-runtime", "the step for a missing component")
    t.check(name in offer["explanation"], f"{name} is not in {offer['explanation']!r}")
    t.ocx("fix", program["id"], "--apply", "add-runtime", limit=t.patience)
    has_it("after the step", 3)  # a number is never used twice
    run(t, program).has(t, IT_IS_THERE)
    t.ocx("undo", program["id"], limit=t.patience)
    t.equal(t.entry(program)["fixes"], [], "steps taken, after undoing the install")

    for arch in archs[1:]:  # a program of the other kind brings the component, which is for both
        other = t.install(probes.needing(arch, dll, assembly), "--bottle", program["bottle"])
        t.equal(t.bottle(other)["runtimes"], {component: t.bottle(other)["live_tree"]}, "components")
        for each in (other, program):
            run(t, each).has(t, IT_IS_THERE)
    t.ocx("remove", program["id"])


def instead_of_the_stand_in(t, probes):
    """The engine has a DirectX library of its own. The program runs with it, but Try a Fix offers Microsoft's."""
    program = without_windows(t, t.install(probes.needing("x86", "d3dx9_43.dll")))
    t.check("runtimes" not in t.bottle(program), "100 MB were installed without asking")
    run(t, program).has(t, IT_IS_THERE)
    dll = t.mac_path(program, r"C:\windows\syswow64\d3dx9_43.dll")
    t.check(b"Wine" in dll.read_bytes()[:0x60], "the engine has no stand-in")
    t.equal(t.ocx("fix", program["id"])["id"], "add-runtime", "the first step")
    t.ocx("fix", program["id"], "--apply", "add-runtime", limit=2 * t.patience)
    t.equal(t.bottle(program)["runtimes"], {"directx": 2}, "components")
    for folder in ("syswow64", "system32"):
        dll = t.mac_path(program, rf"C:\windows\{folder}\d3dx9_43.dll")
        t.check(b"Wine" not in dll.read_bytes()[:0x60], f"{dll} is still the stand-in")
    run(t, program).has(t, IT_IS_THERE)
    offered_no_component(t, program)


def offered_no_component(t, program):
    offer = t.ocx("fix", program["id"])
    t.check(not offer or offer["id"] != "add-runtime", f"a component is offered again: {offer}")
