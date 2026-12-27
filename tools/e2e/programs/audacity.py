"""Audacity: Inno Setup; opens a sound file, and starts although macOS refuses the microphone.

It opens the recording device as it starts, and macOS then asks the user in the name of the program's Mac app. Nobody has
to answer here: the check that the Mac app may ask comes first, then the app is signed again without that right, so macOS
refuses at once and the program records silence. Recording after a yes can only be tried by a person.
"""
import plistlib
import subprocess
import wave

import _real as real

OPENS_WINDOWS = True
ENGINES = ("real",)

MICROPHONE = "com.apple.security.device.audio-input"
REFUSED = "Microphone access is denied"
# Its questions at the first start and its welcome would stand in front of everything else, and it would send statistics.
# It only reads settings that name its own version.
SETTINGS = """PrefsVersion=1.1.1r1
[Version]
Major=3
Minor=7
Micro=9
[GUI]
ShowSplashScreen=0
[Update]
UpdateNoticeShown=1
DefaultUpdatesChecking=0
SendAnonymousUsageInfo=0
"""


def scenario(t):
    t.set_up()
    program = real.install(t, "audacity-win-3.7.9-64bit.exe")
    real.check_entry(t, program, "Audacity", "audacity.exe", "inno", True)
    launcher = program["launcher_path"]
    shown = codesign("-d", "--entitlements", "-", "--xml", launcher)
    t.equal(plistlib.loads(shown) if shown else {}, {MICROPHONE: True}, "what the signature of the Mac app allows")
    codesign("-f", "-s", "-", "-o", "runtime", launcher)

    settings = t.tree(program) / "drive_c/users/user/AppData/Roaming/audacity/audacity.cfg"
    settings.parent.mkdir(parents=True, exist_ok=True)
    settings.write_text(SETTINGS)
    path = real.documents(t, program) / "silence.wav"
    with wave.open(str(path), "wb") as sound:
        sound.setnchannels(1)
        sound.setsampwidth(2)
        sound.setframerate(44100)
        sound.writeframes(bytes(88200))
    # First, because after a Stop it offers to recover what was open.
    real.open_it(t, program, "--file", path)
    real.wait_for_title(t, program, '"silence"')
    t.check(REFUSED in t.logs(program), "macOS did not refuse the microphone, so somebody may have been asked")
    real.no_crash(t, program)
    real.stop(t, program)
    real.check_life(t, program, title='"Audacity"')  # exactly this; the start picture has a longer title


def codesign(*words):
    return subprocess.run(["/usr/bin/codesign", *words], check=True, capture_output=True).stdout
