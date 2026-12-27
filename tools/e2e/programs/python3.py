"""Python: a console program with its own window, and arithmetic that gives the same results as on the Mac."""
import subprocess
import sys

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 2400

# Only operations whose result the standard fixes to the last bit. Sines and logarithms may differ between systems.
CALCULATE = """
import decimal, hashlib, math, random, struct
random.seed(1)
values = [random.random() for _ in range(200000)]
results = [math.sqrt(x) * 3.7 / (x + 0.1) - x * x for x in values]
print(hashlib.sha256(struct.pack('<200000d', *results)).hexdigest())
print(math.fsum(results).hex(), sum(range(10**6)), 2**500 % 1000003)
decimal.getcontext().prec = 50
print(decimal.Decimal(2).sqrt(), 0.1 + 0.2, 1e308 * 10, 5e-324)
"""
LIBRARIES = """
import ctypes, json, socket, sqlite3, ssl, tkinter, zlib
base = sqlite3.connect('C:/users/user/Documents/numbers.db')
base.execute('create table numbers(n)')
base.executemany('insert into numbers values (?)', [(n,) for n in range(1000)])
base.commit()
print(base.execute('select sum(n), count(*) from numbers').fetchone())
"""


def scenario(t):
    t.set_up()
    program = real.install(t, "python-3.15.3-amd64.exe")
    real.check_entry(t, program, "Python 3.15 (64-bit)", "python.exe", "burn", True)
    python = t.entry(program)["target"]["path"]

    # Without a console window the user would see nothing at all.
    t.equal(t.entry(program)["class"], "console", "class")
    real.check_life(t, program, title="python.exe")

    editor = next(p for p in t.ocx("list")["programs"] if p["bottle"] == program["bottle"] and p["name"].startswith("IDLE"))
    real.open_it(t, editor)
    real.wait_for_title(t, editor, "IDLE Shell")
    real.no_crash(t, editor)
    real.stop(t, editor)

    here = subprocess.run([sys.executable, "-c", CALCULATE], capture_output=True, text=True, check=True).stdout.split()
    said = script(t, program, python, "calculate.py", CALCULATE).split()
    t.equal(said[-len(here):], here, "results of the calculations")
    said = script(t, program, python, "libraries.py", LIBRARIES)
    t.check("(499500, 1000)" in said, f"the database said: {said}")


def script(t, program, python, name, text):
    (real.documents(t, program) / name).write_text(text)
    return real.run(t, program, python, rf"{real.DOCUMENTS}\{name}")
