"""Fails when Rust or Swift code breaks a rule that the compiler cannot check.

    code_rules.py <folder>...

Only oc-engine knows the engine's own names. And nothing goes to the system's temporary folder, because Windows programs
can write there. Tests and comments are free.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
ENGINE = "crates/oc-engine"
RULES = (
    (
        re.compile(r"WINEPREFIX|WINEDEBUG|WINEMSYNC|WINE_COMPATDB|FEX_|wineserver|dosdevices|dxgi="),
        "belongs in oc-engine",
    ),
    (
        re.compile(r"\b(?:temp_dir|tempdir|tempfile|TempDir::new|NamedTempFile::new)\(\)"),
        "uses the system's temporary folder; take one in <support>/work",
    ),
)
EXEMPT = ("crates/oc-testkit", "bins/oc-fake-wine", "third_party", "win", "app/Tests")

# Comments, strings and character literals of Rust and Swift: what must not be mistaken for code.
TOKEN = re.compile(
    r"""(?P<comment>//[^\n]*|/\*)"""
    r"""|(?P<text>b?c?r(?P<hashes>\#*)".*?"(?P=hashes)"""  # Rust raw string
    r'''|\#*""".*?"""\#*'''  # Swift block of text
    r"""|b?c?"(?:\\.|[^"\\])*\""""
    r"""|b?'(?:\\.[^']*|[^'\\])')""",
    re.S,
)
TEST_ONLY = re.compile(r"#\[cfg\((?:test|all\(test\b[^\]]*)\)\]")
MODULE_FILE = re.compile(r"\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def split(source):
    """Returns the source without comments, and the same without text literals; positions stay the same."""
    code, bare, at = [], [], 0
    while match := TOKEN.search(source, at):
        plain = source[at : match.start()]
        end = match.end()
        if match["comment"] == "/*":  # comments nest in both languages
            depth = 1
            while depth and (mark := re.compile(r"/\*|\*/").search(source, end)):
                depth += 1 if mark[0] == "/*" else -1
                end = mark.end()
            end = len(source) if depth else end
        token = source[match.start() : end]
        code += plain, blank(token) if match["comment"] else token
        bare += plain, blank(token)
        at = end
    return "".join(code) + source[at:], "".join(bare) + source[at:]


def end_of_item(bare, at):
    """The end of the Rust item starting at `at`: its closing brace, or the semicolon outside all brackets."""
    depth = 0
    for i in range(at, len(bare)):
        if bare[i] in "([{":
            depth += 1
        elif bare[i] in ")]}":
            depth -= 1
            if depth == 0 and bare[i] == "}":
                return i + 1
        elif bare[i] == ";" and depth == 0:
            return i + 1
    return len(bare)


def without_tests(path, source):
    """Returns the code with comments and test-only items blanked, and the files that hold test-only modules."""
    code, bare = split(source)
    files = []
    for match in TEST_ONLY.finditer(bare):
        end = end_of_item(bare, match.end())
        code = code[: match.start()] + blank(code[match.start() : end]) + code[end:]
        if module := MODULE_FILE.match(bare, match.end()):
            base = path.parent if path.stem in ("lib", "main", "mod") else path.parent / path.stem
            files += base / f"{module[1]}.rs", base / module[1]
    return code, files


def sources(folder):
    for path in sorted(folder.rglob("*")):
        if path.suffix in (".rs", ".swift") and path.is_file():
            inside = path.relative_to(ROOT)
            hidden = any(part.startswith(".") for part in inside.parts)
            if not hidden and "tests" not in inside.parts and not inside.as_posix().startswith(tuple(e + "/" for e in EXEMPT)):
                yield path


def main(folders):
    codes, tests = {}, []
    for folder in folders:
        folder = pathlib.Path(folder).resolve()
        if not folder.is_dir():
            sys.exit(f"code rules: {folder} is not a folder")
        for path in sources(folder):
            codes[path], files = without_tests(path, path.read_text(encoding="utf-8"))
            tests += files
    found = 0
    for path, code in codes.items():
        if any(path == test or test in path.parents for test in tests):
            continue
        inside = path.relative_to(ROOT).as_posix()
        rules = RULES[1:] if inside.startswith(ENGINE + "/") else RULES
        for number, line in enumerate(code.split("\n"), 1):
            for words, reason in rules:
                if match := words.search(line):
                    print(f"{inside}:{number}: {match[0]} {reason}", file=sys.stderr)
                    found += 1
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main(sys.argv[1:])
