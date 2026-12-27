"""Reads the TOML that our own programs write. The system's Python has no TOML module of its own yet."""
import json
import re

_SPACE = re.compile(r"(?:[ \t\r\n]|#[^\n]*)*")
_KEY = re.compile(r'[A-Za-z0-9_-]+|"(?:\\.|[^"\\])*"|\'[^\']*\'')
_TEXT = re.compile(r'"""\n?(?P<long>(?:\\.|[^\\])*?)"""|\'\'\'\n?(?P<longraw>.*?)\'\'\'|"(?P<short>(?:\\.|[^"\\\n])*)"|\'(?P<raw>[^\'\n]*)\'', re.S)
_PLAIN = re.compile(r"[^\s,\]}#]+")


class _Reader:
    def __init__(self, text):
        self.text, self.at = text, 0

    def skip(self):
        self.at = _SPACE.match(self.text, self.at).end()

    def take(self, mark):
        """Skips space, then takes the mark if it is next."""
        self.skip()
        if self.text.startswith(mark, self.at):
            self.at += len(mark)
            return True
        return False

    def expect(self, mark):
        if not self.take(mark):
            line = self.text.count("\n", 0, self.at) + 1
            raise ValueError(f"line {line}: expected {mark!r}")

    def match(self, pattern):
        self.skip()
        found = pattern.match(self.text, self.at)
        if found:
            self.at = found.end()
        return found

    def key(self):
        parts = []
        while True:
            found = self.match(_KEY)
            if not found:
                raise ValueError(f"line {self.text.count(chr(10), 0, self.at) + 1}: expected a key")
            parts.append(_unquote(found[0]) if found[0][0] in "\"'" else found[0])
            if not self.take("."):
                return parts

    def value(self):
        if self.take("["):
            items = []
            while not self.take("]"):
                items.append(self.value())
                self.take(",")
            return items
        if self.take("{"):
            table = {}
            while not self.take("}"):
                self.pair(table)
                self.take(",")
            return table
        if found := self.match(_TEXT):
            return _unquote(found[0])
        word = self.match(_PLAIN)[0]
        if word in ("true", "false"):
            return word == "true"
        return float(word) if re.search(r"[.eE]", word) else int(word)

    def pair(self, table):
        *folders, name = self.key()
        self.expect("=")
        _inside(table, folders)[name] = self.value()


def _unquote(text):
    found = _TEXT.fullmatch(text)
    raw = found["raw"] if found["raw"] is not None else found["longraw"]
    if raw is not None:
        return raw
    escaped = found["short"] if found["short"] is not None else found["long"].replace("\n", "\\n")
    escaped = re.sub(r"\\U([0-9A-Fa-f]{8})", lambda m: json.dumps(chr(int(m[1], 16)))[1:-1], escaped)
    return json.loads(f'"{escaped}"', strict=False)


def _inside(table, names):
    for name in names:
        table = table.setdefault(name, {})
        if isinstance(table, list):
            table = table[-1]
    return table


def loads(text):
    reader, whole = _Reader(text), {}
    table = whole
    while reader.skip() or reader.at < len(text):
        if reader.take("[["):
            *folders, name = reader.key()
            reader.expect("]]")
            table = {}
            _inside(whole, folders).setdefault(name, []).append(table)
        elif reader.take("["):
            table = _inside(whole, reader.key())
            reader.expect("]")
        else:
            reader.pair(table)
    return whole


def load(path):
    try:
        return loads(path.read_text(encoding="utf-8"))
    except ValueError as error:
        raise ValueError(f"{path}: {error}") from error
