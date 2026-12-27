"""The feed: what the app reads to learn of a new version. Written for one archive and signed, as is the archive, with our key."""
import email.utils
import pathlib
import plistlib
import subprocess
import zipfile
from xml.sax.saxutils import escape, quoteattr

ITEM = """<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>{name}</title>
    <item>
      <title>{name} {version}</title>
      <pubDate>{date}</pubDate>
      <sparkle:version>{version}</sparkle:version>
      <sparkle:minimumSystemVersion>{minimum}</sparkle:minimumSystemVersion>
      <description sparkle:format="markdown">{notes}</description>
      <enclosure url={url} length="{length}" type="application/octet-stream" sparkle:edSignature={signature}/>
    </item>
  </channel>
</rss>
"""


class Signer:
    """Sparkle's own tool. It gets the place of the key, never the key."""

    def __init__(self, tool, key):
        self._command = [str(tool), "--ed-key-file", str(key)]

    def _run(self, *words):
        return subprocess.run([*self._command, *map(str, words)], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()

    def archive(self, path):
        signature = self._run("-p", path)
        self._run("--verify", path, signature)
        return signature

    def feed(self, path):
        """Puts the signature into the file itself."""
        self._run(path)
        self._run("--verify", path)


def tool(build):
    """Of the Sparkle that this Swift build has fetched."""
    found = sorted(pathlib.Path(build, "artifacts").glob("**/bin/sign_update"))
    if len(found) != 1:
        raise SystemExit(f"release: {len(found)} times sign_update in {build}/artifacts")
    return found[0]


def info_of(archive):
    """The Info.plist of the app in the archive: the feed says what is really in it."""
    with zipfile.ZipFile(archive) as file:
        name = next(n for n in file.namelist() if n.count("/") == 2 and n.endswith(".app/Contents/Info.plist"))
        return plistlib.loads(file.read(name))


def write(output, archive, url, notes, signer, **changed):
    """`changed`: for tests, a feed that does not tell the truth."""
    archive, info = pathlib.Path(archive), info_of(archive)
    values = {
        "name": info["CFBundleName"], "version": info["CFBundleVersion"], "minimum": info["LSMinimumSystemVersion"],
        "date": email.utils.formatdate(), "notes": escape(notes), "url": quoteattr(url), "length": archive.stat().st_size,
    }
    values["signature"] = quoteattr(changed.pop("signature", None) or signer.archive(archive))
    pathlib.Path(output).write_text(ITEM.format(**{**values, **changed}), encoding="utf-8")
    signer.feed(output)
