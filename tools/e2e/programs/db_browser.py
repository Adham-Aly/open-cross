"""DB Browser for SQLite: opens a database that was made on the Mac."""
import contextlib
import sqlite3

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)


def scenario(t):
    t.set_up()
    program = real.install(t, "DB.Browser.for.SQLite-v3.13.1-win64.msi")
    real.check_entry(t, program, "DB Browser (SQLite)", "DB Browser for SQLite.exe", "msi", True)
    real.check_life(t, program, title="DB Browser for SQLite")
    path = real.documents(t, program) / "numbers.db"
    with contextlib.closing(sqlite3.connect(path)) as base:
        base.execute("create table numbers(n integer)")
        base.executemany("insert into numbers values (?)", [(n,) for n in range(1000)])
        base.commit()
    real.open_it(t, program, "--file", path)
    real.wait_for_title(t, program, "numbers.db")
    real.no_crash(t, program)
    real.stop(t, program)
