"""The Mac apps that open the programs."""
import os
import pathlib
import plistlib
import subprocess


def all_of(t):
    """Every one in our folders, those of hidden programs too."""
    tops = [t.launchers, *(t.support / "bottles").glob("*/launchers")]
    return sorted(pathlib.Path(path, name) for top in tops for path, names, _ in os.walk(top) for name in names
                  if name.endswith(".app"))


def identity(app):
    """What stays when it is made anew: how macOS and people tell it from others."""
    return _info(app)["CFBundleIdentifier"], (app / "Contents/Resources/icon.icns").read_bytes()


def entitlements(app):
    question = ["/usr/bin/codesign", "-d", "--entitlements", "-", "--xml", app]
    said = subprocess.run(question, check=True, capture_output=True).stdout
    return plistlib.loads(said) if said else {}


def check(t, app):
    """macOS starts it, and asks whether its program may use the microphone."""
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", app], check=True)
    t.equal(entitlements(app), {"com.apple.security.device.audio-input": True}, f"entitlements of {app}")
    t.check(_info(app).get("NSMicrophoneUsageDescription"), f"{app} does not say what it needs the microphone for")


def _info(app):
    with open(app / "Contents/Info.plist", "rb") as file:
        return plistlib.load(file)
