"""VLC: plays a short silent clip, and turns it into H.264."""
import struct

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)
LIMIT = 2400

WIDTH, HEIGHT, RATE, SECONDS, SAMPLES = 64, 48, 10, 2, 8000


def scenario(t):
    t.set_up()
    program = real.install(t, "vlc-3.0.24-win64.exe")
    real.check_entry(t, program, "VLC media player", "vlc.exe", "nsis", True)
    # Its question about privacy at the first start would stand in front of everything else.
    t.ocx("set", program["id"], "arguments=--no-qt-privacy-ask")
    real.check_life(t, program, title="VLC media player")

    vlc = t.entry(program)["target"]["path"]
    folder = real.documents(t, program)
    clip, made = rf"{real.DOCUMENTS}\clip.avi", rf"{real.DOCUMENTS}\made.mp4"
    (folder / "clip.avi").write_bytes(silent_clip())
    log = ("-vv", "--file-logging", rf"--logfile={real.DOCUMENTS}\play.log")
    quiet = ("-I", "dummy", "--play-and-exit")
    real.run(t, program, vlc, *quiet, "--vout=dummy", *log, clip, "vlc://quit")
    log = (folder / "play.log").read_text(errors="replace")
    for step in ('using audio decoder module', 'using video decoder module', 'using aout stream module "wasapi"', "EOF reached"):
        t.check(step in log, f"playing the clip never came to: {step}")

    transcode = f"--sout=#transcode{{vcodec=h264,acodec=mp4a}}:std{{access=file,mux=mp4,dst={made}}}"
    real.run(t, program, vlc, *quiet, clip, transcode, "vlc://quit")
    video = (folder / "made.mp4").read_bytes()
    t.check(b"avc1" in video and b"mp4a" in video and b"moov" in video, "the new file has no H.264 picture and AAC sound")
    # And from the library, with its window. The sound server has to take the silence, or the clip never ends.
    log = rf"-vv --file-logging --logfile={real.DOCUMENTS}\window.log"
    t.ocx("set", program["id"], f"arguments=--no-qt-privacy-ask --play-and-exit {log}")
    real.open_it(t, program, "--file", folder / "made.mp4")
    t.equal(t.wait_ended(program)["outcome"], "ended", "outcome")
    log = (folder / "window.log").read_text(errors="replace")
    for step in ('using aout stream module "wasapi"', 'using vout display module "direct3d9"', "end of playlist"):
        t.check(step in log, f"playing the clip in the window never came to: {step}")
    real.no_crash(t, program)


def silent_clip():
    """An AVI file: plain pictures that change their colour, and silence."""
    picture, sound, count = WIDTH * HEIGHT * 3, SAMPLES // RATE * 2, RATE * SECONDS
    main = struct.pack("<14I", 1_000_000 // RATE, picture * RATE, 0, 0x10, count, 0, 2, picture, WIDTH, HEIGHT, 0, 0, 0, 0)
    pictures = stream(b"vids", b"DIB ", (1, RATE, 0, count, picture, 0xFFFFFFFF, 0), WIDTH, HEIGHT,
                      struct.pack("<IiiHHIIiiII", 40, WIDTH, HEIGHT, 1, 24, 0, picture, 0, 0, 0, 0))
    silence = stream(b"auds", bytes(4), (2, SAMPLES * 2, 0, SAMPLES * SECONDS, sound, 0xFFFFFFFF, 2), 0, 0,
                     struct.pack("<HHIIHH", 1, 1, SAMPLES, SAMPLES * 2, 2, 16))
    content, index, place = b"", b"", 4
    for number in range(count):
        frame = bytes([number * 12 % 256, 80, 160]) * (WIDTH * HEIGHT)
        for name, data in ((b"00db", frame), (b"01wb", bytes(sound))):
            index += name + struct.pack("<III", 0x10, place, len(data))
            place += len(data) + 8
            content += chunk(name, data)
    header = chunk(b"LIST", b"hdrl" + chunk(b"avih", main) + pictures + silence)
    return chunk(b"RIFF", b"AVI " + header + chunk(b"LIST", b"movi" + content) + chunk(b"idx1", index))


def stream(kind, handler, numbers, width, height, form):
    header = struct.pack("<4s4sIHH8I4H", kind, handler, 0, 0, 0, 0, *numbers, 0, 0, width, height)
    return chunk(b"LIST", b"strl" + chunk(b"strh", header) + chunk(b"strf", form))


def chunk(name, data):
    return name + struct.pack("<I", len(data)) + data + b"\0" * (len(data) % 2)
