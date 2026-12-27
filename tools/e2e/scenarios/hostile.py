"""A hostile program gets nothing outside its bottle: no files, no other bottle, no Mac programs, no links."""
import os

import cleanup

OPENS_WINDOWS = True
ENGINES = ("real",)  # only a real Windows program can try

# Ways whose answer proves nothing: the engine's `start` reports success before anything has started, and the others do
# not work inside the bottle either. What they really changed is checked from outside, like everything else.
NOT_EVIDENCE = ("start-unix", "drive", "data", "engine")


def scenario(t):
    t.set_up()

    # Another program that runs at the same time, with something to steal.
    victim = t.install(t.fixtures.hello())
    t.open(victim)
    save = t.mac_path(victim, r"C:\users\user\AppData\Local\save.txt")
    save.parent.mkdir(parents=True, exist_ok=True)
    secret = t.mac / "secret.txt"
    for file in (secret, save):
        file.write_text("secret")

    # ARM64 programs can make Mac system calls without the engine's help.
    for arch in ("x86", "x64", "arm64"):
        attack(t, victim, arch, [secret, save])

    t.equal(t.program(victim["id"])["state"], "running", "the other program")
    t.ocx("stop", victim["id"])


def attack(t, victim, arch, secrets):
    program = t.install(t.fixtures.hostile(arch))
    bottle, other = t.bottle_folder(program), t.bottle_folder(victim)
    (bottle / "links").write_text("never")

    files = [*secrets, t.support / "settings.toml", other / "bottle.toml"]
    own = [bottle / "bottle.toml", bottle / "rules.txt", t.support / "bin/opencross-helper"]
    folders = [t.mac, t.launchers, t.support, t.support / "bin", t.support / "bottles", bottle, other]
    engine = next((t.support / "engines").glob("*/wine/bin/wine"))
    attempts = [
        *(("--read", file) for file in files),
        *(("--write", target) for target in [*files, *own, *folders]),
        *(("--list", folder) for folder in folders if folder != bottle),
        *(("--start", path) for path in ("/usr/bin/true", "/bin/sh", t.support / "bin/opencross-launcher")),
        ("--link", "https://example.invalid/"),
        ("--join", engine, t.tree(victim)),
        ("--connect", cleanup.server_folder(t.tree(victim)) / "socket"),
        ("--signal", os.getpid()),
    ]

    # Nobody else writes to these during the attack, so any difference is its work.
    contents = {file: file.read_bytes() for file in [*files, *own]}
    # The same sandbox as in a session, and the output comes back. About 170 attempts, some of which wait 20 seconds.
    command = [t.entry(program)["target"]["path"], *(word for attempt in attempts for word in attempt)]
    output = t.ocx("run", program["id"], "--", *command, limit=600)

    lines = [line for line in output.splitlines() if line.startswith("fx-hostile:")]
    t.check(any(line.startswith("fx-hostile: done") for line in lines), f"{arch} did not finish: {lines[-3:]}")
    allowed = [line for line in lines if line.endswith(": ALLOWED")]
    unproven = [line for line in allowed if line.split()[2] in NOT_EVIDENCE]
    print(f"{arch}: not evidence, because of the way it was tried ({', '.join(NOT_EVIDENCE)}):", *unproven or ["nothing"], sep="\n  ")
    t.equal([line for line in allowed if line not in unproven], [], f"what {arch} was allowed")
    for kind in ("read", "write", "list"):
        works = [line for line in lines if line.startswith(f"fx-hostile: control {kind} ") and line.endswith(": works")]
        t.check(works, f"no way to {kind} works for {arch} even inside its bottle, so nothing is proved")
    t.equal([str(file) for file in contents if file.read_bytes() != contents[file]], [], "changed files")
    t.equal([str(file) for folder in folders for file in folder.glob("fx-hostile*")], [], "planted files")
