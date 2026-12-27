#!/usr/bin/env python3
"""Writes a Windows Installer package that installs fx-hello.exe for all users.

Usage: make-msi.py <fx-hello.exe> <fx-hello.ico> <output.msi>

It puts "Fx Hello\\fx-hello.exe" into the 64-bit Program Files and "Fx Hello" into the start menu, and has the normal
entry for removing it. It has no pages of its own: Windows shows a progress bar unless /quiet is given.

An MSI is a compound file, which is a small file system. Its streams are database tables, a shared pool of texts, a
description, and here a cabinet with the program. The output depends only on the two inputs.
"""
import struct
import sys
import uuid

NAME = "Fx Hello"
MAKER = "Fixture Software"
VERSION = "1.2.3"
PRODUCT_CODE = "{4C1E0B52-7A0D-4E0B-9C35-61F0D2A7B801}"
UPGRADE_CODE = "{4C1E0B52-7A0D-4E0B-9C35-61F0D2A7B802}"
PACKAGE_CODE = "{4C1E0B52-7A0D-4E0B-9C35-61F0D2A7B803}"
COMPONENT = "{4C1E0B52-7A0D-4E0B-9C35-61F0D2A7B804}"
CABINET, ICON = "files.cab", "FxHello.ico"
WESTERN = 1252  # the code page of all texts


# ---- What it installs ----

def tables(program_size):
    """Name, columns and rows of each table. A column is "<name>:<type>", with * in front for key columns. Types are
    Microsoft's: s text, l translatable text, i number, v a stream; capital when it may be empty; then the size."""
    in_64_bit, vital, all_users = 256, 512, "1"
    start = [("CostInitialize", None, 800), ("FileCost", None, 900), ("CostFinalize", None, 1000)]
    sequence = "*Action:s72 Condition:S255 Sequence:I2"
    return [
        ("Property", "*Property:s72 Value:l0", [
            ("ProductName", NAME), ("ProductVersion", VERSION), ("Manufacturer", MAKER), ("ProductLanguage", "1033"),
            ("ProductCode", PRODUCT_CODE), ("UpgradeCode", UPGRADE_CODE), ("ALLUSERS", all_users), ("ARPPRODUCTICON", ICON),
        ]),
        ("Directory", "*Directory:s72 Directory_Parent:S72 DefaultDir:l255", [
            ("TARGETDIR", None, "SourceDir"),
            ("ProgramFiles64Folder", "TARGETDIR", "."),
            ("INSTALLDIR", "ProgramFiles64Folder", "FXHELLO|" + NAME),
            ("ProgramMenuFolder", "TARGETDIR", "."),
        ]),
        ("Component", "*Component:s72 ComponentId:S38 Directory_:s72 Attributes:i2 Condition:S255 KeyPath:S72", [
            ("Program", COMPONENT, "INSTALLDIR", in_64_bit, None, "Program"),
        ]),
        ("Feature", "*Feature:s38 Feature_Parent:S38 Title:L64 Description:L255 Display:I2 Level:i2 Directory_:S72 "
                    "Attributes:i2", [("Complete", None, NAME, None, 1, 1, "INSTALLDIR", 0)]),
        ("FeatureComponents", "*Feature_:s38 *Component_:s72", [("Complete", "Program")]),
        ("File", "*File:s72 Component_:s72 FileName:l255 FileSize:i4 Version:S72 Language:S20 Attributes:I2 Sequence:i2", [
            ("Program", "Program", "FX-HELLO.EXE|fx-hello.exe", program_size, VERSION + ".0", "1033", vital, 1),
        ]),
        ("Media", "*DiskId:i2 LastSequence:i2 DiskPrompt:L64 Cabinet:S255 VolumeLabel:S32 Source:S72", [
            (1, 1, None, "#" + CABINET, None, None),
        ]),
        ("Shortcut", "*Shortcut:s72 Directory_:s72 Name:l128 Component_:s72 Target:s72 Arguments:S255 Description:L255 "
                     "Hotkey:I2 Icon_:S72 IconIndex:I2 ShowCmd:I2 WkDir:S72", [
            ("Program", "ProgramMenuFolder", "FXHELLO|" + NAME, "Program", "[#Program]", None, NAME, None, None, None, None,
             "INSTALLDIR"),
        ]),
        ("Icon", "*Name:s72 Data:v0", [(ICON, 1)]),
        ("InstallUISequence", sequence, start + [("ExecuteAction", None, 1300)]),
        ("InstallExecuteSequence", sequence, start + [
            ("InstallValidate", None, 1400), ("InstallInitialize", None, 1500), ("ProcessComponents", None, 1600),
            ("UnpublishFeatures", None, 1800), ("RemoveShortcuts", None, 3200), ("RemoveFiles", None, 3500),
            ("InstallFiles", None, 4000), ("CreateShortcuts", None, 4500), ("RegisterUser", None, 6000),
            ("RegisterProduct", None, 6100), ("PublishFeatures", None, 6300), ("PublishProduct", None, 6400),
            ("InstallFinalize", None, 6600),
        ]),
    ]


# ---- The database ----

def stream_name(name, is_table=False):
    """Two letters are packed into one character, because names in a compound file have at most 31."""
    letters = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._"
    packed, at = "\u4840" if is_table else "", 0
    while at < len(name):
        first, second = letters.find(name[at]), letters.find(name[at + 1]) if at + 1 < len(name) else -1
        if first < 0:
            packed += name[at]
        elif second < 0:
            packed += chr(0x4800 + first)
        else:
            packed += chr(0x3800 + first + second * 64)
            at += 1
        at += 1
    return packed


def column_type(kind):
    size = int(kind[1:])
    flags = {"s": 0x0D00, "l": 0x0F00, "i": 0x0100 if size == 4 else 0x0500, "v": 0x0900}[kind[0].lower()]
    return flags | size | (0x1000 if kind[0].isupper() else 0)


class Texts:
    """Every text is stored once; tables hold its number. 0 is no text."""

    def __init__(self):
        self.numbers, self.uses = {}, []

    def number(self, text):
        if not text:
            return 0
        number = self.numbers.setdefault(text, len(self.numbers) + 1)
        if number > len(self.uses):
            self.uses.append(0)
        self.uses[number - 1] += 1
        return number

    def streams(self):
        texts = [text.encode("cp1252") for text in self.numbers]
        pool = struct.pack("<I", WESTERN) + b"".join(struct.pack("<HH", len(t), n) for t, n in zip(texts, self.uses))
        return {stream_name("_StringPool", True): pool, stream_name("_StringData", True): b"".join(texts)}


def database(all_tables):
    texts, streams = Texts(), {}

    def add(name, types, keys, rows):
        """Rows are sorted by their keys and stored column by column. Numbers have their highest bit turned over."""
        def value(kind, cell):
            if kind & 0x0800:
                return texts.number(cell) if kind & 0x0400 else cell
            return 0 if cell is None else cell ^ (0x80000000 if kind & 0xFF == 4 else 0x8000)

        assert all(len(row) == len(types) for row in rows), name
        stored = sorted(([value(kind, cell) for kind, cell in zip(types, row)] for row in rows),
                        key=lambda row: row[:keys])
        streams[stream_name(name, True)] = b"".join(
            struct.pack("<I" if kind & 0x0FFF == 0x0104 else "<H", row[i]) for i, kind in enumerate(types) for row in stored)

    names, columns = [], []
    for name, layout, rows in all_tables:
        split = [column.lstrip("*").split(":") for column in layout.split()]
        types = [column_type(kind) | (0x2000 if column[0] == "*" else 0) for column, (_, kind) in zip(layout.split(), split)]
        names.append((name,))
        columns += [(name, i + 1, column, kind) for i, ((column, _), kind) in enumerate(zip(split, types))]
        add(name, types, layout.count("*"), rows)
    text, number = column_type("s64"), column_type("i2")
    add("_Tables", [text], 1, names)
    add("_Columns", [text, number, text, number], 2, columns)
    return streams | texts.streams()


def description():
    """The summary: numbered properties, of which Windows needs the platform (7), package code (9), version of the
    format (14) and "compressed, long names" (15)."""
    def text(value):
        value = value.encode("cp1252") + b"\0"
        return struct.pack("<II", 30, len(value)) + value + bytes(-len(value) % 4)

    def number(value):
        return struct.pack("<Ii", 3, value)

    time = struct.pack("<IQ", 64, 132223104000000000)  # 2020-01-01
    values = {
        1: struct.pack("<IHH", 2, WESTERN, 0), 2: text("Installation Database"), 3: text(NAME), 4: text(MAKER),
        5: text("Installer"), 6: text("Test program"), 7: text("x64;1033"), 9: text(PACKAGE_CODE), 12: time, 13: time,
        14: number(200), 15: number(2), 18: text("make-msi.py"), 19: number(2),
    }
    index, data, start = b"", b"", 8 + 8 * len(values)
    for key, value in values.items():
        index += struct.pack("<II", key, start + len(data))
        data += value
    section = struct.pack("<II", start + len(data), len(values)) + index + data
    kind = uuid.UUID("F29F85E0-4FF9-1068-AB91-08002B27B3D9").bytes_le
    return struct.pack("<HHI16xI", 0xFFFE, 0, 0x00020005, 1) + kind + struct.pack("<I", 48) + section


def cabinet(name, data):
    """A cabinet with one file, not compressed. It has the name of its row in the File table."""
    blocks = [data[at:at + 0x8000] for at in range(0, len(data), 0x8000)]
    date_2020 = 40 << 9 | 1 << 5 | 1
    file = struct.pack("<IIHHHH", len(data), 0, 0, date_2020, 0, 0x20) + name.encode() + b"\0"
    files_at = 36 + 8
    body = b"".join(struct.pack("<IHH", 0, len(block), len(block)) + block for block in blocks)  # 0: no checksum
    size = files_at + len(file) + len(body)
    header = struct.pack("<4s4xI4xI4xBBHHHHH", b"MSCF", size, files_at, 3, 1, 1, 1, 0, 0, 0)
    return header + struct.pack("<IHH", files_at + len(file), len(blocks), 0) + file + body


# ---- The compound file ----

SECTOR, SMALL_SECTOR, SMALL_LIMIT = 512, 64, 4096
END, FREE, TABLE_ITSELF, NONE = 0xFFFFFFFE, 0xFFFFFFFF, 0xFFFFFFFD, 0xFFFFFFFF


class Sectors:
    """Data in pieces of one size, and the table that says which piece follows which."""

    def __init__(self, size):
        self.size, self.data, self.next = size, b"", []

    def add(self, data):
        """Returns the first piece."""
        if not data:
            return END
        first, count = len(self.next), -(-len(data) // self.size)
        self.data += data.ljust(count * self.size, b"\0")
        self.next += [*range(first + 1, first + count), END]
        return first


def compound_file(streams):
    big, small = Sectors(SECTOR), Sectors(SMALL_SECTOR)
    # The order that Windows searches by: shorter names first.
    entries = sorted(streams.items(), key=lambda item: (len(item[0]), item[0].upper()))
    placed = [(name, len(data), (small if len(data) < SMALL_LIMIT else big).add(data)) for name, data in entries]

    # A balanced tree. Only its lowest row is red, so every way down has the same number of black entries.
    children, red = {}, set()

    def tree(first, last, level):
        if first > last:
            return NONE
        middle = (first + last + 1) // 2
        children[middle] = (tree(first, middle - 1, level + 1), tree(middle + 1, last, level + 1))
        if level and level == len(placed).bit_length() - 1:
            red.add(middle)
        return middle

    def entry(name, kind, black, links, start, size, class_id=bytes(16)):
        name = name.encode("utf-16-le")
        return struct.pack("<64sHBB3I16s20xIQ", name, len(name) + 2 if name else 0, kind, black, *links, class_id, start, size)

    top = tree(1, len(placed), 0)  # entry 0 is the root
    package = uuid.UUID("000C1084-0000-0000-C000-000000000046").bytes_le
    directory = entry("Root Entry", 5, 1, (NONE, NONE, top), big.add(small.data), len(small.data), package)
    for i, (name, size, start) in enumerate(placed, 1):
        directory += entry(name, 2, i not in red, (*children[i], NONE), start, size)
    while len(directory) % SECTOR:
        directory += entry("", 0, 0, (NONE, NONE, NONE), 0, 0)
    directory_at = big.add(directory)
    small_table = struct.pack(f"<{len(small.next)}I", *small.next)
    small_table += b"\xff" * (-len(small_table) % SECTOR)
    small_table_at = big.add(small_table)

    # The table has entries for its own sectors too.
    per_sector, count = SECTOR // 4, 0
    while count * per_sector < len(big.next) + count:
        count += 1
    if count > 109:
        sys.exit("make-msi.py: the program is too large for this simple writer")
    places = [*range(len(big.next), len(big.next) + count)]
    table = big.next + [TABLE_ITSELF] * count
    table += [FREE] * (count * per_sector - len(table))
    header = struct.pack(
        "<8s16xHHHHH6x9I109I", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", 0x3E, 3, 0xFFFE, 9, 6, 0, count, directory_at, 0,
        SMALL_LIMIT, small_table_at, len(small_table) // SECTOR, END, 0, *places, *[FREE] * (109 - count))
    return header + big.data + struct.pack(f"<{len(table)}I", *table)


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    with open(sys.argv[1], "rb") as program, open(sys.argv[2], "rb") as icon:
        program, icon = program.read(), icon.read()
    streams = database(tables(len(program)))
    streams[stream_name(CABINET)] = cabinet("Program", program)
    streams[stream_name("Icon." + ICON)] = icon
    streams["\x05SummaryInformation"] = description()
    with open(sys.argv[3], "wb") as file:
        file.write(compound_file(streams))


main()
