import CoreBindings
import Foundation
import Testing
import UniformTypeIdentifiers

@testable import OpenCrossKit

@MainActor @Suite struct Dropping {
    private let letter = DraggedFile(path: "/d/letter.txt")
    private let setup = DraggedFile(path: "/d/Setup.EXE")

    @Test func onThePageEverythingIsAdded() async {
        let model = await Fixture().model
        #expect(model.action(dropping: [], on: nil) == nil)
        #expect(model.action(dropping: [letter], on: nil) == .add(["/d/letter.txt"], nil))
        #expect(model.action(dropping: [setup, letter], on: nil, look: .installer) == .add(["/d/Setup.EXE", "/d/letter.txt"], .installer))
    }

    @Test func onAProgramADocumentIsOpened() async {
        let model = await Fixture().model
        #expect(model.action(dropping: [letter], on: Demo.notepad) == .open("/d/letter.txt", with: Demo.notepad))
        for ending in ["zip", "7z", "RAR"] {
            let archive = DraggedFile(path: "/d/a.\(ending)")
            #expect(model.action(dropping: [archive], on: opener) == .open(archive.path, with: opener), "it opens archives")
            #expect(model.action(dropping: [archive], on: Demo.notepad) == .give([archive.path], to: Demo.notepad))
        }
        #expect(model.action(dropping: [], on: Demo.notepad) == nil)
    }

    @Test func onAProgramEverythingElseMayBelongToIt() async {
        let model = await Fixture().model
        let folder = DraggedFile(path: "/d/Tools", isFolder: true)
        let library = DraggedFile(path: "/d/fmod.DLL")
        for files in [[setup], [library], [folder], [DraggedFile(path: "/d/a.iso")], [letter, library], [letter, letter]] {
            let paths = files.map(\.path)
            #expect(model.action(dropping: files, on: Demo.notepad) == .give(paths, to: Demo.notepad))
            #expect(model.action(dropping: files, on: opener) == .give(paths, to: opener), "only one archive is opened")
        }
    }

    /// Its mods can have any ending.
    @Test func aGameOpensNoDocuments() async {
        let model = await Fixture(Demo.library([Demo.rally])).model
        let mod = DraggedFile(path: "/d/cars.pak")
        #expect(model.action(dropping: [mod], on: Demo.rally) == .give([mod.path], to: Demo.rally))
    }

    @Test func steamInstallsItsGamesItself() async {
        let model = await Fixture().model
        for file in [letter, setup] {
            #expect(model.action(dropping: [file], on: Demo.steam) == .add([file.path], nil))
            #expect(model.action(dropping: [file], on: Demo.steamGame) == .add([file.path], nil))
        }
    }

    private var opener: ProgramView {
        var program = Demo.sevenZip
        program.opensArchives = true
        return program
    }

    @Test func theWordsSayWhatLettingGoDoes() async {
        func words(_ look: DropLook?, _ count: Int = 1) -> String {
            Strings.Drop.words(.add((0..<count).map { "/d/\($0)" }, look))
        }
        #expect(words(.game) == "Add this game")
        #expect(words(.installer) == "Run this installer")
        #expect(words(.unknown) == words(nil), "the words do not change for nothing")
        #expect(words(.unknown, 3) == "Add 3 items")
        #expect(words(.unusableFile) == "OpenCross can’t use this file")
        #expect(Strings.Drop.words(.give([""], to: Demo.notepad)) == "Add to Notepad++")
        #expect(Strings.Drop.words(.open("", with: Demo.notepad)) == "Open with Notepad++")
        #expect(DropAction.add([""], .unusableFolder).isRefused)
        #expect(!DropAction.add([""], .unknown).isRefused && !DropAction.give([""], to: Demo.notepad).isRefused)
    }

    @Test func theDockIconTakesWhatTheWindowTakes() throws {
        let app = URL(filePath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let data = try Data(contentsOf: app.appending(path: "Resources/Info.plist"))
        let info = try #require(PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any])
        let kinds = try #require(info["CFBundleDocumentTypes"] as? [[String: Any]])
        let types = Set(kinds.flatMap { $0["LSItemContentTypes"] as? [String] ?? [] })
        var endings = Set(kinds.flatMap { $0["CFBundleTypeExtensions"] as? [String] ?? [] })
        for type in try #require(info["UTImportedTypeDeclarations"] as? [[String: Any]]) {
            let id = try #require(type["UTTypeIdentifier"] as? String)
            #expect(types.contains(id), "\(id) is imported for nothing")
            let tags = type["UTTypeTagSpecification"] as? [String: [String]]
            endings.formUnion(tags?["public.filename-extension"] ?? [])
        }
        for ending in supportedTypes() where !endings.contains(ending) {
            #expect(types.contains(try #require(UTType(filenameExtension: ending)).identifier), "\(ending)")
        }
    }

    @Test func everyFileThatCanBeAddedBelongsToOneButton() {
        #expect(AddKind.allCases.flatMap(\.endings).sorted() == supportedTypes().sorted())
        #expect(AddKind.archive.endings.contains("zip") && AddKind.installer.endings.contains("iso"))
    }

    @Test func foldersAreRecognised() throws {
        #expect(try #require(DraggedFile(URL(filePath: "/usr"))).isFolder)
        #expect(try !#require(DraggedFile(URL(filePath: "/usr/bin/true"))).isFolder)
        #expect(DraggedFile(try #require(URL(string: "https://example.com/setup.exe"))) == nil)
    }
}
