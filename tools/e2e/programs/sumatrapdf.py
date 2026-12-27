"""SumatraPDF: an installer that starts the program at its end; a zip; a second document in the running program."""
import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 2400


def scenario(t):
    t.set_up()

    installer = "SumatraPDF-3.6.1-64-install.exe"
    program = real.install(t, installer, ("Install SumatraPDF", "Start SumatraPDF"))
    # Its last button started it, which the app does again through its own launcher.
    t.wait_for("the program to be open", lambda: real.is_running(t, program), 60)
    real.wait_for_title(t, program, "SumatraPDF")
    real.stop(t, program)
    real.check_entry(t, program, "SumatraPDF", "SumatraPDF.exe")
    check(t, program)

    t.ocx("remove", program["id"])
    program = real.install(t, installer, ("Install SumatraPDF", "Start SumatraPDF"))
    t.wait_for("the program to be open", lambda: real.is_running(t, program), 60)
    real.stop(t, program)
    t.check(not (real.documents(t, program) / "one.pdf").exists(), "its documents are still there")
    t.ocx("remove", program["id"])

    portable = real.install(t, "SumatraPDF-3.6.1-64.zip")
    real.check_entry(t, portable, "SumatraPDF", "SumatraPDF-3.6.1-64.exe")
    check(t, portable)


def check(t, program):
    real.check_life(t, program, title="SumatraPDF")
    for name in ("one", "two"):
        (t.mac / f"{name}.pdf").write_bytes(page(name))
    real.open_it(t, program, "--file", t.mac / "one.pdf", "--copy")
    real.wait_for_title(t, program, "one.pdf")
    t.ocx("open", program["id"], "--file", t.mac / "two.pdf", "--copy")
    real.wait_for_title(t, program, "two.pdf")
    t.equal([s["owns_session"] for s in t.sessions(program) if not s.get("ended")], [True], "sessions still open")
    real.no_crash(t, program)
    real.stop(t, program)


def page(text):
    """A document of one page that says this."""
    content = f"BT /F1 24 Tf 72 700 Td ({text}) Tj ET".encode()
    parts = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    made, places = b"%PDF-1.4\n", []
    for number, part in enumerate(parts, 1):
        places.append(len(made))
        made += b"%d 0 obj\n%s\nendobj\n" % (number, part)
    table = b"".join(b"%010d 00000 n \n" % place for place in places)
    end = b"trailer << /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % len(made)
    return made + b"xref\n0 6\n0000000000 65535 f \n" + table + end
