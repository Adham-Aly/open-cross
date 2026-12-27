#!/usr/bin/python3
"""Which macOS do built files need?   (. tools/env.sh <name> first)

tools/macos_check.py built <file>...     Fails unless every file says it runs from $MACOSX_DEPLOYMENT_TARGET on and was made with
                                         the SDK $OC_MACOS_SDK, and uses nothing that is newer than that oldest macOS.
                                         Of a library to be linked in (.a) no part may be made for a newer one.
tools/macos_check.py engine <folder> [--macos 26.6]
                                         Lists what an engine uses that the given macOS may lack. Changes nothing in it.
tools/macos_check.py engines [<version>...]
                                         Fails when an engine in .engine/ cannot start on the first macOS that gets it, or goes
                                         by another name than the app's table says. Without a version, all of the table.

What it knows comes from the SDK: the versions its headers give for functions, constants, classes and methods.
What it cannot see:
- A function without a header has no version. It is listed as private; `built` accepts only the ones in PRIVATE.
- Whether something newer is behind a check at run time. A weak import suggests it: macOS starts the program without it.
- Methods are found by name only, so another class may be meant; newer constants (a pixel format) leave no trace at all.
- Swift's own functions: the compiler refuses newer ones, and that is the check for them.
- What macOS does differently behind the same name. Only a Mac with that macOS shows it.
"""
import argparse
import collections
import json
import os
import pathlib
import plistlib
import re
import struct
import subprocess
import sys
import tempfile

import engines

ROOT = pathlib.Path(__file__).resolve().parent.parent

# What our own programs use without a public header, and why it is safe to expect it in the oldest macOS.
PRIVATE = {
    "_sandbox_init_with_parameters": "puts a program into its sandbox; browsers have relied on it on every macOS for many years",
    "_sandbox_check": "tells whether a process is in a sandbox; as old as the one above",
}
# What the compilers put in by themselves, always to suit the oldest macOS they are told.
COMPILER = re.compile(r"_(swift_|_?objc_|OBJC_EHTYPE_|__\w+_chk$|__\w+_personality_v0$|__u(div|mod)ti3$|__stack_chk_|__cxa_|"
                      r"__CFConstantStringClassReference$|__chkstk_darwin$|__isPlatformVersionAtLeast$)\w*")

# Headers of the C library that an engine or Rust may use. Those of a framework come from the file's own list of libraries.
C_HEADERS = """AvailabilityMacros.h CommonCrypto/CommonCrypto.h CommonCrypto/CommonRandom.h aio.h arpa/inet.h assert.h copyfile.h crt_externs.h ctype.h dirent.h
dispatch/dispatch.h dlfcn.h dns_sd.h errno.h execinfo.h fcntl.h fenv.h fnmatch.h fts.h ftw.h getopt.h glob.h grp.h iconv.h
ifaddrs.h inttypes.h langinfo.h libgen.h libkern/OSAtomic.h libkern/OSCacheControl.h libproc.h limits.h locale.h
mach-o/dyld.h mach-o/dyld_images.h mach-o/getsect.h mach-o/loader.h mach/clock.h mach/exception.h mach/exc.h mach/host_info.h mach/mach.h
mach/mach_error.h mach/mach_port.h mach/mach_time.h mach/mach_vm.h mach/notify.h mach/processor_info.h mach/semaphore.h
mach/task.h mach/thread_act.h mach/thread_policy.h mach/thread_state.h malloc/malloc.h math.h membership.h monetary.h net/if.h
net/if_dl.h net/route.h netdb.h netinet/in.h netinet/tcp.h objc/message.h objc/objc-exception.h objc/objc-sync.h
objc/runtime.h os/arch/arm64.h os/lock.h os/log.h os/os_sync_wait_on_address.h os/proc.h os/signpost.h poll.h pthread.h
pthread/pthread_spis.h pthread/qos.h pthread/spawn.h pwd.h regex.h resolv.h sandbox.h sched.h search.h semaphore.h servers/bootstrap.h setjmp.h signal.h
spawn.h stdio.h stdlib.h string.h strings.h sys/acl.h sys/attr.h sys/clonefile.h sys/event.h sys/file.h sys/ioctl.h sys/ipc.h
sys/kdebug_signpost.h sys/mman.h sys/mount.h sys/msg.h sys/param.h sys/ptrace.h sys/random.h sys/resource.h sys/select.h sys/sem.h sys/shm.h
sys/socket.h sys/spawn.h sys/stat.h sys/statvfs.h sys/syscall.h sys/sysctl.h sys/time.h sys/times.h sys/uio.h sys/un.h
sys/utsname.h sys/wait.h sys/xattr.h syslog.h termios.h time.h ucontext.h ulimit.h unistd.h unwind.h util.h utime.h uuid/uuid.h
wchar.h wctype.h wordexp.h xlocale.h xpc/xpc.h zlib.h""".split()


def fail(text):
    sys.exit(f"macos_check: {text}")


def version(text):
    return tuple(int(n) for n in (text.split(".") + ["0"])[:2])


def words(number):
    return f"{number[0]}.{number[1]}"


def tool(*command):
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True, errors="replace")
    if done.returncode:
        fail(f"{command[0]} {command[1]}: {done.stderr.strip()[:2000]}")
    return done.stdout


# ---- Files

def versions_of_parts(path):
    """{oldest macOS: number of parts} of a static library: a file of files, each after 60 bytes with its name and size."""
    data, at, found = pathlib.Path(path).read_bytes(), 8, collections.Counter()
    while at + 60 <= len(data):
        name, size = data[at:at + 16], int(data[at + 48:at + 58])
        # A long name stands at the beginning of the part itself.
        start = at + 60 + (int(name[3:]) if name.startswith(b"#1/") else 0)
        if data[start:start + 4] == b"\xcf\xfa\xed\xfe":
            command = start + 32
            for _ in range(struct.unpack_from("<I", data, start + 16)[0]):
                kind, length = struct.unpack_from("<2I", data, command)
                if kind in (0x24, 0x32):  # LC_VERSION_MIN_MACOSX, LC_BUILD_VERSION
                    oldest = struct.unpack_from("<I", data, command + (8 if kind == 0x24 else 12))[0]
                    found[(oldest >> 16, oldest >> 8 & 255)] += 1
                command += length
        at += 60 + size + size % 2
    return found


class MachO:
    """The parts of a program or library for Apple silicon that tell what it needs."""

    def __init__(self, path):
        self.path, self.sections = pathlib.Path(path), {}
        self.minimum = self.sdk = None
        data = self.path.read_bytes()
        start = 0
        if data[:4] == b"\xca\xfe\xba\xbe":
            for i in range(struct.unpack_from(">I", data, 4)[0]):
                kind, _, offset, _, _ = struct.unpack_from(">5I", data, 8 + 20 * i)
                if kind == 0x0100000C:
                    start = offset
        magic, kind = struct.unpack_from("<2I", data, start)
        if magic != 0xFEEDFACF or kind != 0x0100000C:
            fail(f"{path} is not made for Apple silicon")
        at = start + 32
        for _ in range(struct.unpack_from("<I", data, start + 16)[0]):
            command, size = struct.unpack_from("<2I", data, at)
            if command == 0x32:  # LC_BUILD_VERSION
                _, minimum, sdk = struct.unpack_from("<3I", data, at + 8)
                self.minimum, self.sdk = ((n >> 16, n >> 8 & 255) for n in (minimum, sdk))
            elif command == 0x19:  # LC_SEGMENT_64
                for i in range(struct.unpack_from("<I", data, at + 64)[0]):
                    section = at + 72 + 80 * i
                    name = data[section:section + 16].rstrip(b"\0").decode()
                    _, length, offset = struct.unpack_from("<QQI", data, section + 32)
                    if offset:
                        self.sections[name] = data[start + offset:start + offset + length]
            at += size
        self.libraries, self.imports = [], {}
        part = ""
        for line in tool("/usr/bin/dyld_info", "-arch", "arm64", "-linked_dylibs", "-imports", self.path).splitlines():
            if line.strip().startswith("-"):
                part = line.strip()
            elif part == "-linked_dylibs:" and "/" in line:
                self.libraries.append(line.split()[-1])
            elif part == "-imports:":
                found = re.match(r"\s+0x\w+\s+(\S+)(.*?)\(from (.+?)\)", line)
                if found:
                    self.imports[found[1]] = ("weak-import" in found[2], found[3])

    def strings(self, section):
        return {s.decode("utf-8", "replace") for s in self.sections.get(section, b"").split(b"\0") if s}

    def system_calls(self):
        """The numbers of the kernel calls it makes itself, past Apple's library. None where the number is not a constant."""
        code, found, at = self.sections.get("__text", b""), collections.Counter(), -1
        while (at := code.find(b"\x01\x10\x00\xd4", at + 1)) >= 0:  # svc #0x80
            if at % 4:
                continue
            number = None
            for back in range(at - 4, max(at - 40, -4), -4):
                word = struct.unpack_from("<I", code, back)[0]
                if word & 0x7FE0001F == 0x52800010:  # mov w16 or x16, #n
                    number = word >> 5 & 0xFFFF
                elif word & 0x7FE0001F == 0x12800010:  # mov w16 or x16, #-n
                    number = ~(word >> 5 & 0xFFFF)
                if number is not None:
                    break
            found[number] += 1
        return found


def files_in(folder):
    for path in sorted(pathlib.Path(folder).rglob("*")):
        if path.is_file() and not path.is_symlink():
            with path.open("rb") as file:
                start = file.read(4)
            if start in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"):
                yield path


# ---- The SDK

class SDK:
    def __init__(self):
        self.path = pathlib.Path(tool("/usr/bin/xcrun", "--sdk", "macosx", "--show-sdk-path").strip())
        settings = json.loads((self.path / "SDKSettings.json").read_text())
        self.version = version(settings["Version"])
        self.frameworks = self.path / "System/Library/Frameworks"
        self._known = self._words = None

    def clang(self, *options):
        return subprocess.run(["/usr/bin/xcrun", "clang", "-isysroot", str(self.path), "-ferror-limit=0", *map(str, options)],
                              capture_output=True, text=True, errors="replace")

    def known(self):
        """{"names": {symbol: version}, "methods": {selector: version}} of everything from macOS 26.0 on."""
        if self._known is None:
            build = (self.path / "System/Library/CoreServices/SystemVersion.plist").read_text()
            build = re.search(r"<key>ProductBuildVersion</key>\s*<string>(\w+)<", build)[1]
            cache = ROOT / f".cache/sdk/{build}.json"
            if not cache.is_file():
                cache.parent.mkdir(parents=True, exist_ok=True)
                part = cache.with_suffix(f".{os.getpid()}")
                part.write_text(json.dumps(self._read_headers()))
                part.replace(cache)
            self._known = {kind: {name: tuple(v) for name, v in found.items()} for kind, found in json.loads(cache.read_text()).items()}
        return self._known

    def _read_headers(self):
        mentions = re.compile(r"(?:macos|macosx|MAC)[_( ]*(?:2[6-9])[._]")
        names, methods, older = {}, {}, set()
        frameworks = [f for f in sorted(self.frameworks.glob("*.framework")) if f.stem != "Kernel"]  # for drivers only
        groups = [(f.stem, sorted((f / "Headers").rglob("*.h"))) for f in frameworks]
        groups = [(name, headers) for name, headers in groups if name == "Foundation" or any(mentions.search(read(h)) for h in headers)]
        loose = [h for h in sorted((self.path / "usr/include").rglob("*.h")) if mentions.search(read(h))]
        groups += [(h.stem, [h]) for h in loose if not h.name.startswith("Availability")]
        unread = []
        with tempfile.TemporaryDirectory() as work:
            for name, headers in groups:
                symbols = self._extract(name, headers, pathlib.Path(work))
                if symbols is None:
                    unread.append(name)
                    continue
                for symbol in symbols:
                    self._note(symbol, names, methods, older)
        if unread:
            print(f"macos_check: could not read the headers of {', '.join(unread)}", file=sys.stderr)
        return {"names": names, "methods": {m: v for m, v in methods.items() if m not in older}}

    def _extract(self, name, headers, work):
        out = work / f"{name}.json"
        # Some headers are not meant to be read on their own. The compiler names them, and the rest is read without them.
        for _ in range(8):
            done = self.clang("-extract-api", "-x", "objective-c-header", "-target", f"arm64-apple-macos{words(self.version)}",
                              f"--product-name={name}", "-include", "sys/types.h", *headers, "-o", out)
            if done.returncode == 0 and out.is_file():
                return json.loads(out.read_text())["symbols"]
            bad = set(re.findall(r"^(?:In file included from )?(/[^:\n]+\.h):", done.stderr, re.MULTILINE))
            rest = [h for h in headers if str(h) not in bad]
            if not rest or len(rest) == len(headers):
                return None
            headers = rest
        return None

    @staticmethod
    def _note(symbol, names, methods, older):
        kind, title = symbol["kind"]["identifier"].split(".", 1)[1], symbol["names"]["title"]
        since = [a.get("introduced", {}) for a in symbol.get("availability", []) if a.get("domain", "").lower() == "macos"]
        since = max(((i.get("major", 0), i.get("minor", 0)) for i in since), default=(0, 0))
        if kind in ("method", "type.method", "property", "type.property"):
            wanted = [title]
            if "property" in kind:
                wanted.append(f"set{title[:1].upper()}{title[1:]}:")
            for selector in wanted:
                if since < (26, 0):
                    older.add(selector)
                else:
                    methods[selector] = min(since, methods.get(selector, since))
        elif since >= (26, 0):
            if kind == "class":
                names[f"_OBJC_CLASS_$_{title}"] = since
            elif kind in ("func", "var"):
                names[f"_{title}"] = since

    def judge(self, names, libraries, minimum):
        """Asks the compiler about functions and constants: which are newer than `minimum`, and which have no header."""
        names = sorted(n[1:] for n in names if re.fullmatch(r"_[A-Za-z_]\w*", n) and not n.startswith(("__Z", "___swift", "__swift")))
        headers = [f"<{h}>" for h in C_HEADERS if (self.path / "usr/include" / h).is_file()]
        for library in libraries:
            framework = re.search(r"/(\w+)\.framework/", library)
            if framework and (self.frameworks / f"{framework[1]}.framework/Headers/{framework[1]}.h").is_file():
                headers.append(f"<{framework[1]}/{framework[1]}.h>")
        lines = [f"#if __has_include({h})\n#import {h}\n#endif" for h in headers]
        lines += ["#pragma clang diagnostic ignored \"-Wdeprecated-declarations\"", "void ask(void) {"]
        first = sum(line.count("\n") + 1 for line in lines) + 1
        lines += [f"(void)&{n};" for n in names] + ["}"]
        with tempfile.NamedTemporaryFile("w", suffix=".m") as file:
            file.write("\n".join(lines) + "\n")
            file.flush()
            done = self.clang("-fsyntax-only", "-Wunguarded-availability-new", "-target", f"arm64-apple-macos{words(minimum)}", file.name)
        newer, private = {}, set()
        for line, text in re.findall(rf"^{re.escape(file.name)}:(\d+):\d+: (?:error|warning): (.*)", done.stderr, re.MULTILINE):
            at = int(line) - first
            if not 0 <= at < len(names):
                fail(f"the headers cannot be read together: {text}")
            only = re.search(r"only available on macOS (\d+\.\d+)", text)
            if only:
                newer[f"_{names[at]}"] = version(only[1])
            elif "undeclared" in text:
                private.add(names[at])
        # A header that is not in the list above can still have it. Its newer things are in `known`.
        return newer, {f"_{n}" for n in private - self.words_in_headers()}

    def words_in_headers(self):
        if self._words is None:
            self._words = set()
            for folder in (self.path / "usr/include", self.frameworks):
                for header in folder.rglob("*.h"):
                    if "Kernel.framework" not in header.parts:
                        self._words.update(re.findall(r"\w+", read(header)))
        return self._words


def read(path):
    return path.read_text(errors="replace")


def lacking(file, sdk, minimum):
    """What the file asks of macOS that is newer than `minimum`: imports, methods, and imports without a header."""
    known = sdk.known()
    # What lies in the app itself is there on every macOS, and Apple has no header for it.
    own = {pathlib.PurePath(library).name.split(".")[0] for library in file.libraries if library.startswith("@rpath/")}
    imports = {name: how for name, how in file.imports.items() if how[1].split(".")[0] not in own}
    newer, private = sdk.judge(imports, file.libraries, minimum)
    newer.update({n: v for n, v in known["names"].items() if n in imports and v > minimum})
    methods = {m: known["methods"][m] for m in file.strings("__objc_methname") & known["methods"].keys() if known["methods"][m] > minimum}
    return newer, methods, {s for s in private if not COMPILER.match(s)}


# ---- The two checks

def check_built(paths):
    minimum, made_with = (version(os.environ.get(name) or fail(f"{name} is not set: source tools/env.sh first"))
                          for name in ("MACOSX_DEPLOYMENT_TARGET", "OC_MACOS_SDK"))
    sdk = SDK()
    if sdk.version != made_with:
        fail(f"Xcode now has the SDK {words(sdk.version)}, tools/env.sh names {words(made_with)}. Look at the app with the new "
             "one on every macOS you have, then change it there")
    faults = []
    for path in paths:
        if str(path).endswith(".a"):
            library, parts = pathlib.Path(path).name, versions_of_parts(path)
            if not parts:
                fail(f"no part of {library} says for which macOS it is made")
            print(f"{library}: {sum(parts.values())} parts, the newest for macOS {words(max(parts))}")
            faults += [f"{library} has {n} parts made for macOS {words(v)}, newer than {words(minimum)}. Delete the build folder"
                       for v, n in sorted(parts.items()) if v > minimum]
            continue
        file = MachO(path)
        name = file.path.name
        if file.minimum != minimum or file.sdk != made_with:
            said = " and SDK ".join(words(n) if n else "unknown" for n in (file.minimum, file.sdk))
            faults.append(f"{name} says macOS {said}, not {words(minimum)} and SDK {words(made_with)}. "
                          "Rust does not build again when only this changes: delete the build folder")
        newer, methods, private = lacking(file, sdk, minimum)
        for symbol, since in sorted(newer.items()):
            if not file.imports[symbol][0]:
                faults.append(f"{name} cannot start before macOS {words(since)}: it needs {symbol[1:]}")
        faults += [f"{name} calls {m}, which came with macOS {words(v)}, or another method of that name" for m, v in sorted(methods.items())]
        faults += [f"{name} uses {s[1:]}, which has no public header. Explain it in PRIVATE" for s in sorted(private - PRIVATE.keys())]
        print(f"{name}: macOS {words(file.minimum)}, SDK {words(file.sdk)}, {len(file.imports)} imports, {len(private)} of them private")
    if faults:
        fail("\n  " + "\n  ".join(faults))


def list_engine(folder, minimum):
    sdk = SDK()
    calls = dict((int(n), name) for name, n in re.findall(r"#define\s+SYS_(\w+)\s+(\d+)", read(sdk.path / "usr/include/sys/syscall.h")))
    known = sdk.known()["names"]
    files = [MachO(path) for path in files_in(folder)]
    if not files:
        fail(f"there are no programs for Apple silicon in {folder}")
    parts = collections.defaultdict(lambda: collections.defaultdict(set))
    made = collections.defaultdict(list)
    for file in files:
        name = file.path.name
        made[(file.minimum, file.sdk)].append(name)
        for library in file.libraries:
            if library.startswith(("/System/", "/usr/lib/")):
                inside = sdk.path / library.lstrip("/")
                public = any(inside.with_name(inside.name.removesuffix(".dylib") + end).exists() for end in ("", ".tbd"))
                parts["libraries of macOS" if public else "libraries that are not in the SDK"][library].add(name)
        newer, methods, private = lacking(file, sdk, minimum)
        for symbol, since in newer.items():
            kind = "weak: starts without it" if file.imports[symbol][0] else "NEEDED TO START"
            parts[f"newer than macOS {words(minimum)}"][f"{symbol[1:]} ({words(since)}, {kind})"].add(name)
        for method, since in methods.items():
            parts[f"methods newer than macOS {words(minimum)}, by name only"][f"{method} ({words(since)})"].add(name)
        own = {s for s in private if file.imports[s][1].split(".")[0] not in ("<weak-def-coalesce>",)}
        for symbol in own:
            source = next((l for l in file.libraries if pathlib.Path(l).name.split(".")[0] == file.imports[symbol][1].split(".")[0]), "")
            if source.startswith(("/System/", "/usr/lib/")):
                parts["functions of macOS without a public header"][f"{symbol[1:]} ({file.imports[symbol][1]})"].add(name)
        for number, count in file.system_calls().items():
            what = "a number known only at run time" if number is None else calls.get(number, f"call {number}") if number >= 0 else f"Mach trap {number}"
            parts["calls of the kernel past Apple's library"][f"{what}, {count} places"].add(name)
        text = file.strings("__cstring")
        for value in text:
            if re.fullmatch(r"(kern|hw|machdep|vm|net|security)(\.[A-Za-z0-9_]+)+", value):
                parts["values asked with sysctl"][value].add(name)
            if "/PrivateFrameworks/" in value:
                parts["private frameworks named in text"][value[:160]].add(name)
            if f"_{value}" in known and f"_{value}" not in file.imports:
                parts["named in text and from macOS 26.0 or later, so probably looked up at run time"][f"{value} ({words(known[f'_{value}'])})"].add(name)
    print(f"{folder}: {len(files)} programs and libraries, judged for macOS {words(minimum)} with the SDK {words(sdk.version)}")
    for (oldest, made_with), names in sorted(made.items(), key=str):
        flag = "  <-- made for a newer macOS" if oldest and oldest > minimum else ""
        print(f"\nmacOS {words(oldest) if oldest else '?'}, SDK {words(made_with) if made_with else '?'}: {len(names)}{flag}\n  {listed(names)}")
    for title, found in sorted(parts.items()):
        print(f"\n{title}: {len(found)}")
        for what, names in sorted(found.items()):
            print(f"  {what}: {listed(names)}")


def identity_faults(loader, app, named):
    """Is the bundle ID inside the loader the one that is `named`, and that of the signed app around it the usual one?"""
    faults, usual = [], engines.identity()
    inside = MachO(loader).sections.get("__info_plist")
    inside = plistlib.loads(inside.rstrip(b"\0")).get("CFBundleIdentifier") if inside else None
    if inside != named:
        faults.append(f"the loader calls itself {inside}, and the table says {named}")
    around = plistlib.loads((app / "Contents/Info.plist").read_bytes()).get("CFBundleIdentifier")
    done = subprocess.run(["/usr/bin/codesign", "-dv", str(app)], capture_output=True, text=True)
    signed = re.search(r"^Identifier=(.+)$", done.stderr, re.MULTILINE)
    for what, found in (("its app", around), ("the signature of its app", signed and signed[1])):
        if found != usual:
            faults.append(f"{what} says {found}, not {usual}")
    return faults


def check_engines(wanted):
    sdk, faults, table = SDK(), [], engines.table()
    if unknown := [release for release in wanted if release not in table]:
        fail(f"not in the table: {', '.join(unknown)}")
    for release in wanted or table:
        entry = table[release]
        folder, first = ROOT / ".engine" / release, version(entry["macos"]["from"])
        if not (folder / "wine").exists():
            faults.append(f"{release} is not here: tools/bootstrap.sh --engine {release}")
            continue
        wine = folder / "wine"
        named = identity_faults((wine / "bin/wine").resolve(), wine / entry["signed"], entry["identity"])
        faults += [f"{release}: {fault}" for fault in named]
        files = [MachO(path) for path in files_in(folder)]
        for file in files:
            if file.minimum and file.minimum > first:
                faults.append(f"{release}: {file.path.name} is made for macOS {words(file.minimum)}")
            for symbol, since in lacking(file, sdk, first)[0].items():
                if not file.imports[symbol][0]:
                    faults.append(f"{release}: {file.path.name} needs {symbol[1:]}, which came with macOS {words(since)}")
        print(f"{release}: {len(files)} programs and libraries, for macOS {words(first)} and later")
    if faults:
        fail("\n  " + "\n  ".join(faults))


def listed(names):
    names = sorted(names)
    return ", ".join(names[:6]) + (f" and {len(names) - 6} more" if len(names) > 6 else "")


def main():
    parser = argparse.ArgumentParser(usage=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("built").add_argument("files", nargs="+")
    engine = commands.add_parser("engine")
    engine.add_argument("folder")
    engine.add_argument("--macos", default=os.environ.get("MACOSX_DEPLOYMENT_TARGET", "26.6"))
    commands.add_parser("engines").add_argument("versions", nargs="*")
    given = parser.parse_args()
    if given.command == "built":
        check_built(given.files)
    elif given.command == "engines":
        check_engines(given.versions)
    else:
        list_engine(given.folder, version(given.macos))


if __name__ == "__main__":
    main()
