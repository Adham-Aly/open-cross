"""The things a person does while something goes wrong, and what the library may look like afterwards.

Each either happened or did not: `outcome` says which, and fails when it is neither.
"""
import copy

import checks
from harness import engines
from world import COMPONENT, KEEP, contents, differences, registry_value

INSTALLING = ("planned", "copying", "installing", "installed", "committed", "finished")
DONE, UNDONE = "done", "undone"


class Operation:
    roles = ("ocx",)
    """Processes it has, any of which may be killed."""
    states = ()
    """States of its job."""
    reach = 1.0
    """The latest moment to kill at, as a share of its duration. More than 1 when its processes outlive the command."""
    engines = ("fake", "real")
    may_run = False
    """Can the program be open at that moment?"""
    bystander = True
    """Can another program be open meanwhile?"""
    only_by_name = False
    """Is it something that `--only` has to ask for?"""
    weight = 1
    """How often it is drawn, compared with the others."""

    def __init__(self, t, world, random):
        self.t, self.world, self.random = t, world, random
        self.bottle, self.program = world.keep["bottle"], world.keep["id"]
        self.running = self.may_run and random.random() < 0.5

    def prepare(self):
        """Before the library is looked at for the first time."""
        if self.running:
            self.world.open(self.world.keep)

    def has_processes(self):
        """Is there anything but `ocx` that could be killed?"""
        return self.running or not self.may_run

    def start(self):
        raise NotImplementedError

    def outcome(self, before, after):
        raise NotImplementedError

    def after(self, answer):
        """What may have happened when the command itself has said this."""
        return (DONE,) if answer[0] == 0 else (UNDONE,)

    def kept_files(self, outcome):
        """Names of files folders that belong to no bottle any more."""
        return []

    def look(self, outcome, before):
        """What else has to be true. `before`: every bottle.toml from before."""

    def check(self, condition, message):
        self.t.check(condition, message)

    def others_unchanged(self, before, after, *mine):
        for bottle, was in before.items():
            if bottle not in mine:
                self.t.equal(after.get(bottle), was, f"bottle.toml of {was['name']}")

    def one_new_or_none(self, before, after, name):
        """For what makes a new bottle. Returns that, or None."""
        self.others_unchanged(before, after)
        new = [bottle for bottle in after if bottle not in before]
        self.check(len(new) <= 1, f"{len(new)} new bottles")
        if not new:
            return None
        found = after[new[0]]
        self.check(found["live_tree"] >= 1 and "previous_tree" not in found, f"a strange new bottle: {found}")
        self.t.equal([p["name"] for p in found["program"] if p["shown"]], [name], "programs of the new bottle")
        return found

    def again(self):
        """After it did not happen: starts it once more, which has to work. None when that has no sense."""
        return self.start()


class Install(Operation):
    """A new program from an installer."""

    weight = 2
    roles = ("ocx", "helper", "runner", "server", "program", "service")
    states = INSTALLING
    name = "Fx New"

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.slow = self.random.uniform(0.2, 1.2)

    def prepare(self):
        self.file = self.t.fixtures.installer(self.name, "1.0", self.slow).path

    def start(self):
        return self.t.start("install", self.file, "--wait")

    def outcome(self, before, after):
        return DONE if self.one_new_or_none(before, after, self.name) else UNDONE


class Portable(Install):
    """A folder with a program, copied into a new bottle."""

    weight = 1
    engines = ("fake",)
    roles = ("ocx", "helper", "server", "service")
    name = "Fx Hello"  # what the program says about itself

    def prepare(self):
        self.file = self.t.fixtures.portable(self.t.mac, "Fx Folder").path


class Update(Install):
    """An installer into the bottle of a program: a newer version of it, or a second program."""

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.name = self.random.choice((KEEP, "Fx Second"))

    def prepare(self):
        self.file = self.t.fixtures.installer(self.name, "3.0", self.slow).path

    def start(self):
        return self.t.start("install", self.file, "--bottle", self.bottle, "--wait")

    def outcome(self, before, after):
        self.others_unchanged(before, after, self.bottle)
        was, now = before[self.bottle], after.get(self.bottle)
        self.check(now, "the bottle is gone")
        if now == was:
            return UNDONE
        self.t.equal(now.get("previous_tree"), was["live_tree"], "previous tree")
        self.check(now["live_tree"] > was["live_tree"], f"live tree {now['live_tree']} after {was['live_tree']}")
        old = {p["id"] for p in was["program"]}
        self.check(old <= {p["id"] for p in now["program"]}, "a program lost its entry")
        names = sorted(p["name"] for p in now["program"] if p["shown"])
        self.t.equal(names, sorted({KEEP, self.name}), "programs of the bottle")
        return DONE


class Component(Operation):
    """A Windows component from Try a Fix."""

    engines = ("fake",)
    roles = ("ocx", "helper", "runner", "server", "program", "service")
    states = INSTALLING

    def start(self):
        return self.t.start("fix", self.program, "--apply", "add-runtime")

    def outcome(self, before, after):
        self.others_unchanged(before, after, self.bottle)
        was, now = before[self.bottle], after.get(self.bottle)
        self.check(now, "the bottle is gone")
        if now == was:
            return UNDONE
        self.check(COMPONENT in now.get("runtimes", {}), f"the bottle changed, but not by the component: {now}")
        self.t.equal(now.get("previous_tree"), was["live_tree"], "previous tree")
        return DONE


class Undo(Operation):
    may_run = True
    roles = ("ocx", "server", "program", "watcher")

    def start(self):
        return self.t.start("undo", self.program)

    def outcome(self, before, after):
        self.others_unchanged(before, after, self.bottle)
        was, now = before[self.bottle], after.get(self.bottle)
        self.check(now, "the bottle is gone")
        if now == was:
            return UNDONE
        expected = {**without(was, "previous_tree", "addition"), "live_tree": was["previous_tree"]}
        # What was added goes with the tree it was added to.
        if left := [a for a in was.get("addition", []) if a["tree"] <= was["previous_tree"]]:
            expected["addition"] = left
        self.t.equal(now, expected, "bottle.toml after undo")
        return DONE


class Remove(Operation):
    may_run = True
    roles = ("ocx", "server", "program", "watcher")

    def prepare(self):
        super().prepare()
        self.sessions = checks.session_folders(self.t, self.bottle)

    def start(self):
        return self.t.start("remove", self.program)

    def outcome(self, before, after):
        self.others_unchanged(before, after, self.bottle)
        if self.bottle not in after:
            return DONE
        self.t.equal(after[self.bottle], before[self.bottle], "bottle.toml of the program to be removed")
        return UNDONE

    def look(self, outcome, before):
        if outcome == DONE:
            checks.nothing_left_of(self.t, before[self.bottle], self.sessions)


class Everything(Operation):
    """All data is removed, and the person's files stay or go with it."""

    weight = 2
    may_run = True
    roles = ("ocx", "server", "program", "watcher")
    # It ends every program.
    bystander = False

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.files_too = self.random.random() < 0.5

    def prepare(self):
        super().prepare()
        self.sessions = checks.session_folders(self.t)

    def start(self):
        return self.t.start("remove-everything", *["--files"] * self.files_too)

    def outcome(self, before, after):
        if after:
            self.t.equal(after, before, "bottles when not everything was removed")
        return UNDONE if after else DONE

    def after(self, answer):
        # It had begun, and the next start has gone on with it.
        return (DONE, UNDONE) if answer[0] and answer[1]["code"] == "not-removed" else super().after(answer)

    def kept_files(self, outcome):
        belongings = self.world.belongings.values()
        return [each.files_folder.name for each in belongings] if outcome == DONE and not self.files_too else []

    def look(self, outcome, before):
        if outcome == DONE:
            checks.everything_removed(self.t, self.world, self.files_too)
            for bottle in before.values():
                checks.nothing_left_of(self.t, bottle, self.sessions)


class Duplicate(Operation):
    """A program that is open is not copied, so there is nothing but `ocx` to kill."""

    def start(self):
        return self.t.start("duplicate", self.program)

    def outcome(self, before, after):
        copied = self.one_new_or_none(before, after, f"{KEEP} copy")
        if not copied:
            return UNDONE
        belongings = self.world.belongings[self.bottle]
        tree = self.t.support / "bottles" / copied["id"] / "trees" / str(copied["live_tree"])
        self.t.equal(belongings.lost_inside(tree), [], "files inside the copy")
        folder = self.t.files / "Files" / copied["files_folder"]
        self.t.equal(belongings.lost_files(folder), [], "files folder of the copy")
        return DONE


class Open(Operation):
    weight = 2
    roles = ("ocx", "launcher", "helper", "watcher", "server", "program", "service")
    reach = 2.0
    engines = ("fake",)

    def start(self):
        return self.t.start("open", self.program)

    def outcome(self, before, after):
        self.others_unchanged(before, after)
        return None

    def again(self):
        return None


class Stop(Open):
    engines = ("fake", "real")
    may_run = True
    roles = ("ocx", "watcher", "server", "program", "service")
    reach = 0.9

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.running = True

    def start(self):
        return self.t.start("stop", self.program)


class Settings(Operation):
    """Several settings at once. Each has its old or its new value."""

    engines = ("fake",)
    may_run = True
    CHANGES = {
        "name": "Fx Renamed", "language": "fr_CA", "high_resolution": "false", "arguments": "--one 'two three'", "env": "FX=1",
        "maths": "exact", "fast_sync": "false",
    }

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.chosen = self.random.sample(sorted(self.CHANGES), 3)

    def start(self):
        return self.t.start("set", self.program, *(f"{key}={self.CHANGES[key]}" for key in self.chosen))

    def outcome(self, before, after):
        self.others_unchanged(before, after, self.bottle)
        self.check(self.bottle in after, "the bottle is gone")
        was, now = neutral(before[self.bottle]), neutral(after[self.bottle])
        self.t.equal(now, was, "what no setting changes in bottle.toml")
        return None

    def again(self):
        return None


class Move(Operation):
    """The first start after an update of macOS that a newer engine came with. For a run with an earlier `--engine`."""

    engines = ("real",)
    only_by_name = True
    bystander = False
    roles = ("ocx", "server", "service")

    def __init__(self, *arguments):
        super().__init__(*arguments)
        self.old, self.new = engines.this_macs(), next(iter(engines.table()))
        self.check(self.old != self.new, "move needs --engine with an earlier one")

    def prepare(self):
        self.t.pretend_macos_of(self.old)
        self.t.bring_engine(self.new)

    def start(self):
        self.t.pretend_macos_of(self.new)
        return self.t.start("list")

    def outcome(self, before, after):
        """The start after the accident has brought every bottle to the end of the way, and only once."""
        self.t.equal(sorted(after), sorted(before), "bottles")
        for bottle, was in before.items():
            now = after[bottle]
            self.t.equal(now["engine"], f"{engines.PREFIX}{self.new}", f"engine of {was['name']}")
            self.check(now["live_tree"] > was["live_tree"], f"{was['name']} has its old tree")
            moved = [(m["tree"], m["installs_of"]) for m in now.get("moved", [])]
            self.t.equal(moved, [(now["live_tree"], was["live_tree"])], f"what its trees are made from: {was['name']}")
            places = ("engine", "live_tree", "moved")
            self.t.equal(without(now, *places), without(was, *places), f"the rest of bottle.toml of {was['name']}")
            self.saves_copied(bottle, was["name"])
        left = [folder.name for folder in (self.t.support / "engines").iterdir()]
        self.t.equal(left, [f"{engines.PREFIX}{self.new}"], "engines")
        return None

    def saves_copied(self, bottle, name):
        """One copy of what was saved before, whole, however often the move was begun."""
        folder = self.t.support / "bottles" / bottle / "earlier"
        copies = [path for path in folder.iterdir() if path.name != "keep.toml"]
        self.t.equal(len(copies), 1, f"copies of the saves of {name}: {copies}")
        belongings = self.world.belongings[bottle]
        saved = {path: value for path, value in belongings.files.items() if path.startswith("Saved Games/")}
        self.t.equal(differences(saved, contents(copies[0] / "files")), [], f"copied files of {name}")
        self.t.equal(belongings.lost_inside(copies[0]), [], f"copied files from inside {name}")
        if bottle == self.world.keep["bottle"]:
            self.check(registry_value(copies[0]), f"the copy of the registry of {name} lost a value")

    def again(self):
        return None


OPERATIONS = {
    kind.__name__.lower(): kind
    for kind in (Install, Update, Portable, Component, Undo, Remove, Everything, Duplicate, Open, Stop, Settings, Move)
}


def without(table, *names):
    return {name: value for name, value in table.items() if name not in names}


def neutral(bottle):
    """A bottle file without what the settings above change."""
    bottle = without(copy.deepcopy(bottle), "language", "high_resolution", "fast_sync")
    for program in bottle["program"]:
        for name in ("name", "args", "settings"):
            program.pop(name, None)
    return bottle
