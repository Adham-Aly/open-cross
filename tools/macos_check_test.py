#!/usr/bin/python3
"""Does tools/macos_check.py notice what it is for? Builds small programs that do each thing wrong.   (. tools/env.sh <name> first)"""
import os
import pathlib
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest

import macos_check

CHECK = pathlib.Path(__file__).with_name("macos_check.py")
MINIMUM = os.environ["MACOSX_DEPLOYMENT_TARGET"]
# From macOS 27.0 on, says the SDK. Declared here so that the compiler cannot help, as in Rust.
NEWER = "#pragma clang diagnostic ignored \"-Wpointer-bool-conversion\"\nint pipe2(int ends[2], int flags) {};\nint main(void) {{ int ends[2]; return &pipe2 ? pipe2(ends, 0) : 1; }}"


class MacosCheck(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)

    def build(self, code, *options, minimum=MINIMUM):
        source, program = self.folder / "code.m", self.folder / "program"
        source.write_text(code)
        subprocess.run(["/usr/bin/xcrun", "clang", "-target", f"arm64-apple-macos{minimum}", *options, str(source), "-o", str(program)],
                       check=True)
        return program

    def check(self, *arguments):
        done = subprocess.run([sys.executable, str(CHECK), *map(str, arguments)], capture_output=True, text=True)
        return done.returncode, done.stdout + done.stderr

    def refused(self, program, reason):
        code, said = self.check("built", program)
        self.assertEqual(code, 1, said)
        self.assertIn(reason, said)

    def test_accepts_what_the_oldest_macos_has(self):
        code, said = self.check("built", self.build("#import <Foundation/Foundation.h>\nint main(void) { NSLog(@\"x\"); return 0; }",
                                                    "-framework", "Foundation"))
        self.assertEqual(code, 0, said)

    def test_refuses_another_oldest_macos(self):
        self.refused(self.build("int main(void) { return 0; }", minimum="27.0"), "says macOS 27.0")

    def test_refuses_another_sdk(self):
        versions = f"-Wl,-platform_version,macos,{MINIMUM},{MINIMUM}"
        self.refused(self.build("int main(void) { return 0; }", versions), f"SDK {MINIMUM}, not")

    def test_refuses_a_newer_function_but_not_a_weak_one(self):
        self.refused(self.build(NEWER.format("")), "it needs pipe2")
        code, said = self.check("built", self.build(NEWER.format("__attribute__((weak_import))")))
        self.assertEqual(code, 0, said)

    def test_refuses_a_newer_method(self):
        self.refused(self.build("#include <objc/objc.h>\n@interface X\n- (void)newTensorWithDescriptor:(id)a attachments:(id)b error:(id)c;\n@end\n"
                                "int main(void) { [(X *)0 newTensorWithDescriptor:0 attachments:0 error:0]; return 0; }", "-lobjc"),
                     "newTensorWithDescriptor:attachments:error:")

    def test_refuses_an_unexplained_private_function(self):
        self.refused(self.build("int __ulock_wake(int, void *, long);\nint main(void) { return __ulock_wake(0, 0, 0); }"), "__ulock_wake")

    def with_library(self, place):
        """A program that uses a library lying there, and something of macOS that has no header."""
        library = self.build("int our_own(void) { return 0; }", "-dynamiclib", "-install_name", f"{place}/libours.dylib")
        library = library.rename(self.folder / "libours.dylib")
        return self.build("int our_own(void);\nint __ulock_wake(int, void *, long);\n"
                          "int main(void) { return our_own() + __ulock_wake(0, 0, 0); }", str(library))

    def test_asks_apple_only_about_what_is_apples(self):
        for place, is_asked in (("@rpath", False), ("/usr/local/lib", True)):
            code, said = self.check("built", self.with_library(place))
            self.assertEqual(code, 1, said)
            self.assertIn("__ulock_wake", said)
            self.assertEqual("our_own" in said, is_asked, said)

    def library(self, *versions):
        library, parts = self.folder / "library.a", []
        for i, minimum in enumerate(versions):
            part = self.folder / f"a part with a long name {i}.o"
            self.build(f"int f{i}(void) {{ return {i}; }}", "-c", minimum=minimum).rename(part)
            parts.append(str(part))
        subprocess.run(["/usr/bin/xcrun", "libtool", "-static", "-o", str(library), *parts], check=True)
        return library

    def test_accepts_a_library_with_older_parts(self):
        code, said = self.check("built", self.library("11.0", MINIMUM))
        self.assertEqual(code, 0, said)
        self.assertIn(f"2 parts, the newest for macOS {MINIMUM}", said)

    def test_refuses_a_library_with_one_newer_part(self):
        self.refused(self.library(MINIMUM, "27.0", "11.0"), "has 1 parts made for macOS 27.0")

    def test_lists_what_an_engine_needs(self):
        self.build(NEWER.format("") + "\nconst char *a = \"kern.hv_support\", *b = \"os_cross_arch_is_supported\";\n"
                   "void c(void) { __asm__(\"mov x16, #20\\nsvc #0x80\\nmov x16, #-31\\nsvc #0x80\"); }", minimum="27.0")
        code, said = self.check("engine", self.folder, "--macos", "26.6")
        self.assertEqual(code, 0, said)
        for expected in ("made for a newer macOS", "pipe2 (27.0, NEEDED TO START)", "kern.hv_support", "getpid, 1 places", "Mach trap -31",
                         "os_cross_arch_is_supported (26.6)"):
            self.assertIn(expected, said)


    def test_knows_by_which_name_an_engine_goes(self):
        app = self.folder / "Wine.app"
        (app / "Contents/MacOS").mkdir(parents=True)

        def named(file, name):
            file.write_bytes(plistlib.dumps({"CFBundleIdentifier": name, "CFBundleExecutable": "wine"}))
            return file

        usual, other = macos_check.engines.identity(), "org.example.other"
        named(app / "Contents/Info.plist", usual)
        for inside in (usual, other):
            plist = named(self.folder / "inside.plist", inside)
            loader = self.build("int main(void) { return 0; }", f"-Wl,-sectcreate,__TEXT,__info_plist,{plist}")
            shutil.copy(loader, app / "Contents/MacOS/wine")
            subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", str(app)], check=True, capture_output=True)
            self.assertEqual(macos_check.identity_faults(loader, app, inside), [])
            self.assertEqual(len(macos_check.identity_faults(loader, app, "org.example.wrong")), 1)
        named(app / "Contents/Info.plist", other)
        self.assertEqual(len(macos_check.identity_faults(loader, app, inside)), 1)
        self.assertEqual(len(macos_check.identity_faults(self.build("int main(void) { return 0; }"), app, inside)), 2)


if __name__ == "__main__":
    unittest.main()
