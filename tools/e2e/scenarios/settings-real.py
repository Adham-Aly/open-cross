"""The settings of a program do on the real engine what they say: language, arithmetic, graphics and the rest that needs no window."""
from _probes import Probes, change, run, without_windows

OPENS_WINDOWS = False
ENGINES = ("real",)

EXACT = "mantissa bits=64"
FAST = "mantissa bits=53"
MINGW = b"Mingw-w64 runtime failure"
NO_DEVICE = "D3D12CreateDevice failed 80004002"


def scenario(t):
    t.set_up()
    probes = Probes(t)
    language(t, probes)
    arithmetic(t, probes)
    arguments_and_environment(t, probes)
    old_program(t, probes)
    synchronisation(t, probes)
    graphics(t, probes)
    newest_graphics(t)


def language(t, probes):
    for arch in ("x86", "x64"):
        program = probes.install(f"lang-{arch}")
        for language, words in (
            ("ja_JP", ("ACP=932 ", "user=ja-JP", "U+65E5 U+672C", "short date: 2026/3/9")),
            ("de_DE", ("ACP=1252 ", "user=de-DE", "short date: 9.3.2026", "number: 1.234.567,89")),
        ):
            change(t, program, f"language={language}")
            log = run(t, program)
            for word in words:
                log.has(t, word)


def arithmetic(t, probes):
    """Nobody has to choose: the program's file tells whether its start code asks for all 64 bits."""
    probe = probes.file("x87-x86")
    data = probe.path.read_bytes()
    t.equal(data.count(MINGW), 1, "marks of the tools the probe is made with")
    program = without_windows(t, t.install(probe))
    run(t, program).has(t, EXACT)
    change(t, program, "maths=fast")
    run(t, program).has(t, FAST)
    change(t, program, "maths=exact")
    run(t, program).has(t, EXACT)
    # The same without the mark, like a program made with Microsoft's tools.
    probe = probes.file("x87-x86")
    probe.path.write_bytes(data.replace(MINGW, bytes(len(MINGW))))
    program = without_windows(t, t.install(probe))
    run(t, program).has(t, FAST)
    change(t, program, "maths=exact")
    run(t, program).has(t, EXACT)


def arguments_and_environment(t, probes):
    program = probes.install("loader-x64/load")
    change(t, program, 'arguments=kernel32.dll "two words.dll" "a \\"quote\\".dll"', "env=OC_TEST=one two", "env=OC_EMPTY=x=y")
    log = run(t, program)
    for words in ("LoadLibrary kernel32.dll -> ok", "LoadLibrary two words.dll -> failed", 'LoadLibrary a "quote".dll -> failed'):
        log.has(t, words)
    t.equal(log.choices("load.exe").get("env OC_TEST"), "one two", "the variable in the engine's log")
    said = t.ocx("run", program["id"], "--", "cmd", "/c", "set", "OC_")
    t.check("OC_EMPTY=x=y\r\nOC_TEST=one two\r\n" in said, f"variables a program sees: {said!r}")
    change(t, program, "env=OC_TEST=")
    said = t.ocx("run", program["id"], "--", "cmd", "/c", "set", "OC_")
    t.check("OC_TEST" not in said, f"the variable is still there: {said!r}")
    for name in ("WINEDEBUG", "PATH", "DYLD_X"):
        t.ocx_fails(None, "set", program["id"], f"env={name}=1")


def old_program(t, probes):
    program = probes.install("nx-x86")
    # After that crash it is started once more by itself, as an old program.
    again = run(t, program)
    t.check("page fault on execute access" in t.logs(program), "it did not crash the way old programs do")
    t.equal(t.sessions(program)[0]["outcome"], "crashed", "outcome")
    again.has(t, "returned 42")
    change(t, program, "old_program_mode=true")
    log = run(t, program)
    log.has(t, "returned 42")
    t.equal((log.outcome, log.choices("nx-x86.exe")["force_nx"]), ("no-window", "false"), "outcome and force_nx")


def synchronisation(t, probes):
    program = probes.install("sync-x64")
    run(t, program).has(t, "msync: up and running")
    change(t, program, "fast_sync=false")
    log = run(t, program)
    log.has(t, "20000 round trips")
    log.has_not(t, "msync:")


def graphics(t, probes):
    """Without a window: what draws, and that a pixel comes back right."""
    mullion = t.release["mullion"]
    program = probes.install("gfx-x64", windows=True)  # it opens none, but Vulkan needs the Mac's driver
    for changes, version, words, choice in (
        (["graphics=automatic"], 9, "'Apple", ("d3d9", "mtld3d")),
        ([], 11, "vendor 106b", ("dxgi", "dxmt")),
        ([], 12, "feature level c000", ("dxgi", "dxmt")),
        (["graphics=compatible"], 9, "NVIDIA", ("d3d9", "wined3d")),
        ([], 11, "vendor 10de", ("dxgi", "wined3d")),
        # Without this set the engine goes on as before.
        (["graphics=alternative"], 11, *(("vendor 1002", ("dxgi", "mullion")) if mullion else ("vendor 106b", ("dxgi", "dxmt")))),
        ([], 12, *(("feature level c200", ("dxgi", "mullion")) if mullion else ("feature level c000", ("dxgi", "dxmt")))),
        (["graphics=automatic", "hide_direct3d12=true"], 12, NO_DEVICE, ("dxgi", "dxmt")),
        ([], 11, "vendor 106b", ("dxgi", "dxmt")),
    ):
        change(t, program, *changes, f"arguments={version}")
        log = run(t, program)
        log.has(t, words)
        if version != 9 and "failed" not in words:
            log.has(t, " right")
        t.equal(log.choices("gfx-x64.exe")[choice[0]], choice[1], f"{choice[0]} for Direct3D {version}")


def newest_graphics(t):
    """Many games ask for Direct3D 12 without a look whether its DLL is there, and take 11 when it has no device for them."""
    program = t.install(t.fixtures.direct3d12())  # it opens no window, but Vulkan needs the Mac's driver
    for changes, version in (
        (["graphics=automatic"], 12),
        (["hide_direct3d12=true"], 11),
        (["graphics=compatible"], 11),
        (["hide_direct3d12=false"], 11),
        (["graphics=alternative"], 12),
    ):
        change(t, program, *changes)
        log = run(t, program)
        log.has(t, f"fx-d3d12: Direct3D {version} (0x00000000)")
        t.equal(log.outcome, "no-window", f"outcome with {changes}")
