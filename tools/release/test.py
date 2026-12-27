"""Updates the finished app from a feed on this Mac, and tries what must not work. tools/release/test.sh explains the command line.

The app under test is the one of the release with another Info.plist: an identifier and a feed of its own. So no
preference of the real app is touched, and nothing in the app exists for this test. Its windows are read and pressed from inside.
"""
import argparse
import contextlib
import functools
import hashlib
import http.server
import json
import os
import pathlib
import plistlib
import shutil
import subprocess
import sys
import threading
import time
import uuid

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(HERE), str(ROOT / "tools/e2e/lib"), str(ROOT / "tools/e2e/scenarios")]
import cleanup  # noqa: E402
import run  # noqa: E402
from _library import Library  # noqa: E402
from harness import Failure, Scenario  # noqa: E402

ID = "local.opencross.update-test"
OLD, NEW = "0.0.8", "0.0.9"
NOTES = "**What is new**\n\n- A better Paint\n- Fewer clicks"
CHECK, INSTALL, LATER, SKIP = "Check for Updates…", "Install Update", "Remind Me Later", "Skip This Version"
WAITS = "updates when nothing is running"
PATIENCE = 180


class Server(http.server.ThreadingHTTPServer):
    """Serves one folder and notes what it was asked, and with which words."""

    def __init__(self, folder):
        self.asked = []
        self.flows = threading.Event()
        self.flows.set()
        super().__init__(("127.0.0.1", 0), functools.partial(Answer, directory=str(folder)))
        self.address = f"http://127.0.0.1:{self.server_address[1]}"
        threading.Thread(target=self.serve_forever, daemon=True).start()


class Answer(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        self.server.asked.append((self.path, dict(self.headers)))
        super().do_GET()

    def copyfile(self, source, output):
        """An update comes only as long as the test does not hold it back."""
        if self.path.endswith(".zip"):
            output.write(source.read(1 << 16))
            self.server.flows.wait(PATIENCE)
        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            super().copyfile(source, output)

    def log_message(self, *_):
        pass


class Bench:
    """Copies of the app, the feed for them, and the way to their windows."""

    def __init__(self, t, options):
        self.t, self.options = t, options
        self.site, self.hand = t.home / "site", t.home / "hand"
        for folder in (self.site, self.hand, t.home / "apps"):
            folder.mkdir()
        self.server = Server(self.site)
        self.library = t.home / "hand.dylib"
        subprocess.run(["/usr/bin/clang", "-fobjc-arc", "-dynamiclib", "-arch", "arm64", "-framework", "AppKit", HERE / "hand.m", "-o",
                        self.library], check=True)
        self.archives = {version: self.archive(version) for version in (NEW, "0.0.7")}

    def copy(self, version, folder, published=False, **changed):
        """The app as somebody has it who got this version. `published`: it goes by the real feed. `changed`: in its Info.plist."""
        source = self.options.newer if version == NEW and self.options.newer else self.options.app
        app = self.t.home / "apps" / folder / "OpenCross.app"
        app.parent.mkdir(parents=True)
        subprocess.run(["/bin/cp", "-cRp", source, app], check=True)
        file = app / "Contents/Info.plist"
        info = plistlib.loads(file.read_bytes())
        info.update({
            "CFBundleIdentifier": ID, "CFBundleVersion": version, "CFBundleShortVersionString": version,
            "NSAppTransportSecurity": {"NSAllowsLocalNetworking": True},
            # macOS gives it these however it is opened, so also when the update opens it again.
            "LSEnvironment": {"OPENCROSS_HOME": str(self.t.home), "OC_HAND": str(self.hand), "DYLD_INSERT_LIBRARIES": str(self.library)},
        })
        if not published:
            info.update({"OCLatestRelease": f"{self.server.address}/latest", "OCReleaseDownloads": f"{self.server.address}/download"})
        info.update(changed)
        file.write_bytes(plistlib.dumps(info))
        rights = plistlib.loads(subprocess.run(["/usr/bin/codesign", "-d", "--entitlements", "-", "--xml", source], check=True,
                                               capture_output=True).stdout)
        # For the library that presses its buttons.
        rights.update({f"com.apple.security.cs.{right}": True for right in ("allow-dyld-environment-variables", "disable-library-validation")})
        file = self.t.home / "rights.plist"
        file.write_bytes(plistlib.dumps(rights))
        subprocess.run(["/usr/bin/codesign", "-f", "-s", "-", "-o", "runtime", "--entitlements", file, app], check=True, capture_output=True)
        return app

    def archive(self, version, spoil=lambda app: None, **changed):
        """`spoil`: does something to the finished app or its folder, all of which is packed."""
        app = self.copy(version, f"for {version}", **changed)
        spoil(app)
        file = self.t.home / f"{uuid.uuid4()}.zip"
        subprocess.run(["/usr/bin/ditto", "-c", "-k", app.parent, file], check=True)
        shutil.rmtree(app.parent)
        return file

    def offer(self, which=NEW, archive=None, **changed):
        """What GitHub says about its newest release, and the file it gives. `changed`: in what it says."""
        archive, tag = archive or self.archives[which], f"v{which}"
        place = self.site / "download" / tag / "OpenCross.zip"
        place.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(archive, place)
        said = {"name": place.name, "size": archive.stat().st_size, "digest": f"sha256:{hashlib.sha256(archive.read_bytes()).hexdigest()}",
                "browser_download_url": "https://example.com/elsewhere.zip", **changed}
        (self.site / "latest").write_text(json.dumps({"tag_name": tag, "body": NOTES, "assets": [{"name": "SHA256SUMS", "size": 1}, said]}))
        return place

    # ---- the running app ----

    def start(self, app):
        (self.hand / "windows.json").unlink(missing_ok=True)
        self.t.equal(self.t.show("/usr/bin/open", "-g", "-n", app).wait(60), 0, "exit code of `open`")
        self.t.wait_for("the app to start", self.pid, PATIENCE)

    def look(self):
        with contextlib.suppress(FileNotFoundError, ValueError):
            return json.loads((self.hand / "windows.json").read_text())
        return {}

    def pid(self):
        return self.look().get("pid")

    def texts(self):
        return [" | ".join([window["title"], *window["texts"]]) for window in self.look().get("windows", [])]

    def has(self, words):
        return next((text for text in self.texts() if words in text), None)

    def offers(self, *buttons):
        """The window with these buttons."""
        return next((window for window in self.look().get("windows", []) if set(buttons) <= set(window["buttons"])), None)

    def wait_for(self, words):
        with self.explained():
            return self.t.wait_for(f"a window that says {words!r}", lambda: self.has(words), PATIENCE)

    def wait_for_buttons(self, *buttons):
        with self.explained():
            return self.t.wait_for(f"a window with {buttons}", lambda: self.offers(*buttons), PATIENCE)

    @contextlib.contextmanager
    def explained(self):
        try:
            yield
        except Failure as error:
            raise Failure(f"{error}. Open: {self.look()}. Asked for: {[path for path, _ in self.server.asked]}") from None

    def press(self, title):
        order, missed, seen, pid = self.hand / "press", self.hand / "not found", self.hand / "windows.json", self.pid()
        (self.hand / "press.new").write_text(title)
        (self.hand / "press.new").rename(order)
        self.t.wait_for(f"{title!r} to be pressed", lambda: not order.exists(), PATIENCE)
        for _ in range(2):  # the press itself may come after the first
            before = seen.stat().st_mtime_ns
            self.t.wait_for("the next look at the windows", lambda: seen.stat().st_mtime_ns != before or not runs(pid), PATIENCE)
        self.t.check(not missed.exists(), f"there is nothing to press with the title {title!r}: {self.look()}. "
                     f"There is: {missed.exists() and missed.read_text()}")

    def quit(self, button="quit the app"):
        before = self.pid()
        self.press(button)
        self.t.wait_for("the app to end", lambda: not runs(before), PATIENCE)


def runs(pid):
    with contextlib.suppress(ProcessLookupError):
        os.kill(pid, 0)
        return True
    return False


def version_of(app):
    return plistlib.loads((app / "Contents/Info.plist").read_bytes())["CFBundleVersion"]


def intact(app):
    return subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", app], capture_output=True).returncode == 0


def wait_updated(t, bench, app, before):
    """The new version is in place, sound, and open."""
    t.wait_for("the old version to end", lambda: not runs(before), PATIENCE)
    t.wait_for("the new version to be in place", lambda: (app / "Contents/Info.plist").exists() and version_of(app) == NEW, PATIENCE)
    t.wait_for("the new version to open", lambda: bench.pid() not in (None, before), PATIENCE)
    t.check(intact(app), "the signature of the new version is damaged")


# ---- what is tried ----


def offered_once_a_day(t, bench):
    """At the first start it looks and tells. Later on the same day it does not, and a skipped version stays skipped."""
    app = bench.copy(OLD, "daily")
    bench.offer()
    bench.start(app)
    bench.wait_for_buttons(INSTALL, LATER, SKIP)
    print("offered:", bench.wait_for("Fewer clicks"))  # the notes come after the buttons
    bench.press(LATER)
    t.wait_for("the window to close", lambda: not bench.offers(INSTALL))
    bench.quit()

    count = len(bench.server.asked)
    bench.start(app)
    t.stays("it does not look again", lambda: len(bench.server.asked) == count, 5)
    bench.press(CHECK)
    bench.wait_for_buttons(INSTALL, LATER, SKIP)
    bench.press(SKIP)
    t.wait_for("the window to close", lambda: not bench.offers(INSTALL))
    bench.quit()
    long_ago()
    bench.start(app)
    t.wait_for("it to look again after a day", lambda: len(bench.server.asked) > count + 1, PATIENCE)
    t.stays("the skipped version is not offered", lambda: not bench.offers(INSTALL), 5)
    bench.quit()
    t.equal(version_of(app), OLD, "version")


def refused(t, bench):
    """Everything that must not be installed: a sentence for whoever has asked, and the app stays as it is."""
    app = bench.copy(OLD, "refusing")
    said = bench.site / "latest"
    whole = bench.archives[NEW].read_bytes()
    damaged = bytearray(whole)
    damaged[len(damaged) // 2] ^= 0xFF

    def changed_file(new):
        (new / "Contents/Resources/Acknowledgements.txt").write_text("changed after it was signed")

    archives = {
        "another app": bench.archive(NEW, CFBundleIdentifier="com.example.other"),
        "an app that was changed": bench.archive(NEW, changed_file),
        "a file beside the app": bench.archive(NEW, lambda new: (new.parent / "beside.txt").write_text("beside")),
        "a newer macOS": bench.archive(NEW, LSMinimumSystemVersion="99.0"),
        "an older version called a newer one": bench.archives["0.0.7"],
    }
    cases = {
        "damaged download": lambda: bench.offer().write_bytes(damaged),
        "download cut off": lambda: bench.offer().write_bytes(whole[:-1000]),
        "longer than it should be": lambda: bench.offer().write_bytes(whole + bytes(1000)),
        **{name: functools.partial(bench.offer, archive=archive) for name, archive in archives.items()},
        "no checksum": lambda: bench.offer(digest=None),
        "a web page": lambda: said.write_text("<html><body>Not found</body></html>"),
        "no answer": said.unlink,
    }
    bench.offer("0.0.7")
    bench.start(app)
    main = bench.look()["windows"]
    for name, prepare in cases.items():
        prepare()
        bench.press(CHECK)
        refuse(t, bench, name)
        t.equal((version_of(app), intact(app)), (OLD, True), f"the app after: {name}")
    # A download that was damaged on its way: trying again is all it takes.
    cases["damaged download"]()
    bench.press(CHECK)
    bench.wait_for_buttons(INSTALL, LATER)
    bench.press(INSTALL)
    bench.wait_for_buttons("Try Again")
    bench.offer()
    before = bench.pid()
    bench.press("Try Again")
    bench.wait_for_buttons(INSTALL, LATER)
    bench.press(INSTALL)
    wait_updated(t, bench, app, before)
    print("damaged, then tried again with a good one: updated")
    bench.quit()
    shutil.rmtree(app.parent)
    app = bench.copy(OLD, "refusing")
    bench.start(app)
    bench.offer("0.0.7")
    bench.press(CHECK)
    refuse(t, bench, "nothing newer")
    bench.server.shutdown()
    bench.server.server_close()
    bench.press(CHECK)
    refuse(t, bench, "no connection")
    bench.quit()
    # Looking by itself, it keeps such things to itself.
    long_ago()
    bench.start(app)
    t.stays("a failed look says nothing", lambda: not bench.offers("Try Again"), 8)
    t.equal(len(bench.look()["windows"]), len(main), "windows")
    bench.quit()


def refuse(t, bench, name, again=False):
    """Goes on as a person does until there is a message, and closes it."""
    def answered():
        if bench.offers(INSTALL, LATER):
            bench.press(INSTALL)
        return next((w for w in bench.look().get("windows", []) if {"Try Again", "OK"} & set(w["buttons"])), None)

    with bench.explained():
        window = t.wait_for(f"a message about: {name}", answered, PATIENCE)
    print(f"{name}: {' / '.join(window['texts'])} {window['buttons']}")
    if name in ("damaged download", "another app", "an app that was changed"):
        t.check("is damaged or is not" in " ".join(window["texts"]), "it does not say why")
    # Trying again leads to the same answer here, so it is done once and then given up.
    if "Try Again" in window["buttons"] and not again:
        time.sleep(2)  # for reading
        bench.press("Try Again")
        return refuse(t, bench, name, again=True)
    bench.press("Cancel" if "Try Again" in window["buttons"] else "OK")
    t.wait_for("the message to close", lambda: not bench.offers("Try Again") and not bench.offers("OK"))


def data_removed(t, bench):
    """Somebody deletes everything of ours while an update is on its way, or while it waits: nothing of it goes on or is written."""
    for name, when in (("during the download", "Downloading"), ("while it waits", "Finish what is open")):
        long_ago()
        app = bench.copy(OLD, name)
        bench.offer()
        bench.server.flows.clear()
        bench.start(app)
        bench.wait_for_buttons(INSTALL, LATER, SKIP)
        bench.press(INSTALL)
        bench.wait_for("Downloading")
        bench.press("Settings…")
        t.wait_for("the Settings window", lambda: press_if_there(bench, "Delete OpenCross’s Data…"), PATIENCE)
        if when != "Downloading":
            bench.server.flows.set()  # and the question is open when the update is ready
            bench.wait_for(when)
            bench.press("OK")
        t.wait_for("the question", lambda: press_if_there(bench, "Delete Data"), PATIENCE)
        t.wait_for("the data to go", lambda: not (t.support / "settings.toml").exists(), PATIENCE)
        written = preferences()
        bench.server.flows.set()
        t.stays(f"nothing is written, {name}", lambda: preferences() == written, 8)
        t.check(not bench.has("the update"), "the window of the update is still open")
        bench.quit("Quit")  # the button of the last page
        t.stays("nothing is installed", lambda: version_of(app) == OLD and intact(app), 8)
        t.equal(preferences(), written, "preferences after the end")
        t.nothing_runs(PATIENCE)
        print(f"removed {name}: the update has ended")


def press_if_there(bench, title):
    try:
        bench.press(title)
    except Failure:
        (bench.hand / "not found").unlink(missing_ok=True)
        return False
    return True


def preferences():
    """What the update has noted. The windows note their sizes as well."""
    said = subprocess.run(["/usr/bin/defaults", "export", ID, "-"], check=True, capture_output=True).stdout
    return {key: value for key, value in plistlib.loads(said).items() if key in ("lastUpdateCheck", "skippedVersion")}


def cannot_write(t, bench):
    """Opened from a disk image: it says to move the app first."""
    app = bench.copy(OLD, "image")
    image = t.home / "image.dmg"
    subprocess.run(["/usr/bin/hdiutil", "create", "-quiet", "-srcfolder", app.parent, "-format", "UDRO", image], check=True)
    place = t.home / "disk"
    subprocess.run(["/usr/bin/hdiutil", "attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint", place, image], check=True)
    bench.offer()
    bench.start(place / "OpenCross.app")
    bench.press(CHECK)
    refuse(t, bench, "opened from a disk image")
    bench.quit()


def keeps_everything(t, bench):
    """With programs, saves and settings of every kind: the update waits for an open program, then goes on by itself."""
    t.set_up()
    library = Library(t)
    bench.offer()
    program = library.programs["portable"]
    quit_while_waiting(t, bench, program)

    forget()
    app = bench.copy(OLD, "library")
    before = until_it_waits(t, bench, app, program)
    t.stays("it waits", lambda: runs(before) and version_of(app) == OLD, 5)
    # Asked again, it says why once more.
    bench.press(CHECK)
    bench.wait_for(WAITS)
    bench.press("OK")
    close_programs(t)
    wait_updated(t, bench, app, before)
    t.stays("the new version stays open", lambda: runs(bench.pid()), 5)
    bench.quit()
    # Only this has to be another one: the test has opened the program.
    view = library.views[program["id"]]
    opened = t.program(program["id"])["last_opened"]
    t.check(opened > (view["last_opened"] or 0), "when the program was opened is not noted")
    view["last_opened"] = opened
    library.check_views()
    library.check_files()
    library.check_launchers()


def until_it_waits(t, bench, app, program):
    bench.start(app)
    print("offered:", bench.wait_for_buttons(INSTALL, LATER, SKIP)["texts"][1])
    # Before its main file runs, the app does not know of a program that it has not opened itself.
    earlier = len(t.sessions(program))
    t.open_from_finder(program)
    t.wait_for("the window of the program", lambda: len(t.sessions(program)) > earlier and t.sessions(program)[-1].get("window_seen"), PATIENCE)
    bench.press(INSTALL)
    print("waiting:", bench.wait_for(WAITS))
    bench.press("OK")
    return bench.pid()


def downloaded(t, bench):
    """A copy that a browser has downloaded, that somebody has allowed and moved to an Applications folder.

    macOS writes the permission into the mark of the download when a person gives it. Here the test writes it, on its own copy only:
    asking would need a person. So this shows what an update does to such a copy, not that macOS lets people open it.
    """
    app = bench.copy(OLD, "Applications")
    mark = f"{{}};{int(time.time()):x};Safari;{str(uuid.uuid4()).upper()}"
    subprocess.run(["/usr/bin/xattr", "-r", "-w", "com.apple.quarantine", mark.format("0083"), app], check=True)
    subprocess.run(["/usr/bin/xattr", "-w", "com.apple.quarantine", mark.format("01c3"), app], check=True)
    bench.offer()
    bench.start(app)
    bench.wait_for_buttons(INSTALL, LATER, SKIP)
    before = bench.pid()
    # macOS marks an app with this when it protects it from being changed by others.
    names = subprocess.run(["/usr/bin/xattr", app], capture_output=True, text=True).stdout.split()
    print("marks of macOS on the open app:", ", ".join(names) or "none")
    bench.press(INSTALL)
    wait_updated(t, bench, app, before)
    t.stays("the new version stays open", lambda: runs(bench.pid()), 5)
    left = subprocess.run(["/usr/bin/xattr", "-p", "com.apple.quarantine", app], capture_output=True, text=True).stdout.strip()
    print("mark of the download after the update:", left or "none")
    bench.quit()
    # As the person does the next time.
    bench.start(app)
    bench.quit()


def quit_while_waiting(t, bench, program):
    """Whoever does not want to wait and quits is asked again at the next start. The program stays open."""
    app = bench.copy(OLD, "quitting")
    until_it_waits(t, bench, app, program)
    running = t.engine_processes().keys()
    bench.quit()
    t.equal((version_of(app), intact(app)), (OLD, True), "the app")
    bench.start(app)
    bench.wait_for_buttons(INSTALL, LATER, SKIP)
    bench.quit()
    t.check(running and running <= t.engine_processes().keys(), "the program was closed")
    close_programs(t)
    t.nothing_runs(PATIENCE)


def close_programs(t):
    """As when its window is closed: its processes end, and nobody has told the app."""
    for tree in cleanup.trees(t.home):
        if pid := cleanup.server_of(tree):
            os.kill(pid, 2)


def published(t, bench):
    """After a release: an older copy finds it on GitHub, loads and checks it. Only the last check fails, because what is published
    is the real app and this copy has another identifier: installed, it would open the real folders."""
    app = bench.copy("0.0.1", "published", published=True)
    bench.start(app)
    print("offered:", bench.wait_for_buttons(INSTALL, LATER, SKIP)["texts"])
    refuse(t, bench, "another app")
    bench.quit()
    t.equal((version_of(app), intact(app)), ("0.0.1", True), "the app")


def nothing_about_the_person(t, asked):
    for path, headers in asked:
        t.check("?" not in path, f"the request says more than it has to: {path}")
        t.equal(headers.get("Accept-Language"), "en", "language")
        t.equal(set(headers) - {"Host", "Accept", "Accept-Language", "Accept-Encoding", "User-Agent", "Connection", "Cache-Control",
                                "Priority", "Pragma", "Upgrade-Insecure-Requests"}, set(), "headers")
    print("sent:", asked[0] if asked else None)


def long_ago():
    subprocess.run(["/usr/bin/defaults", "write", ID, "lastUpdateCheck", "-date", "2026-01-01 00:00:00 +0000"], check=True)


# ---- what it leaves on the Mac ----


def traces():
    """Places outside of our folder that have exactly the identifier of the test copy."""
    home = pathlib.Path(os.environ["OC_REAL_HOME"])
    library = home / "Library"
    caches = subprocess.run(["/usr/bin/getconf", "DARWIN_USER_CACHE_DIR"], capture_output=True, text=True, check=True).stdout.strip()
    names = [library / "Caches" / ID, library / "HTTPStorages" / ID, library / "HTTPStorages" / f"{ID}.binarycookies", library / "WebKit" / ID,
             library / "Saved Application State" / f"{ID}.savedState", library / "Preferences" / f"{ID}.plist", pathlib.Path(caches) / ID]
    return [path for path in names if path.exists()]


def forget():
    subprocess.run(["/usr/bin/defaults", "delete", ID], capture_output=True)
    for path in traces():
        shutil.rmtree(path) if path.is_dir() else path.unlink()


def try_all(options, programs):
    home = cleanup.checked(cleanup.RUN / os.environ["OC_WP"] / f"update-{os.getpid()}")
    t = Scenario(home, options.engine, programs, True)
    t.patience = 1800  # nothing here is about the time an installation takes, and the Mac may be busy
    try:
        bench = Bench(t, options)
        chosen = options.only or [case.__name__ for case in USUAL]
        for name in filter(chosen.__contains__, CASES):  # in our order, whatever the order on the command line
            print(f"-- {name}", flush=True)
            forget()
            began = len(bench.server.asked)
            CASES[name](t, bench)
            nothing_about_the_person(t, bench.server.asked[began:])
            for path in traces():
                print("left on the Mac:", path)
    except Exception:
        print(t.diagnosis())
        raise
    finally:
        cleanup.stop(home)
        forget()
        if options.keep:
            print("kept:", home)
        else:
            cleanup.clean(home)
    print("all passed")


# The one that ends the server comes last.
USUAL = (offered_once_a_day, cannot_write, downloaded, data_removed, keeps_everything, refused)
CASES = {case.__name__: case for case in (*USUAL, published)}


def main():
    parser = argparse.ArgumentParser(prog="tools/release/test.sh")
    parser.add_argument("app", type=pathlib.Path, help="the app that tools/bundle.sh has made")
    parser.add_argument("--newer", type=pathlib.Path, help="a later one; otherwise the same with a higher number")
    parser.add_argument("--only", action="append", choices=CASES)
    parser.add_argument("--keep", action="store_true")
    options = parser.parse_args()
    options.app = options.app.resolve()
    options.newer = options.newer and options.newer.resolve()
    options.engine, options.bin_dir = run.engines.choose("real"), None
    with run.built_programs(options) as programs:
        try_all(options, programs)


if __name__ == "__main__":
    main()
