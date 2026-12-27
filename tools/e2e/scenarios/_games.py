"""Folders of games and programs as people have them, without an installer: made-up ones in the layouts of real engines."""
import dataclasses
import json
import os
import pathlib
import struct
import subprocess
import zlib

SOURCE = pathlib.Path(__file__).with_name("_game.c")
TARGETS = {"x86": "i686", "x64": "x86_64"}
RED, GREEN, BLUE, GREY = (200, 40, 40), (40, 160, 60), (40, 80, 200), (128, 128, 128)
VERSION = """
1 VERSIONINFO FILEVERSION 1,2,3,0 PRODUCTVERSION 1,2,3,0 FILEOS 4 FILETYPE 1
BEGIN
  BLOCK "StringFileInfo" BEGIN BLOCK "040904B0" BEGIN
    VALUE "CompanyName", "{company}"
    VALUE "FileDescription", "{description}"
    VALUE "ProductName", "{product}"
  END END
  BLOCK "VarFileInfo" BEGIN VALUE "Translation", 0x409, 1200 END
END
"""


@dataclasses.dataclass(frozen=True)
class Exe:
    """What a program is like. Without a product it says nothing about itself."""

    product: str = ""
    description: str = ""
    company: str = ""
    arch: str = "x64"
    icon: tuple = None
    """A colour."""
    windowed: bool = True
    data: str = ""
    """The file it cannot do without, from its own folder and with `\\`."""
    starts: str = ""
    """The program it only starts, likewise."""
    arguments: str = ""
    """What it has to be started with."""
    engine: str = ""
    """The library it is linked with, one that `Maker.library` has made before."""
    wrapped: bool = False
    """With the section that Steam adds to a program that shall not start without it."""


class Maker:
    """Writes programs and folders below `folder`. `work` is for the compiler; `fake`: they are for the fake engine."""

    def __init__(self, folder, work, fake):
        self.folder, self._work, self._fake = folder, work, fake
        self._made = {}
        work.mkdir(parents=True, exist_ok=True)

    def game(self, name, files):
        """A folder. `files`: a path in it, then an `Exe`, a text, or bytes; None is an empty folder."""
        root = self.folder / name
        for path, content in files.items():
            path = root / path
            (path if content is None else path.parent).mkdir(parents=True, exist_ok=True)
            if isinstance(content, Exe):
                path.write_bytes(self.program(content))
            elif content is not None:
                path.write_bytes(content if isinstance(content, bytes) else content.encode())
        return root

    def program(self, exe):
        if exe not in self._made:
            self._made[exe] = self._compile(exe)
        return self._made[exe]

    def library(self, name, company="", arch="x64"):
        """A library that `Exe.engine` can name."""
        exe = Exe(product=name, company=company, arch=arch)
        key = (exe, "library")
        if key not in self._made:
            self._made[key] = self._compile(exe, name)
        return self._made[key]

    def _compile(self, exe, library=None):
        folder = self._work / str(len(self._made))
        folder.mkdir()
        lines = []
        if exe.icon:
            (folder / "it.ico").write_bytes(icon(exe.icon))
            lines.append('1 ICON "it.ico"')
        if exe.product or exe.description or exe.company:
            lines.append(VERSION.format(company=exe.company, description=exe.description, product=exe.product))
        (folder / "it.rc").write_text("\n".join(lines) + "\n", encoding="utf-8")
        tools = pathlib.Path(os.environ["OC_LLVM_MINGW"]) / "bin"
        target = TARGETS[exe.arch]
        define = lambda name, text: "-D{}=L\"{}\"".format(name, text.replace("\\", "\\\\"))
        options = [define("TITLE", exe.product or "Game")]
        options += [define("DATA", exe.data)] if exe.data else []
        options += [define("STARTS", exe.starts)] if exe.starts else []
        options += [define("ARGUMENTS", exe.arguments)] if exe.arguments else []
        options += ["-DWRAPPED"] * exe.wrapped
        if library:
            result = folder / library
            options += ["-DAS_ENGINE", "-shared", f"-Wl,--out-implib,{self._import_library(exe.arch, library)}"]
        else:
            result = folder / "it.exe"
            options += ["-mwindows"] + ["-Wl,--subsystem,console"] * (not exe.windowed)
            if exe.engine:
                options += ["-DNEEDS_ENGINE", self._import_library(exe.arch, exe.engine)]
        for command in (
            [tools / f"{target}-w64-mingw32-windres", "-c", "65001", "it.rc", "it.o"],
            [tools / f"{target}-w64-mingw32-clang", "-municode", "-Os", "-s", "-Wall", "-Wextra", "-Werror", "-o", result,
             SOURCE, "it.o", *options],
        ):
            subprocess.run(command, check=True, cwd=folder, timeout=120)
        made = result.read_bytes()
        if self._fake and not library:
            behaviour = {"sleep_ms": 1500, "window": exe.windowed, "prints": "game: has everything"}
            if exe.starts:
                behaviour = {"sleep_ms": 200, "spawn": [{"sleep_ms": 1500, "window": True}]}
            text = json.dumps(behaviour).encode()
            made += text + struct.pack("<I", len(text)) + b"OCFAKE01"
        return made

    def _import_library(self, arch, library):
        return self._work / f"{library}-{arch}.a"


def icon(colour):
    """An .ico of one colour with a picture of 256 pixels."""
    return struct.pack("<3H4B2H2I", 0, 1, 1, 0, 0, 0, 0, 1, 32, len(picture(colour)), 22) + picture(colour)


def picture(colour, side=256):
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    row = b"\0" + bytes([*colour, 255]) * side
    header = struct.pack(">2I5B", side, side, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(row * side)) + chunk(b"IEND", b"")


def colour_of(png):
    """The colour of a picture that has only one, or None."""
    if not png:
        return None
    data, at = b"", 8
    while at < len(png):
        size, kind = struct.unpack_from(">I4s", png, at)
        if kind == b"IDAT":
            data += png[at + 8 : at + 8 + size]
        at += 12 + size
    # The first pixel of the first row is the same under every filter.
    return tuple(zlib.decompress(data)[1:4])


@dataclasses.dataclass
class Shape:
    """A folder, and what should come out of adding it."""

    folder: str
    files: dict
    picks: str
    """The program, below the folder."""
    title: str
    colour: tuple = RED


def shapes(maker):
    """By what they are like. Names, files and what the programs say about themselves are as the real tools leave them."""
    python = {f"lib/py3-windows-x86_64/{name}.exe": Exe(windowed=name != "python") for name in ("python", "pythonw")}
    java = {f"jre/bin/{name}.exe": Exe("OpenJDK Platform 21", icon=GREY, windowed=name == "javaw")
            for name in ("java", "javaw", "keytool", "rmiregistry")}
    unity, crashes = maker.library("UnityPlayer.dll", "Unity Technologies ApS"), Exe("Unity", "Unity Crash Handler", icon=GREY)
    nw = Exe("nwjs", "nwjs", "The NW.js Community", icon=RED, data=r"package.json")
    own = maker.library("engine.dll")
    return {
        "unity, mono": Shape("coolgame-win64-1.2", {
            "CoolGame.exe": Exe(icon=RED, data=r"CoolGame_Data\globalgamemanagers", engine="UnityPlayer.dll"),
            "CoolGame_Data/globalgamemanagers": "x", "CoolGame_Data/app.info": "Sample Studio\nCool Game: Reborn",
            "MonoBleedingEdge/EmbedRuntime/mono-2.0-bdwgc.dll": "x", "UnityPlayer.dll": unity,
            "UnityCrashHandler64.exe": crashes,
        }, "CoolGame.exe", "Cool Game: Reborn"),
        "unity, il2cpp": Shape("New Folder", {
            "Game.exe": Exe(icon=RED, data=r"Game_Data\globalgamemanagers", engine="UnityPlayer.dll"),
            "Game_Data/globalgamemanagers": "x", "Game_Data/app.info": "Sample Studio\nLost Island",
            "GameAssembly.dll": "x", "baselib.dll": "x", "UnityPlayer.dll": unity, "UnityCrashHandler64.exe": crashes,
        }, "Game.exe", "Lost Island"),
        "unreal": Shape("WindowsNoEditor", {
            "SkyRun.exe": Exe("BootstrapPackagedGame", "BootstrapPackagedGame", "Epic Games, Inc.", icon=RED,
                              starts=r"SkyRun\Binaries\Win64\SkyRun-Win64-Shipping.exe"),
            "SkyRun/Binaries/Win64/SkyRun-Win64-Shipping.exe": Exe("Unreal Engine", icon=RED,
                                                                   data=r"..\..\Content\Paks\pakchunk0.pak"),
            "SkyRun/Content/Paks/pakchunk0.pak": "x", "Manifest_NonUFSFiles_Win64.txt": "x",
            "Engine/Binaries/Win64/CrashReportClient.exe": Exe("Unreal Engine", "CrashReportClient", icon=GREY),
            "Engine/Extras/Redist/en-us/UE4PrereqSetup_x64.exe": Exe("UE4 Prerequisites (x64)", icon=GREY),
        }, "SkyRun.exe", "SkyRun"),
        "godot": Shape("Platformer Deluxe", {
            "platformer.exe": Exe("Godot Engine", "Godot Engine", icon=RED, data="platformer.pck"),
            "platformer.console.exe": Exe("Godot Engine", "Godot Engine (Console)", icon=RED, windowed=False),
            "platformer.pck": "x",
        }, "platformer.exe", "Platformer Deluxe"),
        "gamemaker": Shape("Deep Cave (1)", {
            "Deep Cave.exe": Exe("Deep Cave", "A GameMaker Studio Game", icon=RED, data="data.win"),
            "data.win": "x", "options.ini": "x", "audiogroup1.dat": "x",
        }, "Deep Cave.exe", "Deep Cave"),
        "ren'py": Shape("SummerTale-1.3-pc", {
            "SummerTale.exe": Exe(icon=RED, data=r"lib\py3-windows-x86_64\python.exe"),
            "SummerTale-32.exe": Exe(icon=RED, arch="x86"), "SummerTale.py": "x", "SummerTale.sh": "x",
            "renpy/common/x.rpyc": "x", "game/script.rpyc": "x", **python,
        }, "SummerTale.exe", "SummerTale"),
        "rpg maker mv": Shape("MQ_win", {
            "Game.exe": nw, "package.json": '{"name": "", "main": "www/index.html", "window": {"title": ""}}',
            "www/data/System.json": '\ufeff{"gameId": 1, "gameTitle": "Moon Quest"}', "www/index.html": "x", "nw.dll": "x",
            "node.dll": "x", "notification_helper.exe": nw,
            "chromedriver.exe": Exe(windowed=False), "nwjc.exe": Exe(windowed=False), "payload.exe": Exe(),
        }, "Game.exe", "Moon Quest"),
        "rpg maker vx": Shape("moon", {
            "Game.exe": Exe("RGSS3 Player", icon=RED, arch="x86", data="Game.rgss3a"), "Game.rgss3a": "x",
            "Game.ini": "[Game]\r\nRTP=RPGVXAce\r\nTitle=Old Moon\r\n", "System/RGSS301.dll": "x",
        }, "Game.exe", "Old Moon"),
        "electron": Shape("notes-win32-x64", {
            "notes.exe": Exe("Sample Notes", "Sample Notes", icon=RED, data=r"resources\app.asar"), "resources/app.asar": "x",
            "resources/elevate.exe": Exe("elevate", windowed=False), "chrome_100_percent.pak": "x", "ffmpeg.dll": "x",
            "chrome_crashpad_handler.exe": Exe(windowed=False),
        }, "notes.exe", "Sample Notes"),
        "electron, installed by squirrel": Shape("notes", {
            "Update.exe": Exe("Update", "Update", icon=GREY),
            "Notes.exe": Exe("Sample Notes", "Squirrel", icon=RED, starts=r"app-1.10.0\Notes.exe"),
            **{f"app-{n}/Notes.exe": Exe("Sample Notes", "Sample Notes", icon=RED) for n in ("1.9.0", "1.10.0")},
            "app-1.10.0/squirrel.exe": Exe("Update", "Update", icon=GREY), "packages/RELEASES": "x",
        }, "Notes.exe", "Sample Notes"),
        "java": Shape("Diagram 3.1", {
            "bin/diagram.exe": Exe(icon=RED, data=r"..\lib\diagram.jar"), "lib/diagram.jar": "x", **java,
        }, "bin/diagram.exe", "Diagram"),
        ".net": Shape("tools", {
            "Ledger.exe": Exe("Ledger", icon=RED, data="Ledger.dll"), "Ledger.dll": "x", "Ledger.deps.json": "{}",
            "Ledger.runtimeconfig.json": "{}", "createdump.exe": Exe("Microsoft® .NET", windowed=False),
            "Importer.exe": Exe("Importer", icon=GREY),
        }, "Ledger.exe", "Ledger"),
        "old game that is installed": Shape("OLDGAME", {
            "OLDGAME.EXE": Exe("Old Game", arch="x86", icon=RED, data=r"DATA\levels.dat"), "DATA/levels.dat": "x",
            "SETUP.EXE": Exe("Old Game Setup", arch="x86", icon=GREY), "AUTORUN.INF": "[autorun]\r\nopen=AUTORUN.EXE\r\n",
            "AUTORUN.EXE": Exe("Autorun", arch="x86", icon=GREY),
        }, "OLDGAME.EXE", "Old Game"),
        "32 and 64 bits": Shape("Paint Box", {
            "PaintBox.exe": Exe("Paint Box", arch="x86", icon=GREY), "PaintBox64.exe": Exe("Paint Box", icon=RED),
            "brushes/one.png": "x",
        }, "PaintBox64.exe", "Paint Box"),
        "32 and 64 bits in folders": Shape("Paint Box 2", {
            "x86/PaintBox.exe": Exe("Paint Box", arch="x86", icon=GREY), "x64/PaintBox.exe": Exe("Paint Box", icon=RED),
        }, "x64/PaintBox.exe", "Paint Box 2"),
        "server beside the game": Shape("Frontier", {
            "Frontier.exe": Exe("Frontier", icon=RED, engine="engine.dll"), "engine.dll": own,
            "FrontierServer.exe": Exe("Frontier", "Frontier Server", icon=GREY),
            "FrontierDedicated.exe": Exe("Frontier", "Frontier Dedicated Server", icon=GREY), "start_server.bat": "x",
        }, "Frontier.exe", "Frontier"),
        "mod manager beside the game": Shape("game", {
            "Frontier.exe": Exe("Frontier", icon=RED, engine="engine.dll"), "engine.dll": own,
            "ModManager.exe": Exe("Frontier Mod Manager", icon=GREY), "Mods/readme.txt": "x",
        }, "Frontier.exe", "Frontier"),
        "a mod manager itself": Shape("Mod Crate", {
            "ModCrate.exe": Exe("Mod Crate", "Mod Manager", icon=RED), "helper.exe": Exe(icon=GREY),
            "nxmhandler.exe": Exe(icon=GREY), "ModCrateUpdater.exe": Exe("Mod Crate Updater", icon=GREY), "plugins/a.dll": "x",
        }, "ModCrate.exe", "Mod Crate"),
        "launcher beside the game": Shape("Kingdom Saga", {
            "Launcher.exe": Exe("Kingdom Saga", "Kingdom Saga Launcher", icon=GREY), "unins000.exe": Exe(icon=GREY),
            "KingdomSaga.exe": Exe("Kingdom Saga", icon=RED), "KingdomSagaConfig.exe": Exe("Kingdom Saga", icon=GREY),
            "data/a.pak": "x", "_CommonRedist/vcredist/2022/VC_redist.x64.exe": Exe("Microsoft Visual C++ 2022", icon=GREY),
            "_CommonRedist/DirectX/Jun2010/DXSETUP.exe": Exe("Microsoft DirectX for Windows", icon=GREY),
        }, "KingdomSaga.exe", "Kingdom Saga"),
        "the game far inside": Shape("Kingdom Saga 3", {
            "bin/x64/ks3.exe": Exe("Kingdom Saga 3", icon=RED, data=r"..\..\content\a.bundle"), "content/a.bundle": "x",
            "bin/x64_dx12/ks3.exe": Exe("Kingdom Saga 3", icon=GREY), "launcher/KSLauncher.exe": Exe("KS Launcher", icon=GREY),
        }, "bin/x64/ks3.exe", "Kingdom Saga 3"),
        "a folder in a folder in a folder": Shape("download", {
            "Cool Game/Cool Game 1.2/bin/game.exe": Exe(icon=RED, data=r"..\data\a.pak"), "readme.txt": "x",
            "Cool Game/Cool Game 1.2/data/a.pak": "x",
        }, "Cool Game/Cool Game 1.2/bin/game.exe", "Cool Game"),
        "odd letters": Shape("Größe – 月の冒険 " + "sehr lang " * 12 + "[v1.02]", {
            "Größe 月.exe": Exe("月の冒険", icon=RED, data="Daten mit Ü.pak"), "Daten mit Ü.pak": "x",
        }, "Größe 月.exe", "月の冒険"),
        "the icon is a file": Shape("Tiny Farm", {
            "TinyFarm.exe": Exe(data="farm.dat"), "farm.dat": "x", "TinyFarm.ico": icon(RED), "uninstall.ico": icon(GREY),
        }, "TinyFarm.exe", "Tiny Farm"),
    }


def check(t, name, shape, job):
    """The program that a job has added is what the shape says, with everything it needs."""
    t.check(job["added"], f"{name}: no program was added: {job}")
    program = t.program(job["added"][0])
    target = t.mac_path(program, t.entry(program)["target"]["path"])
    wanted = pathlib.Path(shape.picks)
    t.equal(target.name, wanted.name, f"{name}: the program")
    exe = shape.files[shape.picks]
    needs = (exe.data or exe.starts).replace("\\", "/")
    if needs:
        t.check(pathlib.Path(os.path.normpath(target.parent / needs)).is_file(), f"{name}: {needs} is missing beside {target}")
    t.equal(target.parent.name if len(wanted.parts) > 1 else "", wanted.parent.name, f"{name}: the program's folder")
    t.equal((program["name"], icon_of(program)), (shape.title, shape.colour), f"{name}: name and icon")
    return program


def icon_of(program):
    return colour_of(program["icon_path"] and pathlib.Path(program["icon_path"]).read_bytes())


def folder_of(t, program):
    """Where the files of a program without an installer are."""
    return t.mac_path(program, t.entry(program)["target"]["path"]).parent
