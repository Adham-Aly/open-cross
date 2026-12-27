"""Programs made with .NET 6, 8 and 10 on the real engine: each gets the .NET it asks for, for its own architecture, and runs."""
import json
import os
import pathlib
import subprocess

from _probes import microsofts_files, run, without_windows
from fixtures import Fixture

OPENS_WINDOWS = False
ENGINES = ("real",)
LIMIT = 3600

HERE = pathlib.Path(__file__).parent
TARGETS = {"x86": "i686", "x64": "x86_64"}
# Exactly the versions of crates/oc-help/data/runtimes.toml.
VERSIONS = {6: "6.0.36", 8: "8.0.34", 10: "10.0.16"}


def scenario(t):
    t.set_up()
    with microsofts_files(t):
        build(t)
        for major in VERSIONS:
            for arch in TARGETS:
                by_itself(t, major, arch)
        on_request(t)


def build(t):
    """`<arch>.exe` and `app.dll` in the folder `dotnet`. The engine's Mono has a C# compiler."""
    out = t.home / "dotnet"
    out.mkdir()
    for arch, target in TARGETS.items():
        clang = pathlib.Path(os.environ["OC_LLVM_MINGW"]) / f"bin/{target}-w64-mingw32-clang"
        command = [clang, "-municode", "-mwindows", "-O1", "-Wall", "-o", out / f"{arch}.exe", HERE / "_dotnet-host.c", "-ladvapi32"]
        subprocess.run(command, check=True, timeout=120)
    helper = without_windows(t, t.install(t.fixtures.no_window()))
    source = t.mac_path(helper, r"C:\app.cs")
    source.write_bytes((HERE / "_dotnet-app.cs").read_bytes())
    mono = r"C:\windows\mono\mono-2.0\lib\mono"
    wpf = "4.0.0.0__31bf3856ad364e35"
    libraries = [rf"{mono}\4.5\{name}.dll" for name in
                 ("mscorlib", "System", "System.Drawing", "System.Windows.Forms", "System.Xaml", "WindowsBase")]
    libraries += [rf"{mono}\gac\{name}\{wpf}\{name}.dll" for name in ("PresentationCore", "PresentationFramework")]
    said = t.ocx("run", helper["id"], "--", rf"{mono}\4.5\csc.exe", "/nologo", "/noconfig", "/nostdlib", "/target:winexe",
                 r"/out:C:\app.dll", *(f"/r:{library}" for library in libraries), r"C:\app.cs", limit=t.patience)
    made = t.mac_path(helper, r"C:\app.dll")
    t.check(made.exists(), f"the C# compiler made nothing: {said[-2000:]}")
    made.rename(out / "app.dll")


def program_for(t, major, arch):
    """A program as Microsoft's tools make it: a small starter, the program itself, and what it needs."""
    name = f"Fx{major}{arch}"
    folder = t.home / "downloads" / f"{name}-{len(list((t.home / 'downloads').iterdir()))}"
    folder.mkdir(parents=True)
    (folder / f"{name}.exe").write_bytes((t.home / "dotnet" / f"{arch}.exe").read_bytes())
    (folder / f"{name}.dll").write_bytes((t.home / "dotnet/app.dll").read_bytes())
    names = ("Microsoft.NETCore.App", "Microsoft.WindowsDesktop.App")
    frameworks = [{"name": each, "version": f"{major}.0.0"} for each in names]
    config = {"runtimeOptions": {"tfm": f"net{major}.0", "frameworks": frameworks}}
    (folder / f"{name}.runtimeconfig.json").write_text(json.dumps(config, indent=2))
    return Fixture(folder / f"{name}.exe", '"two words"')


def by_itself(t, major, arch):
    program = without_windows(t, t.install(program_for(t, major, arch)))
    t.equal(t.bottle(program).get("runtimes"), {f"dotnet{major}-{arch}": 1}, "components")
    works(t, program, major, arch)
    offered_no_component(t, program)
    t.ocx("remove", program["id"])


def works(t, program, major, arch):
    log = run(t, program)
    log.has(t, f"dotnet: {VERSIONS[major]}, {32 if arch == 'x86' else 64}-bit, two words")
    log.has(t, "forms: ff00ff00")
    log.has(t, "wpf: measured")


def on_request(t):
    """The settings file changes after the program was added, as an update of the program does it."""
    program = without_windows(t, t.install(program_for(t, 8, "x64")))
    path = t.mac_path(program, t.entry(program)["target"]["path"])
    config = path.with_suffix(".runtimeconfig.json")
    config.write_text(config.read_text().replace('"8.0.0"', '"10.0.0"'))
    log = run(t, program)
    log.has_not(t, "forms:")
    offer = t.ocx("fix", program["id"])
    t.equal(offer and offer["id"], "add-runtime", "the first step")
    t.check(".NET 10" in offer["explanation"], offer["explanation"])
    t.ocx("fix", program["id"], "--apply", "add-runtime", limit=t.patience)
    t.equal(t.bottle(program)["runtimes"], {"dotnet8-x64": 1, "dotnet10-x64": 2}, "components")
    works(t, program, 10, "x64")
    offered_no_component(t, program)
    t.ocx("undo", program["id"], limit=t.patience)
    t.equal(t.bottle(program)["runtimes"], {"dotnet8-x64": 1}, "components after undoing the install")
    t.equal(t.ocx("fix", program["id"])["id"], "add-runtime", "the first step after undoing the install")


def offered_no_component(t, program):
    offer = t.ocx("fix", program["id"])
    t.check(not offer or offer["id"] != "add-runtime", f"a component is offered again: {offer}")
