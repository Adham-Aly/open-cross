"""Finds, stops and deletes what belongs to one folder below .run/. Used by every scenario and by tools/clean-run.sh."""
import contextlib
import ctypes
import fcntl
import os
import pathlib
import re
import shutil
import signal
import struct
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[3]
RUN = ROOT / ".run"
TAR = os.path.realpath("/usr/bin/tar")  # with which the app unpacks the engine; it goes on when the app is stopped
LSREGISTER = (
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
)
_system = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)


def checked(folder):
    """The folder, when it really lies below .run/. Everything that stops or deletes goes through this."""
    folder = pathlib.Path(os.path.abspath(folder))
    if RUN not in folder.parents or folder.resolve() != folder:
        raise ValueError(f"{folder} is not a folder below {RUN}")
    return folder


@contextlib.contextmanager
def locked(path):
    """Holds a lock file; others who want it wait."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w") as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        yield


# ---- processes ----


def _program(pid):
    """Path of the program a process runs, empty when it is gone."""
    buffer = ctypes.create_string_buffer(4096)
    length = _system.proc_pidpath(pid, buffer, len(buffer))
    return os.fsdecode(buffer.raw[:length]) if length > 0 else ""


def _working_directory(pid):
    current_paths, size, offset = 9, 2352, 152  # PROC_PIDVNODEPATHINFO; the path follows a vnode_info
    buffer = ctypes.create_string_buffer(size)
    if _system.proc_pidinfo(pid, current_paths, ctypes.c_uint64(0), buffer, size) != size:
        return ""
    return os.fsdecode(buffer.raw[offset : offset + 1024].split(b"\0", 1)[0])


def _own_pids():
    only_uid = 4  # PROC_UID_ONLY
    buffer = (ctypes.c_int * 16384)()
    length = _system.proc_listpids(only_uid, os.getuid(), buffer, ctypes.sizeof(buffer))
    return [pid for pid in buffer[: length // ctypes.sizeof(ctypes.c_int)] if pid > 0]


def _below(path, folder):
    return path.startswith(f"{folder}/")


def processes(folder):
    """{pid: program} of what runs from the folder, or runs the workspace's engine or `tar` inside it."""
    found = {}
    for pid in _own_pids():
        program = _program(pid)
        if not (_below(program, ROOT) or program == TAR) or pid == os.getpid():
            continue
        if _below(program, folder) or _below(_working_directory(pid) + "/", folder):
            found[pid] = program
    for tree in trees(folder):
        pid = server_of(tree)
        if pid and _below(_program(pid), ROOT):
            found[pid] = _program(pid)
    return found


def trees(folder):
    """Every Windows folder tree below the folder."""
    for path, names, _ in os.walk(folder):
        if "drive_c" in names or "dosdevices" in names:
            names.clear()
            yield pathlib.Path(path)
        elif path.endswith(".app"):
            names.clear()


def server_folder(tree):
    """Where the engine keeps the lock and the socket of this tree's server."""
    info = os.stat(tree)
    return pathlib.Path(f"/private/tmp/.wine-{os.getuid()}/server-{info.st_dev:x}-{info.st_ino:x}")


def server_of(tree):
    """Process ID of the engine's server for this tree, or None."""
    layout = "qqihh"  # struct flock: start, length, process, type, whence
    try:
        with open(server_folder(tree) / "lock", "r+b", buffering=0) as file:
            question = struct.pack(layout, 0, 1, 0, fcntl.F_WRLCK, os.SEEK_SET)
            _, _, pid, kind, _ = struct.unpack(layout, fcntl.fcntl(file, fcntl.F_GETLK, question))
    except FileNotFoundError:  # no server ever ran, or the tree was deleted just now
        return None
    return pid if kind != fcntl.F_UNLCK else None


def _signal(pids, number):
    for pid in pids:
        try:
            os.kill(pid, number)
        except ProcessLookupError:
            pass


def _wait_until_gone(folder, seconds):
    end = time.monotonic() + seconds
    while (left := processes(folder)) and time.monotonic() < end:
        time.sleep(0.1)
    return left


def stop(folder):
    """Ends every process of the folder. Returns those that were running."""
    folder = checked(folder)
    running = processes(folder)
    if running:
        # The engine's server ends its programs when it is interrupted.
        servers = [pid for tree in trees(folder) if (pid := server_of(tree)) in running]
        _signal(servers, signal.SIGINT)
        _signal([pid for pid in running if pid not in servers], signal.SIGTERM)
        left = _wait_until_gone(folder, 5)
        while left:
            _signal(left, signal.SIGKILL)
            before, left = left, _wait_until_gone(folder, 5)
            if left.keys() & before.keys():
                raise RuntimeError(f"these processes do not stop: {left}")
    return running


# ---- files ----


def _detach_discs(folder):
    for line in subprocess.run(["/sbin/mount"], capture_output=True, text=True, check=True).stdout.splitlines():
        match = re.match(r".+? on (/.+) \([^()]*\)$", line)
        if match and _below(match[1], folder):
            subprocess.run(["/usr/bin/hdiutil", "detach", "-quiet", "-force", match[1]], check=True, timeout=60)


def bundles(folder):
    for path, names, _ in os.walk(folder):
        found = [name for name in names if name.endswith(".app")]
        names[:] = [] if "drive_c" in names else [name for name in names if name not in found]
        yield from (os.path.join(path, name) for name in found)


def clean(folder):
    """Stops everything, makes LaunchServices forget the folder's apps, deletes the folder. Returns what was running."""
    folder = checked(folder)
    if not folder.exists():
        return {}
    running = stop(folder)
    _detach_discs(folder)
    for bundle in bundles(folder):
        # Fails when the app was never registered, which is as good.
        subprocess.run([LSREGISTER, "-u", bundle], capture_output=True, timeout=60)
    for path, names, _ in os.walk(folder):  # a folder without write permission could not be emptied
        for name in names:
            inner = os.path.join(path, name)
            if not os.path.islink(inner) and os.stat(inner).st_mode & 0o700 != 0o700:
                os.chmod(inner, 0o700)
    shutil.rmtree(folder)
    return running


def main(package):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", package):
        sys.exit(f"clean-run: {package!r} is not the name of a folder in .run/")
    try:
        running = clean(RUN / package)
    except (ValueError, RuntimeError, OSError, subprocess.SubprocessError) as error:
        sys.exit(f"clean-run: {error}")
    for pid, program in sorted(running.items()):
        print(f"stopped {pid} {program}")
    print(f".run/{package} is gone")


if __name__ == "__main__":
    main(*sys.argv[1:])
