"""Try a Fix on the real engine: each step is offered in its turn, alone changes what the engine does, and the end leads back."""
from _probes import Probes, change, run

OPENS_WINDOWS = True
ENGINES = ("real",)

FAST_ARITHMETIC = "env FEX_X87REDUCEDPRECISION"


def scenario(t):
    t.set_up()
    probes = Probes(t)
    d3d8 = (lambda value: {"d3d8": value}) if t.release["d3d8"] else lambda _: {}
    # What the log and the engine's choices show after each step. None: the line must not be there.
    old_game = t.install(t.fixtures.direct3d9())
    steps(t, old_game, "fx-d3d9.exe", "fx-d3d9: presented 60/60", {
        "d3d9": "mtld3d", **d3d8("mtld3d"), "dxgi": "dxmt", "opengl": "egl", FAST_ARITHMETIC: "1",
    }, (
        ("compatible-graphics", {"d3d9": "wined3d", **d3d8("wined3d"), "dxgi": "wined3d", "opengl": "egl"}),
        ("exact-maths", {FAST_ARITHMETIC: ""}),
        ("old-program-mode", {"force_nx": "false"}),
        ("standard-sync", {}),
    ))
    # It loads Direct3D 12 while it runs, so only the log tells.
    new_game = probes.install("present-x64", "12", windows=True)
    first = "alternative-graphics" if t.release["mullion"] else "compatible-graphics"
    t.equal(t.ocx("fix", new_game["id"])["id"], first, "the first step before the program ever ran")
    change(t, new_game, "apple_opengl=true")  # the person's own choice, which the steps must not lose
    steps(t, new_game, "present-x64.exe", "presented 60/60", {"dxgi": "dxmt", "opengl": "cgl", FAST_ARITHMETIC: "1"}, (
        ("use-direct3d11", {"dxgi": "dxmt", "d3d12": None}),
        *[("alternative-graphics", {"dxgi": "mullion"})] * t.release["mullion"],
        ("compatible-graphics", {"dxgi": "wined3d", "d3d12": None}),
        ("standard-sync", {}),
    ))


def steps(t, program, exe, works, at_first, expected):
    before = t.bottle(program)

    def look(step, choices):
        log = run(t, program)
        # Without Direct3D 12 this program has nothing else to draw with; a real one falls back to Direct3D 11.
        log.has(t, "D3D12CreateDevice failed 80004002" if "d3d12" in choices else works)
        chosen = log.choices(exe)
        for name, value in choices.items():
            t.equal(chosen.get(name), value, f"{name} after {step}")
        if step == "standard-sync":
            log.has_not(t, "msync:")
        else:
            log.has(t, "msync: up and running")

    look("the first start", at_first)
    for step, choices in expected:
        offer = t.ocx("fix", program["id"])
        t.equal(offer and offer["id"], step, "next step")
        t.ocx("fix", program["id"], "--apply", step)
        look(step, {**at_first, **choices})  # what the steps before it changed is back
    t.equal(t.ocx("fix", program["id"]), None, "a step after the last one")
    t.equal(t.bottle(program), before, "bottle.toml when no step helped")
    look("the last step", at_first)
    t.equal(t.ocx("fix", program["id"])["id"], expected[0][0], "the first step, offered again")
    t.ocx("fix", program["id"], "--apply", expected[0][0])
    t.ocx("fix", program["id"], "--undo")
    t.equal(t.bottle(program), before, "bottle.toml after undoing a step")
