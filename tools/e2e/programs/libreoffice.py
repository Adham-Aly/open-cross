"""LibreOffice: a large MSI; spreadsheet totals and document conversions; opens a spreadsheet."""
import csv
import zipfile

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 3600

ROWS = 500


def scenario(t):
    t.set_up()
    program = real.install(t, "LibreOffice_26.8.4_Win_x86-64.msi", limit=1800)
    real.check_entry(t, program, "LibreOffice 26.8", "soffice.exe", "msi", True)
    names = {p["name"] for p in t.ocx("list")["programs"] if not p["shown"]}
    t.check({"LibreOffice Writer", "LibreOffice Calc", "LibreOffice Impress"} <= names, f"more from this program: {names}")
    real.check_life(t, program, title="LibreOffice")

    folder, office = real.documents(t, program), t.entry(program)["target"]["path"]

    def convert(kind, source, *options):
        real.run(t, program, office, "--headless", "--convert-to", kind, *options, "--outdir", rf"{real.DOCUMENTS}\made",
                 rf"{real.DOCUMENTS}\{source}", limit=600)

    lines = [f"row {i},{i},{i * 37 / 100:.2f},=B{i + 1}*C{i + 1}" for i in range(1, ROWS + 1)]
    end = ROWS + 1
    lines = ["Item,Number,Price,Total", *lines, f"Sum,=SUM(B2:B{end}),=SUM(C2:C{end}),=SUM(D2:D{end})"]
    (folder / "totals.csv").write_text("\n".join(lines))
    # Commas, quotes, UTF-8, from line 1, and formulas are calculated.
    convert("ods:calc8", "totals.csv", "--infilter=CSV:44,34,76,1,,0,false,true,true,false")
    convert("csv", r"made\totals.ods")
    with open(folder / "made/totals.csv", encoding="utf-8", newline="") as made:
        last = list(csv.reader(made))[-1]
    number = ROWS * (ROWS + 1) // 2
    total = 37 * number * (2 * ROWS + 1) // 3  # the sum of 37 i², in hundredths
    t.equal([float(cell) for cell in last[1:]], [number, 37 * number / 100, total / 100], "totals")

    (folder / "letter.html").write_text("<html><meta charset=utf-8><h1>Grüße</h1><p>Lettre d’été</p></html>", "utf-8")
    convert("docx:MS Word 2007 XML", "letter.html", "--infilter=HTML (StarWriter)")
    with zipfile.ZipFile(folder / "made/letter.docx") as document:
        text = document.read("word/document.xml").decode()
    t.check("Grüße" in text and "Lettre d’été" in text, "the text is not in the Word document")
    convert("pdf", r"made\letter.docx")
    t.check((folder / "made/letter.pdf").read_bytes().startswith(b"%PDF-"), "the PDF is none")

    calc = next(p for p in t.ocx("list")["programs"] if p["name"] == "LibreOffice Calc")
    real.open_it(t, calc, "--file", folder / "made/totals.ods")
    real.wait_for_title(t, calc, "totals.ods")
    real.no_crash(t, calc)
    real.stop(t, calc)
