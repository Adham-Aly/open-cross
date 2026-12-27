"""A small disk of our own, and filling it at a chosen moment."""
import contextlib
import fcntl
import os
import struct
import subprocess
import time

import cleanup

SIZE = "4g"  # only what is really written takes space on the Mac's own disk
_PREALLOCATE, _FROM_END = 42, 3


class SmallDisk:
    def __init__(self, folder):
        self.folder, self._balloon = folder, folder / "balloon"
        # The file system keeps some space for itself, which it still counts as free when nobody can write any more.
        self._kept = 0
        self.fill(0)
        self._kept = self.free()
        self.empty()

    def free(self):
        about = os.statvfs(self.folder)
        return about.f_bavail * about.f_frsize - self._kept

    def fill(self, leave):
        """Takes all space but so many bytes, in a moment and without writing anything."""
        self.empty()  # emptying the file alone would keep what it has reserved
        with open(self._balloon, "wb") as file:
            step = 1 << 30
            while step >= 4096:
                want = min(step, self.free() - leave) & ~4095
                if want <= 0:
                    return
                try:
                    fcntl.fcntl(file, _PREALLOCATE, struct.pack("@Iiqqq", 4, _FROM_END, 0, want, 0))
                except OSError:
                    step //= 2

    def empty(self):
        self._balloon.unlink(missing_ok=True)


@contextlib.contextmanager
def small_disk(folder):
    """A disk image that is mounted only here and gone afterwards. Finder does not show it."""
    cleanup.checked(folder).mkdir(parents=True)
    image = folder.with_name("disk.sparseimage")
    create = ["/usr/bin/hdiutil", "create", "-quiet", "-size", SIZE, "-type", "SPARSE", "-fs", "APFS", "-volname", "oc-damage", image]
    attach = ["/usr/bin/hdiutil", "attach", "-quiet", "-nobrowse", "-owners", "on", "-mountpoint", folder, image]
    try:
        subprocess.run(create, check=True, timeout=120)
        subprocess.run(attach, check=True, timeout=120)
        try:
            yield SmallDisk(folder)
        finally:
            for _ in range(5):
                if subprocess.run(["/usr/bin/hdiutil", "detach", "-quiet", "-force", folder], timeout=120).returncode == 0:
                    break
                time.sleep(1)
    finally:
        image.unlink(missing_ok=True)
        folder.rmdir()


class Filling:
    """When the disk is full, and how much is left then. Drawn like the other accidents."""

    def __init__(self, random, operation):
        self.share = random.choice((0, random.uniform(0, operation.reach), random.uniform(0, operation.reach)))
        self.leave = random.choice((0, 0, 8_192, random.randrange(300_000), random.randrange(30_000_000)))

    def __str__(self):
        return f"the disk is full but for {self.leave:,} bytes after {self.share:.0%} of the usual time"

    def strike(self, disk, usual):
        time.sleep(self.share * usual)
        disk.fill(self.leave)
