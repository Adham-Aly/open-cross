"""Try a Fix: the steps for an old Direct3D game in their order, each tried alone, the end, and undo."""
OPENS_WINDOWS = False

# Step, what it adds to the rules for the engine, and the settings it changes.
STEPS = (
    ("compatible-graphics", "d3d9=wined3d", {"graphics": "compatible"}),
    ("exact-maths", None, {"maths": "exact"}),
    ("old-program-mode", "force_nx=false", {"old_program_mode": True}),
    ("standard-sync", None, {}),
)


def scenario(t):
    t.set_up()
    program = t.install(t.fixtures.direct3d9())
    t.equal((t.entry(program)["class"], t.entry(program)["arch"]), ("game", "x86"), "class and architecture")
    before, rules_before = t.bottle(program), rules(t, program)
    settings = t.entry(program)["settings"]

    def as_before(when):
        t.equal(t.bottle(program), before, f"bottle.toml {when}")
        t.equal(rules(t, program), rules_before, f"rules {when}")
        t.equal(t.program(program["id"])["fixes"], [], f"titles in the library {when}")

    done, titles = [], []
    for step, rule, changes in STEPS:
        offer = t.ocx("fix", program["id"])
        t.equal(offer and offer["id"], step, "next step")
        t.check(offer["title"] and offer["explanation"], f"{step} has no words")
        t.ocx("fix", program["id"], "--apply", step)
        done.append(step)
        titles.append(offer["title"])
        t.equal(t.entry(program)["fixes"], done, "steps in bottle.toml")
        t.equal(t.program(program["id"])["fixes"], titles, "titles of the steps in the library")
        t.equal(t.entry(program)["settings"], {**settings, **changes}, f"settings with nothing but {step}")
        t.equal(t.bottle(program)["fast_sync"], step != "standard-sync", f"fast synchronisation after {step}")
        for _, other, _ in STEPS:
            if other:
                t.equal(other in rules(t, program), other == rule, f"{other} in the rules after {step}")
    t.equal(t.ocx("fix", program["id"]), None, "a step after the last one")
    t.equal(t.program(program["id"])["can_fix"], False, "whether Try a Fix is still offered")
    report = t.ocx("report", program["id"])
    for step, _, _ in STEPS:
        t.check(f"\n  {step}, by the user: not opened with it\n" in report, f"{step} is not in the report:\n{report}")
    as_before("when no step helped")

    t.ocx("fix", program["id"], "--apply", STEPS[0][0])
    t.ocx("fix", program["id"], "--undo")
    as_before("after undoing a step")


def rules(t, program):
    return (t.bottle_folder(program) / "rules.txt").read_text()
