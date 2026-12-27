"""How busy the Mac is with other things, so that a disturbed measurement can be told from a good one."""
import contextlib
import ctypes
import os
import threading
import time

import cleanup

_system = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
_host = _system.mach_host_self()
CORES = os.cpu_count()
EVERY = 4  # seconds
PATIENCE = 900  # seconds


def _busy():
    """Seconds that all cores together have worked since the Mac started."""
    ticks, count = (ctypes.c_uint32 * 4)(), ctypes.c_uint32(4)
    if _system.host_statistics(_host, 3, ticks, ctypes.byref(count)):  # HOST_CPU_LOAD_INFO: user, system, idle, nice
        raise OSError("macOS does not tell its processor use")
    return (ticks[0] + ticks[1] + ticks[3]) / os.sysconf("SC_CLK_TCK")


def _worked(pid):
    """Seconds this process has worked, or None when it is gone."""
    numbers = (ctypes.c_uint64 * 12)()  # struct proc_taskinfo: two sizes, then user and system time
    if _system.proc_pidinfo(pid, 4, ctypes.c_uint64(0), numbers, 96) != 96:
        return None
    scale = (ctypes.c_uint32 * 2)()
    _system.mach_timebase_info(scale)
    return (numbers[2] + numbers[3]) * scale[0] / scale[1] / 1e9


class Watch:
    """Looks every few seconds at the whole Mac and at our own processes. `others` are cores used by everything else."""

    def __init__(self, home, allowed):
        self.home, self.allowed = home, allowed

    def wait_until_quiet(self):
        end = time.monotonic() + PATIENCE
        while (used := self._others_now(2)) > self.allowed:
            if time.monotonic() > end:
                raise RuntimeError(f"other work has used {used:.1f} cores and more for {PATIENCE // 60} minutes")
            time.sleep(3)
        return used

    def _others_now(self, seconds):
        before, own = _busy(), self._own()
        began = time.monotonic()
        time.sleep(seconds)
        return max(0, (_busy() - before - self._since(own)) / (time.monotonic() - began))

    def _own(self):
        pids = [*cleanup.processes(self.home), os.getpid()]
        return {pid: worked for pid in pids if (worked := _worked(pid)) is not None}

    def _since(self, earlier):
        # What a process did before it was first seen, or after it was last seen, counts as the work of others.
        return sum(worked - earlier.get(pid, 0) for pid, worked in self._own().items())

    @contextlib.contextmanager
    def watching(self):
        """Gives a list that fills with the cores others used, one number for each few seconds. After something shorter
        it holds one number from the second that followed."""
        others, stop = [], threading.Event()

        def look():
            while not stop.is_set():
                before, own, began = _busy(), self._own(), time.monotonic()
                if not stop.wait(EVERY):  # otherwise our program may be gone already, and its work would seem others'
                    others.append(max(0, (_busy() - before - self._since(own)) / (time.monotonic() - began)))

        thread = threading.Thread(target=look)
        thread.start()
        try:
            yield others
        finally:
            stop.set()
            thread.join()
            if not others:
                others.append(self._others_now(1))
